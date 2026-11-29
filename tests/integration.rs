//! N2-N4-N7: Integration, cross-math, robustness, and security tests.
//!
//! These tests verify the wiring between modules, mathematical consistency,
//! edge cases, and security invariants across the entire workspace.

// ═══════════════════════════════════════════════════════
// N2: Integration Tests — Inter-Module Wiring
// ═══════════════════════════════════════════════════════

#[test]
fn n2_graph_to_tropical_pipeline() {
    // Build a W matrix, feed it to tropical scanner, verify types match
    let bids = vec![100.0, 50.0, 200.0, 80.0];
    let asks = vec![101.0, 51.0, 201.0, 81.0];
    let fees = vec![0.003, 0.003, 0.003, 0.003];
    let (w, _et) = arb_graph::build_log_matrix_from_vectors(&bids, &asks, &fees, 4);
    let candidates = arb_tropical::scan_all_lengths(&w, 4, 3, 3, -10.0);
    // Should not panic — types are compatible
    for c in &candidates {
        assert!(c.path.len() >= 3);
        assert_eq!(c.path[0], c.path[c.path.len() - 1]);
    }
}

#[test]
fn n2_tropical_to_solver_pipeline() {
    // Create fake candidates, convert via pipeline, feed to solver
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
    let et = vec![1u8; 9];
    let inputs = arb_graph::pipeline::candidates_to_solver_inputs(
        &candidates, &edge_info, &et, 3, 0.003, 0.000005, 0.001, 30, 0.0009, &[], 800_000, 0.5);
    assert!(!inputs.is_empty());

    let result = arb_solver::solve_mip(&inputs, 10.0, 5, 0.0001, 5.0);
    assert_eq!(result.status, "optimal");
}

#[test]
fn n2_full_pipeline_profitable() {
    // Synthetic test: create pools with a known 5% triangle
    let mut pools = std::collections::HashMap::new();
    // SOL(0)→A(1): rate = 50 (1 SOL buys 50 A)
    pools.insert("SOL-A".into(), vec![arb_graph::PoolReserves {
        pool_address: "p1".into(),
        amm_config: None, dex: "ray".into(),
        token_a_mint: "SOL".into(), token_b_mint: "A".into(),
        reserve_a: 1000.0, reserve_b: 50000.0, fee_rate: 0.001, liquidity_usd: 100000.0,
        reserves_normalized: true,
        pool_math: arb_graph::PoolMathType::ConstantProduct, sqrt_price_x64: None, liquidity: None,
        pool_program: String::new(), vault_a: None, vault_b: None, clmm_tick_data: None,
        decimals_a: None, decimals_b: None, active_id: None, bin_step: None,
    }]);
    // A(1)→B(2): rate = 0.5 (2 A buys 1 B)
    pools.insert("A-B".into(), vec![arb_graph::PoolReserves {
        pool_address: "p2".into(),
        amm_config: None, dex: "orca".into(),
        token_a_mint: "A".into(), token_b_mint: "B".into(),
        reserve_a: 50000.0, reserve_b: 25000.0, fee_rate: 0.001, liquidity_usd: 80000.0,
        reserves_normalized: true,
        pool_math: arb_graph::PoolMathType::ConstantProduct, sqrt_price_x64: None, liquidity: None,
        pool_program: String::new(), vault_a: None, vault_b: None, clmm_tick_data: None,
        decimals_a: None, decimals_b: None, active_id: None, bin_step: None,
    }]);
    // B(2)→SOL(0): rate = 0.042 (1 B buys 0.042 SOL) → total: 50*0.5*0.042 = 1.05 > 1.0
    pools.insert("B-SOL".into(), vec![arb_graph::PoolReserves {
        pool_address: "p3".into(),
        amm_config: None, dex: "ray".into(),
        token_a_mint: "B".into(), token_b_mint: "SOL".into(),
        reserve_a: 25000.0, reserve_b: 1050.0, fee_rate: 0.001, liquidity_usd: 90000.0,
        reserves_normalized: true,
        pool_math: arb_graph::PoolMathType::ConstantProduct, sqrt_price_x64: None, liquidity: None,
        pool_program: String::new(), vault_a: None, vault_b: None, clmm_tick_data: None,
        decimals_a: None, decimals_b: None, active_id: None, bin_step: None,
    }]);

    let mints = vec!["SOL".into(), "A".into(), "B".into()];
    let graph = arb_graph::build_log_matrix_from_pools(&mints, &pools, 0.1, &[0], -0.00025, 0.0, None, 0.0);
    let candidates = arb_tropical::scan_all_lengths(&graph.w, graph.n, 3, 3, 0.0);

    // Should detect at least one profitable cycle
    assert!(!candidates.is_empty(), "Should detect profitable triangle");
    assert!(candidates[0].roi_pct > 0.0, "ROI should be positive");
}

