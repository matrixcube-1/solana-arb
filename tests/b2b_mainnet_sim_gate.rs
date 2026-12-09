#![cfg(feature = "solana")]

//! Real Mainnet `simulateTransaction` E2E Gate for Frankfurt B2B Engine (`Lot 7`).
//!
//! Covers all 5 certified Direct-CPI DEXs (`RaydiumV4`, `RaydiumCpmm`, `RaydiumClmm`,
//! `OrcaWhirlpool`, `MeteoraDlmm`) paired with Kamino Main Market `WSOL` Flash Loan
//! (`borrow -> swap1 -> swap2 -> repay -> close_wsol_ata`) and verifies:
//!   1. `unitsConsumed <= calibrate_route_cu_limit(...)` (never hits CU limit on Mainnet)
//!   2. Zero structural CPI/account errors (`ConstraintMut`, `AccountNotInitialized`,
//!      writable-mint `InstructionError`, `InvalidAccountData`)
//!   3. `solve_and_build_v0` end-to-end V0 compilation (`<= 1,232 B`, `<= 64` locks).
//!
//! Run with Mainnet RPC configured:
//!   cargo test --test b2b_mainnet_sim_gate --features solana -- --ignored --nocapture

use arb_b2b_engine::{
    calibrate_route_cu_limit, new_shared_pool_universe, solve_and_build_v0, B2bBidPolicy,
    CuratedPoolMeta, EvalTrigger, ExecutableDex, OfaSubmissionConfig, PoolUniverse, PrecomputedLeg,
    PrecomputedRoute, RouteComplexityClass, SolverConfigInt, DEFAULT_CALIBRATED_REBATE_BPS,
    SYSVAR_CLOCK_B58,
};
use arb_config::KaminoConfig;
use arb_executor::{
    dex_cpi,
    dex_router_cpi::{DexRouterSwapAccounts, DexType, SwapLeg},
    exact_ixs_account_locks, exact_v0_message_size, kamino_flash, LockFreeWarmAltCache,
    WarmAltTable, MAX_TX_ACCOUNT_LOCKS, MAX_TX_SIZE,
};
use arb_network::ShredDirtySet;
use arb_quote_exact::store::{AccountStore, Venue};
use base64::Engine as _;
use serde_json::{json, Value};
use solana_sdk::address_lookup_table::AddressLookupTableAccount;
use solana_sdk::compute_budget::ComputeBudgetInstruction;
use solana_sdk::hash::Hash;
use solana_sdk::instruction::{AccountMeta, Instruction};
use solana_sdk::message::{v0, VersionedMessage};
use solana_sdk::pubkey::Pubkey;
use solana_sdk::signature::{Keypair, Signature, Signer};
use solana_sdk::transaction::VersionedTransaction;
use std::str::FromStr;
use std::time::{Duration, Instant};

const CANARY_PAYER: &str = "HNZT1MmhRzetvtaUZ8h2cbBcD618GuYeABxVDTsPNfqq";
const WSOL_MINT_STR: &str = "So11111111111111111111111111111111111111112";
const USDC_MINT_STR: &str = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";
const SPL_TOKEN_STR: &str = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA";
const ATA_PROG_STR: &str = "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL";
const KLEND_PROG_STR: &str = "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD";

const V4_SOL_USDC: &str = "58oQChx4yWmvKdwLLZzBi4ChoCc2fqCUWBkwMihLYQo2";
const CPMM_SOL_USDC: &str = "47hq28mcL7q5GhBg7epyGF2dnuJd4MKFt8QhT7CzYUp4";
const CLMM_SOL_USDC: &str = "3ucNos4NbumPLZNWztqGHNFFgkHeRMBQAVemeeomsUxv";
const WHIRL_SOL_USDC: &str = "Czfq3xZZDmsdGdUyrNLtRhGc47cXcZtLG4crryfu44zE";
const DLMM_SOL_USDC: &str = "BGm1tav58oGcsQJehL9WXBFXF7D27vZsKefj4xJKD5Y";

fn resolve_mainnet_rpc_url() -> String {
    for var in ["ERPC_RPC_URL", "SOLANA_RPC_URL", "RPC_URL"] {
        if let Ok(v) = std::env::var(var) {
            if !v.trim().is_empty() {
                return v.trim().to_string();
            }
        }
    }
    if let Ok(key) = std::env::var("ERPC_EDGE_KEY") {
        let k = key.trim();
        if !k.is_empty() {
            return format!("https://edge.erpc.global?api-key={k}");
        }
    }
    if let Ok(env_file) = std::fs::read_to_string("/etc/solana-arb/env") {
        for line in env_file.lines() {
            if let Some((k, v)) = line.trim().split_once('=') {
                if k.trim() == "ERPC_EDGE_KEY" && !v.trim().is_empty() {
                    let val = v.trim().trim_matches('"').trim_matches('\'');
                    return format!("https://edge.erpc.global?api-key={val}");
                }
            }
        }
    }
    panic!("Set ERPC_RPC_URL, SOLANA_RPC_URL, or ERPC_EDGE_KEY to run b2b_mainnet_sim_gate");
}

