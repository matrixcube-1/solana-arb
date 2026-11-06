//! FLAW VERIFICATION — Confirms every F1-F20 fix is active and working.
//! If ANY of these tests fail, a critical flaw has regressed.

// ═══════════════════════════════════════════════════════
// F1: PnL now includes realistic gamma (tip estimate)
// ═══════════════════════════════════════════════════════

#[test]
fn flaw_f1_gamma_includes_tip_estimate() {
    let candidates = vec![arb_tropical::CycleCandidate {
        hub: 0, length: 3, log_profit: 0.05, roi_pct: 5.0, path: vec![0, 1, 2, 0],
    }];
    let mut ei = std::collections::HashMap::new();
    for &(i, j) in &[(0, 1), (1, 2), (2, 0)] {
        ei.insert((i, j), arb_graph::EdgeInfo {
            log_rate: 0.02, dex: "r".into(), pool_ref: "p".into(),
            edge_type: 1, fee_rate: 0.003, reserve_in: 100.0,
            synth_hub_idx: None,
        });
    }
    let inputs = arb_graph::pipeline::candidates_to_solver_inputs(
        &candidates, &ei, &vec![1u8; 9], 3, 0.003, 0.000005, 0.00004, 30, 0.0009, &[], 800_000, 0.5);
    let gamma = inputs[0].gamma;
    let alpha = inputs[0].alpha;
    // [FEE-AUDIT T1b] Share-tip regime: the tip is encoded in alpha'
    // (α' = (α−β)/k + β, k=1.5), and gamma carries ONE signature fee
    // divided by k — not n_txs signatures, not the old JX/M4
    // [tip, 100×tip] clamp this test used to assert. With α≈0.0513,
    // β=0.0009, depth=100 SOL the share branch binds (estimated tip
    // ~1.68 SOL >> 0.00004 floor), so gamma = base/k.
    let k = 1.5f64;
    assert!(
        (gamma - 0.000005 / k).abs() < 1e-9,
        "gamma = one signature / 1.5 under share regime, got {gamma}"
    );
    // alpha' carries the share scaling: (α−β)/k + β.
    let raw_alpha = 0.05f64.exp() - 1.0;
    let expected_alpha = (raw_alpha - 0.0009) / k + 0.0009;
    assert!(
        (alpha - expected_alpha).abs() < 1e-9,
        "alpha' = (α−β)/1.5 + β, got {alpha} expected {expected_alpha}"
    );
}

// ═══════════════════════════════════════════════════════
// F3: Flash fee (0.1bp, on-chain flashLoanFeeSf) included in beta
// ═══════════════════════════════════════════════════════

#[test]
fn flaw_f3_beta_includes_kamino_flash_fee() {
    let candidates = vec![arb_tropical::CycleCandidate {
        hub: 0, length: 3, log_profit: 0.05, roi_pct: 5.0, path: vec![0, 1, 2, 0],
    }];
    let mut ei = std::collections::HashMap::new();
    for &(i, j) in &[(0, 1), (1, 2), (2, 0)] {
        ei.insert((i, j), arb_graph::EdgeInfo {
            log_rate: 0.02, dex: "r".into(), pool_ref: "p".into(),
            edge_type: 1, fee_rate: 0.003, reserve_in: 100.0,
            synth_hub_idx: None,
        });
    }
    let inputs = arb_graph::pipeline::candidates_to_solver_inputs(
        &candidates, &ei, &vec![1u8; 9], 3, 0.003, 0.000005, 0.001, 30, 0.0009, &[], 800_000, 0.5);
    let beta = inputs[0].beta;
    // [FEE-AUDIT A7] beta is the Kamino flash fee ONLY. Pool fees are
    // already netted inside each edge's `log_rate` at build time —
    // folding them into beta charged the DEX fee twice (the old
    // 0.0099 assertion encoded that double-charge).
    assert!(
        (beta - 0.0009).abs() < 1e-12,
        "beta = kamino_flash_fee_rate exactly, got {beta}"
    );
}

// ═══════════════════════════════════════════════════════
// F4: Breakeven (pnl=0) is NOT a failure
// ═══════════════════════════════════════════════════════

#[test]
fn flaw_f4_breakeven_not_failure() {
    let mut rm = arb_gate::RiskManager::new(10.0, 0.5, 2, 60_000);
    rm.record_cycle(0.0, 10.0); // breakeven
    rm.record_cycle(0.0, 10.0); // breakeven again
    let (ok, reason) = rm.can_trade();
    assert!(ok, "Two breakevens should NOT trigger cooldown: reason={}", reason);
    assert_eq!(rm.win_rate_pct(), 100.0, "Breakeven should count as win");
}

// ═══════════════════════════════════════════════════════
// F5: Rate limit prevents rapid-fire sends
// ═══════════════════════════════════════════════════════

