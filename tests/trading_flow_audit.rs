//! TRADING FLOW AUDIT — Deep precision & subtle bug detection.
//!
//! Targets: price precision, volume accuracy, fee calculations,
//! rounding errors, overflow risks, order of operations bugs,
//! and edge cases that could cause real money loss.
//!
//! Run: cargo test --test trading_flow_audit -- --nocapture

// ═══════════════════════════════════════════════════════
// T1. PRICE PRECISION — Rounding & Floating Point Traps
// ═══════════════════════════════════════════════════════

#[test]
fn t1_cpmm_no_free_money() {
    // Swap A→B then B→A on same pool must NEVER profit (fees eat it)
    let r_a = 1_000_000.0; // 1M reserve
    let r_b = 1_000_000.0;
    let fee = 0.003;
    let amount = 1000.0;

    let out_ab = arb_math::cp_amount_out(amount, r_a, r_b, fee);
    // New reserves after first swap
    let new_r_a = r_a + amount * (1.0 - fee);
    let new_r_b = r_b - out_ab;
    let out_ba = arb_math::cp_amount_out(out_ab, new_r_b, new_r_a, fee);

    assert!(
        out_ba < amount,
        "CRITICAL: Round-trip must LOSE money. In={}, Out={}. Diff={:+.10}",
        amount, out_ba, out_ba - amount
    );
    // Verify loss is approximately 2×fee
    let loss_pct = (1.0 - out_ba / amount) * 100.0;
    assert!(
        loss_pct > 0.5 && loss_pct < 1.0,
        "Loss should be ~0.6% (2×0.3% fee), got {:.4}%",
        loss_pct
    );
}

#[test]
fn t1_cpmm_tiny_amount_no_zero_output() {
    // Very small swaps must still produce non-zero output
    let out = arb_math::cp_amount_out(0.000001, 1_000_000.0, 1_000_000.0, 0.003);
    assert!(
        out > 0.0,
        "Tiny swap must produce non-zero output, got {}",
        out
    );
}

#[test]
fn t1_cpmm_massive_swap_doesnt_exceed_reserves() {
    // Swapping more than exists in pool must not exceed reserve_out
    let r_out = 50000.0;
    let out = arb_math::cp_amount_out(999_999_999.0, 1000.0, r_out, 0.003);
    assert!(
        out < r_out,
        "CRITICAL: Output {} exceeds reserve {}",
        out, r_out
    );
}

#[test]
fn t1_log_rate_sign_matches_direction() {
    // If R_out > R_in → favorable → log_rate > 0
    // If R_out < R_in → unfavorable → log_rate < 0
    // If R_out ≈ R_in → log_rate ≈ -fee (slightly negative)
    let favorable = arb_math::cp_log_rate(0.01, 100.0, 10000.0, 0.003);
    let unfavorable = arb_math::cp_log_rate(0.01, 10000.0, 100.0, 0.003);
    let neutral = arb_math::cp_log_rate(0.01, 1000.0, 1000.0, 0.003);

    assert!(favorable > 0.0, "Favorable rate should be positive: {}", favorable);
    assert!(unfavorable < 0.0, "Unfavorable rate should be negative: {}", unfavorable);
    assert!(neutral < 0.0, "Equal reserves with fee should be slightly negative: {}", neutral);
}

// ═══════════════════════════════════════════════════════
// T2. VOLUME & DEPTH — Sizing Bugs
// ═══════════════════════════════════════════════════════

#[test]
fn t2_solver_never_allocates_more_than_depth() {
    // Even with huge budget, solver must respect pool depth
    let inputs = vec![arb_solver::CycleInput {
        id: 0, alpha: 0.10, beta: 0.003, gamma: 0.002,
        depth: 2.0, // Only 2 SOL available
        latency_ms: 1.0, path: vec![0, 1, 2, 0],
    }];
    let result = arb_solver::solve_mip(&inputs, 1000.0, 5, 0.0001, 10.0);
    if let Some(cycle) = result.cycles.first() {
        assert!(
            cycle.quantity_sol <= 2.01, // depth + tiny float margin
            "CRITICAL: Allocated {:.4} SOL but depth is only 2.0",
            cycle.quantity_sol
        );
    }
}

