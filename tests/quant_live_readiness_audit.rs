//! Proof-of-Fix Live-Readiness Audit Suite (`quant_live_readiness_audit.rs`)
//!
//! Every test in this suite formally proves one of the P0/P1 live-execution,
//! Direct-CPI, AMM exact-quote, Geyser ingestion, BlockRazor, RPC mint-owner,
//! and RiskManager fixes, verifying both the pre-fix failure mode and the
//! post-fix behavior with zero degradation on legacy callers.

use arb_config::BlockrazorConfig;
use arb_gate::RiskManager;
use arb_graph::snapshot::SnapshotService;
use arb_network::{BlockrazorClient, PoolUpdate};
use arb_quote_exact::store::{AccountStore, Venue};
use arb_quote_exact::{ExactQuote, MAX_TX_ARRAYS};

// ─────────────────────────────────────────────────────────────────────────────
// PROOF 01: Raydium CLMM & Meteora DLMM Direct-CPI never pad uninitialized
//           TickArray / BinArray PDAs or uninitialized CLMM BitmapExtension
// ─────────────────────────────────────────────────────────────────────────────

#[cfg(feature = "solana")]
#[test]
fn proof_01_clmm_and_dlmm_never_pad_uninitialized_arrays_or_missing_bitmap_ext() {
    use arb_executor::dex_cpi::{self, meteora_dlmm, raydium_clmm};
    use arb_executor::dex_router_cpi::{DexRouterSwapAccounts, DexType, SwapLeg};
    use solana_sdk::pubkey::Pubkey;

    let payer = Pubkey::new_from_array([0x11; 32]);
    let pool = Pubkey::new_from_array([0x22; 32]);
    let mint_0 = Pubkey::new_from_array([0x33; 32]);
    let mint_1 = Pubkey::new_from_array([0x44; 32]);
    let vault_0 = Pubkey::new_from_array([0x55; 32]);
    let vault_1 = Pubkey::new_from_array([0x66; 32]);
    let amm_cfg = Pubkey::new_from_array([0x77; 32]);
    let ata_0 = Pubkey::new_from_array([0x88; 32]);
    let ata_1 = Pubkey::new_from_array([0x99; 32]);

    // ── Part A: Raydium CLMM with ONLY 1 initialized tick array (bit 512 => start=0) ──
    let mut clmm_data = vec![0u8; raydium_clmm::off::POOL_LEN];
    clmm_data[raydium_clmm::off::AMM_CONFIG..raydium_clmm::off::AMM_CONFIG + 32]
        .copy_from_slice(amm_cfg.as_ref());
    clmm_data[raydium_clmm::off::MINT_0..raydium_clmm::off::MINT_0 + 32]
        .copy_from_slice(mint_0.as_ref());
    clmm_data[raydium_clmm::off::MINT_1..raydium_clmm::off::MINT_1 + 32]
        .copy_from_slice(mint_1.as_ref());
    clmm_data[raydium_clmm::off::VAULT_0..raydium_clmm::off::VAULT_0 + 32]
        .copy_from_slice(vault_0.as_ref());
    clmm_data[raydium_clmm::off::VAULT_1..raydium_clmm::off::VAULT_1 + 32]
        .copy_from_slice(vault_1.as_ref());
    clmm_data[raydium_clmm::off::OBSERVATION_KEY..raydium_clmm::off::OBSERVATION_KEY + 32]
        .copy_from_slice(Pubkey::new_from_array([0xAA; 32]).as_ref());
    clmm_data[raydium_clmm::off::TICK_SPACING..raydium_clmm::off::TICK_SPACING + 2]
        .copy_from_slice(&64u16.to_le_bytes());
    clmm_data[raydium_clmm::off::TICK_CURRENT..raydium_clmm::off::TICK_CURRENT + 4]
        .copy_from_slice(&0i32.to_le_bytes());

    // Set ONLY compressed bit 512 (word 8, bit 0 => start_index = 0):
    let word8_off = raydium_clmm::off::TICK_ARRAY_BITMAP + 8 * 8;
    clmm_data[word8_off..word8_off + 8].copy_from_slice(&1u64.to_le_bytes());

    // Legacy helper still pads 3 entries for backwards-compatible unit tests:
    assert_eq!(
        raydium_clmm::resolve_array_starts_from_bitmap(&clmm_data, 0, 64, true),
        [0, -3840, -7680]
    );
    // New strict helper returns ONLY the 1 initialized array:
    assert_eq!(
        raydium_clmm::resolve_initialized_array_starts_from_bitmap(&clmm_data, 0, 64, true),
        vec![0]
    );

    let clmm_leg = SwapLeg {
        dex: DexType::RaydiumClmmSwap,
        pool_address: pool.to_string(),
        input_mint: mint_0.to_string(),
        output_mint: mint_1.to_string(),
        amount_in: 1_000_000,
        min_return: 1,
    };
    let mut clmm_accts = DexRouterSwapAccounts {
        user_authority: payer.to_string(),
        user_source_token_account: ata_0.to_string(),
        user_destination_token_account: ata_1.to_string(),
        pool_program: raydium_clmm::CLMM_PROGRAM.to_string(),
        pool_account: pool.to_string(),
        pool_source_vault: vault_0.to_string(),
        pool_destination_vault: vault_1.to_string(),
        pool_authority: pool.to_string(),
        pool_fee_account: None,
        pool_data: clmm_data.clone(),
        dlmm_bitmap_ext: None,
        clmm_bitmap_ext: None,
        strict_initialized_arrays: true,
        ..Default::default()
    };

    // With `strict_initialized_arrays = true` and `clmm_bitmap_ext = None`:
    // 9 fixed accounts + 1 initialized TickArray = 10 accounts (NO uninitialized
    // TickArrayBitmapExtension PDA and NO uninitialized padded TickArray PDAs!).
    let ix_no_ext = dex_cpi::real::swap_ix(&clmm_leg, &clmm_accts, &payer)
        .expect("strict CLMM swap with 1 initialized array must compile");
    assert_eq!(ix_no_ext.accounts.len(), 10);
    assert_eq!(
        ix_no_ext.accounts[9].pubkey,
        raydium_clmm::real::tick_array_pda(&pool, 0)
    );
    let uninit_ext_pda = raydium_clmm::real::bitmap_extension_pda(&pool);
    assert!(
        ix_no_ext.accounts.iter().all(|m| m.pubkey != uninit_ext_pda),
        "uninitialized TickArrayBitmapExtension PDA must NOT be passed when absent"
    );

    // When `clmm_bitmap_ext = Some(ext)` (verified in AccountStore), it IS passed readonly:
    clmm_accts.clmm_bitmap_ext = Some(uninit_ext_pda.to_string());
    let ix_with_ext = dex_cpi::real::swap_ix(&clmm_leg, &clmm_accts, &payer)
        .expect("strict CLMM swap with verified bitmap_ext must compile");
    assert_eq!(ix_with_ext.accounts.len(), 11);
    assert_eq!(ix_with_ext.accounts[10].pubkey, uninit_ext_pda);
    assert!(!ix_with_ext.accounts[10].is_writable);

    // When bitmap has ZERO initialized arrays and no extension, fail closed:
    clmm_accts.pool_data[word8_off..word8_off + 8].copy_from_slice(&0u64.to_le_bytes());
    clmm_accts.clmm_bitmap_ext = None;
    assert!(
        dex_cpi::real::swap_ix(&clmm_leg, &clmm_accts, &payer).is_err(),
        "CLMM pool with 0 initialized tick arrays in swap direction must fail closed"
    );

    // ── Part B: Meteora DLMM with ONLY 2 non-contiguous initialized BinArrays ──
    let mut dlmm_data = vec![0u8; meteora_dlmm::off::POOL_LEN];
    let active_id: i32 = -2406; // bin_array_index(-2406) == -35
    dlmm_data[meteora_dlmm::off::ACTIVE_ID..meteora_dlmm::off::ACTIVE_ID + 4]
        .copy_from_slice(&active_id.to_le_bytes());
    dlmm_data[meteora_dlmm::off::MINT_X..meteora_dlmm::off::MINT_X + 32]
        .copy_from_slice(mint_0.as_ref());
    dlmm_data[meteora_dlmm::off::MINT_Y..meteora_dlmm::off::MINT_Y + 32]
        .copy_from_slice(mint_1.as_ref());
    dlmm_data[meteora_dlmm::off::RESERVE_X..meteora_dlmm::off::RESERVE_X + 32]
        .copy_from_slice(vault_0.as_ref());
    dlmm_data[meteora_dlmm::off::RESERVE_Y..meteora_dlmm::off::RESERVE_Y + 32]
        .copy_from_slice(vault_1.as_ref());
    dlmm_data[meteora_dlmm::off::ORACLE..meteora_dlmm::off::ORACLE + 32]
        .copy_from_slice(Pubkey::new_from_array([0xBB; 32]).as_ref());

    for idx in [-35i32, -40i32] {
        let bit_pos = (idx + meteora_dlmm::BIN_ARRAY_BITMAP_SIZE) as usize;
        let word_off = meteora_dlmm::off::BIN_ARRAY_BITMAP + (bit_pos / 64) * 8;
        let cur = u64::from_le_bytes(dlmm_data[word_off..word_off + 8].try_into().unwrap());
        let next = cur | (1u64 << (bit_pos % 64));
        dlmm_data[word_off..word_off + 8].copy_from_slice(&next.to_le_bytes());
    }

    assert_eq!(
        meteora_dlmm::resolve_initialized_bin_indexes_from_bitmap(&dlmm_data, active_id, true),
        vec![-35, -40]
    );

    let dlmm_leg = SwapLeg {
        dex: DexType::MeteoraDlmm,
        pool_address: pool.to_string(),
        input_mint: mint_0.to_string(),
        output_mint: mint_1.to_string(),
        amount_in: 1_000_000,
        min_return: 1,
    };
    let mut dlmm_accts = DexRouterSwapAccounts {
        user_authority: payer.to_string(),
        user_source_token_account: ata_0.to_string(),
        user_destination_token_account: ata_1.to_string(),
        pool_program: meteora_dlmm::DLMM_PROGRAM.to_string(),
        pool_account: pool.to_string(),
        pool_source_vault: vault_0.to_string(),
        pool_destination_vault: vault_1.to_string(),
        pool_authority: pool.to_string(),
        pool_fee_account: None,
        pool_data: dlmm_data,
        dlmm_bitmap_ext: None,
        clmm_bitmap_ext: None,
        strict_initialized_arrays: true,
        ..Default::default()
    };

    // 16 fixed accounts + 2 initialized BinArrays = 18 accounts (no padded -41 PDA!):
    let dlmm_ix = dex_cpi::real::swap_ix(&dlmm_leg, &dlmm_accts, &payer)
        .expect("strict DLMM swap2 with 2 initialized bin arrays must compile");
    assert_eq!(dlmm_ix.accounts.len(), 18);
    assert_eq!(
        dlmm_ix.accounts[16].pubkey,
        meteora_dlmm::real::bin_array_pda(&pool, -35)
    );
    assert_eq!(
        dlmm_ix.accounts[17].pubkey,
        meteora_dlmm::real::bin_array_pda(&pool, -40)
    );

    // Zero initialized bin arrays in swap_for_y=false direction (+36..+511 all zero) => fail closed:
    let reverse_leg = SwapLeg {
        input_mint: mint_1.to_string(),
        output_mint: mint_0.to_string(),
        ..dlmm_leg
    };
    dlmm_accts.pool_data[meteora_dlmm::off::BIN_ARRAY_BITMAP
        ..meteora_dlmm::off::BIN_ARRAY_BITMAP + 128]
        .fill(0);
    assert!(
        dex_cpi::real::swap_ix(&reverse_leg, &dlmm_accts, &payer).is_err(),
        "DLMM pool with 0 initialized bin arrays must fail closed"
    );
}

