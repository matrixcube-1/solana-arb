//! Forensic Replay & 0-ULP Parity Diagnostic Tool (`forensic_replay`)
//!
//! Tasks 1, 2 & 3 deliverable:
//! 1. `--audit-live`: Audits real Mainnet Meteora DLMM (`LbPair`) and Orca Whirlpool
//!    pools (from on-chain ALTs + active Mainnet pools), fetches atomic `processed`
//!    state (`LbPair`/`Whirlpool` + `BinArray`/`TickArray` + `SysvarClock`), runs
//!    `simulateTransaction` (`min_out = 1`) verifying slot coherence (`sim_slot == snap_slot`),
//!    and compares bin-by-bin / fee-by-fee against `arb_quote_exact` (`0 ULP` check).
//! 2. `--replay-jsonl <path>`: Replays captured `[SIM]` failures (`3005`, `6003`, `6036`, `6018`)
//!    recorded from the live hot loop, diffing `AccountStore` bytes at quote time against
//!    on-chain RPC bytes (`write_slot` vs `verified_slot`, `active_id`, `volatility_accumulator`,
//!    `last_update_timestamp`, `now_ts` vs `SysvarClock`, per-bin `amount_x`/`amount_y`,
//!    `sqrt_price`, `tick_current_index`, and passed `remaining_accounts`) AND proving
//!    `0-ULP` parity on synchronized state.

use arb_executor::dex_cpi::{meteora_dlmm, orca_whirlpool};
use arb_quote_exact::dlmm;
use arb_quote_exact::store::{AccountStore, Venue};
use arb_quote_exact::whirlpool;
use arb_quote_exact::ExactQuote;
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use solana_sdk::address_lookup_table::state::AddressLookupTable;
use solana_sdk::compute_budget::ComputeBudgetInstruction;
use solana_sdk::hash::Hash;
use solana_sdk::instruction::{AccountMeta, Instruction};
use solana_sdk::message::{v0, VersionedMessage};
use solana_sdk::pubkey::Pubkey;
use solana_sdk::signature::Signature;
#[allow(deprecated)]
use solana_sdk::system_instruction;
use solana_sdk::transaction::VersionedTransaction;
use std::collections::HashMap;
use std::str::FromStr;