async fn rpc_post_json(
    client: &reqwest::Client,
    rpc_url: &str,
    body: &Value,
    ctx: &str,
) -> Value {
    for attempt in 0..5u64 {
        if attempt > 0 {
            tokio::time::sleep(std::time::Duration::from_millis(1_500 * attempt)).await;
        }
        match client.post(rpc_url).json(body).send().await {
            Ok(resp) => {
                if resp.status() == reqwest::StatusCode::TOO_MANY_REQUESTS && attempt < 4 {
                    continue;
                }
                let ok_resp = resp
                    .error_for_status()
                    .unwrap_or_else(|e| panic!("{ctx} status: {e:?}"));
                let val: Value = ok_resp
                    .json()
                    .await
                    .unwrap_or_else(|e| panic!("{ctx} json: {e:?}"));
                if val.get("error").is_some() && attempt < 4 {
                    let msg = val["error"].to_string();
                    if msg.contains("429")
                        || msg.contains("Too many")
                        || msg.contains("rate")
                        || msg.contains("ERPC_UPSTREAM_ERROR")
                    {
                        continue;
                    }
                }
                return val;
            }
            Err(e) if attempt < 4 => {
                eprintln!("[MAINNET-SIM-GATE] {ctx} transient HTTP error: {e}; retrying...");
            }
            Err(e) => panic!("{ctx} HTTP: {e:?}"),
        }
    }
    unreachable!()
}

async fn resolve_funded_sim_payer(client: &reqwest::Client, rpc_url: &str) -> Pubkey {
    let preferred = Pubkey::from_str(CANARY_PAYER).unwrap();
    let check_bal = |keys: &[Pubkey]| {
        let client = client.clone();
        let rpc_url = rpc_url.to_string();
        let str_keys: Vec<String> = keys.iter().map(ToString::to_string).collect();
        async move {
            let body = json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "getMultipleAccounts",
                "params": [str_keys, { "encoding": "base64", "commitment": "processed" }]
            });
            let resp = rpc_post_json(&client, &rpc_url, &body, "check_bal").await;
            resp.get("result")?.get("value")?.as_array().cloned()
        }
    };

    if let Some(vals) = check_bal(&[preferred]).await {
        if let Some(v) = vals.first() {
            let lamports = v.get("lamports").and_then(Value::as_u64).unwrap_or(0);
            let owner = v.get("owner").and_then(Value::as_str).unwrap_or_default();
            if lamports >= 100_000_000 && owner == "11111111111111111111111111111111" {
                return preferred;
            }
        }
    }

    let vote_body = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "getVoteAccounts",
        "params": [{ "commitment": "confirmed" }]
    });
    let vote_resp = rpc_post_json(client, rpc_url, &vote_body, "getVoteAccounts").await;
    let candidates: Vec<Pubkey> = vote_resp
        .pointer("/result/current")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .take(20)
                .filter_map(|x| x.get("nodePubkey").and_then(Value::as_str))
                .filter_map(|s| Pubkey::from_str(s).ok())
                .collect()
        })
        .unwrap_or_default();
    if !candidates.is_empty() {
        if let Some(vals) = check_bal(&candidates).await {
            for (pk, v) in candidates.into_iter().zip(vals.into_iter()) {
                let lamports = v.get("lamports").and_then(Value::as_u64).unwrap_or(0);
                let owner = v.get("owner").and_then(Value::as_str).unwrap_or_default();
                let data_empty = v
                    .pointer("/data/0")
                    .and_then(Value::as_str)
                    .map(str::is_empty)
                    .unwrap_or(false);
                if lamports >= 100_000_000
                    && owner == "11111111111111111111111111111111"
                    && data_empty
                {
                    return pk;
                }
            }
        }
    }
    panic!("no funded System-owned sim payer found via getVoteAccounts")
}

