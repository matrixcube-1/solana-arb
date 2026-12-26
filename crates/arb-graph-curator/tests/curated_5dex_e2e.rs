//! T5c — End-to-End 5-DEX Curated Pool Pipeline Proof (`RaydiumV4`, `RaydiumCpmm`,
//! `RaydiumClmm`, `OrcaWhirlpool`, `PumpSwap`):
//!   Curation (`GraphCurator` + Stage-2 TVL) -> Geyser watch keys -> `AccountStore` hydration
//!   + `hydrate_pool_state_ro` -> `PoolUniverse::from_curated_pools` routing -> `0-ULP` `quote_pool_state_exact`.

use arb_b2b_engine::{
    hydrate_pool_state_ro, new_shared_pool_universe, quote_pool_state_exact, ExecutableDex,
    PoolStateEnum, DEFAULT_CALIBRATED_REBATE_BPS,
};
use arb_graph_curator::sources::compute_stage2_pool_tvl_usd;
use arb_graph_curator::token2022_shield::SPL_TOKEN_PROGRAM_STR;
use arb_graph_curator::{CuratorFilterConfig, GraphCurator, RawDiscoveredPool};
use arb_quote_exact::pumpswap::{
    FEE_CONFIG_DISC, FEE_CONFIG_OFF_FLAT_FEES, FEE_CONFIG_OFF_TIERS_LEN,
    FEE_CONFIG_OFF_TIERS_START, GLOBAL_CFG_OFF_CREATOR_FEE_BPS, GLOBAL_CFG_OFF_LP_FEE_BPS,
    GLOBAL_CFG_OFF_PROTO_FEE_BPS, POOL_DISC as PS_POOL_DISC, PUMPSWAP_FEE_CONFIG_STR,
    PUMPSWAP_GLOBAL_CONFIG_STR,
};
use arb_quote_exact::store::AccountStore;
use arb_quote_exact::{pda, raydium_clmm, whirlpool};
use solana_sdk::pubkey::Pubkey;

const WSOL_STR: &str = "So11111111111111111111111111111111111111112";
const USDC_STR: &str = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";
const CLMM_CPMM_POOL_DISC: [u8; 8] = [247, 237, 227, 245, 215, 195, 222, 70];
const AMM_CONFIG_DISC: [u8; 8] = [218, 244, 33, 104, 203, 203, 43, 111];
const CLMM_TA_DISC: [u8; 8] = [192, 155, 85, 205, 49, 249, 129, 42];
const WHIRLPOOL_DISC: [u8; 8] = [63, 149, 209, 12, 225, 128, 99, 9];
const WHIRLPOOL_FIXED_TA_DISC: [u8; 8] = [69, 97, 189, 190, 110, 7, 66, 187];

fn spl_token_account(mint: &Pubkey, amount: u64) -> Vec<u8> {
    let mut b = vec![0u8; 165];
    b[0..32].copy_from_slice(mint.as_ref());
    b[64..72].copy_from_slice(&amount.to_le_bytes());
    b[108] = 1; // AccountState::Initialized
    b
}

fn spl_mint_account(decimals: u8, supply: u64) -> Vec<u8> {
    let mut b = vec![0u8; 82];
    b[36..44].copy_from_slice(&supply.to_le_bytes());
    b[44] = decimals;
    b[45] = 1; // is_initialized
    b
}

fn make_v4_pool_bytes(
    mint_a: &Pubkey,
    mint_b: &Pubkey,
    vault_a: &Pubkey,
    vault_b: &Pubkey,
) -> Vec<u8> {
    let mut d = vec![0u8; 752];
    d[0..8].copy_from_slice(&6u64.to_le_bytes()); // status = SwapOnly (6)
    d[48..56].copy_from_slice(&1u64.to_le_bytes()); // state = 1
    d[176..184].copy_from_slice(&25u64.to_le_bytes()); // swap_fee_num
    d[184..192].copy_from_slice(&10_000u64.to_le_bytes()); // swap_fee_den
    d[336..368].copy_from_slice(vault_a.as_ref());
    d[368..400].copy_from_slice(vault_b.as_ref());
    d[400..432].copy_from_slice(mint_a.as_ref());
    d[432..464].copy_from_slice(mint_b.as_ref());
    d
}