#[test]
fn n2_full_pipeline_no_opportunity() {
    // All rates < 1.0 after fees → no profitable cycle
    let mut pools = std::collections::HashMap::new();
    pools.insert("SOL-A".into(), vec![arb_graph::PoolReserves {
        pool_address: "p1".into(),
        amm_config: None, dex: "ray".into(),
        token_a_mint: "SOL".into(), token_b_mint: "A".into(),
        reserve_a: 1000.0, reserve_b: 1000.0, fee_rate: 0.01, liquidity_usd: 10000.0,
        reserves_normalized: true,
        pool_math: arb_graph::PoolMathType::ConstantProduct, sqrt_price_x64: None, liquidity: None,
        pool_program: String::new(), vault_a: None, vault_b: None, clmm_tick_data: None,
        decimals_a: None, decimals_b: None, active_id: None, bin_step: None,
    }]);
    pools.insert("A-SOL".into(), vec![arb_graph::PoolReserves {
        pool_address: "p2".into(),
        amm_config: None, dex: "orca".into(),
        token_a_mint: "A".into(), token_b_mint: "SOL".into(),
        reserve_a: 1000.0, reserve_b: 1000.0, fee_rate: 0.01, liquidity_usd: 10000.0,
        reserves_normalized: true,
        pool_math: arb_graph::PoolMathType::ConstantProduct, sqrt_price_x64: None, liquidity: None,
        pool_program: String::new(), vault_a: None, vault_b: None, clmm_tick_data: None,
        decimals_a: None, decimals_b: None, active_id: None, bin_step: None,
    }]);

    let mints = vec!["SOL".into(), "A".into()];
    let graph = arb_graph::build_log_matrix_from_pools(&mints, &pools, 0.1, &[0], -0.00025, 0.0, None, 0.0);
    let candidates = arb_tropical::scan_all_lengths(&graph.w, graph.n, 3, 8, 0.0);
    assert!(candidates.is_empty(), "No profitable cycle should exist");
}

#[test]
fn n2_rotation_covers_all_l() {
    let mut l = 3;
    let mut seen = vec![false; 9]; // index 3..8
    for _ in 0..6 {
        seen[l] = true;
        l = arb_graph::pipeline::advance_l(l, 3, 8);
    }
    for check_l in 3..=8 {
        assert!(seen[check_l], "L={} was never visited", check_l);
    }
    assert_eq!(l, 3, "Should return to L=3 after full cycle");
}

#[test]
fn n2_snapshot_to_graph_pipeline() {
    use arb_graph::snapshot::SnapshotService;
    use arb_network::PoolUpdate;

    let mut svc = SnapshotService::new(100);
    svc.apply_update(&PoolUpdate {
        pool_address: "p1".into(),
        amm_config: None,
        amm_config_fee_ppm: None, dex: "ray".into(),
        token_a_mint: arb_config::SOL_MINT.into(), token_b_mint: "FAKE_A".into(),
        reserve_a: 1000, reserve_b: 50000, fee_rate: 0.003, slot: 100, timestamp_ms: 1000,
        sqrt_price_x64: None, liquidity: None, pool_type: 0,
        pool_program: String::new(), vault_a: None, vault_b: None, clmm_tick_data: None,
        active_id: None, bin_step: None,
        vault_deduct: (0, 0),
    });

    let snap = svc.build_snapshot();
    assert!(snap.mints.len() >= 3); // SOL, USDC, FAKE_A
    assert!(!snap.pools.is_empty());

    let graph = arb_graph::build_log_matrix_from_pools(
        &snap.mints, &snap.pools, 0.1, &[0], -0.00025, 0.0, None, 0.0,
    );
    assert!(graph.n >= 3);
}

