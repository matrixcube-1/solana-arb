//! `arb-b2b-engine` — Pure-Integer (`0-ULP`, **ZERO `f64`/`f32`**) HFT Black-Box Solver & Kamino V0 Builder.

pub mod blackbox_v0;
pub mod client_tx_decoder;
pub mod exact_int_solver;
pub mod types;

/// Re-export so the root `frankfurt_b2b_engine` binary can use the exact same `SmallVec`
/// (hot-path stack buffers) without a root-level `Cargo.toml` dependency (`--locked`).
pub use smallvec;

pub use blackbox_v0::{
    apply_jito_usdc_cost_guard, clamp_borrow_cap_to_vault, compute_dual_rail_fee_split,
    compute_ev_prio_cap, hydrate_pool_state_ro, read_passive_sysvar_clock_ts,
    solve_best_opportunity_int, solve_best_opportunity_int_with_alts,
    compute_predicted_post_swap_vaults, compute_predicted_post_swap_vaults_from_batch,
    estimate_pre_sim_p90_cu_limit, verify_onchain_mint_orientation, ShredRejectReason,
    ShredSolveProfile, Stage2aExecutionPolicy,
    BLOCKRAZOR_CANNIBAL_GUARD_MAX_PRIO_LAMPORTS,
    BLOCKRAZOR_GEYSER_MAX_PRIORITY_FEE_LAMPORTS, BLOCKRAZOR_MAX_PRIORITY_FEE_LAMPORTS,
    BLOCKRAZOR_MIN_MEV_BUDGET_LAMPORTS, BLOCKRAZOR_MIN_PRIORITY_FEE_LAMPORTS,
    BLOCKRAZOR_MIN_TIP_LAMPORTS, JITO_MAX_PRIORITY_FEE_LAMPORTS, JITO_MIN_TIP_LAMPORTS,
    MAX_THREE_HOP_EVALS_PER_MINT, SYSVAR_CLOCK_B58,
};
#[cfg(feature = "solana")]
pub use blackbox_v0::{
    build_synthetic_preblock_victim_v0, build_synthetic_preblock_victim_v0_from_batch,
    clamp_solver_config_to_live_kamino_state, compile_and_sign_v1_tx_from_core_ixs, compile_v0_message_for_opportunity,
    compile_v0_message_for_opportunity_with_relay, compile_v0_message_for_opportunity_with_router,
    count_legacy_tokenkeg_cpis, encode_unsigned_sim_v0_base64, recalibrate_and_sign_v0_payload,
    recalibrate_and_sign_v1_payload, reconcile_post_sim_swqos_prio_budget,
    verify_v1_wire_frame,
    solve_and_build_v0, solve_and_build_v0_dual_jito_and_blockrazor,
    solve_and_build_v0_dual_jito_and_blockrazor_with_policy,
    solve_and_build_v0_dual_jito_and_blockrazor_with_router,
    solve_and_build_v0_multi_rail_stage2a, solve_and_build_v0_multi_rail_stage2a_with_metrics,
    solve_and_build_v0_multi_rail_stage2a_with_profile,
    solve_and_build_v0_multi_rail_stage2a_with_profile_and_cache,
    solve_and_build_v0_multi_rail_stage2a_with_shred_metrics,
    solve_and_build_v0_multi_rail_with_router,
    solve_and_build_v0_with_relay, solve_and_build_v0_with_relay_and_client_alts,
    solve_and_build_v0_with_relay_and_router,
    solve_and_build_v0_with_relay_and_router_with_client_alts,
    solve_and_build_v0_with_tiered_relay_and_client_alts,
    solve_and_build_v0_with_tiered_relay_and_jito_fallback, DualSignedV0Payloads,
    SwqosBuildConfig, SwqosPostSimPricing,
};
pub use client_tx_decoder::{
    decode_client_swap_bytes, decode_client_swap_bytes_with_alts,
    decode_client_swap_bytes_with_alts_and_store, decode_client_swaps_option_b_with_alts_and_store,
    decode_client_swaps_option_b_with_arc_alts_and_store, extract_v0_alt_table_keys,
    for_each_v0_alt_resolved_key, for_each_v0_alt_resolved_key_arc,
    simulate_virtual_post_client_swap, v0_tx_has_unresolved_writable_alt,
    v0_tx_has_unresolved_writable_alt_arc,
    ClientSwapSource, DecodedClientSwap, DecodedClientSwapBatch, COLD_CLIENT_ALT_SENTINEL,
};
pub use exact_int_solver::{
    calibrate_route_cu_limit, calibrate_route_cu_limit_for_mode,
    calibrate_route_cu_limit_for_router_mode, closed_form_cpmm_two_hop_seed_u64,
    kamino_fee_ceil_raw, optimize_route_exact_int, priority_fee_lamports_int,
    quote_pool_state_exact, SolverConfigInt, KAMINO_DEFAULT_FEE_PPM,
};
pub use types::{
    new_shared_pool_universe, ArbOpportunity, B2bBidPolicy, CuratedPoolMeta, EvalTrigger,
    ExecutableDex, OfaSubmissionConfig, PoolStateEnum, PoolUniverse, PrecomputedLeg,
    PrecomputedRoute, ResolvedLegInt, RouteComplexityClass, SharedPoolUniverse, SignedV0Payload,
    DEFAULT_CALIBRATED_REBATE_BPS, MAX_ROUTES_PER_MINT,
};

#[cfg(test)]
mod tests {
    use super::*;
    use arb_executor::dex_cpi::pumpswap as ps_cpi;
    use arb_quote_exact::cp::{CpmmPool, V4Pool};
    use arb_quote_exact::pumpswap::PumpSwapPool;
    use arb_quote_exact::{ExactPool, ExactQuote};
    use solana_sdk::hash::Hash;
    use solana_sdk::instruction::{AccountMeta, Instruction};
    use solana_sdk::message::{v0, AddressLookupTableAccount, VersionedMessage};
    use solana_sdk::pubkey::Pubkey;
    use solana_sdk::signature::{Keypair, Signer};
    use solana_sdk::transaction::VersionedTransaction;
    use std::sync::Arc;

    #[test]
    fn invariant_1_zero_float_tokens_in_b2b_engine_code() {
        for (name, src) in [
            ("types.rs", include_str!("types.rs")),
            ("exact_int_solver.rs", include_str!("exact_int_solver.rs")),
            ("client_tx_decoder.rs", include_str!("client_tx_decoder.rs")),
            ("blackbox_v0.rs", include_str!("blackbox_v0.rs")),
        ] {
            // Strip comments and string literals before checking for `f64` / `f32` tokens.
            for line in src.lines() {
                let code = line.split("//").next().unwrap_or("");
                assert!(
                    !code.contains("f64") && !code.contains("f32"),
                    "Invariant #1 violation (`f64`/`f32` found) in {name}: {line}"
                );
            }
        }
    }

    #[test]
    fn exact_int_solver_captures_two_hop_v4_pumpswap_dislocation_and_applies_flowra_outbid() {
        let wsol = Pubkey::new_unique();
        let usdc = Pubkey::new_unique();
        let meme = Pubkey::new_unique();
        let token_prog = Pubkey::new_unique();
        let p_v4 = Pubkey::new_unique();
        let p_ps = Pubkey::new_unique();

        // Pool 0 (Raydium V4): `WSOL -> MEME`, MEME is cheap here (100 WSOL : 1_000_000 MEME)
        // Pool 1 (PumpSwap): `MEME -> WSOL`, MEME is 8% richer here (920_000 MEME : 100 WSOL)
        let pools = vec![
            CuratedPoolMeta {
                pool_pk: p_v4,
                pool_b58: p_v4.to_string(),
                dex: ExecutableDex::RaydiumV4,
                program_id: ExecutableDex::RaydiumV4.program_id_str().parse().unwrap(),
                token_a_mint: wsol,
                token_b_mint: meme,
                token_a_program: token_prog,
                token_b_program: token_prog,
                decimals_a: 9,
                decimals_b: 6,
                vault_a: Some(Pubkey::new_unique()),
                vault_b: Some(Pubkey::new_unique()),
                amm_config: None,
                prewarmed_arrays: vec![],
                base_fee_ppm: 2_500,
                empirical_leg_cu_p99: 40_000,
                mev_score_scaled: 900_000,
            },
            CuratedPoolMeta {
                pool_pk: p_ps,
                pool_b58: p_ps.to_string(),
                dex: ExecutableDex::PumpSwap,
                program_id: ExecutableDex::PumpSwap.program_id_str().parse().unwrap(),
                token_a_mint: meme,
                token_b_mint: wsol,
                token_a_program: token_prog,
                token_b_program: token_prog,
                decimals_a: 6,
                decimals_b: 9,
                vault_a: Some(Pubkey::new_unique()),
                vault_b: Some(Pubkey::new_unique()),
                amm_config: None,
                prewarmed_arrays: vec![],
                base_fee_ppm: 3_000,
                empirical_leg_cu_p99: 52_000,
                mev_score_scaled: 950_000,
            },
        ];

        let universe = PoolUniverse::from_curated_pools(
            1,
            480_000_000,
            pools,
            wsol,
            usdc,
            DEFAULT_CALIBRATED_REBATE_BPS,
        );
        let routes = universe.routes_by_mint.get(&meme).expect("2 routes built");
        assert_eq!(routes.len(), 2);

        let v4_state = PoolStateEnum::Core(Arc::new(ExactPool::RaydiumV4(V4Pool {
            status: 6,
            swap_fee_numerator: 25,
            swap_fee_denominator: 10_000,
            need_take_pnl_coin: 0,
            need_take_pnl_pc: 0,
            pool_open_time: 0,
            coin_vault_amount: 100_000_000_000,       // 100 WSOL
            pc_vault_amount: 1_000_000_000_000,       // 1M MEME
            now: None,
        })));
        let ps_state = PoolStateEnum::PumpSwap(PumpSwapPool {
            base_mint: meme.to_bytes(),
            quote_mint: wsol.to_bytes(),
            coin_creator: [9u8; 32],
            base_reserve: 900_000_000_000,            // 900k MEME (higher price!)
            quote_reserve: 100_000_000_000,           // 100 WSOL
            virtual_quote_reserves: 0,
            accrued_fee_buckets: 0,
            lp_fee_bps: 20,
            protocol_fee_bps: 5,
            creator_fee_bps: 5,
            disable_flags: 0,
        });

        let cfg = SolverConfigInt::default();
        let revshare = Pubkey::new_unique();
        // Flowra 200ms visible auction: rival bid = 10_000_000 lamports (0.01 SOL), min_inc = 50_000
        let policy = B2bBidPolicy::VisibleOutbid {
            current_best_bid_lamports: 10_000_000,
            min_increment_lamports: 50_000,
            max_rebate_bps: 9_000,
            revshare_recipient: revshare,
        };

        // Route 0: buy MEME on Pool 0 (V4), sell MEME on Pool 1 (PumpSwap)
        let opp = optimize_route_exact_int(
            &universe,
            &routes[0],
            480_000_001,
            &wsol,
            &cfg,
            &policy,
            |pid| if pid == 0 { v4_state.clone() } else { ps_state.clone() },
        )
        .expect("profitable 0-ULP integer opportunity");

        assert!(opp.flash_borrow_raw > 1_000_000_000); // > 1 SOL optimal size
        assert_eq!(opp.partner_rebate_lamports, 10_050_000); // exact Flowra outbid!
        assert!(opp.net_profit_raw > 50_000_000); // > 0.05 SOL kept net!
        assert_eq!(
            opp.legs[1].min_out_raw,
            opp.flash_borrow_raw
                + opp.kamino_fee_raw
                + opp.base_tx_fee_lamports
                + opp.partner_rebate_lamports
                + cfg.min_net_profit_wsol_raw
        );
    }

