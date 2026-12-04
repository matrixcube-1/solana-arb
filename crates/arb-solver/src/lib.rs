//! arb-solver — Zero-allocation HFT HiGHS C-API solver & 0-1 Set-Packing Portfolio selector.
//!
//! Architecture:
//! 1. `solve_mip*`: Linear MILP (`F15`: `max Σ[(α-β)·q - (γ+ε)·z]` under `C1` budget,
//!    tightened `C2` `q ≤ min(depth, budget)·z`, `C3` `Σz ≤ max_simul`, `C8` `Σlat·z ≤ lat_budget`)
//!    executed directly on a persistent `thread_local!` `HighsEngine` (`threads = 1`,
//!    `parallel = "off"`, `0` OS thread spawns, `0` `good_lp` `HashMap`/`String` churn).
//! 2. `select_portfolio_01`: Post-concave-sizing Pure `0-1` Set-Packing / Multi-Knapsack
//!    portfolio optimizer over exact resized candidates `(q_c*, Π_net_c*)` enforcing true
//!    pool-disjointness cliques (`Σ_{c ∋ p} z_c ≤ 1`), exact capital budget (`Σ q_c* z_c ≤ B`),
//!    cardinality (`Σ z_c ≤ K_max`), and marginal latency (`Σ Δℓ_c z_c ≤ L_rem`), with an
//!    `O(M)` exact short-circuit when `K_max == 1` or top-`K_max` is conflict-free.

#[cfg(not(any(feature = "highs", feature = "minilp")))]
compile_error!("arb-solver requires either feature `highs` or `minilp`");

#[cfg(feature = "highs")]
mod highs_ffi;
pub mod sizing;

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

// ═══════════════════════════════════════════════════════
// Types
// ═══════════════════════════════════════════════════════

#[derive(Debug, Clone)]
pub struct CycleInput {
    pub id: usize,
    pub alpha: f64,      // gross profit rate (e^log_profit - 1, or tip-linearized alpha_o)
    pub beta: f64,       // flashloan fee rate
    pub gamma: f64,      // fixed non-flash costs (SOL)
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
    /// (`SizingMethod::ExactInteger`); `None` for f64-sized cycles.
    pub leg_amounts_raw: Option<Vec<u64>>,
    /// [MULTI-POOL FALLBACK] Exact per-leg pool addresses selected during
    /// sizing when a runner-up pool on `(u, v)` replaced the spot top-1 edge.
    pub leg_pools: Option<Vec<String>>,
}

/// Candidate input for post-sizing pure `0-1` set-packing portfolio selection.
#[derive(Debug, Clone)]
pub struct PortfolioCandidate {
    /// Position of this candidate in the caller's `sized` slice.
    pub index: usize,
    /// Stable `CycleInput.id` used for deterministic tie-breaking.
    pub id: usize,
    /// Exact concave-optimal borrow size `q_c*` (SOL).
    pub q_sol: f64,
    /// Exact post-curve, post-cost net profit `Π_c*` (SOL).
    pub pnl_net_sol: f64,
    /// Cycle execution latency estimate from `CycleInput.latency_ms`.
    pub latency_ms: f64,
    /// Deduplicated pool addresses touched by this cycle (including split synthetic legs).
    pub pools: Vec<String>,
}

/// Result of `select_portfolio_01`.
#[derive(Debug, Clone)]
pub struct PortfolioSelection {
    /// Selected `PortfolioCandidate.index` values ordered by `pnl_net_sol` descending.
    pub selected_indices: Vec<usize>,
    /// Sum of `pnl_net_sol` across `selected_indices`.
    pub total_pnl_sol: f64,
    /// `"fast_path_optimal"`, `"highs_01_optimal"`, `"greedy_timeout_fallback"`, or `"empty"`.
    pub status: &'static str,
    pub time_ms: f64,
}

// ═══════════════════════════════════════════════════════
// F15-F16: MILP Solver (Zero-Alloc Direct HiGHS FFI)
// ═══════════════════════════════════════════════════════

/// Per-thread reentrancy cap preventing overlapping solves on a thread's `HighsEngine` (`AUDIT #7`).
pub const MAX_INFLIGHT_MILP: usize = 1;

thread_local! {
    static THREAD_INFLIGHT_MILP: AtomicUsize = const { AtomicUsize::new(0) };
}

/// Solve the cycle portfolio selection problem (`F15-F16`).
pub fn solve_mip(
    candidates: &[CycleInput],
    budget: f64,
    max_simul: usize,
    min_profit: f64,
    latency_budget: f64,
) -> SolverResult {
    solve_mip_with_gap(candidates, budget, max_simul, min_profit, latency_budget, -1.0)
}

/// [`solve_mip`] with an explicit HiGHS relative MIP optimality gap (`mip_rel_gap`).
pub fn solve_mip_with_gap(
    candidates: &[CycleInput],
    budget: f64,
    max_simul: usize,
    min_profit: f64,
    latency_budget: f64,
    mip_rel_gap: f64,
) -> SolverResult {
    solve_mip_core(
        candidates,
        budget,
        max_simul,
        min_profit,
        latency_budget,
        None,
        mip_rel_gap,
    )
}

/// [`solve_mip`] enforcing a wall-clock deadline (`time_limit_ms`) via HiGHS's
/// native timer + cooperative `kCallbackMipInterrupt` callback (zero OS thread spawn).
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
        -1.0,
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
    THREAD_INFLIGHT_MILP.with(|inflight| {
        solve_mip_with_timeout_inner(
            candidates,
            budget,
            max_simul,
            min_profit,
            latency_budget,
            time_limit_ms,
            mip_rel_gap,
            inflight,
        )
    })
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
    inflight: &AtomicUsize,
) -> SolverResult {
    if !time_limit_ms.is_finite() || time_limit_ms <= 0.0 || time_limit_ms >= 1_000_000.0 {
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

    struct InflightGuard<'a>(&'a AtomicUsize);
    impl Drop for InflightGuard<'_> {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::AcqRel);
        }
    }
    let _guard = InflightGuard(inflight);

    let res = solve_mip_core(
        candidates,
        budget,
        max_simul,
        min_profit,
        latency_budget,
        Some((time_limit_ms, t0)),
        mip_rel_gap,
    );

    if res.status == "timeout" {
        let mut fb = tropical_top1_fallback(candidates, budget, min_profit);
        fb.time_ms = t0.elapsed().as_secs_f64() * 1000.0;
        return fb;
    }
    res
}

