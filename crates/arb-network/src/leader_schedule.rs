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

/// Minimum wait/timeout sentinel stored in `rtt_us_by_identity` when all active probes
/// (`TCP`, `UDP QUIC-VN`, `ICMP`) time out at 250 ms. Exceeds any EU `max_leader_rtt_ms`
/// so routing always fails closed while distinguishing probed-unreachable from unprobed nodes.
pub const LEADER_PROBE_TIMEOUT_SENTINEL_US: u64 = 250_001;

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

/// Validator client implementation inferred from `getClusterNodes` (`clientId` + `version`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LeaderClientKind {
    Agave,
    Frankendancer,
    Firedancer,
    #[default]
    Unknown,
}

/// Client metadata extracted from `getClusterNodes` for leader-aware routing & tip policies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LeaderClientMeta {
    pub kind: LeaderClientKind,
    pub is_jito_or_bam_client: bool,
}

impl Default for LeaderClientMeta {
    fn default() -> Self {
        Self {
            kind: LeaderClientKind::Unknown,
            is_jito_or_bam_client: false,
        }
    }
}

/// Parse `clientId` and `version` fields of a `getClusterNodes` JSON entry into [`LeaderClientMeta`].
pub fn parse_leader_client_meta(node: &serde_json::Value) -> LeaderClientMeta {
    let cid_u64 = node.get("clientId").and_then(|v| {
        v.as_u64()
            .or_else(|| v.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
    });
    let cid_str = node
        .get("clientId")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("");
    let version = node
        .get("version")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("");

    let is_jito_or_bam_client = matches!(cid_u64, Some(1 | 6))
        || cid_str.eq_ignore_ascii_case("JitoLabs")
        || cid_str.eq_ignore_ascii_case("AgaveBam")
        || cid_str.eq_ignore_ascii_case("FireBAM");

    let kind = match cid_u64 {
        Some(2) => LeaderClientKind::Frankendancer,
        Some(5) => LeaderClientKind::Firedancer,
        Some(0 | 1 | 3 | 4 | 6) => LeaderClientKind::Agave,
        _ => {
            if cid_str.eq_ignore_ascii_case("HarmonicFiredancer")
                || cid_str.eq_ignore_ascii_case("FireBAM")
                || cid_str.eq_ignore_ascii_case("Firedancer")
            {
                LeaderClientKind::Firedancer
            } else if cid_str.eq_ignore_ascii_case("Frankendancer") {
                LeaderClientKind::Frankendancer
            } else if cid_str.eq_ignore_ascii_case("HarmonicAgave")
                || cid_str.eq_ignore_ascii_case("Agave")
                || cid_str.eq_ignore_ascii_case("AgaveBam")
                || cid_str.eq_ignore_ascii_case("JitoLabs")
                || cid_str.eq_ignore_ascii_case("SolanaLabs")
            {
                LeaderClientKind::Agave
            } else if version.starts_with("0.") {
                // Frankendancer / Firedancer versioning convention (`0.x.y`).
                LeaderClientKind::Frankendancer
            } else if !version.is_empty() {
                LeaderClientKind::Agave
            } else {
                LeaderClientKind::Unknown
            }
        }
    };

    LeaderClientMeta {
        kind,
        is_jito_or_bam_client,
    }
}

/// Lock-free hot-path tracker for upcoming Jito leader slots.
#[derive(Debug, Default)]
pub struct LeaderScheduleTracker {
    inner: ArcSwap<LeaderScheduleSnapshot>,
    rtt_us_by_identity: ArcSwap<HashMap<String, u64>>,
    geo_fallback_by_identity: ArcSwap<HashMap<String, LeaderGeoFallback>>,
    client_meta_by_identity: ArcSwap<HashMap<String, LeaderClientMeta>>,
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

    /// Return the 32-byte Ed25519 identity pubkey of the scheduled leader for `slot`, if known.
    pub fn leader_pubkey_bytes(&self, slot: u64) -> Option<[u8; 32]> {
        let snap = self.inner.load();
        if snap.slot_leaders.is_empty() || slot < snap.start_slot {
            return None;
        }
        let idx = usize::try_from(slot - snap.start_slot).ok()?;
        let id = snap.slot_leaders.get(idx)?;
        let decoded = bs58::decode(id).into_vec().ok()?;
        decoded.try_into().ok()
    }

    pub fn update(&self, snapshot: LeaderScheduleSnapshot) {
        self.inner.store(Arc::new(snapshot));
    }

    pub fn update_leader_rtts(&self, rtts: HashMap<String, u64>) {
        self.rtt_us_by_identity.store(Arc::new(rtts));
    }

    pub fn update_leader_client_metas(&self, metas: HashMap<String, LeaderClientMeta>) {
        self.client_meta_by_identity.store(Arc::new(metas));
    }

    #[inline]
    pub fn leader_client_meta(&self, identity: &str) -> Option<LeaderClientMeta> {
        self.client_meta_by_identity.load().get(identity).copied()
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

    /// Resolve the arrival slot leader's [`LeaderClientMeta`] using the same handoff cutoff
    /// (`slot_ms - 55`) as [`Self::is_jito_arrival_slot`], looking up the scheduled identity in
    /// `slot_leaders` -> `client_meta_by_identity` (zero Kobe/Jito calls).
    #[inline]
    pub fn arrival_leader_client_meta(
        &self,
        slot: u64,
        slot_elapsed_ms: u64,
        slot_ms: u64,
    ) -> Option<LeaderClientMeta> {
        let snap = self.inner.load();
        if snap.slot_leaders.is_empty() {
            return None;
        }
        let cutoff_ms = slot_ms.saturating_sub(55);
        let target_slot = if slot_elapsed_ms >= cutoff_ms {
            slot.saturating_add(1)
        } else {
            slot
        };
        if target_slot < snap.start_slot {
            return None;
        }
        let idx = usize::try_from(target_slot - snap.start_slot).ok()?;
        let leader = snap.slot_leaders.get(idx).filter(|l| !l.is_empty())?;
        self.client_meta_by_identity.load().get(leader).copied()
    }

    /// Zero-Kobe check of whether the arrival slot leader runs a Jito/BAM block-engine client.
    #[inline]
    pub fn is_block_engine_capable_slot(
        &self,
        slot: u64,
        slot_elapsed_ms: u64,
        slot_ms: u64,
    ) -> Option<bool> {
        self.arrival_leader_client_meta(slot, slot_elapsed_ms, slot_ms)
            .map(|m| m.is_jito_or_bam_client)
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

    /// Number of unique validator identities with measured RTTs currently cached in RAM.
    #[inline]
    pub fn measured_rtt_count(&self) -> usize {
        self.rtt_us_by_identity.load().len()
    }

    /// Stage-2A Fail-Closed arrival-slot leader Geo/RTT policy for ERPC SWQoS QUIC (`k_bps` basis points):
    /// - Tier 1 (`rtt <= 12 ms`): returns `Some(11_500)` (`k = 1.15` -> ~`46.5%` of surplus), max age `250 ms` on `slot % 4 == 3` (`340 ms` intra-rotation).
    /// - Tier 2 (`12 ms < rtt <= max_leader_rtt_ms`, default `25 ms`): returns `Some(17_000)` (`k = 1.70` -> ~`37.0%` of surplus), max age `180 ms` on `slot % 4 == 3` (`260 ms` intra-rotation).
    /// - `rtt > max_leader_rtt_ms` or unknown (`None` when `fail_closed_on_unknown_rtt = true`): returns `None` (SWQoS blocked!).
    /// - Rotation guard (`enforce_next_leader_on_last_slot = true`): when `slot % 4 == 3`
    ///   (last slot of 4-slot leader rotation) AND `slot_elapsed_ms >= handoff_check_ms`
    ///   (`190 ms` Shred / `150 ms` Geyser), `leader(slot + 1)` MUST also satisfy
    ///   `rtt <= max_leader_rtt_ms` so early EU slots (`0..189 ms` Shred) are not discarded.
    #[inline]
    pub fn arrival_leader_swqos_stage2a_policy(
        &self,
        slot: u64,
        slot_elapsed_ms: u64,
        is_shred: bool,
        fail_closed_on_unknown_rtt: bool,
        max_leader_rtt_ms: u64,
        enforce_next_leader_on_last_slot: bool,
    ) -> Option<u64> {
        let max_rtt_us = max_leader_rtt_ms.max(1).saturating_mul(1_000);
        let snap = self.inner.load();
        if slot < snap.start_slot || snap.slot_leaders.is_empty() {
            return if fail_closed_on_unknown_rtt {
                None
            } else {
                Some(if is_shred { 15_000 } else { 17_000 })
            };
        }
        let rtts = self.rtt_us_by_identity.load();
        let geos = self.geo_fallback_by_identity.load();

        let eval_slot_rtt_us = |target_slot: u64| -> Option<u64> {
            if target_slot < snap.start_slot {
                return None;
            }
            let idx = (target_slot - snap.start_slot) as usize;
            let Some(leader) = snap.slot_leaders.get(idx).filter(|l| !l.is_empty()) else {
                return if fail_closed_on_unknown_rtt {
                    None
                } else {
                    Some(if is_shred { 15_000 } else { 17_000 })
                };
            };
            if let Some(&rtt_us) = rtts.get(leader) {
                return (rtt_us < LEADER_PROBE_TIMEOUT_SENTINEL_US && rtt_us <= max_rtt_us)
                    .then_some(rtt_us);
            }
            match geos.get(leader).copied() {
                // Explicit EU geo classification from ERPC `getLeaderSlots` when validator blocks ICMP/TCP/UDP.
                Some(LeaderGeoFallback::Local) => (20_000 <= max_rtt_us).then_some(20_000),
                Some(LeaderGeoFallback::Mid) | Some(LeaderGeoFallback::Far) => None,
                None => {
                    if fail_closed_on_unknown_rtt {
                        None
                    } else {
                        Some(if is_shred { 15_000 } else { 17_000 })
                    }
                }
            }
        };

        let cur_rtt_us = eval_slot_rtt_us(slot)?;
        let is_last_rotation_slot = (slot % 4) == 3;
        let handoff_check_ms: u64 = if is_shred { 190 } else { 150 };
        let eff_rtt_us = if is_last_rotation_slot
            && enforce_next_leader_on_last_slot
            && slot_elapsed_ms >= handoff_check_ms
        {
            let next_rtt_us = eval_slot_rtt_us(slot.saturating_add(1))?;
            cur_rtt_us.max(next_rtt_us)
        } else {
            cur_rtt_us
        };

        let is_tier1 = eff_rtt_us <= 12_000;
        // One-way propagation delay (`RTT / 2`, rounded up to ms) in continuous `T_marge` budget.
        let one_way_rtt_ms = eff_rtt_us.div_ceil(2_000);
        let pipeline_ms: u64 = if is_shred { 8 } else { 25 };
        let slot_budget_ms: u64 = if is_shred {
            match (is_tier1, is_last_rotation_slot) {
                (true, false) => 380,
                (true, true) => 290,
                (false, false) => 320,
                (false, true) => 245,
            }
        } else {
            match (is_tier1, is_last_rotation_slot) {
                (true, false) => 365,
                (true, true) => 275,
                (false, false) => 305,
                (false, true) => 230,
            }
        };
        let total_inflight_ms = slot_elapsed_ms
            .saturating_add(one_way_rtt_ms)
            .saturating_add(pipeline_ms);
        if total_inflight_ms > slot_budget_ms {
            return None;
        }
        Some(if is_shred {
            if is_tier1 { 10_000 } else { 15_000 }
        } else if is_tier1 {
            11_500
        } else {
            17_000
        })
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
    // Pure ERPC mode: do NOT poll `kobe.mainnet.jito.network`.
    // Call `run_erpc_leader_slots_poller_with_jito_url` explicitly if Jito validator data is ever needed.
    run_erpc_leader_slots_poller_with_jito_url(
        rpc_url,
        region,
        refresh_secs,
        String::new(),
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

/// Background poller refreshing `getSlotLeaders` (`512` slots every `4s`, `T_poll << N*T_slot/2`),
/// decoupled Jito validator identities (`60s`), and cached + negative-TTL TCP leader RTT probes (`120s`).
pub async fn run_leader_schedule_poller(
    rpc_url: String,
    jito_validators_url: String,
    tracker: Arc<LeaderScheduleTracker>,
    shutdown: watch::Receiver<bool>,
) {
    run_leader_schedule_poller_with_fallback(
        rpc_url,
        None,
        jito_validators_url,
        tracker,
        shutdown,
    )
    .await;
}

/// Same as [`run_leader_schedule_poller`], falling back to `fallback_rpc_url` (e.g. public
/// Solana RPC) when the primary Unlimited RPC returns `-32601` / rejects `getSlotLeaders` or
/// `getClusterNodes`. Throttles fallback `getSlotLeaders` refreshes to once every 45 s
/// (`512`-slot = `~204 s` lookahead -> `~1.3 RPM` on public RPC fallback).
pub async fn run_leader_schedule_poller_with_fallback(
    rpc_url: String,
    fallback_rpc_url: Option<String>,
    jito_validators_url: String,
    tracker: Arc<LeaderScheduleTracker>,
    mut shutdown: watch::Receiver<bool>,
) {
    const LEADER_LOOKAHEAD_SLOTS: u64 = 512;
    const CLUSTER_NODES_CACHE_TTL: Duration = Duration::from_secs(120);
    const FALLBACK_LEADERS_MIN_INTERVAL: Duration = Duration::from_secs(45);
    const NEGATIVE_RTT_TTL: Duration = Duration::from_secs(120);
    let mut use_fallback_for_leaders = false;
    let use_fallback_for_cluster_nodes = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let mut last_fallback_leaders_at: Option<Instant> = None;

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

    let cached_jito_ids: Arc<std::sync::RwLock<HashSet<String>>> =
        Arc::new(std::sync::RwLock::new(HashSet::new()));
    let jito_refresh_busy = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let mut last_jito_refresh: Option<Instant> = None;
    let mut last_rtt_refresh: Option<Instant> = None;
    let rtt_probe_busy = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let cluster_addrs_cache: Arc<
        tokio::sync::Mutex<Option<(Instant, HashMap<String, ClusterProbeTargets>)>>,
    > = Arc::new(tokio::sync::Mutex::new(None));
    let negative_rtt_cache: Arc<std::sync::Mutex<HashMap<String, Instant>>> =
        Arc::new(std::sync::Mutex::new(HashMap::new()));
    let mut interval = tokio::time::interval(Duration::from_secs(4));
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

        let jito_empty = cached_jito_ids.read().map(|g| g.is_empty()).unwrap_or(true);
        let need_jito = !jito_validators_url.trim().is_empty()
            && (jito_empty
                || last_jito_refresh
                    .map(|t| t.elapsed() >= Duration::from_secs(60))
                    .unwrap_or(true));
        if need_jito && !jito_refresh_busy.swap(true, Ordering::AcqRel) {
            last_jito_refresh = Some(Instant::now());
            let cl_j = client.clone();
            let url_j = jito_validators_url.clone();
            let ids_j = Arc::clone(&cached_jito_ids);
            let busy_j = Arc::clone(&jito_refresh_busy);
            tokio::spawn(async move {
                match fetch_jito_validators(&cl_j, &url_j).await {
                    Ok(ids) if !ids.is_empty() => {
                        tracing::debug!(count = ids.len(), "Refreshed Jito validator identities");
                        if let Ok(mut guard) = ids_j.write() {
                            *guard = ids;
                        }
                    }
                    Ok(_) => {
                        tracing::debug!("Jito validators response yielded 0 active identities");
                    }
                    Err(e) => {
                        tracing::debug!(error = %e, "Failed refreshing Jito validator list");
                    }
                }
                busy_j.store(false, Ordering::Release);
            });
        }

        if rpc_url.trim().is_empty() {
            continue;
        }
        let fb_url_opt = fallback_rpc_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != rpc_url.trim());
        let leaders_res = if use_fallback_for_leaders {
            if let Some(fb) = fb_url_opt {
                if last_fallback_leaders_at
                    .map(|t| t.elapsed() < FALLBACK_LEADERS_MIN_INTERVAL)
                    .unwrap_or(false)
                {
                    Err("fallback throttled".to_string())
                } else {
                    last_fallback_leaders_at = Some(Instant::now());
                    let hint = match fetch_current_slot(&client, &rpc_url).await {
                        Ok(s) if s > 0 => s.max(tracker.live_slot()),
                        _ => tracker.live_slot(),
                    };
                    fetch_slot_leaders_with_hint(&client, fb, LEADER_LOOKAHEAD_SLOTS, hint).await
                }
            } else {
                Err("no fallback configured".to_string())
            }
        } else {
            match fetch_slot_leaders_with_hint(
                &client,
                &rpc_url,
                LEADER_LOOKAHEAD_SLOTS,
                tracker.live_slot(),
            )
            .await
            {
                Ok(v) => Ok(v),
                Err(e) => {
                    if let Some(fb) = fb_url_opt {
                        tracing::info!(
                            error = %e,
                            "[LEADER-SCHEDULE] primary getSlotLeaders failed; switching to fallback RPC (45s interval)"
                        );
                        use_fallback_for_leaders = true;
                        last_fallback_leaders_at = Some(Instant::now());
                        let hint = match fetch_current_slot(&client, &rpc_url).await {
                            Ok(s) if s > 0 => s.max(tracker.live_slot()),
                            _ => tracker.live_slot(),
                        };
                        fetch_slot_leaders_with_hint(&client, fb, LEADER_LOOKAHEAD_SLOTS, hint).await
                    } else {
                        Err(e)
                    }
                }
            }
        };
        if let Ok((start_slot, leaders)) = leaders_res {
            if !leaders.is_empty() {
                let uniq_leaders: HashSet<String> = leaders.iter().cloned().collect();
                let now_ms = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0);
                let jito_snap = cached_jito_ids
                    .read()
                    .map(|g| g.clone())
                    .unwrap_or_default();
                tracker.update(LeaderScheduleSnapshot {
                    start_slot,
                    slot_leaders: leaders,
                    jito_identities: jito_snap,
                    updated_at_ms: now_ms,
                });
                let now_inst = Instant::now();
                let missing_leaders: HashSet<String> = {
                    let known = tracker.rtt_us_by_identity.load();
                    let neg_guard = negative_rtt_cache.lock().ok();
                    uniq_leaders
                        .iter()
                        .filter(|id| {
                            !known.contains_key(*id)
                                && !neg_guard.as_ref().is_some_and(|ng| {
                                    ng.get(*id)
                                        .is_some_and(|ts| now_inst.duration_since(*ts) < NEGATIVE_RTT_TTL)
                                })
                        })
                        .cloned()
                        .collect()
                };
                let periodic_due = last_rtt_refresh
                    .map(|t| t.elapsed() >= Duration::from_secs(60))
                    .unwrap_or(true);
                let need_rtt = (!missing_leaders.is_empty() || periodic_due)
                    && !rtt_probe_busy.swap(true, std::sync::atomic::Ordering::AcqRel);
                if need_rtt {
                    if periodic_due {
                        last_rtt_refresh = Some(Instant::now());
                    }
                    let probe_targets = if periodic_due {
                        uniq_leaders.clone()
                    } else {
                        missing_leaders
                    };
                    let window_all = uniq_leaders.clone();
                    let cl_rtt = client.clone();
                    let url_rtt = rpc_url.clone();
                    let fb_rtt = fb_url_opt.map(str::to_string);
                    let fb_cn_flag = Arc::clone(&use_fallback_for_cluster_nodes);
                    let tr_rtt = Arc::clone(&tracker);
                    let busy_cl = Arc::clone(&rtt_probe_busy);
                    let addrs_cache_cl = Arc::clone(&cluster_addrs_cache);
                    let neg_cache_cl = Arc::clone(&negative_rtt_cache);
                    tokio::spawn(async move {
                        let sticky_fb = fb_cn_flag.load(std::sync::atomic::Ordering::Acquire)
                            && fb_rtt.is_some();
                        let res = if sticky_fb {
                            probe_upcoming_leader_rtts_cached(
                                &cl_rtt,
                                fb_rtt.as_deref().unwrap_or(&url_rtt),
                                &probe_targets,
                                &addrs_cache_cl,
                                Duration::from_secs(180),
                            )
                            .await
                        } else {
                            let primary_res = probe_upcoming_leader_rtts_cached(
                                &cl_rtt,
                                &url_rtt,
                                &probe_targets,
                                &addrs_cache_cl,
                                CLUSTER_NODES_CACHE_TTL,
                            )
                            .await;
                            match (primary_res, fb_rtt.as_deref()) {
                                (Ok((m, cm)), _) if !m.is_empty() || !cm.is_empty() => Ok((m, cm)),
                                (_, Some(fb)) => {
                                    fb_cn_flag.store(true, std::sync::atomic::Ordering::Release);
                                    probe_upcoming_leader_rtts_cached(
                                        &cl_rtt,
                                        fb,
                                        &probe_targets,
                                        &addrs_cache_cl,
                                        Duration::from_secs(180),
                                    )
                                    .await
                                }
                                (other, None) => other,
                            }
                        };
                        busy_cl.store(false, std::sync::atomic::Ordering::Release);
                        if let Ok((new_rtts, client_metas)) = res {
                            if !client_metas.is_empty() {
                                tr_rtt.update_leader_client_metas(client_metas);
                            }
                            let failed_ts = Instant::now();
                            if let Ok(mut ng) = neg_cache_cl.lock() {
                                ng.retain(|_, ts| failed_ts.duration_since(*ts) < NEGATIVE_RTT_TTL);
                                for id in &probe_targets {
                                    if new_rtts
                                        .get(id)
                                        .is_some_and(|&r| r < LEADER_PROBE_TIMEOUT_SENTINEL_US)
                                    {
                                        ng.remove(id);
                                    } else {
                                        ng.insert(id.clone(), failed_ts);
                                    }
                                }
                            }
                            if !new_rtts.is_empty() {
                                let mut merged = (*tr_rtt.rtt_us_by_identity.load_full()).clone();
                                for (pk, rtt_us) in new_rtts {
                                    merged
                                        .entry(pk)
                                        .and_modify(|prev| *prev = (*prev).min(rtt_us))
                                        .or_insert(rtt_us);
                                }
                                if merged.len() > 4_096 {
                                    merged.retain(|k, _| window_all.contains(k));
                                }
                                let covered = window_all
                                    .iter()
                                    .filter(|id| merged.contains_key(*id))
                                    .count();
                                let reachable = window_all
                                    .iter()
                                    .filter(|id| {
                                        merged
                                            .get(*id)
                                            .is_some_and(|&r| r < LEADER_PROBE_TIMEOUT_SENTINEL_US)
                                    })
                                    .count();
                                let timed_out = window_all
                                    .iter()
                                    .filter(|id| {
                                        merged
                                            .get(*id)
                                            .is_some_and(|&r| r >= LEADER_PROBE_TIMEOUT_SENTINEL_US)
                                    })
                                    .count();
                                let eu_tier1 = window_all
                                    .iter()
                                    .filter(|id| merged.get(*id).is_some_and(|&r| r <= 12_000))
                                    .count();
                                let eu_tier2 = window_all
                                    .iter()
                                    .filter(|id| {
                                        merged.get(*id).is_some_and(|&r| r > 12_000 && r <= 25_000)
                                    })
                                    .count();
                                tracing::info!(
                                    covered,
                                    reachable,
                                    timed_out,
                                    window_unique = window_all.len(),
                                    total_cached = merged.len(),
                                    eu_tier1_le_12ms = eu_tier1,
                                    eu_tier2_12_25ms = eu_tier2,
                                    "[LEADER-RTT] Updated autonomous Multi-Protocol (TCP+QUIC-VN+ICMP) leader RTT table"
                                );
                                tr_rtt.update_leader_rtts(merged);
                            }
                        }
                    });
                }
            }
        }
    }
}

#[inline]
fn is_publicly_routable_ip(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v4) => {
            !v4.is_loopback()
                && !v4.is_private()
                && !v4.is_unspecified()
                && !v4.is_link_local()
                && !v4.is_broadcast()
                && !v4.is_documentation()
        }
        std::net::IpAddr::V6(v6) => !v6.is_loopback() && !v6.is_unspecified(),
    }
}

/// Per-validator multi-protocol probe endpoints extracted from `getClusterNodes`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClusterProbeTargets {
    pub tcp_addrs: Vec<SocketAddr>,
    pub quic_addrs: Vec<SocketAddr>,
}

