//! Internal Quantitative & Triple-Verified ALT Audit Suite
//!
//! Covers four independent axes verified against first-principles math:
//!   1. Exact Solana V0 Binary Wire Size (`0`-byte match vs `bincode::serialize`) & Agave 64-lock cap
//!   2. Exact AMM Curve / Fee / Tick-Array / CLMM Direct-CPI Invariants
//!   3. MILP Gross-Tip Linearization, Synthetic Pool Dedup & Integer `q_raw` Precision
//!   4. Settlement ATA Rent Neutrality (`2,039,280` lamports/ATA) & wSOL `CloseAccount` Unwrap

use std::collections::HashMap;

use arb_dex_parsers::tick_array::{
    orca_tick_array_pool, orca_tick_array_start, parse_orca_tick_array,
};
use arb_executor::{
    canonical_plan_dex_name, exact_v0_wire_size_formula, realized_delta_sol_with_ata_rent,
    short_u16_len, OwnedTokenDelta, V0_ALT_TABLE_OVERHEAD_BYTES, V0_BASE_OVERHEAD_BYTES,
};
use arb_graph::pipeline::{candidates_to_solver_inputs, extract_cycle_pools};
use arb_graph::EdgeInfo;
use arb_quote_exact::cp::CpmmPool;
use arb_quote_exact::dlmm::DlmmPool;
use arb_quote_exact::{ExactQuote, QuoteError};
use arb_solver::sizing::{net_after_costs, size_on_int_curve, SizingMethod};
use arb_solver::CycleInput;
use arb_tropical::CycleCandidate;

#[test]
fn quant_v0_short_u16_and_formula_boundaries() {
    assert_eq!(V0_BASE_OVERHEAD_BYTES, 104);
    assert_eq!(V0_ALT_TABLE_OVERHEAD_BYTES, 34);
    assert_eq!(short_u16_len(0), 1);
    assert_eq!(short_u16_len(127), 1);
    assert_eq!(short_u16_len(128), 2);
    assert_eq!(short_u16_len(16_383), 2);
    assert_eq!(short_u16_len(16_384), 3);

    // 4-leg DLMM cycle with 1 ALT: S=1, K_static=7, A_alt=45, 13 ixs
    let ix_a = [0usize, 0, 6, 6, 6, 6, 12, 19, 19, 19, 19, 12, 2];
    let ix_d = [5usize, 9, 1, 1, 1, 1, 16, 28, 28, 28, 28, 17, 12];
    let expected = 104
        + 32 * 7
        + 3 * ix_a.len()
        + ix_a.iter().sum::<usize>()
        + ix_d.iter().sum::<usize>()
        + (34 + 45);
    assert_eq!(
        exact_v0_wire_size_formula(1, 7, &ix_a, &ix_d, &[(20, 25)]),
        expected
    );
}

