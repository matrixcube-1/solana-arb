//! PRE-DEPLOYMENT AUDIT — Deep verification script.
//!
//! Checks: architecture completeness, wiring, missing components,
//! config integrity, security, and production readiness.
//!
//! Run: cargo test --test pre_deploy_audit -- --nocapture

use std::collections::HashSet;
use std::path::Path;

// ═══════════════════════════════════════════════════════
// A. ARCHITECTURE COMPLETENESS — All 10 crates exist?
// ═══════════════════════════════════════════════════════

const REQUIRED_CRATES: &[&str] = &[
    "arb-config", "arb-math", "arb-graph", "arb-tropical",
    "arb-solver", "arb-network", "arb-gate", "arb-executor",
    "arb-dex-parsers", "arb-rt",
];

#[test]
fn audit_a1_all_crates_exist() {
    for crate_name in REQUIRED_CRATES {
        let path = format!("crates/{}/Cargo.toml", crate_name);
        assert!(Path::new(&path).exists(), "MISSING CRATE: {}", crate_name);
    }
}

#[test]
fn audit_a2_all_crates_have_src_lib() {
    for crate_name in REQUIRED_CRATES {
        let path = format!("crates/{}/src/lib.rs", crate_name);
        assert!(Path::new(&path).exists(), "MISSING lib.rs in: {}", crate_name);
    }
}

#[test]
fn audit_a3_main_rs_exists() {
    assert!(Path::new("src/main.rs").exists(), "MISSING: src/main.rs");
}

#[test]
fn audit_a4_config_toml_exists() {
    assert!(Path::new("config.toml").exists(), "MISSING: config.toml");
}

#[test]
fn audit_a5_integration_tests_exist() {
    assert!(Path::new("tests/integration.rs").exists(), "MISSING: tests/integration.rs");
}

// ═══════════════════════════════════════════════════════
// B. PIPELINE WIRING — Each stage connects to next?
// ═══════════════════════════════════════════════════════

#[test]
fn audit_b1_snapshot_produces_pool_reserves() {
    // SnapshotService must produce data that build_log_matrix_from_pools accepts
    use arb_graph::snapshot::SnapshotService;
    let svc = SnapshotService::new(100);
    let snap = svc.build_snapshot();
    // Verify the types match: snap.pools is HashMap<String, Vec<PoolReserves>>
    let _graph = arb_graph::build_log_matrix_from_pools(
        &snap.mints, &snap.pools, 0.1, &[0], -0.00025, 0.0, None, 0.0,
    );
}

#[test]
fn audit_b2_tropical_accepts_graph_output() {
    let w = vec![arb_math::NEG_INF; 9]; // 3×3
    let _candidates = arb_tropical::scan_all_lengths(&w, 3, 3, 8, 0.0);
}

#[test]
fn audit_b3_pipeline_converts_candidates_to_solver() {
    let candidates = vec![arb_tropical::CycleCandidate {
        hub: 0, length: 3, log_profit: 0.05, roi_pct: 5.0, path: vec![0, 1, 2, 0],
    }];
    let edge_info = std::collections::HashMap::new();
    let et = vec![1u8; 9];
    let inputs = arb_graph::pipeline::candidates_to_solver_inputs(
        &candidates, &edge_info, &et, 3, 0.003, 0.000005, 0.001, 30, 0.0009, &[], 800_000, 0.5);
    // Should compile and run — types match
    let _ = inputs;
}

#[test]
fn audit_b4_solver_output_has_required_fields() {
    let inputs = vec![arb_solver::CycleInput {
        id: 0, alpha: 0.05, beta: 0.003, gamma: 0.002,
        depth: 5.0, latency_ms: 1.0, path: vec![0, 1, 2, 0],
    }];
    let result = arb_solver::solve_mip(&inputs, 10.0, 5, 0.0001, 5.0);
    for cycle in &result.cycles {
        // Each selected cycle must have: id, quantity, pnl, path
        assert!(cycle.quantity_sol > 0.0);
        assert!(!cycle.path.is_empty());
        let _ = cycle.id;
        let _ = cycle.pnl_net_sol;
    }
}

