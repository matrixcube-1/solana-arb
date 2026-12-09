#![no_main]

use arbitrary::Arbitrary;
use arb_b2b_engine::blackbox_v0::solve_and_build_v0;
use arb_b2b_engine::exact_int_solver::{
    closed_form_cpmm_two_hop_seed_u64, kamino_fee_ceil_raw, optimize_route_exact_int,
    priority_fee_lamports_int, SolverConfigInt,
};
use arb_b2b_engine::types::{
    B2bBidPolicy, CuratedPoolMeta, EvalTrigger, ExecutableDex, OfaSubmissionConfig, PoolStateEnum,
    PoolUniverse, DEFAULT_CALIBRATED_REBATE_BPS,
};
use arb_config::KaminoConfig;
use arb_executor::alt_manager::{
    exact_v0_message_size, exact_v0_wire_size_formula, MAX_TX_ACCOUNT_LOCKS, MAX_TX_SIZE,
};
use arb_executor::{kamino_flash, WarmAltSnapshot, WarmAltTable};
use arb_network::ShredDirtySet;
use arb_quote_exact::cp::{CpmmPool, V4Pool};
use arb_quote_exact::pumpswap::{
    self, PumpSwapPool, PUMPSWAP_FEE_CONFIG_STR, PUMPSWAP_GLOBAL_CONFIG_STR,
};
use arb_quote_exact::store::AccountStore;
use arb_quote_exact::ExactPool;
use libfuzzer_sys::fuzz_target;
use solana_sdk::hash::Hash;
use solana_sdk::message::VersionedMessage;
use solana_sdk::pubkey::Pubkey;
use solana_sdk::signature::Signer;
use solana_sdk::transaction::VersionedTransaction;
use std::str::FromStr;
use std::sync::Arc;

#[derive(Arbitrary, Debug)]
struct SolverV0FuzzInput {
    r0_in: u64,
    r0_out: u64,
    r1_in: u64,
    r1_out: u64,
    fee_num_0: u16,
    fee_ppm_1: u16,
    max_borrow_wsol: u64,
    policy_sel: u8,
    priority_micro: u32,
    cu_cap: u32,
    cold_tail: bool,
    alt_w: Vec<u8>,
    alt_r: Vec<u8>,
}

fn make_token_acct(mint: Pubkey, owner: Pubkey, amount: u64) -> Vec<u8> {
    let mut d = vec![0u8; 165];
    d[..32].copy_from_slice(mint.as_ref());
    d[32..64].copy_from_slice(owner.as_ref());
    d[64..72].copy_from_slice(&amount.to_le_bytes());
    d[108] = 1;
    d
}