/// Extract TCP (`gossip`, `rpc`, `serveRepair`) and UDP QUIC (`tpuQuic`, `tpu`) probe targets.
pub fn extract_cluster_probe_targets(node: &serde_json::Value) -> ClusterProbeTargets {
    let mut out = ClusterProbeTargets::default();
    for field in ["gossip", "rpc", "serveRepair"] {
        if let Some(addr) = node
            .get(field)
            .and_then(|v| v.as_str())
            .and_then(|s| s.parse::<SocketAddr>().ok())
            .filter(|a| is_publicly_routable_ip(a.ip()))
        {
            if !out.tcp_addrs.contains(&addr) {
                out.tcp_addrs.push(addr);
                if out.tcp_addrs.len() >= 2 {
                    break;
                }
            }
        }
    }
    for field in ["tpuQuic", "tpu"] {
        if let Some(addr) = node
            .get(field)
            .and_then(|v| v.as_str())
            .and_then(|s| s.parse::<SocketAddr>().ok())
            .filter(|a| is_publicly_routable_ip(a.ip()))
        {
            if !out.quic_addrs.contains(&addr) {
                out.quic_addrs.push(addr);
                if out.quic_addrs.len() >= 2 {
                    break;
                }
            }
        }
    }
    out
}

/// Construct a 1200-byte RFC 9000 stateless QUIC Initial packet carrying reserved version
/// `0x0a0a0a0a`, forcing any Agave/Firedancer QUIC listener to reply immediately with a
/// Version Negotiation packet (`version == 0x00000000`) in 1 RTT with zero session state.
pub fn build_quic_version_negotiation_probe(dcid: [u8; 8], scid: [u8; 8]) -> [u8; 1200] {
    let mut pkt = [0u8; 1200];
    pkt[0] = 0xC3; // Long Header + Fixed Bit + Initial
    pkt[1..5].copy_from_slice(&0x0a0a_0a0au32.to_be_bytes());
    pkt[5] = 8; // DCID len
    pkt[6..14].copy_from_slice(&dcid);
    pkt[14] = 8; // SCID len
    pkt[15..23].copy_from_slice(&scid);
    pkt[23] = 0; // Token len
    pkt[24] = 0x44; // QUIC varint payload len ~1024 bytes
    pkt[25] = 0x00;
    pkt
}

