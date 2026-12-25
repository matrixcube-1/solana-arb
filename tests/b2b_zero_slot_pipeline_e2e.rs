#![cfg(feature = "solana")]

//! Cross-crate internal E2E verification for the B2B Zero-Slot Frankfurt pipeline:
//! 1. `blackbox_v0` + `arb-executor::pinocchio_router` wire contract -> `arb-svm-sim` (`LiteSVM`,
//!    using the real `arb_pinocchio_router.so` when present on Linux or `PINOCCHIO_ROUTER_ELF_PATH` is set).
//! 2. `AccountStore` anti-state-tearing -> `solve_and_build_v0_multi_rail_with_router` (Geyser & ShredStream)
//!    -> `arb_network::erpc_swqos::precheck_signed_tx` (`0` tip leak + `max_priority_fee_lamports` cap).
//! 3. `LeaderScheduleTracker` decoupled SWQoS vs BlockRazor vs Jito multi-rail eligibility matrix
//!    + `RiskManager::record_collateral_fee_loss` (`0.25 SOL` safety guards).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use arb_b2b_engine::{
    priority_fee_lamports_int, recalibrate_and_sign_v1_payload,
    solve_and_build_v0_multi_rail_stage2a, solve_and_build_v0_multi_rail_with_router, B2bBidPolicy,
    CuratedPoolMeta, EvalTrigger, ExecutableDex, OfaSubmissionConfig, PoolUniverse, SolverConfigInt,
    Stage2aExecutionPolicy, SwqosBuildConfig, DEFAULT_CALIBRATED_REBATE_BPS,
};
use arb_executor::{kamino_flash, WarmAltSnapshot};
use arb_gate::RiskManager;
use arb_network::{
    erpc_swqos::precheck_signed_tx,
    erpc_tip_recipient_bytes,
    leader_schedule::{
        ErpcLeaderSlot, LeaderGeoFallback, LeaderScheduleSnapshot, LeaderScheduleTracker,
    },
    ShredDirtySet,
};
use arb_quote_exact::store::AccountStore;
use arb_svm_sim::{InRamSvmOutcome, InRamSvmSimulator};
use solana_sdk::{
    hash::Hash,
    instruction::{AccountMeta, Instruction},
    message::{v0::Message as V0Message, VersionedMessage},
    pubkey::Pubkey,
    signature::{keypair_from_seed, Keypair, Signer},
    transaction::VersionedTransaction,
};

