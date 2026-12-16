//! Local Jito slot leader schedule tracker (`getSlotLeaders` + Jito validators).
//!
//! Enables O(1) lock-free checks (`is_jito_leader_window`) on the hot dispatch path
//! so direct Jito bundle submissions are skipped during non-Jito validator windows,
//! preventing wasted HTTP/rate-limit slots while always failing open when stale or empty.

use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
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

/// Geographic fallback tier inferred from `getLeaderSlots.leaderRegion` ONLY when
/// ICMP did not reply (`rtt_us == None`) and no TCP probe RTT is available.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeaderGeoFallback {
    /// Same metro/continent as the observation region (e.g. Europe for Frankfurt).
    Local,
    /// Intermediate trans-Atlantic / medium-latency region (e.g. US-East from Frankfurt).
    Mid,
    /// Distant intercontinental region (e.g. APAC / US-West from Frankfurt).
    Far,
}

/// Lock-free hot-path tracker for upcoming Jito leader slots.
#[derive(Debug, Default)]
pub struct LeaderScheduleTracker {
    inner: ArcSwap<LeaderScheduleSnapshot>,
    rtt_us_by_identity: ArcSwap<HashMap<String, u64>>,
    geo_fallback_by_identity: ArcSwap<HashMap<String, LeaderGeoFallback>>,
    live_slot_hint: AtomicU64,
}

impl LeaderScheduleTracker {
    pub fn new() -> Self {
        Self::default()
    }

    #[inline]
    pub fn observe_slot(&self, slot: u64) {
        if slot > 0 {
            self.live_slot_hint.fetch_max(slot, Ordering::Relaxed);
        }
    }