// ─────────────────────────────────────────────────────────────────────────────
// PROOF 02: Orca Splash Pool (tick_spacing = 32_896) and boundary Whirlpools
//           clamp cleanly in both Direct-CPI and arb-quote-exact
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn proof_02_orca_splash_pool_32896_and_boundary_tick_arrays_clamp_cleanly() {
    use arb_executor::dex_cpi::orca_whirlpool;
    use arb_quote_exact::whirlpool::{off as woff, WHIRLPOOL_LEN};

    let splash_ts: u16 = 32_896;
    let stride = 88 * i32::from(splash_ts); // 2_894_848
    assert_eq!(stride, 2_894_848);

    // Direct-CPI `traversed_array_starts` never steps outside [-2_894_848, 0]:
    assert_eq!(
        orca_whirlpool::traversed_array_starts(0, i32::from(splash_ts), true),
        [0, -2_894_848, -2_894_848]
    );
    assert_eq!(
        orca_whirlpool::traversed_array_starts(0, i32::from(splash_ts), false),
        [0, 0, 0]
    );

    // Build a Splash Whirlpool + its 2 valid FixedTickArrays (-2_894_848 and 0) in AccountStore:
    let pool_pk = [0x42u8; 32];
    let mut wpool = vec![0u8; WHIRLPOOL_LEN];
    wpool[..8].copy_from_slice(&[63, 149, 209, 12, 225, 128, 99, 9]); // WHIRLPOOL_DISC
    wpool[woff::TICK_SPACING..woff::TICK_SPACING + 2].copy_from_slice(&splash_ts.to_le_bytes());
    wpool[woff::FEE_TIER_INDEX_SEED..woff::FEE_TIER_INDEX_SEED + 2]
        .copy_from_slice(&splash_ts.to_le_bytes());
    wpool[woff::FEE_RATE..woff::FEE_RATE + 2].copy_from_slice(&3_000u16.to_le_bytes()); // 30 bps
    wpool[woff::LIQUIDITY..woff::LIQUIDITY + 16]
        .copy_from_slice(&10_000_000_000_000u128.to_le_bytes());
    wpool[woff::SQRT_PRICE..woff::SQRT_PRICE + 16].copy_from_slice(&(1u128 << 64).to_le_bytes());
    wpool[woff::TICK_CURRENT..woff::TICK_CURRENT + 4].copy_from_slice(&0i32.to_le_bytes());
    wpool[woff::MINT_A..woff::MINT_A + 32].copy_from_slice(&[0x01; 32]);
    wpool[woff::MINT_B..woff::MINT_B + 32].copy_from_slice(&[0x02; 32]);

    let make_fixed_ta = |start: i32| -> Vec<u8> {
        let mut ta = vec![0u8; 9988];
        ta[..8].copy_from_slice(&[69, 97, 189, 190, 110, 7, 66, 187]); // FIXED_TA_DISC
        ta[8..12].copy_from_slice(&start.to_le_bytes());
        ta
    };

    let mut store = AccountStore::default();
    store.upsert(pool_pk, 100, &wpool);

    // `wanted_keys` with radius=2 MUST only ask for the 2 valid Splash tick arrays
    // (-2_894_848 and 0), NOT 5 arrays extending to ±5_789_696:
    let wanted = store.wanted_keys(Venue::Whirlpool, &pool_pk, 2);
    let ta_neg = arb_quote_exact::pda::whirlpool_tick_array(&pool_pk, -2_894_848).unwrap();
    let ta_zero = arb_quote_exact::pda::whirlpool_tick_array(&pool_pk, 0).unwrap();
    assert_eq!(wanted.len(), 2, "Splash pool must only track 2 valid tick arrays");
    assert!(wanted.contains(&ta_neg) && wanted.contains(&ta_zero));

    store.upsert(ta_neg, 100, &make_fixed_ta(-2_894_848));
    store.upsert(ta_zero, 100, &make_fixed_ta(0));

    let exact = store
        .build_at_slot_bounded(Venue::Whirlpool, &pool_pk, 2, 1_700_000_000, 100, 2, MAX_TX_ARRAYS)
        .expect("Splash Whirlpool must build cleanly");
    let q_a_to_b = exact
        .quote_exact_in(1_000_000_000, true)
        .expect("Splash Whirlpool a_to_b quote must not fail MissingArrays");
    let q_b_to_a = exact
        .quote_exact_in(1_000_000_000, false)
        .expect("Splash Whirlpool b_to_a quote must not fail MissingArrays");
    assert!(q_a_to_b.amount_out > 990_000_000);
    assert!(q_b_to_a.amount_out > 990_000_000);
}