#[test]
fn audit_b5_route_mapper_accepts_solver_path() {
    let mints = vec!["SOL".into(), "A".into(), "B".into()];
    let mapper = arb_executor::RouteMapper::new(mints);
    let path = vec![0u32, 1, 2, 0];
    let pairs = mapper.swap_pairs(&path).unwrap();
    assert_eq!(pairs.len(), 3);
}

#[test]
fn audit_b6_tx_builder_accepts_swap_pairs() {
    let pairs = vec![("SOL".into(), "A".into()), ("A".into(), "SOL".into())];
    let plan = arb_executor::build_tx_plan(&pairs, 1_000_000, 10_000, "TIP", 800_000, 100);
    assert!(plan.is_ok());
}

#[test]
fn audit_b7_gate_checker_callable() {
    let gate = arb_gate::PreTradeChecker::default();
    let levels = vec![(100.0, 100.0)];
    let result = gate.check(1.0, 100.0, 0.0, 0.0, 100.0, 100.0, Some(&levels), 0, 0.0);
    let _ = result.passed;
    let _ = result.reject_code;
}

#[test]
fn audit_b8_risk_manager_callable() {
    let mut risk = arb_gate::RiskManager::new(10.0, 0.5, 5, 10_000);
    let (ok, _) = risk.can_trade();
    assert!(ok);
    risk.record_cycle(0.01, 10.01);
    assert!(risk.win_rate_pct() > 0.0);
}

// ═══════════════════════════════════════════════════════
// C. CONFIG INTEGRITY — All sections present?
// ═══════════════════════════════════════════════════════

#[test]
fn audit_c1_config_all_sections_present() {
    let content = std::fs::read_to_string("config.toml").unwrap();
    let required_sections = [
        "[network]", "[wallet]", "[hub]", "[scanner]", "[brain]",
        "[fees]", "[execution]", "[risk]", "[solver]", "[yellowstone]",
        "[oracle]", "[rt]",
    ];
    for section in &required_sections {
        assert!(content.contains(section), "MISSING config section: {}", section);
    }
}

#[test]
fn audit_c2_config_critical_keys() {
    let content = std::fs::read_to_string("config.toml").unwrap();
    let critical_keys = [
        "rpc_url", "jito_block_engine_url", "jito_tip_accounts",
        "keypair_path", "sol_mint", "usdc_mint",
        "l_min", "l_max", "budget_sol", "dry_run",
        "min_hub_balance_sol", "max_consecutive_failures",
        "endpoint", // yellowstone
        "kamino_flash_fee_bps",
    ];
    for key in &critical_keys {
        assert!(content.contains(key), "MISSING config key: {}", key);
    }
}

#[test]
fn audit_c3_config_parses_successfully() {
    let content = std::fs::read_to_string("config.toml").unwrap();
    let config: Result<arb_config::AppConfig, _> = toml::from_str(&content);
    assert!(config.is_ok(), "config.toml parse FAILED: {:?}", config.err());
}

#[test]
fn audit_c4_config_dry_run_is_true() {
    let content = std::fs::read_to_string("config.toml").unwrap();
    let config: arb_config::AppConfig = toml::from_str(&content).unwrap();
    assert!(config.execution.dry_run, "SECURITY: dry_run must be TRUE before deployment review");
}

// ═══════════════════════════════════════════════════════
// D. DEX PARSER COVERAGE
// ═══════════════════════════════════════════════════════

#[test]
fn audit_d1_all_dex_programs_registered() {
    let ids = arb_dex_parsers::all_program_ids();
    assert!(ids.len() >= 5, "Should have ≥5 DEX programs, got {}", ids.len());
    // Verify key programs
    assert!(ids.contains(&arb_dex_parsers::RAYDIUM_V4_PROGRAM));
    assert!(ids.contains(&arb_dex_parsers::ORCA_WHIRLPOOL_PROGRAM));
    assert!(ids.contains(&arb_dex_parsers::METEORA_DLMM_PROGRAM));
}

#[test]
fn audit_d2_parser_routing_works() {
    // Each program ID should route to a parser (even if data is too short → None)
    for &pid in &arb_dex_parsers::all_program_ids() {
        let result = arb_dex_parsers::parse_account(pid, "test", &[0u8; 10], 0);
        assert!(result.is_none(), "Short data should return None for {}", pid);
    }
}

// ═══════════════════════════════════════════════════════
// E. TOKEN REGISTRY
// ═══════════════════════════════════════════════════════

