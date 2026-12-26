//! Pure-Integer (`0-ULP`, **ZERO `f64` / `f32`**) Differential Route Evaluator & Sizing Engine.
//!
//! Enforces **Invariant #1**:
//! - Every reserve, fee, tick/bin traversal, Kamino flash-loan fee, priority fee, B2B rebate,
//!   and optimal input size `q*` (`flash_borrow_raw`) is computed in exact integer arithmetic
//!   (`u64` / `u128`).
//! - Uses an exact integer square-root (`u128::isqrt`) closed-form analytical optimum seed on
//!   CPMM↔CPMM routes and bounded integer golden-section + terminal scan across CLMM/DLMM/PumpSwap.

use crate::types::{
    ArbOpportunity, B2bBidPolicy, CuratedPoolMeta, OfaSubmissionConfig, PoolStateEnum,
    PoolUniverse, PrecomputedRoute, ResolvedLegInt, RouteComplexityClass,
};
use arb_quote_exact::raydium_clmm::vendor::big_num::U256;
use arb_quote_exact::{ExactPool, ExactQuote, Quote, QuoteError, MAX_TX_ARRAYS};
use rustc_hash::FxHashMap;
use smallvec::SmallVec;
use solana_sdk::pubkey::Pubkey;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_OPP_ID: AtomicU64 = AtomicU64::new(1);

/// Kamino Main Market default flash-loan fee: `0.1 bps = 10 ppm` (`flashLoanFeeSf = 10^13 / 10^18 = 1e-5`).
pub const KAMINO_DEFAULT_FEE_PPM: u128 = 10;
pub const PPM_DENOM: u128 = 1_000_000;
pub const BPS_DENOM: u128 = 10_000;

/// Base Solana Ed25519 signature fee (`5_000` lamports for 1 signer).
pub const BASE_SIGNATURE_FEE_LAMPORTS: u64 = 5_000;

/// Whale dislocation threshold in SOL lamports (`7.5 SOL = 7_500_000_000` lamports)
/// or USDC micro-units (`7_500 USDC = 7_500_000_000`).
pub const WHALE_BORROW_THRESHOLD_RAW: u64 = 7_500_000_000;

/// Exact ceiling Kamino flash-loan fee in base units (`ceil(amount_in * fee_ppm / 1_000_000)`).
#[inline]
pub fn kamino_fee_ceil_raw(amount_in: u64, fee_ppm: u128) -> Option<u64> {
    if amount_in == 0 || fee_ppm == 0 {
        return Some(0);
    }
    let num = (amount_in as u128).checked_mul(fee_ppm)?;
    let fee = num.div_ceil(PPM_DENOM);
    u64::try_from(fee).ok()
}

/// Exact Agave priority fee in lamports: `ceil(cu_limit * micro_lamports / 1_000_000)`.
#[inline]
pub const fn priority_fee_lamports_int(cu_limit: u32, micro_lamports_per_cu: u64) -> u64 {
    let prod = (cu_limit as u128) * (micro_lamports_per_cu as u128);
    prod.div_ceil(1_000_000u128) as u64
}

/// Quote any unified [`PoolStateEnum`] in exact `0-ULP` integer arithmetic.
#[inline]
pub fn quote_pool_state_exact(
    state: &PoolStateEnum,
    amount_in: u64,
    a_to_b: bool,
) -> Result<Quote, QuoteError> {
    match state {
        PoolStateEnum::Core(ep) => {
            let max_arr = match ep.as_ref() {
                ExactPool::RaydiumClmm(_) | ExactPool::MeteoraDlmm(_) => 6,
                _ => MAX_TX_ARRAYS,
            };
            ep.quote_exact_in_bounded(amount_in, a_to_b, max_arr)
        }
        PoolStateEnum::PumpSwap(ps) => ps.quote_exact_in(amount_in, a_to_b),
        PoolStateEnum::Unready => Err(QuoteError::MissingArrays),
    }
}

/// Analytical closed-form integer optimum `q*` for a 2-hop Constant-Product cycle (`u128::isqrt`).
///
/// For two constant-product pools `(R_in1, R_out1, keep1_ppm)` and `(R_in2, R_out2, keep2_ppm)`:
///Composed Möbius curve: `out(q) = (E2 * q) / (D + C * q)` where:
/// - `k1 = keep1_ppm / 1e6`, `k2 = keep2_ppm / 1e6`
/// - maximizing `out(q) - (1 + fee_kamino) * q` yields `q* = (sqrt(E_num * D_num / repay_ratio) - D) / C`.
/// Used purely as an `O(1)` analytical warm-seed around which the exact `0-ULP` integer search refines!
pub fn closed_form_cpmm_two_hop_seed_u64(
    r_in_1: u64,
    r_out_1: u64,
    fee_ppm_1: u32,
    r_in_2: u64,
    r_out_2: u64,
    fee_ppm_2: u32,
    kamino_fee_ppm: u128,
    q_max: u64,
) -> Option<u64> {
    if r_in_1 == 0 || r_out_1 == 0 || r_in_2 == 0 || r_out_2 == 0 || q_max == 0 {
        return None;
    }
    let k1 = PPM_DENOM.checked_sub(fee_ppm_1 as u128)?;
    let k2 = PPM_DENOM.checked_sub(fee_ppm_2 as u128)?;
    if k1 == 0 || k2 == 0 {
        return None;
    }
    // Scale reserves down conservatively if > 2^42 so products fit comfortably inside u128 without overflow.
    let max_r = r_in_1.max(r_out_1).max(r_in_2).max(r_out_2);
    let shift = if max_r > (1u64 << 40) {
        (64 - max_r.leading_zeros()).saturating_sub(40)
    } else {
        0
    };
    let a1 = (r_in_1 >> shift).max(1) as u128;
    let b1 = (r_out_1 >> shift).max(1) as u128;
    let a2 = (r_in_2 >> shift).max(1) as u128;
    let b2 = (r_out_2 >> shift).max(1) as u128;

    // Effective composed parameters scaled by 1e6:
    // d_scaled = a1 * a2 * 1e6
    // c_scaled = a2 * k1 + (b1 * k1 / 1e6) * 1e6 = k1 * (a2 + b1)
    // e_scaled = (b1 * b2 * k1 / 1e6) * k2
    let d_s = a1.checked_mul(a2)?.checked_mul(PPM_DENOM)?;
    let c_s = k1.checked_mul(a2.checked_add(b1)?)?;
    if c_s == 0 {
        return None;
    }
    let e_s = b1
        .checked_mul(b2)?
        .checked_mul(k1)?
        .checked_div(PPM_DENOM)?
        .checked_mul(k2)?;

    let repay_ppm = PPM_DENOM.checked_add(kamino_fee_ppm)?;
    // Profitable iff e_s * 1e6 > d_s * repay_ppm
    let lhs = e_s.checked_mul(PPM_DENOM)?;
    let rhs = d_s.checked_mul(repay_ppm)?;
    if lhs <= rhs {
        return None;
    }
    // target_sq = (d_s * e_s * 1e6) / repay_ppm; since d_s * e_s can exceed u128, split isqrt:
    // sqrt(A * B) = isqrt(A) * isqrt(B) refined
    let root_d = d_s.isqrt();
    let root_e = (e_s.checked_mul(PPM_DENOM)? / repay_ppm).isqrt();
    let prod_root = root_d.checked_mul(root_e)?;
    if prod_root <= d_s {
        return None;
    }
    let q_unshifted = (prod_root - d_s) / c_s;
    let q_est = q_unshifted.checked_shl(shift).unwrap_or(q_max as u128);
    Some((q_est.min(q_max as u128).max(1)) as u64)
}

#[derive(Debug, Clone, Copy)]
pub struct SolverConfigInt {
    /// Maximum flash borrow in `WSOL` lamports (e.g., `250_000_000_000` = 250 SOL).
    pub max_borrow_wsol_raw: u64,
    /// Maximum flash borrow in `USDC` micro-units (e.g., `50_000_000_000` = 50,000 USDC).
    pub max_borrow_usdc_raw: u64,
    /// Kamino flash-loan fee in parts per million for WSOL (`10` = `0.1 bps`),
    /// and fallback for USDC when `kamino_fee_usdc_ppm` is `None`.
    pub kamino_fee_ppm: u128,
    /// Optional per-asset Kamino flash-loan fee override for USDC in parts per million
    /// (`None` = inherit `kamino_fee_ppm`; synced live from on-chain USDC `Reserve.flash_loan_fee_sf`).
    pub kamino_fee_usdc_ppm: Option<u128>,
    /// Inter-leg cascade safety in ppm (`0` for atomic single-TX exact-in, or `10..50` if desired).
    pub inter_leg_safety_ppm: u64,
    /// Dynamic upper bound in ppm (pure integer, 0 = disabled) applied per intermediate leg when
    /// `inter_leg_safety_ppm == 0` so intra-slot drift never trips intermediate `min_out_raw`,
    /// capped to `1/8` of estimated gross spread in ppm while keeping final repayment zero-loss.
    pub adaptive_inter_leg_safety_max_ppm: u64,
    /// Fixed atomic dust guard subtracted between legs (`0..=10`).
    pub inter_leg_atomic_guard: u64,
    /// Minimum net profit kept by our wallet (in borrow_mint base units) to trigger execution.
    pub min_net_profit_wsol_raw: u64,
    pub min_net_profit_usdc_raw: u64,
    ///Approximate integer price ratio `lamports_per_micro_usdc` (`e.g. 1 USDC = 6_666 lamports @ $150/SOL`)
    /// used ONLY to convert `5_000` lamport base TX fee & SOL rebate into USDC units on USDC-borrowed cycles (`0 f64`!).
    pub usdc_to_lamports_num: u64,
    pub usdc_to_lamports_den: u64,
    /// Default priority fee in micro-lamports per CU (`0` on pure partner-bundled WS backruns).
    pub default_cu_price_micro_lamports: u64,
    /// Allow USDC-borrowed flash-loan cycles (Stage-1/2 Frankfurt production sets `false` for WSOL-only).
    pub allow_usdc_borrow: bool,
    /// Upper clamp for calibrated transaction compute-unit limit (`SetComputeUnitLimit`).
    pub max_cu_limit: u32,
    /// Maximum priority fee allowed in lamports (`0` = uncapped).
    pub max_priority_fee_lamports: u64,
    /// Dynamic relay tip percentage in basis points (`0..=9800`) on `SelfOriginatingOfa`
    /// (e.g. `5_000` = 50% of net surplus above TX fee).
    pub relay_tip_share_bps: u16,
    /// Dynamic Jito / relay tip floor in lamports (e.g. from `tip_floor` p75).
    pub relay_tip_floor_lamports: u64,
    /// Upper cap on the dynamic relay tip in lamports (`0` = uncapped).
    pub relay_tip_max_lamports: u64,
    /// Protocol minimum tip floor required by the relay when tipping is active (`1_000` for Jito, `0` if off).
    pub relay_tip_min_protocol_lamports: u64,
    /// Persistent on-chain WSOL ATA balance (`0` disables own-inventory fast-path and forces Kamino).
    pub own_wsol_balance_raw: u64,
    /// Optional Jito tip-share ceiling in bps (`0` = disabled) on Mega-Whale borrows (`>= 100 SOL` or `>= 25,000 USDC`).
    pub whale_relay_tip_share_cap_bps: u16,
    /// When `true`, swaps route through `arb-pinocchio-router` (adds router + CPI dispatch CU budget).
    pub pinocchio_router_enabled: bool,
    /// When `true` (default in Kamino mode), closes the temporary WSOL ATA inline at tx end;
    /// set `false` when reusing a persistent Own-WSOL ATA so Kamino fallbacks never close it.
    pub inline_close_wsol_ata: bool,
    /// Optional Stage-2 minimum gross profit floor (lamports) for flash-loan routes (`0` = disabled).
    pub min_gross_profit_lamports: u64,
    /// Optional Stage-2 minimum gross profit floor (lamports) for Own-WSOL routes (`0` = fallback to `min_gross_profit_lamports`).
    pub min_gross_profit_own_wsol_lamports: u64,
}

impl SolverConfigInt {
    /// Effective Kamino flash-loan fee in parts per million for the given borrow asset.
    #[inline]
    pub const fn kamino_fee_ppm_for_asset(&self, is_wsol: bool) -> u128 {
        if is_wsol {
            self.kamino_fee_ppm
        } else {
            match self.kamino_fee_usdc_ppm {
                Some(v) => v,
                None => self.kamino_fee_ppm,
            }
        }
    }
}

impl Default for SolverConfigInt {
    fn default() -> Self {
        Self {
            max_borrow_wsol_raw: 200_000_000_000, // 200 SOL
            max_borrow_usdc_raw: 35_000_000_000,  // 35,000 USDC
            kamino_fee_ppm: KAMINO_DEFAULT_FEE_PPM,
            kamino_fee_usdc_ppm: None,
            inter_leg_safety_ppm: 0,
            adaptive_inter_leg_safety_max_ppm: 0,
            inter_leg_atomic_guard: 0,
            min_net_profit_wsol_raw: 15_000, // 0.000015 SOL
            min_net_profit_usdc_raw: 3_000,  // $0.003 USDC
            usdc_to_lamports_num: 6_667,     // ~$150 / SOL -> 1 micro-USDC ≈ 6.667 lamports
            usdc_to_lamports_den: 1_000,
            default_cu_price_micro_lamports: 0,
            allow_usdc_borrow: true,
            max_cu_limit: 600_000,
            max_priority_fee_lamports: 200_000,
            relay_tip_share_bps: 0,
            relay_tip_floor_lamports: 0,
            relay_tip_max_lamports: 0,
            relay_tip_min_protocol_lamports: 0,
            own_wsol_balance_raw: 0,
            whale_relay_tip_share_cap_bps: 0,
            pinocchio_router_enabled: false,
            inline_close_wsol_ata: true,
            min_gross_profit_lamports: 0,
            min_gross_profit_own_wsol_lamports: 0,
        }
    }
}