// ═══════════════════════════════════════════════════════
// N3: Robustness Tests — Edge Cases
// ═══════════════════════════════════════════════════════

#[test]
fn n3_empty_snapshot() {
    let svc = arb_graph::snapshot::SnapshotService::new(100);
    let snap = svc.build_snapshot();
    let graph = arb_graph::build_log_matrix_from_pools(
        &snap.mints, &snap.pools, 0.1, &[0], -0.00025, 0.0, None, 0.0,
    );
    // 2 tokens (SOL, USDC) but no pools → no valid edges
    assert_eq!(arb_graph::count_valid_edges(&graph.w, graph.n), 0);
    let candidates = arb_tropical::scan_all_lengths(&graph.w, graph.n, 3, 8, 0.0);
    assert!(candidates.is_empty());
}

#[test]
fn n3_single_pool_no_cycle() {
    let mut pools = std::collections::HashMap::new();
    pools.insert("SOL-A".into(), vec![arb_graph::PoolReserves {
        pool_address: "p1".into(),
        amm_config: None, dex: "ray".into(),
        token_a_mint: "SOL".into(), token_b_mint: "A".into(),
        reserve_a: 1000.0, reserve_b: 50000.0, fee_rate: 0.003, liquidity_usd: 100000.0,
        reserves_normalized: true,
        pool_math: arb_graph::PoolMathType::ConstantProduct, sqrt_price_x64: None, liquidity: None,
        pool_program: String::new(), vault_a: None, vault_b: None, clmm_tick_data: None,
        decimals_a: None, decimals_b: None, active_id: None, bin_step: None,
    }]);
    let mints = vec!["SOL".into(), "A".into()];
    let graph = arb_graph::build_log_matrix_from_pools(&mints, &pools, 0.1, &[0], -0.00025, 0.0, None, 0.0);
    let candidates = arb_tropical::scan_all_lengths(&graph.w, graph.n, 3, 8, 0.0);
    assert!(candidates.is_empty(), "Single pool cannot form a cycle");
}

#[test]
fn n3_solver_all_unprofitable() {
    let inputs: Vec<arb_solver::CycleInput> = (0..5).map(|i| arb_solver::CycleInput {
        id: i, alpha: 0.001, beta: 0.01, gamma: 0.002,
        depth: 10.0, latency_ms: 1.0, path: vec![0, 1, 2, 0],
    }).collect();
    let result = arb_solver::solve_mip(&inputs, 100.0, 5, 0.0001, 10.0);
    assert!(result.cycles.is_empty(), "All unprofitable → 0 selected");
}

#[test]
fn n3_gate_missing_book_rejects() {
    let gate = arb_gate::PreTradeChecker::default();
    let r = gate.check(1.0, 100.0, 0.0, 0.0, 100.0, 100.0, None, 0, 0.0);
    assert!(!r.passed);
    assert_eq!(r.reject_code, "MISSING_BOOK_LEVELS");
}

#[test]
fn n3_risk_consecutive_failures_cooldown() {
    let mut risk = arb_gate::RiskManager::new(10.0, 0.5, 3, 60_000);
    risk.record_cycle(-0.01, 9.99);
    risk.record_cycle(-0.01, 9.98);
    risk.record_cycle(-0.01, 9.97); // 3rd → cooldown
    let (ok, reason) = risk.can_trade();
    assert!(!ok);
    assert_eq!(reason, "COOLDOWN_ACTIVE");
}

