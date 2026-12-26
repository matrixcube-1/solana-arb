//! Module A — Long-Tail Curation Engine (`8 Hard Filters` + `MEV_Score` + ALT Pre-Warming + `ArcSwap`).
//!
//! Runs strictly off-hot-path on `SCHED_OTHER` (`arb_rt::pin_thread_to_cpus_except(brain_cpu)`)
//! every `6 min 40 s` to `15 min`, publishing immutable [`PoolUniverse`] snapshots into
//! `ArcSwap<PoolUniverse>` with `0 ns` lock penalty on the `< 2 ms` solver loop.

use crate::sources::{PoolDiscoverySource, RawDiscoveredPool};
use crate::token2022_shield::{inspect_mint_account_bytes, TOKEN_2022_PROGRAM_STR};
use anyhow::Result;
use arb_b2b_engine::{
    CuratedPoolMeta, ExecutableDex, PoolUniverse, SharedPoolUniverse,
    DEFAULT_CALIBRATED_REBATE_BPS,
};
use rustc_hash::{FxHashMap, FxHashSet};
use serde::{Deserialize, Serialize};
use solana_sdk::pubkey::Pubkey;
use std::path::Path;
use std::sync::Arc;

const CLMM_MAX_ABS_TICK: i32 = 443_636;