fn make_cpmm_pool_and_cfg(
    cfg_pk: &Pubkey,
    mint_a: &Pubkey,
    mint_b: &Pubkey,
    vault_a: &Pubkey,
    vault_b: &Pubkey,
    spl_prog: &Pubkey,
) -> (Vec<u8>, Vec<u8>) {
    let mut p = vec![0u8; 637];
    p[..8].copy_from_slice(&CLMM_CPMM_POOL_DISC);
    p[8..40].copy_from_slice(cfg_pk.as_ref());
    p[72..104].copy_from_slice(vault_a.as_ref());
    p[104..136].copy_from_slice(vault_b.as_ref());
    p[168..200].copy_from_slice(mint_a.as_ref());
    p[200..232].copy_from_slice(mint_b.as_ref());
    p[232..264].copy_from_slice(spl_prog.as_ref());
    p[264..296].copy_from_slice(spl_prog.as_ref());

    let mut cfg = vec![0u8; 236];
    cfg[..8].copy_from_slice(&AMM_CONFIG_DISC);
    cfg[12..20].copy_from_slice(&2_500u64.to_le_bytes());
    (p, cfg)
}

fn make_clmm_pool_cfg_and_arrays(
    pool_pk: &Pubkey,
    cfg_pk: &Pubkey,
    mint_a: &Pubkey,
    mint_b: &Pubkey,
    vault_a: &Pubkey,
    vault_b: &Pubkey,
) -> (Vec<u8>, Vec<u8>, Vec<(Pubkey, Vec<u8>)>) {
    let tick_spacing: u16 = 10;
    let step = i32::from(tick_spacing) * 60; // 600
    let mut p = vec![0u8; raydium_clmm::POOL_LEN];
    p[..8].copy_from_slice(&CLMM_CPMM_POOL_DISC);
    p[9..41].copy_from_slice(cfg_pk.as_ref());
    p[73..105].copy_from_slice(mint_a.as_ref());
    p[105..137].copy_from_slice(mint_b.as_ref());
    p[137..169].copy_from_slice(vault_a.as_ref());
    p[169..201].copy_from_slice(vault_b.as_ref());
    p[235..237].copy_from_slice(&tick_spacing.to_le_bytes());
    p[237..253].copy_from_slice(&50_000_000_000u128.to_le_bytes());
    p[253..269].copy_from_slice(&(1u128 << 64).to_le_bytes());
    p[269..273].copy_from_slice(&0i32.to_le_bytes()); // tick_current = 0
    // Mark array slots -2..=2 initialized in in-account bitmap (bit = slot_idx + 512)
    for slot_idx in -2i64..=2 {
        let bit_pos = (slot_idx + 512) as usize;
        let word_off = raydium_clmm::off::TICK_ARRAY_BITMAP + (bit_pos / 64) * 8;
        let cur = u64::from_le_bytes(p[word_off..word_off + 8].try_into().unwrap());
        p[word_off..word_off + 8].copy_from_slice(&(cur | (1u64 << (bit_pos % 64))).to_le_bytes());
    }

    let mut cfg = vec![0u8; 117];
    cfg[..8].copy_from_slice(&AMM_CONFIG_DISC);
    cfg[raydium_clmm::off::CFG_TRADE_FEE_RATE..raydium_clmm::off::CFG_TRADE_FEE_RATE + 4]
        .copy_from_slice(&2_500u32.to_le_bytes());
    cfg[raydium_clmm::off::CFG_TICK_SPACING..raydium_clmm::off::CFG_TICK_SPACING + 2]
        .copy_from_slice(&tick_spacing.to_le_bytes());

    let mut arrays = Vec::new();
    for k in -2i32..=2 {
        let start = k * step;
        let mut ta = vec![0u8; raydium_clmm::TICK_ARRAY_LEN];
        ta[..8].copy_from_slice(&CLMM_TA_DISC);
        ta[8..40].copy_from_slice(pool_pk.as_ref());
        ta[40..44].copy_from_slice(&start.to_le_bytes());
        // Initialize boundary ticks (slot 0 and slot 59) with liquidity_net = 0, liquidity_gross > 0
        for slot_i in [0usize, 59] {
            let b = 44 + slot_i * 168;
            let tick_idx = start + (slot_i as i32) * i32::from(tick_spacing);
            ta[b..b + 4].copy_from_slice(&tick_idx.to_le_bytes());
            ta[b + 4..b + 20].copy_from_slice(&0i128.to_le_bytes());
            ta[b + 20..b + 36].copy_from_slice(&1_000_000u128.to_le_bytes());
        }
        let arr_pk = Pubkey::from(pda::clmm_tick_array(&pool_pk.to_bytes(), start).unwrap());
        arrays.push((arr_pk, ta));
    }
    (p, cfg, arrays)
}