#[test]
fn flaw_f5_rate_limit_variable_exists_in_main() {
    let content = std::fs::read_to_string("src/hot_loop.rs").unwrap();
    assert!(content.contains("last_bundle_sent_ms"), "F5: Rate limit variable must exist");
    // M2 fix made the limit configurable (`bundle_rate_limit_ms`,
    // default 200 ms) — the hardcoded `< 1000` check no longer exists.
    // Assert the gate expression that replaced it.
    assert!(
        content.contains("bundle_rate_limit_ms") && content.contains("< rate_limit_ms"),
        "F5: configurable rate-limit gate must exist (bundle_rate_limit_ms + < rate_limit_ms)"
    );
}

// ═══════════════════════════════════════════════════════
// F6: Balance check before send
// ═══════════════════════════════════════════════════════

#[test]
fn flaw_f6_balance_check_in_main() {
    let content = std::fs::read_to_string("src/hot_loop.rs").unwrap();
    assert!(content.contains("min_balance_for_tx"), "F6: Balance check variable must exist");
    assert!(content.contains("Insufficient for gas+tip"), "F6: Balance warning must exist");
}

// ═══════════════════════════════════════════════════════
// F7+F17: No unwrap() on SystemTime in production code
// ═══════════════════════════════════════════════════════

#[test]
fn flaw_f7_f17_no_unwrap_on_system_time() {
    for file in &[
        "crates/arb-gate/src/risk_manager.rs",
        "crates/arb-graph/src/snapshot.rs",
    ] {
        let content = std::fs::read_to_string(file).unwrap();
        let lines: Vec<&str> = content.lines()
            .filter(|l| l.contains("UNIX_EPOCH"))
            .collect();
        for line in &lines {
            assert!(!line.contains(".unwrap()") || line.contains("unwrap_or"),
                "F7/F17: Found .unwrap() on SystemTime in {}: {}", file, line.trim());
        }
    }
}

// ═══════════════════════════════════════════════════════
// F11+F20: fee_rate clamped in ALL math functions
// ═══════════════════════════════════════════════════════

#[test]
fn flaw_f11_f20_negative_fee_rejected() {
    // #21: a negative fee is corrupt decode data — the trade is dead
    // (zero output), not clamped into a plausible-looking one.
    let out_neg = arb_math::cp_amount_out(1.0, 1000.0, 1000.0, -0.5);
    assert_eq!(out_neg, 0.0,
        "Negative fee must reject the trade: neg_out={}", out_neg);
    // And the rate must be a dead edge, never fake profit.
    let rate = arb_math::cp_log_rate(1.0, 1000.0, 1000.0, -0.5);
    assert!(arb_math::is_dead_edge(rate));
}

#[test]
fn flaw_f11_f20_excessive_fee_rejected() {
    // #21: a fee > 50% is corrupt decode data — reject, don't normalise.
    let out_high = arb_math::cp_amount_out(1.0, 1000.0, 1000.0, 0.99);
    assert_eq!(out_high, 0.0,
        "Fee > 50% must reject the trade: high_out={}", out_high);
    let rate = arb_math::cp_log_rate_approx(1000.0, 1000.0, 0.99);
    assert!(arb_math::is_dead_edge(rate));
}

#[test]
fn flaw_f20_approx_no_nan_on_bad_fee() {
    let rate = arb_math::cp_log_rate_approx(1000.0, 1000.0, 1.5);
    assert!(!rate.is_nan(), "F20: cp_log_rate_approx must never return NaN");
    // #21: a corrupt fee now yields a dead edge (not a clamped rate).
    assert!(arb_math::is_dead_edge(rate), "F20: corrupt fee must be a dead edge, got {}", rate);
}

#[test]
fn flaw_f20_slippage_no_nan_on_bad_fee() {
    let slip = arb_math::amm_slippage_bps(1.0, 1000.0, 1000.0, 2.0);
    assert!(!slip.is_nan(), "F20: slippage must never return NaN");
    // #21: corrupt fee fails closed with infinite slippage → gate NOGO.
    assert!(slip.is_infinite(), "F20: corrupt fee must fail closed, got {}", slip);
}

// ═══════════════════════════════════════════════════════
// F16: Gate IS called in the hot loop (src/hot_loop.rs since #22)
// ═══════════════════════════════════════════════════════

#[test]
fn flaw_f16_gate_called_in_main() {
    let content = std::fs::read_to_string("src/hot_loop.rs").unwrap();
    // [FIX-2] `check_exact` = `check` + optional exact-PnL criterion.
    assert!(
        content.contains("amm_gate.check(") || content.contains("amm_gate.check_exact("),
        "F16: Gate must be called in main loop"
    );
    assert!(content.contains("gate_result.passed"), "F16: Gate result must be checked");
    assert!(content.contains("NOGO"), "F16: NOGO handling must exist");
}

#[test]
fn flaw_f16_gate_wont_reject_all() {
    // AMM-mode gate with min_levels=0 should PASS for valid quantities
    // [issue #3] skip_cold_start_cycles=false keeps the legacy √ proxy
    // fallback when exact=None — the test exercises that proxy path.
    let gate = arb_gate::PreTradeChecker {
        min_levels: 0,
        min_wall_usd: 0.0,
        max_slippage_bps: 500.0,
        skip_cold_start_cycles: false,
        ..arb_gate::PreTradeChecker::default()
    };
    // 1e9 pool_depth: a deep pool — the AMM slippage ratio is ~0 so the
    // gate should pass, same as the old best_price×1000 proxy did.
    let result = gate.check(1.0, 150.0, 0.0, 0.0, 1.0, 1.0, Some(&[]), 0, 1e9);
    assert!(result.passed, "AMM-mode gate should PASS valid input: {}", result.reject_code);
}

