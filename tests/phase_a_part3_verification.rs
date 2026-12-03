//! Phase A / Part 3 End-to-End Integration Verification Suite.
//!
//! Compiles and passes cleanly under BOTH default features (`cargo test`) and
//! `--features solana` (`cargo test --features solana --test phase_a_part3_verification`),
//! with zero compiler warnings and zero raw secrets/URLs.
//!
//! Coverage:
//! 1. All 5 `dex_cpi` / `dex_cpi::real::*` venue builders on real mainnet pool bytes:
//!    discriminators, byte lengths, account counts, Meteora DLMM Y->X fixed `(MINT_X, MINT_Y)`
//!    & readonly `DLMM_PROGRAM` when `bitmap_ext == None` (`SYN-F02`), `b"bitmap"` & all-5-venue
//!    cross-crate PDA parity (`SYN-F03`), bitmap-aware array resolution (`SYN-F05`), and
//!    fail-closed `Err` on `amount_in == 0`, empty/truncated `pool_data`, `input_mint == output_mint`,
//!    `output_mint` mismatch (`SYN-F01`), and `tick_spacing == 0` (`SYN-M01`).
//! 2. Differential `swap_tob_v3` Borsh round-trip & layout verification (`pallas_tob`):
//!    `[14, 191, 44, 246, 142, 225, 224, 157]`, `u64::MAX` `maxIn`, multi-split / multi-hop routes,
//!    14 fixed accounts + remaining accounts, hidden-fee X-ray guard, and dead `6m2CDdhR` rejection.
//! 3. Scoped `RouteMapper` + `resolve_cycle_accounts` (`SYN-F01`), `AccountStore` watermark survival
//!    past 2 slots vs stale rejection (`SYN-F04`) & `check_cycle_joint_freshness` (`SYN-H09`),
//!    `pumpswap` non-eclipsing & `raydium_cpmm` routability (`SYN-H01`), URL secret redaction &
//!    synthetic mint purge (`SYN-F08`, `SYN-F09`), and concave `q* = argmax PnL_exact(q)` phantom
//!    disambiguation (`B1` Type-I rescue vs `A3` Type-II equilibrium/vintage rejection).

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use arb_config::{redact_err_str, redact_url, AppConfig};
use arb_executor::account_resolver::{resolve_cycle_accounts, PoolInfo};
use arb_executor::dex_cpi::{
    self, meteora_dlmm, orca_whirlpool, raydium_clmm, raydium_cpmm, raydium_v4, DexVenue,
};
use arb_executor::pallas_tob::{
    self, PallasAccountMeta, PallasTobError, Route, SwapArgs, SwapTobV3Accounts, SwapTobV3Data,
    DEAD_OKX_V1_ROUTER_PROGRAM, FIXED_ACCOUNTS_LEN, MAX_IN_AMOUNT, SWAP_TOB_V3_DISCRIMINATOR,
};
use arb_executor::RouteMapper;
use arb_graph::sizing::{plan_attempts_exact, CostModel};
use arb_graph::{
    build_log_matrix_from_pools, check_cycle_joint_freshness, is_routable_dex,
    is_valuation_only_dex, PoolMathType, PoolReserves,
};
use arb_quote_exact::store::{AccountStore, Venue};
use arb_quote_exact::{cp, pda, spl_token_amount, whirlpool, ExactPool, ExactQuote, QuoteError, MAX_TX_ARRAYS};
use arb_solver::{solve_mip, CycleInput};
use base64::Engine;
use serde_json::Value;

const WSOL_MINT: &str = "So11111111111111111111111111111111111111112";
const USDC_MINT: &str = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";
const JUP_MINT: &str = "JUPyiwrYJFskUPiHa7hkeR8VUtAeFoSYbKedZNsDvCN";
const BONK_MINT: &str = "DezXAZ8z7PnrnRJjz3wXBoRgixCa6xjnB7YaB1pPB263";
const ACTIVE_PALLAS_ROUTER: &str = "proVF4pMXVaYqmy4NjniPh4pqKNfMmsihgd4wdkCX3u";
const SPL_TOKEN_PROGRAM: &str = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA";

struct MainnetFixture {
    venue: String,
    pool: String,
    vault_a: String,
    vault_b: String,
    snapshot_slot: u64,
    block_time: u64,
    vault_in_delta: u64,
    vault_out_delta: u64,
    a_to_b: bool,
    accounts: BTreeMap<String, Option<(String, Vec<u8>)>>,
}

impl MainnetFixture {
    fn data(&self, key: &str) -> &[u8] {
        &self
            .accounts
            .get(key)
            .and_then(|x| x.as_ref())
            .unwrap_or_else(|| panic!("missing fixture account {key}"))
            .1
    }
}

fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("crates")
        .join("arb-quote-exact")
        .join("tests")
        .join("fixtures")
        .join("mainnet")
}

fn load_fixture_named(file_name: &str) -> MainnetFixture {
    let path = fixture_dir().join(file_name);
    let raw = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("failed reading {}: {e}", path.display()));
    let v: Value = serde_json::from_str(&raw).unwrap();
    let mut accounts = BTreeMap::new();
    for (k, entry) in v["accounts"].as_object().unwrap() {
        let parsed = if entry.is_null() {
            None
        } else {
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(entry["data_b64"].as_str().unwrap())
                .unwrap();
            Some((entry["owner"].as_str().unwrap().to_string(), bytes))
        };
        accounts.insert(k.clone(), parsed);
    }
    MainnetFixture {
        venue: v["venue"].as_str().unwrap().to_string(),
        pool: v["pool"].as_str().unwrap().to_string(),
        vault_a: v["vault_a"].as_str().unwrap().to_string(),
        vault_b: v["vault_b"].as_str().unwrap().to_string(),
        snapshot_slot: v["snapshot_slot"].as_u64().unwrap(),
        block_time: v["block_time"].as_u64().unwrap(),
        vault_in_delta: v["vault_in_delta"].as_u64().unwrap(),
        vault_out_delta: v["vault_out_delta"].as_u64().unwrap(),
        a_to_b: v["a_to_b"].as_bool().unwrap(),
        accounts,
    }
}

/// Independent reference serializer for `swap_tob_v3` used for differential verification.
fn independent_ref_encode_swap_tob_v3(
    amount_in: u64,
    expect_out: u64,
    min_return: u64,
    amounts: &[u64],
    routes: &[Vec<(Vec<u8>, Vec<u8>)>],
    commission_info: u32,
    trim_rate: u8,
    platform_fee_rate: u16,
    order_id: u64,
) -> Vec<u8> {
    let disc_hash = solana_sdk::hash::hash(b"global:swap_tob_v3").to_bytes();
    let mut buf = Vec::new();
    buf.extend_from_slice(&disc_hash[..8]);
    buf.extend_from_slice(&amount_in.to_le_bytes());
    buf.extend_from_slice(&expect_out.to_le_bytes());
    buf.extend_from_slice(&min_return.to_le_bytes());
    buf.extend_from_slice(&(amounts.len() as u32).to_le_bytes());
    for &a in amounts {
        buf.extend_from_slice(&a.to_le_bytes());
    }
    buf.extend_from_slice(&(routes.len() as u32).to_le_bytes());
    for hops in routes {
        buf.extend_from_slice(&(hops.len() as u32).to_le_bytes());
        for (dexes, weights) in hops {
            buf.extend_from_slice(&(dexes.len() as u32).to_le_bytes());
            buf.extend_from_slice(dexes);
            buf.extend_from_slice(&(weights.len() as u32).to_le_bytes());
            buf.extend_from_slice(weights);
        }
    }
    buf.extend_from_slice(&commission_info.to_le_bytes());
    buf.push(trim_rate);
    buf.extend_from_slice(&platform_fee_rate.to_le_bytes());
    buf.extend_from_slice(&order_id.to_le_bytes());
    buf
}