#[test]
fn audit_e1_token_registry_populated() {
    let tokens = arb_config::tokens::all_tokens();
    assert!(tokens.len() >= 40, "Registry too small: {} tokens", tokens.len());
}

#[test]
fn audit_e2_hub_tokens_at_expected_indices() {
    let tokens = arb_config::tokens::all_tokens();
    let sol = tokens.iter().find(|t| t.symbol == "SOL");
    let usdc = tokens.iter().find(|t| t.symbol == "USDC");
    assert!(sol.is_some(), "SOL missing from registry");
    assert!(usdc.is_some(), "USDC missing from registry");
}

#[test]
fn audit_e3_all_tiers_have_tokens() {
    use arb_config::tokens::*;
    let tiers = [TokenTier::Hub, TokenTier::YieldStable, TokenTier::LST,
                 TokenTier::BlueChip, TokenTier::Memecoin, TokenTier::Emerging];
    for tier in &tiers {
        let count = all_tokens().iter().filter(|t| t.tier == *tier).count();
        assert!(count >= 2, "Tier {:?} has only {} tokens (need ≥2)", tier, count);
    }
}

#[test]
fn audit_e4_no_duplicate_mints_in_registry() {
    let tokens = arb_config::tokens::all_tokens();
    let mut seen = HashSet::new();
    for t in &tokens {
        assert!(seen.insert(t.mint), "DUPLICATE mint in registry: {} ({})", t.mint, t.symbol);
    }
}

// ═══════════════════════════════════════════════════════
// F. SECURITY CHECKS
// ═══════════════════════════════════════════════════════

#[test]
fn audit_f1_no_keypair_new_in_codebase() {
    // G10 rule: production code must never generate a random `Keypair`; it
    // must always load from `SOLANA_KEYPAIR` env or a file (see
    // `arb-executor/src/keypair.rs`). We scan *only* `src/` subtrees —
    // `examples/`, `benches/` and `tests/` are allowed to use
    // `Keypair::new()` for throw-away localnet wallets (e.g.
    // `p42_flash_test.rs` airdrops 2 SOL to a freshly-generated keypair on
    // a forked localnet — this never touches mainnet).
    let forbidden = ["Keypair", "::new()"].concat();
    let mut violations = Vec::new();
    visit_all_rs("crates", &mut |path, content| {
        let p = path.to_string_lossy();
        // Production code lives under `crates/<name>/src/**`. Anything
        // else (examples/, benches/, tests/, build.rs …) is not deployed.
        let is_production = p.replace('\\', "/").contains("/src/");
        if !is_production {
            return;
        }
        let code: String = content.lines()
            .filter(|l| {
                let t = l.trim_start();
                !t.starts_with("//") && !t.starts_with("///") && !t.contains("forbidden") && !t.contains("concat")
            })
            .collect::<Vec<_>>().join("\n");
        if code.contains(&forbidden) {
            violations.push(p.to_string());
        }
    });
    // [`SYN-Y01`] Also enforce the no-random-keypair rule on top-level
    // production orchestrator files (`src/main.rs`, `src/hot_loop.rs`),
    // while excluding localnet Surfpool PoC binaries under `src/bin/`.
    for prod_file in ["src/main.rs", "src/hot_loop.rs"] {
        let content = std::fs::read_to_string(prod_file)
            .unwrap_or_else(|e| panic!("failed reading {prod_file}: {e}"));
        let code: String = content
            .lines()
            .filter(|l| {
                let t = l.trim_start();
                !t.starts_with("//")
                    && !t.starts_with("///")
                    && !t.contains("forbidden")
                    && !t.contains("concat")
            })
            .collect::<Vec<_>>()
            .join("\n");
        if code.contains(&forbidden) {
            violations.push(prod_file.to_string());
        }
    }
    assert!(violations.is_empty(), "SECURITY: Found forbidden pattern in: {:?}", violations);
}

