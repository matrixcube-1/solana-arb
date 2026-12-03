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

/// Optimal input size for the chained legs (input = first leg's mint,
/// normally SOL). `beta` = per-unit cost (flash-loan fee rate);
/// `q_max` = hard cap (flash budget).
pub fn size_legs(legs: &[LegCurve<'_>], beta: f64, q_max: f64) -> Sized {
    if let Some(s) = size_legs_exact(legs, beta, q_max) {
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

/// All legs exact → integer golden-section in base units of the cycle
/// mint (lamports for SOL). `None` if any leg is not exact.
///
/// Monotone 3-region bracketing (`TooSmall` · `Valid` · `TooLarge`):
/// - `TooSmall`: some leg returned `QuoteError::ZeroAmount` or `amount_out == 0`
///   (e.g. 1 lamport of 9-dec SOL rounding to 0 raw units of a 6-dec token).
/// - `Valid(out)`: every leg produced a positive output within `MAX_TX_ARRAYS`.
/// - `TooLarge`: some leg exhausted its 3-array liquidity window (`InsufficientLiquidity`
///   or other capacity error).
///
/// Exact binary search isolates `[lo_ok, hi_ok]` before running
/// `size_on_int_curve_range`, so thin 3-array CLMM/DLMM pools at `q_max = 100 SOL`
/// never step over a narrow profitable interval.
pub fn size_legs_exact(legs: &[LegCurve<'_>], beta: f64, q_max: f64) -> Option<Sized> {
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
        for (p, dir, _, _) in &chain {
            if amt == 0 {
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
    let sized = size_legs(legs, beta, q_max);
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
    let mut plan = AttemptPlan { milp_ids: milp_selected.iter().map(|c| c.id).collect(), ..Default::default() };
    // MILP picks first so a stable sort keeps them ahead on ties.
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
    let mut sized: Vec<arb_solver::SelectedCycle> = Vec::with_capacity(order.len());
    let mut portfolio_inputs: Vec<arb_solver::PortfolioCandidate> = Vec::with_capacity(order.len());
    for c in order {
        let expanded = crate::expand_synthetic_path(&c.path, edge_info);
        let legs = match cycle_curves_exact(&expanded, mints, edge_info, &pool_of, &exact_of) {
            Ok(l) => l,
            Err(e) => {
                plan.unsizable.push((c.id, e));
                continue;
            }
        };
        let q_max = cost.budget.min(c.depth);
        let r = resize_cycle(&legs, cost.beta, q_max, cost.base_fee, cost.tip_floor, cost.tip_share);
        if !r.is_profitable(cost.min_profit) {
            plan.unprofitable += 1;
            continue;
        }
        if r.sized.method == SizingMethod::ExactInteger {
            plan.exact_ids.push(c.id);
        }
        // [DEX-CPI] Per-leg raw input amounts for the direct-CPI path:
        // `leg_amounts_raw[i]` = amount_in of swap i in base units of its
        // input mint. Only the ExactInteger chain can produce raw u64s —
        // re-run the fold at sized.q and collect the intermediate values.
        let leg_amounts_raw = if r.sized.method == SizingMethod::ExactInteger {
            (|| {
                let dec0 = match legs.first() {
                    Some(LegCurve::Exact { dec_in, .. }) => *dec_in,
                    _ => return None,
                };
                let scale = 10f64.powi(dec0 as i32);
                let mut cur = r
                    .sized
                    .q_raw
                    .unwrap_or_else(|| (r.sized.q * scale).round() as u64);
                let mut amts = Vec::with_capacity(legs.len());
                for l in &legs {
                    amts.push(cur);
                    match l {
                        LegCurve::Exact { pool, a_to_b, .. } => {
                            cur = pool.quote_exact_in(cur, *a_to_b).ok()?.amount_out;
                        }
                        _ => return None,
                    }
                }
                Some(amts)
            })()
        } else {
            None
        };
        let idx = sized.len();
        let pools = crate::pipeline::extract_cycle_pools(c, edge_info);
        portfolio_inputs.push(arb_solver::PortfolioCandidate {
            index: idx,
            id: c.id,
            q_sol: r.sized.q,
            pnl_net_sol: r.pnl_net,
            latency_ms: c.latency_ms,
            pools,
        });
        sized.push(arb_solver::SelectedCycle {
            id: c.id,
            quantity_sol: r.sized.q,
            pnl_gross_sol: r.sized.gross,
            pnl_net_sol: r.pnl_net,
            path: c.path.clone(),
            leg_amounts_raw,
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
        let milp = vec![arb_solver::SelectedCycle { id: 0, quantity_sol: 10.0, pnl_gross_sol: 0.2, pnl_net_sol: 0.1, path: vec![0, 1, 0], leg_amounts_raw: None }];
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
}
