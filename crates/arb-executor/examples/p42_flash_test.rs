//! P4.2 — Kamino flash loan localnet end-to-end test.
//!
//! Prereq: `solana-test-validator` running on localhost:8899 with clones:
//!   KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD (program)
//!   7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF (main market)
//!   d4A2prbA2whesmvHaL88BH6Ewn5N4bTSU2Ze8P6Bc4Q (wSOL reserve)
//!   GafNuUXj9rxGLn4y79dPu6MHSuPWeJR6UtTWuexpGh3U (supply vault)
//!   3JNof8s453bwG5UqiXBLJc77NRQXezYYEBbk3fqnoKph (fee vault)
//!   So11111111111111111111111111111111111111112 (wSOL mint)
//!
//! Run with: cargo run --release --example p42_flash_test --features solana -p arb-executor
//!
//! Loops 10 × (flash_borrow 0.01 SOL + flash_repay 0.01 SOL + 0.1bp fee) and logs CSV.

#![allow(deprecated)]

use std::str::FromStr;
use std::time::Instant;

use arb_executor::kamino_flash::{
    real::{derive_lending_market_authority, flash_borrow_ix, flash_repay_ix},
    KaminoFlashAccounts,
};
use arb_executor::tx_builder::{KAMINO_BORROW_IX_INDEX, KAMINO_MARKET};

use solana_client::{rpc_client::RpcClient, rpc_config::RpcSimulateTransactionConfig};
use solana_sdk::{
    commitment_config::CommitmentConfig,
    compute_budget::ComputeBudgetInstruction,
    instruction::{AccountMeta, Instruction},
    message::{v0, VersionedMessage},
    pubkey::Pubkey,
    signature::Signer,
    signer::keypair::Keypair,
    system_instruction,
    transaction::VersionedTransaction,
};

const RPC_URL: &str = "http://localhost:8899";

const WSOL_MINT: &str = "So11111111111111111111111111111111111111112";
const TOKEN_PROGRAM: &str = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA";
const ATA_PROGRAM: &str = "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL";
const SYSTEM_PROGRAM: &str = "11111111111111111111111111111111";

// wSOL reserve in Kamino Main Market (verified via getProgramAccounts)
const RESERVE: &str = "d4A2prbA2whesmvHaL88BH6Ewn5N4bTSU2Ze8P6Bc4Q";
const SUPPLY_VAULT: &str = "GafNuUXj9rxGLn4y79dPu6MHSuPWeJR6UtTWuexpGh3U";
const FEE_VAULT: &str = "3JNof8s453bwG5UqiXBLJc77NRQXezYYEBbk3fqnoKph";

const BORROW_LAMPORTS: u64 = 10_000_000; // 0.01 SOL
const PREFUND_LAMPORTS: u64 = 10_000_000; // 0.01 SOL (covers many fee payments)
const AIRDROP_LAMPORTS: u64 = 2_000_000_000; // 2 SOL
const N_LOOPS: usize = 10;

fn derive_ata(wallet: &Pubkey, mint: &Pubkey) -> Pubkey {
    let token_program = Pubkey::from_str(TOKEN_PROGRAM).unwrap();
    let ata_program = Pubkey::from_str(ATA_PROGRAM).unwrap();
    let (ata, _) = Pubkey::find_program_address(
        &[wallet.as_ref(), token_program.as_ref(), mint.as_ref()],
        &ata_program,
    );
    ata
}

/// Build ATA CreateIdempotent instruction (discriminator = 1).
fn create_ata_idempotent_ix(payer: &Pubkey, owner: &Pubkey, mint: &Pubkey) -> Instruction {
    let ata_program = Pubkey::from_str(ATA_PROGRAM).unwrap();
    let ata = derive_ata(owner, mint);
    let token_program = Pubkey::from_str(TOKEN_PROGRAM).unwrap();
    let system_program = Pubkey::from_str(SYSTEM_PROGRAM).unwrap();
    Instruction {
        program_id: ata_program,
        accounts: vec![
            AccountMeta::new(*payer, true),
            AccountMeta::new(ata, false),
            AccountMeta::new_readonly(*owner, false),
            AccountMeta::new_readonly(*mint, false),
            AccountMeta::new_readonly(system_program, false),
            AccountMeta::new_readonly(token_program, false),
        ],
        data: vec![1u8], // CreateIdempotent
    }
}

/// Build SPL Token SyncNative instruction (discriminator = 17).
fn sync_native_ix(token_account: &Pubkey) -> Instruction {
    let token_program = Pubkey::from_str(TOKEN_PROGRAM).unwrap();
    Instruction {
        program_id: token_program,
        accounts: vec![AccountMeta::new(*token_account, false)],
        data: vec![17u8], // SyncNative
    }
}