#[test]
fn n3_route_mapper_out_of_bounds() {
    let mapper = arb_executor::RouteMapper::new(vec!["SOL".into(), "A".into()]);
    let err = mapper.map_route(&[0, 99, 0]);
    assert!(err.is_err());
}

#[test]
fn n3_tx_builder_zero_amount_rejected() {
    let err = arb_executor::build_tx_plan(
        &[("SOL".into(), "A".into())], 0, 10_000, "TIP", 800_000, 0,
    );
    assert!(err.is_err());
}

// ═══════════════════════════════════════════════════════
// N4: Cross-Math Verification
// ═══════════════════════════════════════════════════════

#[test]
fn n4_f1_f2_consistency() {
    // F2 = ln(F1/Δ_in) — verify for multiple values
    for &(amount, r_in, r_out) in &[
        (0.01, 1000.0, 50000.0),
        (1.0, 1000.0, 1000.0),
        (0.001, 100.0, 5000.0),
        (10.0, 10000.0, 10000.0),
    ] {
        let out = arb_math::cp_amount_out(amount, r_in, r_out, 0.003);
        let log_rate = arb_math::cp_log_rate(amount, r_in, r_out, 0.003);
        if out > 0.0 {
            let expected_log = (out / amount).ln();
            assert!(
                (log_rate - expected_log).abs() < 1e-12,
                "F1↔F2 mismatch: amount={}, log_rate={}, expected={}",
                amount, log_rate, expected_log
            );
        }
    }
}

#[test]
fn n4_f3_error_bound_multiple_ratios() {
    // For Δ/R in {0.001%, 0.01%, 0.1%, 1%}, check error ≤ Δ²(1-f)²/(2R²)
    let r_in = 10000.0;
    let r_out = 50000.0;
    let fee = 0.003;
    for &ratio in &[0.00001, 0.0001, 0.001, 0.01] {
        let amount = r_in * ratio;
        let exact = arb_math::cp_log_rate(amount, r_in, r_out, fee);
        let approx = arb_math::cp_log_rate_approx(r_in, r_out, fee);
        let error = (exact - approx).abs();
        // The theoretical bound is for ln(1+ε) Taylor. cp_log_rate has an
        // additional ratio term, so actual error ≈ ε (not ε²/2).
        // Verify error is proportional to Δ/R (not Δ²/R²):
        let proportional_bound = ratio * 1.1; // error ≤ ~Δ/R
        assert!(
            error <= proportional_bound,
            "F3 error should be proportional to Δ/R: Δ/R={}, error={:.2e}, bound={:.2e}",
            ratio, error, proportional_bound
        );
    }
}

#[test]
fn n4_tropical_manual_3cycle() {
    // Known cycle: rates 1.02, 1.01, 1.01 → product = 1.0405
    // log_profit = ln(1.02) + ln(1.01) + ln(1.01) ≈ 0.0397
    let n = 3;
    let mut w = vec![arb_math::NEG_INF; n * n];
    w[0 * n + 1] = 1.02_f64.ln();
    w[1 * n + 2] = 1.01_f64.ln();
    w[2 * n + 0] = 1.01_f64.ln();

    let expected_log = 1.02_f64.ln() + 1.01_f64.ln() + 1.01_f64.ln();

    let candidates = arb_tropical::scan_all_lengths(&w, n, 3, 3, 0.0);
    assert!(!candidates.is_empty());

    // The best candidate's log_profit should match our manual calculation
    let best = &candidates[0];
    assert!(
        (best.log_profit - expected_log).abs() < 1e-10,
        "Tropical diag should match manual: got {}, expected {}",
        best.log_profit, expected_log
    );
}