#[cfg(feature = "solana")]
#[test]
fn quant_v0_wire_size_and_locks_match_bincode_to_zero_bytes() {
    use arb_executor::{
        build_tx_plan_for_provider_with_dex, exact_ixs_account_locks, exact_v0_message_size,
        MAX_TX_ACCOUNT_LOCKS, MAX_TX_SIZE,
    };
    use solana_sdk::address_lookup_table::AddressLookupTableAccount;
    use solana_sdk::hash::Hash;
    use solana_sdk::instruction::{AccountMeta, Instruction};
    use solana_sdk::message::{v0, VersionedMessage};
    use solana_sdk::pubkey::Pubkey;
    use solana_sdk::signer::keypair::keypair_from_seed;
    use solana_sdk::signer::Signer;
    #[allow(deprecated)]
    use solana_sdk::system_instruction;
    use solana_sdk::transaction::VersionedTransaction;
    use std::collections::HashSet;

    let kp = keypair_from_seed(&[17u8; 32]).unwrap();
    let payer = kp.pubkey();
    let tip_pk = keypair_from_seed(&[99u8; 32]).unwrap().pubkey();

    // Verify TX plan canonical CPMM naming preserves 10 accts / 24 B vs RaydiumSwap 7 accts / 17 B
    let cpmm_plan = build_tx_plan_for_provider_with_dex(
        &[
            ("So11111111111111111111111111111111111111112".into(), "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v".into()),
            ("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v".into(), "So11111111111111111111111111111111111111112".into()),
        ],
        &[
            canonical_plan_dex_name("raydium_cpmm").unwrap().to_string(),
            canonical_plan_dex_name("raydium_v4").unwrap().to_string(),
        ],
        100_000_000,
        10_000,
        &tip_pk.to_string(),
        800_000,
        "kamino",
        0.1,
        "So11111111111111111111111111111111111111112",
        0,
        50_000,
        Some(&[100_000_000, 15_000_000]),
    )
    .unwrap();
    // Base 2 + Borrow 8 + RaydiumCPMM 10 + RaydiumSwap 7 + Repay 2 + Tip 2 = 31
    assert_eq!(arb_executor::estimate_unique_accounts(&cpmm_plan), 31);

    // Construct realistic 2-hop, 3-hop, and 4-hop Direct-CPI-shaped instruction bundles
    // (2 CB + L ATA creates (6 metas, 1B) + Kamino Borrow/Repay (12 metas, 16/17B) + L swaps (13..19 metas) + Tip (2 metas, 12B))
    let ata_prog = Pubkey::new_from_array([0x11; 32]);
    let klend_prog = Pubkey::new_from_array([0x22; 32]);
    let dlmm_prog = Pubkey::new_from_array([0x33; 32]);
    let sys_id = solana_sdk::system_program::id();
    let instr_sysvar = solana_sdk::sysvar::instructions::id();

    let mut shared_kamino: Vec<Pubkey> = (0..6u8).map(|i| Pubkey::new_from_array([0x40 + i; 32])).collect();
    shared_kamino.push(instr_sysvar);

    for legs in [2usize, 3, 4] {
        let mut ixs = vec![
            solana_sdk::compute_budget::ComputeBudgetInstruction::set_compute_unit_limit(800_000),
            solana_sdk::compute_budget::ComputeBudgetInstruction::set_compute_unit_price(0),
        ];
        // L CreateIdempotent ATA instructions
        for a in 0..legs {
            let ata = Pubkey::new_from_array([0x60 + a as u8; 32]);
            let mint = Pubkey::new_from_array([0x70 + a as u8; 32]);
            ixs.push(Instruction {
                program_id: ata_prog,
                accounts: vec![
                    AccountMeta::new(payer, true),
                    AccountMeta::new(ata, false),
                    AccountMeta::new_readonly(payer, false),
                    AccountMeta::new_readonly(mint, false),
                    AccountMeta::new_readonly(sys_id, false),
                    AccountMeta::new_readonly(klend_prog, false),
                ],
                data: vec![1u8],
            });
        }
        // FlashBorrow (12 metas, 16B)
        ixs.push(Instruction {
            program_id: klend_prog,
            accounts: shared_kamino.iter().map(|pk| AccountMeta::new_readonly(*pk, false)).collect(),
            data: vec![0x87; 16],
        });
        // L heavy DLMM/CLMM-style swaps sharing common venue accounts (~9 unique new per leg)
        for l in 0..legs {
            let mut metas = vec![
                AccountMeta::new_readonly(payer, true),
                AccountMeta::new_readonly(sys_id, false),
                AccountMeta::new_readonly(instr_sysvar, false),
            ];
            for k in 0..9u8 {
                let unique = Pubkey::new_from_array([0xA0 + (l as u8) * 16 + k; 32]);
                metas.push(AccountMeta::new(unique, false));
            }
            ixs.push(Instruction {
                program_id: dlmm_prog,
                accounts: metas,
                data: vec![0x41; 28],
            });
        }
        // FlashRepay (same accounts, 17B) + Tip transfer (tip stays static)
        ixs.push(Instruction {
            program_id: klend_prog,
            accounts: shared_kamino.iter().map(|pk| AccountMeta::new_readonly(*pk, false)).collect(),
            data: vec![0xb9; 17],
        });
        ixs.push(system_instruction::transfer(&payer, &tip_pk, 15_000));

        // 1. No-ALT compile + byte-exact verification
        let msg_no_alt = v0::Message::try_compile(&payer, &ixs, &[], Hash::default()).unwrap();
        let tx_no_alt = VersionedTransaction::try_new(VersionedMessage::V0(msg_no_alt.clone()), &[&kp]).unwrap();
        let bytes_no_alt = bincode::serialize(&tx_no_alt).unwrap().len();
        assert_eq!(exact_v0_message_size(&msg_no_alt), bytes_no_alt);

        // 2. Agave lock count parity
        let ixs_locks = exact_ixs_account_locks(&payer, &ixs);
        assert_eq!(ixs_locks, msg_no_alt.account_keys.len());
        assert!(ixs_locks <= MAX_TX_ACCOUNT_LOCKS, "legs={legs} locks={ixs_locks} > 64");

        // 3. Collect ALT candidates EXCLUDING signers, invoked program_ids, tip_pk, & sysvar::instructions
        let prog_ids: HashSet<Pubkey> = ixs.iter().map(|ix| ix.program_id).collect();
        let mut alt_cands = Vec::new();
        let mut seen = HashSet::new();
        for ix in &ixs {
            for m in &ix.accounts {
                if !m.is_signer
                    && m.pubkey != payer
                    && !prog_ids.contains(&m.pubkey)
                    && m.pubkey != tip_pk
                    && m.pubkey != instr_sysvar
                    && seen.insert(m.pubkey)
                {
                    alt_cands.push(m.pubkey);
                }
            }
        }
        let alt = AddressLookupTableAccount {
            key: Pubkey::new_from_array([0xFE; 32]),
            addresses: alt_cands,
        };
        let msg_alt = v0::Message::try_compile(&payer, &ixs, &[alt], Hash::default()).unwrap();
        let tx_alt = VersionedTransaction::try_new(VersionedMessage::V0(msg_alt.clone()), &[&kp]).unwrap();
        let bytes_alt = bincode::serialize(&tx_alt).unwrap().len();

        // Exact 0-byte agreement with bincode::serialize!
        assert_eq!(exact_v0_message_size(&msg_alt), bytes_alt);
        assert!(bytes_alt <= MAX_TX_SIZE, "legs={legs} with ALT = {bytes_alt} B > 1232 B");
        assert!(msg_alt.account_keys.len() <= 25, "static accounts {} > 25", msg_alt.account_keys.len());

        // Static keys + loaded ALT keys == total locks (ALT table pubkey itself does NOT add a lock)
        let loaded: usize = msg_alt
            .address_table_lookups
            .iter()
            .map(|l| l.writable_indexes.len() + l.readonly_indexes.len())
            .sum();
        assert_eq!(msg_alt.account_keys.len() + loaded, ixs_locks);

        // Tip recipient and instructions sysvar MUST stay static in `account_keys`
        assert!(msg_alt.account_keys.contains(&tip_pk));
        assert!(msg_alt.account_keys.contains(&instr_sysvar));
    }
}

