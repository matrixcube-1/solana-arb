//! Pipeline — Wiring between tropical scanner and MILP solver.
//!
//! G2: L rotation strategy (3→4→5→6→7→8→3...)
//! G3: CycleCandidate → CycleInput conversion (alpha, beta, gamma, depth)
//! H8: Cycle deduplication to prevent overlapping pool usage

use crate::{cycle_dedup::RecentPoolTracker, EdgeInfo};
use arb_solver::CycleInput;
use arb_tropical::CycleCandidate;
use std::collections::HashMap;

/// H8: Filter cycles to prevent overlapping pool usage.
///
/// Takes a list of cycles (each with associated pool addresses) and a tracker
/// of recently-used pools. Returns only cycles whose pools are all available.
///
/// Also marks newly-selected cycles' pools as used in the tracker.
pub fn filter_non_overlapping_cycles(
    cycles: &[CycleInput],
    pool_addresses_per_cycle: &[Vec<String>],
    tracker: &mut RecentPoolTracker,
) -> Vec<CycleInput> {
    let mut result = Vec::with_capacity(cycles.len());

    for (cycle, pools) in cycles.iter().zip(pool_addresses_per_cycle.iter()) {
        // Check if any pool in this cycle conflicts with recent usage
        if tracker.any_recent(pools).is_none() {
            // No conflict - this cycle is OK to use
            tracker.mark_many_used(pools.clone());
            result.push(cycle.clone());
        }
        // If conflict exists, skip this cycle (it would fail anyway)
    }

    result
}

/// Extract pool addresses from a cycle using edge_info mapping.
pub fn extract_cycle_pools(
    cycle: &CycleInput,
    edge_info: &HashMap<(usize, usize), EdgeInfo>,
) -> Vec<String> {
    let mut pools = Vec::with_capacity(cycle.path.len());

    for k in 0..cycle.path.len().saturating_sub(1) {
        let i = cycle.path[k] as usize;
        let j = cycle.path[k + 1] as usize;
        if let Some(ei) = edge_info.get(&(i, j)) {
            for part in ei.pool_ref.split('|').filter(|s| !s.is_empty()) {
                pools.push(part.to_string());
            }
        }
    }

    // Deduplicate pool addresses
    pools.sort();
    pools.dedup();
    pools
}

/// Extract pool addresses from a selected cycle, honoring exact `leg_pools` overrides.
pub fn extract_selected_cycle_pools(
    selected: &arb_solver::SelectedCycle,
    edge_info: &HashMap<(usize, usize), EdgeInfo>,
) -> Vec<String> {
    let mut pools = if let Some(ref lp) = selected.leg_pools {
        lp.iter()
            .flat_map(|s| s.split('|').filter(|p| !p.is_empty()))
            .map(ToString::to_string)
            .collect::<Vec<String>>()
    } else {
        let mut out = Vec::with_capacity(selected.path.len());
        for k in 0..selected.path.len().saturating_sub(1) {
            let i = selected.path[k] as usize;
            let j = selected.path[k + 1] as usize;
            if let Some(ei) = edge_info.get(&(i, j)) {
                for part in ei.pool_ref.split('|').filter(|s| !s.is_empty()) {
                    out.push(part.to_string());
                }
            }
        }
        out
    };
    pools.sort();
    pools.dedup();
    pools
}

/// G2: Advance the rotating L value.
/// One L per tick: 3→4→5→6→7→8→3→...
#[inline]
pub fn advance_l(current: usize, l_min: usize, l_max: usize) -> usize {
    if current >= l_max { l_min } else { current + 1 }
}