#[test]
fn verify_dex_cpi_data_layouts_venue_dispatch_and_bitmap_resolvers() {
    // 1. Venue program dispatch: 5 live Direct-CPI programs accepted; dead router & PumpSwap rejected.
    assert_eq!(
        dex_cpi::venue_from_program(raydium_v4::V4_PROGRAM),
        Some(DexVenue::RaydiumV4)
    );
    assert_eq!(
        dex_cpi::venue_from_program(raydium_cpmm::CPMM_PROGRAM),
        Some(DexVenue::RaydiumCpmm)
    );
    assert_eq!(
        dex_cpi::venue_from_program(orca_whirlpool::WHIRLPOOL_PROGRAM),
        Some(DexVenue::OrcaWhirlpool)
    );
    assert_eq!(
        dex_cpi::venue_from_program(raydium_clmm::CLMM_PROGRAM),
        Some(DexVenue::RaydiumClmm)
    );
    assert_eq!(
        dex_cpi::venue_from_program(meteora_dlmm::DLMM_PROGRAM),
        Some(DexVenue::MeteoraDlmm)
    );
    assert_eq!(dex_cpi::venue_from_program(DEAD_OKX_V1_ROUTER_PROGRAM), None);
    assert_eq!(
        dex_cpi::venue_from_program("pAMMBay6oceH9fJKBRHGP5D4bD4sWpmSwMn52FMfXEA"),
        None
    );
    assert_eq!(dex_cpi::venue_from_program(""), None);

    // 2. Instruction data layouts & Anchor SHA-256 discriminators across all 5 venues:
    let v4_d = raydium_v4::swap_base_in_v2_data(123_456, 120_000);
    assert_eq!(v4_d.len(), 17);
    assert_eq!(v4_d[0], 0x10);

    let cpmm_d = raydium_cpmm::swap_base_input_data(123_456, 120_000);
    assert_eq!(cpmm_d.len(), 24);
    assert_eq!(
        &cpmm_d[..8],
        &solana_sdk::hash::hash(b"global:swap_base_input").to_bytes()[..8]
    );

    let wp_d = orca_whirlpool::swap_data(123_456, 120_000, orca_whirlpool::MIN_SQRT_PRICE_X64, true, true);
    assert_eq!(wp_d.len(), 42);
    assert_eq!(
        &wp_d[..8],
        &solana_sdk::hash::hash(b"global:swap").to_bytes()[..8]
    );

    let clmm_d = raydium_clmm::swap_data(123_456, 120_000, raydium_clmm::MIN_SQRT_PRICE_X64, true);
    assert_eq!(clmm_d.len(), 41);
    assert_eq!(
        &clmm_d[..8],
        &solana_sdk::hash::hash(b"global:swap").to_bytes()[..8]
    );

    let dlmm_d = meteora_dlmm::swap2_data(123_456, 120_000);
    assert_eq!(dlmm_d.len(), 28);
    assert_eq!(
        &dlmm_d[..8],
        &solana_sdk::hash::hash(b"global:swap2").to_bytes()[..8]
    );
    assert_eq!(&dlmm_d[24..28], &[0, 0, 0, 0]);

    // 3. `SYN-M01`: Zero tick_spacing helper calls never abort/panic on div_euclid(0).
    assert_eq!(raydium_clmm::array_start_index(-12_345, 0), 0);
    assert_eq!(orca_whirlpool::array_start_index(-12_345, 0), 0);

    // 4. `SYN-F05`: Bitmap-aware array resolvers on real mainnet CLMM & DLMM pool bytes.
    let clmm_fix = load_fixture_named("raydium_clmm_3ucNos4N_466109772.json");
    let clmm_pool = clmm_fix.data(&clmm_fix.pool);
    let ts = u16::from_le_bytes(clmm_pool[235..237].try_into().unwrap()) as i32;
    let tc = i32::from_le_bytes(clmm_pool[269..273].try_into().unwrap());
    let starts_ab = raydium_clmm::resolve_array_starts_from_bitmap(clmm_pool, tc, ts, true);
    let starts_ba = raydium_clmm::resolve_array_starts_from_bitmap(clmm_pool, tc, ts, false);
    assert!(starts_ab[0] >= starts_ab[1] && starts_ab[1] >= starts_ab[2]);
    assert!(starts_ba[0] <= starts_ba[1] && starts_ba[1] <= starts_ba[2]);

    let dlmm_fix = load_fixture_named("meteora_dlmm_5rCf1DM8_466109852.json");
    let dlmm_pool = dlmm_fix.data(&dlmm_fix.pool);
    let active_id = i32::from_le_bytes(dlmm_pool[76..80].try_into().unwrap());
    let bins_xy = meteora_dlmm::resolve_bin_indexes_from_bitmap(dlmm_pool, active_id, true);
    let bins_yx = meteora_dlmm::resolve_bin_indexes_from_bitmap(dlmm_pool, active_id, false);
    assert!(bins_xy[0] > bins_xy[1] && bins_xy[1] > bins_xy[2]);
    assert!(bins_yx[0] < bins_yx[1] && bins_yx[1] < bins_yx[2]);
}

#[test]
fn verify_pallas_swap_tob_v3_differential_borsh_and_dead_router_rejection() {
    // 1. Exact SHA-256 discriminator check (`[14, 191, 44, 246, 142, 225, 224, 157]`).
    let expected_disc = [14u8, 191, 44, 246, 142, 225, 224, 157];
    assert_eq!(SWAP_TOB_V3_DISCRIMINATOR, expected_disc);
    assert_eq!(
        &solana_sdk::hash::hash(b"global:swap_tob_v3").to_bytes()[..8],
        &expected_disc
    );
    assert_eq!(MAX_IN_AMOUNT, u64::MAX);
    assert_eq!(arb_network::pallas::MAX_IN_AMOUNT_STR, "18446744073709551615");
    assert_eq!(
        arb_network::pallas::MAX_IN_AMOUNT_STR.parse::<u64>().unwrap(),
        u64::MAX
    );

    // 2. Differential byte-for-byte verification: multi-split, multi-hop + `u64::MAX` `maxIn`.
    let max_in_payload = SwapTobV3Data {
        args: SwapArgs::new_max_in(
            1_005_000_000,
            1_000_250_000,
            vec![vec![
                Route::single(4),
                Route::split(vec![2, 6], vec![65, 35]).unwrap(),
                Route::split(vec![3, 12, 18], vec![50, 30, 20]).unwrap(),
            ]],
        ),
        commission_info: 0,
        trim_rate: 0,
        platform_fee_rate: 0,
        order_id: 42_000_001,
    };
    let encoded_max_in = pallas_tob::encode_swap_tob_v3(&max_in_payload).unwrap();
    let expected_max_in = independent_ref_encode_swap_tob_v3(
        u64::MAX,
        1_005_000_000,
        1_000_250_000,
        &[u64::MAX],
        &[vec![
            (vec![4], vec![100]),
            (vec![2, 6], vec![65, 35]),
            (vec![3, 12, 18], vec![50, 30, 20]),
        ]],
        0,
        0,
        0,
        42_000_001,
    );
    assert_eq!(encoded_max_in, expected_max_in);
    assert_eq!(pallas_tob::decode_swap_tob_v3(&encoded_max_in).unwrap(), max_in_payload);

    let multi_split_payload = SwapTobV3Data {
        args: SwapArgs {
            amount_in: 10_000_000_000,
            expect_amount_out: 1_510_000_000,
            min_return: 1_502_000_000,
            amounts: vec![6_000_000_000, 4_000_000_000],
            routes: vec![
                vec![Route::single(3), Route::single(6)],
                vec![Route::split(vec![2, 4], vec![70, 30]).unwrap()],
            ],
        },
        commission_info: 0,
        trim_rate: 0,
        platform_fee_rate: 0,
        order_id: 777,
    };
    let encoded_split = pallas_tob::encode_swap_tob_v3(&multi_split_payload).unwrap();
    let expected_split = independent_ref_encode_swap_tob_v3(
        10_000_000_000,
        1_510_000_000,
        1_502_000_000,
        &[6_000_000_000, 4_000_000_000],
        &[
            vec![(vec![3], vec![100]), (vec![6], vec![100])],
            vec![(vec![2, 4], vec![70, 30])],
        ],
        0,
        0,
        0,
        777,
    );
    assert_eq!(encoded_split, expected_split);
    assert_eq!(
        pallas_tob::decode_swap_tob_v3(&encoded_split).unwrap(),
        multi_split_payload
    );

    // 3. Hidden fee / trim X-ray detection (`assert_zero_hidden_fees`).
    assert!(pallas_tob::assert_zero_hidden_fees(&encoded_max_in).is_ok());
    let mut poisoned = multi_split_payload.clone();
    poisoned.trim_rate = 10;
    let poisoned_bytes = pallas_tob::encode_swap_tob_v3(&poisoned).unwrap();
    assert!(matches!(
        pallas_tob::assert_zero_hidden_fees(&poisoned_bytes),
        Err(PallasTobError::HiddenFeeOrTrim { trim_rate: 10, .. })
    ));

    // 4. 14 fixed accounts + remaining accounts & dead `6m2CDdhR` rejection.
    let remaining = vec![
        PallasAccountMeta::new_readonly(orca_whirlpool::WHIRLPOOL_PROGRAM, false),
        PallasAccountMeta::new("Czfq3xZZDmsdGdUyrNLtRhGc47cXcZtLG4crryfu44zE", false),
        PallasAccountMeta::new("EUuUbDcafPrmVTD5M6qoJAoyyNbihBhugADAxRMn5he9", false),
    ];
    let accts = SwapTobV3Accounts::direct_no_sa(
        "Exxw4d1vMsWAd7wqBPVZkfP3PnWv68m23cqXysaWhcEB",
        "DQyrAcCrDXQ7NeoqGgDCZwBvWDcYmFCjSb9JtteuvPpz",
        "HLmqeL62xR1QoZ1HKKbXRrdN1p3phKpxRMb2VVopvBBz",
        WSOL_MINT,
        USDC_MINT,
        SPL_TOKEN_PROGRAM,
        SPL_TOKEN_PROGRAM,
        remaining,
    );

    // Dead OKX V1 router MUST fail closed everywhere:
    assert!(matches!(
        pallas_tob::validate_router_program_id(DEAD_OKX_V1_ROUTER_PROGRAM),
        Err(PallasTobError::DeadRouterProgram(_))
    ));
    assert!(matches!(
        accts.to_account_metas(DEAD_OKX_V1_ROUTER_PROGRAM),
        Err(PallasTobError::DeadRouterProgram(_))
    ));

    // Live router succeeds with 14 fixed + 3 remaining = 17 metas; optional [5..=9] are readonly placeholders.
    let metas = accts.to_account_metas(ACTIVE_PALLAS_ROUTER).unwrap();
    assert_eq!(metas.len(), FIXED_ACCOUNTS_LEN + 3);
    assert!(metas[0].is_signer && metas[0].is_writable);
    assert!(metas[1].is_writable && metas[2].is_writable);
    for idx in 5..=9 {
        assert_eq!(metas[idx].pubkey, ACTIVE_PALLAS_ROUTER);
        assert!(!metas[idx].is_writable, "account[{idx}] router placeholder must be readonly");
    }
    assert!(pallas_tob::validate_swap_tob_v3_accounts(ACTIVE_PALLAS_ROUTER, &metas).is_ok());

    // Fewer than 14 accounts fails closed:
    assert!(matches!(
        pallas_tob::validate_swap_tob_v3_accounts(ACTIVE_PALLAS_ROUTER, &metas[..13]),
        Err(PallasTobError::InsufficientAccounts { got: 13, min: 14 })
    ));

    // Writable router placeholder fails closed (`InvalidWritableAccount` guard):
    let mut bad_metas = metas.clone();
    bad_metas[5].is_writable = true;
    assert!(matches!(
        pallas_tob::validate_swap_tob_v3_accounts(ACTIVE_PALLAS_ROUTER, &bad_metas),
        Err(PallasTobError::InvalidAccountMeta(_))
    ));

    // Also verify `tx_builder` never stamps dead `6m2CDdhR...` on Direct-CPI carrier instructions (`TST-01`):
    let plan = arb_executor::tx_builder::build_tx_plan_for_provider_with_dex(
        &[
            (WSOL_MINT.to_string(), USDC_MINT.to_string()),
            (USDC_MINT.to_string(), WSOL_MINT.to_string()),
        ],
        &["Whirlpool".to_string(), "RaydiumClmmSwap".to_string()],
        1_000_000_000,
        10_000,
        "96gYZGLnJYVFmbjzopPSU6QiEV5fGqZNyN9nmNhvrZU5",
        400_000,
        "Kamino",
        0.1,
        WSOL_MINT,
        0,
        50_000,
        Some(&[1_000_000_000, 150_000_000]),
    )
    .unwrap();
    for ix in &plan.instructions {
        if let arb_executor::tx_builder::TxInstruction::DexRouterSwap { program_id, .. } = ix {
            assert!(
                program_id.is_empty(),
                "carrier DexRouterSwap must never stamp dead router program_id, got '{program_id}'"
            );
            assert_ne!(program_id, DEAD_OKX_V1_ROUTER_PROGRAM);
        }
    }
}

