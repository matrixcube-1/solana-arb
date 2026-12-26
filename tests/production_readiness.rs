//! PRODUCTION READINESS AUDIT — Final comprehensive check before deployment.
//!
//! Validates: dual-region config, new modules (solana_tx, tip_oracle),
//! all program IDs, relay selection, sandwich protection, wSOL/ATA,
//! CU estimation, account limits, and production checklist from rpcfast.com guide.

// ═══════════════════════════════════════════════════════
// P1. DUAL-REGION CONFIG
// ═══════════════════════════════════════════════════════

#[test]
fn p1_tokyo_config_exists_and_parses() {
    let content = std::fs::read_to_string("config_tokyo.toml").expect("config_tokyo.toml missing");
    let config: arb_config::AppConfig =
        toml::from_str(&content).expect("Tokyo config parse failed");
    assert!(
        config.network.jito_block_engine_url.contains("tokyo"),
        "Must use Tokyo endpoint"
    );
    assert!(
        config.execution.dry_run,
        "Must be dry_run=true before review"
    );
    assert!(config.rt.enabled, "RT must be enabled for production");
}

#[test]
fn p1_frankfurt_config_exists_and_parses() {
    let content =
        std::fs::read_to_string("config_frankfurt.toml").expect("config_frankfurt.toml missing");
    let config: arb_config::AppConfig =
        toml::from_str(&content).expect("Frankfurt config parse failed");
    assert!(
        config.network.jito_block_engine_url.contains("frankfurt"),
        "Must use Frankfurt endpoint"
    );
}

// ═══════════════════════════════════════════════════════
// P2. PROGRAM IDS — All verified against official docs
// ═══════════════════════════════════════════════════════

#[test]
fn p2_kamino_program_id_correct() {
    assert_eq!(
        arb_executor::tx_builder::KAMINO_PROGRAM,
        "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD",
        "CRITICAL: Kamino Program ID must match official docs"
    );
    assert_eq!(
        arb_config::KAMINO_PROGRAM,
        arb_executor::tx_builder::KAMINO_PROGRAM,
        "Kamino ID must be consistent across crates"
    );
}

#[test]
fn p2_six_dex_program_ids_and_live_025sol_config_verified() {
    assert_eq!(
        arb_quote_exact::pda::RAYDIUM_V4,
        "675kPX9MHTjS2zt1qfr1NYHuzeLXfQM9H24wFSUt1Mp8"
    );
    assert_eq!(
        arb_quote_exact::pda::RAYDIUM_CPMM,
        "CPMMoo8L3F4NbTegBCKVNunggL7H1ZpdTHKxQB5qKP1C"
    );
    assert_eq!(
        arb_quote_exact::pda::RAYDIUM_CLMM,
        "CAMMCzo5YL8w4VFF8KVHrK22GGUsp5VTaW7grrKgrWqK"
    );
    assert_eq!(
        arb_quote_exact::pda::WHIRLPOOL,
        "whirLbMiicVdio4qvUfM5KAg6Ct8VwpYzGff3uctyCc"
    );
    assert_eq!(
        arb_quote_exact::pda::METEORA_DLMM,
        "LBUZKhRxPF3XUpBCjp4YzTKgLccjZhTSDM9YuVaPwxo"
    );
    assert_eq!(
        arb_quote_exact::pumpswap::PUMPSWAP_PROGRAM_STR,
        "pAMMBay6oceH9fJKBRHGP5D4bD4sWpmSwMn52FMfXEA"
    );
    let cfg_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("config.kolibrio.frankfurt.live_025sol.example.toml");
    let cfg = arb_config::AppConfig::load(&cfg_path).expect("live_025sol config");
    cfg.validate().expect("live_025sol config validate");
    assert!(cfg.network.okx_router_url.is_empty());
    assert_eq!(cfg.scanner.dexes.len(), 5);
    assert!(!cfg.scanner.dexes.iter().any(|d| d == "meteora_dlmm"));
    assert_eq!(cfg.b2b.max_borrow_wsol, 2_000.0);
    assert_eq!(cfg.b2b.max_borrow_usdc, 500_000.0);
}