/// G3: Convert tropical CycleCandidates into solver CycleInputs.
///
/// For each candidate, compute:
///   alpha = e^log_profit - 1 (gross profit rate)
///   beta  = pool_fee_rate × n_transactions
///   gamma = base_tx_fee + jito_tip (fixed costs)
///   depth = min reserve_in across all edges
///
/// `sol_log_prices[x]` is the graph's best log-rate for swapping token
/// `x` → SOL (column `w[·, sol]` of the built matrix); `NEG_INF` when
/// unreachable. `reserve_in` lives in the input token's units, so a raw
/// `min()` across a cycle's edges compared apples to oranges — and to
/// raw u64 base units before the decimals oracle existed. Multiplying
/// each edge's `reserve_in` by `exp(sol_log_prices[input])` expresses
/// every edge's depth contribution in SOL, making `depth` consistent
/// with `budget_sol`, C2 (`q ≤ depth`), the MLOFI gate and
/// `expected_pnl`. Edges whose input token has no SOL route keep their
/// raw contribution (status quo — a bound, not a regression).
pub fn candidates_to_solver_inputs(
    candidates: &[CycleCandidate],
    edge_info: &HashMap<(usize, usize), EdgeInfo>,
    edge_types: &[u8],
    n: usize,
    _default_fee_rate: f64,   // A7: unused — pool fees are already inside log_rate
    base_tx_fee_sol: f64,
    jito_tip_sol: f64,
    top_k: usize,
    kamino_flash_fee_rate: f64, // W1 FIX: from config, not hardcoded
    sol_log_prices: &[f64],     // log price token→SOL per node index; len == n
    compute_unit_limit: u32,    // C9: declared ComputeUnitLimit for the compiled TX
    tip_share: f64,             // [TIP-SHARE] fraction of net pnl paid as tip (0.5 = 50%)
) -> Vec<CycleInput> {
    candidates
        .iter()
        // [AUDIT-PDF K1 FIX] Apply the alpha band BEFORE the top-k cut.
        // A candidate the alpha gate will drop must not consume a solver
        // slot: with take-first-then-filter, aberrant-alpha cycles (data
        // artifacts above the 20% cap) saturated the top-k and were then
        // dropped, evicting legitimate cycles that ranked just below.
        .filter(|c| {
            let a = if c.log_profit > -10.0 { c.log_profit.exp() - 1.0 } else { 0.0 };
            a > 0.0 && a <= 0.20
        })
        .take(top_k)
        .enumerate()
        .filter_map(|(idx, c)| {
            // Alpha: gross profit rate
            let raw_alpha = if c.log_profit > -10.0 {
                c.log_profit.exp() - 1.0
            } else {
                0.0
            };
            if raw_alpha <= 0.0 {
                return None;
            }
            // [AUDIT 2026-11-03] Fail-closed above the 20% gross cap.
            // The original JX/M5 design clamped alpha to 0.20 expecting
            // cold-start phantoms to carry tiny depth — but stale-normalised
            // pools produce BOTH absurd implied rates AND large sol_contrib
            // depth (observed live: depth=3.0e4, alpha=0.200000 selected
            // repeatedly, +100 000% "best" at L=3). A >20%/cycle arb on
            // liquid mainnet pairs does not survive one 400 ms slot;
            // anything measuring above is a data artifact. Drop it at
            // input stage instead of letting it compete on phantom depth.
            if raw_alpha > 0.20 {
                return None;
            }
            let alpha = raw_alpha;

            // Count transactions (hub edges = 2 tx, direct = 1 tx)
            let n_txs = count_path_transactions(&c.path, edge_types, n);

            // [AUDIT-PDF C9 FIX] Per-cycle compute-unit gate. The compiled
            // TX is stamped with ComputeUnitLimit = compute_unit_limit; a
            // cycle whose estimated CU exceeds it reverts on-chain with
            // ProgramFailedToComplete and burns base fee + tip for nothing.
            // Model (arb-executor::estimate_compute_units family):
            //   flash borrow+repay 100k + 120k/swap + 30k fixed.
            if compute_unit_limit > 0 {
                let cu_est = 100_000u64 + 120_000u64 * n_txs as u64 + 30_000u64;
                if cu_est > compute_unit_limit as u64 {
                    return None;
                }
            }

            // Beta: variable fees NOT already inside log_rate.
            // [AUDIT 2026-11-04 — A7 FIX] Every leg's `log_rate` is computed
            // net of that pool's actual `fee_rate` (cp_log_rate /
            // clmm_log_rate_scaled / dlmm_active_bin_log_rate all fold the
            // fee into amount_out). Subtracting `default_fee_rate × n_txs`
            // here charged the DEX fee a second time — observed live: a
            // +0.78% gross cycle scored net −0.13% and was rejected while
            // carrying ~+0.07 SOL of realizable profit. Only the Kamino
            // flash-loan fee (charged on the loan leg, absent from any
            // log_rate) belongs in beta.
            let beta = kamino_flash_fee_rate;

            // Depth is computed first because gamma's tip term needs the
            // q bound (tip is charged on the *modeled net pnl at real q*).

            // Depth: min SOL-equivalent reserve across all path edges.
            // reserve_in is in units of the edge's INPUT token `i`;
            // exp(sol_log_prices[i]) converts it to SOL. Unreachable
            // prices fall back to the raw contribution. Synthetic edges
            // (i,j) via hub h are decomposed: their collapsed
            // `min(e1.reserve_in, e2.reserve_in)` mixes i-units with
            // h-units, so we price each underlying leg in its own input
            // token instead (legs are guaranteed direct — see H-3 fix).
            let sol_contrib = |token: usize, reserve_in: f64| -> f64 {
                let lp = sol_log_prices
                    .get(token)
                    .copied()
                    .unwrap_or(f64::NEG_INFINITY);
                if lp.is_finite() {
                    reserve_in * lp.exp()
                } else {
                    reserve_in
                }
            };
            let mut min_depth = f64::INFINITY;
            for k in 0..c.path.len().saturating_sub(1) {
                let i = c.path[k] as usize;
                let j = c.path[k + 1] as usize;
                if let Some(ei) = edge_info.get(&(i, j)) {
                    if let Some(h) = ei.synth_hub_idx {
                        for &(a, b) in &[(i, h), (h, j)] {
                            if let Some(leg) = edge_info.get(&(a, b)) {
                                min_depth =
                                    min_depth.min(sol_contrib(a, leg.reserve_in));
                            }
                        }
                    } else {
                        min_depth = min_depth.min(sol_contrib(i, ei.reserve_in));
                    }
                }
            }
            let depth = if min_depth.is_finite() && min_depth > 0.0 {
                min_depth
            } else {
                return None; // F18 FIX: no depth info → exclude cycle (was 0.01 = too generous)
            };

            // Gamma: fixed costs per cycle.
            // [FEE-AUDIT 2026-11-04 — T1 FIX] Model the REAL tip formula:
            // execution charges `tip = max(share·pnl_net, floor, min_tip)`
            // (tip_oracle::calculate_dynamic_tip). The old estimate clamped at
            // 100×jito_tip_sol = 0.004 SOL — a +0.5 SOL cycle pays ~0.24 SOL
            // real tip vs 0.004 modeled (60× undercount, pnl overstated ~2×).
            // Closed form when the share branch binds (share=0.5):
            //   pnl = (α−β)q − base − tip,  tip = share·pnl
            //   → tip = share·((α−β)q − base) / (1+share)
            // Using q = depth (upper bound of real q) slightly overestimates
            // the tip when optimal q < depth — conservative direction.
            // [FEE-AUDIT 2026-11-04 — T2 FIX] The atomic arb TX has exactly
            // ONE signature → ONE base fee (5k lamports), not n_txs per leg.
            // n_txs counts path legs/synthetic decompositions; multiplying
            // here overcharged 2-4× the real signature cost.
            let base = base_tx_fee_sol;
            // [TIP-SHARE FIX] Was hardcoded 0.5 while execution read
            // config.fees.tip_profit_share_pct — the solver model now
            // receives the same value the TX builder will charge, so
            // changing the config no longer desynchronises selection.
            let tip_share = tip_share.clamp(0.0, 0.95);
            // [QUANT AUDIT F-1.6a] Exact gross-tip-share linearization matching
            // `arb_solver::sizing::net_after_costs` and `hot_loop`:
            //   gross = (α−β)q,  tip = max(share · gross, jito_tip_sol),
            //   net   = gross - base - tip
            // When the proportional share binds (`share · gross > floor`),
            // `net = (1 - share)(α−β)q - base` (eliminating the pre-A2 `1/(1+s)` drift).
            // Test at `q_ref = depth.min(1.0)` so small trades don't assume
            // share-regime over optimistic `floor` deductions.
            let q_ref = depth.min(1.0);
            let share_binds = tip_share * ((alpha - beta) * q_ref) > jito_tip_sol;
            let (alpha_o, gamma) = if share_binds {
                (beta + (1.0 - tip_share) * (alpha - beta), base)
            } else {
                (alpha, base + jito_tip_sol)
            };

            // [JX/M5 PROD 2026-04-27] Estimated latency: realistic floor.
            // gRPC ingestion ~3-5 ms + MILP ~0.2 ms + tx_compile ~5-10 ms +
            // submit cascade ~50-150 ms ≈ 60-165 ms total. We use a constant
            // 80 ms as MILP latency budget proxy, scaled per leg (each extra
            // hop adds ~10 ms compile/serialize cost). MILP rejects when
            // total > latency_budget_ms (default 200 ms in solver).
            let latency_ms = 80.0 + (n_txs as f64 - 1.0).max(0.0) * 10.0;

            Some(CycleInput {
                id: idx,
                alpha: alpha_o,
                beta,
                gamma,
                depth,
                latency_ms,
                path: c.path.clone(),
            })
        })
        .collect()
}

