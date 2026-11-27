//! arb-solver — MILP portfolio selection via good_lp + HiGHS backend.
//!
//! Source: Formule math/highs_solver.rs (API good_lp correcte, auditée)
//!
//! F15: Objective max Σ[(α-β)·q - (γ+ε)·z]
//! F16: Constraints C1(budget), C2(big-M), C3(max simul), C8(latency)

pub mod sizing;

use good_lp::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

// ═══════════════════════════════════════════════════════
// Types
// ═══════════════════════════════════════════════════════

#[derive(Debug, Clone)]
pub struct CycleInput {
    pub id: usize,
    pub alpha: f64,      // gross profit rate (e^log_profit - 1)
    pub beta: f64,       // pool fees per swap
    pub gamma: f64,      // fixed costs (gas + jito tip)
    pub depth: f64,      // min liquidity of cycle (SOL)
    pub latency_ms: f64, // estimated execution latency
    pub path: Vec<u32>,  // node indices
}

#[derive(Debug)]
pub struct SolverResult {
    pub cycles: Vec<SelectedCycle>,
    pub status: String,
    pub time_ms: f64,
}

#[derive(Debug, Clone)]
pub struct SelectedCycle {
    pub id: usize,
    pub quantity_sol: f64,
    /// Gross cycle PnL in SOL (`out_last - repay_ceil(q, beta)` after curve
    /// resizing, or `(alpha - beta) * q` on the linear MILP model), BEFORE
    /// non-flash TX fees and dynamic Jito/BlockRazor tip.
    pub pnl_gross_sol: f64,
    pub pnl_net_sol: f64,
    pub path: Vec<u32>,
    /// [DEX-CPI] Per-leg input amounts in raw base units of each leg's
    /// input mint — `leg_amounts_raw[i]` is what swap `i` must pass as
    /// `amount_in`. `Some` only when every leg was quoted bit-exact
    /// (`SizingMethod::ExactInteger`); `None` for f64-sized cycles
    /// (their legs can't be pinned to raw units → compile fails closed).
    pub leg_amounts_raw: Option<Vec<u64>>,
}

// ═══════════════════════════════════════════════════════
// F15-F16: MILP Solver
// ═══════════════════════════════════════════════════════

/// Solve the cycle portfolio selection problem.
///
/// F15: max Σ_c [(α_c - β_c)·q_c - (γ_c + min_profit)·z_c]
/// F16: C1: Σq ≤ budget | C2: q ≤ depth·z | C3: Σz ≤ max_simul | C8: Σlat·z ≤ lat_budget
pub fn solve_mip(
    candidates: &[CycleInput],
    budget: f64,
    max_simul: usize,
    min_profit: f64,
    latency_budget: f64,
) -> SolverResult {
    solve_mip_with_gap(candidates, budget, max_simul, min_profit, latency_budget, 0.0)
}