#[test]
fn p2_kamino_market_correct() {
    assert_eq!(
        arb_executor::tx_builder::KAMINO_MARKET,
        "7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF",
        "Kamino Main Market must match official docs"
    );
}

#[test]
fn p2_kamino_borrow_ix_index_is_2() {
    assert_eq!(
        arb_executor::tx_builder::KAMINO_BORROW_IX_INDEX,
        2,
        "borrowIxIndex must be 2 (after ix[0] compute_limit + ix[1] compute_price)"
    );
}

#[test]
fn p2_wsol_mint_correct() {
    assert_eq!(
        arb_executor::solana_tx::WSOL_MINT,
        arb_config::SOL_MINT,
        "wSOL mint must match SOL mint constant"
    );
}

// ═══════════════════════════════════════════════════════
// P3. RELAY SELECTION LOGIC
// ═══════════════════════════════════════════════════════

#[test]
fn p3_never_send_if_unprofitable() {
    let (relay, tip) = arb_executor::select_relay(0.00001, 50.0, 1000);
    assert_eq!(
        relay,
        arb_executor::RelayChoice::Skip,
        "Must skip if PnL too low"
    );
    assert_eq!(tip, 0);
}

#[test]
fn p3_high_pnl_selects_jito_send_transaction() {
    let (relay, _) = arb_executor::select_relay(0.1, 50.0, 1000);
    assert_eq!(relay, arb_executor::RelayChoice::JitoSendTransaction);
}

#[test]
fn p3_tip_never_zero_for_real_sends() {
    for pnl in [0.001, 0.01, 0.1, 1.0] {
        let (relay, tip) = arb_executor::select_relay(pnl, 50.0, 1000);
        if relay != arb_executor::RelayChoice::Skip {
            assert!(
                tip > 0,
                "Tip must be >0 for PnL={}: relay={:?}, tip={}",
                pnl,
                relay,
                tip
            );
        }
    }
}

#[test]
fn p3_jito_tip_minimum_1000_lamports() {
    let (_, tip) = arb_executor::select_relay(0.0005, 50.0, 1000);
    assert!(
        tip >= 1000,
        "Jito minimum tip is 1000 lamports, got {}",
        tip
    );
}

// ═══════════════════════════════════════════════════════
// P4. SANDWICH PROTECTION
// ═══════════════════════════════════════════════════════

#[test]
fn p4_sandwich_protection_default_enabled() {
    let sp = arb_executor::SandwichProtection::default();
    assert!(sp.enabled);
    assert!(
        sp.pubkey.starts_with("jitodontfront"),
        "Must start with jitodontfront, got {}",
        sp.pubkey
    );
    assert!(
        sp.pubkey.len() >= 32 && sp.pubkey.len() <= 44,
        "Must be valid Solana pubkey length"
    );
}

// ═══════════════════════════════════════════════════════
// P5. wSOL + ATA + VAULTS
// ═══════════════════════════════════════════════════════

#[test]
fn p5_production_plan_always_creates_wsol_ata() {
    let pairs = vec![("A".into(), "B".into())];
    let plan = arb_executor::build_tx_plan(&pairs, 1_000_000, 10_000, "TIP", 800_000, 0).unwrap();
    let prod = arb_executor::build_production_instructions(
        &plan,
        "WALLET",
        &[],
        &arb_executor::SandwichProtection::default(),
    );
    assert!(
        prod.ata_creates
            .iter()
            .any(|a| a.mint == arb_executor::solana_tx::WSOL_MINT),
        "Must always create wSOL ATA for flash loan"
    );
}

