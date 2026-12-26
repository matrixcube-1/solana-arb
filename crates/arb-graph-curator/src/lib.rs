//! `arb-graph-curator` — Module A: The Graph (`SVM`) Long-Tail Curation, Anti-Toxic `Token-2022`
//! Shield, 8 Hard Filters, `MEV_Score` Ranking, ALT Array Pre-Warming, and `ArcSwap` Publisher.

pub mod curator;
pub mod dex_registry;
pub mod sources;
pub mod token2022_shield;

pub use curator::{CurationAuditReport, CuratorFilterConfig, GraphCurator};
pub use dex_registry::{
    b2b_prospect_sqe_filter, compute_discounted_substreams_start_block,
    estimate_monthly_substreams_cost_usd, executable_dex_sqe_filter, lookup_svm_dex_by_program,
    SubstreamsCursorTracker, SubstreamsSegmentWindow, SvmDexDescriptor, UnfinalizedSlotCursor,
    PINAX_DEX_POOLS_SPKG_URL, PINAX_DEX_SWAPS_SPKG_URL, PINAX_SPL_TOKEN_SPKG_URL,
    PINAX_SVM_DEX_DB_SPKG_URL, SAFE_CURATION_START_LAG_BLOCKS,
    SOLANA_COMMON_FOUNDATIONAL_SPKG_URL, SUBSTREAMS_75PCT_DISCOUNT_MIN_LAG_BLOCKS,
    SUBSTREAMS_TIER2_SEGMENT_BLOCKS, THE_GRAPH_SVM_37_DEXES,
};
pub use sources::{
    compute_stage2_pool_tvl_usd, decode_onchain_pool_topology,
    exchange_streamingfast_api_key_for_jwt, normalize_pinax_v1_svm_base, GeyserDiscoveredPoolHint,
    PinaxSvmSwapRow, PinaxTokenApiSource, PoolDiscoverySource, RawDiscoveredPool,
    SharedGeyserDiscoveredPools, StaticDiscoverySource, CANONICAL_WSOL_USDC_BRIDGE_POOLS,
    STREAMINGFAST_AUTH_ISSUE_URL,
};
pub use token2022_shield::{
    inspect_mint_account_bytes, MintSafetyVerdict, SPL_TOKEN_PROGRAM_STR, TOKEN_2022_PROGRAM_STR,
};

#[cfg(test)]
mod tests {
    use super::*;
    use arb_b2b_engine::{new_shared_pool_universe, ExecutableDex};
    use solana_sdk::pubkey::Pubkey;

    fn sample_valid_pool(
        dex: ExecutableDex,
        hub: Pubkey,
        mint: Pubkey,
        spl_prog: Pubkey,
    ) -> RawDiscoveredPool {
        RawDiscoveredPool {
            pool_pk: Pubkey::new_unique(),
            dex,
            token_a_mint: mint,
            token_b_mint: hub,
            token_a_program: spl_prog,
            token_b_program: spl_prog,
            decimals_a: 6,
            decimals_b: 9,
            vault_a: Some(Pubkey::new_unique()),
            vault_b: Some(Pubkey::new_unique()),
            amm_config: None,
            tvl_usd: 85_000.0,
            quote_reserve_usd: 42_000.0,
            active_band_2pct_liquidity_usd: 12_000.0,
            volume_24h_usd: 140_000.0,
            volume_1h_usd: 9_500.0,
            swaps_30m: 38,
            distinct_signers_1h: 29,
            max_single_swap_usd_1h: 650.0,
            buy_count_1h: 22,
            sell_count_1h: 16,
            base_fee_ppm: 2_500,
            avg_total_fee_ppm_1h: 2_800,
            intra_slot_volatility_ohlc: 0.042,
            implied_token_price_usd: 0.0125,
            active_tick_or_bin: Some(-140),
            tick_or_bin_spacing: Some(10),
            empirical_leg_cu_p99: 82_000,
            non_hub_mint_raw_account: None,
            non_contiguous_array_indices: Vec::new(),
        }
    }

