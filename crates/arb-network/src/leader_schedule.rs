//! Local Jito slot leader schedule tracker (`getSlotLeaders` + Jito validators).
//!
//! Enables O(1) lock-free checks (`is_jito_leader_window`) on the hot dispatch path
//! so direct Jito bundle submissions are skipped during non-Jito validator windows,
//! preventing wasted HTTP/rate-limit slots while always failing open when stale or empty.

use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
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
    rtt_us_by_identity: ArcSwap<HashMap<String, u64>>,
}

impl LeaderScheduleTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn update(&self, snapshot: LeaderScheduleSnapshot) {
        self.inner.store(Arc::new(snapshot));
    }

    pub fn update_leader_rtts(&self, rtts: HashMap<String, u64>) {
        self.rtt_us_by_identity.store(Arc::new(rtts));
    }

    #[inline]
    pub fn leader_rtt_us(&self, identity: &str) -> Option<u64> {
        self.rtt_us_by_identity.load().get(identity).copied()
    }

    /// Merge ERPC `getLeaderSlots` latencies into the RTT map. Only records whose probe
    /// replied carry a latency; the others leave any existing TCP probe untouched.
    /// Returns the number of identities updated.
    pub fn apply_erpc_leader_slots(&self, records: &[ErpcLeaderSlot]) -> usize {
        let measured: HashMap<&str, u64> = records
            .iter()
            .filter_map(|r| r.rtt_us.map(|us| (r.identity.as_str(), us)))
            .collect();
        if measured.is_empty() {
            return 0;
        }
        let mut merged = (*self.rtt_us_by_identity.load_full()).clone();
        for (identity, us) in &measured {
            merged.insert((*identity).to_string(), *us);
        }
        if merged.len() > 2_048 {
            let upcoming: HashSet<&str> = records.iter().map(|r| r.identity.as_str()).collect();
            merged.retain(|k, _| upcoming.contains(k.as_str()));
        }
        self.update_leader_rtts(merged);
        measured.len()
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

    #[inline]
    pub fn is_jito_arrival_slot(
        &self,
        slot: u64,
        slot_elapsed_ms: u64,
        slot_budget_ms: u64,
    ) -> Option<bool> {
        let cutoff_ms = slot_budget_ms.saturating_sub(55);
        let (target_slot, lookahead) = if slot_elapsed_ms >= cutoff_ms {
            (slot.saturating_add(1), 0)
        } else if slot_elapsed_ms >= 180 {
            (slot, 1)
        } else {
            (slot, 0)
        };
        self.is_jito_leader_window(target_slot, lookahead)
    }

    #[inline]
    pub fn arrival_leader_br_ev_k(
        &self,
        slot: u64,
        slot_elapsed_ms: u64,
        slot_budget_ms: u64,
        is_shred: bool,
    ) -> Option<u64> {
        let default_k = if is_shred { 2 } else { 3 };
        let snap = self.inner.load();
        if slot < snap.start_slot || snap.slot_leaders.is_empty() {
            return Some(default_k);
        }
        let handoff_imminent =
            (slot % 4 == 3) && slot_elapsed_ms >= slot_budget_ms.saturating_sub(120);
        let check_slot = if handoff_imminent || slot_elapsed_ms >= slot_budget_ms.saturating_sub(55)
        {
            slot.saturating_add(1)
        } else {
            slot
        };
        let idx = (check_slot - snap.start_slot) as usize;
        let Some(leader) = snap.slot_leaders.get(idx) else {
            return Some(default_k);
        };
        let rtts = self.rtt_us_by_identity.load();
        match rtts.get(leader).copied() {
            Some(rtt_us) if rtt_us <= 38_000 => Some(default_k),
            Some(rtt_us) if rtt_us <= 95_000 => {
                if is_shred && !handoff_imminent && slot_elapsed_ms <= 140 {
                    Some(4)
                } else {
                    None
                }
            }
            Some(_) => None,
            None => Some(default_k),
        }
    }
}

/// One ERPC `getLeaderSlots` record reduced to what dispatch gating needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErpcLeaderSlot {
    pub slot: u64,
    pub identity: String,
    /// Latency from the chosen ERPC observation region, `None` when unknown
    /// (`icmpReplied = false`, region absent, or a non-finite / negative `ms`).
    pub rtt_us: Option<u64>,
}