async fn get_multiple_accounts_b64(
    client: &reqwest::Client,
    rpc_url: &str,
    keys: &[Pubkey],
) -> (u64, Vec<Option<Vec<u8>>>) {
    let mut slot_out = 0u64;
    let mut all_data = Vec::with_capacity(keys.len());
    for chunk in keys.chunks(100) {
        let str_keys: Vec<String> = chunk.iter().map(ToString::to_string).collect();
        let body = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "getMultipleAccounts",
            "params": [str_keys, { "encoding": "base64", "commitment": "processed" }]
        });
        let resp = rpc_post_json(client, rpc_url, &body, "RPC getMultipleAccounts").await;
        let res = resp.get("result").expect("RPC result");
        slot_out = slot_out.max(
            res.get("context")
                .and_then(|c| c.get("slot"))
                .and_then(Value::as_u64)
                .unwrap_or(0),
        );
        let arr = res
            .get("value")
            .and_then(Value::as_array)
            .expect("RPC result.value");
        for entry in arr {
            if entry.is_null() {
                all_data.push(None);
                continue;
            }
            let b64 = entry
                .get("data")
                .and_then(Value::as_array)
                .and_then(|a| a.first())
                .and_then(Value::as_str)
                .unwrap_or_default();
            all_data.push(base64::engine::general_purpose::STANDARD.decode(b64).ok());
        }
    }
    (slot_out, all_data)
}

fn derive_ata(owner: &Pubkey, mint: &Pubkey) -> Pubkey {
    let tok = Pubkey::from_str(SPL_TOKEN_STR).unwrap();
    let ata_prog = Pubkey::from_str(ATA_PROG_STR).unwrap();
    Pubkey::find_program_address(&[owner.as_ref(), tok.as_ref(), mint.as_ref()], &ata_prog).0
}

fn pool_meta_from_raw(pool_pk: Pubkey, dex: ExecutableDex, raw: &[u8]) -> CuratedPoolMeta {
    let wsol = Pubkey::from_str(WSOL_MINT_STR).unwrap();
    let usdc = Pubkey::from_str(USDC_MINT_STR).unwrap();
    let spl = Pubkey::from_str(SPL_TOKEN_STR).unwrap();
    let rd = |off: usize| Pubkey::new_from_array(raw[off..off + 32].try_into().unwrap());
    let (token_a_mint, token_b_mint, vault_a, vault_b, amm_config) = match dex {
        ExecutableDex::RaydiumV4 => (rd(400), rd(432), Some(rd(336)), Some(rd(368)), None),
        ExecutableDex::RaydiumCpmm => (rd(168), rd(200), Some(rd(72)), Some(rd(104)), Some(rd(8))),
        ExecutableDex::RaydiumClmm => (rd(73), rd(105), Some(rd(137)), Some(rd(169)), Some(rd(9))),
        ExecutableDex::OrcaWhirlpool => (rd(101), rd(181), Some(rd(133)), Some(rd(213)), None),
        ExecutableDex::MeteoraDlmm => (rd(88), rd(120), Some(rd(152)), Some(rd(184)), None),
        _ => panic!("unsupported dex in test"),
    };
    assert!(
        (token_a_mint == wsol && token_b_mint == usdc)
            || (token_a_mint == usdc && token_b_mint == wsol),
        "expected WSOL/USDC pool {pool_pk} on {dex:?}"
    );
    let dec_a = if token_a_mint == wsol { 9 } else { 6 };
    let dec_b = if token_b_mint == wsol { 9 } else { 6 };
    CuratedPoolMeta {
        pool_pk,
        pool_b58: pool_pk.to_string(),
        dex,
        program_id: dex.program_id_str().parse().unwrap(),
        token_a_mint,
        token_b_mint,
        token_a_program: spl,
        token_b_program: spl,
        decimals_a: dec_a,
        decimals_b: dec_b,
        vault_a,
        vault_b,
        amm_config,
        prewarmed_arrays: Vec::new(),
        base_fee_ppm: 2_500,
        empirical_leg_cu_p99: dex.default_leg_cu_p99(),
        mev_score_scaled: 1_000,
    }
}