#[test]
fn verify_syn_f01_scoped_route_mapper_and_cycle_account_resolver_guards() {
    // Global mint list has unrelated tokens at indices 2 & 3; scoped view has `[WSOL, USDC, JUP]`.
    let global_mints = vec![
        WSOL_MINT.to_string(),
        USDC_MINT.to_string(),
        BONK_MINT.to_string(),
        "EKpQGSJtjMFqKZ9KQanSqYXRcF8fBopzLHYxdM65zcjm".to_string(),
        JUP_MINT.to_string(),
    ];
    let scoped_mints = vec![
        WSOL_MINT.to_string(),
        USDC_MINT.to_string(),
        JUP_MINT.to_string(),
    ];

    // Cycle path `[0, 2, 1, 0]` in scoped coordinates means WSOL -> JUP -> USDC -> WSOL:
    let scoped_path = [0u32, 2, 1, 0];
    let scoped_mapper = RouteMapper::new(scoped_mints);
    let pairs = scoped_mapper.swap_pairs(&scoped_path).unwrap();
    assert_eq!(
        pairs,
        vec![
            (WSOL_MINT.to_string(), JUP_MINT.to_string()),
            (JUP_MINT.to_string(), USDC_MINT.to_string()),
            (USDC_MINT.to_string(), WSOL_MINT.to_string()),
        ]
    );

    // By contrast, the old bug (`RouteMapper::new(global_mints)`) mapped index 2 to BONK instead of JUP,
    // AND `resolve_cycle_accounts` MUST now reject that corrupted `output_mint` fail-closed!
    let buggy_pairs = RouteMapper::new(global_mints).swap_pairs(&scoped_path).unwrap();
    assert_eq!(buggy_pairs[0].1, BONK_MINT);

    let pool_infos = vec![
        PoolInfo {
            pool_address: "Czfq3xZZDmsdGdUyrNLtRhGc47cXcZtLG4crryfu44zE".into(),
            pool_program: orca_whirlpool::WHIRLPOOL_PROGRAM.into(),
            vault_a: "EUuUbDcafPrmVTD5M6qoJAoyyNbihBhugADAxRMn5he9".into(),
            vault_b: "2WLWEuKDgkDUccTpbwYp1GToYktiSB1cXvreHUwiSUVP".into(),
            pool_authority: "Exxw4d1vMsWAd7wqBPVZkfP3PnWv68m23cqXysaWhcEB".into(),
            token_a_mint: WSOL_MINT.into(),
            token_b_mint: JUP_MINT.into(),
            fee_account: None,
            pool_data: vec![1; 653],
            dlmm_bitmap_ext: None,
            ..Default::default()
        },
        PoolInfo {
            pool_address: "3ucNos4NbumPLZNWztqGHNFFgkHeRMBQAVemeeomsUxv".into(),
            pool_program: raydium_clmm::CLMM_PROGRAM.into(),
            vault_a: "4ct7br2vTPzfdmY3S5HLtTxcGSBfn6pnw98hsS6v359A".into(),
            vault_b: "5it83u57VRrVgc51oNV19TTmAJuffPx5GtGwQr7gQNUo".into(),
            pool_authority: "Exxw4d1vMsWAd7wqBPVZkfP3PnWv68m23cqXysaWhcEB".into(),
            token_a_mint: JUP_MINT.into(),
            token_b_mint: USDC_MINT.into(),
            fee_account: None,
            pool_data: vec![1; 1544],
            dlmm_bitmap_ext: None,
            ..Default::default()
        },
        PoolInfo {
            pool_address: "58oQChx4yWmvKdwLLZzBi4ChoCc2fqCUWBkwMihLYQo2".into(),
            pool_program: raydium_v4::V4_PROGRAM.into(),
            vault_a: "DQyrAcCrDXQ7NeoqGgDCZwBvWDcYmFCjSb9JtteuvPpz".into(),
            vault_b: "HLmqeL62xR1QoZ1HKKbXRrdN1p3phKpxRMb2VVopvBBz".into(),
            pool_authority: "5Q544fKrFoe6tsEbD7S8EmxGTJYAKtTVhAW5Q5pge4j1".into(),
            token_a_mint: WSOL_MINT.into(),
            token_b_mint: USDC_MINT.into(),
            fee_account: None,
            pool_data: vec![1; 752],
            dlmm_bitmap_ext: None,
            ..Default::default()
        },
    ];

    let wallet = "Exxw4d1vMsWAd7wqBPVZkfP3PnWv68m23cqXysaWhcEB";
    let kamino_cfg = arb_config::KaminoConfig::default();
    let tip = "96gYZGLnJYVFmbjzopPSU6QiEV5fGqZNyN9nmNhvrZU5";

    // Scoped pairs succeed cleanly:
    let ok = resolve_cycle_accounts(
        wallet,
        WSOL_MINT,
        &kamino_cfg.wsol_reserve,
        &kamino_cfg.wsol_supply_vault,
        &kamino_cfg.wsol_fee_vault,
        &pairs,
        &pool_infos,
        tip,
    );
    assert!(ok.is_ok(), "scoped RouteMapper pairs must resolve: {ok:?}");

    // Buggy global pairs fail closed because leg 0 `output_mint` = BONK != pool's `token_b_mint` (JUP):
    let err_corrupted = resolve_cycle_accounts(
        wallet,
        WSOL_MINT,
        &kamino_cfg.wsol_reserve,
        &kamino_cfg.wsol_supply_vault,
        &kamino_cfg.wsol_fee_vault,
        &buggy_pairs,
        &pool_infos,
        tip,
    );
    assert!(err_corrupted.is_err(), "mismatched output_mint must fail closed");

    // Degenerate `input_mint == output_mint` also fails closed:
    let degen_pairs = vec![(WSOL_MINT.to_string(), WSOL_MINT.to_string())];
    let err_degen = resolve_cycle_accounts(
        wallet,
        WSOL_MINT,
        &kamino_cfg.wsol_reserve,
        &kamino_cfg.wsol_supply_vault,
        &kamino_cfg.wsol_fee_vault,
        &degen_pairs,
        &pool_infos[..1],
        tip,
    );
    assert!(err_degen.is_err(), "input_mint == output_mint must fail closed");
}