const WSOL_MINT: Pubkey = solana_sdk::pubkey!("So11111111111111111111111111111111111111112");
const USDC_MINT: Pubkey = solana_sdk::pubkey!("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v");
const SPL_TOKEN_ID: Pubkey = solana_sdk::pubkey!("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
const ATA_PROG_ID: Pubkey = solana_sdk::pubkey!("ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL");

fn derive_ata(owner: &Pubkey, mint: &Pubkey) -> Pubkey {
    Pubkey::find_program_address(
        &[owner.as_ref(), SPL_TOKEN_ID.as_ref(), mint.as_ref()],
        &ATA_PROG_ID,
    )
    .0
}

fn spl_token_account_bytes(mint: &Pubkey, owner: &Pubkey, amount: u64) -> Vec<u8> {
    let mut data = vec![0u8; 165];
    data[0..32].copy_from_slice(mint.as_ref());
    data[32..64].copy_from_slice(owner.as_ref());
    data[64..72].copy_from_slice(&amount.to_le_bytes());
    data[108] = 1; // Initialized
    data
}

fn make_raydium_v4_pool(
    pool_pk: Pubkey,
    va: Pubkey,
    vb: Pubkey,
    coin_mint: Pubkey,
    pc_mint: Pubkey,
    c_amt: u64,
    pc_amt: u64,
) -> (CuratedPoolMeta, Vec<u8>, Vec<u8>, Vec<u8>) {
    let mut raw = vec![0u8; 752];
    raw[0..8].copy_from_slice(&1u64.to_le_bytes()); // Open/active status
    raw[336..368].copy_from_slice(va.as_ref());
    raw[368..400].copy_from_slice(vb.as_ref());
    raw[400..432].copy_from_slice(coin_mint.as_ref());
    raw[432..464].copy_from_slice(pc_mint.as_ref());
    raw[176..184].copy_from_slice(&25u64.to_le_bytes()); // 25 bps swap fee
    raw[184..192].copy_from_slice(&10_000u64.to_le_bytes());
    let sa = spl_token_account_bytes(&coin_mint, &pool_pk, c_amt);
    let sb = spl_token_account_bytes(&pc_mint, &pool_pk, pc_amt);
    let meta = CuratedPoolMeta {
        pool_pk,
        pool_b58: pool_pk.to_string(),
        dex: ExecutableDex::RaydiumV4,
        program_id: ExecutableDex::RaydiumV4.program_id_str().parse().unwrap(),
        token_a_mint: coin_mint,
        token_b_mint: pc_mint,
        token_a_program: SPL_TOKEN_ID,
        token_b_program: SPL_TOKEN_ID,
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
}

fn setup_two_pool_fixture(
    slot: u64,
    c_amt_a: u64,
    pc_amt_a: u64,
    c_amt_b: u64,
    pc_amt_b: u64,
    torn_vault_slot: bool,
) -> (
    Keypair,
    Pubkey,
    PoolUniverse,
    AccountStore,
    arb_executor::KaminoReservePair,
    CuratedPoolMeta,
) {
    let payer = keypair_from_seed(&[0x44u8; 32]).unwrap();
    let meme = Pubkey::new_unique();
    let p_a = Pubkey::new_unique();
    let p_b = Pubkey::new_unique();
    let va0 = Pubkey::new_unique();
    let vb0 = Pubkey::new_unique();
    let va1 = Pubkey::new_unique();
    let vb1 = Pubkey::new_unique();

    let (m0, r0, va0_d, vb0_d) =
        make_raydium_v4_pool(p_a, va0, vb0, WSOL_MINT, meme, c_amt_a, pc_amt_a);
    let (m1, r1, va1_d, vb1_d) =
        make_raydium_v4_pool(p_b, va1, vb1, WSOL_MINT, meme, c_amt_b, pc_amt_b);
    let m0_clone = m0.clone();

    let uni = PoolUniverse::from_curated_pools(
        1,
        slot,
        vec![m0, m1],
        WSOL_MINT,
        USDC_MINT,
        DEFAULT_CALIBRATED_REBATE_BPS,
    );

    let v4_owner: [u8; 32] = ExecutableDex::RaydiumV4
        .program_id_str()
        .parse::<Pubkey>()
        .unwrap()
        .to_bytes();
    let spl_owner = SPL_TOKEN_ID.to_bytes();
    let sys_owner = solana_sdk::system_program::ID.to_bytes();

    let mut store = AccountStore::with_max_slot_lag(2);
    let wsol_ata = derive_ata(&payer.pubkey(), &WSOL_MINT);
    let meme_ata = derive_ata(&payer.pubkey(), &meme);
    for pk in [p_a, p_b, va0, vb0, va1, vb1, payer.pubkey(), wsol_ata, meme_ata] {
        store.track(pk.to_bytes());
    }
    store.upsert_with_full_meta(payer.pubkey().to_bytes(), slot, 1, None, sys_owner, 250_000_000, &[]);
    store.upsert_with_full_meta(
        wsol_ata.to_bytes(),
        slot,
        1,
        None,
        spl_owner,
        2_039_280,
        &spl_token_account_bytes(&WSOL_MINT, &payer.pubkey(), 45_000_000),
    );
    store.upsert_with_full_meta(
        meme_ata.to_bytes(),
        slot,
        1,
        None,
        spl_owner,
        2_039_280,
        &spl_token_account_bytes(&meme, &payer.pubkey(), 0),
    );

    let sig_a = [0xAAu8; 8];
    let sig_b = [0xBBu8; 8];
    store.upsert_with_full_meta(p_a.to_bytes(), slot, 10, Some(sig_a), v4_owner, 5_000_000, &r0);
    store.upsert_with_full_meta(va0.to_bytes(), slot, 11, Some(sig_a), spl_owner, 2_039_280, &va0_d);
    store.upsert_with_full_meta(vb0.to_bytes(), slot, 12, Some(sig_a), spl_owner, 2_039_280, &vb0_d);

    store.upsert_with_full_meta(p_b.to_bytes(), slot, 20, Some(sig_b), v4_owner, 5_000_000, &r1);
    store.upsert_with_full_meta(va1.to_bytes(), slot, 21, Some(sig_b), spl_owner, 2_039_280, &va1_d);
    // Simulate a torn sibling write on vb1 when requested (slot + 1 and different txn_sig)
    let vb1_slot = if torn_vault_slot { slot + 1 } else { slot };
    let vb1_sig = if torn_vault_slot { [0xCCu8; 8] } else { sig_b };
    store.upsert_with_full_meta(vb1.to_bytes(), vb1_slot, 22, Some(vb1_sig), spl_owner, 2_039_280, &vb1_d);

    store.advance_watermark(if torn_vault_slot { slot + 1 } else { slot });

    let kamino = kamino_flash::real::build_reserve_pair_for_payer(
        &payer.pubkey(),
        &arb_config::KaminoConfig::default(),
    )
    .expect("kamino reserves");
    (payer, meme, uni, store, kamino, m0_clone)
}

fn resolve_router_elf_path() -> Option<PathBuf> {
    if let Ok(explicit) = std::env::var("PINOCCHIO_ROUTER_ELF_PATH") {
        let trimmed = explicit.trim();
        if !trimmed.is_empty() {
            let p = PathBuf::from(trimmed);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    [
        root.join("crates/arb-pinocchio-router/target/deploy/arb_pinocchio_router.so"),
        PathBuf::from("/var/lib/solana-arb/programs/arb_pinocchio_router.so"),
    ]
    .into_iter()
    .find(|p| p.is_file())
}

#[test]
fn e2e_pinocchio_router_wire_contract_and_litesvm_handoff() {
    let (payer, meme, uni, store, kamino, _m0) = setup_two_pool_fixture(
        500,
        800_000_000,
        800_000_000,
        700_000_000,
        800_000_000,
        false,
    );
    let router_pk = Pubkey::new_unique();
    let warm = WarmAltSnapshot::default();
    let dirty = ShredDirtySet::new();
    let policy = B2bBidPolicy::SelfOriginatingOfa(OfaSubmissionConfig::FullAtomicCapture {
        rev_recv_address: payer.pubkey(),
        priority_micro_lamports: 0,
    });

    for (mode_label, own_wsol_balance) in [("own_wsol", 45_000_000u64), ("kamino", 0u64)] {
        let cfg = SolverConfigInt {
            max_borrow_wsol_raw: 1_000_000_000,
            own_wsol_balance_raw: own_wsol_balance,
            min_net_profit_wsol_raw: 15_000,
            pinocchio_router_enabled: true,
            inline_close_wsol_ata: own_wsol_balance == 0,
            max_priority_fee_lamports: 35_000,
            relay_tip_share_bps: 8_500,
            relay_tip_min_protocol_lamports: 1_000,
            relay_tip_max_lamports: 500_000_000,
            ..SolverConfigInt::default()
        };

        let res = solve_and_build_v0_multi_rail_with_router(
            &EvalTrigger::MintUpdated { mint: meme, policy },
            &uni,
            &store,
            &dirty,
            &warm,
            &[],
            Hash::new_unique(),
            &kamino,
            &payer,
            &WSOL_MINT,
            &USDC_MINT,
            &cfg,
            2,
            2,
            None,
            None,
            None,
            false,
            Some(Some((3, 35_000))),
            Some(SwqosBuildConfig {
                enabled: true,
                tip_account: None,
                min_tip_lamports: 0,
                policy_override: Some(Some((3, 35_000))),
                max_priority_fee_lamports: Some(35_000),
                ..SwqosBuildConfig::default()
            }),
            Some(router_pk),
        )
        .unwrap_or_else(|| panic!("{mode_label} must build tx_swqos"));

        let tx_sw = res.tx_swqos.expect("tx_swqos must be present");
        assert!(tx_sw.raw_tx_bytes.len() <= 1232, "V0 TX <= 1232 B");
        precheck_signed_tx(&tx_sw.raw_tx_bytes)
            .expect("erpc_sdk::swqos::check_transaction must accept compiled Pinocchio V0 TX");

        // Verify exact Pinocchio 28B header + 2 leg descriptors embedded in V0 TX
        let vtx: VersionedTransaction = bincode::deserialize(&tx_sw.raw_tx_bytes).unwrap();
        let VersionedMessage::V0(ref msg) = vtx.message else {
            panic!("expected V0 message");
        };
        let router_ix = msg
            .instructions
            .iter()
            .find(|ix| msg.account_keys[usize::from(ix.program_id_index)] == router_pk)
            .expect("Pinocchio router instruction must exist in V0 TX");
        let wire = &router_ix.data;
        assert!(wire.len() >= 28, "header >= 28B");
        assert_eq!(wire[0], 1, "version == 1");
        let expected_flag = if own_wsol_balance > 0 { 0u8 } else { 1u8 };
        assert_eq!(wire[1] & 1, expected_flag, "FLAG_KAMINO_MODE mismatch for {mode_label}");
        assert_eq!(wire[2], 2, "n_legs == 2");
        let amount_in = u64::from_le_bytes(wire[4..12].try_into().unwrap());
        let min_gross_delta = u64::from_le_bytes(wire[12..20].try_into().unwrap());
        let repay_total = u64::from_le_bytes(wire[20..28].try_into().unwrap());
        assert_eq!(amount_in, tx_sw.opportunity.flash_borrow_raw);
        assert!(min_gross_delta > 0);
        if own_wsol_balance > 0 {
            assert_eq!(repay_total, 0);
        } else {
            assert!(repay_total >= amount_in);
        }

        // Decode leg descriptors cleanly
        let mut cursor = 28usize;
        for leg in 0..2 {
            assert!(wire.len() >= cursor + 14, "leg {leg} header fits");
            let variant = wire[cursor];
            let acct_count = usize::from(wire[cursor + 13]);
            assert_eq!(variant, 0, "RaydiumV4 variant == 0");
            assert!(acct_count >= 8 && acct_count <= 32);
            cursor += 14 + acct_count;
        }
        assert_eq!(cursor, wire.len(), "exact wire byte length match");

        // Hand off raw bytes straight into InRamSvmSimulator
        let sim = InRamSvmSimulator::new_empty();
        if let Some(elf_path) = resolve_router_elf_path() {
            sim.load_program_elf_from_path(router_pk, &elf_path)
                .expect("load real Pinocchio sBPF ELF");
            // With real router ELF loaded but Raydium V4 DEX ELF unloaded, simulation must execute
            // router parsing & fail closed at CPI with IncompleteState (NEVER Custom(1024) wire reject!).
            let out = sim.simulate_v0_bytes_from_store_with_payer_lamports(
                &tx_sw.raw_tx_bytes,
                &store,
                &[],
                u64::from(cfg.max_cu_limit),
                250_000_000,
            );
            assert!(
                !matches!(&out, InRamSvmOutcome::RuntimeError { err, .. } if err.contains("Custom(1024)")),
                "compiled blackbox_v0 wire payload must never trigger sBPF Custom(1024): {out:?}"
            );
            assert!(
                matches!(out, InRamSvmOutcome::IncompleteState { .. }),
                "unloaded DEX CPI must degrade to IncompleteState when real .so router is loaded, got {out:?}"
            );
        } else {
            let out = sim.simulate_v0_bytes_from_store_with_payer_lamports(
                &tx_sw.raw_tx_bytes,
                &store,
                &[],
                u64::from(cfg.max_cu_limit),
                250_000_000,
            );
            assert!(
                matches!(out, InRamSvmOutcome::IncompleteState { .. }),
                "unloaded router must fail closed with IncompleteState, got {out:?}"
            );
        }
    }
}

#[test]
fn e2e_anti_state_tearing_to_solver_and_swqos_zero_tip_precheck() {
    let slot = 600u64;
    let router_pk = Pubkey::new_unique();
    let warm = WarmAltSnapshot::default();
    let dirty = ShredDirtySet::new();
    let jito_tip = Pubkey::new_unique();
    let br_tip = Pubkey::new_unique();
    let erpc_tip = Pubkey::new_from_array(erpc_tip_recipient_bytes(0));
    let sys_prog = solana_sdk::system_program::id();

    let cfg = SolverConfigInt {
        max_borrow_wsol_raw: 1_000_000_000,
        own_wsol_balance_raw: 45_000_000,
        min_net_profit_wsol_raw: 15_000,
        pinocchio_router_enabled: true,
        inline_close_wsol_ata: false,
        max_priority_fee_lamports: 35_000,
        relay_tip_share_bps: 8_500,
        relay_tip_min_protocol_lamports: 1_000,
        relay_tip_max_lamports: 500_000_000,
        ..SolverConfigInt::default()
    };

    // 1. Torn vault batch MUST fail closed (`None`)
    let (payer_torn, meme_torn, uni_torn, store_torn, kamino_torn, _) = setup_two_pool_fixture(
        slot,
        10_000_000_000,
        10_000_000_000,
        6_000_000_000,
        10_000_000_000,
        true,
    );
    let policy_torn = B2bBidPolicy::SelfOriginatingOfa(OfaSubmissionConfig::FullAtomicCapture {
        rev_recv_address: payer_torn.pubkey(),
        priority_micro_lamports: 0,
    });
    let torn_out = solve_and_build_v0_multi_rail_with_router(
        &EvalTrigger::MintUpdated {
            mint: meme_torn,
            policy: policy_torn,
        },
        &uni_torn,
        &store_torn,
        &dirty,
        &warm,
        &[],
        Hash::new_unique(),
        &kamino_torn,
        &payer_torn,
        &WSOL_MINT,
        &USDC_MINT,
        &cfg,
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
            policy_override: Some(Some((3, 35_000))),
            max_priority_fee_lamports: Some(35_000),
            ..SwqosBuildConfig::default()
        }),
        Some(router_pk),
    );
    assert!(torn_out.is_none(), "torn vault state must fail closed");

    // 2. Atomic batch succeeds on both Geyser (`MintUpdated`) and ShredStream (`PreBlockClientSwap`)
    let (payer, meme, uni, store, kamino, m0) = setup_two_pool_fixture(
        slot,
        10_000_000_000,
        10_000_000_000,
        6_000_000_000,
        10_000_000_000,
        false,
    );
    let policy = B2bBidPolicy::SelfOriginatingOfa(OfaSubmissionConfig::FullAtomicCapture {
        rev_recv_address: payer.pubkey(),
        priority_micro_lamports: 0,
    });

    // Build a valid Raydium V4 `swapBaseInV2` client swap TX against pool m0 (WSOL -> meme)
    let client_kp = keypair_from_seed(&[0x55u8; 32]).unwrap();
    let client_src = derive_ata(&client_kp.pubkey(), &WSOL_MINT);
    let client_dst = derive_ata(&client_kp.pubkey(), &meme);
    let mut client_ix_data = Vec::with_capacity(17);
    client_ix_data.push(16u8); // swapBaseInV2
    client_ix_data.extend_from_slice(&50_000_000u64.to_le_bytes());
    client_ix_data.extend_from_slice(&1u64.to_le_bytes());
    let client_ix = Instruction {
        program_id: m0.program_id,
        accounts: vec![
            AccountMeta::new_readonly(SPL_TOKEN_ID, false),
            AccountMeta::new(m0.pool_pk, false),
            AccountMeta::new_readonly(Pubkey::new_unique(), false),
            AccountMeta::new(m0.vault_a.unwrap(), false),
            AccountMeta::new(m0.vault_b.unwrap(), false),
            AccountMeta::new(client_src, false),
            AccountMeta::new(client_dst, false),
            AccountMeta::new_readonly(client_kp.pubkey(), true),
        ],
        data: client_ix_data,
    };
    let client_msg = V0Message::try_compile(&client_kp.pubkey(), &[client_ix], &[], Hash::new_unique()).unwrap();
    let client_tx = VersionedTransaction::try_new(VersionedMessage::V0(client_msg), &[&client_kp]).unwrap();
    let client_tx_bytes = bincode::serialize(&client_tx).unwrap();

    for (label, trigger, k_ev, mode_cap) in [
        ("geyser", EvalTrigger::MintUpdated { mint: meme, policy }, 3u64, 35_000u64),
        (
            "shred",
            EvalTrigger::PreBlockClientSwap {
                client_tx_bytes: &client_tx_bytes,
                policy,
            },
            2u64,
            350_000u64, // Simulate raw Shred mode_cap before `max_priority_fee_lamports` clamp!
        ),
    ] {
        let out = solve_and_build_v0_multi_rail_with_router(
            &trigger,
            &uni,
            &store,
            &dirty,
            &warm,
            &[],
            Hash::new_unique(),
            &kamino,
            &payer,
            &WSOL_MINT,
            &USDC_MINT,
            &cfg,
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
                policy_override: Some(Some((k_ev, mode_cap))),
                max_priority_fee_lamports: Some(35_000),
                ..SwqosBuildConfig::default()
            }),
            Some(router_pk),
        )
        .unwrap_or_else(|| panic!("{label} build must succeed"));

        let sw = out.tx_swqos.expect("tx_swqos must be emitted");
        precheck_signed_tx(&sw.raw_tx_bytes)
            .unwrap_or_else(|e| panic!("{label} tx_swqos failed erpc_sdk precheck: {e}"));
        assert_eq!(sw.opportunity.relay_tip_lamports, 0, "{label} must keep 0 tip");
        let prio_lamports = priority_fee_lamports_int(
            sw.opportunity.calibrated_cu_limit,
            sw.opportunity.priority_micro_lamports,
        );
        assert!(
            prio_lamports > 0 && prio_lamports <= 35_000,
            "{label} tx_swqos priority fee ({prio_lamports} L) must respect 35_000 L cap"
        );
        let vtx: VersionedTransaction = bincode::deserialize(&sw.raw_tx_bytes).unwrap();
        let VersionedMessage::V0(msg) = vtx.message else {
            panic!("V0");
        };
        assert!(!msg.account_keys.contains(&jito_tip));
        assert!(!msg.account_keys.contains(&br_tip));
        assert!(!msg.account_keys.contains(&erpc_tip));
        assert!(
            !msg.instructions
                .iter()
                .any(|ix| msg.account_keys[usize::from(ix.program_id_index)] == sys_prog),
            "{label} 0-tip tx_swqos must contain zero SystemProgram transfers"
        );
    }
}

