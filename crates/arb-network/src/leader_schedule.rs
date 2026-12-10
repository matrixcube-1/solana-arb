//! Local Jito slot leader schedule tracker (`getSlotLeaders` + Jito validators).
//!
//! Enables O(1) lock-free checks (`is_jito_leader_window`) on the hot dispatch path
//! so direct Jito bundle submissions are skipped during non-Jito validator windows,
//! preventing wasted HTTP/rate-limit slots while always failing open when stale or empty.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use arc_swap::ArcSwap;
use serde_json::json;
use tokio::sync::watch;

/// Default Jito Kobe mainnet validators endpoint.
pub const DEFAULT_JITO_VALIDATORS_URL: &str =
    "https://kobe.mainnet.jito.network/api/v1/validators";

/// Immutable snapshot of upcoming Solana slot leaders and active Jito identities.
#[derive(Debug, Clone, Default)]
pub struct LeaderScheduleSnapshot {
    pub start_slot: u64,
    pub slot_leaders: Vec<String>,
    pub jito_identities: HashSet<String>,
    pub updated_at_ms: u64,
}

/// Lock-free hot-path tracker for upcoming Jito leader slots.
#[derive(Debug, Default)]
pub struct LeaderScheduleTracker {
    inner: ArcSwap<LeaderScheduleSnapshot>,
}

impl LeaderScheduleTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn update(&self, snapshot: LeaderScheduleSnapshot) {
        self.inner.store(Arc::new(snapshot));
    }

    pub fn snapshot(&self) -> Arc<LeaderScheduleSnapshot> {
        self.inner.load_full()
    }

    /// Check whether `slot ..= slot + lookahead_slots` contains at least one active
    /// Jito validator leader.
    ///
    /// Returns:
    /// - `Some(true)`: at least one slot in `[slot, slot + lookahead_slots]` is a Jito leader.
    /// - `Some(false)`: the entire lookahead window is covered by the cached schedule and NONE
    ///   of its leaders are in `jito_identities`.
    /// - `None`: cache is empty or does not cover the full window (caller MUST fail-open).
    #[inline]
    pub fn is_jito_leader_window(&self, slot: u64, lookahead_slots: u64) -> Option<bool> {
        let snap = self.inner.load();
        if snap.slot_leaders.is_empty() || snap.jito_identities.is_empty() {
            return None;
        }
        if slot < snap.start_slot {
            return None;
        }
        let base_idx = (slot - snap.start_slot) as usize;
        let end_idx = base_idx.checked_add(lookahead_slots as usize)?;
        if end_idx >= snap.slot_leaders.len() {
            return None;
        }
        for idx in base_idx..=end_idx {
            if let Some(leader) = snap.slot_leaders.get(idx) {
                if snap.jito_identities.contains(leader) {
                    return Some(true);
                }
            }
        }
        Some(false)
    }
}

/// Background poller refreshing Jito validator identities (~60s) and `getSlotLeaders` (~2s).
pub async fn run_leader_schedule_poller(
    rpc_url: String,
    jito_validators_url: String,
    tracker: Arc<LeaderScheduleTracker>,
    mut shutdown: watch::Receiver<bool>,
) {
    let client = match reqwest::Client::builder()
        .timeout(Duration::from_secs(4))
        .build()
    {
        Ok(c) => c,
        Err(e) => {
            tracing::warn!(error = %e, "LeaderSchedule poller failed building HTTP client");
            return;
        }
    };

    let mut cached_jito_ids: HashSet<String> = HashSet::new();
    let mut last_jito_refresh: Option<Instant> = None;
    let mut interval = tokio::time::interval(Duration::from_secs(2));
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    loop {
        tokio::select! {
            _ = interval.tick() => {}
            _ = shutdown.changed() => {
                if *shutdown.borrow() {
                    break;
                }
            }
        }
        if *shutdown.borrow() {
            break;
        }

        let need_jito = cached_jito_ids.is_empty()
            || last_jito_refresh
                .map(|t| t.elapsed() >= Duration::from_secs(60))
                .unwrap_or(true);
        if need_jito && !jito_validators_url.trim().is_empty() {
            match fetch_jito_validators(&client, &jito_validators_url).await {
                Ok(ids) if !ids.is_empty() => {
                    tracing::debug!(count = ids.len(), "Refreshed Jito validator identities");
                    cached_jito_ids = ids;
                    last_jito_refresh = Some(Instant::now());
                }
                Ok(_) => {
                    tracing::debug!("Jito validators response yielded 0 active identities");
                }
                Err(e) => {
                    tracing::debug!(error = %e, "Failed refreshing Jito validator list");
                }
            }
        }

        if rpc_url.trim().is_empty() {
            continue;
        }
        if let Ok((start_slot, leaders)) = fetch_slot_leaders(&client, &rpc_url, 128).await {
            if !leaders.is_empty() {
                let now_ms = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0);
                tracker.update(LeaderScheduleSnapshot {
                    start_slot,
                    slot_leaders: leaders,
                    jito_identities: cached_jito_ids.clone(),
                    updated_at_ms: now_ms,
                });
            }
        }
    }
}