#[test]
fn verify_syn_f04_account_store_watermark_and_syn_h09_joint_freshness() {
    // Load real mainnet Raydium CLMM (`AmmConfig` static dep) & CPMM fixtures at slot 500_000.
    for fname in [
        "raydium_clmm_3ucNos4N_466109772.json",
        "raydium_cpmm_3pb9vkSk_466109923.json",
        "orca_whirlpool_Czfq3xZZ_466109772.json",
        "meteora_dlmm_5rCf1DM8_466109852.json",
        "raydium_v4_58oQChx4_466109772.json",
    ] {
        let f = load_fixture_named(fname);
        let venue = Venue::from_dex(&f.venue).unwrap();
        let pool_pk = pda::from_b58(&f.pool).unwrap();
        let t0_slot = 500_000u64;

        // 1. Untracked accounts do NOT advance with watermark -> stale past 2 slots fails closed!
        let mut untracked_store = AccountStore::with_max_slot_lag(2);
        for (k, entry) in &f.accounts {
            let pk = pda::from_b58(k).unwrap();
            match entry {
                Some((_, d)) => untracked_store.upsert(pk, t0_slot, d),
                None => untracked_store.mark_absent(pk),
            }
        }
        untracked_store.advance_watermark(t0_slot + 25);
        let stale_err = untracked_store.build_at_slot(
            venue,
            &pool_pk,
            4,
            f.block_time as i64,
            t0_slot + 25,
            2,
        );
        assert!(
            matches!(stale_err, Err(QuoteError::SlotMismatch { .. })),
            "{fname}: untracked stale pool must fail closed with SlotMismatch, got {stale_err:?}"
        );

        // 2. Tracked Geyser accounts (`wanted_keys`) survive `advance_watermark(t0_slot + 25)` (> 10 seconds!)
        // even when static `AmmConfig` & quiet arrays never mutated after `t0_slot`!
        let mut tracked_store = AccountStore::with_max_slot_lag(2);
        for (k, entry) in &f.accounts {
            let pk = pda::from_b58(k).unwrap();
            match entry {
                Some((_, d)) => tracked_store.upsert(pk, t0_slot, d),
                None => tracked_store.mark_absent(pk),
            }
        }
        assert!(tracked_store.wanted_keys(venue, &pool_pk, 3).is_empty());
        tracked_store.advance_watermark(t0_slot + 25);

        let built = tracked_store
            .build_at_slot_bounded(
                venue,
                &pool_pk,
                4,
                f.block_time as i64,
                t0_slot + 25,
                2,
                MAX_TX_ARRAYS,
            )
            .unwrap_or_else(|e| panic!("{fname}: watermarked tracked pool failed build: {e:?}"));

        let q = built
            .quote_exact_in(f.vault_in_delta, f.a_to_b)
            .unwrap_or_else(|e| panic!("{fname}: exact quote failed: {e:?}"));
        assert_eq!(q.amount_out, f.vault_out_delta, "{fname}: 0-lamport mainnet parity");

        // 3. Stream disconnect (`reset_watermark`) immediately revokes stale verification:
        tracked_store.reset_watermark();
        assert!(matches!(
            tracked_store.build_at_slot(venue, &pool_pk, 4, f.block_time as i64, t0_slot + 25, 2),
            Err(QuoteError::SlotMismatch { .. })
        ));
    }

    // 4. `SYN-H09`: Cycle-level joint-freshness gate (`check_cycle_joint_freshness`).
    // Leg 0 mutated at 500_024 (fresh trigger), Leg 1 quiet since 500_000, both watermarked at 500_025 -> OK!
    assert!(check_cycle_joint_freshness(
        &[Some(500_025), Some(500_025)],
        &[Some(500_024), Some(500_000)],
        500_025,
        2,
    )
    .is_ok());

    // Standing motionless phantom (both legs last mutated at 500_000, watermark 500_025) -> REJECTED!
    assert_eq!(
        check_cycle_joint_freshness(
            &[Some(500_025), Some(500_025)],
            &[Some(500_000), Some(500_010)],
            500_025,
            2,
        ),
        Err("JOINT_FRESHNESS_STALE")
    );

    // Unwatermarked / lagging verified_slot on one leg -> REJECTED!
    assert_eq!(
        check_cycle_joint_freshness(
            &[Some(500_025), Some(500_020)],
            &[Some(500_025), Some(500_020)],
            500_025,
            2,
        ),
        Err("JOINT_FRESHNESS_STALE")
    );
}

#[test]
fn verify_syn_h01_pumpswap_non_eclipsing_and_cpmm_routability() {
    assert!(is_valuation_only_dex("pumpswap"));
    assert!(is_valuation_only_dex("meteora_pools"));
    assert!(!is_valuation_only_dex("raydium_cpmm"));

    for dex in [
        "raydium_v4",
        "raydium_cpmm",
        "raydium_clmm",
        "orca_whirlpool",
        "meteora_dlmm",
    ] {
        assert!(is_routable_dex(dex), "{dex} must be routable");
    }
    assert!(!is_routable_dex("pumpswap"));

    // Construct parallel pools on `(WSOL, JUP)` with rates well within `MAX_LOG_RATE = 5.0` (`e^5 ≈ 148.4`):
    // `pumpswap` offers a strictly higher raw rate (`110 > 100`) that previously eclipsed the executable `raydium_cpmm` pool!
    let mints = vec![WSOL_MINT.to_string(), JUP_MINT.to_string()];
    let cpmm_pool = PoolReserves {
        pool_address: "CpmmExecutablePool1111111111111111111111111".into(),
        amm_config: None,
        dex: "raydium_cpmm".into(),
        token_a_mint: WSOL_MINT.into(),
        token_b_mint: JUP_MINT.into(),
        reserve_a: 500.0,
        reserve_b: 50_000.0,
        reserves_normalized: true,
        fee_rate: 0.0025,
        liquidity_usd: 100_000.0,
        pool_math: PoolMathType::ConstantProduct,
        sqrt_price_x64: None,
        liquidity: None,
        pool_program: raydium_cpmm::CPMM_PROGRAM.into(),
        vault_a: None,
        vault_b: None,
        clmm_tick_data: None,
        decimals_a: Some(9),
        decimals_b: Some(6),
        active_id: None,
        bin_step: None,
    };
    let mut pumpswap_pool = cpmm_pool.clone();
    pumpswap_pool.pool_address = "PumpSwapValuationOnly111111111111111111111".into();
    pumpswap_pool.dex = "pumpswap".into();
    pumpswap_pool.reserve_a = 500.0;
    pumpswap_pool.reserve_b = 55_000.0; // +10% higher apparent rate (`ln(110)=4.70 <= 5.0`), non-executable!
    pumpswap_pool.fee_rate = 0.0010;

    // Test both insertion orders (`[pumpswap, cpmm]` and `[cpmm, pumpswap]`) so insertion order never matters!
    for order in [
        vec![pumpswap_pool.clone(), cpmm_pool.clone()],
        vec![cpmm_pool.clone(), pumpswap_pool.clone()],
    ] {
        let mut pools_map = HashMap::new();
        pools_map.insert("pair".to_string(), order);
        let graph = build_log_matrix_from_pools(
            &mints,
            &pools_map,
            0.1,
            &[0],
            -0.001,
            0.0,
            None,
            1_000.0,
        );
        let ei_01 = graph.edge_info.get(&(0, 1)).expect("edge 0->1 present");
        let ei_10 = graph.edge_info.get(&(1, 0)).expect("edge 1->0 present");
        assert_eq!(ei_01.dex, "raydium_cpmm", "pumpswap must NEVER eclipse raydium_cpmm on 0->1");
        assert_eq!(ei_01.pool_ref, "CpmmExecutablePool1111111111111111111111111");
        assert_eq!(ei_10.dex, "raydium_cpmm", "pumpswap must NEVER eclipse raydium_cpmm on 1->0");
    }
}

