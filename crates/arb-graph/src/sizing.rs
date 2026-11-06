//! Post-selection cycle resizing (BLOCKERS B1) on the pool curves the
//! snapshot already holds.
//!
//! The MILP (`arb_solver::solve_mip`) sizes linearly and therefore
//! proposes `q = min(depth, budget)`. This module rebuilds, for one
//! cycle, the chained output curve `out(q)` leg by leg from the live
//! `PoolReserves` and maximises `out(q) − (1+β)·q` with
//! `arb_solver::sizing`:
//!
//! * all legs constant-product → closed-form Möbius optimum;
//! * any CLMM leg → golden-section on the f64 tick-traversal curve
//!   (`arb_math::clmm_math::*_ticks`, same math as the W-build);
//! * any DLMM leg → **fail closed** (`UNSIZABLE_DLMM`): the snapshot only
//!   carries the active bin (no per-bin liquidity), so its curve is a
//!   straight line and any "optimum" would be the same bang-bang guess.
//!
//! Precision note: these curves are the f64 models used by detection,
//! not the protocol-exact integer quotes (that is the B1/Task-B
//! `arb-quote-exact` work). Once exact quotes exist they plug in as a
//! new `LegCurve` variant; the optimiser does not change.

use crate::{EdgeInfo, PoolMathType, PoolReserves};
use arb_solver::sizing::{self, CpChain, Sized, SizingMethod};
use std::collections::HashMap;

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
        legs.push(leg_curve(pool, mint_in)?);
    }
    Ok(legs)
}

/// Optimal input size for the chained legs (input = first leg's mint,
/// normally SOL). `beta` = per-unit cost (flash-loan fee rate);
/// `q_max` = hard cap (flash budget).
pub fn size_legs(legs: &[LegCurve<'_>], beta: f64, q_max: f64) -> Sized {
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
}

/// B1 + B2 in one place.
///
/// Every solver input (MILP-selected **and** runner-ups) is re-sized on
/// its pool curves; candidates are then ordered by resized net PnL
/// (desc) and capped at `max_attempts`. The caller walks the list
/// through its gate stack, so a rejected argmax falls through to the
/// next candidate instead of ending the tick.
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
    for c in order {
        let expanded = crate::expand_synthetic_path(&c.path, edge_info);
        let legs = match cycle_curves(&expanded, mints, edge_info, &pool_of) {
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
        sized.push(arb_solver::SelectedCycle {
            id: c.id,
            quantity_sol: r.sized.q,
            pnl_net_sol: r.pnl_net,
            path: c.path.clone(),
        });
    }
    plan.attempts = sizing::rank_attempts(sized, |s| s.pnl_net_sol, max_attempts);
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
        let milp = vec![arb_solver::SelectedCycle { id: 0, quantity_sol: 10.0, pnl_net_sol: 0.1, path: vec![0, 1, 0] }];
        let cost = CostModel { beta: 0.0009, budget: 10.0, base_fee: 5e-6, tip_floor: 1e-5, tip_share: 0.5, min_profit: 0.0 };
        let plan = plan_attempts(&milp, &inputs, &mints, &ei, |a| pools.iter().find(|p| p.pool_address == a), &cost, 16);
        assert_eq!(plan.unsizable, vec![(0, "UNSIZABLE_DLMM")]);
        let ids: Vec<usize> = plan.attempts.iter().map(|c| c.id).collect();
        assert_eq!(ids, vec![2, 1], "ranked by resized net PnL");
        assert!(plan.attempts.iter().all(|c| c.quantity_sol > 0.0 && c.quantity_sol <= 10.0));
    }
}