fn make_whirlpool_and_arrays(
    pool_pk: &Pubkey,
    mint_a: &Pubkey,
    mint_b: &Pubkey,
    vault_a: &Pubkey,
    vault_b: &Pubkey,
) -> (Vec<u8>, Vec<(Pubkey, Vec<u8>)>) {
    let tick_spacing: u16 = 64;
    let step = i32::from(tick_spacing) * 88; // 5632
    let mut d = vec![0u8; whirlpool::WHIRLPOOL_LEN];
    d[..8].copy_from_slice(&WHIRLPOOL_DISC);
    d[41..43].copy_from_slice(&tick_spacing.to_le_bytes());
    d[43..45].copy_from_slice(&tick_spacing.to_le_bytes()); // fee_tier_index == tick_spacing (non-adaptive)
    d[45..47].copy_from_slice(&3_000u16.to_le_bytes()); // 30 bps
    d[49..65].copy_from_slice(&50_000_000_000u128.to_le_bytes());
    d[65..81].copy_from_slice(&(1u128 << 64).to_le_bytes());
    d[81..85].copy_from_slice(&0i32.to_le_bytes());
    d[101..133].copy_from_slice(mint_a.as_ref());
    d[133..165].copy_from_slice(vault_a.as_ref());
    d[181..213].copy_from_slice(mint_b.as_ref());
    d[213..245].copy_from_slice(vault_b.as_ref());

    let mut arrays = Vec::new();
    for k in -2i32..=2 {
        let start = k * step;
        let mut ta = vec![0u8; 9988];
        ta[..8].copy_from_slice(&WHIRLPOOL_FIXED_TA_DISC);
        ta[8..12].copy_from_slice(&start.to_le_bytes());
        ta[9956..9988].copy_from_slice(pool_pk.as_ref());
        let arr_pk = Pubkey::from(pda::whirlpool_tick_array(&pool_pk.to_bytes(), start).unwrap());
        arrays.push((arr_pk, ta));
    }
    (d, arrays)
}