    #[test]
    fn v37_curator_keeps_up_to_twelve_wsol_usdc_bridge_pools() {
        let wsol = Pubkey::new_unique();
        let usdc = Pubkey::new_unique();
        let spl_prog: Pubkey = SPL_TOKEN_PROGRAM_STR.parse().unwrap();
        let bridges = |n: usize| -> Vec<RawDiscoveredPool> {
            (0..n)
                .map(|i| {
                    let mut p = sample_valid_pool(ExecutableDex::RaydiumCpmm, wsol, usdc, spl_prog);
                    p.quote_reserve_usd = 10_000.0 + i as f64 * 1_000.0;
                    p
                })
                .collect()
        };
        let run = |cfg: CuratorFilterConfig| -> Vec<Pubkey> {
            let shared = new_shared_pool_universe();
            let mut curator = GraphCurator::new(cfg, wsol, usdc);
            curator.curate_raw_pools(
                bridges(14),
                490_000_000,
                arb_b2b_engine::DEFAULT_CALIBRATED_REBATE_BPS,
                &shared,
            );
            let snap = shared.load();
            snap.pools.iter().map(|m| m.pool_pk).collect()
        };

        assert_eq!(CuratorFilterConfig::default().max_hub_bridge_pools, 12);
        assert_eq!(run(CuratorFilterConfig::default()).len(), 12);
        let legacy = CuratorFilterConfig {
            max_hub_bridge_pools: 4,
            ..Default::default()
        };
        assert_eq!(run(legacy).len(), 4);
    }