#[test]
fn p5_production_plan_collects_unique_mints() {
    let pairs = vec![("SOL".into(), "WIF".into()), ("WIF".into(), "SOL".into())];
    let plan = arb_executor::build_tx_plan(&pairs, 1_000_000, 10_000, "TIP", 800_000, 0).unwrap();
    let vaults = vec![arb_executor::VaultAccounts {
        pool_address: "p1".into(),
        vault_a: "va1".into(),
        vault_b: "vb1".into(),
        token_a_mint: arb_executor::solana_tx::WSOL_MINT.into(),
        token_b_mint: "WIF_MINT".into(),
    }];
    let prod = arb_executor::build_production_instructions(
        &plan,
        "W",
        &vaults,
        &arb_executor::SandwichProtection::default(),
    );
    // Should have wSOL + WIF_MINT (no duplicates)
    let mints: Vec<&str> = prod.ata_creates.iter().map(|a| a.mint.as_str()).collect();
    let unique: std::collections::HashSet<&str> = mints.iter().copied().collect();
    assert_eq!(mints.len(), unique.len(), "ATA mints must be unique");
}

// ═══════════════════════════════════════════════════════
// P6. COMPUTE UNIT ESTIMATION
// ═══════════════════════════════════════════════════════

#[test]
fn p6_cu_scales_with_swap_count() {
    let cu3 = arb_executor::estimate_compute_units(3, true);
    let cu5 = arb_executor::estimate_compute_units(5, true);
    let cu8 = arb_executor::estimate_compute_units(8, true);
    assert!(
        cu3 < cu5 && cu5 < cu8,
        "CU must increase: {} < {} < {}",
        cu3,
        cu5,
        cu8
    );
}

#[test]
fn p6_cu_never_exceeds_solana_max() {
    let cu = arb_executor::estimate_compute_units(100, true);
    assert!(cu <= 1_400_000, "Must cap at 1.4M Solana max, got {}", cu);
}

#[test]
fn p6_cu_reasonable_for_l3_cycle() {
    let cu = arb_executor::estimate_compute_units(3, true);
    // 3 swaps + flash loan should be 400-600K
    assert!(
        cu >= 300_000 && cu <= 700_000,
        "L=3 should be 300-700K CU, got {}",
        cu
    );
}

// ═══════════════════════════════════════════════════════
// P7. ACCOUNT LIMITS
// ═══════════════════════════════════════════════════════

#[test]
fn p7_small_cycle_under_account_limit() {
    let pairs = vec![("A".into(), "B".into()), ("B".into(), "A".into())];
    let plan = arb_executor::build_tx_plan(&pairs, 1_000_000, 10_000, "TIP", 800_000, 0).unwrap();
    let vaults = vec![arb_executor::VaultAccounts {
        pool_address: "p1".into(),
        vault_a: "va".into(),
        vault_b: "vb".into(),
        token_a_mint: "A".into(),
        token_b_mint: "B".into(),
    }];
    let prod = arb_executor::build_production_instructions(
        &plan,
        "W",
        &vaults,
        &arb_executor::SandwichProtection::default(),
    );
    assert!(
        prod.estimated_accounts <= 64,
        "Must fit in TX limit: {} accounts",
        prod.estimated_accounts
    );
}

#[test]
fn p7_large_cycle_flags_alt_needed() {
    let pairs = vec![("A".into(), "B".into())];
    let plan = arb_executor::build_tx_plan(&pairs, 1_000_000, 10_000, "TIP", 800_000, 0).unwrap();
    let vaults: Vec<arb_executor::VaultAccounts> = (0..15)
        .map(|i| arb_executor::VaultAccounts {
            pool_address: format!("p{}", i),
            vault_a: format!("va{}", i),
            vault_b: format!("vb{}", i),
            token_a_mint: format!("ma{}", i),
            token_b_mint: format!("mb{}", i),
        })
        .collect();
    let prod = arb_executor::build_production_instructions(
        &plan,
        "W",
        &vaults,
        &arb_executor::SandwichProtection::default(),
    );
    if prod.estimated_accounts > 25 {
        assert!(prod.needs_alt, "Must flag needs_alt if accounts > 25");
    }
}

// ═══════════════════════════════════════════════════════
// P8. TIP ORACLE
// ═══════════════════════════════════════════════════════