fn default_max_pools_per_mint() -> usize {
    8
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CuratorFilterConfig {
    pub min_tvl_usd: f64,
    pub max_tvl_usd: f64,
    pub min_quote_reserve_usd: f64,
    pub min_concentrated_active_band_2pct_usd: f64,
    pub min_volume_24h_usd: f64,
    pub min_volume_1h_usd: f64,
    pub min_swaps_30m: u32,
    pub min_distinct_signers_1h: u32,
    pub min_max_single_swap_usd_1h: f64,
    pub max_base_fee_ppm: u32,
    pub max_dlmm_avg_total_fee_ppm_1h: u32,
    pub max_curated_pools: usize,
    #[serde(default = "default_max_pools_per_mint")]
    pub max_pools_per_mint: usize,
    #[serde(default)]
    pub counterparty_pool_mode: bool,
    pub prewarm_array_radius: i32,
    pub reject_freeze_authority: bool,
    #[serde(default)]
    pub enabled_dexes: Vec<ExecutableDex>,
    /// Max WSOL/USDC hub bridge pools kept (deepest first) for 3-hop and hub-to-hub cycles.
    #[serde(default = "default_max_hub_bridge_pools")]
    pub max_hub_bridge_pools: usize,
}

fn default_max_hub_bridge_pools() -> usize {
    12
}

impl Default for CuratorFilterConfig {
    fn default() -> Self {
        Self {
            min_tvl_usd: 10_000.0,
            max_tvl_usd: 500_000.0,
            min_quote_reserve_usd: 3_000.0,
            min_concentrated_active_band_2pct_usd: 1_500.0,
            min_volume_24h_usd: 2_000.0,
            min_volume_1h_usd: 150.0,
            min_swaps_30m: 5,
            min_distinct_signers_1h: 10,
            min_max_single_swap_usd_1h: 100.0,
            max_base_fee_ppm: 10_000,
            max_dlmm_avg_total_fee_ppm_1h: 25_000,
            max_curated_pools: 2_500,
            max_pools_per_mint: default_max_pools_per_mint(),
            counterparty_pool_mode: false,
            prewarm_array_radius: 4,
            reject_freeze_authority: false,
            enabled_dexes: Vec::new(),
            max_hub_bridge_pools: default_max_hub_bridge_pools(),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CurationAuditReport {
    pub epoch_id: u64,
    pub total_raw_pools: usize,
    pub rejected_tvl: usize,
    pub rejected_quote_reserve: usize,
    pub rejected_active_band_depth: usize,
    pub rejected_velocity: usize,
    pub rejected_organic_quality: usize,
    pub rejected_fee_ceiling: usize,
    pub rejected_toxic_or_honeypot: usize,
    #[serde(default)]
    pub rejected_t22_shield: usize,
    #[serde(default)]
    pub rejected_honeypot_one_way: usize,
    #[serde(default)]
    pub rejected_no_two_way: usize,
    pub rejected_single_pool_topology: usize,
    pub evicted_two_zero_volume_cycles: usize,
    pub curated_mints: usize,
    pub curated_pools: usize,
    pub prewarmed_alt_arrays: usize,
}

pub struct GraphCurator {
    pub cfg: CuratorFilterConfig,
    pub wsol_mint: Pubkey,
    pub usdc_mint: Pubkey,
    epoch_counter: u64,
    zero_vol_streak: FxHashMap<Pubkey, u8>,
}

impl GraphCurator {
    pub fn new(cfg: CuratorFilterConfig, wsol_mint: Pubkey, usdc_mint: Pubkey) -> Self {
        Self {
            cfg,
            wsol_mint,
            usdc_mint,
            epoch_counter: 0,
            zero_vol_streak: FxHashMap::default(),
        }
    }

    fn non_hub_mint_of(&self, p: &RawDiscoveredPool) -> Option<Pubkey> {
        let a_is_hub = p.token_a_mint == self.wsol_mint || p.token_a_mint == self.usdc_mint;
        let b_is_hub = p.token_b_mint == self.wsol_mint || p.token_b_mint == self.usdc_mint;
        match (a_is_hub, b_is_hub) {
            (true, false) => Some(p.token_b_mint),
            (false, true) => Some(p.token_a_mint),
            (true, true) | (false, false) => None,
        }
    }

    /// Safe 5-DEX RT production envelope: `2,500–4,500` active pools (`~18k–35k` routes),
    /// scaling up to hard-capped `8,000` pools (`max_curated_pools`) with bounded array
    /// prewarming radius (`<= 2` above `3,500` pools) so Geyser & RPC hydration stay bounded.
    pub fn effective_prewarm_radius_for_pool_count(
        configured_radius: i32,
        planned_pools: usize,
    ) -> i32 {
        if planned_pools > 3_500 {
            configured_radius.clamp(1, 2)
        } else if planned_pools > 2_500 {
            configured_radius.clamp(1, 3)
        } else {
            configured_radius.max(1)
        }
    }

    /// Derive pre-warmed `TickArray` / `BinArray` PDAs around `active_tick_or_bin`:
    /// - `MeteoraDlmm` does NOT require `tick_or_bin_spacing` and pre-warms `±r.max(6)` `BinArray`s
    ///   (matching `AccountStore::build_at_slot_ro`'s `radius.max(6)`!).
    /// - `RaydiumClmm` & `OrcaWhirlpool` clamp array starts to protocol bounds `[-443_636..=443_636]`
    ///   so wide-spacing Splash Pools never pollute ALTs with out-of-bounds phantom PDAs.
    pub fn derive_prewarmed_arrays(&self, p: &RawDiscoveredPool) -> Vec<Pubkey> {
        self.derive_prewarmed_arrays_with_radius(p, self.cfg.prewarm_array_radius.max(1))
    }

    pub fn derive_prewarmed_arrays_with_radius(
        &self,
        p: &RawDiscoveredPool,
        radius: i32,
    ) -> Vec<Pubkey> {
        let Some(active) = p.active_tick_or_bin else {
            return Vec::new();
        };
        let pool_bytes = p.pool_pk.to_bytes();
        let r = radius.max(1);
        let mut out = Vec::new();
        match p.dex {
            ExecutableDex::RaydiumClmm => {
                let Some(spacing) = p.tick_or_bin_spacing.filter(|&s| s > 0) else {
                    return out;
                };
                let step = 60i32.saturating_mul(i32::from(spacing));
                let min_start = (-CLMM_MAX_ABS_TICK).div_euclid(step).saturating_mul(step);
                let max_start = CLMM_MAX_ABS_TICK.div_euclid(step).saturating_mul(step);
                let cur_start = active.div_euclid(step).saturating_mul(step);
                for k in -r..=r {
                    let start = cur_start.saturating_add(k.saturating_mul(step));
                    if (min_start..=max_start).contains(&start) {
                        if let Some(pk_b) = arb_quote_exact::pda::clmm_tick_array(&pool_bytes, start) {
                            let pk = Pubkey::from(pk_b);
                            if !out.contains(&pk) {
                                out.push(pk);
                            }
                        }
                    }
                }
                for &start64 in &p.non_contiguous_array_indices {
                    if let Ok(start) = i32::try_from(start64) {
                        if (min_start..=max_start).contains(&start) {
                            if let Some(pk_b) =
                                arb_quote_exact::pda::clmm_tick_array(&pool_bytes, start)
                            {
                                let pk = Pubkey::from(pk_b);
                                if !out.contains(&pk) {
                                    out.push(pk);
                                }
                            }
                        }
                    }
                }
            }
            ExecutableDex::OrcaWhirlpool => {
                let Some(spacing) = p.tick_or_bin_spacing.filter(|&s| s > 0) else {
                    return out;
                };
                let step = 88i32.saturating_mul(i32::from(spacing));
                let min_start = (-CLMM_MAX_ABS_TICK).div_euclid(step).saturating_mul(step);
                let max_start = CLMM_MAX_ABS_TICK.div_euclid(step).saturating_mul(step);
                let cur_start = active.div_euclid(step).saturating_mul(step);
                for k in -r..=r {
                    let start = cur_start.saturating_add(k.saturating_mul(step));
                    if (min_start..=max_start).contains(&start) {
                        if let Some(pk_b) =
                            arb_quote_exact::pda::whirlpool_tick_array(&pool_bytes, start)
                        {
                            out.push(Pubkey::from(pk_b));
                        }
                    }
                }
            }
            ExecutableDex::MeteoraDlmm => {
                let dlmm_r = i64::from(r.max(6));
                let cur_idx = i64::from(active).div_euclid(70);
                for k in -dlmm_r..=dlmm_r {
                    if let Some(pk_b) =
                        arb_quote_exact::pda::dlmm_bin_array(&pool_bytes, cur_idx + k)
                    {
                        let pk = Pubkey::from(pk_b);
                        if !out.contains(&pk) {
                            out.push(pk);
                        }
                    }
                }
                for &idx in &p.non_contiguous_array_indices {
                    if let Some(pk_b) = arb_quote_exact::pda::dlmm_bin_array(&pool_bytes, idx) {
                        let pk = Pubkey::from(pk_b);
                        if !out.contains(&pk) {
                            out.push(pk);
                        }
                    }
                }
            }
            _ => {}
        }
        out
    }

    pub async fn curate_from_sources(
        &mut self,
        sources: &[Arc<dyn PoolDiscoverySource>],
        current_slot: u64,
        calibrated_rebate_bps: Option<[u16; 4]>,
        shared_universe: &SharedPoolUniverse,
    ) -> Result<CurationAuditReport> {
        let mut raw_all: Vec<RawDiscoveredPool> = Vec::new();
        let mut seen_pks = FxHashSet::default();
        for src in sources {
            let batch = src.fetch_candidate_pools().await?;
            for p in batch {
                if seen_pks.insert(p.pool_pk) {
                    raw_all.push(p);
                }
            }
        }
        Ok(self.curate_raw_pools(
            raw_all,
            current_slot,
            calibrated_rebate_bps.unwrap_or(DEFAULT_CALIBRATED_REBATE_BPS),
            shared_universe,
        ))
    }

    pub fn curate_raw_pools(
        &mut self,
        raw_pools: Vec<RawDiscoveredPool>,
        current_slot: u64,
        calibrated_rebate_bps: [u16; 4],
        shared_universe: &SharedPoolUniverse,
    ) -> CurationAuditReport {
        self.epoch_counter += 1;
        let mut rep = CurationAuditReport {
            epoch_id: self.epoch_counter,
            total_raw_pools: raw_pools.len(),
            ..Default::default()
        };

        let mut seen_this_epoch: FxHashSet<Pubkey> = FxHashSet::default();
        let mut hub_bridge_candidates: Vec<(f64, CuratedPoolMeta)> = Vec::new();
        let mut survivors_by_mint: FxHashMap<Pubkey, Vec<RawDiscoveredPool>> = FxHashMap::default();
        let token2022_pk: Pubkey = TOKEN_2022_PROGRAM_STR.parse().expect("Token-2022 const");

        for p in raw_pools {
            if !p.dex.is_quoter_and_cpi_ready() {
                continue;
            }
            if !self.cfg.enabled_dexes.is_empty() && !self.cfg.enabled_dexes.contains(&p.dex) {
                continue;
            }
            // Reject IEEE-754 NaN / Inf metrics fail-closed before any comparison or scoring!
            if !p.tvl_usd.is_finite()
                || !p.quote_reserve_usd.is_finite()
                || !p.active_band_2pct_liquidity_usd.is_finite()
                || !p.volume_24h_usd.is_finite()
                || !p.volume_1h_usd.is_finite()
                || !p.max_single_swap_usd_1h.is_finite()
                || !p.intra_slot_volatility_ohlc.is_finite()
                || !p.implied_token_price_usd.is_finite()
            {
                rep.rejected_toxic_or_honeypot += 1;
                continue;
            }
            seen_this_epoch.insert(p.pool_pk);

            // Retain healthy WSOL/USDC hub bridge pools (sorted by active depth descending!)
            let is_hub_bridge = (p.token_a_mint == self.wsol_mint
                && p.token_b_mint == self.usdc_mint)
                || (p.token_a_mint == self.usdc_mint && p.token_b_mint == self.wsol_mint);
            if is_hub_bridge {
                let band_ok = p.dex.is_constant_product()
                    || p.active_band_2pct_liquidity_usd
                        >= self.cfg.min_concentrated_active_band_2pct_usd;
                let fee_ok = p.base_fee_ppm <= self.cfg.max_base_fee_ppm
                    && (p.dex != ExecutableDex::MeteoraDlmm
                        || p.avg_total_fee_ppm_1h <= self.cfg.max_dlmm_avg_total_fee_ppm_1h);
                if p.quote_reserve_usd >= self.cfg.min_quote_reserve_usd && band_ok && fee_ok {
                    let arrays = self.derive_prewarmed_arrays(&p);
                    hub_bridge_candidates.push((
                        p.active_band_2pct_liquidity_usd.max(p.quote_reserve_usd),
                        self.to_curated_meta(&p, arrays, u64::MAX),
                    ));
                }
                continue;
            }

            // 2-cycle consecutive zero-volume eviction tracker (classic per-pool mode only)
            if !self.cfg.counterparty_pool_mode && p.volume_1h_usd <= 0.0 && p.swaps_30m == 0 {
                let streak = self.zero_vol_streak.entry(p.pool_pk).or_insert(0);
                *streak = streak.saturating_add(1);
                if *streak >= 2 {
                    rep.evicted_two_zero_volume_cycles += 1;
                    continue;
                }
            } else {
                self.zero_vol_streak.remove(&p.pool_pk);
            }

            let Some(non_hub_mint) = self.non_hub_mint_of(&p) else {
                rep.rejected_single_pool_topology += 1;
                continue;
            };

            // Hard Filter #1: Long-Tail TVL window [10k$, 500k$]
            if !(p.tvl_usd >= self.cfg.min_tvl_usd && p.tvl_usd <= self.cfg.max_tvl_usd) {
                rep.rejected_tvl += 1;
                continue;
            }
            // Hard Filter #2: Base solvency (`WSOL` / `USDC` >= 3,000 USD)
            if p.quote_reserve_usd < self.cfg.min_quote_reserve_usd {
                rep.rejected_quote_reserve += 1;
                continue;
            }
            // Hard Filter #3: Concentrated active-band depth (±2.0% >= 1,500 USD on CLMM/DLMM)
            if !p.dex.is_constant_product()
                && p.active_band_2pct_liquidity_usd < self.cfg.min_concentrated_active_band_2pct_usd
            {
                rep.rejected_active_band_depth += 1;
                continue;
            }
            // Hard Filter #4: Floor volume & living velocity (per-pool in classic mode, mint-group in counterparty mode)
            if !self.cfg.counterparty_pool_mode
                && (p.volume_24h_usd < self.cfg.min_volume_24h_usd
                    || (p.volume_1h_usd < self.cfg.min_volume_1h_usd
                        && p.swaps_30m < self.cfg.min_swaps_30m))
            {
                rep.rejected_velocity += 1;
                continue;
            }
            // Hard Filter #5: Organic volume quality (per-pool in classic mode, mint-group in counterparty mode)
            if !self.cfg.counterparty_pool_mode
                && (p.distinct_signers_1h < self.cfg.min_distinct_signers_1h
                    || p.max_single_swap_usd_1h < self.cfg.min_max_single_swap_usd_1h)
            {
                rep.rejected_organic_quality += 1;
                continue;
            }
            // Hard Filter #6: Fee ceiling
            if p.base_fee_ppm > self.cfg.max_base_fee_ppm
                || (p.dex == ExecutableDex::MeteoraDlmm
                    && p.avg_total_fee_ppm_1h > self.cfg.max_dlmm_avg_total_fee_ppm_1h)
            {
                rep.rejected_fee_ceiling += 1;
                continue;
            }
            // Hard Filter #8: Anti-honeypot + SPL/Token-2022 TLV shield + Quoter Token-2022 support check
            if self.cfg.counterparty_pool_mode {
                let confirmed_one_way = (p.buy_count_1h >= 5 && p.sell_count_1h == 0)
                    || (p.sell_count_1h >= 5 && p.buy_count_1h == 0);
                if confirmed_one_way {
                    rep.rejected_toxic_or_honeypot += 1;
                    rep.rejected_honeypot_one_way += 1;
                    continue;
                }
            } else if p.buy_count_1h == 0 || p.sell_count_1h == 0 {
                rep.rejected_toxic_or_honeypot += 1;
                if p.buy_count_1h == 0 && p.sell_count_1h == 0 {
                    rep.rejected_no_two_way += 1;
                } else {
                    rep.rejected_honeypot_one_way += 1;
                }
                continue;
            }
            let uses_t22 = p.token_a_program == token2022_pk || p.token_b_program == token2022_pk;
            // `RaydiumV4` enforces SPL-only (`Tokenkeg`).
            // `PumpSwap`, `MeteoraDlmm` (`swap2`), `RaydiumCpmm` (`swap_base_input`),
            // `OrcaWhirlpool` (`swap_v2`), and `RaydiumClmm` (`swap_v2`) execute verified `0-bps` Token-2022!
            if uses_t22 && matches!(p.dex, ExecutableDex::RaydiumV4) {
                rep.rejected_toxic_or_honeypot += 1;
                rep.rejected_t22_shield += 1;
                continue;
            }
            if let Some((ref owner_str, ref mint_bytes)) = p.non_hub_mint_raw_account {
                let non_hub_prog = if non_hub_mint == p.token_a_mint {
                    p.token_a_program
                } else {
                    p.token_b_program
                };
                if owner_str.parse::<Pubkey>().ok() != Some(non_hub_prog)
                    || !inspect_mint_account_bytes(
                        owner_str,
                        mint_bytes,
                        self.cfg.reject_freeze_authority,
                    )
                    .is_safe()
                {
                    rep.rejected_toxic_or_honeypot += 1;
                    rep.rejected_t22_shield += 1;
                    continue;
                }
            } else if uses_t22 {
                rep.rejected_toxic_or_honeypot += 1;
                rep.rejected_t22_shield += 1;
                continue;
            }

            survivors_by_mint.entry(non_hub_mint).or_default().push(p);
        }

        // Prune dead pools from `zero_vol_streak` so map memory remains strictly bounded.
        self.zero_vol_streak
            .retain(|pk, _| seen_this_epoch.contains(pk));

        hub_bridge_candidates
            .sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        let has_hub_bridge = !hub_bridge_candidates.is_empty();

        // Hard Filter #7: Topological Cycle Condition + `MEV_Score(Mint)`
        struct ScoredMintGroup {
            score_scaled: u64,
            pools: Vec<RawDiscoveredPool>,
        }
        let mut ranked_groups: Vec<ScoredMintGroup> = Vec::new();

        for (_mint, mut group) in survivors_by_mint {
            if group.len() < 2 {
                rep.rejected_single_pool_topology += group.len();
                continue;
            }
            if self.cfg.counterparty_pool_mode {
                let any_vel = group.iter().any(|p| {
                    p.volume_24h_usd >= self.cfg.min_volume_24h_usd
                        && (p.volume_1h_usd >= self.cfg.min_volume_1h_usd
                            || p.swaps_30m >= self.cfg.min_swaps_30m)
                });
                if !any_vel {
                    rep.rejected_velocity += group.len();
                    continue;
                }
                let any_org = group.iter().any(|p| {
                    p.distinct_signers_1h >= self.cfg.min_distinct_signers_1h
                        && p.max_single_swap_usd_1h >= self.cfg.min_max_single_swap_usd_1h
                });
                if !any_org {
                    rep.rejected_organic_quality += group.len();
                    continue;
                }
                let any_two_way = group
                    .iter()
                    .any(|p| p.buy_count_1h > 0 && p.sell_count_1h > 0);
                if !any_two_way {
                    rep.rejected_toxic_or_honeypot += group.len();
                    rep.rejected_no_two_way += group.len();
                    continue;
                }
            }
            let max_per_mint = self.cfg.max_pools_per_mint.max(2);
            if group.len() > max_per_mint {
                group.sort_by(|a, b| {
                    b.volume_1h_usd
                        .total_cmp(&a.volume_1h_usd)
                        .then_with(|| b.quote_reserve_usd.total_cmp(&a.quote_reserve_usd))
                });
                let mut selected: Vec<RawDiscoveredPool> = Vec::with_capacity(max_per_mint);
                let mut seen_dex_hub: FxHashSet<(ExecutableDex, bool)> = FxHashSet::default();
                let mut leftover: Vec<RawDiscoveredPool> = Vec::new();
                for p in group {
                    let is_wsol =
                        p.token_a_mint == self.wsol_mint || p.token_b_mint == self.wsol_mint;
                    if selected.len() < max_per_mint && seen_dex_hub.insert((p.dex, is_wsol)) {
                        selected.push(p);
                    } else {
                        leftover.push(p);
                    }
                }
                for p in leftover {
                    if selected.len() >= max_per_mint {
                        break;
                    }
                    selected.push(p);
                }
                group = selected;
            }
            let wsol_count = group
                .iter()
                .filter(|p| p.token_a_mint == self.wsol_mint || p.token_b_mint == self.wsol_mint)
                .count();
            let usdc_count = group
                .iter()
                .filter(|p| p.token_a_mint == self.usdc_mint || p.token_b_mint == self.usdc_mint)
                .count();
            let has_routable_cycle =
                wsol_count >= 2 || usdc_count >= 2 || (wsol_count >= 1 && usdc_count >= 1 && has_hub_bridge);
            if !has_routable_cycle {
                rep.rejected_single_pool_topology += group.len();
                continue;
            }

            let total_vol_1h: f64 = group.iter().map(|p| p.volume_1h_usd).sum();
            let total_quote_usd: f64 = group
                .iter()
                .map(|p| p.quote_reserve_usd)
                .sum::<f64>()
                .max(1.0);
            let max_vol_ohlc: f64 = group
                .iter()
                .map(|p| p.intra_slot_volatility_ohlc.clamp(0.0, 2.0))
                .fold(0.001, f64::max);

            let mut min_p = f64::MAX;
            let mut max_p = 0.0_f64;
            for p in &group {
                if p.implied_token_price_usd > 0.0 {
                    min_p = min_p.min(p.implied_token_price_usd);
                    max_p = max_p.max(p.implied_token_price_usd);
                }
            }
            // Clamp `max_pair_spread_factor <= 5.0` so unit mismatches across feeds never explode ranking!
            let max_pair_spread_factor = if min_p > 0.0 && max_p >= min_p {
                (1.0 + ((max_p - min_p) / min_p) * 10.0).min(5.0)
            } else {
                1.0
            };

            let avg_fee_bps: f64 = (group
                .iter()
                .map(|p| f64::from(p.avg_total_fee_ppm_1h.max(p.base_fee_ppm)) / 100.0)
                .sum::<f64>()
                / (group.len() as f64))
                .max(1.0);
            let avg_roundtrip_fee_bps = 2.0 * avg_fee_bps;

            let fee_tier_bonus = if (20.0..=30.0).contains(&avg_fee_bps) {
                1.20
            } else {
                1.0
            };

            let mev_score = ((total_vol_1h / total_quote_usd)
                * max_vol_ohlc
                * max_pair_spread_factor
                * fee_tier_bonus)
                / avg_roundtrip_fee_bps;
            let score_scaled = if mev_score.is_finite() && mev_score > 0.0 {
                (mev_score * 1_000_000_000.0).min(u64::MAX as f64 / 2.0).round() as u64
            } else {
                0
            };

            ranked_groups.push(ScoredMintGroup {
                score_scaled,
                pools: group,
            });
        }

        ranked_groups.sort_by(|a, b| b.score_scaled.cmp(&a.score_scaled));

        let cap = self.cfg.max_curated_pools.max(2);
        let bridge_selected: Vec<CuratedPoolMeta> = hub_bridge_candidates
            .into_iter()
            .take(self.cfg.max_hub_bridge_pools)
            .map(|(_, bp)| bp)
            .take(cap)
            .collect();
        let mut planned_pools = bridge_selected.len();
        for grp in &ranked_groups {
            if planned_pools + grp.pools.len() <= cap {
                planned_pools += grp.pools.len();
            }
        }
        let eff_radius =
            Self::effective_prewarm_radius_for_pool_count(self.cfg.prewarm_array_radius, planned_pools);

        let mut final_pools: Vec<CuratedPoolMeta> = Vec::with_capacity(cap);
        for bp in bridge_selected {
            rep.prewarmed_alt_arrays += bp.prewarmed_arrays.len();
            final_pools.push(bp);
        }

        for grp in ranked_groups {
            if final_pools.len() + grp.pools.len() > cap {
                continue;
            }
            rep.curated_mints += 1;
            for p in &grp.pools {
                let arrays = self.derive_prewarmed_arrays_with_radius(p, eff_radius);
                rep.prewarmed_alt_arrays += arrays.len();
                final_pools.push(self.to_curated_meta(p, arrays, grp.score_scaled));
            }
        }

        rep.curated_pools = final_pools.len();
        let universe = PoolUniverse::from_curated_pools(
            rep.epoch_id,
            current_slot,
            final_pools,
            self.wsol_mint,
            self.usdc_mint,
            calibrated_rebate_bps,
        );
        shared_universe.store(Arc::new(universe));
        rep
    }

    fn to_curated_meta(
        &self,
        p: &RawDiscoveredPool,
        prewarmed_arrays: Vec<Pubkey>,
        score_scaled: u64,
    ) -> CuratedPoolMeta {
        CuratedPoolMeta {
            pool_pk: p.pool_pk,
            pool_b58: p.pool_pk.to_string(),
            dex: p.dex,
            program_id: p
                .dex
                .program_id_str()
                .parse()
                .expect("valid ExecutableDex program ID"),
            token_a_mint: p.token_a_mint,
            token_b_mint: p.token_b_mint,
            token_a_program: p.token_a_program,
            token_b_program: p.token_b_program,
            decimals_a: p.decimals_a,
            decimals_b: p.decimals_b,
            vault_a: p.vault_a,
            vault_b: p.vault_b,
            amm_config: p.amm_config,
            prewarmed_arrays,
            base_fee_ppm: p.base_fee_ppm,
            empirical_leg_cu_p99: if p.empirical_leg_cu_p99 > 0 {
                p.empirical_leg_cu_p99
            } else {
                p.dex.default_leg_cu_p99()
            },
            mev_score_scaled: score_scaled,
        }
    }

    pub fn export_universe_snapshot_json(universe: &PoolUniverse, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        let payload = serde_json::to_vec_pretty(&universe.pools)?;
        let mut tmp = path.as_os_str().to_os_string();
        tmp.push(".tmp");
        let tmp_path = std::path::PathBuf::from(tmp);
        std::fs::write(&tmp_path, payload)?;
        std::fs::rename(&tmp_path, path)?;
        Ok(())
    }
}
