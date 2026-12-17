//! Deterministic Simulation & Chaos Survival Tests (`24/7/365` DST suite).
//! Run on Linux with `cargo test --test dst_survival_chaos --features solana`.

#[test]
fn dst_risk_manager_strict_corrupt_json_atomic_save_and_utc_rollover() {
    use arb_gate::risk_manager::RiskManager;

    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("dst_risk_chaos_{}_{}", std::process::id(), nanos));
    std::fs::create_dir_all(&dir).unwrap();

    let missing_path = dir.join("missing.json");
    assert!(
        RiskManager::load_state_strict(&missing_path, 0.05, 5, 10_000)
            .unwrap()
            .is_none(),
        "missing state file must yield Ok(None)"
    );

    let corrupt_path = dir.join("corrupt.json");
    std::fs::write(&corrupt_path, b"{truncated_corrupt_json").unwrap();
    assert!(
        RiskManager::load_state_strict(&corrupt_path, 0.05, 5, 10_000).is_err(),
        "corrupt JSON state MUST fail-closed (Err) instead of wiping circuit breaker"
    );

    let valid_path = dir.join("risk_state.json");
    let mut rm = RiskManager::new(0.25, 0.05, 5, 10_000);
    rm.set_max_daily_loss(0.015);
    rm.record_cycle_lamports(2_000_000, 252_000_000);
    rm.record_cycle_lamports(-1_000_000, 251_000_000);
    assert!((rm.profit_factor() - 2.0).abs() < 1e-6);
    assert_eq!(rm.profit_factor_50_x100(), 200);

    RiskManager::save_snapshot(&rm.snapshot(), &valid_path).unwrap();
    let restored = RiskManager::load_state_strict(&valid_path, 0.05, 5, 10_000)
        .unwrap()
        .expect("saved risk snapshot must reload cleanly");
    assert_eq!(restored.cycles_executed(), 2);

    let mut rolled = restored;
    rolled.set_max_daily_loss(0.015);
    rolled.record_cycle_lamports(-16_000_000, 235_000_000);
    let (ok_before, reason_before) = rolled.can_trade();
    assert!(!ok_before);
    assert_eq!(reason_before, "MAX_DAILY_LOSS_REACHED");

    // Midnight UTC rollover clears daily_pnl bucket while keeping cumulative history.
    rolled.rollover_utc_day_if_needed(u64::MAX);
    let (ok_after, _) = rolled.can_trade();
    assert!(ok_after, "UTC day rollover must re-arm daily loss cap");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn dst_dex_parsers_6dex_parity_and_pumpswap_deactivation() {
    use arb_dex_parsers::pumpswap;
    use arb_dex_parsers::{is_deactivated_or_zero_liquidity_pool, PUMPSWAP_PROGRAM};
    use arb_network::shred_entries::dex_program_filter;

    let filter = dex_program_filter();
    assert_eq!(filter.len(), 6, "shred filter must cover strictly the 6 wired DEXes");

    let mut zero_lp_pool = vec![0u8; pumpswap::MIN_LEN];
    zero_lp_pool[..8].copy_from_slice(&pumpswap::POOL_DISC);
    // lp_supply at offset 203 is 0 -> deactivated / zero liquidity
    assert!(is_deactivated_or_zero_liquidity_pool(PUMPSWAP_PROGRAM, &zero_lp_pool));

    let mut live_pool = zero_lp_pool.clone();
    live_pool[203..211].copy_from_slice(&1_000_000u64.to_le_bytes());
    assert!(!is_deactivated_or_zero_liquidity_pool(PUMPSWAP_PROGRAM, &live_pool));
}

#[test]
fn dst_store_bounded_live_max_lag_prevents_tearing_bypass() {
    use arb_quote_exact::store::AccountStore;

    assert_eq!(AccountStore::effective_max_lag(0), u64::MAX);
    let live_lag = AccountStore::effective_live_max_lag(0);
    assert!(live_lag > 0 && live_lag < u64::MAX);
    assert_eq!(AccountStore::effective_live_max_lag(2), 2);
}

#[test]
fn dst_substreams_cursor_ring_bounded_on_finality_stall() {
    use arb_graph_curator::dex_registry::{SubstreamsCursorTracker, MAX_UNFINALIZED_RING};

    let mut tracker = SubstreamsCursorTracker::default();
    for slot in 1..=(MAX_UNFINALIZED_RING as u64 + 512) {
        tracker.on_block_scoped(slot, 0, format!("cursor_{slot}"));
    }
    assert!(tracker.unfinalized_ring.len() <= MAX_UNFINALIZED_RING);
}

#[test]
fn dst_vault_tracker_capacity_stays_bounded() {
    use arb_network::vault_tracker::VaultTracker;

    let vt = VaultTracker::new();
    for i in 0..33_000usize {
        vt.update_balance(&format!("vault_{i}"), i as u64);
    }
    assert!(vt.vault_count() <= 32_768);
}

#[cfg(feature = "solana")]
#[test]
fn dst_alt_manager_lifecycle_deactivate_and_close_ix() {
    use arb_executor::alt_manager::real::{close_lookup_table_ix, deactivate_lookup_table_ix};
    use solana_sdk::pubkey::Pubkey;

    let table = Pubkey::new_unique();
    let authority = Pubkey::new_unique();
    let recipient = Pubkey::new_unique();

    let deact = deactivate_lookup_table_ix(&table, &authority);
    let close = close_lookup_table_ix(&table, &authority, &recipient);
    assert_eq!(deact.program_id, close.program_id);
    assert_ne!(deact.data, close.data);
}