/// Return `true` when `pkt` looks like an RFC 9000 QUIC Version Negotiation response.
#[inline]
pub fn is_quic_version_negotiation_reply(pkt: &[u8]) -> bool {
    pkt.len() >= 7 && (pkt[0] & 0x80) != 0 && pkt[1..5] == [0, 0, 0, 0]
}

async fn probe_tcp_rtt_us(addrs: &[SocketAddr], timeout: Duration) -> Option<u64> {
    for &addr in addrs.iter().take(2) {
        let t0 = Instant::now();
        match tokio::time::timeout(timeout, tokio::net::TcpStream::connect(addr)).await {
            Ok(Ok(_)) => return Some((t0.elapsed().as_micros() as u64).max(1)),
            Ok(Err(e)) if e.kind() == std::io::ErrorKind::ConnectionRefused => {
                return Some((t0.elapsed().as_micros() as u64).max(1));
            }
            _ => continue,
        }
    }
    None
}

async fn probe_quic_vn_rtt_us(
    addrs: &[SocketAddr],
    probe_seq: u64,
    timeout: Duration,
) -> Option<u64> {
    for &addr in addrs.iter().take(2) {
        let bind_addr: SocketAddr = if addr.is_ipv6() {
            "[::]:0".parse().ok()?
        } else {
            "0.0.0.0:0".parse().ok()?
        };
        let Ok(sock) = tokio::net::UdpSocket::bind(bind_addr).await else {
            return None;
        };
        let mut dcid = [0x51u8; 8];
        dcid.copy_from_slice(&probe_seq.to_be_bytes());
        let scid = [0x53u8; 8];
        let probe = build_quic_version_negotiation_probe(dcid, scid);
        let t0 = Instant::now();
        if sock.send_to(&probe, addr).await.is_err() {
            continue;
        }
        let mut buf = [0u8; 1500];
        if let Ok(Ok((n, _from))) = tokio::time::timeout(timeout, sock.recv_from(&mut buf)).await {
            if n > 0 && (is_quic_version_negotiation_reply(&buf[..n]) || (buf[0] & 0x80) != 0) {
                return Some((t0.elapsed().as_micros() as u64).max(1));
            }
        }
    }
    None
}

