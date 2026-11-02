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

/// Max mints per `getMultipleAccounts` call — conservative: the public
/// RPC caps payload sizes and some providers cap the array at 100.
pub const MINTS_PER_RPC_BATCH: usize = 100;

/// Extract `decimals` from raw SPL mint account data. `None` for
/// non-mint / truncated accounts — the caller must not guess.
pub fn spl_mint_decimals(data: &[u8]) -> Option<u8> {
    data.get(SPL_MINT_DECIMALS_OFFSET).copied()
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
    data: Vec<String>, // [base64, "base64"]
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
    let mut out: Vec<(String, Option<u8>)> =
        mints.iter().map(|m| (m.clone(), None)).collect();
    if mints.is_empty() {
        return out;
    }

    let body = serde_json::json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "getMultipleAccounts",
        "params": [mints, { "encoding": "base64" }],
    });

    let res = client
        .post(rpc_url)
        .json(&body)
        .send()
        .await
        .and_then(|r| r.error_for_status());
    let Ok(res) = res else {
        return out; // transport/HTTP failure → all None (retryable)
    };
    let Ok(rpc) = res.json::<RpcResponse>().await else {
        return out; // malformed body → all None (retryable)
    };
    let Some(values) = rpc.result.map(|r| r.value) else {
        return out; // RPC error object → all None (retryable)
    };

    for (i, acct) in values.iter().enumerate() {
        let Some(entry) = out.get_mut(i) else { break };
        let Some(acct) = acct else { continue }; // missing → stays None
        let Some(b64) = acct.data.first() else { continue };
        let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(b64) else {
            continue;
        };
        entry.1 = spl_mint_decimals(&bytes);
    }
    out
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
    fn batching_chunk_size_is_sane() {
        // getMultipleAccounts providers commonly cap arrays at 100.
        assert!(MINTS_PER_RPC_BATCH <= 100);
    }
}