#[test]
fn quant_canonical_cpmm_plan_dex_name() {
    assert_eq!(canonical_plan_dex_name("raydium_cpmm"), Some("RaydiumCPMM"));
    assert_eq!(canonical_plan_dex_name("raydium_v4"), Some("RaydiumSwap"));
    assert_eq!(canonical_plan_dex_name("raydium_clmm"), Some("RaydiumClmmSwap"));
    assert_eq!(canonical_plan_dex_name("orca_whirlpool"), Some("Whirlpool"));
    assert_eq!(canonical_plan_dex_name("meteora_dlmm"), Some("MeteoraDlmm"));
    assert_eq!(canonical_plan_dex_name("pumpswap"), None);
}

#[test]
fn quant_cpmm_vault_deduct_and_zero_liquidity_guards() {
    // 1. Parser extracts protocol_fees + fund_fees + creator_fees deductions from PoolState (637B)
    let mut data = vec![0u8; 637];
    data[..8].copy_from_slice(&[0xf7, 0xed, 0xe3, 0xf5, 0xd7, 0xc3, 0xde, 0x46]);
    data[72..104].copy_from_slice(&[2u8; 32]);
    data[104..136].copy_from_slice(&[3u8; 32]);
    data[168..200].copy_from_slice(&[4u8; 32]);
    data[200..232].copy_from_slice(&[5u8; 32]);
    data[341..349].copy_from_slice(&1_000u64.to_le_bytes());     // protocol_fees_token_0
    data[357..365].copy_from_slice(&2_500u64.to_le_bytes());     // fund_fees_token_0
    data[397..405].copy_from_slice(&100_000u64.to_le_bytes());   // creator_fees_token_0
    data[349..357].copy_from_slice(&2_000u64.to_le_bytes());     // protocol_fees_token_1
    data[365..373].copy_from_slice(&5_000u64.to_le_bytes());     // fund_fees_token_1
    data[405..413].copy_from_slice(&300_000u64.to_le_bytes());   // creator_fees_token_1
    let parsed = arb_dex_parsers::raydium_cpmm::parse("cpmm_test", &data, 123).unwrap();
    assert_eq!(parsed.vault_deduct, (103_500, 307_000));

    // 2. Exact quoter rejects depleted `rin == 0` and `zero / zero` fee rates safely
    let drained_in = CpmmPool {
        amm_config: [0u8; 32],
        status: 0,
        open_time: 0,
        creator_fee_on: 0,
        enable_creator_fee: false,
        token_0_is_2022: false,
        token_1_is_2022: false,
        verified_zero_fee_2022: false,
        protocol_fees_token_0: 500,
        protocol_fees_token_1: 0,
        fund_fees_token_0: 0,
        fund_fees_token_1: 0,
        creator_fees_token_0: 0,
        creator_fees_token_1: 0,
        trade_fee_rate: 2_500,
        protocol_fee_rate: 0,
        fund_fee_rate: 0,
        creator_fee_rate: 0,
        vault_0: 500, // net r0 == 0
        vault_1: 1_000_000,
        now: None,
    };
    assert_eq!(drained_in.quote_exact_in(10, true), Err(QuoteError::InsufficientLiquidity));

    let zero_fee = CpmmPool {
        amm_config: [0u8; 32],
        status: 0,
        open_time: 0,
        creator_fee_on: 0,
        enable_creator_fee: true,
        token_0_is_2022: false,
        token_1_is_2022: false,
        verified_zero_fee_2022: false,
        protocol_fees_token_0: 0,
        protocol_fees_token_1: 0,
        fund_fees_token_0: 0,
        fund_fees_token_1: 0,
        creator_fees_token_0: 0,
        creator_fees_token_1: 0,
        trade_fee_rate: 0,
        protocol_fee_rate: 0,
        fund_fee_rate: 0,
        creator_fee_rate: 0,
        vault_0: 1_000_000,
        vault_1: 2_000_000,
        now: None,
    };
    let q = zero_fee.quote_exact_in(1_000, true).unwrap();
    // floor(1000 * 2_000_000 / 1_001_000) = 1998
    assert_eq!(q.amount_out, 1_998);
    assert_eq!(q.fee, 0);
}

