//! SPL mint decimals oracle — resolves `decimals` for mints absent from
//! the static registry via JSON-RPC `getMultipleAccounts`.
//!
//! SPL mint account layout (82 bytes):
//!   [0..4)   COption tag — mint_authority
//!   [4..36)  mint_authority pubkey
//!   [36..44) supply u64
//!   [44]     decimals u8          ← what we need
//!   [45]     is_initialized bool
//!   ...
//!
//! Without decimals, pool reserves stay in raw base units and depth /
//! impact sizing is meaningless (see SnapshotService). One batched call
//! resolves a burst of newly-seen mints; the caller caches results and
//! bounds retries.

use base64::Engine;
use reqwest::Client;
use serde::Deserialize;

/// Byte offset of `decimals` inside an SPL mint account.
pub const SPL_MINT_DECIMALS_OFFSET: usize = 44;

/// Byte offset of `is_initialized` inside an SPL mint account.
const SPL_MINT_INITIALIZED_OFFSET: usize = 45;

/// SPL Token program — owner of classic mint accounts.
const SPL_TOKEN_PROGRAM: &str = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA";

/// Token-2022 program — owner of extended mint accounts.
const TOKEN_2022_PROGRAM: &str = "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb";

/// Max mints per `getMultipleAccounts` call — conservative: the public
/// RPC caps payload sizes and some providers cap the array at 100.
pub const MINTS_PER_RPC_BATCH: usize = 100;

/// Extract `decimals` from raw SPL mint account data. `None` for
/// truncated accounts — the caller must not guess. Callers that have
/// the account owner should prefer `spl_mint_decimals_checked`, which
/// also rejects non-mint accounts (a 165-byte token account's byte 44
/// is inside the `amount` field — silently wrong decimals).
pub fn spl_mint_decimals(data: &[u8]) -> Option<u8> {
    data.get(SPL_MINT_DECIMALS_OFFSET).copied()
}

/// Owner-aware variant: `owner` must be a token program, the data must
/// be mint-sized, and `is_initialized` must be set. Classic mints are
/// exactly 82 bytes — a 165-byte SPL *token account* (same owner!)
/// is rejected by the length check; Token-2022 mints may carry TLV
/// extensions appended after the 82-byte base so `>=` applies there.
pub fn spl_mint_decimals_checked(data: &[u8], owner: &str) -> Option<u8> {
    let len_ok = if owner == SPL_TOKEN_PROGRAM {
        data.len() == 82
    } else if owner == TOKEN_2022_PROGRAM {
        data.len() >= 82
    } else {
        return None;
    };
    if !len_ok || data.get(SPL_MINT_INITIALIZED_OFFSET) != Some(&1u8) {
        return None;
    }
    spl_mint_decimals(data)
}

#[derive(Deserialize)]
struct RpcResponse {
    result: Option<RpcResult>,
    // `error` intentionally ignored — mapped to all-None by the caller.
}

#[derive(Deserialize)]
struct RpcResult {
    value: Vec<Option<RpcAccount>>,
}

#[derive(Deserialize)]
struct RpcAccount {
    data: Vec<String>,      // [base64, "base64"]
    owner: Option<String>,  // token program that owns the account
}

/// Resolved mint metadata from a single `getMultipleAccounts` lookup:
/// `decimals` (`Some` when valid SPL/Token-2022 mint) and `is_classic_spl_82b`
/// (`Some(true)` for 82-byte `Tokenkeg` SPL mints, `Some(false)` for Token-2022
/// or extended mints, `None` if missing on-chain). Eliminates blocking per-mint
/// `get_account` RPC calls on the live execution hot path (`F-09`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedMintInfo {
    pub mint: String,
    pub decimals: Option<u8>,
    pub is_classic_spl_82b: Option<bool>,
}