/// Build + sign a versioned transaction from instructions.
fn build_tx(
    rpc: &RpcClient,
    payer: &Keypair,
    ixs: &[Instruction],
) -> Result<VersionedTransaction, String> {
    let bh = rpc
        .get_latest_blockhash()
        .map_err(|e| format!("blockhash err: {}", e))?;
    let msg = v0::Message::try_compile(&payer.pubkey(), ixs, &[], bh)
        .map_err(|e| format!("compile err: {}", e))?;
    VersionedTransaction::try_new(VersionedMessage::V0(msg), &[payer])
        .map_err(|e| format!("sign err: {}", e))
}

/// Simulate a TX and return (success, error_msg, logs, units_consumed, time_ms).
/// This extracts the FULL logs array, which is the only way to see the real
/// Kamino/SPL error code beyond the truncated top-level RPC error.
fn simulate_tx(
    rpc: &RpcClient,
    tx: &VersionedTransaction,
) -> (bool, String, Vec<String>, u64, u128) {
    let t0 = Instant::now();
    let cfg = RpcSimulateTransactionConfig {
        sig_verify: false,
        replace_recent_blockhash: false,
        commitment: Some(CommitmentConfig::processed()),
        encoding: None,
        accounts: None,
        min_context_slot: None,
        inner_instructions: false,
    };
    let res = rpc.simulate_transaction_with_config(tx, cfg);
    let ms = t0.elapsed().as_millis();
    match res {
        Ok(r) => {
            let logs = r.value.logs.unwrap_or_default();
            let units = r.value.units_consumed.unwrap_or(0);
            match r.value.err {
                None => (true, String::new(), logs, units, ms),
                Some(e) => (false, format!("{:?}", e), logs, units, ms),
            }
        }
        Err(e) => (false, format!("rpc err: {}", e), Vec::new(), 0, ms),
    }
}

/// Send + confirm a TX, returning (success, sig_or_err, time_ms).
fn send_and_confirm(
    rpc: &RpcClient,
    tx: &VersionedTransaction,
    label: &str,
) -> (bool, String, u128) {
    let t0 = Instant::now();
    match rpc.send_and_confirm_transaction(tx) {
        Ok(sig) => (true, sig.to_string(), t0.elapsed().as_millis()),
        Err(e) => (false, format!("{}: {}", label, e), t0.elapsed().as_millis()),
    }
}