#[test]
fn quant_dlmm_variable_fee_and_power_factor_bounds() {
    // base_factor=10_000, bin_step=10, power_factor=0 => base=10_000*10*10 = 1_000_000 (10 bps)
    // vfc=40_000, va=150_000 => (150_000*10)^2 = 2.25e12, ceil(40_000*2.25e12 / 1e11) = 900_000 (9 bps)
    // Total = 1_900_000 (1e9 scale) = 19 bps = 1_900 ppm
    let mut lb = vec![0u8; 904];
    lb[..8].copy_from_slice(&[0x21, 0x0b, 0x31, 0x62, 0xb5, 0x65, 0xb1, 0x0d]);
    lb[8..10].copy_from_slice(&10_000u16.to_le_bytes());
    lb[16..20].copy_from_slice(&40_000u32.to_le_bytes());
    lb[34] = 0; // power_factor
    lb[40..44].copy_from_slice(&150_000u32.to_le_bytes());
    lb[80..82].copy_from_slice(&10u16.to_le_bytes());
    lb[82] = 0; // Enabled
    lb[88..120].copy_from_slice(&[2u8; 32]);
    lb[120..152].copy_from_slice(&[3u8; 32]);
    lb[152..184].copy_from_slice(&[4u8; 32]);
    lb[184..216].copy_from_slice(&[5u8; 32]);
    let parsed = arb_dex_parsers::meteora_dlmm::parse("dlmm_test", &lb, 1).unwrap();
    assert_eq!(parsed.fee_ppm, 1_900);
    assert_eq!(parsed.fee_rate_bps, 19);

    // Corrupt base_fee_power_factor = 40 must fail closed instead of panicking in 10u128.pow
    lb[34] = 40;
    assert_eq!(
        DlmmPool::from_accounts(&lb, &[], false, 0, 0).unwrap_err(),
        QuoteError::BadAccount("dlmm base_fee_power_factor")
    );
}

#[test]
fn quant_orca_dynamic_tick_array_parsing() {
    // Build DynamicTickArray: 8 disc + 4 start(-880) + 32 whirlpool([0x55;32]) + 16 bitmap + 88 ticks
    // Mark slot 5 initialized with liquidity_net = +123_456, rest uninitialized (0 tag)
    let mut d = Vec::new();
    d.extend_from_slice(&[17, 216, 246, 142, 225, 199, 218, 56]);
    d.extend_from_slice(&(-880i32).to_le_bytes());
    d.extend_from_slice(&[0x55u8; 32]);
    d.extend_from_slice(&[0u8; 16]);
    for i in 0..88 {
        if i == 5 {
            d.push(1);
            d.extend_from_slice(&123_456i128.to_le_bytes());
            d.extend_from_slice(&[0u8; 96]); // remaining 112 - 16 bytes of DynamicTick
        } else {
            d.push(0);
        }
    }
    assert_eq!(orca_tick_array_start(&d), Some(-880));
    assert_eq!(
        orca_tick_array_pool(&d).as_deref(),
        Some(bs58::encode([0x55u8; 32]).into_string().as_str())
    );
    let ticks = parse_orca_tick_array(&d, Some(10)).unwrap();
    assert_eq!(ticks, vec![(-880 + 5 * 10, 123_456i128)]);
}

