//! Post-selection cycle resizing (BLOCKERS B1) on the pool curves the
//! snapshot already holds.
//!
//! The MILP (`arb_solver::solve_mip`) sizes linearly and therefore
//! proposes `q = min(depth, budget)`. This module rebuilds, for one
//! cycle, the chained output curve `out(q)` leg by leg from the live
//! `PoolReserves` and maximises `out(q) − (1+β)·q` with
//! `arb_solver::sizing`:
//!
//! * every leg has a bit-exact quoter (`arb-quote-exact`, fed by the
//!   live `AccountStore`) → **integer golden-section** on the chained
//!   on-chain quotes (`SizingMethod::ExactInteger`): `q*` and the PnL at
//!   `q*` are what the programs would return on the current state;
//! * otherwise all legs constant-product → closed-form Möbius optimum;
//! * otherwise → golden-section on the f64 curves (exact legs still use
//!   their exact quote, f64 legs the detection model);
//! * a DLMM leg is sizable **only** through its exact quoter (bin arrays
//!   held); without it it still fails closed (`UNSIZABLE_DLMM`): the
//!   snapshot only carries the active bin, so its f64 curve is a line.

use crate::{EdgeInfo, PoolMathType, PoolReserves};
use arb_solver::sizing::{self, CpChain, Sized, SizingMethod};
use arb_quote_exact::{ExactPool, ExactQuote};
use std::collections::HashMap;
use std::sync::Arc;

/// One leg's output curve, input in human units of the leg's input mint.
#[derive(Debug, Clone)]
pub enum LegCurve<'a> {
    Cp { reserve_in: f64, reserve_out: f64, fee: f64 },
    Clmm {
        sqrt_price: f64,
        liquidity: f64,
        fee: f64,
        zero_for_one: bool,
        ticks: &'a [(i32, i128)],
        dec_in: u8,
        dec_out: u8,
    },
    /// Bit-exact on-chain quote (integer base units, program rounding).
    Exact { pool: Arc<ExactPool>, a_to_b: bool, dec_in: u8, dec_out: u8 },
}

impl LegCurve<'_> {
    /// Output (human units of the leg's output mint) for `x` input.
    pub fn amount_out(&self, x: f64) -> Option<f64> {
        if !(x > 0.0) {
            return Some(0.0);
        }
        let y = match *self {
            LegCurve::Cp { reserve_in, reserve_out, fee } => {
                arb_math::cp_amount_out(x, reserve_in, reserve_out, fee)
            }
            LegCurve::Clmm { sqrt_price, liquidity, fee, zero_for_one, ticks, dec_in, dec_out } => {
                let x_raw = x * 10f64.powi(dec_in as i32);
                let y_raw = if zero_for_one {
                    arb_math::clmm_math::clmm_amount_out_0_to_1_ticks(x_raw, sqrt_price, liquidity, fee, ticks)
                } else {
                    arb_math::clmm_math::clmm_amount_out_1_to_0_ticks(x_raw, sqrt_price, liquidity, fee, ticks)
                };
                y_raw / 10f64.powi(dec_out as i32)
            }
            LegCurve::Exact { ref pool, a_to_b, dec_in, dec_out } => {
                let x_raw = (x * 10f64.powi(dec_in as i32)).floor();
                if !(x_raw >= 1.0 && x_raw < u64::MAX as f64) {
                    return None;
                }
                let q = pool.quote_exact_in(x_raw as u64, a_to_b).ok()?;
                q.amount_out as f64 / 10f64.powi(dec_out as i32)
            }
        };
        (y.is_finite() && y > 0.0).then_some(y)
    }
}

/// Build the curve of `pool` traded from `input_mint` to the other side.
/// Direction convention matches `build_log_matrix_from_pools`: token_a
/// is token0 (A→B = zero_for_one).
pub fn leg_curve<'a>(pool: &'a PoolReserves, input_mint: &str) -> Result<LegCurve<'a>, &'static str> {
    let a_to_b = if input_mint == pool.token_a_mint {
        true
    } else if input_mint == pool.token_b_mint {
        false
    } else {
        return Err("LEG_MINT_MISMATCH");
    };
    let fee = arb_math::sane_fee(pool.fee_rate).filter(|f| *f > 0.0).ok_or("LEG_BAD_FEE")?;
    match pool.pool_math {
        PoolMathType::ConstantProduct => {
            let (ri, ro) = if a_to_b { (pool.reserve_a, pool.reserve_b) } else { (pool.reserve_b, pool.reserve_a) };
            if !(ri > 0.0 && ro > 0.0) {
                return Err("LEG_NO_RESERVES");
            }
            Ok(LegCurve::Cp { reserve_in: ri, reserve_out: ro, fee })
        }
        PoolMathType::ConcentratedLiq => {
            let (Some(sp), Some(liq), Some(da), Some(db)) =
                (pool.sqrt_price_x64, pool.liquidity, pool.decimals_a, pool.decimals_b)
            else {
                return Err("LEG_CLMM_STATE_MISSING");
            };
            let ticks: &[(i32, i128)] = pool.clmm_tick_data.as_ref().map_or(&[], |d| d.ticks.as_slice());
            let (dec_in, dec_out) = if a_to_b { (da, db) } else { (db, da) };
            Ok(LegCurve::Clmm {
                sqrt_price: arb_math::clmm_math::sqrt_price_x64_to_f64(sp),
                liquidity: liq as f64,
                fee,
                zero_for_one: a_to_b,
                ticks,
                dec_in,
                dec_out,
            })
        }
        PoolMathType::BinLiquidity => Err("UNSIZABLE_DLMM"),
    }
}

/// Like [`leg_curve`] but prefers the bit-exact quoter when one could be
/// built for this pool (needs both decimals to convert units).
pub fn leg_curve_with_exact<'a>(
    pool: &'a PoolReserves,
    input_mint: &str,
    exact: Option<Arc<ExactPool>>,
) -> Result<LegCurve<'a>, &'static str> {
    if let (Some(ep), Some(da), Some(db)) = (exact, pool.decimals_a, pool.decimals_b) {
        let a_to_b = if input_mint == pool.token_a_mint {
            true
        } else if input_mint == pool.token_b_mint {
            false
        } else {
            return Err("LEG_MINT_MISMATCH");
        };
        let (dec_in, dec_out) = if a_to_b { (da, db) } else { (db, da) };
        return Ok(LegCurve::Exact { pool: ep, a_to_b, dec_in, dec_out });
    }
    leg_curve(pool, input_mint)
}

/// Resolve the leg curves of an (already synthetic-expanded) cycle path.
/// `pool_of` maps a pool address to its live reserves (e.g.
/// `SnapshotService::get_pool_reserves`).
pub fn cycle_curves<'a, F>(
    expanded_path: &[u32],
    mints: &[String],
    edge_info: &HashMap<(usize, usize), EdgeInfo>,
    pool_of: F,
) -> Result<Vec<LegCurve<'a>>, &'static str>
where
    F: Fn(&str) -> Option<&'a PoolReserves>,
{
    cycle_curves_exact(expanded_path, mints, edge_info, pool_of, |_| None)
}

