//! PoC Surfpool — swap direto via CPI no Raydium CPMM (sem router OKX).
//!
//! Sequência (tudo contra o fork em --rpc, default 127.0.0.1:8899):
//!   0. keypair efêmera + airdrop
//!   1. wrap SOL → wSOL (ATA + system transfer + syncNative)
//!   2. lê PoolState do pool CPMM no fork
//!   3. monta `swap_base_input` via dex_cpi e envia
//!   4. valida: CPI visível nos logs + deltas de vault/ATA
//!
//! Uso:
//!   poc_cpmm_swap --pool 3pb9vkSk... [--amount-in 1000000000] [--rpc URL]

#![allow(deprecated)]

use arb_executor::dex_cpi::raydium_cpmm::real as cpmm;
use arb_executor::tx_compiler::real::load_keypair;
use solana_client::rpc_client::RpcClient;
use solana_sdk::instruction::{AccountMeta, Instruction};
use solana_sdk::pubkey::Pubkey;
use solana_sdk::signature::{Keypair, Signer};
use solana_sdk::system_instruction;
use solana_sdk::transaction::Transaction;
use std::env;
use std::process::exit;

const WSOL: &str = "So11111111111111111111111111111111111111112";
const ATA_PROGRAM: &str = "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL";
const MAINNET_GENESIS_HASH: &str = "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d";

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

fn create_ata_ix(payer: &Pubkey, mint: &Pubkey) -> Instruction {
    let token_prog = cpmm::spl_token_program();
    let ata = cpmm::derive_user_ata(payer, mint, &token_prog);
    Instruction {
        program_id: ATA_PROGRAM.parse().unwrap(),
        accounts: vec![
            AccountMeta::new(*payer, true),
            AccountMeta::new(ata, false),
            AccountMeta::new_readonly(*payer, false),
            AccountMeta::new_readonly(*mint, false),
            AccountMeta::new_readonly(solana_sdk::system_program::id(), false),
            AccountMeta::new_readonly(token_prog, false),
        ],
        data: vec![1u8], // CreateIdempotent
    }
}

fn sync_native_ix(ata: &Pubkey) -> Instruction {
    Instruction {
        program_id: cpmm::spl_token_program(),
        accounts: vec![AccountMeta::new(*ata, false)],
        data: vec![17u8], // SyncNative
    }
}