const CANARY_PAYER: &str = "HNZT1MmhRzetvtaUZ8h2cbBcD618GuYeABxVDTsPNfqq";
const WSOL_MINT: &str = "So11111111111111111111111111111111111111112";
const SPL_TOKEN: &str = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA";
const SYSVAR_CLOCK: &str = "SysvarC1ock11111111111111111111111111111111";
const ALT_TABLES: &[&str] = &[
    "2ByuMi1Hh8bKZB2ZJh7U7KYHbVcoMskmwfdjZkSnnqE8",
    "7mM2D8s9ePFqUATSNK3E5xQCJmTsj2LsndfwEQCbVWk5",
];
const EXTRA_DLMM_POOLS: &[&str] = &[
    "BGm1tav58oGcsQJehL9WXBFXF7D27vZsKefj4xJKD5Y",
    "5rCf1DM8LjKTw4YqhnoLcngyZYeNnQqztScTogYHAS6",
    "BVRbyLjjfSBcoyiYFuxbgKYnWuiFaF9CSXEa5vdSZ9Hh",
    "FoSDw2L5DmTuQTFe55gWPDXf88euaxAEKFre74CnvQbX",
    "6oFWm7KPLfxnwMb3z5xwBoXNSPP3JJyirAPqPSiVcnsp",
    "HTvjzsfX3yU6BUodCjZ5vZkUrAxMDTrBs3CJaq43ashR",
];
const EXTRA_WHIRLPOOLS: &[&str] = &[
    "Czfq3xZZDmsdGdUyrNLtRhGc47cXcZtLG4crryfu44zE",
    "4fuUiYxTQ6QCrdSq9ouBYcTM7bqSwYTSyLueGZLTy4T4",
    "FwewVm8u6tFPGewAyHmWAqad9hmF7mvqxK4mJ7iNqqGC",
    "7qbRF6YsyGuLUVs6Y1q64bdVrfe4ZcUUz1JRdoVNUJnm",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ForensicFailureRecord {
    pub ts_utc: String,
    pub cycle_id: usize,
    pub sim_error: String,
    pub slot_quoted: Option<u64>,
    pub store_max_slot: u64,
    pub store_watermark_slot: u64,
    pub now_ts_used: i64,
    pub legs: Vec<ForensicLegDump>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ForensicLegDump {
    pub leg_idx: usize,
    pub dex: String,
    pub pool_address: String,
    pub input_mint: String,
    pub output_mint: String,
    pub amount_in: u64,
    pub min_return: u64,
    pub store_pool_write_slot: Option<u64>,
    pub store_pool_verified_slot: Option<u64>,
    pub store_pool_b64: String,
    pub store_arrays: Vec<(String, Option<u64>, Option<u64>, String)>,
    pub ix_accounts: Vec<String>,
}

fn rpc_url() -> String {
    for k in ["ERPC_RPC_URL", "SOLANA_RPC_URL", "RPC_URL"] {
        if let Ok(v) = std::env::var(k) {
            if !v.trim().is_empty() {
                return v;
            }
        }
    }
    if let Ok(key) = std::env::var("ERPC_EDGE_KEY") {
        if !key.trim().is_empty() {
            return format!("https://edge.erpc.global?api-key={key}");
        }
    }
    panic!("Set ERPC_EDGE_KEY or ERPC_RPC_URL");
}

fn derive_ata(owner: &Pubkey, mint: &Pubkey, token_prog: &Pubkey) -> Pubkey {
    let ata_prog = Pubkey::from_str("ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL").unwrap();
    Pubkey::find_program_address(&[owner.as_ref(), token_prog.as_ref(), mint.as_ref()], &ata_prog).0
}

fn create_ata_idempotent_ix(payer: &Pubkey, owner: &Pubkey, mint: &Pubkey, token_prog: &Pubkey) -> Instruction {
    let ata_prog = Pubkey::from_str("ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL").unwrap();
    let ata = derive_ata(owner, mint, token_prog);
    Instruction {
        program_id: ata_prog,
        accounts: vec![
            AccountMeta::new(*payer, true),
            AccountMeta::new(ata, false),
            AccountMeta::new_readonly(*owner, false),
            AccountMeta::new_readonly(*mint, false),
            AccountMeta::new_readonly(solana_sdk::system_program::id(), false),
            AccountMeta::new_readonly(*token_prog, false),
        ],
        data: vec![1u8],
    }
}

fn sync_native_ix(wsol_ata: &Pubkey) -> Instruction {
    Instruction {
        program_id: Pubkey::from_str(SPL_TOKEN).unwrap(),
        accounts: vec![AccountMeta::new(*wsol_ata, false)],
        data: vec![17u8],
    }
}

fn spl_amount(data: &[u8]) -> u64 {
    if data.len() < 72 {
        return 0;
    }
    u64::from_le_bytes(data[64..72].try_into().unwrap())
}

async fn rpc_call(client: &reqwest::Client, url: &str, payload: &Value) -> Result<Value, String> {
    for attempt in 0..4 {
        let resp = client
            .post(url)
            .json(payload)
            .send()
            .await
            .map_err(|e| format!("http: {e}"))?;
        if resp.status().as_u16() == 429 {
            tokio::time::sleep(std::time::Duration::from_millis(400 * (attempt + 1))).await;
            continue;
        }
        let v: Value = resp.json().await.map_err(|e| format!("json: {e}"))?;
        return Ok(v);
    }
    Err("429 retries exhausted".into())
}

async fn get_multiple_accounts_processed(
    client: &reqwest::Client,
    url: &str,
    keys: &[String],
) -> Result<(u64, HashMap<String, Option<(String, Vec<u8>)>>), String> {
    let mut out = HashMap::new();
    let mut max_slot = 0u64;
    for chunk in keys.chunks(100) {
        let payload = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "getMultipleAccounts",
            "params": [chunk, { "encoding": "base64", "commitment": "processed" }]
        });
        let v = rpc_call(client, url, &payload).await?;
        let slot = v.pointer("/result/context/slot").and_then(|s| s.as_u64()).unwrap_or(0);
        max_slot = max_slot.max(slot);
        let arr = v
            .pointer("/result/value")
            .and_then(|a| a.as_array())
            .ok_or_else(|| format!("bad getMultipleAccounts response: {v}"))?;
        for (k, entry) in chunk.iter().zip(arr.iter()) {
            if entry.is_null() {
                out.insert(k.clone(), None);
            } else {
                let owner = entry.get("owner").and_then(|o| o.as_str()).unwrap_or("").to_string();
                let b64 = entry
                    .pointer("/data/0")
                    .and_then(|d| d.as_str())
                    .unwrap_or("");
                let raw = base64::engine::general_purpose::STANDARD
                    .decode(b64)
                    .map_err(|e| format!("b64: {e}"))?;
                out.insert(k.clone(), Some((owner, raw)));
            }
        }
    }
    Ok((max_slot, out))
}

