//! Formal Mainnet `[SIM]` Direct-CPI, 0-ULP Quote Parity, Multi-Hop Cascade,
//! and Native-SOL Conservation E2E Audit (`mainnet_cpi_sim_audit.rs`).
//!
//! Run on colocated Frankfurt host (with `ERPC_RPC_URL` / `SOLANA_RPC_URL` sourced):
//!   cargo test --release --test mainnet_cpi_sim_audit --features solana -- --ignored --nocapture
#![cfg(feature = "solana")]

use arb_executor::confirmation::real::close_wsol_ata_ix;
use arb_executor::dex_cpi::{self, meteora_dlmm, orca_whirlpool, raydium_clmm, raydium_cpmm, raydium_v4};
use arb_executor::dex_router_cpi::{DexRouterSwapAccounts, DexType, SwapLeg};
use arb_executor::tx_builder::{build_tx_plan_for_provider_with_guards, KAMINO_FEE_BPS};
use arb_executor::KaminoFlashAccounts;
use arb_graph::sizing::{eval_exact_cascade_amounts, CascadeGuard, LegCurve};
use arb_quote_exact::store::{AccountStore, Venue};
use arb_quote_exact::{ExactPool, ExactQuote, MAX_TX_ARRAYS};
use base64::Engine as _;
use serde_json::{json, Value};
use solana_sdk::address_lookup_table::state::AddressLookupTable;
use solana_sdk::address_lookup_table::AddressLookupTableAccount;
use solana_sdk::compute_budget::ComputeBudgetInstruction;
use solana_sdk::hash::Hash;
use solana_sdk::instruction::Instruction;
use solana_sdk::message::v0;
use solana_sdk::message::VersionedMessage;
use solana_sdk::pubkey::Pubkey;
use solana_sdk::signature::Signature;
use solana_sdk::system_instruction;
use solana_sdk::transaction::VersionedTransaction;
use std::str::FromStr;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

const CANARY_PAYER: &str = "HNZT1MmhRzetvtaUZ8h2cbBcD618GuYeABxVDTsPNfqq";
const CLMM_LEGACY_SOL_USDC: &str = "8sLbNZoA1cfnvMJLPfp98ZLAnFSYCFApfJKMbiXNLwxj";
const CLMM_PDA_SOL_USDC: &str = "3ucNos4NbumPLZNWztqGHNFFgkHeRMBQAVemeeomsUxv";
const V4_SOL_USDC: &str = "58oQChx4yWmvKdwLLZzBi4ChoCc2fqCUWBkwMihLYQo2";
const WSOL_MINT_STR: &str = "So11111111111111111111111111111111111111112";
const USDC_MINT_STR: &str = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";
const USDT_MINT_STR: &str = "Es9vMFrzaCERmJfrF4H2FYD4KCoNkY11McCe8BenwNYB";
const SPL_TOKEN_STR: &str = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA";
const DEFAULT_JITO_TIP: &str = "96gYZGLnJYVFmbjzopPSU6QiEV5fGqZNyN9nmNhvrZU5";
const CANARY_ALT_STR: &str = "2ByuMi1Hh8bKZB2ZJh7U7KYHbVcoMskmwfdjZkSnnqE8";

fn rpc_url_from_env() -> String {
    for var in ["ERPC_RPC_URL", "SOLANA_RPC_URL", "RPC_URL"] {
        if let Ok(val) = std::env::var(var) {
            if !val.trim().is_empty() {
                return val;
            }
        }
    }
    let cfg_path = "/home/ubuntu/solana-arb/config_live_micro_canary.toml";
    if let Ok(raw) = std::fs::read_to_string(cfg_path) {
        for line in raw.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with("rpc_url") {
                if let Some((_, rhs)) = trimmed.split_once('=') {
                    let s = rhs.trim().trim_matches('"').trim();
                    if s.starts_with("http") && !s.contains("${") {
                        return s.to_string();
                    }
                }
            }
        }
    }
    panic!("Set ERPC_RPC_URL or SOLANA_RPC_URL before running mainnet_cpi_sim_audit --ignored");
}

fn epoch_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(1_760_000_000)
}

fn to_exact_pk(pk: &Pubkey) -> arb_quote_exact::pda::Pubkey {
    pk.to_bytes()
}

fn from_exact_pk(pk: &arb_quote_exact::pda::Pubkey) -> Pubkey {
    Pubkey::new_from_array(*pk)
}

fn spl_amount_from_bytes(data: &[u8]) -> u64 {
    if data.len() < 72 {
        return 0;
    }
    let mut b = [0u8; 8];
    b.copy_from_slice(&data[64..72]);
    u64::from_le_bytes(b)
}

fn derive_ata(owner: &Pubkey, mint: &Pubkey) -> Pubkey {
    let spl = Pubkey::from_str(SPL_TOKEN_STR).unwrap();
    let ata_prog = Pubkey::from_str("ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL").unwrap();
    Pubkey::find_program_address(&[owner.as_ref(), spl.as_ref(), mint.as_ref()], &ata_prog).0
}

fn sync_native_ix(account: &Pubkey) -> Instruction {
    Instruction {
        program_id: Pubkey::from_str(SPL_TOKEN_STR).unwrap(),
        accounts: vec![solana_sdk::instruction::AccountMeta::new(*account, false)],
        data: vec![17u8],
    }
}

fn create_idempotent_ata_ix(payer: &Pubkey, owner: &Pubkey, mint: &Pubkey) -> Instruction {
    use solana_sdk::instruction::AccountMeta;
    let ata_prog = Pubkey::from_str("ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL").unwrap();
    let spl = Pubkey::from_str(SPL_TOKEN_STR).unwrap();
    let sys = solana_sdk::system_program::id();
    let ata = derive_ata(owner, mint);
    Instruction {
        program_id: ata_prog,
        accounts: vec![
            AccountMeta::new(*payer, true),
            AccountMeta::new(ata, false),
            AccountMeta::new_readonly(*owner, false),
            AccountMeta::new_readonly(*mint, false),
            AccountMeta::new_readonly(sys, false),
            AccountMeta::new_readonly(spl, false),
        ],
        data: vec![1u8],
    }
}