#[test]
fn t2_solver_never_allocates_more_than_budget() {
    let inputs: Vec<_> = (0..10).map(|i| arb_solver::CycleInput {
        id: i, alpha: 0.05, beta: 0.003, gamma: 0.002,
        depth: 100.0, latency_ms: 1.0, path: vec![0, 1, 2, 0],
    }).collect();
    let budget = 5.0;
    let result = arb_solver::solve_mip(&inputs, budget, 10, 0.0001, 100.0);
    let total: f64 = result.cycles.iter().map(|c| c.quantity_sol).sum();
    assert!(
        total <= budget + 0.01,
        "CRITICAL: Total allocation {:.4} exceeds budget {:.4}",
        total, budget
    );
}

#[test]
fn t2_flash_loan_repay_always_exceeds_borrow() {
    // For any amount, repay must be strictly greater than borrow
    for &amount in &[1_000, 1_000_000, 1_000_000_000, 100_000_000_000u64] {
        let pairs = vec![("A".into(), "B".into())];
        let plan = arb_executor::build_tx_plan(&pairs, amount, 10_000, "TIP", 800_000, 0).unwrap();
        let mut saw_borrow = false;
        let mut saw_repay = false;
        for instr in plan.instructions {
            match instr {
                arb_executor::tx_builder::TxInstruction::FlashBorrow { .. } => {
                    assert!(!saw_repay, "Borrow must come before Repay");
                    saw_borrow = true;
                }
                arb_executor::tx_builder::TxInstruction::FlashRepay { .. } => {
                    assert!(saw_borrow, "Repay must come after Borrow");
                    saw_repay = true;
                }
                arb_executor::tx_builder::TxInstruction::JitoTip { .. } => {
                    assert!(saw_repay, "Tip must come after Repay");
                }
                arb_executor::tx_builder::TxInstruction::DexRouterSwap { ref program_id, .. } => {
                    assert!(
                        program_id.is_empty(),
                        "1adc8de [TST-01]: DexRouterSwap is a venue-resolved Direct-CPI carrier \
                         (program_id must be empty, got '{}')",
                        program_id
                    );
                    assert_ne!(
                        program_id,
                        "6m2CDdhRgxpH4WjvdzxAYbGxwdGUz5MziiL5jek2kBma",
                        "Must never reference dead OKX router program"
                    );
                }
                _ => {}
            }
        }
        assert!(saw_borrow, "Must have seen a borrow");
        assert!(saw_repay, "Must have seen a repay");
        let fee_actual = plan.flash_repay_amount - plan.flash_borrow_amount;
        let fee_expected = (amount + 99_999) / 100_000; // integer ceil of amount×1e-5 (0.1 bp)
        assert_eq!(fee_actual, fee_expected, "Fee mismatch for amount {}", amount);
    }
}

// ═══════════════════════════════════════════════════════
// T3. FEE CALCULATION — Off-by-one & Compounding
// ═══════════════════════════════════════════════════════

#[test]
fn t3_fee_compounding_not_additive() {
    // Two 0.3% fees is NOT 0.6%, it's 1-(1-0.003)² = 0.5991%
    let r = 1_000_000.0;
    let amount = 1000.0;

    // Single swap with 0.6% fee
    let single = arb_math::cp_amount_out(amount, r, r, 0.006);

    // Two swaps with 0.3% each
    let first = arb_math::cp_amount_out(amount, r, r, 0.003);
    let second = arb_math::cp_amount_out(first, r - first, r + amount * 0.997, 0.003);

    // They should NOT be equal (compounding effect)
    assert!(
        (single - second).abs() > 0.001,
        "Fee compounding should differ from additive: single={}, double={}",
        single, second
    );
}

#[test]
fn t3_synthetic_edge_double_fee() {
    // Synthetic edge (A→HUB→B) must account for TWO pool fees
    // W_synth = W[A,HUB] + W[HUB,B] + penalty
    // Each W already includes ONE fee, so total = 2 fees + penalty
    let bids = vec![100.0, 50.0, 200.0]; // tokens 0,1,2
    let asks = vec![101.0, 51.0, 201.0];
    let fees = vec![0.003, 0.003, 0.003];
    let (w, et) = arb_graph::build_log_matrix_from_vectors(&bids, &asks, &fees, 3);

    // Check that W[1,2] (synthetic via hub 0) includes double fee
    let w12 = w[1 * 3 + 2];
    // Direct rate without fee: ln(50/201)
    let direct_no_fee = (50.0_f64 / 201.0).ln();
    // With double fee: should be less than direct_no_fee
    assert!(
        w12 < direct_no_fee,
        "Synthetic rate must be less than fee-free rate: synth={}, nofee={}",
        w12, direct_no_fee
    );
    assert_eq!(et[1 * 3 + 2], 2, "Should be marked as hub route");
}

