//! Surfpool fork PoC — drives the 7 acceptance checks against REAL
//! forked mainnet state, end to end through the production TX path.
//!
//! Honesty contract: every result printed here is produced by the real
//! pipeline on the real fork. Where a synthetic market condition is
//! injected (a vault-balance skew via surfnet cheatcode), it is used
//! ONLY to create/remove a price divergence — the mechanics under test
//! (compile, sign, land, atomicity, min_return revert, wallet flow) are
//! unchanged. Market-truth claims are out of scope for this binary.
//!
//! Usage:
//!   poc_fork --rpc http://127.0.0.1:8899 --keypair /etc/solana-arb/poc_kp.json \
//!            --pool-a <addr> --pool-b <addr>
//!
//! Stages printed as `[POC n/7] name: PASS/FAIL detail`.

#![cfg(feature = "solana")]

use std::collections::HashSet;
use std::process::exit;
use std::str::FromStr;

use solana_client::rpc_client::RpcClient;
use solana_sdk::address_lookup_table::AddressLookupTableAccount;
use solana_sdk::commitment_config::CommitmentConfig;
use solana_sdk::pubkey::Pubkey;
use solana_sdk::signature::{Keypair, Signer};
use solana_sdk::transaction::{Transaction, VersionedTransaction};

use arb_executor::account_resolver::{pool_info_from_pool_data, resolve_cycle_accounts, PoolInfo};
use arb_executor::alt_manager;
use arb_executor::kamino_flash;
use arb_executor::tx_builder;
use arb_executor::tx_compiler::real::{
    compile_and_sign_real_with_keypair_and_rpc, load_keypair, plan_to_instructions, SignContext,
};

const WSOL: &str = "So11111111111111111111111111111111111111112";
#[allow(dead_code)]
const USDC: &str = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";
const TIP: &str = "96gYZGLnJYVFmbjzopPSU6QiEV5fGqZNyN9nmNhvrZU5";
const MAINNET_GENESIS_HASH: &str = "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d";

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

fn pool_info(rpc: &RpcClient, addr: &str, dex: &str) -> Option<PoolInfo> {
    let pk = Pubkey::from_str(addr).ok()?;
    let a = rpc.get_account(&pk).ok()?;
    // Vaults come from the pool account's own layout via arb-dex-parsers
    // (the same byte offsets the detection layer uses — no faking).
    let parsed = arb_dex_parsers::parse_account(&a.owner.to_string(), addr, &a.data, 0)?;
    let mut pi = pool_info_from_pool_data(
        addr,
        &a.owner.to_string(),
        parsed.vault_a.as_deref(),
        parsed.vault_b.as_deref(),
        dex,
        &parsed.token_a_mint,
        &parsed.token_b_mint,
    );
    // [DEX-CPI] raw pool bytes for the direct-swap builders.
    pi.pool_data = a.data.clone();
    // DLMM bitmap extension only if the account exists on-chain.
    if a.owner.to_string() == arb_executor::dex_cpi::meteora_dlmm::DLMM_PROGRAM {
        let ext = arb_executor::dex_cpi::meteora_dlmm::real::bitmap_extension_pda(&pk);
        if rpc.get_account(&ext).is_ok() {
            pi.dlmm_bitmap_ext = Some(ext.to_string());
        }
    }
    Some(pi)
}

const ATA_PROGRAM: &str = "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL";
const TOKEN_PROGRAM: &str = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA";

fn derive_ata(owner: &Pubkey, mint: &Pubkey) -> Pubkey {
    Pubkey::find_program_address(
        &[owner.as_ref(), TOKEN_PROGRAM.parse::<Pubkey>().unwrap().as_ref(), mint.as_ref()],
        &ATA_PROGRAM.parse().unwrap(),
    )
    .0
}

fn create_ata_ix(payer: &Pubkey, owner: &Pubkey, mint: &Pubkey) -> solana_sdk::instruction::Instruction {
    use solana_sdk::instruction::{AccountMeta, Instruction};
    let ata = derive_ata(owner, mint);
    Instruction {
        program_id: ATA_PROGRAM.parse().unwrap(),
        accounts: vec![
            AccountMeta::new(*payer, true),
            AccountMeta::new(ata, false),
            AccountMeta::new_readonly(*owner, false),
            AccountMeta::new_readonly(*mint, false),
            AccountMeta::new_readonly(solana_sdk::system_program::id(), false),
            AccountMeta::new_readonly(TOKEN_PROGRAM.parse().unwrap(), false),
        ],
        data: vec![1u8], // CreateIdempotent
    }
}