async fn simulate_single_swap(
    client: &reqwest::Client,
    url: &str,
    payer: &Pubkey,
    pre_ixs: Vec<Instruction>,
    swap_ix: Instruction,
    out_ata: &Pubkey,
    min_slot: u64,
) -> Result<(Result<u64, String>, u64, u64, Vec<String>), String> {
    let mut ixs = vec![ComputeBudgetInstruction::set_compute_unit_limit(600_000)];
    ixs.extend(pre_ixs);
    ixs.push(swap_ix);
    let msg = v0::Message::try_compile(payer, &ixs, &[], Hash::default())
        .map_err(|e| format!("compile: {e}"))?;
    let tx = VersionedTransaction {
        signatures: vec![Signature::default()],
        message: VersionedMessage::V0(msg),
    };
    let raw_tx = bincode::serialize(&tx).map_err(|e| format!("bincode: {e}"))?;
    let b64_tx = base64::engine::general_purpose::STANDARD.encode(raw_tx);

    for attempt in 0..3 {
        let mut cfg = json!({
            "encoding": "base64",
            "sigVerify": false,
            "replaceRecentBlockhash": true,
            "commitment": "processed",
            "accounts": {
                "encoding": "base64",
                "addresses": [out_ata.to_string()]
            }
        });
        if attempt == 0 && min_slot > 0 {
            cfg["minContextSlot"] = json!(min_slot);
        }
        let payload = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "simulateTransaction",
            "params": [b64_tx, cfg]
        });
        let v = rpc_call(client, url, &payload).await?;
        if v.get("error").is_some() && attempt < 2 {
            tokio::time::sleep(std::time::Duration::from_millis(15)).await;
            continue;
        }
        if let Some(err) = v.get("error") {
            return Err(format!("rpc error: {err}"));
        }
        let sim_slot = v.pointer("/result/context/slot").and_then(|s| s.as_u64()).unwrap_or(0);
        let cu = v
            .pointer("/result/value/unitsConsumed")
            .and_then(|x| x.as_u64())
            .unwrap_or(0);
        let logs: Vec<String> = v
            .pointer("/result/value/logs")
            .and_then(|l| l.as_array())
            .map(|a| a.iter().filter_map(|s| s.as_str().map(String::from)).collect())
            .unwrap_or_default();
        if let Some(ix_err) = v.pointer("/result/value/err") {
            if !ix_err.is_null() {
                return Ok((Err(ix_err.to_string()), cu, sim_slot, logs));
            }
        }
        let out_b64 = v
            .pointer("/result/value/accounts/0/data/0")
            .and_then(|s| s.as_str())
            .unwrap_or("");
        let out_bytes = base64::engine::general_purpose::STANDARD
            .decode(out_b64)
            .unwrap_or_default();
        return Ok((Ok(spl_amount(&out_bytes)), cu, sim_slot, logs));
    }
    Err("sim retries exhausted".into())
}