/// [`cycle_curves`] with an exact-quoter provider (`exact_of(pool)` →
/// `None` when the store lacks state for it: that leg falls back to the
/// f64 model, or fails closed for DLMM).
pub fn cycle_curves_exact<'a, F, E>(
    expanded_path: &[u32],
    mints: &[String],
    edge_info: &HashMap<(usize, usize), EdgeInfo>,
    pool_of: F,
    exact_of: E,
) -> Result<Vec<LegCurve<'a>>, &'static str>
where
    F: Fn(&str) -> Option<&'a PoolReserves>,
    E: Fn(&PoolReserves) -> Option<Arc<ExactPool>>,
{
    if expanded_path.len() < 3 {
        return Err("PATH_TOO_SHORT");
    }
    let mut legs = Vec::with_capacity(expanded_path.len() - 1);
    for w in expanded_path.windows(2) {
        let (i, j) = (w[0] as usize, w[1] as usize);
        let ei = edge_info.get(&(i, j)).ok_or("EDGE_MISSING")?;
        if ei.edge_type != 1 {
            return Err("EDGE_SYNTHETIC");
        }
        let pool = pool_of(&ei.pool_ref).ok_or("POOL_MISSING")?;
        let mint_in = mints.get(i).ok_or("MINT_INDEX")?;
        legs.push(leg_curve_with_exact(pool, mint_in, exact_of(pool))?);
    }
    Ok(legs)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CascadeGuard {
    /// Inter-leg safety cushion in parts per million (`1 bps = 100 ppm`; `0.50 bps = 50 ppm`).
    pub inter_leg_safety_ppm: u64,
    /// Fixed base-unit atomic guard subtracted from each intermediate leg output.
    pub atomic_guard: u64,
}

impl CascadeGuard {
    pub const fn zero() -> Self {
        Self { inter_leg_safety_ppm: 0, atomic_guard: 0 }
    }

    pub fn from_bps(bps: f64, atomic_guard: u64) -> Self {
        let ppm = if bps.is_finite() {
            (bps.clamp(0.0, 25.0) * 100.0).round() as u64
        } else {
            0
        };
        Self { inter_leg_safety_ppm: ppm, atomic_guard }
    }

    #[inline]
    pub fn next_leg_input(&self, out_k: u64) -> u64 {
        if out_k == 0 {
            return 0;
        }
        let keep_ppm = 1_000_000u64.saturating_sub(self.inter_leg_safety_ppm);
        let scaled = ((u128::from(out_k) * u128::from(keep_ppm)) / 1_000_000u128) as u64;
        scaled.saturating_sub(self.atomic_guard)
    }
}

/// Optimal input size for the chained legs (input = first leg's mint,
/// normally SOL). `beta` = per-unit cost (flash-loan fee rate);
/// `q_max` = hard cap (flash budget).
pub fn size_legs(legs: &[LegCurve<'_>], beta: f64, q_max: f64) -> Sized {
    size_legs_with_cascade(legs, beta, q_max, CascadeGuard::zero())
}

/// Like [`size_legs`] with explicit [`CascadeGuard`] propagated strictly through
/// every intermediate exact leg (`in_{k+1} = floor(out_k * (1 - ppm/1e6)) - atomic_guard`).
pub fn size_legs_with_cascade(
    legs: &[LegCurve<'_>],
    beta: f64,
    q_max: f64,
    cascade: CascadeGuard,
) -> Sized {
    if let Some(s) = size_legs_exact_with_cascade(legs, beta, q_max, cascade) {
        return s;
    }
    let all_cp = legs.iter().all(|l| matches!(l, LegCurve::Cp { .. }));
    if all_cp {
        let chain = legs.iter().fold(CpChain::identity(), |acc, l| match *l {
            LegCurve::Cp { reserve_in, reserve_out, fee } => {
                acc.then(CpChain::leg(reserve_in, reserve_out, fee).expect("validated in leg_curve"))
            }
            _ => unreachable!(),
        });
        return chain.size(beta, q_max);
    }
    sizing::size_on_curve(
        |q| legs.iter().try_fold(q, |amt, l| l.amount_out(amt)),
        beta,
        q_max,
    )
}

pub fn size_legs_exact(legs: &[LegCurve<'_>], beta: f64, q_max: f64) -> Option<Sized> {
    size_legs_exact_with_cascade(legs, beta, q_max, CascadeGuard::zero())
}

/// Exact integer chained resizing with strict per-leg [`CascadeGuard`] propagation
/// (`out_k - in_{k+1}` residual dust valued at strictly 0 lamports).
pub fn size_legs_exact_with_cascade(
    legs: &[LegCurve<'_>],
    beta: f64,
    q_max: f64,
    cascade: CascadeGuard,
) -> Option<Sized> {
    let mut chain = Vec::with_capacity(legs.len());
    for l in legs {
        match l {
            LegCurve::Exact { pool, a_to_b, dec_in, dec_out } => chain.push((pool, *a_to_b, *dec_in, *dec_out)),
            _ => return None,
        }
    }
    let (&(_, _, dec0, _), &(_, _, _, dec_end)) = (chain.first()?, chain.last()?);
    if dec0 != dec_end {
        return None; // not a closed cycle in one mint
    }
    let scale = 10f64.powi(dec0 as i32);
    let q_max_raw = (q_max * scale).floor();
    if !(q_max_raw >= 1.0) {
        return None;
    }
    let q_max_raw = q_max_raw.min(u64::MAX as f64) as u64;

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum ChainQuote {
        TooSmall,
        Valid(u64),
        TooLarge,
    }
    let classify = |q: u64| -> ChainQuote {
        let mut amt = q;
        for (idx, (p, dir, _, _)) in chain.iter().enumerate() {
            if idx > 0 {
                amt = cascade.next_leg_input(amt);
                if amt == 0 {
                    return ChainQuote::TooSmall;
                }
            } else if amt == 0 {
                return ChainQuote::TooSmall;
            }
            match p.quote_exact_in(amt, *dir) {
                Ok(res) if res.amount_out == 0 => return ChainQuote::TooSmall,
                Ok(res) => amt = res.amount_out,
                Err(arb_quote_exact::QuoteError::ZeroAmount) => return ChainQuote::TooSmall,
                Err(_) => return ChainQuote::TooLarge,
            }
        }
        ChainQuote::Valid(amt)
    };

    let mut pre_evals = 0u32;
    let mut eval_cls = |q: u64| -> ChainQuote {
        pre_evals += 1;
        classify(q)
    };

    // 1. Find `lo_ok`: smallest `q` in `[1, q_max_raw]` that is NOT `TooSmall`.
    let (lo_ok, lo_cls) = match eval_cls(1) {
        ChainQuote::TooSmall if q_max_raw == 1 => {
            return Some(Sized {
                q: 0.0,
                q_raw: None,
                out: 0.0,
                gross: 0.0,
                evals: pre_evals,
                method: SizingMethod::NoProfitableSize,
            });
        }
        ChainQuote::TooSmall => {
            // Exponential search from 1 (`2, 4, 8, ...`) for fast startup on typical
            // 6..9 decimal ratios, capped at `q_max_raw`.
            let mut bad = 1u64;
            let mut step = 1u64;
            let (mut ok, mut ok_cls) = loop {
                let cand = (1u64).saturating_add(step).min(q_max_raw);
                let c = eval_cls(cand);
                if c != ChainQuote::TooSmall {
                    break (cand, c);
                }
                if cand == q_max_raw {
                    return Some(Sized {
                        q: 0.0,
                        q_raw: None,
                        out: 0.0,
                        gross: 0.0,
                        evals: pre_evals,
                        method: SizingMethod::NoProfitableSize,
                    });
                }
                bad = cand;
                step = step.saturating_mul(2);
            };
            while ok - bad > 1 {
                let mid = bad + (ok - bad) / 2;
                let c = eval_cls(mid);
                if c == ChainQuote::TooSmall {
                    bad = mid;
                } else {
                    ok = mid;
                    ok_cls = c;
                }
            }
            (ok, ok_cls)
        }
        other => (1u64, other),
    };

    // If even `lo_ok` already overflows capacity (`TooLarge`), no feasible size exists.
    if !matches!(lo_cls, ChainQuote::Valid(_)) {
        return Some(Sized {
            q: 0.0,
            q_raw: None,
            out: 0.0,
            gross: 0.0,
            evals: pre_evals,
            method: SizingMethod::NoProfitableSize,
        });
    }

    // 2. Find `hi_ok`: largest `q` in `[lo_ok, q_max_raw]` that is `Valid`.
    let hi_ok = if lo_ok == q_max_raw {
        lo_ok
    } else {
        match eval_cls(q_max_raw) {
            ChainQuote::Valid(_) => q_max_raw,
            _ => {
                let (mut ok, mut bad) = (lo_ok, q_max_raw);
                while bad - ok > 1 {
                    let mid = ok + (bad - ok) / 2;
                    if matches!(eval_cls(mid), ChainQuote::Valid(_)) {
                        ok = mid;
                    } else {
                        bad = mid;
                    }
                }
                ok
            }
        }
    };

    let mut s = sizing::size_on_int_curve_range(
        |q| match classify(q) {
            ChainQuote::Valid(o) => Some(o),
            _ => None,
        },
        beta,
        lo_ok,
        hi_ok,
        scale,
    );
    s.evals = s.evals.saturating_add(pre_evals);
    Some(s)
}

/// Fully-costed resize result for one cycle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Resized {
    pub sized: Sized,
    /// Net PnL after base fee and dynamic tip at `sized.q`.
    pub pnl_net: f64,
}

impl Resized {
    pub fn is_profitable(&self, min_profit: f64) -> bool {
        self.sized.method != SizingMethod::NoProfitableSize && self.pnl_net > min_profit
    }
}

/// Resize one cycle and apply the execution cost model
/// (`base_fee`, `tip = max(share·pre, tip_floor)`).
pub fn resize_cycle(
    legs: &[LegCurve<'_>],
    beta: f64,
    q_max: f64,
    base_fee: f64,
    tip_floor: f64,
    tip_share: f64,
) -> Resized {
    resize_cycle_with_cascade(legs, beta, q_max, base_fee, tip_floor, tip_share, CascadeGuard::zero())
}

pub fn resize_cycle_with_cascade(
    legs: &[LegCurve<'_>],
    beta: f64,
    q_max: f64,
    base_fee: f64,
    tip_floor: f64,
    tip_share: f64,
    cascade: CascadeGuard,
) -> Resized {
    let sized = size_legs_with_cascade(legs, beta, q_max, cascade);
    let pnl_net = if sized.method == SizingMethod::NoProfitableSize {
        f64::NEG_INFINITY
    } else {
        sizing::net_after_costs(sized.gross, base_fee, tip_floor, tip_share)
    };
    Resized { sized, pnl_net }
}

/// Execution cost model shared by the hot loop and the replay.
#[derive(Debug, Clone, Copy)]
pub struct CostModel {
    /// Per-unit cost rate (Kamino flash fee, e.g. 0.0009).
    pub beta: f64,
    /// Hard cap on borrowed size (flash budget, SOL).
    pub budget: f64,
    pub base_fee: f64,
    pub tip_floor: f64,
    pub tip_share: f64,
    pub min_profit: f64,
}

/// Per-tick attempt plan: resized candidates in gate-walk order, plus
/// why the others were dropped (for logs / replay rows).
#[derive(Debug, Clone, Default)]
pub struct AttemptPlan {
    pub attempts: Vec<arb_solver::SelectedCycle>,
    /// `(cycle id, reason)` for candidates that could not be sized.
    pub unsizable: Vec<(usize, &'static str)>,
    /// Candidates whose optimal size is not profitable after costs.
    pub unprofitable: usize,
    /// MILP-selected ids (kept for logging: was the MILP's pick kept?).
    pub milp_ids: Vec<usize>,
    /// Attempts whose `q*` / `pnl_net_sol` come from bit-exact quotes on
    /// every leg (`SizingMethod::ExactInteger`) — the gate checks their
    /// PnL directly instead of the √ slippage proxy.
    pub exact_ids: Vec<usize>,
    /// Cycle IDs selected by the post-sizing pure `0-1` Set-Packing Clique
    /// portfolio optimizer (`arb_solver::select_portfolio_01`). Placed at the
    /// front of `attempts`, followed by remaining runner-ups for B2 failover.
    pub portfolio_ids: Vec<usize>,
    /// Diagnostic status of `select_portfolio_01`
    /// (`"fast_path_optimal"`, `"highs_01_optimal"`, `"greedy_timeout_fallback"`, `"empty"`).
    pub portfolio_status: &'static str,
}

/// B1 + B2 + post-sizing `0-1` Set-Packing Clique portfolio ordering.
///
/// Every solver input (MILP-selected **and** runner-ups) is re-sized on
/// its pool curves; `select_portfolio_01` then picks the globally optimal
/// pool-disjoint multi-cycle portfolio `(z_c ∈ {0,1})` under `cost.budget`,
/// `max_simul`, and marginal latency, placing that optimal portfolio FIRST
/// in `attempts` and ordering unselected profitable cycles right behind it
/// (`pnl_net_sol` desc) so a simulation/gate revert falls through cleanly.
///
/// Paths in the returned `SelectedCycle`s are the *original* (possibly
/// synthetic) paths — callers keep their existing expansion logic.
pub fn plan_attempts<'a, F>(
    milp_selected: &[arb_solver::SelectedCycle],
    solver_inputs: &[arb_solver::CycleInput],
    mints: &[String],
    edge_info: &HashMap<(usize, usize), EdgeInfo>,
    pool_of: F,
    cost: &CostModel,
    max_attempts: usize,
) -> AttemptPlan
where
    F: Fn(&str) -> Option<&'a PoolReserves>,
{
    plan_attempts_exact(milp_selected, solver_inputs, mints, edge_info, pool_of, |_| None, cost, max_attempts)
}

/// [`plan_attempts`] with explicit `max_simul`, `latency_budget_ms`,
/// `mip_time_limit_ms`, and `mip_rel_gap` forwarded to `select_portfolio_01`.
#[allow(clippy::too_many_arguments)]
pub fn plan_attempts_portfolio<'a, F>(
    milp_selected: &[arb_solver::SelectedCycle],
    solver_inputs: &[arb_solver::CycleInput],
    mints: &[String],
    edge_info: &HashMap<(usize, usize), EdgeInfo>,
    pool_of: F,
    cost: &CostModel,
    max_attempts: usize,
    max_simul: usize,
    latency_budget_ms: f64,
    mip_time_limit_ms: f64,
    mip_rel_gap: f64,
) -> AttemptPlan
where
    F: Fn(&str) -> Option<&'a PoolReserves>,
{
    plan_attempts_exact_portfolio(
        milp_selected,
        solver_inputs,
        mints,
        edge_info,
        pool_of,
        |_| None,
        cost,
        max_attempts,
        max_simul,
        latency_budget_ms,
        mip_time_limit_ms,
        mip_rel_gap,
    )
}

/// [`plan_attempts`] with bit-exact quoters where the live
/// `AccountStore` can build them (`exact_of`).
#[allow(clippy::too_many_arguments)]
pub fn plan_attempts_exact<'a, F, E>(
    milp_selected: &[arb_solver::SelectedCycle],
    solver_inputs: &[arb_solver::CycleInput],
    mints: &[String],
    edge_info: &HashMap<(usize, usize), EdgeInfo>,
    pool_of: F,
    exact_of: E,
    cost: &CostModel,
    max_attempts: usize,
) -> AttemptPlan
where
    F: Fn(&str) -> Option<&'a PoolReserves>,
    E: Fn(&PoolReserves) -> Option<Arc<ExactPool>>,
{
    let default_simul = max_attempts.clamp(1, 4);
    plan_attempts_exact_portfolio(
        milp_selected,
        solver_inputs,
        mints,
        edge_info,
        pool_of,
        exact_of,
        cost,
        max_attempts,
        default_simul,
        0.0,
        50.0,
        0.0,
    )
}

/// [`plan_attempts_exact`] coupled with post-sizing pure `0-1` Set-Packing
/// Clique portfolio optimization (`arb_solver::select_portfolio_01`).
#[allow(clippy::too_many_arguments)]
pub fn plan_attempts_exact_portfolio<'a, F, E>(
    milp_selected: &[arb_solver::SelectedCycle],
    solver_inputs: &[arb_solver::CycleInput],
    mints: &[String],
    edge_info: &HashMap<(usize, usize), EdgeInfo>,
    pool_of: F,
    exact_of: E,
    cost: &CostModel,
    max_attempts: usize,
    max_simul: usize,
    latency_budget_ms: f64,
    mip_time_limit_ms: f64,
    mip_rel_gap: f64,
) -> AttemptPlan
where
    F: Fn(&str) -> Option<&'a PoolReserves>,
    E: Fn(&PoolReserves) -> Option<Arc<ExactPool>>,
{
    plan_attempts_exact_portfolio_with_options(
        milp_selected,
        solver_inputs,
        mints,
        edge_info,
        None,
        pool_of,
        exact_of,
        cost,
        max_attempts,
        max_simul,
        latency_budget_ms,
        mip_time_limit_ms,
        mip_rel_gap,
        CascadeGuard::zero(),
    )
}

/// Evaluate exact leg inputs (`in_0..in_{L-1}`) and final SOL output (`out_{L-1}`)
/// under strict `cascade` propagation with zero dust valuation.
pub fn eval_exact_cascade_amounts(
    legs: &[LegCurve<'_>],
    q_sol: f64,
    q_raw: Option<u64>,
    cascade: CascadeGuard,
) -> Option<(Vec<u64>, u64)> {
    let dec0 = match legs.first() {
        Some(LegCurve::Exact { dec_in, .. }) => *dec_in,
        _ => return None,
    };
    let scale = 10f64.powi(dec0 as i32);
    let mut cur = q_raw.unwrap_or_else(|| (q_sol * scale).round() as u64);
    let mut amts = Vec::with_capacity(legs.len());
    for (idx, l) in legs.iter().enumerate() {
        if idx > 0 {
            cur = cascade.next_leg_input(cur);
            if cur == 0 {
                return None;
            }
        } else if cur == 0 {
            return None;
        }
        amts.push(cur);
        match l {
            LegCurve::Exact { pool, a_to_b, .. } => {
                cur = pool.quote_exact_in(cur, *a_to_b).ok()?.amount_out;
            }
            _ => return None,
        }
    }
    Some((amts, cur))
}

/// Fast marginal-rate concavity pre-filter for exact-quoted cycles (`Item 4`).
///
/// Evaluates at most 1–2 zero-cascade probes (`q1 = min(0.001 SOL, q_max)` and,
/// only if `q1` fails, `q0 = min(0.0001 SOL, q1)`), adding per-leg integer-floor
/// rounding slack (`4` raw units per leg mapped to terminal lamports) so the
/// upper bound `ub_out(q)` strictly dominates the true continuous concave curve
/// `F_cont(q) >= F_cascade(q)`.
///
/// By concavity (`F_cont(0) = 0`), average return `F_cont(q) / q` is non-increasing:
/// - For `q in [q1, q_max]`: `gross(q) <= (ub_out(q1) - repay(q1)) * (q_max / q1)`.
/// - For `q in [q0, q1]`:    `gross(q) <= (ub_out(q0) - repay(q0)) * (q1 / q0)`.
///
/// Rejects ~95% of unprofitable cycles in 1–2 evaluations (~3–5 µs) instead of
/// 65–85 golden-section tick-array walks (~2.2 ms), with **zero false negatives**
/// when `alpha_hint < 0.15` (`< +15%` log-rate).
pub fn exact_marginal_prefilter_viable(
    legs: &[LegCurve<'_>],
    q_max: f64,
    alpha_hint: f64,
    cost: &CostModel,
) -> bool {
    if legs.is_empty() || !legs.iter().all(|l| matches!(l, LegCurve::Exact { .. })) {
        return true;
    }
    if !alpha_hint.is_finite() || alpha_hint >= 0.15 {
        return true;
    }
    let dec0 = match legs.first() {
        Some(LegCurve::Exact { dec_in, .. }) => *dec_in,
        _ => return true,
    };
    if dec0 != 9 || !(q_max > 0.0) || !q_max.is_finite() {
        return q_max > 0.0;
    }
    let q_max_raw = (q_max * 1_000_000_000.0).floor() as u64;
    if q_max_raw == 0 {
        return false;
    }

    let base_lam = (cost.base_fee.max(0.0) * 1e9).floor() as u64;
    let floor_lam = (cost.tip_floor.max(0.0) * 1e9).floor() as u64;
    let min_prof_lam = (cost.min_profit.max(0.0) * 1e9).floor() as u64;
    let min_gross_lam = base_lam
        .saturating_add(floor_lam)
        .saturating_add(min_prof_lam)
        .max(1);

    let fee_bps = cost.beta * 10_000.0;
    let repay_raw = |borrow_lam: u64| -> u64 {
        if fee_bps > 0.0 && fee_bps.is_finite() {
            let bps_scaled = (fee_bps * 1_000.0).round() as u128;
            let flash_fee = (u128::from(borrow_lam) * bps_scaled).div_ceil(10_000_000);
            borrow_lam.saturating_add(u64::try_from(flash_fee).unwrap_or(u64::MAX))
        } else {
            borrow_lam
        }
    };

    // Returns `None` on `TooLarge` / liquidity-exhausted errors (safe fallback to full search),
    // `Some(0)` on `ZeroAmount`, or `Some(ub_out_lamports)` with integer-rounding slack.
    let probe_ub_at = |q_raw: u64| -> Option<u64> {
        let mut cur = q_raw;
        let mut leg_outs: [u64; 8] = [0; 8];
        let n = legs.len();
        if n > leg_outs.len() {
            return None;
        }
        for (idx, l) in legs.iter().enumerate() {
            let LegCurve::Exact { pool, a_to_b, .. } = l else {
                return None;
            };
            match pool.quote_exact_in(cur, *a_to_b) {
                Ok(res) if res.amount_out == 0 => return Some(0),
                Ok(res) => {
                    cur = res.amount_out;
                    leg_outs[idx] = cur;
                }
                Err(arb_quote_exact::QuoteError::ZeroAmount) => return Some(0),
                Err(_) => return None,
            }
        }
        let ref_lam = u128::from(cur.max(q_raw));
        let mut slack: u128 = 0;
        for &amt_k in &leg_outs[..n] {
            slack = slack.saturating_add((4u128 * ref_lam).div_ceil(u128::from(amt_k.max(1))));
        }
        Some(cur.saturating_add(u64::try_from(slack).unwrap_or(u64::MAX)))
    };

    let q1 = 1_000_000_u64.min(q_max_raw);
    match probe_ub_at(q1) {
        None => true,
        Some(0) => q_max_raw > q1,
        Some(ub1) => {
            let rep1 = repay_raw(q1);
            let max_gross_hi =
                (u128::from(ub1.saturating_sub(rep1)) * u128::from(q_max_raw)) / u128::from(q1);
            if max_gross_hi >= u128::from(min_gross_lam) {
                return true;
            }
            if q1 <= 100_000 {
                return false;
            }
            let q0 = 100_000_u64;
            match probe_ub_at(q0) {
                None | Some(0) => true,
                Some(ub0) => {
                    let rep0 = repay_raw(q0);
                    let max_gross_lo =
                        (u128::from(ub0.saturating_sub(rep0)) * u128::from(q1)) / u128::from(q0);
                    max_gross_lo >= u128::from(min_gross_lam)
                }
            }
        }
    }
}

/// Exact integer solvency guard matching on-chain Kamino repay + fee + tip + min_profit.
fn exact_integer_is_solvent(
    amts: &[u64],
    out_last: u64,
    cost: &CostModel,
) -> bool {
    let Some(&borrow_lam) = amts.first() else {
        return false;
    };
    let fee_bps = cost.beta * 10_000.0;
    let repay_lam = if fee_bps > 0.0 && fee_bps.is_finite() {
        let bps_scaled = (fee_bps * 1_000.0).round() as u128;
        let flash_fee = (u128::from(borrow_lam) * bps_scaled).div_ceil(10_000_000);
        borrow_lam.saturating_add(u64::try_from(flash_fee).unwrap_or(u64::MAX))
    } else {
        borrow_lam
    };
    if out_last <= repay_lam {
        return false;
    }
    let gross_lam = out_last - repay_lam;
    let base_lam = (cost.base_fee.max(0.0) * 1e9).round() as u64;
    let floor_lam = (cost.tip_floor.max(0.0) * 1e9).round() as u64;
    let share_lam = ((gross_lam as f64) * cost.tip_share.clamp(0.0, 0.95)).ceil() as u64;
    let tip_lam = floor_lam.max(share_lam);
    let min_profit_lam = (cost.min_profit.max(0.0) * 1e9).ceil() as u64;
    out_last >= repay_lam.saturating_add(base_lam).saturating_add(tip_lam).saturating_add(min_profit_lam)
}

#[allow(clippy::too_many_arguments)]
pub fn plan_attempts_exact_portfolio_with_options<'a, F, E>(
    milp_selected: &[arb_solver::SelectedCycle],
    solver_inputs: &[arb_solver::CycleInput],
    mints: &[String],
    edge_info: &HashMap<(usize, usize), EdgeInfo>,
    edge_alternatives: Option<&HashMap<(usize, usize), Vec<EdgeInfo>>>,
    pool_of: F,
    exact_of: E,
    cost: &CostModel,
    max_attempts: usize,
    max_simul: usize,
    latency_budget_ms: f64,
    mip_time_limit_ms: f64,
    mip_rel_gap: f64,
    cascade: CascadeGuard,
) -> AttemptPlan
where
    F: Fn(&str) -> Option<&'a PoolReserves>,
    E: Fn(&PoolReserves) -> Option<Arc<ExactPool>>,
{
    let mut plan = AttemptPlan { milp_ids: milp_selected.iter().map(|c| c.id).collect(), ..Default::default() };
    let mut order: Vec<&arb_solver::CycleInput> = Vec::with_capacity(solver_inputs.len());
    for id in &plan.milp_ids {
        if let Some(c) = solver_inputs.iter().find(|c| c.id == *id) {
            order.push(c);
        }
    }
    for c in solver_inputs {
        if !plan.milp_ids.contains(&c.id) {
            order.push(c);
        }
    }

    let cands_for = |u: usize, v: usize| -> Vec<EdgeInfo> {
        if let Some(alts) = edge_alternatives.and_then(|m| m.get(&(u, v))) {
            if !alts.is_empty() {
                return alts.clone();
            }
        }
        edge_info.get(&(u, v)).cloned().into_iter().collect()
    };

    let sizing_t0 = std::time::Instant::now();
    let single_shot_fast = max_simul <= 1;
    let mut best_exact_pnl = f64::NEG_INFINITY;
    let mut sized: Vec<arb_solver::SelectedCycle> = Vec::with_capacity(order.len());
    let mut portfolio_inputs: Vec<arb_solver::PortfolioCandidate> = Vec::with_capacity(order.len());
    for (ord_idx, c) in order.iter().copied().enumerate() {
        // Item 4: Immediate shot once the best exact candidate is sized in single-shot HFT mode.
        // `order` places `milp_selected` first and ranks `solver_inputs` best-first:
        // - As soon as we have 1 exact candidate and either `max_attempts == 1`, elapsed >= 2 ms,
        //   or we already hold 2 exact candidates (primary + 1 H8/mint backup), stop sizing and fire!
        // - Also prune immediately if linear upper bound `(alpha - beta)*q_max - fixed` cannot beat
        //   `best_exact_pnl` and elapsed >= 1 ms.
        if single_shot_fast && !plan.exact_ids.is_empty() {
            let elapsed_us = sizing_t0.elapsed().as_micros();
            let q_cap = cost.budget.min(c.depth).max(0.0);
            let linear_ub_pnl =
                (c.alpha - cost.beta) * q_cap - cost.base_fee - cost.tip_floor;
            if max_attempts <= 1
                || plan.exact_ids.len() >= 2
                || elapsed_us >= 2_000
                || (elapsed_us >= 800 && linear_ub_pnl <= best_exact_pnl)
                || ord_idx >= 12
            {
                break;
            }
        } else if single_shot_fast && ord_idx >= 20 && sizing_t0.elapsed().as_micros() >= 4_000 {
            // Bound worst-case all-unprofitable tail scan in single-shot HFT mode to <= 4 ms
            // (top 20 candidates ranked by ROI are always evaluated in full).
            break;
        }

        let expanded = crate::expand_synthetic_path(&c.path, edge_info);
        if expanded.len() < 3 {
            plan.unsizable.push((c.id, "PATH_TOO_SHORT"));
            continue;
        }

        // Stage 1: Pick exact-ready cycle-disjoint pool per directed edge (falling back
        // to top-ranked edge_info when exact isn't available yet).
        let mut chosen_edges: Vec<EdgeInfo> = Vec::with_capacity(expanded.len() - 1);
        let mut used_pools: std::collections::HashSet<String> = std::collections::HashSet::new();
        let mut stage_err: Option<&'static str> = None;
        for w in expanded.windows(2) {
            let (u, v) = (w[0] as usize, w[1] as usize);
            let candidates = cands_for(u, v);
            if candidates.is_empty() {
                stage_err = Some("EDGE_MISSING");
                break;
            }
            let picked = candidates
                .iter()
                .find(|ei| {
                    ei.edge_type == 1
                        && !used_pools.contains(&ei.pool_ref)
                        && pool_of(&ei.pool_ref).is_some_and(|p| exact_of(p).is_some())
                })
                .or_else(|| {
                    candidates
                        .iter()
                        .find(|ei| ei.edge_type == 1 && !used_pools.contains(&ei.pool_ref) && pool_of(&ei.pool_ref).is_some())
                })
                .or_else(|| candidates.first());
            let Some(ei) = picked.cloned() else {
                stage_err = Some("EDGE_MISSING");
                break;
            };
            used_pools.insert(ei.pool_ref.clone());
            chosen_edges.push(ei);
        }
        if let Some(e) = stage_err {
            plan.unsizable.push((c.id, e));
            continue;
        }

        let build_legs = |edges: &[EdgeInfo]| -> Result<Vec<LegCurve<'a>>, &'static str> {
            let mut legs = Vec::with_capacity(edges.len());
            for (idx, ei) in edges.iter().enumerate() {
                if ei.edge_type != 1 {
                    return Err("EDGE_SYNTHETIC");
                }
                let pool = pool_of(&ei.pool_ref).ok_or("POOL_MISSING")?;
                let mint_in = mints.get(expanded[idx] as usize).ok_or("MINT_INDEX")?;
                legs.push(leg_curve_with_exact(pool, mint_in, exact_of(pool))?);
            }
            Ok(legs)
        };

        let eval_candidate = |edges: &[EdgeInfo]| -> Result<(Resized, Option<Vec<u64>>), &'static str> {
            let legs = build_legs(edges)?;
            let q_max = cost.budget.min(c.depth);
            if !exact_marginal_prefilter_viable(&legs, q_max, c.alpha, cost) {
                return Ok((
                    Resized {
                        sized: Sized {
                            q: 0.0,
                            q_raw: None,
                            out: 0.0,
                            gross: 0.0,
                            evals: 2,
                            method: SizingMethod::NoProfitableSize,
                        },
                        pnl_net: f64::NEG_INFINITY,
                    },
                    None,
                ));
            }
            let r = resize_cycle_with_cascade(
                &legs,
                cost.beta,
                q_max,
                cost.base_fee,
                cost.tip_floor,
                cost.tip_share,
                cascade,
            );
            if r.sized.method == SizingMethod::ExactInteger {
                let Some((amts, out_last)) = eval_exact_cascade_amounts(&legs, r.sized.q, r.sized.q_raw, cascade) else {
                    return Ok((
                        Resized {
                            sized: Sized { q: 0.0, q_raw: None, out: 0.0, gross: 0.0, evals: r.sized.evals, method: SizingMethod::NoProfitableSize },
                            pnl_net: f64::NEG_INFINITY,
                        },
                        None,
                    ));
                };
                if !exact_integer_is_solvent(&amts, out_last, cost) {
                    return Ok((
                        Resized {
                            sized: Sized { q: 0.0, q_raw: None, out: 0.0, gross: 0.0, evals: r.sized.evals, method: SizingMethod::NoProfitableSize },
                            pnl_net: f64::NEG_INFINITY,
                        },
                        None,
                    ));
                }
                Ok((r, Some(amts)))
            } else {
                Ok((r, None))
            }
        };

        let (mut best_r, mut best_amts) = match eval_candidate(&chosen_edges) {
            Ok(res) => res,
            Err(e) => {
                plan.unsizable.push((c.id, e));
                continue;
            }
        };
        let mut best_edges = chosen_edges.clone();

        // Stage 2: Runner-up pool substitution on `(u, v)` if primary collapsed or lacks exact quotes.
        // Skip combinatorial Stage 2 once a primary exact shot is already ready in single-shot mode.
        if edge_alternatives.is_some()
            && !(single_shot_fast && !plan.exact_ids.is_empty())
            && (!best_r.is_profitable(cost.min_profit) || best_r.sized.method != SizingMethod::ExactInteger)
        {
            for leg_idx in 0..expanded.len() - 1 {
                let (u, v) = (expanded[leg_idx] as usize, expanded[leg_idx + 1] as usize);
                let alts = cands_for(u, v);
                if alts.len() <= 1 {
                    continue;
                }
                let other_used: std::collections::HashSet<String> = chosen_edges
                    .iter()
                    .enumerate()
                    .filter(|(idx, _)| *idx != leg_idx)
                    .map(|(_, ei)| ei.pool_ref.clone())
                    .collect();
                for alt_ei in alts {
                    if alt_ei.pool_ref == chosen_edges[leg_idx].pool_ref
                        || alt_ei.edge_type != 1
                        || other_used.contains(&alt_ei.pool_ref)
                    {
                        continue;
                    }
                    let Some(alt_pool) = pool_of(&alt_ei.pool_ref) else { continue };
                    if exact_of(alt_pool).is_none() {
                        continue;
                    }
                    let mut trial_edges = chosen_edges.clone();
                    trial_edges[leg_idx] = alt_ei;
                    if let Ok((trial_r, trial_amts)) = eval_candidate(&trial_edges) {
                        if trial_r.is_profitable(cost.min_profit)
                            && trial_r.sized.method == SizingMethod::ExactInteger
                            && (!best_r.is_profitable(cost.min_profit)
                                || trial_r.pnl_net > best_r.pnl_net)
                        {
                            best_r = trial_r;
                            best_amts = trial_amts;
                            best_edges = trial_edges;
                        }
                    }
                }
            }
        }

        if !best_r.is_profitable(cost.min_profit) {
            plan.unprofitable += 1;
            continue;
        }
        if best_r.sized.method == SizingMethod::ExactInteger {
            plan.exact_ids.push(c.id);
            if best_r.pnl_net > best_exact_pnl {
                best_exact_pnl = best_r.pnl_net;
            }
        }
        let leg_pools_vec: Vec<String> = best_edges.iter().map(|ei| ei.pool_ref.clone()).collect();
        let idx = sized.len();
        let mut pools_dedup: Vec<String> = Vec::with_capacity(leg_pools_vec.len());
        for addr in &leg_pools_vec {
            if !pools_dedup.contains(addr) {
                pools_dedup.push(addr.clone());
            }
        }
        portfolio_inputs.push(arb_solver::PortfolioCandidate {
            index: idx,
            id: c.id,
            q_sol: best_r.sized.q,
            pnl_net_sol: best_r.pnl_net,
            latency_ms: c.latency_ms,
            pools: pools_dedup,
        });
        sized.push(arb_solver::SelectedCycle {
            id: c.id,
            quantity_sol: best_r.sized.q,
            pnl_gross_sol: best_r.sized.gross,
            pnl_net_sol: best_r.pnl_net,
            path: c.path.clone(),
            leg_amounts_raw: best_amts,
            leg_pools: Some(leg_pools_vec),
        });
    }

    if sized.is_empty() || max_attempts == 0 {
        plan.portfolio_status = "empty";
        return plan;
    }

    let sel = arb_solver::select_portfolio_01(
        &portfolio_inputs,
        cost.budget,
        max_simul.max(1),
        latency_budget_ms,
        mip_time_limit_ms,
        mip_rel_gap,
    );
    plan.portfolio_status = sel.status;
    plan.portfolio_ids = sel.selected_indices.iter().map(|&i| sized[i].id).collect();

    let mut is_picked = vec![false; sized.len()];
    for &i in &sel.selected_indices {
        if i < is_picked.len() {
            is_picked[i] = true;
        }
    }

    // Place optimal disjoint 0-1 portfolio FIRST (`pnl_net_sol` desc), followed by
    // remaining runner-ups (`pnl_net_sol` desc, stable tie-break preserving MILP priority).
    let mut runner_indices: Vec<usize> = (0..sized.len()).filter(|&i| !is_picked[i]).collect();
    runner_indices.sort_by(|&a, &b| {
        sized[b]
            .pnl_net_sol
            .partial_cmp(&sized[a].pnl_net_sol)
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    let mut attempts = Vec::with_capacity(sized.len().min(max_attempts));
    for &i in sel.selected_indices.iter().chain(runner_indices.iter()) {
        if attempts.len() >= max_attempts {
            break;
        }
        attempts.push(sized[i].clone());
    }
    plan.attempts = attempts;
    plan
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cp_pool(addr: &str, a: &str, b: &str, ra: f64, rb: f64, fee: f64) -> PoolReserves {
        PoolReserves {
            pool_address: addr.into(),
            dex: "raydium_v4".into(),
            token_a_mint: a.into(),
            token_b_mint: b.into(),
            reserve_a: ra,
            reserve_b: rb,
            reserves_normalized: true,
            fee_rate: fee,
            liquidity_usd: 1e6,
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
        }
    }

    fn edge(pool: &str) -> EdgeInfo {
        EdgeInfo {
            log_rate: 0.0,
            dex: "raydium_v4".into(),
            pool_ref: pool.into(),
            edge_type: 1,
            fee_rate: 0.0025,
            reserve_in: 0.0,
            synth_hub_idx: None,
        }
    }

    #[test]
    fn two_pool_cycle_is_resized_inside_depth() {
        // SOL(0) → X(1) on p1, X(1) → SOL(0) on p2, X 1% richer on p2.
        let p1 = cp_pool("p1", "SOL", "X", 1_000.0, 100_000.0, 0.0025);
        let p2 = cp_pool("p2", "X", "SOL", 99_000.0, 1_000.0, 0.0025);
        let mints = vec!["SOL".to_string(), "X".to_string()];
        let mut ei = HashMap::new();
        ei.insert((0, 1), edge("p1"));
        ei.insert((1, 0), edge("p2"));
        let pools = [p1, p2];
        let legs = cycle_curves(&[0, 1, 0], &mints, &ei, |a| pools.iter().find(|p| p.pool_address == a)).unwrap();
        let r = resize_cycle(&legs, 0.0009, 990.0, 5e-6, 1e-5, 0.5);
        assert_eq!(r.sized.method, SizingMethod::ClosedFormCp);
        assert!(r.sized.q > 0.0 && r.sized.q < 10.0, "q*={}", r.sized.q);
        assert!(r.pnl_net > 0.0);
        // Brute-force check through the same leg curves.
        let mut best = 0.0f64;
        for i in 1..=20_000 {
            let q = 10.0 * i as f64 / 20_000.0;
            let o = legs.iter().try_fold(q, |a, l| l.amount_out(a)).unwrap();
            best = best.max(o - 1.0009 * q);
        }
        assert!(r.sized.gross >= best - 1e-9);
    }

    #[test]
    fn dlmm_leg_fails_closed() {
        let mut p = cp_pool("d", "SOL", "X", 10.0, 10.0, 0.001);
        p.pool_math = PoolMathType::BinLiquidity;
        assert_eq!(leg_curve(&p, "SOL").unwrap_err(), "UNSIZABLE_DLMM");
    }

    #[test]
    fn clmm_leg_uses_golden_section() {
        // CLMM leg priced at sqrt_price=1 (raw), equal decimals, then a CP leg back.
        let mut c = cp_pool("c", "SOL", "X", 0.0, 0.0, 0.0005);
        c.pool_math = PoolMathType::ConcentratedLiq;
        c.sqrt_price_x64 = Some(1u128 << 64);
        c.liquidity = Some(5_000_000_000_000); // raw units
        c.decimals_a = Some(9);
        c.decimals_b = Some(9);
        let back = cp_pool("b", "X", "SOL", 9_900.0, 10_000.0, 0.0025);
        let mints = vec!["SOL".to_string(), "X".to_string()];
        let mut ei = HashMap::new();
        ei.insert((0, 1), edge("c"));
        ei.insert((1, 0), edge("b"));
        let pools = [c, back];
        let legs = cycle_curves(&[0, 1, 0], &mints, &ei, |a| pools.iter().find(|p| p.pool_address == a)).unwrap();
        let r = resize_cycle(&legs, 0.0, 1_000.0, 0.0, 0.0, 0.0);
        assert_eq!(r.sized.method, SizingMethod::GoldenSection);
        assert!(r.sized.q > 0.0 && r.sized.q < 1_000.0, "interior optimum, got {}", r.sized.q);
        let g = |q: f64| legs.iter().try_fold(q, |a, l| l.amount_out(a)).unwrap() - q;
        assert!(g(r.sized.q) >= g(r.sized.q * 0.9) && g(r.sized.q) >= g(r.sized.q * 1.1));
    }

    #[test]
    fn synthetic_edge_rejected() {
        let mut e = edge("p");
        e.edge_type = 2;
        let mut ei = HashMap::new();
        ei.insert((0, 1), e);
        let mints = vec!["SOL".to_string(), "X".to_string()];
        let r = cycle_curves(&[0, 1, 0], &mints, &ei, |_| None);
        assert_eq!(r.unwrap_err(), "EDGE_SYNTHETIC");
    }

    #[test]
    fn plan_ranks_runner_up_and_keeps_unsizable_out() {
        // id 0: MILP pick, but it is a DLMM cycle → unsizable.
        // id 1: thin edge; id 2: fat edge → id 2 must come first.
        let mints = vec!["SOL".to_string(), "X".to_string(), "Y".to_string(), "Z".to_string()];
        let p_d = {
            let mut p = cp_pool("d", "SOL", "X", 10.0, 10.0, 0.001);
            p.pool_math = PoolMathType::BinLiquidity;
            p
        };
        let back_d = cp_pool("bd", "X", "SOL", 1_000.0, 1_000.0, 0.0025);
        let p1 = cp_pool("p1", "SOL", "Y", 1_000.0, 100_000.0, 0.0025);
        let b1 = cp_pool("b1", "Y", "SOL", 99_000.0, 1_000.0, 0.0025); // ~1% edge
        let p2 = cp_pool("p2", "SOL", "Z", 1_000.0, 100_000.0, 0.0025);
        let b2 = cp_pool("b2", "Z", "SOL", 98_000.0, 1_000.0, 0.0025); // ~2% edge
        let pools = [p_d, back_d, p1, b1, p2, b2];
        let mut ei = HashMap::new();
        ei.insert((0, 1), edge("d"));
        ei.insert((1, 0), edge("bd"));
        ei.insert((0, 2), edge("p1"));
        ei.insert((2, 0), edge("b1"));
        ei.insert((0, 3), edge("p2"));
        ei.insert((3, 0), edge("b2"));
        let ci = |id: usize, mid: u32| arb_solver::CycleInput {
            id, alpha: 0.01, beta: 0.0009, gamma: 0.0, depth: 1_000.0, latency_ms: 80.0, path: vec![0, mid, 0],
        };
        let inputs = vec![ci(0, 1), ci(1, 2), ci(2, 3)];
        let milp = vec![arb_solver::SelectedCycle { id: 0, quantity_sol: 10.0, pnl_gross_sol: 0.2, pnl_net_sol: 0.1, path: vec![0, 1, 0], leg_amounts_raw: None, leg_pools: None }];
        let cost = CostModel { beta: 0.0009, budget: 10.0, base_fee: 5e-6, tip_floor: 1e-5, tip_share: 0.5, min_profit: 0.0 };
        let plan = plan_attempts(&milp, &inputs, &mints, &ei, |a| pools.iter().find(|p| p.pool_address == a), &cost, 16);
        assert_eq!(plan.unsizable, vec![(0, "UNSIZABLE_DLMM")]);
        let ids: Vec<usize> = plan.attempts.iter().map(|c| c.id).collect();
        assert_eq!(ids, vec![2, 1], "ranked by resized net PnL");
        assert!(plan.attempts.iter().all(|c| c.quantity_sol > 0.0 && c.quantity_sol <= 10.0));
    }

    fn v4_exact(coin: u64, pc: u64) -> Arc<ExactPool> {
        Arc::new(ExactPool::RaydiumV4(arb_quote_exact::cp::V4Pool {
            status: 6,
            swap_fee_numerator: 25,
            swap_fee_denominator: 10_000,
            need_take_pnl_coin: 0,
            need_take_pnl_pc: 0,
            pool_open_time: 0,
            coin_vault_amount: coin,
            pc_vault_amount: pc,
            now: None,
        }))
    }

    #[test]
    fn exact_legs_use_integer_sizing_and_beat_brute_force_within_ripple() {
        // Same 2-pool cycle as above, but quoted bit-exactly in base units
        // (SOL 9 dp, X 6 dp).
        let p1 = cp_pool("p1", "SOL", "X", 1_000.0, 100_000.0, 0.0025);
        let mut p2 = cp_pool("p2", "X", "SOL", 99_000.0, 1_000.0, 0.0025);
        (p2.decimals_a, p2.decimals_b) = (Some(6), Some(9));
        let e1 = v4_exact(1_000_000_000_000, 100_000_000_000); // coin=SOL, pc=X
        let e2 = v4_exact(99_000_000_000, 1_000_000_000_000); // coin=X, pc=SOL
        let mints = vec!["SOL".to_string(), "X".to_string()];
        let mut ei = HashMap::new();
        ei.insert((0, 1), edge("p1"));
        ei.insert((1, 0), edge("p2"));
        let pools = [p1, p2];
        let legs = cycle_curves_exact(
            &[0, 1, 0],
            &mints,
            &ei,
            |a| pools.iter().find(|p| p.pool_address == a),
            |p| Some(if p.pool_address == "p1" { e1.clone() } else { e2.clone() }),
        )
        .unwrap();
        assert!(legs.iter().all(|l| matches!(l, LegCurve::Exact { .. })));
        let s = size_legs(&legs, 0.0009, 990.0);
        assert_eq!(s.method, SizingMethod::ExactInteger);
        // f64 closed form on the same pools lands on (almost) the same q*
        let f = size_legs(&cycle_curves(&[0, 1, 0], &mints, &ei, |a| pools.iter().find(|p| p.pool_address == a)).unwrap(), 0.0009, 990.0);
        assert!((s.q - f.q).abs() / f.q < 1e-3, "exact q*={} f64 q*={}", s.q, f.q);
        // integer gross is reproducible from the chained exact quotes
        let q = (s.q * 1e9).round() as u64;
        let o1 = e1.quote_exact_in(q, true).unwrap().amount_out;
        let o2 = e2.quote_exact_in(o1, true).unwrap().amount_out;
        let g = o2 as i128 - arb_solver::sizing::repay_ceil_u128(q, 0.0009);
        assert_eq!(g as f64 / 1e9, s.gross);
    }

    #[test]
    fn dlmm_leg_is_sizable_once_an_exact_quoter_exists() {
        let mut d = cp_pool("d", "X", "SOL", 99_000.0, 1_000.0, 0.0025);
        d.pool_math = PoolMathType::BinLiquidity;
        (d.decimals_a, d.decimals_b) = (Some(6), Some(9));
        assert_eq!(leg_curve(&d, "X").unwrap_err(), "UNSIZABLE_DLMM");
        let l = leg_curve_with_exact(&d, "X", Some(v4_exact(99_000_000_000, 1_000_000_000_000))).unwrap();
        assert!(matches!(l, LegCurve::Exact { a_to_b: true, dec_in: 6, dec_out: 9, .. }));
    }

    #[test]
    fn thin_three_array_dlmm_cycle_at_100_sol_q_max_finds_exact_optimum_and_gross_pnl() {
        use arb_quote_exact::dlmm::{Bin, DlmmPool, MAX_BIN_PER_ARRAY};
        use std::collections::BTreeMap;

        // Build a real 3-array-capped Meteora DLMM pool (X = SOL 9-dec, Y = USDC 6-dec)
        // priced at ~100 USDC/SOL (`Y_raw / X_raw = 0.1` in Q64.64):
        // - Small inputs `q <= 10` lamports round to 0 raw USDC (`TooSmall`).
        // - Arrays 0, -1, -2 hold 5 USDC (`5_000_000` raw) each (~0.15 SOL total capacity);
        //   array -3 holds more, but `max_arrays = MAX_TX_ARRAYS = 3` forces
        //   `Err(QuoteError::InsufficientLiquidity)` (`TooLarge`) above ~0.15 SOL up to `q_max = 100 SOL`!
        let price_q64: u128 = (1u128 << 64) / 10;
        let mk_array = |bin_offset: usize, amount_y: u64| -> Vec<Bin> {
            let mut bins = vec![Bin::default(); MAX_BIN_PER_ARRAY as usize];
            bins[bin_offset] = Bin {
                amount_x: 50_000_000,
                amount_y,
                price: price_q64,
                ..Bin::default()
            };
            bins
        };
        let mut bin_arrays = BTreeMap::new();
        bin_arrays.insert(0, mk_array(0, 5_000_000));   // bin 0
        bin_arrays.insert(-1, mk_array(69, 5_000_000)); // bin -1
        bin_arrays.insert(-2, mk_array(69, 5_000_000)); // bin -71
        bin_arrays.insert(-3, mk_array(69, 50_000_000)); // bin -141 (4th array -> unreachable under MAX_TX_ARRAYS=3)

        let mut bitmap = [0u64; 16];
        // Array indices -3, -2, -1, 0 map to bitmap bit indices 509, 510, 511, 512:
        bitmap[7] = (1u64 << 61) | (1u64 << 62) | (1u64 << 63);
        bitmap[8] = 1u64;

        let dlmm = Arc::new(ExactPool::MeteoraDlmm(DlmmPool {
            base_factor: 100, // ~1 bp with bin_step=1
            filter_period: 30,
            decay_period: 600,
            reduction_factor: 5000,
            variable_fee_control: 0,
            max_volatility_accumulator: 350_000,
            protocol_share: 0,
            base_fee_power_factor: 0,
            function_type: 0,
            collect_fee_mode: 0,
            volatility_accumulator: 0,
            volatility_reference: 0,
            index_reference: 0,
            last_update_timestamp: 1_700_000_000,
            pair_type: 0,
            active_id: 0,
            bin_step: 1,
            status: 0,
            activation_type: 0,
            activation_point: 0,
            rewards_unset: true,
            bin_array_bitmap: bitmap,
            bin_arrays,
            has_bitmap_extension: false,
            bitmap_extension: None,
            token_x_is_2022: false,
            token_y_is_2022: false,
            verified_zero_fee_2022: false,
            now_ts: 1_700_000_010,
            now_slot: 100,
            max_arrays: arb_quote_exact::MAX_TX_ARRAYS,
        }));
        // Sanity check the 3 regions at 1 lamport, 0.10 SOL, and 100 SOL:
        assert!(matches!(
            dlmm.quote_exact_in(1, true),
            Err(arb_quote_exact::QuoteError::ZeroAmount)
        ));
        assert!(dlmm.quote_exact_in(100_000_000, true).is_ok());
        assert!(matches!(
            dlmm.quote_exact_in(100_000_000_000, true),
            Err(arb_quote_exact::QuoteError::InsufficientLiquidity)
        ));

        // Return leg: X (USDC 6-dec) -> SOL (9-dec) at ~2% richer rate (~98 USDC/SOL)
        let e_back = v4_exact(98_000_000_000, 1_000_000_000_000);

        let mut p1 = cp_pool("dlmm1", "SOL", "USDC", 10.0, 1_000.0, 0.0001);
        p1.pool_math = PoolMathType::BinLiquidity;
        (p1.decimals_a, p1.decimals_b) = (Some(9), Some(6));
        let mut p2 = cp_pool("v4_back", "USDC", "SOL", 98_000.0, 1_000.0, 0.0025);
        (p2.decimals_a, p2.decimals_b) = (Some(6), Some(9));

        let mints = vec!["SOL".to_string(), "USDC".to_string()];
        let mut ei = HashMap::new();
        ei.insert((0, 1), edge("dlmm1"));
        ei.insert((1, 0), edge("v4_back"));
        let pools = [p1, p2];

        let ci = vec![arb_solver::CycleInput {
            id: 7,
            alpha: 0.02,
            beta: 0.00001,
            gamma: 0.00005,
            depth: 500.0,
            latency_ms: 80.0,
            path: vec![0, 1, 0],
        }];
        let cost = CostModel {
            beta: 0.00001, // 0.1 bp Kamino
            budget: 100.0, // q_max = 100 SOL!
            base_fee: 0.000005,
            tip_floor: 0.000036,
            tip_share: 0.5803,
            min_profit: 0.00001,
        };
        let plan = plan_attempts_exact(
            &[],
            &ci,
            &mints,
            &ei,
            |a| pools.iter().find(|p| p.pool_address == a),
            |p| Some(if p.pool_address == "dlmm1" { dlmm.clone() } else { e_back.clone() }),
            &cost,
            16,
        );
        assert_eq!(plan.attempts.len(), 1, "thin 3-array cycle must be sized & accepted");
        let sel = &plan.attempts[0];
        assert!(sel.quantity_sol > 0.10 && sel.quantity_sol <= 0.16, "q*={}", sel.quantity_sol);
        assert!(sel.pnl_gross_sol > sel.pnl_net_sol && sel.pnl_net_sol > cost.min_profit);
        assert_eq!(
            sel.leg_amounts_raw.as_ref().unwrap()[0],
            (sel.quantity_sol * 1e9).round() as u64
        );
    }

    #[test]
    fn cascade_guard_re_quotes_strictly_and_values_dust_at_zero() {
        // Leg 0: SOL (9-dec) -> USDC (6-dec)
        // Leg 1: USDC -> RAY (6-dec)
        // Leg 2: RAY -> SOL
        let p0 = v4_exact(50_000_000_000, 10_000_000_000);
        let p1 = v4_exact(10_000_000_000, 20_000_000_000);
        let p2 = v4_exact(19_000_000_000, 60_000_000_000);
        let legs = [
            LegCurve::Exact { pool: p0.clone(), a_to_b: true, dec_in: 9, dec_out: 6 },
            LegCurve::Exact { pool: p1.clone(), a_to_b: true, dec_in: 6, dec_out: 6 },
            LegCurve::Exact { pool: p2.clone(), a_to_b: true, dec_in: 6, dec_out: 9 },
        ];
        let zero = CascadeGuard::zero();
        let tight = CascadeGuard::from_bps(0.5, 2);
        let s0 = size_legs_exact_with_cascade(&legs, 0.00001, 5.0, zero).unwrap();
        let st = size_legs_exact_with_cascade(&legs, 0.00001, 5.0, tight).unwrap();
        let (in_t, out_t) = eval_exact_cascade_amounts(&legs, st.q, st.q_raw, tight).unwrap();
        assert_eq!(in_t.len(), 3);
        let out0 = p0.quote_exact_in(in_t[0], true).unwrap().amount_out;
        let out1 = p1.quote_exact_in(in_t[1], true).unwrap().amount_out;
        let out2 = p2.quote_exact_in(in_t[2], true).unwrap().amount_out;
        assert_eq!(in_t[1], tight.next_leg_input(out0));
        assert_eq!(in_t[2], tight.next_leg_input(out1));
        assert_eq!(out_t, out2);
        // Residual dust strictly reduces terminal SOL vs uncushioned cascade (valued at 0).
        let (_, out_zero_at_same_q) = eval_exact_cascade_amounts(&legs, st.q, st.q_raw, zero).unwrap();
        assert!(out_t < out_zero_at_same_q);
        assert!(s0.gross >= st.gross);
    }

    #[test]
    fn multi_pool_edge_fallback_selects_runner_up_and_populates_leg_pools() {
        let mut p_dead = cp_pool("p_dead", "SOL", "USDC", 100.0, 10_000.0, 0.0025);
        (p_dead.decimals_a, p_dead.decimals_b) = (Some(9), Some(6));
        let mut p_live = cp_pool("p_live", "SOL", "USDC", 100.0, 10_200.0, 0.0025);
        (p_live.decimals_a, p_live.decimals_b) = (Some(9), Some(6));
        let mut p_back = cp_pool("p_back", "USDC", "SOL", 9_700.0, 105.0, 0.0025);
        (p_back.decimals_a, p_back.decimals_b) = (Some(6), Some(9));

        let e_live = v4_exact(100_000_000_000, 10_200_000_000);
        let e_back = v4_exact(9_700_000_000, 105_000_000_000);

        let mints = vec!["SOL".to_string(), "USDC".to_string()];
        let mut ei = HashMap::new();
        ei.insert((0, 1), edge("p_dead"));
        ei.insert((1, 0), edge("p_back"));
        let mut alts = HashMap::new();
        alts.insert((0, 1), vec![edge("p_dead"), edge("p_live")]);
        alts.insert((1, 0), vec![edge("p_back")]);

        let pools = [p_dead, p_live, p_back];
        let ci = vec![arb_solver::CycleInput {
            id: 1,
            alpha: 0.04,
            beta: 0.00001,
            gamma: 0.00005,
            depth: 100.0,
            latency_ms: 80.0,
            path: vec![0, 1, 0],
        }];
        let cost = CostModel {
            beta: 0.00001,
            budget: 5.0,
            base_fee: 0.000005,
            tip_floor: 0.00001,
            tip_share: 0.5,
            min_profit: 0.0001,
        };
        let plan = plan_attempts_exact_portfolio_with_options(
            &[],
            &ci,
            &mints,
            &ei,
            Some(&alts),
            |a| pools.iter().find(|p| p.pool_address == a),
            // p_dead lacks exact snapshot -> runner-up p_live must be chosen!
            |p| match p.pool_address.as_str() {
                "p_live" => Some(e_live.clone()),
                "p_back" => Some(e_back.clone()),
                _ => None,
            },
            &cost,
            16,
            1,
            500.0,
            10.0,
            0.01,
            CascadeGuard::from_bps(0.5, 2),
        );
        assert_eq!(plan.attempts.len(), 1);
        assert_eq!(plan.exact_ids, vec![1]);
        assert_eq!(
            plan.attempts[0].leg_pools.as_deref(),
            Some(&["p_live".to_string(), "p_back".to_string()][..])
        );
    }

    #[test]
    fn marginal_prefilter_has_zero_false_negatives_and_early_exits_fast() {
        // 1) Zero false negatives across 300 randomized 2-leg and 3-leg Exact cycles
        // spanning micro-profits (0.00002 SOL) through large arbs (0.05 SOL).
        let cost = CostModel {
            beta: 0.00001,
            budget: 15.0,
            base_fee: 0.000005,
            tip_floor: 0.000005,
            tip_share: 0.50,
            min_profit: 0.000003,
        };
        let cascade = CascadeGuard::from_bps(0.5, 2);
        let mut rng: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut next_u64 = || -> u64 {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            rng
        };

        let mut profitable_count = 0usize;
        let mut rejected_fast_count = 0usize;
        for _ in 0..300 {
            let sol_res = 20_000_000_000 + (next_u64() % 500_000_000_000); // 20..520 SOL
            let usdc_res = 3_000_000_000 + (next_u64() % 80_000_000_000);  // 3k..83k USDC (6-dec)
            // Skew second pool by [-1.0%, +1.5%] around parity:
            let skew_bps = (next_u64() % 251) as i64 - 100;
            let usdc_res_2 = ((usdc_res as i128 * (10_000 - skew_bps as i128)) / 10_000).max(1_000_000) as u64;
            let p0 = v4_exact(sol_res, usdc_res);
            let p1 = v4_exact(usdc_res_2, sol_res);
            let legs = [
                LegCurve::Exact { pool: p0, a_to_b: true, dec_in: 9, dec_out: 6 },
                LegCurve::Exact { pool: p1, a_to_b: true, dec_in: 6, dec_out: 9 },
            ];
            let alpha_hint = ((skew_bps as f64) / 10_000.0).max(0.0001);
            let viable = exact_marginal_prefilter_viable(&legs, 15.0, alpha_hint, &cost);
            let full = resize_cycle_with_cascade(
                &legs,
                cost.beta,
                15.0,
                cost.base_fee,
                cost.tip_floor,
                cost.tip_share,
                cascade,
            );
            let full_solvent = full.is_profitable(cost.min_profit)
                && eval_exact_cascade_amounts(&legs, full.sized.q, full.sized.q_raw, cascade)
                    .is_some_and(|(amts, out_last)| exact_integer_is_solvent(&amts, out_last, &cost));
            if full_solvent {
                profitable_count += 1;
                assert!(
                    viable,
                    "FALSE NEGATIVE on solvent cycle: skew_bps={} q*={} pnl_net={}",
                    skew_bps, full.sized.q, full.pnl_net
                );
            } else if !viable {
                rejected_fast_count += 1;
            }
        }
        assert!(profitable_count >= 20, "expected >=20 solvent cases, got {profitable_count}");
        assert!(rejected_fast_count >= 150, "expected >=150 fast rejections, got {rejected_fast_count}");

        // 2) Verify single-shot early-exit caps sized exact candidates at <= 2 even if 40 inputs follow.
        let mut p_win_a = cp_pool("p_win_a", "SOL", "USDC", 100.0, 15_500.0, 0.0025);
        (p_win_a.decimals_a, p_win_a.decimals_b) = (Some(9), Some(6));
        let mut p_win_b = cp_pool("p_win_b", "USDC", "SOL", 14_500.0, 102.0, 0.0025);
        (p_win_b.decimals_a, p_win_b.decimals_b) = (Some(6), Some(9));
        let e_a = v4_exact(100_000_000_000, 15_500_000_000);
        let e_b = v4_exact(14_500_000_000, 102_000_000_000);
        let mints = vec!["SOL".to_string(), "USDC".to_string()];
        let mut ei = HashMap::new();
        ei.insert((0, 1), edge("p_win_a"));
        ei.insert((1, 0), edge("p_win_b"));
        let pools = [p_win_a, p_win_b];
        let ci: Vec<arb_solver::CycleInput> = (0..40)
            .map(|id| arb_solver::CycleInput {
                id,
                alpha: 0.03,
                beta: 0.00001,
                gamma: 0.00002,
                depth: 50.0,
                latency_ms: 50.0,
                path: vec![0, 1, 0],
            })
            .collect();
        let t0 = std::time::Instant::now();
        let plan = plan_attempts_exact_portfolio_with_options(
            &[],
            &ci,
            &mints,
            &ei,
            None,
            |a| pools.iter().find(|p| p.pool_address == a),
            |p| Some(if p.pool_address == "p_win_a" { e_a.clone() } else { e_b.clone() }),
            &cost,
            16,
            1, // single_shot_fast = true
            500.0,
            10.0,
            0.01,
            cascade,
        );
        assert!(!plan.attempts.is_empty() && plan.exact_ids.len() <= 2);
        assert!(t0.elapsed().as_millis() < 20);
    }
}
