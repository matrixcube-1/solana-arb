//! Task 6: Structured JSONL Capture Journal & Post-Loss On-Chain Competitor Inspector.
//!
//! Emits exactly one JSONL line per evaluated arbitrage opportunity into
//! `config.execution.capture_journal_path` (`capture_journal.jsonl`), recording:
//! - Opportunity identity, `detect_slot`, expanded `cycle` mints, `pools`, `dexes`,
//!   `size_sol`, `gross_sol`, `expected_pnl_sol`, `realized_pnl_sol`, `tip_lamports`,
//!   `cu_limit`, `cu_price_micro_lamports`, `cu_used`, `sim_result`, `channel`,
//!   `sig_or_bundle_id`, `sent`, `landed_slot`, `outcome`, `error_code`, and
//!   per-stage `latencies_ms` (`detect_to_size_ms`, `size_ms`, `compile_ms`,
//!   `sim_ms`, `send_ms`, `total_ms`).
//! - On non-landing or lost opportunities: queries on-chain off the hot path
//!   for the competitor TX that touched the primary pool in `detect_slot..=detect_slot+4`
//!   and records its `signature`, `slot`, block `tx_index`, `fee_lamports`, and `tip_lamports`.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::Write as _;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

static OPP_SEQ: AtomicU64 = AtomicU64::new(0);
static LAST_SIM_COMP_LOOKUP_MS: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CaptureLatenciesMs {
    pub detect_to_size_ms: f64,
    pub size_ms: f64,
    pub compile_ms: f64,
    pub sim_ms: f64,
    pub send_ms: f64,
    pub total_ms: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompetitorCapture {
    pub pool_address: String,
    pub signature: String,
    pub slot: u64,
    pub tx_index: Option<usize>,
    pub fee_lamports: u64,
    pub tip_lamports: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CaptureJournalEntry {
    pub id: String,
    pub ts_ms: u64,
    pub detect_slot: u64,
    pub cycle: Vec<String>,
    pub pools: Vec<String>,
    pub dexes: Vec<String>,
    pub size_sol: f64,
    pub gross_sol: f64,
    pub expected_pnl_sol: f64,
    pub realized_pnl_sol: Option<f64>,
    pub tip_lamports: u64,
    pub cu_limit: u32,
    pub cu_price_micro_lamports: u64,
    pub cu_used: Option<u64>,
    pub sim_result: String,
    pub channel: String,
    pub sig_or_bundle_id: String,
    pub tx_signature: String,
    pub sent: bool,
    pub landed_slot: Option<u64>,
    pub success: bool,
    pub outcome: String,
    pub error_code: Option<String>,
    pub latencies_ms: CaptureLatenciesMs,
    pub competitor: Option<CompetitorCapture>,
}

pub fn next_opportunity_id(cycle_id: usize) -> String {
    let seq = OPP_SEQ.fetch_add(1, Ordering::Relaxed) + 1;
    format!("opp-{seq}-c{cycle_id}")
}

/// Extract a canonical numeric/symbolic error code (`"3005"`, `"6003"`, `"6036"`,
/// `"6018"`, `"ProgramFailedToComplete"`, etc.) from a simulation or confirmation error string.
pub fn extract_error_code(err: &str) -> String {
    if let Some(pos) = err.find("\"Custom\":") {
        let tail = &err[pos + 9..];
        let digits: String = tail.chars().take_while(|c| c.is_ascii_digit()).collect();
        if !digits.is_empty() {
            return digits;
        }
    }
    if let Some(pos) = err.find("Custom(") {
        let tail = &err[pos + 7..];
        let digits: String = tail.chars().take_while(|c| c.is_ascii_digit()).collect();
        if !digits.is_empty() {
            return digits;
        }
    }
    if err.contains("ProgramFailedToComplete") {
        return "ProgramFailedToComplete".to_string();
    }
    if err.contains("InsufficientFunds") {
        return "InsufficientFunds".to_string();
    }
    if err.contains("AccountNotInitialized") || err.contains("3012") {
        return "3012".to_string();
    }
    if err.contains("MinContextSlotNotReached") {
        return "MinContextSlotNotReached".to_string();
    }
    if err.contains("simulate rpc error (-32000)") || err.contains("ERPC_UPSTREAM_ERROR") {
        return "RPC_-32000".to_string();
    }
    err.chars().take(64).collect()
}

pub fn append_journal_entry(
    path: &str,
    file_lock: &Mutex<()>,
    entry: &CaptureJournalEntry,
) {
    if path.trim().is_empty() {
        return;
    }
    let Ok(line) = serde_json::to_string(entry) else {
        return;
    };
    let _g = file_lock.lock();
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(f, "{line}");
    }
}

/// Spawn an asynchronous off-hot-path competitor lookup on `primary_pool` for a lost
/// or non-landed opportunity, then write the enriched `CaptureJournalEntry` to disk.
pub fn spawn_competitor_lookup_and_append(
    path: String,
    file_lock: Arc<Mutex<()>>,
    mut entry: CaptureJournalEntry,
    http_client: reqwest::Client,
    rpc_url: String,
    known_tip_wallets: Vec<String>,
    own_payer: String,
    force_lookup: bool,
) {
    if path.trim().is_empty() {
        return;
    }
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    // Always inspect live sent TXs that failed to land; throttle `[SIM]`-only loss lookups
    // to at most 1 per 5s so observe-only bursts never exhaust RPC credits.
    let allow_rpc = if force_lookup {
        true
    } else {
        let prev = LAST_SIM_COMP_LOOKUP_MS.load(Ordering::Relaxed);
        now_ms.saturating_sub(prev) >= 5_000
            && LAST_SIM_COMP_LOOKUP_MS
                .compare_exchange(prev, now_ms, Ordering::AcqRel, Ordering::Relaxed)
                .is_ok()
    };
    let Some(primary_pool) = entry.pools.first().cloned().filter(|_| allow_rpc) else {
        append_journal_entry(&path, &file_lock, &entry);
        return;
    };

    tokio::spawn(async move {
        // Wait ~1.5s (~3-4 slots) so confirmed signatures & block metadata are indexed.
        tokio::time::sleep(std::time::Duration::from_millis(1_500)).await;
        entry.competitor = find_winning_competitor_tx(
            &http_client,
            &rpc_url,
            &primary_pool,
            entry.detect_slot,
            &entry.tx_signature,
            &own_payer,
            &known_tip_wallets,
        )
        .await;
        append_journal_entry(&path, &file_lock, &entry);
    });
}

async fn find_winning_competitor_tx(
    client: &reqwest::Client,
    rpc_url: &str,
    pool_address: &str,
    detect_slot: u64,
    our_sig: &str,
    own_payer: &str,
    known_tip_wallets: &[String],
) -> Option<CompetitorCapture> {
    let sigs_payload = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "getSignaturesForAddress",
        "params": [
            pool_address,
            { "limit": 12, "commitment": "confirmed" }
        ]
    });
    let resp = client.post(rpc_url).json(&sigs_payload).send().await.ok()?;
    let v: Value = resp.json().await.ok()?;
    let arr = v.get("result")?.as_array()?;

    // Pick the earliest successful transaction in `[detect_slot, detect_slot + 5]`
    // that is not our own signature.
    let mut best_sig_slot: Option<(String, u64)> = None;
    for item in arr.iter().rev() {
        if item.get("err").is_some_and(|e| !e.is_null()) {
            continue;
        }
        let slot = item.get("slot").and_then(|s| s.as_u64()).unwrap_or(0);
        let sig = item.get("signature").and_then(|s| s.as_str()).unwrap_or("");
        if sig.is_empty() || sig == our_sig {
            continue;
        }
        if detect_slot == 0 || (slot >= detect_slot.saturating_sub(1) && slot <= detect_slot + 6) {
            best_sig_slot = Some((sig.to_string(), slot));
            break;
        }
    }
    let (comp_sig, comp_slot) = best_sig_slot?;

    // Fetch competitor TX details (`fee` + tip transfer to Jito / BlockRazor tip accounts)
    let tx_payload = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "getTransaction",
        "params": [
            comp_sig,
            {
                "encoding": "json",
                "commitment": "confirmed",
                "maxSupportedTransactionVersion": 0
            }
        ]
    });
    let tx_resp = client.post(rpc_url).json(&tx_payload).send().await.ok()?;
    let tx_val: Value = tx_resp.json().await.ok()?;
    let res = tx_val.get("result").filter(|r| !r.is_null())?;
    let fee_lamports = res
        .pointer("/meta/fee")
        .and_then(|f| f.as_u64())
        .unwrap_or(0);

    // Collect static + ALT loaded account keys to identify fee payer & tip recipients
    let mut acct_keys: Vec<String> = res
        .pointer("/transaction/message/accountKeys")
        .and_then(|a| a.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| {
                    x.as_str()
                        .map(String::from)
                        .or_else(|| x.get("pubkey").and_then(|p| p.as_str()).map(String::from))
                })
                .collect()
        })
        .unwrap_or_default();
    if let Some(writable) = res
        .pointer("/meta/loadedAddresses/writable")
        .and_then(|a| a.as_array())
    {
        acct_keys.extend(writable.iter().filter_map(|x| x.as_str().map(String::from)));
    }
    if let Some(readonly) = res
        .pointer("/meta/loadedAddresses/readonly")
        .and_then(|a| a.as_array())
    {
        acct_keys.extend(readonly.iter().filter_map(|x| x.as_str().map(String::from)));
    }
    if acct_keys.first().is_some_and(|p| p == own_payer) {
        return None;
    }

    let pre_bals = res
        .pointer("/meta/preBalances")
        .and_then(|a| a.as_array());
    let post_bals = res
        .pointer("/meta/postBalances")
        .and_then(|a| a.as_array());
    let mut tip_lamports = 0u64;
    if let (Some(pre), Some(post)) = (pre_bals, post_bals) {
        for (idx, key) in acct_keys.iter().enumerate() {
            if known_tip_wallets.iter().any(|w| w == key) {
                let b0 = pre.get(idx).and_then(|x| x.as_u64()).unwrap_or(0);
                let b1 = post.get(idx).and_then(|x| x.as_u64()).unwrap_or(0);
                if b1 > b0 {
                    tip_lamports = tip_lamports.saturating_add(b1 - b0);
                }
            }
        }
    }

    // Query block signature list (`transactionDetails = "signatures"`) to get exact 0-based TX position in block
    let blk_payload = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "getBlock",
        "params": [
            comp_slot,
            {
                "encoding": "json",
                "transactionDetails": "signatures",
                "rewards": false,
                "maxSupportedTransactionVersion": 0,
                "commitment": "confirmed"
            }
        ]
    });
    let tx_index = match client.post(rpc_url).json(&blk_payload).send().await {
        Ok(r) => r
            .json::<Value>()
            .await
            .ok()
            .and_then(|bv| {
                bv.pointer("/result/signatures")?
                    .as_array()?
                    .iter()
                    .position(|s| s.as_str() == Some(comp_sig.as_str()))
            }),
        Err(_) => None,
    };

    Some(CompetitorCapture {
        pool_address: pool_address.to_string(),
        signature: comp_sig,
        slot: comp_slot,
        tx_index,
        fee_lamports,
        tip_lamports,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_error_code_parses_anchor_custom_and_builtin_errors() {
        assert_eq!(
            extract_error_code(r#"simulated revert: {"InstructionError":[6,{"Custom":6003}]}"#),
            "6003"
        );
        assert_eq!(
            extract_error_code(r#"simulated revert: {"InstructionError":[8,{"Custom":6036}]}"#),
            "6036"
        );
        assert_eq!(
            extract_error_code(r#"simulated revert: {"InstructionError":[6,{"Custom":3005}]}"#),
            "3005"
        );
        assert_eq!(
            extract_error_code("InstructionError(5, Custom(6018))"),
            "6018"
        );
        assert_eq!(
            extract_error_code(r#"{"InstructionError":[8,"ProgramFailedToComplete"]}"#),
            "ProgramFailedToComplete"
        );
    }
}