#[test]
fn flaw_f16_gate_still_catches_fat_finger() {
    let gate = arb_gate::PreTradeChecker {
        min_levels: 0,
        min_wall_usd: 0.0,
        ..arb_gate::PreTradeChecker::default()
    };
    let result = gate.check(999.0, 150000.0, 0.0, 0.0, 1.0, 1.0, Some(&[]), 0, 1e9);
    assert!(!result.passed, "Gate must still catch fat finger");
    assert_eq!(result.reject_code, "FAT_FINGER_QTY");
}

// ═══════════════════════════════════════════════════════
// F18: No depth = cycle excluded
// ═══════════════════════════════════════════════════════

#[test]
fn flaw_f18_no_depth_excludes_cycle() {
    let candidates = vec![arb_tropical::CycleCandidate {
        hub: 0, length: 3, log_profit: 0.05, roi_pct: 5.0, path: vec![0, 1, 2, 0],
    }];
    // Empty edge_info = no depth data for any edge
    let inputs = arb_graph::pipeline::candidates_to_solver_inputs(
        &candidates, &std::collections::HashMap::new(), &vec![1u8; 9], 3,
        0.003, 0.000005, 0.001, 30, 0.0009, &[], 800_000, 0.5);
    assert!(inputs.is_empty(), "F18: Cycles with no depth info must be excluded");
}

// ═══════════════════════════════════════════════════════
// PROGRAM IDS — Double verification
// ═══════════════════════════════════════════════════════

#[test]
fn flaw_program_ids_verified() {
    assert_eq!(arb_executor::tx_builder::KAMINO_PROGRAM,
        "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD");
    assert_eq!(arb_executor::tx_builder::DEX_ROUTER_PROGRAM,
        "6m2CDdhRgxpH4WjvdzxAYbGxwdGUz5MziiL5jek2kBma");
    assert_eq!(arb_executor::tx_builder::KAMINO_MARKET,
        "7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF");
    assert_eq!(arb_executor::tx_builder::KAMINO_BORROW_IX_INDEX, 2);
}

// ═══════════════════════════════════════════════════════
// NO DEGRADATION — Core math still passes
// ═══════════════════════════════════════════════════════

#[test]
fn no_degradation_cpmm_invariant() {
    for &amount in &[0.001, 0.01, 0.1, 1.0, 10.0, 100.0] {
        let r_in = 1000.0_f64;
        let r_out = 50000.0_f64;
        let out = arb_math::cp_amount_out(amount, r_in, r_out, 0.003);
        let eff = amount * 0.997;
        let k_before = r_in * r_out;
        let k_after = (r_in + eff) * (r_out - out);
        assert!((k_before - k_after).abs() / k_before < 1e-10,
            "CPMM invariant broken for amount={}", amount);
    }
}

#[test]
fn no_degradation_tropical_detects_known_cycle() {
    let n = 3;
    let mut w = vec![arb_math::NEG_INF; n * n];
    w[0 * n + 1] = 1.02_f64.ln();
    w[1 * n + 2] = 1.03_f64.ln();
    w[2 * n + 0] = 1.01_f64.ln();
    let candidates = arb_tropical::scan_all_lengths(&w, n, 3, 3, 0.0);
    assert!(!candidates.is_empty(), "Known profitable cycle must be detected");
    let expected = (1.02 * 1.03 * 1.01_f64).ln();
    assert!((candidates[0].log_profit - expected).abs() < 1e-10);
}

#[test]
fn no_degradation_solver_selects_profitable() {
    let inputs = vec![arb_solver::CycleInput {
        id: 0, alpha: 0.05, beta: 0.0099, gamma: 0.002,
        depth: 5.0, latency_ms: 1.0, path: vec![0, 1, 2, 0],
    }];
    let result = arb_solver::solve_mip(&inputs, 10.0, 5, 0.0001, 5.0);
    assert!(!result.cycles.is_empty(), "Profitable cycle must be selected");
    assert!(result.cycles[0].pnl_net_sol > 0.0);
}

#[test]
fn no_degradation_flash_fee_01bps() {
    // [FEE-AUDIT] Real Kamino fee measured on-chain: flashLoanFeeSf = 1e-5
    // = 0.1 bp (not the 9 bps the old constant asserted — it overcharged
    // 90×). 0.1 bp of 1 SOL = 10,000 lamports.
    let pairs = vec![("A".into(), "B".into())];
    let plan = arb_executor::build_tx_plan(&pairs, 1_000_000_000, 10_000, "T", 800_000, 0).unwrap();
    assert_eq!(plan.flash_repay_amount - plan.flash_borrow_amount, 10_000,
        "Flash fee must be exactly 0.1bp of 1 SOL = 10,000 lamports");
}