// ─────────────────────────────────────────────────────────────────────────────
// PROOF 03: AccountStore subscribes up to 3 non-contiguous bitmap arrays per
//           side (matching MAX_TX_ARRAYS = 3 instead of stopping at 1 per side)
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn proof_03_account_store_tracks_up_to_3_non_contiguous_bitmap_arrays_per_side() {
    use arb_quote_exact::raydium_clmm::off as coff;

    let pool_pk = [0x51u8; 32];
    let mut clmm = vec![0u8; 1544];
    clmm[..8].copy_from_slice(&[247, 237, 227, 245, 215, 195, 222, 70]);
    clmm[coff::AMM_CONFIG..coff::AMM_CONFIG + 32].copy_from_slice(&[0x61; 32]);
    clmm[coff::TICK_SPACING..coff::TICK_SPACING + 2].copy_from_slice(&10u16.to_le_bytes()); // stride = 600
    clmm[coff::TICK_CURRENT..coff::TICK_CURRENT + 4].copy_from_slice(&0i32.to_le_bytes()); // cur = 0

    // Set 3 non-contiguous bits below cur_idx=0: compressed = 511 (-1 => -600),
    // 507 (-5 => -3000), 503 (-9 => -5400), plus 3 above: 513 (+600), 518 (+3600), 522 (+6000)
    for rel in [-1i32, -5, -9, 1, 6, 10] {
        let bit_pos = (512 + rel) as usize;
        let off = coff::TICK_ARRAY_BITMAP + (bit_pos / 64) * 8;
        let cur = u64::from_le_bytes(clmm[off..off + 8].try_into().unwrap());
        clmm[off..off + 8].copy_from_slice(&(cur | (1u64 << (bit_pos % 64))).to_le_bytes());
    }

    let mut store = AccountStore::default();
    store.upsert(pool_pk, 50, &clmm);
    let wanted =
        store.wanted_keys_with_bitmap_depth(Venue::RaydiumClmm, &pool_pk, 1, MAX_TX_ARRAYS);

    for expected_start in [-600i32, -3000, -5400, 600, 3600, 6000] {
        let pda = arb_quote_exact::pda::clmm_tick_array(&pool_pk, expected_start).unwrap();
        assert!(
            wanted.contains(&pda),
            "AccountStore::wanted_keys missed non-contiguous bitmap TickArray start={expected_start}"
        );
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// PROOF 04: Frozen (state == 2) & Uninitialized (state == 0) SPL vaults
//           rejected fail-closed in both parser and exact-quote layer
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn proof_04_frozen_and_uninitialized_spl_vaults_rejected_everywhere() {
    let mut spl = vec![0u8; 165];
    spl[64..72].copy_from_slice(&75_000_000_000u64.to_le_bytes());

    // State 0 (Uninitialized) -> rejected:
    spl[108] = 0;
    assert_eq!(arb_dex_parsers::spl_token::parse_balance(&spl), None);
    assert_eq!(arb_quote_exact::spl_token_amount(&spl), None);

    // State 2 (Frozen) -> rejected (prevents routing into frozen vaults!):
    spl[108] = 2;
    assert_eq!(arb_dex_parsers::spl_token::parse_balance(&spl), None);
    assert_eq!(arb_quote_exact::spl_token_amount(&spl), None);

    // State 1 (Initialized) -> accepted with exact balance:
    spl[108] = 1;
    assert_eq!(
        arb_dex_parsers::spl_token::parse_balance(&spl),
        Some(75_000_000_000)
    );
    assert_eq!(
        arb_quote_exact::spl_token_amount(&spl),
        Some(75_000_000_000)
    );
}

// ─────────────────────────────────────────────────────────────────────────────
// PROOF 05: Deactivated / paused / zero-liquidity pools detected across all 5
//           DEX programs and immediately evicted from SnapshotService
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn proof_05_deactivated_and_zero_liquidity_pools_detected_and_evicted_from_snapshot() {
    // 1. Verify parser-level detection across all 5 Direct-CPI programs:
    let mut v4_paused = vec![0u8; 752];
    v4_paused[0..8].copy_from_slice(&7u64.to_le_bytes()); // status = 7 (not 1 or 6)
    v4_paused[8..16].copy_from_slice(&1u64.to_le_bytes());
    assert!(arb_dex_parsers::is_deactivated_or_zero_liquidity_pool(
        arb_dex_parsers::RAYDIUM_V4_PROGRAM,
        &v4_paused
    ));

    let mut cpmm_halted = vec![0u8; 637];
    cpmm_halted[..8].copy_from_slice(&[0xf7, 0xed, 0xe3, 0xf5, 0xd7, 0xc3, 0xde, 0x46]);
    cpmm_halted[329] = 0b0000_0100; // swap disabled bit
    assert!(arb_dex_parsers::is_deactivated_or_zero_liquidity_pool(
        arb_dex_parsers::RAYDIUM_CPMM_PROGRAM,
        &cpmm_halted
    ));

    let mut clmm_zero_liq = vec![0u8; 1544];
    clmm_zero_liq[..8].copy_from_slice(&[0xf7, 0xed, 0xe3, 0xf5, 0xd7, 0xc3, 0xde, 0x46]);
    clmm_zero_liq[253..269].copy_from_slice(&(1u128 << 64).to_le_bytes()); // sqrt_price > 0, liq = 0
    assert!(arb_dex_parsers::is_deactivated_or_zero_liquidity_pool(
        arb_dex_parsers::RAYDIUM_CLMM_PROGRAM,
        &clmm_zero_liq
    ));

    let mut whirl_zero_liq = vec![0u8; 653];
    whirl_zero_liq[..8].copy_from_slice(&[0x3f, 0x95, 0xd1, 0x0c, 0xe1, 0x80, 0x63, 0x09]);
    whirl_zero_liq[65..81].copy_from_slice(&(1u128 << 64).to_le_bytes()); // sqrt_price > 0, liq = 0
    assert!(arb_dex_parsers::is_deactivated_or_zero_liquidity_pool(
        arb_dex_parsers::ORCA_WHIRLPOOL_PROGRAM,
        &whirl_zero_liq
    ));

    let mut dlmm_disabled = vec![0u8; 904];
    dlmm_disabled[..8].copy_from_slice(&[0x21, 0x0b, 0x31, 0x62, 0xb5, 0x65, 0xb1, 0x0d]);
    dlmm_disabled[82] = 1; // status != 0
    assert!(arb_dex_parsers::is_deactivated_or_zero_liquidity_pool(
        arb_dex_parsers::METEORA_DLMM_PROGRAM,
        &dlmm_disabled
    ));

    // 2. Verify live eviction in SnapshotService via `"pool-evict"` tombstone:
    let mut svc = SnapshotService::new(64);
    let pool_addr = "PoolLiveThenPaused1111111111111111111111111".to_string();
    svc.apply_update(&PoolUpdate {
        pool_address: pool_addr.clone(),
        dex: "raydium_v4".into(),
        token_a_mint: arb_config::SOL_MINT.into(),
        token_b_mint: arb_config::USDC_MINT.into(),
        reserve_a: 1_000_000_000_000,
        reserve_b: 150_000_000_000,
        fee_rate: 0.0025,
        slot: 500,
        timestamp_ms: 1_700_000_000_000,
        sqrt_price_x64: None,
        liquidity: None,
        pool_type: 0,
        pool_program: arb_dex_parsers::RAYDIUM_V4_PROGRAM.into(),
        vault_a: Some("VaultA1111111111111111111111111111111111111".into()),
        vault_b: Some("VaultB1111111111111111111111111111111111111".into()),
        clmm_tick_data: None,
        active_id: None,
        bin_step: None,
        vault_deduct: (0, 0),
        amm_config: None,
        amm_config_fee_ppm: None,
    });
    assert!(svc.get_pool_reserves(&pool_addr).is_some());

    svc.apply_update(&PoolUpdate {
        pool_address: pool_addr.clone(),
        dex: "pool-evict".into(),
        token_a_mint: String::new(),
        token_b_mint: String::new(),
        reserve_a: 0,
        reserve_b: 0,
        fee_rate: 0.0,
        slot: 501,
        timestamp_ms: 1_700_000_000_400,
        sqrt_price_x64: None,
        liquidity: None,
        pool_type: 0,
        pool_program: arb_dex_parsers::RAYDIUM_V4_PROGRAM.into(),
        vault_a: None,
        vault_b: None,
        clmm_tick_data: None,
        active_id: None,
        bin_step: None,
        vault_deduct: (0, 0),
        amm_config: None,
        amm_config_fee_ppm: None,
    });
    assert!(
        svc.get_pool_reserves(&pool_addr).is_none(),
        "deactivated pool must be evicted immediately instead of remaining routable"
    );
    assert_eq!(svc.last_slot(), 501);
}

// ─────────────────────────────────────────────────────────────────────────────
// PROOF 06: PumpSwap Geyser owner-filter scoping + curated classic SPL token
//           pre-seeding prevent 4096-vault & max_tokens starvation
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn proof_06_pumpswap_scoping_and_curated_token_preseeding_prevent_starvation() {
    let live_dexes = vec![
        "raydium_v4".to_string(),
        "raydium_clmm".to_string(),
        "raydium_cpmm".to_string(),
        "orca_whirlpool".to_string(),
        "meteora_dlmm".to_string(),
    ];
    let progs = arb_dex_parsers::program_ids_for_dexes(&live_dexes);
    assert_eq!(progs.len(), 5);
    assert!(!progs.contains(&arb_dex_parsers::PUMPSWAP_PROGRAM));
    // Empty slice preserves all 6 programs for back-compat:
    assert_eq!(arb_dex_parsers::program_ids_for_dexes(&[]).len(), 6);

    let mut svc = SnapshotService::new(80);
    svc.set_exclude_valuation_only_vaults(true);
    let seeded = svc.seed_curated_spl_tokens();
    assert!(seeded >= 25, "expected curated classic SPL tokens pre-seeded, got {seeded}");
    assert!(svc.decimals_cache_len() >= 27);
    // Known Token-2022 mints (e.g. PYUSD) must NOT be pre-seeded:
    assert!(
        !svc.mints_ref()
            .iter()
            .any(|m| m == "2b1kV6DkPAnxd5ixfnxCpjxmKwqjjaYmCZfHsFu24GXo")
    );
    // Core BlueChip/LST mints (JitoSOL, RAY, JUP) ARE pre-seeded before Geyser churn:
    for core_mint in [
        "J1toso1uCk3RLmjorhTtrVwY9HJ7X8V9yYac6Y7kGCPn",
        "4k3Dyjzvzp8eMZWUXbBCjEvwSkkk59S5iCNLY3QrkX6R",
        "JUPyiwrYJFskUPiHa7hkeR8VUtAeFoSYbKedZNsDvCN",
    ] {
        assert!(svc.mints_ref().iter().any(|m| m == core_mint));
    }

    let mints_before_churn = svc.mints_ref().len();
    for i in 0..200u32 {
        svc.apply_update(&PoolUpdate {
            pool_address: format!("PumpPool{i:036}"),
            dex: "pumpswap".into(),
            token_a_mint: arb_config::SOL_MINT.into(),
            token_b_mint: format!("PumpMint{i:036}"),
            reserve_a: 0,
            reserve_b: 0,
            fee_rate: 0.0025,
            slot: 1000 + u64::from(i),
            timestamp_ms: 1_700_000_000_000,
            sqrt_price_x64: None,
            liquidity: None,
            pool_type: 0,
            pool_program: arb_dex_parsers::PUMPSWAP_PROGRAM.into(),
            vault_a: Some(format!("PumpVaultA{i:034}")),
            vault_b: Some(format!("PumpVaultB{i:034}")),
            clmm_tick_data: None,
            active_id: None,
            bin_step: None,
            vault_deduct: (0, 0),
            amm_config: None,
            amm_config_fee_ppm: None,
        });
    }
    assert!(
        svc.drain_new_vault_addrs().is_empty(),
        "excluded PumpSwap updates must consume 0 Geyser vault watch slots"
    );
    assert_eq!(svc.mints_ref().len(), mints_before_churn);
}

// ─────────────────────────────────────────────────────────────────────────────
// PROOF 07: BlockRazor `mode = "fast"` strips `revertProtection` & `safeWindow`
//           on the HTTP wire even when `revert_protection = true` in TOML
// ─────────────────────────────────────────────────────────────────────────────

#[tokio::test]
async fn proof_07_blockrazor_fast_mode_strips_revert_protection_over_http() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let captured_bodies = std::sync::Arc::new(tokio::sync::Mutex::new(Vec::<String>::new()));
    let cap_clone = captured_bodies.clone();

    let server = tokio::spawn(async move {
        for _ in 0..2 {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let mut buf = Vec::new();
            let mut chunk = [0u8; 2048];
            let header_end = loop {
                let n = stream.read(&mut chunk).await.unwrap_or(0);
                if n == 0 {
                    return;
                }
                buf.extend_from_slice(&chunk[..n]);
                if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    break pos;
                }
            };
            let head = String::from_utf8_lossy(&buf[..header_end]).into_owned();
            let mut body_bytes = buf.split_off(header_end + 4);
            let content_len = head
                .lines()
                .find_map(|l| {
                    l.to_ascii_lowercase()
                        .strip_prefix("content-length:")
                        .and_then(|v| v.trim().parse::<usize>().ok())
                })
                .unwrap_or(0);
            while body_bytes.len() < content_len {
                let n = stream.read(&mut chunk).await.unwrap_or(0);
                if n == 0 {
                    break;
                }
                body_bytes.extend_from_slice(&chunk[..n]);
            }
            cap_clone
                .lock()
                .await
                .push(String::from_utf8_lossy(&body_bytes[..content_len]).into_owned());
            let resp_body = r#"{"signature":"5MockSigFastOk"}"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                resp_body.len(),
                resp_body
            );
            let _ = stream.write_all(resp.as_bytes()).await;
        }
    });

    let http = reqwest::Client::new();
    let base_url = format!("http://{addr}");

    // 1. Production `config_live*.toml` shape: mode="fast", revert_protection=true, safe_window=5
    let fast_cfg = BlockrazorConfig {
        enabled: true,
        endpoint: base_url.clone(),
        api_key: "unit-test-br-key".into(),
        api_key_env: String::new(),
        mode: "fast".into(),
        safe_window: 5,
        revert_protection: true,
        max_tps: 0,
    };
    let fast_client = BlockrazorClient::new(&http, &fast_cfg).unwrap();
    fast_client.send_transaction("dHhGYXN0").await.unwrap();

    // 2. SandwichMitigation mode: revert_protection=true, safe_window=5
    let sm_cfg = BlockrazorConfig {
        mode: "sandwichMitigation".into(),
        ..fast_cfg
    };
    let sm_client = BlockrazorClient::new(&http, &sm_cfg).unwrap();
    sm_client.send_transaction("dHhTbQ==").await.unwrap();

    server.await.unwrap();
    let bodies = captured_bodies.lock().await;
    assert_eq!(bodies.len(), 2);

    let fast_json: serde_json::Value = serde_json::from_str(&bodies[0]).unwrap();
    assert_eq!(fast_json["mode"], "fast");
    assert!(
        fast_json.get("revertProtection").is_none(),
        "fast mode MUST NOT serialize revertProtection: {}",
        bodies[0]
    );
    assert!(
        fast_json.get("safeWindow").is_none(),
        "fast mode MUST NOT serialize safeWindow: {}",
        bodies[0]
    );

    let sm_json: serde_json::Value = serde_json::from_str(&bodies[1]).unwrap();
    assert_eq!(sm_json["mode"], "sandwichMitigation");
    assert_eq!(sm_json["revertProtection"], true);
    assert_eq!(sm_json["safeWindow"], 5);
}