#[test]
fn p8_dynamic_tip_never_below_minimum() {
    let floor = arb_network::TipFloor::default();
    for &pnl in &[0.0001, 0.001, 0.01, 0.1, 1.0] {
        let tip = arb_network::calculate_dynamic_tip(pnl, 50.0, &floor, 1000);
        assert!(
            tip >= 1000,
            "Tip must be >= 1000 lamports for PnL={}: got {}",
            pnl,
            tip
        );
    }
}

#[test]
fn p8_tip_floor_defaults_match_jito_docs() {
    let f = arb_network::TipFloor::default();
    // From Jito docs: p50 ≈ 10µSOL, p75 ≈ 36µSOL
    assert!(
        (f.p50_sol - 0.00001).abs() < 0.00001,
        "p50 should be ~10µSOL"
    );
    assert!(f.p75_sol > f.p50_sol, "p75 must exceed p50");
    assert!(f.p95_sol > f.p75_sol, "p95 must exceed p75");
}

// ═══════════════════════════════════════════════════════
// P9. PRODUCTION PLAN VALIDATION
// ═══════════════════════════════════════════════════════

#[test]
fn p9_production_plan_validates_good_plan() {
    let pairs = vec![("SOL".into(), "WIF".into()), ("WIF".into(), "SOL".into())];
    let plan =
        arb_executor::build_tx_plan(&pairs, 1_000_000_000, 40_000, "TIP", 400_000, 0).unwrap();
    let prod = arb_executor::build_production_instructions(
        &plan,
        "WALLET",
        &[],
        &arb_executor::SandwichProtection::default(),
    );
    assert!(prod.validate().is_ok(), "Valid plan should pass validation");
}

#[test]
fn p9_validation_catches_zero_borrow() {
    let _pairs: Vec<(String, String)> = vec![("A".into(), "B".into())];
    // We can't create a plan with 0 borrow (tx_builder rejects it),
    // but we test the validation directly
    let prod = arb_executor::ProductionTxPlan {
        compute_unit_limit: 400_000,
        ata_creates: vec![],
        wsol_wrap: None,
        sandwich_protection: arb_executor::SandwichProtection::default(),
        original_plan: vec![],
        flash_borrow_amount: 0,
        flash_repay_amount: 0,
        jito_tip_lamports: 1000,
        vaults: vec![],
        estimated_accounts: 10,
        needs_alt: false,
    };
    assert!(
        prod.validate().is_err(),
        "Zero borrow should fail validation"
    );
}

// ═══════════════════════════════════════════════════════
// P10. JITO ENCODING & PAYLOAD FORMAT
// ═══════════════════════════════════════════════════════

#[test]
fn p10_jito_bundle_has_base64_encoding() {
    let payload = arb_network::jito_submitter::build_bundle_payload("AQID");
    // [AUDIT-4 P2.5] Jito sendBundle params are [[txs...], {encoding}] —
    // the encoding object lives INSIDE params, not at the root.
    assert_eq!(
        payload["params"][1]["encoding"], "base64",
        "Must use base64 encoding (not base58)"
    );
    assert!(payload.get("encoding").is_none());
}

#[test]
fn p10_jito_bundle_method_correct() {
    let payload = arb_network::jito_submitter::build_bundle_payload("test");
    assert_eq!(payload["method"], "sendBundle");
    assert_eq!(payload["jsonrpc"], "2.0");
}

// ═══════════════════════════════════════════════════════
// P11. TOKEN REGISTRY COMPLETENESS
// ═══════════════════════════════════════════════════════

#[test]
fn p11_all_tiers_populated() {
    use arb_config::tokens::*;
    let all = all_tokens();
    for tier in [
        TokenTier::Hub,
        TokenTier::YieldStable,
        TokenTier::LST,
        TokenTier::BlueChip,
        TokenTier::Memecoin,
        TokenTier::Emerging,
    ] {
        let count = all.iter().filter(|t| t.tier == tier).count();
        assert!(count >= 2, "Tier {:?} needs ≥2 tokens, has {}", tier, count);
    }
}

// ═══════════════════════════════════════════════════════
// P12. FLASH LOAN ACCOUNTING
// ═══════════════════════════════════════════════════════