#[test]
fn e2e_leader_schedule_multi_rail_matrix_and_risk_collision_accounting() {
    let tracker = LeaderScheduleTracker::new();
    let mut jito = HashSet::new();
    jito.insert("EuJito".to_string());
    jito.insert("EuIcmpBlocked".to_string());

    tracker.update(LeaderScheduleSnapshot {
        start_slot: 1000,
        slot_leaders: vec![
            "EuJito".into(),        // 1000
            "EuNonJito".into(),     // 1001
            "UsEastMid".into(),     // 1002
            "ApacFar".into(),       // 1003
            "EuIcmpBlocked".into(), // 1004 (icmpReplied=false, sentinel ms=9999, geo=Local)
        ],
        jito_identities: jito,
        updated_at_ms: 1,
    });
    let mut rtts = HashMap::new();
    rtts.insert("EuJito".into(), 12_000);
    rtts.insert("EuNonJito".into(), 18_000);
    rtts.insert("UsEastMid".into(), 55_000);
    rtts.insert("ApacFar".into(), 180_000);
    tracker.update_leader_rtts(rtts);
    tracker.apply_erpc_leader_slots(&[ErpcLeaderSlot {
        slot: 1004,
        identity: "EuIcmpBlocked".into(),
        rtt_us: None,
        leader_region: Some("frankfurt".into()),
        geo_fallback: Some(LeaderGeoFallback::Local),
    }]);

    // Local EU Jito (1000) & ICMP-blocked EU (1004): SWQoS open; Jito follows jito_identities.
    assert_eq!(tracker.arrival_leader_swqos_ev_k(1000, 80, 400, false), Some(3));
    assert_eq!(tracker.is_jito_arrival_slot(1000, 80, 400), Some(true));
    assert_eq!(tracker.arrival_leader_swqos_ev_k(1001, 80, 400, false), Some(3));
    assert_eq!(tracker.is_jito_arrival_slot(1001, 80, 400), Some(false));
    assert_eq!(tracker.arrival_leader_swqos_ev_k(1004, 80, 400, false), Some(3));

    // Mid US-East (1002): SWQoS serves BOTH Shred & Geyser, while BlockRazor gates Geyser.
    assert_eq!(tracker.arrival_leader_swqos_ev_k(1002, 160, 400, true), Some(4));
    assert_eq!(tracker.arrival_leader_swqos_ev_k(1002, 180, 400, false), Some(5));
    assert_eq!(tracker.arrival_leader_br_ev_k(1002, 180, 400, false), None);

    // Far APAC (1003): SWQoS allows early Shred (<= 120ms -> k=6) and blocks Geyser.
    assert_eq!(tracker.arrival_leader_swqos_ev_k(1003, 100, 400, true), Some(6));
    assert_eq!(tracker.arrival_leader_swqos_ev_k(1003, 100, 400, false), None);

    // Verify 0.25 SOL RiskManager collateral collision loss tracking
    let mut rm = RiskManager::new(0.25, 0.030, 5, 10_000);
    rm.set_max_daily_loss(0.025);
    rm.set_max_revert_rate_pct(20.0);

    // 10 collateral fee burns (0.002 SOL each) must accumulate toward max_daily_loss_sol
    // without falsely incrementing revert_rate or consecutive_failures.
    for i in 1..=10 {
        let bal = 0.25 - (i as f64) * 0.002;
        rm.record_collateral_fee_loss(0.002, bal);
        assert!(rm.can_trade().0, "step {i}: 0.020 <= 0.025");
        assert!(!rm.is_circuit_breaker_tripped());
        assert_eq!(rm.snapshot().total_submitted_cycles, 0);
    }
    rm.record_collateral_fee_loss(0.006, 0.224);
    assert_eq!(rm.can_trade(), (false, "MAX_DAILY_LOSS_REACHED"));
}