#[test]
fn t3_pipeline_beta_matches_actual_fees() {
    // [FEE-AUDIT A7] beta = kamino flash fee ONLY — pool fees are already
    // netted inside each edge's `log_rate` (charging them in beta was the
    // pre-A7 double-fee bug this test once asserted).
    let candidates = vec![arb_tropical::CycleCandidate {
        hub: 0, length: 3, log_profit: 0.05, roi_pct: 5.0, path: vec![0, 1, 2, 0],
    }];
    let mut edge_info = std::collections::HashMap::new();
    for &(i, j) in &[(0, 1), (1, 2), (2, 0)] {
        edge_info.insert((i, j), arb_graph::EdgeInfo {
            log_rate: 0.02, dex: "ray".into(), pool_ref: "p".into(),
            edge_type: 1, fee_rate: 0.003, reserve_in: 100.0,
            synth_hub_idx: None,
        });
    }
    let et = vec![1u8; 9]; // all direct = 1 tx each → 3 total
    let inputs = arb_graph::pipeline::candidates_to_solver_inputs(
        &candidates, &edge_info, &et, 3, 0.003, 0.000005, 0.001, 30, 0.0009, &[], 800_000, 0.5);

    let beta = inputs[0].beta;
    let expected_beta = 0.0009; // kamino_flash_fee_rate, nothing else
    assert!(
        (beta - expected_beta).abs() < 1e-10,
        "Beta mismatch: got {}, expected {} (flash fee only, pool fees live in log_rate)",
        beta, expected_beta
    );
}

// ═══════════════════════════════════════════════════════
// T4. CYCLE DETECTION — False Positives & Negatives
// ═══════════════════════════════════════════════════════

#[test]
fn t4_self_loop_never_profitable() {
    // W[i,i] = NEG_INF → diagonal of W^L should never be > 0
    let n = 4;
    let mut w = vec![arb_math::NEG_INF; n * n];
    // Set all off-diagonal to 0 (neutral rate)
    for i in 0..n {
        for j in 0..n {
            if i != j { w[i * n + j] = 0.0; }
        }
    }
    // W[i,i] should still be NEG_INF (set by graph builder)
    let candidates = arb_tropical::scan_all_lengths(&w, n, 3, 8, 0.0);
    // With all rates = 1.0 (log 0), no cycle should be profitable
    assert!(
        candidates.is_empty(),
        "Neutral rates should produce 0 profitable cycles"
    );
}

#[test]
fn t4_known_triangle_exact_roi() {
    // Construct a triangle with EXACT known ROI
    // rates: 1.02, 1.03, 1.01 → product = 1.061106 → ROI = 6.11%
    let n = 3;
    let mut w = vec![arb_math::NEG_INF; n * n];
    w[0 * n + 1] = 1.02_f64.ln();
    w[1 * n + 2] = 1.03_f64.ln();
    w[2 * n + 0] = 1.01_f64.ln();

    let expected_product: f64 = 1.02 * 1.03 * 1.01;
    let expected_roi = (expected_product - 1.0) * 100.0;
    let expected_log = expected_product.ln();

    let candidates = arb_tropical::scan_all_lengths(&w, n, 3, 3, 0.0);
    assert!(!candidates.is_empty());

    let best = &candidates[0];
    assert!(
        (best.log_profit - expected_log).abs() < 1e-10,
        "Log profit mismatch: got {}, expected {}",
        best.log_profit, expected_log
    );
    assert!(
        (best.roi_pct - expected_roi).abs() < 0.01,
        "ROI mismatch: got {:.4}%, expected {:.4}%",
        best.roi_pct, expected_roi
    );
}