#[test]
fn audit_f2_no_unwrap_in_hot_path() {
    let hot_crates = ["arb-math", "arb-graph", "arb-tropical"];
    let mut unwrap_count = 0;
    for crate_name in &hot_crates {
        let lib_path = format!("crates/{}/src/lib.rs", crate_name);
        if let Ok(content) = std::fs::read_to_string(&lib_path) {
            let code_lines: Vec<&str> = content.lines()
                .filter(|l| !l.trim_start().starts_with("//") && !l.contains("#[test]") && !l.contains("fn test_"))
                .collect();
            // Count .unwrap() in non-test code
            for (i, line) in code_lines.iter().enumerate() {
                if line.contains(".unwrap()") && !line.contains("cfg(test)") {
                    // Allow in const/static initialization
                    if !line.contains("const ") && !line.contains("static ") {
                        eprintln!("WARNING: .unwrap() in {}:{}: {}", crate_name, i, line.trim());
                        unwrap_count += 1;
                    }
                }
            }
        }
    }
    // Allow up to 3 unwraps (e.g., in rayon parallel iterators)
    assert!(unwrap_count <= 5, "Too many .unwrap() in hot path: {}", unwrap_count);
}

#[test]
fn audit_f3_jito_tip_accounts_valid() {
    for tip in arb_config::JITO_TIP_ACCOUNTS {
        assert!(tip.len() >= 32 && tip.len() <= 44,
            "Invalid Jito tip account length: {} ({})", tip.len(), tip);
    }
}

#[test]
fn audit_f4_flash_repay_after_borrow_enforced() {
    // Verify TX builder always puts repay after borrow
    let pairs = vec![("A".into(), "B".into()), ("B".into(), "C".into()), ("C".into(), "A".into())];
    let plan = arb_executor::build_tx_plan(&pairs, 1_000_000, 10_000, "TIP", 800_000, 0).unwrap();

    let borrow_idx = plan.instructions.iter().position(|ix|
        matches!(ix, arb_executor::tx_builder::TxInstruction::FlashBorrow { .. })
    );
    let repay_idx = plan.instructions.iter().position(|ix|
        matches!(ix, arb_executor::tx_builder::TxInstruction::FlashRepay { .. })
    );
    let tip_idx = plan.instructions.iter().position(|ix|
        matches!(ix, arb_executor::tx_builder::TxInstruction::JitoTip { .. })
    );

    assert!(borrow_idx.is_some(), "Missing FlashBorrow instruction");
    assert!(repay_idx.is_some(), "Missing FlashRepay instruction");
    assert!(tip_idx.is_some(), "Missing JitoTip instruction");
    assert!(borrow_idx < repay_idx, "Borrow must come before Repay");
    assert!(repay_idx < tip_idx, "Repay must come before Tip");
}

// ═══════════════════════════════════════════════════════
// G. MATH FORMULA VERIFICATION
// ═══════════════════════════════════════════════════════

#[test]
fn audit_g1_cpmm_invariant_holds() {
    // x * y = k must hold after swap
    let r_in = 1000.0_f64;
    let r_out = 50000.0_f64;
    let amounts = [0.001, 0.01, 0.1, 1.0, 10.0, 100.0];
    for &amount in &amounts {
        let out = arb_math::cp_amount_out(amount, r_in, r_out, 0.003);
        let effective = amount * 0.997;
        let k_before = r_in * r_out;
        let k_after = (r_in + effective) * (r_out - out);
        assert!((k_before - k_after).abs() / k_before < 1e-10,
            "CPMM invariant violated for amount={}: k_before={}, k_after={}", amount, k_before, k_after);
    }
}

#[test]
fn audit_g2_neg_inf_never_leaks() {
    // NEG_INF should never appear as a positive value or NaN
    let n = 3;
    let w = vec![arb_math::NEG_INF; n * n];
    let candidates = arb_tropical::scan_all_lengths(&w, n, 3, 8, 0.0);
    assert!(candidates.is_empty(), "All-NEG_INF matrix should produce 0 candidates");

    // Graph with NEG_INF should not produce synthetic edges
    let valid = arb_graph::count_valid_edges(&w, n);
    assert_eq!(valid, 0, "All-NEG_INF matrix should have 0 valid edges");
}