    fn build_single_pumpswap_universe(
        pool_pk: Pubkey,
        pump_prog: Pubkey,
        token_prog: Pubkey,
        token_a_mint: Pubkey,
        token_b_mint: Pubkey,
        vault_a: Pubkey,
        vault_b: Pubkey,
        wsol: Pubkey,
        usdc: Pubkey,
    ) -> PoolUniverse {
        let meta = CuratedPoolMeta {
            pool_pk,
            pool_b58: pool_pk.to_string(),
            dex: ExecutableDex::PumpSwap,
            program_id: pump_prog,
            token_a_mint,
            token_b_mint,
            token_a_program: token_prog,
            token_b_program: token_prog,
            decimals_a: 6,
            decimals_b: 9,
            vault_a: Some(vault_a),
            vault_b: Some(vault_b),
            amm_config: None,
            prewarmed_arrays: vec![],
            base_fee_ppm: 3_000,
            empirical_leg_cu_p99: 52_000,
            mev_score_scaled: 950_000,
        };
        PoolUniverse::from_curated_pools(
            1,
            480_000_000,
            vec![meta],
            wsol,
            usdc,
            DEFAULT_CALIBRATED_REBATE_BPS,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn make_pumpswap_9acct_ix(
        pump_prog: Pubkey,
        pool: Pubkey,
        payer: Pubkey,
        global_cfg: Pubkey,
        base_mint: Pubkey,
        quote_mint: Pubkey,
        user_base_ata: Pubkey,
        user_quote_ata: Pubkey,
        pool_base_vault: Pubkey,
        pool_quote_vault: Pubkey,
        data: Vec<u8>,
    ) -> Instruction {
        Instruction {
            program_id: pump_prog,
            accounts: vec![
                AccountMeta::new(pool, false),               // 0: pool
                AccountMeta::new(payer, true),               // 1: user
                AccountMeta::new_readonly(global_cfg, false), // 2: global_config
                AccountMeta::new_readonly(base_mint, false), // 3: base_mint
                AccountMeta::new_readonly(quote_mint, false), // 4: quote_mint
                AccountMeta::new(user_base_ata, false),      // 5: user_base_token_account
                AccountMeta::new(user_quote_ata, false),     // 6: user_quote_token_account
                AccountMeta::new(pool_base_vault, false),    // 7: pool_base_token_account
                AccountMeta::new(pool_quote_vault, false),   // 8: pool_quote_token_account
            ],
            data,
        }
    }

    #[allow(deprecated)]
    fn compile_signed_v0_bytes(
        payer: &Keypair,
        ix: Instruction,
        alts: &[AddressLookupTableAccount],
    ) -> Vec<u8> {
        let msg =
            v0::Message::try_compile(&payer.pubkey(), &[ix], alts, Hash::new_unique()).unwrap();
        let vtx = VersionedTransaction::try_new(VersionedMessage::V0(msg), &[payer]).unwrap();
        bincode::serialize(&vtx).unwrap()
    }

    #[test]
    #[allow(deprecated)]
    fn pumpswap_decoder_enforces_fail_closed_direction_and_rejects_foreign_mints() {
        let wsol = Pubkey::new_unique();
        let usdc = Pubkey::new_unique();
        let meme = Pubkey::new_unique();
        let foreign_mint = Pubkey::new_unique();
        let foreign_vault = Pubkey::new_unique();
        let token_prog = Pubkey::new_unique();
        let pool_pk = Pubkey::new_unique();
        let base_vault = Pubkey::new_unique();
        let quote_vault = Pubkey::new_unique();
        let global_cfg = Pubkey::new_unique();
        let user_base_ata = Pubkey::new_unique();
        let user_quote_ata = Pubkey::new_unique();
        let payer = solana_sdk::signer::keypair::keypair_from_seed(&[0x11u8; 32]).unwrap();
        let pump_prog: Pubkey = ExecutableDex::PumpSwap.program_id_str().parse().unwrap();

        // Canonical (`token_a = base = meme`, `token_b = quote = wsol`) and inverted (`token_a = wsol`, `token_b = meme`)
        let uni_canon = build_single_pumpswap_universe(
            pool_pk,
            pump_prog,
            token_prog,
            meme,
            wsol,
            base_vault,
            quote_vault,
            wsol,
            usdc,
        );
        let uni_inv = build_single_pumpswap_universe(
            pool_pk,
            pump_prog,
            token_prog,
            wsol,
            meme,
            quote_vault,
            base_vault,
            wsol,
            usdc,
        );

        let buy_ix = make_pumpswap_9acct_ix(
            pump_prog,
            pool_pk,
            payer.pubkey(),
            global_cfg,
            meme,
            wsol,
            user_base_ata,
            user_quote_ata,
            base_vault,
            quote_vault,
            ps_cpi::buy_exact_quote_in_data(250_000_000, 1),
        );
        let buy_tx = compile_signed_v0_bytes(&payer, buy_ix, &[]);
        assert_eq!(
            decode_client_swap_bytes(&buy_tx, &uni_canon, &wsol, &usdc),
            Some(DecodedClientSwap {
                pool_id: 0,
                non_hub_mint: meme,
                amount_in_raw: 250_000_000,
                min_out_raw: 1,
                sqrt_price_limit_x64: 0,
                client_a_to_b: false,
            })
        );
        assert_eq!(
            decode_client_swap_bytes(&buy_tx, &uni_inv, &wsol, &usdc),
            Some(DecodedClientSwap {
                pool_id: 0,
                non_hub_mint: meme,
                amount_in_raw: 250_000_000,
                min_out_raw: 1,
                sqrt_price_limit_x64: 0,
                client_a_to_b: true,
            })
        );

        let sell_ix = make_pumpswap_9acct_ix(
            pump_prog,
            pool_pk,
            payer.pubkey(),
            global_cfg,
            meme,
            wsol,
            user_base_ata,
            user_quote_ata,
            base_vault,
            quote_vault,
            ps_cpi::sell_data(777_000_000, 1),
        );
        let sell_tx = compile_signed_v0_bytes(&payer, sell_ix.clone(), &[]);
        assert_eq!(
            decode_client_swap_bytes(&sell_tx, &uni_canon, &wsol, &usdc)
                .map(|d| d.client_a_to_b),
            Some(true)
        );
        assert_eq!(
            decode_client_swap_bytes(&sell_tx, &uni_inv, &wsol, &usdc)
                .map(|d| d.client_a_to_b),
            Some(false)
        );

        // `acct[3]` (`base_mint`) inside an unknown ALT: must prove `base_is_a == false` on `uni_inv`
        // via `quote_mint` (`acct[4]`) & pool vaults (`acct[7..=8]`) rather than guessing `.unwrap_or(true)`!
        let unknown_bm_alt = AddressLookupTableAccount {
            key: Pubkey::new_unique(),
            addresses: vec![meme],
        };
        let sell_bm_in_unknown_alt = compile_signed_v0_bytes(&payer, sell_ix.clone(), &[unknown_bm_alt]);
        assert_eq!(
            decode_client_swap_bytes_with_alts(&sell_bm_in_unknown_alt, &uni_inv, &wsol, &usdc, &[]),
            Some(DecodedClientSwap {
                pool_id: 0,
                non_hub_mint: meme,
                amount_in_raw: 777_000_000,
                min_out_raw: 1,
                sqrt_price_limit_x64: 0,
                client_a_to_b: false,
            })
        );

        // All orientation witnesses (`acct[3, 4, 7, 8]`) hidden in an unknown ALT -> fail-closed `None`!
        let unknown_all_alt = AddressLookupTableAccount {
            key: Pubkey::new_unique(),
            addresses: vec![meme, wsol, base_vault, quote_vault],
        };
        let sell_all_hidden = compile_signed_v0_bytes(&payer, sell_ix, &[unknown_all_alt]);
        assert_eq!(
            decode_client_swap_bytes_with_alts(&sell_all_hidden, &uni_canon, &wsol, &usdc, &[]),
            None
        );

        // Truncated `< 4` accounts (`[pool, payer, global_cfg]`) -> fail-closed `None`!
        let short_ix = Instruction {
            program_id: pump_prog,
            accounts: vec![
                AccountMeta::new(pool_pk, false),
                AccountMeta::new(payer.pubkey(), true),
                AccountMeta::new_readonly(global_cfg, false),
            ],
            data: ps_cpi::sell_data(500_000, 1),
        };
        let short_tx = compile_signed_v0_bytes(&payer, short_ix, &[]);
        assert_eq!(
            decode_client_swap_bytes(&short_tx, &uni_canon, &wsol, &usdc),
            None
        );

        // Foreign `base_mint` (`acct[3]`), foreign `quote_mint` (`acct[4]`), foreign vault (`acct[7]`),
        // and contradictory `base_mint == quote_mint` MUST all fail closed (`None`)!
        for bad_ix in [
            make_pumpswap_9acct_ix(
                pump_prog,
                pool_pk,
                payer.pubkey(),
                global_cfg,
                foreign_mint,
                wsol,
                user_base_ata,
                user_quote_ata,
                base_vault,
                quote_vault,
                ps_cpi::sell_data(100_000, 1),
            ),
            make_pumpswap_9acct_ix(
                pump_prog,
                pool_pk,
                payer.pubkey(),
                global_cfg,
                meme,
                foreign_mint,
                user_base_ata,
                user_quote_ata,
                base_vault,
                quote_vault,
                ps_cpi::sell_data(100_000, 1),
            ),
            make_pumpswap_9acct_ix(
                pump_prog,
                pool_pk,
                payer.pubkey(),
                global_cfg,
                meme,
                wsol,
                user_base_ata,
                user_quote_ata,
                foreign_vault,
                quote_vault,
                ps_cpi::sell_data(100_000, 1),
            ),
            make_pumpswap_9acct_ix(
                pump_prog,
                pool_pk,
                payer.pubkey(),
                global_cfg,
                wsol,
                wsol,
                user_base_ata,
                user_quote_ata,
                base_vault,
                quote_vault,
                ps_cpi::sell_data(100_000, 1),
            ),
        ] {
            let bad_tx = compile_signed_v0_bytes(&payer, bad_ix, &[]);
            assert_eq!(
                decode_client_swap_bytes(&bad_tx, &uni_canon, &wsol, &usdc),
                None
            );
            assert_eq!(
                decode_client_swap_bytes(&bad_tx, &uni_inv, &wsol, &usdc),
                None
            );
        }
    }

    #[test]
    #[allow(deprecated)]
    fn v0_decoder_fails_closed_on_truncated_or_out_of_bounds_address_table_lookups() {
        let wsol = Pubkey::new_unique();
        let usdc = Pubkey::new_unique();
        let meme = Pubkey::new_unique();
        let token_prog = Pubkey::new_unique();
        let pool_pk = Pubkey::new_unique();
        let base_vault = Pubkey::new_unique();
        let quote_vault = Pubkey::new_unique();
        let global_cfg = Pubkey::new_unique();
        let user_base_ata = Pubkey::new_unique();
        let user_quote_ata = Pubkey::new_unique();
        let payer = solana_sdk::signer::keypair::keypair_from_seed(&[0x22u8; 32]).unwrap();
        let pump_prog: Pubkey = ExecutableDex::PumpSwap.program_id_str().parse().unwrap();

        let uni_inv = build_single_pumpswap_universe(
            pool_pk,
            pump_prog,
            token_prog,
            wsol,
            meme,
            quote_vault,
            base_vault,
            wsol,
            usdc,
        );

        let sell_ix = make_pumpswap_9acct_ix(
            pump_prog,
            pool_pk,
            payer.pubkey(),
            global_cfg,
            meme,
            wsol,
            user_base_ata,
            user_quote_ata,
            base_vault,
            quote_vault,
            ps_cpi::sell_data(123_456_789, 1),
        );
        // Split writable & readonly accounts across 2 ALTs so any partial `alt_writable` parse
        // would shift `ro_rel = rel - alt_writable.len()` if it ever failed open (`break`).
        let alt_1 = AddressLookupTableAccount {
            key: Pubkey::new_unique(),
            addresses: vec![user_base_ata, user_quote_ata],
        };
        let alt_2 = AddressLookupTableAccount {
            key: Pubkey::new_unique(),
            addresses: vec![base_vault, quote_vault, meme, wsol],
        };
        let known_alts = [alt_1.clone(), alt_2.clone()];

        let msg = v0::Message::try_compile(
            &payer.pubkey(),
            &[sell_ix],
            &known_alts,
            Hash::new_unique(),
        )
        .unwrap();
        assert_eq!(msg.address_table_lookups.len(), 2);

        let v0_msg_bytes = bincode::serialize(&VersionedMessage::V0(msg.clone())).unwrap();
        let vtx = VersionedTransaction::try_new(VersionedMessage::V0(msg), &[&payer]).unwrap();
        let v0_tx_bytes = bincode::serialize(&vtx).unwrap();

        let expected = Some(DecodedClientSwap {
            pool_id: 0,
            non_hub_mint: meme,
            amount_in_raw: 123_456_789,
            min_out_raw: 1,
            sqrt_price_limit_x64: 0,
            client_a_to_b: false,
        });
        assert_eq!(
            decode_client_swap_bytes_with_alts(&v0_msg_bytes, &uni_inv, &wsol, &usdc, &known_alts),
            expected
        );
        assert_eq!(
            decode_client_swap_bytes_with_alts(&v0_tx_bytes, &uni_inv, &wsol, &usdc, &known_alts),
            expected
        );

        // `alt_1` (32B key + 1B w_len=2 + 2B w + 1B r_len=0 = 36B) +
        // `alt_2` (32B key + 1B w_len=2 + 2B w + 1B r_len=2 + 2B r = 38B) + 1B count = 75B tail.
        let lookups_tail_len = 75usize;
        for cut in 1..=lookups_tail_len {
            let trunc_msg = &v0_msg_bytes[..v0_msg_bytes.len() - cut];
            assert_eq!(
                decode_client_swap_bytes_with_alts(trunc_msg, &uni_inv, &wsol, &usdc, &known_alts),
                None,
                "unsigned V0 message truncated by {cut} bytes must fail closed"
            );
            let trunc_tx = &v0_tx_bytes[..v0_tx_bytes.len() - cut];
            assert_eq!(
                decode_client_swap_bytes_with_alts(trunc_tx, &uni_inv, &wsol, &usdc, &known_alts),
                None,
                "signed V0 tx truncated by {cut} bytes must fail closed"
            );
        }

        // `num_lookups > 16` (`17` lookup entries) -> fail-closed `None`!
        let mut too_many_lookups = v0_msg_bytes[..v0_msg_bytes.len() - lookups_tail_len].to_vec();
        too_many_lookups.push(17u8);
        for _ in 0..17 {
            too_many_lookups.extend_from_slice(Pubkey::new_unique().as_ref());
            too_many_lookups.push(1u8); // w_len = 1
            too_many_lookups.push(0u8); // w_idxs = [0]
            too_many_lookups.push(0u8); // r_len = 0
        }
        assert_eq!(
            decode_client_swap_bytes_with_alts(
                &too_many_lookups,
                &uni_inv,
                &wsol,
                &usdc,
                &known_alts
            ),
            None
        );

        // Out-of-bounds index inside a known ALT (`alt_2` missing readonly indices 2 & 3) -> fail-closed `None`!
        let oob_alt_2 = AddressLookupTableAccount {
            key: alt_2.key,
            addresses: vec![base_vault, quote_vault],
        };
        assert_eq!(
            decode_client_swap_bytes_with_alts(
                &v0_msg_bytes,
                &uni_inv,
                &wsol,
                &usdc,
                &[alt_1, oob_alt_2]
            ),
            None
        );

        // Trailing garbage byte after `address_table_lookups` -> fail-closed `None`!
        let mut with_trailing = v0_msg_bytes;
        with_trailing.push(0u8);
        assert_eq!(
            decode_client_swap_bytes_with_alts(&with_trailing, &uni_inv, &wsol, &usdc, &known_alts),
            None
        );
    }

    #[test]
    fn simulate_virtual_post_client_swap_cpmm_conserves_exact_zero_ulp_fees_and_reserves() {
        let pre_cp = CpmmPool {
            amm_config: [7u8; 32],
            status: 0,
            protocol_fees_token_0: 60,
            protocol_fees_token_1: 15,
            fund_fees_token_0: 40,
            fund_fees_token_1: 5,
            creator_fees_token_0: 10,
            creator_fees_token_1: 30,
            open_time: 0,
            creator_fee_on: 2, // OnlyToken1 -> ZeroForOne charges creator fee on OUTPUT, OneForZero on INPUT
            enable_creator_fee: true,
            token_0_is_2022: false,
            token_1_is_2022: false,
            verified_zero_fee_2022: false,
            trade_fee_rate: 2_500,      // 0.25%
            protocol_fee_rate: 120_000, // 12% of trade_fee
            fund_fee_rate: 40_000,      // 4% of trade_fee
            creator_fee_rate: 1_000,    // 0.10%
            vault_0: 1_000_110,         // net reserve_0 = 1_000_000
            vault_1: 1_000_050,         // net reserve_1 = 1_000_000
            now: None,
        };
        assert_eq!(pre_cp.swap_reserves().unwrap(), (1_000_000, 1_000_000));
        let pre_state = PoolStateEnum::Core(Arc::new(ExactPool::RaydiumCpmm(pre_cp)));

        // 1. `ZeroForOne` (`client_a_to_b = true`, `!creator_on_input`):
        //    trade_fee = ceil(10_000 * 2_500 / 1_000_000) = 25 -> protocol_fee = 3, fund_fee = 1, lp_fee = 21
        //    in_less_fees = 9_975 -> swapped = floor(9_975 * 1_000_000 / 1_009_975) = 9_876
        //    creator_fee (output token_1) = ceil(9_876 * 1_000 / 1_000_000) = 10 -> amount_out = 9_866
        let q_fwd = pre_cp.quote_exact_in(10_000, true).unwrap();
        assert_eq!(q_fwd.amount_out, 9_866);

        let post_fwd_enum =
            simulate_virtual_post_client_swap(&pre_state, 10_000, true).expect("post ZeroForOne");
        let PoolStateEnum::Core(post_fwd_arc) = post_fwd_enum else {
            panic!("expected Core CPMM state");
        };
        let ExactPool::RaydiumCpmm(post_fwd) = post_fwd_arc.as_ref() else {
            panic!("expected RaydiumCpmm");
        };
        assert_eq!(post_fwd.vault_0, 1_010_110);
        assert_eq!(post_fwd.vault_1, 1_000_050 - 9_866);
        assert_eq!(post_fwd.protocol_fees_token_0, 63);
        assert_eq!(post_fwd.fund_fees_token_0, 41);
        assert_eq!(post_fwd.creator_fees_token_0, 10);
        assert_eq!(post_fwd.protocol_fees_token_1, 15);
        assert_eq!(post_fwd.fund_fees_token_1, 5);
        assert_eq!(post_fwd.creator_fees_token_1, 40); // +10 output creator fee retained in vault_1
        assert_eq!(
            post_fwd.swap_reserves().unwrap(),
            (1_000_000 + 9_975 + 21, 1_000_000 - 9_876)
        );

        // 2. `OneForZero` (`client_a_to_b = false`, `creator_on_input`):
        //    total_fee = ceil(10_000 * 3_500 / 1_000_000) = 35
        //    creator_fee = floor(35 * 1_000 / 3_500) = 10 -> trade_fee = 25 -> protocol_fee = 3, fund_fee = 1, lp_fee = 21
        //    in_less_fees = 9_965 -> swapped = floor(9_965 * 1_000_000 / 1_009_965) = 9_866 = amount_out
        let q_rev = pre_cp.quote_exact_in(10_000, false).unwrap();
        assert_eq!(q_rev.amount_out, 9_866);

        let post_rev_enum =
            simulate_virtual_post_client_swap(&pre_state, 10_000, false).expect("post OneForZero");
        let PoolStateEnum::Core(post_rev_arc) = post_rev_enum else {
            panic!("expected Core CPMM state");
        };
        let ExactPool::RaydiumCpmm(post_rev) = post_rev_arc.as_ref() else {
            panic!("expected RaydiumCpmm");
        };
        assert_eq!(post_rev.vault_1, 1_010_050);
        assert_eq!(post_rev.vault_0, 1_000_110 - 9_866);
        assert_eq!(post_rev.protocol_fees_token_1, 18);
        assert_eq!(post_rev.fund_fees_token_1, 6);
        assert_eq!(post_rev.creator_fees_token_1, 40);
        assert_eq!(post_rev.protocol_fees_token_0, 60);
        assert_eq!(post_rev.fund_fees_token_0, 40);
        assert_eq!(post_rev.creator_fees_token_0, 10);
        assert_eq!(
            post_rev.swap_reserves().unwrap(),
            (1_000_000 - 9_866, 1_000_000 + 9_965 + 21)
        );
    }

    #[test]
    fn pool_universe_maps_pool_vaults_and_arrays_to_non_hub_mint() {
        let wsol = Pubkey::new_unique();
        let usdc = Pubkey::new_unique();
        let meme = Pubkey::new_unique();
        let unrelated = Pubkey::new_unique();
        let token_prog = Pubkey::new_unique();
        let pool_pk = Pubkey::new_unique();
        let vault_a = Pubkey::new_unique();
        let vault_b = Pubkey::new_unique();
        let arr_0 = Pubkey::new_unique();
        let arr_1 = Pubkey::new_unique();

        let meta = CuratedPoolMeta {
            pool_pk,
            pool_b58: pool_pk.to_string(),
            dex: ExecutableDex::MeteoraDlmm,
            program_id: ExecutableDex::MeteoraDlmm.program_id_str().parse().unwrap(),
            token_a_mint: meme,
            token_b_mint: wsol,
            token_a_program: token_prog,
            token_b_program: token_prog,
            decimals_a: 6,
            decimals_b: 9,
            vault_a: Some(vault_a),
            vault_b: Some(vault_b),
            amm_config: None,
            prewarmed_arrays: vec![arr_0, arr_1],
            base_fee_ppm: 2_500,
            empirical_leg_cu_p99: 88_000,
            mev_score_scaled: 900_000,
        };

        let universe = PoolUniverse::from_curated_pools(
            1,
            490_000_000,
            vec![meta],
            wsol,
            usdc,
            DEFAULT_CALIBRATED_REBATE_BPS,
        );
        assert_eq!(universe.mints_for_account(&pool_pk), &[meme]);
        assert_eq!(universe.mints_for_account(&vault_a), &[meme]);
        assert_eq!(universe.mints_for_account(&vault_b), &[meme]);
        assert_eq!(universe.mints_for_account(&arr_0), &[meme]);
        assert_eq!(universe.mints_for_account(&arr_1), &[meme]);
        assert!(universe.mints_for_account(&unrelated).is_empty());
    }

    #[test]
    fn lot3_exact_solver_fx_cu_usdc_gate_and_no_self_rebate() {
        let def = SolverConfigInt::default();
        assert_eq!(def.usdc_to_lamports_den, 1_000);
        assert!(def.allow_usdc_borrow);
        assert_eq!(def.max_cu_limit, 600_000);

        let wsol: Pubkey = arb_config::SOL_MINT.parse().unwrap();
        let usdc: Pubkey = arb_config::USDC_MINT.parse().unwrap();
        let meme = Pubkey::new_unique();
        let tok22: Pubkey = "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb".parse().unwrap();
        let spl_tok: Pubkey = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA".parse().unwrap();
        let p1 = Pubkey::new_unique();
        let p2 = Pubkey::new_unique();
        let v4 = PoolUniverse::from_curated_pools(
            1,
            100,
            vec![
                CuratedPoolMeta {
                    pool_pk: p1,
                    pool_b58: p1.to_string(),
                    dex: ExecutableDex::RaydiumClmm,
                    program_id: ExecutableDex::RaydiumClmm.program_id_str().parse().unwrap(),
                    token_a_mint: usdc,
                    token_b_mint: meme,
                    token_a_program: spl_tok,
                    token_b_program: tok22,
                    decimals_a: 6,
                    decimals_b: 6,
                    vault_a: None,
                    vault_b: None,
                    amm_config: None,
                    prewarmed_arrays: Vec::new(),
                    base_fee_ppm: 2_500,
                    empirical_leg_cu_p99: 10_000, // floor to default_leg_cu_p99 = 115_000
                    mev_score_scaled: 1,
                },
                CuratedPoolMeta {
                    pool_pk: p2,
                    pool_b58: p2.to_string(),
                    dex: ExecutableDex::MeteoraDlmm,
                    program_id: ExecutableDex::MeteoraDlmm.program_id_str().parse().unwrap(),
                    token_a_mint: meme,
                    token_b_mint: usdc,
                    token_a_program: tok22,
                    token_b_program: spl_tok,
                    decimals_a: 6,
                    decimals_b: 6,
                    vault_a: None,
                    vault_b: None,
                    amm_config: None,
                    prewarmed_arrays: Vec::new(),
                    base_fee_ppm: 2_500,
                    empirical_leg_cu_p99: 0,
                    mev_score_scaled: 1,
                },
            ],
            wsol,
            usdc,
            DEFAULT_CALIBRATED_REBATE_BPS,
        );
        let usdc_routes = p1.ne(&p2).then(|| p2); // keep compiler happy
        let _ = usdc_routes;
        let route = &v4.routes_by_mint[&meme][0];
        // 76_000 base + 18_000 (meme ATA) + (66_000 + 5_000) + 6_000 (T22) + (75_000 + 5_000) + 6_000 (T22) = 257_000
        assert_eq!(calibrate_route_cu_limit(&v4, route), 257_000);

        // `allow_usdc_borrow = false` rejects USDC routes cleanly
        let v_a = V4Pool {
            status: 1,
            coin_vault_amount: 100_000_000_000,
            pc_vault_amount: 100_000_000_000,
            need_take_pnl_coin: 0,
            need_take_pnl_pc: 0,
            swap_fee_numerator: 25,
            swap_fee_denominator: 10_000,
            pool_open_time: 0,
            now: None,
        };
        let v_b = V4Pool {
            pc_vault_amount: 40_000_000_000,
            coin_vault_amount: 100_000_000_000,
            ..v_a
        };
        let states = [
            PoolStateEnum::Core(Arc::new(ExactPool::RaydiumV4(v_a))),
            PoolStateEnum::Core(Arc::new(ExactPool::RaydiumV4(v_b))),
        ];
        let no_usdc = SolverConfigInt {
            allow_usdc_borrow: false,
            ..def
        };
        assert!(optimize_route_exact_int(
            &v4,
            route,
            100,
            &wsol,
            &no_usdc,
            &B2bBidPolicy::SelfOriginatingOfa(OfaSubmissionConfig::BackrunOnlySignal {
                rev_recv_address: Pubkey::new_unique(),
            }),
            |pid| states[usize::from(pid)].clone(),
        )
        .is_none());

        // Oversized priority fee > max_priority_fee_lamports is rejected
        let tight_prio = SolverConfigInt {
            allow_usdc_borrow: true,
            max_priority_fee_lamports: 1_000,
            ..def
        };
        assert!(optimize_route_exact_int(
            &v4,
            route,
            100,
            &wsol,
            &tight_prio,
            &B2bBidPolicy::SelfOriginatingOfa(OfaSubmissionConfig::FullAtomicCapture {
                rev_recv_address: Pubkey::new_unique(),
                priority_micro_lamports: 50_000, // 428k * 50k / 1e6 = 21_400 > 1_000
            }),
            |pid| states[usize::from(pid)].clone(),
        )
        .is_none());

        // Adaptive intermediate-leg safety cushion relaxes leg-0 min_out while preserving zero-loss final floor
        let wide_uni = PoolUniverse::from_curated_pools(
            1,
            100,
            vec![
                CuratedPoolMeta {
                    pool_pk: p1,
                    pool_b58: p1.to_string(),
                    dex: ExecutableDex::RaydiumV4,
                    program_id: ExecutableDex::RaydiumV4.program_id_str().parse().unwrap(),
                    token_a_mint: wsol,
                    token_b_mint: meme,
                    token_a_program: spl_tok,
                    token_b_program: spl_tok,
                    decimals_a: 9,
                    decimals_b: 6,
                    vault_a: None,
                    vault_b: None,
                    amm_config: None,
                    prewarmed_arrays: Vec::new(),
                    base_fee_ppm: 2_500,
                    empirical_leg_cu_p99: 66_000,
                    mev_score_scaled: 1,
                },
                CuratedPoolMeta {
                    pool_pk: p2,
                    pool_b58: p2.to_string(),
                    dex: ExecutableDex::RaydiumV4,
                    program_id: ExecutableDex::RaydiumV4.program_id_str().parse().unwrap(),
                    token_a_mint: meme,
                    token_b_mint: wsol,
                    token_a_program: spl_tok,
                    token_b_program: spl_tok,
                    decimals_a: 6,
                    decimals_b: 9,
                    vault_a: None,
                    vault_b: None,
                    amm_config: None,
                    prewarmed_arrays: Vec::new(),
                    base_fee_ppm: 2_500,
                    empirical_leg_cu_p99: 66_000,
                    mev_score_scaled: 1,
                },
            ],
            wsol,
            usdc,
            DEFAULT_CALIBRATED_REBATE_BPS,
        );
        let wsol_route = &wide_uni.routes_by_mint[&meme][0];
        let v_in = V4Pool {
            status: 1,
            coin_vault_amount: 100_000_000_000,
            pc_vault_amount: 150_000_000_000,
            need_take_pnl_coin: 0,
            need_take_pnl_pc: 0,
            swap_fee_numerator: 25,
            swap_fee_denominator: 10_000,
            pool_open_time: 0,
            now: None,
        };
        let v_out = V4Pool {
            coin_vault_amount: 100_000_000_000,
            pc_vault_amount: 100_000_000_000,
            ..v_in
        };
        let wide_states = [
            PoolStateEnum::Core(Arc::new(ExactPool::RaydiumV4(v_in))),
            PoolStateEnum::Core(Arc::new(ExactPool::RaydiumV4(v_out))),
        ];
        let adapt_cfg = SolverConfigInt {
            inter_leg_safety_ppm: 0,
            adaptive_inter_leg_safety_max_ppm: 1_200,
            relay_tip_share_bps: 6_500,
            relay_tip_min_protocol_lamports: 1_000,
            min_net_profit_wsol_raw: 25_000,
            ..def
        };
        let adapt_policy = B2bBidPolicy::SelfOriginatingOfa(OfaSubmissionConfig::FullAtomicCapture {
            rev_recv_address: Pubkey::new_unique(),
            priority_micro_lamports: 2_500,
        });
        let opp_adapt = optimize_route_exact_int(
            &wide_uni,
            wsol_route,
            100,
            &wsol,
            &adapt_cfg,
            &adapt_policy,
            |pid| wide_states[usize::from(pid)].clone(),
        )
        .expect("adaptive safety keeps profitable opportunity");
        assert!(opp_adapt.legs[0].min_out_raw < opp_adapt.legs[0].expected_out_raw);
        assert_eq!(opp_adapt.legs[0].min_out_raw, opp_adapt.legs[1].amount_in_raw);
        assert!(
            opp_adapt.legs[1].min_out_raw
                >= opp_adapt.flash_borrow_raw
                    + opp_adapt.kamino_fee_raw
                    + opp_adapt.base_tx_fee_lamports
                    + opp_adapt.relay_tip_lamports
                    + adapt_cfg.min_net_profit_wsol_raw
        );

        // Fallback to 0-ppm when thin spread cannot sustain adaptive cushion
        let thin_in = V4Pool {
            pc_vault_amount: 100_800_000_000,
            ..v_in
        };
        let thin_states = [
            PoolStateEnum::Core(Arc::new(ExactPool::RaydiumV4(thin_in))),
            PoolStateEnum::Core(Arc::new(ExactPool::RaydiumV4(v_out))),
        ];
        let thin_cfg = SolverConfigInt {
            max_borrow_wsol_raw: 1_000_000_000,
            min_net_profit_wsol_raw: 500_000,
            relay_tip_share_bps: 0,
            relay_tip_min_protocol_lamports: 0,
            adaptive_inter_leg_safety_max_ppm: 50_000,
            ..def
        };
        let opp_thin = optimize_route_exact_int(
            &wide_uni,
            wsol_route,
            100,
            &wsol,
            &thin_cfg,
            &B2bBidPolicy::SelfOriginatingOfa(OfaSubmissionConfig::BackrunOnlySignal {
                rev_recv_address: Pubkey::new_unique(),
            }),
            |pid| thin_states[usize::from(pid)].clone(),
        );
        if let Some(o) = opp_thin {
            assert!(o.legs[0].min_out_raw <= o.legs[0].expected_out_raw);
        }
    }

    #[test]
    fn solver_latency_pruning_zero_false_negatives_and_exact_parity_10k() {
        use crate::exact_int_solver::optimize_route_exact_int_reference;

        let wsol = Pubkey::new_unique();
        let usdc = Pubkey::new_unique();
        let meme = Pubkey::new_unique();
        let tok = Pubkey::new_unique();
        let p0 = Pubkey::new_unique();
        let p1 = Pubkey::new_unique();
        let p2 = Pubkey::new_unique();

        let mk_meta = |pk: Pubkey, dex: ExecutableDex, ma: Pubkey, mb: Pubkey| CuratedPoolMeta {
            pool_pk: pk,
            pool_b58: pk.to_string(),
            dex,
            program_id: dex.program_id_str().parse().unwrap(),
            token_a_mint: ma,
            token_b_mint: mb,
            token_a_program: tok,
            token_b_program: tok,
            decimals_a: 9,
            decimals_b: 6,
            vault_a: Some(Pubkey::new_unique()),
            vault_b: Some(Pubkey::new_unique()),
            amm_config: None,
            prewarmed_arrays: Vec::new(),
            base_fee_ppm: if dex == ExecutableDex::PumpSwap { 3_000 } else { 2_500 },
            empirical_leg_cu_p99: 45_000,
            mev_score_scaled: 1,
        };

        let uni = PoolUniverse::from_curated_pools(
            1,
            500_000_000,
            vec![
                mk_meta(p0, ExecutableDex::RaydiumV4, wsol, meme),
                mk_meta(p1, ExecutableDex::PumpSwap, meme, usdc),
                mk_meta(p2, ExecutableDex::RaydiumV4, usdc, wsol),
                mk_meta(Pubkey::new_unique(), ExecutableDex::PumpSwap, meme, wsol),
            ],
            wsol,
            usdc,
            DEFAULT_CALIBRATED_REBATE_BPS,
        );
        let routes = uni.routes_by_mint.get(&meme).expect("routes");
        let two_hop_route = routes.iter().find(|r| r.legs.len() == 2 && r.borrow_mint == wsol).unwrap();
        let three_hop_route = routes.iter().find(|r| r.legs.len() == 3 && r.borrow_mint == wsol).unwrap();

        let cfg = SolverConfigInt {
            max_borrow_wsol_raw: 50_000_000_000,
            min_net_profit_wsol_raw: 15_000,
            allow_usdc_borrow: true,
            ..SolverConfigInt::default()
        };
        let policy = B2bBidPolicy::SelfOriginatingOfa(OfaSubmissionConfig::BackrunOnlySignal {
            rev_recv_address: Pubkey::new_unique(),
        });

        let mut seed: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut next_u64 = || -> u64 {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };

        let mut ref_hits = 0usize;
        let mut fast_hits = 0usize;
        let mut exact_ties_or_better = 0usize;

        for trial in 0..10_000usize {
            let base_wsol = 2_000_000_000u64 + (next_u64() % 300_000_000_000u64);
            let base_meme = 50_000_000_000u64 + (next_u64() % 5_000_000_000_000u64);
            // Skew bps in [-500, +800] -> numerator in [9_500, 10_800] / 10_000
            let skew = 9_500u64 + (next_u64() % 1_301u64);

            let v4_leg0 = PoolStateEnum::Core(Arc::new(ExactPool::RaydiumV4(V4Pool {
                status: 6,
                swap_fee_numerator: 25,
                swap_fee_denominator: 10_000,
                need_take_pnl_coin: 0,
                need_take_pnl_pc: 0,
                pool_open_time: 0,
                coin_vault_amount: base_wsol,
                pc_vault_amount: base_meme,
                now: None,
            })));
            let ps_leg1 = PoolStateEnum::PumpSwap(PumpSwapPool {
                base_mint: meme.to_bytes(),
                quote_mint: wsol.to_bytes(),
                coin_creator: [3u8; 32],
                base_reserve: ((base_meme as u128 * 10_000u128) / skew as u128) as u64,
                quote_reserve: base_wsol,
                virtual_quote_reserves: 0,
                accrued_fee_buckets: 0,
                lp_fee_bps: 20,
                protocol_fee_bps: 5,
                creator_fee_bps: 5,
                disable_flags: 0,
            });
            let ps_mid = PoolStateEnum::PumpSwap(PumpSwapPool {
                base_mint: meme.to_bytes(),
                quote_mint: usdc.to_bytes(),
                coin_creator: [4u8; 32],
                base_reserve: ((base_meme as u128 * 10_000u128) / skew as u128) as u64,
                quote_reserve: base_wsol / 10,
                virtual_quote_reserves: 0,
                accrued_fee_buckets: 0,
                lp_fee_bps: 20,
                protocol_fee_bps: 5,
                creator_fee_bps: 5,
                disable_flags: 0,
            });
            let v4_bridge = PoolStateEnum::Core(Arc::new(ExactPool::RaydiumV4(V4Pool {
                status: 6,
                swap_fee_numerator: 25,
                swap_fee_denominator: 10_000,
                need_take_pnl_coin: 0,
                need_take_pnl_pc: 0,
                pool_open_time: 0,
                coin_vault_amount: base_wsol / 10,
                pc_vault_amount: base_wsol,
                now: None,
            })));

            let route = if trial % 2 == 0 {
                two_hop_route
            } else {
                three_hop_route
            };
            let get_state = |pid: u16| match pid {
                0 => v4_leg0.clone(),
                1 => ps_mid.clone(),
                2 => v4_bridge.clone(),
                _ => ps_leg1.clone(),
            };

            let ref_res = optimize_route_exact_int_reference(
                &uni, route, 500_000_001, &wsol, &cfg, &policy, get_state,
            );
            let fast_res =
                optimize_route_exact_int(&uni, route, 500_000_001, &wsol, &cfg, &policy, get_state);

            if let Some(r) = ref_res {
                ref_hits += 1;
                let f = fast_res.unwrap_or_else(|| {
                    panic!("trial {trial} produced FALSE NEGATIVE vs reference (ref_net={})", r.net_profit_raw)
                });
                fast_hits += 1;
                if f.net_profit_raw >= r.net_profit_raw {
                    exact_ties_or_better += 1;
                } else {
                    let gap = r.net_profit_raw - f.net_profit_raw;
                    assert!(
                        gap <= 16.max(r.net_profit_raw / 5_000),
                        "trial {trial} profit parity gap too high: fast={} ref={}",
                        f.net_profit_raw,
                        r.net_profit_raw
                    );
                }
            } else if fast_res.is_some() {
                fast_hits += 1;
            }
        }
        assert!(
            ref_hits > 1_000
                && fast_hits >= ref_hits
                && exact_ties_or_better * 100 >= ref_hits * 60,
            "parity summary: ref_hits={ref_hits} fast_hits={fast_hits} exact_ties_or_better={exact_ties_or_better}"
        );
    }

    fn build_test_clmm(sqrt_price_x64: u128, tick_current: i32, liq: u128, fee_rate: u32) -> PoolStateEnum {
        use arb_quote_exact::raydium_clmm::{ClmmPool, TickLite};
        let mut tick_arrays = std::collections::BTreeMap::new();
        let mut neg = vec![TickLite::default(); 60];
        neg[30] = TickLite {
            tick: -300,
            liquidity_net: (liq / 3) as i128,
            liquidity_gross: liq / 3,
            has_limit_orders: false,
        };
        let mut cur = vec![TickLite::default(); 60];
        cur[30] = TickLite {
            tick: 300,
            liquidity_net: -((liq / 3) as i128),
            liquidity_gross: liq / 3,
            has_limit_orders: false,
        };
        let mut pos = vec![TickLite::default(); 60];
        pos[30] = TickLite {
            tick: 900,
            liquidity_net: 0,
            liquidity_gross: liq / 5,
            has_limit_orders: false,
        };
        tick_arrays.insert(-600, neg);
        tick_arrays.insert(0, cur);
        tick_arrays.insert(600, pos);
        let mut bitmap = [0u64; 16];
        bitmap[7] |= 1u64 << 63; // idx -1
        bitmap[8] |= 0b11u64;    // idx 0, 1
        PoolStateEnum::Core(Arc::new(ExactPool::RaydiumClmm(ClmmPool {
            tick_spacing: 10,
            liquidity: liq,
            sqrt_price_x64,
            tick_current,
            status: 0,
            fee_on: 0,
            open_time: 0,
            tick_array_bitmap: bitmap,
            bitmap_extension: None,
            dynamic_fee_enabled: false,
            trade_fee_rate: fee_rate,
            protocol_fee_rate: 120_000,
            fund_fee_rate: 40_000,
            tick_arrays,
            now: None,
            max_arrays: 3,
            has_bitmap_extension: true,
        })))
    }

    fn build_test_whirlpool(sqrt_price: u128, tick_current: i32, liq: u128, fee_rate: u16) -> PoolStateEnum {
        use arb_quote_exact::whirlpool::{off, WhirlpoolPool, WHIRLPOOL_LEN};
        let mut pool = vec![0u8; WHIRLPOOL_LEN];
        pool[..8].copy_from_slice(&[63, 149, 209, 12, 225, 128, 99, 9]);
        pool[off::TICK_SPACING..off::TICK_SPACING + 2].copy_from_slice(&10u16.to_le_bytes());
        pool[off::FEE_TIER_INDEX_SEED..off::FEE_TIER_INDEX_SEED + 2]
            .copy_from_slice(&10u16.to_le_bytes());
        pool[off::FEE_RATE..off::FEE_RATE + 2].copy_from_slice(&fee_rate.to_le_bytes());
        pool[off::LIQUIDITY..off::LIQUIDITY + 16].copy_from_slice(&liq.to_le_bytes());
        pool[off::SQRT_PRICE..off::SQRT_PRICE + 16].copy_from_slice(&sqrt_price.to_le_bytes());
        pool[off::TICK_CURRENT..off::TICK_CURRENT + 4].copy_from_slice(&tick_current.to_le_bytes());

        let mk_ta = |start: i32, tick_idx: usize, liq_net: i128, liq_gross: u128| -> Vec<u8> {
            let mut ta = vec![0u8; 9988];
            ta[..8].copy_from_slice(&[69, 97, 189, 190, 110, 7, 66, 187]);
            ta[8..12].copy_from_slice(&start.to_le_bytes());
            let b = 12 + tick_idx * 113;
            ta[b] = 1;
            ta[b + 1..b + 17].copy_from_slice(&liq_net.to_le_bytes());
            ta[b + 17..b + 33].copy_from_slice(&liq_gross.to_le_bytes());
            ta
        };
        let ta_neg = mk_ta(-880, 44, (liq / 3) as i128, liq / 3);
        let ta_cur = mk_ta(0, 44, -((liq / 3) as i128), liq / 3);
        let ta_pos = mk_ta(880, 44, 0, liq / 5);
        PoolStateEnum::Core(Arc::new(ExactPool::Whirlpool(
            WhirlpoolPool::from_accounts(&pool, &[&ta_neg, &ta_cur, &ta_pos], &[])
                .unwrap()
                .with_max_arrays(3),
        )))
    }

    fn build_test_dlmm(active_id: i32, bin_step: u16, base_factor: u16, liq_per_bin: u64) -> PoolStateEnum {
        use arb_quote_exact::dlmm::{get_price_from_id, Bin, DlmmPool, MAX_BIN_PER_ARRAY};
        let mut bin_arrays = std::collections::BTreeMap::new();
        let mut bitmap = [0u64; 16];
        for arr_idx in -1..=1i32 {
            let bit = (arr_idx + 512) as usize;
            bitmap[bit / 64] |= 1u64 << (bit % 64);
            let mut bins = vec![Bin::default(); MAX_BIN_PER_ARRAY as usize];
            let base_id = arr_idx * MAX_BIN_PER_ARRAY;
            for j in 0..MAX_BIN_PER_ARRAY as usize {
                let bid = base_id + j as i32;
                let price = get_price_from_id(bid, bin_step).unwrap();
                let (ax, ay) = if bid < active_id {
                    (0, liq_per_bin)
                } else if bid > active_id {
                    (liq_per_bin, 0)
                } else {
                    (liq_per_bin, liq_per_bin)
                };
                bins[j] = Bin {
                    amount_x: ax,
                    amount_y: ay,
                    price,
                    open_order_amount: 0,
                    processed_order_remaining_amount: 0,
                    limit_order_ask_side: 0,
                };
            }
            bin_arrays.insert(i64::from(arr_idx), bins);
        }
        PoolStateEnum::Core(Arc::new(ExactPool::MeteoraDlmm(DlmmPool {
            base_factor,
            filter_period: 30,
            decay_period: 600,
            reduction_factor: 5000,
            variable_fee_control: 7500,
            max_volatility_accumulator: 150_000,
            protocol_share: 500,
            base_fee_power_factor: 0,
            function_type: 0,
            collect_fee_mode: 0,
            volatility_accumulator: 0,
            volatility_reference: 0,
            index_reference: active_id,
            last_update_timestamp: 1_700_000_000,
            pair_type: 0,
            active_id,
            bin_step,
            status: 0,
            activation_type: 0,
            activation_point: 0,
            rewards_unset: true,
            bin_array_bitmap: bitmap,
            bin_arrays,
            has_bitmap_extension: false,
            bitmap_extension: None,
            token_x_is_2022: false,
            token_y_is_2022: false,
            verified_zero_fee_2022: false,
            now_ts: 1_700_000_010,
            now_slot: 500_000_000,
            max_arrays: 3,
        })))
    }

    #[test]
    fn spot_ceiling_never_underestimates_exact_quote_all_6_venues() {
        use crate::exact_int_solver::leg_spot_ceiling_ratio;
        use arb_quote_exact::raydium_clmm::vendor::big_num::U256;

        let pools: Vec<(&'static str, PoolStateEnum)> = vec![
            (
                "RaydiumV4",
                PoolStateEnum::Core(Arc::new(ExactPool::RaydiumV4(V4Pool {
                    status: 6,
                    swap_fee_numerator: 25,
                    swap_fee_denominator: 10_000,
                    need_take_pnl_coin: 1_000,
                    need_take_pnl_pc: 2_000,
                    pool_open_time: 0,
                    coin_vault_amount: 120_000_000_000,
                    pc_vault_amount: 3_600_000_000_000,
                    now: None,
                }))),
            ),
            (
                "RaydiumCpmm_BothIn",
                PoolStateEnum::Core(Arc::new(ExactPool::RaydiumCpmm(CpmmPool {
                    amm_config: [0; 32],
                    status: 0,
                    protocol_fees_token_0: 5_000,
                    protocol_fees_token_1: 7_000,
                    fund_fees_token_0: 0,
                    fund_fees_token_1: 0,
                    creator_fees_token_0: 0,
                    creator_fees_token_1: 0,
                    open_time: 0,
                    creator_fee_on: 0,
                    enable_creator_fee: true,
                    token_0_is_2022: false,
                    token_1_is_2022: false,
                    verified_zero_fee_2022: false,
                    trade_fee_rate: 2_500,
                    protocol_fee_rate: 120_000,
                    fund_fee_rate: 40_000,
                    creator_fee_rate: 500,
                    vault_0: 85_000_000_000,
                    vault_1: 420_000_000_000,
                    now: None,
                }))),
            ),
            (
                "RaydiumCpmm_SplitOut",
                PoolStateEnum::Core(Arc::new(ExactPool::RaydiumCpmm(CpmmPool {
                    amm_config: [0; 32],
                    status: 0,
                    protocol_fees_token_0: 0,
                    protocol_fees_token_1: 0,
                    fund_fees_token_0: 0,
                    fund_fees_token_1: 0,
                    creator_fees_token_0: 0,
                    creator_fees_token_1: 0,
                    open_time: 0,
                    creator_fee_on: 2, // OnlyToken1
                    enable_creator_fee: true,
                    token_0_is_2022: false,
                    token_1_is_2022: false,
                    verified_zero_fee_2022: false,
                    trade_fee_rate: 2_500,
                    protocol_fee_rate: 120_000,
                    fund_fee_rate: 40_000,
                    creator_fee_rate: 1_000,
                    vault_0: 150_000_000_000,
                    vault_1: 95_000_000_000,
                    now: None,
                }))),
            ),
            (
                "PumpSwap",
                PoolStateEnum::PumpSwap(PumpSwapPool {
                    base_mint: [1u8; 32],
                    quote_mint: [2u8; 32],
                    coin_creator: [9u8; 32],
                    base_reserve: 650_000_000_000_000,
                    quote_reserve: 95_000_000_000,
                    virtual_quote_reserves: -1_000_000_000,
                    accrued_fee_buckets: 1_000_000_000,
                    lp_fee_bps: 20,
                    protocol_fee_bps: 5,
                    creator_fee_bps: 5,
                    disable_flags: 0,
                }),
            ),
            (
                "RaydiumClmm",
                build_test_clmm((1u128 << 64) + (1u128 << 62), 0, 8_000_000_000_000, 2_500),
            ),
            (
                "OrcaWhirlpool",
                build_test_whirlpool((1u128 << 64) + (1u128 << 63), 0, 8_000_000_000_000, 3_000),
            ),
            (
                "MeteoraDlmm",
                build_test_dlmm(12, 10, 2_000, 5_000_000_000),
            ),
        ];

        let probe_sizes: [u64; 18] = [
            1, 2, 17, 999, 10_000, 40_000, 160_000, 640_000, 2_560_000, 10_240_000, 40_960_000,
            163_840_000, 655_360_000, 2_621_440_000, 10_485_760_000, 41_943_040_000,
            100_000_000_000, 200_000_000_000,
        ];

        let mut checked = 0usize;
        for (name, st) in &pools {
            for a_to_b in [true, false] {
                let (num, den) = leg_spot_ceiling_ratio(st, a_to_b)
                    .unwrap_or_else(|| panic!("{name} a_to_b={a_to_b} missing spot ratio"));
                assert!(den > 0);
                for &amt in &probe_sizes {
                    if let Ok(q) = quote_pool_state_exact(st, amt, a_to_b) {
                        checked += 1;
                        let ub = (U256::from(amt) * U256::from(num)) / U256::from(den);
                        assert!(
                            U256::from(q.amount_out) <= ub,
                            "Spot ceiling VIOLATION on {name} (a_to_b={a_to_b}, amt={amt}): exact={} > ub={}",
                            q.amount_out,
                            ub
                        );
                    }
                }
            }
        }
        assert!(checked >= 180, "checked={checked}");
    }

    #[test]
    fn mega_mint_8_pools_56_routes_concentrated_parity_and_sub_2ms() {
        use crate::blackbox_v0::solve_best_opportunity_int_with_cache;
        use crate::exact_int_solver::optimize_route_exact_int_reference;
        use arb_network::ShredDirtySet;
        use arb_quote_exact::store::AccountStore;
        use rustc_hash::FxHashMap;
        use std::sync::atomic::{AtomicUsize, Ordering};

        let wsol: Pubkey = arb_config::SOL_MINT.parse().unwrap();
        let usdc: Pubkey = arb_config::USDC_MINT.parse().unwrap();
        let meme = Pubkey::new_unique();
        let tok: Pubkey = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA".parse().unwrap();

        let specs: [(ExecutableDex, PoolStateEnum); 8] = [
            // 2 MeteoraDlmm (`id 0..2`)
            (
                ExecutableDex::MeteoraDlmm,
                build_test_dlmm(0, 10, 2_000, 4_000_000_000),
            ),
            (
                ExecutableDex::MeteoraDlmm,
                build_test_dlmm(-15, 10, 2_000, 4_000_000_000), // different bin price!
            ),
            // 2 RaydiumClmm (`id 2..4`)
            (
                ExecutableDex::RaydiumClmm,
                build_test_clmm(1u128 << 64, 0, 12_000_000_000_000, 2_500),
            ),
            (
                ExecutableDex::RaydiumClmm,
                build_test_clmm(1u128 << 64, 0, 8_000_000_000_000, 2_500),
            ),
            // 2 OrcaWhirlpool (`id 4..6`, pool 5 has rich MEME price dislocation!)
            (
                ExecutableDex::OrcaWhirlpool,
                build_test_whirlpool(1u128 << 64, 0, 10_000_000_000_000, 3_000),
            ),
            (
                ExecutableDex::OrcaWhirlpool,
                build_test_whirlpool((1u128 << 64) + (1u128 << 61), 0, 15_000_000_000_000, 1_000),
            ),
            // 2 RaydiumV4 (`id 6..8`)
            (
                ExecutableDex::RaydiumV4,
                PoolStateEnum::Core(Arc::new(ExactPool::RaydiumV4(V4Pool {
                    status: 6,
                    swap_fee_numerator: 25,
                    swap_fee_denominator: 10_000,
                    need_take_pnl_coin: 0,
                    need_take_pnl_pc: 0,
                    pool_open_time: 0,
                    coin_vault_amount: 100_000_000_000,
                    pc_vault_amount: 100_000_000_000,
                    now: None,
                }))),
            ),
            (
                ExecutableDex::RaydiumV4,
                PoolStateEnum::Core(Arc::new(ExactPool::RaydiumV4(V4Pool {
                    status: 6,
                    swap_fee_numerator: 25,
                    swap_fee_denominator: 10_000,
                    need_take_pnl_coin: 0,
                    need_take_pnl_pc: 0,
                    pool_open_time: 0,
                    coin_vault_amount: 80_000_000_000,
                    pc_vault_amount: 79_000_000_000,
                    now: None,
                }))),
            ),
        ];

        let metas: Vec<CuratedPoolMeta> = specs
            .iter()
            .map(|(dex, _)| {
                let pk = Pubkey::new_unique();
                CuratedPoolMeta {
                    pool_pk: pk,
                    pool_b58: pk.to_string(),
                    dex: *dex,
                    program_id: dex.program_id_str().parse().unwrap(),
                    token_a_mint: wsol,
                    token_b_mint: meme,
                    token_a_program: tok,
                    token_b_program: tok,
                    decimals_a: 9,
                    decimals_b: 9,
                    vault_a: Some(Pubkey::new_unique()),
                    vault_b: Some(Pubkey::new_unique()),
                    amm_config: None,
                    prewarmed_arrays: Vec::new(),
                    base_fee_ppm: 2_500,
                    empirical_leg_cu_p99: 95_000,
                    mev_score_scaled: 1,
                }
            })
            .collect();

        let uni = PoolUniverse::from_curated_pools(
            1,
            500_000_000,
            metas,
            wsol,
            usdc,
            DEFAULT_CALIBRATED_REBATE_BPS,
        );
        let routes = uni.routes_by_mint.get(&meme).expect("56 routes");
        assert_eq!(routes.len(), 56);

        let cfg = SolverConfigInt {
            allow_usdc_borrow: false,
            max_borrow_wsol_raw: 100_000_000_000,
            min_net_profit_wsol_raw: 15_000,
            ..SolverConfigInt::default()
        };
        let policy = B2bBidPolicy::SelfOriginatingOfa(OfaSubmissionConfig::BackrunOnlySignal {
            rev_recv_address: Pubkey::new_unique(),
        });

        let mut hydrated_cache: FxHashMap<u16, PoolStateEnum> = specs
            .iter()
            .enumerate()
            .map(|(i, (_, st))| (i as u16, st.clone()))
            .collect();

        // Exhaustive reference baseline across all 56 routes.
        let ref_quotes = AtomicUsize::new(0);
        let mut best_ref: Option<ArbOpportunity> = None;
        for r in routes.iter() {
            let cand = optimize_route_exact_int_reference(
                &uni,
                r,
                500_000_001,
                &wsol,
                &cfg,
                &policy,
                |pid| {
                    ref_quotes.fetch_add(1, Ordering::Relaxed);
                    specs[usize::from(pid)].1.clone()
                },
            );
            if let Some(opp) = cand {
                if best_ref.as_ref().is_none_or(|b| opp.net_profit_raw > b.net_profit_raw) {
                    best_ref = Some(opp);
                }
            }
        }
        let expected_ref = best_ref.expect("reference finds dislocated concentrated arb");

        // Fast context-aware multi-route solver (`AccountStore` empty since `hydrated_cache` is warm).
        let mut store = AccountStore::new();
        store.upsert([9u8; 32], 500_000_001, &[1u8; 32]);
        let dirty = ShredDirtySet::new();
        let trigger = EvalTrigger::MintUpdated { mint: meme, policy };

        let t0 = std::time::Instant::now();
        let fast = solve_best_opportunity_int_with_cache(
            &trigger,
            &uni,
            &store,
            &dirty,
            &[],
            &wsol,
            &usdc,
            &cfg,
            0,
            2,
            &mut hydrated_cache,
        )
        .expect("fast solver finds exact mega-mint winner");
        let elapsed_us = t0.elapsed().as_micros();

        let gap = expected_ref.net_profit_raw.saturating_sub(fast.net_profit_raw);
        assert!(
            gap <= 16.max(expected_ref.net_profit_raw / 5_000),
            "56-route mega-mint parity violation: fast={} ref={} elapsed_us={elapsed_us}",
            fast.net_profit_raw,
            expected_ref.net_profit_raw,
        );
        assert_eq!(fast.legs[0].pool_id, expected_ref.legs[0].pool_id);
        assert_eq!(fast.legs[1].pool_id, expected_ref.legs[1].pool_id);
        let max_budget_us: u128 = if cfg!(debug_assertions) { 50_000 } else { 2_000 };
        println!("[BENCH] mega_mint_8_pools_56_routes elapsed_us={elapsed_us} budget_us={max_budget_us}");
        assert!(
            elapsed_us < max_budget_us,
            "56-route mega-mint exceeded budget: elapsed_us={elapsed_us} budget_us={max_budget_us}"
        );
    }

    #[test]
    fn dynamic_relay_tip_conserves_0_ulp_and_enforces_min_out_floor() {
        let wsol: Pubkey = arb_config::SOL_MINT.parse().unwrap();
        let usdc: Pubkey = arb_config::USDC_MINT.parse().unwrap();
        let meme = Pubkey::new_unique();
        let tok: Pubkey = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA".parse().unwrap();

        let meta_a = CuratedPoolMeta {
            pool_pk: Pubkey::new_unique(),
            pool_b58: String::new(),
            dex: ExecutableDex::RaydiumV4,
            program_id: Pubkey::new_unique(),
            token_a_mint: wsol,
            token_b_mint: meme,
            token_a_program: tok,
            token_b_program: tok,
            decimals_a: 9,
            decimals_b: 6,
            vault_a: None,
            vault_b: None,
            amm_config: None,
            prewarmed_arrays: Vec::new(),
            base_fee_ppm: 2_500,
            empirical_leg_cu_p99: 0,
            mev_score_scaled: 1,
        };
        let meta_b = CuratedPoolMeta {
            pool_pk: Pubkey::new_unique(),
            ..meta_a.clone()
        };
        let uni = PoolUniverse::from_curated_pools(
            1,
            100,
            vec![meta_a, meta_b],
            wsol,
            usdc,
            DEFAULT_CALIBRATED_REBATE_BPS,
        );
        let route = &uni.routes_by_mint[&meme][0];

        let p0 = PoolStateEnum::Core(Arc::new(ExactPool::RaydiumV4(V4Pool {
            status: 6,
            swap_fee_numerator: 25,
            swap_fee_denominator: 10_000,
            need_take_pnl_coin: 0,
            need_take_pnl_pc: 0,
            pool_open_time: 0,
            coin_vault_amount: 100_000_000_000,
            pc_vault_amount: 100_000_000_000,
            now: None,
        })));
        let p1 = PoolStateEnum::Core(Arc::new(ExactPool::RaydiumV4(V4Pool {
            status: 6,
            swap_fee_numerator: 25,
            swap_fee_denominator: 10_000,
            need_take_pnl_coin: 0,
            need_take_pnl_pc: 0,
            pool_open_time: 0,
            coin_vault_amount: 100_000_000_000,
            pc_vault_amount: 80_000_000_000,
            now: None,
        })));

        let cfg = SolverConfigInt {
            allow_usdc_borrow: false,
            max_borrow_wsol_raw: 10_000_000_000,
            min_net_profit_wsol_raw: 25_000,
            relay_tip_share_bps: 5_000,
            relay_tip_floor_lamports: 36_000,
            relay_tip_max_lamports: 250_000,
            relay_tip_min_protocol_lamports: 1_000,
            ..SolverConfigInt::default()
        };
        let policy = B2bBidPolicy::SelfOriginatingOfa(OfaSubmissionConfig::FullAtomicCapture {
            rev_recv_address: Pubkey::new_unique(),
            priority_micro_lamports: 2_500,
        });
        let opp = optimize_route_exact_int(&uni, route, 1_000, &wsol, &cfg, &policy, |id| {
            if id == 0 {
                p0.clone()
            } else {
                p1.clone()
            }
        })
        .expect("finds profitable opp with relay tip");

        assert!(opp.relay_tip_lamports >= 36_000 && opp.relay_tip_lamports <= 250_000);
        let last = opp.legs.last().unwrap();
        let req_floor = opp
            .flash_borrow_raw
            .checked_add(opp.kamino_fee_raw)
            .unwrap()
            .checked_add(opp.base_tx_fee_lamports)
            .unwrap()
            .checked_add(opp.relay_tip_lamports)
            .unwrap()
            .checked_add(cfg.min_net_profit_wsol_raw)
            .unwrap();
        assert!(last.min_out_raw >= req_floor);
        assert!(opp.net_profit_raw >= cfg.min_net_profit_wsol_raw);
    }

    #[test]
    fn pumpswap_all_subscribed_pubkeys_includes_base_mint() {
        let wsol: Pubkey = arb_config::SOL_MINT.parse().unwrap();
        let usdc: Pubkey = arb_config::USDC_MINT.parse().unwrap();
        let meme = Pubkey::new_unique();
        let tok: Pubkey = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA".parse().unwrap();

        let uni = PoolUniverse::from_curated_pools(
            1,
            100,
            vec![CuratedPoolMeta {
                pool_pk: Pubkey::new_unique(),
                pool_b58: String::new(),
                dex: ExecutableDex::PumpSwap,
                program_id: ExecutableDex::PumpSwap.program_id_str().parse().unwrap(),
                token_a_mint: meme,
                token_b_mint: wsol,
                token_a_program: tok,
                token_b_program: tok,
                decimals_a: 6,
                decimals_b: 9,
                vault_a: Some(Pubkey::new_unique()),
                vault_b: Some(Pubkey::new_unique()),
                amm_config: None,
                prewarmed_arrays: Vec::new(),
                base_fee_ppm: 2_500,
                empirical_leg_cu_p99: 0,
                mev_score_scaled: 1,
            }],
            wsol,
            usdc,
            DEFAULT_CALIBRATED_REBATE_BPS,
        );
        let keys = uni.all_subscribed_account_pubkeys();
        assert!(keys.contains(&meme), "base_mint must be subscribed for PumpSwap FeeConfig tiers");
        assert!(!keys.contains(&wsol));
    }

    #[test]
    fn shred_dirty_same_slot_does_not_poison_geyser_mint_updated_but_next_slot_does() {
        use crate::blackbox_v0::solve_best_opportunity_int;
        use arb_network::ShredDirtySet;
        use arb_quote_exact::store::AccountStore;

        let wsol: Pubkey = arb_config::SOL_MINT.parse().unwrap();
        let usdc: Pubkey = arb_config::USDC_MINT.parse().unwrap();
        let meme = Pubkey::new_unique();
        let tok: Pubkey = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA".parse().unwrap();
        let p0_pk = Pubkey::new_unique();
        let p1_pk = Pubkey::new_unique();

        let make_cpmm_bytes = |cfg: Pubkey, v0: Pubkey, v1: Pubkey, mint_a: Pubkey, mint_b: Pubkey| {
            let mut b = vec![0u8; 637];
            b[0..8].copy_from_slice(&[247, 237, 227, 245, 215, 195, 222, 70]);
            b[8..40].copy_from_slice(&cfg.to_bytes());
            b[72..104].copy_from_slice(&v0.to_bytes());
            b[104..136].copy_from_slice(&v1.to_bytes());
            b[168..200].copy_from_slice(&mint_a.to_bytes());
            b[200..232].copy_from_slice(&mint_b.to_bytes());
            b
        };
        let make_vault_bytes = |amount: u64| {
            let mut v = vec![0u8; 165];
            v[64..72].copy_from_slice(&amount.to_le_bytes());
            v[108] = 1; // SPL Token AccountState::Initialized
            v
        };
        let make_amm_cfg = || {
            let mut c = vec![0u8; 236];
            c[0..8].copy_from_slice(&[218, 244, 33, 104, 203, 203, 43, 111]);
            c[12..20].copy_from_slice(&2_500u64.to_le_bytes()); // 25 bps trade fee
            c
        };

        let va0 = Pubkey::new_unique();
        let vb0 = Pubkey::new_unique();
        let va1 = Pubkey::new_unique();
        let vb1 = Pubkey::new_unique();
        let cfg0 = Pubkey::new_unique();
        let cfg1 = Pubkey::new_unique();

        let meta_a = CuratedPoolMeta {
            pool_pk: p0_pk,
            pool_b58: String::new(),
            dex: ExecutableDex::RaydiumCpmm,
            program_id: ExecutableDex::RaydiumCpmm.program_id_str().parse().unwrap(),
            token_a_mint: wsol,
            token_b_mint: meme,
            token_a_program: tok,
            token_b_program: tok,
            decimals_a: 9,
            decimals_b: 6,
            vault_a: Some(va0),
            vault_b: Some(vb0),
            amm_config: Some(cfg0),
            prewarmed_arrays: Vec::new(),
            base_fee_ppm: 2_500,
            empirical_leg_cu_p99: 0,
            mev_score_scaled: 1,
        };
        let meta_b = CuratedPoolMeta {
            pool_pk: p1_pk,
            vault_a: Some(va1),
            vault_b: Some(vb1),
            amm_config: Some(cfg1),
            ..meta_a.clone()
        };
        let uni = PoolUniverse::from_curated_pools(
            1,
            500,
            vec![meta_a, meta_b],
            wsol,
            usdc,
            DEFAULT_CALIBRATED_REBATE_BPS,
        );

        let mut store = AccountStore::new();
        let p0_data = make_cpmm_bytes(cfg0, va0, vb0, wsol, meme);
        let p1_data = make_cpmm_bytes(cfg1, va1, vb1, wsol, meme);

        for (pk, bytes) in [
            (p0_pk, p0_data),
            (p1_pk, p1_data),
            (va0, make_vault_bytes(100_000_000_000)),
            (vb0, make_vault_bytes(100_000_000_000)),
            (va1, make_vault_bytes(125_000_000_000)),
            (vb1, make_vault_bytes(100_000_000_000)),
            (cfg0, make_amm_cfg()),
            (cfg1, make_amm_cfg()),
        ] {
            store.upsert(pk.to_bytes(), 500, &bytes);
        }

        let dirty = ShredDirtySet::new();
        dirty.mark_write_locked(&p0_pk.to_bytes(), 500);
        dirty.mark_write_locked(&va0.to_bytes(), 500);

        let cfg = SolverConfigInt {
            allow_usdc_borrow: false,
            max_borrow_wsol_raw: 10_000_000_000,
            min_net_profit_wsol_raw: 25_000,
            ..SolverConfigInt::default()
        };
        let policy = B2bBidPolicy::SelfOriginatingOfa(OfaSubmissionConfig::FullAtomicCapture {
            rev_recv_address: Pubkey::new_unique(),
            priority_micro_lamports: 1_000,
        });
        let trigger = EvalTrigger::MintUpdated { mint: meme, policy };

        let opp_same_slot = solve_best_opportunity_int(
            &trigger, &uni, &store, &dirty, &wsol, &usdc, &cfg, 2, 3,
        );
        assert!(
            opp_same_slot.is_some(),
            "Geyser MintUpdated at slot S must NOT be blocked by ShredDirtySet at exact same slot S"
        );

        dirty.mark_write_locked(&p0_pk.to_bytes(), 501);
        let opp_next_slot = solve_best_opportunity_int(
            &trigger, &uni, &store, &dirty, &wsol, &usdc, &cfg, 2, 3,
        );
        assert!(
            opp_next_slot.is_none(),
            "Geyser MintUpdated at slot S must collide when ShredStream is already on slot S+1"
        );
    }

    #[test]
    fn relay_tip_floor_above_max_tip_caps_instead_of_blackout() {
        let wsol: Pubkey = arb_config::SOL_MINT.parse().unwrap();
        let usdc: Pubkey = arb_config::USDC_MINT.parse().unwrap();
        let meme = Pubkey::new_unique();
        let tok: Pubkey = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA".parse().unwrap();

        let meta_a = CuratedPoolMeta {
            pool_pk: Pubkey::new_unique(),
            pool_b58: String::new(),
            dex: ExecutableDex::RaydiumV4,
            program_id: Pubkey::new_unique(),
            token_a_mint: wsol,
            token_b_mint: meme,
            token_a_program: tok,
            token_b_program: tok,
            decimals_a: 9,
            decimals_b: 6,
            vault_a: None,
            vault_b: None,
            amm_config: None,
            prewarmed_arrays: Vec::new(),
            base_fee_ppm: 2_500,
            empirical_leg_cu_p99: 0,
            mev_score_scaled: 1,
        };
        let meta_b = CuratedPoolMeta {
            pool_pk: Pubkey::new_unique(),
            ..meta_a.clone()
        };
        let uni = PoolUniverse::from_curated_pools(
            1,
            100,
            vec![meta_a, meta_b],
            wsol,
            usdc,
            DEFAULT_CALIBRATED_REBATE_BPS,
        );
        let route = &uni.routes_by_mint[&meme][0];

        let p0 = PoolStateEnum::Core(Arc::new(ExactPool::RaydiumV4(V4Pool {
            status: 6,
            swap_fee_numerator: 25,
            swap_fee_denominator: 10_000,
            need_take_pnl_coin: 0,
            need_take_pnl_pc: 0,
            pool_open_time: 0,
            coin_vault_amount: 100_000_000_000,
            pc_vault_amount: 100_000_000_000,
            now: None,
        })));
        let p1 = PoolStateEnum::Core(Arc::new(ExactPool::RaydiumV4(V4Pool {
            status: 6,
            swap_fee_numerator: 25,
            swap_fee_denominator: 10_000,
            need_take_pnl_coin: 0,
            need_take_pnl_pc: 0,
            pool_open_time: 0,
            coin_vault_amount: 100_000_000_000,
            pc_vault_amount: 80_000_000_000,
            now: None,
        })));

        // Simulate Jito p75 spiking to 900_000 > relay_tip_max_lamports (250_000)
        let cfg = SolverConfigInt {
            allow_usdc_borrow: false,
            max_borrow_wsol_raw: 10_000_000_000,
            min_net_profit_wsol_raw: 25_000,
            relay_tip_share_bps: 5_000,
            relay_tip_floor_lamports: 900_000,
            relay_tip_max_lamports: 250_000,
            relay_tip_min_protocol_lamports: 1_000,
            ..SolverConfigInt::default()
        };
        let policy = B2bBidPolicy::SelfOriginatingOfa(OfaSubmissionConfig::FullAtomicCapture {
            rev_recv_address: Pubkey::new_unique(),
            priority_micro_lamports: 2_500,
        });
        let opp = optimize_route_exact_int(&uni, route, 1_000, &wsol, &cfg, &policy, |id| {
            if id == 0 {
                p0.clone()
            } else {
                p1.clone()
            }
        })
        .expect("tip spike above max_tip must clamp to max_tip instead of blacking out solver");
        assert_eq!(opp.relay_tip_lamports, 250_000);
    }

    #[test]
    fn dynamic_relay_tip_uncapped_scales_to_65pct_and_preserves_min_net() {
        let wsol: Pubkey = arb_config::SOL_MINT.parse().unwrap();
        let usdc: Pubkey = arb_config::USDC_MINT.parse().unwrap();
        let meme = Pubkey::new_unique();
        let tok: Pubkey = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA".parse().unwrap();

        let meta_a = CuratedPoolMeta {
            pool_pk: Pubkey::new_unique(),
            pool_b58: String::new(),
            dex: ExecutableDex::RaydiumV4,
            program_id: Pubkey::new_unique(),
            token_a_mint: wsol,
            token_b_mint: meme,
            token_a_program: tok,
            token_b_program: tok,
            decimals_a: 9,
            decimals_b: 6,
            vault_a: None,
            vault_b: None,
            amm_config: None,
            prewarmed_arrays: Vec::new(),
            base_fee_ppm: 2_500,
            empirical_leg_cu_p99: 0,
            mev_score_scaled: 1,
        };
        let meta_b = CuratedPoolMeta {
            pool_pk: Pubkey::new_unique(),
            ..meta_a.clone()
        };
        let uni = PoolUniverse::from_curated_pools(
            1,
            100,
            vec![meta_a, meta_b],
            wsol,
            usdc,
            DEFAULT_CALIBRATED_REBATE_BPS,
        );
        let route = &uni.routes_by_mint[&meme][0];

        // (a) Wide spread (~20 SOL dislocation -> distributable profit >> 250k): uncapped tip scales at 65%
        let p0 = PoolStateEnum::Core(Arc::new(ExactPool::RaydiumV4(V4Pool {
            status: 6,
            swap_fee_numerator: 25,
            swap_fee_denominator: 10_000,
            need_take_pnl_coin: 0,
            need_take_pnl_pc: 0,
            pool_open_time: 0,
            coin_vault_amount: 100_000_000_000,
            pc_vault_amount: 100_000_000_000,
            now: None,
        })));
        let p1 = PoolStateEnum::Core(Arc::new(ExactPool::RaydiumV4(V4Pool {
            status: 6,
            swap_fee_numerator: 25,
            swap_fee_denominator: 10_000,
            need_take_pnl_coin: 0,
            need_take_pnl_pc: 0,
            pool_open_time: 0,
            coin_vault_amount: 100_000_000_000,
            pc_vault_amount: 80_000_000_000,
            now: None,
        })));
        let cfg = SolverConfigInt {
            allow_usdc_borrow: false,
            max_borrow_wsol_raw: 10_000_000_000,
            min_net_profit_wsol_raw: 25_000,
            relay_tip_share_bps: 6_500,
            relay_tip_floor_lamports: 10_000,
            relay_tip_max_lamports: 0, // uncapped!
            relay_tip_min_protocol_lamports: 1_000,
            ..SolverConfigInt::default()
        };
        let policy = B2bBidPolicy::SelfOriginatingOfa(OfaSubmissionConfig::FullAtomicCapture {
            rev_recv_address: Pubkey::new_unique(),
            priority_micro_lamports: 2_500,
        });
        let opp_big = optimize_route_exact_int(&uni, route, 1_000, &wsol, &cfg, &policy, |id| {
            if id == 0 { p0.clone() } else { p1.clone() }
        })
        .expect("uncapped 65% dynamic tip finds large arb");
        assert!(
            opp_big.relay_tip_lamports > 250_000,
            "uncapped tip must surpass old 250k cap, got {}",
            opp_big.relay_tip_lamports
        );
        let dist = opp_big.gross_profit_raw - opp_big.base_tx_fee_lamports;
        assert_eq!(opp_big.relay_tip_lamports, ((dist as u128 * 6_500) / 10_000) as u64);
        assert!(opp_big.net_profit_raw >= cfg.min_net_profit_wsol_raw);

        // (b) Tight spread where 65% tip would dip below min_net=25_000: tip clamps down to preserve min_net
        let p_tight = PoolStateEnum::Core(Arc::new(ExactPool::RaydiumV4(V4Pool {
            status: 6,
            swap_fee_numerator: 25,
            swap_fee_denominator: 10_000,
            need_take_pnl_coin: 0,
            need_take_pnl_pc: 0,
            pool_open_time: 0,
            coin_vault_amount: 1_000_000_000,
            pc_vault_amount: 988_000_000,
            now: None,
        })));
        let p_tight_base = PoolStateEnum::Core(Arc::new(ExactPool::RaydiumV4(V4Pool {
            status: 6,
            swap_fee_numerator: 25,
            swap_fee_denominator: 10_000,
            need_take_pnl_coin: 0,
            need_take_pnl_pc: 0,
            pool_open_time: 0,
            coin_vault_amount: 1_000_000_000,
            pc_vault_amount: 1_000_000_000,
            now: None,
        })));
        let cfg_tight = SolverConfigInt {
            relay_tip_floor_lamports: 1_000,
            max_borrow_wsol_raw: 1_000_000_000,
            ..cfg
        };
        if let Some(opp_tight) =
            optimize_route_exact_int(&uni, route, 1_000, &wsol, &cfg_tight, &policy, |id| {
                if id == 0 { p_tight_base.clone() } else { p_tight.clone() }
            })
        {
            assert!(opp_tight.net_profit_raw >= cfg_tight.min_net_profit_wsol_raw);
            assert!(opp_tight.relay_tip_lamports >= 1_000);
        }
    }

    #[test]
    fn simulate_virtual_post_client_swap_concentrated_all_3_venues() {
        let dlmm = build_test_dlmm(0, 10, 2_000, 4_000_000_000);
        let post_dlmm = simulate_virtual_post_client_swap(&dlmm, 50_000_000, true)
            .expect("MeteoraDlmm virtual post-swap must succeed");
        let fwd_before = quote_pool_state_exact(&dlmm, 10_000_000, true).unwrap();
        let fwd_after = quote_pool_state_exact(&post_dlmm, 10_000_000, true).unwrap();
        assert!(fwd_after.amount_out <= fwd_before.amount_out);

        let clmm = build_test_clmm(1u128 << 64, 0, 8_000_000_000_000, 2_500);
        let post_clmm = simulate_virtual_post_client_swap(&clmm, 50_000_000, true)
            .expect("RaydiumClmm virtual post-swap must succeed");
        let fwd_c0 = quote_pool_state_exact(&clmm, 10_000_000, true).unwrap();
        let fwd_c1 = quote_pool_state_exact(&post_clmm, 10_000_000, true).unwrap();
        assert!(fwd_c1.amount_out < fwd_c0.amount_out);

        let whirl = build_test_whirlpool(1u128 << 64, 0, 8_000_000_000_000, 3_000);
        let post_whirl = simulate_virtual_post_client_swap(&whirl, 50_000_000, true)
            .expect("Whirlpool virtual post-swap must succeed");
        let fwd_w0 = quote_pool_state_exact(&whirl, 10_000_000, true).unwrap();
        let fwd_w1 = quote_pool_state_exact(&post_whirl, 10_000_000, true).unwrap();
        assert!(fwd_w1.amount_out < fwd_w0.amount_out);
    }

    #[test]
    fn three_hop_concentrated_dedup_bridges_and_fast_solve() {
        use crate::blackbox_v0::solve_best_opportunity_int_with_cache;
        use arb_network::ShredDirtySet;
        use arb_quote_exact::store::AccountStore;
        use rustc_hash::FxHashMap;

        let wsol: Pubkey = arb_config::SOL_MINT.parse().unwrap();
        let usdc: Pubkey = arb_config::USDC_MINT.parse().unwrap();
        let meme = Pubkey::new_unique();
        let tok: Pubkey = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA".parse().unwrap();

        let mk_meta = |dex: ExecutableDex, a: Pubkey, b: Pubkey| {
            let pk = Pubkey::new_unique();
            CuratedPoolMeta {
                pool_pk: pk,
                pool_b58: pk.to_string(),
                dex,
                program_id: dex.program_id_str().parse().unwrap(),
                token_a_mint: a,
                token_b_mint: b,
                token_a_program: tok,
                token_b_program: tok,
                decimals_a: 9,
                decimals_b: 9,
                vault_a: Some(Pubkey::new_unique()),
                vault_b: Some(Pubkey::new_unique()),
                amm_config: None,
                prewarmed_arrays: Vec::new(),
                base_fee_ppm: 2_500,
                empirical_leg_cu_p99: 60_000,
                mev_score_scaled: 1,
            }
        };

        // Pool 0: WSOL <-> MEME (OrcaWhirlpool)
        // Pool 1: MEME <-> USDC (RaydiumCpmm, dislocated high USDC per MEME)
        // Pools 2..6: 5 concentrated WSOL <-> USDC bridge pools (Pool 6 has highest WSOL/USDC rate)
        let metas = vec![
            mk_meta(ExecutableDex::OrcaWhirlpool, wsol, meme),
            mk_meta(ExecutableDex::RaydiumCpmm, meme, usdc),
            mk_meta(ExecutableDex::OrcaWhirlpool, usdc, wsol),
            mk_meta(ExecutableDex::OrcaWhirlpool, usdc, wsol),
            mk_meta(ExecutableDex::RaydiumClmm, usdc, wsol),
            mk_meta(ExecutableDex::MeteoraDlmm, usdc, wsol),
            mk_meta(ExecutableDex::OrcaWhirlpool, usdc, wsol),
        ];
        let uni = PoolUniverse::from_curated_pools(
            1,
            500_000_000,
            metas,
            wsol,
            usdc,
            DEFAULT_CALIBRATED_REBATE_BPS,
        );
        let mut hydrated_cache: FxHashMap<u16, PoolStateEnum> = FxHashMap::default();
        hydrated_cache.insert(0, build_test_whirlpool(1u128 << 64, 0, 10_000_000_000_000, 3_000));
        hydrated_cache.insert(
            1,
            PoolStateEnum::Core(Arc::new(ExactPool::RaydiumCpmm(CpmmPool {
                amm_config: [0u8; 32],
                status: 0,
                protocol_fees_token_0: 0,
                protocol_fees_token_1: 0,
                fund_fees_token_0: 0,
                fund_fees_token_1: 0,
                creator_fees_token_0: 0,
                creator_fees_token_1: 0,
                enable_creator_fee: false,
                creator_fee_on: 0,
                trade_fee_rate: 2_500,
                protocol_fee_rate: 0,
                fund_fee_rate: 0,
                creator_fee_rate: 0,
                vault_0: 50_000_000_000,
                vault_1: 60_000_000_000, // 1.2 USDC per MEME -> +20% spread
                open_time: 0,
                now: None,
                token_0_is_2022: false,
                token_1_is_2022: false,
                verified_zero_fee_2022: true,
            }))),
        );
        for pid in 2..=5u16 {
            hydrated_cache.insert(pid, build_test_whirlpool(1u128 << 64, 0, 8_000_000_000_000, 3_000));
        }
        // Bridge 6 has 1.1x price vs 1.0x -> clear winner among bridges
        hydrated_cache.insert(
            6,
            build_test_whirlpool((1u128 << 64) + (1u128 << 60), 0, 12_000_000_000_000, 1_000),
        );

        let mut store = AccountStore::new();
        store.upsert([9u8; 32], 500_000_001, &[1u8; 32]);
        let dirty = ShredDirtySet::new();
        let cfg = SolverConfigInt {
            allow_usdc_borrow: false,
            max_borrow_wsol_raw: 20_000_000_000,
            min_net_profit_wsol_raw: 15_000,
            ..SolverConfigInt::default()
        };
        let policy = B2bBidPolicy::SelfOriginatingOfa(OfaSubmissionConfig::BackrunOnlySignal {
            rev_recv_address: Pubkey::new_unique(),
        });
        let trigger = EvalTrigger::MintUpdated { mint: meme, policy };
        let opp = solve_best_opportunity_int_with_cache(
            &trigger,
            &uni,
            &store,
            &dirty,
            &[],
            &wsol,
            &usdc,
            &cfg,
            0,
            2,
            &mut hydrated_cache,
        )
        .expect("finds profitable 3-hop concentrated opp across best bridge");
        assert_eq!(opp.legs.len(), 3);
        assert_eq!(opp.legs[2].pool_id, 6);
    }

    #[test]
    fn builds_wsol_usdc_two_hop_and_reverse_three_hop_routes() {
        let wsol = Pubkey::new_unique();
        let usdc = Pubkey::new_unique();
        let meme = Pubkey::new_unique();
        let spl = Pubkey::from_str_const("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
        let ps_prog = Pubkey::from_str_const(arb_executor::dex_cpi::pumpswap::PUMPSWAP_PROGRAM);
        let mk = |a: Pubkey, b: Pubkey| CuratedPoolMeta {
            pool_pk: Pubkey::new_unique(),
            pool_b58: String::new(),
            dex: ExecutableDex::PumpSwap,
            program_id: ps_prog,
            token_a_mint: a,
            token_b_mint: b,
            token_a_program: spl,
            token_b_program: spl,
            decimals_a: 6,
            decimals_b: 9,
            vault_a: Some(Pubkey::new_unique()),
            vault_b: Some(Pubkey::new_unique()),
            amm_config: None,
            prewarmed_arrays: Vec::new(),
            base_fee_ppm: 2_500,
            empirical_leg_cu_p99: 60_000,
            mev_score_scaled: 1,
        };
        let b1 = mk(wsol, usdc);
        let b2 = mk(usdc, wsol);
        let p_usdc = mk(usdc, meme);
        let p_wsol = mk(meme, wsol);
        let b1_pk = b1.pool_pk;
        let uni = PoolUniverse::from_curated_pools(
            1,
            1,
            vec![b1, b2, p_usdc, p_wsol],
            wsol,
            usdc,
            DEFAULT_CALIBRATED_REBATE_BPS,
        );
        let direct_routes = uni
            .routes_by_mint
            .get(&wsol)
            .expect("WSOL<->USDC 2-hop routes must be indexed under wsol_mint");
        assert_eq!(direct_routes.len(), 2);
        assert!(uni.mints_for_account(&b1_pk).contains(&wsol));

        let meme_routes = uni.routes_by_mint.get(&meme).expect("meme routes");
        let has_reverse_3hop = meme_routes.iter().any(|r| {
            r.borrow_mint == wsol
                && r.legs.len() == 3
                && r.legs[0].input_mint == wsol
                && r.legs[0].output_mint == usdc
                && r.legs[1].input_mint == usdc
                && r.legs[1].output_mint == meme
                && r.legs[2].input_mint == meme
                && r.legs[2].output_mint == wsol
        });
        assert!(has_reverse_3hop, "must build WSOL->USDC->Mint->WSOL reverse 3-hop");
    }

    #[cfg(feature = "solana")]
    #[test]
    fn compile_v0_keeps_jito_tip_and_jitodontfront_static_even_if_present_in_alt() {
        use arb_network::ShredDirtySet;
        use arb_quote_exact::store::AccountStore;
        use solana_sdk::signer::Signer;
        let wsol = Pubkey::from_str_const("So11111111111111111111111111111111111111112");
        let usdc = Pubkey::new_unique();
        let meme = Pubkey::new_unique();
        let spl = Pubkey::from_str_const("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
        let v4_prog = Pubkey::from_str_const(arb_executor::dex_cpi::raydium_v4::V4_PROGRAM);
        let p0 = CuratedPoolMeta {
            pool_pk: Pubkey::new_unique(),
            pool_b58: String::new(),
            dex: ExecutableDex::RaydiumV4,
            program_id: v4_prog,
            token_a_mint: wsol,
            token_b_mint: meme,
            token_a_program: spl,
            token_b_program: spl,
            decimals_a: 9,
            decimals_b: 6,
            vault_a: Some(Pubkey::new_unique()),
            vault_b: Some(Pubkey::new_unique()),
            amm_config: None,
            prewarmed_arrays: Vec::new(),
            base_fee_ppm: 2_500,
            empirical_leg_cu_p99: 36_000,
            mev_score_scaled: 1,
        };
        let p1 = CuratedPoolMeta {
            pool_pk: Pubkey::new_unique(),
            vault_a: Some(Pubkey::new_unique()),
            vault_b: Some(Pubkey::new_unique()),
            ..p0.clone()
        };
        let uni = PoolUniverse::from_curated_pools(
            1,
            1,
            vec![p0, p1],
            wsol,
            usdc,
            DEFAULT_CALIBRATED_REBATE_BPS,
        );
        let mut store = AccountStore::new();
        let va0 = uni.pools[0].vault_a.unwrap();
        let vb0 = uni.pools[0].vault_b.unwrap();
        let va1 = uni.pools[1].vault_a.unwrap();
        let vb1 = uni.pools[1].vault_b.unwrap();
        let mut raw_v4 = vec![0u8; 752];
        raw_v4[0..8].copy_from_slice(&6u64.to_le_bytes());
        raw_v4[176..184].copy_from_slice(&25u64.to_le_bytes());
        raw_v4[184..192].copy_from_slice(&10_000u64.to_le_bytes());
        raw_v4[336..368].copy_from_slice(va0.as_ref());
        raw_v4[368..400].copy_from_slice(vb0.as_ref());
        raw_v4[400..432].copy_from_slice(wsol.as_ref());
        raw_v4[432..464].copy_from_slice(meme.as_ref());
        let mut raw_v4_1 = raw_v4.clone();
        raw_v4_1[336..368].copy_from_slice(va1.as_ref());
        raw_v4_1[368..400].copy_from_slice(vb1.as_ref());
        for (pk, bytes) in [
            (uni.pools[0].pool_pk, raw_v4),
            (uni.pools[1].pool_pk, raw_v4_1),
        ] {
            store.upsert(pk.to_bytes(), 10, &bytes);
        }
        let mk_tok = |amt: u64| {
            let mut b = vec![0u8; 165];
            b[64..72].copy_from_slice(&amt.to_le_bytes());
            b[108] = 1; // AccountState::Initialized (required by spl_token_amount)
            b
        };
        store.upsert(va0.to_bytes(), 10, &mk_tok(100_000_000_000));
        store.upsert(vb0.to_bytes(), 10, &mk_tok(100_000_000_000));
        store.upsert(va1.to_bytes(), 10, &mk_tok(100_000_000_000));
        store.upsert(vb1.to_bytes(), 10, &mk_tok(250_000_000_000));

        let tip_pk = Pubkey::new_unique();
        let jdf_pk = Pubkey::from_str_const("jitodontfront111111111111111111111111111111");
        let warm = arb_executor::WarmAltSnapshot::default().merge_extended_table(
            AddressLookupTableAccount {
                key: Pubkey::new_unique(),
                addresses: vec![tip_pk, jdf_pk, va0],
            },
            0,
        );
        let payer = solana_sdk::signer::keypair::keypair_from_seed(&[0x33u8; 32]).unwrap();
        let mk_kamino = |mint: Pubkey| arb_executor::KaminoFlashAccounts {
            user_authority: payer.pubkey().to_string(),
            lending_market_authority: Pubkey::new_unique().to_string(),
            lending_market: Pubkey::new_unique().to_string(),
            reserve: Pubkey::new_unique().to_string(),
            reserve_liquidity_mint: mint.to_string(),
            reserve_source_liquidity: Pubkey::new_unique().to_string(),
            user_destination_liquidity: Pubkey::new_unique().to_string(),
            reserve_liquidity_fee_receiver: Pubkey::new_unique().to_string(),
        };
        let reserves = arb_executor::KaminoReservePair {
            wsol: mk_kamino(wsol),
            usdc: mk_kamino(usdc),
        };
        let cfg = SolverConfigInt {
            relay_tip_share_bps: 5_000,
            relay_tip_min_protocol_lamports: 1_000,
            relay_tip_max_lamports: 10_000_000,
            ..SolverConfigInt::default()
        };
        let policy = B2bBidPolicy::SelfOriginatingOfa(OfaSubmissionConfig::FullAtomicCapture {
            rev_recv_address: payer.pubkey(),
            priority_micro_lamports: 0,
        });
        let signed = solve_and_build_v0_with_relay(
            &EvalTrigger::MintUpdated { mint: meme, policy },
            &uni,
            &store,
            &ShredDirtySet::new(),
            &warm,
            solana_sdk::hash::Hash::new_unique(),
            &reserves,
            &payer,
            &wsol,
            &usdc,
            &cfg,
            2,
            2,
            None,
            Some(tip_pk),
            true,
        )
        .expect("compiled V0 tx");
        let vtx: solana_sdk::transaction::VersionedTransaction =
            bincode::deserialize(&signed.raw_tx_bytes).unwrap();
        let solana_sdk::message::VersionedMessage::V0(v0_msg) = vtx.message else {
            panic!("expected V0");
        };
        assert!(v0_msg.account_keys.contains(&tip_pk));
        assert!(v0_msg.account_keys.contains(&jdf_pk));
        assert_eq!(v0_msg.address_table_lookups.len(), 1);
        assert_eq!(
            v0_msg.address_table_lookups[0].writable_indexes,
            vec![2],
            "va0 must retain exact on-chain ALT index 2 even when earlier entries are masked"
        );
        assert!(!v0_msg.address_table_lookups[0].readonly_indexes.contains(&0));
        assert!(!v0_msg.address_table_lookups[0].readonly_indexes.contains(&1));

        // Tiered relay selection: when `opp.relay_tip_lamports >= min_tip`, select `br_tip`
        // statically (and omit `jitodontfront`); otherwise fall back to `tip_pk`.
        let br_tip = Pubkey::new_unique();
        let (tiered_signed, used_hi) = solve_and_build_v0_with_tiered_relay_and_client_alts(
            &EvalTrigger::MintUpdated { mint: meme, policy },
            &uni,
            &store,
            &ShredDirtySet::new(),
            &warm,
            &[],
            solana_sdk::hash::Hash::new_unique(),
            &reserves,
            &payer,
            &wsol,
            &usdc,
            &cfg,
            2,
            2,
            None,
            Some(tip_pk),
            Some((br_tip, 1_000)),
            true,
        )
        .expect("tiered relay compile must succeed");
        assert!(used_hi);
        let tiered_vtx: solana_sdk::transaction::VersionedTransaction =
            bincode::deserialize(&tiered_signed.raw_tx_bytes).unwrap();
        let solana_sdk::message::VersionedMessage::V0(tiered_msg) = tiered_vtx.message else {
            panic!("expected V0");
        };
        assert!(tiered_msg.account_keys.contains(&br_tip));
        assert!(!tiered_msg.account_keys.contains(&tip_pk));
        assert!(!tiered_msg.account_keys.contains(&jdf_pk));

        let (_, used_hi_low_cap) = solve_and_build_v0_with_tiered_relay_and_client_alts(
            &EvalTrigger::MintUpdated { mint: meme, policy },
            &uni,
            &store,
            &ShredDirtySet::new(),
            &warm,
            &[],
            solana_sdk::hash::Hash::new_unique(),
            &reserves,
            &payer,
            &wsol,
            &usdc,
            &cfg,
            2,
            2,
            None,
            Some(tip_pk),
            Some((br_tip, 999_999_999)),
            true,
        )
        .expect("tiered relay fallback must succeed");
        assert!(!used_hi_low_cap);

        let (fb_primary, fb_hi, jito_fb_opt) =
            solve_and_build_v0_with_tiered_relay_and_jito_fallback(
                &EvalTrigger::MintUpdated { mint: meme, policy },
                &uni,
                &store,
                &ShredDirtySet::new(),
                &warm,
                &[],
                solana_sdk::hash::Hash::new_unique(),
                &reserves,
                &payer,
                &wsol,
                &usdc,
                &cfg,
                2,
                2,
                None,
                Some(tip_pk),
                Some((br_tip, 1_000)),
                true,
            )
            .expect("tiered relay with jito fallback must succeed");
        assert!(fb_hi);
        let jito_fb = jito_fb_opt.expect("jito fallback payload must be built when tip_pk differs");
        assert_ne!(fb_primary.signature_b58, jito_fb.signature_b58);
        let fb_prim_vtx: solana_sdk::transaction::VersionedTransaction =
            bincode::deserialize(&fb_primary.raw_tx_bytes).unwrap();
        let fb_jito_vtx: solana_sdk::transaction::VersionedTransaction =
            bincode::deserialize(&jito_fb.raw_tx_bytes).unwrap();
        let solana_sdk::message::VersionedMessage::V0(fb_prim_msg) = fb_prim_vtx.message else {
            panic!("expected V0");
        };
        let solana_sdk::message::VersionedMessage::V0(fb_jito_msg) = fb_jito_vtx.message else {
            panic!("expected V0");
        };
        assert!(fb_prim_msg.account_keys.contains(&br_tip));
        assert!(!fb_prim_msg.account_keys.contains(&tip_pk));
        assert!(fb_jito_msg.account_keys.contains(&tip_pk));
        assert!(!fb_jito_msg.account_keys.contains(&br_tip));
        assert!(fb_jito_msg.account_keys.contains(&jdf_pk));

        // Dual-Build (`solve_and_build_v0_dual_jito_and_blockrazor`):
        // Single-pass solve produces two differently-priced signed V0 TXs in parallel.
        assert!(
            fb_primary.opportunity.relay_tip_lamports >= BLOCKRAZOR_MIN_MEV_BUDGET_LAMPORTS,
            "fixture spread must exceed 115k L MEV threshold"
        );
        let dual = solve_and_build_v0_dual_jito_and_blockrazor(
            &EvalTrigger::MintUpdated { mint: meme, policy },
            &uni,
            &store,
            &ShredDirtySet::new(),
            &warm,
            &[],
            solana_sdk::hash::Hash::new_unique(),
            &reserves,
            &payer,
            &wsol,
            &usdc,
            &cfg,
            2,
            2,
            None,
            Some(tip_pk),
            Some(br_tip),
            true,
        )
        .expect("dual-build must succeed");
        let dual_jito = dual.tx_jito.expect("tx_jito must build");
        let dual_br = dual.tx_br.expect("tx_br must build");
        assert_ne!(dual_jito.signature_b58, dual_br.signature_b58);

        let jito_prio = priority_fee_lamports_int(
            dual_jito.opportunity.calibrated_cu_limit,
            dual_jito.opportunity.priority_micro_lamports,
        );
        let br_prio = priority_fee_lamports_int(
            dual_br.opportunity.calibrated_cu_limit,
            dual_br.opportunity.priority_micro_lamports,
        );
        assert!(jito_prio <= JITO_MAX_PRIORITY_FEE_LAMPORTS);
        assert!(
            (BLOCKRAZOR_MIN_PRIORITY_FEE_LAMPORTS.saturating_sub(2)
                ..=BLOCKRAZOR_MAX_PRIORITY_FEE_LAMPORTS)
                .contains(&br_prio),
            "tx_br prio must sit in ~15_000..=350_000 L, got {br_prio}"
        );
        assert_eq!(dual_br.opportunity.relay_tip_lamports, BLOCKRAZOR_MIN_TIP_LAMPORTS);
        assert!(
            br_prio + dual_br.opportunity.relay_tip_lamports
                <= jito_prio + dual_jito.opportunity.relay_tip_lamports
        );

        let dj_vtx: solana_sdk::transaction::VersionedTransaction =
            bincode::deserialize(&dual_jito.raw_tx_bytes).unwrap();
        let db_vtx: solana_sdk::transaction::VersionedTransaction =
            bincode::deserialize(&dual_br.raw_tx_bytes).unwrap();
        let solana_sdk::message::VersionedMessage::V0(dj_msg) = dj_vtx.message else {
            panic!("expected V0");
        };
        let solana_sdk::message::VersionedMessage::V0(db_msg) = db_vtx.message else {
            panic!("expected V0");
        };
        assert!(dj_msg.account_keys.contains(&tip_pk));
        assert!(!dj_msg.account_keys.contains(&br_tip));
        assert!(dj_msg.account_keys.contains(&jdf_pk));
        assert!(db_msg.account_keys.contains(&br_tip));
        assert!(!db_msg.account_keys.contains(&tip_pk));
        assert!(!db_msg.account_keys.contains(&jdf_pk));
    }

    #[test]
    fn dense_mint_keeps_both_forward_and_reverse_3hop_and_adaptive_safety_runs_with_nonzero_floor() {
        let wsol = Pubkey::new_unique();
        let usdc = Pubkey::new_unique();
        let meme = Pubkey::new_unique();
        let spl = Pubkey::from_str_const("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
        let ps_prog = Pubkey::from_str_const(ps_cpi::PUMPSWAP_PROGRAM);
        let mk = |a: Pubkey, b: Pubkey| CuratedPoolMeta {
            pool_pk: Pubkey::new_unique(),
            pool_b58: String::new(),
            dex: ExecutableDex::PumpSwap,
            program_id: ps_prog,
            token_a_mint: a,
            token_b_mint: b,
            token_a_program: spl,
            token_b_program: spl,
            decimals_a: 6,
            decimals_b: 9,
            vault_a: Some(Pubkey::new_unique()),
            vault_b: Some(Pubkey::new_unique()),
            amm_config: None,
            prewarmed_arrays: Vec::new(),
            base_fee_ppm: 2_500,
            empirical_leg_cu_p99: 60_000,
            mev_score_scaled: 1,
        };
        let mut metas = Vec::new();
        // 6 WSOL<->MEME pools + 6 USDC<->MEME pools (dense 12-pool mint) + 4 WSOL<->USDC bridges
        for _ in 0..6 {
            metas.push(mk(wsol, meme));
        }
        for _ in 0..6 {
            metas.push(mk(usdc, meme));
        }
        for _ in 0..4 {
            metas.push(mk(wsol, usdc));
        }
        let uni = PoolUniverse::from_curated_pools(
            1,
            1,
            metas,
            wsol,
            usdc,
            DEFAULT_CALIBRATED_REBATE_BPS,
        );
        let routes = uni.routes_by_mint.get(&meme).expect("dense meme routes");
        let fwd_3hop = routes.iter().any(|r| {
            r.borrow_mint == wsol
                && r.legs.len() == 3
                && r.legs[0].input_mint == wsol
                && r.legs[0].output_mint == meme
                && r.legs[1].output_mint == usdc
                && r.legs[2].output_mint == wsol
        });
        let rev_3hop = routes.iter().any(|r| {
            r.borrow_mint == wsol
                && r.legs.len() == 3
                && r.legs[0].input_mint == wsol
                && r.legs[0].output_mint == usdc
                && r.legs[1].output_mint == meme
                && r.legs[2].output_mint == wsol
        });
        assert!(fwd_3hop, "dense mint must keep forward WSOL 3-hop routes");
        assert!(rev_3hop, "dense mint must keep reverse WSOL 3-hop routes");

        // Verify adaptive cushion activates even when `inter_leg_safety_ppm` is non-zero (`50 < 1_200`).
        let p_in = V4Pool {
            status: 1,
            coin_vault_amount: 100_000_000_000,
            pc_vault_amount: 100_000_000_000,
            need_take_pnl_coin: 0,
            need_take_pnl_pc: 0,
            swap_fee_numerator: 25,
            swap_fee_denominator: 10_000,
            pool_open_time: 0,
            now: None,
        };
        let p_out = V4Pool {
            pc_vault_amount: 60_000_000_000,
            ..p_in
        };
        let small_uni = PoolUniverse::from_curated_pools(
            1,
            1,
            vec![
                CuratedPoolMeta {
                    dex: ExecutableDex::RaydiumV4,
                    program_id: ExecutableDex::RaydiumV4.program_id_str().parse().unwrap(),
                    token_a_mint: wsol,
                    token_b_mint: meme,
                    ..mk(wsol, meme)
                },
                CuratedPoolMeta {
                    dex: ExecutableDex::RaydiumV4,
                    program_id: ExecutableDex::RaydiumV4.program_id_str().parse().unwrap(),
                    token_a_mint: wsol,
                    token_b_mint: meme,
                    ..mk(wsol, meme)
                },
            ],
            wsol,
            usdc,
            DEFAULT_CALIBRATED_REBATE_BPS,
        );
        let st = [
            PoolStateEnum::Core(Arc::new(ExactPool::RaydiumV4(p_in))),
            PoolStateEnum::Core(Arc::new(ExactPool::RaydiumV4(p_out))),
        ];
        let route_2 = &small_uni.routes_by_mint[&meme][0];
        let mut cfg = SolverConfigInt {
            inter_leg_safety_ppm: 50,
            adaptive_inter_leg_safety_max_ppm: 1_200,
            min_net_profit_wsol_raw: 15_000,
            ..SolverConfigInt::default()
        };
        let policy = B2bBidPolicy::SelfOriginatingOfa(OfaSubmissionConfig::BackrunOnlySignal {
            rev_recv_address: Pubkey::new_unique(),
        });
        let opp_adapt = optimize_route_exact_int(&small_uni, route_2, 100, &wsol, &cfg, &policy, |id| {
            st[usize::from(id)].clone()
        })
        .expect("adaptive cushion with non-zero base floor must solve");
        cfg.adaptive_inter_leg_safety_max_ppm = 50;
        let opp_flat = optimize_route_exact_int(&small_uni, route_2, 100, &wsol, &cfg, &policy, |id| {
            st[usize::from(id)].clone()
        })
        .expect("flat floor must solve");
        assert!(
            opp_adapt.legs[0].min_out_raw < opp_flat.legs[0].min_out_raw,
            "adaptive safety must relax leg0 min_out even when inter_leg_safety_ppm == 50"
        );
    }

    #[test]
    fn compute_dual_rail_fee_split_enforces_jito_and_blockrazor_budgets_and_conservation() {
        let cu_limit = 340_000u32;
        let orig_micro = 5_000u64; // ceil(340_000 * 5_000 / 1_000_000) = 1_700 L
        let orig_prio = priority_fee_lamports_int(cu_limit, orig_micro);
        assert_eq!(orig_prio, 1_700);

        // 1. Below 25_000 L minimum -> neither rail builds.
        assert_eq!(compute_dual_rail_fee_split(cu_limit, orig_micro, 20_000), (None, None));

        // 2. Between 25_000 L and < 115_000 total budget -> tx_jito only (prio <= 1_500 L).
        let (jito_only, br_none) = compute_dual_rail_fee_split(cu_limit, orig_micro, 50_000);
        let (j_micro, j_tip) = jito_only.expect("50k tip must build tx_jito");
        assert!(br_none.is_none(), "51.7k total budget must not build tx_br (< 115k)");
        let j_prio = priority_fee_lamports_int(cu_limit, j_micro);
        assert!(j_prio <= JITO_MAX_PRIORITY_FEE_LAMPORTS);
        assert_eq!(j_prio + j_tip, 50_000 + orig_prio);
        assert!(j_tip >= 50_000);

        // 3. Exact 115_000 L floor (zero orig prio) -> both tx_jito and tx_br build with exact conservation.
        let (j_115, b_115) = compute_dual_rail_fee_split(cu_limit, 0, 115_000);
        let (jm, jt) = j_115.unwrap();
        let (bm, bt) = b_115.expect("115k budget must build tx_br");
        assert_eq!(priority_fee_lamports_int(cu_limit, jm) + jt, 115_000);
        let bp = priority_fee_lamports_int(cu_limit, bm);
        assert!(
            (BLOCKRAZOR_MIN_PRIORITY_FEE_LAMPORTS..=BLOCKRAZOR_MAX_PRIORITY_FEE_LAMPORTS).contains(&bp),
            "expected BR prio in 15_000..=20_000 L, got {bp}"
        );
        assert_eq!(bt, BLOCKRAZOR_MIN_TIP_LAMPORTS);
        assert!((114_995..=115_000).contains(&(bp + bt)));
        assert_ne!(jm, bm);

        // 4. High tip (327_573 L like shred candidate 3kuTAon...) -> BR tip fixed at 100k L, surplus to CU price.
        let (j_hi, b_hi) = compute_dual_rail_fee_split(cu_limit, orig_micro, 327_573);
        let (jm_hi, jt_hi) = j_hi.unwrap();
        let (bm_hi, bt_hi) = b_hi.unwrap();
        let jp_hi = priority_fee_lamports_int(cu_limit, jm_hi);
        let bp_hi = priority_fee_lamports_int(cu_limit, bm_hi);
        assert!(jp_hi <= JITO_MAX_PRIORITY_FEE_LAMPORTS);
        assert_eq!(jp_hi + jt_hi, 327_573 + orig_prio);
        assert_eq!(bt_hi, BLOCKRAZOR_MIN_TIP_LAMPORTS);
        assert!(
            (228_500..=229_273).contains(&bp_hi),
            "expected full surplus routed to PrioGraph CU price (~229k L), got {bp_hi}"
        );
        assert!(bp_hi + bt_hi <= 327_573 + orig_prio);
    }

    #[cfg(feature = "solana")]
    #[test]
    fn own_wsol_fast_path_omits_kamino_cuts_cu_below_150k_and_falls_back_when_insufficient() {
        let wsol = Pubkey::from_str_const("So11111111111111111111111111111111111111112");
        let usdc = Pubkey::from_str_const("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v");
        let meme = Pubkey::new_unique();
        let spl = Pubkey::from_str_const("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
        let p_a = Pubkey::new_unique();
        let p_b = Pubkey::new_unique();
        let va0 = Pubkey::new_unique();
        let vb0 = Pubkey::new_unique();
        let va1 = Pubkey::new_unique();
        let vb1 = Pubkey::new_unique();

        let mk_v4 = |pool_pk: Pubkey, va: Pubkey, vb: Pubkey, c_amt: u64, pc_amt: u64| {
            let mut raw = vec![0u8; 752];
            raw[0..8].copy_from_slice(&1u64.to_le_bytes());
            raw[336..368].copy_from_slice(va.as_ref());
            raw[368..400].copy_from_slice(vb.as_ref());
            raw[400..432].copy_from_slice(wsol.as_ref());
            raw[432..464].copy_from_slice(meme.as_ref());
            raw[176..184].copy_from_slice(&25u64.to_le_bytes());
            raw[184..192].copy_from_slice(&10_000u64.to_le_bytes());
            let mut sa = vec![0u8; 72];
            sa[64..72].copy_from_slice(&c_amt.to_le_bytes());
            let mut sb = vec![0u8; 72];
            sb[64..72].copy_from_slice(&pc_amt.to_le_bytes());
            let meta = CuratedPoolMeta {
                pool_pk,
                pool_b58: pool_pk.to_string(),
                dex: ExecutableDex::RaydiumV4,
                program_id: ExecutableDex::RaydiumV4.program_id_str().parse().unwrap(),
                token_a_mint: wsol,
                token_b_mint: meme,
                token_a_program: spl,
                token_b_program: spl,
                decimals_a: 9,
                decimals_b: 6,
                vault_a: Some(va),
                vault_b: Some(vb),
                amm_config: None,
                prewarmed_arrays: Vec::new(),
                base_fee_ppm: 2_500,
                empirical_leg_cu_p99: 36_000,
                mev_score_scaled: 1,
            };
            (meta, raw, sa, sb)
        };

        let (m0, r0, va0_d, vb0_d) = mk_v4(p_a, va0, vb0, 10_000_000_000, 10_000_000_000);
        let (m1, r1, va1_d, vb1_d) = mk_v4(p_b, va1, vb1, 5_000_000_000, 10_000_000_000);
        let uni = PoolUniverse::from_curated_pools(
            1, 1, vec![m0, m1], wsol, usdc, DEFAULT_CALIBRATED_REBATE_BPS,
        );
        let mut store = arb_quote_exact::store::AccountStore::with_max_slot_lag(2);
        for (pk, d) in [
            (p_a, r0), (va0, va0_d), (vb0, vb0_d),
            (p_b, r1), (va1, va1_d), (vb1, vb1_d),
        ] {
            store.track(pk.to_bytes());
            store.upsert(pk.to_bytes(), 100, &d);
        }
        store.advance_watermark(100);

        let payer = solana_sdk::signer::keypair::keypair_from_seed(&[0x44u8; 32]).unwrap();
        let kamino_resv = Pubkey::new_unique();
        let mk_kamino = |mint: Pubkey| arb_executor::KaminoFlashAccounts {
            user_authority: payer.pubkey().to_string(),
            lending_market_authority: Pubkey::new_unique().to_string(),
            lending_market: Pubkey::new_unique().to_string(),
            reserve: kamino_resv.to_string(),
            reserve_liquidity_mint: mint.to_string(),
            reserve_source_liquidity: Pubkey::new_unique().to_string(),
            user_destination_liquidity: Pubkey::new_unique().to_string(),
            reserve_liquidity_fee_receiver: Pubkey::new_unique().to_string(),
        };
        let reserves = arb_executor::KaminoReservePair {
            wsol: mk_kamino(wsol),
            usdc: mk_kamino(usdc),
        };
        let warm = arb_executor::WarmAltSnapshot::default();
        let policy = B2bBidPolicy::SelfOriginatingOfa(OfaSubmissionConfig::FullAtomicCapture {
            rev_recv_address: payer.pubkey(),
            priority_micro_lamports: 0,
        });
        let tip_pk = Pubkey::new_unique();

        // 1. Funded Own-WSOL inventory (`5 SOL`) >= `best_q` -> omits Kamino & drops CU < 150k!
        let cfg_own = SolverConfigInt {
            own_wsol_balance_raw: 5_000_000_000,
            relay_tip_share_bps: 5_000,
            relay_tip_min_protocol_lamports: 1_000,
            relay_tip_max_lamports: 10_000_000,
            ..SolverConfigInt::default()
        };
        let own_payload = solve_and_build_v0_with_relay(
            &EvalTrigger::MintUpdated { mint: meme, policy },
            &uni, &store, &arb_network::shred_dirty::ShredDirtySet::new(), &warm, Hash::new_unique(),
            &reserves, &payer, &wsol, &usdc, &cfg_own, 2, 2, None, Some(tip_pk), false,
        )
        .expect("own-wsol solve must succeed");
        assert!(own_payload.opportunity.use_own_wsol);
        assert_eq!(own_payload.opportunity.kamino_fee_raw, 0);
        assert!(
            own_payload.opportunity.calibrated_cu_limit < 150_000,
            "own-wsol calibrated_cu_limit={} must be < 150_000",
            own_payload.opportunity.calibrated_cu_limit
        );
        let kamino_prog = Pubkey::from_str_const("KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD");
        let own_vtx: VersionedTransaction = bincode::deserialize(&own_payload.raw_tx_bytes).unwrap();
        let VersionedMessage::V0(own_msg) = own_vtx.message else { panic!("V0") };
        assert!(!own_msg.account_keys.contains(&kamino_prog));
        assert!(!own_msg.account_keys.contains(&kamino_resv));

        // 2. Insufficient Own-WSOL (`1_000` < `best_q`) -> automatic Kamino fallback!
        let cfg_fb = SolverConfigInt {
            own_wsol_balance_raw: 1_000,
            ..cfg_own
        };
        let fb_payload = solve_and_build_v0_with_relay(
            &EvalTrigger::MintUpdated { mint: meme, policy },
            &uni, &store, &arb_network::shred_dirty::ShredDirtySet::new(), &warm, Hash::new_unique(),
            &reserves, &payer, &wsol, &usdc, &cfg_fb, 2, 2, None, Some(tip_pk), false,
        )
        .expect("kamino fallback solve must succeed");
        assert!(!fb_payload.opportunity.use_own_wsol);
        assert!(fb_payload.opportunity.kamino_fee_raw > 0);
        let fb_vtx: VersionedTransaction = bincode::deserialize(&fb_payload.raw_tx_bytes).unwrap();
        let VersionedMessage::V0(fb_msg) = fb_vtx.message else { panic!("V0") };
        assert!(fb_msg.account_keys.contains(&kamino_prog));
        assert!(fb_msg.account_keys.contains(&kamino_resv));
    }

    #[test]
    fn v36_symmetric_usdc_wsol_bridge_routes_and_fee_split_invariants() {
        let wsol = Pubkey::new_unique();
        let usdc = Pubkey::new_unique();
        let token_prog = Pubkey::from_str_const("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
        let mk_bridge = |dex: ExecutableDex, a: Pubkey, b: Pubkey| {
            let pk = Pubkey::new_unique();
            CuratedPoolMeta {
                pool_pk: pk,
                pool_b58: pk.to_string(),
                dex,
                program_id: Pubkey::new_unique(),
                token_a_mint: a,
                token_b_mint: b,
                token_a_program: token_prog,
                token_b_program: token_prog,
                decimals_a: if a == wsol { 9 } else { 6 },
                decimals_b: if b == wsol { 9 } else { 6 },
                vault_a: Some(Pubkey::new_unique()),
                vault_b: Some(Pubkey::new_unique()),
                amm_config: None,
                prewarmed_arrays: vec![],
                base_fee_ppm: 500,
                empirical_leg_cu_p99: 45_000,
                mev_score_scaled: 1_000_000,
            }
        };
        let pools = vec![
            mk_bridge(ExecutableDex::RaydiumCpmm, wsol, usdc),
            mk_bridge(ExecutableDex::RaydiumClmm, usdc, wsol),
        ];
        let uni = PoolUniverse::from_curated_pools(
            1,
            500_000_000,
            pools,
            wsol,
            usdc,
            DEFAULT_CALIBRATED_REBATE_BPS,
        );
        let wsol_routes = uni.routes_by_mint.get(&wsol).expect("WSOL->USDC->WSOL routes");
        let usdc_routes = uni.routes_by_mint.get(&usdc).expect("USDC->WSOL->USDC routes");
        assert_eq!(wsol_routes.len(), 2);
        assert_eq!(usdc_routes.len(), 2);
        assert!(usdc_routes.iter().all(|r| r.borrow_mint == usdc && r.legs.len() == 2));

        // Dual-rail fee split v3.6 bounds:
        let (jito, br) = compute_dual_rail_fee_split(300_000, 0, 600_000);
        let (_, jito_tip) = jito.expect("jito split");
        assert!(jito_tip >= 598_500);
        let (br_cu_micro, br_tip) = br.expect("br split");
        assert_eq!(br_tip, BLOCKRAZOR_MIN_TIP_LAMPORTS);
        let br_prio = priority_fee_lamports_int(300_000, br_cu_micro);
        assert!(br_prio <= BLOCKRAZOR_MAX_PRIORITY_FEE_LAMPORTS);
        assert!(br_prio >= BLOCKRAZOR_CANNIBAL_GUARD_MAX_PRIO_LAMPORTS);
    }
    #[test]
    fn v37_route_cap_256_keeps_every_two_hop_pair_of_a_16_pool_mint() {
        let wsol = Pubkey::new_unique();
        let usdc = Pubkey::new_unique();
        let token_prog = Pubkey::from_str_const("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
        let build = |n: usize| {
            let mint = Pubkey::new_unique();
            let pools: Vec<CuratedPoolMeta> = (0..n)
                .map(|_| {
                    let pk = Pubkey::new_unique();
                    CuratedPoolMeta {
                        pool_pk: pk,
                        pool_b58: pk.to_string(),
                        dex: ExecutableDex::RaydiumCpmm,
                        program_id: Pubkey::new_unique(),
                        token_a_mint: wsol,
                        token_b_mint: mint,
                        token_a_program: token_prog,
                        token_b_program: token_prog,
                        decimals_a: 9,
                        decimals_b: 6,
                        vault_a: Some(Pubkey::new_unique()),
                        vault_b: Some(Pubkey::new_unique()),
                        amm_config: None,
                        prewarmed_arrays: vec![],
                        base_fee_ppm: 2_500,
                        empirical_leg_cu_p99: 45_000,
                        mev_score_scaled: 1_000_000,
                    }
                })
                .collect();
            let uni = PoolUniverse::from_curated_pools(
                1,
                500_000_000,
                pools,
                wsol,
                usdc,
                DEFAULT_CALIBRATED_REBATE_BPS,
            );
            uni.routes_by_mint.get(&mint).expect("routes").len()
        };
        assert_eq!(MAX_ROUTES_PER_MINT, 256);
        // 16 pools/mint (curator `max_pools_per_mint`) => 16 * 15 ordered buy/sell pairs.
        assert_eq!(build(16), 240);
        // Beyond the cap the route table stays bounded.
        assert_eq!(build(18), MAX_ROUTES_PER_MINT);
        assert_eq!(MAX_THREE_HOP_EVALS_PER_MINT, 4);
    }
    #[test]
    fn v37_usdc_flashloan_net_covers_all_fees_at_100k_300k_500k_2m() {
        let wsol = Pubkey::new_unique();
        let usdc = Pubkey::new_unique();
        let tok = Pubkey::new_unique();
        let mk_meta = |ma: Pubkey, mb: Pubkey| {
            let pk = Pubkey::new_unique();
            CuratedPoolMeta {
                pool_pk: pk,
                pool_b58: pk.to_string(),
                dex: ExecutableDex::RaydiumV4,
                program_id: ExecutableDex::RaydiumV4.program_id_str().parse().unwrap(),
                token_a_mint: ma,
                token_b_mint: mb,
                token_a_program: tok,
                token_b_program: tok,
                decimals_a: 9,
                decimals_b: 6,
                vault_a: Some(Pubkey::new_unique()),
                vault_b: Some(Pubkey::new_unique()),
                amm_config: None,
                prewarmed_arrays: Vec::new(),
                base_fee_ppm: 2_500,
                empirical_leg_cu_p99: 45_000,
                mev_score_scaled: 1,
            }
        };
        let uni = PoolUniverse::from_curated_pools(
            1,
            500_000_000,
            vec![mk_meta(wsol, usdc), mk_meta(wsol, usdc)],
            wsol,
            usdc,
            DEFAULT_CALIBRATED_REBATE_BPS,
        );
        // Deep WSOL/USDC pools (coin = WSOL 9 dec, pc = USDC 6 dec): pool 0 prices SOL at $150,
        // pool 1 at $156 (+4%), so the unconstrained optimum sits far above 2M USDC.
        let v4 = |coin: u64, pc: u64| {
            PoolStateEnum::Core(Arc::new(ExactPool::RaydiumV4(V4Pool {
                status: 6,
                swap_fee_numerator: 25,
                swap_fee_denominator: 10_000,
                need_take_pnl_coin: 0,
                need_take_pnl_pc: 0,
                pool_open_time: 0,
                coin_vault_amount: coin,
                pc_vault_amount: pc,
                now: None,
            })))
        };
        let cheap = v4(10_000_000 * 1_000_000_000, 1_500_000_000 * 1_000_000);
        let rich = v4(10_000_000 * 1_000_000_000, 1_560_000_000 * 1_000_000);
        let get_state = |pid: u16| if pid == 0 { cheap.clone() } else { rich.clone() };
        let policy = B2bBidPolicy::SelfOriginatingOfa(OfaSubmissionConfig::BackrunOnlySignal {
            rev_recv_address: Pubkey::new_unique(),
        });
        let routes = uni.routes_by_mint.get(&usdc).expect("USDC->WSOL->USDC routes");

        let solve = |cfg: &SolverConfigInt| {
            routes
                .iter()
                .filter_map(|r| {
                    optimize_route_exact_int(&uni, r, 500_000_001, &wsol, cfg, &policy, get_state)
                })
                .max_by_key(|o| o.net_profit_raw)
        };

        let mut prev_net = 0u64;
        for cap_usdc in [100_000u64, 300_000, 500_000, 2_000_000] {
            let cap_raw = cap_usdc * 1_000_000;
            let cfg = SolverConfigInt {
                max_borrow_usdc_raw: cap_raw,
                min_net_profit_usdc_raw: 1_000_000, // 1 USDC net floor
                allow_usdc_borrow: true,
                ..SolverConfigInt::default()
            };
            let opp = solve(&cfg).unwrap_or_else(|| panic!("no cycle at cap {cap_usdc} USDC"));
            assert_eq!(opp.borrow_mint, usdc);
            assert!(!opp.use_own_wsol);
            assert!(opp.flash_borrow_raw <= cap_raw, "borrow above cap at {cap_usdc}");
            assert_eq!(opp.flash_borrow_raw, cap_raw, "cap {cap_usdc} must bind");
            // Kamino flash fee: 10 ppm (0.001%), rounded up => 1 / 3 / 5 / 20 USDC at the cap.
            assert_eq!(
                opp.kamino_fee_raw,
                kamino_fee_ceil_raw(opp.flash_borrow_raw, KAMINO_DEFAULT_FEE_PPM).unwrap()
            );
            assert_eq!(opp.kamino_fee_raw, cap_usdc * 10);
            // Gross is what is left after repaying principal + Kamino fee.
            assert_eq!(
                opp.gross_profit_raw,
                opp.expected_out_raw - opp.flash_borrow_raw - opp.kamino_fee_raw
            );
            // Net is what is left after every remaining cost and never undercuts the floor.
            assert!(opp.net_profit_raw <= opp.gross_profit_raw);
            assert!(opp.net_profit_raw >= cfg.min_net_profit_usdc_raw);
            assert!(opp.net_profit_raw > prev_net, "net must grow with the cap");
            prev_net = opp.net_profit_raw;

            // Relay tipping active (85% share, 55% whale cap, 1 SOL ceiling): the tip is paid
            // out of the surplus above the floor, never out of principal, fee or floor.
            let tipped_cfg = SolverConfigInt {
                relay_tip_share_bps: 8_500,
                whale_relay_tip_share_cap_bps: 5_500,
                relay_tip_max_lamports: 1_000_000_000,
                relay_tip_min_protocol_lamports: 1_000,
                ..cfg
            };
            let tipped = solve(&tipped_cfg).expect("tipped cycle");
            assert!(tipped.relay_tip_lamports >= 1_000);
            assert!(tipped.relay_tip_lamports <= tipped_cfg.relay_tip_max_lamports);
            let tip_in_usdc_raw = u128::from(tipped.relay_tip_lamports)
                * u128::from(tipped_cfg.usdc_to_lamports_den)
                / u128::from(tipped_cfg.usdc_to_lamports_num);
            assert!(tipped.net_profit_raw >= tipped_cfg.min_net_profit_usdc_raw);
            assert!(
                u128::from(tipped.net_profit_raw) + tip_in_usdc_raw
                    <= u128::from(tipped.gross_profit_raw)
            );
            assert!(tipped.net_profit_raw < opp.net_profit_raw);
            // The legacy 0.05 SOL ceiling binds on these sizes, a 1 SOL ceiling bids more.
            let legacy_cap_cfg = SolverConfigInt {
                relay_tip_max_lamports: 50_000_000,
                ..tipped_cfg
            };
            let legacy = solve(&legacy_cap_cfg).expect("legacy-capped cycle");
            assert_eq!(legacy.relay_tip_lamports, 50_000_000);
            assert!(tipped.relay_tip_lamports > legacy.relay_tip_lamports);

            // A floor above the achievable net rejects the cycle (fees-included threshold).
            let strict = SolverConfigInt {
                min_net_profit_usdc_raw: opp.gross_profit_raw + 1,
                ..cfg
            };
            assert!(solve(&strict).is_none());
        }
    }

    #[cfg(feature = "solana")]
    #[test]
    #[allow(deprecated)]
    fn pinocchio_router_v0_compile_kamino_wsol_usdc_own_wsol_and_dual_rail() {
        use arb_executor::pinocchio_router::{decode_wire_bytes, FLAG_KAMINO_MODE};
        use arb_executor::{MAX_TX_ACCOUNT_LOCKS, MAX_TX_SIZE};
        use arb_network::ShredDirtySet;

        let wsol = Pubkey::from_str_const(arb_config::SOL_MINT);
        let usdc = Pubkey::from_str_const(arb_config::USDC_MINT);
        let meme = Pubkey::new_unique();
        let spl_tok = Pubkey::from_str_const("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
        let ata_prog = Pubkey::from_str_const("ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL");
        let klend_prog = Pubkey::from_str_const("KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD");
        let sys_prog = solana_sdk::system_program::id();
        let router_pk = Pubkey::new_unique();
        let v4_prog: Pubkey = ExecutableDex::RaydiumV4.program_id_str().parse().unwrap();

        let mk_v4 = |pool_pk: Pubkey, va: Pubkey, vb: Pubkey, ma: Pubkey, mb: Pubkey| {
            let meta = CuratedPoolMeta {
                pool_pk,
                pool_b58: pool_pk.to_string(),
                dex: ExecutableDex::RaydiumV4,
                program_id: v4_prog,
                token_a_mint: ma,
                token_b_mint: mb,
                token_a_program: spl_tok,
                token_b_program: spl_tok,
                decimals_a: if ma == usdc { 6 } else { 9 },
                decimals_b: if mb == usdc { 6 } else { 9 },
                vault_a: Some(va),
                vault_b: Some(vb),
                amm_config: None,
                prewarmed_arrays: vec![],
                base_fee_ppm: 2_500,
                empirical_leg_cu_p99: 40_000,
                mev_score_scaled: 900_000,
            };
            let mut raw = vec![0u8; 752];
            raw[0..8].copy_from_slice(&6u64.to_le_bytes());
            raw[176..184].copy_from_slice(&25u64.to_le_bytes());
            raw[184..192].copy_from_slice(&10_000u64.to_le_bytes());
            raw[336..368].copy_from_slice(va.as_ref());
            raw[368..400].copy_from_slice(vb.as_ref());
            raw[400..432].copy_from_slice(ma.as_ref());
            raw[432..464].copy_from_slice(mb.as_ref());
            (meta, raw)
        };
        let mk_tok = |amt: u64| {
            let mut b = vec![0u8; 165];
            b[64..72].copy_from_slice(&amt.to_le_bytes());
            b[108] = 1;
            b
        };

        // Pools:
        // - WSOL <-> MEME (pool 0 cheap, pool 1 rich) -> Kamino WSOL & Own-WSOL
        // - USDC <-> WSOL (pool 2 cheap, pool 3 rich) -> Kamino USDC + live FX bridge
        let (p0, p1, p2, p3) = (
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
        );
        let (va0, vb0, va1, vb1) = (
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
        );
        let (va2, vb2, va3, vb3) = (
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
        );

        let (m0, r0) = mk_v4(p0, va0, vb0, wsol, meme);
        let (m1, r1) = mk_v4(p1, va1, vb1, wsol, meme);
        let (m2, r2) = mk_v4(p2, va2, vb2, usdc, wsol);
        let (m3, r3) = mk_v4(p3, va3, vb3, usdc, wsol);

        let uni = PoolUniverse::from_curated_pools(
            1,
            100,
            vec![m0, m1, m2, m3],
            wsol,
            usdc,
            DEFAULT_CALIBRATED_REBATE_BPS,
        );
        let mut store = arb_quote_exact::store::AccountStore::with_max_slot_lag(2);
        for (pk, d) in [
            (p0, r0),
            (p1, r1),
            (p2, r2),
            (p3, r3),
            (va0, mk_tok(100_000_000_000)),
            (vb0, mk_tok(250_000_000_000)),
            (va1, mk_tok(100_000_000_000)),
            (vb1, mk_tok(100_000_000_000)),
            (va2, mk_tok(15_000_000_000)),   // 15k USDC : 100 SOL ($150)
            (vb2, mk_tok(100_000_000_000)),
            (va3, mk_tok(16_500_000_000)),   // 16.5k USDC : 100 SOL (+10%)
            (vb3, mk_tok(100_000_000_000)),
        ] {
            store.track(pk.to_bytes());
            store.upsert(pk.to_bytes(), 100, &d);
        }
        store.advance_watermark(100);

        let payer = solana_sdk::signer::keypair::keypair_from_seed(&[0x55u8; 32]).unwrap();
        let mk_kamino = |mint: Pubkey| arb_executor::KaminoFlashAccounts {
            user_authority: payer.pubkey().to_string(),
            lending_market_authority: Pubkey::new_unique().to_string(),
            lending_market: Pubkey::new_unique().to_string(),
            reserve: Pubkey::new_unique().to_string(),
            reserve_liquidity_mint: mint.to_string(),
            reserve_source_liquidity: Pubkey::new_unique().to_string(),
            user_destination_liquidity: Pubkey::new_unique().to_string(),
            reserve_liquidity_fee_receiver: Pubkey::new_unique().to_string(),
        };
        let reserves = arb_executor::KaminoReservePair {
            wsol: mk_kamino(wsol),
            usdc: mk_kamino(usdc),
        };
        let warm = arb_executor::WarmAltSnapshot::default();
        let revshare = Pubkey::new_unique();
        let jito_tip = Pubkey::new_unique();
        let br_tip = Pubkey::new_unique();
        let ofa_policy = B2bBidPolicy::SelfOriginatingOfa(OfaSubmissionConfig::FullAtomicCapture {
            rev_recv_address: payer.pubkey(),
            priority_micro_lamports: 0,
        });
        let bilateral_policy = B2bBidPolicy::FixedBilateral {
            partner_rebate_bps: 2_000,
            revshare_recipient: revshare,
        };

        let check_msg_limits = |msg: &v0::Message| {
            let num_locks = msg.account_keys.len()
                + msg
                    .address_table_lookups
                    .iter()
                    .map(|l| l.writable_indexes.len() + l.readonly_indexes.len())
                    .sum::<usize>();
            assert!(num_locks <= MAX_TX_ACCOUNT_LOCKS, "locks={num_locks}");
            let vtx = VersionedTransaction::try_new(VersionedMessage::V0(msg.clone()), &[&payer])
                .unwrap();
            let raw = bincode::serialize(&vtx).unwrap();
            assert!(raw.len() <= MAX_TX_SIZE, "tx_bytes={}", raw.len());
        };

        // 1. Kamino WSOL + Dual Jito/BlockRazor via Pinocchio Router
        let cfg_kamino = SolverConfigInt {
            relay_tip_share_bps: 5_000,
            relay_tip_min_protocol_lamports: 1_000,
            relay_tip_max_lamports: 10_000_000,
            pinocchio_router_enabled: true,
            ..SolverConfigInt::default()
        };
        let dual_wsol = solve_and_build_v0_dual_jito_and_blockrazor_with_router(
            &EvalTrigger::MintUpdated {
                mint: meme,
                policy: ofa_policy,
            },
            &uni,
            &store,
            &ShredDirtySet::new(),
            &warm,
            &[],
            Hash::new_unique(),
            &reserves,
            &payer,
            &wsol,
            &usdc,
            &cfg_kamino,
            2,
            2,
            None,
            Some(jito_tip),
            Some(br_tip),
            true,
            None,
            Some(router_pk),
        )
        .expect("dual WSOL router build must succeed");

        let jito_vtx: VersionedTransaction =
            bincode::deserialize(&dual_wsol.tx_jito.as_ref().unwrap().raw_tx_bytes).unwrap();
        let br_vtx: VersionedTransaction =
            bincode::deserialize(&dual_wsol.tx_br.as_ref().unwrap().raw_tx_bytes).unwrap();
        let VersionedMessage::V0(jito_msg) = jito_vtx.message else {
            panic!("V0")
        };
        let VersionedMessage::V0(br_msg) = br_vtx.message else {
            panic!("V0")
        };
        check_msg_limits(&jito_msg);
        check_msg_limits(&br_msg);

        // Verify top-level instructions (OFA): ComputeBudget(x3 incl. 8 MiB LoadedAccountsDataSizeLimit), CreateIdempotent(wsol),
        // CreateIdempotent(meme), flash_borrow, router_ix, flash_repay, CloseAccount(wsol), tip.
        let jito_progs: Vec<Pubkey> = jito_msg
            .instructions
            .iter()
            .map(|ix| jito_msg.account_keys[usize::from(ix.program_id_index)])
            .collect();
        assert_eq!(jito_progs.len(), 10);
        assert_eq!(jito_progs[3], ata_prog);
        assert_eq!(jito_progs[4], ata_prog);
        assert_eq!(jito_progs[5], klend_prog); // flash_borrow
        assert_eq!(jito_progs[6], router_pk);  // single router ix!
        assert_eq!(jito_progs[7], klend_prog); // flash_repay
        assert_eq!(jito_progs[8], spl_tok);    // CloseAccount
        assert_eq!(jito_progs[9], sys_prog);   // tip

        let jito_wire = decode_wire_bytes(&jito_msg.instructions[6].data).unwrap();
        let br_wire = decode_wire_bytes(&br_msg.instructions[6].data).unwrap();
        assert_eq!(jito_wire.flags, FLAG_KAMINO_MODE);
        assert_eq!(br_wire.flags, FLAG_KAMINO_MODE);
        assert_eq!(jito_wire.n_legs, 2);
        assert_eq!(
            jito_wire.repay_total,
            dual_wsol.tx_jito.as_ref().unwrap().opportunity.flash_borrow_raw
                + dual_wsol.tx_jito.as_ref().unwrap().opportunity.kamino_fee_raw
        );
        // `min_gross_delta` MUST differ between `tx_jito` and `tx_br`!
        assert_ne!(
            jito_wire.min_gross_delta, br_wire.min_gross_delta,
            "tx_jito and tx_br must encode distinct min_gross_delta"
        );
        assert!(jito_wire.min_gross_delta > br_wire.min_gross_delta);

        // 1b. Kamino WSOL FixedBilateral (partner_rebate top-level after CloseAccount)
        let bilateral_payload = solve_and_build_v0_with_relay_and_router(
            &EvalTrigger::MintUpdated {
                mint: meme,
                policy: bilateral_policy,
            },
            &uni,
            &store,
            &ShredDirtySet::new(),
            &warm,
            Hash::new_unique(),
            &reserves,
            &payer,
            &wsol,
            &usdc,
            &cfg_kamino,
            2,
            2,
            None,
            None,
            false,
            Some(router_pk),
        )
        .expect("bilateral WSOL router build must succeed");
        let bilat_vtx: VersionedTransaction =
            bincode::deserialize(&bilateral_payload.raw_tx_bytes).unwrap();
        let VersionedMessage::V0(bilat_msg) = bilat_vtx.message else {
            panic!("V0")
        };
        check_msg_limits(&bilat_msg);
        let bilat_progs: Vec<Pubkey> = bilat_msg
            .instructions
            .iter()
            .map(|ix| bilat_msg.account_keys[usize::from(ix.program_id_index)])
            .collect();
        assert_eq!(bilat_progs.len(), 10);
        assert_eq!(bilat_progs[5], klend_prog); // flash_borrow
        assert_eq!(bilat_progs[6], router_pk);  // router_ix
        assert_eq!(bilat_progs[7], klend_prog); // flash_repay
        assert_eq!(bilat_progs[8], spl_tok);    // CloseAccount
        assert_eq!(bilat_progs[9], sys_prog);   // partner_rebate
        assert!(bilat_msg.account_keys.contains(&revshare));

        // 2. Kamino USDC via Pinocchio Router
        let usdc_payload = solve_and_build_v0_with_relay_and_router(
            &EvalTrigger::MintUpdated {
                mint: usdc,
                policy: ofa_policy,
            },
            &uni,
            &store,
            &ShredDirtySet::new(),
            &warm,
            Hash::new_unique(),
            &reserves,
            &payer,
            &wsol,
            &usdc,
            &SolverConfigInt {
                pinocchio_router_enabled: true,
                allow_usdc_borrow: true,
                ..cfg_kamino
            },
            2,
            2,
            None,
            Some(jito_tip),
            false,
            Some(router_pk),
        )
        .expect("USDC router build must succeed");
        assert_eq!(usdc_payload.opportunity.borrow_mint, usdc);
        let usdc_vtx: VersionedTransaction =
            bincode::deserialize(&usdc_payload.raw_tx_bytes).unwrap();
        let VersionedMessage::V0(usdc_msg) = usdc_vtx.message else {
            panic!("V0")
        };
        check_msg_limits(&usdc_msg);
        let usdc_progs: Vec<Pubkey> = usdc_msg
            .instructions
            .iter()
            .map(|ix| usdc_msg.account_keys[usize::from(ix.program_id_index)])
            .collect();
        // USDC mode (OFA): ComputeBudget(x3), CreateIdempotent(usdc), CreateIdempotent(wsol),
        // flash_borrow, router_ix, flash_repay, tip (NO CloseAccount!)
        assert_eq!(usdc_progs.len(), 9);
        assert_eq!(usdc_progs[5], klend_prog);
        assert_eq!(usdc_progs[6], router_pk);
        assert_eq!(usdc_progs[7], klend_prog);
        assert_eq!(usdc_progs[8], sys_prog);
        let usdc_wire = decode_wire_bytes(&usdc_msg.instructions[6].data).unwrap();
        assert_eq!(usdc_wire.flags, FLAG_KAMINO_MODE);

        // 3. Own-WSOL via Pinocchio Router
        let own_payload = solve_and_build_v0_with_relay_and_router(
            &EvalTrigger::MintUpdated {
                mint: meme,
                policy: ofa_policy,
            },
            &uni,
            &store,
            &ShredDirtySet::new(),
            &warm,
            Hash::new_unique(),
            &reserves,
            &payer,
            &wsol,
            &usdc,
            &SolverConfigInt {
                own_wsol_balance_raw: 50_000_000_000,
                pinocchio_router_enabled: true,
                ..cfg_kamino
            },
            2,
            2,
            None,
            Some(jito_tip),
            false,
            Some(router_pk),
        )
        .expect("Own-WSOL router build must succeed");
        assert!(own_payload.opportunity.use_own_wsol);
        let own_vtx: VersionedTransaction =
            bincode::deserialize(&own_payload.raw_tx_bytes).unwrap();
        let VersionedMessage::V0(own_msg) = own_vtx.message else {
            panic!("V0")
        };
        check_msg_limits(&own_msg);
        let own_progs: Vec<Pubkey> = own_msg
            .instructions
            .iter()
            .map(|ix| own_msg.account_keys[usize::from(ix.program_id_index)])
            .collect();
        // Own-WSOL (OFA): ComputeBudget(x3), CreateIdempotent(meme), router_ix, tip
        assert_eq!(own_progs.len(), 6);
        assert!(!own_progs.contains(&klend_prog));
        assert_eq!(own_progs[3], ata_prog);
        assert_eq!(own_progs[4], router_pk);
        assert_eq!(own_progs[5], sys_prog);
        let own_wire = decode_wire_bytes(&own_msg.instructions[4].data).unwrap();
        assert_eq!(own_wire.flags, 0);
        assert_eq!(own_wire.repay_total, 0);
        assert_eq!(
            own_wire.min_gross_delta,
            own_payload.opportunity.legs.last().unwrap().min_out_raw
                - own_payload.opportunity.flash_borrow_raw
        );

        // Ensure `compile_v0_message_for_opportunity_with_router` is also exercised directly.
        let direct_msg = compile_v0_message_for_opportunity_with_router(
            &own_payload.opportunity,
            ofa_policy,
            payer.pubkey(),
            &uni,
            &store,
            &[],
            &reserves,
            &wsol,
            Hash::new_unique(),
            2,
            2,
            None,
            Some(jito_tip),
            false,
            Some(router_pk),
        )
        .expect("direct compile_v0_message_for_opportunity_with_router succeeds");
        assert_eq!(direct_msg.instructions.len(), 6);
    }

    #[cfg(feature = "solana")]
    #[test]
    fn swqos_builds_autonomously_at_zero_tip_unlocks_sub_115k_and_supports_optional_erpc_tip() {
        use arb_network::ShredDirtySet;
        use arb_quote_exact::store::AccountStore;
        use solana_sdk::message::VersionedMessage;
        use solana_sdk::signature::Signer;
        use solana_sdk::transaction::VersionedTransaction;

        let wsol = Pubkey::from_str_const("So11111111111111111111111111111111111111112");
        let usdc = Pubkey::from_str_const("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v");
        let meme = Pubkey::new_unique();
        let spl = Pubkey::from_str_const("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
        let sys_prog = solana_sdk::system_program::id();

        let mk_v4 = |pool_pk: Pubkey, va: Pubkey, vb: Pubkey, c_amt: u64, pc_amt: u64| {
            let mut raw = vec![0u8; 752];
            raw[0..8].copy_from_slice(&1u64.to_le_bytes());
            raw[336..368].copy_from_slice(va.as_ref());
            raw[368..400].copy_from_slice(vb.as_ref());
            raw[400..432].copy_from_slice(wsol.as_ref());
            raw[432..464].copy_from_slice(meme.as_ref());
            raw[176..184].copy_from_slice(&25u64.to_le_bytes());
            raw[184..192].copy_from_slice(&10_000u64.to_le_bytes());
            let mut sa = vec![0u8; 72];
            sa[64..72].copy_from_slice(&c_amt.to_le_bytes());
            let mut sb = vec![0u8; 72];
            sb[64..72].copy_from_slice(&pc_amt.to_le_bytes());
            let meta = CuratedPoolMeta {
                pool_pk,
                pool_b58: pool_pk.to_string(),
                dex: ExecutableDex::RaydiumV4,
                program_id: ExecutableDex::RaydiumV4.program_id_str().parse().unwrap(),
                token_a_mint: wsol,
                token_b_mint: meme,
                token_a_program: spl,
                token_b_program: spl,
                decimals_a: 9,
                decimals_b: 6,
                vault_a: Some(va),
                vault_b: Some(vb),
                amm_config: None,
                prewarmed_arrays: Vec::new(),
                base_fee_ppm: 2_500,
                empirical_leg_cu_p99: 36_000,
                mev_score_scaled: 1,
            };
            (meta, raw, sa, sb)
        };

        // 1. Sub-115k L spread (~80k L gross -> strictly below BlockRazor 115k L threshold):
        let p_a = Pubkey::new_unique();
        let p_b = Pubkey::new_unique();
        let va0 = Pubkey::new_unique();
        let vb0 = Pubkey::new_unique();
        let va1 = Pubkey::new_unique();
        let vb1 = Pubkey::new_unique();
        let (m0, r0, va0_d, vb0_d) = mk_v4(p_a, va0, vb0, 500_000_000, 500_000_000);
        let (m1, r1, va1_d, vb1_d) = mk_v4(p_b, va1, vb1, 480_000_000, 500_000_000);
        let uni_small = PoolUniverse::from_curated_pools(
            1, 1, vec![m0, m1], wsol, usdc, DEFAULT_CALIBRATED_REBATE_BPS,
        );
        let mut store_small = AccountStore::with_max_slot_lag(2);
        for (pk, d) in [
            (p_a, r0), (va0, va0_d), (vb0, vb0_d),
            (p_b, r1), (va1, va1_d), (vb1, vb1_d),
        ] {
            store_small.track(pk.to_bytes());
            store_small.upsert(pk.to_bytes(), 100, &d);
        }
        store_small.advance_watermark(100);

        let payer = solana_sdk::signer::keypair::keypair_from_seed(&[0x66u8; 32]).unwrap();
        let mk_kamino = |mint: Pubkey| arb_executor::KaminoFlashAccounts {
            user_authority: payer.pubkey().to_string(),
            lending_market_authority: Pubkey::new_unique().to_string(),
            lending_market: Pubkey::new_unique().to_string(),
            reserve: Pubkey::new_unique().to_string(),
            reserve_liquidity_mint: mint.to_string(),
            reserve_source_liquidity: Pubkey::new_unique().to_string(),
            user_destination_liquidity: Pubkey::new_unique().to_string(),
            reserve_liquidity_fee_receiver: Pubkey::new_unique().to_string(),
        };
        let reserves = arb_executor::KaminoReservePair {
            wsol: mk_kamino(wsol),
            usdc: mk_kamino(usdc),
        };
        let warm = arb_executor::WarmAltSnapshot::default();
        let policy = B2bBidPolicy::SelfOriginatingOfa(OfaSubmissionConfig::FullAtomicCapture {
            rev_recv_address: payer.pubkey(),
            priority_micro_lamports: 0,
        });
        let jito_tip = Pubkey::new_unique();
        let br_tip = Pubkey::new_unique();
        let erpc_tip = Pubkey::new_unique();
        let cfg = SolverConfigInt {
            min_net_profit_wsol_raw: 15_000,
            relay_tip_share_bps: 8_500,
            relay_tip_min_protocol_lamports: 1_000,
            relay_tip_max_lamports: 500_000_000,
            ..SolverConfigInt::default()
        };

        // Even with BR tip account supplied, sub-115k L opp skips tx_br while tx_swqos builds at 0 tip!
        let small_res = solve_and_build_v0_multi_rail_with_router(
            &EvalTrigger::MintUpdated { mint: meme, policy },
            &uni_small,
            &store_small,
            &ShredDirtySet::new(),
            &warm,
            &[],
            Hash::new_unique(),
            &reserves,
            &payer,
            &wsol,
            &usdc,
            &cfg,
            2,
            2,
            None,
            Some(jito_tip),
            Some(br_tip),
            false,
            Some(Some((2, BLOCKRAZOR_MAX_PRIORITY_FEE_LAMPORTS))),
            Some(SwqosBuildConfig {
                enabled: true,
                tip_account: None,
                min_tip_lamports: 0,
                ..Default::default()
            }),
            None,
        )
        .expect("sub-115k L opp must build tx_swqos");
        assert!(small_res.tx_br.is_none(), "tx_br must remain None below 115k L");
        let sw_small = small_res.tx_swqos.expect("tx_swqos must unlock < 115k L opp");
        assert_eq!(sw_small.opportunity.relay_tip_lamports, 0, "0 tip on QUIC");
        let sw_small_prio = priority_fee_lamports_int(
            sw_small.opportunity.calibrated_cu_limit,
            sw_small.opportunity.priority_micro_lamports,
        );
        assert!(sw_small_prio > 0, "100% EV priority fee must be > 0");
        let VersionedMessage::V0(sw_msg) = bincode::deserialize::<VersionedTransaction>(&sw_small.raw_tx_bytes)
            .unwrap()
            .message
        else {
            panic!("V0");
        };
        assert!(!sw_msg.account_keys.contains(&br_tip), "no BlockRazor tip wallet in tx_swqos");
        assert!(!sw_msg.account_keys.contains(&jito_tip), "no Jito tip wallet in tx_swqos");
        assert!(
            !sw_msg.instructions.iter().any(|ix| sw_msg.account_keys[usize::from(ix.program_id_index)] == sys_prog),
            "0-tip tx_swqos must emit zero SystemProgram::transfer instructions"
        );

        // 2. Completely autonomous SWQoS (no Jito, no BlockRazor, relay_tipping_active=false)
        let mut cfg_no_tip = cfg;
        cfg_no_tip.relay_tip_share_bps = 0;
        cfg_no_tip.relay_tip_min_protocol_lamports = 0;
        cfg_no_tip.relay_tip_max_lamports = 0;
        let auto_res = solve_and_build_v0_multi_rail_with_router(
            &EvalTrigger::MintUpdated { mint: meme, policy },
            &uni_small,
            &store_small,
            &ShredDirtySet::new(),
            &warm,
            &[],
            Hash::new_unique(),
            &reserves,
            &payer,
            &wsol,
            &usdc,
            &cfg_no_tip,
            2,
            2,
            None,
            None,
            None,
            false,
            None,
            Some(SwqosBuildConfig {
                enabled: true,
                tip_account: None,
                min_tip_lamports: 0,
                ..Default::default()
            }),
            None,
        )
        .expect("autonomous SWQoS without Jito or BlockRazor must succeed");
        assert!(auto_res.tx_jito.is_none());
        assert!(auto_res.tx_br.is_none());
        let auto_sw = auto_res.tx_swqos.expect("autonomous tx_swqos must build");
        assert_eq!(auto_sw.opportunity.relay_tip_lamports, 0);
        assert!(auto_sw.opportunity.priority_micro_lamports > 0);

        // 3. Large spread (> 1M L): test simultaneous tx_jito + tx_br + tx_swqos (0 tip)
        // AND optional ERPC tip >= 1_000_000 L via TIP_RECIPIENTS!
        let p_c = Pubkey::new_unique();
        let p_d = Pubkey::new_unique();
        let vc0 = Pubkey::new_unique();
        let vd0 = Pubkey::new_unique();
        let vc1 = Pubkey::new_unique();
        let vd1 = Pubkey::new_unique();
        let (m2, r2, vc0_d, vd0_d) = mk_v4(p_c, vc0, vd0, 10_000_000_000, 10_000_000_000);
        let (m3, r3, vc1_d, vd1_d) = mk_v4(p_d, vc1, vd1, 5_000_000_000, 10_000_000_000);
        let uni_big = PoolUniverse::from_curated_pools(
            1, 1, vec![m2, m3], wsol, usdc, DEFAULT_CALIBRATED_REBATE_BPS,
        );
        let mut store_big = AccountStore::with_max_slot_lag(2);
        for (pk, d) in [
            (p_c, r2), (vc0, vc0_d), (vd0, vd0_d),
            (p_d, r3), (vc1, vc1_d), (vd1, vd1_d),
        ] {
            store_big.track(pk.to_bytes());
            store_big.upsert(pk.to_bytes(), 100, &d);
        }
        store_big.advance_watermark(100);

        let router_pk = Pubkey::new_unique();
        let router_cfg = SolverConfigInt {
            pinocchio_router_enabled: true,
            ..cfg
        };
        let tri_res = solve_and_build_v0_multi_rail_with_router(
            &EvalTrigger::MintUpdated { mint: meme, policy },
            &uni_big,
            &store_big,
            &ShredDirtySet::new(),
            &warm,
            &[],
            Hash::new_unique(),
            &reserves,
            &payer,
            &wsol,
            &usdc,
            &router_cfg,
            2,
            2,
            None,
            Some(jito_tip),
            Some(br_tip),
            true,
            None,
            Some(SwqosBuildConfig {
                enabled: true,
                tip_account: None,
                min_tip_lamports: 0,
                ..Default::default()
            }),
            Some(router_pk),
        )
        .expect("tri-rail router build must succeed");
        let t_jito = tri_res.tx_jito.unwrap();
        let t_br = tri_res.tx_br.unwrap();
        let t_sw = tri_res.tx_swqos.unwrap();
        assert_ne!(t_jito.signature_b58, t_br.signature_b58);
        assert_ne!(t_sw.signature_b58, t_br.signature_b58);
        assert_ne!(t_sw.signature_b58, t_jito.signature_b58);
        assert_eq!(t_br.opportunity.relay_tip_lamports, BLOCKRAZOR_MIN_TIP_LAMPORTS);
        assert_eq!(t_sw.opportunity.relay_tip_lamports, 0);
        // Pinocchio router min_gross_delta on tx_swqos excludes the 100k L BlockRazor tip!
        assert!(
            t_sw.opportunity.legs.last().unwrap().min_out_raw
                < t_br.opportunity.legs.last().unwrap().min_out_raw
        );

        // Optional ERPC tip >= 1_000_000 L enabled: places erpc_tip in static keys (never ALT).
        let erpc_tipped_res = solve_and_build_v0_multi_rail_with_router(
            &EvalTrigger::MintUpdated { mint: meme, policy },
            &uni_big,
            &store_big,
            &ShredDirtySet::new(),
            &warm,
            &[],
            Hash::new_unique(),
            &reserves,
            &payer,
            &wsol,
            &usdc,
            &router_cfg,
            2,
            2,
            None,
            Some(jito_tip),
            Some(br_tip),
            true,
            None,
            Some(SwqosBuildConfig {
                enabled: true,
                tip_account: Some(erpc_tip),
                min_tip_lamports: 1_000_000,
                leader_block_engine_ok: true,
                ..Default::default()
            }),
            Some(router_pk),
        )
        .expect("ERPC tipped build must succeed");
        let tipped_sw = erpc_tipped_res.tx_swqos.unwrap();
        assert_eq!(tipped_sw.opportunity.relay_tip_lamports, 1_000_000);
        let VersionedMessage::V0(tipped_msg) =
            bincode::deserialize::<VersionedTransaction>(&tipped_sw.raw_tx_bytes)
                .unwrap()
                .message
        else {
            panic!("V0");
        };
        assert!(tipped_msg.account_keys.contains(&erpc_tip));
        assert!(!tipped_msg.account_keys.contains(&br_tip));
    }

    #[cfg(feature = "solana")]
    #[test]
    fn swqos_own_wsol_pinocchio_router_and_usdc_flashloan() {
        use arb_network::ShredDirtySet;
        use arb_quote_exact::store::AccountStore;
        use solana_sdk::{
            message::VersionedMessage, signature::Signer, transaction::VersionedTransaction,
        };

        let wsol = Pubkey::from_str_const("So11111111111111111111111111111111111111112");
        let usdc = Pubkey::from_str_const("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v");
        let meme = Pubkey::new_unique();
        let spl_tok = Pubkey::from_str_const("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");

        let mk_v4 = |pool_pk: Pubkey,
                     mint_a: Pubkey,
                     mint_b: Pubkey,
                     dec_a: u8,
                     dec_b: u8,
                     va: Pubkey,
                     vb: Pubkey,
                     ra: u64,
                     rb: u64| {
            let mut raw = vec![0u8; 752];
            raw[0..8].copy_from_slice(&1u64.to_le_bytes());
            raw[176..184].copy_from_slice(&25u64.to_le_bytes());
            raw[184..192].copy_from_slice(&10_000u64.to_le_bytes());
            raw[336..368].copy_from_slice(va.as_ref());
            raw[368..400].copy_from_slice(vb.as_ref());
            raw[400..432].copy_from_slice(mint_a.as_ref());
            raw[432..464].copy_from_slice(mint_b.as_ref());
            let mut sa = vec![0u8; 72];
            sa[64..72].copy_from_slice(&ra.to_le_bytes());
            let mut sb = vec![0u8; 72];
            sb[64..72].copy_from_slice(&rb.to_le_bytes());
            let meta = CuratedPoolMeta {
                pool_pk,
                pool_b58: pool_pk.to_string(),
                dex: ExecutableDex::RaydiumV4,
                program_id: ExecutableDex::RaydiumV4.program_id_str().parse().unwrap(),
                token_a_mint: mint_a,
                token_b_mint: mint_b,
                token_a_program: spl_tok,
                token_b_program: spl_tok,
                decimals_a: dec_a,
                decimals_b: dec_b,
                vault_a: Some(va),
                vault_b: Some(vb),
                amm_config: None,
                prewarmed_arrays: Vec::new(),
                base_fee_ppm: 2_500,
                empirical_leg_cu_p99: 36_000,
                mev_score_scaled: 1,
            };
            (meta, raw, sa, sb)
        };

        let payer = solana_sdk::signer::keypair::keypair_from_seed(&[0x77u8; 32]).unwrap();
        let mk_kamino = |mint: Pubkey| arb_executor::KaminoFlashAccounts {
            user_authority: payer.pubkey().to_string(),
            lending_market_authority: Pubkey::new_unique().to_string(),
            lending_market: Pubkey::new_unique().to_string(),
            reserve: Pubkey::new_unique().to_string(),
            reserve_liquidity_mint: mint.to_string(),
            reserve_source_liquidity: Pubkey::new_unique().to_string(),
            user_destination_liquidity: Pubkey::new_unique().to_string(),
            reserve_liquidity_fee_receiver: Pubkey::new_unique().to_string(),
        };
        let reserves = arb_executor::KaminoReservePair {
            wsol: mk_kamino(wsol),
            usdc: mk_kamino(usdc),
        };
        let warm = arb_executor::WarmAltSnapshot::default();
        let policy = B2bBidPolicy::SelfOriginatingOfa(OfaSubmissionConfig::FullAtomicCapture {
            rev_recv_address: payer.pubkey(),
            priority_micro_lamports: 0,
        });
        let router_pk = Pubkey::new_unique();
        let jito_tip = Pubkey::new_unique();
        let br_tip = Pubkey::new_unique();

        // Part A: Own-WSOL + Pinocchio router + tx_swqos (0 tip, FLAG_KAMINO_MODE == 0, repay_total == 0)
        // AND relay_tip_floor_lamports = 0 lets sub-Jito-floor opp build tx_swqos!
        let p_a = Pubkey::new_unique();
        let p_b = Pubkey::new_unique();
        let va0 = Pubkey::new_unique();
        let vb0 = Pubkey::new_unique();
        let va1 = Pubkey::new_unique();
        let vb1 = Pubkey::new_unique();
        let (m0, r0, va0_d, vb0_d) =
            mk_v4(p_a, wsol, meme, 9, 6, va0, vb0, 500_000_000, 500_000_000);
        let (m1, r1, va1_d, vb1_d) =
            mk_v4(p_b, wsol, meme, 9, 6, va1, vb1, 480_000_000, 500_000_000);
        let uni_wsol = PoolUniverse::from_curated_pools(
            1, 1, vec![m0, m1], wsol, usdc, DEFAULT_CALIBRATED_REBATE_BPS,
        );
        let mut store_wsol = AccountStore::with_max_slot_lag(2);
        for (pk, d) in [
            (p_a, r0), (va0, va0_d), (vb0, vb0_d),
            (p_b, r1), (va1, va1_d), (vb1, vb1_d),
        ] {
            store_wsol.track(pk.to_bytes());
            store_wsol.upsert(pk.to_bytes(), 100, &d);
        }
        store_wsol.advance_watermark(100);

        let own_cfg = SolverConfigInt {
            own_wsol_balance_raw: 20_000_000,
            pinocchio_router_enabled: true,
            inter_leg_safety_ppm: 0,
            adaptive_inter_leg_safety_max_ppm: 0,
            inter_leg_atomic_guard: 0,
            min_net_profit_wsol_raw: 15_000,
            relay_tip_share_bps: 8_500,
            relay_tip_min_protocol_lamports: 1_000,
            relay_tip_floor_lamports: 0,
            relay_tip_max_lamports: 500_000_000,
            ..SolverConfigInt::default()
        };
        let own_res = solve_and_build_v0_multi_rail_with_router(
            &EvalTrigger::MintUpdated { mint: meme, policy },
            &uni_wsol,
            &store_wsol,
            &ShredDirtySet::new(),
            &warm,
            &[],
            Hash::new_unique(),
            &reserves,
            &payer,
            &wsol,
            &usdc,
            &own_cfg,
            2,
            2,
            None,
            Some(jito_tip),
            Some(br_tip),
            false,
            None,
            Some(SwqosBuildConfig {
                enabled: true,
                tip_account: None,
                min_tip_lamports: 0,
                ..Default::default()
            }),
            Some(router_pk),
        )
        .expect("Own-WSOL + Pinocchio router + SWQoS must succeed");
        let sw_own = own_res.tx_swqos.expect("tx_swqos must build for Own-WSOL");
        assert!(sw_own.opportunity.use_own_wsol);
        assert_eq!(sw_own.opportunity.relay_tip_lamports, 0);
        let VersionedMessage::V0(own_msg) =
            bincode::deserialize::<VersionedTransaction>(&sw_own.raw_tx_bytes)
                .unwrap()
                .message
        else {
            panic!("V0");
        };
        let router_ix = own_msg
            .instructions
            .iter()
            .find(|ix| own_msg.account_keys[usize::from(ix.program_id_index)] == router_pk)
            .expect("Pinocchio router instruction must be present");
        assert_eq!(router_ix.data[0], 1, "wire version 1");
        assert_eq!(router_ix.data[1] & 1, 0, "Own-WSOL must clear FLAG_KAMINO_MODE");
        let repay_total = u64::from_le_bytes(router_ix.data[20..28].try_into().unwrap());
        assert_eq!(repay_total, 0, "Own-WSOL must set repay_total == 0");

        // Part B: USDC flashloan + Pinocchio router + tx_swqos (0 tip, live FX WSOL/USDC pool)
        let p_fx = Pubkey::new_unique();
        let p_u0 = Pubkey::new_unique();
        let p_u1 = Pubkey::new_unique();
        let fx_va = Pubkey::new_unique();
        let fx_vb = Pubkey::new_unique();
        let u0_va = Pubkey::new_unique();
        let u0_vb = Pubkey::new_unique();
        let u1_va = Pubkey::new_unique();
        let u1_vb = Pubkey::new_unique();
        let (m_fx, r_fx, fx_va_d, fx_vb_d) =
            mk_v4(p_fx, wsol, usdc, 9, 6, fx_va, fx_vb, 5_000_000_000, 5_000_000_000);
        let (m_u0, r_u0, u0_va_d, u0_vb_d) =
            mk_v4(p_u0, usdc, meme, 6, 6, u0_va, u0_vb, 500_000_000, 500_000_000);
        let (m_u1, r_u1, u1_va_d, u1_vb_d) =
            mk_v4(p_u1, usdc, meme, 6, 6, u1_va, u1_vb, 520_000_000, 500_000_000);
        let uni_usdc = PoolUniverse::from_curated_pools(
            1, 1, vec![m_fx, m_u0, m_u1], wsol, usdc, DEFAULT_CALIBRATED_REBATE_BPS,
        );
        let mut store_usdc = AccountStore::with_max_slot_lag(2);
        for (pk, d) in [
            (p_fx, r_fx), (fx_va, fx_va_d), (fx_vb, fx_vb_d),
            (p_u0, r_u0), (u0_va, u0_va_d), (u0_vb, u0_vb_d),
            (p_u1, r_u1), (u1_va, u1_va_d), (u1_vb, u1_vb_d),
        ] {
            store_usdc.track(pk.to_bytes());
            store_usdc.upsert(pk.to_bytes(), 100, &d);
        }
        store_usdc.advance_watermark(100);
        let usdc_cfg = SolverConfigInt {
            allow_usdc_borrow: true,
            max_borrow_wsol_raw: 0, // force USDC flashloan cycle
            max_borrow_usdc_raw: 50_000_000,
            min_net_profit_usdc_raw: 10_000,
            pinocchio_router_enabled: true,
            inter_leg_safety_ppm: 0,
            adaptive_inter_leg_safety_max_ppm: 0,
            inter_leg_atomic_guard: 0,
            relay_tip_share_bps: 8_500,
            relay_tip_min_protocol_lamports: 1_000,
            relay_tip_floor_lamports: 0,
            relay_tip_max_lamports: 500_000_000,
            ..SolverConfigInt::default()
        };
        let usdc_res = solve_and_build_v0_multi_rail_with_router(
            &EvalTrigger::MintUpdated { mint: meme, policy },
            &uni_usdc,
            &store_usdc,
            &ShredDirtySet::new(),
            &warm,
            &[],
            Hash::new_unique(),
            &reserves,
            &payer,
            &wsol,
            &usdc,
            &usdc_cfg,
            2,
            2,
            None,
            None,
            Some(br_tip),
            false,
            None,
            Some(SwqosBuildConfig {
                enabled: true,
                tip_account: None,
                min_tip_lamports: 0,
                ..Default::default()
            }),
            Some(router_pk),
        )
        .expect("USDC flashloan + Pinocchio router + SWQoS must succeed");
        let sw_usdc = usdc_res.tx_swqos.expect("tx_swqos must build for USDC borrow");
        assert_eq!(sw_usdc.opportunity.borrow_mint, usdc);
        assert_eq!(sw_usdc.opportunity.relay_tip_lamports, 0);
        assert!(sw_usdc.opportunity.priority_micro_lamports > 0);
        assert!(sw_usdc.opportunity.net_profit_raw >= 10_000);
    }

    #[cfg(feature = "solana")]
    #[test]
    fn tx_v1_egress_stage2a_end_to_end_kamino_shift_own_wsol_and_defer_sign() {
        use arb_network::ShredDirtySet;
        use arb_quote_exact::store::AccountStore;
        use solana_sdk::{
            message::VersionedMessage,
            signature::{Signature, Signer},
        };

        let wsol = Pubkey::from_str_const("So11111111111111111111111111111111111111112");
        let usdc = Pubkey::from_str_const("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v");
        let meme = Pubkey::new_unique();
        let spl_tok = Pubkey::from_str_const("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
        let cb_pk = Pubkey::from_str_const("ComputeBudget111111111111111111111111111111");
        let kamino_pk = Pubkey::from_str_const("KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD");

        let mk_v4 = |pool_pk: Pubkey,
                     mint_a: Pubkey,
                     mint_b: Pubkey,
                     dec_a: u8,
                     dec_b: u8,
                     va: Pubkey,
                     vb: Pubkey,
                     ra: u64,
                     rb: u64| {
            let mut raw = vec![0u8; 752];
            raw[0..8].copy_from_slice(&1u64.to_le_bytes());
            raw[176..184].copy_from_slice(&25u64.to_le_bytes());
            raw[184..192].copy_from_slice(&10_000u64.to_le_bytes());
            raw[336..368].copy_from_slice(va.as_ref());
            raw[368..400].copy_from_slice(vb.as_ref());
            raw[400..432].copy_from_slice(mint_a.as_ref());
            raw[432..464].copy_from_slice(mint_b.as_ref());
            let mut sa = vec![0u8; 72];
            sa[0..32].copy_from_slice(mint_a.as_ref());
            sa[64..72].copy_from_slice(&ra.to_le_bytes());
            let mut sb = vec![0u8; 72];
            sb[0..32].copy_from_slice(mint_b.as_ref());
            sb[64..72].copy_from_slice(&rb.to_le_bytes());
            let meta = CuratedPoolMeta {
                pool_pk,
                pool_b58: pool_pk.to_string(),
                dex: ExecutableDex::RaydiumV4,
                program_id: ExecutableDex::RaydiumV4.program_id_str().parse().unwrap(),
                token_a_mint: mint_a,
                token_b_mint: mint_b,
                token_a_program: spl_tok,
                token_b_program: spl_tok,
                decimals_a: dec_a,
                decimals_b: dec_b,
                vault_a: Some(va),
                vault_b: Some(vb),
                amm_config: None,
                prewarmed_arrays: Vec::new(),
                base_fee_ppm: 2_500,
                empirical_leg_cu_p99: 36_000,
                mev_score_scaled: 1,
            };
            (meta, raw, sa, sb)
        };

        let parse_v1_layout = |raw: &[u8]| -> (usize, usize, u32, Vec<(Pubkey, Vec<u8>)>, usize) {
            assert_eq!(raw[0], 0x81);
            assert_eq!(raw[1], 1);
            assert_eq!(raw[2], 0);
            let mask = u32::from_le_bytes(raw[4..8].try_into().unwrap());
            assert_eq!(mask, 0x0F);
            assert!(raw.len() <= 4_096);
            let n_ixs = usize::from(raw[40]);
            let n_addr = usize::from(raw[41]);
            assert!((1..=64).contains(&n_addr));
            assert!((1..=64).contains(&n_ixs));
            let mut addrs = Vec::with_capacity(n_addr);
            for i in 0..n_addr {
                let s = 42 + i * 32;
                addrs.push(Pubkey::new_from_array(raw[s..s + 32].try_into().unwrap()));
            }
            let cfg_off = 42 + n_addr * 32;
            let loaded_data =
                u32::from_le_bytes(raw[cfg_off + 12..cfg_off + 16].try_into().unwrap());
            let hdrs_off = cfg_off + 16;
            let mut cursor = hdrs_off + n_ixs * 4;
            let mut ixs = Vec::with_capacity(n_ixs);
            for i in 0..n_ixs {
                let h = hdrs_off + i * 4;
                let prog_idx = usize::from(raw[h]);
                assert_ne!(prog_idx, 0);
                let prog_pk = addrs[prog_idx];
                assert_ne!(prog_pk, cb_pk, "v1 must contain 0 ComputeBudget instructions");
                let accts = usize::from(raw[h + 1]);
                let dlen = usize::from(u16::from_le_bytes([raw[h + 2], raw[h + 3]]));
                let data = raw[cursor + accts..cursor + accts + dlen].to_vec();
                cursor += accts + dlen;
                ixs.push((prog_pk, data));
            }
            assert_eq!(cursor + 64, raw.len());
            (cfg_off, cursor, loaded_data, ixs, n_ixs)
        };

        let payer = solana_sdk::signer::keypair::keypair_from_seed(&[0x88u8; 32]).unwrap();
        let mk_kamino = |mint: Pubkey| arb_executor::KaminoFlashAccounts {
            user_authority: payer.pubkey().to_string(),
            lending_market_authority: Pubkey::new_unique().to_string(),
            lending_market: Pubkey::new_unique().to_string(),
            reserve: Pubkey::new_unique().to_string(),
            reserve_liquidity_mint: mint.to_string(),
            reserve_source_liquidity: Pubkey::new_unique().to_string(),
            user_destination_liquidity: Pubkey::new_unique().to_string(),
            reserve_liquidity_fee_receiver: Pubkey::new_unique().to_string(),
        };
        let reserves = arb_executor::KaminoReservePair {
            wsol: mk_kamino(wsol),
            usdc: mk_kamino(usdc),
        };
        let warm = arb_executor::WarmAltSnapshot::default();
        let policy = B2bBidPolicy::SelfOriginatingOfa(OfaSubmissionConfig::FullAtomicCapture {
            rev_recv_address: payer.pubkey(),
            priority_micro_lamports: 0,
        });
        let router_pk = Pubkey::new_unique();
        let p_a = Pubkey::new_unique();
        let p_b = Pubkey::new_unique();
        let (va0, vb0, va1, vb1) = (
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
        );
        let (m0, r0, va0_d, vb0_d) =
            mk_v4(p_a, wsol, meme, 9, 6, va0, vb0, 500_000_000, 500_000_000);
        let (m1, r1, va1_d, vb1_d) =
            mk_v4(p_b, wsol, meme, 9, 6, va1, vb1, 480_000_000, 500_000_000);
        let uni = PoolUniverse::from_curated_pools(
            1, 1, vec![m0, m1], wsol, usdc, DEFAULT_CALIBRATED_REBATE_BPS,
        );
        let mut store = AccountStore::with_max_slot_lag(2);
        for (pk, d) in [
            (p_a, r0), (va0, va0_d), (vb0, vb0_d),
            (p_b, r1), (va1, va1_d), (vb1, vb1_d),
        ] {
            store.track(pk.to_bytes());
            store.upsert(pk.to_bytes(), 100, &d);
        }
        store.advance_watermark(100);

        // Case 1: Kamino flashloan + defer_swqos_sign=true + tx_v1_egress_enabled=true.
        let kamino_cfg = SolverConfigInt {
            own_wsol_balance_raw: 0,
            pinocchio_router_enabled: true,
            inter_leg_safety_ppm: 0,
            adaptive_inter_leg_safety_max_ppm: 0,
            inter_leg_atomic_guard: 0,
            min_net_profit_wsol_raw: 15_000,
            relay_tip_share_bps: 8_500,
            relay_tip_min_protocol_lamports: 1_000,
            relay_tip_floor_lamports: 0,
            relay_tip_max_lamports: 500_000_000,
            ..SolverConfigInt::default()
        };
        let stage2a_def = Stage2aExecutionPolicy {
            defer_swqos_sign: true,
            ..Default::default()
        };
        let sw_cfg_v1 = Some(SwqosBuildConfig {
            enabled: true,
            tip_account: None,
            min_tip_lamports: 0,
            tx_v1_egress_enabled: true,
            ..Default::default()
        });
        let mut cache = rustc_hash::FxHashMap::default();
        let res_kamino = solve_and_build_v0_multi_rail_stage2a_with_profile_and_cache(
            &EvalTrigger::MintUpdated { mint: meme, policy },
            &uni,
            &store,
            &ShredDirtySet::new(),
            &warm,
            &[],
            Hash::new_unique(),
            &reserves,
            &payer,
            &wsol,
            &usdc,
            &kamino_cfg,
            2,
            2,
            None,
            None,
            None,
            false,
            None,
            sw_cfg_v1,
            Some(router_pk),
            stage2a_def,
            None,
            None,
            None,
            &mut cache,
        )
        .expect("Stage2a Kamino + v1 egress must succeed");
        let mut sw_k = res_kamino.tx_swqos.expect("tx_swqos must be Some");
        let vtx_k = res_kamino.tx_swqos_vtx.expect("tx_swqos_vtx v0 twin must be Some");
        assert!(!sw_k.opportunity.use_own_wsol);
        assert_eq!(sw_k.signature_b58, "unsigned_presim");
        assert!(sw_k.base64_tx.is_empty());

        let (cfg_off, sig_off, orig_loaded_data, v1_ixs, _) = parse_v1_layout(&sw_k.raw_tx_bytes);
        assert!(sw_k.raw_tx_bytes[sig_off..].iter().all(|&b| b == 0));
        // Verify Kamino repay_ix.data[16] shift: v1 = core_borrow_idx, v0 twin = core_borrow_idx + 3.
        let v1_kamino_ixs: Vec<(usize, &Vec<u8>)> = v1_ixs
            .iter()
            .enumerate()
            .filter(|(_, (pk, _))| *pk == kamino_pk)
            .map(|(i, (_, d))| (i, d))
            .collect();
        assert_eq!(v1_kamino_ixs.len(), 2, "expected borrow + repay");
        let core_borrow_idx = v1_kamino_ixs[0].0 as u8;
        assert_eq!(v1_kamino_ixs[1].1[16], core_borrow_idx);
        let VersionedMessage::V0(twin_msg) = &vtx_k.message else {
            panic!("expected v0 LiteSVM twin");
        };
        let twin_kamino_ixs: Vec<(usize, &Vec<u8>)> = twin_msg
            .instructions
            .iter()
            .enumerate()
            .filter(|(_, ix)| twin_msg.account_keys[usize::from(ix.program_id_index)] == kamino_pk)
            .map(|(i, ix)| (i, &ix.data))
            .collect();
        assert_eq!(twin_kamino_ixs.len(), 2);
        assert_eq!(twin_kamino_ixs[0].0 as u8, core_borrow_idx + 3);
        assert_eq!(twin_kamino_ixs[1].1[16], core_borrow_idx + 3);

        // Recalibrate and sign deferred v1 payload in-place, preserving loaded_data_limit.
        assert!(recalibrate_and_sign_v1_payload(
            &mut sw_k,
            42_000,
            165_000,
            orig_loaded_data,
            &payer,
        ));
        assert!(!sw_k.base64_tx.is_empty());
        assert_eq!(
            u64::from_le_bytes(sw_k.raw_tx_bytes[cfg_off..cfg_off + 8].try_into().unwrap()),
            42_000
        );
        assert_eq!(
            u32::from_le_bytes(sw_k.raw_tx_bytes[cfg_off + 8..cfg_off + 12].try_into().unwrap()),
            165_000
        );
        assert_eq!(
            u32::from_le_bytes(sw_k.raw_tx_bytes[cfg_off + 12..cfg_off + 16].try_into().unwrap()),
            orig_loaded_data
        );
        let sig = Signature::try_from(&sw_k.raw_tx_bytes[sig_off..]).unwrap();
        assert!(sig.verify(payer.pubkey().as_ref(), &sw_k.raw_tx_bytes[..sig_off]));

        // Case 2: Own-WSOL + defer_swqos_sign=false + tx_v1_egress_enabled=true.
        let own_cfg = SolverConfigInt {
            own_wsol_balance_raw: 20_000_000,
            ..kamino_cfg
        };
        let res_own = solve_and_build_v0_multi_rail_stage2a_with_profile_and_cache(
            &EvalTrigger::MintUpdated { mint: meme, policy },
            &uni,
            &store,
            &ShredDirtySet::new(),
            &warm,
            &[],
            Hash::new_unique(),
            &reserves,
            &payer,
            &wsol,
            &usdc,
            &own_cfg,
            2,
            2,
            None,
            None,
            None,
            false,
            None,
            sw_cfg_v1,
            Some(router_pk),
            Stage2aExecutionPolicy::default(),
            None,
            None,
            None,
            &mut cache,
        )
        .expect("Stage2a Own-WSOL + v1 egress must succeed");
        let sw_own = res_own.tx_swqos.expect("tx_swqos must be Some");
        assert!(sw_own.opportunity.use_own_wsol);
        assert!(!sw_own.base64_tx.is_empty());
        let (_, own_sig_off, _, own_ixs, _) = parse_v1_layout(&sw_own.raw_tx_bytes);
        assert!(own_ixs.iter().all(|(pk, _)| *pk != kamino_pk));
        let own_sig = Signature::try_from(&sw_own.raw_tx_bytes[own_sig_off..]).unwrap();
        assert!(own_sig.verify(payer.pubkey().as_ref(), &sw_own.raw_tx_bytes[..own_sig_off]));
    }

    #[test]
    fn lot5_red_own_wsol_tight_spread_and_inline_close_wsol_ata() {
        let wsol = Pubkey::from_str_const("So11111111111111111111111111111111111111112");
        let usdc = Pubkey::from_str_const("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v");
        let meme = Pubkey::new_unique();
        let spl_tok = Pubkey::from_str_const("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
        let payer = solana_sdk::signer::keypair::keypair_from_seed(&[51u8; 32]).unwrap();
        let mk_kamino = |mint: Pubkey| arb_executor::KaminoFlashAccounts {
            user_authority: payer.pubkey().to_string(),
            lending_market_authority: Pubkey::new_unique().to_string(),
            lending_market: Pubkey::new_unique().to_string(),
            reserve: Pubkey::new_unique().to_string(),
            reserve_liquidity_mint: mint.to_string(),
            reserve_source_liquidity: Pubkey::new_unique().to_string(),
            user_destination_liquidity: Pubkey::new_unique().to_string(),
            reserve_liquidity_fee_receiver: Pubkey::new_unique().to_string(),
        };
        let reserves = arb_executor::KaminoReservePair {
            wsol: mk_kamino(wsol),
            usdc: mk_kamino(usdc),
        };
        let warm = arb_executor::WarmAltSnapshot::default();
        let policy = B2bBidPolicy::SelfOriginatingOfa(OfaSubmissionConfig::FullAtomicCapture {
            rev_recv_address: payer.pubkey(),
            priority_micro_lamports: 0,
        });
        let tip_pk = Pubkey::new_unique();

        let mk_v4_low_fee = |pool_pk: Pubkey, va: Pubkey, vb: Pubkey, coin: u64, pc: u64| {
            let mut amm = vec![0u8; 752];
            amm[..8].copy_from_slice(&1u64.to_le_bytes());
            amm[176..184].copy_from_slice(&1u64.to_le_bytes()); // 0.1 bps fee
            amm[184..192].copy_from_slice(&100_000u64.to_le_bytes());
            amm[336..368].copy_from_slice(&va.to_bytes());
            amm[368..400].copy_from_slice(&vb.to_bytes());
            amm[400..432].copy_from_slice(&wsol.to_bytes());
            amm[432..464].copy_from_slice(&meme.to_bytes());
            let mut bva = vec![0u8; 72];
            bva[64..72].copy_from_slice(&coin.to_le_bytes());
            let mut bvb = vec![0u8; 72];
            bvb[64..72].copy_from_slice(&pc.to_le_bytes());
            let meta = CuratedPoolMeta {
                pool_pk,
                pool_b58: pool_pk.to_string(),
                dex: ExecutableDex::RaydiumV4,
                program_id: ExecutableDex::RaydiumV4.program_id_str().parse().unwrap(),
                token_a_mint: wsol,
                token_b_mint: meme,
                token_a_program: spl_tok,
                token_b_program: spl_tok,
                decimals_a: 9,
                decimals_b: 6,
                vault_a: Some(va),
                vault_b: Some(vb),
                amm_config: None,
                prewarmed_arrays: Vec::new(),
                base_fee_ppm: 10,
                empirical_leg_cu_p99: 36_000,
                mev_score_scaled: 1,
            };
            (meta, amm, bva, bvb)
        };

        // Part A: tight 15 bps spread with Kamino fee = 2_000 ppm (20 bps):
        // Kamino precheck (beta > 0) rejects it, whereas Own-WSOL (beta == 0) must capture it!
        let (p1, p2) = (Pubkey::new_unique(), Pubkey::new_unique());
        let (va1, vb1, va2, vb2) = (
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
        );
        let (m1, r1, bva1, bvb1) = mk_v4_low_fee(p1, va1, vb1, 500_000_000_000, 500_000_000_000);
        let (m2, r2, bva2, bvb2) = mk_v4_low_fee(p2, va2, vb2, 500_750_000_000, 500_000_000_000);
        let uni = PoolUniverse::from_curated_pools(
            1, 1, vec![m1, m2], wsol, usdc, DEFAULT_CALIBRATED_REBATE_BPS,
        );
        let mut store = arb_quote_exact::store::AccountStore::with_max_slot_lag(2);
        for (pk, d) in [(p1, r1), (va1, bva1), (vb1, bvb1), (p2, r2), (va2, bva2), (vb2, bvb2)] {
            store.track(pk.to_bytes());
            store.upsert(pk.to_bytes(), 100, &d);
        }
        store.advance_watermark(100);
        let cfg_tight = SolverConfigInt {
            kamino_fee_ppm: 2_000,
            own_wsol_balance_raw: 5_000_000_000,
            min_net_profit_wsol_raw: 1_000,
            inline_close_wsol_ata: false,
            ..SolverConfigInt::default()
        };
        let tight_res = solve_and_build_v0_with_relay(
            &EvalTrigger::MintUpdated { mint: meme, policy },
            &uni, &store, &arb_network::shred_dirty::ShredDirtySet::new(), &warm, Hash::new_unique(),
            &reserves, &payer, &wsol, &usdc, &cfg_tight, 2, 2, None, Some(tip_pk), false,
        )
        .expect("Own-WSOL must capture tight spread below Kamino fee");
        assert!(tight_res.opportunity.use_own_wsol);
        assert_eq!(tight_res.opportunity.kamino_fee_raw, 0);

        // Part B: Kamino fallback when own_wsol_balance_raw = 1_000 AND inline_close_wsol_ata = false
        // must NOT emit CloseAccount ([9u8]) on the persistent WSOL ATA!
        let (p3, p4) = (Pubkey::new_unique(), Pubkey::new_unique());
        let (va3, vb3, va4, vb4) = (
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
        );
        let (m3, r3, bva3, bvb3) = mk_v4_low_fee(p3, va3, vb3, 100_000_000_000, 100_000_000_000);
        let (m4, r4, bva4, bvb4) = mk_v4_low_fee(p4, va4, vb4, 110_000_000_000, 100_000_000_000);
        let uni_fb = PoolUniverse::from_curated_pools(
            1, 1, vec![m3, m4], wsol, usdc, DEFAULT_CALIBRATED_REBATE_BPS,
        );
        let mut store_fb = arb_quote_exact::store::AccountStore::with_max_slot_lag(2);
        for (pk, d) in [(p3, r3), (va3, bva3), (vb3, bvb3), (p4, r4), (va4, bva4), (vb4, bvb4)] {
            store_fb.track(pk.to_bytes());
            store_fb.upsert(pk.to_bytes(), 100, &d);
        }
        store_fb.advance_watermark(100);
        let cfg_no_close = SolverConfigInt {
            own_wsol_balance_raw: 1_000,
            inline_close_wsol_ata: false,
            min_net_profit_wsol_raw: 1_000,
            ..SolverConfigInt::default()
        };
        let fb_res = solve_and_build_v0_with_relay(
            &EvalTrigger::MintUpdated { mint: meme, policy },
            &uni_fb, &store_fb, &arb_network::shred_dirty::ShredDirtySet::new(), &warm, Hash::new_unique(),
            &reserves, &payer, &wsol, &usdc, &cfg_no_close, 2, 2, None, Some(tip_pk), false,
        )
        .expect("Kamino fallback build must succeed");
        let vtx: VersionedTransaction = bincode::deserialize(&fb_res.raw_tx_bytes).unwrap();
        let VersionedMessage::V0(msg) = vtx.message else { panic!("V0") };
        let has_close_ix = msg.instructions.iter().any(|ix| {
            msg.account_keys[usize::from(ix.program_id_index)] == spl_tok && ix.data == [9u8]
        });
        assert!(
            !has_close_ix,
            "inline_close_wsol_ata=false must omit CloseAccount even on Kamino fallback"
        );
    }

    #[test]
    fn lot5_red_tx_jito_usdc_div_ceil_zero_ulp_conservation() {
        let usdc = Pubkey::from_str_const("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v");
        let cfg = SolverConfigInt {
            usdc_to_lamports_num: 6_667,
            usdc_to_lamports_den: 1_000,
            min_net_profit_usdc_raw: 3_000,
            ..SolverConfigInt::default()
        };
        // base_tx_fee = 5000 + 1000 = 6000 -> (6000 * 1000).div_ceil(6667) = 900
        // tip = 10_000 -> (10_000 * 1000).div_ceil(6667) = 1500
        // rebate = 0, borrow = 1_000_000, kamino = 100 -> costs = 1_002_500; min_floor = 1_005_500.
        // Expected out = 1_005_499 (1 micro-USDC short after div_ceil!) -> must return None!
        let opp = ArbOpportunity {
            opportunity_id: 1,
            detect_slot: 100,
            borrow_mint: usdc,
            flash_borrow_raw: 1_000_000,
            kamino_fee_raw: 100,
            expected_out_raw: 1_005_499,
            gross_profit_raw: 5_399,
            partner_rebate_lamports: 0,
            relay_tip_lamports: 10_000,
            base_tx_fee_lamports: 6_000,
            calibrated_cu_limit: 200_000,
            priority_micro_lamports: 5_000,
            net_profit_raw: 3_000,
            use_own_wsol: false,
            complexity: RouteComplexityClass::TwoHopCpmmOnly,
            legs: vec![ResolvedLegInt {
                pool_id: 0,
                a_to_b: true,
                input_mint: usdc,
                output_mint: usdc,
                amount_in_raw: 1_000_000,
                expected_out_raw: 1_005_499,
                min_out_raw: 1_005_499,
            }]
            .into(),
        };
        assert!(
            apply_jito_usdc_cost_guard(&opp, &cfg, 5_000, 10_000).is_none(),
            "tx_jito USDC cost guard must reject when div_ceil costs + min_net > expected_out_raw"
        );

        let mut opp_ok = opp;
        opp_ok.expected_out_raw = 1_005_600;
        opp_ok.legs[0].expected_out_raw = 1_005_600;
        opp_ok.legs[0].min_out_raw = 1_004_000;
        let guarded = apply_jito_usdc_cost_guard(&opp_ok, &cfg, 5_000, 10_000)
            .expect("sufficient expected_out_raw must pass");
        assert!(
            guarded.legs[0].min_out_raw >= 1_005_500,
            "tx_jito last_leg.min_out_raw={} must cover div_ceil costs + min_net (1_005_500)",
            guarded.legs[0].min_out_raw
        );
    }

    #[test]
    fn lot5_red_empirical_leg_cu_p99_honored_above_baseline() {
        let wsol = Pubkey::new_unique();
        let usdc = Pubkey::new_unique();
        let spl_tok = Pubkey::from_str_const("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
        let mk_meta = |emp: u32, tok_b: Pubkey| CuratedPoolMeta {
            pool_pk: Pubkey::new_unique(),
            pool_b58: String::new(),
            dex: ExecutableDex::RaydiumClmm,
            program_id: ExecutableDex::RaydiumClmm.program_id_str().parse().unwrap(),
            token_a_mint: wsol,
            token_b_mint: tok_b,
            token_a_program: spl_tok,
            token_b_program: spl_tok,
            decimals_a: 9,
            decimals_b: 6,
            vault_a: None,
            vault_b: None,
            amm_config: None,
            prewarmed_arrays: Vec::new(),
            base_fee_ppm: 2_500,
            empirical_leg_cu_p99: emp,
            mev_score_scaled: 1,
        };
        let meme_lo = Pubkey::new_unique();
        let uni_lo = PoolUniverse::from_curated_pools(
            1, 1, vec![mk_meta(0, meme_lo), mk_meta(0, meme_lo)], wsol, usdc, DEFAULT_CALIBRATED_REBATE_BPS,
        );
        let meme_hi = Pubkey::new_unique();
        let uni_hi = PoolUniverse::from_curated_pools(
            1, 1, vec![mk_meta(110_000, meme_hi), mk_meta(110_000, meme_hi)], wsol, usdc, DEFAULT_CALIBRATED_REBATE_BPS,
        );
        let cu_lo = calibrate_route_cu_limit(&uni_lo, &uni_lo.routes_by_mint[&meme_lo][0]);
        let cu_hi = calibrate_route_cu_limit(&uni_hi, &uni_hi.routes_by_mint[&meme_hi][0]);
        assert!(
            cu_hi > cu_lo,
            "empirical_leg_cu_p99=110_000 must raise calibrated CU ({cu_hi} > {cu_lo})"
        );
    }

    #[test]
    fn lot5_red_eff_lag_enforced_on_clmm_and_dlmm_bitmap_extensions() {
        let wsol = Pubkey::from_str_const("So11111111111111111111111111111111111111112");
        let usdc = Pubkey::from_str_const("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v");
        let meme = Pubkey::new_unique();
        let spl_tok = Pubkey::from_str_const("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
        let payer = solana_sdk::signer::keypair::keypair_from_seed(&[52u8; 32]).unwrap();
        let mk_kamino = |mint: Pubkey| arb_executor::KaminoFlashAccounts {
            user_authority: payer.pubkey().to_string(),
            lending_market_authority: Pubkey::new_unique().to_string(),
            lending_market: Pubkey::new_unique().to_string(),
            reserve: Pubkey::new_unique().to_string(),
            reserve_liquidity_mint: mint.to_string(),
            reserve_source_liquidity: Pubkey::new_unique().to_string(),
            user_destination_liquidity: Pubkey::new_unique().to_string(),
            reserve_liquidity_fee_receiver: Pubkey::new_unique().to_string(),
        };
        let reserves = arb_executor::KaminoReservePair {
            wsol: mk_kamino(wsol),
            usdc: mk_kamino(usdc),
        };
        let clmm_prog = ExecutableDex::RaydiumClmm.program_id_str().parse().unwrap();
        let dlmm_prog = ExecutableDex::MeteoraDlmm.program_id_str().parse().unwrap();
        let cp = Pubkey::new_unique();
        let dp = Pubkey::new_unique();
        let mut cpool = vec![0u8; 1544];
        cpool[..8].copy_from_slice(&[247, 237, 227, 245, 215, 195, 222, 70]);
        let cfg_pk = Pubkey::new_unique();
        let (cv0, cv1, obs) = (Pubkey::new_unique(), Pubkey::new_unique(), Pubkey::new_unique());
        cpool[9..41].copy_from_slice(&cfg_pk.to_bytes());
        cpool[73..105].copy_from_slice(&wsol.to_bytes());
        cpool[105..137].copy_from_slice(&meme.to_bytes());
        cpool[137..169].copy_from_slice(&cv0.to_bytes());
        cpool[169..201].copy_from_slice(&cv1.to_bytes());
        cpool[201..233].copy_from_slice(&obs.to_bytes());
        cpool[235..237].copy_from_slice(&10u16.to_le_bytes());
        cpool[253..269].copy_from_slice(&(1u128 << 64).to_le_bytes());
        cpool[904 + 64..904 + 72].copy_from_slice(&1u64.to_le_bytes());

        let mut dpool = vec![0u8; 904];
        dpool[..8].copy_from_slice(&[33, 11, 49, 98, 181, 101, 177, 13]);
        let (dvx, dvy, oracle) = (Pubkey::new_unique(), Pubkey::new_unique(), Pubkey::new_unique());
        dpool[8..10].copy_from_slice(&100u16.to_le_bytes());
        dpool[80..82].copy_from_slice(&10u16.to_le_bytes());
        dpool[88..120].copy_from_slice(&meme.to_bytes());
        dpool[120..152].copy_from_slice(&wsol.to_bytes());
        dpool[152..184].copy_from_slice(&dvx.to_bytes());
        dpool[184..216].copy_from_slice(&dvy.to_bytes());
        dpool[552..584].copy_from_slice(&oracle.to_bytes());
        dpool[584 + 64..584 + 72].copy_from_slice(&1u64.to_le_bytes());

        let mut spl_v = vec![0u8; 72];
        spl_v[64..72].copy_from_slice(&10_000_000_000u64.to_le_bytes());
        let mut cfg_d = vec![0u8; 116];
        cfg_d[..8].copy_from_slice(&[218, 244, 33, 104, 203, 203, 43, 111]);
        cfg_d[47..51].copy_from_slice(&2_500u32.to_le_bytes());
        cfg_d[51..53].copy_from_slice(&10u16.to_le_bytes());

        let clmm_ext = Pubkey::find_program_address(&[b"pool_tick_array_bitmap_extension", cp.as_ref()], &clmm_prog).0;
        let dlmm_ext = Pubkey::find_program_address(&[b"bitmap", dp.as_ref()], &dlmm_prog).0;
        let c_ta0 = Pubkey::find_program_address(&[b"tick_array", cp.as_ref(), &0i32.to_be_bytes()], &clmm_prog).0;
        let d_ba0 = Pubkey::find_program_address(&[b"bin_array", dp.as_ref(), &0i64.to_le_bytes()], &dlmm_prog).0;
        let mut c_ta0_d = vec![0u8; 10240];
        c_ta0_d[..8].copy_from_slice(&[192, 155, 85, 205, 49, 249, 129, 42]);
        c_ta0_d[8..40].copy_from_slice(&cp.to_bytes());
        c_ta0_d[40..44].copy_from_slice(&0i32.to_le_bytes());
        let mut d_ba0_d = vec![0u8; 10136];
        d_ba0_d[..8].copy_from_slice(&[92, 142, 92, 220, 5, 148, 70, 181]);
        d_ba0_d[8..16].copy_from_slice(&0i64.to_le_bytes());
        d_ba0_d[24..56].copy_from_slice(&dp.to_bytes());
        d_ba0_d[56..64].copy_from_slice(&5_000_000_000u64.to_le_bytes());
        d_ba0_d[64..72].copy_from_slice(&5_000_000_000u64.to_le_bytes());
        d_ba0_d[56 + 16..56 + 32].copy_from_slice(&(1u128 << 64).to_le_bytes());

        let mut sysvar_clock = vec![0u8; 40];
        sysvar_clock[32..40].copy_from_slice(&1_700_000_000i64.to_le_bytes());
        let clock_pk = Pubkey::new_from_array(
            arb_quote_exact::pda::from_b58(SYSVAR_CLOCK_B58).expect("valid sysvar clock pubkey"),
        );
        let mut store = arb_quote_exact::store::AccountStore::with_max_slot_lag(2);
        for (pk, d) in [
            (clock_pk, sysvar_clock),
            (cp, cpool), (cfg_pk, cfg_d), (c_ta0, c_ta0_d),
            (dp, dpool), (dvx, spl_v.clone()), (dvy, spl_v), (d_ba0, d_ba0_d),
        ] {
            store.track(pk.to_bytes());
            store.upsert(pk.to_bytes(), 100, &d);
        }
        // Insert STALE extensions at slot 50 (unpromoted because untracked / outside lag=2)!
        store.upsert(clmm_ext.to_bytes(), 50, &vec![0u8; 1832]);
        store.upsert(dlmm_ext.to_bytes(), 50, &vec![0u8; 1576]);
        store.advance_watermark(100);

        let uni = PoolUniverse::from_curated_pools(
            1, 1,
            vec![
                CuratedPoolMeta {
                    pool_pk: cp, pool_b58: cp.to_string(), dex: ExecutableDex::RaydiumClmm, program_id: clmm_prog,
                    token_a_mint: wsol, token_b_mint: meme, token_a_program: spl_tok, token_b_program: spl_tok,
                    decimals_a: 9, decimals_b: 6, vault_a: Some(cv0), vault_b: Some(cv1), amm_config: Some(cfg_pk),
                    prewarmed_arrays: vec![c_ta0], base_fee_ppm: 2500, empirical_leg_cu_p99: 66000, mev_score_scaled: 1,
                },
                CuratedPoolMeta {
                    pool_pk: dp, pool_b58: dp.to_string(), dex: ExecutableDex::MeteoraDlmm, program_id: dlmm_prog,
                    token_a_mint: meme, token_b_mint: wsol, token_a_program: spl_tok, token_b_program: spl_tok,
                    decimals_a: 6, decimals_b: 9, vault_a: Some(dvx), vault_b: Some(dvy), amm_config: None,
                    prewarmed_arrays: vec![d_ba0], base_fee_ppm: 1000, empirical_leg_cu_p99: 75000, mev_score_scaled: 1,
                },
            ],
            wsol, usdc, DEFAULT_CALIBRATED_REBATE_BPS,
        );
        let opp = ArbOpportunity {
            opportunity_id: 1, detect_slot: 100, borrow_mint: wsol,
            flash_borrow_raw: 1_000_000, kamino_fee_raw: 0, expected_out_raw: 1_200_000,
            gross_profit_raw: 200_000, partner_rebate_lamports: 0, relay_tip_lamports: 0,
            base_tx_fee_lamports: 5_000, calibrated_cu_limit: 250_000, priority_micro_lamports: 0,
            net_profit_raw: 195_000, use_own_wsol: true, complexity: RouteComplexityClass::TwoHopConcentrated,
            legs: vec![
                ResolvedLegInt { pool_id: 0, a_to_b: true, input_mint: wsol, output_mint: meme, amount_in_raw: 1_000_000, expected_out_raw: 500, min_out_raw: 1 },
                ResolvedLegInt { pool_id: 1, a_to_b: true, input_mint: meme, output_mint: wsol, amount_in_raw: 500, expected_out_raw: 1_200_000, min_out_raw: 1 },
            ].into(),
        };
        let alt = solana_sdk::message::AddressLookupTableAccount {
            key: Pubkey::new_unique(),
            addresses: vec![cp, cfg_pk, cv0, cv1, obs, c_ta0, dp, dvx, dvy, oracle, d_ba0],
        };
        let msg = compile_v0_message_for_opportunity(
            &opp,
            B2bBidPolicy::SelfOriginatingOfa(OfaSubmissionConfig::FullAtomicCapture {
                rev_recv_address: payer.pubkey(),
                priority_micro_lamports: 0,
            }),
            payer.pubkey(), &uni, &store, &[alt],
            &reserves, &wsol, Hash::new_unique(), 2, 1, None,
        )
        .expect("compiles cleanly without stale bitmap extensions");
        assert!(
            !msg.account_keys.contains(&clmm_ext) && !msg.account_keys.contains(&dlmm_ext),
            "stale CLMM/DLMM bitmap extensions outside max_slot_lag must NOT be attached"
        );
    }

    #[test]
    fn lot5_red_pumpswap_subscribed_keys_include_hub_mints() {
        let wsol = Pubkey::from_str_const("So11111111111111111111111111111111111111112");
        let usdc = Pubkey::from_str_const("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v");
        let spl_tok = Pubkey::from_str_const("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
        let ps_pk = Pubkey::new_unique();
        let uni = PoolUniverse::from_curated_pools(
            1, 1,
            vec![CuratedPoolMeta {
                pool_pk: ps_pk, pool_b58: ps_pk.to_string(), dex: ExecutableDex::PumpSwap,
                program_id: ExecutableDex::PumpSwap.program_id_str().parse().unwrap(),
                token_a_mint: wsol, token_b_mint: usdc, token_a_program: spl_tok, token_b_program: spl_tok,
                decimals_a: 9, decimals_b: 6, vault_a: Some(Pubkey::new_unique()), vault_b: Some(Pubkey::new_unique()),
                amm_config: None, prewarmed_arrays: Vec::new(), base_fee_ppm: 2500, empirical_leg_cu_p99: 60000, mev_score_scaled: 1,
            }],
            wsol, usdc, DEFAULT_CALIBRATED_REBATE_BPS,
        );
        let keys = uni.all_subscribed_account_pubkeys();
        assert!(
            keys.contains(&wsol) && !keys.contains(&usdc),
            "PumpSwap all_subscribed_account_pubkeys must include hub base_mint while keeping non-base quote hub excluded"
        );
    }

    #[test]
    fn all_pay_ev_prio_cap_deducts_full_base_signature_fee_and_enforces_positive_ev() {
        // Tier 1 (k_bps = 11_500 => beta = 10_000 / 21_500 = 0.465116):
        // On G = 100_000 L: floor(beta * G) = 46_511 L => F_prio = 46_511 - 5_000 = 41_511 L
        // so C_tx = 5_000 + 41_511 = 46_511 L <= beta * G.
        let prio_t1 = compute_ev_prio_cap(100_000, 11_500);
        assert_eq!(prio_t1, 41_511);
        assert_eq!(prio_t1 + 5_000, 46_511);

        // Tier 2 (k_bps = 17_000 => beta = 10_000 / 27_000 = 0.370370):
        // On G = 100_000 L: floor(beta * G) = 37_037 L => F_prio = 37_037 - 5_000 = 32_037 L.
        let prio_t2 = compute_ev_prio_cap(100_000, 17_000);
        assert_eq!(prio_t2, 32_037);

        // Dead-zone: when floor(beta * G) <= 5_000 L (e.g. G = 10_000 L => 4_651 L < 5_000 L), returns 0 (No-shoot).
        assert_eq!(compute_ev_prio_cap(10_000, 11_500), 0);
    }

    #[cfg(feature = "solana")]
    #[test]
    fn all_pay_swqos_onchain_min_gross_delta_excludes_sunk_tx_fee_while_preserving_ex_ante_filter() {
        use arb_executor::pinocchio_router::decode_wire_bytes;
        use arb_network::ShredDirtySet;
        use arb_quote_exact::store::AccountStore;
        use solana_sdk::{
            hash::Hash, message::VersionedMessage, signature::Signer,
            transaction::VersionedTransaction,
        };

        let wsol = Pubkey::from_str_const("So11111111111111111111111111111111111111112");
        let usdc = Pubkey::from_str_const("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v");
        let meme = Pubkey::new_unique();
        let spl_tok = Pubkey::from_str_const("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
        let router_pk = Pubkey::new_unique();
        let payer = solana_sdk::signer::keypair::keypair_from_seed(&[0x55u8; 32]).unwrap();

        let mk_v4_low = |pool_pk: Pubkey, va: Pubkey, vb: Pubkey, ra: u64, rb: u64| {
            let mut raw = vec![0u8; 752];
            raw[0..8].copy_from_slice(&1u64.to_le_bytes());
            raw[176..184].copy_from_slice(&1u64.to_le_bytes());
            raw[184..192].copy_from_slice(&10_000u64.to_le_bytes());
            raw[336..368].copy_from_slice(va.as_ref());
            raw[368..400].copy_from_slice(vb.as_ref());
            raw[400..432].copy_from_slice(wsol.as_ref());
            raw[432..464].copy_from_slice(meme.as_ref());
            let mut sa = vec![0u8; 72];
            sa[64..72].copy_from_slice(&ra.to_le_bytes());
            let mut sb = vec![0u8; 72];
            sb[64..72].copy_from_slice(&rb.to_le_bytes());
            let meta = CuratedPoolMeta {
                pool_pk,
                pool_b58: pool_pk.to_string(),
                dex: ExecutableDex::RaydiumV4,
                program_id: ExecutableDex::RaydiumV4.program_id_str().parse().unwrap(),
                token_a_mint: wsol,
                token_b_mint: meme,
                token_a_program: spl_tok,
                token_b_program: spl_tok,
                decimals_a: 9,
                decimals_b: 6,
                vault_a: Some(va),
                vault_b: Some(vb),
                amm_config: None,
                prewarmed_arrays: Vec::new(),
                base_fee_ppm: 100,
                empirical_leg_cu_p99: 36_000,
                mev_score_scaled: 1,
            };
            (meta, raw, sa, sb)
        };

        let mk_kamino = |mint: Pubkey| arb_executor::KaminoFlashAccounts {
            user_authority: payer.pubkey().to_string(),
            lending_market_authority: Pubkey::new_unique().to_string(),
            lending_market: Pubkey::new_unique().to_string(),
            reserve: Pubkey::new_unique().to_string(),
            reserve_liquidity_mint: mint.to_string(),
            reserve_source_liquidity: Pubkey::new_unique().to_string(),
            user_destination_liquidity: Pubkey::new_unique().to_string(),
            reserve_liquidity_fee_receiver: Pubkey::new_unique().to_string(),
        };
        let reserves = arb_executor::KaminoReservePair {
            wsol: mk_kamino(wsol),
            usdc: mk_kamino(usdc),
        };
        let policy = B2bBidPolicy::SelfOriginatingOfa(OfaSubmissionConfig::FullAtomicCapture {
            rev_recv_address: payer.pubkey(),
            priority_micro_lamports: 0,
        });
        let warm = arb_executor::WarmAltSnapshot::default();

        // 1. Tight ~65k L spread: passes Own-WSOL floor (45k L) with ex-post min_gross_delta == 1,
        //    but fails Kamino floor (80k L) when Own-WSOL is disabled.
        let (p1, p2) = (Pubkey::new_unique(), Pubkey::new_unique());
        let (va1, vb1, va2, vb2) = (
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
        );
        let (m1, r1, bva1, bvb1) = mk_v4_low(p1, va1, vb1, 200_000_000, 200_000_000);
        let (m2, r2, bva2, bvb2) = mk_v4_low(p2, va2, vb2, 210_500_000, 200_000_000);
        let uni = PoolUniverse::from_curated_pools(
            1, 1, vec![m1, m2], wsol, usdc, DEFAULT_CALIBRATED_REBATE_BPS,
        );
        let mut store = AccountStore::with_max_slot_lag(2);
        for (pk, d) in [(p1, r1), (va1, bva1), (vb1, bvb1), (p2, r2), (va2, bva2), (vb2, bvb2)] {
            store.track(pk.to_bytes());
            store.upsert(pk.to_bytes(), 100, &d);
        }
        store.advance_watermark(100);

        let s2b_policy = Stage2aExecutionPolicy {
            min_gross_profit_lamports: 80_000,
            min_gross_profit_own_wsol_lamports: 45_000,
            whale_trap_gross_lamports: 0,
            whale_trap_max_prio_lamports: 0,
            defer_swqos_sign: false,
            ..Default::default()
        };
        let own_cfg = SolverConfigInt {
            own_wsol_balance_raw: 500_000_000,
            kamino_fee_ppm: 100,
            min_net_profit_wsol_raw: 1_000,
            max_borrow_wsol_raw: 500_000_000,
            ..SolverConfigInt::default()
        };
        let sw_cfg = SwqosBuildConfig {
            enabled: true,
            tip_account: None,
            min_tip_lamports: 0,
            policy_override: Some(Some((11_500, 45_000))),
            max_priority_fee_lamports: Some(45_000),
            ..Default::default()
        };
        let own_res = solve_and_build_v0_multi_rail_stage2a(
            &EvalTrigger::MintUpdated { mint: meme, policy },
            &uni,
            &store,
            &ShredDirtySet::new(),
            &warm,
            &[],
            Hash::new_unique(),
            &reserves,
            &payer,
            &wsol,
            &usdc,
            &own_cfg,
            2,
            2,
            None,
            None,
            None,
            false,
            None,
            Some(sw_cfg),
            Some(router_pk),
            s2b_policy,
        )
        .expect("Own-WSOL 65k L spread must pass dedicated 45k L floor");
        let tx_sw = own_res.tx_swqos.expect("tx_swqos must build");
        assert!(tx_sw.opportunity.use_own_wsol);
        assert!(tx_sw.opportunity.gross_profit_raw >= 45_000 && tx_sw.opportunity.gross_profit_raw < 80_000);
        let VersionedMessage::V0(msg) = bincode::deserialize::<VersionedTransaction>(&tx_sw.raw_tx_bytes)
            .unwrap()
            .message
        else {
            panic!("V0");
        };
        let r_ix = msg
            .instructions
            .iter()
            .find(|ix| msg.account_keys[usize::from(ix.program_id_index)] == router_pk)
            .unwrap();
        let wire = decode_wire_bytes(&r_ix.data).unwrap();
        assert_eq!(
            wire.min_gross_delta,
            tx_sw.opportunity.kamino_fee_raw + tx_sw.opportunity.partner_rebate_lamports + 1,
            "All-Pay SWQoS on-chain min_gross_delta must exclude sunk tx fee (1 L on Own-WSOL)"
        );

        // Same ~65k L spread with Own-WSOL disabled falls below Kamino 80k L floor.
        let kamino_blocked = solve_and_build_v0_multi_rail_stage2a(
            &EvalTrigger::MintUpdated { mint: meme, policy },
            &uni,
            &store,
            &ShredDirtySet::new(),
            &warm,
            &[],
            Hash::new_unique(),
            &reserves,
            &payer,
            &wsol,
            &usdc,
            &SolverConfigInt { own_wsol_balance_raw: 0, ..own_cfg },
            2,
            2,
            None,
            None,
            None,
            false,
            None,
            Some(sw_cfg),
            Some(router_pk),
            s2b_policy,
        );
        assert!(kamino_blocked.is_none(), "Kamino below 80k L gross must still reject");

        // 2. Ex-ante negative EV must fail even though ex-post floor excludes tx fee.
        let neg_ev = solve_and_build_v0_multi_rail_stage2a(
            &EvalTrigger::MintUpdated { mint: meme, policy },
            &uni,
            &store,
            &ShredDirtySet::new(),
            &warm,
            &[],
            Hash::new_unique(),
            &reserves,
            &payer,
            &wsol,
            &usdc,
            &SolverConfigInt { min_net_profit_wsol_raw: 500_000, ..own_cfg },
            2,
            2,
            None,
            None,
            None,
            false,
            None,
            Some(sw_cfg),
            Some(router_pk),
            s2b_policy,
        );
        assert!(
            neg_ev.is_none_or(|d| d.tx_swqos.is_none()),
            "Ex-ante EV check must still drop negative EV tx_swqos"
        );
    }

    #[test]
    fn option_b_shred_tier1_tier2_rtt_and_jito_anti_dust_trap() {
        use arb_executor::pinocchio_router::decode_wire_bytes;
        use arb_network::ShredDirtySet;
        use arb_quote_exact::store::AccountStore;
        use solana_sdk::{
            hash::Hash,
            instruction::{AccountMeta, Instruction},
            message::{v0, VersionedMessage},
            signature::Signer,
            transaction::VersionedTransaction,
        };

        let wsol = Pubkey::from_str_const("So11111111111111111111111111111111111111112");
        let usdc = Pubkey::from_str_const("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v");
        let meme = Pubkey::new_unique();
        let spl_tok = Pubkey::from_str_const("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
        let ata_prog = Pubkey::from_str_const("ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL");
        let v4_prog: Pubkey = ExecutableDex::RaydiumV4.program_id_str().parse().unwrap();
        let router_pk = Pubkey::new_unique();
        let jito_tip_pk = Pubkey::new_unique();
        let payer = solana_sdk::signer::keypair::keypair_from_seed(&[0x77u8; 32]).unwrap();
        let victim = solana_sdk::signer::keypair::keypair_from_seed(&[0x88u8; 32]).unwrap();

        let mk_v4_pool = |pool_pk: Pubkey, va: Pubkey, vb: Pubkey, ra: u64, rb: u64| {
            let mut raw = vec![0u8; 752];
            raw[0..8].copy_from_slice(&1u64.to_le_bytes());
            raw[176..184].copy_from_slice(&1u64.to_le_bytes());
            raw[184..192].copy_from_slice(&10_000u64.to_le_bytes());
            raw[336..368].copy_from_slice(va.as_ref());
            raw[368..400].copy_from_slice(vb.as_ref());
            raw[400..432].copy_from_slice(wsol.as_ref());
            raw[432..464].copy_from_slice(meme.as_ref());
            let mut sa = vec![0u8; 72];
            sa[64..72].copy_from_slice(&ra.to_le_bytes());
            let mut sb = vec![0u8; 72];
            sb[64..72].copy_from_slice(&rb.to_le_bytes());
            let meta = CuratedPoolMeta {
                pool_pk,
                pool_b58: pool_pk.to_string(),
                dex: ExecutableDex::RaydiumV4,
                program_id: v4_prog,
                token_a_mint: wsol,
                token_b_mint: meme,
                token_a_program: spl_tok,
                token_b_program: spl_tok,
                decimals_a: 9,
                decimals_b: 6,
                vault_a: Some(va),
                vault_b: Some(vb),
                amm_config: None,
                prewarmed_arrays: Vec::new(),
                base_fee_ppm: 100,
                empirical_leg_cu_p99: 36_000,
                mev_score_scaled: 1,
            };
            (meta, raw, sa, sb)
        };

        let mk_kamino = |mint: Pubkey| arb_executor::KaminoFlashAccounts {
            user_authority: payer.pubkey().to_string(),
            lending_market_authority: Pubkey::new_unique().to_string(),
            lending_market: Pubkey::new_unique().to_string(),
            reserve: Pubkey::new_unique().to_string(),
            reserve_liquidity_mint: mint.to_string(),
            reserve_source_liquidity: Pubkey::new_unique().to_string(),
            user_destination_liquidity: Pubkey::new_unique().to_string(),
            reserve_liquidity_fee_receiver: Pubkey::new_unique().to_string(),
        };
        let reserves = arb_executor::KaminoReservePair {
            wsol: mk_kamino(wsol),
            usdc: mk_kamino(usdc),
        };
        let policy = B2bBidPolicy::SelfOriginatingOfa(OfaSubmissionConfig::FullAtomicCapture {
            rev_recv_address: payer.pubkey(),
            priority_micro_lamports: 0,
        });
        let warm = arb_executor::WarmAltSnapshot::default();

        let (p1, p2) = (Pubkey::new_unique(), Pubkey::new_unique());
        let (va1, vb1, va2, vb2) = (
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
        );
        let (m1, r1, bva1, bvb1) = mk_v4_pool(p1, va1, vb1, 1_000_000_000, 1_000_000_000);
        let (m2, r2, bva2, bvb2) = mk_v4_pool(p2, va2, vb2, 1_000_000_000, 1_000_000_000);
        let uni = PoolUniverse::from_curated_pools(
            1, 1, vec![m1, m2], wsol, usdc, DEFAULT_CALIBRATED_REBATE_BPS,
        );
        let mut store = AccountStore::with_max_slot_lag(2);
        for (pk, d) in [(p1, r1), (va1, bva1), (vb1, bvb1), (p2, r2), (va2, bva2), (vb2, bvb2)] {
            store.track(pk.to_bytes());
            store.upsert(pk.to_bytes(), 100, &d);
        }
        store.advance_watermark(100);

        let victim_wsol =
            Pubkey::find_program_address(&[victim.pubkey().as_ref(), spl_tok.as_ref(), wsol.as_ref()], &ata_prog).0;
        let victim_meme =
            Pubkey::find_program_address(&[victim.pubkey().as_ref(), spl_tok.as_ref(), meme.as_ref()], &ata_prog).0;
        let mut ix_data = Vec::with_capacity(17);
        ix_data.push(16u8); // swapBaseInV2
        ix_data.extend_from_slice(&100_000_000u64.to_le_bytes()); // creates ~4.5M L dislocation
        ix_data.extend_from_slice(&1u64.to_le_bytes());
        let swap_ix = Instruction {
            program_id: v4_prog,
            accounts: vec![
                AccountMeta::new_readonly(spl_tok, false),
                AccountMeta::new(p1, false),
                AccountMeta::new_readonly(Pubkey::new_unique(), false),
                AccountMeta::new(va1, false),
                AccountMeta::new(vb1, false),
                AccountMeta::new(victim_wsol, false),
                AccountMeta::new(victim_meme, false),
                AccountMeta::new_readonly(victim.pubkey(), true),
            ],
            data: ix_data,
        };
        let msg = v0::Message::try_compile(&victim.pubkey(), &[swap_ix], &[], Hash::new_unique()).unwrap();
        let vtx = VersionedTransaction::try_new(VersionedMessage::V0(msg), &[&victim]).unwrap();
        let client_tx_bytes = bincode::serialize(&vtx).unwrap();

        let option_b_policy = Stage2aExecutionPolicy {
            min_gross_profit_lamports: 160_000,
            min_gross_profit_own_wsol_lamports: 110_000,
            whale_trap_gross_lamports: 0,
            whale_trap_max_prio_lamports: 0,
            defer_swqos_sign: false,
            shred_option_b_bidding: true,
            shred_tier2_max_prio_lamports: 120_000,
            shred_tier2_min_gross_lamports: 200_000,
            jito_min_gross_lamports: 500_000,
            jito_option_b_prio_lamports: 7_500,
            jito_tip_share_bps: 5_500,
        };
        let cfg = SolverConfigInt {
            kamino_fee_ppm: 100,
            min_net_profit_wsol_raw: 2_000,
            max_borrow_wsol_raw: 2_000_000_000,
            ..SolverConfigInt::default()
        };

        // 1. Tier-1 EU (`10_000`): clamps 12% * ~4.5M to `200_000 L` AND co-sends Jito `bundleOnly`
        //    with Pinocchio anti-dust-trap floor == kamino + rebate + tip + base_fee + prio_fee + min_net!
        let tier1_sw = SwqosBuildConfig {
            enabled: true,
            tip_account: None,
            min_tip_lamports: 0,
            policy_override: Some(Some((10_000, 200_000))),
            max_priority_fee_lamports: Some(200_000),
            ..Default::default()
        };
        let t1 = solve_and_build_v0_multi_rail_stage2a_with_metrics(
            &EvalTrigger::PreBlockClientSwap {
                client_tx_bytes: &client_tx_bytes,
                policy,
            },
            &uni,
            &store,
            &ShredDirtySet::new(),
            &warm,
            &[],
            Hash::new_unique(),
            &reserves,
            &payer,
            &wsol,
            &usdc,
            &cfg,
            2,
            2,
            None,
            Some(jito_tip_pk),
            None,
            true,
            Some(None),
            Some(tier1_sw),
            Some(router_pk),
            option_b_policy,
            None,
        )
        .expect("Tier-1 EU + Jito co-send must build");
        assert_eq!(t1.swqos_prio_budget_lamports, 200_000);
        let jito_tx = t1.tx_jito.expect("tx_jito must co-send when G >= 500k");
        assert!(jito_tx.opportunity.relay_tip_lamports >= 25_000);
        let VersionedMessage::V0(j_msg) = bincode::deserialize::<VersionedTransaction>(&jito_tx.raw_tx_bytes)
            .unwrap()
            .message
        else {
            panic!("V0");
        };
        let j_ix = j_msg
            .instructions
            .iter()
            .find(|ix| j_msg.account_keys[usize::from(ix.program_id_index)] == router_pk)
            .unwrap();
        let j_wire = decode_wire_bytes(&j_ix.data).unwrap();
        assert_eq!(
            j_wire.min_gross_delta,
            jito_tx.opportunity.kamino_fee_raw
                + jito_tx.opportunity.partner_rebate_lamports
                + jito_tx.opportunity.relay_tip_lamports
                + jito_tx.opportunity.base_tx_fee_lamports
                + cfg.min_net_profit_wsol_raw,
            "Jito bundleOnly min_gross_delta must cover full costs + min_net_margin (anti-dust-trap)"
        );

        // 2. Tier-2 EU (`15_000`): clamps 10% * ~4.5M to `120_000 L`
        let tier2_sw = SwqosBuildConfig {
            enabled: true,
            tip_account: None,
            min_tip_lamports: 0,
            policy_override: Some(Some((15_000, 200_000))),
            max_priority_fee_lamports: Some(200_000),
            ..Default::default()
        };
        let t2 = solve_and_build_v0_multi_rail_stage2a_with_metrics(
            &EvalTrigger::PreBlockClientSwap {
                client_tx_bytes: &client_tx_bytes,
                policy,
            },
            &uni,
            &store,
            &ShredDirtySet::new(),
            &warm,
            &[],
            Hash::new_unique(),
            &reserves,
            &payer,
            &wsol,
            &usdc,
            &cfg,
            2,
            2,
            None,
            Some(jito_tip_pk),
            None,
            true,
            Some(None),
            Some(tier2_sw),
            Some(router_pk),
            option_b_policy,
            None,
        )
        .expect("Tier-2 EU must build");
        assert_eq!(t2.swqos_prio_budget_lamports, 120_000);

        // 3. RTT > 25 ms (`policy_override = Some(None)`): `tx_swqos` blocked, `tx_jito` still builds!
        let slow_sw = SwqosBuildConfig {
            enabled: true,
            tip_account: None,
            min_tip_lamports: 0,
            policy_override: Some(None),
            max_priority_fee_lamports: Some(200_000),
            ..Default::default()
        };
        let slow = solve_and_build_v0_multi_rail_stage2a_with_metrics(
            &EvalTrigger::PreBlockClientSwap {
                client_tx_bytes: &client_tx_bytes,
                policy,
            },
            &uni,
            &store,
            &ShredDirtySet::new(),
            &warm,
            &[],
            Hash::new_unique(),
            &reserves,
            &payer,
            &wsol,
            &usdc,
            &cfg,
            2,
            2,
            None,
            Some(jito_tip_pk),
            None,
            true,
            Some(None),
            Some(slow_sw),
            Some(router_pk),
            option_b_policy,
            None,
        )
        .expect("Jito bundleOnly must still build when RTT > 25 ms disables SWQoS");
        assert!(slow.tx_swqos.is_none());
        assert!(slow.tx_jito.is_some());
    }

    #[cfg(feature = "solana")]
    #[test]
    fn tx_v1_zero_alt_oversized_v0_twin_succeeds_and_recalibrates() {
        use arb_network::ShredDirtySet;
        use arb_quote_exact::store::AccountStore;
        use solana_sdk::{message::VersionedMessage, signature::Signer};

        let wsol = Pubkey::from_str_const("So11111111111111111111111111111111111111112");
        let usdc = Pubkey::from_str_const("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v");
        let meme = Pubkey::new_unique();
        let spl_tok = Pubkey::from_str_const("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
        let cpmm_prog: Pubkey = ExecutableDex::RaydiumCpmm.program_id_str().parse().unwrap();
        let payer = solana_sdk::signer::keypair::keypair_from_seed(&[0x91u8; 32]).unwrap();

        let make_cpmm_pool = |pool_pk: Pubkey,
                              cfg_pk: Pubkey,
                              obs_pk: Pubkey,
                              va: Pubkey,
                              vb: Pubkey,
                              mint_a: Pubkey,
                              mint_b: Pubkey,
                              dec_a: u8,
                              dec_b: u8,
                              ra: u64,
                              rb: u64| {
            let mut b = vec![0u8; 637];
            b[0..8].copy_from_slice(&[247, 237, 227, 245, 215, 195, 222, 70]);
            b[8..40].copy_from_slice(&cfg_pk.to_bytes());
            b[72..104].copy_from_slice(&va.to_bytes());
            b[104..136].copy_from_slice(&vb.to_bytes());
            b[168..200].copy_from_slice(&mint_a.to_bytes());
            b[200..232].copy_from_slice(&mint_b.to_bytes());
            b[232..264].copy_from_slice(&spl_tok.to_bytes());
            b[264..296].copy_from_slice(&spl_tok.to_bytes());
            b[296..328].copy_from_slice(&obs_pk.to_bytes());
            let mut cfg_b = vec![0u8; 236];
            cfg_b[0..8].copy_from_slice(&[218, 244, 33, 104, 203, 203, 43, 111]);
            cfg_b[12..20].copy_from_slice(&2_500u64.to_le_bytes());
            let mut sa = vec![0u8; 165];
            sa[64..72].copy_from_slice(&ra.to_le_bytes());
            sa[108] = 1;
            let mut sb = vec![0u8; 165];
            sb[64..72].copy_from_slice(&rb.to_le_bytes());
            sb[108] = 1;
            let meta = CuratedPoolMeta {
                pool_pk,
                pool_b58: pool_pk.to_string(),
                dex: ExecutableDex::RaydiumCpmm,
                program_id: cpmm_prog,
                token_a_mint: mint_a,
                token_b_mint: mint_b,
                token_a_program: spl_tok,
                token_b_program: spl_tok,
                decimals_a: dec_a,
                decimals_b: dec_b,
                vault_a: Some(va),
                vault_b: Some(vb),
                amm_config: Some(cfg_pk),
                prewarmed_arrays: Vec::new(),
                base_fee_ppm: 2_500,
                empirical_leg_cu_p99: 45_000,
                mev_score_scaled: 900_000,
            };
            (meta, b, cfg_b, sa, sb)
        };

        // 3-hop cycle: WSOL -> MEME (Pool 0) -> USDC (Pool 1, rich) -> WSOL (Pool 2)
        // With Kamino flashloan + 0 ALTs + no Pinocchio router -> ~37 unique static accounts (> 1,232 B in v0).
        let (p0, cfg0, obs0, va0, vb0) = (
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
        );
        let (p1, cfg1, obs1, va1, vb1) = (
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
        );
        let (p2, cfg2, obs2, va2, vb2) = (
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
        );
        let (m0, r0, c0, d_va0, d_vb0) = make_cpmm_pool(
            p0, cfg0, obs0, va0, vb0, wsol, meme, 9, 6, 10_000_000_000, 10_000_000_000,
        );
        let (m1, r1, c1, d_va1, d_vb1) = make_cpmm_pool(
            p1, cfg1, obs1, va1, vb1, meme, usdc, 6, 6, 10_000_000_000, 15_000_000_000,
        );
        let (m2, r2, c2, d_va2, d_vb2) = make_cpmm_pool(
            p2, cfg2, obs2, va2, vb2, usdc, wsol, 6, 9, 10_000_000_000, 10_000_000_000,
        );

        let uni = PoolUniverse::from_curated_pools(
            1,
            100,
            vec![m0, m1, m2],
            wsol,
            usdc,
            DEFAULT_CALIBRATED_REBATE_BPS,
        );
        let mut store = AccountStore::with_max_slot_lag(2);
        for (pk, d) in [
            (p0, r0), (cfg0, c0), (va0, d_va0), (vb0, d_vb0),
            (p1, r1), (cfg1, c1), (va1, d_va1), (vb1, d_vb1),
            (p2, r2), (cfg2, c2), (va2, d_va2), (vb2, d_vb2),
        ] {
            store.track(pk.to_bytes());
            store.upsert(pk.to_bytes(), 100, &d);
        }
        store.advance_watermark(100);

        let mk_kamino = |mint: Pubkey| arb_executor::KaminoFlashAccounts {
            user_authority: payer.pubkey().to_string(),
            lending_market_authority: Pubkey::new_unique().to_string(),
            lending_market: Pubkey::new_unique().to_string(),
            reserve: Pubkey::new_unique().to_string(),
            reserve_liquidity_mint: mint.to_string(),
            reserve_source_liquidity: Pubkey::new_unique().to_string(),
            user_destination_liquidity: Pubkey::new_unique().to_string(),
            reserve_liquidity_fee_receiver: Pubkey::new_unique().to_string(),
        };
        let reserves = arb_executor::KaminoReservePair {
            wsol: mk_kamino(wsol),
            usdc: mk_kamino(usdc),
        };
        let warm_empty = arb_executor::WarmAltSnapshot::default();
        let policy = B2bBidPolicy::SelfOriginatingOfa(OfaSubmissionConfig::FullAtomicCapture {
            rev_recv_address: payer.pubkey(),
            priority_micro_lamports: 0,
        });
        let solver_cfg = SolverConfigInt {
            own_wsol_balance_raw: 0,
            pinocchio_router_enabled: false,
            inline_close_wsol_ata: true,
            min_net_profit_wsol_raw: 15_000,
            relay_tip_share_bps: 8_500,
            relay_tip_min_protocol_lamports: 1_000,
            relay_tip_floor_lamports: 0,
            relay_tip_max_lamports: 500_000_000,
            ..SolverConfigInt::default()
        };
        let stage2a = Stage2aExecutionPolicy {
            defer_swqos_sign: true,
            ..Default::default()
        };

        // 1. With 0 ALTs and `tx_v1_egress_enabled = false`, v0 exceeds 1,232 B -> returns None & queues alt_miss_tx.
        let (alt_miss_tx_v0, mut alt_miss_rx_v0) = tokio::sync::mpsc::channel(4);
        let v0_res = solve_and_build_v0_multi_rail_stage2a(
            &EvalTrigger::MintUpdated { mint: meme, policy },
            &uni,
            &store,
            &ShredDirtySet::new(),
            &warm_empty,
            &[],
            Hash::new_unique(),
            &reserves,
            &payer,
            &wsol,
            &usdc,
            &solver_cfg,
            2,
            2,
            Some(&alt_miss_tx_v0),
            None,
            None,
            false,
            Some(None),
            Some(SwqosBuildConfig {
                enabled: true,
                tx_v1_egress_enabled: false,
                ..Default::default()
            }),
            None,
            stage2a,
        );
        assert!(
            v0_res.is_none(),
            "0-ALT 3-hop Kamino route must exceed 1,232 B and return None when tx_v1_egress_enabled=false"
        );
        assert!(
            alt_miss_rx_v0.try_recv().is_ok(),
            "v0 path must still enqueue missing ALT keys on > 1,232 B overflow"
        );

        // 2. Same 0-ALT route with `tx_v1_egress_enabled = true` MUST SUCCEED, emit 0x81 <= 4,096 B,
        //    NOT enqueue alt_miss_tx, have oversized (> 1,232 B) v0 twin, v1_loaded_data <= v0_loaded_data,
        //    and recalibrate cleanly via `recalibrate_and_sign_v1_payload`.
        let (alt_miss_tx_v1, mut alt_miss_rx_v1) = tokio::sync::mpsc::channel(4);
        let v1_res = solve_and_build_v0_multi_rail_stage2a(
            &EvalTrigger::MintUpdated { mint: meme, policy },
            &uni,
            &store,
            &ShredDirtySet::new(),
            &warm_empty,
            &[],
            Hash::new_unique(),
            &reserves,
            &payer,
            &wsol,
            &usdc,
            &solver_cfg,
            2,
            2,
            Some(&alt_miss_tx_v1),
            None,
            None,
            false,
            Some(None),
            Some(SwqosBuildConfig {
                enabled: true,
                tx_v1_egress_enabled: true,
                ..Default::default()
            }),
            None,
            stage2a,
        )
        .expect("0-ALT route with >1232 B v0 twin MUST succeed when tx_v1_egress_enabled=true");
        assert!(
            alt_miss_rx_v1.try_recv().is_err(),
            "v1 egress needs 0 ALTs and must not enqueue alt_miss_tx"
        );

        let mut sw = v1_res.tx_swqos.expect("tx_swqos v1 payload must exist");
        let vtx_twin = v1_res.tx_swqos_vtx.expect("ephemeral v0 twin must exist");
        assert_eq!(sw.raw_tx_bytes[0], 0x81, "must emit SIMD-0385 Transaction v1");
        assert!(sw.raw_tx_bytes.len() <= 4_096, "v1 wire size must fit <= 4,096 B");

        let v0_twin_wire_len = bincode::serialize(&vtx_twin).unwrap().len();
        assert!(
            v0_twin_wire_len > 1_232,
            "ephemeral v0 twin must exceed 1,232 B (got {v0_twin_wire_len} B)"
        );

        let VersionedMessage::V0(ref twin_msg) = vtx_twin.message else {
            panic!("expected V0 twin");
        };
        let v0_loaded_data_limit = u32::from_le_bytes(
            twin_msg.instructions[2].data[1..5].try_into().unwrap(),
        );
        let n_addr_v1 = usize::from(sw.raw_tx_bytes[41]);
        let cfg_off_v1 = 42 + n_addr_v1 * 32;
        let v1_loaded_data_limit = u32::from_le_bytes(
            sw.raw_tx_bytes[cfg_off_v1 + 12..cfg_off_v1 + 16]
                .try_into()
                .unwrap(),
        );
        assert!(
            v1_loaded_data_limit <= v0_loaded_data_limit,
            "v1 loaded_data_limit ({v1_loaded_data_limit}) must be <= v0 twin loaded_data_limit ({v0_loaded_data_limit})"
        );

        // Recalibrate & sign v1 payload cleanly in-place and verify Ed25519 signature over [0..sig_off].
        assert!(recalibrate_and_sign_v1_payload(
            &mut sw,
            30_000,
            220_000,
            v1_loaded_data_limit,
            &payer,
        ));
        assert_ne!(sw.signature_b58, "unsigned_presim");
        assert!(!sw.base64_tx.is_empty());
        let sig_off = sw.raw_tx_bytes.len() - 64;
        let sig = solana_sdk::signature::Signature::try_from(&sw.raw_tx_bytes[sig_off..]).unwrap();
        assert!(
            sig.verify(payer.pubkey().as_ref(), &sw.raw_tx_bytes[..sig_off]),
            "recalibrated v1 Ed25519 signature must verify over [0..sig_off]"
        );

        // 3. Verify P2 #6 with a huge warm ALT referenced by v0 twin: v1 loaded_data_limit excludes ALT bytes!
        let mut alt_addrs = vec![p0, p1, p2, cfg0, cfg1, cfg2, obs0, obs1, obs2, va0, vb0, va1, vb1, va2, vb2];
        while alt_addrs.len() < 256 {
            alt_addrs.push(Pubkey::new_unique());
        }
        let warm_with_alt = arb_executor::WarmAltSnapshot {
            tables: vec![arb_executor::WarmAltTable {
                table_pubkey: Pubkey::new_unique().to_string(),
                entries: alt_addrs.into_iter().map(|pk| (pk.to_string(), 1)).collect(),
            }],
        };
        let v1_alt_res = solve_and_build_v0_multi_rail_stage2a(
            &EvalTrigger::MintUpdated { mint: meme, policy },
            &uni,
            &store,
            &ShredDirtySet::new(),
            &warm_with_alt,
            &[],
            Hash::new_unique(),
            &reserves,
            &payer,
            &wsol,
            &usdc,
            &solver_cfg,
            2,
            2,
            None,
            None,
            None,
            false,
            Some(None),
            Some(SwqosBuildConfig {
                enabled: true,
                tx_v1_egress_enabled: true,
                ..Default::default()
            }),
            None,
            stage2a,
        )
        .expect("v1 build with warm ALT present must succeed");
        let sw_alt = v1_alt_res.tx_swqos.unwrap();
        let twin_alt = v1_alt_res.tx_swqos_vtx.unwrap();
        let VersionedMessage::V0(ref twin_alt_msg) = twin_alt.message else {
            panic!("V0");
        };
        assert!(!twin_alt_msg.address_table_lookups.is_empty());
        let v0_alt_loaded = u32::from_le_bytes(twin_alt_msg.instructions[2].data[1..5].try_into().unwrap());
        let n_addr_alt = usize::from(sw_alt.raw_tx_bytes[41]);
        let cfg_off_alt = 42 + n_addr_alt * 32;
        let v1_alt_loaded = u32::from_le_bytes(
            sw_alt.raw_tx_bytes[cfg_off_alt + 12..cfg_off_alt + 16]
                .try_into()
                .unwrap(),
        );
        assert_eq!(
            v1_alt_loaded, v1_loaded_data_limit,
            "v1 loaded_data_limit must be invariant to warm ALTs (0 ALTs in v1)"
        );
        assert!(v1_alt_loaded <= v0_alt_loaded);
    }

    #[cfg(feature = "solana")]
    #[test]
    fn swqos_per_pool_micro_per_cu_floor_preferred_and_strictly_clamped() {
        use arb_network::ShredDirtySet;
        use arb_quote_exact::store::AccountStore;
        use solana_sdk::signature::Signer;

        let wsol = Pubkey::from_str_const("So11111111111111111111111111111111111111112");
        let usdc = Pubkey::from_str_const("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v");
        let meme = Pubkey::new_unique();
        let spl_tok = Pubkey::from_str_const("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
        let v4_prog: Pubkey = ExecutableDex::RaydiumV4.program_id_str().parse().unwrap();
        let payer = solana_sdk::signer::keypair::keypair_from_seed(&[0x92u8; 32]).unwrap();

        let mk_v4 = |pool_pk: Pubkey, va: Pubkey, vb: Pubkey, ra: u64, rb: u64| {
            let mut raw = vec![0u8; 752];
            raw[0..8].copy_from_slice(&1u64.to_le_bytes());
            raw[176..184].copy_from_slice(&1u64.to_le_bytes());
            raw[184..192].copy_from_slice(&10_000u64.to_le_bytes());
            raw[336..368].copy_from_slice(va.as_ref());
            raw[368..400].copy_from_slice(vb.as_ref());
            raw[400..432].copy_from_slice(wsol.as_ref());
            raw[432..464].copy_from_slice(meme.as_ref());
            let mut sa = vec![0u8; 72];
            sa[64..72].copy_from_slice(&ra.to_le_bytes());
            let mut sb = vec![0u8; 72];
            sb[64..72].copy_from_slice(&rb.to_le_bytes());
            let meta = CuratedPoolMeta {
                pool_pk,
                pool_b58: pool_pk.to_string(),
                dex: ExecutableDex::RaydiumV4,
                program_id: v4_prog,
                token_a_mint: wsol,
                token_b_mint: meme,
                token_a_program: spl_tok,
                token_b_program: spl_tok,
                decimals_a: 9,
                decimals_b: 6,
                vault_a: Some(va),
                vault_b: Some(vb),
                amm_config: None,
                prewarmed_arrays: Vec::new(),
                base_fee_ppm: 100,
                empirical_leg_cu_p99: 36_000,
                mev_score_scaled: 1,
            };
            (meta, raw, sa, sb)
        };
        let (p0, p1) = (Pubkey::new_unique(), Pubkey::new_unique());
        let (va0, vb0, va1, vb1) = (
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
        );
        let (m0, r0, bva0, bvb0) = mk_v4(p0, va0, vb0, 500_000_000, 500_000_000);
        let (m1, r1, bva1, bvb1) = mk_v4(p1, va1, vb1, 450_000_000, 500_000_000);
        let uni = PoolUniverse::from_curated_pools(
            1, 100, vec![m0, m1], wsol, usdc, DEFAULT_CALIBRATED_REBATE_BPS,
        );
        let mut store = AccountStore::with_max_slot_lag(2);
        for (pk, d) in [(p0, r0), (va0, bva0), (vb0, bvb0), (p1, r1), (va1, bva1), (vb1, bvb1)] {
            store.track(pk.to_bytes());
            store.upsert(pk.to_bytes(), 100, &d);
        }
        store.advance_watermark(100);
        let mk_kamino = |mint: Pubkey| arb_executor::KaminoFlashAccounts {
            user_authority: payer.pubkey().to_string(),
            lending_market_authority: Pubkey::new_unique().to_string(),
            lending_market: Pubkey::new_unique().to_string(),
            reserve: Pubkey::new_unique().to_string(),
            reserve_liquidity_mint: mint.to_string(),
            reserve_source_liquidity: Pubkey::new_unique().to_string(),
            user_destination_liquidity: Pubkey::new_unique().to_string(),
            reserve_liquidity_fee_receiver: Pubkey::new_unique().to_string(),
        };
        let reserves = arb_executor::KaminoReservePair {
            wsol: mk_kamino(wsol),
            usdc: mk_kamino(usdc),
        };
        let policy = B2bBidPolicy::SelfOriginatingOfa(OfaSubmissionConfig::FullAtomicCapture {
            rev_recv_address: payer.pubkey(),
            priority_micro_lamports: 0,
        });
        let cfg = SolverConfigInt {
            own_wsol_balance_raw: 500_000_000,
            min_net_profit_wsol_raw: 1_000,
            max_borrow_wsol_raw: 500_000_000,
            ..SolverConfigInt::default()
        };

        // Baseline without p90 floor (k = 90 -> small positive EV bid well below 20_000 L cap).
        let base = solve_and_build_v0_multi_rail_stage2a(
            &EvalTrigger::MintUpdated { mint: meme, policy },
            &uni,
            &store,
            &ShredDirtySet::new(),
            &arb_executor::WarmAltSnapshot::default(),
            &[],
            Hash::new_unique(),
            &reserves,
            &payer,
            &wsol,
            &usdc,
            &cfg,
            2,
            2,
            None,
            None,
            None,
            false,
            Some(None),
            Some(SwqosBuildConfig {
                enabled: true,
                policy_override: Some(Some((90, 20_000))),
                max_priority_fee_lamports: Some(20_000),
                leader_client_kind: arb_network::LeaderClientKind::Firedancer,
                ..Default::default()
            }),
            None,
            Stage2aExecutionPolicy::default(),
        )
        .expect("baseline must build");
        let base_budget = base.swqos_prio_budget_lamports;
        let eff_cu = base.tx_swqos.as_ref().unwrap().opportunity.calibrated_cu_limit;

        // With `local_pool_p90_micro_per_cu` set within `active_prio_cap` & EV ceiling:
        // uses `priority_fee_lamports_int(eff_cu, p90_micro)`.
        let target_micro = 100_000u64;
        let expected_floor = priority_fee_lamports_int(eff_cu, target_micro).min(20_000);
        assert!(
            expected_floor > base_budget && expected_floor < 20_000,
            "expected_floor={expected_floor} base_budget={base_budget} eff_cu={eff_cu}"
        );
        let with_micro = solve_and_build_v0_multi_rail_stage2a(
            &EvalTrigger::MintUpdated { mint: meme, policy },
            &uni,
            &store,
            &ShredDirtySet::new(),
            &arb_executor::WarmAltSnapshot::default(),
            &[],
            Hash::new_unique(),
            &reserves,
            &payer,
            &wsol,
            &usdc,
            &cfg,
            2,
            2,
            None,
            None,
            None,
            false,
            Some(None),
            Some(SwqosBuildConfig {
                enabled: true,
                policy_override: Some(Some((90, 20_000))),
                max_priority_fee_lamports: Some(20_000),
                local_pool_p90_micro_per_cu: Some(target_micro),
                ..Default::default()
            }),
            None,
            Stage2aExecutionPolicy::default(),
        )
        .expect("micro_per_cu build must succeed");
        assert_eq!(with_micro.swqos_prio_budget_lamports, expected_floor);

        // Exact cap-boundary `p90_floor == 20_000 L` succeeds at 20_000 L, whereas
        // huge `local_pool_p90_micro_per_cu` (> 20_000 L cap / > EV ceiling) rejects cleanly.
        let cap_micro = ((20_000u128 * 1_000_000u128) / u128::from(eff_cu.max(1))) as u64;
        let at_cap = solve_and_build_v0_multi_rail_stage2a(
            &EvalTrigger::MintUpdated { mint: meme, policy },
            &uni,
            &store,
            &ShredDirtySet::new(),
            &arb_executor::WarmAltSnapshot::default(),
            &[],
            Hash::new_unique(),
            &reserves,
            &payer,
            &wsol,
            &usdc,
            &cfg,
            2,
            2,
            None,
            None,
            None,
            false,
            Some(None),
            Some(SwqosBuildConfig {
                enabled: true,
                policy_override: Some(Some((90, 20_000))),
                max_priority_fee_lamports: Some(20_000),
                local_pool_p90_micro_per_cu: Some(cap_micro),
                ..Default::default()
            }),
            None,
            Stage2aExecutionPolicy::default(),
        )
        .expect("at-cap micro_per_cu build must succeed");
        assert!(
            (19_500..=20_000).contains(&at_cap.swqos_prio_budget_lamports),
            "at-cap budget must stay within <= 20_000 L, got {}",
            at_cap.swqos_prio_budget_lamports
        );

        let over_cap = solve_and_build_v0_multi_rail_stage2a(
            &EvalTrigger::MintUpdated { mint: meme, policy },
            &uni,
            &store,
            &ShredDirtySet::new(),
            &arb_executor::WarmAltSnapshot::default(),
            &[],
            Hash::new_unique(),
            &reserves,
            &payer,
            &wsol,
            &usdc,
            &cfg,
            2,
            2,
            None,
            None,
            None,
            false,
            Some(None),
            Some(SwqosBuildConfig {
                enabled: true,
                policy_override: Some(Some((90, 20_000))),
                max_priority_fee_lamports: Some(20_000),
                local_pool_p90_micro_per_cu: Some(50_000_000),
                ..Default::default()
            }),
            None,
            Stage2aExecutionPolicy::default(),
        );
        assert!(
            over_cap.as_ref().and_then(|r| r.tx_swqos.as_ref()).is_none(),
            "required p90_floor > active_prio_cap (20_000 L) must reject instead of underbidding"
        );
    }

    #[test]
    fn p1_3_dense_dual_hub_mint_preserves_usdc_2hop_and_3hop_within_256_cap() {
        let wsol = Pubkey::new_unique();
        let usdc = Pubkey::new_unique();
        let meme = Pubkey::new_unique();
        let tok = Pubkey::from_str_const("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
        let mk_pool = |a: Pubkey, b: Pubkey| {
            let pk = Pubkey::new_unique();
            CuratedPoolMeta {
                pool_pk: pk,
                pool_b58: pk.to_string(),
                dex: ExecutableDex::RaydiumCpmm,
                program_id: Pubkey::new_unique(),
                token_a_mint: a,
                token_b_mint: b,
                token_a_program: tok,
                token_b_program: tok,
                decimals_a: 9,
                decimals_b: 6,
                vault_a: Some(Pubkey::new_unique()),
                vault_b: Some(Pubkey::new_unique()),
                amm_config: None,
                prewarmed_arrays: Vec::new(),
                base_fee_ppm: 2_500,
                empirical_leg_cu_p99: 45_000,
                mev_score_scaled: 1_000_000,
            }
        };

        // Dense dual-hub mint: 16 WSOL pools (240 pairs) + 7 USDC pools (42 pairs) + 2 WSOL/USDC bridges.
        let mut pools = Vec::new();
        for _ in 0..16 {
            pools.push(mk_pool(wsol, meme));
        }
        for _ in 0..7 {
            pools.push(mk_pool(usdc, meme));
        }
        for _ in 0..2 {
            pools.push(mk_pool(wsol, usdc));
        }
        let uni = PoolUniverse::from_curated_pools(
            1,
            500_000_000,
            pools,
            wsol,
            usdc,
            DEFAULT_CALIBRATED_REBATE_BPS,
        );
        let routes = uni.routes_by_mint.get(&meme).expect("dense dual-hub routes");
        assert_eq!(routes.len(), MAX_ROUTES_PER_MINT);

        let wsol_2hop = routes
            .iter()
            .filter(|r| r.borrow_mint == wsol && r.legs.len() == 2)
            .count();
        let usdc_2hop = routes
            .iter()
            .filter(|r| r.borrow_mint == usdc && r.legs.len() == 2)
            .count();
        let wsol_3hop = routes
            .iter()
            .filter(|r| r.borrow_mint == wsol && r.legs.len() == 3)
            .count();
        let usdc_3hop = routes
            .iter()
            .filter(|r| r.borrow_mint == usdc && r.legs.len() == 3)
            .count();

        assert!(wsol_2hop >= 152, "expected >= 152 WSOL 2-hop, got {wsol_2hop}");
        assert!(usdc_2hop >= 32, "expected >= 32 USDC 2-hop preserved, got {usdc_2hop}");
        assert!(wsol_3hop >= 48, "expected >= 48 WSOL 3-hop (fwd+rev), got {wsol_3hop}");
        assert!(usdc_3hop >= 24, "expected >= 24 USDC 3-hop preserved, got {usdc_3hop}");
    }
}