fuzz_target!(|input: SolverV0FuzzInput| {
    let w: Vec<usize> = input.alt_w.iter().take(4).map(|b| usize::from(*b % 64)).collect();
    let r: Vec<usize> = input.alt_r.iter().take(4).map(|b| usize::from(*b % 64)).collect();
    let counts: Vec<(usize, usize)> = w.iter().copied().zip(r.iter().copied()).collect();
    let _ = exact_v0_wire_size_formula(1, 8, &[3, 8, 13], &[16, 17, 24], &counts);

    let r0_in = input.r0_in.max(1_000_000);
    let r0_out = input.r0_out.max(1_000_000);
    let r1_in = input.r1_in.max(1_000_000);
    let r1_out = input.r1_out.max(1_000_000);
    let f0_num = u64::from(input.fee_num_0 % 4_000);
    let f1_ppm = u64::from(input.fee_ppm_1) * 10;

    let _ = closed_form_cpmm_two_hop_seed_u64(
        r0_in,
        r0_out,
        (f0_num * 100) as u32,
        r1_in,
        r1_out,
        f1_ppm as u32,
        10,
        input.max_borrow_wsol.max(10_000),
    );
    let _ = kamino_fee_ceil_raw(input.max_borrow_wsol, 10);
    let _ = priority_fee_lamports_int(input.cu_cap, u64::from(input.priority_micro));

    let wsol = Pubkey::from_str("So11111111111111111111111111111111111111112").unwrap();
    let usdc = Pubkey::from_str("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v").unwrap();
    let meme = Pubkey::new_from_array([0x33u8; 32]);
    let spl_prog = Pubkey::from_str("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA").unwrap();
    let p0 = Pubkey::new_from_array([0x10u8; 32]);
    let p1 = Pubkey::new_from_array([0x20u8; 32]);
    let v0a = Pubkey::new_from_array([0x11u8; 32]);
    let v0b = Pubkey::new_from_array([0x12u8; 32]);
    let v1a = Pubkey::new_from_array([0x21u8; 32]);
    let v1b = Pubkey::new_from_array([0x22u8; 32]);
    let cfg1 = Pubkey::new_from_array([0x23u8; 32]);
    let obs1 = Pubkey::new_from_array([0x24u8; 32]);
    let revshare = Pubkey::new_from_array([0x44u8; 32]);

    let universe = PoolUniverse::from_curated_pools(
        1,
        500_000_000,
        vec![
            CuratedPoolMeta {
                pool_pk: p0,
                pool_b58: p0.to_string(),
                dex: ExecutableDex::RaydiumV4,
                program_id: ExecutableDex::RaydiumV4.program_id_str().parse().unwrap(),
                token_a_mint: wsol,
                token_b_mint: meme,
                token_a_program: spl_prog,
                token_b_program: spl_prog,
                decimals_a: 9,
                decimals_b: 6,
                vault_a: Some(v0a),
                vault_b: Some(v0b),
                amm_config: None,
                prewarmed_arrays: vec![],
                base_fee_ppm: (f0_num * 100) as u32,
                empirical_leg_cu_p99: 40_000,
                mev_score_scaled: 900_000,
            },
            CuratedPoolMeta {
                pool_pk: p1,
                pool_b58: p1.to_string(),
                dex: ExecutableDex::RaydiumCpmm,
                program_id: ExecutableDex::RaydiumCpmm.program_id_str().parse().unwrap(),
                token_a_mint: meme,
                token_b_mint: wsol,
                token_a_program: spl_prog,
                token_b_program: spl_prog,
                decimals_a: 6,
                decimals_b: 9,
                vault_a: Some(v1a),
                vault_b: Some(v1b),
                amm_config: Some(cfg1),
                prewarmed_arrays: vec![],
                base_fee_ppm: f1_ppm as u32,
                empirical_leg_cu_p99: 45_000,
                mev_score_scaled: 900_000,
            },
        ],
        wsol,
        usdc,
        DEFAULT_CALIBRATED_REBATE_BPS,
    );

    let cfg = SolverConfigInt {
        max_borrow_wsol_raw: input.max_borrow_wsol.max(10_000),
        max_cu_limit: input.cu_cap.clamp(220_000, 1_400_000),
        ..SolverConfigInt::default()
    };
    let policy = match input.policy_sel % 4 {
        0 => B2bBidPolicy::SelfOriginatingOfa(OfaSubmissionConfig::FullAtomicCapture {
            priority_micro_lamports: u64::from(input.priority_micro % 20_000),
            rev_recv_address: revshare,
        }),
        1 => B2bBidPolicy::SealedCalibrated {
            rebate_bps_by_class: DEFAULT_CALIBRATED_REBATE_BPS,
            revshare_recipient: revshare,
        },
        2 => B2bBidPolicy::FixedBilateral {
            partner_rebate_bps: 7_500,
            revshare_recipient: revshare,
        },
        _ => B2bBidPolicy::VisibleOutbid {
            current_best_bid_lamports: 10_000,
            min_increment_lamports: 1_000,
            max_rebate_bps: 9_000,
            revshare_recipient: revshare,
        },
    };

    let s0 = PoolStateEnum::Core(Arc::new(ExactPool::RaydiumV4(V4Pool {
        status: 6,
        swap_fee_numerator: f0_num,
        swap_fee_denominator: 10_000,
        need_take_pnl_coin: 0,
        need_take_pnl_pc: 0,
        pool_open_time: 0,
        coin_vault_amount: r0_in,
        pc_vault_amount: r0_out,
        now: None,
    })));
    let s1 = PoolStateEnum::Core(Arc::new(ExactPool::RaydiumCpmm(CpmmPool {
        amm_config: cfg1.to_bytes(),
        status: 0,
        protocol_fees_token_0: 0,
        protocol_fees_token_1: 0,
        fund_fees_token_0: 0,
        fund_fees_token_1: 0,
        creator_fees_token_0: 0,
        creator_fees_token_1: 0,
        open_time: 0,
        creator_fee_on: 0,
        enable_creator_fee: false,
        token_0_is_2022: false,
        token_1_is_2022: false,
        verified_zero_fee_2022: false,
        trade_fee_rate: f1_ppm,
        protocol_fee_rate: 120_000,
        fund_fee_rate: 40_000,
        creator_fee_rate: 0,
        vault_0: r1_in,
        vault_1: r1_out,
        now: None,
    })));

    if let Some(routes) = universe.routes_by_mint.get(&meme) {
        if let Some(opp) = optimize_route_exact_int(&universe, &routes[0], 500_000_000, &wsol, &cfg, &policy, |pid| {
            if pid == 0 { s0.clone() } else { s1.clone() }
        }) {
            let last = opp.legs.last().unwrap();
            assert!(last.expected_out_raw >= last.min_out_raw);
            let floor = opp.flash_borrow_raw
                + opp.kamino_fee_raw
                + opp.base_tx_fee_lamports
                + opp.partner_rebate_lamports
                + cfg.min_net_profit_wsol_raw.max(1);
            assert_eq!(last.min_out_raw, floor);
        }
    }

    // Build real AccountStore + solve_and_build_v0 on bounded V4/CPMM balances
    let mut store = AccountStore::with_max_slot_lag(2);
    let slot = 500_000_000u64;
    let mut p0_raw = vec![0u8; 752];
    p0_raw[0..8].copy_from_slice(&6u64.to_le_bytes());
    p0_raw[176..184].copy_from_slice(&f0_num.to_le_bytes());
    p0_raw[184..192].copy_from_slice(&10_000u64.to_le_bytes());
    p0_raw[336..368].copy_from_slice(v0a.as_ref());
    p0_raw[368..400].copy_from_slice(v0b.as_ref());
    p0_raw[400..432].copy_from_slice(wsol.as_ref());
    p0_raw[432..464].copy_from_slice(meme.as_ref());

    let mut p1_raw = vec![0u8; 637];
    p1_raw[..8].copy_from_slice(&[247, 237, 227, 245, 215, 195, 222, 70]);
    p1_raw[8..40].copy_from_slice(cfg1.as_ref());
    p1_raw[72..104].copy_from_slice(v1a.as_ref());
    p1_raw[104..136].copy_from_slice(v1b.as_ref());
    p1_raw[168..200].copy_from_slice(meme.as_ref());
    p1_raw[200..232].copy_from_slice(wsol.as_ref());
    p1_raw[232..264].copy_from_slice(spl_prog.as_ref());
    p1_raw[264..296].copy_from_slice(spl_prog.as_ref());
    p1_raw[296..328].copy_from_slice(obs1.as_ref());

    let mut cfg_raw = vec![0u8; 116];
    cfg_raw[..8].copy_from_slice(&[218, 244, 33, 104, 203, 203, 43, 111]);
    cfg_raw[12..20].copy_from_slice(&f1_ppm.to_le_bytes());

    store.upsert(p0.to_bytes(), slot, &p0_raw);
    store.upsert(v0a.to_bytes(), slot, &make_token_acct(wsol, p0, r0_in));
    store.upsert(v0b.to_bytes(), slot, &make_token_acct(meme, p0, r0_out));
    store.upsert(p1.to_bytes(), slot, &p1_raw);
    store.upsert(cfg1.to_bytes(), slot, &cfg_raw);
    store.upsert(v1a.to_bytes(), slot, &make_token_acct(meme, p1, r1_in));
    store.upsert(v1b.to_bytes(), slot, &make_token_acct(wsol, p1, r1_out));
    let _ = (PumpSwapPool::from_accounts, PUMPSWAP_FEE_CONFIG_STR, PUMPSWAP_GLOBAL_CONFIG_STR, pumpswap::POOL_DISC);

    let kp = solana_sdk::signer::keypair::keypair_from_seed(&[0x77u8; 32]).unwrap();
    let kamino = kamino_flash::real::build_reserve_pair_for_payer(&kp.pubkey(), &KaminoConfig::default()).unwrap();
    let mut tbl = WarmAltTable::new(Pubkey::new_from_array([0x55u8; 32]).to_string());
    let warm_keys = [
        p0, v0a, v0b, p1, v1a, v1b, cfg1, obs1, meme, wsol,
        Pubkey::from_str(&kamino.wsol.lending_market).unwrap(),
        Pubkey::from_str(&kamino.wsol.lending_market_authority).unwrap(),
        Pubkey::from_str(&kamino.wsol.reserve).unwrap(),
        Pubkey::from_str(&kamino.wsol.reserve_source_liquidity).unwrap(),
        Pubkey::from_str(&kamino.wsol.reserve_liquidity_fee_receiver).unwrap(),
        Pubkey::from_str(&kamino.wsol.user_destination_liquidity).unwrap(),
    ];
    let warm_strs: Vec<String> = warm_keys.iter().map(ToString::to_string).collect();
    tbl.append_extended_batch(&warm_strs, slot - 1);
    if input.cold_tail {
        tbl.append_extended_batch(&[Pubkey::new_from_array([0x66u8; 32]).to_string()], slot);
    }
    let warm_snap = WarmAltSnapshot { tables: vec![tbl] };
    let dirty = ShredDirtySet::new();

    if let Some(payload) = solve_and_build_v0(
        &EvalTrigger::MintUpdated { mint: meme, policy },
        &universe,
        &store,
        &dirty,
        &warm_snap,
        Hash::new_from_array([0x88u8; 32]),
        &kamino,
        &kp,
        &wsol,
        &usdc,
        &cfg,
        2,
        2,
        None,
    ) {
        assert!(payload.raw_tx_bytes.len() <= MAX_TX_SIZE);
        let vtx: VersionedTransaction = bincode::deserialize(&payload.raw_tx_bytes).unwrap();
        let VersionedMessage::V0(ref msg) = vtx.message else {
            panic!("solve_and_build_v0 emitted non-V0 message");
        };
        assert_eq!(exact_v0_message_size(msg), payload.raw_tx_bytes.len());
        let locks = msg.account_keys.len()
            + msg
                .address_table_lookups
                .iter()
                .map(|l| l.writable_indexes.len() + l.readonly_indexes.len())
                .sum::<usize>();
        assert!(locks <= MAX_TX_ACCOUNT_LOCKS);
        let max_warm = warm_snap.tables[0].warm_prefix_len(slot);
        for lut in &msg.address_table_lookups {
            for &idx in lut.writable_indexes.iter().chain(lut.readonly_indexes.iter()) {
                assert!(usize::from(idx) < max_warm, "Cold ALT entry used!");
            }
        }
    }
});