#[test]
fn quant_raydium_clmm_max_sqrt_price_and_zero_limit() {
    assert_eq!(
        arb_executor::dex_cpi::raydium_clmm::MAX_SQRT_PRICE_X64,
        79_226_673_521_066_979_257_578_248_090u128
    );
    #[cfg(feature = "solana")]
    {
        use arb_executor::dex_cpi::raydium_clmm::off;
        use solana_sdk::signer::keypair::keypair_from_seed;
        use solana_sdk::signer::Signer;
        let pool = keypair_from_seed(&[1u8; 32]).unwrap().pubkey();
        let payer = keypair_from_seed(&[2u8; 32]).unwrap().pubkey();
        let m0 = keypair_from_seed(&[3u8; 32]).unwrap().pubkey();
        let m1 = keypair_from_seed(&[4u8; 32]).unwrap().pubkey();
        let v0 = keypair_from_seed(&[5u8; 32]).unwrap().pubkey();
        let v1 = keypair_from_seed(&[6u8; 32]).unwrap().pubkey();
        let cfg = keypair_from_seed(&[7u8; 32]).unwrap().pubkey();
        let ata_in = keypair_from_seed(&[8u8; 32]).unwrap().pubkey();
        let ata_out = keypair_from_seed(&[9u8; 32]).unwrap().pubkey();

        let mut pdata = vec![0u8; off::POOL_LEN];
        pdata[off::AMM_CONFIG..off::AMM_CONFIG + 32].copy_from_slice(cfg.as_ref());
        pdata[off::MINT_0..off::MINT_0 + 32].copy_from_slice(m0.as_ref());
        pdata[off::MINT_1..off::MINT_1 + 32].copy_from_slice(m1.as_ref());
        pdata[off::VAULT_0..off::VAULT_0 + 32].copy_from_slice(v0.as_ref());
        pdata[off::VAULT_1..off::VAULT_1 + 32].copy_from_slice(v1.as_ref());
        let obs_key = keypair_from_seed(&[10u8; 32]).unwrap().pubkey();
        pdata[off::OBSERVATION_KEY..off::OBSERVATION_KEY + 32].copy_from_slice(obs_key.as_ref());
        pdata[off::TICK_SPACING..off::TICK_SPACING + 2].copy_from_slice(&10u16.to_le_bytes());

        let ix = arb_executor::dex_cpi::raydium_clmm::real::swap_ix(
            &pool, &pdata, &payer, &m0, &m1, &ata_in, &ata_out, 1_000_000, 500,
        )
        .unwrap();
        let limit = u128::from_le_bytes(ix.data[24..40].try_into().unwrap());
        assert_eq!(limit, 0u128, "CLMM must pass sqrt_price_limit_x64 = 0 to prevent partial fills");
        // bitmap_extension at index 10 must be readonly
        assert!(!ix.accounts[10].is_writable);
    }
}

#[test]
fn quant_milp_gross_tip_linearization_matches_net_after_costs() {
    let tip_share = 0.5803080456145469; // Optuna winner
    let beta = 0.00001;
    let base_fee = 0.000005f64;
    let tip_floor = 0.00004f64;
    let raw_alpha = 0.05f64;
    let candidates = vec![CycleCandidate {
        hub: 0,
        length: 3,
        log_profit: raw_alpha.ln_1p(),
        roi_pct: raw_alpha * 100.0,
        path: vec![0, 1, 2, 0],
    }];
    let mut edge_info = HashMap::new();
    for e in [(0, 1), (1, 2), (2, 0)] {
        edge_info.insert(
            e,
            EdgeInfo {
                log_rate: 0.02,
                dex: "raydium_clmm".into(),
                pool_ref: "p".into(),
                edge_type: 1,
                fee_rate: 0.0025,
                reserve_in: 100.0,
                synth_hub_idx: None,
            },
        );
    }
    let inputs = candidates_to_solver_inputs(
        &candidates,
        &edge_info,
        &vec![1u8; 9],
        3,
        0.0025,
        base_fee,
        tip_floor,
        30,
        beta,
        &[],
        800_000,
        tip_share,
    );
    let c = &inputs[0];
    let q = 1.0f64;
    let milp_net = (c.alpha - c.beta) * q - c.gamma;
    let gross_q = (raw_alpha - beta) * q;
    let true_net = net_after_costs(gross_q, base_fee, tip_floor, tip_share);
    assert!(
        (milp_net - true_net).abs() < 1e-12,
        "MILP net ({milp_net}) must equal true net_after_costs ({true_net}) at Optuna share {tip_share}"
    );
}