async fn get_multiple_accounts_with_slot(
    client: &reqwest::Client,
    rpc_url: &str,
    keys: &[Pubkey],
) -> Result<(u64, Vec<Option<(Vec<u8>, Pubkey)>>), String> {
    if keys.is_empty() {
        return Ok((0, Vec::new()));
    }
    let addrs: Vec<String> = keys.iter().map(ToString::to_string).collect();
    let payload = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "getMultipleAccounts",
        "params": [addrs, { "encoding": "base64", "commitment": "processed" }]
    });
    let resp = client
        .post(rpc_url)
        .json(&payload)
        .send()
        .await
        .map_err(|e| format!("rpc send: {e}"))?;
    let val: Value = resp.json().await.map_err(|e| format!("rpc json: {e}"))?;
    if let Some(err) = val.get("error").filter(|v| !v.is_null()) {
        return Err(format!("getMultipleAccounts err: {err}"));
    }
    let slot = val
        .pointer("/result/context/slot")
        .and_then(|v| v.as_u64())
        .ok_or("missing context.slot")?;
    let arr = val
        .pointer("/result/value")
        .and_then(|v| v.as_array())
        .ok_or("missing value array")?;
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        if item.is_null() {
            out.push(None);
            continue;
        }
        let b64 = item
            .pointer("/data/0")
            .and_then(|v| v.as_str())
            .ok_or("missing account data[0]")?;
        let data = base64::engine::general_purpose::STANDARD
            .decode(b64)
            .map_err(|e| format!("b64: {e}"))?;
        let owner_s = item
            .get("owner")
            .and_then(|v| v.as_str())
            .ok_or("missing owner")?;
        let owner = Pubkey::from_str(owner_s).map_err(|e| format!("owner pk: {e}"))?;
        out.push(Some((data, owner)));
    }
    Ok((slot, out))
}

async fn get_program_accounts_filtered(
    client: &reqwest::Client,
    rpc_url: &str,
    program_id: &str,
    data_size: u64,
    memcmps: &[(usize, &str)],
) -> Result<Vec<(Pubkey, Vec<u8>)>, String> {
    let mut filters = vec![json!({ "dataSize": data_size })];
    for &(offset, bytes_b58) in memcmps {
        filters.push(json!({
            "memcmp": { "offset": offset, "bytes": bytes_b58 }
        }));
    }
    let payload = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "getProgramAccounts",
        "params": [
            program_id,
            {
                "encoding": "base64",
                "commitment": "confirmed",
                "filters": filters
            }
        ]
    });
    let resp = client
        .post(rpc_url)
        .json(&payload)
        .send()
        .await
        .map_err(|e| format!("gpa send: {e}"))?;
    let val: Value = resp.json().await.map_err(|e| format!("gpa json: {e}"))?;
    if let Some(err) = val.get("error").filter(|v| !v.is_null()) {
        return Err(format!("getProgramAccounts err: {err}"));
    }
    let arr = val
        .get("result")
        .and_then(|v| v.as_array())
        .ok_or("missing gpa result")?;
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let pk_s = item.get("pubkey").and_then(|v| v.as_str()).ok_or("missing pubkey")?;
        let pk = Pubkey::from_str(pk_s).map_err(|e| format!("pk: {e}"))?;
        let b64 = item
            .pointer("/account/data/0")
            .and_then(|v| v.as_str())
            .ok_or("missing account.data[0]")?;
        let data = base64::engine::general_purpose::STANDARD
            .decode(b64)
            .map_err(|e| format!("b64: {e}"))?;
        out.push((pk, data));
    }
    Ok(out)
}

#[derive(Debug)]
struct SimInspectResult {
    sim_ms: f64,
    sim_slot: u64,
    wire_size: usize,
    units_consumed: Option<u64>,
    err: Option<Value>,
    logs: Vec<String>,
    accounts: Vec<Option<(u64, Vec<u8>)>>,
}

async fn load_onchain_alt(
    client: &reqwest::Client,
    rpc_url: &str,
    alt_str: &str,
) -> Result<AddressLookupTableAccount, String> {
    let key = Pubkey::from_str(alt_str).map_err(|e| format!("alt pk: {e}"))?;
    let (_, vals) = get_multiple_accounts_with_slot(client, rpc_url, &[key]).await?;
    let (data, _) = vals
        .into_iter()
        .next()
        .flatten()
        .ok_or_else(|| format!("ALT account {alt_str} missing on-chain"))?;
    let table = AddressLookupTable::deserialize(&data).map_err(|e| format!("ALT decode: {e}"))?;
    Ok(AddressLookupTableAccount {
        key,
        addresses: table.addresses.to_vec(),
    })
}