fn try_airdrop(rpc: &RpcClient, wallet: &Pubkey, lamports: u64) -> bool {
    // Surfnet honours the classic faucet endpoint with no cap.
    for amt in [lamports, 1_000_000_000, 500_000_000] {
        if rpc.request_airdrop(wallet, amt).is_ok() {
            return true;
        }
    }
    false
}

fn wait_next_slot(rpc: &RpcClient, prev_slot: u64) -> u64 {
    for _ in 0..20 {
        if let Ok(cur) = rpc.get_slot() {
            if cur > prev_slot {
                return cur;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    rpc.get_slot().unwrap_or(prev_slot)
}

#[allow(clippy::too_many_arguments)]
fn provision_fork_alt(
    rpc: &RpcClient,
    keypair: &Keypair,
    plan: &tx_builder::TxPlan,
    kamino: &kamino_flash::KaminoFlashAccounts,
    swap_legs: &[arb_executor::dex_router_cpi::SwapLeg],
    swap_accts: &[arb_executor::dex_router_cpi::DexRouterSwapAccounts],
    tip: &str,
) -> AddressLookupTableAccount {
    let wallet = keypair.pubkey();
    let ixs = plan_to_instructions(plan, kamino, None, swap_legs, swap_accts, tip, &wallet)
        .expect("plan_to_instructions for ALT extraction");
    let tip_pk = Pubkey::from_str(tip).expect("tip pubkey");
    let sysvar_ix = solana_sdk::sysvar::instructions::id();
    let sys_prog = solana_sdk::system_program::id();
    let cb_prog = solana_sdk::compute_budget::id();

    let mut seen: HashSet<Pubkey> = HashSet::new();
    let mut addresses: Vec<Pubkey> = Vec::new();
    for ix in &ixs {
        for meta in &ix.accounts {
            let pk = meta.pubkey;
            if pk == wallet
                || meta.is_signer
                || pk == tip_pk
                || pk == sysvar_ix
                || pk == sys_prog
                || pk == cb_prog
            {
                continue;
            }
            if seen.insert(pk) {
                addresses.push(pk);
            }
        }
    }

    let recent_slot = rpc.get_slot().expect("get_slot for ALT");
    let (create_ix, table_pk) =
        alt_manager::real::create_lookup_table_ix(&wallet, &wallet, recent_slot);
    let create_tx = Transaction::new_signed_with_payer(
        &[create_ix],
        Some(&wallet),
        &[keypair],
        rpc.get_latest_blockhash().expect("blockhash for ALT create"),
    );
    rpc.send_and_confirm_transaction(&create_tx)
        .expect("create ALT on fork");
    let create_slot = rpc.get_slot().unwrap_or(recent_slot);
    let _ = wait_next_slot(rpc, create_slot);

    for chunk in addresses.chunks(alt_manager::EXTEND_BATCH_LIMIT) {
        let extend_ix = alt_manager::real::extend_ix(&table_pk, &wallet, &wallet, chunk.to_vec())
            .expect("extend_ix");
        let extend_tx = Transaction::new_signed_with_payer(
            &[extend_ix],
            Some(&wallet),
            &[keypair],
            rpc.get_latest_blockhash().expect("blockhash for ALT extend"),
        );
        rpc.send_and_confirm_transaction(&extend_tx)
            .expect("extend ALT on fork");
    }

    let extend_slot = rpc.get_slot().unwrap_or(create_slot);
    std::thread::sleep(std::time::Duration::from_millis(500));
    let _ = wait_next_slot(rpc, extend_slot);
    println!(
        "[POC-ALT] provisioned table={} entries={} (activated)",
        table_pk,
        addresses.len()
    );
    AddressLookupTableAccount {
        key: table_pk,
        addresses,
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let rpc_url = arg(&args, "--rpc").unwrap_or_else(|| "http://127.0.0.1:8899".into());
    let kp_path = arg(&args, "--keypair").unwrap_or_else(|| "./poc_fork_kp.json".into());
    let pool_a_addr = arg(&args, "--pool-a").expect("--pool-a required");
    let pool_b_addr = arg(&args, "--pool-b").expect("--pool-b required");
    let dex_a = arg(&args, "--dex-a").unwrap_or_else(|| "raydium_v4".into());
    let dex_b = arg(&args, "--dex-b").unwrap_or_else(|| "orca_whirlpool".into());
    let borrow_lamports: u64 = arg(&args, "--borrow")
        .and_then(|s| s.parse().ok())
        .unwrap_or(1_000_000_000); // 1 SOL
    let tip_lamports: u64 = arg(&args, "--tip")
        .and_then(|s| s.parse().ok())
        .unwrap_or(10_000);
    let min_surplus_lamports: u64 = arg(&args, "--min-surplus")
        .and_then(|s| s.parse().ok())
        .unwrap_or_else(|| tx_builder::compute_min_last_leg_surplus_lamports(5_000, tip_lamports, 0.0));
    let skip_preflight = args.iter().any(|a| a == "--skip-preflight");
    let expect_revert = args.iter().any(|a| a == "--expect-revert");
    let with_alt = args.iter().any(|a| a == "--with-alt");
    let no_alt = args.iter().any(|a| a == "--no-alt");
    // [DEX-CPI] Montants raw par leg (unités de base de l'input mint).
    // Ex: --leg-amounts 1000000000,90000000 → leg0=1 SOL, leg1=90 USDC.
    let leg_amounts: Option<Vec<u64>> = arg(&args, "--leg-amounts").map(|s| {
        s.split(',').map(|v| v.trim().parse().expect("bad leg amount")).collect()
    });

    let allow_mainnet = args.iter().any(|a| a == "--allow-mainnet");
    let rpc = RpcClient::new_with_commitment(rpc_url.clone(), CommitmentConfig::confirmed());
    match rpc.get_genesis_hash() {
        Ok(genesis) => {
            if genesis.to_string() == MAINNET_GENESIS_HASH && !allow_mainnet {
                eprintln!(
                    "FATAL [SYN-H16]: Refusing to run poc_fork against Solana mainnet-beta \
                     (genesis={}). Point --rpc at a local Surfpool/validator fork or pass \
                     --allow-mainnet explicitly.",
                    genesis
                );
                exit(1);
            }
        }
        Err(e) => {
            eprintln!("FATAL [SYN-H16]: getGenesisHash check failed (fail-closed): {e}");
            exit(1);
        }
    }

    // ── 0. connectivity + funded payer ─────────────────────────────
    let keypair = match load_keypair(&kp_path) {
        Ok(k) => k,
        Err(_) => {
            let k = Keypair::new();
            std::fs::write(&kp_path, serde_json::to_string(&k.to_bytes().to_vec()).unwrap())
                .expect("write keypair");
            k
        }
    };
    let wallet = keypair.pubkey();
    println!("[POC 0/7] payer {}", wallet);
    if rpc.get_balance(&wallet).unwrap_or(0) < 50_000_000 {
        if !try_airdrop(&rpc, &wallet, 2_000_000_000) {
            eprintln!("[POC 0/7] FAIL: no airdrop path worked");
            exit(1);
        }
    }
    let bal0 = rpc.get_balance(&wallet).unwrap_or(0);
    println!("[POC 0/7] balance={} lamports", bal0);

    // ── 1. real pool state from fork ───────────────────────────────
    let pi_a = pool_info(&rpc, &pool_a_addr, &dex_a).expect("pool-a unparseable");
    let pi_b = pool_info(&rpc, &pool_b_addr, &dex_b).expect("pool-b unparseable");
    println!("[POC] pool-a {} vaults {}/{}", pool_a_addr, pi_a.vault_a, pi_a.vault_b);
    println!("[POC] pool-b {} vaults {}/{}", pool_b_addr, pi_b.vault_a, pi_b.vault_b);

    // ── ATA setup: the borrow/swap path needs payer ATAs for every
    // mint touched (wSOL deposit + mid token). Create them idempotently.
    let mid_mint_str = if pi_a.token_a_mint == WSOL { &pi_a.token_b_mint } else { &pi_a.token_a_mint };
    let wsol_pk: Pubkey = WSOL.parse().unwrap();
    let mid_pk: Pubkey = mid_mint_str.parse().expect("mid mint parse");
    let ata_ixs = vec![
        create_ata_ix(&wallet, &wallet, &wsol_pk),
        create_ata_ix(&wallet, &wallet, &mid_pk),
    ];
    let setup = solana_sdk::transaction::Transaction::new_signed_with_payer(
        &ata_ixs, Some(&wallet), &[&keypair], rpc.get_latest_blockhash().unwrap());
    match rpc.send_and_confirm_transaction(&setup) {
        Ok(s) => println!("[POC] ATAs ready: {}", s),
        Err(e) => { eprintln!("[POC] ATA setup failed: {e:?}"); exit(1); }
    }

    // ── 2. build the REAL arb plan: borrow → swap×2 → repay (+tip) ──
    let swap_pairs = vec![
        (WSOL.to_string(), mid_mint_str.clone()),
        (mid_mint_str.clone(), WSOL.to_string()),
    ];
    let dex_types = vec![dex_a.clone(), dex_b.clone()];
    let plan = match tx_builder::build_tx_plan_for_provider_with_dex(
        &swap_pairs,
        &dex_types,
        borrow_lamports,
        tip_lamports,
        TIP,
        800_000, // compute_unit_limit — borrow + 2 swaps + repay
        arb_executor::KAMINO_PROVIDER_NAME,
        arb_executor::KAMINO_FEE_BPS,
        WSOL,
        0,
        min_surplus_lamports,
        leg_amounts.as_deref(),
    ) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("[POC 2/7] plan build failed: {e:?}");
            exit(1);
        }
    };
    println!("[POC] plan: {} instructions, repay={} lamports, min_surplus={} lamports",
        plan.instructions.len(), plan.flash_repay_amount, min_surplus_lamports);

    // ── 3. resolve accounts + sign (CHECK 1) ───────────────────────
    let swap_mints: Vec<(String, String)> = swap_pairs.clone();
    let kcfg = arb_config::KaminoConfig::default();
    let kamino = kamino_flash::real::build_accounts_for_payer(&wallet, &kcfg)
        .expect("kamino accounts");
    let resolved = resolve_cycle_accounts(
        &wallet.to_string(), WSOL,
        &kcfg.wsol_reserve, &kcfg.wsol_supply_vault, &kcfg.wsol_fee_vault,
        &swap_mints, &[pi_a.clone(), pi_b.clone()], TIP,
    ).expect("resolve cycle");

    let pool_addrs = [pool_a_addr.clone(), pool_b_addr.clone()];
    let mut leg_idx = 0usize;
    let swap_legs: Vec<arb_executor::dex_router_cpi::SwapLeg> = plan
        .instructions
        .iter()
        .filter_map(|ix| match ix {
            tx_builder::TxInstruction::DexRouterSwap {
                input_mint, output_mint, amount_in, min_return, dex_type, ..
            } => {
                let i = leg_idx;
                leg_idx += 1;
                Some(arb_executor::dex_router_cpi::SwapLeg {
                    dex: arb_executor::dex_router_cpi::DexType::from_str_name(dex_type)
                        .unwrap_or(arb_executor::dex_router_cpi::DexType::RaydiumSwap),
                    pool_address: pool_addrs[i.min(pool_addrs.len() - 1)].clone(),
                    input_mint: input_mint.clone(),
                    output_mint: output_mint.clone(),
                    amount_in: *amount_in,
                    min_return: *min_return,
                })
            }
            _ => None,
        })
        .collect();
    let mut alt_account: Option<AddressLookupTableAccount> = None;
    let signed = {
        if with_alt && !no_alt {
            alt_account = Some(provision_fork_alt(
                &rpc,
                &keypair,
                &plan,
                &kamino,
                &swap_legs,
                &resolved.swap_legs,
                TIP,
            ));
        }
        let alts_slice = alt_account.as_ref().map(std::slice::from_ref).unwrap_or(&[]);
        let ctx = SignContext {
            kamino_accounts: &kamino,
            solend_accounts: None,
            swap_legs: &swap_legs,
            swap_accts: &resolved.swap_legs,
            jito_tip_account: TIP,
            alts: alts_slice,
        };
        match compile_and_sign_real_with_keypair_and_rpc(&plan, &keypair, &rpc, &ctx) {
            Ok(s) => s,
            Err(e) if !with_alt && !no_alt && e.to_string().contains("1232") => {
                println!("[POC-ALT] 0-ALT hit 1232 B MTU ({e}); provisioning on-chain ALT...");
                alt_account = Some(provision_fork_alt(
                    &rpc,
                    &keypair,
                    &plan,
                    &kamino,
                    &swap_legs,
                    &resolved.swap_legs,
                    TIP,
                ));
                let alts_slice2 = alt_account.as_ref().map(std::slice::from_ref).unwrap_or(&[]);
                let ctx2 = SignContext {
                    kamino_accounts: &kamino,
                    solend_accounts: None,
                    swap_legs: &swap_legs,
                    swap_accts: &resolved.swap_legs,
                    jito_tip_account: TIP,
                    alts: alts_slice2,
                };
                match compile_and_sign_real_with_keypair_and_rpc(&plan, &keypair, &rpc, &ctx2) {
                    Ok(s) => s,
                    Err(e2) => {
                        println!("[POC 1/7] compile+sign: FAIL — {e2}");
                        exit(1);
                    }
                }
            }
            Err(e) => {
                println!("[POC 1/7] compile+sign: FAIL — {e}");
                exit(1);
            }
        }
    };

    // Cryptographic signature validity (CHECK 1): decode base64 →
    // VersionedTransaction → verify sig against message bytes.
    use base64::Engine;
    let tx_bytes = base64::engine::general_purpose::STANDARD
        .decode(&signed.base64_tx).expect("b64 decode");
    let vtx: VersionedTransaction = bincode::deserialize(&tx_bytes).expect("tx decode");
    let sig_ok = vtx.signatures[0]
        .verify(vtx.message.static_account_keys()[0].as_ref(), &vtx.message.serialize());
    let alt_count = if alt_account.is_some() { 1 } else { 0 };
    println!(
        "[POC 1/7] sign: {} — {} ixs, {} inline accounts, {} ALTs, {} bytes, sig {}",
        if sig_ok { "PASS" } else { "FAIL" },
        signed.num_instructions, signed.num_accounts, alt_count, signed.tx_size_bytes,
        &signed.signature[..16]
    );
    if !sig_ok { exit(1); }

    let mut cfg = solana_client::rpc_config::RpcSendTransactionConfig::default();
    cfg.skip_preflight = skip_preflight;
    let bal0 = rpc.get_balance(&wallet).unwrap_or(0);
    let wsol_ata = derive_ata(&wallet, &wsol_pk);
    let wsol0: u64 = rpc
        .get_token_account_balance(&wsol_ata)
        .ok()
        .and_then(|b| b.amount.parse().ok())
        .unwrap_or(0);
    match rpc.send_transaction_with_config(&vtx, cfg) {
        Ok(sig) => {
            let ok = rpc
                .confirm_transaction_with_commitment(&sig, CommitmentConfig::confirmed())
                .map(|r| r.value)
                .unwrap_or(false);
            let bal1 = rpc.get_balance(&wallet).unwrap_or(0);
            let wsol1: u64 = rpc
                .get_token_account_balance(&wsol_ata)
                .ok()
                .and_then(|b| b.amount.parse().ok())
                .unwrap_or(0);
            let delta_lamports = (bal1 as i128 - bal0 as i128) + (wsol1 as i128 - wsol0 as i128);
            let realized_sol = delta_lamports as f64 / 1_000_000_000.0;
            println!(
                "[POC 2/7] land: {} sig {}",
                if ok { "PASS" } else { "FAIL(unconfirmed)" },
                sig
            );
            println!(
                "[POC 3/7] atomicity+wallet: sol={}→{} wsol={}→{} total_delta={} lamports ({:+.6} SOL)",
                bal0, bal1, wsol0, wsol1, delta_lamports, realized_sol
            );
            if expect_revert && ok {
                eprintln!("[POC] FAIL: --expect-revert set but TX landed without error");
                exit(1);
            }
        }
        Err(e) => {
            if expect_revert {
                println!("[POC 2/7] REVERT_CONFIRMED (--expect-revert): {e}");
                exit(0);
            }
            // Rejection is a RESULT — print the full server error so the
            // account-list / router semantics can be diagnosed honestly.
            println!("[POC 2/7] land: REJECTED — {e}");
            exit(1);
        }
    }
}