/// Parse an ERPC `getLeaderSlots` JSON-RPC response (`result.data[]`, `slot` as string).
pub fn parse_erpc_leader_slots(val: &serde_json::Value, region: &str) -> Vec<ErpcLeaderSlot> {
    let Some(data) = val
        .get("result")
        .and_then(|r| r.get("data"))
        .and_then(serde_json::Value::as_array)
    else {
        return Vec::new();
    };
    data.iter()
        .filter_map(|rec| {
            let identity = rec.get("identity")?.as_str()?.trim();
            if identity.is_empty() {
                return None;
            }
            let slot_val = rec.get("slot")?;
            let slot = match slot_val.as_str() {
                Some(s) => s.trim().parse::<u64>().ok()?,
                None => slot_val.as_u64()?,
            };
            let rtt_us = rec
                .get("pingToLeaders")
                .and_then(serde_json::Value::as_array)
                .and_then(|pings| {
                    pings.iter().find(|p| {
                        p.get("region")
                            .and_then(serde_json::Value::as_str)
                            .is_some_and(|r| r.eq_ignore_ascii_case(region))
                    })
                })
                .filter(|p| {
                    p.get("icmpReplied").and_then(serde_json::Value::as_bool) == Some(true)
                })
                .and_then(|p| p.get("ms").and_then(serde_json::Value::as_f64))
                .filter(|ms| ms.is_finite() && *ms >= 0.0 && *ms < 10_000.0)
                .map(|ms| (ms * 1_000.0).round() as u64);
            Some(ErpcLeaderSlot {
                slot,
                identity: identity.to_string(),
                rtt_us,
            })
        })
        .collect()
}

/// Background poller feeding ERPC `getLeaderSlots` latencies (measured from `region`) into
/// the tracker. Starts from the tracker's current schedule and fails open on any error.
pub async fn run_erpc_leader_slots_poller(
    rpc_url: String,
    region: String,
    refresh_secs: u64,
    tracker: Arc<LeaderScheduleTracker>,
    mut shutdown: watch::Receiver<bool>,
) {
    let Ok(client) = reqwest::Client::builder().timeout(Duration::from_secs(4)).build() else {
        tracing::warn!("getLeaderSlots poller failed building HTTP client");
        return;
    };
    let mut interval = tokio::time::interval(Duration::from_secs(refresh_secs.max(5)));
    loop {
        tokio::select! {
            _ = shutdown.changed() => {
                if *shutdown.borrow() {
                    return;
                }
            }
            _ = interval.tick() => {
                let start_slot = tracker.snapshot().start_slot;
                if start_slot == 0 {
                    continue;
                }
                let body = json!({
                    "jsonrpc": "2.0",
                    "id": 1,
                    "method": "getLeaderSlots",
                    "params": [start_slot]
                });
                let resp = match client.post(&rpc_url).json(&body).send().await {
                    Ok(r) => r.json::<serde_json::Value>().await,
                    Err(e) => Err(e),
                };
                match resp {
                    Ok(val) => {
                        let recs = parse_erpc_leader_slots(&val, &region);
                        let updated = tracker.apply_erpc_leader_slots(&recs);
                        tracing::debug!(records = recs.len(), updated, "getLeaderSlots refreshed");
                    }
                    Err(e) => {
                        tracing::warn!(
                            "getLeaderSlots poll failed: {}",
                            arb_config::redact_url(&e.to_string())
                        );
                    }
                }
            }
        }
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
    let mut last_rtt_refresh: Option<Instant> = None;
    let mut interval = tokio::time::interval(Duration::from_millis(800));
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
        if let Ok((start_slot, leaders)) = fetch_slot_leaders(&client, &rpc_url, 256).await {
            if !leaders.is_empty() {
                let uniq_leaders: HashSet<String> = leaders.iter().cloned().collect();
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
                let need_rtt = last_rtt_refresh
                    .map(|t| t.elapsed() >= Duration::from_secs(60))
                    .unwrap_or(true);
                if need_rtt {
                    last_rtt_refresh = Some(Instant::now());
                    let cl_rtt = client.clone();
                    let url_rtt = rpc_url.clone();
                    let tr_rtt = Arc::clone(&tracker);
                    tokio::spawn(async move {
                        if let Ok(new_rtts) =
                            probe_upcoming_leader_rtts_us(&cl_rtt, &url_rtt, &uniq_leaders).await
                        {
                            if !new_rtts.is_empty() {
                                let mut merged = (*tr_rtt.rtt_us_by_identity.load_full()).clone();
                                merged.extend(new_rtts);
                                if merged.len() > 2_048 {
                                    merged.retain(|k, _| uniq_leaders.contains(k));
                                }
                                tr_rtt.update_leader_rtts(merged);
                            }
                        }
                    });
                }
            }
        }
    }
}