#[test]
fn t4_barely_unprofitable_not_detected() {
    // Rate product = 0.9999 (just under 1.0) → should NOT be detected
    let n = 3;
    let mut w = vec![arb_math::NEG_INF; n * n];
    // 0.9999^(1/3) ≈ 0.999967 per edge
    let edge_rate = 0.9999_f64.powf(1.0 / 3.0);
    w[0 * n + 1] = edge_rate.ln();
    w[1 * n + 2] = edge_rate.ln();
    w[2 * n + 0] = edge_rate.ln();

    let candidates = arb_tropical::scan_all_lengths(&w, n, 3, 3, 0.0);
    assert!(
        candidates.is_empty(),
        "Product 0.9999 (loss) should NOT be detected as profitable"
    );
}

// ═══════════════════════════════════════════════════════
// T5. SLIPPAGE — Underestimation Risk
// ═══════════════════════════════════════════════════════

#[test]
fn t5_slippage_increases_with_size() {
    // Slippage must be strictly monotonically increasing with order size
    let sizes = [0.01, 0.1, 1.0, 10.0, 100.0, 1000.0];
    let mut prev_slip = 0.0;
    for &size in &sizes {
        let slip = arb_math::amm_slippage_bps(size, 10_000.0, 10_000.0, 0.003);
        assert!(
            slip >= prev_slip,
            "Slippage must increase: size={}, slip={}, prev={}",
            size, slip, prev_slip
        );
        prev_slip = slip;
    }
}

#[test]
fn t5_slippage_10pct_of_pool_is_significant() {
    // Swapping 10% of a pool should produce meaningful slippage (>80 bps)
    let slip = arb_math::amm_slippage_bps(1000.0, 10_000.0, 10_000.0, 0.003);
    assert!(
        slip > 80.0,
        "10% of pool should have >80 bps slippage, got {:.1} bps",
        slip
    );
}

#[test]
fn t5_model_slippage_never_negative() {
    let model = arb_math::SlippageModel::default();
    // Test with various inputs — slippage must never be negative
    for &(order, depth) in &[(0.0, 100.0), (100.0, 0.0), (0.0, 0.0), (100.0, 100.0)] {
        let s = model.total_slippage_bps(order, depth, 50.0, 10.0, 10.0, false, 0.001);
        assert!(s >= 0.0, "Slippage must be ≥0: order={}, depth={}, got {}", order, depth, s);
    }
}

// ═══════════════════════════════════════════════════════
// T6. OVERFLOW & PRECISION — Extreme Values
// ═══════════════════════════════════════════════════════

#[test]
fn t6_huge_reserves_no_overflow() {
    // Max Solana supply: ~590M SOL × 1e9 lamports ≈ 5.9e17
    let huge = 5.9e17;
    let out = arb_math::cp_amount_out(1e9, huge, huge, 0.003);
    assert!(out.is_finite(), "Huge reserves must not overflow: out={}", out);
    assert!(out > 0.0);

    let log = arb_math::cp_log_rate(1e9, huge, huge, 0.003);
    assert!(log.is_finite(), "Log rate must not overflow: log={}", log);
}

#[test]
fn t6_tiny_reserves_no_nan() {
    // Near-zero reserves
    let out = arb_math::cp_amount_out(0.001, 0.001, 0.001, 0.003);
    assert!(!out.is_nan(), "Tiny reserves must not produce NaN");
    assert!(out.is_finite());
}

#[test]
fn t6_neg_inf_addition_safe() {
    // #11: NEG_INF is a true -inf absorbing sentinel — dead + dead must
    // stay dead, and dead + finite must stay dead too.
    let a = arb_math::NEG_INF;
    let b = arb_math::NEG_INF;
    let sum = a + b;
    assert!(arb_math::is_dead_edge(sum),
        "Double NEG_INF sum should be caught: sum={}", sum);
    assert!(arb_math::is_dead_edge(a + 5.0),
        "NEG_INF + finite edge weight must stay dead");
}

#[test]
fn t6_flash_loan_large_amount_no_overflow() {
    // 500 SOL = 500_000_000_000 lamports
    let pairs = vec![("A".into(), "B".into())];
    let plan = arb_executor::build_tx_plan(&pairs, 500_000_000_000, 1_000_000, "TIP", 800_000, 0).unwrap();
    assert!(plan.flash_repay_amount > plan.flash_borrow_amount);
    // Fee should be 500B × 0.00001 (0.1 bp) = 5M lamports
    let fee = plan.flash_repay_amount - plan.flash_borrow_amount;
    assert_eq!(fee, 5_000_000, "Fee for 500 SOL should be 0.005 SOL");
}