fn make_pumpswap_pool_and_configs(
    mint_a: &Pubkey,
    mint_b: &Pubkey,
    vault_a: &Pubkey,
    vault_b: &Pubkey,
) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    // 287-byte PumpSwap layout (with coin_creator + virtual_quote + fee buckets)
    let mut ps = vec![0u8; 287];
    ps[..8].copy_from_slice(&PS_POOL_DISC);
    ps[11..43].copy_from_slice(&[7u8; 32]); // pool_creator
    ps[43..75].copy_from_slice(mint_a.as_ref());
    ps[75..107].copy_from_slice(mint_b.as_ref());
    ps[139..171].copy_from_slice(vault_a.as_ref());
    ps[171..203].copy_from_slice(vault_b.as_ref());
    ps[203..211].copy_from_slice(&1_000_000_000u64.to_le_bytes()); // lp_supply > 0

    let mut gcfg = vec![0u8; 899];
    gcfg[GLOBAL_CFG_OFF_LP_FEE_BPS..GLOBAL_CFG_OFF_LP_FEE_BPS + 8]
        .copy_from_slice(&20u64.to_le_bytes());
    gcfg[GLOBAL_CFG_OFF_PROTO_FEE_BPS..GLOBAL_CFG_OFF_PROTO_FEE_BPS + 8]
        .copy_from_slice(&5u64.to_le_bytes());
    gcfg[GLOBAL_CFG_OFF_CREATOR_FEE_BPS..GLOBAL_CFG_OFF_CREATOR_FEE_BPS + 8]
        .copy_from_slice(&5u64.to_le_bytes());

    let mut fcfg = vec![0u8; FEE_CONFIG_OFF_TIERS_START];
    fcfg[..8].copy_from_slice(&FEE_CONFIG_DISC);
    fcfg[FEE_CONFIG_OFF_FLAT_FEES..FEE_CONFIG_OFF_FLAT_FEES + 8]
        .copy_from_slice(&20u64.to_le_bytes());
    fcfg[FEE_CONFIG_OFF_FLAT_FEES + 8..FEE_CONFIG_OFF_FLAT_FEES + 16]
        .copy_from_slice(&5u64.to_le_bytes());
    fcfg[FEE_CONFIG_OFF_FLAT_FEES + 16..FEE_CONFIG_OFF_FLAT_FEES + 24]
        .copy_from_slice(&5u64.to_le_bytes());
    fcfg[FEE_CONFIG_OFF_TIERS_LEN..FEE_CONFIG_OFF_TIERS_LEN + 4]
        .copy_from_slice(&0u32.to_le_bytes());

    (ps, gcfg, fcfg)
}