    #[inline]
    pub fn live_slot(&self) -> u64 {
        self.live_slot_hint.load(Ordering::Relaxed)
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

    #[inline]
    pub fn leader_geo_fallback(&self, identity: &str) -> Option<LeaderGeoFallback> {
        self.geo_fallback_by_identity.load().get(identity).copied()
    }

    /// Merge ERPC `getLeaderSlots` latencies and non-ICMP `leaderRegion` fallbacks into the tracker.
    /// Measured ICMP RTTs (`rtt_us.is_some()`) always supersede `geo_fallback` and any prior TCP probe.
    /// Returns the number of identities whose measured RTT was updated.
    pub fn apply_erpc_leader_slots(&self, records: &[ErpcLeaderSlot]) -> usize {
        let measured: HashMap<&str, u64> = records
            .iter()
            .filter_map(|r| r.rtt_us.map(|us| (r.identity.as_str(), us)))
            .collect();
        let has_geo_updates = records
            .iter()
            .any(|r| r.rtt_us.is_some() || r.geo_fallback.is_some());
        if has_geo_updates {
            let mut merged_geo = (*self.geo_fallback_by_identity.load_full()).clone();
            for r in records {
                if r.rtt_us.is_some() {
                    merged_geo.remove(r.identity.as_str());
                } else if let Some(geo) = r.geo_fallback {
                    merged_geo.insert(r.identity.clone(), geo);
                }
            }
            if merged_geo.len() > 2_048 {
                let upcoming: HashSet<&str> = records.iter().map(|r| r.identity.as_str()).collect();
                merged_geo.retain(|k, _| upcoming.contains(k.as_str()));
            }
            self.geo_fallback_by_identity.store(Arc::new(merged_geo));
        }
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

    /// Populate `LeaderScheduleSnapshot` from ERPC `getLeaderSlots` records when
    /// `getSlotLeaders` polling is disabled or stale (`>= max_age_ms`).
    pub fn apply_erpc_schedule_if_stale(
        &self,
        records: &[ErpcLeaderSlot],
        jito_identities: &HashSet<String>,
        now_ms: u64,
        max_age_ms: u64,
    ) -> bool {
        if records.is_empty() {
            return false;
        }
        let snap = self.inner.load();
        let is_stale = snap.slot_leaders.is_empty()
            || snap.updated_at_ms == 0
            || now_ms.saturating_sub(snap.updated_at_ms) >= max_age_ms;
        if !is_stale {
            return false;
        }
        let Some(min_slot) = records.iter().map(|r| r.slot).min() else {
            return false;
        };
        let Some(max_slot) = records.iter().map(|r| r.slot).max() else {
            return false;
        };
        let span = max_slot.saturating_sub(min_slot);
        if span > 1_024 {
            return false;
        }
        let mut slot_leaders = vec![String::new(); (span + 1) as usize];
        for r in records {
            if let Some(slot_entry) = slot_leaders.get_mut((r.slot - min_slot) as usize) {
                *slot_entry = r.identity.clone();
            }
        }
        let merged_jito = if !jito_identities.is_empty() {
            jito_identities.clone()
        } else {
            snap.jito_identities.clone()
        };
        self.update(LeaderScheduleSnapshot {
            start_slot: min_slot,
            slot_leaders,
            jito_identities: merged_jito,
            updated_at_ms: now_ms,
        });
        true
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
        let mut has_unknown = false;
        for idx in base_idx..=end_idx {
            let Some(leader) = snap.slot_leaders.get(idx) else {
                has_unknown = true;
                continue;
            };
            if leader.is_empty() {
                has_unknown = true;
                continue;
            }
            if snap.jito_identities.contains(leader) {
                return Some(true);
            }
        }
        if has_unknown {
            None
        } else {
            Some(false)
        }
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
        let Some(leader) = snap.slot_leaders.get(idx).filter(|l| !l.is_empty()) else {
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
            None => {
                let geos = self.geo_fallback_by_identity.load();
                match geos.get(leader).copied() {
                    Some(LeaderGeoFallback::Local) | None => Some(default_k),
                    Some(LeaderGeoFallback::Mid) => {
                        if is_shred && !handoff_imminent && slot_elapsed_ms <= 140 {
                            Some(4)
                        } else {
                            None
                        }
                    }
                    Some(LeaderGeoFallback::Far) => None,
                }
            }
        }
    }

    /// Dedicated arrival-slot leader EV multiplier & geo/RTT eligibility for ERPC SWQoS QUIC (`50 RPS`).
    ///
    /// Unlike BlockRazor (EU-only on Geyser), ERPC SWQoS QUIC also serves Mid US-East leaders on
    /// both ShredStream (`<= 180 ms`) and Geyser (`<= 220 ms`), plus early Far ShredStream (`<= 120 ms`).
    #[inline]
    pub fn arrival_leader_swqos_ev_k(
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
        let target_elapsed_ms = if check_slot > slot { 0 } else { slot_elapsed_ms };
        let idx = (check_slot - snap.start_slot) as usize;
        let Some(leader) = snap.slot_leaders.get(idx).filter(|l| !l.is_empty()) else {
            return Some(default_k);
        };
        let rtts = self.rtt_us_by_identity.load();
        match rtts.get(leader).copied() {
            Some(rtt_us) if rtt_us <= 38_000 => Some(default_k),
            Some(rtt_us) if rtt_us <= 95_000 => {
                let max_ms = if is_shred { 180 } else { 220 };
                if target_elapsed_ms <= max_ms {
                    Some(if is_shred { 4 } else { 5 })
                } else {
                    None
                }
            }
            Some(_) => {
                if is_shred && target_elapsed_ms <= 120 {
                    Some(6)
                } else {
                    None
                }
            }
            None => {
                let geos = self.geo_fallback_by_identity.load();
                match geos.get(leader).copied() {
                    Some(LeaderGeoFallback::Local) | None => Some(default_k),
                    Some(LeaderGeoFallback::Mid) => {
                        let max_ms = if is_shred { 180 } else { 220 };
                        if target_elapsed_ms <= max_ms {
                            Some(if is_shred { 4 } else { 5 })
                        } else {
                            None
                        }
                    }
                    Some(LeaderGeoFallback::Far) => {
                        if is_shred && target_elapsed_ms <= 120 {
                            Some(6)
                        } else {
                            None
                        }
                    }
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MacroZone {
    Europe,
    UsEast,
    UsWest,
    Apac,
    OtherFar,
}

fn classify_macro_zone(raw: &str) -> Option<MacroZone> {
    let s = raw.trim().to_ascii_lowercase();
    if s.is_empty() {
        return None;
    }
    if s == "eu"
        || s.starts_with("eu-")
        || s.starts_with("eu_")
        || s.starts_with("europe")
        || s.starts_with("europe/")
        || s.starts_with("frankfurt")
        || s.starts_with("amsterdam")
        || s.starts_with("london")
        || s.starts_with("zurich")
        || s.starts_with("paris")
        || s.starts_with("helsinki")
        || matches!(
            s.as_str(),
            "dublin"
                | "stockholm"
                | "falkenstein"
                | "nuremberg"
                | "hesse"
                | "hessen"
                | "bavaria"
                | "north holland"
                | "germany"
                | "netherlands"
                | "united kingdom"
                | "uk"
                | "great britain"
                | "france"
                | "finland"
                | "sweden"
                | "norway"
                | "denmark"
                | "switzerland"
                | "poland"
                | "austria"
                | "ireland"
                | "italy"
                | "spain"
                | "portugal"
                | "belgium"
                | "luxembourg"
                | "warsaw"
                | "milan"
                | "madrid"
                | "bucharest"
                | "sofia"
                | "prague"
                | "vienna"
                | "vilnius"
                | "riga"
                | "tallinn"
                | "fra"
                | "ams"
                | "lon"
        )
        || s.contains("europe")
    {
        return Some(MacroZone::Europe);
    }
    if s.starts_with("us-west")
        || s.starts_with("us_west")
        || s.starts_with("america/los_angeles")
        || s.starts_with("america/denver")
        || s.starts_with("america/phoenix")
        || s.starts_with("america/vancouver")
        || matches!(
            s.as_str(),
            "california"
                | "los angeles"
                | "san jose"
                | "san francisco"
                | "silicon valley"
                | "oregon"
                | "seattle"
                | "washington"
                | "slc"
                | "salt lake"
                | "salt lake city"
                | "utah"
                | "nevada"
                | "las vegas"
                | "arizona"
                | "phoenix"
        )
        || s.contains("us-west")
        || s.contains("us west")
    {
        return Some(MacroZone::UsWest);
    }
    if s.starts_with("apac")
        || s.starts_with("asia")
        || s.starts_with("ap-")
        || s.starts_with("ap_")
        || s.starts_with("australia")
        || s.starts_with("pacific/")
        || s.starts_with("tokyo")
        || s.starts_with("singapore")
        || matches!(
            s.as_str(),
            "japan"
                | "hong kong"
                | "seoul"
                | "south korea"
                | "korea"
                | "taiwan"
                | "taipei"
                | "india"
                | "mumbai"
                | "oceania"
                | "sydney"
                | "melbourne"
                | "tyo"
                | "sgp"
        )
        || s.contains("apac")
        || s.contains("asia")
    {
        return Some(MacroZone::Apac);
    }
    if s.starts_with("us-east")
        || s.starts_with("us_east")
        || s.starts_with("us-central")
        || s.starts_with("us_central")
        || s.starts_with("america/new_york")
        || s.starts_with("america/chicago")
        || s.starts_with("america/toronto")
        || s.starts_with("america/detroit")
        || matches!(
            s.as_str(),
            "ny"
                | "new york"
                | "newark"
                | "new jersey"
                | "ashburn"
                | "virginia"
                | "miami"
                | "florida"
                | "atlanta"
                | "georgia"
                | "boston"
                | "chicago"
                | "illinois"
                | "dallas"
                | "texas"
                | "toronto"
                | "montreal"
                | "canada"
                | "north america"
                | "us"
                | "usa"
                | "united states"
                | "us-east"
        )
        || s.contains("us-east")
        || s.contains("us east")
        || s.contains("north america")
    {
        return Some(MacroZone::UsEast);
    }
    if s.starts_with("america/sao_paulo")
        || s.starts_with("south america")
        || s.contains("south america")
        || matches!(s.as_str(), "brazil" | "sao paulo" | "africa" | "middle east" | "dubai")
    {
        return Some(MacroZone::OtherFar);
    }
    None
}

fn is_broad_north_america_region(raw: &str) -> bool {
    let s = raw.trim().to_ascii_lowercase();
    matches!(
        s.as_str(),
        "north america" | "us" | "usa" | "united states" | "canada"
    )
}

/// Classify a non-ICMP leader's geographic fallback relative to `obs_region` using
/// `leaderRegion` (and falling back to `leaderTimezone` when `leaderRegion` is absent,
/// unrecognized, or a broad North American label that `leaderTimezone` refines to US-West vs US-East).
/// Unknown regions return `None` (fail-open).
pub fn classify_leader_region_fallback(
    obs_region: &str,
    leader_region: Option<&str>,
    leader_timezone: Option<&str>,
) -> Option<LeaderGeoFallback> {
    let obs_zone = classify_macro_zone(obs_region).unwrap_or(MacroZone::Europe);
    let tz_zone = leader_timezone.and_then(classify_macro_zone);
    let leader_zone = match leader_region.map(str::trim).filter(|s| !s.is_empty()) {
        Some(reg) if is_broad_north_america_region(reg) => {
            tz_zone.or_else(|| classify_macro_zone(reg))?
        }
        Some(reg) => classify_macro_zone(reg).or(tz_zone)?,
        None => tz_zone?,
    };
    let fallback = match (obs_zone, leader_zone) {
        (MacroZone::Europe, MacroZone::Europe) => LeaderGeoFallback::Local,
        (MacroZone::Europe, MacroZone::UsEast) => LeaderGeoFallback::Mid,
        (MacroZone::Europe, MacroZone::UsWest | MacroZone::Apac | MacroZone::OtherFar) => {
            LeaderGeoFallback::Far
        }
        (MacroZone::UsEast, MacroZone::UsEast) => LeaderGeoFallback::Local,
        (MacroZone::UsEast, MacroZone::Europe | MacroZone::UsWest) => LeaderGeoFallback::Mid,
        (MacroZone::UsEast, MacroZone::Apac | MacroZone::OtherFar) => LeaderGeoFallback::Far,
        (MacroZone::UsWest, MacroZone::UsWest) => LeaderGeoFallback::Local,
        (MacroZone::UsWest, MacroZone::UsEast | MacroZone::Apac) => LeaderGeoFallback::Mid,
        (MacroZone::UsWest, MacroZone::Europe | MacroZone::OtherFar) => LeaderGeoFallback::Far,
        (MacroZone::Apac, MacroZone::Apac) => LeaderGeoFallback::Local,
        (MacroZone::Apac, MacroZone::UsWest) => LeaderGeoFallback::Mid,
        (MacroZone::Apac, MacroZone::Europe | MacroZone::UsEast | MacroZone::OtherFar) => {
            LeaderGeoFallback::Far
        }
        (MacroZone::OtherFar, MacroZone::OtherFar) => LeaderGeoFallback::Local,
        (MacroZone::OtherFar, _) => LeaderGeoFallback::Far,
    };
    Some(fallback)
}

/// One ERPC `getLeaderSlots` record reduced to what dispatch gating needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErpcLeaderSlot {
    pub slot: u64,
    pub identity: String,
    /// Latency from the chosen ERPC observation region, `None` when unknown
    /// (`icmpReplied = false`, region absent, or a non-finite / negative `ms`).
    pub rtt_us: Option<u64>,
    /// Raw `leaderRegion` reported by ERPC `getLeaderSlots`.
    pub leader_region: Option<String>,
    /// Geographic fallback tier populated ONLY when `rtt_us.is_none()`.
    pub geo_fallback: Option<LeaderGeoFallback>,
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
            let leader_region = rec
                .get("leaderRegion")
                .and_then(serde_json::Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            let leader_timezone = rec
                .get("leaderTimezone")
                .and_then(serde_json::Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let geo_fallback = if rtt_us.is_none() {
                classify_leader_region_fallback(
                    region,
                    leader_region.as_deref(),
                    leader_timezone,
                )
            } else {
                None
            };
            Some(ErpcLeaderSlot {
                slot,
                identity: identity.to_string(),
                rtt_us,
                leader_region,
                geo_fallback,
            })
        })
        .collect()
}

/// Compute stale-gate threshold (ms) for ERPC schedule fallback proportional to refresh interval.
pub fn erpc_schedule_stale_gate_ms(refresh_secs: u64) -> u64 {
    (refresh_secs.max(5).saturating_mul(750)).max(4_000)
}

/// Inspect a `getLeaderSlots` JSON-RPC payload for a JSON-RPC `"error"` object.
pub fn extract_jsonrpc_error_text(val: &serde_json::Value) -> Option<String> {
    val.get("error").map(|err| err.to_string())
}

/// Background poller feeding ERPC `getLeaderSlots` latencies (measured from `region`) into
/// the tracker. Starts from RAM `live_slot()` when available (avoiding extra HTTP `getSlot`
/// calls every 20s) and fails open on any error while logging explicit `warn!` on JSON-RPC errors.
pub async fn run_erpc_leader_slots_poller(
    rpc_url: String,
    region: String,
    refresh_secs: u64,
    tracker: Arc<LeaderScheduleTracker>,
    shutdown: watch::Receiver<bool>,
) {
    run_erpc_leader_slots_poller_with_jito_url(
        rpc_url,
        region,
        refresh_secs,
        DEFAULT_JITO_VALIDATORS_URL.to_string(),
        tracker,
        shutdown,
    )
    .await;
}

pub async fn run_erpc_leader_slots_poller_with_jito_url(
    rpc_url: String,
    region: String,
    refresh_secs: u64,
    jito_validators_url: String,
    tracker: Arc<LeaderScheduleTracker>,
    mut shutdown: watch::Receiver<bool>,
) {
    let Ok(client) = reqwest::Client::builder().timeout(Duration::from_secs(4)).build() else {
        tracing::warn!("getLeaderSlots poller failed building HTTP client");
        return;
    };
    let mut cached_jito_ids: HashSet<String> = HashSet::new();
    let mut last_jito_refresh: Option<Instant> = None;
    let stale_gate_ms = erpc_schedule_stale_gate_ms(refresh_secs);
    // Briefly allow concurrent Geyser/Shred streams to populate RAM `live_slot()` at boot
    // so the very first tick avoids a wasted HTTP `getSlot` round-trip.
    for _ in 0..12 {
        if tracker.live_slot() > 0 {
            break;
        }
        tokio::select! {
            _ = shutdown.changed() => {
                if *shutdown.borrow() {
                    return;
                }
            }
            _ = tokio::time::sleep(Duration::from_millis(25)) => {}
        }
    }
    let mut interval = tokio::time::interval(Duration::from_secs(refresh_secs.max(5)));
    loop {
        tokio::select! {
            _ = shutdown.changed() => {
                if *shutdown.borrow() {
                    return;
                }
            }
            _ = interval.tick() => {
                let need_jito = !jito_validators_url.trim().is_empty()
                    && (cached_jito_ids.is_empty()
                        || last_jito_refresh
                            .map(|t| t.elapsed() >= Duration::from_secs(60))
                            .unwrap_or(true));
                if need_jito {
                    if let Ok(ids) = fetch_jito_validators(&client, &jito_validators_url).await {
                        if !ids.is_empty() {
                            cached_jito_ids = ids;
                            last_jito_refresh = Some(Instant::now());
                        }
                    }
                }
                let _ = poll_erpc_leader_slots_once_with_gate(
                    &client,
                    &rpc_url,
                    &region,
                    &tracker,
                    &cached_jito_ids,
                    stale_gate_ms,
                )
                .await;
            }
        }
    }
}

#[cfg(test)]
async fn poll_erpc_leader_slots_once(
    client: &reqwest::Client,
    rpc_url: &str,
    region: &str,
    tracker: &LeaderScheduleTracker,
    cached_jito_ids: &HashSet<String>,
) -> std::result::Result<usize, String> {
    poll_erpc_leader_slots_once_with_gate(
        client,
        rpc_url,
        region,
        tracker,
        cached_jito_ids,
        erpc_schedule_stale_gate_ms(20),
    )
    .await
}

async fn poll_erpc_leader_slots_once_with_gate(
    client: &reqwest::Client,
    rpc_url: &str,
    region: &str,
    tracker: &LeaderScheduleTracker,
    cached_jito_ids: &HashSet<String>,
    stale_gate_ms: u64,
) -> std::result::Result<usize, String> {
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let ram_slot = tracker.live_slot();
    let snap = tracker.snapshot();
    let snap_fresh = snap.start_slot > 0
        && !snap.slot_leaders.is_empty()
        && snap.updated_at_ms > 0
        && now_ms.saturating_sub(snap.updated_at_ms) < 5_000;
    let start_slot = if ram_slot > 0 {
        ram_slot
    } else if snap_fresh {
        snap.start_slot
    } else {
        match fetch_current_slot(client, rpc_url).await {
            Ok(s) if s > 0 => s,
            _ => snap.start_slot,
        }
    };
    if start_slot == 0 {
        return Ok(0);
    }
    let body = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "getLeaderSlots",
        "params": [start_slot]
    });
    match client.post(rpc_url).json(&body).send().await {
        Ok(r) => {
            let status = r.status();
            match r.json::<serde_json::Value>().await {
                Ok(val) => {
                    if let Some(err_str) = extract_jsonrpc_error_text(&val) {
                        let redacted = arb_config::redact_url(&err_str);
                        tracing::warn!(
                            status = status.as_u16(),
                            endpoint = %arb_config::redact_url(rpc_url),
                            error = %redacted,
                            "getLeaderSlots returned JSON-RPC error"
                        );
                        Err(redacted)
                    } else if !status.is_success() {
                        tracing::warn!(
                            status = status.as_u16(),
                            endpoint = %arb_config::redact_url(rpc_url),
                            "getLeaderSlots HTTP error"
                        );
                        Err(format!("HTTP {}", status.as_u16()))
                    } else {
                        let recs = parse_erpc_leader_slots(&val, region);
                        let updated = tracker.apply_erpc_leader_slots(&recs);
                        tracker.apply_erpc_schedule_if_stale(
                            &recs,
                            cached_jito_ids,
                            now_ms,
                            stale_gate_ms,
                        );
                        tracing::debug!(
                            start_slot,
                            ram_slot = ram_slot > 0,
                            records = recs.len(),
                            updated,
                            "getLeaderSlots refreshed"
                        );
                        Ok(recs.len())
                    }
                }
                Err(e) => {
                    let msg = arb_config::redact_url(&e.to_string());
                    tracing::warn!(
                        status = status.as_u16(),
                        "getLeaderSlots response decode failed: {}",
                        msg
                    );
                    Err(msg)
                }
            }
        }
        Err(e) => {
            let msg = arb_config::redact_url(&e.to_string());
            tracing::warn!("getLeaderSlots poll failed: {}", msg);
            Err(msg)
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
                                for (pk, rtt_us) in new_rtts {
                                    merged.entry(pk).or_insert(rtt_us);
                                }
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
        let addr_opt = node
            .get("rpc")
            .and_then(|v| v.as_str())
            .and_then(|s| s.parse::<SocketAddr>().ok());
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

async fn fetch_current_slot(
    client: &reqwest::Client,
    rpc_url: &str,
) -> std::result::Result<u64, String> {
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
    slot_resp
        .get("result")
        .and_then(|v| v.as_u64())
        .ok_or_else(|| "missing getSlot result".to_string())
}

async fn fetch_slot_leaders(
    client: &reqwest::Client,
    rpc_url: &str,
    limit: u64,
) -> std::result::Result<(u64, Vec<String>), String> {
    let slot = fetch_current_slot(client, rpc_url).await?;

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

    #[test]
    fn tcp_probe_merge_uses_or_insert_and_does_not_overwrite_erpc_rtts() {
        let tracker = LeaderScheduleTracker::new();
        let mut initial = HashMap::new();
        initial.insert("ErpcMeasured".to_string(), 14_000u64);
        tracker.update_leader_rtts(initial);

        let mut new_rtts = HashMap::new();
        new_rtts.insert("ErpcMeasured".to_string(), 85_000u64);
        new_rtts.insert("TcpOnly".to_string(), 22_000u64);

        let mut merged = (*tracker.rtt_us_by_identity.load_full()).clone();
        for (pk, rtt_us) in new_rtts {
            merged.entry(pk).or_insert(rtt_us);
        }
        tracker.update_leader_rtts(merged);

        assert_eq!(tracker.leader_rtt_us("ErpcMeasured"), Some(14_000));
        assert_eq!(tracker.leader_rtt_us("TcpOnly"), Some(22_000));
    }

    #[test]
    fn erpc_leader_slots_bootstraps_schedule_when_poll_slot_leaders_disabled() {
        let tracker = LeaderScheduleTracker::new();
        assert_eq!(tracker.snapshot().start_slot, 0);

        let recs = parse_erpc_leader_slots(&erpc_leader_slots_fixture(), "frankfurt");
        tracker.apply_erpc_leader_slots(&recs);
        let mut jito = HashSet::new();
        jito.insert("Replied".to_string());
        assert!(tracker.apply_erpc_schedule_if_stale(&recs, &jito, 10_000, 5_000));

        assert_eq!(tracker.snapshot().start_slot, 436_946_064);
        assert_eq!(tracker.is_jito_arrival_slot(436_946_064, 50, 400), Some(true));
        assert_eq!(tracker.is_jito_arrival_slot(436_946_065, 50, 400), Some(false));
        // Gap slot 436_946_068 (dropped because empty identity) must fail open (None / default_k).
        assert_eq!(tracker.is_jito_arrival_slot(436_946_068, 50, 400), None);
        assert_eq!(tracker.arrival_leader_br_ev_k(436_946_068, 50, 400, true), Some(2));
    }

    #[test]
    fn erpc_leader_region_fallback_keeps_eu_non_icmp_and_blocks_far_non_icmp() {
        let payload = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "result": {
                "data": [
                    {
                        "identity": "EuIcmpBlocked",
                        "slot": "500000",
                        "leaderRegion": "Europe",
                        "pingToLeaders": [
                            { "region": "frankfurt", "ms": 9999.0, "icmpReplied": false }
                        ]
                    },
                    {
                        "identity": "ApacIcmpBlocked",
                        "slot": "500001",
                        "leaderRegion": "APAC",
                        "pingToLeaders": [
                            { "region": "frankfurt", "ms": 9999.0, "icmpReplied": false }
                        ]
                    },
                    {
                        "identity": "UsWestIcmpBlocked",
                        "slot": "500002",
                        "leaderRegion": "US-West",
                        "pingToLeaders": [
                            { "region": "frankfurt", "ms": 9999.0, "icmpReplied": false }
                        ]
                    },
                    {
                        "identity": "UsEastIcmpBlocked",
                        "slot": "500003",
                        "leaderRegion": "US-East",
                        "pingToLeaders": [
                            { "region": "frankfurt", "ms": 9999.0, "icmpReplied": false }
                        ]
                    },
                    {
                        "identity": "IcmpOverridesRegion",
                        "slot": "500004",
                        "leaderRegion": "APAC",
                        "pingToLeaders": [
                            { "region": "frankfurt", "ms": 12.5, "icmpReplied": true }
                        ]
                    }
                ]
            }
        });
        let recs = parse_erpc_leader_slots(&payload, "frankfurt");
        let tracker = LeaderScheduleTracker::new();
        assert_eq!(tracker.apply_erpc_leader_slots(&recs), 1);
        assert!(tracker.apply_erpc_schedule_if_stale(&recs, &HashSet::new(), 10_000, 5_000));

        assert_eq!(tracker.leader_geo_fallback("EuIcmpBlocked"), Some(LeaderGeoFallback::Local));
        assert_eq!(tracker.leader_geo_fallback("ApacIcmpBlocked"), Some(LeaderGeoFallback::Far));
        assert_eq!(tracker.leader_geo_fallback("UsWestIcmpBlocked"), Some(LeaderGeoFallback::Far));
        assert_eq!(tracker.leader_geo_fallback("UsEastIcmpBlocked"), Some(LeaderGeoFallback::Mid));
        // Measured ICMP RTT supersedes geo fallback completely.
        assert_eq!(tracker.leader_geo_fallback("IcmpOverridesRegion"), None);
        assert_eq!(tracker.leader_rtt_us("IcmpOverridesRegion"), Some(12_500));

        // EU non-ICMP: never penalized or excluded (local profile on Shred & Geyser).
        assert_eq!(tracker.arrival_leader_br_ev_k(500_000, 80, 400, true), Some(2));
        assert_eq!(tracker.arrival_leader_br_ev_k(500_000, 80, 400, false), Some(3));
        // APAC & US-West non-ICMP: never granted local profile.
        assert_eq!(tracker.arrival_leader_br_ev_k(500_001, 80, 400, true), None);
        assert_eq!(tracker.arrival_leader_br_ev_k(500_002, 80, 400, true), None);
        // US-East non-ICMP: Mid tier (k=4 only on early shred <= 140ms, None on Geyser/late shred).
        assert_eq!(tracker.arrival_leader_br_ev_k(500_003, 80, 400, true), Some(4));
        assert_eq!(tracker.arrival_leader_br_ev_k(500_003, 180, 400, true), None);
        assert_eq!(tracker.arrival_leader_br_ev_k(500_003, 80, 400, false), None);
        // ICMP replied wins over leaderRegion even if leaderRegion says APAC.
        assert_eq!(tracker.arrival_leader_br_ev_k(500_004, 80, 400, true), Some(2));

        assert_eq!(
            classify_leader_region_fallback("frankfurt", Some("North America"), Some("America/Los_Angeles")),
            Some(LeaderGeoFallback::Far)
        );
        assert_eq!(
            classify_leader_region_fallback("frankfurt", Some("North America"), Some("America/New_York")),
            Some(LeaderGeoFallback::Mid)
        );
        assert_eq!(
            classify_leader_region_fallback("frankfurt", Some("frankfurt-1"), None),
            Some(LeaderGeoFallback::Local)
        );

        assert_eq!(
            extract_jsonrpc_error_text(&json!({"jsonrpc": "2.0", "id": 1, "error": {"code": -32601, "message": "Method not found"}})),
            Some("{\"code\":-32601,\"message\":\"Method not found\"}".to_string())
        );
        assert_eq!(extract_jsonrpc_error_text(&payload), None);
    }

    #[tokio::test]
    async fn erpc_leader_slots_poller_uses_ram_slot_without_get_slot_http_and_handles_rpc_error() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let seen_methods = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let seen_methods_srv = Arc::clone(&seen_methods);

        let srv = tokio::spawn(async move {
            for idx in 0..2 {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let mut buf = vec![0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req_str = String::from_utf8_lossy(&buf[..n]);
                if let Some(body_idx) = req_str.find("\r\n\r\n") {
                    if let Ok(v) = serde_json::from_str::<serde_json::Value>(&req_str[body_idx + 4..]) {
                        if let Some(m) = v.get("method").and_then(|m| m.as_str()) {
                            seen_methods_srv.lock().unwrap().push(m.to_string());
                        }
                    }
                }
                let resp_json = if idx == 0 {
                    json!({
                        "jsonrpc": "2.0",
                        "id": 1,
                        "result": {
                            "data": [{
                                "identity": "EuLeaderLive",
                                "slot": "777000",
                                "leaderRegion": "Europe",
                                "pingToLeaders": [{ "region": "frankfurt", "ms": 7.5, "icmpReplied": true }]
                            }]
                        }
                    })
                    .to_string()
                } else {
                    json!({
                        "jsonrpc": "2.0",
                        "id": 1,
                        "error": { "code": -32601, "message": "Method not found" }
                    })
                    .to_string()
                };
                let http_resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    resp_json.len(),
                    resp_json
                );
                let _ = sock.write_all(http_resp.as_bytes()).await;
            }
        });

        let tracker = Arc::new(LeaderScheduleTracker::new());
        tracker.observe_slot(777_000);
        let (tx, rx) = watch::channel(false);
        let poller = tokio::spawn(run_erpc_leader_slots_poller_with_jito_url(
            format!("http://{addr}"),
            "frankfurt".into(),
            5,
            String::new(),
            Arc::clone(&tracker),
            rx,
        ));

        for _ in 0..40 {
            if tracker.leader_rtt_us("EuLeaderLive").is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        let _ = tx.send(true);
        let _ = poller.await;

        // Second request returns JSON-RPC -32601 error -> poll_erpc_leader_slots_once returns Err("-32601...")
        let client = reqwest::Client::new();
        let err_res = poll_erpc_leader_slots_once(
            &client,
            &format!("http://{addr}"),
            "frankfurt",
            &tracker,
            &HashSet::new(),
        )
        .await;
        srv.abort();

        let err_msg = err_res.expect_err("JSON-RPC error payload must return Err for warn! path");
        assert!(err_msg.contains("-32601"), "unexpected error: {err_msg}");

        let methods = seen_methods.lock().unwrap().clone();
        assert_eq!(methods.len(), 2);
        assert!(
            !methods.iter().any(|m| m == "getSlot"),
            "RAM live_slot must skip HTTP getSlot: {methods:?}"
        );
        assert_eq!(methods[0], "getLeaderSlots");
        assert_eq!(methods[1], "getLeaderSlots");
        assert_eq!(tracker.leader_rtt_us("EuLeaderLive"), Some(7_500));
    }

    #[test]
    fn lot4_red_erpc_schedule_stale_gate_scales_with_refresh() {
        assert_eq!(erpc_schedule_stale_gate_ms(20), 15_000);
        assert_eq!(erpc_schedule_stale_gate_ms(5), 4_000);
    }

    #[tokio::test]
    async fn lot4_red_erpc_poller_waits_shortly_for_live_slot_on_boot() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let seen_methods = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let seen_methods_srv = Arc::clone(&seen_methods);

        let srv = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let mut buf = vec![0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req_str = String::from_utf8_lossy(&buf[..n]);
                let mut method = String::new();
                if let Some(body_idx) = req_str.find("\r\n\r\n") {
                    if let Ok(v) = serde_json::from_str::<serde_json::Value>(&req_str[body_idx + 4..]) {
                        if let Some(m) = v.get("method").and_then(|m| m.as_str()) {
                            method = m.to_string();
                            seen_methods_srv.lock().unwrap().push(method.clone());
                        }
                    }
                }
                let resp_json = if method == "getSlot" {
                    json!({ "jsonrpc": "2.0", "id": 1, "result": 777_000 }).to_string()
                } else {
                    json!({
                        "jsonrpc": "2.0",
                        "id": 1,
                        "result": {
                            "data": [{
                                "identity": "EuBootDelayed",
                                "slot": "777000",
                                "leaderRegion": "Europe",
                                "pingToLeaders": [{ "region": "frankfurt", "ms": 5.0, "icmpReplied": true }]
                            }]
                        }
                    })
                    .to_string()
                };
                let http_resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    resp_json.len(),
                    resp_json
                );
                let _ = sock.write_all(http_resp.as_bytes()).await;
            }
        });

        let tracker = Arc::new(LeaderScheduleTracker::new());
        let tracker_feed = Arc::clone(&tracker);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(80)).await;
            tracker_feed.observe_slot(777_000);
        });
        let (tx, rx) = watch::channel(false);
        let poller = tokio::spawn(run_erpc_leader_slots_poller_with_jito_url(
            format!("http://{addr}"),
            "frankfurt".into(),
            5,
            String::new(),
            Arc::clone(&tracker),
            rx,
        ));

        for _ in 0..40 {
            if tracker.leader_rtt_us("EuBootDelayed").is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        let _ = tx.send(true);
        let _ = poller.await;
        srv.abort();

        let methods = seen_methods.lock().unwrap().clone();
        assert!(
            !methods.iter().any(|m| m == "getSlot"),
            "poller must wait briefly on boot for live_slot instead of firing HTTP getSlot: {methods:?}"
        );
    }

    #[test]
    fn swqos_arrival_leader_policy_decouples_mid_and_far_slots_from_blockrazor() {
        let tracker = LeaderScheduleTracker::new();
        let mut jito = HashSet::new();
        jito.insert("JitoEU".to_string());
        tracker.update(LeaderScheduleSnapshot {
            start_slot: 300,
            slot_leaders: vec![
                "NonJitoEU".to_string(), // 300
                "JitoEU".to_string(),    // 301
                "MidUS".to_string(),     // 302
                "FarAPAC".to_string(),   // 303 (handoff slot)
                "GeoMid".to_string(),    // 304 (ICMP blocked, geo Mid fallback)
            ],
            jito_identities: jito,
            updated_at_ms: 1,
        });
        let mut rtts = HashMap::new();
        rtts.insert("NonJitoEU".to_string(), 14_000);
        rtts.insert("JitoEU".to_string(), 16_000);
        rtts.insert("MidUS".to_string(), 65_000);
        rtts.insert("FarAPAC".to_string(), 175_000);
        tracker.update_leader_rtts(rtts);
        tracker.apply_erpc_leader_slots(&[ErpcLeaderSlot {
            slot: 304,
            identity: "GeoMid".to_string(),
            rtt_us: None,
            leader_region: Some("us-east".to_string()),
            geo_fallback: Some(LeaderGeoFallback::Mid),
        }]);

        // Local EU serves both Shred & Geyser
        assert_eq!(tracker.arrival_leader_swqos_ev_k(300, 90, 400, true), Some(2));
        assert_eq!(tracker.arrival_leader_swqos_ev_k(300, 90, 400, false), Some(3));
        // Mid US-East: SWQoS stays open on BOTH Shred (<=180ms -> k=4) & Geyser (<=220ms -> k=5),
        // even though BlockRazor gates Mid Geyser.
        assert_eq!(tracker.arrival_leader_swqos_ev_k(302, 160, 400, true), Some(4));
        assert_eq!(tracker.arrival_leader_swqos_ev_k(302, 200, 400, false), Some(5));
        assert_eq!(tracker.arrival_leader_swqos_ev_k(302, 240, 400, false), None);
        assert_eq!(tracker.arrival_leader_br_ev_k(302, 200, 400, false), None);
        // Geo-fallback Mid (e.g. icmpReplied=false) obeys same Mid policy
        assert_eq!(tracker.arrival_leader_swqos_ev_k(304, 200, 400, false), Some(5));
        // Far APAC: Shred allowed early (<=120ms -> k=6), Geyser skipped, handoff switches to 304 (GeoMid)
        assert_eq!(tracker.arrival_leader_swqos_ev_k(303, 100, 400, true), Some(6));
        assert_eq!(tracker.arrival_leader_swqos_ev_k(303, 140, 400, true), None);
        assert_eq!(tracker.arrival_leader_swqos_ev_k(303, 100, 400, false), None);
        assert_eq!(tracker.arrival_leader_swqos_ev_k(303, 300, 400, false), Some(5));
    }
}