// ═══════════════════════════════════════════════════════
// T7. VWAP & BOOK — Order Book Edge Cases
// ═══════════════════════════════════════════════════════

#[test]
fn t7_vwap_partial_fill() {
    // Order larger than book depth → partial fill
    let levels = vec![(100.0, 5.0)]; // 500 USDT depth
    let (vwap, filled, depth, consumed) = arb_math::compute_vwap(1000.0, &levels);
    assert!((filled - 500.0).abs() < 0.01, "Should only fill 500, got {}", filled);
    assert_eq!(consumed, 1);
    assert!((vwap - 100.0).abs() < 0.01);
    assert!((depth - 500.0).abs() < 0.01);
}

#[test]
fn t7_vwap_descending_prices_detects_spread() {
    // Levels should be price-ordered; if we get crossed levels, VWAP still works
    let levels = vec![(100.0, 10.0), (99.0, 10.0)]; // abnormal: price decreasing
    let (vwap, filled, _, _) = arb_math::compute_vwap(1500.0, &levels);
    assert!(vwap > 0.0);
    assert!((filled - 1500.0).abs() < 0.01 || filled < 1500.0);
}

#[test]
fn t7_gate_rejects_old_data() {
    let gate = arb_gate::PreTradeChecker { max_book_age_ms: 500, ..Default::default() };
    let levels = vec![(100.0, 100.0)];
    let r = gate.check(1.0, 100.0, 0.0, 0.0, 100.0, 100.0, Some(&levels), 1000, 0.0);
    assert!(!r.passed);
    assert_eq!(r.reject_code, "STALE_BOOK");
}

// ═══════════════════════════════════════════════════════
// T8. PROFIT CALCULATION — End-to-End Money Math
// ═══════════════════════════════════════════════════════

#[test]
fn t8_pnl_net_accounts_for_all_costs() {
    // PnL = (alpha - beta) × q - gamma
    // Must be positive only if gross profit > all costs
    let alpha = 0.05; // 5% gross profit
    let beta = 0.009; // 0.3% × 3 swaps
    let gamma = 0.002; // gas + tip
    let q = 1.0; // 1 SOL

    let pnl = (alpha - beta) * q - gamma;
    assert!(pnl > 0.0, "Should be profitable: pnl={}", pnl);
    assert!(((pnl as f64) - 0.039).abs() < 0.001, "PnL should be ~0.039 SOL, got {}", pnl);
}

#[test]
fn t8_kamino_fee_reduces_profit() {
    // After flash loan: real profit = gross_pnl - kamino_fee - jito_tip - gas
    let borrow = 10.0; // 10 SOL
    let gross_return = 10.05; // 0.5% gross profit
    let kamino_fee = borrow * 0.00001; // 0.1 bp = 0.0001 SOL
    let jito_tip = 0.001;
    let gas = 0.000005;

    let net = gross_return - borrow - kamino_fee - jito_tip - gas;
    assert!(
        net > 0.0,
        "Should still be profitable after fees: net={:.6} SOL",
        net
    );
    assert!(
        net < 0.05,
        "Net should be less than gross: net={:.6}",
        net
    );
}

#[test]
fn t8_risk_tracks_cumulative_pnl_correctly() {
    let mut risk = arb_gate::RiskManager::new(10.0, 0.5, 5, 10_000);
    risk.record_cycle(0.05, 10.05);
    risk.record_cycle(-0.02, 10.03);
    risk.record_cycle(0.10, 10.13);
    risk.record_cycle(-0.01, 10.12);

    let expected_pnl = 0.05 - 0.02 + 0.10 - 0.01;
    assert!(
        (risk.total_pnl() - expected_pnl).abs() < 1e-10,
        "Cumulative PnL mismatch: got {}, expected {}",
        risk.total_pnl(), expected_pnl
    );
    assert!((risk.balance() - 10.12).abs() < 1e-10);
    assert!((risk.win_rate_pct() - 50.0).abs() < 0.01); // 2 wins / 4 total
}