async fn fetch_jito_validators(
    client: &reqwest::Client,
    url: &str,
) -> std::result::Result<HashSet<String>, String> {
    let val: serde_json::Value = client
        .get(url)
        .send()
        .await
        .map_err(|e| e.to_string())?
        .error_for_status()
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;
    Ok(parse_jito_validators_json(&val))
}

/// Parse Jito validators JSON (handles `{ "validators": [...] }` or `[...]`).
pub fn parse_jito_validators_json(val: &serde_json::Value) -> HashSet<String> {
    let arr = val
        .get("validators")
        .and_then(|v| v.as_array())
        .or_else(|| val.as_array());
    let mut out = HashSet::new();
    let Some(items) = arr else {
        return out;
    };
    for item in items {
        let is_jito = item
            .get("running_jito")
            .and_then(|b| b.as_bool())
            .unwrap_or(true);
        if !is_jito {
            continue;
        }
        if let Some(id) = item
            .get("identity_account")
            .or_else(|| item.get("node_pubkey"))
            .or_else(|| item.get("identity"))
            .or_else(|| item.get("pubkey"))
            .and_then(|s| s.as_str())
        {
            if !id.is_empty() {
                out.insert(id.to_string());
            }
        }
    }
    out
}

async fn fetch_slot_leaders(
    client: &reqwest::Client,
    rpc_url: &str,
    limit: u64,
) -> std::result::Result<(u64, Vec<String>), String> {
    let slot_req = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "getSlot",
        "params": [{ "commitment": "processed" }]
    });
    let slot_resp: serde_json::Value = client
        .post(rpc_url)
        .json(&slot_req)
        .send()
        .await
        .map_err(|e| e.to_string())?
        .error_for_status()
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;
    let slot = slot_resp
        .get("result")
        .and_then(|v| v.as_u64())
        .ok_or_else(|| "missing getSlot result".to_string())?;

    let leaders_req = json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": "getSlotLeaders",
        "params": [slot, limit]
    });
    let leaders_resp: serde_json::Value = client
        .post(rpc_url)
        .json(&leaders_req)
        .send()
        .await
        .map_err(|e| e.to_string())?
        .error_for_status()
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;
    let arr = leaders_resp
        .get("result")
        .and_then(|v| v.as_array())
        .ok_or_else(|| "missing getSlotLeaders result".to_string())?;
    let leaders = arr
        .iter()
        .filter_map(|v| v.as_str().map(str::to_string))
        .collect::<Vec<_>>();
    Ok((slot, leaders))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracker_detects_jito_window_and_fails_open_when_empty_or_out_of_range() {
        let tracker = LeaderScheduleTracker::new();
        assert_eq!(tracker.is_jito_leader_window(500, 2), None);

        let mut jito = HashSet::new();
        jito.insert("JitoLeaderA".to_string());
        tracker.update(LeaderScheduleSnapshot {
            start_slot: 100,
            slot_leaders: vec![
                "NonJito1".to_string(),   // 100
                "NonJito2".to_string(),   // 101
                "NonJito3".to_string(),   // 102
                "JitoLeaderA".to_string(), // 103
                "NonJito4".to_string(),   // 104
            ],
            jito_identities: jito,
            updated_at_ms: 1,
        });

        // Window 100..=102 => all NonJito => Some(false)
        assert_eq!(tracker.is_jito_leader_window(100, 2), Some(false));
        // Window 101..=103 => includes 103 (JitoLeaderA) => Some(true)
        assert_eq!(tracker.is_jito_leader_window(101, 2), Some(true));
        // Window 103..=105 extends beyond cached 104 => None (fail-open)
        assert_eq!(tracker.is_jito_leader_window(103, 2), None);
        // Past slot < start_slot => None (fail-open)
        assert_eq!(tracker.is_jito_leader_window(99, 2), None);
    }

    #[test]
    fn parses_kobe_validators_json_filtering_running_jito() {
        let payload = serde_json::json!({
            "validators": [
                { "identity_account": "ValJito1", "running_jito": true },
                { "identity_account": "ValPlain", "running_jito": false },
                { "vote_account": "VoteOnly" }
            ]
        });
        let ids = parse_jito_validators_json(&payload);
        assert!(ids.contains("ValJito1"));
        assert!(!ids.contains("ValPlain"));
        assert_eq!(ids.len(), 1);
    }
}