// ─────────────────────────────────────────────────────────────────────────────
// PROOF 08: RiskManager `max_daily_loss_sol` trips hard circuit breaker even
//           when consecutive_failures == 0 and balance > min_hub_balance
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn proof_08_risk_manager_max_daily_loss_trips_hard_circuit_breaker() {
    let mut rm = RiskManager::new(5.0, 0.5, 5, 10_000);
    rm.set_max_daily_loss(0.25);
    assert_eq!(rm.can_trade(), (true, "OK"));

    // Loss #1 (-0.15 SOL), followed by a tiny win (+0.001 SOL => resets consecutive_failures to 0!),
    // followed by Loss #2 (-0.11 SOL) => cumulative realized PnL = -0.259 SOL <= -0.25 SOL!
    rm.record_cycle(-0.15, 4.85);
    rm.record_cycle(0.001, 4.851);
    assert_eq!(rm.can_trade(), (true, "OK"));

    rm.record_cycle(-0.11, 4.741);
    assert!(rm.balance() > 0.5, "hub balance is still well above min_hub_balance");
    assert_eq!(
        rm.can_trade(),
        (false, "MAX_DAILY_LOSS_REACHED"),
        "cumulative drawdown breaker must halt trading at -0.259 SOL <= -0.25 SOL"
    );
}