#[test]
fn verify_syn_f08_f09_url_redaction_live_ready_and_clean_token_registry() {
    // 1. `SYN-F08`: URL & error string secret masking (using synthetic dummy placeholders only).
    let sample_url = "https://edge.example.invalid/?api-key=SYNTHETIC_DUMMY_SECRET_12345&commitment=confirmed";
    let masked = redact_url(sample_url);
    assert!(!masked.contains("SYNTHETIC_DUMMY_SECRET_12345"));
    assert!(masked.contains("api-key=<REDACTED>&commitment=confirmed"));

    let err_msg = "error sending request for url (https://user_demo:PASS_DEMO@rpc.example.invalid/v1?apikey=DEMO_KEY_99&x-token=DEMO_TOK_88): connection reset";
    let masked_err = redact_err_str(err_msg);
    assert!(!masked_err.contains("PASS_DEMO"));
    assert!(!masked_err.contains("DEMO_KEY_99"));
    assert!(!masked_err.contains("DEMO_TOK_88"));
    assert!(masked_err.contains("https://<REDACTED>@rpc.example.invalid/v1?apikey=<REDACTED>&x-token=<REDACTED>"));

    // 2. `SYN-F09`: Zero synthetic `z3z8` filler mints in `arb_config::tokens::all_tokens()`.
    let all = arb_config::tokens::all_tokens();
    assert!(!all.is_empty());
    for tok in &all {
        assert!(
            !tok.mint.contains("z3z8"),
            "synthetic placeholder mint survived in registry: {} ({})",
            tok.symbol,
            tok.mint
        );
        let decoded = bs58::decode(&tok.mint)
            .into_vec()
            .unwrap_or_else(|e| panic!("invalid base58 mint for {}: {e}", tok.symbol));
        assert_eq!(
            decoded.len(),
            32,
            "mint for {} must decode to 32 bytes, got {}",
            tok.symbol,
            decoded.len()
        );
    }

    // 3. Shipped `config_pallas.toml` parses cleanly, uses real JUP mint, and `validate_live_ready`
    // rejects unexpanded `{ENV_VAR}` placeholders fail-closed!
    let pallas_cfg_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("config_pallas.toml");
    let cfg = AppConfig::load(&pallas_cfg_path).expect("config_pallas.toml must parse");
    assert!(cfg.execution.dry_run, "shipped config_pallas.toml must default to dry_run=true");
    // Debug formatting must never leak raw keys if set:
    let dbg_str = format!("{:?}", cfg.erpc);
    assert!(!dbg_str.contains("SYNTHETIC_DUMMY"));

    // Force an unexpanded placeholder and verify `validate_live_ready` fails closed:
    let mut unexpanded = cfg.clone();
    unexpanded.erpc.rpc_endpoint = "https://rpc.example.invalid/?api-key={UNSET_TEST_PLACEHOLDER_VAR}".into();
    assert!(
        unexpanded.validate_live_ready().is_err(),
        "validate_live_ready must reject unexpanded {{VAR}} placeholders"
    );
}

#[test]
fn verify_concave_q_star_exact_resize_and_phantom_disambiguation() {
    // Part A (`B1` Type-I Rescue on Real Mainnet CPMM Bytes):
    // Load real mainnet CPMM pool `3pb9vkSk` (`WSOL` -> token_b, ~7.8 SOL reserve) and construct
    // a +150 bps dislocated counter-pool (`CpmmPool` clone with shifted reserve ratio) so linear MILP
    // selects bang-bang `q = depth` (~7.8 SOL, deeply negative exact PnL due to 50%+ slippage),
    // while `plan_attempts_exact` (`ExactInteger` golden-section) finds `q*` (~0.04 SOL) with positive net PnL!
    let fix_cpmm = load_fixture_named("raydium_cpmm_3pb9vkSk_466109923.json");
    let pool_bytes = fix_cpmm.data(&fix_cpmm.pool);
    let mut cfg_key_raw = [0u8; 32];
    cfg_key_raw.copy_from_slice(&pool_bytes[8..40]);
    let cfg_b58 = pda::b58(&cfg_key_raw);
    let cfg_bytes = fix_cpmm.data(&cfg_b58);
    let va = spl_token_amount(fix_cpmm.data(&fix_cpmm.vault_a)).unwrap();
    let vb = spl_token_amount(fix_cpmm.data(&fix_cpmm.vault_b)).unwrap();

    let mut leg1_exact = cp::CpmmPool::from_accounts(pool_bytes, cfg_bytes, va, vb).unwrap();
    leg1_exact.now = Some(fix_cpmm.block_time);

    // Deep dislocated counter-pool (+180 bps favourable return rate, 500 SOL deep so leg 1's ~7.8 SOL is binding depth):
    let (r0, r1) = leg1_exact.swap_reserves().unwrap();
    let scale_deep = 60u64;
    let mut leg2_exact = leg1_exact;
    leg2_exact.protocol_fees_token_0 = 0;
    leg2_exact.fund_fees_token_0 = 0;
    leg2_exact.creator_fees_token_0 = 0;
    leg2_exact.protocol_fees_token_1 = 0;
    leg2_exact.fund_fees_token_1 = 0;
    leg2_exact.creator_fees_token_1 = 0;
    // On leg 2 we swap token_b -> WSOL (`a_to_b = false`), so `vault_1` is input and `vault_0` (WSOL) is output.
    leg2_exact.vault_1 = r1.saturating_mul(scale_deep);
    leg2_exact.vault_0 = (r0 as u128 * scale_deep as u128 * 10_230 / 10_000) as u64;

    let p1_arc = Arc::new(ExactPool::RaydiumCpmm(leg1_exact));
    let p2_arc = Arc::new(ExactPool::RaydiumCpmm(leg2_exact));

    // Verify bang-bang `q = depth` (~7.8 SOL) loses > 3 SOL on exact integer chain:
    let q_bang_lamports = r0 - 100_000;
    let mid_bang = p1_arc.quote_exact_in(q_bang_lamports, true).unwrap().amount_out;
    let out_bang = p2_arc.quote_exact_in(mid_bang, false).unwrap().amount_out;
    assert!(
        out_bang < q_bang_lamports - 3_000_000_000,
        "bang-bang q=depth must suffer >3 SOL slippage loss, got {out_bang} vs {q_bang_lamports}"
    );

    let token_b_mint = "J9t6qN3t9ZDh2punTLeBfvR5fnszpEbhepAyLxQBYQTB";
    let mints = vec![WSOL_MINT.to_string(), token_b_mint.to_string()];
    let depth_sol = r0 as f64 / 1e9;
    let pools_res = [
        PoolReserves {
            pool_address: fix_cpmm.pool.clone(),
        amm_config: None,
            dex: "raydium_cpmm".into(),
            token_a_mint: WSOL_MINT.into(),
            token_b_mint: token_b_mint.into(),
            reserve_a: depth_sol,
            reserve_b: r1 as f64 / 1e6,
            reserves_normalized: true,
            fee_rate: 0.0025,
            liquidity_usd: 50_000.0,
            pool_math: PoolMathType::ConstantProduct,
            sqrt_price_x64: None,
            liquidity: None,
            pool_program: raydium_cpmm::CPMM_PROGRAM.into(),
            vault_a: Some(fix_cpmm.vault_a.clone()),
            vault_b: Some(fix_cpmm.vault_b.clone()),
            clmm_tick_data: None,
            decimals_a: Some(9),
            decimals_b: Some(6),
            active_id: None,
            bin_step: None,
        },
        PoolReserves {
            pool_address: "CounterCpmmPool1111111111111111111111111111".into(),
        amm_config: None,
            dex: "raydium_cpmm".into(),
            token_a_mint: WSOL_MINT.into(),
            token_b_mint: token_b_mint.into(),
            reserve_a: leg2_exact.vault_0 as f64 / 1e9,
            reserve_b: leg2_exact.vault_1 as f64 / 1e6,
            reserves_normalized: true,
            fee_rate: 0.0025,
            liquidity_usd: 500_000.0,
            pool_math: PoolMathType::ConstantProduct,
            sqrt_price_x64: None,
            liquidity: None,
            pool_program: raydium_cpmm::CPMM_PROGRAM.into(),
            vault_a: None,
            vault_b: None,
            clmm_tick_data: None,
            decimals_a: Some(9),
            decimals_b: Some(6),
            active_id: None,
            bin_step: None,
        },
    ];
    let mut edge_info = HashMap::new();
    edge_info.insert(
        (0usize, 1usize),
        arb_graph::EdgeInfo {
            log_rate: 0.0,
            dex: "raydium_cpmm".into(),
            pool_ref: fix_cpmm.pool.clone(),
            edge_type: 1,
            fee_rate: 0.0025,
            reserve_in: depth_sol,
            synth_hub_idx: None,
        },
    );
    edge_info.insert(
        (1usize, 0usize),
        arb_graph::EdgeInfo {
            log_rate: 0.018,
            dex: "raydium_cpmm".into(),
            pool_ref: "CounterCpmmPool1111111111111111111111111111".into(),
            edge_type: 1,
            fee_rate: 0.0025,
            reserve_in: leg2_exact.vault_1 as f64 / 1e6,
            synth_hub_idx: None,
        },
    );

    let cyc_in = CycleInput {
        id: 0,
        alpha: 0.018,
        beta: 0.00001,
        gamma: 0.000015,
        depth: depth_sol,
        latency_ms: 50.0,
        path: vec![0, 1, 0],
    };
    let milp = solve_mip(&[cyc_in.clone()], 10.0, 1, 0.0, 400.0);
    assert_eq!(milp.cycles.len(), 1);
    assert!(
        (milp.cycles[0].quantity_sol - depth_sol).abs() < 1e-4,
        "linear MILP selects bang-bang q = depth"
    );

    let cost = CostModel {
        beta: 0.00001,
        budget: 10.0,
        base_fee: 0.000005,
        tip_floor: 0.000010,
        tip_share: 0.50,
        min_profit: 0.0,
    };
    let attempt_plan = plan_attempts_exact(
        &milp.cycles,
        &[cyc_in],
        &mints,
        &edge_info,
        |addr| pools_res.iter().find(|p| p.pool_address == addr),
        |p| {
            if p.pool_address == fix_cpmm.pool {
                Some(Arc::clone(&p1_arc))
            } else {
                Some(Arc::clone(&p2_arc))
            }
        },
        &cost,
        16,
    );
    assert_eq!(attempt_plan.attempts.len(), 1, "concave exact resize must rescue cycle");
    assert_eq!(attempt_plan.exact_ids, vec![0]);
    let rescued = &attempt_plan.attempts[0];
    assert!(rescued.quantity_sol > 0.005 && rescued.quantity_sol < 0.25);
    assert!(rescued.pnl_net_sol > 0.0);
    let raw_legs = rescued.leg_amounts_raw.as_ref().expect("ExactInteger populates leg_amounts_raw");
    assert_eq!(raw_legs.len(), 2);
    assert!(raw_legs[0] > 0 && raw_legs[1] > 0);

    // Part B (`A3` Coeval Equilibrium Phantom Rejection at Same-Slot 466109772):
    // Real same-slot Orca Whirlpool (`Czfq3xZZ`) + Raydium V4 (`58oQChx4`) SOL/USDC snapshots
    // have ~8 bps round-trip fee drag and ZERO arbitrage -> `plan_attempts_exact` emits 0 attempts!
    let f_wp = load_fixture_named("orca_whirlpool_Czfq3xZZ_466109772.json");
    let f_v4 = load_fixture_named("raydium_v4_58oQChx4_466109772.json");
    assert_eq!(f_wp.snapshot_slot, f_v4.snapshot_slot);

    let wp_arrays: Vec<&[u8]> = f_wp
        .accounts
        .values()
        .flatten()
        .filter(|(o, d)| o == orca_whirlpool::WHIRLPOOL_PROGRAM && d.len() != whirlpool::WHIRLPOOL_LEN && d.len() > 1000)
        .map(|(_, d)| d.as_slice())
        .collect();
    let wp_exact = Arc::new(ExactPool::Whirlpool(
        whirlpool::WhirlpoolPool::from_accounts(f_wp.data(&f_wp.pool), &wp_arrays, &[]).unwrap(),
    ));
    let v4_exact = Arc::new(ExactPool::RaydiumV4(
        cp::V4Pool::from_accounts(
            f_v4.data(&f_v4.pool),
            spl_token_amount(f_v4.data(&f_v4.vault_a)).unwrap(),
            spl_token_amount(f_v4.data(&f_v4.vault_b)).unwrap(),
        )
        .unwrap(),
    ));

    let su_mints = vec![WSOL_MINT.to_string(), USDC_MINT.to_string()];
    let su_pools = [
        PoolReserves {
            pool_address: f_wp.pool.clone(),
        amm_config: None,
            dex: "orca_whirlpool".into(),
            token_a_mint: WSOL_MINT.into(),
            token_b_mint: USDC_MINT.into(),
            reserve_a: 1_000.0,
            reserve_b: 150_000.0,
            reserves_normalized: true,
            fee_rate: 0.0004,
            liquidity_usd: 1_000_000.0,
            pool_math: PoolMathType::ConcentratedLiq,
            sqrt_price_x64: Some(1 << 64),
            liquidity: Some(1_000_000_000),
            pool_program: orca_whirlpool::WHIRLPOOL_PROGRAM.into(),
            vault_a: None,
            vault_b: None,
            clmm_tick_data: None,
            decimals_a: Some(9),
            decimals_b: Some(6),
            active_id: None,
            bin_step: None,
        },
        PoolReserves {
            pool_address: f_v4.pool.clone(),
        amm_config: None,
            dex: "raydium_v4".into(),
            token_a_mint: WSOL_MINT.into(),
            token_b_mint: USDC_MINT.into(),
            reserve_a: 1_000.0,
            reserve_b: 150_000.0,
            reserves_normalized: true,
            fee_rate: 0.0025,
            liquidity_usd: 1_000_000.0,
            pool_math: PoolMathType::ConstantProduct,
            sqrt_price_x64: None,
            liquidity: None,
            pool_program: raydium_v4::V4_PROGRAM.into(),
            vault_a: None,
            vault_b: None,
            clmm_tick_data: None,
            decimals_a: Some(9),
            decimals_b: Some(6),
            active_id: None,
            bin_step: None,
        },
    ];
    let mut su_edges = HashMap::new();
    su_edges.insert(
        (0usize, 1usize),
        arb_graph::EdgeInfo {
            log_rate: 0.005,
            dex: "orca_whirlpool".into(),
            pool_ref: f_wp.pool.clone(),
            edge_type: 1,
            fee_rate: 0.0004,
            reserve_in: 1_000.0,
            synth_hub_idx: None,
        },
    );
    su_edges.insert(
        (1usize, 0usize),
        arb_graph::EdgeInfo {
            log_rate: 0.005,
            dex: "raydium_v4".into(),
            pool_ref: f_v4.pool.clone(),
            edge_type: 1,
            fee_rate: 0.0025,
            reserve_in: 150_000.0,
            synth_hub_idx: None,
        },
    );
    let phantom_in = CycleInput {
        id: 7,
        alpha: 0.010, // false detection-stage phantom
        beta: 0.00001,
        gamma: 0.000015,
        depth: 100.0,
        latency_ms: 40.0,
        path: vec![0, 1, 0],
    };
    let coeval_plan = plan_attempts_exact(
        &[],
        &[phantom_in],
        &su_mints,
        &su_edges,
        |addr| su_pools.iter().find(|p| p.pool_address == addr),
        |p| {
            if p.pool_address == f_wp.pool {
                Some(Arc::clone(&wp_exact))
            } else {
                Some(Arc::clone(&v4_exact))
            }
        },
        &cost,
        16,
    );
    assert!(
        coeval_plan.attempts.is_empty(),
        "coeval equilibrium mainnet pair must yield 0 profitable exact attempts"
    );
    assert_eq!(coeval_plan.unprofitable, 1);
}

