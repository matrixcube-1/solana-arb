//! `arb-b2b-engine` — Pure-Integer (`0-ULP`, **ZERO `f64`/`f32`**) HFT Black-Box Solver & Kamino V0 Builder.

pub mod blackbox_v0;
pub mod client_tx_decoder;
pub mod exact_int_solver;
pub mod types;

pub use blackbox_v0::{
    compute_dual_rail_fee_split, hydrate_pool_state_ro, read_passive_sysvar_clock_ts,
    solve_best_opportunity_int, solve_best_opportunity_int_with_alts,
    verify_onchain_mint_orientation, BLOCKRAZOR_CANNIBAL_GUARD_MAX_PRIO_LAMPORTS,
    BLOCKRAZOR_GEYSER_MAX_PRIORITY_FEE_LAMPORTS, BLOCKRAZOR_MAX_PRIORITY_FEE_LAMPORTS,
    BLOCKRAZOR_MIN_MEV_BUDGET_LAMPORTS, BLOCKRAZOR_MIN_PRIORITY_FEE_LAMPORTS,
    BLOCKRAZOR_MIN_TIP_LAMPORTS, JITO_MAX_PRIORITY_FEE_LAMPORTS, JITO_MIN_TIP_LAMPORTS,
    MAX_THREE_HOP_EVALS_PER_MINT, SYSVAR_CLOCK_B58,
};
#[cfg(feature = "solana")]
pub use blackbox_v0::{
    compile_v0_message_for_opportunity, compile_v0_message_for_opportunity_with_relay,
    encode_unsigned_sim_v0_base64, solve_and_build_v0,
    solve_and_build_v0_dual_jito_and_blockrazor,
    solve_and_build_v0_dual_jito_and_blockrazor_with_policy, solve_and_build_v0_with_relay,
    solve_and_build_v0_with_relay_and_client_alts,
    solve_and_build_v0_with_tiered_relay_and_client_alts,
    solve_and_build_v0_with_tiered_relay_and_jito_fallback, DualSignedV0Payloads,
};
pub use client_tx_decoder::{
    decode_client_swap_bytes, decode_client_swap_bytes_with_alts, extract_v0_alt_table_keys,
    for_each_v0_alt_resolved_key, simulate_virtual_post_client_swap, DecodedClientSwap,
    JUPITER_V6_PROGRAM,
};
pub use exact_int_solver::{
    calibrate_route_cu_limit, calibrate_route_cu_limit_for_mode, closed_form_cpmm_two_hop_seed_u64,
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
            dynamic_fee_enabled: false,
            trade_fee_rate: fee_rate,
            protocol_fee_rate: 120_000,
            fund_fee_rate: 40_000,
            tick_arrays,
            now: None,
            max_arrays: 3,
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
        use arb_network::ShredDirtySet;
        use arb_quote_exact::store::AccountStore;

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
        let mut store = AccountStore::with_max_slot_lag(2);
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
            &uni, &store, &ShredDirtySet::new(), &warm, Hash::new_unique(),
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
            &uni, &store, &ShredDirtySet::new(), &warm, Hash::new_unique(),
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
        assert_eq!(MAX_THREE_HOP_EVALS_PER_MINT, 24);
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
}