/// Calibrate cold-wallet-safe `SetComputeUnitLimit` (`135_000 ..= max_cu_limit`) with venue
/// per-leg CU (`min(default_leg_cu_p99, 75_000) + 5_000`), Kamino+ComputeBudget overhead
/// (`76_000 CU` covering cold WSOL ATA create+close), idempotent ATA overhead
/// (`18_000 CU` per unique non-borrow ATA), and Token-2022 extension overhead (`6_000 CU`).
pub fn calibrate_route_cu_limit_with_cap(
    universe: &PoolUniverse,
    route: &PrecomputedRoute,
    max_cu_limit: u32,
) -> u32 {
    calibrate_route_cu_limit_for_mode(universe, route, max_cu_limit, false)
}

/// Calibrate tight `SetComputeUnitLimit` for either Kamino flash-loan (`76_000` CU base,
/// `135_000` CU floor) or persistent own-inventory WSOL (`18_000` CU base, `95_000` CU floor).
pub fn calibrate_route_cu_limit_for_mode(
    universe: &PoolUniverse,
    route: &PrecomputedRoute,
    max_cu_limit: u32,
    use_own_wsol: bool,
) -> u32 {
    calibrate_route_cu_limit_for_router_mode(universe, route, max_cu_limit, use_own_wsol, false)
}

/// Calibrate tight `SetComputeUnitLimit` for Kamino / Own-WSOL with optional Pinocchio router
/// dispatch overhead (`+3_000` CU base + `+3_000` CU per CPI hop).
pub fn calibrate_route_cu_limit_for_router_mode(
    universe: &PoolUniverse,
    route: &PrecomputedRoute,
    max_cu_limit: u32,
    use_own_wsol: bool,
    pinocchio_router_enabled: bool,
) -> u32 {
    const TOKEN_2022_BYTES: [u8; 32] =
        solana_sdk::pubkey!("TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb").to_bytes();
    let mut total: u32 = if use_own_wsol { 18_000 } else { 76_000 };
    if pinocchio_router_enabled {
        total = total
            .saturating_add(3_000)
            .saturating_add((route.legs.len() as u32).saturating_mul(3_000));
    }
    let mut non_borrow_atas: SmallVec<[Pubkey; 4]> = SmallVec::new();
    for leg in &route.legs {
        if leg.output_mint != route.borrow_mint && !non_borrow_atas.contains(&leg.output_mint) {
            non_borrow_atas.push(leg.output_mint);
            total = total.saturating_add(18_000);
        }
        let leg_cu = universe
            .pools
            .get(usize::from(leg.pool_id))
            .map(|m| {
                if m.token_a_program.to_bytes() == TOKEN_2022_BYTES
                    || m.token_b_program.to_bytes() == TOKEN_2022_BYTES
                {
                    total = total.saturating_add(6_000);
                }
                let baseline = m.dex.default_leg_cu_p99().min(75_000);
                m.empirical_leg_cu_p99
                    .min(150_000)
                    .max(baseline)
                    .saturating_add(5_000)
            })
            .unwrap_or(75_000);
        total = total.saturating_add(leg_cu);
    }
    let base_floor: u32 = if use_own_wsol { 95_000 } else { 135_000 };
    let floor = if pinocchio_router_enabled {
        base_floor.saturating_add(6_000)
    } else {
        base_floor
    };
    let ceil = max_cu_limit.max(floor);
    total.clamp(floor, ceil)
}

/// Calibrate tight `SetComputeUnitLimit` (`220_000 ..= 600_000 CU`) using default cap.
pub fn calibrate_route_cu_limit(universe: &PoolUniverse, route: &PrecomputedRoute) -> u32 {
    calibrate_route_cu_limit_with_cap(universe, route, 600_000)
}

#[inline]
fn apply_cascade_int(out_k: u64, safety_ppm: u64, atomic_guard: u64) -> u64 {
    if out_k == 0 {
        return 0;
    }
    let keep = 1_000_000u64.saturating_sub(safety_ppm);
    let scaled = ((out_k as u128 * keep as u128) / 1_000_000u128) as u64;
    scaled.saturating_sub(atomic_guard)
}