async fn simulate_v0_http2(
    client: &reqwest::Client,
    rpc_url: &str,
    payer: &Pubkey,
    ixs: &[Instruction],
    alts: &[AddressLookupTableAccount],
    min_context_slot: Option<u64>,
    inspect_accounts: &[Pubkey],
) -> Result<SimInspectResult, String> {
    let msg = v0::Message::try_compile(payer, ixs, alts, Hash::default())
        .map_err(|e| format!("v0 try_compile: {e}"))?;
    let vtx = VersionedTransaction {
        signatures: vec![Signature::default()],
        message: VersionedMessage::V0(msg),
    };
    let wire = bincode::serialize(&vtx).map_err(|e| format!("bincode: {e}"))?;
    let wire_size = wire.len();
    let b64_tx = base64::engine::general_purpose::STANDARD.encode(&wire);
    let addr_strs: Vec<String> = inspect_accounts.iter().map(ToString::to_string).collect();

    let mut cfg = json!({
        "encoding": "base64",
        "sigVerify": false,
        "replaceRecentBlockhash": true,
        "commitment": "processed",
        "accounts": {
            "encoding": "base64",
            "addresses": addr_strs
        }
    });
    if let Some(s) = min_context_slot.filter(|&v| v > 0) {
        cfg["minContextSlot"] = json!(s);
    }
    let payload = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "simulateTransaction",
        "params": [b64_tx, cfg]
    });

    for attempt in 0..2 {
        let t0 = Instant::now();
        let resp = client
            .post(rpc_url)
            .json(&payload)
            .send()
            .await
            .map_err(|e| format!("sim send: {e}"))?;
        let val: Value = resp.json().await.map_err(|e| format!("sim json: {e}"))?;
        let sim_ms = t0.elapsed().as_secs_f64() * 1000.0;

        if let Some(err_obj) = val.get("error").filter(|v| !v.is_null()) {
            let code = err_obj.get("code").and_then(|c| c.as_i64()).unwrap_or(0);
            if code == -32016 && attempt == 0 {
                tokio::time::sleep(std::time::Duration::from_millis(6)).await;
                continue;
            }
            return Err(format!("sim rpc error ({code}): {err_obj}"));
        }

        let sim_slot = val
            .pointer("/result/context/slot")
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        let value = val.pointer("/result/value").ok_or("missing result.value")?;
        let err = value.get("err").filter(|v| !v.is_null()).cloned();
        let units_consumed = value.get("unitsConsumed").and_then(|v| v.as_u64());
        let logs = value
            .get("logs")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(ToString::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let accounts = value
            .get("accounts")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .map(|item| {
                        if item.is_null() {
                            return None;
                        }
                        let lamports = item.get("lamports").and_then(|v| v.as_u64()).unwrap_or(0);
                        let b64 = item.pointer("/data/0").and_then(|v| v.as_str())?;
                        let data = base64::engine::general_purpose::STANDARD.decode(b64).ok()?;
                        Some((lamports, data))
                    })
                    .collect()
            })
            .unwrap_or_default();

        return Ok(SimInspectResult {
            sim_ms,
            sim_slot,
            wire_size,
            units_consumed,
            err,
            logs,
            accounts,
        });
    }
    Err("simulateTransaction MinContextSlotNotReached after retry".into())
}

struct HydratedPool {
    venue: Venue,
    pool: Pubkey,
    pool_data: Vec<u8>,
    mint_a: Pubkey,
    mint_b: Pubkey,
    exact: ExactPool,
    clmm_ext: Option<Pubkey>,
    dlmm_ext: Option<Pubkey>,
    store: AccountStore,
    slot: u64,
}

fn read_pk(data: &[u8], off: usize) -> Pubkey {
    let mut b = [0u8; 32];
    b.copy_from_slice(&data[off..off + 32]);
    Pubkey::new_from_array(b)
}

fn pool_mints(venue: Venue, d: &[u8]) -> (Pubkey, Pubkey) {
    match venue {
        Venue::RaydiumV4 => (read_pk(d, 400), read_pk(d, 432)),
        Venue::RaydiumCpmm => (read_pk(d, 168), read_pk(d, 200)),
        Venue::RaydiumClmm => (read_pk(d, raydium_clmm::off::MINT_0), read_pk(d, raydium_clmm::off::MINT_1)),
        Venue::Whirlpool => (read_pk(d, orca_whirlpool::off::MINT_A), read_pk(d, orca_whirlpool::off::MINT_B)),
        Venue::MeteoraDlmm => (read_pk(d, meteora_dlmm::off::MINT_X), read_pk(d, meteora_dlmm::off::MINT_Y)),
    }
}

fn pool_dex_type(venue: Venue) -> DexType {
    match venue {
        Venue::RaydiumV4 | Venue::RaydiumCpmm => DexType::RaydiumSwap,
        Venue::RaydiumClmm => DexType::RaydiumClmmSwap,
        Venue::Whirlpool => DexType::Whirlpool,
        Venue::MeteoraDlmm => DexType::MeteoraDlmm,
    }
}

fn pool_program_str(venue: Venue) -> &'static str {
    match venue {
        Venue::RaydiumV4 => raydium_v4::V4_PROGRAM,
        Venue::RaydiumCpmm => raydium_cpmm::CPMM_PROGRAM,
        Venue::RaydiumClmm => raydium_clmm::CLMM_PROGRAM,
        Venue::Whirlpool => orca_whirlpool::WHIRLPOOL_PROGRAM,
        Venue::MeteoraDlmm => meteora_dlmm::DLMM_PROGRAM,
    }
}

fn pool_plan_dex_name(venue: Venue) -> &'static str {
    match venue {
        Venue::RaydiumCpmm => "RaydiumCPMM",
        _ => pool_dex_type(venue).router_name(),
    }
}