#[cfg(feature = "solana")]
mod solana_real_verification {
    use super::*;
    use arb_executor::dex_cpi::DexCpiError;
    use arb_executor::dex_router_cpi::{DexRouterSwapAccounts, DexType, SwapLeg};
    use solana_sdk::pubkey::Pubkey;
    use std::str::FromStr;

    fn pk_from_slice(data: &[u8], offset: usize) -> Pubkey {
        Pubkey::new_from_array(data[offset..offset + 32].try_into().unwrap())
    }

    fn dummy_ata(seed: u8) -> String {
        Pubkey::new_from_array([seed; 32]).to_string()
    }

    fn make_leg_and_accts(
        dex: DexType,
        program_id: &str,
        pool_addr: &str,
        pool_data: Vec<u8>,
        in_mint: &str,
        out_mint: &str,
        amount_in: u64,
        dlmm_bitmap_ext: Option<String>,
    ) -> (SwapLeg, DexRouterSwapAccounts) {
        let leg = SwapLeg {
            dex,
            pool_address: pool_addr.to_string(),
            input_mint: in_mint.to_string(),
            output_mint: out_mint.to_string(),
            amount_in,
            min_return: 1,
        };
        let accts = DexRouterSwapAccounts {
            user_authority: "Exxw4d1vMsWAd7wqBPVZkfP3PnWv68m23cqXysaWhcEB".into(),
            user_source_token_account: dummy_ata(0x11),
            user_destination_token_account: dummy_ata(0x22),
            pool_program: program_id.to_string(),
            pool_account: pool_addr.to_string(),
            pool_source_vault: dummy_ata(0x33),
            pool_destination_vault: dummy_ata(0x44),
            pool_authority: dummy_ata(0x55),
            pool_fee_account: None,
            pool_data,
            dlmm_bitmap_ext,
            ..Default::default()
        };
        (leg, accts)
    }