/// Compute `(partner_rebate_lamports, rebate_in_borrow_raw, relay_tip_lamports, relay_tip_in_borrow_raw, tx_fee_in_borrow_raw, net_profit_raw, base_tx_fee_lamports, priority_micro_lamports)`
/// in pure integers (zero floats).
fn apply_bid_policy_int(
    gross_profit_raw: u64,
    is_wsol_borrow: bool,
    complexity: RouteComplexityClass,
    cu_limit: u32,
    cfg: &SolverConfigInt,
    policy: &B2bBidPolicy,
) -> Option<(u64, u64, u64, u64, u64, u64, u64, u64)> {
    let prio_micro = match policy {
        B2bBidPolicy::SelfOriginatingOfa(OfaSubmissionConfig::FullAtomicCapture {
            priority_micro_lamports,
            ..
        }) => *priority_micro_lamports,
        _ => cfg.default_cu_price_micro_lamports,
    };
    let prio_fee = priority_fee_lamports_int(cu_limit, prio_micro);
    if cfg.max_priority_fee_lamports > 0 && prio_fee > cfg.max_priority_fee_lamports {
        return None;
    }
    let base_tx_fee_lamports = BASE_SIGNATURE_FEE_LAMPORTS.saturating_add(prio_fee);

    // Convert `base_tx_fee_lamports` into `borrow_mint` raw units so deduction is unit-consistent.
    let tx_fee_in_borrow_raw = if is_wsol_borrow {
        base_tx_fee_lamports
    } else {
        let num = (base_tx_fee_lamports as u128)
            .saturating_mul(cfg.usdc_to_lamports_den.max(1) as u128);
        num.div_ceil(cfg.usdc_to_lamports_num.max(1) as u128) as u64
    };

    let distributable_raw = gross_profit_raw.checked_sub(tx_fee_in_borrow_raw)?;
    if distributable_raw == 0 {
        return None;
    }

    let distributable_lamports = if is_wsol_borrow {
        distributable_raw
    } else {
        ((distributable_raw as u128 * cfg.usdc_to_lamports_num as u128)
            / cfg.usdc_to_lamports_den.max(1) as u128) as u64
    };

    let rebate_lamports: u64 = match policy {
        B2bBidPolicy::SealedCalibrated {
            rebate_bps_by_class,
            ..
        } => {
            let bps = rebate_bps_by_class[complexity as usize].min(9_800) as u128;
            ((distributable_lamports as u128 * bps) / BPS_DENOM) as u64
        }
        B2bBidPolicy::VisibleOutbid {
            current_best_bid_lamports,
            min_increment_lamports,
            max_rebate_bps,
            ..
        } => {
            let needed = current_best_bid_lamports.saturating_add(*min_increment_lamports);
            let ceiling =
                ((distributable_lamports as u128 * (*max_rebate_bps).min(9_800) as u128) / BPS_DENOM)
                    as u64;
            if needed > ceiling {
                return None; // Rival overbid beyond our exact 0-ULP profitable ceiling -> 0 SOL burned!
            }
            needed
        }
        B2bBidPolicy::FixedBilateral {
            partner_rebate_bps, ..
        } => {
            let bps = (*partner_rebate_bps).min(9_800) as u128;
            ((distributable_lamports as u128 * bps) / BPS_DENOM) as u64
        }
        B2bBidPolicy::SelfOriginatingOfa(_) => 0,
    };

    let rebate_in_borrow_raw = if is_wsol_borrow {
        rebate_lamports
    } else {
        let num =
            (rebate_lamports as u128).saturating_mul(cfg.usdc_to_lamports_den.max(1) as u128);
        num.div_ceil(cfg.usdc_to_lamports_num.max(1) as u128) as u64
    };

    let min_net_borrow_raw = if is_wsol_borrow {
        cfg.min_net_profit_wsol_raw
    } else {
        cfg.min_net_profit_usdc_raw
    };
    let after_rebate = distributable_raw.checked_sub(rebate_in_borrow_raw)?;
    let max_surplus_borrow_raw = after_rebate.checked_sub(min_net_borrow_raw)?;
    let max_affordable_tip_lamports = if is_wsol_borrow {
        max_surplus_borrow_raw
    } else {
        ((max_surplus_borrow_raw as u128 * cfg.usdc_to_lamports_num as u128)
            / cfg.usdc_to_lamports_den.max(1) as u128) as u64
    };

    let relay_tip_lamports: u64 = match policy {
        B2bBidPolicy::SelfOriginatingOfa(_)
            if cfg.relay_tip_share_bps > 0
                || cfg.relay_tip_floor_lamports > 0
                || cfg.relay_tip_min_protocol_lamports > 0 =>
        {
            if cfg.relay_tip_max_lamports > 0
                && cfg.relay_tip_min_protocol_lamports > cfg.relay_tip_max_lamports
            {
                return None;
            }
            let mut floor_eff = cfg.relay_tip_floor_lamports;
            if cfg.relay_tip_max_lamports > 0 {
                floor_eff = floor_eff.min(cfg.relay_tip_max_lamports);
            }
            floor_eff = floor_eff.max(cfg.relay_tip_min_protocol_lamports);
            if max_affordable_tip_lamports < floor_eff {
                return None;
            }
            let bps = cfg.relay_tip_share_bps.min(9_800) as u128;
            let share_tip = ((distributable_lamports as u128 * bps) / BPS_DENOM) as u64;
            let prop_cap_bps = bps.max(7_500);
            let prop_cap = ((distributable_lamports as u128 * prop_cap_bps) / BPS_DENOM) as u64;
            let dynamic_cap = max_affordable_tip_lamports.min(prop_cap);
            let mut tip = share_tip.max(floor_eff).min(dynamic_cap.max(floor_eff));
            if cfg.relay_tip_max_lamports > 0 {
                tip = tip.min(cfg.relay_tip_max_lamports);
            }
            if tip < cfg.relay_tip_min_protocol_lamports || max_affordable_tip_lamports < tip {
                return None;
            }
            tip
        }
        _ => 0,
    };

    let relay_tip_in_borrow_raw = if is_wsol_borrow || relay_tip_lamports == 0 {
        relay_tip_lamports
    } else {
        let num =
            (relay_tip_lamports as u128).saturating_mul(cfg.usdc_to_lamports_den.max(1) as u128);
        num.div_ceil(cfg.usdc_to_lamports_num.max(1) as u128) as u64
    };

    let net_profit_raw = after_rebate.checked_sub(relay_tip_in_borrow_raw)?;
    if net_profit_raw < min_net_borrow_raw {
        return None;
    }
    Some((
        rebate_lamports,
        rebate_in_borrow_raw,
        relay_tip_lamports,
        relay_tip_in_borrow_raw,
        tx_fee_in_borrow_raw,
        net_profit_raw,
        base_tx_fee_lamports,
        prio_micro,
    ))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EvalClass {
    TooSmall,
    Ok { out: u64, gross_after_kamino: i128 },
    TooLarge,
}

#[inline]
fn eval_route_chain(
    route: &PrecomputedRoute,
    leg_states: &[&PoolStateEnum],
    cfg: &SolverConfigInt,
    q: u64,
    mut leg_memo: Option<&mut FxHashMap<(u16, bool, u64), Result<u64, QuoteError>>>,
) -> EvalClass {
    if q == 0 {
        return EvalClass::TooSmall;
    }
    let mut amt = q;
    for (idx, leg) in route.legs.iter().enumerate() {
        if idx > 0 {
            amt = apply_cascade_int(amt, cfg.inter_leg_safety_ppm, cfg.inter_leg_atomic_guard);
            if amt == 0 {
                return EvalClass::TooSmall;
            }
        }
        let quoted: Result<u64, QuoteError> = if let Some(memo) = leg_memo.as_deref_mut() {
            let key = (leg.pool_id, leg.a_to_b, amt);
            if let Some(&cached) = memo.get(&key) {
                cached
            } else {
                let res = quote_pool_state_exact(leg_states[idx], amt, leg.a_to_b).map(|r| r.amount_out);
                memo.insert(key, res);
                res
            }
        } else {
            quote_pool_state_exact(leg_states[idx], amt, leg.a_to_b).map(|r| r.amount_out)
        };
        match quoted {
            Ok(0) => return EvalClass::TooSmall,
            Ok(out) => amt = out,
            Err(QuoteError::ZeroAmount) => return EvalClass::TooSmall,
            Err(_) => return EvalClass::TooLarge,
        }
    }
    let Some(kfee) = kamino_fee_ceil_raw(q, cfg.kamino_fee_ppm) else {
        return EvalClass::TooLarge;
    };
    // Kamino KLend `ReserveFees::calculate_fees` rejects `origination_fee_f >= amount`
    // (`LendingError::BorrowTooSmall`, e.g. `q == 1` whenever `flash_loan_fee_sf > 0`).
    if cfg.kamino_fee_ppm > 0 && kfee >= q {
        return EvalClass::TooSmall;
    }
    let repay = (q as i128) + (kfee as i128);
    EvalClass::Ok {
        out: amt,
        gross_after_kamino: (amt as i128) - repay,
    }
}

#[inline]
fn compress_ceil_ratio_u256(n: U256, d: U256) -> Option<(u128, u128)> {
    if d.is_zero() {
        return None;
    }
    if n.is_zero() {
        return Some((0, 1));
    }
    let bits = n.bits().max(d.bits());
    if bits <= 120 {
        return Some((n.as_u128(), d.as_u128()));
    }
    let s = bits - 120;
    let ds = d >> s;
    if ds.is_zero() {
        return None;
    }
    let ns = (n >> s) + U256::from(1u64);
    Some((ns.as_u128(), ds.as_u128()))
}

#[inline]
pub(crate) fn mul_ceil_ratio(a: (u128, u128), b: (u128, u128)) -> Option<(u128, u128)> {
    let n = U256::from(a.0) * U256::from(b.0);
    let d = U256::from(a.1) * U256::from(b.1);
    compress_ceil_ratio_u256(n, d)
}

/// Exact `O(1)` zero-impact spot ceiling ratio `(num, den)` across all 6 venues:
/// guarantees `exact_quote(amt).amount_out <= floor(amt * num / den)` for all `amt >= 1`.
pub fn leg_spot_ceiling_ratio(state: &PoolStateEnum, a_to_b: bool) -> Option<(u128, u128)> {
    match state {
        PoolStateEnum::Unready => None,
        PoolStateEnum::PumpSwap(ps) => {
            let eff_q = ps.effective_quote_reserve().ok()?;
            if ps.base_reserve == 0 || eff_q == 0 {
                return None;
            }
            let cr_bps = if ps.coin_creator != [0u8; 32] {
                ps.creator_fee_bps
            } else {
                0
            };
            let tot = (ps.lp_fee_bps as u128)
                .checked_add(ps.protocol_fee_bps as u128)?
                .checked_add(cr_bps as u128)?;
            if a_to_b {
                let keep = 10_000u128.checked_sub(tot)?;
                let n = U256::from(eff_q) * U256::from(keep);
                let d = U256::from(ps.base_reserve) * U256::from(10_000u64);
                compress_ceil_ratio_u256(n, d)
            } else {
                let n = U256::from(ps.base_reserve) * U256::from(10_000u64);
                let d = U256::from(eff_q) * U256::from(10_000u128.checked_add(tot)?);
                compress_ceil_ratio_u256(n, d)
            }
        }
        PoolStateEnum::Core(ep) => match ep.as_ref() {
            ExactPool::RaydiumV4(v4) => {
                if v4.swap_fee_denominator == 0 {
                    return None;
                }
                let coin = v4.coin_vault_amount.checked_sub(v4.need_take_pnl_coin)?;
                let pc = v4.pc_vault_amount.checked_sub(v4.need_take_pnl_pc)?;
                let (rin, rout) = if a_to_b { (coin, pc) } else { (pc, coin) };
                if rin == 0 || rout == 0 {
                    return None;
                }
                let keep = v4
                    .swap_fee_denominator
                    .checked_sub(v4.swap_fee_numerator)?;
                let n = U256::from(rout) * U256::from(keep);
                let d = U256::from(rin) * U256::from(v4.swap_fee_denominator);
                compress_ceil_ratio_u256(n, d)
            }
            ExactPool::RaydiumCpmm(cp) => {
                let (r0, r1) = cp.swap_reserves().ok()?;
                let (rin, rout) = if a_to_b { (r0, r1) } else { (r1, r0) };
                if rin == 0 || rout == 0 {
                    return None;
                }
                let creator_on_input = match cp.creator_fee_on {
                    0 => true,
                    1 => a_to_b,
                    2 => !a_to_b,
                    _ => return None,
                };
                let cr = if cp.enable_creator_fee {
                    cp.creator_fee_rate as u128
                } else {
                    0u128
                };
                let denom = arb_quote_exact::cp::CPMM_FEE_DENOMINATOR as u128;
                if creator_on_input {
                    let keep = denom.checked_sub((cp.trade_fee_rate as u128).checked_add(cr)?)?;
                    let n = U256::from(rout) * U256::from(keep);
                    let d = U256::from(rin) * U256::from(denom);
                    compress_ceil_ratio_u256(n, d)
                } else {
                    let k1 = denom.checked_sub(cp.trade_fee_rate as u128)?;
                    let k2 = denom.checked_sub(cr)?;
                    let n = U256::from(rout) * U256::from(k1 * k2);
                    let d = U256::from(rin) * U256::from(denom * denom);
                    compress_ceil_ratio_u256(n, d)
                }
            }
            ExactPool::RaydiumClmm(cl) => {
                if cl.dynamic_fee_enabled || cl.sqrt_price_x64 == 0 || cl.trade_fee_rate >= 1_000_000 {
                    return None;
                }
                let keep = (1_000_000u32 - cl.trade_fee_rate) as u128;
                let sp = U256::from(cl.sqrt_price_x64);
                let sp_sq = sp.checked_mul(sp)?;
                if sp_sq.is_zero() {
                    return None;
                }
                if a_to_b {
                    let n = sp_sq.checked_mul(U256::from(keep))?;
                    let d = U256::from(1_000_000u64) << 128;
                    compress_ceil_ratio_u256(n, d)
                } else {
                    let n = U256::from(keep) << 128;
                    let d = sp_sq.checked_mul(U256::from(1_000_000u64))?;
                    compress_ceil_ratio_u256(n, d)
                }
            }
            ExactPool::Whirlpool(wp) => {
                if wp.is_adaptive_fee() || wp.sqrt_price == 0 || u32::from(wp.fee_rate) >= 1_000_000 {
                    return None;
                }
                let keep = (1_000_000u32 - u32::from(wp.fee_rate)) as u128;
                let sp = U256::from(wp.sqrt_price);
                let sp_sq = sp.checked_mul(sp)?;
                if sp_sq.is_zero() {
                    return None;
                }
                if a_to_b {
                    let n = sp_sq.checked_mul(U256::from(keep))?;
                    let d = U256::from(1_000_000u64) << 128;
                    compress_ceil_ratio_u256(n, d)
                } else {
                    let n = U256::from(keep) << 128;
                    let d = sp_sq.checked_mul(U256::from(1_000_000u64))?;
                    compress_ceil_ratio_u256(n, d)
                }
            }
            ExactPool::MeteoraDlmm(dl) => {
                const DLMM_FEE_PREC: u128 = 1_000_000_000;
                const DLMM_MAX_FEE: u128 = 100_000_000;
                let base_fee = dl.base_fee().min(DLMM_MAX_FEE);
                let keep = DLMM_FEE_PREC - base_fee;
                let p0 = arb_quote_exact::dlmm::get_price_from_id(dl.active_id, dl.bin_step)?;
                let arr_idx = arb_quote_exact::dlmm::bin_id_to_bin_array_index(dl.active_id);
                let bin_off = (dl.active_id - arr_idx * arb_quote_exact::dlmm::MAX_BIN_PER_ARRAY) as usize;
                let bin_price = dl
                    .bin_arrays
                    .get(&i64::from(arr_idx))
                    .and_then(|bins| bins.get(bin_off))
                    .map(|b| b.price)
                    .filter(|&p| p != 0);
                let p_base = match bin_price {
                    Some(bp) if a_to_b => p0.max(bp),
                    Some(bp) => p0.min(bp),
                    None => p0,
                };
                let pad = (p_base >> 32).saturating_add(16);
                if a_to_b {
                    let p_ub = p_base.saturating_add(pad);
                    let n = U256::from(p_ub).checked_mul(U256::from(keep))?;
                    let d = U256::from(DLMM_FEE_PREC) << 64;
                    compress_ceil_ratio_u256(n, d)
                } else {
                    let p_lb = p_base.checked_sub(pad).filter(|&v| v > 0)?;
                    let n = U256::from(keep) << 64;
                    let d = U256::from(p_lb).checked_mul(U256::from(DLMM_FEE_PREC))?;
                    compress_ceil_ratio_u256(n, d)
                }
            }
        },
    }
}

#[inline]
pub(crate) fn spot_slope_profitable(ratio: (u128, u128), kamino_fee_ppm: u128) -> bool {
    U256::from(ratio.0) * U256::from(PPM_DENOM)
        > U256::from(ratio.1) * U256::from(PPM_DENOM.saturating_add(kamino_fee_ppm))
}

#[inline]
pub(crate) fn spot_upper_bound_gross(
    q: u64,
    ratio: (u128, u128),
    kamino_fee_ppm: u128,
) -> Option<i128> {
    if ratio.1 == 0 {
        return None;
    }
    let out_ub = (U256::from(q) * U256::from(ratio.0)) / U256::from(ratio.1);
    if out_ub > U256::from(i128::MAX as u128) {
        return None;
    }
    let kfee = kamino_fee_ceil_raw(q, kamino_fee_ppm)?;
    let repay = (q as i128) + (kfee as i128);
    Some((out_ub.as_u128() as i128) - repay)
}

/// Minimum gross profit after Kamino fee required to pass `apply_bid_policy_int`, `min_net_profit`,
/// and strictly beat `best_net_lamports_so_far`, returning `None` if priority fee violates cap.
pub(crate) fn compute_min_gross_req_and_cu(
    universe: &PoolUniverse,
    route: &PrecomputedRoute,
    is_wsol: bool,
    cfg: &SolverConfigInt,
    policy: &B2bBidPolicy,
    best_net_lamports_so_far: Option<u128>,
) -> Option<(i128, u32)> {
    let use_own_wsol_cu =
        is_wsol && cfg.kamino_fee_ppm == 0 && cfg.own_wsol_balance_raw >= cfg.max_borrow_wsol_raw;
    let cu_limit = calibrate_route_cu_limit_for_router_mode(
        universe,
        route,
        cfg.max_cu_limit,
        use_own_wsol_cu,
        cfg.pinocchio_router_enabled,
    );
    let prio_micro = match policy {
        B2bBidPolicy::SelfOriginatingOfa(OfaSubmissionConfig::FullAtomicCapture {
            priority_micro_lamports,
            ..
        }) => *priority_micro_lamports,
        _ => cfg.default_cu_price_micro_lamports,
    };
    let prio_fee = priority_fee_lamports_int(cu_limit, prio_micro);
    if cfg.max_priority_fee_lamports > 0 && prio_fee > cfg.max_priority_fee_lamports {
        return None;
    }
    let base_tx_fee_lamports = BASE_SIGNATURE_FEE_LAMPORTS.saturating_add(prio_fee);
    let tx_fee_in_borrow_raw = if is_wsol {
        base_tx_fee_lamports
    } else {
        let num = (base_tx_fee_lamports as u128)
            .saturating_mul(cfg.usdc_to_lamports_den.max(1) as u128);
        num.div_ceil(cfg.usdc_to_lamports_num.max(1) as u128) as u64
    };

    let min_net = if is_wsol {
        cfg.min_net_profit_wsol_raw
    } else {
        cfg.min_net_profit_usdc_raw
    };
    let mut req_net_raw = min_net as u128;
    if let Some(prev) = best_net_lamports_so_far {
        if is_wsol {
            req_net_raw = req_net_raw.max(prev.saturating_add(1));
        } else {
            let num = cfg.usdc_to_lamports_num as u128;
            if num == 0 {
                return None;
            }
            let den = cfg.usdc_to_lamports_den.max(1) as u128;
            req_net_raw = req_net_raw.max((prev.saturating_add(1)).saturating_mul(den).div_ceil(num));
        }
    }

    let min_dist: u128 = if is_wsol {
        match policy {
            B2bBidPolicy::SealedCalibrated {
                rebate_bps_by_class,
                ..
            } => {
                let bps = rebate_bps_by_class[route.complexity as usize]
                    .min(rebate_bps_by_class[RouteComplexityClass::WhaleDislocation as usize])
                    .min(9_800) as u128;
                let keep_bps = BPS_DENOM - bps;
                (req_net_raw.saturating_mul(BPS_DENOM))
                    .saturating_sub(BPS_DENOM - 1)
                    .div_ceil(keep_bps)
            }
            B2bBidPolicy::FixedBilateral {
                partner_rebate_bps, ..
            } => {
                let bps = (*partner_rebate_bps).min(9_800) as u128;
                let keep_bps = BPS_DENOM - bps;
                (req_net_raw.saturating_mul(BPS_DENOM))
                    .saturating_sub(BPS_DENOM - 1)
                    .div_ceil(keep_bps)
            }
            B2bBidPolicy::VisibleOutbid {
                current_best_bid_lamports,
                min_increment_lamports,
                ..
            } => req_net_raw
                .saturating_add(*current_best_bid_lamports as u128)
                .saturating_add(*min_increment_lamports as u128),
            B2bBidPolicy::SelfOriginatingOfa(_) => {
                if cfg.relay_tip_share_bps > 0
                    || cfg.relay_tip_floor_lamports > 0
                    || cfg.relay_tip_min_protocol_lamports > 0
                {
                    let mut floor_eff = cfg.relay_tip_floor_lamports;
                    if cfg.relay_tip_max_lamports > 0 {
                        floor_eff = floor_eff.min(cfg.relay_tip_max_lamports);
                    }
                    if cfg.relay_tip_max_lamports > 0
                        && cfg.relay_tip_min_protocol_lamports > cfg.relay_tip_max_lamports
                    {
                        return None;
                    }
                    floor_eff = floor_eff.max(cfg.relay_tip_min_protocol_lamports);
                    req_net_raw.saturating_add(floor_eff as u128)
                } else {
                    req_net_raw
                }
            }
        }
    } else {
        req_net_raw
    };

    let mut min_gross_req = (tx_fee_in_borrow_raw as i128) + (min_dist.max(1) as i128);
    let eff_min_gross_lamports = if use_own_wsol_cu && cfg.min_gross_profit_own_wsol_lamports > 0 {
        cfg.min_gross_profit_own_wsol_lamports
    } else {
        cfg.min_gross_profit_lamports
    };
    if eff_min_gross_lamports > 0 {
        let floor_borrow = if is_wsol {
            eff_min_gross_lamports as i128
        } else {
            let num = cfg.usdc_to_lamports_num as u128;
            if num == 0 {
                return None;
            }
            let den = cfg.usdc_to_lamports_den.max(1) as u128;
            (eff_min_gross_lamports as u128)
                .saturating_mul(den)
                .div_ceil(num) as i128
        };
        min_gross_req = min_gross_req.max(floor_borrow);
    }
    Some((min_gross_req, cu_limit))
}

/// Compute a sound integer break-even lower bound `q_be` such that
/// `spot_upper_bound_gross(q, ratio, kamino_fee_ppm) >= req_safe` for `q >= q_be`.
#[inline]
fn compute_breakeven_start_probe(
    ratio: Option<(u128, u128)>,
    kamino_fee_ppm: u128,
    min_gross_req: i128,
    q_max: u64,
) -> (u64, bool) {
    let fallback = 10_000u64.min(q_max).max(1);
    let Some((num, den)) = ratio else {
        return (fallback, false);
    };
    if den == 0 {
        return (fallback, false);
    }
    let lhs = U256::from(num) * U256::from(PPM_DENOM);
    let rhs = U256::from(den) * U256::from(PPM_DENOM.saturating_add(kamino_fee_ppm));
    if lhs <= rhs {
        return (q_max, true);
    }
    let excess = lhs - rhs;
    let req_safe = (min_gross_req.saturating_sub(2)).max(1) as u128;
    let denom_prod = U256::from(den) * U256::from(PPM_DENOM);
    let numer = U256::from(req_safe) * denom_prod;
    let q_be_u256 = (numer + excess - U256::from(1u64)) / excess;
    let q_be = if q_be_u256 > U256::from(u64::MAX) {
        q_max.saturating_add(1)
    } else {
        q_be_u256.as_u64().max(1)
    };
    (q_be, true)
}

#[inline]
fn parabolic_polish_int(x0: u64, y0: i128, x1: u64, y1: i128, x2: u64, y2: i128) -> Option<u64> {
    if !(x0 < x1 && x1 < x2) || x2 - x0 <= 2 {
        return None;
    }
    let d10 = i128::from(x1) - i128::from(x0);
    let d12 = i128::from(x1) - i128::from(x2);
    let f10 = y1.checked_sub(y0)?;
    let f12 = y1.checked_sub(y2)?;
    let t1 = d10.checked_mul(d10)?.checked_mul(f12)?;
    let t2 = d12.checked_mul(d12)?.checked_mul(f10)?;
    let num = t1.checked_sub(t2)?;
    let den = d10
        .checked_mul(f12)?
        .checked_sub(d12.checked_mul(f10)?)?
        .checked_mul(2)?;
    if den == 0 {
        return None;
    }
    let step = num.checked_div(den)?;
    let xv = i128::from(x1).checked_sub(step)?;
    let lo = i128::from(x0) + 1;
    let hi = i128::from(x2) - 1;
    let clamped = xv.clamp(lo, hi) as u64;
    (clamped != x1).then_some(clamped)
}

/// Evaluate a single [`PrecomputedRoute`] in **100% pure integer arithmetic (`0-ULP`)**
/// and return the optimal [`ArbOpportunity`] if `net_profit_raw >= min_net_profit`.
///
/// Uses an `O(1)` exact `U256` spot-ceiling filter, logarithmic geometric probe ramp,
/// monotone interval upper-bound pruning (`out(q_hi) - repay(q_lo)`), and optional cross-route
/// memoization + profit threshold sharing with **zero false negatives** and `0-ULP` parity.
pub fn optimize_route_exact_int<'a, F>(
    universe: &PoolUniverse,
    route: &PrecomputedRoute,
    detect_slot: u64,
    wsol_mint: &Pubkey,
    cfg: &SolverConfigInt,
    policy: &B2bBidPolicy,
    pool_state_of: F,
) -> Option<ArbOpportunity>
where
    F: Fn(u16) -> PoolStateEnum + 'a,
{
    optimize_route_exact_int_from_cb(
        universe,
        route,
        detect_slot,
        wsol_mint,
        cfg,
        policy,
        pool_state_of,
        true,
        None,
        None,
        None,
    )
}