/// [LMAX-CU FIX] Maximum number of swaps that fit inside the declared
/// ComputeUnitLimit, using the same model as the C9 gate
/// (100k flash + 120k/swap + 30k overhead). Cycles longer than this
/// are guaranteed-dead on-chain: letting the oracle enumerate them
/// wastes DFS budget AND lets them evict executable cycles from the
/// top-k (sorted by profit, before the CU gate runs).
/// Callers: `min(config.brain.l_max, cu_max_swaps(compute_unit_limit))`.
pub fn cu_max_swaps(compute_unit_limit: u32) -> usize {
    ((compute_unit_limit as u64).saturating_sub(130_000) / 120_000) as usize
}

/// Count total transactions for a path using edge_types.
fn count_path_transactions(path: &[u32], edge_types: &[u8], n: usize) -> u32 {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_g2_rotation_basic() {
        assert_eq!(advance_l(3, 3, 8), 4);
        assert_eq!(advance_l(7, 3, 8), 8);
        assert_eq!(advance_l(8, 3, 8), 3); // wraps
    }

    #[test]
    fn test_g2_rotation_full_cycle() {
        let mut l = 3;
        let mut seen = Vec::new();
        for _ in 0..6 {
            seen.push(l);
            l = advance_l(l, 3, 8);
        }
        assert_eq!(seen, vec![3, 4, 5, 6, 7, 8]);
        assert_eq!(l, 3); // back to start
    }

    #[test]
    fn test_g3_conversion_basic() {
        let candidates = vec![CycleCandidate {
            hub: 0,
            length: 3,
            log_profit: 0.05_f64.ln_1p(), // ~4.88% → alpha ≈ 0.05
            roi_pct: 5.0,
            path: vec![0, 1, 2, 0],
        }];

        let mut edge_info = HashMap::new();
        edge_info.insert((0, 1), EdgeInfo {
            log_rate: 0.01, dex: "ray".into(), pool_ref: "p1".into(),
            edge_type: 1, fee_rate: 0.003, reserve_in: 100.0,
            synth_hub_idx: None,
        });
        edge_info.insert((1, 2), EdgeInfo {
            log_rate: 0.02, dex: "orca".into(), pool_ref: "p2".into(),
            edge_type: 1, fee_rate: 0.003, reserve_in: 50.0,
            synth_hub_idx: None,
        });
        edge_info.insert((2, 0), EdgeInfo {
            log_rate: 0.02, dex: "ray".into(), pool_ref: "p3".into(),
            edge_type: 1, fee_rate: 0.003, reserve_in: 200.0,
            synth_hub_idx: None,
        });

        // 3×3 edge_types: all direct (type=1)
        let mut et = vec![0u8; 9];
        et[0 * 3 + 1] = 1;
        et[1 * 3 + 2] = 1;
        et[2 * 3 + 0] = 1;

        let inputs = candidates_to_solver_inputs(
            &candidates, &edge_info, &et, 3, 0.003, 0.000005, 0.001, 30, 0.0009, &[], 800_000, 0.5);

        assert_eq!(inputs.len(), 1);
        let inp = &inputs[0];
        // [T1b + Quant F-1.6a] Gross share-tip regime: alpha' = beta + (1 - 0.5)*(0.05 - 0.0009) = 0.02545.
        assert!((inp.alpha - 0.02545).abs() < 1e-9,
            "alpha = gross share-adjusted rate 0.02545, got {}", inp.alpha);
        // A7 FIX: pool fees are already inside log_rate — beta is flash fee only.
        assert!((inp.beta - 0.0009).abs() < 1e-9, "beta = kamino flash fee only, got {}", inp.beta);
        assert!((inp.depth - 50.0).abs() < 0.01, "depth = min(100, 50, 200) = 50");
        // Gross share regime: gamma = base (tip scales linearly with gross spread).
        assert!((inp.gamma - 0.000005).abs() < 1e-12,
            "gamma = base_tx_fee, got {}", inp.gamma);
    }

    #[test]
    fn test_g3_filters_unprofitable() {
        let candidates = vec![CycleCandidate {
            hub: 0, length: 3,
            log_profit: -0.01, // negative = loss
            roi_pct: -1.0,
            path: vec![0, 1, 2, 0],
        }];

        let inputs = candidates_to_solver_inputs(
            &candidates, &HashMap::new(), &vec![0u8; 9], 3, 0.003, 0.000005, 0.001, 30, 0.0009, &[], 800_000, 0.5);

        assert!(inputs.is_empty(), "Negative alpha should be filtered out");
    }

    #[test]
    fn test_g3_drops_alpha_cap_phantom() {
        // [AUDIT 2026-11-03] A candidate whose computed alpha exceeds the
        // 20% cap is a stale/mispriced data artifact, not a tradeable
        // opportunity — live runs showed raw-unit-priced cycles at
        // +100 000% ROI being selected and only stopped downstream by
        // PREBLOCK/H-5. It must be dropped at input stage instead of
        // being clamped to alpha=0.20 and ranked by phantom depth.
        let mk = |log_profit: f64| CycleCandidate {
            hub: 0,
            length: 3,
            log_profit,
            roi_pct: (log_profit.exp() - 1.0) * 100.0,
            path: vec![0, 1, 2, 0],
        };
        let mut edge_info = HashMap::new();
        for (i, j) in [(0usize, 1usize), (1, 2), (2, 0)] {
            edge_info.insert((i, j), EdgeInfo {
                log_rate: 0.01, dex: "ray".into(), pool_ref: "p".into(),
                edge_type: 1, fee_rate: 0.003, reserve_in: 100.0,
                synth_hub_idx: None,
            });
        }
        let mut et = vec![0u8; 9];
        et[0 * 3 + 1] = 1;
        et[1 * 3 + 2] = 1;
        et[2 * 3 + 0] = 1;

        let args = (3usize, 0.003f64, 0.000005f64, 0.001f64, 30usize, 0.0009f64);
        let phantom = candidates_to_solver_inputs(
            &[mk(1.5_f64.ln())], &edge_info, &et, args.0, args.1, args.2,
            args.3, args.4, args.5, &[], 800_000, 0.5);
        assert!(
            phantom.is_empty(),
            "alpha=0.5 (>20% cap) cycle must be dropped, got {phantom:?}"
        );

        let sane = candidates_to_solver_inputs(
            &[mk(0.15_f64.ln_1p())], &edge_info, &et, args.0, args.1,
            args.2, args.3, args.4, args.5, &[], 800_000, 0.5);
        assert_eq!(sane.len(), 1, "alpha≈15% cycle must survive");
        // [T1b + Quant F-1.6a] Gross share-adjusted: 0.0009 + 0.5*(0.15 - 0.0009) = 0.07545.
        assert!((sane[0].alpha - 0.07545).abs() < 1e-6);

        // Just under the cap stays eligible (alpha≈0.19 is legitimate;
        // strictly-above-0.20 is the artifact).
        let at_cap = candidates_to_solver_inputs(
            &[mk(0.1999_f64.ln_1p())], &edge_info, &et, args.0, args.1,
            args.2, args.3, args.4, args.5, &[], 800_000, 0.5);
        assert_eq!(at_cap.len(), 1, "alpha≈0.19 must survive");
    }

    #[test]
    fn test_g3_depth_converts_to_sol_via_matrix_prices() {
        // [AUDIT] Path SOL(0) → A(1) → B(2) → SOL. Edge reserves are in
        // each input token's units; sol_log_prices converts them:
        //   edge 0→1: 100 SOL-units × e^0          = 100 SOL
        //   edge 1→2:  50 A-units  × e^ln(2)=×2    = 100 SOL
        //   edge 2→0: 200 B-units  × e^ln(0.5)=×½  = 100 SOL
        // → depth = 100 SOL. Without conversion the mixed-unit min was
        // 50 (token B) — silently wrong against a 10 SOL budget.
        let candidates = vec![CycleCandidate {
            hub: 0, length: 3,
            log_profit: 0.05_f64.ln_1p(),
            roi_pct: 5.0,
            path: vec![0, 1, 2, 0],
        }];
        let mut edge_info = HashMap::new();
        for (e, res) in [((0usize, 1usize), 100.0f64),
                         ((1, 2), 50.0),
                         ((2, 0), 200.0)] {
            edge_info.insert(e, EdgeInfo {
                log_rate: 0.01, dex: "r".into(), pool_ref: "p".into(),
                edge_type: 1, fee_rate: 0.003, reserve_in: res,
                synth_hub_idx: None,
            });
        }
        let sol_log_prices = [0.0, 2.0f64.ln(), 0.5f64.ln()];
        let inputs = candidates_to_solver_inputs(
            &candidates, &edge_info, &vec![1u8; 9], 3, 0.003, 0.000005, 0.001,
            30, 0.0009, &sol_log_prices, 800_000, 0.5);
        assert!((inputs[0].depth - 100.0).abs() < 1e-9,
            "depth should be 100 SOL-equivalent, got {}", inputs[0].depth);
    }

    #[test]
    fn test_g3_depth_unreachable_token_falls_back_raw() {
        // A token with no SOL route (NEG_INF price) contributes its raw
        // reserve — a bound, never a crash.
        let candidates = vec![CycleCandidate {
            hub: 0, length: 3,
            log_profit: 0.05_f64.ln_1p(),
            roi_pct: 5.0,
            path: vec![0, 1, 2, 0],
        }];
        let mut edge_info = HashMap::new();
        for (e, res) in [((0usize, 1usize), 100.0f64),
                         ((1, 2), 7.0),
                         ((2, 0), 200.0)] {
            edge_info.insert(e, EdgeInfo {
                log_rate: 0.01, dex: "r".into(), pool_ref: "p".into(),
                edge_type: 1, fee_rate: 0.003, reserve_in: res,
                synth_hub_idx: None,
            });
        }
        // Token 1 unreachable from SOL → its 7-unit edge stays raw and
        // becomes the binding constraint at 7 (not 7×price).
        let sol_log_prices = [0.0, f64::NEG_INFINITY, 0.0];
        let inputs = candidates_to_solver_inputs(
            &candidates, &edge_info, &vec![1u8; 9], 3, 0.003, 0.000005, 0.001,
            30, 0.0009, &sol_log_prices, 800_000, 0.5);
        assert!((inputs[0].depth - 7.0).abs() < 1e-9);
    }

    #[test]
    fn test_g3_synth_edge_depth_priced_per_leg() {
        // Cycle 0→2→0 where (0,2) is synthetic via hub 1. The collapsed
        // reserve_in=min(300, 20)=20 mixes token-0 units with token-1
        // units — the old code priced those 20 token-1 units at SOL's
        // price (20 SOL); the correct answer prices leg(1→2) at token1's
        // price (20×2=40 SOL). depth = min(300, 40, 500) = 40.
        let candidates = vec![CycleCandidate {
            hub: 0, length: 2,
            log_profit: 0.05_f64.ln_1p(),
            roi_pct: 5.0,
            path: vec![0, 2, 0],
        }];
        let mut edge_info = HashMap::new();
        edge_info.insert((0, 2), EdgeInfo {
            log_rate: 0.02, dex: "r+o".into(), pool_ref: "p|q".into(),
            edge_type: 2, fee_rate: 0.006, reserve_in: 20.0,
            synth_hub_idx: Some(1),
        });
        edge_info.insert((0, 1), EdgeInfo {
            log_rate: 0.01, dex: "r".into(), pool_ref: "p".into(),
            edge_type: 1, fee_rate: 0.003, reserve_in: 300.0,
            synth_hub_idx: None,
        });
        edge_info.insert((1, 2), EdgeInfo {
            log_rate: 0.01, dex: "o".into(), pool_ref: "q".into(),
            edge_type: 1, fee_rate: 0.003, reserve_in: 20.0,
            synth_hub_idx: None,
        });
        edge_info.insert((2, 0), EdgeInfo {
            log_rate: 0.01, dex: "r".into(), pool_ref: "s".into(),
            edge_type: 1, fee_rate: 0.003, reserve_in: 1000.0,
            synth_hub_idx: None,
        });
        // prices: SOL=1, token1=2 SOL, token2=0.5 SOL
        let sol_log_prices = [0.0, 2.0f64.ln(), 0.5f64.ln()];
        let inputs = candidates_to_solver_inputs(
            &candidates, &edge_info, &vec![1u8; 9], 3, 0.003, 0.000005, 0.001,
            30, 0.0009, &sol_log_prices, 800_000, 0.5);
        assert!((inputs[0].depth - 40.0).abs() < 1e-9,
            "synth legs priced per input token: min(300×1, 20×2, 1000×0.5)=40, got {}",
            inputs[0].depth);
    }

    #[test]
    fn test_g3_respects_top_k() {
        let candidates: Vec<_> = (0..10).map(|_i| CycleCandidate {
            hub: 0, length: 3,
            log_profit: 0.05,
            roi_pct: 5.0,
            path: vec![0, 1, 2, 0],
        }).collect();

        let mut edge_info = HashMap::new();
        edge_info.insert((0, 1), EdgeInfo {
            log_rate: 0.01, dex: "r".into(), pool_ref: "p".into(),
            edge_type: 1, fee_rate: 0.003, reserve_in: 100.0,
            synth_hub_idx: None,
        });
        edge_info.insert((1, 2), EdgeInfo {
            log_rate: 0.01, dex: "r".into(), pool_ref: "p".into(),
            edge_type: 1, fee_rate: 0.003, reserve_in: 100.0,
            synth_hub_idx: None,
        });
        edge_info.insert((2, 0), EdgeInfo {
            log_rate: 0.01, dex: "r".into(), pool_ref: "p".into(),
            edge_type: 1, fee_rate: 0.003, reserve_in: 100.0,
            synth_hub_idx: None,
        });

        let inputs = candidates_to_solver_inputs(
            &candidates, &edge_info, &vec![1u8; 9], 3, 0.003, 0.000005, 0.001, 5, 0.0009, &[], 800_000, 0.5);

        assert_eq!(inputs.len(), 5, "Should respect top_k=5");
    }

    #[test]
    fn test_g3_hub_edge_double_tx() {
        let candidates = vec![CycleCandidate {
            hub: 0, length: 3,
            log_profit: 0.05, roi_pct: 5.0,
            path: vec![0, 1, 2, 0],
        }];

        // Edge 1→2 is hub (type=2) = 2 transactions, others direct (type=1)
        let mut et = vec![0u8; 9];
        et[0 * 3 + 1] = 1; // direct
        et[1 * 3 + 2] = 2; // hub = 2 tx
        et[2 * 3 + 0] = 1; // direct

        let mut edge_info = HashMap::new();
        for &(i, j) in &[(0, 1), (1, 2), (2, 0)] {
            edge_info.insert((i, j), EdgeInfo {
                log_rate: 0.01, dex: "r".into(), pool_ref: "p".into(),
                edge_type: 1, fee_rate: 0.003, reserve_in: 100.0,
                synth_hub_idx: None,
            });
        }

        // Post-A7/T2 + Quant F-1.6a: beta is flash-fee only; gamma carries ONE signature
        // (atomic TX) regardless of leg count. Gross share-tip regime folds `(1 - share)`
        // into alpha' while keeping `gamma = base` (share=0.5 @ q_ref=1.0 binds vs 0.001 floor).
        let inputs = candidates_to_solver_inputs(
            &candidates, &edge_info, &et, 3, 0.003, 0.01, 0.001, 30, 0.0009, &[], 800_000, 0.5);

        assert!((inputs[0].beta - 0.0009).abs() < 1e-9,
            "beta should be flash fee only: beta={}", inputs[0].beta);
        assert!((inputs[0].gamma - 0.01).abs() < 1e-9,
            "gamma = one signature base fee (gross share regime), got {}", inputs[0].gamma);
    }

    // ═══════════════════════════════════════════════════════
    // H8: Cycle Deduplication Tests
    // ═══════════════════════════════════════════════════════

    use crate::cycle_dedup::RecentPoolTracker;

    #[test]
    fn test_h8_filter_non_overlapping_basic() {
        let mut tracker = RecentPoolTracker::new(30, 100);

        // Two cycles with different pools
        let cycle1 = CycleInput {
            id: 1, alpha: 0.1, beta: 0.01, gamma: 0.001, depth: 100.0, latency_ms: 1.0,
            path: vec![0, 1, 2, 0],
        };
        let cycle2 = CycleInput {
            id: 2, alpha: 0.08, beta: 0.01, gamma: 0.001, depth: 80.0, latency_ms: 1.0,
            path: vec![3, 4, 5, 3],
        };

        let pools1 = vec!["pool_a".to_string(), "pool_b".to_string()];
        let pools2 = vec!["pool_c".to_string(), "pool_d".to_string()];

        let cycles = vec![cycle1.clone(), cycle2.clone()];
        let pools_per_cycle = vec![pools1, pools2];

        let filtered = filter_non_overlapping_cycles(&cycles, &pools_per_cycle, &mut tracker);

        // Both should be accepted (no overlap)
        assert_eq!(filtered.len(), 2);
        assert_eq!(tracker.len(), 4); // All 4 pools marked as used
    }

    #[test]
    fn test_h8_filter_overlapping_cycles() {
        let mut tracker = RecentPoolTracker::new(30, 100);

        // Two cycles sharing pool_b
        let cycle1 = CycleInput {
            id: 1, alpha: 0.1, beta: 0.01, gamma: 0.001, depth: 100.0, latency_ms: 1.0,
            path: vec![0, 1, 2, 0],
        };
        let cycle2 = CycleInput {
            id: 2, alpha: 0.08, beta: 0.01, gamma: 0.001, depth: 80.0, latency_ms: 1.0,
            path: vec![1, 2, 3, 1], // shares edge with cycle1
        };

        let pools1 = vec!["pool_a".to_string(), "pool_b".to_string()];
        let pools2 = vec!["pool_b".to_string(), "pool_c".to_string()]; // pool_b overlaps!

        let cycles = vec![cycle1.clone(), cycle2.clone()];
        let pools_per_cycle = vec![pools1, pools2];

        let filtered = filter_non_overlapping_cycles(&cycles, &pools_per_cycle, &mut tracker);

        // Only first should be accepted (second conflicts on pool_b)
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].id, 1);
    }

    #[test]
    fn test_h8_filter_multiple_non_overlapping() {
        let mut tracker = RecentPoolTracker::new(30, 100);

        // Three completely independent cycles
        let cycles: Vec<CycleInput> = (0..3).map(|i| CycleInput {
            id: i,
            alpha: 0.05,
            beta: 0.01,
            gamma: 0.001,
            depth: 100.0,
            latency_ms: 1.0,
            path: vec![(i * 3) as u32, (i * 3 + 1) as u32, (i * 3 + 2) as u32, (i * 3) as u32],
        }).collect();

        let pools_per_cycle: Vec<Vec<String>> = vec![
            vec!["p1".to_string(), "p2".to_string()],
            vec!["p3".to_string(), "p4".to_string()],
            vec!["p5".to_string(), "p6".to_string()],
        ];

        let filtered = filter_non_overlapping_cycles(&cycles, &pools_per_cycle, &mut tracker);

        // All three should be accepted (no overlaps)
        assert_eq!(filtered.len(), 3);
        assert_eq!(tracker.len(), 6); // 6 unique pools tracked
    }

    #[test]
    fn test_h8_extract_cycle_pools() {
        use std::collections::HashMap;

        let cycle = CycleInput {
            id: 1, alpha: 0.1, beta: 0.01, gamma: 0.001, depth: 100.0, latency_ms: 1.0,
            path: vec![0, 1, 2, 0],
        };

        let mut edge_info = HashMap::new();
        edge_info.insert((0, 1), EdgeInfo {
            log_rate: 0.01, dex: "ray".into(), pool_ref: "pool_xyz".into(),
            edge_type: 1, fee_rate: 0.003, reserve_in: 100.0,
            synth_hub_idx: None,
        });
        edge_info.insert((1, 2), EdgeInfo {
            log_rate: 0.02, dex: "orca".into(), pool_ref: "pool_abc".into(),
            edge_type: 1, fee_rate: 0.003, reserve_in: 50.0,
            synth_hub_idx: None,
        });
        edge_info.insert((2, 0), EdgeInfo {
            log_rate: 0.02, dex: "ray".into(), pool_ref: "pool_xyz".into(), // duplicate!
            edge_type: 1, fee_rate: 0.003, reserve_in: 200.0,
            synth_hub_idx: None,
        });

        let pools = extract_cycle_pools(&cycle, &edge_info);

        // Should deduplicate: pool_xyz appears twice but only listed once
        assert_eq!(pools.len(), 2);
        assert!(pools.contains(&"pool_xyz".to_string()));
        assert!(pools.contains(&"pool_abc".to_string()));
    }

    #[test]
    fn test_h8_realistic_scenario() {
        // Simulates real arbitrage scenario where multiple cycles compete
        let mut tracker = RecentPoolTracker::new(30, 100);

        // Cycle 1: SOL → WIF → BONK → SOL (uses pool_a, pool_b, pool_c)
        let cycle1 = CycleInput {
            id: 1, alpha: 0.15, beta: 0.02, gamma: 0.002, depth: 500.0, latency_ms: 2.0,
            path: vec![0, 1, 2, 0],
        };
        // Cycle 2: SOL → WIF → POPCAT → SOL (uses pool_a, pool_b, pool_d) - overlaps!
        let cycle2 = CycleInput {
            id: 2, alpha: 0.12, beta: 0.02, gamma: 0.002, depth: 400.0, latency_ms: 2.0,
            path: vec![0, 1, 3, 0],
        };
        // Cycle 3: SOL → BONK → POPCAT → SOL (uses pool_c, pool_d, pool_e) - overlaps with both!
        let cycle3 = CycleInput {
            id: 3, alpha: 0.10, beta: 0.02, gamma: 0.002, depth: 300.0, latency_ms: 2.0,
            path: vec![0, 2, 3, 0],
        };
        // Cycle 4: SOL → MEW → GIGA → SOL (uses pool_f, pool_g, pool_h) - independent!
        let cycle4 = CycleInput {
            id: 4, alpha: 0.08, beta: 0.02, gamma: 0.002, depth: 200.0, latency_ms: 2.0,
            path: vec![0, 4, 5, 0],
        };

        let cycles = vec![cycle1, cycle2, cycle3, cycle4];
        let pools_per_cycle: Vec<Vec<String>> = vec![
            vec!["pool_a".to_string(), "pool_b".to_string(), "pool_c".to_string()],
            vec!["pool_a".to_string(), "pool_b".to_string(), "pool_d".to_string()], // overlaps c1
            vec!["pool_c".to_string(), "pool_d".to_string(), "pool_e".to_string()], // overlaps c1, c2
            vec!["pool_f".to_string(), "pool_g".to_string(), "pool_h".to_string()], // independent
        ];

        let filtered = filter_non_overlapping_cycles(&cycles, &pools_per_cycle, &mut tracker);

        // Should accept c1 (first), reject c2/c3 (overlap), accept c4 (independent)
        assert_eq!(filtered.len(), 2);
        assert_eq!(filtered[0].id, 1);
        assert_eq!(filtered[1].id, 4);
    }

    #[test]
    fn test_k1_alpha_band_filter_before_topk() {
        // [AUDIT-PDF K1] The alpha band must be applied BEFORE the top-k
        // cut: a phantom-alpha cycle sorted first must not consume the
        // solver slot of a legitimate cycle ranked behind it.
        let phantom = CycleCandidate {
            hub: 0, length: 3,
            log_profit: 1.5_f64.ln(), // alpha = 0.50 → above the 0.20 cap
            roi_pct: 50.0,
            path: vec![0, 1, 2, 0],
        };
        let legit = CycleCandidate {
            hub: 0, length: 3,
            log_profit: 0.05_f64.ln_1p(), // alpha ≈ 0.05 → legitimate
            roi_pct: 5.0,
            path: vec![0, 1, 2, 0],
        };
        // Candidates arrive sorted by log_profit desc: phantom first.
        let candidates = vec![phantom, legit];
        let mut edge_info = HashMap::new();
        for (i, j) in [(0usize, 1usize), (1, 2), (2, 0)] {
            edge_info.insert((i, j), EdgeInfo {
                log_rate: 0.01, dex: "r".into(), pool_ref: "p".into(),
                edge_type: 1, fee_rate: 0.003, reserve_in: 100.0,
                synth_hub_idx: None,
            });
        }
        let et = vec![1u8; 9];
        // top_k=1: with filter-after-take the phantom eats the slot and
        // is dropped → 0 inputs. With filter-before-take, legit enters.
        let inputs = candidates_to_solver_inputs(
            &candidates, &edge_info, &et, 3, 0.003, 0.000005, 0.001,
            1, 0.0009, &[], 800_000, 0.5);
        assert_eq!(inputs.len(), 1,
            "K1: legit cycle must enter top_k after phantom is filtered, got {}", inputs.len());
    }

    #[test]
    fn test_c9_cu_gate_drops_over_limit_cycle() {
        // [AUDIT-PDF C9] A cycle whose estimated CU exceeds the declared
        // ComputeUnitLimit would revert on-chain (ProgramFailedToComplete)
        // burning base fee + tip. It must be excluded at input stage.
        // Model: flash 100k + 120k/swap + 30k → 6 swaps = 850k > 800k.
        let mk = |legs: usize| {
            let mut path: Vec<u32> = (0..legs as u32).collect();
            path.push(0);
            CycleCandidate {
                hub: 0, length: legs as u8,
                log_profit: 0.05_f64.ln_1p(),
                roi_pct: 5.0,
                path,
            }
        };
        let mut edge_info = HashMap::new();
        let mut et = vec![0u8; 49]; // 7×7
        for i in 0..6usize {
            let j = if i == 5 { 0 } else { i + 1 };
            edge_info.insert((i, j), EdgeInfo {
                log_rate: 0.01, dex: "r".into(), pool_ref: "p".into(),
                edge_type: 1, fee_rate: 0.003, reserve_in: 100.0,
                synth_hub_idx: None,
            });
            et[i * 7 + j] = 1;
        }
        // 6-swap cycle: cu_est = 100k + 720k + 30k = 850k > 800k → drop
        let over = candidates_to_solver_inputs(
            &[mk(6)], &edge_info, &et, 7, 0.003, 0.000005, 0.001,
            30, 0.0009, &[], 800_000, 0.5);
        assert!(over.is_empty(), "C9: 850k-CU cycle must be excluded at 800k limit");
        // 5-swap cycle: cu_est = 100k + 600k + 30k = 730k ≤ 800k → keep
        let mut ei5 = HashMap::new();
        let mut et5 = vec![0u8; 36];
        for i in 0..5usize {
            let j = if i == 4 { 0 } else { i + 1 };
            ei5.insert((i, j), EdgeInfo {
                log_rate: 0.01, dex: "r".into(), pool_ref: "p".into(),
                edge_type: 1, fee_rate: 0.003, reserve_in: 100.0,
                synth_hub_idx: None,
            });
            et5[i * 6 + j] = 1;
        }
        let under = candidates_to_solver_inputs(
            &[mk(5)], &ei5, &et5, 6, 0.003, 0.000005, 0.001,
            30, 0.0009, &[], 800_000, 0.5);
        assert_eq!(under.len(), 1, "C9: 730k-CU cycle must survive");
    }

    /// [LMAX-CU FIX] The oracle-depth cap must follow the same CU model
    /// as the C9 gate: 100k flash + 120k/swap + 30k overhead.
    #[test]
    fn test_cu_max_swaps_math() {
        assert_eq!(cu_max_swaps(800_000), 5, "800k fits 5 swaps");
        assert_eq!(cu_max_swaps(1_400_000), 10);
        assert_eq!(cu_max_swaps(400_000), 2, "tokyo config: only 2 swaps fit");
        assert_eq!(cu_max_swaps(130_000), 0);
        assert_eq!(cu_max_swaps(0), 0);
    }

    /// [TIP-SHARE FIX + QUANT F-1.6a] The share parameter flows as `(1 - share)`
    /// on gross spread (`alpha' = beta + (1 - share)*(alpha - beta)`, `gamma = base`),
    /// matching `net_after_costs` and execution exactly.
    #[test]
    fn test_tip_share_param_flows_to_encoding() {
        let candidates = vec![CycleCandidate {
            hub: 0,
            length: 3,
            log_profit: 0.05_f64.ln_1p(),
            roi_pct: 5.0,
            path: vec![0, 1, 2, 0],
        }];
        let mut edge_info = HashMap::new();
        for (i, j) in [(0usize, 1usize), (1, 2), (2, 0)] {
            edge_info.insert((i, j), EdgeInfo {
                log_rate: 0.01, dex: "ray".into(), pool_ref: "p".into(),
                edge_type: 1, fee_rate: 0.003, reserve_in: 100.0,
                synth_hub_idx: None,
            });
        }
        let et = vec![1u8; 9];
        let base = 0.000005f64;
        let at = |share: f64| candidates_to_solver_inputs(
            &candidates, &edge_info, &et, 3, 0.003, base, 0.001,
            30, 0.0009, &[], 800_000, share)[0]
            .clone();
        let c50 = at(0.5);
        let c90 = at(0.9);
        let exp50 = 0.0009 + 0.5 * (0.05 - 0.0009);
        let exp90 = 0.0009 + 0.1 * (0.05 - 0.0009);
        assert!((c50.gamma - base).abs() < 1e-12, "gamma=base, got {}", c50.gamma);
        assert!((c90.gamma - base).abs() < 1e-12, "gamma=base, got {}", c90.gamma);
        assert!((c50.alpha - exp50).abs() < 1e-12, "share .5 → alpha={exp50}, got {}", c50.alpha);
        assert!((c90.alpha - exp90).abs() < 1e-12, "share .9 → alpha={exp90}, got {}", c90.alpha);
    }
}