#[test]
fn curated_5dex_pools_are_subscribed_hydrated_routable_and_0ulp_quotable() {
    let wsol: Pubkey = WSOL_STR.parse().unwrap();
    let usdc: Pubkey = USDC_STR.parse().unwrap();
    let spl_prog: Pubkey = SPL_TOKEN_PROGRAM_STR.parse().unwrap();
    let mint_x = Pubkey::new_unique();
    let slot = 500_000_000u64;

    // Build all 5 active DEX pools pairing `mint_x <-> wsol`, plus 1 `wsol <-> usdc` bridge pool
    let p_v4 = Pubkey::new_unique();
    let (v4_va, v4_vb) = (Pubkey::new_unique(), Pubkey::new_unique());
    let v4_bytes = make_v4_pool_bytes(&mint_x, &wsol, &v4_va, &v4_vb);

    let p_cpmm = Pubkey::new_unique();
    let (cpmm_va, cpmm_vb, cpmm_cfg) =
        (Pubkey::new_unique(), Pubkey::new_unique(), Pubkey::new_unique());
    let (cpmm_bytes, cpmm_cfg_bytes) =
        make_cpmm_pool_and_cfg(&cpmm_cfg, &mint_x, &wsol, &cpmm_va, &cpmm_vb, &spl_prog);

    let p_clmm = Pubkey::new_unique();
    let (clmm_va, clmm_vb, clmm_cfg) =
        (Pubkey::new_unique(), Pubkey::new_unique(), Pubkey::new_unique());
    let (clmm_bytes, clmm_cfg_bytes, clmm_arrays) =
        make_clmm_pool_cfg_and_arrays(&p_clmm, &clmm_cfg, &mint_x, &wsol, &clmm_va, &clmm_vb);

    let p_orca = Pubkey::new_unique();
    let (orca_va, orca_vb) = (Pubkey::new_unique(), Pubkey::new_unique());
    let (orca_bytes, orca_arrays) =
        make_whirlpool_and_arrays(&p_orca, &mint_x, &wsol, &orca_va, &orca_vb);

    let p_ps = Pubkey::new_unique();
    let (ps_va, ps_vb) = (Pubkey::new_unique(), Pubkey::new_unique());
    let (ps_bytes, ps_gcfg_bytes, ps_fcfg_bytes) =
        make_pumpswap_pool_and_configs(&mint_x, &wsol, &ps_va, &ps_vb);

    let p_bridge = Pubkey::new_unique();
    let (br_va, br_vb, br_cfg) =
        (Pubkey::new_unique(), Pubkey::new_unique(), Pubkey::new_unique());
    let (br_bytes, br_cfg_bytes) =
        make_cpmm_pool_and_cfg(&br_cfg, &wsol, &usdc, &br_va, &br_vb, &spl_prog);

    // Stage-2 asymmetric CLMM TVL check: $400 quote + $1,200 verified base = $1,600 >= $1,000
    let asym_clmm_tvl = compute_stage2_pool_tvl_usd(400.0, 1_000.0, Some(1.20), 0.0);

    let mk_raw = |pool_pk: Pubkey,
                  dex: ExecutableDex,
                  ma: Pubkey,
                  mb: Pubkey,
                  va: Pubkey,
                  vb: Pubkey,
                  amm_cfg: Option<Pubkey>,
                  tvl: f64,
                  quote_usd: f64,
                  active_tb: Option<i32>,
                  spacing: Option<u16>| RawDiscoveredPool {
        pool_pk,
        dex,
        token_a_mint: ma,
        token_b_mint: mb,
        token_a_program: spl_prog,
        token_b_program: spl_prog,
        decimals_a: 6,
        decimals_b: 9,
        vault_a: Some(va),
        vault_b: Some(vb),
        amm_config: amm_cfg,
        tvl_usd: tvl,
        quote_reserve_usd: quote_usd,
        active_band_2pct_liquidity_usd: if dex.is_constant_product() { tvl } else { 400.0 },
        volume_24h_usd: 15_000.0,
        volume_1h_usd: 1_200.0,
        swaps_30m: 12,
        distinct_signers_1h: 8,
        max_single_swap_usd_1h: 250.0,
        buy_count_1h: 6,
        sell_count_1h: 6,
        base_fee_ppm: 2_500,
        avg_total_fee_ppm_1h: 2_500,
        intra_slot_volatility_ohlc: 0.02,
        implied_token_price_usd: 1.20,
        active_tick_or_bin: active_tb,
        tick_or_bin_spacing: spacing,
        empirical_leg_cu_p99: dex.default_leg_cu_p99(),
        non_hub_mint_raw_account: None,
        non_contiguous_array_indices: Vec::new(),
    };

    let raw_pools = vec![
        mk_raw(p_v4, ExecutableDex::RaydiumV4, mint_x, wsol, v4_va, v4_vb, None, 20_000.0, 10_000.0, None, None),
        mk_raw(p_cpmm, ExecutableDex::RaydiumCpmm, mint_x, wsol, cpmm_va, cpmm_vb, Some(cpmm_cfg), 20_000.0, 10_000.0, None, None),
        mk_raw(p_clmm, ExecutableDex::RaydiumClmm, mint_x, wsol, clmm_va, clmm_vb, Some(clmm_cfg), asym_clmm_tvl, 400.0, Some(0), Some(10)),
        mk_raw(p_orca, ExecutableDex::OrcaWhirlpool, mint_x, wsol, orca_va, orca_vb, None, 20_000.0, 10_000.0, Some(0), Some(64)),
        mk_raw(p_ps, ExecutableDex::PumpSwap, mint_x, wsol, ps_va, ps_vb, None, 20_000.0, 10_000.0, None, None),
        mk_raw(p_bridge, ExecutableDex::RaydiumCpmm, wsol, usdc, br_va, br_vb, Some(br_cfg), 100_000.0, 50_000.0, None, None),
    ];

    let enabled_5dex = vec![
        ExecutableDex::RaydiumV4,
        ExecutableDex::RaydiumCpmm,
        ExecutableDex::RaydiumClmm,
        ExecutableDex::OrcaWhirlpool,
        ExecutableDex::PumpSwap,
    ];
    let cfg = CuratorFilterConfig {
        min_tvl_usd: 1_000.0,
        max_tvl_usd: 500_000_000.0,
        min_quote_reserve_usd: 200.0,
        min_concentrated_active_band_2pct_usd: 150.0,
        min_volume_24h_usd: 0.0,
        min_volume_1h_usd: 0.0,
        min_swaps_30m: 0,
        min_distinct_signers_1h: 1,
        min_max_single_swap_usd_1h: 0.0,
        max_base_fee_ppm: 25_000,
        counterparty_pool_mode: true,
        prewarm_array_radius: 2,
        enabled_dexes: enabled_5dex.clone(),
        max_curated_pools: 8_000,
        max_pools_per_mint: 16,
        ..Default::default()
    };

    let shared = new_shared_pool_universe();
    let mut curator = GraphCurator::new(cfg, wsol, usdc);
    let rep = curator.curate_raw_pools(raw_pools, slot, DEFAULT_CALIBRATED_REBATE_BPS, &shared);

    let snap = shared.load();
    assert_eq!(
        rep.curated_pools, 6,
        "all 5 active DEX pools + 1 bridge must survive curation (asym_clmm_tvl={asym_clmm_tvl})"
    );
    for dex in &enabled_5dex {
        assert!(
            snap.pools.iter().any(|p| p.dex == *dex),
            "curated universe missing DEX {dex:?}"
        );
    }

    // 1. Geyser subscription watch keys must cover pools, vaults, amm_configs, prewarmed arrays, and global configs
    let sub_keys = snap.all_subscribed_account_pubkeys();
    for expected in [
        p_v4, v4_va, v4_vb,
        p_cpmm, cpmm_va, cpmm_vb, cpmm_cfg,
        p_clmm, clmm_va, clmm_vb, clmm_cfg,
        p_orca, orca_va, orca_vb,
        p_ps, ps_va, ps_vb, mint_x,
        p_bridge, br_va, br_vb, br_cfg,
        PUMPSWAP_GLOBAL_CONFIG_STR.parse().unwrap(),
        PUMPSWAP_FEE_CONFIG_STR.parse().unwrap(),
    ] {
        assert!(sub_keys.contains(&expected), "Geyser watch keys missing {expected}");
    }
    for (arr_pk, _) in &clmm_arrays {
        assert!(sub_keys.contains(arr_pk), "Geyser watch keys missing CLMM tick array {arr_pk}");
    }
    for (arr_pk, _) in &orca_arrays {
        assert!(sub_keys.contains(arr_pk), "Geyser watch keys missing Orca tick array {arr_pk}");
    }

    // 2. Hydrate AccountStore and verify every curated pool hydrates cleanly (`!= PoolStateEnum::Unready`)
    let mut store = AccountStore::with_max_slot_lag(2);
    for pk in &sub_keys {
        store.track(pk.to_bytes());
    }
    let mut upsert = |pk: Pubkey, data: &[u8]| store.upsert(pk.to_bytes(), slot, data);

    upsert(p_v4, &v4_bytes);
    upsert(v4_va, &spl_token_account(&mint_x, 50_000_000_000));
    upsert(v4_vb, &spl_token_account(&wsol, 50_000_000_000));

    upsert(p_cpmm, &cpmm_bytes);
    upsert(cpmm_cfg, &cpmm_cfg_bytes);
    upsert(cpmm_va, &spl_token_account(&mint_x, 50_000_000_000));
    upsert(cpmm_vb, &spl_token_account(&wsol, 50_000_000_000));

    upsert(p_clmm, &clmm_bytes);
    upsert(clmm_cfg, &clmm_cfg_bytes);
    upsert(clmm_va, &spl_token_account(&mint_x, 50_000_000_000));
    upsert(clmm_vb, &spl_token_account(&wsol, 50_000_000_000));
    for (arr_pk, bytes) in &clmm_arrays {
        upsert(*arr_pk, bytes);
    }

    upsert(p_orca, &orca_bytes);
    upsert(orca_va, &spl_token_account(&mint_x, 50_000_000_000));
    upsert(orca_vb, &spl_token_account(&wsol, 50_000_000_000));
    for (arr_pk, bytes) in &orca_arrays {
        upsert(*arr_pk, bytes);
    }

    upsert(p_ps, &ps_bytes);
    upsert(ps_va, &spl_token_account(&mint_x, 50_000_000_000));
    upsert(ps_vb, &spl_token_account(&wsol, 50_000_000_000));
    upsert(mint_x, &spl_mint_account(6, 1_000_000_000_000));
    upsert(PUMPSWAP_GLOBAL_CONFIG_STR.parse().unwrap(), &ps_gcfg_bytes);
    upsert(PUMPSWAP_FEE_CONFIG_STR.parse().unwrap(), &ps_fcfg_bytes);

    upsert(p_bridge, &br_bytes);
    upsert(br_cfg, &br_cfg_bytes);
    upsert(br_va, &spl_token_account(&wsol, 50_000_000_000));
    upsert(br_vb, &spl_token_account(&usdc, 50_000_000_000));

    let clmm_ext = Pubkey::from(pda::clmm_bitmap_extension(&p_clmm.to_bytes()).unwrap());
    store.mark_absent(clmm_ext.to_bytes());

    // 3. Routable cycles across all 5 DEXes
    let routes = snap
        .routes_by_mint
        .get(&mint_x)
        .expect("mint_x must have precomputed 2-hop cycles");
    assert!(
        routes.len() >= 20,
        "5 pools on mint_x must form >= 20 directed 2-hop routes, got {}",
        routes.len()
    );

    // 4. Hydrate + 0-ULP integer quote in both directions across all 5 active DEXes
    let mut quoted_dexes = Vec::new();
    for meta in &snap.pools {
        let state = hydrate_pool_state_ro(meta, &store, Some(1_700_000_000), slot, 2, 2);
        assert!(
            !matches!(state, PoolStateEnum::Unready),
            "pool {} ({:?}) failed to hydrate",
            meta.pool_pk,
            meta.dex
        );
        let q_fwd = quote_pool_state_exact(&state, 10_000_000, true)
            .unwrap_or_else(|e| panic!("0-ULP fwd quote failed for {:?}: {e:?}", meta.dex));
        let q_rev = quote_pool_state_exact(&state, 10_000_000, false)
            .unwrap_or_else(|e| panic!("0-ULP rev quote failed for {:?}: {e:?}", meta.dex));
        assert!(q_fwd.amount_out > 0 && q_rev.amount_out > 0);
        if !quoted_dexes.contains(&meta.dex) {
            quoted_dexes.push(meta.dex);
        }
    }
    for dex in &enabled_5dex {
        assert!(
            quoted_dexes.contains(dex),
            "0-ULP quote missing DEX {dex:?}"
        );
    }
}