async fn hydrate_pool_exact(
    client: &reqwest::Client,
    rpc_url: &str,
    venue: Venue,
    pool: Pubkey,
) -> Result<HydratedPool, String> {
    let mut store = AccountStore::new();
    let pool_ex = to_exact_pk(&pool);

    // Round 1: fetch pool account
    let w1 = store.wanted_keys_with_bitmap_depth(venue, &pool_ex, 3, MAX_TX_ARRAYS);
    let keys1: Vec<Pubkey> = w1.iter().map(from_exact_pk).collect();
    let (slot1, vals1) = get_multiple_accounts_with_slot(client, rpc_url, &keys1).await?;
    for (pk, val) in keys1.iter().zip(vals1) {
        match val {
            Some((d, _)) => store.upsert(to_exact_pk(pk), slot1, &d),
            None => store.mark_absent(to_exact_pk(pk)),
        }
    }

    // Round 2: fetch pool + ALL deps (vaults, amm_config, tick/bin arrays, bitmap ext) atomically in one RPC
    let mut keys2: Vec<Pubkey> = store
        .wanted_keys_with_bitmap_depth(venue, &pool_ex, 3, MAX_TX_ARRAYS)
        .iter()
        .map(from_exact_pk)
        .collect();
    // Always re-fetch the pool key itself alongside deps so all bytes come from ONE identical slot!
    if !keys2.contains(&pool) {
        keys2.push(pool);
    }
    let clmm_ext_pk = (venue == Venue::RaydiumClmm)
        .then(|| raydium_clmm::real::bitmap_extension_pda(&pool));
    if let Some(ext) = clmm_ext_pk {
        if !keys2.contains(&ext) {
            keys2.push(ext);
        }
    }
    let dlmm_ext_pk = (venue == Venue::MeteoraDlmm)
        .then(|| meteora_dlmm::real::bitmap_extension_pda(&pool));
    if let Some(ext) = dlmm_ext_pk {
        if !keys2.contains(&ext) {
            keys2.push(ext);
        }
    }

    let (slot2, vals2) = get_multiple_accounts_with_slot(client, rpc_url, &keys2).await?;
    for (pk, val) in keys2.iter().zip(vals2) {
        match val {
            Some((d, _)) => store.upsert(to_exact_pk(pk), slot2, &d),
            None => store.mark_absent(to_exact_pk(pk)),
        }
    }
    store.advance_watermark(slot2);

    let pool_data = store
        .get(&pool_ex)
        .ok_or_else(|| format!("pool {pool} missing after fetch"))?
        .to_vec();
    let (mint_a, mint_b) = pool_mints(venue, &pool_data);
    let exact = store
        .build_at_slot_with_max_arrays(venue, &pool_ex, 3, epoch_secs(), slot2, 10, MAX_TX_ARRAYS)
        .map_err(|e| format!("build_at_slot {pool}: {e:?}"))?;

    let clmm_ext = clmm_ext_pk.filter(|ext| store.get(&to_exact_pk(ext)).is_some());
    let dlmm_ext = dlmm_ext_pk.filter(|ext| store.get(&to_exact_pk(ext)).is_some());

    Ok(HydratedPool {
        venue,
        pool,
        pool_data,
        mint_a,
        mint_b,
        exact,
        clmm_ext,
        dlmm_ext,
        store,
        slot: slot2,
    })
}

fn build_leg_swap_ix(
    hp: &HydratedPool,
    payer: &Pubkey,
    in_mint: &Pubkey,
    out_mint: &Pubkey,
    amount_in: u64,
    min_return: u64,
    use_clmm_v2: bool,
) -> Result<Instruction, String> {
    let in_ata = derive_ata(payer, in_mint);
    let out_ata = derive_ata(payer, out_mint);
    if use_clmm_v2 && hp.venue == Venue::RaydiumClmm {
        return raydium_clmm::real::swap_v2_ix_bounded(
            &hp.pool,
            &hp.pool_data,
            payer,
            in_mint,
            out_mint,
            &in_ata,
            &out_ata,
            amount_in,
            min_return,
            hp.clmm_ext,
        )
        .map_err(|e| format!("clmm swap_v2: {e}"));
    }
    let leg = SwapLeg {
        dex: pool_dex_type(hp.venue),
        pool_address: hp.pool.to_string(),
        input_mint: in_mint.to_string(),
        output_mint: out_mint.to_string(),
        amount_in,
        min_return,
    };
    let accts = DexRouterSwapAccounts {
        user_authority: payer.to_string(),
        pool_program: pool_program_str(hp.venue).to_string(),
        pool_account: hp.pool.to_string(),
        user_source_token_account: in_ata.to_string(),
        user_destination_token_account: out_ata.to_string(),
        pool_data: hp.pool_data.clone(),
        strict_initialized_arrays: true,
        clmm_bitmap_ext: hp.clmm_ext.map(|p| p.to_string()),
        dlmm_bitmap_ext: hp.dlmm_ext.map(|p| p.to_string()),
        ..Default::default()
    };
    dex_cpi::real::swap_ix(&leg, &accts, payer).map_err(|e| format!("swap_ix: {e}"))
}