#[cfg(target_os = "linux")]
fn icmp_checksum(data: &[u8]) -> u16 {
    let mut sum: u32 = 0;
    let mut i = 0;
    while i + 1 < data.len() {
        sum += u32::from(u16::from_be_bytes([data[i], data[i + 1]]));
        i += 2;
    }
    if i < data.len() {
        sum += u32::from(u16::from(data[i]) << 8);
    }
    while (sum >> 16) != 0 {
        sum = (sum & 0xFFFF) + (sum >> 16);
    }
    !(sum as u16)
}

#[inline]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn is_matching_icmp_echo_reply(pkt: &[u8], expected_seq: u16) -> bool {
    pkt.len() >= 8 && pkt[0] == 0 && u16::from_be_bytes([pkt[6], pkt[7]]) == expected_seq
}

#[cfg(target_os = "linux")]
async fn probe_icmp_rtt_us(ip: std::net::Ipv4Addr, seq: u16, timeout: Duration) -> Option<u64> {
    use std::os::unix::io::{FromRawFd, OwnedFd};
    use tokio::io::unix::AsyncFd;

    let raw_fd = unsafe {
        libc::socket(
            libc::AF_INET,
            libc::SOCK_DGRAM | libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC,
            libc::IPPROTO_ICMP,
        )
    };
    if raw_fd < 0 {
        return None;
    }
    let fd = unsafe { OwnedFd::from_raw_fd(raw_fd) };
    #[allow(deprecated)]
    let Ok(afd) = AsyncFd::new(fd) else {
        return None;
    };
    let mut req = [0u8; 16];
    req[0] = 8; // ICMP Echo Request
    req[4..6].copy_from_slice(&0x4152u16.to_be_bytes());
    req[6..8].copy_from_slice(&seq.to_be_bytes());
    req[8..16].copy_from_slice(b"SOLARB01");
    let csum = icmp_checksum(&req);
    req[2..4].copy_from_slice(&csum.to_be_bytes());

    let sa = libc::sockaddr_in {
        sin_family: libc::AF_INET as libc::sa_family_t,
        sin_port: 0,
        sin_addr: libc::in_addr {
            s_addr: u32::from_be_bytes(ip.octets()).to_be(),
        },
        sin_zero: [0; 8],
    };

    let t0 = Instant::now();
    let sent = unsafe {
        libc::sendto(
            raw_fd,
            req.as_ptr().cast(),
            req.len(),
            0,
            (&sa as *const libc::sockaddr_in).cast(),
            std::mem::size_of::<libc::sockaddr_in>() as libc::socklen_t,
        )
    };
    if sent < 0 {
        return None;
    }

    let deadline = tokio::time::Instant::now() + timeout;
    let mut buf = [0u8; 128];
    loop {
        let Ok(Ok(mut guard)) = tokio::time::timeout_at(deadline, afd.readable()).await else {
            return None;
        };
        // Edge-triggered `AsyncFd` contract: drain all queued datagrams until `WouldBlock`
        // before calling `guard.clear_ready()` so queued matching replies are never stalled.
        loop {
            let n = unsafe { libc::recv(raw_fd, buf.as_mut_ptr().cast(), buf.len(), 0) };
            if n < 0 {
                let err = std::io::Error::last_os_error();
                if err.kind() == std::io::ErrorKind::WouldBlock {
                    guard.clear_ready();
                    break;
                }
                if err.kind() == std::io::ErrorKind::Interrupted {
                    continue;
                }
                return None;
            }
            if is_matching_icmp_echo_reply(&buf[..n as usize], seq) {
                return Some((t0.elapsed().as_micros() as u64).max(1));
            }
        }
    }
}