/// Zero-clone entry point accepting already-borrowed `&PoolStateEnum` leg references.
#[allow(clippy::too_many_arguments)]
pub(crate) fn optimize_route_exact_int_with_refs<'a>(
    universe: &PoolUniverse,
    route: &PrecomputedRoute,
    detect_slot: u64,
    wsol_mint: &Pubkey,
    cfg: &SolverConfigInt,
    policy: &B2bBidPolicy,
    leg_states: &[&'a PoolStateEnum],
    best_net_lamports_so_far: Option<u128>,
    spot_ratio_override: Option<Option<(u128, u128)>>,
    leg_memo: Option<&mut FxHashMap<(u16, bool, u64), Result<u64, QuoteError>>>,
) -> Option<ArbOpportunity> {
    optimize_route_exact_int_impl(
        universe,
        route,
        detect_slot,
        wsol_mint,
        cfg,
        policy,
        leg_states,
        true,
        best_net_lamports_so_far,
        spot_ratio_override,
        leg_memo,
    )
}

/// Context-aware entry point enabling cross-route leg-quote memoization and best-net floor sharing.
#[allow(clippy::too_many_arguments)]
pub fn optimize_route_exact_int_with_context<'a, F>(
    universe: &PoolUniverse,
    route: &PrecomputedRoute,
    detect_slot: u64,
    wsol_mint: &Pubkey,
    cfg: &SolverConfigInt,
    policy: &B2bBidPolicy,
    pool_state_of: F,
    best_net_lamports_so_far: Option<u128>,
    spot_ratio_override: Option<Option<(u128, u128)>>,
    leg_memo: Option<&mut FxHashMap<(u16, bool, u64), Result<u64, QuoteError>>>,
) -> Option<ArbOpportunity>
where
    F: Fn(u16) -> PoolStateEnum + 'a,
{
    optimize_route_exact_int_from_cb(
        universe,
        route,
        detect_slot,
        wsol_mint,
        cfg,
        policy,
        pool_state_of,
        true,
        best_net_lamports_so_far,
        spot_ratio_override,
        leg_memo,
    )
}