#[test]
fn e2e_tx_v1_zero_alt_oversized_v0_twin_through_blackbox_precheck_and_litesvm() {
    let slot = 700u64;
    let meme = Pubkey::new_unique();
    let cpmm_prog: Pubkey = ExecutableDex::RaydiumCpmm.program_id_str().parse().unwrap();
    let payer = keypair_from_seed(&[0x93u8; 32]).unwrap();

    let make_cpmm = |pool_pk: Pubkey,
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
        b[232..264].copy_from_slice(&SPL_TOKEN_ID.to_bytes());
        b[264..296].copy_from_slice(&SPL_TOKEN_ID.to_bytes());
        b[296..328].copy_from_slice(&obs_pk.to_bytes());
        let mut cfg_b = vec![0u8; 236];
        cfg_b[0..8].copy_from_slice(&[218, 244, 33, 104, 203, 203, 43, 111]);
        cfg_b[12..20].copy_from_slice(&2_500u64.to_le_bytes());
        let sa = spl_token_account_bytes(&mint_a, &pool_pk, ra);
        let sb = spl_token_account_bytes(&mint_b, &pool_pk, rb);
        let meta = CuratedPoolMeta {
            pool_pk,
            pool_b58: pool_pk.to_string(),
            dex: ExecutableDex::RaydiumCpmm,
            program_id: cpmm_prog,
            token_a_mint: mint_a,
            token_b_mint: mint_b,
            token_a_program: SPL_TOKEN_ID,
            token_b_program: SPL_TOKEN_ID,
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
    let (m0, r0, c0, d_va0, d_vb0) = make_cpmm(
        p0, cfg0, obs0, va0, vb0, WSOL_MINT, meme, 9, 6, 10_000_000_000, 10_000_000_000,
    );
    let (m1, r1, c1, d_va1, d_vb1) = make_cpmm(
        p1, cfg1, obs1, va1, vb1, meme, USDC_MINT, 6, 6, 10_000_000_000, 15_000_000_000,
    );
    let (m2, r2, c2, d_va2, d_vb2) = make_cpmm(
        p2, cfg2, obs2, va2, vb2, USDC_MINT, WSOL_MINT, 6, 9, 10_000_000_000, 10_000_000_000,
    );
    let uni = PoolUniverse::from_curated_pools(
        1,
        slot,
        vec![m0, m1, m2],
        WSOL_MINT,
        USDC_MINT,
        DEFAULT_CALIBRATED_REBATE_BPS,
    );
    let mut store = AccountStore::with_max_slot_lag(2);
    for (pk, d) in [
        (p0, r0), (cfg0, c0), (va0, d_va0), (vb0, d_vb0),
        (p1, r1), (cfg1, c1), (va1, d_va1), (vb1, d_vb1),
        (p2, r2), (cfg2, c2), (va2, d_va2), (vb2, d_vb2),
    ] {
        store.track(pk.to_bytes());
        store.upsert(pk.to_bytes(), slot, &d);
    }
    store.advance_watermark(slot);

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
    let kamino = arb_executor::KaminoReservePair {
        wsol: mk_kamino(WSOL_MINT),
        usdc: mk_kamino(USDC_MINT),
    };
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

    // 1. 0 ALTs + v0 egress -> None (> 1,232 B)
    assert!(solve_and_build_v0_multi_rail_stage2a(
        &EvalTrigger::MintUpdated { mint: meme, policy },
        &uni,
        &store,
        &ShredDirtySet::new(),
        &WarmAltSnapshot::default(),
        &[],
        Hash::new_unique(),
        &kamino,
        &payer,
        &WSOL_MINT,
        &USDC_MINT,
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
            tx_v1_egress_enabled: false,
            ..SwqosBuildConfig::default()
        }),
        None,
        stage2a,
    )
    .is_none());

    // 2. 0 ALTs + v1 egress -> Some(0x81) with oversized (> 1,232 B) v0 twin!
    let res = solve_and_build_v0_multi_rail_stage2a(
        &EvalTrigger::MintUpdated { mint: meme, policy },
        &uni,
        &store,
        &ShredDirtySet::new(),
        &WarmAltSnapshot::default(),
        &[],
        Hash::new_unique(),
        &kamino,
        &payer,
        &WSOL_MINT,
        &USDC_MINT,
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
            ..SwqosBuildConfig::default()
        }),
        None,
        stage2a,
    )
    .expect("0-ALT oversized v0 twin must succeed with tx_v1_egress_enabled=true");

    let mut sw = res.tx_swqos.expect("v1 payload");
    let v0_twin = res.tx_swqos_vtx.expect("ephemeral v0 twin");
    assert_eq!(sw.raw_tx_bytes[0], 0x81);
    assert!(sw.raw_tx_bytes.len() <= 4_096);
    assert!(bincode::serialize(&v0_twin).unwrap().len() > 1_232);

    let n_addr = usize::from(sw.raw_tx_bytes[41]);
    let cfg_off = 42 + n_addr * 32;
    let v1_loaded = u32::from_le_bytes(sw.raw_tx_bytes[cfg_off + 12..cfg_off + 16].try_into().unwrap());
    assert!(recalibrate_and_sign_v1_payload(&mut sw, 30_000, 220_000, v1_loaded, &payer));
    precheck_signed_tx(&sw.raw_tx_bytes)
        .expect("erpc_sdk::swqos::check_transaction must accept recalibrated 0x81 payload");

    // 3. Feed the ACTUAL oversized (> 1,232 B) v0 twin from blackbox_v0 straight into InRamSvmSimulator:
    //    must NOT panic or return a wire-size error (degrades cleanly on unloaded Kamino/CPMM ELFs).
    let sim = InRamSvmSimulator::new_empty();
    let out = sim.simulate_v0_from_store_with_payer_lamports(
        &v0_twin,
        &store,
        &[],
        u64::from(solver_cfg.max_cu_limit),
        250_000_000,
    );
    assert!(
        matches!(out, InRamSvmOutcome::IncompleteState { ref reason, .. } if reason.contains("unloaded")),
        "real oversized v0 twin must never fail wire-size or panic in InRamSvmSimulator, got: {out:?}"
    );
}