#[cfg(not(target_os = "linux"))]
async fn probe_icmp_rtt_us(_ip: std::net::Ipv4Addr, _seq: u16, _timeout: Duration) -> Option<u64> {
    None
}

/// Extract up to 2 publicly routable TCP probe `SocketAddr`s for a `getClusterNodes` entry,
/// prioritizing `"gossip"` (which runs Agave's TCP `ip_echo_server`) -> `"rpc"` -> `"serveRepair"` -> `"tpu"` -> `"tpuQuic"`.
pub fn extract_routable_cluster_node_addrs(node: &serde_json::Value) -> Vec<SocketAddr> {
    let mut addrs: Vec<SocketAddr> = Vec::with_capacity(2);
    for field in ["gossip", "rpc", "serveRepair", "tpu", "tpuQuic"] {
        if let Some(addr) = node
            .get(field)
            .and_then(|v| v.as_str())
            .and_then(|s| s.parse::<SocketAddr>().ok())
            .filter(|a| is_publicly_routable_ip(a.ip()))
        {
            if !addrs.contains(&addr) {
                addrs.push(addr);
                if addrs.len() >= 2 {
                    break;
                }
            }
        }
    }
    addrs
}

async fn post_json_with_429_backoff(
    client: &reqwest::Client,
    rpc_url: &str,
    body: &serde_json::Value,
) -> std::result::Result<serde_json::Value, String> {
    let mut last_err = String::new();
    for attempt in 0..3u32 {
        if attempt > 0 {
            let base_ms = 500u64 << (attempt - 1);
            let jitter_ms = (SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.subsec_millis() as u64)
                .unwrap_or(0))
                % 250;
            tokio::time::sleep(Duration::from_millis(base_ms + jitter_ms)).await;
        }
        match client.post(rpc_url).json(body).send().await {
            Ok(resp) if resp.status() == reqwest::StatusCode::TOO_MANY_REQUESTS => {
                last_err = "HTTP 429 Too Many Requests".to_string();
                continue;
            }
            Ok(resp) => {
                return resp
                    .error_for_status()
                    .map_err(|e| e.to_string())?
                    .json()
                    .await
                    .map_err(|e| e.to_string());
            }
            Err(e) => last_err = e.to_string(),
        }
    }
    Err(if last_err.is_empty() {
        "RPC request failed".to_string()
    } else {
        last_err
    })
}

async fn fetch_cluster_node_addrs_map(
    client: &reqwest::Client,
    rpc_url: &str,
) -> std::result::Result<(HashMap<String, ClusterProbeTargets>, HashMap<String, LeaderClientMeta>), String> {
    let body = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "getClusterNodes"
    });
    let val: serde_json::Value = post_json_with_429_backoff(client, rpc_url, &body).await?;
    let Some(nodes) = val.get("result").and_then(|r| r.as_array()) else {
        return Ok((HashMap::new(), HashMap::new()));
    };
    let mut map = HashMap::with_capacity(nodes.len());
    let mut metas = HashMap::with_capacity(nodes.len());
    for node in nodes {
        let Some(pk) = node.get("pubkey").and_then(|v| v.as_str()) else {
            continue;
        };
        metas.insert(pk.to_string(), parse_leader_client_meta(node));
        let targets = extract_cluster_probe_targets(node);
        if !targets.tcp_addrs.is_empty() || !targets.quic_addrs.is_empty() {
            map.insert(pk.to_string(), targets);
        }
    }
    Ok((map, metas))
}