async fn probe_upcoming_leader_rtts_us(
    client: &reqwest::Client,
    rpc_url: &str,
    target_identities: &HashSet<String>,
) -> std::result::Result<HashMap<String, u64>, String> {
    if target_identities.is_empty() {
        return Ok(HashMap::new());
    }
    let body = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "getClusterNodes"
    });
    let val: serde_json::Value = client
        .post(rpc_url)
        .json(&body)
        .send()
        .await
        .map_err(|e| e.to_string())?
        .error_for_status()
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;
    let Some(nodes) = val.get("result").and_then(|r| r.as_array()) else {
        return Ok(HashMap::new());
    };
    let mut handles = Vec::new();
    for node in nodes {
        let Some(pk) = node.get("pubkey").and_then(|v| v.as_str()) else {
            continue;
        };
        if !target_identities.contains(pk) {
            continue;
        }
        let addr_opt = ["rpc", "gossip", "tvu", "tpu"]
            .iter()
            .filter_map(|k| node.get(*k).and_then(|v| v.as_str()))
            .find_map(|s| s.parse::<SocketAddr>().ok());
        if let Some(addr) = addr_opt {
            let pk_owned = pk.to_string();
            handles.push(tokio::spawn(async move {
                let t0 = Instant::now();
                match tokio::time::timeout(
                    Duration::from_millis(110),
                    tokio::net::TcpStream::connect(addr),
                )
                .await
                {
                    Ok(Ok(_)) => Some((pk_owned, t0.elapsed().as_micros() as u64)),
                    Ok(Err(e))
                        if e.kind() == std::io::ErrorKind::ConnectionRefused
                            && t0.elapsed() >= Duration::from_micros(300) =>
                    {
                        Some((pk_owned, t0.elapsed().as_micros() as u64))
                    }
                    _ => None,
                }
            }));
            if handles.len() >= 48 {
                break;
            }
        }
    }
    let mut out = HashMap::with_capacity(handles.len());
    for h in handles {
        if let Ok(Some((pk, rtt_us))) = h.await {
            out.insert(pk, rtt_us);
        }
    }
    Ok(out)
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

    #[test]
    fn v36_arrival_slot_and_rtt_ev_k_gating() {
        let tracker = LeaderScheduleTracker::new();
        let mut jito = HashSet::new();
        jito.insert("JitoEU".to_string());
        tracker.update(LeaderScheduleSnapshot {
            start_slot: 200,
            slot_leaders: vec![
                "NonJitoEU".to_string(), // 200 (% 4 == 0)
                "JitoEU".to_string(),    // 201 (% 4 == 1)
                "MidUS".to_string(),     // 202 (% 4 == 2)
                "FarAPAC".to_string(),   // 203 (% 4 == 3, handoff slot)
                "JitoEU".to_string(),    // 204 (% 4 == 0)
            ],
            jito_identities: jito,
            updated_at_ms: 1,
        });
        let mut rtts = HashMap::new();
        rtts.insert("NonJitoEU".to_string(), 12_000); // 12 ms EU
        rtts.insert("JitoEU".to_string(), 15_000);    // 15 ms EU
        rtts.insert("MidUS".to_string(), 75_000);     // 75 ms US East
        rtts.insert("FarAPAC".to_string(), 180_000);  // 180 ms APAC
        tracker.update_leader_rtts(rtts);

        // PoH arrival window: <180ms checks slot only; 180..345ms checks [slot, slot+1]; >=345ms checks slot+1 only.
        assert_eq!(tracker.is_jito_arrival_slot(200, 100, 400), Some(false));
        assert_eq!(tracker.is_jito_arrival_slot(200, 200, 400), Some(true));
        assert_eq!(tracker.is_jito_arrival_slot(200, 350, 400), Some(true));
        assert_eq!(tracker.is_jito_arrival_slot(201, 350, 400), Some(false));

        // RTT-based BlockRazor EV k gating:
        assert_eq!(tracker.arrival_leader_br_ev_k(200, 80, 400, true), Some(2));
        assert_eq!(tracker.arrival_leader_br_ev_k(200, 80, 400, false), Some(3));
        // Mid-RTT (75 ms): allowed only on early Shred (<=140ms, no handoff) with strict k=4
        assert_eq!(tracker.arrival_leader_br_ev_k(202, 100, 400, true), Some(4));
        assert_eq!(tracker.arrival_leader_br_ev_k(202, 160, 400, true), None);
        assert_eq!(tracker.arrival_leader_br_ev_k(202, 100, 400, false), None);
        // Far leader (>95 ms): blocked on current slot, but on handoff (slot 203 >= 280ms) checks slot 204 (JitoEU 15ms)
        assert_eq!(tracker.arrival_leader_br_ev_k(203, 100, 400, true), None);
        assert_eq!(tracker.arrival_leader_br_ev_k(203, 300, 400, true), Some(2));
    }
    fn erpc_leader_slots_fixture() -> serde_json::Value {
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "result": {
                "total": 4,
                "data": [
                    { "identity": "Replied", "slot": "436946064", "pingToLeaders": [
                        { "region": "london", "ms": 10.978, "icmpReplied": true },
                        { "region": "frankfurt", "ms": 18.438, "icmpReplied": true }
                    ]},
                    { "identity": "IcmpBlocked", "slot": "436946065", "pingToLeaders": [
                        { "region": "frankfurt", "ms": 9999.0, "icmpReplied": false }
                    ]},
                    { "identity": "NumericSlot", "slot": 436946066u64, "pingToLeaders": [
                        { "region": "frankfurt", "ms": 0.412, "icmpReplied": true }
                    ]},
                    { "identity": "NoFrankfurt", "slot": "436946067", "pingToLeaders": [
                        { "region": "tokyo", "ms": 212.499, "icmpReplied": true }
                    ]},
                    { "identity": "BadSlot", "slot": "not-a-slot", "pingToLeaders": [] },
                    { "identity": "", "slot": "436946068", "pingToLeaders": [] },
                    { "identity": "NegativeMs", "slot": "436946069", "pingToLeaders": [
                        { "region": "frankfurt", "ms": -1.0, "icmpReplied": true }
                    ]}
                ]
            }
        })
    }

    #[test]
    fn v37_parse_erpc_leader_slots_reads_string_slots_and_guards_icmp_replied() {
        let recs = parse_erpc_leader_slots(&erpc_leader_slots_fixture(), "frankfurt");
        let by_id: HashMap<&str, &ErpcLeaderSlot> =
            recs.iter().map(|r| (r.identity.as_str(), r)).collect();
        assert_eq!(recs.len(), 5, "malformed slot / empty identity rows are dropped");
        assert_eq!(by_id["Replied"].slot, 436_946_064);
        assert_eq!(by_id["Replied"].rtt_us, Some(18_438), "Frankfurt probe, not London");
        // `icmpReplied = false` => `ms` is a sentinel: latency unknown, never "far".
        assert_eq!(by_id["IcmpBlocked"].rtt_us, None);
        assert_eq!(by_id["NumericSlot"].slot, 436_946_066);
        assert_eq!(by_id["NumericSlot"].rtt_us, Some(412));
        assert_eq!(by_id["NoFrankfurt"].rtt_us, None);
        assert_eq!(by_id["NegativeMs"].rtt_us, None);
        assert!(parse_erpc_leader_slots(&json!({"error": {"code": -32601}}), "frankfurt").is_empty());
    }

    #[test]
    fn v37_erpc_rtts_override_tcp_probe_only_when_icmp_replied() {
        let tracker = LeaderScheduleTracker::new();
        let mut tcp = HashMap::new();
        tcp.insert("Replied".to_string(), 75_000u64);
        tcp.insert("IcmpBlocked".to_string(), 12_000u64);
        tracker.update_leader_rtts(tcp);

        let recs = parse_erpc_leader_slots(&erpc_leader_slots_fixture(), "frankfurt");
        assert_eq!(tracker.apply_erpc_leader_slots(&recs), 2);

        assert_eq!(tracker.leader_rtt_us("Replied"), Some(18_438));
        // ICMP blocked: the existing TCP probe stays authoritative.
        assert_eq!(tracker.leader_rtt_us("IcmpBlocked"), Some(12_000));
        assert_eq!(tracker.leader_rtt_us("NumericSlot"), Some(412));
        // Unknown latency stays unknown (EV gating then uses its default k, never a block).
        assert_eq!(tracker.leader_rtt_us("NoFrankfurt"), None);

        tracker.update(LeaderScheduleSnapshot {
            start_slot: 436_946_064,
            slot_leaders: vec!["Replied".into(), "IcmpBlocked".into(), "NumericSlot".into(), "NoFrankfurt".into()],
            jito_identities: HashSet::new(),
            updated_at_ms: 1,
        });
        assert_eq!(tracker.arrival_leader_br_ev_k(436_946_064, 80, 400, true), Some(2));
        assert_eq!(tracker.arrival_leader_br_ev_k(436_946_067, 80, 400, true), Some(2));
    }
}