fn build_pair_ixs<'a>(
    universe: &'a PoolUniverse,
    store: &AccountStore,
    slot: u64,
    payer_pk: &Pubkey,
    pool1_idx: u16,
    pool2_idx: u16,
    borrow_lamports: u64,
    with_topup: bool,
    compact_sim: bool,
    label: &str,
) -> (
    u32,
    Vec<Instruction>,
    &'a arb_b2b_engine::CuratedPoolMeta,
    &'a arb_b2b_engine::CuratedPoolMeta,
) {
    let wsol = Pubkey::from_str(WSOL_MINT_STR).unwrap();
    let usdc = Pubkey::from_str(USDC_MINT_STR).unwrap();
    let spl = Pubkey::from_str(SPL_TOKEN_STR).unwrap();
    let ata_prog = Pubkey::from_str(ATA_PROG_STR).unwrap();
    let kamino_reserves =
        kamino_flash::real::build_reserve_pair_for_payer(payer_pk, &KaminoConfig::default())
            .expect("Kamino WSOL+USDC reserve pair");

    let m1 = &universe.pools[usize::from(pool1_idx)];
    let m2 = &universe.pools[usize::from(pool2_idx)];
    let leg1_ab = m1.token_a_mint == wsol;
    let leg2_ab = m2.token_a_mint == usdc;

    let route = PrecomputedRoute {
        borrow_mint: wsol,
        complexity: RouteComplexityClass::ThreeHopMixedDlmm,
        legs: vec![
            PrecomputedLeg {
                pool_id: pool1_idx,
                a_to_b: leg1_ab,
                input_mint: wsol,
                output_mint: usdc,
            },
            PrecomputedLeg {
                pool_id: pool2_idx,
                a_to_b: leg2_ab,
                input_mint: usdc,
                output_mint: wsol,
            },
        ]
        .into(),
    };
    let cu_limit = calibrate_route_cu_limit(universe, &route);

    // Compute exact quoted intermediate USDC amount so Leg 2 sells a realistic balance.
    let now_ts_opt = arb_b2b_engine::read_passive_sysvar_clock_ts(store);
    let st1 = arb_b2b_engine::hydrate_pool_state_ro(m1, store, now_ts_opt, slot, u64::MAX, 4);
    let q1 = arb_b2b_engine::quote_pool_state_exact(&st1, borrow_lamports, leg1_ab)
        .unwrap_or_else(|e| panic!("[{label}] leg1 exact quote failed: {e:?}"));
    assert!(q1.amount_out > 0, "[{label}] leg1 amount_out == 0");

    let wsol_ata = derive_ata(payer_pk, &wsol);
    let usdc_ata = derive_ata(payer_pk, &usdc);

    let mut ixs = vec![ComputeBudgetInstruction::set_compute_unit_limit(cu_limit)];
    if !compact_sim {
        ixs.push(ComputeBudgetInstruction::set_compute_unit_price(2_500));
    }
    for (ata, mint) in [(wsol_ata, wsol), (usdc_ata, usdc)] {
        ixs.push(Instruction {
            program_id: ata_prog,
            accounts: vec![
                AccountMeta::new(*payer_pk, true),
                AccountMeta::new(ata, false),
                AccountMeta::new_readonly(*payer_pk, false),
                AccountMeta::new_readonly(mint, false),
                AccountMeta::new_readonly(solana_sdk::system_program::id(), false),
                AccountMeta::new_readonly(spl, false),
            ],
            data: vec![1u8],
        });
    }
    if with_topup {
        // Live parity test top-up so flash_repay + CloseAccount complete across slight mid-slot drift.
        ixs.push(solana_sdk::system_instruction::transfer(
            payer_pk,
            &wsol_ata,
            1_000_000,
        ));
        ixs.push(Instruction {
            program_id: spl,
            accounts: vec![AccountMeta::new(wsol_ata, false)],
            data: vec![17u8], // SPL Token SyncNative
        });
    }
    let borrow_ix_idx = ixs.len() as u8;
    ixs.push(kamino_flash::real::flash_borrow_ix(&kamino_reserves.wsol, borrow_lamports).unwrap());

    let leg2_in = if with_topup {
        (q1.amount_out * 98) / 100
    } else {
        q1.amount_out
    };
    for &(meta, a_to_b, in_mint, out_mint, in_ata, out_ata, amt_in) in &[
        (m1, leg1_ab, wsol, usdc, wsol_ata, usdc_ata, borrow_lamports),
        (m2, leg2_ab, usdc, wsol, usdc_ata, wsol_ata, leg2_in),
    ] {
        let raw_pool = store.get(&meta.pool_pk.to_bytes()).unwrap().to_vec();
        let dlmm_bins = if meta.dex == ExecutableDex::MeteoraDlmm {
            let st =
                arb_b2b_engine::hydrate_pool_state_ro(meta, store, now_ts_opt, slot, u64::MAX, 4);
            let arb_b2b_engine::PoolStateEnum::Core(ep) = st else {
                panic!("[{label}] MeteoraDlmm pool not hydrated");
            };
            ep.dlmm_resolve_swap_bin_arrays(amt_in, a_to_b, 1)
                .expect("dlmm bin arrays")
                .expect("dlmm ok")
                .1
        } else {
            Vec::new()
        };
        let dlmm_ext = (meta.dex == ExecutableDex::MeteoraDlmm)
            .then(|| dex_cpi::meteora_dlmm::real::bitmap_extension_pda(&meta.pool_pk))
            .filter(|pk| store.get(&pk.to_bytes()).is_some());
        let clmm_ext = (meta.dex == ExecutableDex::RaydiumClmm)
            .then(|| dex_cpi::raydium_clmm::real::bitmap_extension_pda(&meta.pool_pk))
            .filter(|pk| store.get(&pk.to_bytes()).is_some());

        let swap_ix = if meta.dex == ExecutableDex::RaydiumClmm {
            let ext_data = clmm_ext.and_then(|pk| store.get(&pk.to_bytes()));
            dex_cpi::raydium_clmm::real::swap_ix_with_ext_data(
                &meta.pool_pk,
                &raw_pool,
                payer_pk,
                &in_mint,
                &out_mint,
                &in_ata,
                &out_ata,
                amt_in,
                1,
                clmm_ext,
                ext_data,
            )
            .unwrap()
        } else {
            let accts = DexRouterSwapAccounts {
                user_authority: payer_pk.to_string(),
                user_source_token_account: in_ata.to_string(),
                user_destination_token_account: out_ata.to_string(),
                pool_program: meta.program_id.to_string(),
                pool_account: meta.pool_pk.to_string(),
                pool_source_vault: String::new(),
                pool_destination_vault: String::new(),
                pool_authority: String::new(),
                pool_fee_account: None,
                pool_data: raw_pool,
                dlmm_bitmap_ext: dlmm_ext.map(|p| p.to_string()),
                clmm_bitmap_ext: clmm_ext.map(|p| p.to_string()),
                strict_initialized_arrays: true,
                dlmm_bin_arrays: dlmm_bins,
                input_token_program: Some(SPL_TOKEN_STR.to_string()),
                output_token_program: Some(SPL_TOKEN_STR.to_string()),
            };
            dex_cpi::real::swap_ix_extended(
                &SwapLeg {
                    dex: DexType::RaydiumSwap,
                    pool_address: meta.pool_pk.to_string(),
                    input_mint: in_mint.to_string(),
                    output_mint: out_mint.to_string(),
                    amount_in: amt_in,
                    min_return: 1,
                },
                &accts,
                payer_pk,
            )
            .unwrap()
        };
        ixs.push(swap_ix);
    }

    ixs.push(
        kamino_flash::real::flash_repay_ix(
            &kamino_reserves.wsol,
            borrow_lamports,
            borrow_ix_idx,
        )
        .unwrap(),
    );
    if !compact_sim {
        ixs.push(Instruction {
            program_id: spl,
            accounts: vec![
                AccountMeta::new(wsol_ata, false),
                AccountMeta::new(*payer_pk, false),
                AccountMeta::new_readonly(*payer_pk, true),
            ],
            data: vec![9u8],
        });
    }
    (cu_limit, ixs, m1, m2)
}