/// Fetch decimals AND classic-SPL vs Token-2022 owner classification in a single
/// `getMultipleAccounts` batch (`None` on transport/HTTP/RPC error).
pub async fn try_fetch_mint_info(
    client: &Client,
    rpc_url: &str,
    mints: &[String],
) -> Option<Vec<ResolvedMintInfo>> {
    let mut out: Vec<ResolvedMintInfo> = mints
        .iter()
        .map(|m| ResolvedMintInfo {
            mint: m.clone(),
            decimals: None,
            is_classic_spl_82b: None,
        })
        .collect();
    if mints.is_empty() {
        return Some(out);
    }

    let body = serde_json::json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "getMultipleAccounts",
        "params": [mints, { "encoding": "base64", "commitment": "processed" }],
    });

    arb_metrics::count_rpc(arb_metrics::RpcMethod::GetMultipleAccounts);
    let res = client
        .post(rpc_url)
        .json(&body)
        .send()
        .await
        .and_then(|r| r.error_for_status());
    let Ok(res) = res else {
        return None;
    };
    let Ok(rpc) = res.json::<RpcResponse>().await else {
        return None;
    };
    let Some(values) = rpc.result.map(|r| r.value) else {
        return None;
    };

    for (i, acct) in values.iter().enumerate() {
        let Some(entry) = out.get_mut(i) else { break };
        let Some(acct) = acct else { continue };
        let Some(b64) = acct.data.first() else { continue };
        let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(b64) else {
            continue;
        };
        entry.decimals = match acct.owner.as_deref() {
            Some(owner) => {
                let is_classic = owner == SPL_TOKEN_PROGRAM
                    && bytes.len() == 82
                    && bytes.get(SPL_MINT_INITIALIZED_OFFSET) == Some(&1u8);
                entry.is_classic_spl_82b = Some(is_classic);
                spl_mint_decimals_checked(&bytes, owner)
            }
            None => spl_mint_decimals(&bytes),
        };
    }
    Some(out)
}

/// Fetch decimals for a batch of mints, distinguishing transport/RPC errors
/// (`None`) from a valid JSON-RPC response (`Some(entries)` where individual
/// accounts that are missing on-chain or not valid mints carry `None`).
pub async fn try_fetch_mint_decimals(
    client: &Client,
    rpc_url: &str,
    mints: &[String],
) -> Option<Vec<(String, Option<u8>)>> {
    try_fetch_mint_info(client, rpc_url, mints)
        .await
        .map(|infos| infos.into_iter().map(|i| (i.mint, i.decimals)).collect())
}

/// Fetch decimals for a batch of mints. Returns one entry per input
/// mint, in order: `Some(dec)` when the account exists and decodes,
/// `None` otherwise (missing account, short data, or RPC failure —
/// any transport/parse failure maps the *whole batch* to `None` so the
/// caller can retry each mint individually).
pub async fn fetch_mint_decimals(
    client: &Client,
    rpc_url: &str,
    mints: &[String],
) -> Vec<(String, Option<u8>)> {
    try_fetch_mint_decimals(client, rpc_url, mints)
        .await
        .unwrap_or_else(|| mints.iter().map(|m| (m.clone(), None)).collect())
}

/// Fetch raw account data bytes for a batch of addresses — the vault
/// counterpart of `fetch_mint_decimals`. Returns `(addr, data_bytes)`
/// only for accounts that exist and decode; transport/RPC failures map
/// the whole batch to empty (caller retries).
pub async fn fetch_account_datas(
    client: &Client,
    rpc_url: &str,
    addrs: &[String],
) -> Vec<(String, Vec<u8>)> {
    if addrs.is_empty() {
        return Vec::new();
    }
    let body = serde_json::json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "getMultipleAccounts",
        "params": [addrs, { "encoding": "base64", "commitment": "processed" }],
    });
    arb_metrics::count_rpc(arb_metrics::RpcMethod::GetMultipleAccounts);
    let Ok(res) = client
        .post(rpc_url)
        .json(&body)
        .send()
        .await
        .and_then(|r| r.error_for_status())
    else {
        return Vec::new();
    };
    let Ok(rpc) = res.json::<RpcResponse>().await else {
        return Vec::new();
    };
    let Some(values) = rpc.result.map(|r| r.value) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(values.len());
    for (i, acct) in values.iter().enumerate() {
        let (Some(addr), Some(b64)) =
            (addrs.get(i), acct.as_ref().and_then(|a| a.data.first()))
        else {
            continue;
        };
        if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(b64) {
            out.push((addr.clone(), bytes));
        }
    }
    out
}