fn main() {
    println!("=== P4.2 — Kamino Flash Loan Localnet E2E ===");
    println!("RPC: {}", RPC_URL);
    let rpc = RpcClient::new_with_commitment(RPC_URL.to_string(), CommitmentConfig::confirmed());
    let ver = rpc.get_version().expect("RPC unreachable");
    println!("Validator version: {}", ver.solana_core);

    // 1. Fresh keypair
    let payer = Keypair::new();
    println!("Payer pubkey: {}", payer.pubkey());

    // 2. Airdrop
    println!("\n[1] Airdrop {} lamports ({:.3} SOL)", AIRDROP_LAMPORTS, AIRDROP_LAMPORTS as f64 / 1e9);
    let sig = rpc.request_airdrop(&payer.pubkey(), AIRDROP_LAMPORTS).expect("airdrop RPC");
    // Poll confirmation (devnet flaw: confirm_signature can loop; use loop with timeout)
    for _ in 0..30 {
        if rpc.confirm_transaction(&sig).unwrap_or(false) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
    let bal = rpc.get_balance(&payer.pubkey()).unwrap();
    println!("    balance = {} lamports ({:.3} SOL)", bal, bal as f64 / 1e9);
    assert!(bal >= AIRDROP_LAMPORTS / 2, "airdrop did not land");

    // 3. Prep wSOL ATA + prefund + sync_native
    let wsol = Pubkey::from_str(WSOL_MINT).unwrap();
    let ata = derive_ata(&payer.pubkey(), &wsol);
    println!("\n[2] wSOL ATA: {}", ata);
    let prep_ixs = vec![
        create_ata_idempotent_ix(&payer.pubkey(), &payer.pubkey(), &wsol),
        system_instruction::transfer(&payer.pubkey(), &ata, PREFUND_LAMPORTS),
        sync_native_ix(&ata),
    ];
    let prep_tx = build_tx(&rpc, &payer, &prep_ixs).expect("build prep tx");
    let (ok, msg, ms) = send_and_confirm(&rpc, &prep_tx, "prep");
    println!("    prep TX: ok={} time={} ms  {}", ok, ms, msg);
    assert!(ok, "prep TX must succeed");

    // 4. Flash loan accounts
    let market = Pubkey::from_str(KAMINO_MARKET).unwrap();
    let reserve = Pubkey::from_str(RESERVE).unwrap();
    let supply = Pubkey::from_str(SUPPLY_VAULT).unwrap();
    let fee_vault = Pubkey::from_str(FEE_VAULT).unwrap();
    let lma = derive_lending_market_authority(&market).expect("lma PDA");
    println!("\n[3] Flash loan accounts:");
    println!("    market        : {}", market);
    println!("    reserve       : {}", reserve);
    println!("    supply_vault  : {}", supply);
    println!("    fee_vault     : {}", fee_vault);
    println!("    lma PDA       : {}", lma);
    println!("    user ATA      : {}", ata);

    let accts = KaminoFlashAccounts {
        user_authority: payer.pubkey().to_string(),
        lending_market_authority: lma.to_string(),
        lending_market: market.to_string(),
        reserve: reserve.to_string(),
        reserve_liquidity_mint: wsol.to_string(),
        reserve_source_liquidity: supply.to_string(),
        user_destination_liquidity: ata.to_string(),
        reserve_liquidity_fee_receiver: fee_vault.to_string(),
    };

    // 5. Loop N_LOOPS flash loans
    // Kamino contract constraint (checked in flash_ixs.rs:158):
    //   flash_repay.liquidity_amount == flash_borrow.liquidity_amount (the PRINCIPAL only).
    // The 0.1 bp fee is auto-transferred from user ATA to fee_receiver by Kamino
    // during the repay handler, so the user ATA just needs to hold BORROW + fee
    // tokens when the repay executes. We passed PREFUND_LAMPORTS > fee, so fine.
    let fee_amt = ((BORROW_LAMPORTS as f64) * 0.00001).ceil() as u64;
    println!(
        "\n[4] Loop {} × flash_borrow {} / flash_repay (principal only, fee {} auto-debited)",
        N_LOOPS, BORROW_LAMPORTS, fee_amt
    );
    println!("loop,status,time_ms,cu_consumed,err_or_sig");
    let mut ok_count = 0usize;
    let mut fail_count = 0usize;
    let mut first_fail_dumped = false;
    for i in 1..=N_LOOPS {
        let borrow = flash_borrow_ix(&accts, BORROW_LAMPORTS).expect("build borrow ix");
        // liquidity_amount for repay MUST equal borrow's (the principal). Fee is handled
        // by Kamino internally from user ATA → fee_receiver.
        let repay = flash_repay_ix(&accts, BORROW_LAMPORTS, KAMINO_BORROW_IX_INDEX).expect("build repay ix");
        let ixs = vec![
            ComputeBudgetInstruction::set_compute_unit_limit(800_000),
            ComputeBudgetInstruction::set_compute_unit_price(0),
            borrow,
            repay,
        ];
        let tx = match build_tx(&rpc, &payer, &ixs) {
            Ok(t) => t,
            Err(e) => {
                println!("{},FAIL,0,0,build:{}", i, e);
                fail_count += 1;
                continue;
            }
        };
        // Simulate first to get full logs on failure.
        let (sim_ok, sim_err, sim_logs, sim_cu, sim_ms) = simulate_tx(&rpc, &tx);
        if !sim_ok {
            fail_count += 1;
            println!("{},FAIL,{},{},{}", i, sim_ms, sim_cu, sim_err);
            if !first_fail_dumped {
                first_fail_dumped = true;
                println!("\n=== FULL LOGS FOR FIRST FAILURE (loop {}) ===", i);
                println!("err  : {}", sim_err);
                println!("units: {}", sim_cu);
                println!("logs ({} lines):", sim_logs.len());
                for (j, l) in sim_logs.iter().enumerate() {
                    println!("  [{:02}] {}", j, l);
                }
                println!("=== END LOGS ===\n");
            }
            continue;
        }
        // Simulate OK, send for real.
        let (ok, msg, ms) = send_and_confirm(&rpc, &tx, "flash");
        if ok {
            ok_count += 1;
            println!("{},OK,{},{},{}", i, ms, sim_cu, msg);
        } else {
            fail_count += 1;
            println!("{},FAIL,{},{},{}", i, ms, sim_cu, msg);
        }
    }

    let bal_end = rpc.get_balance(&payer.pubkey()).unwrap();
    println!("\n=== SUMMARY ===");
    println!("OK   : {}/{}", ok_count, N_LOOPS);
    println!("FAIL : {}/{}", fail_count, N_LOOPS);
    println!("final payer balance : {} lamports ({:.6} SOL)", bal_end, bal_end as f64 / 1e9);
    if ok_count == N_LOOPS {
        println!("\n🟢 P4.2 PASS — 10/10 flash loans successful, 0 revert");
        std::process::exit(0);
    } else {
        println!("\n🔴 P4.2 FAIL — {} reverts", fail_count);
        std::process::exit(1);
    }
}