    #[test]
    fn verify_all_5_dex_cpi_real_builders_on_mainnet_pool_bytes() {
        let payer = Pubkey::from_str("Exxw4d1vMsWAd7wqBPVZkfP3PnWv68m23cqXysaWhcEB").unwrap();

        let cases = [
            (
                "raydium_v4_58oQChx4_466109772.json",
                DexType::RaydiumSwap,
                raydium_v4::V4_PROGRAM,
                400usize,
                432usize,
                8usize,
                17usize,
                vec![0x10u8],
            ),
            (
                "raydium_cpmm_3pb9vkSk_466109923.json",
                DexType::RaydiumSwap,
                raydium_cpmm::CPMM_PROGRAM,
                168usize,
                200usize,
                13usize,
                24usize,
                raydium_cpmm::SWAP_BASE_INPUT_DISC.to_vec(),
            ),
            (
                "orca_whirlpool_Czfq3xZZ_466109772.json",
                DexType::Whirlpool,
                orca_whirlpool::WHIRLPOOL_PROGRAM,
                101usize,
                181usize,
                11usize,
                42usize,
                orca_whirlpool::SWAP_DISC.to_vec(),
            ),
            (
                "raydium_clmm_3ucNos4N_466109772.json",
                DexType::RaydiumClmmSwap,
                raydium_clmm::CLMM_PROGRAM,
                73usize,
                105usize,
                13usize,
                41usize,
                raydium_clmm::SWAP_DISC.to_vec(),
            ),
            (
                "meteora_dlmm_5rCf1DM8_466109852.json",
                DexType::MeteoraDlmm,
                meteora_dlmm::DLMM_PROGRAM,
                88usize,
                120usize,
                19usize,
                28usize,
                meteora_dlmm::SWAP2_DISC.to_vec(),
            ),
        ];

        for (fname, dt, prog, off_a, off_b, expected_accts, expected_data_len, expected_prefix) in cases {
            let f = load_fixture_named(fname);
            let pdata = f.data(&f.pool).to_vec();
            let mint_a = pk_from_slice(&pdata, off_a).to_string();
            let mint_b = pk_from_slice(&pdata, off_b).to_string();

            // Test BOTH A->B and B->A swap directions on real mainnet bytes:
            for (in_m, out_m) in [(&mint_a, &mint_b), (&mint_b, &mint_a)] {
                let (leg, accts) = make_leg_and_accts(
                    dt,
                    prog,
                    &f.pool,
                    pdata.clone(),
                    in_m,
                    out_m,
                    10_000_000,
                    None,
                );
                let ix = dex_cpi::real::swap_ix(&leg, &accts, &payer)
                    .unwrap_or_else(|e| panic!("{fname} ({in_m}->{out_m}) failed: {e:?}"));

                assert_eq!(ix.program_id.to_string(), prog, "{fname}: program_id");
                assert_eq!(ix.accounts.len(), expected_accts, "{fname}: account count");
                assert_eq!(ix.data.len(), expected_data_len, "{fname}: ix data len");
                assert_eq!(&ix.data[..expected_prefix.len()], expected_prefix.as_slice());

                // Ensure NO executable DEX program account is ever marked writable in any instruction!
                for (ai, meta) in ix.accounts.iter().enumerate() {
                    if meta.pubkey == ix.program_id {
                        assert!(
                            !meta.is_writable,
                            "{fname}: account[{ai}] is executable program_id {prog} and MUST NOT be writable!"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn verify_meteora_dlmm_y_to_x_fixed_mints_readonly_placeholder_and_all_5_pda_parity() {
        let f = load_fixture_named("meteora_dlmm_5rCf1DM8_466109852.json");
        let pdata = f.data(&f.pool).to_vec();
        let pool_pk = Pubkey::from_str(&f.pool).unwrap();
        let payer = Pubkey::from_str("Exxw4d1vMsWAd7wqBPVZkfP3PnWv68m23cqXysaWhcEB").unwrap();
        let dlmm_prog_pk = Pubkey::from_str(meteora_dlmm::DLMM_PROGRAM).unwrap();

        let mint_x = pk_from_slice(&pdata, meteora_dlmm::off::MINT_X); // WSOL
        let mint_y = pk_from_slice(&pdata, meteora_dlmm::off::MINT_Y); // USDC
        assert_eq!(mint_x.to_string(), WSOL_MINT);
        assert_eq!(mint_y.to_string(), USDC_MINT);

        let ata_x = Pubkey::new_from_array([0xAA; 32]);
        let ata_y = Pubkey::new_from_array([0xBB; 32]);
        let spl_x = Pubkey::from_str(SPL_TOKEN_PROGRAM).unwrap();
        let token2022_y = Pubkey::from_str(raydium_clmm::TOKEN_2022_PROGRAM).unwrap();

        // 1. X -> Y (`swap_for_y = true`), `bitmap_ext = None`:
        let ix_xy = meteora_dlmm::real::swap2_ix(
            &pool_pk,
            &pdata,
            &payer,
            &mint_x,
            &mint_y,
            &ata_x,
            &ata_y,
            50_000_000,
            1,
            None,
            &spl_x,
            &token2022_y,
        )
        .unwrap();
        assert_eq!(ix_xy.accounts.len(), 19);
        assert_eq!(ix_xy.accounts[1].pubkey, dlmm_prog_pk);
        assert!(!ix_xy.accounts[1].is_writable, "SYN-F02: bitmap_ext=None must be readonly dlmm_pk");
        assert_eq!(ix_xy.accounts[4].pubkey, ata_x);
        assert_eq!(ix_xy.accounts[5].pubkey, ata_y);
        assert_eq!(ix_xy.accounts[6].pubkey, mint_x);
        assert_eq!(ix_xy.accounts[7].pubkey, mint_y);
        assert_eq!(ix_xy.accounts[11].pubkey, spl_x);
        assert_eq!(ix_xy.accounts[12].pubkey, token2022_y);

        // 2. Y -> X (`swap_for_y = false`), `bitmap_ext = Some(ext)`:
        // `accounts[4..=5]` (`user_token_in`, `user_token_out`) become `(ata_y, ata_x)`,
        // WHILE `accounts[6..=7]` MUST STAY FIXED AS `(mint_x, mint_y)` (`SYN-F02`)!
        let ext_pda = meteora_dlmm::real::bitmap_extension_pda(&pool_pk);
        let ix_yx = meteora_dlmm::real::swap2_ix(
            &pool_pk,
            &pdata,
            &payer,
            &mint_y,
            &mint_x,
            &ata_y,
            &ata_x,
            75_000_000,
            1,
            Some(ext_pda),
            &spl_x,
            &token2022_y,
        )
        .unwrap();
        assert_eq!(ix_yx.accounts.len(), 19);
        assert_eq!(ix_yx.accounts[1].pubkey, ext_pda);
        assert!(ix_yx.accounts[1].is_writable, "SYN-F02: Some(bitmap_ext) must be writable");
        assert_eq!(ix_yx.accounts[4].pubkey, ata_y, "Y->X user_token_in is ata_y");
        assert_eq!(ix_yx.accounts[5].pubkey, ata_x, "Y->X user_token_out is ata_x");
        assert_eq!(ix_yx.accounts[6].pubkey, mint_x, "SYN-F02: account[6] MUST stay fixed MINT_X on Y->X");
        assert_eq!(ix_yx.accounts[7].pubkey, mint_y, "SYN-F02: account[7] MUST stay fixed MINT_Y on Y->X");
        assert_eq!(ix_yx.accounts[11].pubkey, spl_x);
        assert_eq!(ix_yx.accounts[12].pubkey, token2022_y);

        // 3. `SYN-F03`: Cross-crate PDA parity across ALL 5 PDA families (`dex_cpi::*::real` == `arb_quote_exact::pda`):
        let pool_raw: [u8; 32] = pool_pk.to_bytes();
        assert_eq!(
            ext_pda.to_bytes(),
            pda::dlmm_bitmap_extension(&pool_raw).unwrap(),
            "SYN-F03: DLMM bitmap_extension_pda must use b\"bitmap\" seed matching arb-quote-exact"
        );
        for bin_idx in [-35i32, -1, 0, 1, 42] {
            assert_eq!(
                meteora_dlmm::real::bin_array_pda(&pool_pk, bin_idx).to_bytes(),
                pda::dlmm_bin_array(&pool_raw, i64::from(bin_idx)).unwrap(),
                "DLMM bin_array PDA parity at {bin_idx}"
            );
        }
        for start_tick in [-25200i32, -5632, 0, 5632, 22528] {
            assert_eq!(
                raydium_clmm::real::tick_array_pda(&pool_pk, start_tick).to_bytes(),
                pda::clmm_tick_array(&pool_raw, start_tick).unwrap(),
                "CLMM tick_array PDA parity at {start_tick}"
            );
            assert_eq!(
                orca_whirlpool::real::tick_array_pda(&pool_pk, start_tick).to_bytes(),
                pda::whirlpool_tick_array(&pool_raw, start_tick).unwrap(),
                "Whirlpool tick_array PDA parity at {start_tick}"
            );
        }
        assert_eq!(
            raydium_clmm::real::bitmap_extension_pda(&pool_pk).to_bytes(),
            pda::clmm_bitmap_extension(&pool_raw).unwrap(),
            "CLMM bitmap_extension PDA parity"
        );
    }

    #[test]
    fn verify_dex_cpi_real_fail_closed_guards_across_all_5_venues() {
        let payer = Pubkey::from_str("Exxw4d1vMsWAd7wqBPVZkfP3PnWv68m23cqXysaWhcEB").unwrap();
        let unrelated_mint = BONK_MINT;

        let fixtures = [
            ("raydium_v4_58oQChx4_466109772.json", DexType::RaydiumSwap, raydium_v4::V4_PROGRAM, 400usize, 432usize),
            ("raydium_cpmm_3pb9vkSk_466109923.json", DexType::RaydiumSwap, raydium_cpmm::CPMM_PROGRAM, 168usize, 200usize),
            ("orca_whirlpool_Czfq3xZZ_466109772.json", DexType::Whirlpool, orca_whirlpool::WHIRLPOOL_PROGRAM, 101usize, 181usize),
            ("raydium_clmm_3ucNos4N_466109772.json", DexType::RaydiumClmmSwap, raydium_clmm::CLMM_PROGRAM, 73usize, 105usize),
            ("meteora_dlmm_5rCf1DM8_466109852.json", DexType::MeteoraDlmm, meteora_dlmm::DLMM_PROGRAM, 88usize, 120usize),
        ];

        for (fname, dt, prog, off_a, off_b) in fixtures {
            let f = load_fixture_named(fname);
            let pdata = f.data(&f.pool).to_vec();
            let mint_a = pk_from_slice(&pdata, off_a).to_string();
            let mint_b = pk_from_slice(&pdata, off_b).to_string();

            // 1. `amount_in == 0` -> Err(InvalidPoolData)
            let (leg_zero, accts_ok) = make_leg_and_accts(dt, prog, &f.pool, pdata.clone(), &mint_a, &mint_b, 0, None);
            assert!(
                matches!(dex_cpi::real::swap_ix(&leg_zero, &accts_ok, &payer), Err(DexCpiError::InvalidPoolData(_))),
                "{fname}: amount_in == 0 must fail closed"
            );

            // 2. Empty `pool_data` -> Err(InvalidPoolData)
            let (leg_ok, accts_empty) = make_leg_and_accts(dt, prog, &f.pool, vec![], &mint_a, &mint_b, 1_000, None);
            assert!(
                matches!(dex_cpi::real::swap_ix(&leg_ok, &accts_empty, &payer), Err(DexCpiError::InvalidPoolData(_))),
                "{fname}: empty pool_data must fail closed"
            );

            // 3. Truncated `pool_data` -> Err(InvalidPoolData)
            let (_, accts_trunc) = make_leg_and_accts(dt, prog, &f.pool, pdata[..64].to_vec(), &mint_a, &mint_b, 1_000, None);
            assert!(
                matches!(dex_cpi::real::swap_ix(&leg_ok, &accts_trunc, &payer), Err(DexCpiError::InvalidPoolData(_))),
                "{fname}: truncated pool_data must fail closed"
            );

            // 4. `input_mint == output_mint` -> Err(MintMismatch)
            let (leg_same, accts_same) = make_leg_and_accts(dt, prog, &f.pool, pdata.clone(), &mint_a, &mint_a, 1_000, None);
            assert!(
                matches!(dex_cpi::real::swap_ix(&leg_same, &accts_same, &payer), Err(DexCpiError::MintMismatch(_, _))),
                "{fname}: input_mint == output_mint must fail closed"
            );

            // 5. `SYN-F01`: `output_mint` mismatch (`input_mint` valid, `output_mint` wrong) -> Err(MintMismatch)
            let (leg_bad_out, accts_bad_out) = make_leg_and_accts(dt, prog, &f.pool, pdata.clone(), &mint_a, unrelated_mint, 1_000, None);
            assert!(
                matches!(dex_cpi::real::swap_ix(&leg_bad_out, &accts_bad_out, &payer), Err(DexCpiError::MintMismatch(_, _))),
                "{fname}: wrong output_mint must fail closed"
            );

            // 6. `input_mint` mismatch (`input_mint` wrong, `output_mint` valid) -> Err(MintMismatch)
            let (leg_bad_in, accts_bad_in) = make_leg_and_accts(dt, prog, &f.pool, pdata.clone(), unrelated_mint, &mint_b, 1_000, None);
            assert!(
                matches!(dex_cpi::real::swap_ix(&leg_bad_in, &accts_bad_in, &payer), Err(DexCpiError::MintMismatch(_, _))),
                "{fname}: wrong input_mint must fail closed"
            );
        }

        // 7. `SYN-M01`: `tick_spacing == 0` on Raydium CLMM and Orca Whirlpool returns `Err(InvalidPoolData)` (no panic!).
        let f_clmm = load_fixture_named("raydium_clmm_3ucNos4N_466109772.json");
        let mut clmm_zero_ts = f_clmm.data(&f_clmm.pool).to_vec();
        clmm_zero_ts[raydium_clmm::off::TICK_SPACING] = 0;
        clmm_zero_ts[raydium_clmm::off::TICK_SPACING + 1] = 0;
        let (leg_c, accts_c) = make_leg_and_accts(
            DexType::RaydiumClmmSwap,
            raydium_clmm::CLMM_PROGRAM,
            &f_clmm.pool,
            clmm_zero_ts,
            WSOL_MINT,
            USDC_MINT,
            1_000_000,
            None,
        );
        assert!(matches!(
            dex_cpi::real::swap_ix(&leg_c, &accts_c, &payer),
            Err(DexCpiError::InvalidPoolData(_))
        ));

        let f_wp = load_fixture_named("orca_whirlpool_Czfq3xZZ_466109772.json");
        let mut wp_zero_ts = f_wp.data(&f_wp.pool).to_vec();
        wp_zero_ts[orca_whirlpool::off::TICK_SPACING] = 0;
        wp_zero_ts[orca_whirlpool::off::TICK_SPACING + 1] = 0;
        let (leg_w, accts_w) = make_leg_and_accts(
            DexType::Whirlpool,
            orca_whirlpool::WHIRLPOOL_PROGRAM,
            &f_wp.pool,
            wp_zero_ts,
            WSOL_MINT,
            USDC_MINT,
            1_000_000,
            None,
        );
        assert!(matches!(
            dex_cpi::real::swap_ix(&leg_w, &accts_w, &payer),
            Err(DexCpiError::InvalidPoolData(_))
        ));

        // 8. Dead OKX router `6m2CDdhR...` passed to `dex_cpi::real::swap_ix` fails closed:
        let (leg_dead, accts_dead) = make_leg_and_accts(
            DexType::Whirlpool,
            DEAD_OKX_V1_ROUTER_PROGRAM,
            &f_wp.pool,
            f_wp.data(&f_wp.pool).to_vec(),
            WSOL_MINT,
            USDC_MINT,
            1_000_000,
            None,
        );
        assert!(matches!(
            dex_cpi::real::swap_ix(&leg_dead, &accts_dead, &payer),
            Err(DexCpiError::InvalidPubkey(_))
        ));
    }

    #[test]
    fn verify_pallas_tob_real_solana_instruction_builder_and_guards() {
        let remaining = vec![
            PallasAccountMeta::new_readonly(meteora_dlmm::DLMM_PROGRAM, false),
            PallasAccountMeta::new("5rCf1DM8LjKTw4YqhnoLcngyZYeNnQqztScTogYHAS6", false),
        ];
        let accts = SwapTobV3Accounts::direct_no_sa(
            "Exxw4d1vMsWAd7wqBPVZkfP3PnWv68m23cqXysaWhcEB",
            dummy_ata(0x71),
            dummy_ata(0x72),
            USDC_MINT,
            WSOL_MINT,
            SPL_TOKEN_PROGRAM,
            SPL_TOKEN_PROGRAM,
            remaining,
        );
        let payload = SwapTobV3Data {
            args: SwapArgs::new_max_in(1_002_000_000, 1_000_500_000, vec![vec![Route::single(6)]]),
            commission_info: 0,
            trim_rate: 0,
            platform_fee_rate: 0,
            order_id: 99,
        };

        // Dead router rejected by `real::build_swap_tob_v3_ix`:
        assert!(matches!(
            pallas_tob::real::build_swap_tob_v3_ix(DEAD_OKX_V1_ROUTER_PROGRAM, &accts, &payload),
            Err(PallasTobError::DeadRouterProgram(_))
        ));

        // Active router builds valid Solana `Instruction`:
        let ix = pallas_tob::real::build_swap_tob_v3_ix(ACTIVE_PALLAS_ROUTER, &accts, &payload).unwrap();
        assert_eq!(ix.program_id.to_string(), ACTIVE_PALLAS_ROUTER);
        assert_eq!(ix.accounts.len(), 16);
        assert_eq!(&ix.data[..8], &SWAP_TOB_V3_DISCRIMINATOR);
        assert!(ix.accounts[0].is_signer && ix.accounts[0].is_writable);
        for idx in 5..=9 {
            assert!(!ix.accounts[idx].is_writable);
        }

        // Hidden commission rejected by `raw_pallas_ix_to_solana`:
        let mut bad_payload = payload;
        bad_payload.commission_info = 25;
        let bad_bytes = pallas_tob::encode_swap_tob_v3(&bad_payload).unwrap();
        let metas = accts.to_account_metas(ACTIVE_PALLAS_ROUTER).unwrap();
        assert!(matches!(
            pallas_tob::real::raw_pallas_ix_to_solana(ACTIVE_PALLAS_ROUTER, &metas, bad_bytes),
            Err(PallasTobError::HiddenFeeOrTrim { commission_info: 25, .. })
        ));
    }
}