/// [`solve_mip`] with an explicit HiGHS relative MIP optimality gap (`mip_rel_gap`).
///
/// Finite values `> 0.0` are forwarded to HiGHS via `set_option("mip_rel_gap", gap)`;
/// `<= 0.0` or non-finite values keep HiGHS's default tolerance.
pub fn solve_mip_with_gap(
    candidates: &[CycleInput],
    budget: f64,
    max_simul: usize,
    min_profit: f64,
    latency_budget: f64,
    mip_rel_gap: f64,
) -> SolverResult {
    if candidates.is_empty() {
        return SolverResult {
            cycles: vec![],
            status: "empty".into(),
            time_ms: 0.0,
        };
    }

    let t0 = Instant::now();
    let mut vars = ProblemVariables::new();

    // Decision variables: z_c (binary: active?), q_c (continuous: capital)
    let mut z_vars = Vec::with_capacity(candidates.len());
    let mut q_vars = Vec::with_capacity(candidates.len());

    for c in candidates {
        // [AUDIT #1] z must be *binary*, not continuous [0,1]. With a plain
        // LP relaxation the optimizer picks fractional z ≈ q/depth (≈1e-6 on
        // real pools) which (a) lets C3 Σz ≤ max_simul pass vacuously and
        // (b) makes the fixed cost (γ+min_profit)·z vanish from the objective
        // — selecting phantom cycles that were then dropped by the post-filter.
        let z_c = vars.add(variable().binary().name(format!("z_{}", c.id)));
        let net_rate = c.alpha - c.beta;
        let q_c = if net_rate > 0.0 {
            vars.add(
                variable()
                    .bounds(0.0..=c.depth.max(0.001))
                    .name(format!("q_{}", c.id)),
            )
        } else {
            vars.add(variable().bounds(0.0..=0.0).name(format!("q_{}", c.id)))
        };
        z_vars.push(z_c);
        q_vars.push(q_c);
    }

    // F15: Objective
    let mut obj = Expression::default();
    for (i, c) in candidates.iter().enumerate() {
        let net_rate = c.alpha - c.beta;
        obj += net_rate * q_vars[i] - (c.gamma + min_profit) * z_vars[i];
    }

    // Build model
    let mut problem = vars
        .maximise(&obj)
        // Explicit `highs` (not `default_solver`): when the minilp/microlp
        // feature is also enabled, good_lp's default_solver resolves to
        // microlp — an LP-only backend that cannot honor binary variables.
        .using(highs)
        // C1: Budget constraint
        .with(q_vars.iter().copied().sum::<Expression>().leq(budget))
        // C3: Max simultaneous cycles
        .with(z_vars.iter().copied().sum::<Expression>().leq(max_simul as f64))
        // C2: Big-M coupling (q_c ≤ depth_c · z_c)
        .with_all(candidates.iter().enumerate().map(|(i, c)| {
            (q_vars[i] - c.depth * z_vars[i]).leq(0.0)
        }))
        // C8: Latency budget (optional)
        .with(if latency_budget > 0.0 {
            constraint!(
                candidates
                    .iter()
                    .enumerate()
                    .map(|(i, c)| c.latency_ms * z_vars[i])
                    .sum::<Expression>()
                    <= latency_budget
            )
        } else {
            // Dummy always-true constraint
            constraint!(Expression::from(0.0) <= budget)
        });

    if mip_rel_gap.is_finite() && mip_rel_gap > 0.0 {
        problem = problem.set_option("mip_rel_gap", mip_rel_gap);
    }

    let solution = problem.solve();

    let time_ms = t0.elapsed().as_secs_f64() * 1000.0;

    match solution {
        Ok(sol) => {
            let mut cycles = Vec::new();
            let mut total_allocated = 0.0_f64;
            for (i, c) in candidates.iter().enumerate() {
                let z_val = sol.value(z_vars[i]);
                let q_val = sol.value(q_vars[i]);
                // [AUDIT #1] With HiGHS, z is a true binary variable: z_val is
                // 0 or 1 (± solver tolerance). The JX/M4 workaround — dropping
                // the z>0.5 criterion because minilp's LP relaxation produced
                // z ≈ q/depth ≈ 1e-6 — is no longer needed and would now be
                // wrong to rely on alone; require z≈1 explicitly.
                if z_val > 0.5 && q_val > 1e-6 {
                    let remaining = budget - total_allocated;
                    let q_optimal = q_val.min(c.depth).min(remaining).max(0.0);
                    if q_optimal < 1e-6 { continue; }
                    let gross = q_optimal * (c.alpha - c.beta);
                    let pnl = gross - c.gamma;
                    if pnl <= 0.0 { continue; } // Skip if not profitable after rounding
                    total_allocated += q_optimal;
                    cycles.push(SelectedCycle {
                        id: c.id,
                        quantity_sol: q_optimal,
                        pnl_gross_sol: gross,
                        pnl_net_sol: pnl,
                        path: c.path.clone(),
                        leg_amounts_raw: None, // filled later by plan_attempts_exact
                    });
                }
            }
            // [JX/M4 FIX 2026-04-26] Cap selection at max_simul cycles by PnL
            // descending. LP relaxation can return many cycles with small q,
            // each individually profitable; we only want the top N for
            // execution-budget reasons.
            cycles.sort_by(|a, b| {
                b.pnl_net_sol
                    .partial_cmp(&a.pnl_net_sol)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            cycles.truncate(max_simul);

            SolverResult {
                cycles,
                status: "optimal".into(),
                time_ms,
            }
        }
        Err(_) => SolverResult {
            cycles: vec![],
            status: "infeasible".into(),
            time_ms,
        },
    }
}

// ═══════════════════════════════════════════════════════
// P3.7: MILP timeout + tropical fallback
// ═══════════════════════════════════════════════════════

/// Drop-in replacement for `solve_mip` that enforces an absolute wall-clock
/// deadline. On timeout we fall back to a deterministic tropical top-1
/// selector so the caller always receives a usable result within budget.
///
/// `time_limit_ms` interpretation:
/// - `<= 0.0` or `>= 1_000_000.0` → no timeout, delegates to `solve_mip`.
/// - otherwise → run HiGHS in a worker thread and wait at most
///   `time_limit_ms` milliseconds before giving up and returning the
///   tropical fallback (status = `"timeout_fallback"`).
///
/// The worker thread keeps running in the background on timeout. HiGHS
/// has no cooperative stop in the version we ship, so a leaked worker
/// burns up to one core until it converges.
///
/// [AUDIT #7] That leak is now **bounded**: at most `MAX_INFLIGHT_MILP`
/// worker may be in flight at once. If a previous solve is still
/// running (its deadline already fired), the next call short-circuits
/// straight to `tropical_top1_fallback` with status
/// `"timeout_fallback_busy"` instead of stacking a second thread on top.
/// On the 200 ms brain tick, a perpetually-slow solve would otherwise
/// accumulate one burning core per tick until exhaustion.
pub const MAX_INFLIGHT_MILP: usize = 1;

static INFLIGHT_MILP: AtomicUsize = AtomicUsize::new(0);

pub fn solve_mip_with_timeout(
    candidates: &[CycleInput],
    budget: f64,
    max_simul: usize,
    min_profit: f64,
    latency_budget: f64,
    time_limit_ms: f64,
) -> SolverResult {
    solve_mip_with_timeout_and_gap(
        candidates,
        budget,
        max_simul,
        min_profit,
        latency_budget,
        time_limit_ms,
        0.0,
    )
}

/// [`solve_mip_with_timeout`] forwarding `config.solver.mip_rel_gap` to HiGHS.
pub fn solve_mip_with_timeout_and_gap(
    candidates: &[CycleInput],
    budget: f64,
    max_simul: usize,
    min_profit: f64,
    latency_budget: f64,
    time_limit_ms: f64,
    mip_rel_gap: f64,
) -> SolverResult {
    solve_mip_with_timeout_inner(
        candidates,
        budget,
        max_simul,
        min_profit,
        latency_budget,
        time_limit_ms,
        mip_rel_gap,
        &INFLIGHT_MILP,
    )
}

#[allow(clippy::too_many_arguments)]
fn solve_mip_with_timeout_inner(
    candidates: &[CycleInput],
    budget: f64,
    max_simul: usize,
    min_profit: f64,
    latency_budget: f64,
    time_limit_ms: f64,
    mip_rel_gap: f64,
    // 'static: the worker thread captures the reference for its full
    // (possibly past-timeout) lifetime.
    inflight: &'static AtomicUsize,
) -> SolverResult {
    // Degenerate / disabled — skip the thread overhead entirely.
    if time_limit_ms <= 0.0 || time_limit_ms >= 1_000_000.0 {
        return solve_mip_with_gap(
            candidates,
            budget,
            max_simul,
            min_profit,
            latency_budget,
            mip_rel_gap,
        );
    }
    if candidates.is_empty() {
        return SolverResult {
            cycles: vec![],
            status: "empty".into(),
            time_ms: 0.0,
        };
    }

    let t0 = Instant::now();

    // AUDIT #7: refuse to stack another worker while one is still busy.
    // Single fetch_update so concurrent callers cannot slip past the bound.
    if inflight
        .try_update(Ordering::AcqRel, Ordering::Acquire, |n| {
            (n < MAX_INFLIGHT_MILP).then_some(n + 1)
        })
        .is_err()
    {
        let mut fb = tropical_top1_fallback(candidates, budget, min_profit);
        fb.status = "timeout_fallback_busy".into();
        fb.time_ms = t0.elapsed().as_secs_f64() * 1000.0;
        return fb;
    }

    let (tx, rx) = mpsc::channel();
    let candidates_owned = candidates.to_vec();

    // RAII guard: decrements the counter even if `solve_mip` panics and
    // unwinds the worker — the slot is never leaked permanently.
    struct InflightGuard(&'static AtomicUsize);
    impl Drop for InflightGuard {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::AcqRel);
        }
    }

    let spawned = thread::Builder::new()
        .name("arb-solver-milp".into())
        .spawn(move || {
            let guard = InflightGuard(inflight);
            let result = solve_mip_with_gap(
                &candidates_owned,
                budget,
                max_simul,
                min_profit,
                latency_budget,
                mip_rel_gap,
            );
            // Release the slot before signalling completion so a caller
            // woken by `rx` already observes the freed slot. On panic the
            // guard still drops during unwind — no leak either way.
            drop(guard);
            let _ = tx.send(result);
        });

    let rx = match spawned {
        Ok(_) => rx,
        Err(_) => {
            // Spawn failed (resource exhaustion): restore the slot and
            // degrade to the deterministic fallback instead of panicking.
            inflight.fetch_sub(1, Ordering::AcqRel);
            let mut fb = tropical_top1_fallback(candidates, budget, min_profit);
            fb.status = "timeout_fallback_spawn_err".into();
            fb.time_ms = t0.elapsed().as_secs_f64() * 1000.0;
            return fb;
        }
    };

    // Convert ms → Duration safely (saturate negatives to 0 although we
    // already checked above).
    let deadline_us = (time_limit_ms.max(0.0) * 1000.0).round() as u64;
    match rx.recv_timeout(Duration::from_micros(deadline_us)) {
        Ok(result) => result,
        Err(_) => {
            let mut fb = tropical_top1_fallback(candidates, budget, min_profit);
            // We measure our own time_ms here since the worker is still
            // running and will never update the original metric.
            fb.time_ms = t0.elapsed().as_secs_f64() * 1000.0;
            fb
        }
    }
}

/// Deterministic single-cycle fallback used when the MILP blows its
/// time budget. We rank each candidate by the tropical estimate of its
/// full-depth net profit and pick the single best one.
///
/// Formally: `pnl_est(c) = (α_c - β_c) · min(depth_c, budget) - (γ_c + min_profit)`
/// and we return `argmax_c pnl_est(c)` if positive, else an empty selection.
///
/// This intentionally respects C1 (budget) and C2 (depth cap) but ignores
/// C3 (max_simul) and C8 (latency): by construction we return at most one
/// cycle, which satisfies C3 for `max_simul >= 1` and leaves latency
/// bandwidth for at most one execution, which is what we want in a
/// "degraded / don't miss this slot" scenario.
pub fn tropical_top1_fallback(
    candidates: &[CycleInput],
    budget: f64,
    min_profit: f64,
) -> SolverResult {
    if candidates.is_empty() || budget <= 0.0 {
        return SolverResult {
            cycles: vec![],
            status: "timeout_fallback_empty".into(),
            time_ms: 0.0,
        };
    }

    let mut best: Option<(usize, f64, f64, f64)> = None; // (idx, pnl, gross, q)
    for (i, c) in candidates.iter().enumerate() {
        let net_rate = c.alpha - c.beta;
        if net_rate <= 0.0 {
            continue;
        }
        let q = c.depth.min(budget);
        if q <= 0.0 {
            continue;
        }
        let gross = net_rate * q;
        let pnl = gross - (c.gamma + min_profit);
        if pnl <= 0.0 {
            continue;
        }
        match best {
            None => best = Some((i, pnl, gross, q)),
            Some((_, best_pnl, _, _)) if pnl > best_pnl => best = Some((i, pnl, gross, q)),
            _ => {}
        }
    }

    match best {
        Some((i, pnl, gross, q)) => {
            let c = &candidates[i];
            SolverResult {
                cycles: vec![SelectedCycle {
                    id: c.id,
                    quantity_sol: q,
                    pnl_gross_sol: gross,
                    pnl_net_sol: pnl,
                    path: c.path.clone(),
                    leg_amounts_raw: None,
                }],
                status: "timeout_fallback".into(),
                time_ms: 0.0,
            }
        }
        None => SolverResult {
            cycles: vec![],
            status: "timeout_fallback_nothing_profitable".into(),
            time_ms: 0.0,
        },
    }
}

// ═══════════════════════════════════════════════════════
// Tests
// ═══════════════════════════════════════════════════════

#[cfg(test)]
mod tests {
    use super::*;

    fn make_candidate(id: usize, alpha: f64, depth: f64) -> CycleInput {
        CycleInput {
            id,
            alpha,
            beta: 0.003,
            gamma: 0.002,
            depth,
            latency_ms: 1.0,
            path: vec![0, 1, 2, 0],
        }
    }

    #[test]
    fn test_empty_candidates() {
        let result = solve_mip(&[], 10.0, 3, 0.0001, 5.0);
        assert!(result.cycles.is_empty());
        assert_eq!(result.status, "empty");
    }

    #[test]
    fn test_single_profitable_cycle() {
        let candidates = vec![make_candidate(0, 0.05, 5.0)]; // 5% profit, 5 SOL depth
        let result = solve_mip(&candidates, 10.0, 3, 0.0001, 10.0);
        assert_eq!(result.status, "optimal");
        assert_eq!(result.cycles.len(), 1);
        assert!(result.cycles[0].quantity_sol > 0.0);
        assert!(result.cycles[0].pnl_gross_sol > result.cycles[0].pnl_net_sol);
        assert!(
            (result.cycles[0].pnl_gross_sol - result.cycles[0].quantity_sol * (0.05 - 0.003)).abs()
                < 1e-9
        );
        assert!(
            (result.cycles[0].pnl_net_sol - (result.cycles[0].pnl_gross_sol - 0.002)).abs() < 1e-9
        );

        let fb = tropical_top1_fallback(&candidates, 10.0, 0.0001);
        assert_eq!(fb.cycles.len(), 1);
        assert!((fb.cycles[0].pnl_gross_sol - 5.0 * (0.05 - 0.003)).abs() < 1e-9);
        assert!((fb.cycles[0].pnl_net_sol - (fb.cycles[0].pnl_gross_sol - 0.0021)).abs() < 1e-9);
    }

    #[test]
    fn test_budget_constraint() {
        // Two cycles each needing 8 SOL, but budget = 10
        let candidates = vec![
            make_candidate(0, 0.05, 8.0),
            make_candidate(1, 0.04, 8.0),
        ];
        let result = solve_mip(&candidates, 10.0, 5, 0.0001, 20.0);
        let total_q: f64 = result.cycles.iter().map(|c| c.quantity_sol).sum();
        assert!(
            total_q <= 10.01,
            "C1: total capital {} should be ≤ budget 10",
            total_q
        );
    }

    #[test]
    fn test_max_simul_constraint() {
        let candidates: Vec<_> = (0..5)
            .map(|i| make_candidate(i, 0.05, 2.0))
            .collect();
        let result = solve_mip(&candidates, 100.0, 2, 0.0001, 50.0);
        assert!(
            result.cycles.len() <= 2,
            "C3: should select at most 2 cycles, got {}",
            result.cycles.len()
        );
    }

    #[test]
    fn test_unprofitable_rejected() {
        // alpha < beta → net_rate < 0 → should not be selected
        let candidates = vec![CycleInput {
            id: 0,
            alpha: 0.001, // 0.1% profit
            beta: 0.009,  // 0.9% fees → net negative
            gamma: 0.002,
            depth: 10.0,
            latency_ms: 1.0,
            path: vec![0, 1, 2, 0],
        }];
        let result = solve_mip(&candidates, 10.0, 3, 0.0001, 10.0);
        assert!(
            result.cycles.is_empty(),
            "Unprofitable cycle should be rejected"
        );
    }

    #[test]
    fn test_selects_best_roi() {
        let candidates = vec![
            make_candidate(0, 0.02, 5.0), // 2% profit
            make_candidate(1, 0.08, 5.0), // 8% profit
        ];
        let result = solve_mip(&candidates, 5.0, 1, 0.0001, 10.0);
        assert_eq!(result.cycles.len(), 1);
        assert_eq!(result.cycles[0].id, 1, "Should select the 8% cycle");
    }

    #[test]
    fn test_jx_m4_huge_depth_relative_to_budget() {
        // [JX/M4 REGRESSION 2026-04-26] Reproduce the live failure observed
        // on Frankfurt localnet: pools have depth ≈ 6.77e6 SOL while the
        // arbitrage budget is only 10 SOL. Before the fix, LP relaxation
        // returned z ≈ q/depth ≈ 1.5e-6 < 0.5 → all cycles silently
        // dropped despite expected_pnl=+9.69 SOL. After the fix the cycle
        // must be selected.
        let candidates = vec![CycleInput {
            id: 42,
            alpha: 1.0,        // capped (HOTFIX v2 in pipeline.rs)
            beta: 0.0309,      // 3 swaps × 0.003 + 9 bps Kamino + ε
            gamma: 0.00405,    // base_tx + estimated_tip
            depth: 6.774_577e6, // observed live, 6.77M SOL pool reserves
            latency_ms: 1.2,
            path: vec![0, 1, 2, 0],
        }];
        let result = solve_mip(&candidates, 10.0, 5, 0.0001, 10.0);
        assert_eq!(result.status, "optimal");
        assert_eq!(
            result.cycles.len(),
            1,
            "JX/M4 fix must select the cycle even with depth >> budget"
        );
        let sel = &result.cycles[0];
        assert!(
            sel.quantity_sol > 9.0 && sel.quantity_sol <= 10.0,
            "q_optimal should be near budget (10 SOL), got {}",
            sel.quantity_sol
        );
        assert!(
            sel.pnl_net_sol > 9.0,
            "pnl_net should be ≈ 9.69 SOL, got {}",
            sel.pnl_net_sol
        );
    }

    #[test]
    fn test_milp_binary_z_counts_fixed_costs() {
        // [AUDIT #1] True-MILP regression: with continuous z (LP relaxation),
        // splitting the budget across two identical cycles ignores the fixed
        // cost (gamma + min_profit) being paid twice — LP returns both.
        // A real MIP sees that one cycle at full depth beats two halves.
        //
        // alpha=0.023, beta=0.003 → net 0.02; gamma=0.5; depth=100; budget=100.
        // LP: q=50+50, pnl each = 50*0.02-0.5 = 0.5 > 0 → selects 2 cycles.
        // MIP: z∈{0,1} → 1 cycle at q=100 → obj = 0.02*100-0.5 = 1.5
        //      vs 2 cycles → 0.02*100-1.0 = 1.0 → selects exactly 1.
        let mk = |id: usize| CycleInput {
            id,
            alpha: 0.023,
            beta: 0.003,
            gamma: 0.5,
            depth: 100.0,
            latency_ms: 1.0,
            path: vec![0, 1, 2, 0],
        };
        let candidates = vec![mk(0), mk(1)];
        let result = solve_mip(&candidates, 100.0, 5, 0.0, 10.0);
        assert_eq!(result.status, "optimal");
        assert_eq!(
            result.cycles.len(),
            1,
            "MILP must pay the fixed cost once: LP selects 2, MIP selects 1"
        );
        assert!(
            result.cycles[0].quantity_sol > 90.0,
            "the single selected cycle should be filled to ~budget, got {}",
            result.cycles[0].quantity_sol
        );
    }

    #[test]
    fn test_depth_limits_quantity() {
        // depth = 2.0, budget = 100 → q should be ≤ 2.0
        let candidates = vec![make_candidate(0, 0.05, 2.0)];
        let result = solve_mip(&candidates, 100.0, 3, 0.0001, 10.0);
        assert!(
            result.cycles[0].quantity_sol <= 2.01,
            "C2: q should be ≤ depth 2.0, got {}",
            result.cycles[0].quantity_sol
        );
    }

    #[test]
    fn test_c8_latency_budget_can_silently_zero_all_selections() {
        // LIVE REGRESSION (2026-11-02): every config TOML shipped
        // `latency_budget_ms=5.0` while pipeline.rs stamps each candidate
        // `latency_ms >= 80` (80 + 10/leg). C8 (Σ lat·z ≤ budget) then
        // forced every z to 0 and HiGHS returned the all-zero solution as
        // "optimal" — the bot streamed for hours selecting nothing despite
        // expected_pnl up to +1.8 SOL.
        //
        // This test pins both sides of the contract so config and code
        // cannot silently drift apart again:
        //   - budget < min candidate latency → empty "optimal" result
        //   - slot-scale budget (400 ms) → the same candidate is selected.
        let mut c = make_candidate(0, 0.05, 5.0);
        c.latency_ms = 80.0; // pipeline.rs floor: 80 + 10ms per extra leg
        let candidates = vec![c];

        let starved = solve_mip(&candidates, 10.0, 5, 0.0001, 5.0);
        assert_eq!(starved.status, "optimal");
        assert!(
            starved.cycles.is_empty(),
            "C8 must exclude a candidate whose latency (80ms) exceeds the 5ms budget"
        );

        let ok = solve_mip(&candidates, 10.0, 5, 0.0001, 400.0);
        assert_eq!(
            ok.cycles.len(),
            1,
            "400ms (~1 Solana slot) must admit the 80ms cycle"
        );
    }

    // ─── P3.7: MILP timeout + tropical fallback ──────────────────────

    #[test]
    fn test_p37_fallback_tropical_top1_picks_best_roi() {
        // (alpha-beta)=0.077 vs 0.047 vs 0.017 — best = id 1
        let candidates = vec![
            make_candidate(0, 0.02, 5.0),
            make_candidate(1, 0.08, 5.0),
            make_candidate(2, 0.05, 5.0),
        ];
        let result = tropical_top1_fallback(&candidates, 10.0, 0.0001);
        assert_eq!(result.cycles.len(), 1);
        assert_eq!(result.cycles[0].id, 1, "expected cycle 1 (α=0.08)");
        assert_eq!(result.status, "timeout_fallback");
    }

    #[test]
    fn test_p37_fallback_rejects_all_unprofitable() {
        let candidates = vec![CycleInput {
            id: 0,
            alpha: 0.001,
            beta: 0.009,
            gamma: 0.002,
            depth: 10.0,
            latency_ms: 1.0,
            path: vec![0, 1, 0],
        }];
        let result = tropical_top1_fallback(&candidates, 10.0, 0.0001);
        assert!(result.cycles.is_empty());
        assert_eq!(result.status, "timeout_fallback_nothing_profitable");
    }

    #[test]
    fn test_p37_no_timeout_delegates_to_solve_mip() {
        // With time_limit_ms = 0 we bypass the thread and just call solve_mip.
        let candidates = vec![make_candidate(0, 0.05, 5.0)];
        let with = solve_mip_with_timeout(&candidates, 10.0, 3, 0.0001, 10.0, 0.0);
        let without = solve_mip(&candidates, 10.0, 3, 0.0001, 10.0);
        assert_eq!(with.status, without.status);
        assert_eq!(with.cycles.len(), without.cycles.len());
    }

    #[test]
    fn test_inflight_bound_short_circuits_to_fallback() {
        // AUDIT #7: while one MILP worker is still busy (counter = 1),
        // the next call must short-circuit to the deterministic fallback
        // *without* spawning a second thread — the leaked-worker CPU burn
        // is bounded at MAX_INFLIGHT_MILP cores.
        static BUSY: AtomicUsize = AtomicUsize::new(1);
        let candidates = vec![
            make_candidate(0, 0.08, 5.0),
            make_candidate(1, 0.05, 5.0),
        ];
        let r = solve_mip_with_timeout_inner(
            &candidates, 10.0, 3, 0.0001, 10.0, 50.0, 0.0, &BUSY,
        );
        assert_eq!(r.status, "timeout_fallback_busy");
        // Counter untouched — no worker was spawned on top.
        assert_eq!(BUSY.load(Ordering::Relaxed), 1);
        // Fallback still picks the best candidate (deterministic top-1).
        assert_eq!(r.cycles.len(), 1);
        assert_eq!(r.cycles[0].id, 0);
    }

    #[test]
    fn test_inflight_slot_released_after_solve() {
        // AUDIT #7: once a worker finishes, the slot is freed so the next
        // call can spawn again — the bound throttles concurrency, it does
        // not permanently disable the solver.
        static FREE: AtomicUsize = AtomicUsize::new(0);
        let candidates = vec![make_candidate(0, 0.05, 5.0)];
        let r = solve_mip_with_timeout_inner(
            &candidates, 10.0, 3, 0.0001, 10.0, 5_000.0, 0.0, &FREE,
        );
        assert_eq!(r.status, "optimal");
        assert_eq!(
            FREE.load(Ordering::Relaxed),
            0,
            "worker must release its slot after completing"
        );
        // And a second call works normally.
        let r2 = solve_mip_with_timeout_inner(
            &candidates, 10.0, 3, 0.0001, 10.0, 5_000.0, 0.0, &FREE,
        );
        assert_eq!(r2.status, "optimal");
    }

    #[test]
    fn test_p37_generous_timeout_returns_milp_result() {
        // [AUDIT #1 recalibrated] 2 s is generous for HiGHS MIP on a
        // contended host: measured ~350 ms/call in a debug build under
        // CPU saturation (minilp needed ~1 ms, so the old 50 ms budget
        // was calibrated for the LP backend). In release on the prod
        // box HiGHS solves these in single-digit ms. The point of the
        // test is that a generous budget returns "optimal", not the
        // fallback — 2 s keeps that property with huge headroom.
        let candidates = vec![
            make_candidate(0, 0.02, 5.0),
            make_candidate(1, 0.08, 5.0),
            make_candidate(2, 0.05, 5.0),
        ];
        // Own counter: the global INFLIGHT_MILP is shared across parallel
        // tests and would make this race on another test's worker.
        static GEN: AtomicUsize = AtomicUsize::new(0);
        let result = solve_mip_with_timeout_inner(
            &candidates, 10.0, 3, 0.0001, 10.0, 2000.0, 0.0, &GEN,
        );
        assert_eq!(result.status, "optimal");
        assert!(!result.cycles.is_empty());
    }

    #[test]
    fn test_p37_tight_timeout_falls_back_gracefully() {
        // 1 µs (= 0.001 ms) is far below any possible solve time — we MUST
        // hit the fallback branch and still receive a usable cycle.
        let candidates = vec![
            make_candidate(0, 0.08, 5.0),
            make_candidate(1, 0.05, 5.0),
        ];
        static TIGHT: AtomicUsize = AtomicUsize::new(0);
        let result = solve_mip_with_timeout_inner(
            &candidates, 10.0, 3, 0.0001, 10.0, 0.001, 0.0, &TIGHT,
        );
        // Accept either "timeout_fallback" (expected) OR "optimal" if the
        // race is extremely unlucky on a very fast host; both are valid.
        assert!(
            result.status == "timeout_fallback" || result.status == "optimal",
            "unexpected status: {}",
            result.status
        );
        // time_ms must be small (we capped at ~0.001 ms wait, but add slack
        // for thread spawn/join noise — must be well below 10 ms).
        assert!(
            result.time_ms < 10.0,
            "fallback took {} ms, expected <10",
            result.time_ms
        );
    }

    #[test]
    fn test_solve_mip_with_gap_valid_and_non_positive_ignored() {
        let candidates = vec![
            make_candidate(0, 0.02, 5.0),
            make_candidate(1, 0.08, 5.0),
        ];
        for gap in [0.01_f64, 0.0, -0.05, f64::NAN, f64::INFINITY] {
            let res = solve_mip_with_gap(&candidates, 5.0, 1, 0.0001, 10.0, gap);
            assert_eq!(res.status, "optimal", "gap={gap:?}");
            assert_eq!(res.cycles.len(), 1, "gap={gap:?}");
            assert_eq!(res.cycles[0].id, 1, "gap={gap:?}");
        }
        static GAP_TEST: AtomicUsize = AtomicUsize::new(0);
        let timed = solve_mip_with_timeout_inner(
            &candidates, 5.0, 1, 0.0001, 10.0, 2000.0, 0.01, &GAP_TEST,
        );
        assert_eq!(timed.status, "optimal");
        assert_eq!(timed.cycles.len(), 1);
        assert_eq!(timed.cycles[0].id, 1);
    }
}
