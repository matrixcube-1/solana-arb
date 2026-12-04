//! arb-graph — Directed log-rate matrix W construction.
//!
//! Sources: quantum_brain/graph.rs (compilé, ln pre-calc)
//!        + Formule math/graph_builder.rs (EdgeInfo, synthetic guard)
//!
//! F6: Hub route W[i,j] = ln(bid[i]) - ln(ask[j]) + ln(1-fee[i]) + ln(1-fee[j])
//! F7: Diagonal W[i,i] = NEG_INF (FIX: was 0.0 in quantum_brain)
//! F8: Synthetic edges with NEG_INF guard
//! F9: MLOFI slippage pre-adjustment

pub mod cycle_dedup;
pub mod snapshot;
pub mod pipeline;
pub mod sizing;

pub use cycle_dedup::RecentPoolTracker;
pub use pipeline::{filter_non_overlapping_cycles, extract_cycle_pools};

use arb_math::NEG_INF;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// [JX/M5 PROD 2026-04-27 PHASE G' — TR2 fix] Maximum allowed
/// per-edge log-rate. Values above this are mathematically possible
/// only when a pool reports reserves of the form `(epsilon, very_large)`
/// — which never happens on a healthy mainnet pool but routinely
/// happens during cold-start or with mis-parsed accounts.
///
/// `5.0` corresponds to a per-edge yield factor of `e^5 ≈ 148×`. Any
/// real Solana DEX maxes out at ~10× per swap (the most pathological
/// memecoin pumps), so 148× is **20× past the realistic ceiling**.
///
/// Frankfurt soak 2026-04-27 observed cycle yields of `1.18e122 %`
/// (122-digit numbers). Those poisoned the tropical scan and
/// blew its latency from 5 ms to 10 s. Clamping here drops the
/// poisoned edges to NEG_INF before they can enter `W`, restoring
/// sub-100 ms scan times.
pub const MAX_LOG_RATE: f64 = 5.0;

/// [JX/M5 PROD 2026-04-27 PHASE G' — TR2 fix] Sanitise a log-rate
/// produced by `arb_math::cp_log_rate` / `clmm_log_rate` before it
/// is folded into `W`. Returns `NEG_INF` for non-finite values
/// (NaN, ±∞) and for values strictly above [`MAX_LOG_RATE`]; passes
/// through any other value unchanged.
///
/// This is the single upstream guard that protects the entire
/// downstream tropical pipeline from numerical poisoning. Keep it
/// branchless / inlined — it is on the hot edge-build path.
#[inline]
pub fn clamp_log_rate(r: f64) -> f64 {
    if r.is_finite() && r <= MAX_LOG_RATE {
        r
    } else {
        NEG_INF
    }
}

/// [`SYN-H01`] True when `dex` is a non-executable valuation-only venue
/// (`pumpswap`, `meteora_pools`) that has no Direct-CPI swap builder or exact
/// quoter and MUST NEVER overwrite a routable pool during `(u, v)` single-edge
/// compression or form synthetic execution edges.
#[inline]
pub fn is_valuation_only_dex(dex: &str) -> bool {
    matches!(dex, "pumpswap" | "meteora_pools")
}

/// [`SYN-H01`] True when `dex` is one of the 5 end-to-end executable Direct-CPI
/// + `arb-quote-exact` venues (including unmasked `"raydium_cpmm"`).
#[inline]
pub fn is_routable_dex(dex: &str) -> bool {
    matches!(
        dex,
        "raydium_v4" | "raydium_cpmm" | "raydium_clmm" | "orca_whirlpool" | "meteora_dlmm"
    )
}

/// [`SYN-H09`] Cycle-level joint-freshness gate.
///
/// Rejects a candidate cycle with `"JOINT_FRESHNESS_STALE"` when `max_lag > 0`
/// (`max_lag != u64::MAX`) and ANY of the following invariants fails:
/// 1. **Live Watermark Coherence**: Every leg must have a known `verified_slot`
///    within `[watermark_slot - max_lag, watermark_slot]`, and the spread across
///    legs (`max_verified - min_verified`) must be `<= max_lag`.
/// 2. **Trigger Freshness (Anti-Standing-Phantom)**: At least one leg in the
///    cycle must have mutated on-chain within `max_lag` slots of
///    `watermark_slot` (`watermark_slot - max_write_slot <= max_lag`). Quiet
///    Geyser-subscribed counter-legs pass via invariant (1) as long as a fresh
///    trigger leg moved, whereas motionless standing phantoms fail closed.
pub fn check_cycle_joint_freshness(
    leg_verified_slots: &[Option<u64>],
    leg_write_slots: &[Option<u64>],
    watermark_slot: u64,
    max_lag: u64,
) -> Result<(), &'static str> {
    if max_lag == 0 || max_lag == u64::MAX {
        return Ok(());
    }
    if leg_verified_slots.is_empty() || leg_verified_slots.len() != leg_write_slots.len() {
        return Err("JOINT_FRESHNESS_STALE");
    }
    let mut min_ver = u64::MAX;
    let mut max_ver = 0u64;
    for &vs in leg_verified_slots {
        let Some(v) = vs else {
            return Err("JOINT_FRESHNESS_STALE");
        };
        if v > watermark_slot && v.saturating_sub(watermark_slot) > max_lag {
            return Err("JOINT_FRESHNESS_STALE");
        }
        min_ver = min_ver.min(v);
        max_ver = max_ver.max(v);
    }
    if watermark_slot.saturating_sub(min_ver) > max_lag {
        return Err("JOINT_FRESHNESS_STALE");
    }
    if max_ver.saturating_sub(min_ver) > max_lag {
        return Err("JOINT_FRESHNESS_STALE");
    }
    let mut max_write: Option<u64> = None;
    for &ws in leg_write_slots {
        let Some(w) = ws else {
            return Err("JOINT_FRESHNESS_STALE");
        };
        max_write = Some(max_write.map_or(w, |cur| cur.max(w)));
    }
    let Some(freshest_write) = max_write else {
        return Err("JOINT_FRESHNESS_STALE");
    };
    if watermark_slot.saturating_sub(freshest_write) > max_lag {
        return Err("JOINT_FRESHNESS_STALE");
    }
    Ok(())
}

// ═══════════════════════════════════════════════════════
// Types
// ═══════════════════════════════════════════════════════