#[test]
fn curator_scales_to_8000_pools_within_geyser_watch_and_vault_caps() {
    let wsol: Pubkey = WSOL_STR.parse().unwrap();
    let usdc: Pubkey = USDC_STR.parse().unwrap();
    let spl_prog: Pubkey = SPL_TOKEN_PROGRAM_STR.parse().unwrap();

    // 4,000 distinct mints x 2 pools (1 PumpSwap + 1 RaydiumClmm) = 8,000 active 5-DEX pools
    let mut raw = Vec::with_capacity(8_000);
    for i in 0..4_000u32 {
        let mint = Pubkey::new_unique();
        for (idx, dex) in [ExecutableDex::PumpSwap, ExecutableDex::RaydiumClmm]
            .into_iter()
            .enumerate()
        {
            raw.push(RawDiscoveredPool {
                pool_pk: Pubkey::new_unique(),
                dex,
                token_a_mint: mint,
                token_b_mint: wsol,
                token_a_program: spl_prog,
                token_b_program: spl_prog,
                decimals_a: 6,
                decimals_b: 9,
                vault_a: Some(Pubkey::new_unique()),
                vault_b: Some(Pubkey::new_unique()),
                amm_config: (dex == ExecutableDex::RaydiumClmm).then(Pubkey::new_unique),
                tvl_usd: 15_000.0 + f64::from(i) + idx as f64,
                quote_reserve_usd: 7_500.0,
                active_band_2pct_liquidity_usd: 2_500.0,
                volume_24h_usd: 10_000.0,
                volume_1h_usd: 500.0,
                swaps_30m: 5,
                distinct_signers_1h: 4,
                max_single_swap_usd_1h: 150.0,
                buy_count_1h: 3,
                sell_count_1h: 2,
                base_fee_ppm: 2_500,
                avg_total_fee_ppm_1h: 2_500,
                intra_slot_volatility_ohlc: 0.02,
                implied_token_price_usd: 1.0,
                active_tick_or_bin: (dex == ExecutableDex::RaydiumClmm).then_some(0),
                tick_or_bin_spacing: (dex == ExecutableDex::RaydiumClmm).then_some(10),
                empirical_leg_cu_p99: dex.default_leg_cu_p99(),
                non_hub_mint_raw_account: None,
                non_contiguous_array_indices: Vec::new(),
            });
        }
    }

    assert_eq!(GraphCurator::effective_prewarm_radius_for_pool_count(6, 2_000), 6);
    assert_eq!(GraphCurator::effective_prewarm_radius_for_pool_count(6, 3_000), 3);
    assert_eq!(GraphCurator::effective_prewarm_radius_for_pool_count(6, 8_000), 2);

    let cfg = CuratorFilterConfig {
        min_tvl_usd: 1_000.0,
        max_tvl_usd: 500_000_000.0,
        min_quote_reserve_usd: 200.0,
        min_concentrated_active_band_2pct_usd: 150.0,
        min_volume_24h_usd: 0.0,
        min_volume_1h_usd: 0.0,
        min_swaps_30m: 0,
        min_distinct_signers_1h: 1,
        min_max_single_swap_usd_1h: 0.0,
        max_base_fee_ppm: 25_000,
        counterparty_pool_mode: true,
        prewarm_array_radius: 6,
        max_curated_pools: 8_000,
        enabled_dexes: vec![
            ExecutableDex::RaydiumV4,
            ExecutableDex::RaydiumCpmm,
            ExecutableDex::RaydiumClmm,
            ExecutableDex::OrcaWhirlpool,
            ExecutableDex::PumpSwap,
        ],
        ..Default::default()
    };

    let shared = new_shared_pool_universe();
    let mut curator = GraphCurator::new(cfg, wsol, usdc);
    let rep = curator.curate_raw_pools(raw, 500_000_000, DEFAULT_CALIBRATED_REBATE_BPS, &shared);

    assert_eq!(rep.curated_pools, 8_000);
    assert_eq!(rep.curated_mints, 4_000);

    let snap = shared.load();
    let sub_keys = snap.all_subscribed_account_pubkeys();
    let vault_count = snap.pools.len() * 2;
    assert_eq!(vault_count, 16_000);
    assert!(vault_count <= 16_384, "vault watch count {vault_count} exceeds 16_384");
    assert!(
        sub_keys.len() <= 262_144,
        "total watch keys {} exceeds MAX_CURATOR_WATCH_ACCOUNTS (262_144)",
        sub_keys.len()
    );
}