async fn probe_upcoming_leader_rtts_cached(
    client: &reqwest::Client,
    rpc_url: &str,
    target_identities: &HashSet<String>,
    addrs_cache: &tokio::sync::Mutex<Option<(Instant, HashMap<String, ClusterProbeTargets>)>>,
    cache_ttl: Duration,
) -> std::result::Result<(HashMap<String, u64>, HashMap<String, LeaderClientMeta>), String> {
    if target_identities.is_empty() {
        return Ok((HashMap::new(), HashMap::new()));
    }
    let cached_opt = {
        let guard = addrs_cache.lock().await;
        match guard.as_ref() {
            Some((ts, m)) if ts.elapsed() < cache_ttl && !m.is_empty() => Some(m.clone()),
            _ => None,
        }
    };
    let (addr_map, client_metas) = if let Some(cached) = cached_opt {
        (cached, HashMap::new())
    } else {
        let (fresh, metas) = fetch_cluster_node_addrs_map(client, rpc_url).await?;
        let mut guard = addrs_cache.lock().await;
        *guard = Some((Instant::now(), fresh.clone()));
        (fresh, metas)
    };
    let sem = Arc::new(tokio::sync::Semaphore::new(64));
    let mut handles = Vec::with_capacity(target_identities.len());
    for (idx, pk) in target_identities.iter().enumerate() {
        let Some(targets) = addr_map.get(pk).cloned() else {
            continue;
        };
        let pk_owned = pk.clone();
        let sem_cl = Arc::clone(&sem);
        let probe_seq = (idx as u64).wrapping_add(1);
        handles.push(tokio::spawn(async move {
            let _permit = sem_cl.acquire_owned().await.ok()?;
            let timeout = Duration::from_millis(250);
            let ipv4_opt = targets
                .quic_addrs
                .iter()
                .chain(targets.tcp_addrs.iter())
                .find_map(|a| match a.ip() {
                    std::net::IpAddr::V4(v4) => Some(v4),
                    _ => None,
                });
            let (tcp_rtt, quic_rtt, icmp_rtt) = tokio::join!(
                probe_tcp_rtt_us(&targets.tcp_addrs, timeout),
                probe_quic_vn_rtt_us(&targets.quic_addrs, probe_seq, timeout),
                async {
                    match ipv4_opt {
                        Some(v4) => probe_icmp_rtt_us(v4, (probe_seq as u16).max(1), timeout).await,
                        None => None,
                    }
                }
            );
            let best_us = [tcp_rtt, quic_rtt, icmp_rtt]
                .into_iter()
                .flatten()
                .min()
                .unwrap_or(LEADER_PROBE_TIMEOUT_SENTINEL_US);
            Some((pk_owned, best_us))
        }));
    }
    let mut out = HashMap::with_capacity(handles.len());
    for h in handles {
        if let Ok(Some((pk, rtt_us))) = h.await {
            out.insert(pk, rtt_us);
        }
    }
    Ok((out, client_metas))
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

async fn fetch_slot_leaders_with_hint(
    client: &reqwest::Client,
    rpc_url: &str,
    limit: u64,
    ram_slot_hint: u64,
) -> std::result::Result<(u64, Vec<String>), String> {
    let slot = match fetch_current_slot(client, rpc_url).await {
        Ok(s) if s > 0 => s.max(ram_slot_hint),
        Err(_) if ram_slot_hint > 0 => ram_slot_hint,
        Err(e) => return Err(e),
        Ok(_) => return Err("zero slot".to_string()),
    };

    let leaders_req = json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": "getSlotLeaders",
        "params": [slot, limit]
    });
    let leaders_resp: serde_json::Value =
        post_json_with_429_backoff(client, rpc_url, &leaders_req).await?;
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
    fn leader_pubkey_bytes_returns_exact_key_in_window_and_none_outside() {
        let tracker = LeaderScheduleTracker::new();
        let pk = [0x37u8; 32];
        let b58 = bs58::encode(pk).into_string();
        tracker.update(LeaderScheduleSnapshot {
            start_slot: 100,
            slot_leaders: vec![b58],
            jito_identities: HashSet::new(),
            updated_at_ms: 1,
        });
        assert_eq!(tracker.leader_pubkey_bytes(99), None);
        assert_eq!(tracker.leader_pubkey_bytes(100), Some(pk));
        assert_eq!(tracker.leader_pubkey_bytes(101), None);
    }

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
        assert_eq!(tracker.is_jito_arrival_slot(200, 100, arb_config::DEFAULT_SLOT_DURATION_MS), Some(false));
        assert_eq!(tracker.is_jito_arrival_slot(200, 200, arb_config::DEFAULT_SLOT_DURATION_MS), Some(true));
        assert_eq!(tracker.is_jito_arrival_slot(200, 350, arb_config::DEFAULT_SLOT_DURATION_MS), Some(true));
        assert_eq!(tracker.is_jito_arrival_slot(201, 350, arb_config::DEFAULT_SLOT_DURATION_MS), Some(false));

        // RTT-based BlockRazor EV k gating:
        assert_eq!(tracker.arrival_leader_br_ev_k(200, 80, arb_config::DEFAULT_SLOT_DURATION_MS, true), Some(2));
        assert_eq!(tracker.arrival_leader_br_ev_k(200, 80, arb_config::DEFAULT_SLOT_DURATION_MS, false), Some(3));
        // Mid-RTT (75 ms): allowed only on early Shred (<=140ms, no handoff) with strict k=4
        assert_eq!(tracker.arrival_leader_br_ev_k(202, 100, arb_config::DEFAULT_SLOT_DURATION_MS, true), Some(4));
        assert_eq!(tracker.arrival_leader_br_ev_k(202, 160, arb_config::DEFAULT_SLOT_DURATION_MS, true), None);
        assert_eq!(tracker.arrival_leader_br_ev_k(202, 100, arb_config::DEFAULT_SLOT_DURATION_MS, false), None);
        // Far leader (>95 ms): blocked on current slot, but on handoff (slot 203 >= 280ms) checks slot 204 (JitoEU 15ms)
        assert_eq!(tracker.arrival_leader_br_ev_k(203, 100, arb_config::DEFAULT_SLOT_DURATION_MS, true), None);
        assert_eq!(tracker.arrival_leader_br_ev_k(203, 300, arb_config::DEFAULT_SLOT_DURATION_MS, true), Some(2));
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
        assert_eq!(tracker.arrival_leader_br_ev_k(436_946_064, 80, arb_config::DEFAULT_SLOT_DURATION_MS, true), Some(2));
        assert_eq!(tracker.arrival_leader_br_ev_k(436_946_067, 80, arb_config::DEFAULT_SLOT_DURATION_MS, true), Some(2));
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
        assert_eq!(tracker.is_jito_arrival_slot(436_946_064, 50, arb_config::DEFAULT_SLOT_DURATION_MS), Some(true));
        assert_eq!(tracker.is_jito_arrival_slot(436_946_065, 50, arb_config::DEFAULT_SLOT_DURATION_MS), Some(false));
        // Gap slot 436_946_068 (dropped because empty identity) must fail open (None / default_k).
        assert_eq!(tracker.is_jito_arrival_slot(436_946_068, 50, arb_config::DEFAULT_SLOT_DURATION_MS), None);
        assert_eq!(tracker.arrival_leader_br_ev_k(436_946_068, 50, arb_config::DEFAULT_SLOT_DURATION_MS, true), Some(2));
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
        assert_eq!(tracker.arrival_leader_br_ev_k(500_000, 80, arb_config::DEFAULT_SLOT_DURATION_MS, true), Some(2));
        assert_eq!(tracker.arrival_leader_br_ev_k(500_000, 80, arb_config::DEFAULT_SLOT_DURATION_MS, false), Some(3));
        // APAC & US-West non-ICMP: never granted local profile.
        assert_eq!(tracker.arrival_leader_br_ev_k(500_001, 80, arb_config::DEFAULT_SLOT_DURATION_MS, true), None);
        assert_eq!(tracker.arrival_leader_br_ev_k(500_002, 80, arb_config::DEFAULT_SLOT_DURATION_MS, true), None);
        // US-East non-ICMP: Mid tier (k=4 only on early shred <= 140ms, None on Geyser/late shred).
        assert_eq!(tracker.arrival_leader_br_ev_k(500_003, 80, arb_config::DEFAULT_SLOT_DURATION_MS, true), Some(4));
        assert_eq!(tracker.arrival_leader_br_ev_k(500_003, 180, arb_config::DEFAULT_SLOT_DURATION_MS, true), None);
        assert_eq!(tracker.arrival_leader_br_ev_k(500_003, 80, arb_config::DEFAULT_SLOT_DURATION_MS, false), None);
        // ICMP replied wins over leaderRegion even if leaderRegion says APAC.
        assert_eq!(tracker.arrival_leader_br_ev_k(500_004, 80, arb_config::DEFAULT_SLOT_DURATION_MS, true), Some(2));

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
        assert_eq!(tracker.arrival_leader_swqos_ev_k(300, 90, arb_config::DEFAULT_SLOT_DURATION_MS, true), Some(2));
        assert_eq!(tracker.arrival_leader_swqos_ev_k(300, 90, arb_config::DEFAULT_SLOT_DURATION_MS, false), Some(3));
        // Mid US-East: SWQoS stays open on BOTH Shred (<=180ms -> k=4) & Geyser (<=220ms -> k=5),
        // even though BlockRazor gates Mid Geyser.
        assert_eq!(tracker.arrival_leader_swqos_ev_k(302, 160, arb_config::DEFAULT_SLOT_DURATION_MS, true), Some(4));
        assert_eq!(tracker.arrival_leader_swqos_ev_k(302, 200, arb_config::DEFAULT_SLOT_DURATION_MS, false), Some(5));
        assert_eq!(tracker.arrival_leader_swqos_ev_k(302, 240, arb_config::DEFAULT_SLOT_DURATION_MS, false), None);
        assert_eq!(tracker.arrival_leader_br_ev_k(302, 200, arb_config::DEFAULT_SLOT_DURATION_MS, false), None);
        // Geo-fallback Mid (e.g. icmpReplied=false) obeys same Mid policy
        assert_eq!(tracker.arrival_leader_swqos_ev_k(304, 200, arb_config::DEFAULT_SLOT_DURATION_MS, false), Some(5));
        // Far APAC: Shred allowed early (<=120ms -> k=6), Geyser skipped, handoff switches to 304 (GeoMid)
        assert_eq!(tracker.arrival_leader_swqos_ev_k(303, 100, arb_config::DEFAULT_SLOT_DURATION_MS, true), Some(6));
        assert_eq!(tracker.arrival_leader_swqos_ev_k(303, 140, arb_config::DEFAULT_SLOT_DURATION_MS, true), None);
        assert_eq!(tracker.arrival_leader_swqos_ev_k(303, 100, arb_config::DEFAULT_SLOT_DURATION_MS, false), None);
        assert_eq!(tracker.arrival_leader_swqos_ev_k(303, 300, arb_config::DEFAULT_SLOT_DURATION_MS, false), Some(5));
    }

    #[test]
    fn stage2a_fail_closed_leader_policy_and_mod4_handoff_guard_and_cluster_node_addrs() {
        let tracker = LeaderScheduleTracker::new();
        // Empty schedule: Fail-Closed returns None; non-Fail-Closed returns Tier-2 fallback (17_000).
        assert_eq!(
            tracker.arrival_leader_swqos_stage2a_policy(482_303_221, 50, false, true, 25, true),
            None
        );
        assert_eq!(
            tracker.arrival_leader_swqos_stage2a_policy(482_303_221, 50, false, false, 25, true),
            Some(17_000)
        );

        // Populate slots 482_303_264..=482_303_271:
        // - 264..=267 (`267 % 4 == 3`): Frankfurt leader (`rtt = 85 us`, Tier 1 <= 12ms -> k_bps = 11_500)
        // - 268..=271 (`268 % 4 == 0`): Tokyo leader (`rtt = 212_000 us` > 25ms -> blocked!)
        // - 272..=275: Dublin leader (`rtt = 18_438 us`, Tier 2 12..=25ms -> k_bps = 17_000)
        // - 276..=279: Unknown RTT leader -> blocked when fail_closed_on_unknown_rtt = true!
        let mut leaders = Vec::new();
        leaders.extend(std::iter::repeat_n("FRA_COLO".to_string(), 4));
        leaders.extend(std::iter::repeat_n("TYO_FAR".to_string(), 4));
        leaders.extend(std::iter::repeat_n("DUB_EU".to_string(), 4));
        leaders.extend(std::iter::repeat_n("UNKNOWN_ID".to_string(), 4));
        tracker.update(LeaderScheduleSnapshot {
            start_slot: 482_303_264,
            slot_leaders: leaders,
            jito_identities: HashSet::new(),
            updated_at_ms: 1,
        });
        let mut rtts = HashMap::new();
        rtts.insert("FRA_COLO".to_string(), 85); // 0.085 ms colocation (< 300 us!)
        rtts.insert("TYO_FAR".to_string(), 212_000);
        rtts.insert("DUB_EU".to_string(), 18_438);
        tracker.update_leader_rtts(rtts);

        // Slot 265 (`265 % 4 == 1`, Frankfurt): Tier 1 (`11_500`)
        assert_eq!(
            tracker.arrival_leader_swqos_stage2a_policy(482_303_265, 90, false, true, 25, true),
            Some(11_500)
        );
        // Slot 267 (`267 % 4 == 3`, handoff to Tokyo at 268!):
        // Early in slot (`< 150 ms` Geyser) lands inside EU slot 267 -> Tier 1 (`11_500`);
        // once `>= 150 ms` handoff window is reached -> MUST be blocked (`None`)!
        assert_eq!(
            tracker.arrival_leader_swqos_stage2a_policy(482_303_267, 40, false, true, 25, true),
            Some(11_500)
        );
        assert_eq!(
            tracker.arrival_leader_swqos_stage2a_policy(482_303_267, 149, false, true, 25, true),
            Some(11_500)
        );
        assert_eq!(
            tracker.arrival_leader_swqos_stage2a_policy(482_303_267, 150, false, true, 25, true),
            None
        );
        // Slot 268 (Tokyo): blocked!
        assert_eq!(
            tracker.arrival_leader_swqos_stage2a_policy(482_303_268, 20, false, true, 25, true),
            None
        );
        // Slot 273 (Dublin, 18.4ms): Tier 2 (`17_000`)
        assert_eq!(
            tracker.arrival_leader_swqos_stage2a_policy(482_303_273, 120, false, true, 25, true),
            Some(17_000)
        );
        // Slot 275 (`275 % 4 == 3`, handoff to UNKNOWN_ID at 276):
        // Early (`50 ms < 150 ms`) admitted as Dublin Tier-2 (`17_000`); at handoff (`150 ms`) blocked!
        assert_eq!(
            tracker.arrival_leader_swqos_stage2a_policy(482_303_275, 50, false, true, 25, true),
            Some(17_000)
        );
        assert_eq!(
            tracker.arrival_leader_swqos_stage2a_policy(482_303_275, 150, false, true, 25, true),
            None
        );
        // Slot 276 (UNKNOWN_ID): blocked under Fail-Closed!
        assert_eq!(
            tracker.arrival_leader_swqos_stage2a_policy(482_303_276, 30, false, true, 25, true),
            None
        );

        // Verify `getClusterNodes` parser extracts `gossip` + `tpu` even when `rpc` is null, and rejects loopback/private IPs!
        let node = json!({
            "pubkey": "FRA_COLO",
            "gossip": "185.191.118.11:8000",
            "rpc": null,
            "tpu": "185.191.118.11:8004",
            "serveRepair": "127.0.0.1:8008"
        });
        let addrs = extract_routable_cluster_node_addrs(&node);
        assert_eq!(addrs.len(), 2);
        assert_eq!(addrs[0].to_string(), "185.191.118.11:8000");
        assert_eq!(addrs[1].to_string(), "185.191.118.11:8004");

        // Continuous T_marge(RTT / 2) check:
        // Dublin (`18.438 ms` -> one-way `ceil(18.438 / 2) = 10 ms`):
        // Geyser budget `305 ms` -> `10 + 25 = 35 ms` overhead => max age `270 ms`:
        assert_eq!(
            tracker.arrival_leader_swqos_stage2a_policy(482_303_273, 270, false, true, 25, true),
            Some(17_000)
        );
        assert_eq!(
            tracker.arrival_leader_swqos_stage2a_policy(482_303_273, 271, false, true, 25, true),
            None
        );

        // ShredStream Fail-Closed EU parity check (no fail-open bypass!):
        // Tier 1 Frankfurt (`k_bps = 10_000`); on `slot % 4 == 3` (`267`), early Shred (`0..189 ms`)
        // lands inside EU slot 267 (`Some(10_000)`), while `>= 190 ms` handoff to Tokyo is blocked (`None`),
        // and timeout sentinel (`250_001`) fails closed:
        let mut rtts2 = tracker.rtt_us_by_identity.load_full().as_ref().clone();
        rtts2.insert("UNKNOWN_ID".to_string(), LEADER_PROBE_TIMEOUT_SENTINEL_US);
        tracker.update_leader_rtts(rtts2);
        assert_eq!(
            tracker.arrival_leader_swqos_stage2a_policy(482_303_265, 100, true, true, 25, true),
            Some(10_000)
        );
        assert_eq!(
            tracker.arrival_leader_swqos_stage2a_policy(482_303_267, 40, true, true, 25, true),
            Some(10_000)
        );
        assert_eq!(
            tracker.arrival_leader_swqos_stage2a_policy(482_303_267, 189, true, true, 25, true),
            Some(10_000)
        );
        assert_eq!(
            tracker.arrival_leader_swqos_stage2a_policy(482_303_267, 190, true, true, 25, true),
            None
        );
        assert_eq!(
            tracker.arrival_leader_swqos_stage2a_policy(482_303_268, 20, true, true, 25, true),
            None
        );
        assert_eq!(
            tracker.arrival_leader_swqos_stage2a_policy(482_303_273, 50, true, true, 25, true),
            Some(15_000)
        );
        assert_eq!(
            tracker.arrival_leader_swqos_stage2a_policy(482_303_276, 10, true, true, 25, true),
            None
        );
    }

    #[test]
    fn quic_version_negotiation_probe_packet_layout() {
        let dcid = [1, 2, 3, 4, 5, 6, 7, 8];
        let scid = [9, 8, 7, 6, 5, 4, 3, 2];
        let pkt = build_quic_version_negotiation_probe(dcid, scid);
        assert_eq!(pkt.len(), 1200);
        assert_eq!(pkt[0] & 0xC0, 0xC0);
        assert_eq!(&pkt[1..5], &0x0a0a_0a0au32.to_be_bytes());
        assert_eq!(pkt[5], 8);
        assert_eq!(&pkt[6..14], &dcid);
        assert_eq!(pkt[14], 8);
        assert_eq!(&pkt[15..23], &scid);
        assert!(is_quic_version_negotiation_reply(&[0x80, 0, 0, 0, 0, 8, 1]));
        assert!(!is_quic_version_negotiation_reply(&[0xC0, 0, 0, 0, 1, 8, 1]));
    }

    #[test]
    fn parse_leader_client_meta_classifies_numeric_string_and_version_fallbacks() {
        let fd = parse_leader_client_meta(&json!({"clientId": 5, "version": "0.700.0"}));
        assert_eq!(fd.kind, LeaderClientKind::Firedancer);
        assert!(!fd.is_jito_or_bam_client);

        let frank = parse_leader_client_meta(&json!({"clientId": 2, "version": "0.600.0"}));
        assert_eq!(frank.kind, LeaderClientKind::Frankendancer);
        assert!(!frank.is_jito_or_bam_client);

        let jito = parse_leader_client_meta(&json!({"clientId": 1, "version": "2.2.1"}));
        assert_eq!(jito.kind, LeaderClientKind::Agave);
        assert!(jito.is_jito_or_bam_client);

        let bam_str = parse_leader_client_meta(&json!({"clientId": "FireBAM", "version": "0.800.1"}));
        assert_eq!(bam_str.kind, LeaderClientKind::Firedancer);
        assert!(bam_str.is_jito_or_bam_client);

        let harm_agave = parse_leader_client_meta(&json!({"clientId": "HarmonicAgave", "version": "3.0.1"}));
        assert_eq!(harm_agave.kind, LeaderClientKind::Agave);
        assert!(!harm_agave.is_jito_or_bam_client);

        let harm_fd = parse_leader_client_meta(&json!({"clientId": "HarmonicFiredancer", "version": "0.801.0"}));
        assert_eq!(harm_fd.kind, LeaderClientKind::Firedancer);
        assert!(!harm_fd.is_jito_or_bam_client);

        let ver_fallback = parse_leader_client_meta(&json!({"version": "0.502.3"}));
        assert_eq!(ver_fallback.kind, LeaderClientKind::Frankendancer);
        assert!(!ver_fallback.is_jito_or_bam_client);

        let empty = parse_leader_client_meta(&json!({}));
        assert_eq!(empty.kind, LeaderClientKind::Unknown);
        assert!(!empty.is_jito_or_bam_client);
    }

    #[test]
    fn arrival_leader_client_meta_and_block_engine_capable_slot_cover_all_clients_and_handoff() {
        let tracker = LeaderScheduleTracker::new();
        // Empty schedule -> None
        assert_eq!(tracker.arrival_leader_client_meta(500, 100, arb_config::DEFAULT_SLOT_DURATION_MS), None);
        assert_eq!(tracker.is_block_engine_capable_slot(500, 100, arb_config::DEFAULT_SLOT_DURATION_MS), None);

        // Zero Kobe / Jito identities populated: pure getClusterNodes client meta classification!
        tracker.update(LeaderScheduleSnapshot {
            start_slot: 500,
            slot_leaders: vec![
                "LeaderAgave".into(),         // 500
                "LeaderFrankendancer".into(), // 501
                "LeaderFiredancer".into(),    // 502
                "LeaderJitoLabs".into(),      // 503
                "LeaderAgaveBam".into(),      // 504
                "LeaderFireBam".into(),       // 505
                "LeaderUnknownMeta".into(),   // 506 (missing from client_meta_by_identity)
            ],
            jito_identities: HashSet::new(),
            updated_at_ms: 1,
        });
        let mut metas = HashMap::new();
        metas.insert(
            "LeaderAgave".into(),
            parse_leader_client_meta(&json!({"clientId": "Agave", "version": "3.0.1"})),
        );
        metas.insert(
            "LeaderFrankendancer".into(),
            parse_leader_client_meta(&json!({"clientId": 2, "version": "0.600.0"})),
        );
        metas.insert(
            "LeaderFiredancer".into(),
            parse_leader_client_meta(&json!({"clientId": 5, "version": "0.700.0"})),
        );
        metas.insert(
            "LeaderJitoLabs".into(),
            parse_leader_client_meta(&json!({"clientId": "JitoLabs", "version": "2.2.1"})),
        );
        metas.insert(
            "LeaderAgaveBam".into(),
            parse_leader_client_meta(&json!({"clientId": "AgaveBam", "version": "3.0.2"})),
        );
        metas.insert(
            "LeaderFireBam".into(),
            parse_leader_client_meta(&json!({"clientId": "FireBAM", "version": "0.800.1"})),
        );
        tracker.update_leader_client_metas(metas);

        // Non-block-engine clients
        assert_eq!(
            tracker.arrival_leader_client_meta(500, 100, arb_config::DEFAULT_SLOT_DURATION_MS),
            Some(LeaderClientMeta {
                kind: LeaderClientKind::Agave,
                is_jito_or_bam_client: false,
            })
        );
        assert_eq!(tracker.is_block_engine_capable_slot(500, 100, arb_config::DEFAULT_SLOT_DURATION_MS), Some(false));

        assert_eq!(
            tracker.arrival_leader_client_meta(501, 100, arb_config::DEFAULT_SLOT_DURATION_MS),
            Some(LeaderClientMeta {
                kind: LeaderClientKind::Frankendancer,
                is_jito_or_bam_client: false,
            })
        );
        assert_eq!(tracker.is_block_engine_capable_slot(501, 100, arb_config::DEFAULT_SLOT_DURATION_MS), Some(false));

        assert_eq!(
            tracker.arrival_leader_client_meta(502, 100, arb_config::DEFAULT_SLOT_DURATION_MS),
            Some(LeaderClientMeta {
                kind: LeaderClientKind::Firedancer,
                is_jito_or_bam_client: false,
            })
        );
        assert_eq!(tracker.is_block_engine_capable_slot(502, 100, arb_config::DEFAULT_SLOT_DURATION_MS), Some(false));

        // Block-engine capable clients: JitoLabs, AgaveBam, FireBAM
        assert_eq!(
            tracker.arrival_leader_client_meta(503, 100, arb_config::DEFAULT_SLOT_DURATION_MS),
            Some(LeaderClientMeta {
                kind: LeaderClientKind::Agave,
                is_jito_or_bam_client: true,
            })
        );
        assert_eq!(tracker.is_block_engine_capable_slot(503, 100, arb_config::DEFAULT_SLOT_DURATION_MS), Some(true));

        assert_eq!(
            tracker.arrival_leader_client_meta(504, 100, arb_config::DEFAULT_SLOT_DURATION_MS),
            Some(LeaderClientMeta {
                kind: LeaderClientKind::Agave,
                is_jito_or_bam_client: true,
            })
        );
        assert_eq!(tracker.is_block_engine_capable_slot(504, 100, arb_config::DEFAULT_SLOT_DURATION_MS), Some(true));

        assert_eq!(
            tracker.arrival_leader_client_meta(505, 100, arb_config::DEFAULT_SLOT_DURATION_MS),
            Some(LeaderClientMeta {
                kind: LeaderClientKind::Firedancer,
                is_jito_or_bam_client: true,
            })
        );
        assert_eq!(tracker.is_block_engine_capable_slot(505, 100, arb_config::DEFAULT_SLOT_DURATION_MS), Some(true));

        // Handoff cutoff (`400 - 55 = 345 ms`): slot 502 (Firedancer, false) -> slot 503 (JitoLabs, true)
        assert_eq!(tracker.is_block_engine_capable_slot(502, 344, arb_config::DEFAULT_SLOT_DURATION_MS), Some(false));
        assert_eq!(
            tracker.arrival_leader_client_meta(502, 345, arb_config::DEFAULT_SLOT_DURATION_MS),
            Some(LeaderClientMeta {
                kind: LeaderClientKind::Agave,
                is_jito_or_bam_client: true,
            })
        );
        assert_eq!(tracker.is_block_engine_capable_slot(502, 345, arb_config::DEFAULT_SLOT_DURATION_MS), Some(true));

        // Unknown leader (missing metadata) and out-of-range slot -> None
        assert_eq!(tracker.arrival_leader_client_meta(506, 100, arb_config::DEFAULT_SLOT_DURATION_MS), None);
        assert_eq!(tracker.is_block_engine_capable_slot(506, 100, arb_config::DEFAULT_SLOT_DURATION_MS), None);
        assert_eq!(tracker.arrival_leader_client_meta(499, 100, arb_config::DEFAULT_SLOT_DURATION_MS), None);
        assert_eq!(tracker.is_block_engine_capable_slot(507, 100, arb_config::DEFAULT_SLOT_DURATION_MS), None);
    }

    #[test]
    fn p1_1_icmp_echo_reply_matcher_ignores_non_echo_and_wrong_seq() {
        let mut ok_pkt = [0u8; 16];
        ok_pkt[0] = 0; // ICMP Echo Reply
        ok_pkt[6..8].copy_from_slice(&42u16.to_be_bytes());
        assert!(is_matching_icmp_echo_reply(&ok_pkt, 42));
        assert!(!is_matching_icmp_echo_reply(&ok_pkt, 43));

        let mut wrong_type = ok_pkt;
        wrong_type[0] = 3; // Destination Unreachable
        assert!(!is_matching_icmp_echo_reply(&wrong_type, 42));
        assert!(!is_matching_icmp_echo_reply(&ok_pkt[..7], 42));
    }
}