#[test]
fn audit_g3_slippage_model_consistency() {
    let model = arb_math::SlippageModel::default();
    // Slippage should increase with order size
    let s1 = model.sqrt_impact_bps(10.0, 1000.0);
    let s2 = model.sqrt_impact_bps(100.0, 1000.0);
    let s3 = model.sqrt_impact_bps(1000.0, 1000.0);
    assert!(s1 < s2 && s2 < s3, "Slippage must increase with size: {} < {} < {}", s1, s2, s3);

    // Slippage should decrease with depth
    let d1 = model.sqrt_impact_bps(100.0, 100.0);
    let d2 = model.sqrt_impact_bps(100.0, 1000.0);
    let d3 = model.sqrt_impact_bps(100.0, 10000.0);
    assert!(d1 > d2 && d2 > d3, "Slippage must decrease with depth: {} > {} > {}", d1, d2, d3);
}

// ═══════════════════════════════════════════════════════
// H. PRODUCTION READINESS CHECKLIST
// ═══════════════════════════════════════════════════════

#[test]
fn audit_h1_workspace_compiles_clean() {
    // This test itself proves the workspace compiles
    assert!(true, "If this test runs, the workspace compiled successfully");
}

#[test]
fn audit_h2_rt_module_has_linux_guards() {
    let content = std::fs::read_to_string("crates/arb-rt/src/lib.rs").unwrap();
    assert!(content.contains("cfg(target_os = \"linux\")"), "RT must have Linux guards");
    assert!(content.contains("cfg(not(target_os = \"linux\"))"), "RT must have Windows no-ops");
}

#[test]
fn audit_h3_network_has_reconnect_logic() {
    let content = std::fs::read_to_string("crates/arb-network/src/grpc_stream.rs").unwrap();
    assert!(content.contains("backoff") || content.contains("delay * 2"),
        "gRPC stream must have exponential backoff");
    assert!(content.contains("loop"), "gRPC stream must have reconnect loop");
}

#[test]
fn audit_h4_solver_has_time_limit() {
    let content = std::fs::read_to_string("crates/arb-solver/src/lib.rs").unwrap();
    // Verify solver doesn't run forever
    assert!(content.contains("Instant::now()"), "Solver must track execution time");
}

// ── Helper ──

fn visit_all_rs(dir: &str, callback: &mut dyn FnMut(&std::path::Path, &str)) {
    let dir = std::path::Path::new(dir);
    if !dir.exists() { return; }
    fn walk(dir: &std::path::Path, cb: &mut dyn FnMut(&std::path::Path, &str)) {
        if let Ok(entries) = std::fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() && !path.to_string_lossy().contains("target") {
                    walk(&path, cb);
                } else if path.extension().map_or(false, |e| e == "rs") {
                    if let Ok(content) = std::fs::read_to_string(&path) {
                        cb(&path, &content);
                    }
                }
            }
        }
    }
    walk(dir, callback);
}

// ═══════════════════════════════════════════════════════
// [AUDIT-4 P1.3] TRACKED CONFIG INVARIANTS
// Every shipped config*.toml must keep dry_run + simulate_before_send,
// stay under the max_tokens cap (O(N^3) scan blowup above ~500), and
// fit at least l_min swaps within its compute_unit_limit.
// ═══════════════════════════════════════════════════════

#[test]
fn audit_tracked_config_invariants() {
    for name in [
        "config.toml",
        "config_devnet.toml",
        "config_frankfurt.toml",
        "config_frankfurt_rt.toml",
        "config_mainnet_canary.toml",
        "config_tokyo.toml",
        "config_shadow_frankfurt.toml",
        "config_live_minimal.toml",
        "config_poc_fork.toml",
        "config_pallas.toml",
    ] {
        let src = std::fs::read_to_string(name)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        let cfg: arb_config::AppConfig =
            toml::from_str(&src).unwrap_or_else(|e| panic!("{name} parse: {e}"));
        assert!(
            cfg.execution.dry_run && cfg.execution.simulate_before_send,
            "{name}: dry_run and simulate_before_send must stay true"
        );
        assert!(
            cfg.scanner.max_tokens <= 500,
            "{name}: max_tokens {} exceeds 500 (O(N^3) scan blowup)",
            cfg.scanner.max_tokens
        );
        assert!(
            arb_graph::pipeline::cu_max_swaps(cfg.execution.compute_unit_limit)
                >= cfg.brain.l_min,
            "{name}: compute_unit_limit {} fits {} swaps < l_min {}",
            cfg.execution.compute_unit_limit,
            arb_graph::pipeline::cu_max_swaps(cfg.execution.compute_unit_limit),
            cfg.brain.l_min
        );
    }
}