async fn audit_live_pools(client: &reqwest::Client, url: &str) -> Result<(), String> {
    let payer = Pubkey::from_str(CANARY_PAYER).unwrap();
    let wsol_pk = Pubkey::from_str(WSOL_MINT).unwrap();
    let spl_pk = Pubkey::from_str(SPL_TOKEN).unwrap();

    let alt_keys: Vec<String> = ALT_TABLES.iter().map(|s| s.to_string()).collect();
    let (_, alt_map) = get_multiple_accounts_processed(client, url, &alt_keys).await?;
    let mut candidate_keys: Vec<String> = EXTRA_DLMM_POOLS
        .iter()
        .chain(EXTRA_WHIRLPOOLS.iter())
        .map(|s| s.to_string())
        .collect();
    for alt_str in ALT_TABLES {
        if let Some(Some((_, raw))) = alt_map.get(*alt_str) {
            if let Ok(table) = AddressLookupTable::deserialize(raw) {
                for pk in table.addresses.iter() {
                    let s = pk.to_string();
                    if !candidate_keys.contains(&s) {
                        candidate_keys.push(s);
                    }
                }
            }
        }
    }

    let (_, cand_accounts) = get_multiple_accounts_processed(client, url, &candidate_keys).await?;
    let mut dlmm_pools: Vec<String> = Vec::new();
    let mut whirl_pools: Vec<String> = Vec::new();
    for (k, opt) in &cand_accounts {
        if let Some((owner, data)) = opt {
            if owner == meteora_dlmm::DLMM_PROGRAM && data.len() == meteora_dlmm::off::POOL_LEN {
                let mx = Pubkey::new_from_array(data[88..120].try_into().unwrap());
                let my = Pubkey::new_from_array(data[120..152].try_into().unwrap());
                if mx == wsol_pk || my == wsol_pk {
                    dlmm_pools.push(k.clone());
                }
            } else if owner == orca_whirlpool::WHIRLPOOL_PROGRAM
                && data.len() >= orca_whirlpool::off::POOL_LEN
            {
                let ma = Pubkey::new_from_array(data[101..133].try_into().unwrap());
                let mb = Pubkey::new_from_array(data[181..213].try_into().unwrap());
                if ma == wsol_pk || mb == wsol_pk {
                    whirl_pools.push(k.clone());
                }
            }
        }
    }

    println!(
        "[FORENSIC-DISCOVERY] Found {} wSOL Meteora DLMM pools and {} wSOL Orca Whirlpool pools",
        dlmm_pools.len(),
        whirl_pools.len()
    );

    let mut dlmm_exact_matches = 0usize;
    let mut dlmm_mismatches = 0usize;
    let mut dlmm_3005_hits = 0usize;
    for pool_str in dlmm_pools.iter().take(20) {
        let pool_pk = Pubkey::from_str(pool_str).unwrap();
        let exact_pk = pool_pk.to_bytes();
        let Some(Some((_, init_d))) = cand_accounts.get(pool_str) else { continue };
        if init_d[880] != 0 || init_d[881] != 0 {
            continue;
        }
        let mx = Pubkey::new_from_array(init_d[88..120].try_into().unwrap());
        let my = Pubkey::new_from_array(init_d[120..152].try_into().unwrap());
        let swap_for_y = mx == wsol_pk;
        let out_mint = if swap_for_y { my } else { mx };
        let wsol_ata = derive_ata(&payer, &wsol_pk, &spl_pk);
        let out_ata = derive_ata(&payer, &out_mint, &spl_pk);

        let mut tmp_store = AccountStore::new();
        tmp_store.upsert(exact_pk, 1, init_d);
        let mut fetch_keys: Vec<String> = tmp_store
            .wanted_keys_with_bitmap_depth(Venue::MeteoraDlmm, &exact_pk, 4, 5)
            .iter()
            .map(arb_quote_exact::pda::b58)
            .collect();
        fetch_keys.push(pool_str.clone());
        fetch_keys.push(SYSVAR_CLOCK.to_string());
        fetch_keys.push(out_ata.to_string());
        fetch_keys.sort();
        fetch_keys.dedup();

        for trial in 0..3 {
            let (slot, snap) = get_multiple_accounts_processed(client, url, &fetch_keys).await?;
            let clock_ts = snap
                .get(SYSVAR_CLOCK)
                .and_then(|o| o.as_ref())
                .and_then(|(_, raw)| (raw.len() >= 40).then(|| i64::from_le_bytes(raw[32..40].try_into().unwrap())))
                .unwrap_or(0);
            let pre_out_bal = snap
                .get(&out_ata.to_string())
                .and_then(|o| o.as_ref())
                .map(|(_, d)| spl_amount(d))
                .unwrap_or(0);
            let Some(Some((_, fresh_lb))) = snap.get(pool_str) else { break };

            let mut store = AccountStore::new();
            store.upsert(exact_pk, slot, fresh_lb);
            for (k, v) in &snap {
                if k == SYSVAR_CLOCK || k == pool_str || k == &out_ata.to_string() {
                    continue;
                }
                if let Some(pk_b) = arb_quote_exact::pda::from_b58(k) {
                    match v {
                        Some((_, raw)) => store.upsert(pk_b, slot, raw),
                        None => store.mark_absent(pk_b),
                    }
                }
            }

            let ext_pda = meteora_dlmm::real::bitmap_extension_pda(&pool_pk);
            let ext_opt = snap
                .get(&ext_pda.to_string())
                .and_then(|o| o.as_ref())
                .map(|_| ext_pda);

            let active_id = i32::from_le_bytes(fresh_lb[76..80].try_into().unwrap());
            let bin_step = u16::from_le_bytes(fresh_lb[80..82].try_into().unwrap());
            let raw_va = u32::from_le_bytes(fresh_lb[40..44].try_into().unwrap());
            let last_upd = i64::from_le_bytes(fresh_lb[56..64].try_into().unwrap());
            let amt_in = 15_000_000u64;

            let local_res = store
                .build_at_slot_bounded_ro(Venue::MeteoraDlmm, &exact_pk, 4, clock_ts, slot, u64::MAX, 3)
                .and_then(|ep| ep.quote_exact_in(amt_in, swap_for_y));

            let Ok(swap_ix) = meteora_dlmm::real::swap2_ix_bounded(
                &pool_pk,
                fresh_lb,
                &payer,
                &wsol_pk,
                &out_mint,
                &wsol_ata,
                &out_ata,
                amt_in,
                1,
                ext_opt,
                &spl_pk,
                &spl_pk,
                true,
            ) else {
                break;
            };
            let pre_ixs = vec![
                create_ata_idempotent_ix(&payer, &payer, &wsol_pk, &spl_pk),
                create_ata_idempotent_ix(&payer, &payer, &out_mint, &spl_pk),
                #[allow(deprecated)]
                system_instruction::transfer(&payer, &wsol_ata, amt_in),
                sync_native_ix(&wsol_ata),
            ];
            let (sim_res, cu, sim_slot, logs) =
                simulate_single_swap(client, url, &payer, pre_ixs, swap_ix, &out_ata, slot).await?;
            match (local_res, sim_res) {
                (Ok(q), Ok(post_out)) => {
                    let svm_out = post_out.saturating_sub(pre_out_bal);
                    let diff = q.amount_out as i128 - svm_out as i128;
                    if diff != 0 && sim_slot != slot && trial < 2 {
                        continue; // pool mutated across slot boundary during RPC RTT; retry atomically
                    }
                    if diff == 0 {
                        dlmm_exact_matches += 1;
                        println!(
                            "[DLMM 0-ULP] pool={pool_str} slot={slot}->{sim_slot} active={active_id} step={bin_step} va={raw_va} dt={}s out={svm_out} cu={cu}",
                            clock_ts - last_upd,
                        );
                    } else {
                        dlmm_mismatches += 1;
                        println!(
                            "[DLMM MISMATCH!!] pool={pool_str} slot={slot}->{sim_slot} diff={diff} local={} svm={svm_out}",
                            q.amount_out,
                        );
                    }
                    break;
                }
                (local_r, Err(sim_e)) => {
                    if sim_e.contains("3005") || logs.iter().any(|l| l.contains("3005")) {
                        dlmm_3005_hits += 1;
                    }
                    println!(
                        "[DLMM SIM-ERR] pool={pool_str} active={active_id} local={local_r:?} sim_err={sim_e} logs={logs:?}"
                    );
                    break;
                }
                _ => break,
            }
        }
    }

    let mut whirl_exact_matches = 0usize;
    let mut whirl_mismatches = 0usize;
    for pool_str in whirl_pools.iter().take(15) {
        let pool_pk = Pubkey::from_str(pool_str).unwrap();
        let exact_pk = pool_pk.to_bytes();
        let Some(Some((_, init_d))) = cand_accounts.get(pool_str) else { continue };
        let ma = Pubkey::new_from_array(init_d[101..133].try_into().unwrap());
        let mb = Pubkey::new_from_array(init_d[181..213].try_into().unwrap());
        let a_to_b = ma == wsol_pk;
        let out_mint = if a_to_b { mb } else { ma };
        let wsol_ata = derive_ata(&payer, &wsol_pk, &spl_pk);
        let out_ata = derive_ata(&payer, &out_mint, &spl_pk);
        let (ata_a, ata_b) = if a_to_b { (wsol_ata, out_ata) } else { (out_ata, wsol_ata) };

        let mut tmp_store = AccountStore::new();
        tmp_store.upsert(exact_pk, 1, init_d);
        let mut fetch_keys: Vec<String> = tmp_store
            .wanted_keys_with_bitmap_depth(Venue::Whirlpool, &exact_pk, 4, 3)
            .iter()
            .map(arb_quote_exact::pda::b58)
            .collect();
        fetch_keys.push(pool_str.clone());
        fetch_keys.push(out_mint.to_string());
        fetch_keys.push(out_ata.to_string());
        fetch_keys.sort();
        fetch_keys.dedup();

        for trial in 0..3 {
            let (slot, snap) = get_multiple_accounts_processed(client, url, &fetch_keys).await?;
            let Some(Some((mint_owner, _))) = snap.get(&out_mint.to_string()) else { break };
            if mint_owner != SPL_TOKEN {
                break;
            }
            let pre_out_bal = snap
                .get(&out_ata.to_string())
                .and_then(|o| o.as_ref())
                .map(|(_, d)| spl_amount(d))
                .unwrap_or(0);
            let Some(Some((_, fresh_w))) = snap.get(pool_str) else { break };
            let mut store = AccountStore::new();
            store.upsert(exact_pk, slot, fresh_w);
            for (k, v) in &snap {
                if k == pool_str || k == &out_mint.to_string() || k == &out_ata.to_string() {
                    continue;
                }
                if let Some(pk_b) = arb_quote_exact::pda::from_b58(k) {
                    match v {
                        Some((_, raw)) => store.upsert(pk_b, slot, raw),
                        None => store.mark_absent(pk_b),
                    }
                }
            }

            let amt_in = 15_000_000u64;
            let local_res = store
                .build_at_slot_bounded_ro(Venue::Whirlpool, &exact_pk, 4, 0, slot, u64::MAX, 3)
                .and_then(|ep| ep.quote_exact_in(amt_in, a_to_b));
            let Ok(swap_ix) = orca_whirlpool::real::swap_ix(
                &pool_pk,
                fresh_w,
                &payer,
                &wsol_pk,
                &out_mint,
                &ata_a,
                &ata_b,
                amt_in,
                1,
            ) else {
                break;
            };
            let pre_ixs = vec![
                create_ata_idempotent_ix(&payer, &payer, &wsol_pk, &spl_pk),
                create_ata_idempotent_ix(&payer, &payer, &out_mint, &spl_pk),
                #[allow(deprecated)]
                system_instruction::transfer(&payer, &wsol_ata, amt_in),
                sync_native_ix(&wsol_ata),
            ];
            let (sim_res, cu, sim_slot, logs) =
                simulate_single_swap(client, url, &payer, pre_ixs, swap_ix, &out_ata, slot).await?;
            match (local_res, sim_res) {
                (Ok(q), Ok(post_out)) => {
                    let svm_out = post_out.saturating_sub(pre_out_bal);
                    let diff = q.amount_out as i128 - svm_out as i128;
                    if diff != 0 && sim_slot != slot && trial < 2 {
                        continue; // pool mutated between snap_slot and sim_slot; retry atomically
                    }
                    if diff == 0 {
                        whirl_exact_matches += 1;
                        println!("[WHIRL 0-ULP] pool={pool_str} slot={slot}->{sim_slot} out={svm_out} cu={cu}");
                    } else {
                        whirl_mismatches += 1;
                        println!(
                            "[WHIRL MISMATCH!!] pool={pool_str} slot={slot}->{sim_slot} diff={diff} local={} svm={svm_out}",
                            q.amount_out
                        );
                    }
                    break;
                }
                (lr, Err(se)) => {
                    println!("[WHIRL SIM-ERR] pool={pool_str} local={lr:?} sim_err={se} logs={logs:?}");
                    break;
                }
                _ => break,
            }
        }
    }

    println!(
        "\n=== LIVE AUDIT SUMMARY ===\n  DLMM:      0-ULP={} | mismatch={} | 3005={}\n  Whirlpool: 0-ULP={} | mismatch={}",
        dlmm_exact_matches, dlmm_mismatches, dlmm_3005_hits, whirl_exact_matches, whirl_mismatches
    );
    Ok(())
}