fn synthetic_alt_for_ixs(payer_pk: &Pubkey, ixs: &[Instruction]) -> AddressLookupTableAccount {
    let mut table_addrs: Vec<Pubkey> = Vec::new();
    for ix in ixs {
        for m in &ix.accounts {
            if !m.is_signer && m.pubkey != *payer_pk && !table_addrs.contains(&m.pubkey) {
                table_addrs.push(m.pubkey);
            }
        }
    }
    table_addrs.truncate(256);
    AddressLookupTableAccount {
        key: Pubkey::new_unique(),
        addresses: table_addrs,
    }
}

fn assert_cross_dex_v0_alt_fits(
    universe: &PoolUniverse,
    store: &AccountStore,
    slot: u64,
    payer_pk: &Pubkey,
    pool1_idx: u16,
    pool2_idx: u16,
    label: &str,
) {
    let (_, prod_ixs, _, _) =
        build_pair_ixs(universe, store, slot, payer_pk, pool1_idx, pool2_idx, 10_000_000, false, false, label);
    let locks = exact_ixs_account_locks(payer_pk, &prod_ixs);
    assert!(
        locks <= MAX_TX_ACCOUNT_LOCKS,
        "[{label}] locks {locks} > {MAX_TX_ACCOUNT_LOCKS}"
    );
    let synthetic_alt = synthetic_alt_for_ixs(payer_pk, &prod_ixs);
    let msg = v0::Message::try_compile(payer_pk, &prod_ixs, &[synthetic_alt], Hash::default())
        .expect("cross-DEX V0+ALT compile");
    let wire_len = exact_v0_message_size(&msg);
    println!("[MAINNET-SIM-GATE] {label} (populated ALT) | locks={locks}/64 | wire={wire_len} B <= {MAX_TX_SIZE} B");
    assert!(
        wire_len <= MAX_TX_SIZE,
        "[{label}] V0+ALT wire {wire_len} > {MAX_TX_SIZE}"
    );
}

