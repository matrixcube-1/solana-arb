//! arb-solver — MILP portfolio selection via good_lp + HiGHS backend.
//!
//! Source: Formule math/highs_solver.rs (API good_lp correcte, auditée)
//!
//! F15: Objective max Σ[(α-β)·q - (γ+ε)·z]
//! F16: Constraints C1(budget), C2(big-M), C3(max simul), C8(latency)

use good_lp::*;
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
    pub pnl_net_sol: f64,
    pub path: Vec<u32>,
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
        let z_c = vars.add(variable().bounds(0.0..=1.0).name(format!("z_{}", c.id)));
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
    let solution = vars
        .maximise(&obj)
        .using(default_solver)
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
        })
        .solve();

    let time_ms = t0.elapsed().as_secs_f64() * 1000.0;

    match solution {
        Ok(sol) => {
            let mut cycles = Vec::new();
            let mut total_allocated = 0.0_f64;
            for (i, c) in candidates.iter().enumerate() {
                let _z_val = sol.value(z_vars[i]);
                let q_val = sol.value(q_vars[i]);
                // [JX/M4 FIX 2026-04-26] Drop `z_val > 0.5` rounding criterion.
                // good_lp's default_solver does NOT enforce binary z (M1 comment
                // confirms "minilp gives continuous [0,1]"). With the C2 coupling
                // q ≤ depth·z and depth >> budget (real pools have 1e3-1e6 SOL
                // depth, budget is 10 SOL), the LP optimum has q ≈ budget but
                // z = q/depth ≈ 1e-6 — far below the 0.5 threshold. The previous
                // post-filter rejected ALL cycles whenever pool depth exceeded
                // ~2× budget, observed live 2026-04-26 (`cycles_selected=0`
                // despite expected_pnl=+9.69 SOL on Frankfurt localnet).
                // The downstream `q_optimal < 1e-6` and `pnl <= 0.0` checks are
                // sufficient to filter out non-selected cycles. Constraint C3
                // (Σz ≤ max_simul) is enforced by the LP itself, not by this
                // post-filter.
                if q_val > 1e-6 {
                    let remaining = budget - total_allocated;
                    let q_optimal = q_val.min(c.depth).min(remaining).max(0.0);
                    if q_optimal < 1e-6 { continue; }
                    let pnl = q_optimal * (c.alpha - c.beta) - c.gamma;
                    if pnl <= 0.0 { continue; } // Skip if not profitable after rounding
                    total_allocated += q_optimal;
                    cycles.push(SelectedCycle {
                        id: c.id,
                        quantity_sol: q_optimal,
                        pnl_net_sol: pnl,
                        path: c.path.clone(),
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
/// has no cooperative stop in the version we ship, so the wasted CPU
/// tops out at one core for O(50 ms) before good_lp drops the solution.
/// On an `isolcpus=1` box this is absorbed by CPU 0.
pub fn solve_mip_with_timeout(
    candidates: &[CycleInput],
    budget: f64,
    max_simul: usize,
    min_profit: f64,
    latency_budget: f64,
    time_limit_ms: f64,
) -> SolverResult {
    // Degenerate / disabled — skip the thread overhead entirely.
    if time_limit_ms <= 0.0 || time_limit_ms >= 1_000_000.0 {
        return solve_mip(candidates, budget, max_simul, min_profit, latency_budget);
    }
    if candidates.is_empty() {
        return SolverResult {
            cycles: vec![],
            status: "empty".into(),
            time_ms: 0.0,
        };
    }

    let t0 = Instant::now();
    let (tx, rx) = mpsc::channel();
    let candidates_owned = candidates.to_vec();

    thread::Builder::new()
        .name("arb-solver-milp".into())
        .spawn(move || {
            let result = solve_mip(
                &candidates_owned,
                budget,
                max_simul,
                min_profit,
                latency_budget,
            );
            let _ = tx.send(result);
        })
        .expect("failed to spawn MILP worker thread");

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

    let mut best: Option<(usize, f64, f64)> = None; // (idx, pnl, q)
    for (i, c) in candidates.iter().enumerate() {
        let net_rate = c.alpha - c.beta;
        if net_rate <= 0.0 {
            continue;
        }
        let q = c.depth.min(budget);
        if q <= 0.0 {
            continue;
        }
        let pnl = net_rate * q - (c.gamma + min_profit);
        if pnl <= 0.0 {
            continue;
        }
        match best {
            None => best = Some((i, pnl, q)),
            Some((_, best_pnl, _)) if pnl > best_pnl => best = Some((i, pnl, q)),
            _ => {}
        }
    }

    match best {
        Some((i, pnl, q)) => {
            let c = &candidates[i];
            SolverResult {
                cycles: vec![SelectedCycle {
                    id: c.id,
                    quantity_sol: q,
                    pnl_net_sol: pnl,
                    path: c.path.clone(),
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
        assert!(result.cycles[0].pnl_net_sol > 0.0);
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
    fn test_p37_generous_timeout_returns_milp_result() {
        // 50 ms is >> than HiGHS needs for 3 candidates → we must get the
        // full MILP answer, not the fallback.
        let candidates = vec![
            make_candidate(0, 0.02, 5.0),
            make_candidate(1, 0.08, 5.0),
            make_candidate(2, 0.05, 5.0),
        ];
        let result = solve_mip_with_timeout(&candidates, 10.0, 3, 0.0001, 10.0, 50.0);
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
        let result = solve_mip_with_timeout(&candidates, 10.0, 3, 0.0001, 10.0, 0.001);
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
}