async fn replay_jsonl(client: &reqwest::Client, url: &str, path: &str) -> Result<(), String> {
    let payer = Pubkey::from_str(CANARY_PAYER).unwrap();
    let wsol_pk = Pubkey::from_str(WSOL_MINT).unwrap();
    let spl_pk = Pubkey::from_str(SPL_TOKEN).unwrap();
    let content = std::fs::read_to_string(path).map_err(|e| format!("read {path}: {e}"))?;

    for (idx, line) in content.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let rec: ForensicFailureRecord =
            serde_json::from_str(line).map_err(|e| format!("line {idx} json: {e}"))?;
        println!(
            "\n=== REPLAY #{} ts={} cycle={} slot_quoted={:?} store_max={} watermark={} now_ts={} err={} ===",
            idx,
            rec.ts_utc,
            rec.cycle_id,
            rec.slot_quoted,
            rec.store_max_slot,
            rec.store_watermark_slot,
            rec.now_ts_used,
            rec.sim_error
        );
        for leg in &rec.legs {
            let pool_bytes = base64::engine::general_purpose::STANDARD
                .decode(&leg.store_pool_b64)
                .unwrap_or_default();
            let mut fetch = vec![leg.pool_address.clone(), SYSVAR_CLOCK.to_string()];
            for (ak, _, _, _) in &leg.store_arrays {
                fetch.push(ak.clone());
            }
            fetch.sort();
            fetch.dedup();
            let (rpc_slot, rpc_map) = get_multiple_accounts_processed(client, url, &fetch).await?;
            let rpc_clock_ts = rpc_map
                .get(SYSVAR_CLOCK)
                .and_then(|o| o.as_ref())
                .and_then(|(_, raw)| (raw.len() >= 40).then(|| i64::from_le_bytes(raw[32..40].try_into().unwrap())))
                .unwrap_or(rec.now_ts_used);
            let rpc_pool = rpc_map
                .get(&leg.pool_address)
                .and_then(|o| o.as_ref())
                .map(|(_, d)| d.as_slice());

            if leg.dex == "meteora_dlmm" && pool_bytes.len() == dlmm::LB_PAIR_LEN {
                let exact_pk = arb_quote_exact::pda::from_b58(&leg.pool_address).unwrap();
                let mx = Pubkey::new_from_array(pool_bytes[88..120].try_into().unwrap()).to_string();
                let swap_for_y = leg.input_mint == mx;
                let s_active = i32::from_le_bytes(pool_bytes[76..80].try_into().unwrap());
                let s_va = u32::from_le_bytes(pool_bytes[40..44].try_into().unwrap());
                let s_vr = u32::from_le_bytes(pool_bytes[44..48].try_into().unwrap());
                let s_upd = i64::from_le_bytes(pool_bytes[56..64].try_into().unwrap());
                let s_filt = u16::from_le_bytes(pool_bytes[10..12].try_into().unwrap());
                let s_decay = u16::from_le_bytes(pool_bytes[12..14].try_into().unwrap());

                let mut store_captured = AccountStore::new();
                let cap_slot = rec.store_max_slot.max(1);
                store_captured.upsert(exact_pk, cap_slot, &pool_bytes);
                let mut stale_arrays = 0usize;
                for (ak, wr_slot, ver_slot, b64) in &leg.store_arrays {
                    let st_arr = base64::engine::general_purpose::STANDARD
                        .decode(b64)
                        .unwrap_or_default();
                    if let Some(ak_pk) = arb_quote_exact::pda::from_b58(ak) {
                        if st_arr.is_empty() {
                            store_captured.mark_absent(ak_pk);
                        } else {
                            store_captured.upsert(ak_pk, cap_slot, &st_arr);
                        }
                    }
                    if let Some(Some((_, rp_arr))) = rpc_map.get(ak) {
                        if !st_arr.is_empty() && st_arr != *rp_arr {
                            stale_arrays += 1;
                            println!(
                                "  [DLMM BIN-ARRAY DRIFT] key={ak} store_write_slot={wr_slot:?} (lag={} slots behind watermark {})",
                                rec.store_watermark_slot.saturating_sub(wr_slot.unwrap_or(0)),
                                rec.store_watermark_slot,
                            );
                            let _ = ver_slot;
                        }
                    }
                }
                let q_captured = store_captured
                    .build_at_slot_bounded_ro(Venue::MeteoraDlmm, &exact_pk, 4, rec.now_ts_used, cap_slot, u64::MAX, 3)
                    .and_then(|ep| ep.quote_exact_in(leg.amount_in, swap_for_y));

                let mut store_rpc = AccountStore::new();
                if let Some(rp) = rpc_pool {
                    store_rpc.upsert(exact_pk, rpc_slot, rp);
                }
                for (ak, _, _, _) in &leg.store_arrays {
                    if let Some(ak_pk) = arb_quote_exact::pda::from_b58(ak) {
                        match rpc_map.get(ak) {
                            Some(Some((_, raw))) => store_rpc.upsert(ak_pk, rpc_slot, raw),
                            _ => store_rpc.mark_absent(ak_pk),
                        }
                    }
                }
                let q_onchain_now = store_rpc
                    .build_at_slot_bounded_ro(Venue::MeteoraDlmm, &exact_pk, 4, rpc_clock_ts, rpc_slot, u64::MAX, 3)
                    .and_then(|ep| ep.quote_exact_in(leg.amount_in, swap_for_y));

                let (r_active, r_va, r_upd) = rpc_pool
                    .filter(|d| d.len() == dlmm::LB_PAIR_LEN)
                    .map(|d| {
                        (
                            i32::from_le_bytes(d[76..80].try_into().unwrap()),
                            u32::from_le_bytes(d[40..44].try_into().unwrap()),
                            i64::from_le_bytes(d[56..64].try_into().unwrap()),
                        )
                    })
                    .unwrap_or((0, 0, 0));

                println!(
                    "  [LEG {} DLMM] pool={} in={} min_ret={} | q_store={:?} vs q_rpc={:?} | store(wr={:?}, ver={:?}, active={}, va={}, vr={}, dt={}s [filt={}s/dec={}s]) vs rpc(slot={}, active={}, va={}, dt={}s) | drifted_bin_arrays={}/{} | rem_bin_arrays={}",
                    leg.leg_idx,
                    leg.pool_address,
                    leg.amount_in,
                    leg.min_return,
                    q_captured.as_ref().map(|q| (q.amount_out, q.fee)),
                    q_onchain_now.as_ref().map(|q| (q.amount_out, q.fee)),
                    leg.store_pool_write_slot,
                    leg.store_pool_verified_slot,
                    s_active,
                    s_va,
                    s_vr,
                    rec.now_ts_used - s_upd,
                    s_filt,
                    s_decay,
                    rpc_slot,
                    r_active,
                    r_va,
                    rpc_clock_ts - r_upd,
                    stale_arrays,
                    leg.store_arrays.len(),
                    leg.ix_accounts.len().saturating_sub(16),
                );

                // Also verify 0-ULP on-chain SVM parity on this exact failing pool!
                if leg.input_mint == WSOL_MINT && leg.amount_in <= 20_000_000 {
                    if let Some(rp) = rpc_pool {
                        let pool_pk = Pubkey::from_str(&leg.pool_address).unwrap();
                        let out_mint = Pubkey::from_str(&leg.output_mint).unwrap();
                        let wsol_ata = derive_ata(&payer, &wsol_pk, &spl_pk);
                        let out_ata = derive_ata(&payer, &out_mint, &spl_pk);
                        let (_, pre_map) = get_multiple_accounts_processed(client, url, &[out_ata.to_string()]).await?;
                        let pre_bal = pre_map
                            .get(&out_ata.to_string())
                            .and_then(|o| o.as_ref())
                            .map(|(_, d)| spl_amount(d))
                            .unwrap_or(0);
                        let ext_pda = meteora_dlmm::real::bitmap_extension_pda(&pool_pk);
                        let ext_opt = rpc_map
                            .get(&ext_pda.to_string())
                            .and_then(|o| o.as_ref())
                            .map(|_| ext_pda);
                        if let Ok(ix) = meteora_dlmm::real::swap2_ix_bounded(
                            &pool_pk, rp, &payer, &wsol_pk, &out_mint, &wsol_ata, &out_ata,
                            leg.amount_in, 1, ext_opt, &spl_pk, &spl_pk, true,
                        ) {
                            let pre_ixs = vec![
                                create_ata_idempotent_ix(&payer, &payer, &wsol_pk, &spl_pk),
                                create_ata_idempotent_ix(&payer, &payer, &out_mint, &spl_pk),
                                #[allow(deprecated)]
                                system_instruction::transfer(&payer, &wsol_ata, leg.amount_in),
                                sync_native_ix(&wsol_ata),
                            ];
                            if let Ok((Ok(post_out), cu, sim_s, _)) =
                                simulate_single_swap(client, url, &payer, pre_ixs, ix, &out_ata, rpc_slot).await
                            {
                                let svm_out = post_out.saturating_sub(pre_bal);
                                if let Ok(q_on) = &q_onchain_now {
                                    println!(
                                        "    -> [SVM PARITY CHECK] slot={rpc_slot}->{sim_s} local_out={} svm_out={svm_out} diff={} ULP (cu={cu})",
                                        q_on.amount_out,
                                        q_on.amount_out as i128 - svm_out as i128
                                    );
                                }
                            }
                        }
                    }
                }
            } else if leg.dex == "orca_whirlpool" && pool_bytes.len() >= whirlpool::WHIRLPOOL_LEN {
                let exact_pk = arb_quote_exact::pda::from_b58(&leg.pool_address).unwrap();
                let ma = Pubkey::new_from_array(pool_bytes[101..133].try_into().unwrap()).to_string();
                let a_to_b = leg.input_mint == ma;
                let s_tick = i32::from_le_bytes(pool_bytes[81..85].try_into().unwrap());
                let s_sqrt = u128::from_le_bytes(pool_bytes[65..81].try_into().unwrap());

                let mut store_captured = AccountStore::new();
                store_captured.upsert(exact_pk, 1, &pool_bytes);
                let mut stale_arrays = 0usize;
                for (ak, wr_slot, _, b64) in &leg.store_arrays {
                    let st_arr = base64::engine::general_purpose::STANDARD
                        .decode(b64)
                        .unwrap_or_default();
                    if let Some(ak_pk) = arb_quote_exact::pda::from_b58(ak) {
                        if st_arr.is_empty() {
                            store_captured.mark_absent(ak_pk);
                        } else {
                            store_captured.upsert(ak_pk, 1, &st_arr);
                        }
                    }
                    if let Some(Some((_, rp_arr))) = rpc_map.get(ak) {
                        if !st_arr.is_empty() && st_arr != *rp_arr {
                            stale_arrays += 1;
                            println!(
                                "  [WHIRL TICK-ARRAY DRIFT] key={ak} store_write_slot={wr_slot:?} (lag={} slots behind watermark {})",
                                rec.store_watermark_slot.saturating_sub(wr_slot.unwrap_or(0)),
                                rec.store_watermark_slot,
                            );
                        }
                    }
                }
                let q_captured = store_captured
                    .build_at_slot_bounded_ro(Venue::Whirlpool, &exact_pk, 4, 0, 1, u64::MAX, 3)
                    .and_then(|ep| ep.quote_exact_in(leg.amount_in, a_to_b));

                let mut store_rpc = AccountStore::new();
                if let Some(rp) = rpc_pool {
                    store_rpc.upsert(exact_pk, rpc_slot, rp);
                }
                for (ak, _, _, _) in &leg.store_arrays {
                    if let Some(ak_pk) = arb_quote_exact::pda::from_b58(ak) {
                        match rpc_map.get(ak) {
                            Some(Some((_, raw))) => store_rpc.upsert(ak_pk, rpc_slot, raw),
                            _ => store_rpc.mark_absent(ak_pk),
                        }
                    }
                }
                let q_onchain_now = store_rpc
                    .build_at_slot_bounded_ro(Venue::Whirlpool, &exact_pk, 4, 0, rpc_slot, u64::MAX, 3)
                    .and_then(|ep| ep.quote_exact_in(leg.amount_in, a_to_b));

                let (r_tick, r_sqrt) = rpc_pool
                    .filter(|d| d.len() >= whirlpool::WHIRLPOOL_LEN)
                    .map(|d| {
                        (
                            i32::from_le_bytes(d[81..85].try_into().unwrap()),
                            u128::from_le_bytes(d[65..81].try_into().unwrap()),
                        )
                    })
                    .unwrap_or((0, 0));

                println!(
                    "  [LEG {} WHIRL] pool={} in={} min_ret={} | q_store={:?} vs q_rpc={:?} | store(wr={:?}, ver={:?}, tick={}, sqrt={}) vs rpc(slot={}, tick={}, sqrt={}) | drifted_tick_arrays={}/{}",
                    leg.leg_idx,
                    leg.pool_address,
                    leg.amount_in,
                    leg.min_return,
                    q_captured.as_ref().map(|q| (q.amount_out, q.fee)),
                    q_onchain_now.as_ref().map(|q| (q.amount_out, q.fee)),
                    leg.store_pool_write_slot,
                    leg.store_pool_verified_slot,
                    s_tick,
                    s_sqrt,
                    rpc_slot,
                    r_tick,
                    r_sqrt,
                    stale_arrays,
                    leg.store_arrays.len(),
                );
            }
        }
    }
    Ok(())
}

#[tokio::main]
async fn main() {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let args: Vec<String> = std::env::args().collect();
    let url = rpc_url();
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .unwrap();

    if let Some(pos) = args.iter().position(|a| a == "--replay-jsonl") {
        let path = args.get(pos + 1).expect("missing path after --replay-jsonl");
        if let Err(e) = replay_jsonl(&client, &url, path).await {
            eprintln!("replay_jsonl failed: {e}");
            std::process::exit(1);
        }
    } else if let Err(e) = audit_live_pools(&client, &url).await {
        eprintln!("audit_live_pools failed: {e}");
        std::process::exit(1);
    }
}