async fn run_live_sim_pair(
    client: &reqwest::Client,
    rpc_url: &str,
    universe: &PoolUniverse,
    store: &AccountStore,
    slot: u64,
    alts: &[AddressLookupTableAccount],
    payer_pk: &Pubkey,
    pool1_idx: u16,
    pool2_idx: u16,
    label: &str,
) {
    let borrow_lamports = 10_000_000u64; // 0.01 SOL flash borrow
    let (cu_limit, prod_ixs, m1, m2) =
        build_pair_ixs(universe, store, slot, payer_pk, pool1_idx, pool2_idx, borrow_lamports, false, false, label);
    assert!(
        exact_ixs_account_locks(payer_pk, &prod_ixs) <= MAX_TX_ACCOUNT_LOCKS,
        "[{label}] exceeded 64 locks"
    );
    let prod_msg =
        v0::Message::try_compile(payer_pk, &prod_ixs, alts, Hash::default()).expect("prod v0 compile");
    let raw_prod_wire = exact_v0_message_size(&prod_msg);
    let alt_prod_msg = v0::Message::try_compile(
        payer_pk,
        &prod_ixs,
        &[synthetic_alt_for_ixs(payer_pk, &prod_ixs)],
        Hash::default(),
    )
    .expect("prod alt v0 compile");
    let alt_prod_wire = exact_v0_message_size(&alt_prod_msg);
    assert!(
        raw_prod_wire <= MAX_TX_SIZE || alt_prod_wire <= MAX_TX_SIZE,
        "[{label}] prod wire raw={raw_prod_wire} / alt={alt_prod_wire} > {MAX_TX_SIZE}"
    );
    let wire_len = raw_prod_wire;

    let (_, sim_ixs_full, _, _) =
        build_pair_ixs(universe, store, slot, payer_pk, pool1_idx, pool2_idx, borrow_lamports, true, false, label);
    let msg_full =
        v0::Message::try_compile(payer_pk, &sim_ixs_full, alts, Hash::default()).expect("v0 compile");
    let msg = if exact_v0_message_size(&msg_full) > MAX_TX_SIZE {
        let (_, sim_ixs_compact, _, _) = build_pair_ixs(
            universe,
            store,
            slot,
            payer_pk,
            pool1_idx,
            pool2_idx,
            borrow_lamports,
            true,
            true,
            label,
        );
        v0::Message::try_compile(payer_pk, &sim_ixs_compact, alts, Hash::default())
            .expect("compact v0 compile")
    } else {
        msg_full
    };
    let sim_wire = exact_v0_message_size(&msg);
    assert!(
        sim_wire <= MAX_TX_SIZE,
        "[{label}] compact sim_wire {sim_wire} > {MAX_TX_SIZE} (raw_prod={raw_prod_wire}, alt_prod={alt_prod_wire})"
    );

    let vtx = VersionedTransaction {
        signatures: vec![Signature::default()],
        message: VersionedMessage::V0(msg),
    };
    let b64_tx =
        base64::engine::general_purpose::STANDARD.encode(bincode::serialize(&vtx).unwrap());
    let sim_body = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "simulateTransaction",
        "params": [
            b64_tx,
            {
                "encoding": "base64",
                "sigVerify": false,
                "replaceRecentBlockhash": true,
                "commitment": "processed"
            }
        ]
    });
    tokio::time::sleep(Duration::from_millis(600)).await;
    let sim_resp = rpc_post_json(client, rpc_url, &sim_body, "simulateTransaction").await;
    let val = sim_resp
        .get("result")
        .and_then(|r| r.get("value"))
        .unwrap_or_else(|| panic!("[{label}] simulate result.value missing (prod_wire={wire_len}, sim_wire={sim_wire}): {sim_resp}"));
    let units = val
        .get("unitsConsumed")
        .and_then(Value::as_u64)
        .expect("unitsConsumed");
    let logs: Vec<String> = val
        .get("logs")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(ToString::to_string))
                .collect()
        })
        .unwrap_or_default();
    let err = val.get("err").filter(|v| !v.is_null());

    println!(
        "[MAINNET-SIM-GATE] {label} | prod_raw={wire_len} B | prod_alt={alt_prod_wire} B | sim_wire={sim_wire} B | unitsConsumed={units} / cu_limit={cu_limit} | err={err:?}"
    );
    for l in &logs {
        println!("  {l}");
    }

    assert!(
        err.is_none(),
        "[{label}] Mainnet simulateTransaction returned err={err:?}\nlogs:\n{}",
        logs.join("\n")
    );
    assert!(
        units > 0 && units <= u64::from(cu_limit),
        "[{label}] unitsConsumed {units} exceeded calibrated cu_limit {cu_limit}"
    );
    let joined_logs = logs.join("\n");
    for bad in [
        "ConstraintMut",
        "AccountNotInitialized",
        "WritablePrivilegeEscalation",
        "InvalidAccountData",
        "ProgramFailedToComplete",
    ] {
        assert!(
            !joined_logs.contains(bad),
            "[{label}] structural CPI error '{bad}' in logs:\n{joined_logs}"
        );
    }
    assert!(
        joined_logs
            .matches(&format!("Program {KLEND_PROG_STR} success"))
            .count()
            >= 2,
        "[{label}] expected both Kamino flash_borrow and flash_repay to succeed!\n{joined_logs}"
    );
    assert!(
        joined_logs.contains(&format!("Program {} success", m1.program_id)),
        "[{label}] Leg 1 ({:?}) did not succeed!",
        m1.dex
    );
    assert!(
        joined_logs.contains(&format!("Program {} success", m2.program_id)),
        "[{label}] Leg 2 ({:?}) did not succeed!",
        m2.dex
    );
}