async fn verify_one_leg_zero_ulp(
    client: &reqwest::Client,
    rpc_url: &str,
    venue: Venue,
    pool: Pubkey,
    in_mint: Pubkey,
    amount_in: u64,
    use_clmm_v2: bool,
) -> Result<(HydratedPool, u64, f64), String> {
    let payer = Pubkey::from_str(CANARY_PAYER).unwrap();
    for attempt in 0..3 {
        let hp = hydrate_pool_exact(client, rpc_url, venue, pool).await?;
        let out_mint = if hp.mint_a == in_mint {
            hp.mint_b
        } else if hp.mint_b == in_mint {
            hp.mint_a
        } else {
            return Err(format!("pool {pool} mints mismatch {in_mint}"));
        };
        let a_to_b = in_mint == hp.mint_a;
        let expected = hp
            .exact
            .quote_exact_in(amount_in, a_to_b)
            .map_err(|e| format!("quote_exact_in {pool}: {e:?}"))?;

        let in_ata = derive_ata(&payer, &in_mint);
        let out_ata = derive_ata(&payer, &out_mint);

        let mut ixs = vec![
            ComputeBudgetInstruction::set_compute_unit_limit(400_000),
            create_idempotent_ata_ix(&payer, &payer, &in_mint),
        ];
        if in_mint.to_string() == WSOL_MINT_STR {
            ixs.push(system_instruction::transfer(&payer, &in_ata, amount_in));
            ixs.push(sync_native_ix(&in_ata));
        }
        ixs.push(create_idempotent_ata_ix(&payer, &payer, &out_mint));
        ixs.push(build_leg_swap_ix(
            &hp,
            &payer,
            &in_mint,
            &out_mint,
            amount_in,
            expected.amount_out,
            use_clmm_v2,
        )?);

        // Read pre-existing out_ata balance so delta is exact even if ATA existed.
        let (_, pre_vals) = get_multiple_accounts_with_slot(client, rpc_url, &[out_ata]).await?;
        let pre_out = pre_vals
            .first()
            .and_then(|v| v.as_ref())
            .map(|(d, _)| spl_amount_from_bytes(d))
            .unwrap_or(0);

        let sim = simulate_v0_http2(client, rpc_url, &payer, &ixs, &[], Some(hp.slot), &[out_ata]).await?;
        if let Some(err) = sim.err {
            if sim.sim_slot > hp.slot && attempt < 2 {
                continue;
            }
            return Err(format!(
                "Mainnet [SIM] REVERT {venue:?} pool={pool} slot={}->{}: err={err} logs={:?}",
                hp.slot, sim.sim_slot, sim.logs
            ));
        }
        let post_out = sim
            .accounts
            .first()
            .and_then(|v| v.as_ref())
            .map(|(_, d)| spl_amount_from_bytes(d))
            .ok_or("missing post out_ata account in simulation")?;
        let svm_out = post_out.saturating_sub(pre_out);
        if svm_out != expected.amount_out {
            if sim.sim_slot > hp.slot && attempt < 2 {
                continue;
            }
            return Err(format!(
                "0-ULP MISMATCH {venue:?} pool={pool} (fetch_slot={} sim_slot={}): svm_out={svm_out} != quote_exact={}",
                hp.slot, sim.sim_slot, expected.amount_out
            ));
        }
        return Ok((hp, svm_out, sim.sim_ms));
    }
    Err(format!("pool {pool} kept mutating across 3 consecutive slot-pinned attempts"))
}

async fn discover_spl_cpmm_wsol_usdc(
    client: &reqwest::Client,
    rpc_url: &str,
) -> Result<Pubkey, String> {
    let wsol = Pubkey::from_str(WSOL_MINT_STR).unwrap();
    for &(m0, m1) in &[(WSOL_MINT_STR, USDC_MINT_STR), (USDC_MINT_STR, WSOL_MINT_STR)] {
        let candidates = get_program_accounts_filtered(
            client,
            rpc_url,
            raydium_cpmm::CPMM_PROGRAM,
            637,
            &[(168, m0), (200, m1), (232, SPL_TOKEN_STR), (264, SPL_TOKEN_STR)],
        )
        .await?;
        for (pk, d) in candidates {
            if (d.get(329).copied().unwrap_or(0) & 0b100) == 0 {
                if let Ok(hp) = hydrate_pool_exact(client, rpc_url, Venue::RaydiumCpmm, pk).await {
                    let a_to_b = hp.mint_a == wsol;
                    if hp.exact.quote_exact_in(10_000_000, a_to_b).is_ok() {
                        return Ok(pk);
                    }
                }
            }
        }
    }
    Err("no active SPL Raydium CPMM WSOL/USDC pool found".into())
}

async fn discover_whirlpool_pair(
    client: &reqwest::Client,
    rpc_url: &str,
    mint_a: &str,
    mint_b: &str,
) -> Result<Pubkey, String> {
    for &(ma, mb) in &[(mint_a, mint_b), (mint_b, mint_a)] {
        let candidates = get_program_accounts_filtered(
            client,
            rpc_url,
            orca_whirlpool::WHIRLPOOL_PROGRAM,
            653,
            &[(orca_whirlpool::off::MINT_A, ma), (orca_whirlpool::off::MINT_B, mb)],
        )
        .await?;
        for (pk, d) in candidates {
            let liq = u128::from_le_bytes(d[49..65].try_into().unwrap());
            let ts = u16::from_le_bytes(d[41..43].try_into().unwrap());
            let fti = u16::from_le_bytes(d[43..45].try_into().unwrap());
            if liq > 1_000_000 && ts == fti {
                if let Ok(hp) = hydrate_pool_exact(client, rpc_url, Venue::Whirlpool, pk).await {
                    let probe = if ma == WSOL_MINT_STR || mb == WSOL_MINT_STR {
                        10_000_000
                    } else {
                        1_000_000
                    };
                    if hp.exact.quote_exact_in(probe, true).is_ok()
                        && hp.exact.quote_exact_in(probe, false).is_ok()
                    {
                        return Ok(pk);
                    }
                }
            }
        }
    }
    Err(format!("no active standard Whirlpool found for {mint_a}/{mint_b}"))
}