#[derive(Deserialize)]
struct CtxResponse {
    result: Option<CtxResult>,
}
#[derive(Deserialize)]
struct CtxResult {
    context: CtxSlot,
    value: Vec<Option<RpcAccount>>,
}
#[derive(Deserialize)]
struct CtxSlot {
    slot: u64,
}

/// `getMultipleAccounts` keeping **nulls** and the context slot:
/// `Some((slot, [(addr, Some(data) | None)]))`, or `None` on any
/// transport / RPC failure (so a failed call is never mistaken for
/// "accounts do not exist"). Used by the exact-quote account store.
pub async fn fetch_accounts_with_nulls(
    client: &Client,
    rpc_url: &str,
    addrs: &[String],
) -> Option<(u64, Vec<(String, Option<Vec<u8>>)>)> {
    if addrs.is_empty() {
        return Some((0, Vec::new()));
    }
    // Use `confirmed` (never ahead of Geyser `processed`) so an edge RPC node
    // slightly ahead of `grpc-fra1-1` cannot bump `AccountStore::max_slot` past
    // `watermark_slot` and trigger false `SlotMismatch` errors on sibling accounts;
    // `AccountStore::upsert` is strictly monotonic so newer Geyser state is kept.
    let body = serde_json::json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "getMultipleAccounts",
        "params": [addrs, { "encoding": "base64", "commitment": "confirmed" }],
    });
    arb_metrics::count_rpc(arb_metrics::RpcMethod::GetMultipleAccounts);
    let res = client.post(rpc_url).json(&body).send().await.ok()?.error_for_status().ok()?;
    let r = res.json::<CtxResponse>().await.ok()?.result?;
    if r.value.len() != addrs.len() {
        return None;
    }
    let mut out = Vec::with_capacity(addrs.len());
    for (addr, acct) in addrs.iter().zip(r.value) {
        let data = match acct {
            None => None,
            Some(a) => Some(base64::engine::general_purpose::STANDARD.decode(a.data.first()?).ok()?),
        };
        out.push((addr.clone(), data));
    }
    Some((r.context.slot, out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spl_decimals_reads_byte_44() {
        let mut data = vec![0u8; 82];
        data[44] = 6;
        assert_eq!(spl_mint_decimals(&data), Some(6));
        data[44] = 9;
        assert_eq!(spl_mint_decimals(&data), Some(9));
    }

    #[test]
    fn spl_decimals_short_data_is_none() {
        assert_eq!(spl_mint_decimals(&[0u8; 44]), None);
        assert_eq!(spl_mint_decimals(&[]), None);
    }

    #[test]
    fn checked_decimals_requires_token_program_owner() {
        let mut data = vec![0u8; 82];
        data[44] = 6;
        data[45] = 1;
        assert_eq!(
            spl_mint_decimals_checked(&data, SPL_TOKEN_PROGRAM),
            Some(6)
        );
        assert_eq!(
            spl_mint_decimals_checked(&data, TOKEN_2022_PROGRAM),
            Some(6)
        );
        // A 165-byte SPL token account shares the same owner — only the
        // exact-82 length check keeps its `amount` byte 44 from being
        // misread as decimals.
        let mut ta = vec![0u8; 165];
        ta[44] = 6;
        ta[45] = 1;
        assert_eq!(spl_mint_decimals_checked(&ta, SPL_TOKEN_PROGRAM), None);
        // A *non-token* owner always rejects.
        assert_eq!(
            spl_mint_decimals_checked(&data, "11111111111111111111111111111111"),
            None
        );
    }

    #[test]
    fn checked_decimals_rejects_uninitialized_mint() {
        let mut data = vec![0u8; 82];
        data[44] = 6;
        // data[45] = 0 → is_initialized false
        assert_eq!(spl_mint_decimals_checked(&data, SPL_TOKEN_PROGRAM), None);
    }

    #[test]
    fn batching_chunk_size_is_sane() {
        // getMultipleAccounts providers commonly cap arrays at 100.
        assert!(MINTS_PER_RPC_BATCH <= 100);
    }
}