#[test]
fn quant_extract_cycle_pools_splits_synth_refs() {
    let c = CycleInput {
        id: 0,
        alpha: 0.05,
        beta: 0.00001,
        gamma: 0.00005,
        depth: 50.0,
        latency_ms: 90.0,
        path: vec![0, 2, 0],
    };
    let mut ei = HashMap::new();
    ei.insert(
        (0, 2),
        EdgeInfo {
            log_rate: 0.02,
            dex: "r+o".into(),
            pool_ref: "poolA|poolB".into(),
            edge_type: 2,
            fee_rate: 0.003,
            reserve_in: 50.0,
            synth_hub_idx: Some(1),
        },
    );
    ei.insert(
        (2, 0),
        EdgeInfo {
            log_rate: 0.02,
            dex: "r".into(),
            pool_ref: "poolB".into(),
            edge_type: 1,
            fee_rate: 0.003,
            reserve_in: 50.0,
            synth_hub_idx: None,
        },
    );
    let pools = extract_cycle_pools(&c, &ei);
    assert_eq!(pools, vec!["poolA".to_string(), "poolB".to_string()]);
}

#[test]
fn quant_sizing_q_raw_avoids_float_roundtrip() {
    // Strictly concave integer curve: out(q) = floor(1.05 * q - q^2 / 1e10)
    let sized = size_on_int_curve(
        |q| {
            let lin = (q as u128) * 105 / 100;
            let quad = (q as u128) * (q as u128) / 10_000_000_000u128;
            lin.checked_sub(quad).and_then(|v| u64::try_from(v).ok())
        },
        0.00001,
        1_000_000_000,
        1e9,
    );
    assert_eq!(sized.method, SizingMethod::ExactInteger);
    assert!(sized.q_raw.is_some());
    assert!((sized.q_raw.unwrap() as f64 / 1e9 - sized.q).abs() < 1e-12);
}

#[test]
fn quant_confirmation_ata_rent_neutrality() {
    // 3-leg winning cycle creates 2 intermediate ATAs (2 * 2,039,280 = 4,078,560 lamports rent),
    // pays 50,000 lamports tip+gas, and realizes +0.001 wSOL profit => net MUST be +0.000950 SOL, NOT a fake loss!
    let rent = 2 * 2_039_280u64;
    let pre = 1_000_000_000u64;
    let post = pre - rent - 50_000;
    let deltas = vec![OwnedTokenDelta {
        mint: "So11111111111111111111111111111111111111112".into(),
        owner: Some("PAYER".into()),
        delta_ui: 0.001,
    }];
    let net = realized_delta_sol_with_ata_rent(
        pre,
        post,
        rent,
        &deltas,
        "PAYER",
        "So11111111111111111111111111111111111111112",
    );
    assert!((net - 0.000950).abs() < 1e-12, "expected +0.000950, got {net}");
}

#[cfg(feature = "solana")]
#[test]
fn quant_close_wsol_ata_ix_layout() {
    use solana_sdk::signer::keypair::keypair_from_seed;
    use solana_sdk::signer::Signer;
    let payer = keypair_from_seed(&[31u8; 32]).unwrap().pubkey();
    let wsol_ata = keypair_from_seed(&[32u8; 32]).unwrap().pubkey();
    let ix = arb_executor::confirmation::real::close_wsol_ata_ix(&payer, &wsol_ata);
    assert_eq!(ix.program_id.to_string(), "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
    assert_eq!(ix.data, vec![9u8]);
    assert_eq!(ix.accounts[0].pubkey, wsol_ata);
    assert!(ix.accounts[0].is_writable);
    assert_eq!(ix.accounts[1].pubkey, payer);
    assert!(ix.accounts[1].is_writable);
    assert_eq!(ix.accounts[2].pubkey, payer);
    assert!(ix.accounts[2].is_signer);
}