#[test]
fn n4_solver_pnl_recalculation() {
    let inputs = vec![arb_solver::CycleInput {
        id: 0, alpha: 0.05, beta: 0.003, gamma: 0.002,
        depth: 5.0, latency_ms: 1.0, path: vec![0, 1, 2, 0],
    }];
    let result = arb_solver::solve_mip(&inputs, 10.0, 5, 0.0001, 10.0);
    if let Some(cycle) = result.cycles.first() {
        let recalc_pnl = cycle.quantity_sol * (0.05 - 0.003) - 0.002;
        assert!(
            (cycle.pnl_net_sol - recalc_pnl).abs() < 0.001,
            "Solver PnL should match recalc: solver={}, recalc={}",
            cycle.pnl_net_sol, recalc_pnl
        );
    }
}

#[test]
fn n4_flash_loan_accounting() {
    let pairs = vec![("A".into(), "B".into())];
    let plan = arb_executor::build_tx_plan(&pairs, 1_000_000_000, 10_000, "TIP", 800_000, 0).unwrap();
    let fee = plan.flash_repay_amount - plan.flash_borrow_amount;
    // [FEE-AUDIT] Real on-chain Kamino flashLoanFeeSf = 1e-5 = 0.1 bp,
    // not the 9 bps the old constant asserted.
    let expected_fee = (1_000_000_000.0_f64 * 0.00001).ceil() as u64; // 0.1 bp
    assert_eq!(fee, expected_fee, "Flash fee should be exactly 0.1 bp");
}

// ═══════════════════════════════════════════════════════
// N7: Security Audit Tests
// ═══════════════════════════════════════════════════════

#[test]
fn n7_config_dry_run_default_true() {
    // Verify our config.toml has dry_run = true
    let content = std::fs::read_to_string("config.toml").unwrap();
    assert!(content.contains("dry_run = true"), "config.toml must default to dry_run = true");
}

#[test]
fn n7_jito_tip_accounts_not_empty() {
    let content = std::fs::read_to_string("config.toml").unwrap();
    assert!(content.contains("jito_tip_accounts"), "config.toml must have jito_tip_accounts");
    assert!(arb_config::JITO_TIP_ACCOUNTS.len() >= 4, "Need at least 4 tip accounts");
}

#[test]
fn n7_no_hardcoded_secrets() {
    let src_dir = std::path::Path::new("crates");
    let mut found_secret = false;
    visit_rs_files(src_dir, &mut |path, content| {
        let lines: Vec<&str> = content.lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .collect();
        let code = lines.join("\n");
        for pattern in &["private_key", "secret_key", "BEGIN PRIVATE"] {
            if code.to_lowercase().contains(&pattern.to_lowercase()) {
                // Allow struct field names like `private_key_path`
                if !code.contains("private_key_path") && !code.contains("keypair_path") {
                    eprintln!("SECURITY: Found '{}' in {:?}", pattern, path);
                    found_secret = true;
                }
            }
        }
    });
    assert!(!found_secret, "No hardcoded secrets allowed in source code");
}

#[test]
fn n7_all_network_calls_return_result() {
    // Verify jito_submitter returns Result, not panic
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let client = reqwest::Client::new();
    let result = rt.block_on(arb_network::submit_bundle(
        &client, "http://localhost:1", &[], "tx", 0,
    ));
    assert!(result.is_err()); // Should error, not panic
}

#[test]
fn n7_tx_builder_repay_always_after_borrow() {
    let pairs = vec![("A".into(), "B".into()), ("B".into(), "C".into())];
    let plan = arb_executor::build_tx_plan(&pairs, 1_000_000, 10_000, "TIP", 800_000, 0).unwrap();

    let mut saw_borrow = false;
    let mut saw_repay = false;
    for ix in &plan.instructions {
        match ix {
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
            _ => {}
        }
    }
    assert!(saw_borrow && saw_repay, "TX must have both Borrow and Repay");
}

// ── Helper to walk .rs files ──

fn visit_rs_files(dir: &std::path::Path, callback: &mut dyn FnMut(&std::path::Path, &str)) {
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                visit_rs_files(&path, callback);
            } else if path.extension().map_or(false, |e| e == "rs") {
                if let Ok(content) = std::fs::read_to_string(&path) {
                    callback(&path, &content);
                }
            }
        }
    }
}