async fn discover_dlmm_wsol_usdc_pools(
    client: &reqwest::Client,
    rpc_url: &str,
) -> Result<(Pubkey, Option<Pubkey>), String> {
    let candidates = get_program_accounts_filtered(
        client,
        rpc_url,
        meteora_dlmm::DLMM_PROGRAM,
        meteora_dlmm::off::POOL_LEN as u64,
        &[(meteora_dlmm::off::MINT_X, WSOL_MINT_STR), (meteora_dlmm::off::MINT_Y, USDC_MINT_STR)],
    )
    .await?;
    let mut no_ext_pool: Option<Pubkey> = None;
    let mut with_ext_pool: Option<Pubkey> = None;
    for (pk, d) in candidates {
        if d.len() < meteora_dlmm::off::POOL_LEN {
            continue;
        }
        if d[meteora_dlmm::off::TOKEN_MINT_X_PROGRAM_FLAG] != 0
            || d[meteora_dlmm::off::TOKEN_MINT_Y_PROGRAM_FLAG] != 0
        {
            continue;
        }
        let Ok(hp) = hydrate_pool_exact(client, rpc_url, Venue::MeteoraDlmm, pk).await else {
            continue;
        };
        if hp.exact.quote_exact_in(10_000_000, true).is_err() {
            continue;
        }
        if hp.dlmm_ext.is_some() && with_ext_pool.is_none() {
            with_ext_pool = Some(pk);
        } else if hp.dlmm_ext.is_none() && no_ext_pool.is_none() {
            no_ext_pool = Some(pk);
        }
        if no_ext_pool.is_some() && with_ext_pool.is_some() {
            break;
        }
    }
    let primary = no_ext_pool
        .or(with_ext_pool)
        .ok_or("no active WSOL/USDC DLMM pool found on Mainnet")?;
    Ok((primary, if no_ext_pool.is_some() { with_ext_pool } else { None }))
}

async fn discover_clmm_pair(
    client: &reqwest::Client,
    rpc_url: &str,
    mint_0: &str,
    mint_1: &str,
) -> Result<Pubkey, String> {
    for &(m0, m1) in &[(mint_0, mint_1), (mint_1, mint_0)] {
        let candidates = get_program_accounts_filtered(
            client,
            rpc_url,
            raydium_clmm::CLMM_PROGRAM,
            raydium_clmm::off::POOL_LEN as u64,
            &[(raydium_clmm::off::MINT_0, m0), (raydium_clmm::off::MINT_1, m1)],
        )
        .await?;
        for (pk, d) in candidates {
            let liq = u128::from_le_bytes(d[237..253].try_into().unwrap());
            if liq > 1_000_000 && hydrate_pool_exact(client, rpc_url, Venue::RaydiumClmm, pk).await.is_ok() {
                return Ok(pk);
            }
        }
    }
    Err(format!("no active CLMM found for {mint_0}/{mint_1}"))
}

#[tokio::test]
#[ignore]
async fn mainnet_sim_clmm_legacy_pda_and_swap_v2() {
    let client = arb_network::http_client::build_router_client(5_000);
    let rpc_url = rpc_url_from_env();
    let wsol = Pubkey::from_str(WSOL_MINT_STR).unwrap();

    // 1. Warmup & prove legacy non-PDA observation_key pool 8sLbNZoA... passes with swap v1 + swap_v2
    let p_leg = Pubkey::from_str(CLMM_LEGACY_SOL_USDC).unwrap();
    let (hp_leg, out_leg_v1, ms1) = verify_one_leg_zero_ulp(
        &client, &rpc_url, Venue::RaydiumClmm, p_leg, wsol, 10_000_000, false,
    )
    .await
    .expect("legacy non-PDA observation_key CLMM swap v1 must pass Mainnet [SIM] with 0-ULP");
    assert_ne!(
        read_pk(&hp_leg.pool_data, raydium_clmm::off::OBSERVATION_KEY),
        raydium_clmm::real::observation_pda(&p_leg),
        "8sLbNZoA... must store explicit non-PDA observation_key"
    );

    let (_, out_leg_v2, ms2) = verify_one_leg_zero_ulp(
        &client, &rpc_url, Venue::RaydiumClmm, p_leg, wsol, 10_000_000, true,
    )
    .await
    .expect("legacy non-PDA observation_key CLMM swap_v2 must pass Mainnet [SIM] with 0-ULP");

    // 2. Standard PDA pool 3ucNos4N... swap v1 + swap_v2
    let p_pda = Pubkey::from_str(CLMM_PDA_SOL_USDC).unwrap();
    let (_, out_pda_v1, ms3) = verify_one_leg_zero_ulp(
        &client, &rpc_url, Venue::RaydiumClmm, p_pda, wsol, 10_000_000, false,
    )
    .await
    .expect("standard PDA CLMM swap v1 must pass Mainnet [SIM] with 0-ULP");

    println!(
        "[TEST-A PASS] 8sLb v1_out={out_leg_v1} ({ms1:.2}ms) | v2_out={out_leg_v2} ({ms2:.2}ms) | 3ucNos v1_out={out_pda_v1} ({ms3:.2}ms)"
    );
}

#[tokio::test]
#[ignore]
async fn mainnet_sim_all_5_dexes_0_ulp_and_dlmm_ext() {
    let client = arb_network::http_client::build_router_client(5_000);
    let rpc_url = rpc_url_from_env();
    let wsol = Pubkey::from_str(WSOL_MINT_STR).unwrap();

    // Pre-warm HTTP/2 connection
    let _ = get_multiple_accounts_with_slot(&client, &rpc_url, &[wsol]).await.unwrap();

    let v4_pool = Pubkey::from_str(V4_SOL_USDC).unwrap();
    let clmm_pool = Pubkey::from_str(CLMM_LEGACY_SOL_USDC).unwrap();
    let cpmm_pool = discover_spl_cpmm_wsol_usdc(&client, &rpc_url).await.unwrap();
    let whirl_pool = discover_whirlpool_pair(&client, &rpc_url, WSOL_MINT_STR, USDC_MINT_STR)
        .await
        .unwrap();
    let (dlmm_pool, dlmm_ext_pool) = discover_dlmm_wsol_usdc_pools(&client, &rpc_url).await.unwrap();

    for (label, venue, pool) in [
        ("RaydiumV4", Venue::RaydiumV4, v4_pool),
        ("RaydiumCpmm", Venue::RaydiumCpmm, cpmm_pool),
        ("RaydiumClmm", Venue::RaydiumClmm, clmm_pool),
        ("OrcaWhirlpool", Venue::Whirlpool, whirl_pool),
        ("MeteoraDlmm", Venue::MeteoraDlmm, dlmm_pool),
    ] {
        let (hp, svm_out, sim_ms) = verify_one_leg_zero_ulp(
            &client, &rpc_url, venue, pool, wsol, 10_000_000, false,
        )
        .await
        .unwrap_or_else(|e| panic!("{label} failed: {e}"));
        println!(
            "[TEST-B PASS] {label:<14} pool={pool} dlmm_ext={:?} svm_out={svm_out} 0-ULP parity t_sim_ms={sim_ms:.2}",
            hp.dlmm_ext.is_some()
        );
    }

    if let Some(ext_pool) = dlmm_ext_pool {
        let (hp, svm_out, sim_ms) = verify_one_leg_zero_ulp(
            &client, &rpc_url, Venue::MeteoraDlmm, ext_pool, wsol, 10_000_000, false,
        )
        .await
        .expect("DLMM pool with Some(bitmap_ext) must pass");
        assert!(hp.dlmm_ext.is_some());
        println!(
            "[TEST-B PASS] MeteoraDlmmExt pool={ext_pool} ext={:?} svm_out={svm_out} t_sim_ms={sim_ms:.2}",
            hp.dlmm_ext
        );
    }
}