/// Unpruned reference solver kept for exhaustive `10_000`-route zero-false-negative parity tests.
#[cfg(test)]
pub(crate) fn optimize_route_exact_int_reference<'a, F>(
    universe: &PoolUniverse,
    route: &PrecomputedRoute,
    detect_slot: u64,
    wsol_mint: &Pubkey,
    cfg: &SolverConfigInt,
    policy: &B2bBidPolicy,
    pool_state_of: F,
) -> Option<ArbOpportunity>
where
    F: Fn(u16) -> PoolStateEnum + 'a,
{
    optimize_route_exact_int_from_cb(
        universe,
        route,
        detect_slot,
        wsol_mint,
        cfg,
        policy,
        pool_state_of,
        false,
        None,
        None,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
fn optimize_route_exact_int_from_cb<'a, F>(
    universe: &PoolUniverse,
    route: &PrecomputedRoute,
    detect_slot: u64,
    wsol_mint: &Pubkey,
    cfg: &SolverConfigInt,
    policy: &B2bBidPolicy,
    pool_state_of: F,
    fast_monotone_prune: bool,
    best_net_lamports_so_far: Option<u128>,
    spot_ratio_override: Option<Option<(u128, u128)>>,
    leg_memo: Option<&mut FxHashMap<(u16, bool, u64), Result<u64, QuoteError>>>,
) -> Option<ArbOpportunity>
where
    F: Fn(u16) -> PoolStateEnum + 'a,
{
    if route.legs.len() < 2 {
        return None;
    }
    let mut owned: SmallVec<[PoolStateEnum; 4]> = SmallVec::with_capacity(route.legs.len());
    for leg in &route.legs {
        let st = pool_state_of(leg.pool_id);
        if matches!(st, PoolStateEnum::Unready) {
            return None;
        }
        owned.push(st);
    }
    let refs: SmallVec<[&PoolStateEnum; 4]> = owned.iter().collect();
    optimize_route_exact_int_impl(
        universe,
        route,
        detect_slot,
        wsol_mint,
        cfg,
        policy,
        &refs,
        fast_monotone_prune,
        best_net_lamports_so_far,
        spot_ratio_override,
        leg_memo,
    )
}

#[inline]
fn opp_meets_min_gross_floor(
    opp: &ArbOpportunity,
    is_wsol: bool,
    cfg: &SolverConfigInt,
) -> bool {
    let eff_min = if opp.use_own_wsol && cfg.min_gross_profit_own_wsol_lamports > 0 {
        cfg.min_gross_profit_own_wsol_lamports
    } else {
        cfg.min_gross_profit_lamports
    };
    if eff_min == 0 {
        return true;
    }
    let gross_lamports: u64 = if is_wsol {
        opp.gross_profit_raw
    } else {
        ((u128::from(opp.gross_profit_raw) * u128::from(cfg.usdc_to_lamports_num))
            / u128::from(cfg.usdc_to_lamports_den.max(1)))
        .min(u128::from(u64::MAX)) as u64
    };
    gross_lamports >= eff_min
}

#[allow(clippy::too_many_arguments)]
fn optimize_route_exact_int_impl<'a>(
    universe: &PoolUniverse,
    route: &PrecomputedRoute,
    detect_slot: u64,
    wsol_mint: &Pubkey,
    cfg: &SolverConfigInt,
    policy: &B2bBidPolicy,
    leg_states: &[&'a PoolStateEnum],
    fast_monotone_prune: bool,
    best_net_lamports_so_far: Option<u128>,
    spot_ratio_override: Option<Option<(u128, u128)>>,
    mut leg_memo: Option<&mut FxHashMap<(u16, bool, u64), Result<u64, QuoteError>>>,
) -> Option<ArbOpportunity> {
    let is_wsol = &route.borrow_mint == wsol_mint;
    let own_cap = if is_wsol && cfg.own_wsol_balance_raw > 0 {
        cfg.max_borrow_wsol_raw.min(cfg.own_wsol_balance_raw)
    } else {
        0
    };

    // Case A: Own-WSOL covers the entire borrow cap -> single solve with zero Kamino fee.
    if is_wsol && own_cap >= cfg.max_borrow_wsol_raw && cfg.max_borrow_wsol_raw > 0 {
        let own_cfg = SolverConfigInt {
            kamino_fee_ppm: 0,
            ..*cfg
        };
        return optimize_route_exact_int_inner(
            universe,
            route,
            detect_slot,
            wsol_mint,
            &own_cfg,
            policy,
            leg_states,
            fast_monotone_prune,
            best_net_lamports_so_far,
            spot_ratio_override,
            leg_memo,
        )
        .filter(|o| opp_meets_min_gross_floor(o, true, &own_cfg));
    }

    let kamino_cand = optimize_route_exact_int_inner(
        universe,
        route,
        detect_slot,
        wsol_mint,
        cfg,
        policy,
        leg_states,
        fast_monotone_prune,
        best_net_lamports_so_far,
        spot_ratio_override,
        leg_memo.as_deref_mut(),
    )
    .filter(|k| opp_meets_min_gross_floor(k, is_wsol, cfg));

    if is_wsol && own_cap > 0 {
        // Case B1: optimal Kamino size already fits inside Own-WSOL -> already priced as Own-WSOL.
        if kamino_cand.as_ref().is_some_and(|o| o.use_own_wsol) {
            return kamino_cand;
        }
        let own_cfg = SolverConfigInt {
            max_borrow_wsol_raw: own_cap,
            kamino_fee_ppm: 0,
            ..*cfg
        };
        let own_prune_floor = best_net_lamports_so_far.map(|b| (b * 100) / 135);

        // Case B2: Kamino won above `own_cap`; include kink guard near `own_cap - 1`.
        if let Some(ref k) = kamino_cand {
            let kink_tol = (own_cap >> 11).max(128);
            let kink_opp = if k.flash_borrow_raw.saturating_sub(own_cap) <= kink_tol && own_cap > 1 {
                let q_kink = own_cap.saturating_sub(1);
                if let EvalClass::Ok { out, .. } =
                    eval_route_chain(route, leg_states, &own_cfg, q_kink, leg_memo.as_deref_mut())
                {
                    let cu = calibrate_route_cu_limit_for_router_mode(
                        universe,
                        route,
                        own_cfg.max_cu_limit,
                        true,
                        own_cfg.pinocchio_router_enabled,
                    );
                    build_opportunity_from_best_q(
                        universe,
                        route,
                        detect_slot,
                        true,
                        &own_cfg,
                        policy,
                        leg_states,
                        q_kink,
                        out,
                        cu,
                    )
                    .filter(|o| opp_meets_min_gross_floor(o, true, &own_cfg))
                } else {
                    None
                }
            } else {
                None
            };
            let own_cand = optimize_route_exact_int_inner(
                universe,
                route,
                detect_slot,
                wsol_mint,
                &own_cfg,
                policy,
                leg_states,
                fast_monotone_prune,
                own_prune_floor,
                spot_ratio_override,
                leg_memo,
            )
            .filter(|o| opp_meets_min_gross_floor(o, true, &own_cfg));
            let best_own = match (kink_opp, own_cand) {
                (Some(a), Some(b)) => Some(if a.net_profit_raw >= b.net_profit_raw { a } else { b }),
                (Some(a), None) => Some(a),
                (None, Some(b)) => Some(b),
                (None, None) => None,
            };
            if let Some(o) = best_own {
                let req_kamino_edge = (o.net_profit_raw.saturating_mul(35) / 100).max(25_000);
                return if k.net_profit_raw >= o.net_profit_raw.saturating_add(req_kamino_edge) {
                    kamino_cand
                } else {
                    Some(o)
                };
            }
            return kamino_cand;
        }

        // Case B3: Kamino returned None; skip Own-WSOL solve ONLY if a proven lower bound `q_be > own_cap`.
        if fast_monotone_prune {
            if let Some((min_gross_own, _)) =
                compute_min_gross_req_and_cu(universe, route, true, &own_cfg, policy, own_prune_floor)
            {
                let ratio_own = match spot_ratio_override {
                    Some(r) => r,
                    None => {
                        let mut acc = Some((1u128, 1u128));
                        for (idx, leg) in route.legs.iter().enumerate() {
                            if idx > 0 && own_cfg.inter_leg_safety_ppm > 0 {
                                let keep = PPM_DENOM.saturating_sub(own_cfg.inter_leg_safety_ppm as u128);
                                acc = acc.and_then(|r| mul_ceil_ratio(r, (keep, PPM_DENOM)));
                            }
                            let lr = leg_spot_ceiling_ratio(leg_states[idx], leg.a_to_b);
                            acc = acc.and_then(|r| lr.and_then(|l| mul_ceil_ratio(r, l)));
                        }
                        acc
                    }
                };
                let (q_be_own, is_proven) =
                    compute_breakeven_start_probe(ratio_own, 0, min_gross_own, own_cap);
                if is_proven && q_be_own > own_cap {
                    return None;
                }
            }
        }
        return optimize_route_exact_int_inner(
            universe,
            route,
            detect_slot,
            wsol_mint,
            &own_cfg,
            policy,
            leg_states,
            fast_monotone_prune,
            own_prune_floor,
            spot_ratio_override,
            leg_memo,
        )
        .filter(|o| opp_meets_min_gross_floor(o, true, &own_cfg));
    }
    kamino_cand
}

#[allow(clippy::too_many_arguments)]
fn optimize_route_exact_int_inner<'a>(
    universe: &PoolUniverse,
    route: &PrecomputedRoute,
    detect_slot: u64,
    wsol_mint: &Pubkey,
    cfg: &SolverConfigInt,
    policy: &B2bBidPolicy,
    leg_states: &[&'a PoolStateEnum],
    fast_monotone_prune: bool,
    best_net_lamports_so_far: Option<u128>,
    spot_ratio_override: Option<Option<(u128, u128)>>,
    mut leg_memo: Option<&mut FxHashMap<(u16, bool, u64), Result<u64, QuoteError>>>,
) -> Option<ArbOpportunity> {
    if route.legs.len() < 2 || leg_states.len() != route.legs.len() {
        return None;
    }
    let is_wsol = &route.borrow_mint == wsol_mint;
    if !is_wsol && !cfg.allow_usdc_borrow {
        return None;
    }
    let route_kamino_fee_ppm = cfg.kamino_fee_ppm_for_asset(is_wsol);
    let router_cfg_override;
    let needs_router_zero = cfg.pinocchio_router_enabled
        && (cfg.inter_leg_safety_ppm != 0
            || cfg.adaptive_inter_leg_safety_max_ppm != 0
            || cfg.inter_leg_atomic_guard != 0);
    let needs_fee_override = route_kamino_fee_ppm != cfg.kamino_fee_ppm;
    let cfg = if needs_router_zero || needs_fee_override {
        router_cfg_override = SolverConfigInt {
            kamino_fee_ppm: route_kamino_fee_ppm,
            inter_leg_safety_ppm: if needs_router_zero { 0 } else { cfg.inter_leg_safety_ppm },
            adaptive_inter_leg_safety_max_ppm: if needs_router_zero {
                0
            } else {
                cfg.adaptive_inter_leg_safety_max_ppm
            },
            inter_leg_atomic_guard: if needs_router_zero { 0 } else { cfg.inter_leg_atomic_guard },
            ..*cfg
        };
        &router_cfg_override
    } else {
        cfg
    };
    let mut leg_metas: SmallVec<[&CuratedPoolMeta; 4]> = SmallVec::with_capacity(route.legs.len());
    for (idx, leg) in route.legs.iter().enumerate() {
        let meta = universe.pools.get(usize::from(leg.pool_id))?;
        if matches!(leg_states[idx], PoolStateEnum::Unready) {
            return None;
        }
        leg_metas.push(meta);
    }

    let q_max = if is_wsol {
        cfg.max_borrow_wsol_raw
    } else {
        cfg.max_borrow_usdc_raw
    };
    if q_max == 0 {
        return None;
    }

    let (min_gross_req, calibrated_cu_limit) = compute_min_gross_req_and_cu(
        universe,
        route,
        is_wsol,
        cfg,
        policy,
        best_net_lamports_so_far,
    )?;
    let floor_thresh = (min_gross_req - 1).max(0);

    let spot_ratio_opt = if fast_monotone_prune {
        let ratio = match spot_ratio_override {
            Some(r) => r,
            None => {
                let mut acc = Some((1u128, 1u128));
                for (idx, leg) in route.legs.iter().enumerate() {
                    if idx > 0 && cfg.inter_leg_safety_ppm > 0 {
                        let keep = PPM_DENOM.saturating_sub(cfg.inter_leg_safety_ppm as u128);
                        acc = acc.and_then(|r| mul_ceil_ratio(r, (keep, PPM_DENOM)));
                    }
                    let lr = leg_spot_ceiling_ratio(&leg_states[idx], leg.a_to_b);
                    acc = acc.and_then(|r| lr.and_then(|l| mul_ceil_ratio(r, l)));
                }
                acc
            }
        };
        if let Some(r) = ratio {
            if !spot_slope_profitable(r, cfg.kamino_fee_ppm) {
                return None;
            }
            if let Some(max_ub) = spot_upper_bound_gross(q_max, r, cfg.kamino_fee_ppm) {
                if max_ub <= floor_thresh {
                    return None;
                }
            }
        }
        ratio
    } else {
        None
    };

    // 1. Exponential + binary search for `lo_ok` (smallest valid input `>= start_probe`).
    let (start_probe, is_proven_lower_bound) = if fast_monotone_prune {
        let (be, proven) =
            compute_breakeven_start_probe(spot_ratio_opt, cfg.kamino_fee_ppm, min_gross_req, q_max);
        if proven && be > q_max {
            return None;
        }
        (be.clamp(1, q_max), proven)
    } else {
        (10_000u64.min(q_max).max(1), false)
    };
    let mut lo_ok = start_probe;
    let lo_eval: (u64, i128) = match eval_route_chain(route, leg_states, cfg, start_probe, leg_memo.as_deref_mut()) {
        EvalClass::Ok {
            out,
            gross_after_kamino,
        } => (out, gross_after_kamino),
        EvalClass::TooLarge => {
            if fast_monotone_prune && is_proven_lower_bound {
                return None;
            }
            // `start_probe` already exceeded narrow CLMM/DLMM liquidity; binary-search `[1, start_probe)`.
            let mut lo = 1u64;
            let mut hi = start_probe;
            let mut found = None;
            for _ in 0..64 {
                if lo >= hi {
                    break;
                }
                let mid = lo + (hi - lo) / 2;
                match eval_route_chain(route, leg_states, cfg, mid, leg_memo.as_deref_mut()) {
                    EvalClass::Ok {
                        out,
                        gross_after_kamino,
                    } => {
                        found = Some((mid, out, gross_after_kamino));
                        hi = mid;
                    }
                    EvalClass::TooSmall => lo = mid + 1,
                    EvalClass::TooLarge => hi = mid,
                }
            }
            let (m, o, g) = found?;
            lo_ok = m;
            (o, g)
        }
        EvalClass::TooSmall => {
            let mut step = start_probe;
            let mut found = None;
            while lo_ok < q_max {
                let cand = start_probe.saturating_add(step).min(q_max);
                match eval_route_chain(route, leg_states, cfg, cand, leg_memo.as_deref_mut()) {
                    EvalClass::TooSmall => {
                        if cand == q_max {
                            return None;
                        }
                        step = step.saturating_mul(4);
                        lo_ok = cand;
                    }
                    EvalClass::Ok {
                        out,
                        gross_after_kamino,
                    } => {
                        found = Some((cand, out, gross_after_kamino));
                        break;
                    }
                    EvalClass::TooLarge => {
                        // Overshot upper liquidity bound: binary-search `(lo_ok, cand)`.
                        let mut lo = lo_ok.saturating_add(1);
                        let mut hi = cand;
                        for _ in 0..64 {
                            if lo >= hi {
                                break;
                            }
                            let mid = lo + (hi - lo) / 2;
                            match eval_route_chain(route, leg_states, cfg, mid, leg_memo.as_deref_mut()) {
                                EvalClass::Ok {
                                    out,
                                    gross_after_kamino,
                                } => {
                                    found = Some((mid, out, gross_after_kamino));
                                    hi = mid;
                                }
                                EvalClass::TooSmall => lo = mid + 1,
                                EvalClass::TooLarge => hi = mid,
                            }
                        }
                        break;
                    }
                }
            }
            let (m, o, g) = found?;
            lo_ok = m;
            (o, g)
        }
    };

    let mut best_q: u64 = 0;
    let mut best_out: u64 = 0;
    let mut best_gross: i128 = 0;
    let mut coarse_anchor_q: u64 = 0;
    let mut coarse_anchor_gross: i128 = 0;

    const INV_PHI_NUM: u128 = 618_033_989;
    const INV_PHI_DEN: u128 = 1_000_000_000;

    if fast_monotone_prune {
        // Unified logarithmic ×4 probe ramp + exact binary upper-liquidity bracket.
        // Captures exact `(q, out, gross)` points across all orders of magnitude to build a
        // mathematically sound monotone upper-bound certificate `out(q_hi) - repay(q_lo)`.
        let mut probes: SmallVec<[(u64, u64, i128); 24]> = SmallVec::new();
        {
            let (out_lo, g_lo) = lo_eval;
            probes.push((lo_ok, out_lo, g_lo));
            if g_lo > best_gross {
                best_gross = g_lo;
                best_q = lo_ok;
                best_out = out_lo;
            }
            if g_lo > coarse_anchor_gross {
                coarse_anchor_gross = g_lo;
                coarse_anchor_q = lo_ok;
            }
        }

        let mut last_ok = lo_ok;
        while last_ok < q_max {
            let next_q = last_ok.saturating_mul(4).min(q_max);
            if next_q <= last_ok {
                break;
            }
            match eval_route_chain(route, leg_states, cfg, next_q, leg_memo.as_deref_mut()) {
                EvalClass::Ok {
                    out,
                    gross_after_kamino,
                } => {
                    probes.push((next_q, out, gross_after_kamino));
                    if gross_after_kamino > best_gross {
                        best_gross = gross_after_kamino;
                        best_q = next_q;
                        best_out = out;
                    }
                    if gross_after_kamino > coarse_anchor_gross {
                        coarse_anchor_gross = gross_after_kamino;
                        coarse_anchor_q = next_q;
                    }
                    last_ok = next_q;
                }
                _ => {
                    // Bracket upper liquidity limit in up to 14 binary-search steps (tol <= 0.1%),
                    // skipping when exact spot upper bound proves `[last_ok, next_q]` cannot beat `thresh`.
                    let skip_bracket = best_gross > 0
                        && spot_ratio_opt
                            .and_then(|r| spot_upper_bound_gross(next_q, r, cfg.kamino_fee_ppm))
                            .is_some_and(|ub| ub.saturating_add(2) <= best_gross.max(floor_thresh));
                    if !skip_bracket {
                        let mut good = last_ok;
                        let mut bad = next_q;
                        let mut steps = 0u32;
                        while bad - good > (good >> 10).max(1) && steps < 14 {
                            steps += 1;
                            let mid = good + (bad - good) / 2;
                            match eval_route_chain(route, leg_states, cfg, mid, leg_memo.as_deref_mut()) {
                                EvalClass::Ok {
                                    out,
                                    gross_after_kamino,
                                } => {
                                    probes.push((mid, out, gross_after_kamino));
                                    if gross_after_kamino > best_gross {
                                        best_gross = gross_after_kamino;
                                        best_q = mid;
                                        best_out = out;
                                    }
                                    if gross_after_kamino > coarse_anchor_gross {
                                        coarse_anchor_gross = gross_after_kamino;
                                        coarse_anchor_q = mid;
                                    }
                                    good = mid;
                                }
                                _ => bad = mid,
                            }
                        }
                    }
                    break;
                }
            }
        }

        probes.sort_unstable_by_key(|p| p.0);
        probes.dedup_by_key(|p| p.0);
        let hi_ok = probes.last().map(|p| p.0).unwrap_or(lo_ok).max(lo_ok);

        // Optional O(1) analytical `u128::isqrt` seed for 2-hop Constant-Product cycles.
        if route.legs.len() == 2 {
            if let (Some(r1), Some(r2)) = (
                extract_cp_reserves(leg_states[0], route.legs[0].a_to_b),
                extract_cp_reserves(leg_states[1], route.legs[1].a_to_b),
            ) {
                let seed_opt = closed_form_cpmm_two_hop_seed_u64(
                    r1.0,
                    r1.1,
                    leg_metas[0].base_fee_ppm,
                    r2.0,
                    r2.1,
                    leg_metas[1].base_fee_ppm,
                    cfg.kamino_fee_ppm,
                    hi_ok,
                );
                if let Some(seed_q) = seed_opt {
                    let clamped = seed_q.clamp(lo_ok, hi_ok);
                    for probe_q in [
                        (clamped.saturating_mul(7) / 8).max(lo_ok),
                        clamped,
                        (clamped.saturating_mul(9) / 8).min(hi_ok),
                    ] {
                        if let EvalClass::Ok {
                            out,
                            gross_after_kamino,
                        } = eval_route_chain(route, leg_states, cfg, probe_q, leg_memo.as_deref_mut())
                        {
                            probes.push((probe_q, out, gross_after_kamino));
                            if gross_after_kamino > best_gross {
                                best_gross = gross_after_kamino;
                                best_q = probe_q;
                                best_out = out;
                            }
                            if gross_after_kamino > coarse_anchor_gross {
                                coarse_anchor_gross = gross_after_kamino;
                                coarse_anchor_q = probe_q;
                            }
                        }
                    }
                    probes.sort_unstable_by_key(|p| p.0);
                    probes.dedup_by_key(|p| p.0);
                }
            }
        }

        // Exact monotone upper-bound pruning across every probe sub-interval `[q_lo, q_hi]`:
        let thresh = best_gross.max(floor_thresh);
        let mut active_lo: Option<u64> = None;
        let mut active_hi: u64 = 0;
        let mut active_hi_out: u64 = 0;
        let mut active_lo_gross: Option<i128> = None;
        let mut active_hi_gross: Option<i128> = None;
        for win in probes.windows(2) {
            let (q_lo, _, g_lo) = win[0];
            let (q_hi, out_hi, g_hi) = win[1];
            let repay_lo = (q_lo as i128)
                + (kamino_fee_ceil_raw(q_lo, cfg.kamino_fee_ppm).unwrap_or(0) as i128);
            let mut ub = (out_hi as i128) - repay_lo;
            if let Some(sub) =
                spot_ratio_opt.and_then(|r| spot_upper_bound_gross(q_hi, r, cfg.kamino_fee_ppm))
            {
                ub = ub.min(sub.saturating_add(2));
            }
            if ub > thresh {
                if active_lo.is_none() {
                    active_lo = Some(q_lo);
                    active_lo_gross = Some(g_lo);
                }
                active_hi = q_hi;
                active_hi_out = out_hi;
                active_hi_gross = Some(g_hi);
            }
        }

        let mut a = match active_lo {
            Some(v) => v,
            None => {
                if best_q == 0 || best_gross <= floor_thresh {
                    return None;
                }
                active_hi = best_q;
                best_q
            }
        };
        let mut b = active_hi;
        let active_span = b.saturating_sub(a);
        let mut fa: Option<i128> = active_lo_gross;
        let mut fb: Option<i128> = active_hi_gross;

        if a < b {
            let mut out_b_opt: Option<u64> = Some(active_hi_out);
            let mut x1 = b - (((b - a) as u128 * INV_PHI_NUM) / INV_PHI_DEN) as u64;
            let mut x2 = a + (((b - a) as u128 * INV_PHI_NUM) / INV_PHI_DEN) as u64;
            let mut cur_thresh = thresh;
            let eval_and_rec = |q: u64,
                                memo: &mut Option<&mut FxHashMap<(u16, bool, u64), Result<u64, QuoteError>>>,
                                best_gross: &mut i128,
                                best_q: &mut u64,
                                best_out: &mut u64|
             -> (i128, Option<u64>) {
                match eval_route_chain(route, leg_states, cfg, q, memo.as_deref_mut()) {
                    EvalClass::Ok {
                        out,
                        gross_after_kamino,
                    } => {
                        if gross_after_kamino > *best_gross {
                            *best_gross = gross_after_kamino;
                            *best_q = q;
                            *best_out = out;
                        }
                        (gross_after_kamino, Some(out))
                    }
                    _ => (i128::MIN, None),
                }
            };
            let (mut f1, mut o1) =
                eval_and_rec(x1, &mut leg_memo, &mut best_gross, &mut best_q, &mut best_out);
            let (mut f2, mut o2) =
                eval_and_rec(x2, &mut leg_memo, &mut best_gross, &mut best_q, &mut best_out);
            cur_thresh = cur_thresh.max(f1).max(f2);
            let mut pruned_early = false;

            for _ in 0..64 {
                if b.saturating_sub(a) <= 8 {
                    break;
                }
                if let Some(ob) = out_b_opt {
                    let repay_a = (a as i128)
                        + (kamino_fee_ceil_raw(a, cfg.kamino_fee_ppm).unwrap_or(0) as i128);
                    let mut ub = (ob as i128) - repay_a;
                    if let Some(sub) = spot_ratio_opt
                        .and_then(|r| spot_upper_bound_gross(b, r, cfg.kamino_fee_ppm))
                    {
                        ub = ub.min(sub.saturating_add(2));
                    }
                    if ub <= cur_thresh {
                        pruned_early = true;
                        break;
                    }
                }
                if f1 < f2 {
                    a = x1;
                    fa = Some(f1);
                    x1 = x2;
                    f1 = f2;
                    o1 = o2;
                    x2 = a + (((b - a) as u128 * INV_PHI_NUM) / INV_PHI_DEN) as u64;
                    if x2 <= x1 {
                        x2 = (x1 + 1).min(b);
                    }
                    (f2, o2) = eval_and_rec(
                        x2,
                        &mut leg_memo,
                        &mut best_gross,
                        &mut best_q,
                        &mut best_out,
                    );
                    cur_thresh = cur_thresh.max(f2);
                } else {
                    b = x2;
                    fb = Some(f2);
                    out_b_opt = o2;
                    x2 = x1;
                    f2 = f1;
                    o2 = o1;
                    x1 = b - (((b - a) as u128 * INV_PHI_NUM) / INV_PHI_DEN) as u64;
                    if x1 >= x2 {
                        x1 = x2.saturating_sub(1).max(a);
                    }
                    (f1, o1) = eval_and_rec(
                        x1,
                        &mut leg_memo,
                        &mut best_gross,
                        &mut best_q,
                        &mut best_out,
                    );
                    cur_thresh = cur_thresh.max(f1);
                }
            }

            if !pruned_early {
                let scan_end = a.saturating_add(8).min(b);
                for q_scan in a..=scan_end {
                    let _ = eval_and_rec(
                        q_scan,
                        &mut leg_memo,
                        &mut best_gross,
                        &mut best_q,
                        &mut best_out,
                    );
                }
            }

            // Single checked i128 parabolic polish clamped inside `(p0 + 1)..=(p2 - 1)`.
            if !pruned_early {
                let (p0, g0, p1, g1, p2, g2) = if f1 >= f2 {
                    (a, fa, x1, f1, x2, f2)
                } else {
                    (x1, Some(f1), x2, f2, b, fb.unwrap_or(i128::MIN))
                };
                if let Some(g0_val) = g0 {
                    if g0_val > i128::MIN && g1 > i128::MIN && g2 > i128::MIN {
                        if let Some(q_par) = parabolic_polish_int(p0, g0_val, p1, g1, p2, g2) {
                            let _ = eval_and_rec(
                                q_par,
                                &mut leg_memo,
                                &mut best_gross,
                                &mut best_q,
                                &mut best_out,
                            );
                        }
                    }
                }
            }

            if coarse_anchor_q > 0 && active_span > 32 && (coarse_anchor_q < a || coarse_anchor_q > b)
            {
                let radius = (active_span / 8).max(16);
                let mut la = coarse_anchor_q.saturating_sub(radius).max(lo_ok);
                let mut lb = coarse_anchor_q.saturating_add(radius).min(hi_ok);
                if lb.saturating_sub(la) < active_span && la < lb {
                    let (_, mut lo_b) = eval_and_rec(
                        lb,
                        &mut leg_memo,
                        &mut best_gross,
                        &mut best_q,
                        &mut best_out,
                    );
                    let mut lx1 = lb - (((lb - la) as u128 * INV_PHI_NUM) / INV_PHI_DEN) as u64;
                    let mut lx2 = la + (((lb - la) as u128 * INV_PHI_NUM) / INV_PHI_DEN) as u64;
                    let (mut lf1, mut lo1) = eval_and_rec(
                        lx1,
                        &mut leg_memo,
                        &mut best_gross,
                        &mut best_q,
                        &mut best_out,
                    );
                    let (mut lf2, mut lo2) = eval_and_rec(
                        lx2,
                        &mut leg_memo,
                        &mut best_gross,
                        &mut best_q,
                        &mut best_out,
                    );
                    let mut sec_thresh = cur_thresh.max(lf1).max(lf2);
                    let mut sec_pruned = false;
                    for _ in 0..48 {
                        if lb.saturating_sub(la) <= 8 {
                            break;
                        }
                        if let Some(ob) = lo_b {
                            let repay_la = (la as i128)
                                + (kamino_fee_ceil_raw(la, cfg.kamino_fee_ppm).unwrap_or(0) as i128);
                            let mut ub = (ob as i128) - repay_la;
                            if let Some(sub) = spot_ratio_opt
                                .and_then(|r| spot_upper_bound_gross(lb, r, cfg.kamino_fee_ppm))
                            {
                                ub = ub.min(sub.saturating_add(2));
                            }
                            if ub <= sec_thresh {
                                sec_pruned = true;
                                break;
                            }
                        }
                        if lf1 < lf2 {
                            la = lx1;
                            lx1 = lx2;
                            lf1 = lf2;
                            lo1 = lo2;
                            lx2 = la + (((lb - la) as u128 * INV_PHI_NUM) / INV_PHI_DEN) as u64;
                            if lx2 <= lx1 {
                                lx2 = (lx1 + 1).min(lb);
                            }
                            (lf2, lo2) = eval_and_rec(
                                lx2,
                                &mut leg_memo,
                                &mut best_gross,
                                &mut best_q,
                                &mut best_out,
                            );
                            sec_thresh = sec_thresh.max(lf2);
                        } else {
                            lb = lx2;
                            lo_b = lo2;
                            lx2 = lx1;
                            lf2 = lf1;
                            lo2 = lo1;
                            lx1 = lb - (((lb - la) as u128 * INV_PHI_NUM) / INV_PHI_DEN) as u64;
                            if lx1 >= lx2 {
                                lx1 = lx2.saturating_sub(1).max(la);
                            }
                            (lf1, lo1) = eval_and_rec(
                                lx1,
                                &mut leg_memo,
                                &mut best_gross,
                                &mut best_q,
                                &mut best_out,
                            );
                            sec_thresh = sec_thresh.max(lf1);
                        }
                    }
                    if !sec_pruned {
                        let l_scan_end = la.saturating_add(8).min(lb);
                        for q_scan in la..=l_scan_end {
                            let _ = eval_and_rec(
                                q_scan,
                                &mut leg_memo,
                                &mut best_gross,
                                &mut best_q,
                                &mut best_out,
                            );
                        }
                    }
                }
            }
        }
    } else {
        // Unpruned exhaustive reference path (used strictly by test parity verification).
        let mut eval_and_record = |q: u64| -> i128 {
            match eval_route_chain(route, leg_states, cfg, q, None) {
                EvalClass::Ok {
                    out,
                    gross_after_kamino,
                } => {
                    if gross_after_kamino > best_gross {
                        best_gross = gross_after_kamino;
                        best_q = q;
                        best_out = out;
                    }
                    gross_after_kamino
                }
                _ => i128::MIN,
            }
        };
        let mut hi_ok = match eval_route_chain(route, &leg_states, cfg, q_max, None) {
            EvalClass::Ok { .. } => q_max,
            _ => {
                let mut good = lo_ok;
                let mut bad = q_max;
                while bad - good > 1 {
                    let mid = good + (bad - good) / 2;
                    if matches!(eval_route_chain(route, leg_states, cfg, mid, None), EvalClass::Ok { .. }) {
                        good = mid;
                    } else {
                        bad = mid;
                    }
                }
                good
            }
        };
        if hi_ok < lo_ok {
            hi_ok = lo_ok;
        }

        if route.legs.len() == 2 {
            if let (Some(r1), Some(r2)) = (
                extract_cp_reserves(leg_states[0], route.legs[0].a_to_b),
                extract_cp_reserves(leg_states[1], route.legs[1].a_to_b),
            ) {
                if let Some(seed_q) = closed_form_cpmm_two_hop_seed_u64(
                    r1.0,
                    r1.1,
                    leg_metas[0].base_fee_ppm,
                    r2.0,
                    r2.1,
                    leg_metas[1].base_fee_ppm,
                    cfg.kamino_fee_ppm,
                    hi_ok,
                ) {
                    let clamped = seed_q.clamp(lo_ok, hi_ok);
                    let g = eval_and_record(clamped);
                    if g > coarse_anchor_gross {
                        coarse_anchor_gross = g;
                        coarse_anchor_q = clamped;
                    }
                }
            }
        }

        let mut a = lo_ok;
        let mut b = hi_ok;
        for init_q in [a, b] {
            let g = eval_and_record(init_q);
            if g > coarse_anchor_gross {
                coarse_anchor_gross = g;
                coarse_anchor_q = init_q;
            }
        }
        let span = b - a;
        if span > 16 {
            for k in 1..16u64 {
                let probe = a + ((span as u128 * k as u128) / 16u128) as u64;
                let g = eval_and_record(probe);
                if g > coarse_anchor_gross {
                    coarse_anchor_gross = g;
                    coarse_anchor_q = probe;
                }
            }
        }

        let mut x1 = b - (((b - a) as u128 * INV_PHI_NUM) / INV_PHI_DEN) as u64;
        let mut x2 = a + (((b - a) as u128 * INV_PHI_NUM) / INV_PHI_DEN) as u64;
        let mut f1 = eval_and_record(x1);
        let mut f2 = eval_and_record(x2);

        for _ in 0..96 {
            if b.saturating_sub(a) <= 8 {
                break;
            }
            if f1 < f2 {
                a = x1;
                x1 = x2;
                f1 = f2;
                x2 = a + (((b - a) as u128 * INV_PHI_NUM) / INV_PHI_DEN) as u64;
                if x2 <= x1 {
                    x2 = (x1 + 1).min(b);
                }
                f2 = eval_and_record(x2);
            } else {
                b = x2;
                x2 = x1;
                f2 = f1;
                x1 = b - (((b - a) as u128 * INV_PHI_NUM) / INV_PHI_DEN) as u64;
                if x1 >= x2 {
                    x1 = x2.saturating_sub(1).max(a);
                }
                f1 = eval_and_record(x1);
            }
        }

        let scan_end = a.saturating_add(16).min(b);
        for q_scan in a..=scan_end {
            let _ = eval_and_record(q_scan);
        }
        if scan_end < b {
            let _ = eval_and_record(b);
        }

        if coarse_anchor_q > 0 && span > 32 {
            let radius = (span / 16).max(16);
            let mut la = coarse_anchor_q.saturating_sub(radius).max(lo_ok);
            let mut lb = coarse_anchor_q.saturating_add(radius).min(hi_ok);
            let mut lx1 = lb - (((lb - la) as u128 * INV_PHI_NUM) / INV_PHI_DEN) as u64;
            let mut lx2 = la + (((lb - la) as u128 * INV_PHI_NUM) / INV_PHI_DEN) as u64;
            let mut lf1 = eval_and_record(lx1);
            let mut lf2 = eval_and_record(lx2);
            for _ in 0..96 {
                if lb.saturating_sub(la) <= 8 {
                    break;
                }
                if lf1 < lf2 {
                    la = lx1;
                    lx1 = lx2;
                    lf1 = lf2;
                    lx2 = la + (((lb - la) as u128 * INV_PHI_NUM) / INV_PHI_DEN) as u64;
                    if lx2 <= lx1 {
                        lx2 = (lx1 + 1).min(lb);
                    }
                    lf2 = eval_and_record(lx2);
                } else {
                    lb = lx2;
                    lx2 = lx1;
                    lf2 = lf1;
                    lx1 = lb - (((lb - la) as u128 * INV_PHI_NUM) / INV_PHI_DEN) as u64;
                    if lx1 >= lx2 {
                        lx1 = lx2.saturating_sub(1).max(la);
                    }
                    lf1 = eval_and_record(lx1);
                }
            }
            let l_scan_end = la.saturating_add(16).min(lb);
            for q_scan in la..=l_scan_end {
                let _ = eval_and_record(q_scan);
            }
            if l_scan_end < lb {
                let _ = eval_and_record(lb);
            }
        }
    }

    if best_q == 0 || best_gross <= 0 {
        return None;
    }

    build_opportunity_from_best_q(
        universe,
        route,
        detect_slot,
        is_wsol,
        cfg,
        policy,
        leg_states,
        best_q,
        best_out,
        calibrated_cu_limit,
    )
}

#[allow(clippy::too_many_arguments)]
fn build_opportunity_from_best_q<'a>(
    universe: &PoolUniverse,
    route: &PrecomputedRoute,
    detect_slot: u64,
    is_wsol: bool,
    cfg: &SolverConfigInt,
    policy: &B2bBidPolicy,
    leg_states: &[&'a PoolStateEnum],
    best_q: u64,
    best_out: u64,
    calibrated_cu_limit: u32,
) -> Option<ArbOpportunity> {
    let use_own_wsol = is_wsol && cfg.own_wsol_balance_raw > 0 && best_q <= cfg.own_wsol_balance_raw;
    let route_kamino_fee_ppm = cfg.kamino_fee_ppm_for_asset(is_wsol);
    let mut eff_cfg = *cfg;
    let kamino_fee_raw = if use_own_wsol {
        eff_cfg.kamino_fee_ppm = 0;
        0
    } else {
        eff_cfg.kamino_fee_ppm = route_kamino_fee_ppm;
        let kfee = kamino_fee_ceil_raw(best_q, route_kamino_fee_ppm)?;
        if route_kamino_fee_ppm > 0 && kfee >= best_q {
            return None;
        }
        kfee
    };
    let calibrated_cu_limit = if use_own_wsol {
        calibrate_route_cu_limit_for_router_mode(
            universe,
            route,
            cfg.max_cu_limit,
            true,
            cfg.pinocchio_router_enabled,
        )
    } else {
        calibrated_cu_limit
    };
    let init_gross_profit_raw = u64::try_from(
        (best_out as i128)
            .checked_sub(best_q as i128)?
            .checked_sub(kamino_fee_raw as i128)?,
    )
    .ok()?;
    let complexity = if (is_wsol && best_q >= WHALE_BORROW_THRESHOLD_RAW)
        || (!is_wsol && best_q >= 2_500_000_000)
    {
        RouteComplexityClass::WhaleDislocation
    } else {
        route.complexity
    };

    if eff_cfg.whale_relay_tip_share_cap_bps > 0
        && ((is_wsol && best_q >= 100_000_000_000) || (!is_wsol && best_q >= 25_000_000_000))
    {
        eff_cfg.relay_tip_share_bps =
            eff_cfg.relay_tip_share_bps.min(eff_cfg.whale_relay_tip_share_cap_bps);
    }
    let mut eff_safety_ppm = eff_cfg.inter_leg_safety_ppm;
    let mut eff_out = best_out;
    let mut eff_gross_profit_raw = init_gross_profit_raw;
    let mut bid = apply_bid_policy_int(
        init_gross_profit_raw,
        is_wsol,
        complexity,
        calibrated_cu_limit,
        &eff_cfg,
        policy,
    )?;

    let min_net = if is_wsol {
        eff_cfg.min_net_profit_wsol_raw
    } else {
        eff_cfg.min_net_profit_usdc_raw
    };
    if bid.5 < min_net {
        return None;
    }

    // Pure-integer adaptive intermediate-leg slippage cushion (`0-f64`):
    // relaxes `min_out_raw` on legs `0..N-1` (capped at `1/8` of gross bps and `adaptive_inter_leg_safety_max_ppm`)
    // so intra-slot reserve movement does not trigger `6018`/`6036`/`6040` on intermediate hops,
    // while strictly enforcing zero-loss full repayment + tip + min_net on the final leg.
    if eff_cfg.adaptive_inter_leg_safety_max_ppm > eff_cfg.inter_leg_safety_ppm
        && route.legs.len() >= 2
    {
        let gross_ppm =
            ((init_gross_profit_raw as u128).saturating_mul(PPM_DENOM)) / (best_q.max(1) as u128);
        // Zero-dust guard on tight-spread institutional / pegged pools (< 10 bps = 1,000 ppm):
        // forward 100% of leg-1 output into leg-2 so 2,000,000 USDC cycles never strand $100+ in intermediate ATAs.
        let cand_ppm = if gross_ppm < 1_000 {
            0
        } else {
            ((gross_ppm / 8).min(eff_cfg.adaptive_inter_leg_safety_max_ppm as u128)) as u64
        };
        if cand_ppm > eff_cfg.inter_leg_safety_ppm {
            let mut safe_cfg = eff_cfg;
            safe_cfg.inter_leg_safety_ppm = cand_ppm;
            if let EvalClass::Ok {
                out: s_out,
                gross_after_kamino: s_gross,
            } = eval_route_chain(route, leg_states, &safe_cfg, best_q, None)
            {
                if s_gross > 0 {
                    if let Ok(s_gross_u64) = u64::try_from(s_gross) {
                        if let Some(s_bid) = apply_bid_policy_int(
                            s_gross_u64,
                            is_wsol,
                            complexity,
                            calibrated_cu_limit,
                            &safe_cfg,
                            policy,
                        ) {
                            let s_floor_ok = s_bid.5 >= min_net
                                && best_q
                                    .checked_add(kamino_fee_raw)
                                    .and_then(|v| v.checked_add(s_bid.4))
                                    .and_then(|v| v.checked_add(s_bid.1))
                                    .and_then(|v| v.checked_add(s_bid.3))
                                    .and_then(|v| v.checked_add(min_net.max(1)))
                                    .is_some_and(|floor| floor <= s_out);
                            if s_floor_ok {
                                eff_safety_ppm = cand_ppm;
                                eff_out = s_out;
                                eff_gross_profit_raw = s_gross_u64;
                                bid = s_bid;
                            }
                        }
                    }
                }
            }
        }
    }

    let (
        partner_rebate_lamports,
        _rebate_in_borrow_raw,
        relay_tip_lamports,
        _relay_tip_in_borrow_raw,
        _tx_fee_in_borrow_raw,
        net_profit_raw,
        base_tx_fee_lamports,
        priority_micro_lamports,
    ) = bid;
    let gross_profit_raw = eff_gross_profit_raw;
    let (rebate_in_borrow_raw, relay_tip_in_borrow_raw, tx_fee_in_borrow_raw) =
        (bid.1, bid.3, bid.4);

    // Reconstruct exact per-leg `amount_in_raw`, `expected_out_raw`, and STRICT ZERO-LOSS final-leg
    // `minimum_amount_out = flash_borrow_raw + kamino_fee_raw + tx_fee_in_borrow_raw + rebate_in_borrow_raw + relay_tip_in_borrow_raw + min_net`
    // (Invariant #3: guarantees 0 lamports lost even if pre-landing slippage occurs!).
    let mut resolved_legs: SmallVec<[ResolvedLegInt; 4]> =
        SmallVec::with_capacity(route.legs.len());
    let mut cur_in = best_q;
    let last_idx = route.legs.len() - 1;
    for (idx, leg) in route.legs.iter().enumerate() {
        if idx > 0 {
            cur_in = apply_cascade_int(cur_in, eff_safety_ppm, cfg.inter_leg_atomic_guard);
        }
        let q_leg = quote_pool_state_exact(leg_states[idx], cur_in, leg.a_to_b).ok()?;
        let min_out_raw = if idx == last_idx {
            let floor_out = best_q
                .checked_add(kamino_fee_raw)?
                .checked_add(tx_fee_in_borrow_raw)?
                .checked_add(rebate_in_borrow_raw)?
                .checked_add(relay_tip_in_borrow_raw)?
                .checked_add(min_net.max(1))?;
            if floor_out > q_leg.amount_out {
                return None;
            }
            floor_out
        } else {
            apply_cascade_int(
                q_leg.amount_out,
                eff_safety_ppm,
                cfg.inter_leg_atomic_guard,
            )
            .max(1)
        };
        resolved_legs.push(ResolvedLegInt {
            pool_id: leg.pool_id,
            a_to_b: leg.a_to_b,
            input_mint: leg.input_mint,
            output_mint: leg.output_mint,
            amount_in_raw: cur_in,
            expected_out_raw: q_leg.amount_out,
            min_out_raw,
        });
        cur_in = q_leg.amount_out;
    }

    if cur_in != eff_out {
        return None;
    }

    Some(ArbOpportunity {
        opportunity_id: NEXT_OPP_ID.fetch_add(1, Ordering::Relaxed),
        detect_slot,
        borrow_mint: route.borrow_mint,
        flash_borrow_raw: best_q,
        kamino_fee_raw,
        expected_out_raw: eff_out,
        gross_profit_raw,
        base_tx_fee_lamports,
        partner_rebate_lamports,
        relay_tip_lamports,
        net_profit_raw,
        calibrated_cu_limit,
        priority_micro_lamports,
        use_own_wsol,
        complexity,
        legs: resolved_legs,
    })
}

fn extract_cp_reserves(state: &PoolStateEnum, a_to_b: bool) -> Option<(u64, u64)> {
    match state {
        PoolStateEnum::Core(ep) => match ep.as_ref() {
            ExactPool::RaydiumV4(v4) => {
                let c = v4.coin_vault_amount.checked_sub(v4.need_take_pnl_coin)?;
                let p = v4.pc_vault_amount.checked_sub(v4.need_take_pnl_pc)?;
                Some(if a_to_b { (c, p) } else { (p, c) })
            }
            ExactPool::RaydiumCpmm(cp) => {
                let (r0, r1) = cp.swap_reserves().ok()?;
                Some(if a_to_b { (r0, r1) } else { (r1, r0) })
            }
            _ => None,
        },
        PoolStateEnum::PumpSwap(ps) => {
            let q = ps.effective_quote_reserve().ok()?;
            Some(if a_to_b {
                (ps.base_reserve, q)
            } else {
                (q, ps.base_reserve)
            })
        }
        PoolStateEnum::Unready => None,
    }
}

#[cfg(test)]
mod lot_l1_solver_tests {
    use super::*;

    #[test]
    fn breakeven_probe_proves_case_b3_skip_and_handles_tiny_spread() {
        // 1% edge (101/100) with 0 kamino fee and 100_000 min_gross_req -> q_be ~ 9_999_800.
        let (q_be, proven) = compute_breakeven_start_probe(Some((101, 100)), 0, 100_000, 5_000_000);
        assert!(proven);
        assert!(q_be > 5_000_000, "Case B3 must prove q_be > own_cap: got {q_be}");

        // Non-profitable slope returns q_max and proven=true.
        let (q_np, proven_np) = compute_breakeven_start_probe(Some((100, 100)), 100, 10_000, 5_000_000);
        assert!(proven_np);
        assert_eq!(q_np, 5_000_000);

        // Missing ratio fails open (proven=false) so tiny tick-cliffs are never falsely skipped.
        let (q_unk, proven_unk) = compute_breakeven_start_probe(None, 0, 100_000, 5_000_000);
        assert!(!proven_unk);
        assert!(q_unk >= 1 && q_unk <= 5_000_000);
    }

    #[test]
    fn parabolic_polish_int_clamps_strictly_inside_bracket() {
        // Concave parabola peaking at x = 1500: y = -(x - 1500)^2 + 1_000_000.
        let y = |x: i128| 1_000_000 - (x - 1500) * (x - 1500);
        let q = parabolic_polish_int(1000, y(1000), 1400, y(1400), 2000, y(2000)).unwrap();
        assert_eq!(q, 1500);
        // Degenerate narrow bracket returns None.
        assert_eq!(parabolic_polish_int(100, 1, 101, 2, 102, 1), None);
        // Convex curve clamps strictly inside (x0 + 1)..=(x2 - 1) and never equals x1.
        let q_clamp = parabolic_polish_int(1000, 1000, 1200, 500, 1500, 1200);
        if let Some(v) = q_clamp {
            assert!(v > 1000 && v < 1500 && v != 1200);
        }
    }

    #[test]
    fn kamino_borrow_too_small_q1_rejected_while_zero_fee_own_wsol_allows_q1() {
        use arb_quote_exact::cp::V4Pool;
        use std::sync::Arc;

        let mint_a = Pubkey::new_unique();
        let mint_b = Pubkey::new_unique();
        let p0 = PoolStateEnum::Core(Arc::new(ExactPool::RaydiumV4(V4Pool {
            coin_vault_amount: 1_000_000,
            pc_vault_amount: 10_000_000,
            need_take_pnl_coin: 0,
            need_take_pnl_pc: 0,
            swap_fee_numerator: 0,
            swap_fee_denominator: 10_000,
            status: 6,
            pool_open_time: 0,
            now: None,
        })));
        let p1 = PoolStateEnum::Core(Arc::new(ExactPool::RaydiumV4(V4Pool {
            coin_vault_amount: 10_000_000,
            pc_vault_amount: 1_000_000,
            need_take_pnl_coin: 0,
            need_take_pnl_pc: 0,
            swap_fee_numerator: 0,
            swap_fee_denominator: 10_000,
            status: 6,
            pool_open_time: 0,
            now: None,
        })));
        let route = PrecomputedRoute {
            borrow_mint: mint_a,
            legs: smallvec::smallvec![
                crate::types::PrecomputedLeg {
                    pool_id: 0,
                    a_to_b: true,
                    input_mint: mint_a,
                    output_mint: mint_b,
                },
                crate::types::PrecomputedLeg {
                    pool_id: 1,
                    a_to_b: false,
                    input_mint: mint_b,
                    output_mint: mint_a,
                },
            ],
            complexity: RouteComplexityClass::TwoHopCpmmOnly,
        };
        let cfg_kamino = SolverConfigInt {
            kamino_fee_ppm: KAMINO_DEFAULT_FEE_PPM,
            ..SolverConfigInt::default()
        };
        // On Kamino KLend (`fee_sf > 0`), borrowing q = 1 always triggers `LendingError::BorrowTooSmall`
        // because `minimum_fee = 1 >= amount = 1`.
        assert!(
            matches!(
                eval_route_chain(&route, &[&p0, &p1], &cfg_kamino, 1, None),
                EvalClass::TooSmall
            ),
            "q = 1 with non-zero Kamino fee must classify as TooSmall to match KLend BorrowTooSmall"
        );
        // With 0 fee (Own-WSOL fast-path), q = 1 is NOT rejected by Kamino fee floor.
        let cfg_zero = SolverConfigInt {
            kamino_fee_ppm: 0,
            ..SolverConfigInt::default()
        };
        assert!(matches!(
            eval_route_chain(&route, &[&p0, &p1], &cfg_zero, 1, None),
            EvalClass::Ok { .. }
        ));
    }

    #[test]
    fn per_asset_kamino_fee_usdc_ppm_prices_usdc_independently_of_wsol() {
        use crate::types::{CuratedPoolMeta, ExecutableDex, DEFAULT_CALIBRATED_REBATE_BPS};
        use arb_quote_exact::cp::V4Pool;
        use std::sync::Arc;

        let wsol = Pubkey::new_unique();
        let usdc = Pubkey::new_unique();
        let meme = Pubkey::new_unique();
        let spl = Pubkey::new_unique();
        let v4_prog = Pubkey::new_unique();

        let mk_meta = |pool_pk: Pubkey, ta: Pubkey, tb: Pubkey| CuratedPoolMeta {
            pool_pk,
            pool_b58: pool_pk.to_string(),
            dex: ExecutableDex::RaydiumV4,
            program_id: v4_prog,
            token_a_mint: ta,
            token_b_mint: tb,
            token_a_program: spl,
            token_b_program: spl,
            decimals_a: 6,
            decimals_b: 6,
            vault_a: Some(Pubkey::new_unique()),
            vault_b: Some(Pubkey::new_unique()),
            amm_config: None,
            prewarmed_arrays: Vec::new(),
            base_fee_ppm: 2500,
            empirical_leg_cu_p99: 36_000,
            mev_score_scaled: 1,
        };
        let uni = PoolUniverse::from_curated_pools(
            1,
            100,
            vec![
                mk_meta(Pubkey::new_unique(), usdc, meme),
                mk_meta(Pubkey::new_unique(), usdc, meme),
            ],
            wsol,
            usdc,
            DEFAULT_CALIBRATED_REBATE_BPS,
        );
        // ~2.5% composed spread (`1.015^2 * 0.9975^2 ~= 1.025`) on USDC -> MEME -> USDC
        let p0 = PoolStateEnum::Core(Arc::new(ExactPool::RaydiumV4(V4Pool {
            coin_vault_amount: 100_000_000_000,
            pc_vault_amount: 101_500_000_000,
            need_take_pnl_coin: 0,
            need_take_pnl_pc: 0,
            swap_fee_numerator: 25,
            swap_fee_denominator: 10_000,
            status: 6,
            pool_open_time: 0,
            now: None,
        })));
        let p1 = PoolStateEnum::Core(Arc::new(ExactPool::RaydiumV4(V4Pool {
            coin_vault_amount: 101_500_000_000,
            pc_vault_amount: 100_000_000_000,
            need_take_pnl_coin: 0,
            need_take_pnl_pc: 0,
            swap_fee_numerator: 25,
            swap_fee_denominator: 10_000,
            status: 6,
            pool_open_time: 0,
            now: None,
        })));
        let route = PrecomputedRoute {
            borrow_mint: usdc,
            legs: smallvec::smallvec![
                crate::types::PrecomputedLeg {
                    pool_id: 0,
                    a_to_b: true,
                    input_mint: usdc,
                    output_mint: meme,
                },
                crate::types::PrecomputedLeg {
                    pool_id: 1,
                    a_to_b: false,
                    input_mint: meme,
                    output_mint: usdc,
                },
            ],
            complexity: RouteComplexityClass::TwoHopCpmmOnly,
        };
        let policy = B2bBidPolicy::SelfOriginatingOfa(OfaSubmissionConfig::FullAtomicCapture {
            rev_recv_address: Pubkey::new_unique(),
            priority_micro_lamports: 0,
        });

        // Base USDC fee = 10 ppm -> profitable!
        let cfg_low = SolverConfigInt {
            kamino_fee_ppm: 10,
            kamino_fee_usdc_ppm: Some(10),
            max_borrow_usdc_raw: 10_000_000_000,
            min_net_profit_usdc_raw: 1_000,
            ..SolverConfigInt::default()
        };
        let opp_low = optimize_route_exact_int(&uni, &route, 100, &wsol, &cfg_low, &policy, |id| {
            if id == 0 { p0.clone() } else { p1.clone() }
        })
        .expect("10 ppm USDC route must be profitable");
        assert_eq!(
            opp_low.kamino_fee_raw,
            kamino_fee_ceil_raw(opp_low.flash_borrow_raw, 10).unwrap()
        );

        // Governance raises USDC Kamino fee to 50_000 ppm (5%) while WSOL stays 10 ppm ->
        // USDC route MUST price at 50_000 ppm (returns None on 2% spread) without changing WSOL!
        let cfg_high_usdc = SolverConfigInt {
            kamino_fee_ppm: 10,
            kamino_fee_usdc_ppm: Some(50_000),
            ..cfg_low
        };
        assert_eq!(cfg_high_usdc.kamino_fee_ppm_for_asset(true), 10);
        assert_eq!(cfg_high_usdc.kamino_fee_ppm_for_asset(false), 50_000);
        assert!(
            optimize_route_exact_int(&uni, &route, 100, &wsol, &cfg_high_usdc, &policy, |id| {
                if id == 0 { p0.clone() } else { p1.clone() }
            })
            .is_none(),
            "50_000 ppm USDC fee must reject a 2% USDC spread even while WSOL fee stays 10 ppm"
        );

        // Production USDC cap (500_000 USDC) on a deep 2.5% dislocation whose unconstrained
        // optimum is far above the cap: sizing MUST saturate (never exceed) the cap, book the exact
        // ceil fee, and enforce the strict zero-loss final-leg floor.
        let deep = |c: u64, p: u64| {
            PoolStateEnum::Core(Arc::new(ExactPool::RaydiumV4(V4Pool {
                coin_vault_amount: c,
                pc_vault_amount: p,
                need_take_pnl_coin: 0,
                need_take_pnl_pc: 0,
                swap_fee_numerator: 25,
                swap_fee_denominator: 10_000,
                status: 6,
                pool_open_time: 0,
                now: None,
            })))
        };
        let d0 = deep(100_000_000_000_000, 101_500_000_000_000); // 100M / 101.5M
        let d1 = deep(101_500_000_000_000, 100_000_000_000_000);
        let cap_usdc: u64 = 500_000_000_000; // 500_000 USDC
        let cfg_cap = SolverConfigInt {
            max_borrow_usdc_raw: cap_usdc,
            ..cfg_low
        };
        let opp_cap = optimize_route_exact_int(&uni, &route, 100, &wsol, &cfg_cap, &policy, |id| {
            if id == 0 { d0.clone() } else { d1.clone() }
        })
        .expect("deep USDC dislocation must be profitable at the 500k cap");
        assert!(opp_cap.flash_borrow_raw <= cap_usdc);
        assert!(
            u128::from(opp_cap.flash_borrow_raw) * 100 >= u128::from(cap_usdc) * 99,
            "q* >> 500k USDC: sizing must saturate the cap (got {})",
            opp_cap.flash_borrow_raw
        );
        assert_eq!(
            opp_cap.kamino_fee_raw,
            kamino_fee_ceil_raw(opp_cap.flash_borrow_raw, 10).unwrap()
        );
        assert_eq!(opp_cap.legs[0].amount_in_raw, opp_cap.flash_borrow_raw);
        let last_cap = opp_cap.legs.last().unwrap();
        assert!(last_cap.min_out_raw > opp_cap.flash_borrow_raw + opp_cap.kamino_fee_raw);
        assert!(last_cap.min_out_raw <= last_cap.expected_out_raw);

        // Intermediate bump (5_000 ppm = 0.5%): still profitable, must book exact 5_000 ppm fee.
        let cfg_mid_usdc = SolverConfigInt {
            kamino_fee_ppm: 10,
            kamino_fee_usdc_ppm: Some(5_000),
            ..cfg_low
        };
        let opp_mid =
            optimize_route_exact_int(&uni, &route, 100, &wsol, &cfg_mid_usdc, &policy, |id| {
                if id == 0 { p0.clone() } else { p1.clone() }
            })
            .expect("5_000 ppm USDC route must still be profitable on 2% spread");
        assert_eq!(
            opp_mid.kamino_fee_raw,
            kamino_fee_ceil_raw(opp_mid.flash_borrow_raw, 5_000).unwrap()
        );
        assert!(
            opp_mid.kamino_fee_raw > opp_low.kamino_fee_raw,
            "higher USDC Kamino fee must increase booked kamino_fee_raw"
        );
    }

    #[test]
    fn zero_fee_kamino_promo_still_evaluates_own_wsol_cu_and_floor_advantage() {
        use crate::types::{CuratedPoolMeta, ExecutableDex, DEFAULT_CALIBRATED_REBATE_BPS};
        use arb_quote_exact::cp::V4Pool;
        use std::sync::Arc;

        let wsol = Pubkey::new_unique();
        let usdc = Pubkey::new_unique();
        let meme = Pubkey::new_unique();
        let tok_prog = Pubkey::from_str_const("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
        let v4_prog = Pubkey::from_str_const(arb_quote_exact::pda::RAYDIUM_V4);
        let mk_meta = |a: Pubkey, b: Pubkey| CuratedPoolMeta {
            pool_pk: Pubkey::new_unique(),
            pool_b58: "p".into(),
            dex: ExecutableDex::RaydiumV4,
            program_id: v4_prog,
            token_a_mint: a,
            token_b_mint: b,
            token_a_program: tok_prog,
            token_b_program: tok_prog,
            decimals_a: 9,
            decimals_b: 6,
            vault_a: None,
            vault_b: None,
            amm_config: None,
            prewarmed_arrays: vec![],
            base_fee_ppm: 2500,
            empirical_leg_cu_p99: 40_000,
            mev_score_scaled: 1,
        };
        let uni = PoolUniverse::from_curated_pools(
            1,
            100,
            vec![mk_meta(wsol, meme), mk_meta(wsol, meme)],
            wsol,
            usdc,
            DEFAULT_CALIBRATED_REBATE_BPS,
        );
        // Tiny spread whose optimal gross fails the Kamino 250k floor while Own-WSOL passes its 80k floor.
        let p0 = PoolStateEnum::Core(Arc::new(ExactPool::RaydiumV4(V4Pool {
            coin_vault_amount: 100_000_000_000,
            pc_vault_amount: 100_800_000_000,
            need_take_pnl_coin: 0,
            need_take_pnl_pc: 0,
            swap_fee_numerator: 25,
            swap_fee_denominator: 10_000,
            status: 6,
            pool_open_time: 0,
            now: None,
        })));
        let p1 = PoolStateEnum::Core(Arc::new(ExactPool::RaydiumV4(V4Pool {
            coin_vault_amount: 100_000_000_000,
            pc_vault_amount: 100_000_000_000,
            need_take_pnl_coin: 0,
            need_take_pnl_pc: 0,
            swap_fee_numerator: 25,
            swap_fee_denominator: 10_000,
            status: 6,
            pool_open_time: 0,
            now: None,
        })));
        let route = PrecomputedRoute {
            borrow_mint: wsol,
            legs: smallvec::smallvec![
                crate::types::PrecomputedLeg {
                    pool_id: 0,
                    a_to_b: true,
                    input_mint: wsol,
                    output_mint: meme,
                },
                crate::types::PrecomputedLeg {
                    pool_id: 1,
                    a_to_b: false,
                    input_mint: meme,
                    output_mint: wsol,
                },
            ],
            complexity: RouteComplexityClass::TwoHopCpmmOnly,
        };
        let policy = B2bBidPolicy::SelfOriginatingOfa(OfaSubmissionConfig::FullAtomicCapture {
            rev_recv_address: Pubkey::new_unique(),
            priority_micro_lamports: 0,
        });
        // Kamino 0-fee promo (`kamino_fee_ppm = 0`): Kamino optimal gross (~180k L) fails a
        // 250k Kamino floor, while Own-WSOL (capped at 45M L) passes its 80k Own-WSOL floor!
        let cfg = SolverConfigInt {
            kamino_fee_ppm: 0,
            max_borrow_wsol_raw: 1_000_000_000,
            own_wsol_balance_raw: 45_000_000,
            min_net_profit_wsol_raw: 10_000,
            min_gross_profit_lamports: 250_000,
            min_gross_profit_own_wsol_lamports: 80_000,
            ..SolverConfigInt::default()
        };
        let opp = optimize_route_exact_int(&uni, &route, 100, &wsol, &cfg, &policy, |id| {
            if id == 0 { p0.clone() } else { p1.clone() }
        })
        .expect("Own-WSOL fallback must still run when kamino_fee_ppm == 0");
        assert!(opp.use_own_wsol, "must pick Own-WSOL when Kamino fails floor");
        assert!(opp.flash_borrow_raw <= cfg.own_wsol_balance_raw);
    }
}