// ─────────────────────────────────────────────────────────────────────────────
// PROOF 09: L=2 Prometheus counter, CPMM creator_fee_rate inclusion, and
//           batch JSON-RPC classic-SPL vs Token-2022 mint classification
// ─────────────────────────────────────────────────────────────────────────────

#[tokio::test]
async fn proof_09_l2_metrics_cpmm_creator_fee_and_mint_owner_classification() {
    use base64::Engine as _;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    // 1. L=2 Prometheus cycle counter:
    let m = arb_metrics::Metrics::new();
    m.record_cycles_detected(2, 9);
    m.record_cycles_detected(3, 4);
    let prom = m.export_prometheus();
    assert!(
        prom.contains("arb_cycles_detected_total{length=\"2\"} 9"),
        "missing L=2 Prometheus counter in:\n{prom}"
    );
    assert!(prom.contains("arb_cycles_detected_total{length=\"3\"} 4"));

    // 2. Raydium CPMM AmmConfig: base `parse_amm_config_fee_ppm` returns `trade_fee_rate`
    //    (2500 ppm when `enable_creator_fee == false`), while `parse_cpmm_effective_fee_ppm`
    //    adds `creator_fee_rate` (@108) strictly when `enable_creator_fee == true`:
    let mut cpmm_cfg = vec![0u8; 236];
    cpmm_cfg[..8].copy_from_slice(&[218, 244, 33, 104, 203, 203, 43, 111]); // AMM_CONFIG_DISC
    cpmm_cfg[12..20].copy_from_slice(&2_500u64.to_le_bytes()); // 25 bps trade fee
    cpmm_cfg[108..116].copy_from_slice(&1_500u64.to_le_bytes()); // 15 bps creator fee
    assert_eq!(
        arb_dex_parsers::parse_amm_config_fee_ppm(
            arb_dex_parsers::RAYDIUM_CPMM_PROGRAM,
            &cpmm_cfg
        ),
        Some(2_500)
    );
    assert_eq!(
        arb_dex_parsers::parse_cpmm_effective_fee_ppm(&cpmm_cfg, false),
        Some(2_500)
    );
    assert_eq!(
        arb_dex_parsers::parse_cpmm_effective_fee_ppm(&cpmm_cfg, true),
        Some(4_000),
        "CPMM effective fee must add creator_fee_rate (2500 + 1500 = 4000 ppm) when enabled"
    );

    // 3. Batch JSON-RPC `try_fetch_mint_info` classifies 82-byte Tokenkeg vs Token-2022:
    let mut spl_mint = vec![0u8; 82];
    spl_mint[44] = 6; // decimals = 6
    spl_mint[45] = 1; // is_initialized = true
    let spl_b64 = base64::engine::general_purpose::STANDARD.encode(&spl_mint);

    let mut t22_mint = vec![0u8; 166]; // extended Token-2022 mint (>82B)
    t22_mint[44] = 9;
    t22_mint[45] = 1;
    let t22_b64 = base64::engine::general_purpose::STANDARD.encode(&t22_mint);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let rpc_srv = tokio::spawn(async move {
        if let Ok((mut s, _)) = listener.accept().await {
            let mut buf = [0u8; 4096];
            let _ = s.read(&mut buf).await;
            let body = serde_json::json!({
                "jsonrpc": "2.0",
                "id": 1,
                "result": {
                    "context": { "slot": 999 },
                    "value": [
                        {
                            "owner": arb_dex_parsers::SPL_TOKEN_PROGRAM,
                            "data": [spl_b64, "base64"]
                        },
                        {
                            "owner": "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb",
                            "data": [t22_b64, "base64"]
                        }
                    ]
                }
            })
            .to_string();
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = s.write_all(resp.as_bytes()).await;
        }
    });

    let client = reqwest::Client::new();
    let mints = vec![
        "MintClassicSpl11111111111111111111111111111".to_string(),
        "MintToken2022Ext111111111111111111111111111".to_string(),
    ];
    let infos = arb_network::try_fetch_mint_info(&client, &format!("http://{addr}"), &mints)
        .await
        .expect("mock RPC must resolve batch mint info");
    rpc_srv.await.unwrap();

    assert_eq!(infos.len(), 2);
    assert_eq!(infos[0].decimals, Some(6));
    assert_eq!(infos[0].is_classic_spl_82b, Some(true));
    assert_eq!(infos[1].decimals, Some(9));
    assert_eq!(
        infos[1].is_classic_spl_82b,
        Some(false),
        "Token-2022 mint must NOT be classified as classic 82-byte SPL"
    );
}