#[test]
fn p12_flash_fee_exactly_01bp() {
    // [FEE-AUDIT] On-chain Kamino flashLoanFeeSf = 1e-5 = 0.1 bp.
    for &amount in &[1_000_000u64, 1_000_000_000, 10_000_000_000, 500_000_000_000] {
        let pairs = vec![("A".into(), "B".into())];
        let plan = arb_executor::build_tx_plan(&pairs, amount, 1000, "T", 800_000, 0).unwrap();
        let fee = plan.flash_repay_amount - plan.flash_borrow_amount;
        let expected = (amount + 99_999) / 100_000; // integer ceil of amount×1e-5
        assert_eq!(
            fee, expected,
            "Flash fee mismatch for amount {}: got {}, expected {}",
            amount, fee, expected
        );
    }
}

// ═══════════════════════════════════════════════════════
// P13. RPCFAST PRODUCTION CHECKLIST (from 2026 guide)
// ═══════════════════════════════════════════════════════

#[test]
fn p13_commitment_is_processed() {
    let tokyo = std::fs::read_to_string("config_tokyo.toml").unwrap();
    assert!(
        tokyo.contains("commitment = \"processed\""),
        "Must use 'processed' commitment for fastest state (rpcfast checklist)"
    );
}

#[test]
fn p13_simulate_before_send_enabled() {
    let tokyo = std::fs::read_to_string("config_tokyo.toml").unwrap();
    assert!(
        tokyo.contains("simulate_before_send = true"),
        "Must simulate before send (rpcfast checklist: failed simulation costs zero)"
    );
}

#[test]
fn p13_max_accounts_configured() {
    let tokyo = std::fs::read_to_string("config_tokyo.toml").unwrap();
    assert!(
        tokyo.contains("max_accounts_per_tx = 25"),
        "Must limit accounts to 25 per side (rpcfast checklist: Solana limit 64)"
    );
}

#[test]
fn p13_revert_rate_threshold_configured() {
    let tokyo = std::fs::read_to_string("config_tokyo.toml").unwrap();
    assert!(
        tokyo.contains("max_revert_rate_pct"),
        "Must have revert rate threshold (rpcfast checklist: >30% = bug)"
    );
}

#[test]
fn p13_tip_profit_share_configured() {
    let tokyo = std::fs::read_to_string("config_tokyo.toml").unwrap();
    assert!(
        tokyo.contains("tip_profit_share_pct"),
        "Must have tip profit share (rpcfast checklist: 50-60% for competitive bidding)"
    );
}

// ═══════════════════════════════════════════════════════
// P14. SECURITY FINAL CHECK
// ═══════════════════════════════════════════════════════

#[test]
fn p14_dry_run_true_in_all_configs() {
    for file in &["config.toml", "config_tokyo.toml", "config_frankfurt.toml"] {
        if let Ok(content) = std::fs::read_to_string(file) {
            assert!(
                content.contains("dry_run = true"),
                "SECURITY: {} must have dry_run=true before deployment review",
                file
            );
        }
    }
}

#[test]
fn p14_no_api_keys_in_code() {
    let crates_dir = std::path::Path::new("crates");
    let mut found = false;
    walk_rs(crates_dir, &mut |path, content| {
        let code: String = content
            .lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n");
        for pattern in &["api_key = \"", "x_token = \"sk_", "private_key = \""] {
            if code.contains(pattern) {
                let trimmed = &pattern[..pattern.len().min(20)];
                eprintln!("SECURITY: Found '{}...' in {:?}", trimmed, path);
                found = true;
            }
        }
    });
    assert!(!found, "No API keys or secrets in source code");
}

fn walk_rs(dir: &std::path::Path, cb: &mut dyn FnMut(&std::path::Path, &str)) {
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() && !path.to_string_lossy().contains("target") {
                walk_rs(&path, cb);
            } else if path.extension().map_or(false, |e| e == "rs") {
                if let Ok(content) = std::fs::read_to_string(&path) {
                    cb(&path, &content);
                }
            }
        }
    }
}