#[tokio::test]
#[ignore]
async fn mainnet_sim_multihop_l3_l4_cascade_and_wsol_close() {
    let client = arb_network::http_client::build_router_client(5_000);
    let rpc_url = rpc_url_from_env();
    let payer = Pubkey::from_str(CANARY_PAYER).unwrap();
    let wsol = Pubkey::from_str(WSOL_MINT_STR).unwrap();
    let usdc = Pubkey::from_str(USDC_MINT_STR).unwrap();
    let usdt = Pubkey::from_str(USDT_MINT_STR).unwrap();
    let wsol_ata = derive_ata(&payer, &wsol);

    let canary_alt = load_onchain_alt(&client, &rpc_url, CANARY_ALT_STR)
        .await
        .expect("canary ALT 2ByuMi1H... must exist on Mainnet");

    let whirl_usdc_usdt = discover_whirlpool_pair(&client, &rpc_url, USDC_MINT_STR, USDT_MINT_STR)
        .await
        .unwrap();
    let clmm_usdc_usdt = discover_clmm_pair(&client, &rpc_url, USDC_MINT_STR, USDT_MINT_STR)
        .await
        .unwrap();
    let v4_sol_usdc = Pubkey::from_str(V4_SOL_USDC).unwrap();
    let cpmm_sol_usdc = discover_spl_cpmm_wsol_usdc(&client, &rpc_url).await.unwrap();
    let (dlmm_sol_usdc, _) = discover_dlmm_wsol_usdc_pools(&client, &rpc_url).await.unwrap();
    let whirl_usdt_sol = discover_whirlpool_pair(&client, &rpc_url, USDT_MINT_STR, WSOL_MINT_STR)
        .await
        .unwrap();

    // L=3 multi-hop cycle: WSOL -> USDC (CPMM) -> USDT (Whirlpool) -> WSOL (Whirlpool)
    let legs_l3 = vec![
        (Venue::RaydiumCpmm, cpmm_sol_usdc, wsol, usdc),
        (Venue::Whirlpool, whirl_usdc_usdt, usdc, usdt),
        (Venue::Whirlpool, whirl_usdt_sol, usdt, wsol),
    ];
    // L=4 cycle combining remaining DEXes: WSOL -> USDC (DLMM) -> USDT (CLMM) -> USDC (Whirlpool) -> WSOL (V4)
    let legs_l4 = vec![
        (Venue::MeteoraDlmm, dlmm_sol_usdc, wsol, usdc),
        (Venue::RaydiumClmm, clmm_usdc_usdt, usdc, usdt),
        (Venue::Whirlpool, whirl_usdc_usdt, usdt, usdc),
        (Venue::RaydiumV4, v4_sol_usdc, usdc, wsol),
    ];

    let kamino_cfg = arb_config::KaminoConfig::default();
    let kamino_accts =
        arb_executor::kamino_flash::real::build_accounts_for_payer(&payer, &kamino_cfg).unwrap();
    let borrow = 20_000_000u64; // 0.02 SOL
    let tip = 10_000u64;
    let guard = CascadeGuard::from_bps(0.5, 2);

    for (tag, route) in [("L=3", legs_l3), ("L=4", legs_l4)] {
        let mut passed = false;
        for attempt in 0..3 {
            let mut hps = Vec::with_capacity(route.len());
            let mut dirs = Vec::with_capacity(route.len());
            let mut max_slot = 0u64;
            for &(venue, pool, in_m, _) in &route {
                let hp = hydrate_pool_exact(&client, &rpc_url, venue, pool).await.unwrap();
                max_slot = max_slot.max(hp.slot);
                dirs.push(in_m == hp.mint_a);
                hps.push(hp);
            }
            let arcs: Vec<std::sync::Arc<ExactPool>> =
                hps.iter().map(|hp| std::sync::Arc::new(hp.exact.clone())).collect();
            let leg_curves: Vec<LegCurve<'_>> = arcs
                .iter()
                .zip(dirs.iter())
                .map(|(arc, &a_to_b)| LegCurve::Exact {
                    pool: arc.clone(),
                    a_to_b,
                    dec_in: 6,
                    dec_out: 6,
                })
                .collect();
            let (leg_ins, out_last) = eval_exact_cascade_amounts(
                &leg_curves,
                borrow as f64 / 1_000_000_000.0,
                Some(borrow),
                guard,
            )
            .expect("cascade sizing");

            let swap_pairs: Vec<(String, String)> = route
                .iter()
                .map(|&(_, _, in_m, out_m)| (in_m.to_string(), out_m.to_string()))
                .collect();
            let dex_names: Vec<String> = route
                .iter()
                .map(|&(v, _, _, _)| pool_plan_dex_name(v).to_string())
                .collect();
            let mut plan = build_tx_plan_for_provider_with_guards(
                &swap_pairs,
                &dex_names,
                borrow,
                tip,
                DEFAULT_JITO_TIP,
                900_000,
                "kamino",
                KAMINO_FEE_BPS,
                WSOL_MINT_STR,
                0,
                0,
                Some(&leg_ins),
                true,
                true,
            )
            .unwrap();
            let repay = plan.flash_repay_amount;
            let cover_needed = repay.saturating_sub(out_last);
            let surplus = 5_000u64;
            if let Some(arb_executor::TxInstruction::DexRouterSwap { min_return, .. }) = plan
                .instructions
                .iter_mut()
                .filter(|ix| matches!(ix, arb_executor::TxInstruction::DexRouterSwap { .. }))
                .last()
            {
                *min_return = out_last;
            }

            let balance_resp = client
                .post(&rpc_url)
                .json(&json!({
                    "jsonrpc": "2.0",
                    "id": 1,
                    "method": "getBalance",
                    "params": [payer.to_string(), { "commitment": "processed" }]
                }))
                .send()
                .await
                .unwrap()
                .json::<Value>()
                .await
                .unwrap();
            let pre_payer_lamports = balance_resp
                .pointer("/result/value")
                .and_then(|v| v.as_u64())
                .expect("getBalance(payer) lamports");
            let (_, pre_atas) = get_multiple_accounts_with_slot(
                &client,
                &rpc_url,
                &[derive_ata(&payer, &usdc), derive_ata(&payer, &usdt)],
            )
            .await
            .unwrap();
            let missing_atas = pre_atas.iter().filter(|a| a.is_none()).count() as u64;

            let mut ixs = vec![
                ComputeBudgetInstruction::set_compute_unit_limit(900_000),
                ComputeBudgetInstruction::set_compute_unit_price(0),
                create_idempotent_ata_ix(&payer, &payer, &wsol),
            ];
            for mint_pk in [usdc, usdt] {
                ixs.push(create_idempotent_ata_ix(&payer, &payer, &mint_pk));
            }
            let cover_total = cover_needed + surplus;
            ixs.push(system_instruction::transfer(&payer, &wsol_ata, cover_total));
            ixs.push(sync_native_ix(&wsol_ata));

            let borrow_idx = ixs.len() as u8;
            ixs.push(
                arb_executor::kamino_flash::real::flash_borrow_ix(&kamino_accts, borrow).unwrap(),
            );
            for (idx, ((&(_, _, in_m, out_m), hp), &amt_in)) in
                route.iter().zip(hps.iter()).zip(leg_ins.iter()).enumerate()
            {
                let min_ret = if idx + 1 < leg_ins.len() {
                    leg_ins[idx + 1]
                } else {
                    out_last
                };
                ixs.push(
                    build_leg_swap_ix(hp, &payer, &in_m, &out_m, amt_in, min_ret, false).unwrap(),
                );
            }
            ixs.push(
                arb_executor::kamino_flash::real::flash_repay_ix(&kamino_accts, borrow, borrow_idx)
                    .unwrap(),
            );
            ixs.push(close_wsol_ata_ix(&payer, &wsol_ata));
            ixs.push(system_instruction::transfer(
                &payer,
                &Pubkey::from_str(DEFAULT_JITO_TIP).unwrap(),
                tip,
            ));

            let sim = simulate_v0_http2(
                &client,
                &rpc_url,
                &payer,
                &ixs,
                std::slice::from_ref(&canary_alt),
                Some(max_slot),
                &[payer, wsol_ata],
            )
            .await
            .unwrap();
            assert!(
                sim.wire_size <= 1232,
                "[{tag}] V0 wire_size={} exceeds 1232B even with ALT {CANARY_ALT_STR}",
                sim.wire_size
            );
            if sim.err.is_some() {
                if sim.sim_slot > max_slot && attempt < 2 {
                    continue;
                }
                panic!("[{tag}] Mainnet [SIM] REVERT err={:?} logs={:?}", sim.err, sim.logs);
            }
            assert!(
                sim.accounts[1].is_none(),
                "[{tag}] wSOL ATA must be closed inline by CloseWsolAta"
            );
            let (post_payer_lamports, _) =
                sim.accounts[0].as_ref().expect("payer account returned");
            let ata_rent = arb_executor::confirmation::ATA_RENT_LAMPORTS;
            let base_tx_fee = 5_000u64;
            let min_expected_post =
                pre_payer_lamports - base_tx_fee - missing_atas * ata_rent - cover_needed - tip;
            if *post_payer_lamports < min_expected_post
                || *post_payer_lamports > min_expected_post + 10_000
            {
                if sim.sim_slot > max_slot && attempt < 2 {
                    continue;
                }
                panic!(
                    "[{tag}] SOL conservation mismatch: post={post_payer_lamports} expected~={min_expected_post} (pre={pre_payer_lamports} missing_atas={missing_atas} cover={cover_needed} tip={tip})"
                );
            }
            println!(
                "[TEST-C PASS] {tag} wire_size={}B leg_ins={leg_ins:?} out_last={out_last} repay={repay} cover={cover_total} post_payer={post_payer_lamports} delta={} cu={:?} t_sim_ms={:.2}",
                sim.wire_size,
                (*post_payer_lamports as i128) - (min_expected_post as i128),
                sim.units_consumed,
                sim.sim_ms
            );
            passed = true;
            break;
        }
        assert!(passed, "[{tag}] failed to achieve clean single-slot simulation after 3 tries");
    }
}