#[ignore]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mainnet_kamino_flashloan_and_all_5_dex_cpis_simulate_cleanly() {
    let rpc_url = resolve_mainnet_rpc_url();
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .build()
        .unwrap();
    let payer_pk = resolve_funded_sim_payer(&client, &rpc_url).await;
    println!("[MAINNET-SIM-GATE] Using funded system sim payer: {payer_pk}");

    let alts: Vec<AddressLookupTableAccount> = Vec::new();

    let specs = [
        (V4_SOL_USDC, ExecutableDex::RaydiumV4),
        (CPMM_SOL_USDC, ExecutableDex::RaydiumCpmm),
        (CLMM_SOL_USDC, ExecutableDex::RaydiumClmm),
        (WHIRL_SOL_USDC, ExecutableDex::OrcaWhirlpool),
        (DLMM_SOL_USDC, ExecutableDex::MeteoraDlmm),
    ];
    let pool_pks: Vec<Pubkey> = specs
        .iter()
        .map(|(s, _)| Pubkey::from_str(s).unwrap())
        .collect();
    let (slot1, pool_bytes) = get_multiple_accounts_b64(&client, &rpc_url, &pool_pks).await;

    let mut store = AccountStore::with_max_slot_lag(u64::MAX);
    let mut metas = Vec::new();
    for ((pk, (_, dex)), raw_opt) in pool_pks.iter().zip(specs.iter()).zip(pool_bytes.iter()) {
        let raw = raw_opt.as_ref().expect("live Mainnet pool account");
        store.upsert(pk.to_bytes(), slot1, raw);
        metas.push(pool_meta_from_raw(*pk, *dex, raw));
    }

    let wsol = Pubkey::from_str(WSOL_MINT_STR).unwrap();
    let usdc = Pubkey::from_str(USDC_MINT_STR).unwrap();
    let uni = PoolUniverse::from_curated_pools(
        1,
        slot1,
        metas,
        wsol,
        usdc,
        DEFAULT_CALIBRATED_REBATE_BPS,
    );
    let mut dep_keys: Vec<Pubkey> = uni.all_subscribed_account_pubkeys();
    for (&pk, (_, dex)) in pool_pks.iter().zip(specs.iter()) {
        let venue = match dex {
            ExecutableDex::RaydiumV4 => Venue::RaydiumV4,
            ExecutableDex::RaydiumCpmm => Venue::RaydiumCpmm,
            ExecutableDex::RaydiumClmm => Venue::RaydiumClmm,
            ExecutableDex::OrcaWhirlpool => Venue::Whirlpool,
            ExecutableDex::MeteoraDlmm => Venue::MeteoraDlmm,
            _ => continue,
        };
        for dep_b in store.wanted_keys_with_bitmap_depth(venue, &pk.to_bytes(), 4, 3) {
            dep_keys.push(Pubkey::new_from_array(dep_b));
        }
    }
    dep_keys.push(Pubkey::from_str(SYSVAR_CLOCK_B58).unwrap());
    dep_keys.sort_unstable();
    dep_keys.dedup();
    let (slot2, dep_bytes) = get_multiple_accounts_b64(&client, &rpc_url, &dep_keys).await;
    for (pk, opt) in dep_keys.iter().zip(dep_bytes.into_iter()) {
        if let Some(raw) = opt {
            store.upsert(pk.to_bytes(), slot2, &raw);
        } else {
            store.mark_absent(pk.to_bytes());
        }
    }
    let eff_slot = slot1.max(slot2);

    // Live Mainnet simulations covering Kamino borrow+repay + all 5 certified DEXs (zero ALTs needed)
    run_live_sim_pair(&client, &rpc_url, &uni, &store, eff_slot, &alts, &payer_pk, 0, 1, "V4->CPMM").await;
    run_live_sim_pair(&client, &rpc_url, &uni, &store, eff_slot, &alts, &payer_pk, 2, 2, "CLMM<->CLMM").await;
    run_live_sim_pair(&client, &rpc_url, &uni, &store, eff_slot, &alts, &payer_pk, 3, 3, "Whirlpool<->Whirlpool").await;
    run_live_sim_pair(&client, &rpc_url, &uni, &store, eff_slot, &alts, &payer_pk, 4, 4, "DLMM<->DLMM").await;

    // Cross-DEX V0 + populated ALT compression proof (matches managed ALT layout)
    assert_cross_dex_v0_alt_fits(&uni, &store, eff_slot, &payer_pk, 2, 3, "CLMM->Whirlpool");
    assert_cross_dex_v0_alt_fits(&uni, &store, eff_slot, &payer_pk, 4, 2, "DLMM->CLMM");

    // Also prove full `solve_and_build_v0` runtime & wire bounds on live hydrated Mainnet V4+CPMM with injected dislocation:
    let mut sim_store = AccountStore::with_max_slot_lag(2);
    let clock_pk = Pubkey::from_str(SYSVAR_CLOCK_B58).unwrap();
    if let Some(c) = store.get(&clock_pk.to_bytes()) {
        sim_store.upsert(clock_pk.to_bytes(), eff_slot, c);
    }
    for m in &uni.pools[..2] {
        sim_store.upsert(m.pool_pk.to_bytes(), eff_slot, store.get(&m.pool_pk.to_bytes()).unwrap());
        if let Some(c) = m.amm_config {
            sim_store.upsert(c.to_bytes(), eff_slot, store.get(&c.to_bytes()).unwrap());
        }
        let va = m.vault_a.unwrap();
        let vb = m.vault_b.unwrap();
        sim_store.upsert(va.to_bytes(), eff_slot, store.get(&va.to_bytes()).unwrap());
        let mut vb_raw = store.get(&vb.to_bytes()).unwrap().to_vec();
        if m.pool_pk == uni.pools[0].pool_pk {
            // Double V4 USDC reserve in local RAM copy to create clean integer dislocation for blackbox solve_and_build_v0 test
            let cur_amt = u64::from_le_bytes(vb_raw[64..72].try_into().unwrap());
            vb_raw[64..72].copy_from_slice(&(cur_amt.saturating_mul(2)).to_le_bytes());
        }
        sim_store.upsert(vb.to_bytes(), eff_slot, &vb_raw);
    }
    let test_kp = Keypair::new();
    let kamino_pair =
        kamino_flash::real::build_reserve_pair_for_payer(&test_kp.pubkey(), &KaminoConfig::default())
            .unwrap();
    let warm_cache = LockFreeWarmAltCache::new();
    warm_cache.publish(arb_executor::WarmAltSnapshot {
        tables: alts
            .iter()
            .map(|a| WarmAltTable {
                table_pubkey: a.key.to_string(),
                entries: a.addresses.iter().map(|pk| (pk.to_string(), 0)).collect(),
            })
            .collect(),
    });
    let shared_uni = new_shared_pool_universe();
    let alt_hub = Pubkey::new_unique();
    let uni2 = PoolUniverse::from_curated_pools(
        2,
        eff_slot,
        uni.pools[..2].to_vec(),
        wsol,
        alt_hub,
        DEFAULT_CALIBRATED_REBATE_BPS,
    );
    shared_uni.store(std::sync::Arc::new(uni2));
    let uni_snap = shared_uni.load();
    let dirty = ShredDirtySet::new();
    let solver_cfg = SolverConfigInt {
        allow_usdc_borrow: false,
        max_cu_limit: 600_000,
        ..SolverConfigInt::default()
    };
    let t0 = Instant::now();
    let payload = solve_and_build_v0(
        &EvalTrigger::MintUpdated {
            mint: usdc,
            policy: B2bBidPolicy::SelfOriginatingOfa(OfaSubmissionConfig::FullAtomicCapture {
                rev_recv_address: test_kp.pubkey(),
                priority_micro_lamports: 2_500,
            }),
        },
        &uni_snap,
        &sim_store,
        &dirty,
        &warm_cache.load(),
        Hash::new_from_array([7u8; 32]),
        &kamino_pair,
        &test_kp,
        &wsol,
        &alt_hub,
        &solver_cfg,
        2,
        4,
        None,
    )
    .expect("solve_and_build_v0 must solve dislocated live Mainnet state");
    let solve_us = t0.elapsed().as_micros();
    println!(
        "[MAINNET-SIM-GATE] solve_and_build_v0 OK | solve_us={solve_us} | wire={} B | borrow={} | net_lamports={}",
        payload.raw_tx_bytes.len(),
        payload.opportunity.flash_borrow_raw,
        payload.opportunity.net_profit_raw
    );
    assert!(payload.raw_tx_bytes.len() <= MAX_TX_SIZE);
}