    #[test]
    fn registry_holds_all_37_substreams_svm_dexes_and_75pct_discount_math() {
        assert_eq!(THE_GRAPH_SVM_37_DEXES.len(), 37);
        assert_eq!(
            lookup_svm_dex_by_program("LBUZKhRxPF3XUpBCjp4YzTKgLccjZhTSDM9YuVaPwxo")
                .unwrap()
                .executable,
            Some(ExecutableDex::MeteoraDlmm)
        );
        // 6.48M blocks/mo + ~20 GiB filtered payload -> ~$14.27 full price vs ~$3.57 at > 1,000 blocks lag!
        let full = estimate_monthly_substreams_cost_usd(6_480_000, 20.0, 0);
        let disc = estimate_monthly_substreams_cost_usd(6_480_000, 20.0, 1_050);
        assert!((disc - full * 0.25).abs() < 1e-9);
        assert!(disc < 4.0, "expected ~$3.57/mo (< $25 Free plan), got {disc}");
        assert_eq!(compute_discounted_substreams_start_block(500_000, 100), 498_950);

        // Segment-aligned `1,000`-block Tier-2 cache window + `BlockUndoSignal` state machine:
        let win = SubstreamsSegmentWindow::compute_1000_segment_aligned(490_543_210, 9_000);
        assert_eq!(win.stop_block_num, 490_542_000);
        assert_eq!(win.start_block_num, 490_533_000);
        assert!(executable_dex_sqe_filter().contains("program:pAMMBay6oceH9fJKBRHGP5D4bD4sWpmSwMn52FMfXEA"));

        let mut cursor_sm = SubstreamsCursorTracker::default();
        cursor_sm.on_block_scoped(100, 95, "cur_100".into());
        cursor_sm.on_block_scoped(101, 95, "cur_101".into());
        cursor_sm.on_block_scoped(102, 96, "cur_102".into());
        let undone = cursor_sm.on_block_undo_signal(100, "cur_100".into());
        assert_eq!(undone, vec![102, 101]);
        assert_eq!(cursor_sm.last_valid_cursor, "cur_100");

        assert_eq!(
            normalize_pinax_v1_svm_base("https://token-api.thegraph.com/"),
            "https://api.pinax.network/v1/svm"
        );
        assert_eq!(
            normalize_pinax_v1_svm_base("https://api.pinax.network/"),
            "https://api.pinax.network/v1/svm"
        );

        // Pinax ClickHouse can emit JSON `null` in optional columns; ensure deserialization never fails.
        let nullable_json = r#"{
            "block_num": 479094248,
            "datetime": null,
            "timestamp": null,
            "signature": "sig1",
            "transaction_index": null,
            "instruction_index": null,
            "stack_height": null,
            "fee_payer": null,
            "signer": null,
            "compute_units_consumed": null,
            "program_id": "pAMMBay6oceH9fJKBRHGP5D4bD4sWpmSwMn52FMfXEA",
            "amm": null,
            "amm_pool": "BVBHBmbzntHDGk1cZPBUYoKj6M7ea94MQwixzqJHVtBa",
            "user": null,
            "input_mint": "So11111111111111111111111111111111111111112",
            "input_amount": "1000000",
            "input_value": null,
            "output_mint": "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v",
            "output_amount": "200000",
            "output_value": null,
            "protocol": null
        }"#;
        let row: PinaxSvmSwapRow = serde_json::from_str(nullable_json).unwrap();
        assert_eq!(row.block_num, 479_094_248);
        assert_eq!(row.stack_height, 1);
        assert_eq!(row.signer, "");
        assert_eq!(row.input_value, 0.0);
    }

    #[test]
    fn curator_enforces_all_8_hard_filters_prewarms_arrays_and_publishes_arcswap() {
        let wsol = Pubkey::new_unique();
        let usdc = Pubkey::new_unique();
        let spl_prog: Pubkey = SPL_TOKEN_PROGRAM_STR.parse().unwrap();
        let tok2022_prog: Pubkey = TOKEN_2022_PROGRAM_STR.parse().unwrap();

        let good_mint = Pubkey::new_unique();
        let orphan_mint = Pubkey::new_unique();
        let honeypot_mint = Pubkey::new_unique();

        let p1 = sample_valid_pool(ExecutableDex::PumpSwap, wsol, good_mint, spl_prog);
        let mut p2 = sample_valid_pool(ExecutableDex::MeteoraDlmm, wsol, good_mint, spl_prog);
        p2.implied_token_price_usd = 0.0131; // 4.8% inter-DEX spread!

        // Orphan single-pool mint (must be rejected by Hard Filter #7!)
        let p_orphan = sample_valid_pool(ExecutableDex::RaydiumCpmm, wsol, orphan_mint, spl_prog);

        // Honeypot (`sell_count_1h == 0`, rejected by Hard Filter #8!)
        let mut p_hp1 = sample_valid_pool(ExecutableDex::PumpSwap, wsol, honeypot_mint, spl_prog);
        p_hp1.sell_count_1h = 0;
        let mut p_hp2 = sample_valid_pool(ExecutableDex::RaydiumV4, wsol, honeypot_mint, spl_prog);
        p_hp2.sell_count_1h = 0;

        // Uninspected Token-2022 mint (fail-closed by Hard Filter #8!)
        let mut p_uninspected_2022 =
            sample_valid_pool(ExecutableDex::RaydiumClmm, wsol, good_mint, tok2022_prog);
        p_uninspected_2022.non_hub_mint_raw_account = None;

        // Whale-dominated CEX pool (`tvl_usd = 2_000_000 > 500_000`, rejected by Hard Filter #1!)
        let mut p_giant = sample_valid_pool(ExecutableDex::OrcaWhirlpool, wsol, good_mint, spl_prog);
        p_giant.tvl_usd = 2_000_000.0;

        let shared = new_shared_pool_universe();
        let mut curator = GraphCurator::new(CuratorFilterConfig::default(), wsol, usdc);
        let rep = curator.curate_raw_pools(
            vec![p1, p2, p_orphan, p_hp1, p_hp2, p_uninspected_2022, p_giant],
            490_000_000,
            arb_b2b_engine::DEFAULT_CALIBRATED_REBATE_BPS,
            &shared,
        );

        assert_eq!(rep.curated_mints, 1);
        assert_eq!(rep.curated_pools, 2);
        assert_eq!(rep.rejected_single_pool_topology, 1);
        assert_eq!(rep.rejected_toxic_or_honeypot, 3);
        assert_eq!(rep.rejected_tvl, 1);
        assert!(rep.prewarmed_alt_arrays >= 9); // ±4 DLMM BinArrays pre-derived!

        let snap = shared.load();
        assert_eq!(snap.pools.len(), 2);
        assert_eq!(snap.routes_by_mint.get(&good_mint).unwrap().len(), 2);
    }

    #[test]
    fn counterparty_pool_mode_admits_solvent_passive_leg_and_rejects_one_way_honeypot() {
        let wsol = Pubkey::new_unique();
        let usdc = Pubkey::new_unique();
        let spl_prog: Pubkey = SPL_TOKEN_PROGRAM_STR.parse().unwrap();
        let tok2022_prog: Pubkey = TOKEN_2022_PROGRAM_STR.parse().unwrap();

        let good_mint = Pubkey::new_unique();
        let hp_mint = Pubkey::new_unique();

        let active_primary = sample_valid_pool(ExecutableDex::MeteoraDlmm, wsol, good_mint, spl_prog);
        let mut passive_counterparty =
            sample_valid_pool(ExecutableDex::RaydiumClmm, wsol, good_mint, spl_prog);
        passive_counterparty.volume_24h_usd = 0.0;
        passive_counterparty.volume_1h_usd = 0.0;
        passive_counterparty.swaps_30m = 0;
        passive_counterparty.distinct_signers_1h = 0;
        passive_counterparty.max_single_swap_usd_1h = 0.0;
        passive_counterparty.buy_count_1h = 0;
        passive_counterparty.sell_count_1h = 0;

        // One-way honeypot (buys=10, sells=0) must still be rejected in counterparty_pool_mode
        let mut one_way = sample_valid_pool(ExecutableDex::OrcaWhirlpool, wsol, good_mint, spl_prog);
        one_way.buy_count_1h = 10;
        one_way.sell_count_1h = 0;

        // Uninspected Token-2022 must still be rejected
        let mut uninspected_t22 =
            sample_valid_pool(ExecutableDex::OrcaWhirlpool, wsol, good_mint, tok2022_prog);
        uninspected_t22.non_hub_mint_raw_account = None;

        // Honeypot-only mint with 2 one-way pools
        let mut hp1 = sample_valid_pool(ExecutableDex::OrcaWhirlpool, wsol, hp_mint, spl_prog);
        hp1.buy_count_1h = 8;
        hp1.sell_count_1h = 0;
        let mut hp2 = sample_valid_pool(ExecutableDex::RaydiumClmm, wsol, hp_mint, spl_prog);
        hp2.buy_count_1h = 7;
        hp2.sell_count_1h = 0;

        let cfg = CuratorFilterConfig {
            counterparty_pool_mode: true,
            ..Default::default()
        };
        let shared = new_shared_pool_universe();
        let mut curator = GraphCurator::new(cfg, wsol, usdc);
        let rep = curator.curate_raw_pools(
            vec![active_primary, passive_counterparty, one_way, uninspected_t22, hp1, hp2],
            490_000_100,
            arb_b2b_engine::DEFAULT_CALIBRATED_REBATE_BPS,
            &shared,
        );
        assert_eq!(rep.curated_mints, 1);
        assert_eq!(rep.curated_pools, 2);
        assert_eq!(rep.rejected_toxic_or_honeypot, 4);
    }

    #[test]
    fn pumpswap_with_token2022_zero_fee_meteora_dlmm_counterparties_curates_cleanly() {
        let wsol = Pubkey::new_unique();
        let usdc = Pubkey::new_unique();
        let spl_prog: Pubkey = SPL_TOKEN_PROGRAM_STR.parse().unwrap();
        let tok2022_prog: Pubkey = TOKEN_2022_PROGRAM_STR.parse().unwrap();
        let claudia_like_mint = Pubkey::new_unique();

        // Build a valid zero-fee Token-2022 Mint (166 B header + EXT_METADATA_POINTER (type=18, len=64))
        let mut t22_mint = vec![0u8; 234];
        t22_mint[44] = 6; // decimals
        t22_mint[45] = 1; // is_initialized
        t22_mint[165] = 1; // AccountType::Mint
        t22_mint[166..168].copy_from_slice(&18u16.to_le_bytes());
        t22_mint[168..170].copy_from_slice(&64u16.to_le_bytes());

        let mut p_ps = sample_valid_pool(ExecutableDex::PumpSwap, wsol, claudia_like_mint, tok2022_prog);
        p_ps.token_b_program = spl_prog;
        p_ps.non_hub_mint_raw_account = Some((TOKEN_2022_PROGRAM_STR.to_string(), t22_mint.clone()));

        let mut p_dlmm1 = sample_valid_pool(ExecutableDex::MeteoraDlmm, wsol, claudia_like_mint, tok2022_prog);
        p_dlmm1.token_b_program = spl_prog;
        p_dlmm1.non_hub_mint_raw_account = Some((TOKEN_2022_PROGRAM_STR.to_string(), t22_mint.clone()));

        let mut p_dlmm2 = sample_valid_pool(ExecutableDex::MeteoraDlmm, wsol, claudia_like_mint, tok2022_prog);
        p_dlmm2.token_b_program = spl_prog;
        p_dlmm2.non_hub_mint_raw_account = Some((TOKEN_2022_PROGRAM_STR.to_string(), t22_mint));

        // Raydium V4 must still reject Token-2022
        let mut p_v4_bad = sample_valid_pool(ExecutableDex::RaydiumV4, wsol, claudia_like_mint, tok2022_prog);
        p_v4_bad.token_b_program = spl_prog;

        let shared = new_shared_pool_universe();
        let mut curator = GraphCurator::new(CuratorFilterConfig::default(), wsol, usdc);
        let rep = curator.curate_raw_pools(
            vec![p_ps, p_dlmm1, p_dlmm2, p_v4_bad],
            490_000_200,
            arb_b2b_engine::DEFAULT_CALIBRATED_REBATE_BPS,
            &shared,
        );
        assert_eq!(rep.curated_mints, 1);
        assert_eq!(rep.curated_pools, 3);
        assert_eq!(rep.rejected_toxic_or_honeypot, 1);
        let snap = shared.load();
        assert_eq!(
            snap.pools.iter().filter(|p| p.dex == ExecutableDex::PumpSwap).count(),
            1
        );
        assert_eq!(
            snap.pools.iter().filter(|p| p.dex == ExecutableDex::MeteoraDlmm).count(),
            2
        );
    }

    #[test]
    fn lot4_red_derive_prewarmed_arrays_includes_non_contiguous_bitmap_pdas() {
        let wsol = Pubkey::new_unique();
        let usdc = Pubkey::new_unique();
        let spl_prog: Pubkey = SPL_TOKEN_PROGRAM_STR.parse().unwrap();
        let mut p = sample_valid_pool(ExecutableDex::RaydiumClmm, wsol, usdc, spl_prog);
        p.active_tick_or_bin = Some(0);
        p.tick_or_bin_spacing = Some(10);
        p.non_contiguous_array_indices = vec![180_000, -180_000];

        let cfg = CuratorFilterConfig {
            prewarm_array_radius: 2,
            ..CuratorFilterConfig::default()
        };
        let curator = GraphCurator::new(cfg, wsol, usdc);
        let derived = curator.derive_prewarmed_arrays(&p);
        let far_pos = Pubkey::from(
            arb_quote_exact::pda::clmm_tick_array(&p.pool_pk.to_bytes(), 180_000).unwrap(),
        );
        let far_neg = Pubkey::from(
            arb_quote_exact::pda::clmm_tick_array(&p.pool_pk.to_bytes(), -180_000).unwrap(),
        );
        assert!(
            derived.contains(&far_pos) && derived.contains(&far_neg),
            "derive_prewarmed_arrays must include non-contiguous bitmap PDAs"
        );
    }

    #[test]
    fn toxic_subcounters_split_t22_shield_one_way_and_no_two_way() {
        let wsol = Pubkey::new_unique();
        let usdc = Pubkey::new_unique();
        let spl_prog: Pubkey = SPL_TOKEN_PROGRAM_STR.parse().unwrap();
        let tok2022_prog: Pubkey = TOKEN_2022_PROGRAM_STR.parse().unwrap();
        let mint_ok = Pubkey::new_unique();
        let mint_no_two_way = Pubkey::new_unique();

        let p_ok1 = sample_valid_pool(ExecutableDex::OrcaWhirlpool, wsol, mint_ok, spl_prog);
        let p_ok2 = sample_valid_pool(ExecutableDex::RaydiumClmm, wsol, mint_ok, spl_prog);

        // 1) One-way honeypot (buys=9, sells=0)
        let mut p_one_way = sample_valid_pool(ExecutableDex::PumpSwap, wsol, mint_ok, spl_prog);
        p_one_way.buy_count_1h = 9;
        p_one_way.sell_count_1h = 0;

        // 2) T22 shield (uninspected Token-2022)
        let mut p_t22 = sample_valid_pool(ExecutableDex::OrcaWhirlpool, wsol, mint_ok, tok2022_prog);
        p_t22.non_hub_mint_raw_account = None;

        // 3) Group with 2 pools where neither has two-way trades (buys=0, sells=0)
        let mut p_ntw1 = sample_valid_pool(ExecutableDex::OrcaWhirlpool, wsol, mint_no_two_way, spl_prog);
        p_ntw1.buy_count_1h = 0;
        p_ntw1.sell_count_1h = 0;
        let mut p_ntw2 = sample_valid_pool(ExecutableDex::RaydiumClmm, wsol, mint_no_two_way, spl_prog);
        p_ntw2.buy_count_1h = 0;
        p_ntw2.sell_count_1h = 0;

        let cfg = CuratorFilterConfig {
            counterparty_pool_mode: true,
            ..Default::default()
        };
        let shared = new_shared_pool_universe();
        let mut curator = GraphCurator::new(cfg, wsol, usdc);
        let rep = curator.curate_raw_pools(
            vec![p_ok1, p_ok2, p_one_way, p_t22, p_ntw1, p_ntw2],
            490_000_300,
            arb_b2b_engine::DEFAULT_CALIBRATED_REBATE_BPS,
            &shared,
        );
        assert_eq!(rep.curated_pools, 2);
        assert_eq!(rep.rejected_honeypot_one_way, 1);
        assert_eq!(rep.rejected_t22_shield, 1);
        assert_eq!(rep.rejected_no_two_way, 2);
        assert_eq!(rep.rejected_toxic_or_honeypot, 4);

        // Classic mode (`counterparty_pool_mode = false`) also splits zero-activity (`no_two_way`)
        // from active one-way (`honeypot_one_way`).
        let mut p_c_one_way = sample_valid_pool(ExecutableDex::PumpSwap, wsol, mint_ok, spl_prog);
        p_c_one_way.buy_count_1h = 3;
        p_c_one_way.sell_count_1h = 0;
        let mut p_c_zero = sample_valid_pool(ExecutableDex::OrcaWhirlpool, wsol, mint_ok, spl_prog);
        p_c_zero.buy_count_1h = 0;
        p_c_zero.sell_count_1h = 0;
        let mut classic = GraphCurator::new(
            CuratorFilterConfig {
                counterparty_pool_mode: false,
                ..Default::default()
            },
            wsol,
            usdc,
        );
        let rep_classic = classic.curate_raw_pools(
            vec![p_c_one_way, p_c_zero],
            490_000_301,
            arb_b2b_engine::DEFAULT_CALIBRATED_REBATE_BPS,
            &shared,
        );
        assert_eq!(rep_classic.rejected_honeypot_one_way, 1);
        assert_eq!(rep_classic.rejected_no_two_way, 1);
        assert_eq!(rep_classic.rejected_toxic_or_honeypot, 2);
    }
}
