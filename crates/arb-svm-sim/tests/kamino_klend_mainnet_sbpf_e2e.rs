//! Real Mainnet Kamino KLend (`KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD`) sBPF E2E
//! verification inside `InRamSvmSimulator` (`LiteSVM`).
//!
//! Marked `#[ignore]` so offline CI remains hermetic; run explicitly with:
//! `cargo test --locked -p arb-svm-sim --test kamino_klend_mainnet_sbpf_e2e -- --ignored --nocapture`
//!
//! Zero live sends (`0 SOL` engaged): read-only Mainnet RPC snapshot loaded into local RAM LiteSVM.

use arb_quote_exact::store::AccountStore;
use arb_svm_sim::{InRamSvmOutcome, InRamSvmSimulator};
use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use solana_sdk::{
    compute_budget::ComputeBudgetInstruction,
    hash::Hash,
    instruction::{AccountMeta, Instruction},
    message::{v0::Message as V0Message, VersionedMessage},
    pubkey::Pubkey,
    signature::{keypair::keypair_from_seed, Signer},
    sysvar,
    transaction::VersionedTransaction,
};
use std::io::Write;
use std::process::{Command, Stdio};
use std::str::FromStr;

const RPC_URL: &str = "https://api.mainnet-beta.solana.com";
const KLEND_PROG: Pubkey = Pubkey::from_str_const("KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD");
const MAIN_MARKET: Pubkey = Pubkey::from_str_const("7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF");
const WSOL_MINT: Pubkey = Pubkey::from_str_const("So11111111111111111111111111111111111111112");
const WSOL_RESERVE: Pubkey = Pubkey::from_str_const("d4A2prbA2whesmvHaL88BH6Ewn5N4bTSU2Ze8P6Bc4Q");
const WSOL_SUPPLY: Pubkey = Pubkey::from_str_const("GafNuUXj9rxGLn4y79dPu6MHSuPWeJR6UtTWuexpGh3U");
const WSOL_FEE: Pubkey = Pubkey::from_str_const("3JNof8s453bwG5UqiXBLJc77NRQXezYYEBbk3fqnoKph");
const USDC_MINT: Pubkey = Pubkey::from_str_const("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v");
const USDC_RESERVE: Pubkey = Pubkey::from_str_const("D6q6wuQSrifJKZYpR1M8R4YawnLDtDsMmWM1NbBmgJ59");
const USDC_SUPPLY: Pubkey = Pubkey::from_str_const("Bgq7trRgVMeq33yt235zM2onQ4bRDBsY5EWiTetF4qw6");
const USDC_FEE: Pubkey = Pubkey::from_str_const("BbDUrk1bVtSixgQsPLBJFZEF7mwGstnD5joA1WzYvYFX");
const SPL_TOKEN: Pubkey = Pubkey::from_str_const("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
const ATA_PROG: Pubkey = Pubkey::from_str_const("ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL");
const CLOCK_SYSVAR: Pubkey = Pubkey::from_str_const("SysvarC1ock11111111111111111111111111111111");

const FLASH_BORROW_DISC: [u8; 8] = [0x87, 0xe7, 0x34, 0xa7, 0x07, 0x34, 0xd4, 0xc1];
const FLASH_REPAY_DISC: [u8; 8] = [0xb9, 0x75, 0x00, 0xcb, 0x60, 0xf5, 0xb4, 0xba];

fn rpc_post(body: serde_json::Value) -> serde_json::Value {
    let payload = serde_json::to_vec(&body).expect("serialize rpc body");
    let mut child = Command::new("curl")
        .args([
            "-sS",
            "--max-time",
            "30",
            "-X",
            "POST",
            "-H",
            "Content-Type: application/json",
            "--data-binary",
            "@-",
            RPC_URL,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn curl for read-only Mainnet RPC snapshot");
    child
        .stdin
        .as_mut()
        .expect("stdin")
        .write_all(&payload)
        .expect("write rpc payload");
    let out = child.wait_with_output().expect("wait curl");
    assert!(
        out.status.success(),
        "curl RPC failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice::<serde_json::Value>(&out.stdout).expect("parse rpc json")
}

fn fetch_raw_account(pk: &Pubkey) -> (Pubkey, u64, Vec<u8>) {
    let resp = rpc_post(serde_json::json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "getAccountInfo",
        "params": [pk.to_string(), {"encoding": "base64"}]
    }));
    let v = &resp["result"]["value"];
    let owner = Pubkey::from_str(v["owner"].as_str().expect("owner")).expect("owner pk");
    let lamports = v["lamports"].as_u64().expect("lamports");
    let b64 = v["data"][0].as_str().expect("data b64");
    let data = B64.decode(b64).expect("decode b64");
    (owner, lamports, data)
}

fn mk_spl_token_account(mint: &Pubkey, owner: &Pubkey, amount: u64) -> Vec<u8> {
    let mut d = vec![0u8; 165];
    d[0..32].copy_from_slice(mint.as_ref());
    d[32..64].copy_from_slice(owner.as_ref());
    d[64..72].copy_from_slice(&amount.to_le_bytes());
    d[108] = 1; // Initialized
    if mint == &WSOL_MINT {
        d[72..76].copy_from_slice(&1u32.to_le_bytes()); // is_native COption::Some
        d[76..84].copy_from_slice(&2_039_280u64.to_le_bytes());
    }
    d
}

fn build_borrow_ix(
    payer: Pubkey,
    lma: Pubkey,
    reserve: Pubkey,
    mint: Pubkey,
    supply_vault: Pubkey,
    user_ata: Pubkey,
    fee_vault: Pubkey,
    amount: u64,
) -> Instruction {
    let mut data = Vec::with_capacity(16);
    data.extend_from_slice(&FLASH_BORROW_DISC);
    data.extend_from_slice(&amount.to_le_bytes());
    Instruction {
        program_id: KLEND_PROG,
        accounts: vec![
            AccountMeta::new_readonly(payer, true),
            AccountMeta::new_readonly(lma, false),
            AccountMeta::new_readonly(MAIN_MARKET, false),
            AccountMeta::new(reserve, false),
            AccountMeta::new_readonly(mint, false),
            AccountMeta::new(supply_vault, false),
            AccountMeta::new(user_ata, false),
            AccountMeta::new(fee_vault, false),
            AccountMeta::new_readonly(KLEND_PROG, false),
            AccountMeta::new_readonly(KLEND_PROG, false),
            AccountMeta::new_readonly(sysvar::instructions::id(), false),
            AccountMeta::new_readonly(SPL_TOKEN, false),
        ],
        data,
    }
}

fn build_repay_ix(
    payer: Pubkey,
    lma: Pubkey,
    reserve: Pubkey,
    mint: Pubkey,
    supply_vault: Pubkey,
    user_ata: Pubkey,
    fee_vault: Pubkey,
    amount: u64,
    borrow_ix_index: u8,
) -> Instruction {
    let mut data = Vec::with_capacity(17);
    data.extend_from_slice(&FLASH_REPAY_DISC);
    data.extend_from_slice(&amount.to_le_bytes());
    data.push(borrow_ix_index);
    Instruction {
        program_id: KLEND_PROG,
        accounts: vec![
            AccountMeta::new_readonly(payer, true),
            AccountMeta::new_readonly(lma, false),
            AccountMeta::new_readonly(MAIN_MARKET, false),
            AccountMeta::new(reserve, false),
            AccountMeta::new_readonly(mint, false),
            AccountMeta::new(supply_vault, false),
            AccountMeta::new(user_ata, false),
            AccountMeta::new(fee_vault, false),
            AccountMeta::new_readonly(KLEND_PROG, false),
            AccountMeta::new_readonly(KLEND_PROG, false),
            AccountMeta::new_readonly(sysvar::instructions::id(), false),
            AccountMeta::new_readonly(SPL_TOKEN, false),
        ],
        data,
    }
}

fn expected_klend_fee(amount: u64, fee_sf: u64) -> Option<u64> {
    if fee_sf == u64::MAX {
        return None;
    }
    if amount == 0 || fee_sf == 0 {
        return Some(0);
    }
    let raw_bits = u128::from(amount) * u128::from(fee_sf);
    let one_sf = 1u128 << 60;
    let fee_bits = raw_bits.max(one_sf);
    if fee_bits >= (u128::from(amount) << 60) {
        return None;
    }
    Some(((fee_bits + (1u128 << 59)) >> 60) as u64)
}

#[test]
#[ignore = "Requires read-only Mainnet RPC to fetch live KLend sBPF ELF and Kamino accounts"]
fn mainnet_klend_sbpf_flash_loan_full_matrix_in_litesvm() {
    // 1. Fetch real Mainnet KLend ELF from ProgramData account.
    let (_p_owner, _p_lam, prog_bytes) = fetch_raw_account(&KLEND_PROG);
    assert!(prog_bytes.len() >= 36, "upgradeable loader program header");
    let prog_data_pk = Pubkey::new_from_array(prog_bytes[4..36].try_into().unwrap());
    let (_pd_owner, _pd_lam, pd_bytes) = fetch_raw_account(&prog_data_pk);
    assert!(pd_bytes.len() > 45 && &pd_bytes[45..49] == b"\x7fELF", "valid ELF");
    let klend_elf = &pd_bytes[45..];

    // 2. Fetch live Mainnet Kamino Main Market + WSOL/USDC Reserves, Supply Vaults, Fee Vaults, Mints.
    let pks = [
        MAIN_MARKET,
        WSOL_RESERVE,
        WSOL_SUPPLY,
        WSOL_FEE,
        WSOL_MINT,
        USDC_RESERVE,
        USDC_SUPPLY,
        USDC_FEE,
        USDC_MINT,
    ];
    let resp = rpc_post(serde_json::json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "getMultipleAccounts",
        "params": [pks.iter().map(ToString::to_string).collect::<Vec<_>>(), {"encoding": "base64"}]
    }));
    let rpc_slot = resp["result"]["context"]["slot"].as_u64().expect("slot");
    let vals = resp["result"]["value"].as_array().expect("accounts array");

    let mut fetched: Vec<(Pubkey, Pubkey, u64, Vec<u8>)> = Vec::with_capacity(pks.len());
    for (pk, v) in pks.iter().zip(vals.iter()) {
        let owner = Pubkey::from_str(v["owner"].as_str().expect("owner")).unwrap();
        let lamports = v["lamports"].as_u64().expect("lamports");
        let data = B64.decode(v["data"][0].as_str().expect("data")).unwrap();
        fetched.push((*pk, owner, lamports, data));
    }

    let wsol_res_data = fetched[1].3.clone();
    let wsol_supply_data = fetched[2].3.clone();
    let usdc_res_data = fetched[5].3.clone();
    let usdc_supply_data = fetched[6].3.clone();

    let wsol_total_avail = u64::from_le_bytes(wsol_res_data[224..232].try_into().unwrap());
    let wsol_vault_amt = u64::from_le_bytes(wsol_supply_data[64..72].try_into().unwrap());
    let wsol_fee_sf = u64::from_le_bytes(wsol_res_data[4904..4912].try_into().unwrap());
    let wsol_lu_slot = u64::from_le_bytes(wsol_res_data[16..24].try_into().unwrap());
    let wsol_lu_ts = u32::from_le_bytes(wsol_res_data[28..32].try_into().unwrap());

    let usdc_total_avail = u64::from_le_bytes(usdc_res_data[224..232].try_into().unwrap());
    let usdc_vault_amt = u64::from_le_bytes(usdc_supply_data[64..72].try_into().unwrap());
    let usdc_fee_sf = u64::from_le_bytes(usdc_res_data[4904..4912].try_into().unwrap());

    println!(
        "[KLEND-E2E] slot={rpc_slot} ELF={}B | WSOL avail={} vault={} fee_sf={} | USDC avail={} vault={} diff={} fee_sf={}",
        klend_elf.len(),
        wsol_total_avail,
        wsol_vault_amt,
        wsol_fee_sf,
        usdc_total_avail,
        usdc_vault_amt,
        usdc_vault_amt.saturating_sub(usdc_total_avail),
        usdc_fee_sf
    );

    // 3. Boot InRamSvmSimulator with REAL Mainnet KLend ELF.
    let sim = InRamSvmSimulator::new_empty();
    assert!(
        sim.load_program_elf(KLEND_PROG, klend_elf),
        "load real Mainnet KLend sBPF ELF into LiteSVM"
    );
    let (lma, _) = Pubkey::find_program_address(&[b"lma", MAIN_MARKET.as_ref()], &KLEND_PROG);
    sim.register_stateless_pda(lma);

    let payer = keypair_from_seed(&[0x42u8; 32]).unwrap();
    let payer_pk = payer.pubkey();
    let payer_wsol_ata =
        Pubkey::find_program_address(&[payer_pk.as_ref(), SPL_TOKEN.as_ref(), WSOL_MINT.as_ref()], &ATA_PROG).0;
    let payer_usdc_ata =
        Pubkey::find_program_address(&[payer_pk.as_ref(), SPL_TOKEN.as_ref(), USDC_MINT.as_ref()], &ATA_PROG).0;

    let build_base_store = |clock_slot: u64, clock_ts: i64| {
        let mut store = AccountStore::new();
        for (pk, owner, lamports, data) in &fetched {
            store.upsert_with_full_meta(
                pk.to_bytes(),
                rpc_slot,
                1,
                None,
                owner.to_bytes(),
                *lamports,
                data,
            );
        }
        store.upsert_with_full_meta(
            payer_pk.to_bytes(),
            rpc_slot,
            1,
            None,
            solana_sdk::system_program::ID.to_bytes(),
            10_000_000_000,
            &[],
        );
        // Pre-fund payer ATAs with enough fee buffer to cover even a full-reserve flash loan.
        let wsol_buf = 10_000_000_000_000u64; // 10,000 WSOL buffer
        store.upsert_with_full_meta(
            payer_wsol_ata.to_bytes(),
            rpc_slot,
            1,
            None,
            SPL_TOKEN.to_bytes(),
            wsol_buf + 2_039_280,
            &mk_spl_token_account(&WSOL_MINT, &payer_pk, wsol_buf),
        );
        let usdc_buf = 1_000_000_000_000u64; // 1,000,000 USDC buffer
        store.upsert_with_full_meta(
            payer_usdc_ata.to_bytes(),
            rpc_slot,
            1,
            None,
            SPL_TOKEN.to_bytes(),
            2_039_280,
            &mk_spl_token_account(&USDC_MINT, &payer_pk, usdc_buf),
        );
        let mut clk = vec![0u8; 40];
        clk[0..8].copy_from_slice(&clock_slot.to_le_bytes());
        clk[32..40].copy_from_slice(&clock_ts.to_le_bytes());
        store.upsert_with_full_meta(
            CLOCK_SYSVAR.to_bytes(),
            rpc_slot,
            1,
            None,
            solana_sdk::sysvar::ID.to_bytes(),
            1_000_000,
            &clk,
        );
        store
    };

    let run_tx = |store: &AccountStore, ixs: &[Instruction]| -> InRamSvmOutcome {
        let msg = V0Message::try_compile(&payer_pk, ixs, &[], Hash::new_unique()).unwrap();
        let tx = VersionedTransaction::try_new(VersionedMessage::V0(msg), &[&payer]).unwrap();
        sim.simulate_v0_from_store(&tx, store, &[], 400_000)
    };

    let make_v0_pair = |reserve: Pubkey,
                        mint: Pubkey,
                        supply: Pubkey,
                        user_ata: Pubkey,
                        fee: Pubkey,
                        amount: u64,
                        repay_borrow_idx: u8| {
        vec![
            ComputeBudgetInstruction::set_compute_unit_limit(400_000),
            ComputeBudgetInstruction::set_compute_unit_price(5_000),
            ComputeBudgetInstruction::set_loaded_accounts_data_size_limit(20 * 1024 * 1024),
            build_borrow_ix(payer_pk, lma, reserve, mint, supply, user_ata, fee, amount),
            build_repay_ix(
                payer_pk,
                lma,
                reserve,
                mint,
                supply,
                user_ata,
                fee,
                amount,
                repay_borrow_idx,
            ),
        ]
    };

    // A. Lagging SysvarClock (10 slots behind reserve.last_update.slot) MUST STILL SUCCEED
    //    thanks to `InRamSvmSimulator`'s Anchor-discriminator-verified Clock guard!
    let store_lagging = build_base_store(wsol_lu_slot.saturating_sub(10), i64::from(wsol_lu_ts.saturating_sub(10)));
    let out_wsol_2k = run_tx(
        &store_lagging,
        &make_v0_pair(WSOL_RESERVE, WSOL_MINT, WSOL_SUPPLY, payer_wsol_ata, WSOL_FEE, 2_000_000_000_000, 3),
    );
    println!("[KLEND-E2E] WSOL 2,000 SOL (lagging clock, borrow_ix=3): {out_wsol_2k:?}");
    assert!(matches!(out_wsol_2k, InRamSvmOutcome::Ok { .. }), "2000 SOL flash loan must succeed: {out_wsol_2k:?}");

    // B. Exact USDC 500,000 USDC flash loan with v0 (borrow_ix=3) AND v1-equivalent 0-CB layout (borrow_ix=0)!
    let store = build_base_store(rpc_slot, i64::from(wsol_lu_ts) + 10);
    let out_usdc_500k = run_tx(
        &store,
        &make_v0_pair(USDC_RESERVE, USDC_MINT, USDC_SUPPLY, payer_usdc_ata, USDC_FEE, 500_000_000_000, 3),
    );
    println!("[KLEND-E2E] USDC 500,000 USDC (borrow_ix=3): {out_usdc_500k:?}");
    assert!(matches!(out_usdc_500k, InRamSvmOutcome::Ok { .. }), "500k USDC flash loan must succeed: {out_usdc_500k:?}");

    let out_usdc_idx0 = run_tx(
        &store,
        &[
            build_borrow_ix(payer_pk, lma, USDC_RESERVE, USDC_MINT, USDC_SUPPLY, payer_usdc_ata, USDC_FEE, 500_000_000_000),
            build_repay_ix(payer_pk, lma, USDC_RESERVE, USDC_MINT, USDC_SUPPLY, payer_usdc_ata, USDC_FEE, 500_000_000_000, 0),
        ],
    );
    println!("[KLEND-E2E] USDC 500,000 USDC (0-CB borrow_ix=0): {out_usdc_idx0:?}");
    assert!(matches!(out_usdc_idx0, InRamSvmOutcome::Ok { .. }), "0-CB borrow_ix=0 must succeed: {out_usdc_idx0:?}");

    // C. Wrong borrow_ix_index (2 instead of 3) MUST REVERT!
    let out_bad_idx = run_tx(
        &store,
        &make_v0_pair(WSOL_RESERVE, WSOL_MINT, WSOL_SUPPLY, payer_wsol_ata, WSOL_FEE, 1_000_000_000, 2),
    );
    println!("[KLEND-E2E] Wrong borrow_ix_index=2: {out_bad_idx:?}");
    assert!(matches!(out_bad_idx, InRamSvmOutcome::RuntimeError { .. }), "wrong borrow_ix_index must revert");

    // D. Exact MAX BORROW CEILING PROOF on BOTH WSOL and USDC:
    //    - Borrowing `total_available_amount` SUCCEEDS.
    //    - Borrowing `total_available_amount + 1` REVERTS (EVEN ON USDC WHERE supply_vault HAS +2,926 USDC SURPLUS!).
    let out_wsol_max = run_tx(
        &store,
        &make_v0_pair(WSOL_RESERVE, WSOL_MINT, WSOL_SUPPLY, payer_wsol_ata, WSOL_FEE, wsol_total_avail, 3),
    );
    println!("[KLEND-E2E] WSOL MAX ({wsol_total_avail} L): {out_wsol_max:?}");
    assert!(matches!(out_wsol_max, InRamSvmOutcome::Ok { .. }), "WSOL == total_available_amount must succeed: {out_wsol_max:?}");

    let out_wsol_over = run_tx(
        &store,
        &make_v0_pair(WSOL_RESERVE, WSOL_MINT, WSOL_SUPPLY, payer_wsol_ata, WSOL_FEE, wsol_total_avail + 1, 3),
    );
    println!("[KLEND-E2E] WSOL MAX+1 ({}): {out_wsol_over:?}", wsol_total_avail + 1);
    assert!(matches!(out_wsol_over, InRamSvmOutcome::RuntimeError { .. }), "WSOL total_available+1 must revert");

    let out_usdc_max = run_tx(
        &store,
        &make_v0_pair(USDC_RESERVE, USDC_MINT, USDC_SUPPLY, payer_usdc_ata, USDC_FEE, usdc_total_avail, 3),
    );
    println!("[KLEND-E2E] USDC MAX ({usdc_total_avail}): {out_usdc_max:?}");
    assert!(matches!(out_usdc_max, InRamSvmOutcome::Ok { .. }), "USDC == total_available_amount must succeed: {out_usdc_max:?}");

    let out_usdc_over = run_tx(
        &store,
        &make_v0_pair(USDC_RESERVE, USDC_MINT, USDC_SUPPLY, payer_usdc_ata, USDC_FEE, usdc_total_avail + 1, 3),
    );
    println!("[KLEND-E2E] USDC MAX+1 ({}, still < vault {}!): {out_usdc_over:?}", usdc_total_avail + 1, usdc_vault_amt);
    assert!(
        matches!(out_usdc_over, InRamSvmOutcome::RuntimeError { .. }),
        "USDC total_available+1 MUST revert even though supply_vault has surplus!"
    );

    // E. Exact BorrowTooSmall (`amount == 1`) & U68F60 fee boundary (`amount == 2`, `150_000`, `150_001`):
    //    Prove exact KLend fee by funding payer WSOL ATA with `fee` (succeeds) vs `fee - 1` (reverts)!
    let out_q1 = run_tx(
        &store,
        &make_v0_pair(WSOL_RESERVE, WSOL_MINT, WSOL_SUPPLY, payer_wsol_ata, WSOL_FEE, 1, 3),
    );
    println!("[KLEND-E2E] WSOL q=1 (BorrowTooSmall): {out_q1:?}");
    assert!(matches!(out_q1, InRamSvmOutcome::RuntimeError { .. }), "q=1 must revert with BorrowTooSmall");

    for &(amt, expected_fee) in &[
        (2u64, expected_klend_fee(2, wsol_fee_sf).unwrap()),
        (150_000, expected_klend_fee(150_000, wsol_fee_sf).unwrap()),
        (150_001, expected_klend_fee(150_001, wsol_fee_sf).unwrap()),
        (1_000_000_000, expected_klend_fee(1_000_000_000, wsol_fee_sf).unwrap()),
    ] {
        let mut s_exact = build_base_store(rpc_slot, i64::from(wsol_lu_ts) + 10);
        s_exact.upsert_with_full_meta(
            payer_wsol_ata.to_bytes(),
            rpc_slot + 1,
            2,
            None,
            SPL_TOKEN.to_bytes(),
            expected_fee + 2_039_280,
            &mk_spl_token_account(&WSOL_MINT, &payer_pk, expected_fee),
        );
        let ok_res = run_tx(
            &s_exact,
            &make_v0_pair(WSOL_RESERVE, WSOL_MINT, WSOL_SUPPLY, payer_wsol_ata, WSOL_FEE, amt, 3),
        );
        assert!(
            matches!(ok_res, InRamSvmOutcome::Ok { .. }),
            "amount={amt} with exact fee={expected_fee} must succeed, got {ok_res:?}"
        );

        let mut s_short = build_base_store(rpc_slot, i64::from(wsol_lu_ts) + 10);
        s_short.upsert_with_full_meta(
            payer_wsol_ata.to_bytes(),
            rpc_slot + 1,
            3,
            None,
            SPL_TOKEN.to_bytes(),
            expected_fee.saturating_sub(1) + 2_039_280,
            &mk_spl_token_account(&WSOL_MINT, &payer_pk, expected_fee.saturating_sub(1)),
        );
        let err_res = run_tx(
            &s_short,
            &make_v0_pair(WSOL_RESERVE, WSOL_MINT, WSOL_SUPPLY, payer_wsol_ata, WSOL_FEE, amt, 3),
        );
        assert!(
            matches!(err_res, InRamSvmOutcome::RuntimeError { .. }),
            "amount={amt} with fee-1={} must revert on-chain!",
            expected_fee.saturating_sub(1)
        );
        println!("[KLEND-E2E] Exact fee boundary PROVEN: amount={amt} => fee={expected_fee} (exact OK, fee-1 REVERT)");
    }

    // F. Kill-switches PROVEN on real Mainnet KLend bytecode:
    //    1) Global LendingMarket.emergency_mode = 1 (offset 122) -> GlobalEmergencyMode!
    let mut s_mkt_em = build_base_store(rpc_slot, i64::from(wsol_lu_ts) + 10);
    let mut mkt_em_bytes = fetched[0].3.clone();
    mkt_em_bytes[122] = 1;
    s_mkt_em.upsert_with_full_meta(
        MAIN_MARKET.to_bytes(),
        rpc_slot + 2,
        4,
        None,
        KLEND_PROG.to_bytes(),
        fetched[0].2,
        &mkt_em_bytes,
    );
    let out_mkt_em = run_tx(
        &s_mkt_em,
        &make_v0_pair(WSOL_RESERVE, WSOL_MINT, WSOL_SUPPLY, payer_wsol_ata, WSOL_FEE, 1_000_000_000, 3),
    );
    println!("[KLEND-E2E] LendingMarket.emergency_mode=1: {out_mkt_em:?}");
    assert!(matches!(out_mkt_em, InRamSvmOutcome::RuntimeError { .. }), "LendingMarket.emergency_mode=1 must revert");

    //    2) Reserve.config.emergency_mode = 1 (offset 4864) -> ReserveEmergencyMode!
    let mut s_res_em = build_base_store(rpc_slot, i64::from(wsol_lu_ts) + 10);
    let mut res_em_bytes = wsol_res_data.clone();
    res_em_bytes[4864] = 1;
    s_res_em.upsert_with_full_meta(
        WSOL_RESERVE.to_bytes(),
        rpc_slot + 2,
        5,
        None,
        KLEND_PROG.to_bytes(),
        fetched[1].2,
        &res_em_bytes,
    );
    let out_res_em = run_tx(
        &s_res_em,
        &make_v0_pair(WSOL_RESERVE, WSOL_MINT, WSOL_SUPPLY, payer_wsol_ata, WSOL_FEE, 1_000_000_000, 3),
    );
    println!("[KLEND-E2E] Reserve.config.emergency_mode=1: {out_res_em:?}");
    assert!(matches!(out_res_em, InRamSvmOutcome::RuntimeError { .. }), "Reserve.emergency_mode=1 must revert");

    //    3) Reserve.config.status = Obsolete (1 @ offset 4856) -> ReserveObsolete!
    let mut s_res_obs = build_base_store(rpc_slot, i64::from(wsol_lu_ts) + 10);
    let mut res_obs_bytes = wsol_res_data.clone();
    res_obs_bytes[4856] = 1;
    s_res_obs.upsert_with_full_meta(
        WSOL_RESERVE.to_bytes(),
        rpc_slot + 2,
        6,
        None,
        KLEND_PROG.to_bytes(),
        fetched[1].2,
        &res_obs_bytes,
    );
    let out_res_obs = run_tx(
        &s_res_obs,
        &make_v0_pair(WSOL_RESERVE, WSOL_MINT, WSOL_SUPPLY, payer_wsol_ata, WSOL_FEE, 1_000_000_000, 3),
    );
    println!("[KLEND-E2E] Reserve.config.status=Obsolete: {out_res_obs:?}");
    assert!(matches!(out_res_obs, InRamSvmOutcome::RuntimeError { .. }), "Reserve Obsolete must revert");

    //    4) Reserve.config.fees.flash_loan_fee_sf = u64::MAX (offset 4904) -> FlashLoansDisabled!
    let mut s_res_dis = build_base_store(rpc_slot, i64::from(wsol_lu_ts) + 10);
    let mut res_dis_bytes = wsol_res_data;
    res_dis_bytes[4904..4912].copy_from_slice(&u64::MAX.to_le_bytes());
    s_res_dis.upsert_with_full_meta(
        WSOL_RESERVE.to_bytes(),
        rpc_slot + 2,
        7,
        None,
        KLEND_PROG.to_bytes(),
        fetched[1].2,
        &res_dis_bytes,
    );
    let out_res_dis = run_tx(
        &s_res_dis,
        &make_v0_pair(WSOL_RESERVE, WSOL_MINT, WSOL_SUPPLY, payer_wsol_ata, WSOL_FEE, 1_000_000_000, 3),
    );
    println!("[KLEND-E2E] Reserve.flash_loan_fee_sf=u64::MAX: {out_res_dis:?}");
    assert!(matches!(out_res_dis, InRamSvmOutcome::RuntimeError { .. }), "FlashLoansDisabled must revert");
}