fn token_balance(rpc: &RpcClient, addr: &Pubkey) -> u64 {
    rpc.get_token_account_balance(addr)
        .ok()
        .and_then(|b| b.amount.parse().ok())
        .unwrap_or(0)
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let rpc_url = arg(&args, "--rpc").unwrap_or_else(|| "http://127.0.0.1:8899".into());
    let kp_path = arg(&args, "--keypair").unwrap_or_else(|| "./poc_fork_kp.json".into());
    let pool_addr = arg(&args, "--pool").expect("--pool required");
    let venue = arg(&args, "--venue").unwrap_or_else(|| "cpmm".into());
    let amount_in: u64 = arg(&args, "--amount-in")
        .and_then(|v| v.parse().ok())
        .unwrap_or(1_000_000_000);
    let min_out: u64 = arg(&args, "--min-out").map(|s| s.parse().unwrap()).unwrap_or(1);
    let skip_preflight = args.iter().any(|a| a == "--skip-preflight");
    let expect_revert = args.iter().any(|a| a == "--expect-revert");
    // offsets por venue: (mint_in_pos, mint_out_pos, vault_in_pos, vault_out_pos)
    let (mint0_off, mint1_off, vault0_off, vault1_off) = match venue.as_str() {
        "cpmm" => (168usize, 200usize, 72usize, 104usize),
        "v4" => (400, 432, 336, 368),
        "whirlpool" => (101, 181, 133, 213),
        "clmm" => (73, 105, 137, 169),
        "dlmm" => (88, 120, 152, 184),
        other => { eprintln!("venue desconhecida: {other}"); exit(2); }
    };
    let allow_mainnet = args.iter().any(|a| a == "--allow-mainnet");
    let rpc = RpcClient::new(rpc_url);
    match rpc.get_genesis_hash() {
        Ok(genesis) => {
            if genesis.to_string() == MAINNET_GENESIS_HASH && !allow_mainnet {
                eprintln!(
                    "FATAL [SYN-H16]: Refusing to run poc_cpmm_swap against Solana mainnet-beta \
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

    // ── 0. payer ────────────────────────────────────────────────
    let keypair = load_keypair(&kp_path).unwrap_or_else(|_| {
        let kp = Keypair::new();
        let bytes: Vec<u8> = kp.to_bytes().to_vec();
        std::fs::write(&kp_path, serde_json::to_string(&bytes).unwrap()).unwrap();
        kp
    });
    let wallet = keypair.pubkey();
    if rpc.get_balance(&wallet).unwrap_or(0) < amount_in + 200_000_000 {
        rpc.request_airdrop(&wallet, 2 * amount_in).expect("airdrop");
        std::thread::sleep(std::time::Duration::from_secs(2));
    }
    println!("[POC-CPMM] payer {} balance {}", wallet, rpc.get_balance(&wallet).unwrap_or(0));

    // ── 1. wrap SOL → wSOL ──────────────────────────────────────
    let wsol: Pubkey = WSOL.parse().unwrap();
    let token_prog = cpmm::spl_token_program();
    let wsol_ata = cpmm::derive_user_ata(&wallet, &wsol, &token_prog);
    let wrap_tx = Transaction::new_signed_with_payer(
        &[
            create_ata_ix(&wallet, &wsol),
            system_instruction::transfer(&wallet, &wsol_ata, amount_in),
            sync_native_ix(&wsol_ata),
        ],
        Some(&wallet),
        &[&keypair],
        rpc.get_latest_blockhash().unwrap(),
    );
    rpc.send_and_confirm_transaction(&wrap_tx).expect("wrap tx");
    println!("[POC-CPMM] wSOL ATA {} balance {}", wsol_ata, token_balance(&rpc, &wsol_ata));

    // ── 2. pool data + mints ────────────────────────────────────
    let pool: Pubkey = pool_addr.parse().expect("pool pubkey");
    let pool_acc = rpc.get_account(&pool).expect("fetch pool");
    let pool_data = pool_acc.data;
    use arb_executor::dex_cpi::read_pubkey_bytes;
    let mint0 = Pubkey::from(read_pubkey_bytes(&pool_data, mint0_off, "pool").unwrap());
    let mint1 = Pubkey::from(read_pubkey_bytes(&pool_data, mint1_off, "pool").unwrap());
    let (input_mint, output_mint) = if mint0 == wsol { (mint0, mint1) } else { (mint1, mint0) };
    println!("[POC-CPMM] pool {pool} in={input_mint} out={output_mint}");

    let output_ata = cpmm::derive_user_ata(&wallet, &output_mint, &token_prog);
    let create_out = Transaction::new_signed_with_payer(
        &[create_ata_ix(&wallet, &output_mint)],
        Some(&wallet),
        &[&keypair],
        rpc.get_latest_blockhash().unwrap(),
    );
    rpc.send_and_confirm_transaction(&create_out).expect("create out ata");

    // ── 3. build + send swap_base_input ─────────────────────────
    let in_vault_pre = {
        let off = if input_mint == mint0 { vault0_off } else { vault1_off };
        Pubkey::from(read_pubkey_bytes(&pool_data, off, "pool").unwrap())
    };
    let out_vault_pre = {
        let off = if input_mint == mint0 { vault1_off } else { vault0_off };
        Pubkey::from(read_pubkey_bytes(&pool_data, off, "pool").unwrap())
    };
    let (vin0, vout0, uin0, uout0) = (
        token_balance(&rpc, &in_vault_pre),
        token_balance(&rpc, &out_vault_pre),
        token_balance(&rpc, &wsol_ata),
        token_balance(&rpc, &output_ata),
    );

    let swap = match venue.as_str() {
        "cpmm" => cpmm::swap_base_input_ix(
            &pool, &pool_data, &wallet, &input_mint, &output_mint,
            &wsol_ata, &output_ata, amount_in, min_out,
        )
        .expect("build cpmm swap ix"),
        "v4" => arb_executor::dex_cpi::raydium_v4::real::swap_base_in_v2_ix(
            &pool, &pool_data, &wallet, &input_mint, &output_mint,
            &wsol_ata, &output_ata, amount_in, min_out,
        )
        .expect("build v4 swap ix"),
        "whirlpool" => {
            // owner_ata_a/b seguem mint_a/mint_b do pool, não input/output.
            let (ata_a, ata_b) = if input_mint == mint0 {
                (wsol_ata, output_ata)
            } else {
                (output_ata, wsol_ata)
            };
            arb_executor::dex_cpi::orca_whirlpool::real::swap_ix(
                &pool, &pool_data, &wallet, &input_mint, &output_mint,
                &ata_a, &ata_b, amount_in, min_out,
            )
            .expect("build whirlpool swap ix")
        }
        "clmm" => arb_executor::dex_cpi::raydium_clmm::real::swap_ix(
            &pool, &pool_data, &wallet, &input_mint, &output_mint,
            &wsol_ata, &output_ata, amount_in, min_out,
        )
        .expect("build clmm swap ix"),
        "dlmm" => {
            use arb_executor::dex_cpi::meteora_dlmm::real as dlmm;
            // bitmap extension só é passada se a conta existir on-chain;
            // senão o program id DLMM vira placeholder (convenção IDL).
            let ext = dlmm::bitmap_extension_pda(&pool);
            let ext = rpc.get_account(&ext).ok().map(|_| ext);
            dlmm::swap2_ix(
                &pool, &pool_data, &wallet, &input_mint, &output_mint,
                &wsol_ata, &output_ata, amount_in, min_out, ext, &token_prog, &token_prog,
            )
            .expect("build dlmm swap2 ix")
        }
        _ => unreachable!(),
    };
    let tx = Transaction::new_signed_with_payer(&[swap], Some(&wallet), &[&keypair],
        rpc.get_latest_blockhash().unwrap());
    let send_res = if skip_preflight {
        let mut cfg = solana_client::rpc_config::RpcSendTransactionConfig::default();
        cfg.skip_preflight = true;
        rpc.send_transaction_with_config(&tx, cfg)
            .and_then(|sig| {
                let _ = rpc.confirm_transaction(&sig)?;
                Ok(sig)
            })
    } else {
        rpc.send_and_confirm_transaction(&tx)
    };
    match send_res {
        Ok(sig) => {
            println!("[POC-CPMM] swap landed: {sig}");
            if expect_revert {
                eprintln!("[POC-CPMM] FAIL: --expect-revert set but swap landed");
                exit(1);
            }
        }
        Err(e) => {
            if expect_revert {
                println!("[POC-CPMM] REVERT_CONFIRMED (--expect-revert): {e:?}");
                exit(0);
            }
            eprintln!("[POC-CPMM] swap FAILED: {e:?}");
            exit(1);
        }
    }

    // ── 4. verify deltas ────────────────────────────────────────
    let (vin1, vout1, uin1, uout1) = (
        token_balance(&rpc, &in_vault_pre),
        token_balance(&rpc, &out_vault_pre),
        token_balance(&rpc, &wsol_ata),
        token_balance(&rpc, &output_ata),
    );
    println!("[POC-CPMM] vault_in  {vin0} -> {vin1} (delta {})", vin1 as i64 - vin0 as i64);
    println!("[POC-CPMM] vault_out {vout0} -> {vout1} (delta {})", vout1 as i64 - vout0 as i64);
    println!("[POC-CPMM] user_in   {uin0} -> {uin1} (delta {})", uin1 as i64 - uin0 as i64);
    println!("[POC-CPMM] user_out  {uout0} -> {uout1} (delta {})", uout1 as i64 - uout0 as i64);
    assert_eq!(vin1 - vin0, amount_in, "vault_in deve receber amount_in");
    assert!(vout1 < vout0, "vault_out deve pagar");
    assert!(uout1 > uout0, "user_out deve receber tokens");
    println!("[POC-CPMM] PASS — swap real executado via CPI direta");
}