#[derive(Debug, Clone)]
pub struct EdgeInfo {
    pub log_rate: f64,
    pub dex: String,
    pub pool_ref: String,
    pub edge_type: u8, // 1=direct, 2=synthetic via hub
    pub fee_rate: f64,
    pub reserve_in: f64,
    /// [JX/M5 PROD 2026-04-27 PHASE H — G1 fix] For synthetic edges
    /// (`edge_type == 2`) this records the **mint index** of the hub
    /// that connects the two legs. For direct edges this is `None`.
    ///
    /// `expand_synthetic_path()` uses this field to splice the hub
    /// back into a cycle path before lookup, so each leg of the
    /// expanded path corresponds to a single direct pool.
    pub synth_hub_idx: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PoolMathType {
    ConstantProduct,    // CPMM: Raydium V4, CPMM, Meteora Pools
    ConcentratedLiq,    // CLMM: Raydium CLMM, Orca Whirlpool
    BinLiquidity,       // DLMM: Meteora DLMM
}

#[derive(Debug, Clone)]
pub struct PoolReserves {
    pub pool_address: String,
    pub dex: String,
    pub token_a_mint: String,
    pub token_b_mint: String,
    /// Reserves in **human units** (SOL, USDC, …) when
    /// `reserves_normalized`, else raw on-chain base units. On-chain
    /// values arrive as u64 base units whose scale depends on each
    /// mint's `decimals` — comparing them across mints without
    /// normalisation made `depth` meaningless (observed live:
    /// depth=4e12 "SOL" was raw base units, so C2/MLOFI/gate never
    /// bound anything).
    pub reserve_a: f64,
    pub reserve_b: f64,
    /// True once both mints' decimals were known at ingest (registry or
    /// RPC-fetched) and the reserves were divided through. `set_decimals`
    /// re-normalises pools that were ingested raw.
    pub reserves_normalized: bool,
    pub fee_rate: f64,
    pub liquidity_usd: f64,
    pub pool_math: PoolMathType,       // B1: determines which swap formula to use
    pub sqrt_price_x64: Option<u128>,  // B1: CLMM only
    pub liquidity: Option<u128>,       // B1: CLMM only
    /// JX/M2c-hot-loop: owner program of the pool account, propagated
    /// from `PoolUpdate::pool_program`. Empty string in legacy test
    /// fixtures and on the stub path. Used by
    /// `arb-executor::account_resolver::pool_info_from_pool_data` to
    /// build a `PoolInfo` without an additional RPC round-trip.
    pub pool_program: String,
    /// JX/M2c-hot-loop: pool source vault for token_a (`None` when the
    /// upstream parser does not surface it).
    pub vault_a: Option<String>,
    /// JX/M2c-hot-loop: pool destination vault for token_b.
    pub vault_b: Option<String>,
    /// [AUDIT #2] Initialized ticks for CLMM multi-range swap math.
    /// `None` or empty `ticks` → single-range fallback.
    pub clmm_tick_data: Option<arb_dex_parsers::ClmmTickData>,
    /// [AUDIT-FIX CLMM] Mint decimals as resolved at ingest
    /// (registry or RPC). CLMM math is dimensionally correct only in
    /// raw base units — `sqrt_price_x64` and `liquidity` are raw — so
    /// the graph converts human-unit probe amounts to raw, runs the
    /// V3 formulas, and converts the output back. `None` → the CLMM
    /// edge fails closed (a normalized pool always carries both).
    pub decimals_a: Option<u8>,
    pub decimals_b: Option<u8>,
    /// [AUDIT-FIX DLMM] Active bin id + step from the LbPair account.
    /// `BinLiquidity` edges price at the active bin
    /// `(1 + bin_step/10_000)^active_id` instead of the legacy
    /// constant-product fallback on aggregate vault totals.
    /// `None` for non-DLMM pools → BinLiquidity edges fail closed.
    pub active_id: Option<i32>,
    pub bin_step: Option<u16>,
    /// [AUDIT-4 P1.1b] `amm_config` account key for CPMM/CLMM pools —
    /// its streamed `trade_fee_rate` overrides `fee_rate` via
    /// `SnapshotService::apply_amm_config_fee`.
    pub amm_config: Option<String>,
}

pub struct GraphBuildResult {
    pub w: Vec<f64>,       // N×N flat row-major
    pub edge_types: Vec<u8>,
    pub edge_info: HashMap<(usize, usize), EdgeInfo>,
    /// Top alternative routable pools per directed pair `(u, v)`, sorted descending by `log_rate`.
    pub edge_alternatives: HashMap<(usize, usize), Vec<EdgeInfo>>,
    pub n: usize,
}

// ═══════════════════════════════════════════════════════
// F6: Build log-rate matrix from bid/ask/fee vectors
// Source: quantum_brain/graph.rs (pre-calc ln vectors)
// ═══════════════════════════════════════════════════════

/// Build W matrix from per-token bid, ask, fee vectors (hub-routed).
///
/// W[i,j] = ln(bid[i]) + ln(1-fee[i]) - ln(ask[j]) + ln(1-fee[j])
///
/// FIX F7: diagonal is NEG_INF (not 0.0)
pub fn build_log_matrix_from_vectors(
    bids: &[f64],
    asks: &[f64],
    fees: &[f64],
    n: usize,
) -> (Vec<f64>, Vec<u8>) {
    let mut w = vec![NEG_INF; n * n];
    let mut edge_types = vec![0u8; n * n];

    let ln_bid: Vec<f64> = bids
        .iter()
        .map(|&b| if b > 0.0 { b.ln() } else { NEG_INF })
        .collect();
    let ln_ask: Vec<f64> = asks
        .iter()
        .map(|&a| if a > 0.0 { a.ln() } else { f64::INFINITY })
        .collect();
    let ln_fee: Vec<f64> = fees.iter().map(|&f| (1.0 - f).ln()).collect();

    for i in 0..n {
        let base = ln_bid[i] + ln_fee[i];
        let row_offset = i * n;

        for j in 0..n {
            if i == j {
                // FIX F7: diagonal stays NEG_INF to prevent degenerate cycles
                continue;
            }
            let val = base - ln_ask[j] + ln_fee[j];
            if val.is_finite() {
                w[row_offset + j] = val;
                edge_types[row_offset + j] = 2;
            }
        }
    }

    (w, edge_types)
}

// ═══════════════════════════════════════════════════════
// Build from pool reserves (AMM-native, source: Formule math)
// ═══════════════════════════════════════════════════════

/// Build W matrix from AMM pool reserves with exact CPMM log-rate.
///
/// [AUDIT #5] `mlofi_k` controls the per-edge MLOFI slippage penalty:
/// `W[i,j] -= ln(1 + k·√(ref_i/reserve_i))` where `ref_i` is the probe
/// trade size already assumed for the edge (same input-token units as
/// `reserve_i`, so the ratio is a true utilisation fraction). Pass `0.0`
/// to disable. This prices an extra safety margin for impact not
/// captured by the pool's own curve model (stale reserves, toxic flow,
/// cross-venue depth uncertainty).
///
/// [AUDIT-FIX LIQ] `min_liquidity_usd`: pools whose measurable USD
/// depth (`liquidity_usd`, computed at ingest from the SOL/USDC side)
/// falls below the floor emit no edges. `0.0` disables. Unmeasurable
/// pools carry `liquidity_usd = 0` — a positive floor excludes them
/// (fail-closed: don't route size through pools we cannot price).
pub fn build_log_matrix_from_pools(
    mints: &[String],
    pools: &HashMap<String, Vec<PoolReserves>>,
    ref_amount: f64,
    hub_indices: &[usize],
    synth_penalty_log: f64,
    mlofi_k: f64,
    price_fresh: Option<(&HashMap<String, Instant>, Duration)>,
    min_liquidity_usd: f64,
) -> GraphBuildResult {
    build_log_matrix_from_pools_routable(
        mints,
        pools,
        ref_amount,
        hub_indices,
        synth_penalty_log,
        mlofi_k,
        price_fresh,
        min_liquidity_usd,
        |dex| !is_valuation_only_dex(dex),
    )
}

/// [`SYN-H01`] Routable-priority variant of [`build_log_matrix_from_pools`].
///
/// Parallel pools on the same directed pair `(ia, ib)` are compressed into a
/// single edge WITHOUT allowing non-routable valuation-only pools (`!is_routable`,
/// e.g. `"pumpswap"`) to eclipse executable pools (`is_routable == true`):
/// * A routable pool replaces any existing non-routable edge unconditionally
///   (whenever its clamped `log_rate` is live) and competes with other routable
///   pools by `w_candidate > w_current`.
/// * A non-routable pool may ONLY populate `(ia, ib)` when no routable pool has
///   claimed `(ia, ib)` yet (retaining `sol_log_prices` valuation on unrouted
///   tokens), and NEVER participates in synthetic hub-edge construction (`F8`).
#[allow(clippy::too_many_arguments)]
pub fn build_log_matrix_from_pools_routable<F>(
    mints: &[String],
    pools: &HashMap<String, Vec<PoolReserves>>,
    ref_amount: f64,
    hub_indices: &[usize],
    synth_penalty_log: f64,
    mlofi_k: f64,
    price_fresh: Option<(&HashMap<String, Instant>, Duration)>,
    min_liquidity_usd: f64,
    is_routable: F,
) -> GraphBuildResult
where
    F: Fn(&str) -> bool,
{
    let n = mints.len();
    let mint_to_idx: HashMap<_, _> = mints
        .iter()
        .enumerate()
        .map(|(i, m)| (m.clone(), i))
        .collect();
    let mut w = vec![NEG_INF; n * n];
    let mut et = vec![0u8; n * n];
    let mut edge_routable = vec![false; n * n];
    let mut edge_info: HashMap<(usize, usize), EdgeInfo> = HashMap::new();
    let mut edge_alternatives: HashMap<(usize, usize), Vec<EdgeInfo>> = HashMap::new();

    let push_alt = |alts: &mut HashMap<(usize, usize), Vec<EdgeInfo>>,
                    pair: (usize, usize),
                    info: EdgeInfo| {
        const MAX_ALTS_PER_PAIR: usize = 3;
        let list = alts.entry(pair).or_default();
        if let Some(existing) = list.iter_mut().find(|e| e.pool_ref == info.pool_ref) {
            if info.log_rate > existing.log_rate {
                *existing = info;
            }
        } else {
            list.push(info);
        }
        list.sort_by(|a, b| {
            b.log_rate
                .partial_cmp(&a.log_rate)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        list.truncate(MAX_ALTS_PER_PAIR);
    };

    // Direct edges from pools (keep best routable rate per direction;
    // valuation-only pools can never eclipse routable pools)
    for pool_list in pools.values() {
        for p in pool_list {
            let Some(&ia) = mint_to_idx.get(&p.token_a_mint) else {
                continue;
            };
            let Some(&ib) = mint_to_idx.get(&p.token_b_mint) else {
                continue;
            };
            let p_routable = is_routable(&p.dex);

            // [AUDIT 2026-11-03] Fail-closed on unresolved decimals:
            // a pool whose reserves are still raw base units has an
            // implied rate off by 10^(dec_b - dec_a) per leg, and the
            // error does NOT cancel on mixed cycles (normalized pool
            // on one leg, raw on another) nor through `sol_contrib`
            // hub pricing — live runs showed these as reproducible
            // ≥20% alpha-cap phantoms (87/93 selected cycles on ~1 700
            // unresolved-decimal pools). Skip at edge-build; the pool
            // re-enters once `set_decimals` normalises both mints.
            if !p.reserves_normalized {
                continue;
            }

            // [AUDIT 2026-11-03] Freshness bound: skip pools whose
            // price-relevant data is older than the TTL — stale prices
            // produce phantom cycles that fill the scan top_k (live:
            // +98 trillion% "best" candidates, phantom depth=3e4 SOL).
            // Missing timestamp = never refreshed → also excluded
            // (fail-closed). `Duration::ZERO` disables the check.
            if let Some((updated, max_age)) = price_fresh {
                if !max_age.is_zero() {
                    match updated.get(&p.pool_address) {
                        Some(t) if t.elapsed() <= max_age => {}
                        _ => continue,
                    }
                }
            }

            // [AUDIT-FIX LIQ] Depth floor — measurable USD liquidity
            // only; 0 disables. Unmeasurable pools (liquidity_usd = 0)
            // drop under any positive floor.
            if min_liquidity_usd > 0.0 && p.liquidity_usd < min_liquidity_usd {
                continue;
            }

            // [FEE-AUDIT 2026-11-04 — F0 FIX] Fail closed on unproven fee.
            // A leg priced with fee_rate==0 undercharges the swap → phantom
            // alpha in the graph. None of the routed DEXes charges zero; a
            // pool whose parser emitted 0 (unparsed/absent fee field) is
            // excluded until a real fee is proven. `!(>0)` also fails NaN.
            if !(p.fee_rate > 0.0) {
                continue;
            }

            // A → B — reserves normalised to human units.
            let ra = p.reserve_a;
            let rb = p.reserve_b;
            let ref_a = if hub_indices.contains(&ia) {
                ref_amount
            } else if ra > 0.0 {
                (ref_amount * ra / rb.max(1.0)).clamp(ref_amount * 0.001, ref_amount * 10.0)
            } else {
                ref_amount
            };
            // B1: Dispatch to correct swap math based on pool type
            let w_ab = match p.pool_math {
                PoolMathType::ConcentratedLiq => {
                    // [AUDIT-FIX CLMM] Raw-unit fields need the mint
                    // decimals — `clmm_log_rate_scaled` converts the
                    // human-unit probe to raw, traverses ticks, and
                    // converts the output back. Missing decimals → the
                    // edge fails closed (NEG_INF).
                    if let (Some(sp_x64), Some(liq), Some(da), Some(db)) =
                        (p.sqrt_price_x64, p.liquidity, p.decimals_a, p.decimals_b)
                    {
                        let sp = arb_math::clmm_math::sqrt_price_x64_to_f64(sp_x64);
                        let empty = [];
                        let ticks = p
                            .clmm_tick_data
                            .as_ref()
                            .map_or(empty.as_slice(), |d| d.ticks.as_slice());
                        arb_math::clmm_math::clmm_log_rate_scaled(
                            ref_a, sp, liq as f64, p.fee_rate, true, ticks, da, db,
                        )
                    } else {
                        NEG_INF
                    }
                }
                PoolMathType::BinLiquidity => {
                    // [AUDIT-FIX DLMM] Active-bin price (1+s)^id — the
                    // CPMM fallback on aggregate vault totals was both
                    // the wrong curve and the wrong marginal price when
                    // reserves were asymmetric. Missing bin state or
                    // decimals → fail closed. Per-bin depth still awaits
                    // bin-array subscriptions; MLOFI + reserve bound
                    // discipline probe size meanwhile.
                    match (p.active_id, p.bin_step, p.decimals_a, p.decimals_b) {
                        (Some(id), Some(step), Some(da), Some(db)) => {
                            arb_math::dlmm_active_bin_log_rate(
                                step, id, p.fee_rate, da, db, true,
                            )
                        }
                        _ => NEG_INF,
                    }
                }
                _ => arb_math::cp_log_rate(ref_a, ra, rb, p.fee_rate),
            };
            // [JX/M5 PROD 2026-04-27 PHASE G' — TR2 fix] Clamp pathological
            // values (NaN, ±∞, > MAX_LOG_RATE) to NEG_INF so the cycle is
            // dropped at matrix-build time instead of poisoning the scan.
            // [AUDIT #5] MLOFI penalty priced in before clamping — the
            // probe size `ref_a` and reserve `ra` share input-token units.
            let w_ab = clamp_log_rate(w_ab - mlofi_log_penalty(ref_a, ra, mlofi_k));
            let info_ab = EdgeInfo {
                log_rate: w_ab,
                dex: p.dex.clone(),
                pool_ref: p.pool_address.clone(),
                edge_type: 1,
                fee_rate: p.fee_rate,
                reserve_in: ra,
                synth_hub_idx: None,
            };
            if p_routable && arb_math::is_live_edge(w_ab) {
                push_alt(&mut edge_alternatives, (ia, ib), info_ab.clone());
            }
            let idx_ab = ia * n + ib;
            let beats_ab = arb_math::is_live_edge(w_ab)
                && match (p_routable, edge_routable[idx_ab]) {
                    (true, false) => true,
                    (false, true) => false,
                    _ => w_ab > w[idx_ab],
                };
            if beats_ab {
                w[idx_ab] = w_ab;
                et[idx_ab] = 1;
                edge_routable[idx_ab] = p_routable;
                edge_info.insert((ia, ib), info_ab);
            }

            // B → A
            let ref_b = if hub_indices.contains(&ib) {
                ref_amount
            } else if rb > 0.0 {
                (ref_amount * rb / ra.max(1.0)).clamp(ref_amount * 0.001, ref_amount * 10.0)
            } else {
                ref_amount
            };
            // B1: Dispatch B→A (one_for_zero)
            let w_ba = match p.pool_math {
                PoolMathType::ConcentratedLiq => {
                    // [AUDIT-FIX CLMM] B→A: input is token_b → dec_in =
                    // decimals_b, output token_a → dec_out = decimals_a.
                    if let (Some(sp_x64), Some(liq), Some(da), Some(db)) =
                        (p.sqrt_price_x64, p.liquidity, p.decimals_a, p.decimals_b)
                    {
                        let sp = arb_math::clmm_math::sqrt_price_x64_to_f64(sp_x64);
                        let empty = [];
                        let ticks = p
                            .clmm_tick_data
                            .as_ref()
                            .map_or(empty.as_slice(), |d| d.ticks.as_slice());
                        arb_math::clmm_math::clmm_log_rate_scaled(
                            ref_b, sp, liq as f64, p.fee_rate, false, ticks, db, da,
                        )
                    } else {
                        NEG_INF
                    }
                }
                PoolMathType::BinLiquidity => {
                    // [AUDIT-FIX DLMM] Y→X prices at 1/P_active —
                    // dec_in = decimals_b, dec_out = decimals_a.
                    match (p.active_id, p.bin_step, p.decimals_a, p.decimals_b) {
                        (Some(id), Some(step), Some(da), Some(db)) => {
                            arb_math::dlmm_active_bin_log_rate(
                                step, id, p.fee_rate, db, da, false,
                            )
                        }
                        _ => NEG_INF,
                    }
                }
                _ => arb_math::cp_log_rate(ref_b, rb, ra, p.fee_rate),
            };
            // [JX/M5 PROD 2026-04-27 PHASE G' — TR2 fix] Same clamp as A→B.
            // [AUDIT #5] Same per-edge MLOFI penalty on the B→A leg.
            let w_ba = clamp_log_rate(w_ba - mlofi_log_penalty(ref_b, rb, mlofi_k));
            let info_ba = EdgeInfo {
                log_rate: w_ba,
                dex: p.dex.clone(),
                pool_ref: p.pool_address.clone(),
                edge_type: 1,
                fee_rate: p.fee_rate,
                reserve_in: rb,
                synth_hub_idx: None,
            };
            if p_routable && arb_math::is_live_edge(w_ba) {
                push_alt(&mut edge_alternatives, (ib, ia), info_ba.clone());
            }
            let idx_ba = ib * n + ia;
            let beats_ba = arb_math::is_live_edge(w_ba)
                && match (p_routable, edge_routable[idx_ba]) {
                    (true, false) => true,
                    (false, true) => false,
                    _ => w_ba > w[idx_ba],
                };
            if beats_ba {
                w[idx_ba] = w_ba;
                et[idx_ba] = 1;
                edge_routable[idx_ba] = p_routable;
                edge_info.insert((ib, ia), info_ba);
            }
        }
    }

    // F8: Synthetic edges via hub
    //
    // [JX/M5 PROD 2026-04-27 PHASE H — H-3 fix + SYN-H01] CRITICAL: build
    // synthetics **only on top of routable direct edges** (`et == 1 && edge_routable`).
    // Valuation-only edges (`pumpswap`) cannot be executed and must never be
    // spliced into synthetic routes or eclipsed by / eclipsing routable legs.
    let sp = synth_penalty_log;
    for &h in hub_indices {
        for i in 0..n {
            if i == h || et[i * n + h] != 1 || !edge_routable[i * n + h] {
                continue;
            }
            for j in 0..n {
                if j == h || j == i || et[h * n + j] != 1 || !edge_routable[h * n + j] {
                    continue;
                }
                let synth = clamp_log_rate(w[i * n + h] + w[h * n + j] + sp);
                // Never overwrite a routable direct edge; CAN overwrite a
                // valuation-only direct edge (`et == 1 && !edge_routable`) or
                // improve an existing synthetic / empty cell.
                let can_write_synth = arb_math::is_live_edge(synth)
                    && !(et[i * n + j] == 1 && edge_routable[i * n + j])
                    && (!edge_routable[i * n + j] || synth > w[i * n + j]);
                if can_write_synth {
                    w[i * n + j] = synth;
                    et[i * n + j] = 2;
                    edge_routable[i * n + j] = true;
                    if let (Some(e1), Some(e2)) =
                        (edge_info.get(&(i, h)), edge_info.get(&(h, j)))
                    {
                        edge_info.insert(
                            (i, j),
                            EdgeInfo {
                                log_rate: synth,
                                dex: format!("{}+{}", e1.dex, e2.dex),
                                pool_ref: format!("{}|{}", e1.pool_ref, e2.pool_ref),
                                edge_type: 2,
                                fee_rate: e1.fee_rate + e2.fee_rate,
                                reserve_in: e1.reserve_in.min(e2.reserve_in),
                                synth_hub_idx: Some(h),
                            },
                        );
                    }
                }
            }
        }
    }

    // Diagonal = NEG_INF (F7)
    for i in 0..n {
        w[i * n + i] = NEG_INF;
    }

    GraphBuildResult {
        w,
        edge_types: et,
        edge_info,
        edge_alternatives,
        n,
    }
}

// ═══════════════════════════════════════════════════════
// F9: MLOFI slippage pre-adjustment
// ═══════════════════════════════════════════════════════

/// Adjust W matrix for estimated slippage.
/// W_adj[i,j] = W[i,j] - ln(1 + k·√(capital/depth))
///
/// [AUDIT #5] This matrix-level variant stays available for post-hoc
/// adjustment with a single `capital` assumption, but the wired
/// production path applies the penalty **per edge** inside
/// `build_log_matrix_from_pools` via `mlofi_log_penalty`, where each
/// edge's probe-trade size (`ref_a`/`ref_b`) and input-side reserve
/// share the same units by construction — a scalar `capital` cannot be
/// consistent across edges whose input tokens differ.
pub fn mlofi_adjust(w: &mut [f64], n: usize, depths: &[f64], capital: f64, k: f64) {
    for idx in 0..n * n {
        if arb_math::is_dead_edge(w[idx]) {
            continue;
        }
        let depth = depths[idx];
        if depth > 0.0 && capital > 0.0 {
            let ratio = capital / depth;
            let slip_frac = k * ratio.sqrt();
            let slip_log = if slip_frac < 1.0 {
                (1.0 + slip_frac).ln()
            } else {
                slip_frac
            };
            w[idx] -= slip_log;
        }
    }
}

/// [AUDIT #5] Per-edge MLOFI log-penalty: ln(1 + k·√(trade/depth)) for
/// trade < depth, else the raw fraction. `trade` and `depth` must be in
/// the same units — the caller passes the edge's own probe size and
/// input-side reserve so the ratio is a true utilisation fraction.
/// Returns 0 for disabled (`k <= 0`), empty depth, or empty trade.
#[inline]
pub fn mlofi_log_penalty(trade: f64, depth: f64, k: f64) -> f64 {
    if k <= 0.0 || trade <= 0.0 || depth <= 0.0 {
        return 0.0;
    }
    let slip_frac = k * (trade / depth).sqrt();
    if slip_frac < 1.0 {
        (1.0 + slip_frac).ln()
    } else {
        slip_frac
    }
}

// ═══════════════════════════════════════════════════════
// Utility functions
// ═══════════════════════════════════════════════════════

/// Inject direct cross-pairs (replaces hub route only if better).
pub fn inject_cross_pairs(
    w: &mut [f64],
    edge_types: &mut [u8],
    n: usize,
    cross_pairs: &[(usize, usize, f64, f64, f64)],
) {
    for &(base_idx, quote_idx, bid, ask, fee) in cross_pairs {
        let ln_1mf = (1.0 - fee).ln();

        if bid > 0.0 {
            let direct_w = bid.ln() + ln_1mf;
            let idx = base_idx * n + quote_idx;
            if direct_w > w[idx] {
                w[idx] = direct_w;
                edge_types[idx] = 1;
            }
        }

        if ask > 0.0 {
            let direct_w = (1.0 / ask).ln() + ln_1mf;
            let idx = quote_idx * n + base_idx;
            if direct_w > w[idx] {
                w[idx] = direct_w;
                edge_types[idx] = 1;
            }
        }
    }
}

/// Count transactions for a path. Hub edge (type=2) = 2 tx, direct = 1 tx.
pub fn count_transactions(path: &[u32], edge_types: &[u8], n: usize) -> u32 {
    let mut total = 0u32;
    for k in 0..path.len().saturating_sub(1) {
        let i = path[k] as usize;
        let j = path[k + 1] as usize;
        if i < n && j < n {
            let et = edge_types[i * n + j];
            total += if et == 2 { 2 } else { 1 };
        }
    }
    total
}

/// Count valid (finite, non-NEG_INF) edges in W.
pub fn count_valid_edges(w: &[f64], _n: usize) -> usize {
    w.iter()
        .filter(|&&v| arb_math::is_live_edge(v))
        .count()
}

/// [JX/M5 PROD 2026-04-27 PHASE H — G1 fix] Expand a cycle path so every
/// consecutive pair `(path[i], path[i+1])` corresponds to a **direct**
/// pool edge (`edge_type == 1`).
///
/// Synthetic edges (`edge_type == 2`, built via a hub h) carry a
/// concatenated `pool_ref` like `"{addrA}|{addrB}"` that no
/// `SnapshotService::get_pool_reserves` lookup can resolve. This
/// function walks the cycle and, every time it sees a synthetic edge
/// `(from, to)` whose `EdgeInfo.synth_hub_idx == Some(h)`, splices the
/// hub between `from` and `to` so downstream code sees two direct
/// hops `(from, h)` and `(h, to)` instead of a single synthetic one.
///
/// **Iterative expansion**: `build_log_matrix_from_pools` iterates the
/// hub list (`[SOL, USDC]`) sequentially, so an edge `(i, USDC)` may
/// already be synthetic via SOL at the moment a `(i, j)` synthetic
/// via USDC is constructed. The output of one pass can therefore
/// still contain synthetic edges. We keep applying single-pass
/// expansion until the path stops growing (convergence) or we hit
/// `MAX_PASSES`. Empirically the depth never exceeds the size of
/// `hub_indices`, but we keep a hard cap as a safety net against any
/// pathological cycle we have not yet observed.
///
/// For paths that contain only direct edges (or for inputs of length
/// `< 2`) the output is identical to the input. Edges that are
/// missing from `edge_info` (which would already have caused the hot
/// loop to fall back to the stub path) are left as-is so no node is
/// invented out of thin air.
///
/// # Example
///
/// ```text
///   path = [A, B, C, A]
///   edge (B, C) is synthetic via hub SOL=h
///   ->
///   expanded = [A, B, h, C, A]
///   swap_pairs = [(A,B), (B,h), (h,C), (C,A)]
/// ```
pub fn expand_synthetic_path(
    path: &[u32],
    edge_info: &HashMap<(usize, usize), EdgeInfo>,
) -> Vec<u32> {
    /// Hard cap on the number of expansion passes. With the current
    /// builder, every synthetic chain has at most `hub_indices.len()`
    /// levels (SOL, USDC), so 4 passes are more than enough; we keep
    /// the cap small to avoid pathological loops on any future
    /// builder change.
    const MAX_PASSES: usize = 4;

    if path.len() < 2 {
        return path.to_vec();
    }

    let mut current: Vec<u32> = path.to_vec();
    for _ in 0..MAX_PASSES {
        let next = expand_synthetic_path_one_pass(&current, edge_info);
        if next.len() == current.len() {
            // Converged: no synthetic edge was spliced in this pass.
            return next;
        }
        current = next;
    }
    current
}

/// One pass of the expansion: walks the path once and splices the
/// hub of every `edge_type == 2` edge. The fixed-point iteration
/// happens in `expand_synthetic_path` above.
fn expand_synthetic_path_one_pass(
    path: &[u32],
    edge_info: &HashMap<(usize, usize), EdgeInfo>,
) -> Vec<u32> {
    let mut expanded: Vec<u32> = Vec::with_capacity(path.len() * 2);
    expanded.push(path[0]);

    for window in path.windows(2) {
        let from = window[0] as usize;
        let to = window[1] as usize;

        if let Some(ei) = edge_info.get(&(from, to)) {
            if ei.edge_type == 2 {
                if let Some(h) = ei.synth_hub_idx {
                    // Splice the hub between `from` and `to` so the
                    // downstream lookup sees two direct legs.
                    expanded.push(h as u32);
                }
            }
        }

        expanded.push(window[1]);
    }

    expanded
}

// ═══════════════════════════════════════════════════════
// Tests
// ═══════════════════════════════════════════════════════

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_f7_diagonal_is_neg_inf() {
        let bids = vec![100.0, 50.0, 200.0];
        let asks = vec![101.0, 51.0, 201.0];
        let fees = vec![0.003, 0.003, 0.003];
        let (w, _) = build_log_matrix_from_vectors(&bids, &asks, &fees, 3);
        for i in 0..3 {
            assert!(
                arb_math::is_dead_edge(w[i * 3 + i]),
                "F7: diagonal W[{},{}] should be NEG_INF, got {}",
                i,
                i,
                w[i * 3 + i]
            );
        }
    }

    #[test]
    fn test_f6_hub_route_formula() {
        // 2 tokens: bid[0]=100, ask[1]=50, fee=0
        // W[0,1] = ln(100) - ln(50) + 0 + 0 = ln(2) ≈ 0.693
        let bids = vec![100.0, 50.0];
        let asks = vec![100.0, 50.0];
        let fees = vec![0.0, 0.0];
        let (w, et) = build_log_matrix_from_vectors(&bids, &asks, &fees, 2);
        let w01 = w[0 * 2 + 1];
        assert!(
            (w01 - 2.0_f64.ln()).abs() < 1e-10,
            "F6: W[0,1] should be ln(2), got {}",
            w01
        );
        assert_eq!(et[0 * 2 + 1], 2); // hub route
    }

    #[test]
    fn test_f6_with_fee() {
        // W[i,j] = ln(bid[i]) + ln(1-f[i]) - ln(ask[j]) + ln(1-f[j])
        let bids = vec![100.0, 50.0];
        let asks = vec![100.0, 50.0];
        let fees = vec![0.003, 0.003];
        let (w, _) = build_log_matrix_from_vectors(&bids, &asks, &fees, 2);
        let expected = 100.0_f64.ln() + 0.997_f64.ln() - 50.0_f64.ln() + 0.997_f64.ln();
        assert!(
            (w[0 * 2 + 1] - expected).abs() < 1e-10,
            "F6+fee: expected {}, got {}",
            expected,
            w[0 * 2 + 1]
        );
    }

    #[test]
    fn test_cross_pair_injection() {
        let mut w = vec![NEG_INF; 4];
        let mut et = vec![0u8; 4];
        w[0 * 2 + 1] = 0.5; // existing hub rate
        et[0 * 2 + 1] = 2;

        // Direct rate: ln(2.0) + ln(0.997) ≈ 0.6901
        inject_cross_pairs(&mut w, &mut et, 2, &[(0, 1, 2.0, 0.5, 0.003)]);
        assert!(w[0 * 2 + 1] > 0.5, "Cross-pair should beat hub rate");
        assert_eq!(et[0 * 2 + 1], 1);
    }

    #[test]
    fn test_count_transactions() {
        let et = vec![0, 2, 1, 0]; // 2×2: [0,1]=hub(2tx), [1,0]=direct(1tx)
        let path = vec![0u32, 1, 0];
        let count = count_transactions(&path, &et, 2);
        assert_eq!(count, 3, "hub(2) + direct(1) = 3 transactions");
    }

    /// [JX/M5 PROD 2026-04-27 PHASE G' — TR2] `clamp_log_rate` must
    /// pass through legitimate rates (small positive, small negative,
    /// zero) and replace pathological values with `NEG_INF`.
    #[test]
    fn test_g_tr2_clamp_log_rate_passthrough() {
        // Realistic arbitrage rates: ±5 % per swap → log ≈ ±0.05.
        assert!((clamp_log_rate(0.05) - 0.05).abs() < 1e-12);
        assert!((clamp_log_rate(-0.05) - (-0.05)).abs() < 1e-12);
        assert_eq!(clamp_log_rate(0.0), 0.0);
        // Edge: exactly at the cap is allowed.
        assert!((clamp_log_rate(MAX_LOG_RATE) - MAX_LOG_RATE).abs() < 1e-12);
    }

    /// [JX/M5 PROD 2026-04-27 PHASE G' — TR2] The clamp must reject
    /// values strictly above `MAX_LOG_RATE`, NaN, +∞, and pass NEG_INF
    /// through unchanged (it is its own absorbing element).
    #[test]
    fn test_g_tr2_clamp_log_rate_rejects_pathological() {
        // 1.18e122 % yield → log ≈ ln(1.18e120) ≈ 277. Frankfurt-observed.
        let log_of_122_digit_yield = 277.0_f64;
        assert_eq!(clamp_log_rate(log_of_122_digit_yield), NEG_INF);
        // NaN must not propagate.
        assert_eq!(clamp_log_rate(f64::NAN), NEG_INF);
        // +∞ must not propagate.
        assert_eq!(clamp_log_rate(f64::INFINITY), NEG_INF);
        // NEG_INF stays NEG_INF (absorbing).
        assert_eq!(clamp_log_rate(NEG_INF), NEG_INF);
        // Just above the cap is rejected.
        assert_eq!(clamp_log_rate(MAX_LOG_RATE + 1e-9), NEG_INF);
    }

    /// [TR3 FIX 2026-04-28] Regression: the synthetic-edge build loop
    /// at lib.rs:300-346 must clamp the composed `synth` value through
    /// `clamp_log_rate`, otherwise two near-cap direct edges can
    /// compose into a synth at ~10 in log-space and poison the entire
    /// tropical scan.
    ///
    /// This is the property that broke during the 2026-04-28 dry-run
    /// (binary built before TR3): scan produced cycles with
    /// `roi_pct = 1.82e20 %` because synth edges of value ~9.98 leaked
    /// into `W^L`.
    ///
    /// **Property**: after `build_log_matrix_from_pools`, every entry of
    /// `W` is either `NEG_INF` or in the closed interval `[-∞, MAX_LOG_RATE]`.
    /// Synth composition cannot bypass the cap.
    ///
    /// Construction: two pools whose direct edges sit just under
    /// `MAX_LOG_RATE = 5.0` in log-space. Without TR3 the synth
    /// `A→B via SOL` would be `≈ 9.98`; with TR3 it must be `NEG_INF`.
    #[test]
    fn test_tr3_synth_composition_does_not_bypass_cap() {
        let mints = vec!["SOL".to_string(), "A".to_string(), "B".to_string()];
        let mut pools: HashMap<String, Vec<PoolReserves>> = HashMap::new();
        // Pool 1: SOL=147, A=1 → A→SOL log-rate ≈ 4.99 (just under cap).
        pools.insert(
            "p1".into(),
            vec![PoolReserves {
                pool_address: "p1".into(),
                dex: "test".into(),
                token_a_mint: "SOL".into(),
                token_b_mint: "A".into(),
                reserve_a: 147.0,
                reserve_b: 1.0,
                reserves_normalized: true,
                fee_rate: 0.0,
                liquidity_usd: 0.0,
                pool_math: PoolMathType::ConstantProduct,
                sqrt_price_x64: None,
                liquidity: None,
                pool_program: String::new(),
                vault_a: None,
                vault_b: None,
                clmm_tick_data: None,
                decimals_a: None, decimals_b: None,
                active_id: None, bin_step: None,
            amm_config: None,
            }],
        );
        // Pool 2: SOL=1, B=147 → SOL→B log-rate ≈ 4.99 (just under cap).
        pools.insert(
            "p2".into(),
            vec![PoolReserves {
                pool_address: "p2".into(),
                dex: "test".into(),
                token_a_mint: "SOL".into(),
                token_b_mint: "B".into(),
                reserve_a: 1.0,
                reserve_b: 147.0,
                reserves_normalized: true,
                fee_rate: 0.0,
                liquidity_usd: 0.0,
                pool_math: PoolMathType::ConstantProduct,
                sqrt_price_x64: None,
                liquidity: None,
                pool_program: String::new(),
                vault_a: None,
                vault_b: None,
                clmm_tick_data: None,
                decimals_a: None, decimals_b: None,
                active_id: None, bin_step: None,
            amm_config: None,
            }],
        );

        // ref_amount=0.01 keeps slippage low so both directions hit ~4.99.
        let result = build_log_matrix_from_pools(&mints, &pools, 0.01, &[0], 0.0, 0.0, None, 0.0);

        // Property: NO entry of W exceeds MAX_LOG_RATE. The synthetic
        // `A→B via SOL` is the canary — pre-TR3 it would be ≈ 9.98.
        for (idx, &v) in result.w.iter().enumerate() {
            if arb_math::is_live_edge(v) {
                let i = idx / 3;
                let j = idx % 3;
                assert!(
                    v <= MAX_LOG_RATE + 1e-9,
                    "TR3 violated: W[{},{}] = {} exceeds MAX_LOG_RATE = {}",
                    i,
                    j,
                    v,
                    MAX_LOG_RATE
                );
            }
        }
    }

    /// [TR3 FIX 2026-04-28] Diagonal sanity after TR3 clamp: `W^L`
    /// computed by `arb_tropical::scan_all_lengths` must produce
    /// `roi_pct` values that are realistic — the value ceiling is
    /// `(exp(L * MAX_LOG_RATE) - 1) * 100`, i.e. `~1.5e15 %` for L=8
    /// in the worst case (all edges at the cap). This is still a
    /// number but it's bounded; the dry-run observed `1.8e20 %` which
    /// was three orders of magnitude past that ceiling, proving that
    /// edges had been allowed past the cap.
    ///
    /// We don't assert the actual roi_pct (`scan_all_lengths` is in a
    /// different crate) but we lock in the property that `cycles_total`
    /// — the diagonal of any product `W^L` — never exceeds `L * cap`.
    #[test]
    fn test_tr3_diagonal_after_synth_bounded_by_l_times_cap() {
        let mints = vec!["SOL".to_string(), "A".to_string(), "B".to_string()];
        let mut pools: HashMap<String, Vec<PoolReserves>> = HashMap::new();
        // Two near-cap pools (same as test above).
        for (key, addr, ra, rb, ta, tb) in [
            ("p1", "addr1", 147u64, 1u64, "SOL", "A"),
            ("p2", "addr2", 1u64, 147u64, "SOL", "B"),
            ("p3", "addr3", 1u64, 147u64, "A", "B"),
        ] {
            pools.insert(
                key.into(),
                vec![PoolReserves {
                    pool_address: addr.into(),
                    dex: "test".into(),
                    token_a_mint: ta.into(),
                    token_b_mint: tb.into(),
                    reserve_a: ra as f64,
                    reserve_b: rb as f64,
                    reserves_normalized: true,
                    fee_rate: 0.003, // non-zero: F0 fix excludes unproven zero-fee edges
                    liquidity_usd: 0.0,
                    pool_math: PoolMathType::ConstantProduct,
                    sqrt_price_x64: None,
                    liquidity: None,
                    pool_program: String::new(),
                    vault_a: None,
                    vault_b: None,
                    clmm_tick_data: None,
                decimals_a: None, decimals_b: None,
                active_id: None, bin_step: None,
                amm_config: None,
                }],
            );
        }

        let result = build_log_matrix_from_pools(&mints, &pools, 0.01, &[0], 0.0, 0.0, None, 0.0);

        // Every edge ≤ MAX_LOG_RATE. Therefore any L-length cycle in W
        // has total log-weight ≤ L * MAX_LOG_RATE, i.e. roi ≤ exp(L*5)
        // (still a huge number for large L, but BOUNDED — the bug was
        // unbounded growth).
        let max_edge: f64 = result
            .w
            .iter()
            .copied()
            .filter(|v| arb_math::is_live_edge(*v))
            .fold(f64::NEG_INFINITY, f64::max);
        assert!(
            max_edge.is_finite(),
            "expected at least one finite edge, got NEG_INF only"
        );
        assert!(
            max_edge <= MAX_LOG_RATE + 1e-9,
            "edges must stay under MAX_LOG_RATE"
        );
    }

    /// [FEE-AUDIT 2026-11-04 — F0] Fail closed: a pool whose fee_rate is 0
    /// (unproven/absent fee field) must NOT produce routable edges — a
    /// zero-charged leg underprices the swap and fabricates alpha.
    #[test]
    fn test_f0_zero_fee_pool_produces_no_edge() {
        let mints = vec!["SOL".to_string(), "A".to_string()];
        let mut pools: HashMap<String, Vec<PoolReserves>> = HashMap::new();
        pools.insert(
            "p1".into(),
            vec![PoolReserves {
                pool_address: "addr1".into(),
                dex: "test".into(),
                token_a_mint: "SOL".into(),
                token_b_mint: "A".into(),
                reserve_a: 100.0,
                reserve_b: 100.0,
                reserves_normalized: true,
                fee_rate: 0.0, // unproven → must be excluded
                liquidity_usd: 0.0,
                pool_math: PoolMathType::ConstantProduct,
                pool_program: String::new(),
                sqrt_price_x64: None,
                liquidity: None,
                vault_a: None,
                vault_b: None,
                clmm_tick_data: None,
                decimals_a: None,
                decimals_b: None,
                active_id: None,
                bin_step: None,
            amm_config: None,
            }],
        );
        let r = build_log_matrix_from_pools(&mints, &pools, 0.01, &[0], 0.0, 0.0, None, 0.0);
        assert!(
            r.w.iter().all(|v| !arb_math::is_live_edge(*v)),
            "zero-fee pool must not create any live edge"
        );
    }

    /// [AUDIT-4 P1.1] Companion to `test_f0_zero_fee_pool_produces_no_edge`:
    /// a Whirlpool with raw fee_rate=50 (0.5 bps) now carries
    /// `fee_rate = 5e-5` via `fee_ppm` — it must produce live edges, not
    /// be dropped as unproven-zero.
    #[test]
    fn test_sub_bps_fee_pool_produces_edge() {
        let mints = vec!["SOL".to_string(), "A".to_string()];
        let mut pools: HashMap<String, Vec<PoolReserves>> = HashMap::new();
        pools.insert(
            "wp".into(),
            vec![PoolReserves {
                pool_address: "wp1".into(),
                dex: "orca_whirlpool".into(),
                token_a_mint: "SOL".into(),
                token_b_mint: "A".into(),
                reserve_a: 100.0,
                reserve_b: 100.0,
                reserves_normalized: true,
                fee_rate: 5e-5, // 50 ppm — previously truncated to 0 bps
                liquidity_usd: 0.0,
                pool_math: PoolMathType::ConstantProduct,
                pool_program: String::new(),
                sqrt_price_x64: None,
                liquidity: None,
                vault_a: None,
                vault_b: None,
                clmm_tick_data: None,
                decimals_a: None,
                decimals_b: None,
                active_id: None,
                bin_step: None,
                amm_config: None,
            }],
        );
        let r = build_log_matrix_from_pools(&mints, &pools, 0.01, &[0], 0.0, 0.0, None, 0.0);
        assert!(
            r.w.iter().any(|v| arb_math::is_live_edge(*v)),
            "sub-1bps pool with real fee must produce a live edge"
        );
    }

    /// [JX/M5 PROD 2026-04-27 PHASE G' — TR2] End-to-end: a pool with
    /// pathological reserves (`reserve_a=1, reserve_b=1e18`) used to
    /// produce a log-rate around `+41` and pollute `W`. After the fix,
    /// the matrix entry must be `NEG_INF` and the edge must NOT be
    /// inserted into `edge_info`.
    #[test]
    fn test_g_tr2_pathological_pool_is_dropped() {
        let mints = vec!["A".to_string(), "B".to_string()];
        let mut pools: HashMap<String, Vec<PoolReserves>> = HashMap::new();
        pools.insert(
            "ray".to_string(),
            vec![PoolReserves {
                pool_address: "pathological".into(),
                dex: "ray".into(),
                token_a_mint: "A".into(),
                token_b_mint: "B".into(),
                reserve_a: 1.0,                  // 1 lamport
                reserve_b: 1e18, // 1e18 — wildly skewed
                reserves_normalized: true,
                fee_rate: 0.003,
                liquidity_usd: 0.0,
                pool_math: PoolMathType::ConstantProduct,
                sqrt_price_x64: None,
                liquidity: None,
                pool_program: String::new(),
                vault_a: None,
                vault_b: None,
                clmm_tick_data: None,
                decimals_a: None, decimals_b: None,
                active_id: None, bin_step: None,
            amm_config: None,
            }],
        );
        let result = build_log_matrix_from_pools(&mints, &pools, 1.0, &[], 0.0, 0.0, None, 0.0);
        // A→B direction: ratio = 1e18 / 1 → log ≈ +41 → must be clamped.
        let w_ab = result.w[0 * 2 + 1];
        assert!(
            arb_math::is_dead_edge(w_ab),
            "TR2: pathological A→B should be NEG_INF, got {}",
            w_ab
        );
        // Edge_info must not even contain the rejected edge.
        assert!(
            result.edge_info.get(&(0, 1)).is_none(),
            "TR2: pathological edge must not enter edge_info"
        );
    }

    #[test]
    fn test_mlofi_preserves_neg_inf() {
        let mut w = vec![NEG_INF, 0.5, 0.3, NEG_INF];
        let depths = vec![0.0, 1000.0, 500.0, 0.0];
        mlofi_adjust(&mut w, 2, &depths, 10.0, 0.01);
        assert!(arb_math::is_dead_edge(w[0]), "NEG_INF should be preserved");
        assert!(w[1] < 0.5, "Adjusted rate should decrease");
        assert!(w[1] > 0.0, "But should stay positive");
    }

    fn mlofi_test_pool(reserve_a: f64) -> PoolReserves {
        // reserve_b = reserve_a keeps the spot rate ≈ 1 so the edge log
        // rate stays finite (a 500× ratio would be clamped to NEG_INF).
        PoolReserves {
            pool_address: "p_shallow".into(),
            dex: "ray".into(),
            token_a_mint: "SOL".into(),
            token_b_mint: "A".into(),
            reserve_a,
            reserve_b: reserve_a,
            reserves_normalized: true,
            fee_rate: 0.003,
            liquidity_usd: 0.0,
            pool_math: PoolMathType::ConstantProduct,
            sqrt_price_x64: None, liquidity: None,
            pool_program: String::new(), vault_a: None, vault_b: None,
            clmm_tick_data: None,
                decimals_a: None, decimals_b: None,
                active_id: None, bin_step: None,
        amm_config: None,
        }
    }

    #[test]
    fn test_mlofi_penalty_scales_with_utilisation() {
        // AUDIT #5: a pool whose probe trade is a large fraction of its
        // input reserve must lose more weight than a deep pool — and
        // mlofi_k = 0 must reproduce the unpenalised matrix exactly.
        let mints = vec!["SOL".into(), "A".into()];
        let mut pools = HashMap::new();
        pools.insert("SOL-A".into(), vec![mlofi_test_pool(100.0)]);

        let off = build_log_matrix_from_pools(&mints, &pools, 1.0, &[0], 0.0, 0.0, None, 0.0);
        let on = build_log_matrix_from_pools(&mints, &pools, 1.0, &[0], 0.0, 1.0, None, 0.0);
        let w_off = off.w[0 * 2 + 1];
        let w_on = on.w[0 * 2 + 1];
        // Hub edge: ref_a = ref_amount = 1.0, ra = 100 → penalty = ln(1+0.1) ≈ 0.0953
        let expected = (1.0_f64 + 0.1).ln();
        assert!(
            (w_off - w_on - expected).abs() < 1e-9,
            "k=1 must subtract ln(1.1): off={w_off}, on={w_on}"
        );

        // Same pool at 10 000× the input depth → penalty shrinks ~100×
        // (√(1/1e6) = 1e-3 vs √(1/100) = 0.1).
        pools.insert("SOL-A".into(), vec![mlofi_test_pool(1_000_000.0)]);
        let deep = build_log_matrix_from_pools(&mints, &pools, 1.0, &[0], 0.0, 1.0, None, 0.0);
        let w_deep = deep.w[0 * 2 + 1];
        let expected_deep = (1.0_f64 + 0.001).ln();
        let w_deep_off = build_log_matrix_from_pools(&mints, &pools, 1.0, &[0], 0.0, 0.0, None, 0.0).w[1];
        assert!(
            (w_deep_off - w_deep - expected_deep).abs() < 1e-9,
            "deep pool: penalty must be ln(1.001), got {}",
            w_deep_off - w_deep
        );
    }

    #[test]
    fn test_mlofi_penalty_disabled_is_identical() {
        let mints = vec!["SOL".into(), "A".into()];
        let mut pools = HashMap::new();
        pools.insert("SOL-A".into(), vec![mlofi_test_pool(100.0)]);
        let a = build_log_matrix_from_pools(&mints, &pools, 1.0, &[0], 0.0, 0.0, None, 0.0);
        let b = build_log_matrix_from_pools(&mints, &pools, 1.0, &[0], 0.0, 0.0, None, 0.0);
        assert_eq!(a.w, b.w);
        // Degenerate inputs: k<0, zero depth, zero trade → all zero penalty.
        assert_eq!(mlofi_log_penalty(10.0, 100.0, -1.0), 0.0);
        assert_eq!(mlofi_log_penalty(10.0, 0.0, 0.01), 0.0);
        assert_eq!(mlofi_log_penalty(0.0, 100.0, 0.01), 0.0);
    }

    // ── [AUDIT-FIX LIQ] min_liquidity_usd depth floor ──

    #[test]
    fn test_min_liquidity_floor_excludes_shallow_pool() {
        let mints = vec!["SOL".into(), "A".into()];
        let mut pools = HashMap::new();
        let mut shallow = mlofi_test_pool(100.0);
        shallow.liquidity_usd = 500.0; // below a 1000 floor
        pools.insert("SOL-A".into(), vec![shallow]);
        let res = build_log_matrix_from_pools(
            &mints, &pools, 1.0, &[0], 0.0, 0.0, None, 1000.0,
        );
        assert!(
            arb_math::is_dead_edge(res.w[0 * 2 + 1]),
            "pool under the USD floor must emit no edge"
        );
        assert!(res.edge_info.is_empty());
        // Same pool, floor disabled → edge exists.
        let res0 = build_log_matrix_from_pools(
            &mints, &pools, 1.0, &[0], 0.0, 0.0, None, 0.0,
        );
        assert!(!arb_math::is_dead_edge(res0.w[0 * 2 + 1]));
    }

    #[test]
    fn test_min_liquidity_floor_unmeasurable_excluded() {
        // liquidity_usd = 0 = "cannot price" → positive floor drops it
        // (fail-closed), while a deep measurable pool survives.
        let mints = vec!["SOL".into(), "A".into(), "B".into()];
        let mut pools = HashMap::new();
        let unmeasurable = mlofi_test_pool(1e6); // liquidity_usd = 0
        let mut deep = mlofi_test_pool(1e6);
        deep.pool_address = "p_deep".into();
        deep.token_b_mint = "B".into();
        deep.liquidity_usd = 50_000.0;
        pools.insert("SOL-A".into(), vec![unmeasurable]);
        pools.insert("SOL-B".into(), vec![deep]);
        let res = build_log_matrix_from_pools(
            &mints, &pools, 1.0, &[0], 0.0, 0.0, None, 1000.0,
        );
        assert!(
            arb_math::is_dead_edge(res.w[0 * 3 + 1]),
            "unmeasurable pool must be excluded under a positive floor"
        );
        assert!(
            !arb_math::is_dead_edge(res.w[0 * 3 + 2]),
            "measurable deep pool must survive"
        );
    }

    // ── Fail-closed on unresolved decimals ──────────────────────
    // A pool whose reserves are still raw base units has an implied
    // rate off by 10^(dec_b - dec_a) — live runs showed these as
    // reproducible ≥20% alpha-cap phantoms (87/93 selected cycles on
    // ~1 700 unresolved-decimal pools). The graph must skip them at
    // edge-build time; `set_decimals` re-includes them once both mints
    // resolve.

    #[test]
    fn test_unnormalized_pool_produces_no_edges() {
        let mints = vec!["SOL".into(), "A".into()];
        let mut raw = mlofi_test_pool(1e11);
        raw.reserves_normalized = false;
        raw.reserve_a = 1e11; // raw lamports-looking depth
        raw.reserve_b = 1e8;  // raw units of a 6-dec mint → bogus implied rate
        let mut pools = HashMap::new();
        pools.insert("SOL-A".into(), vec![raw]);
        let res = build_log_matrix_from_pools(&mints, &pools, 1.0, &[0], 0.0, 0.0, None, 0.0);
        assert!(
            arb_math::is_dead_edge(res.w[0 * 2 + 1]),
            "raw-unit pool must not create SOL→A edge"
        );
        assert!(
            arb_math::is_dead_edge(res.w[1 * 2 + 0]),
            "raw-unit pool must not create A→SOL edge"
        );
        assert!(!res.edge_info.contains_key(&(0, 1)));
        assert!(!res.edge_info.contains_key(&(1, 0)));
    }

    #[test]
    fn test_normalized_pool_wins_over_raw_twin() {
        // Same pair: the normalized pool contributes, the raw twin is
        // skipped — edge_info must reference the normalized pool.
        let mints = vec!["SOL".into(), "A".into()];
        let mut raw = mlofi_test_pool(1e11);
        raw.reserves_normalized = false;
        raw.pool_address = "p_raw".into();
        raw.reserve_a = 1e11;
        raw.reserve_b = 1e8;
        let mut pools = HashMap::new();
        pools.insert("SOL-A".into(), vec![mlofi_test_pool(100.0), raw]);
        let res = build_log_matrix_from_pools(&mints, &pools, 1.0, &[0], 0.0, 0.0, None, 0.0);
        assert!(
            !arb_math::is_dead_edge(res.w[0 * 2 + 1]),
            "normalized pool must still produce its edge"
        );
        assert_eq!(res.edge_info[&(0, 1)].pool_ref, "p_shallow");
    }

    // ── Price freshness (stale-pool TTL, AUDIT 2026-11-03) ────────
    // Stale-normalized pools produce phantom cycles that dominate the
    // scan top_k (live: +98 trillion% "best" candidates, depth=3e4 SOL).
    // A TTL on price-relevant data drops them at edge-build time.

    #[test]
    fn test_stale_pool_produces_no_edges() {
        use std::time::{Duration, Instant};
        let mints = vec!["SOL".into(), "A".into()];
        let mut pools = HashMap::new();
        pools.insert("SOL-A".into(), vec![mlofi_test_pool(100.0)]);
        let mut updated = HashMap::new();
        updated.insert(
            "p_shallow".to_string(),
            Instant::now() - Duration::from_secs(600),
        );
        let res = build_log_matrix_from_pools(
            &mints, &pools, 1.0, &[0], 0.0, 0.0,
            Some((&updated, Duration::from_secs(60))),
            0.0,
        );
        assert!(
            arb_math::is_dead_edge(res.w[0 * 2 + 1]),
            "stale pool must not create edges"
        );
        assert!(res.edge_info.is_empty());
    }

    #[test]
    fn test_fresh_pool_and_disabled_ttl_still_build() {
        use std::time::{Duration, Instant};
        let mints = vec!["SOL".into(), "A".into()];
        let mut pools = HashMap::new();
        pools.insert("SOL-A".into(), vec![mlofi_test_pool(100.0)]);
        let mut updated = HashMap::new();
        updated.insert("p_shallow".to_string(), Instant::now());
        let res = build_log_matrix_from_pools(
            &mints, &pools, 1.0, &[0], 0.0, 0.0,
            Some((&updated, Duration::from_secs(60))),
            0.0,
        );
        assert!(!arb_math::is_dead_edge(res.w[0 * 2 + 1]));
        // TTL disabled (zero) → stale-looking pool still contributes.
        let mut stale = HashMap::new();
        stale.insert(
            "p_shallow".to_string(),
            Instant::now() - Duration::from_secs(600),
        );
        let res = build_log_matrix_from_pools(
            &mints, &pools, 1.0, &[0], 0.0, 0.0,
            Some((&stale, Duration::ZERO)),
            0.0,
        );
        assert!(
            !arb_math::is_dead_edge(res.w[0 * 2 + 1]),
            "TTL=0 must disable freshness filtering"
        );
        // Missing timestamp = never refreshed → fail-closed exclusion.
        let res = build_log_matrix_from_pools(
            &mints, &pools, 1.0, &[0], 0.0, 0.0,
            Some((&HashMap::new(), Duration::from_secs(60))),
            0.0,
        );
        assert!(
            arb_math::is_dead_edge(res.w[0 * 2 + 1]),
            "pool absent from price_updated_at must be excluded"
        );
    }

    #[test]
    fn test_pool_build_synthetic_guard() {
        let mints = vec!["SOL".into(), "A".into(), "B".into()];
        let mut pools = HashMap::new();
        pools.insert(
            "SOL-A".into(),
            vec![PoolReserves {
                pool_address: "p1".into(),
                dex: "ray".into(),
                token_a_mint: "SOL".into(),
                token_b_mint: "A".into(),
                reserve_a: 1000.0,
                reserve_b: 50000.0,
                reserves_normalized: true,
                fee_rate: 0.003,
                liquidity_usd: 100000.0,
                pool_math: PoolMathType::ConstantProduct,
                sqrt_price_x64: None, liquidity: None,
                pool_program: String::new(), vault_a: None, vault_b: None,
                clmm_tick_data: None,
                decimals_a: None, decimals_b: None,
                active_id: None, bin_step: None,
            amm_config: None,
            }],
        );
        pools.insert(
            "SOL-B".into(),
            vec![PoolReserves {
                pool_address: "p2".into(),
                dex: "orca".into(),
                token_a_mint: "SOL".into(),
                token_b_mint: "B".into(),
                reserve_a: 1000.0,
                reserve_b: 30000.0,
                reserves_normalized: true,
                fee_rate: 0.003,
                liquidity_usd: 80000.0,
                pool_math: PoolMathType::ConstantProduct,
                sqrt_price_x64: None, liquidity: None,
                pool_program: String::new(), vault_a: None, vault_b: None,
                clmm_tick_data: None,
                decimals_a: None, decimals_b: None,
                active_id: None, bin_step: None,
            amm_config: None,
            }],
        );

        let result = build_log_matrix_from_pools(&mints, &pools, 0.1, &[0], -0.00025, 0.0, None, 0.0);

        // A→B synthetic should exist (via SOL hub)
        let w_ab = result.w[1 * 3 + 2];
        assert!(
            arb_math::is_live_edge(w_ab),
            "Synthetic A→B should exist, got {}",
            w_ab
        );
        assert_eq!(result.edge_types[1 * 3 + 2], 2);

        // Diagonal must be NEG_INF
        for i in 0..3 {
            assert!(arb_math::is_dead_edge(result.w[i * 3 + i]));
        }
    }

    // ═════════════════════════════════════════════════════════════════
    // [JX/M5 PROD 2026-04-27 PHASE H — G1] Path expansion regression
    // tests. The hot loop never reached `real TX compiled` on the G'
    // soak because synthetic edges concatenated their pool_ref as
    // "addrA|addrB", which no get_pool_reserves() lookup can resolve.
    // expand_synthetic_path() splices the hub between such edges so
    // every consecutive pair becomes a direct pool lookup.
    // ═════════════════════════════════════════════════════════════════

    fn make_direct_edge(pool: &str) -> EdgeInfo {
        EdgeInfo {
            log_rate: 0.0,
            dex: "test".to_string(),
            pool_ref: pool.to_string(),
            edge_type: 1,
            fee_rate: 0.003,
            reserve_in: 1_000_000.0,
            synth_hub_idx: None,
        }
    }

    fn make_synth_edge(hub: usize) -> EdgeInfo {
        EdgeInfo {
            log_rate: 0.0,
            dex: "test+test".to_string(),
            pool_ref: "addrA|addrB".to_string(),
            edge_type: 2,
            fee_rate: 0.006,
            reserve_in: 1_000_000.0,
            synth_hub_idx: Some(hub),
        }
    }

    #[test]
    fn test_g1_expand_short_path_unchanged() {
        // Inputs of length < 2 must be returned verbatim — no panics.
        let edge_info: HashMap<(usize, usize), EdgeInfo> = HashMap::new();
        assert_eq!(
            expand_synthetic_path(&[], &edge_info),
            Vec::<u32>::new(),
        );
        assert_eq!(
            expand_synthetic_path(&[7], &edge_info),
            vec![7u32],
        );
    }

    #[test]
    fn test_g1_expand_direct_only_path_unchanged() {
        // A path whose every leg is direct must round-trip identically;
        // no spurious nodes are inserted.
        let mut edge_info: HashMap<(usize, usize), EdgeInfo> = HashMap::new();
        edge_info.insert((1, 2), make_direct_edge("pool_AB"));
        edge_info.insert((2, 3), make_direct_edge("pool_BC"));
        edge_info.insert((3, 1), make_direct_edge("pool_CA"));

        let path = vec![1u32, 2, 3, 1];
        let expanded = expand_synthetic_path(&path, &edge_info);
        assert_eq!(expanded, path);
    }

    #[test]
    fn test_g1_expand_single_synthetic_inserts_hub() {
        // Cycle [A=1, B=2, A=1] with edge (1,2) synthetic via hub 0
        // must expand to [1, 0, 2, 0, 1] when the return leg is also
        // synthetic via hub 0. The hub appears twice (once per synth).
        let mut edge_info: HashMap<(usize, usize), EdgeInfo> = HashMap::new();
        edge_info.insert((1, 2), make_synth_edge(0));
        edge_info.insert((2, 1), make_synth_edge(0));

        let expanded = expand_synthetic_path(&[1u32, 2, 1], &edge_info);
        assert_eq!(expanded, vec![1u32, 0, 2, 0, 1]);
    }

    #[test]
    fn test_g1_expand_mixed_direct_and_synthetic() {
        // Realistic case: cycle [A=2, B=3, C=4, A=2] where (2,3) is
        // direct, (3,4) is synthetic via hub SOL=0, and (4,2) is direct.
        // Expansion inserts SOL only between B and C.
        let mut edge_info: HashMap<(usize, usize), EdgeInfo> = HashMap::new();
        edge_info.insert((2, 3), make_direct_edge("pool_BC"));
        edge_info.insert((3, 4), make_synth_edge(0)); // synth via SOL=0
        edge_info.insert((4, 2), make_direct_edge("pool_CA"));

        let expanded = expand_synthetic_path(&[2u32, 3, 4, 2], &edge_info);
        assert_eq!(expanded, vec![2u32, 3, 0, 4, 2]);
    }

    #[test]
    fn test_g1_expand_synthetic_via_usdc_hub() {
        // Hub-agnostic: a synth edge via USDC=1 splices index 1, not 0.
        let mut edge_info: HashMap<(usize, usize), EdgeInfo> = HashMap::new();
        edge_info.insert((2, 3), make_synth_edge(1));

        let expanded = expand_synthetic_path(&[2u32, 3], &edge_info);
        assert_eq!(expanded, vec![2u32, 1, 3]);
    }

    #[test]
    fn test_g1_expand_unknown_edge_passes_through() {
        // If an edge is missing from edge_info entirely, expand must
        // not invent a hub. The destination is still pushed so the
        // path stays a valid cycle and the downstream lookup will be
        // the one to fail (preserving the existing partial PoolInfo
        // log path).
        let edge_info: HashMap<(usize, usize), EdgeInfo> = HashMap::new();
        let expanded = expand_synthetic_path(&[5u32, 6, 5], &edge_info);
        assert_eq!(expanded, vec![5u32, 6, 5]);
    }

    #[test]
    fn test_g1_expand_chained_synthetic_converges() {
        // [PHASE H — observed live 2026-04-27 12:54] Real production
        // case: cycle A→B has synth_hub_idx == USDC=1, but the (A,
        // USDC) leg is itself synth via SOL=0. A single pass leaves
        // (A, USDC) unresolved, the lookup still hits a "addrA|addrB"
        // pool_ref and `partial PoolInfo` fires. The iterative
        // expansion must keep splicing until the path is fully direct.
        //
        // Layout: SOL=0, USDC=1, A=2, B=3
        //   (A=2, B=3)        synth via USDC=1
        //   (A=2, USDC=1)     synth via SOL=0   <-- the chained level
        //   (USDC=1, B=3)     direct
        //   (A=2, SOL=0)      direct
        //   (SOL=0, USDC=1)   direct
        let mut edge_info: HashMap<(usize, usize), EdgeInfo> = HashMap::new();
        edge_info.insert((2, 3), make_synth_edge(1));      // A→B synth via USDC
        edge_info.insert((2, 1), make_synth_edge(0));      // A→USDC synth via SOL
        edge_info.insert((1, 3), make_direct_edge("p_USDC_B"));
        edge_info.insert((2, 0), make_direct_edge("p_A_SOL"));
        edge_info.insert((0, 1), make_direct_edge("p_SOL_USDC"));

        let expanded = expand_synthetic_path(&[2u32, 3], &edge_info);
        // Pass 1: (2,3) synth via 1 → [2, 1, 3]
        // Pass 2: (2,1) synth via 0 → [2, 0, 1, 3], (1,3) direct
        // Pass 3: all direct → no change → converged.
        assert_eq!(expanded, vec![2u32, 0, 1, 3]);
    }

    #[test]
    fn test_g1_expand_synthetic_without_hub_idx_is_a_noop() {
        // Defensive: a synthetic edge whose synth_hub_idx is None
        // (corrupted EdgeInfo, e.g. legacy serialization) must not
        // panic and must not insert a phantom node.
        let mut edge_info: HashMap<(usize, usize), EdgeInfo> = HashMap::new();
        let mut e = make_synth_edge(0);
        e.synth_hub_idx = None;
        edge_info.insert((2, 3), e);

        let expanded = expand_synthetic_path(&[2u32, 3], &edge_info);
        assert_eq!(expanded, vec![2u32, 3]);
    }

    #[test]
    fn test_h3_builder_does_not_chain_synthetics() {
        // [JX/M5 PROD 2026-04-27 PHASE H — H-3] Regression: the builder must
        // never construct a synthetic edge whose own legs are themselves
        // synthetic. This test sets up a topology where:
        //   SOL=0, USDC=1, A=2, B=3
        //   pool A↔SOL, pool SOL↔USDC, pool USDC↔B   (no direct A↔B, no
        //   direct A↔USDC, no direct SOL↔B)
        // Without the fix the builder would create:
        //   * (A=2, USDC=1) synth via SOL=0       — pool_ref "p_AS|p_SU"
        //   * (A=2, B=3)    synth via USDC=1 *re-using* the synth above,
        //                                          pool_ref "p_AS|p_SU|p_UB"
        // With the fix, the second synthetic is rejected because the
        // (A, USDC) leg is no longer a direct edge (`et[A*n+USDC] == 2`).
        let mints = vec!["SOL", "USDC", "A", "B"]
            .into_iter()
            .map(String::from)
            .collect::<Vec<_>>();

        let mut pools = HashMap::new();
        let mk = |addr: &str, ta: &str, tb: &str| PoolReserves {
            pool_address: addr.into(),
            dex: "test".into(),
            token_a_mint: ta.into(),
            token_b_mint: tb.into(),
            reserve_a: 1_000_000.0,
            reserve_b: 1_000_000.0,
            reserves_normalized: true,
            fee_rate: 0.003,
            liquidity_usd: 0.0,
            pool_math: PoolMathType::ConstantProduct,
            sqrt_price_x64: None,
            liquidity: None,
            pool_program: String::new(),
            vault_a: None,
            vault_b: None,
            clmm_tick_data: None,
                decimals_a: None, decimals_b: None,
                active_id: None, bin_step: None,
        amm_config: None,
        };
        pools.insert("p_A_SOL".into(), vec![mk("p_AS", "A", "SOL")]);
        pools.insert("p_SOL_USDC".into(), vec![mk("p_SU", "SOL", "USDC")]);
        pools.insert("p_USDC_B".into(), vec![mk("p_UB", "USDC", "B")]);

        let result = build_log_matrix_from_pools(&mints, &pools, 0.1, &[0, 1], -0.00025, 0.0, None, 0.0);

        // (A=2, USDC=1) synthetic via SOL=0 — single-level synth, allowed.
        let edge_a_usdc = result
            .edge_info
            .get(&(2, 1))
            .expect("A→USDC synth via SOL is expected");
        assert_eq!(edge_a_usdc.edge_type, 2);
        assert_eq!(edge_a_usdc.synth_hub_idx, Some(0));
        // The pool_ref must contain exactly ONE pipe character (single-level).
        let pipe_count = edge_a_usdc.pool_ref.matches('|').count();
        assert_eq!(
            pipe_count, 1,
            "A→USDC synth pool_ref must be a 2-leg concat, got '{}'",
            edge_a_usdc.pool_ref,
        );

        // (A=2, B=3) MUST NOT be a chained synthetic. Either it's absent
        // (no path A→B with both legs direct) or, if it exists, its
        // pool_ref is *not* a triple concat (would imply chaining).
        if let Some(edge_a_b) = result.edge_info.get(&(2, 3)) {
            let pipes = edge_a_b.pool_ref.matches('|').count();
            assert!(
                pipes <= 1,
                "A→B synth pool_ref must not chain synthetics, got '{}' ({} pipes)",
                edge_a_b.pool_ref,
                pipes,
            );
        }
    }

    /// [SYNTH-GUARD FIX] A synthetic edge that beats a direct edge must
    /// NOT overwrite it: the production oracle only enumerates direct
    /// edges (edge_type==1), so an overwrite silently removes a real leg
    /// from DFS coverage — via SOL structurally unrecoverable. Setup:
    /// A→B direct exists but prices badly (imbalanced reserves), while
    /// A→SOL→B is cheap — the synth wins on rate and used to steal the
    /// cell. Now direct edges are protected; synths may only fill gaps
    /// (et==0) or replace other synths (et==2).
    #[test]
    fn test_synth_guard_preserves_direct_edge() {
        let mints = vec!["SOL".to_string(), "A".to_string(), "B".to_string()];
        let mk = |addr: &str, ta: &str, tb: &str, ra: f64, rb: f64| PoolReserves {
            pool_address: addr.into(),
            dex: "test".into(),
            token_a_mint: ta.into(),
            token_b_mint: tb.into(),
            reserve_a: ra,
            reserve_b: rb,
            reserves_normalized: true,
            fee_rate: 0.003,
            liquidity_usd: 0.0,
            pool_math: PoolMathType::ConstantProduct,
            sqrt_price_x64: None,
            liquidity: None,
            pool_program: String::new(),
            vault_a: None,
            vault_b: None,
            clmm_tick_data: None,
            decimals_a: None,
            decimals_b: None,
            active_id: None,
            bin_step: None,
        amm_config: None,
        };
        let mut pools = HashMap::new();
        // Direct A↔B with a BAD implied A→B rate (reserve_b < reserve_a).
        pools.insert("d_AB".into(), vec![mk("p_AB", "A", "B", 1_000_000.0, 500_000.0)]);
        // Balanced legs through SOL → synth A→SOL→B beats the direct rate.
        pools.insert("d_AS".into(), vec![mk("p_AS", "A", "SOL", 1_000_000.0, 1_000_000.0)]);
        pools.insert("d_SB".into(), vec![mk("p_SB", "SOL", "B", 1_000_000.0, 1_000_000.0)]);

        let result =
            build_log_matrix_from_pools(&mints, &pools, 0.1, &[0, 1], -0.00025, 0.0, None, 0.0);

        let e_ab = result
            .edge_info
            .get(&(1usize, 2usize))
            .expect("direct A→B edge must remain present");
        assert_eq!(
            e_ab.edge_type, 1,
            "direct edge must NOT be overwritten by a winning synth (would strip oracle coverage)"
        );
        assert_eq!(e_ab.pool_ref, "p_AB");
        // And no synthetic shadow should linger anywhere for (A,B).
        assert_eq!(result.edge_types[1 * 3 + 2], 1);
    }

    #[test]
    fn test_g1_build_log_matrix_populates_synth_hub_idx() {
        // End-to-end: build a graph where A→B only exists via SOL=0,
        // then check that the resulting EdgeInfo carries the hub idx.
        let mints = vec!["SOL".to_string(), "A".to_string(), "B".to_string()];
        let mut pools = HashMap::new();
        // A↔SOL pool
        pools.insert(
            "A_SOL".to_string(),
            vec![PoolReserves {
                pool_address: "pool_ASOL".into(),
                dex: "ray".into(),
                token_a_mint: "A".into(),
                token_b_mint: "SOL".into(),
                reserve_a: 100_000.0,
                reserve_b: 100_000.0,
                reserves_normalized: true,
                fee_rate: 0.003,
                liquidity_usd: 0.0,
                pool_math: PoolMathType::ConstantProduct,
                sqrt_price_x64: None,
                liquidity: None,
                pool_program: String::new(),
                vault_a: None,
                vault_b: None,
                clmm_tick_data: None,
                decimals_a: None, decimals_b: None,
                active_id: None, bin_step: None,
            amm_config: None,
            }],
        );
        // SOL↔B pool
        pools.insert(
            "SOL_B".to_string(),
            vec![PoolReserves {
                pool_address: "pool_SOLB".into(),
                dex: "orca".into(),
                token_a_mint: "SOL".into(),
                token_b_mint: "B".into(),
                reserve_a: 100_000.0,
                reserve_b: 100_000.0,
                reserves_normalized: true,
                fee_rate: 0.003,
                liquidity_usd: 0.0,
                pool_math: PoolMathType::ConstantProduct,
                sqrt_price_x64: None,
                liquidity: None,
                pool_program: String::new(),
                vault_a: None,
                vault_b: None,
                clmm_tick_data: None,
                decimals_a: None, decimals_b: None,
                active_id: None, bin_step: None,
            amm_config: None,
            }],
        );

        let result = build_log_matrix_from_pools(&mints, &pools, 0.1, &[0], -0.00025, 0.0, None, 0.0);

        // Synthetic A=1 → B=2 must exist with synth_hub_idx == Some(0=SOL).
        let synth_edge = result
            .edge_info
            .get(&(1usize, 2usize))
            .expect("A→B synthetic edge expected");
        assert_eq!(synth_edge.edge_type, 2, "should be synthetic");
        assert_eq!(
            synth_edge.synth_hub_idx,
            Some(0),
            "hub idx must be SOL=0",
        );

        // Direct edges must keep synth_hub_idx == None.
        let direct_a_sol = result
            .edge_info
            .get(&(1usize, 0usize))
            .expect("A→SOL direct edge expected");
        assert_eq!(direct_a_sol.edge_type, 1);
        assert_eq!(direct_a_sol.synth_hub_idx, None);

        // expand_synthetic_path must splice SOL between A and B.
        let expanded = expand_synthetic_path(&[1u32, 2, 1], &result.edge_info);
        // (1,2) synth → splice 0 ; (2,1) is also synth → splice 0.
        assert_eq!(expanded, vec![1u32, 0, 2, 0, 1]);
    }

    /// [`SYN-H01`] Non-routable valuation-only pools (`pumpswap`) must NEVER
    /// eclipse executable parallel pools (`raydium_v4`, `raydium_cpmm`, etc.)
    /// regardless of bucket iteration order, and `"raydium_cpmm"` must be routable.
    #[test]
    fn test_pumpswap_never_eclipses_routable_pool_in_either_order() {
        assert!(is_routable_dex("raydium_cpmm"));
        assert!(!is_routable_dex("pumpswap"));
        assert!(is_valuation_only_dex("pumpswap"));

        let mints = vec!["SOL".to_string(), "MEME".to_string()];
        let mk = |addr: &str, dex: &str, ra: f64, rb: f64| PoolReserves {
            pool_address: addr.into(),
            dex: dex.into(),
            token_a_mint: "SOL".into(),
            token_b_mint: "MEME".into(),
            reserve_a: ra,
            reserve_b: rb,
            reserves_normalized: true,
            fee_rate: 0.0025,
            liquidity_usd: 50_000.0,
            pool_math: PoolMathType::ConstantProduct,
            sqrt_price_x64: None,
            liquidity: None,
            pool_program: String::new(),
            vault_a: None,
            vault_b: None,
            clmm_tick_data: None,
            decimals_a: Some(9),
            decimals_b: Some(6),
            active_id: None,
            bin_step: None,
        amm_config: None,
        };

        // Pumpswap quotes a BETTER spot rate (1 SOL -> 200 MEME) than Raydium CPMM (1 SOL -> 100 MEME).
        let pump = mk("p_pump", "pumpswap", 1_000.0, 200_000.0);
        let cpmm = mk("p_cpmm", "raydium_cpmm", 1_000.0, 100_000.0);

        for list in [vec![pump.clone(), cpmm.clone()], vec![cpmm, pump]] {
            let mut pools = HashMap::new();
            pools.insert("SOL_MEME".into(), list);
            let g = build_log_matrix_from_pools(&mints, &pools, 0.1, &[0], -0.00025, 0.0, None, 0.0);
            let ei = g.edge_info.get(&(0, 1)).expect("SOL->MEME edge");
            assert_eq!(ei.dex, "raydium_cpmm");
            assert_eq!(ei.pool_ref, "p_cpmm");
            let ei_rev = g.edge_info.get(&(1, 0)).expect("MEME->SOL edge");
            assert_eq!(ei_rev.dex, "raydium_cpmm");
        }
    }

    /// [`SYN-H09`] Joint-freshness gate admits watermark-verified quiet counter-legs
    /// when triggered by a fresh leg, while rejecting unverified lag or motionless phantoms.
    #[test]
    fn test_check_cycle_joint_freshness_invariants() {
        // Leg 0 mutated at 100, Leg 1 quiet since 80 but Geyser-verified at 100 -> OK
        assert!(check_cycle_joint_freshness(&[Some(100), Some(100)], &[Some(100), Some(80)], 100, 2).is_ok());
        // Leg 1 unverified stale snapshot at 90 -> REJECT
        assert_eq!(
            check_cycle_joint_freshness(&[Some(100), Some(90)], &[Some(100), Some(90)], 100, 2),
            Err("JOINT_FRESHNESS_STALE")
        );
        // Both legs verified at 100, but NEITHER leg mutated since slot 95 -> standing phantom REJECT
        assert_eq!(
            check_cycle_joint_freshness(&[Some(100), Some(100)], &[Some(94), Some(95)], 100, 2),
            Err("JOINT_FRESHNESS_STALE")
        );
        // Disabled when max_lag == 0
        assert!(check_cycle_joint_freshness(&[Some(10), Some(90)], &[Some(10), Some(90)], 100, 0).is_ok());
    }
}