#[cfg(feature = "highs")]
#[allow(clippy::too_many_arguments)]
fn try_dantzig_bnb_mip(
    candidates: &[CycleInput],
    active_indices: &[usize],
    budget: f64,
    max_simul: usize,
    eff_min_profit: f64,
    latency_budget: f64,
    deadline_spec: Option<(f64, Instant)>,
    node_cap: usize,
    t0: Instant,
) -> Option<SolverResult> {
    let m = active_indices.len();
    let has_lat = latency_budget > 0.0;

    let mut sorted = active_indices.to_vec();
    sorted.sort_by(|&a, &b| {
        let ra = candidates[a].alpha - candidates[a].beta;
        let rb = candidates[b].alpha - candidates[b].beta;
        rb.partial_cmp(&ra)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| candidates[a].id.cmp(&candidates[b].id))
    });

    let mut rates = Vec::with_capacity(m);
    let mut fixed = Vec::with_capacity(m);
    let mut depths = Vec::with_capacity(m);
    let mut lats = Vec::with_capacity(m);
    for &idx in &sorted {
        let c = &candidates[idx];
        rates.push(c.alpha - c.beta);
        fixed.push(c.gamma + eff_min_profit);
        depths.push(c.depth.min(budget));
        lats.push(c.latency_ms);
    }

    let mut best_obj = 0.0_f64;
    let mut best_picks: Vec<(usize, f64)> = Vec::with_capacity(max_simul);
    let mut cur_picks: Vec<(usize, f64)> = Vec::with_capacity(max_simul);
    let mut nodes: usize = 0;
    let mut cap_exceeded = false;
    let mut timed_out = false;

    #[allow(clippy::too_many_arguments)]
    fn dfs_mip(
        pos: usize,
        m: usize,
        rates: &[f64],
        fixed: &[f64],
        depths: &[f64],
        lats: &[f64],
        has_lat: bool,
        rem_k: usize,
        rem_b: f64,
        rem_l: f64,
        cur_obj: f64,
        deadline_spec: Option<(f64, Instant)>,
        node_cap: usize,
        nodes: &mut usize,
        cur_picks: &mut Vec<(usize, f64)>,
        best_picks: &mut Vec<(usize, f64)>,
        best_obj: &mut f64,
        cap_exceeded: &mut bool,
        timed_out: &mut bool,
    ) {
        if *cap_exceeded || *timed_out {
            return;
        }
        *nodes += 1;
        if *nodes > node_cap {
            *cap_exceeded = true;
            return;
        }
        if (*nodes & 63) == 0 {
            if let Some((ms, start)) = deadline_spec {
                if start.elapsed().as_secs_f64() * 1_000.0 >= ms {
                    *timed_out = true;
                    return;
                }
            }
        }
        if cur_obj > *best_obj + 1e-12 {
            *best_obj = cur_obj;
            *best_picks = cur_picks.clone();
        }
        if pos >= m || rem_k == 0 || rem_b < 1e-6 {
            return;
        }
        if cur_obj + rates[pos] * rem_b <= *best_obj + 1e-12 {
            return;
        }
        for i in pos..m {
            if cur_obj + rates[i] * rem_b <= *best_obj + 1e-12 {
                break;
            }
            if has_lat && lats[i] > rem_l + 1e-12 {
                continue;
            }
            let q_take = depths[i].min(rem_b);
            if q_take < 1e-6 {
                continue;
            }
            let contrib = rates[i] * q_take - fixed[i];
            if contrib <= 0.0 {
                continue;
            }
            cur_picks.push((i, q_take));
            dfs_mip(
                i + 1,
                m,
                rates,
                fixed,
                depths,
                lats,
                has_lat,
                rem_k - 1,
                rem_b - q_take,
                rem_l - lats[i],
                cur_obj + contrib,
                deadline_spec,
                node_cap,
                nodes,
                cur_picks,
                best_picks,
                best_obj,
                cap_exceeded,
                timed_out,
            );
            cur_picks.pop();
        }
    }

    dfs_mip(
        0,
        m,
        &rates,
        &fixed,
        &depths,
        &lats,
        has_lat,
        max_simul,
        budget,
        latency_budget,
        0.0,
        deadline_spec,
        node_cap,
        &mut nodes,
        &mut cur_picks,
        &mut best_picks,
        &mut best_obj,
        &mut cap_exceeded,
        &mut timed_out,
    );

    if cap_exceeded {
        return None;
    }
    if timed_out {
        return Some(SolverResult {
            cycles: vec![],
            status: "timeout".into(),
            time_ms: t0.elapsed().as_secs_f64() * 1_000.0,
        });
    }

    let mut cycles = Vec::with_capacity(best_picks.len());
    for &(k, q_opt) in &best_picks {
        let c = &candidates[sorted[k]];
        let gross = q_opt * (c.alpha - c.beta);
        let pnl = gross - c.gamma;
        if pnl > 0.0 {
            cycles.push(SelectedCycle {
                id: c.id,
                quantity_sol: q_opt,
                pnl_gross_sol: gross,
                pnl_net_sol: pnl,
                path: c.path.clone(),
                leg_amounts_raw: None,
                leg_pools: None,
            });
        }
    }
    cycles.sort_by(|a, b| {
        b.pnl_net_sol
            .partial_cmp(&a.pnl_net_sol)
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    Some(SolverResult {
        cycles,
        status: "optimal".into(),
        time_ms: t0.elapsed().as_secs_f64() * 1_000.0,
    })
}

#[cfg(feature = "highs")]
fn solve_mip_core(
    candidates: &[CycleInput],
    budget: f64,
    max_simul: usize,
    min_profit: f64,
    latency_budget: f64,
    deadline_spec: Option<(f64, Instant)>,
    mip_rel_gap: f64,
) -> SolverResult {
    use highs_ffi::{with_engine, RawMipOutcome, VAR_CONTINUOUS, VAR_INTEGER};
    use highs_sys::HighsInt;

    if candidates.is_empty() {
        return SolverResult {
            cycles: vec![],
            status: "empty".into(),
            time_ms: 0.0,
        };
    }

    let t0 = deadline_spec.map_or_else(Instant::now, |(_, s)| s);

    if let Some((ms, start)) = deadline_spec {
        if start.elapsed().as_secs_f64() * 1_000.0 >= ms {
            return SolverResult {
                cycles: vec![],
                status: "timeout".into(),
                time_ms: t0.elapsed().as_secs_f64() * 1_000.0,
            };
        }
    }

    if budget.is_nan() || budget <= 0.0 || max_simul == 0 {
        return SolverResult {
            cycles: vec![],
            status: "optimal".into(),
            time_ms: t0.elapsed().as_secs_f64() * 1_000.0,
        };
    }

    let eff_min_profit = if min_profit.is_finite() {
        min_profit.max(0.0)
    } else {
        0.0
    };

    // Pre-filter strictly dominated / C8-infeasible / non-positive-margin candidates.
    // Tightening `d_eff = min(depth, budget)` also improves Big-M conditioning by
    // up to 6e5x when pool reserves (~6.7M SOL) dwarf `budget` (10..28 SOL).
    let mut active_indices: Vec<usize> = Vec::with_capacity(candidates.len());
    for (idx, c) in candidates.iter().enumerate() {
        if !c.alpha.is_finite()
            || !c.beta.is_finite()
            || !c.gamma.is_finite()
            || c.gamma < 0.0
            || !c.depth.is_finite()
            || !c.latency_ms.is_finite()
            || c.latency_ms < 0.0
        {
            continue;
        }
        let net_rate = c.alpha - c.beta;
        if net_rate <= 0.0 || c.depth <= 0.0 {
            continue;
        }
        if latency_budget > 0.0 && c.latency_ms > latency_budget {
            continue;
        }
        let d_eff = c.depth.min(budget);
        if d_eff < 1e-6 {
            continue;
        }
        let max_obj_contrib = net_rate * d_eff - (c.gamma + eff_min_profit);
        let max_post_pnl = net_rate * d_eff - c.gamma;
        if max_obj_contrib <= 0.0 || max_post_pnl <= 0.0 {
            continue;
        }
        active_indices.push(idx);
    }

    // All candidates pruned => z = 0, q = 0 is the exact global MIP optimum!
    if active_indices.is_empty() {
        return SolverResult {
            cycles: vec![],
            status: "optimal".into(),
            time_ms: t0.elapsed().as_secs_f64() * 1_000.0,
        };
    }

    // Single feasible candidate => exact closed-form optimum in O(1) with 0 FFI!
    if active_indices.len() == 1 {
        let c = &candidates[active_indices[0]];
        let q_opt = c.depth.min(budget);
        let gross = q_opt * (c.alpha - c.beta);
        let pnl = gross - c.gamma;
        return SolverResult {
            cycles: vec![SelectedCycle {
                id: c.id,
                quantity_sol: q_opt,
                pnl_gross_sol: gross,
                pnl_net_sol: pnl,
                path: c.path.clone(),
                leg_amounts_raw: None,
                leg_pools: None,
            }],
            status: "optimal".into(),
            time_ms: t0.elapsed().as_secs_f64() * 1_000.0,
        };
    }

    let m = active_indices.len();
    let has_lat = latency_budget > 0.0;

    // Tier 1: Exact Dantzig Continuous-Knapsack Branch-and-Bound for HFT-sized
    // models (`m <= 128 && max_simul <= 6`, `<= 40,000` nodes -> `< 0.1 ms`),
    // escalating automatically to Tier 2 (`HighsEngine` CSC MILP) when `m > 128`,
    // `max_simul > 6`, or `node_cap` is reached.
    if m <= 128 && max_simul <= 6 {
        if let Some(res) = try_dantzig_bnb_mip(
            candidates,
            &active_indices,
            budget,
            max_simul,
            eff_min_profit,
            latency_budget,
            deadline_spec,
            40_000,
            t0,
        ) {
            return res;
        }
    }

    let lat_row = (2 + m) as HighsInt;

    with_engine(|eng| {
        eng.clear_buffers();

        // Rows:
        //   0        : C1  Σ q_j <= budget
        //   1        : C3  Σ z_j <= max_simul
        //   2..2+m   : C2_j  q_j - d_eff_j * z_j <= 0
        //   2+m (opt): C8  Σ lat_j * z_j <= latency_budget
        eng.row_lower.push(f64::NEG_INFINITY);
        eng.row_upper.push(budget);

        eng.row_lower.push(f64::NEG_INFINITY);
        eng.row_upper.push(max_simul as f64);

        for _ in 0..m {
            eng.row_lower.push(f64::NEG_INFINITY);
            eng.row_upper.push(0.0);
        }
        if has_lat {
            eng.row_lower.push(f64::NEG_INFINITY);
            eng.row_upper.push(latency_budget);
        }

        // Columns 0..m: binary `z_j` (strictly ascending row indices per column!)
        for (j, &orig_idx) in active_indices.iter().enumerate() {
            let c = &candidates[orig_idx];
            let d_eff = c.depth.min(budget);
            eng.a_start.push(eng.a_index.len() as HighsInt);
            eng.col_cost.push(-(c.gamma + eff_min_profit));
            eng.col_lower.push(0.0);
            eng.col_upper.push(1.0);
            eng.integrality.push(VAR_INTEGER);

            // Row 1: C3 cardinality
            eng.a_index.push(1);
            eng.a_value.push(1.0);
            // Row 2 + j: C2_j Big-M coupling (-d_eff * z_j)
            eng.a_index.push((2 + j) as HighsInt);
            eng.a_value.push(-d_eff);
            // Row 2 + m: C8 latency budget
            if has_lat {
                eng.a_index.push(lat_row);
                eng.a_value.push(c.latency_ms);
            }
        }

        // Columns m..2*m: continuous `q_j`
        for (j, &orig_idx) in active_indices.iter().enumerate() {
            let c = &candidates[orig_idx];
            let d_eff = c.depth.min(budget);
            eng.a_start.push(eng.a_index.len() as HighsInt);
            eng.col_cost.push(c.alpha - c.beta);
            eng.col_lower.push(0.0);
            eng.col_upper.push(d_eff);
            eng.integrality.push(VAR_CONTINUOUS);

            // Row 0: C1 budget
            eng.a_index.push(0);
            eng.a_value.push(1.0);
            // Row 2 + j: C2_j Big-M coupling (+1.0 * q_j)
            eng.a_index.push((2 + j) as HighsInt);
            eng.a_value.push(1.0);
        }

        // Construct valid greedy primal warm-start solution (`z_j`, `q_j`)
        eng.init_col.resize(2 * m, 0.0);
        let mut order: Vec<usize> = (0..m).collect();
        order.sort_by(|&a, &b| {
            let ca = &candidates[active_indices[a]];
            let cb = &candidates[active_indices[b]];
            let pa = (ca.alpha - ca.beta) * ca.depth.min(budget) - (ca.gamma + eff_min_profit);
            let pb = (cb.alpha - cb.beta) * cb.depth.min(budget) - (cb.gamma + eff_min_profit);
            pb.partial_cmp(&pa).unwrap_or(std::cmp::Ordering::Equal)
        });
        let mut rem_b = budget;
        let mut rem_l = latency_budget;
        let mut used_k = 0usize;
        for j in order {
            if used_k >= max_simul || rem_b <= 1e-6 {
                break;
            }
            let c = &candidates[active_indices[j]];
            if has_lat && c.latency_ms > rem_l {
                continue;
            }
            let q = c.depth.min(rem_b);
            if q * (c.alpha - c.beta) > c.gamma + eff_min_profit {
                eng.init_col[j] = 1.0;
                eng.init_col[m + j] = q;
                rem_b -= q;
                if has_lat {
                    rem_l -= c.latency_ms;
                }
                used_k += 1;
            }
        }

        let outcome = eng.solve_staged_max_mip(
            true,
            mip_rel_gap,
            deadline_spec.map(|(ms, _)| ms),
            t0,
        );

        let time_ms = t0.elapsed().as_secs_f64() * 1_000.0;
        match outcome {
            RawMipOutcome::Optimal => {
                let mut cycles = Vec::new();
                let mut total_allocated = 0.0_f64;
                for (j, &orig_idx) in active_indices.iter().enumerate() {
                    let z_val = eng.sol_col[j];
                    let q_val = eng.sol_col[m + j];
                    if z_val > 0.5 && q_val >= 1e-6 {
                        let c = &candidates[orig_idx];
                        let remaining = budget - total_allocated;
                        let q_optimal = q_val.min(c.depth).min(remaining).max(0.0);
                        if q_optimal < 1e-6 {
                            continue;
                        }
                        let gross = q_optimal * (c.alpha - c.beta);
                        let pnl = gross - c.gamma;
                        if pnl <= 0.0 {
                            continue;
                        }
                        total_allocated += q_optimal;
                        cycles.push(SelectedCycle {
                            id: c.id,
                            quantity_sol: q_optimal,
                            pnl_gross_sol: gross,
                            pnl_net_sol: pnl,
                            path: c.path.clone(),
                            leg_amounts_raw: None,
                            leg_pools: None,
                        });
                    }
                }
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
            RawMipOutcome::TimedOut => SolverResult {
                cycles: vec![],
                status: "timeout".into(),
                time_ms,
            },
            RawMipOutcome::InfeasibleOrError => SolverResult {
                cycles: vec![],
                status: "infeasible".into(),
                time_ms,
            },
        }
    })
}

/// Pure-Rust `minilp` fallback when built without the `highs` C++ backend.
#[cfg(all(not(feature = "highs"), feature = "minilp"))]
fn solve_mip_core(
    candidates: &[CycleInput],
    budget: f64,
    max_simul: usize,
    min_profit: f64,
    latency_budget: f64,
    deadline_spec: Option<(f64, Instant)>,
    _mip_rel_gap: f64,
) -> SolverResult {
    use good_lp::*;
    if candidates.is_empty() {
        return SolverResult {
            cycles: vec![],
            status: "empty".into(),
            time_ms: 0.0,
        };
    }
    let t0 = deadline_spec.map_or_else(Instant::now, |(_, s)| s);
    if let Some((ms, start)) = deadline_spec {
        if start.elapsed().as_secs_f64() * 1_000.0 >= ms {
            return SolverResult {
                cycles: vec![],
                status: "timeout".into(),
                time_ms: t0.elapsed().as_secs_f64() * 1_000.0,
            };
        }
    }
    if budget.is_nan() || budget <= 0.0 || max_simul == 0 {
        return SolverResult {
            cycles: vec![],
            status: "optimal".into(),
            time_ms: t0.elapsed().as_secs_f64() * 1_000.0,
        };
    }
    let eff_min_profit = if min_profit.is_finite() {
        min_profit.max(0.0)
    } else {
        0.0
    };
    let mut active_indices: Vec<usize> = Vec::with_capacity(candidates.len());
    for (idx, c) in candidates.iter().enumerate() {
        if !c.alpha.is_finite()
            || !c.beta.is_finite()
            || !c.gamma.is_finite()
            || c.gamma < 0.0
            || !c.depth.is_finite()
            || !c.latency_ms.is_finite()
            || c.latency_ms < 0.0
        {
            continue;
        }
        let net_rate = c.alpha - c.beta;
        if net_rate <= 0.0 || c.depth <= 0.0 {
            continue;
        }
        if latency_budget > 0.0 && c.latency_ms > latency_budget {
            continue;
        }
        let d_eff = c.depth.min(budget);
        if d_eff < 1e-6 {
            continue;
        }
        let max_obj_contrib = net_rate * d_eff - (c.gamma + eff_min_profit);
        let max_post_pnl = net_rate * d_eff - c.gamma;
        if max_obj_contrib <= 0.0 || max_post_pnl <= 0.0 {
            continue;
        }
        active_indices.push(idx);
    }
    if active_indices.is_empty() {
        return SolverResult {
            cycles: vec![],
            status: "optimal".into(),
            time_ms: t0.elapsed().as_secs_f64() * 1_000.0,
        };
    }
    let mut vars = ProblemVariables::new();
    let mut z_vars = Vec::with_capacity(active_indices.len());
    let mut q_vars = Vec::with_capacity(active_indices.len());
    for &idx in &active_indices {
        let c = &candidates[idx];
        let z_c = vars.add(variable().binary());
        let q_c = vars.add(variable().bounds(0.0..=c.depth.min(budget)));
        z_vars.push(z_c);
        q_vars.push(q_c);
    }
    let mut obj = Expression::default();
    for (i, &idx) in active_indices.iter().enumerate() {
        let c = &candidates[idx];
        obj += (c.alpha - c.beta) * q_vars[i] - (c.gamma + eff_min_profit) * z_vars[i];
    }
    let problem = vars
        .maximise(&obj)
        .using(default_solver)
        .with(q_vars.iter().copied().sum::<Expression>().leq(budget))
        .with(z_vars.iter().copied().sum::<Expression>().leq(max_simul as f64))
        .with_all(
            active_indices
                .iter()
                .enumerate()
                .map(|(i, &idx)| (q_vars[i] - candidates[idx].depth.min(budget) * z_vars[i]).leq(0.0)),
        )
        .with(if latency_budget > 0.0 {
            constraint!(
                active_indices
                    .iter()
                    .enumerate()
                    .map(|(i, &idx)| candidates[idx].latency_ms * z_vars[i])
                    .sum::<Expression>()
                    <= latency_budget
            )
        } else {
            constraint!(Expression::from(0.0) <= budget)
        });

    let sol = problem.solve();
    let time_ms = t0.elapsed().as_secs_f64() * 1_000.0;
    match sol {
        Ok(sol) => {
            let mut cycles = Vec::new();
            let mut total_allocated = 0.0_f64;
            for (i, &idx) in active_indices.iter().enumerate() {
                let c = &candidates[idx];
                let q_val = sol.value(q_vars[i]);
                if q_val >= 1e-6 {
                    let remaining = budget - total_allocated;
                    let q_optimal = q_val.min(c.depth).min(remaining).max(0.0);
                    if q_optimal < 1e-6 {
                        continue;
                    }
                    let gross = q_optimal * (c.alpha - c.beta);
                    let pnl = gross - c.gamma;
                    if pnl <= 0.0 {
                        continue;
                    }
                    total_allocated += q_optimal;
                    cycles.push(SelectedCycle {
                        id: c.id,
                        quantity_sol: q_optimal,
                        pnl_gross_sol: gross,
                        pnl_net_sol: pnl,
                        path: c.path.clone(),
                        leg_amounts_raw: None,
                        leg_pools: None,
                    });
                }
            }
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
// Pure 0-1 Set-Packing Clique Portfolio Selector (Post-Sizing)
// ═══════════════════════════════════════════════════════

/// Select the globally optimal disjoint multi-cycle portfolio over resized
/// concave candidates `(q_c*, Π_c*)`:
///
///   `max_{z ∈ {0,1}^M}  Σ_c Π_c* · z_c`
///   s.t.  `Σ_{c : p ∈ P(c)} z_c <= 1`   for every contended pool `p`
///         `Σ_c q_c* · z_c       <= budget`
///         `Σ_c z_c              <= max_simul`
///         `Σ_c Δℓ_c · z_c       <= L_rem`  (when `latency_budget_ms > 0`)
///
/// Automatically short-circuits in `O(M)` (`< 2 µs`, zero FFI) whenever
/// `max_simul == 1`, `M <= 1`, or the top-`K` profit prefix has no pool
/// collision and fits within `budget` and `L_rem`.
pub fn select_portfolio_01(
    candidates: &[PortfolioCandidate],
    budget: f64,
    max_simul: usize,
    latency_budget_ms: f64,
    time_limit_ms: f64,
    mip_rel_gap: f64,
) -> PortfolioSelection {
    let t0 = Instant::now();
    if candidates.is_empty() || budget.is_nan() || budget <= 0.0 || max_simul == 0 {
        return PortfolioSelection {
            selected_indices: vec![],
            total_pnl_sol: 0.0,
            status: "empty",
            time_ms: t0.elapsed().as_secs_f64() * 1_000.0,
        };
    }

    // Step 1: Filter individually viable, finite, positive-PnL candidates BEFORE
    // computing `min_lat` (preserves Independence of Irrelevant Alternatives so a
    // negative-PnL or non-finite entry never perturbs `shared_base`).
    let viable: Vec<usize> = (0..candidates.len())
        .filter(|&i| {
            let c = &candidates[i];
            c.pnl_net_sol.is_finite()
                && c.pnl_net_sol > 0.0
                && c.q_sol.is_finite()
                && c.q_sol > 0.0
                && c.q_sol <= budget + 1e-12
                && c.latency_ms.is_finite()
                && c.latency_ms >= 0.0
        })
        .collect();

    if viable.is_empty() {
        return PortfolioSelection {
            selected_indices: vec![],
            total_pnl_sol: 0.0,
            status: "empty",
            time_ms: t0.elapsed().as_secs_f64() * 1_000.0,
        };
    }

    // Marginal latency decomposition (`W-3`): `pipeline.rs` stamps every cycle
    // with `80.0 + 10.0 * (n_txs - 1)`, where `80.0 ms` is the shared tick-level
    // Geyser + relay RTT paid once per tick, while `latency_ms - 80.0` is the
    // incremental per-cycle compile/simulation cost. When synthetic unit tests
    // pass raw small latencies (`< 80 ms`), `shared_base = 0.0` keeps strict sum.
    let min_lat = viable
        .iter()
        .map(|&i| candidates[i].latency_ms)
        .fold(f64::INFINITY, f64::min);
    let shared_base = if latency_budget_ms > 0.0 && min_lat >= 80.0 {
        80.0
    } else {
        0.0
    };
    let rem_lat_budget = if latency_budget_ms > 0.0 {
        latency_budget_ms - shared_base
    } else {
        f64::INFINITY
    };

    let mut feasible: Vec<usize> = viable
        .into_iter()
        .filter(|&i| {
            let c = &candidates[i];
            latency_budget_ms <= 0.0
                || (rem_lat_budget >= -1e-9
                    && c.latency_ms <= latency_budget_ms + 1e-9
                    && (c.latency_ms - shared_base).max(0.0) <= rem_lat_budget + 1e-9)
        })
        .collect();

    if feasible.is_empty() {
        return PortfolioSelection {
            selected_indices: vec![],
            total_pnl_sol: 0.0,
            status: "empty",
            time_ms: t0.elapsed().as_secs_f64() * 1_000.0,
        };
    }

    feasible.sort_by(|&a, &b| {
        candidates[b]
            .pnl_net_sol
            .partial_cmp(&candidates[a].pnl_net_sol)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| candidates[a].id.cmp(&candidates[b].id))
    });

    // Fast-Path 1: `M == 1` or `max_simul == 1` => top-1 is strictly optimal!
    if feasible.len() == 1 || max_simul == 1 {
        let best = feasible[0];
        return PortfolioSelection {
            selected_indices: vec![candidates[best].index],
            total_pnl_sol: candidates[best].pnl_net_sol,
            status: "fast_path_optimal",
            time_ms: t0.elapsed().as_secs_f64() * 1_000.0,
        };
    }

    // Build greedy valid disjoint portfolio AND check if the unconstrained
    // top-`k_take` prefix is already feasible (Fast-Path 2: certified global
    // optimum because no subset of size <= max_simul can beat the sum of the
    // `k_take` largest weights!).
    let k_take = feasible.len().min(max_simul);
    let mut greedy_local: Vec<usize> = Vec::with_capacity(k_take);
    let mut used_pools: HashMap<&str, usize> = HashMap::new();
    let mut greedy_q = 0.0_f64;
    let mut greedy_lat = 0.0_f64;
    let mut greedy_pnl = 0.0_f64;
    let mut prefix_unconstrained = true;

    for (local_pos, &cand_idx) in feasible.iter().enumerate() {
        if greedy_local.len() >= max_simul {
            break;
        }
        let c = &candidates[cand_idx];
        let d_lat = (c.latency_ms - shared_base).max(0.0);
        let pool_conflict = c.pools.iter().any(|p| used_pools.contains_key(p.as_str()));
        let fits_b = greedy_q + c.q_sol <= budget + 1e-12;
        let fits_l = latency_budget_ms <= 0.0 || greedy_lat + d_lat <= rem_lat_budget + 1e-9;

        if !pool_conflict && fits_b && fits_l {
            for p in &c.pools {
                used_pools.insert(p.as_str(), local_pos);
            }
            greedy_q += c.q_sol;
            greedy_lat += d_lat;
            greedy_pnl += c.pnl_net_sol;
            greedy_local.push(local_pos);
        } else if local_pos < k_take {
            prefix_unconstrained = false;
        }
    }

    if prefix_unconstrained && greedy_local.len() == k_take {
        let selected_indices = greedy_local
            .iter()
            .map(|&lp| candidates[feasible[lp]].index)
            .collect();
        return PortfolioSelection {
            selected_indices,
            total_pnl_sol: greedy_pnl,
            status: "fast_path_optimal",
            time_ms: t0.elapsed().as_secs_f64() * 1_000.0,
        };
    }

    // Contended multi-cycle instance: solve exact 0-1 Set-Packing / Knapsack!
    solve_contended_01(
        candidates,
        &feasible,
        &greedy_local,
        greedy_pnl,
        budget,
        max_simul,
        latency_budget_ms > 0.0,
        shared_base,
        rem_lat_budget,
        time_limit_ms,
        mip_rel_gap,
        t0,
    )
}

/// Exact `u128`-bitmask pruned Branch-and-Bound solver for pure `0-1` Set-Packing.
///
/// When `node_cap` is `Some(cap)`, aborts and returns `None` if `nodes > cap`
/// (allowing `#[cfg(feature = "highs")]` to escalate large/dense instances to
/// `HighsEngine`'s CSC Clique MIP). When `node_cap` is `None`, runs to completion
/// or `time_limit_ms`.
#[allow(clippy::too_many_arguments)]
fn solve_bnb_01_bounded(
    candidates: &[PortfolioCandidate],
    feasible: &[usize],
    greedy_local: &[usize],
    greedy_pnl: f64,
    budget: f64,
    max_simul: usize,
    has_lat: bool,
    shared_base: f64,
    rem_lat_budget: f64,
    time_limit_ms: f64,
    node_cap: Option<usize>,
    t0: Instant,
) -> Option<PortfolioSelection> {
    let m = feasible.len();
    let mut pool_ids: HashMap<&str, u64> = HashMap::new();
    let mut masks = vec![0u128; m];
    let mut next_bit = 0u32;
    for (lp, &ci) in feasible.iter().enumerate() {
        for p in &candidates[ci].pools {
            let bit = *pool_ids.entry(p.as_str()).or_insert_with(|| {
                let b = next_bit;
                next_bit += 1;
                b as u64
            });
            if bit < 128 {
                masks[lp] |= 1u128 << bit;
            }
        }
    }

    let all_masked = next_bit <= 128;
    if node_cap.is_some() && !all_masked {
        return None;
    }

    let mut best_local = greedy_local.to_vec();
    let mut best_pnl = greedy_pnl;
    let mut cur = Vec::with_capacity(max_simul);
    let has_dl = time_limit_ms.is_finite() && time_limit_ms > 0.0 && time_limit_ms < 1_000_000.0;
    let mut timed_out = false;
    let mut cap_exceeded = false;
    let mut nodes: usize = 0;

    #[allow(clippy::too_many_arguments)]
    fn dfs(
        pos: usize,
        m: usize,
        feasible: &[usize],
        candidates: &[PortfolioCandidate],
        masks: &[u128],
        all_masked: bool,
        used_mask: u128,
        used_q: f64,
        used_lat: f64,
        cur_pnl: f64,
        budget: f64,
        max_simul: usize,
        has_lat: bool,
        shared_base: f64,
        rem_lat: f64,
        t0: Instant,
        has_dl: bool,
        dl_ms: f64,
        node_cap: Option<usize>,
        nodes: &mut usize,
        cur: &mut Vec<usize>,
        best_local: &mut Vec<usize>,
        best_pnl: &mut f64,
        timed_out: &mut bool,
        cap_exceeded: &mut bool,
    ) {
        if *timed_out || *cap_exceeded {
            return;
        }
        *nodes += 1;
        if let Some(cap) = node_cap {
            if *nodes > cap {
                *cap_exceeded = true;
                return;
            }
        }
        if (*nodes & 63) == 0 && has_dl && t0.elapsed().as_secs_f64() * 1_000.0 >= dl_ms {
            *timed_out = true;
            return;
        }
        if cur_pnl > *best_pnl + 1e-12 {
            *best_pnl = cur_pnl;
            *best_local = cur.clone();
        }
        if pos >= m || cur.len() >= max_simul {
            return;
        }
        let rem_slots = max_simul - cur.len();
        let ub: f64 = feasible[pos..(pos + rem_slots).min(m)]
            .iter()
            .map(|&ci| candidates[ci].pnl_net_sol)
            .sum();
        if cur_pnl + ub <= *best_pnl + 1e-12 {
            return;
        }
        for i in pos..m {
            let c = &candidates[feasible[i]];
            let d_lat = (c.latency_ms - shared_base).max(0.0);
            let pool_ok = if all_masked {
                (used_mask & masks[i]) == 0
            } else {
                (used_mask & masks[i]) == 0
                    && !cur.iter().any(|&prev| {
                        candidates[feasible[prev]]
                            .pools
                            .iter()
                            .any(|p| c.pools.contains(p))
                    })
            };
            if pool_ok
                && used_q + c.q_sol <= budget + 1e-12
                && (!has_lat || used_lat + d_lat <= rem_lat + 1e-9)
            {
                cur.push(i);
                dfs(
                    i + 1,
                    m,
                    feasible,
                    candidates,
                    masks,
                    all_masked,
                    used_mask | masks[i],
                    used_q + c.q_sol,
                    used_lat + d_lat,
                    cur_pnl + c.pnl_net_sol,
                    budget,
                    max_simul,
                    has_lat,
                    shared_base,
                    rem_lat,
                    t0,
                    has_dl,
                    dl_ms,
                    node_cap,
                    nodes,
                    cur,
                    best_local,
                    best_pnl,
                    timed_out,
                    cap_exceeded,
                );
                cur.pop();
            }
        }
    }

    dfs(
        0,
        m,
        feasible,
        candidates,
        &masks,
        all_masked,
        0,
        0.0,
        0.0,
        0.0,
        budget,
        max_simul,
        has_lat,
        shared_base,
        rem_lat_budget,
        t0,
        has_dl,
        time_limit_ms,
        node_cap,
        &mut nodes,
        &mut cur,
        &mut best_local,
        &mut best_pnl,
        &mut timed_out,
        &mut cap_exceeded,
    );

    if cap_exceeded {
        return None;
    }

    best_local.sort_unstable();
    let selected_indices = best_local
        .iter()
        .map(|&lp| candidates[feasible[lp]].index)
        .collect();
    Some(PortfolioSelection {
        selected_indices,
        total_pnl_sol: best_pnl,
        status: if timed_out {
            "greedy_timeout_fallback"
        } else {
            "bnb_01_optimal"
        },
        time_ms: t0.elapsed().as_secs_f64() * 1_000.0,
    })
}

#[cfg(feature = "highs")]
#[allow(clippy::too_many_arguments)]
fn solve_contended_01(
    candidates: &[PortfolioCandidate],
    feasible: &[usize],
    greedy_local: &[usize],
    greedy_pnl: f64,
    budget: f64,
    max_simul: usize,
    has_lat: bool,
    shared_base: f64,
    rem_lat_budget: f64,
    time_limit_ms: f64,
    mip_rel_gap: f64,
    t0: Instant,
) -> PortfolioSelection {
    use highs_ffi::{with_engine, RawMipOutcome, VAR_INTEGER};
    use highs_sys::HighsInt;

    let m = feasible.len();

    // Tier 1: Sub-50-microsecond exact `u128` bitmask Clique B&B on HFT-sized
    // instances (`M <= 64, max_simul <= 6`), escalating seamlessly to Tier 2
    // (`HighsEngine` CSC Clique MIP) when `M > 64`, `max_simul > 6`, `> 128`
    // distinct pools, or `> 25,000` search nodes.
    if m <= 64 && max_simul <= 6 {
        if let Some(sel) = solve_bnb_01_bounded(
            candidates,
            feasible,
            greedy_local,
            greedy_pnl,
            budget,
            max_simul,
            has_lat,
            shared_base,
            rem_lat_budget,
            time_limit_ms,
            Some(25_000),
            t0,
        ) {
            return sel;
        }
    }

    // Index contended pools (appearing in >= 2 distinct feasible candidates) -> clique row IDs
    let mut pool_counts: HashMap<&str, (usize, usize)> = HashMap::new();
    for (lp, &ci) in feasible.iter().enumerate() {
        for p in &candidates[ci].pools {
            let entry = pool_counts.entry(p.as_str()).or_insert((0, usize::MAX));
            if entry.1 != lp {
                entry.0 += 1;
                entry.1 = lp;
            }
        }
    }
    let base_rows: HighsInt = if has_lat { 3 } else { 2 };
    let mut pool_row_of: HashMap<&str, HighsInt> = HashMap::new();
    let mut next_row = base_rows;
    // Sort contended pool keys for 100% deterministic row ordering
    let mut contended_pools: Vec<&str> = pool_counts
        .into_iter()
        .filter_map(|(p, (cnt, _))| (cnt >= 2).then_some(p))
        .collect();
    contended_pools.sort_unstable();
    for p in &contended_pools {
        pool_row_of.insert(*p, next_row);
        next_row += 1;
    }

    let deadline_opt = (time_limit_ms.is_finite() && time_limit_ms > 0.0 && time_limit_ms < 1_000_000.0)
        .then_some(time_limit_ms);

    with_engine(|eng| {
        eng.clear_buffers();

        // Row 0: Σ q_j* z_j <= budget
        eng.row_lower.push(f64::NEG_INFINITY);
        eng.row_upper.push(budget);
        // Row 1: Σ z_j <= max_simul
        eng.row_lower.push(f64::NEG_INFINITY);
        eng.row_upper.push(max_simul as f64);
        // Row 2 (optional): Σ Δℓ_j z_j <= rem_lat_budget
        if has_lat {
            eng.row_lower.push(f64::NEG_INFINITY);
            eng.row_upper.push(rem_lat_budget.max(0.0));
        }
        // Rows base_rows..next_row: Clique set-packing rows Σ_{j ∋ p} z_j <= 1.0
        for _ in 0..contended_pools.len() {
            eng.row_lower.push(f64::NEG_INFINITY);
            eng.row_upper.push(1.0);
        }

        let mut col_rows: Vec<HighsInt> = Vec::with_capacity(8);
        for &ci in feasible {
            let c = &candidates[ci];
            eng.a_start.push(eng.a_index.len() as HighsInt);
            eng.col_cost.push(c.pnl_net_sol);
            eng.col_lower.push(0.0);
            eng.col_upper.push(1.0);
            eng.integrality.push(VAR_INTEGER);

            col_rows.clear();
            for p in &c.pools {
                if let Some(&r) = pool_row_of.get(p.as_str()) {
                    col_rows.push(r);
                }
            }
            col_rows.sort_unstable();
            col_rows.dedup();

            // Base rows in ascending order: 0, 1, [2], then clique rows >= base_rows
            eng.a_index.push(0);
            eng.a_value.push(c.q_sol);

            eng.a_index.push(1);
            eng.a_value.push(1.0);

            if has_lat {
                let d_lat = (c.latency_ms - shared_base).max(0.0);
                if d_lat > 0.0 {
                    eng.a_index.push(2);
                    eng.a_value.push(d_lat);
                }
            }

            for &r in &col_rows {
                eng.a_index.push(r);
                eng.a_value.push(1.0);
            }
        }

        // Seed greedy disjoint portfolio as primal incumbent warm-start
        eng.init_col.resize(m, 0.0);
        for &lp in greedy_local {
            eng.init_col[lp] = 1.0;
        }

        let outcome = eng.solve_staged_max_mip(true, mip_rel_gap, deadline_opt, t0);
        let time_ms = t0.elapsed().as_secs_f64() * 1_000.0;

        if outcome == RawMipOutcome::Optimal {
            let mut picked_local: Vec<usize> = Vec::with_capacity(max_simul);
            let mut mip_pnl = 0.0_f64;
            let mut mip_q = 0.0_f64;
            let mut mip_lat = 0.0_f64;
            let mut check_pools: HashMap<&str, usize> = HashMap::new();
            let mut valid = true;

            for lp in 0..m {
                if eng.sol_col[lp] > 0.5 {
                    let c = &candidates[feasible[lp]];
                    for p in &c.pools {
                        if let Some(&prev_lp) = check_pools.get(p.as_str()) {
                            if prev_lp != lp {
                                valid = false;
                            }
                        } else {
                            check_pools.insert(p.as_str(), lp);
                        }
                    }
                    mip_q += c.q_sol;
                    mip_lat += (c.latency_ms - shared_base).max(0.0);
                    mip_pnl += c.pnl_net_sol;
                    picked_local.push(lp);
                }
            }

            if valid
                && picked_local.len() <= max_simul
                && mip_q <= budget + 1e-7
                && (!has_lat || mip_lat <= rem_lat_budget + 1e-6)
                && mip_pnl + 1e-12 >= greedy_pnl
            {
                let selected_indices = picked_local
                    .iter()
                    .map(|&lp| candidates[feasible[lp]].index)
                    .collect();
                return PortfolioSelection {
                    selected_indices,
                    total_pnl_sol: mip_pnl,
                    status: "highs_01_optimal",
                    time_ms,
                };
            }
        }

        // Monotone safe fallback to greedy disjoint portfolio on timeout
        let selected_indices = greedy_local
            .iter()
            .map(|&lp| candidates[feasible[lp]].index)
            .collect();
        PortfolioSelection {
            selected_indices,
            total_pnl_sol: greedy_pnl,
            status: "greedy_timeout_fallback",
            time_ms,
        }
    })
}

/// Exact pruned branch-and-bound fallback when built without the `highs` feature.
#[cfg(not(feature = "highs"))]
#[allow(clippy::too_many_arguments)]
fn solve_contended_01(
    candidates: &[PortfolioCandidate],
    feasible: &[usize],
    greedy_local: &[usize],
    greedy_pnl: f64,
    budget: f64,
    max_simul: usize,
    has_lat: bool,
    shared_base: f64,
    rem_lat_budget: f64,
    time_limit_ms: f64,
    _mip_rel_gap: f64,
    t0: Instant,
) -> PortfolioSelection {
    solve_bnb_01_bounded(
        candidates,
        feasible,
        greedy_local,
        greedy_pnl,
        budget,
        max_simul,
        has_lat,
        shared_base,
        rem_lat_budget,
        time_limit_ms,
        None,
        t0,
    )
    .expect("unbounded B&B never hits node_cap")
}

// ═══════════════════════════════════════════════════════
// P3.7: Deterministic Tropical Top-1 Fallback
// ═══════════════════════════════════════════════════════

/// Deterministic single-cycle fallback used when the MILP blows its time budget.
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

    let eff_min_profit = if min_profit.is_finite() {
        min_profit
    } else {
        0.0
    };
    let mut best: Option<(usize, f64, f64, f64)> = None;
    for (i, c) in candidates.iter().enumerate() {
        if !c.alpha.is_finite()
            || !c.beta.is_finite()
            || !c.gamma.is_finite()
            || !c.depth.is_finite()
        {
            continue;
        }
        let net_rate = c.alpha - c.beta;
        if net_rate <= 0.0 {
            continue;
        }
        let q = c.depth.min(budget);
        if q <= 0.0 || !q.is_finite() {
            continue;
        }
        let gross = net_rate * q;
        let pnl = gross - (c.gamma + eff_min_profit);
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
                    leg_pools: None,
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
        let candidates = vec![make_candidate(0, 0.05, 5.0)];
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
        let candidates = vec![CycleInput {
            id: 0,
            alpha: 0.001,
            beta: 0.009,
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
            make_candidate(0, 0.02, 5.0),
            make_candidate(1, 0.08, 5.0),
        ];
        let result = solve_mip(&candidates, 5.0, 1, 0.0001, 10.0);
        assert_eq!(result.cycles.len(), 1);
        assert_eq!(result.cycles[0].id, 1, "Should select the 8% cycle");
    }

    #[test]
    fn test_jx_m4_huge_depth_relative_to_budget() {
        let candidates = vec![CycleInput {
            id: 42,
            alpha: 1.0,
            beta: 0.0309,
            gamma: 0.00405,
            depth: 6.774_577e6,
            latency_ms: 1.2,
            path: vec![0, 1, 2, 0],
        }];
        let result = solve_mip(&candidates, 10.0, 5, 0.0001, 10.0);
        assert_eq!(result.status, "optimal");
        assert_eq!(result.cycles.len(), 1);
        let sel = &result.cycles[0];
        assert!(sel.quantity_sol > 9.0 && sel.quantity_sol <= 10.0);
        assert!(sel.pnl_net_sol > 9.0);
    }

    #[cfg(feature = "highs")]
    #[test]
    fn test_milp_binary_z_counts_fixed_costs() {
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
        assert!(result.cycles[0].quantity_sol > 90.0);
    }

    #[test]
    fn test_depth_limits_quantity() {
        let candidates = vec![make_candidate(0, 0.05, 2.0)];
        let result = solve_mip(&candidates, 100.0, 3, 0.0001, 10.0);
        assert!(result.cycles[0].quantity_sol <= 2.01);
    }

    #[test]
    fn test_c8_latency_budget_can_silently_zero_all_selections() {
        let mut c = make_candidate(0, 0.05, 5.0);
        c.latency_ms = 80.0;
        let candidates = vec![c];

        let starved = solve_mip(&candidates, 10.0, 5, 0.0001, 5.0);
        assert_eq!(starved.status, "optimal");
        assert!(starved.cycles.is_empty());

        let ok = solve_mip(&candidates, 10.0, 5, 0.0001, 400.0);
        assert_eq!(ok.cycles.len(), 1);
    }

    #[test]
    fn test_p37_fallback_tropical_top1_picks_best_roi() {
        let candidates = vec![
            make_candidate(0, 0.02, 5.0),
            make_candidate(1, 0.08, 5.0),
            make_candidate(2, 0.05, 5.0),
        ];
        let result = tropical_top1_fallback(&candidates, 10.0, 0.0001);
        assert_eq!(result.cycles.len(), 1);
        assert_eq!(result.cycles[0].id, 1);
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
        let candidates = vec![make_candidate(0, 0.05, 5.0)];
        let with = solve_mip_with_timeout(&candidates, 10.0, 3, 0.0001, 10.0, 0.0);
        let without = solve_mip(&candidates, 10.0, 3, 0.0001, 10.0);
        assert_eq!(with.status, without.status);
        assert_eq!(with.cycles.len(), without.cycles.len());
    }

    #[test]
    fn test_inflight_bound_short_circuits_to_fallback() {
        static BUSY: AtomicUsize = AtomicUsize::new(1);
        let candidates = vec![
            make_candidate(0, 0.08, 5.0),
            make_candidate(1, 0.05, 5.0),
        ];
        let r = solve_mip_with_timeout_inner(
            &candidates, 10.0, 3, 0.0001, 10.0, 50.0, 0.0, &BUSY,
        );
        assert_eq!(r.status, "timeout_fallback_busy");
        assert_eq!(BUSY.load(Ordering::Relaxed), 1);
        assert_eq!(r.cycles.len(), 1);
        assert_eq!(r.cycles[0].id, 0);
    }

    #[test]
    fn test_inflight_slot_released_after_solve() {
        static FREE: AtomicUsize = AtomicUsize::new(0);
        let candidates = vec![make_candidate(0, 0.05, 5.0)];
        let r = solve_mip_with_timeout_inner(
            &candidates, 10.0, 3, 0.0001, 10.0, 5_000.0, 0.0, &FREE,
        );
        assert_eq!(r.status, "optimal");
        assert_eq!(FREE.load(Ordering::Relaxed), 0);
        let r2 = solve_mip_with_timeout_inner(
            &candidates, 10.0, 3, 0.0001, 10.0, 5_000.0, 0.0, &FREE,
        );
        assert_eq!(r2.status, "optimal");
    }

    #[test]
    fn test_p37_generous_timeout_returns_milp_result() {
        let candidates = vec![
            make_candidate(0, 0.02, 5.0),
            make_candidate(1, 0.08, 5.0),
            make_candidate(2, 0.05, 5.0),
        ];
        static GEN: AtomicUsize = AtomicUsize::new(0);
        let result = solve_mip_with_timeout_inner(
            &candidates, 10.0, 3, 0.0001, 10.0, 2000.0, 0.0, &GEN,
        );
        assert_eq!(result.status, "optimal");
        assert!(!result.cycles.is_empty());
    }

    #[test]
    fn test_p37_tight_timeout_falls_back_gracefully() {
        let candidates = vec![
            make_candidate(0, 0.08, 5.0),
            make_candidate(1, 0.05, 5.0),
        ];
        static TIGHT: AtomicUsize = AtomicUsize::new(0);
        let result = solve_mip_with_timeout_inner(
            &candidates, 10.0, 3, 0.0001, 10.0, 0.001, 0.0, &TIGHT,
        );
        assert!(
            result.status == "timeout_fallback" || result.status == "optimal",
            "unexpected status: {}",
            result.status
        );
        assert!(result.time_ms < 10.0);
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
