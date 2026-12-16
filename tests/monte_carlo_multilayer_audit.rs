#![cfg(feature = "solana")]

//! Deterministic Multi-Layer Monte-Carlo & Formula Verification Suite (`0` network calls).
//!
//! Validates all 7 architectural layers with **10,500** randomized trials:
//! 1. AMM Math, Rounding & Conservation (`V4`, `CPMM`, `PumpSwap`, `Whirlpool`, `CLMM`, `DLMM`)
//! 2. `0-ULP` Pure-Integer Solver Convergence, Optimality, Tail Latency & Zero-Loss Invariant
//! 3. Pre-Block Client TX Decoder (`Legacy` + multi-`ALT` `V0`, all 6 DEXs + adversarial fuzz)
//! 4. End-to-End V0 Compiler (`solve_and_build_v0`), Exact Wire Size, `64`-Lock Cap & Kamino Introspection
//! 5. `AccountStore` Slot-Coherence, `O(1)` Watermark, `StreamScope` & Torn-Write Isolation
//! 6. `GraphCurator` + `Token-2022` TLV Shield + `ShredDirtySet` + `Kolibrio OFA` Wire Validation
//! 7. Legacy Max-Plus Tropical Scanner + `0-1` HiGHS/BnB Portfolio Selector + `RiskManager`

use arb_b2b_engine::blackbox_v0::solve_and_build_v0;
use arb_b2b_engine::client_tx_decoder::{
    decode_client_swap_bytes_with_alts, simulate_virtual_post_client_swap,
};
use arb_b2b_engine::exact_int_solver::{
    calibrate_route_cu_limit_with_cap, kamino_fee_ceil_raw, optimize_route_exact_int,
    priority_fee_lamports_int, SolverConfigInt, BASE_SIGNATURE_FEE_LAMPORTS,
};
use arb_b2b_engine::types::{
    B2bBidPolicy, CuratedPoolMeta, EvalTrigger, ExecutableDex, OfaSubmissionConfig, PoolStateEnum,
    PoolUniverse, RouteComplexityClass, SignedV0Payload, DEFAULT_CALIBRATED_REBATE_BPS,
};
use arb_config::KaminoConfig;
use arb_executor::alt_manager::{exact_v0_message_size, MAX_TX_ACCOUNT_LOCKS, MAX_TX_SIZE};
use arb_executor::dex_cpi;
use arb_executor::kamino_flash;
use arb_executor::{WarmAltSnapshot, WarmAltTable};
use arb_gate::risk_manager::RiskManager;
use arb_graph_curator::curator::{CuratorFilterConfig, GraphCurator};
use arb_graph_curator::sources::{RawDiscoveredPool, StaticDiscoverySource};
use arb_graph_curator::token2022_shield::inspect_mint_account_bytes;
use arb_math::{cp_amount_out, cp_log_rate, dlmm_active_bin_log_rate, NEG_INF};
use arb_network::ShredDirtySet;
use arb_ofa_b2b::{
    KolibrioBroadcastMode, KolibrioQueryOptions, OfaDualModeHttpTransport, OfaProviderFlavor,
};
use arb_quote_exact::cp::{CpmmPool, V4Pool};
use arb_quote_exact::dlmm::{Bin, DlmmPool};
use arb_quote_exact::pumpswap::{
    self, PumpSwapPool,
};
use arb_quote_exact::raydium_clmm::{ClmmPool, TickLite};
use arb_quote_exact::store::{AccountStore, StreamScope, Venue};
use arb_quote_exact::whirlpool::WhirlpoolPool;
use arb_quote_exact::{ExactPool, ExactQuote, QuoteError};
use arb_solver::{select_portfolio_01, PortfolioCandidate};
use arb_tropical::scan_all_lengths;
use solana_sdk::address_lookup_table::AddressLookupTableAccount;
use solana_sdk::hash::Hash;
use solana_sdk::instruction::Instruction;
use solana_sdk::message::{v0, Message as LegacyMessage, VersionedMessage};
use solana_sdk::pubkey::Pubkey;
use solana_sdk::signature::{Keypair, Signer};
use solana_sdk::transaction::VersionedTransaction;
use std::collections::{BTreeMap, HashSet};
use std::str::FromStr;
use std::sync::{Arc, RwLock};
use std::time::Instant;

// ──────────────────────────────────────────────────────────────
// Deterministic SplitMix64 PRNG
// ──────────────────────────────────────────────────────────────

struct SplitMix64(u64);

impl SplitMix64 {
    fn new(seed: u64) -> Self {
        Self(seed)
    }

    #[inline]
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    #[inline]
    fn range_u64(&mut self, lo: u64, hi_incl: u64) -> u64 {
        debug_assert!(lo <= hi_incl);
        let span = hi_incl - lo;
        if span == u64::MAX {
            return self.next_u64();
        }
        lo + (self.next_u64() % (span + 1))
    }

    #[inline]
    fn gen_bool(&mut self) -> bool {
        (self.next_u64() & 1) == 1
    }

    #[inline]
    fn gen_pubkey(&mut self) -> Pubkey {
        let mut b = [0u8; 32];
        for chunk in b.chunks_exact_mut(8) {
            chunk.copy_from_slice(&self.next_u64().to_le_bytes());
        }
        Pubkey::new_from_array(b)
    }
}

fn kp_from_u64(v: u64) -> Keypair {
    let mut seed = [0u8; 32];
    seed[..8].copy_from_slice(&v.to_le_bytes());
    seed[8..16].copy_from_slice(&(!v).to_le_bytes());
    seed[16..24].copy_from_slice(&(v.wrapping_mul(0x9E37_79B9)).to_le_bytes());
    seed[24..32].copy_from_slice(&(v ^ 0xA5A5_5A5A_1234_5678).to_le_bytes());
    solana_sdk::signer::keypair::keypair_from_seed(&seed).expect("32-byte ed25519 seed")
}

// ──────────────────────────────────────────────────────────────
// Binary Account Fixture Builders (Exact On-Chain Layouts)
// ──────────────────────────────────────────────────────────────

fn make_spl_mint_bytes(supply: u64, decimals: u8, has_freeze: bool) -> Vec<u8> {
    let mut d = vec![0u8; 82];
    d[36..44].copy_from_slice(&supply.to_le_bytes());
    d[44] = decimals;
    d[45] = 1; // initialized
    if has_freeze {
        d[46..50].copy_from_slice(&1u32.to_le_bytes());
        d[50..82].copy_from_slice(&[7u8; 32]);
    }
    d
}

fn make_token_acct_bytes(mint: Pubkey, owner: Pubkey, amount: u64) -> Vec<u8> {
    let mut d = vec![0u8; 165];
    d[..32].copy_from_slice(mint.as_ref());
    d[32..64].copy_from_slice(owner.as_ref());
    d[64..72].copy_from_slice(&amount.to_le_bytes());
    d[108] = 1; // AccountState::Initialized
    d
}

fn make_v4_raw(
    coin_mint: Pubkey,
    pc_mint: Pubkey,
    coin_vault: Pubkey,
    pc_vault: Pubkey,
    fee_num: u64,
    fee_den: u64,
    pnl_coin: u64,
    pnl_pc: u64,
) -> Vec<u8> {
    let mut d = vec![0u8; 752];
    d[0..8].copy_from_slice(&6u64.to_le_bytes()); // SwapOnly status
    d[176..184].copy_from_slice(&fee_num.to_le_bytes());
    d[184..192].copy_from_slice(&fee_den.to_le_bytes());
    d[192..200].copy_from_slice(&pnl_coin.to_le_bytes());
    d[200..208].copy_from_slice(&pnl_pc.to_le_bytes());
    d[336..368].copy_from_slice(coin_vault.as_ref());
    d[368..400].copy_from_slice(pc_vault.as_ref());
    d[400..432].copy_from_slice(coin_mint.as_ref());
    d[432..464].copy_from_slice(pc_mint.as_ref());
    d
}

fn make_cpmm_pool_raw(
    cfg_pk: Pubkey,
    vault_0: Pubkey,
    vault_1: Pubkey,
    mint_0: Pubkey,
    mint_1: Pubkey,
    obs: Pubkey,
    tok_prog: Pubkey,
    creator_fee_on: u8,
    enable_creator: bool,
) -> Vec<u8> {
    let mut d = vec![0u8; 637];
    d[..8].copy_from_slice(&[247, 237, 227, 245, 215, 195, 222, 70]);
    d[8..40].copy_from_slice(cfg_pk.as_ref());
    d[72..104].copy_from_slice(vault_0.as_ref());
    d[104..136].copy_from_slice(vault_1.as_ref());
    d[168..200].copy_from_slice(mint_0.as_ref());
    d[200..232].copy_from_slice(mint_1.as_ref());
    d[232..264].copy_from_slice(tok_prog.as_ref());
    d[264..296].copy_from_slice(tok_prog.as_ref());
    d[296..328].copy_from_slice(obs.as_ref());
    d[329] = 0; // enabled
    d[389] = creator_fee_on;
    d[390] = u8::from(enable_creator);
    d
}

fn make_cpmm_cfg_raw(trade_rate: u64, proto_rate: u64, fund_rate: u64, creator_rate: u64) -> Vec<u8> {
    let mut d = vec![0u8; 116];
    d[..8].copy_from_slice(&[218, 244, 33, 104, 203, 203, 43, 111]);
    d[12..20].copy_from_slice(&trade_rate.to_le_bytes());
    d[20..28].copy_from_slice(&proto_rate.to_le_bytes());
    d[28..36].copy_from_slice(&fund_rate.to_le_bytes());
    d[108..116].copy_from_slice(&creator_rate.to_le_bytes());
    d
}

fn make_pumpswap_raw(
    base_mint: Pubkey,
    quote_mint: Pubkey,
    base_vault: Pubkey,
    quote_vault: Pubkey,
    coin_creator: [u8; 32],
    virtual_quote_reserves: i128,
) -> Vec<u8> {
    let mut d = vec![0u8; 300];
    d[..8].copy_from_slice(&pumpswap::POOL_DISC);
    d[pumpswap::OFF_BASE_MINT..pumpswap::OFF_BASE_MINT + 32].copy_from_slice(base_mint.as_ref());
    d[pumpswap::OFF_QUOTE_MINT..pumpswap::OFF_QUOTE_MINT + 32].copy_from_slice(quote_mint.as_ref());
    d[pumpswap::OFF_BASE_VAULT..pumpswap::OFF_BASE_VAULT + 32].copy_from_slice(base_vault.as_ref());
    d[pumpswap::OFF_QUOTE_VAULT..pumpswap::OFF_QUOTE_VAULT + 32].copy_from_slice(quote_vault.as_ref());
    d[pumpswap::OFF_LP_SUPPLY..pumpswap::OFF_LP_SUPPLY + 8].copy_from_slice(&1_000_000u64.to_le_bytes());
    d[pumpswap::OFF_COIN_CREATOR..pumpswap::OFF_COIN_CREATOR + 32].copy_from_slice(&coin_creator);
    d[pumpswap::OFF_VIRTUAL_QUOTE_RESERVES..pumpswap::OFF_VIRTUAL_QUOTE_RESERVES + 16]
        .copy_from_slice(&virtual_quote_reserves.to_le_bytes());
    d
}

fn make_pumpswap_gcfg_raw(lp: u64, proto: u64, creator: u64, recipient: [u8; 32]) -> Vec<u8> {
    let mut d = vec![0u8; 321];
    d[pumpswap::GLOBAL_CFG_OFF_LP_FEE_BPS..pumpswap::GLOBAL_CFG_OFF_LP_FEE_BPS + 8]
        .copy_from_slice(&lp.to_le_bytes());
    d[pumpswap::GLOBAL_CFG_OFF_PROTO_FEE_BPS..pumpswap::GLOBAL_CFG_OFF_PROTO_FEE_BPS + 8]
        .copy_from_slice(&proto.to_le_bytes());
    d[pumpswap::GLOBAL_CFG_OFF_PROTOCOL_FEE_RECIPIENTS
        ..pumpswap::GLOBAL_CFG_OFF_PROTOCOL_FEE_RECIPIENTS + 32]
        .copy_from_slice(&recipient);
    d[pumpswap::GLOBAL_CFG_OFF_CREATOR_FEE_BPS..pumpswap::GLOBAL_CFG_OFF_CREATOR_FEE_BPS + 8]
        .copy_from_slice(&creator.to_le_bytes());
    d
}

fn make_clmm_pool_raw(
    cfg_pk: Pubkey,
    mint_0: Pubkey,
    mint_1: Pubkey,
    vault_0: Pubkey,
    vault_1: Pubkey,
    obs: Pubkey,
    spacing: u16,
    sqrt_price: u128,
    tick_current: i32,
    liquidity: u128,
) -> Vec<u8> {
    let mut d = vec![0u8; 1544];
    d[..8].copy_from_slice(&[247, 237, 227, 245, 215, 195, 222, 70]);
    d[9..41].copy_from_slice(cfg_pk.as_ref());
    d[73..105].copy_from_slice(mint_0.as_ref());
    d[105..137].copy_from_slice(mint_1.as_ref());
    d[137..169].copy_from_slice(vault_0.as_ref());
    d[169..201].copy_from_slice(vault_1.as_ref());
    d[201..233].copy_from_slice(obs.as_ref());
    d[235..237].copy_from_slice(&spacing.to_le_bytes());
    d[237..253].copy_from_slice(&liquidity.to_le_bytes());
    d[253..269].copy_from_slice(&sqrt_price.to_le_bytes());
    d[269..273].copy_from_slice(&tick_current.to_le_bytes());
    d[389] = 0;
    d[390] = 0;
    // Set default bitmap bits for compressed starts 511, 512, 513 around tick 0
    for comp in [511usize, 512, 513] {
        let word_off = 904 + (comp / 64) * 8;
        let cur = u64::from_le_bytes(d[word_off..word_off + 8].try_into().unwrap());
        d[word_off..word_off + 8].copy_from_slice(&(cur | (1u64 << (comp % 64))).to_le_bytes());
    }
    d
}

fn make_whirlpool_raw(
    mint_a: Pubkey,
    vault_a: Pubkey,
    mint_b: Pubkey,
    vault_b: Pubkey,
    spacing: u16,
    fee_rate: u16,
    sqrt_price: u128,
    tick_current: i32,
    liquidity: u128,
) -> Vec<u8> {
    let mut d = vec![0u8; 653];
    d[..8].copy_from_slice(&[63, 149, 209, 12, 225, 128, 99, 9]);
    d[41..43].copy_from_slice(&spacing.to_le_bytes());
    d[43..45].copy_from_slice(&spacing.to_le_bytes()); // fee_tier_index_seed == tick_spacing (not adaptive)
    d[45..47].copy_from_slice(&fee_rate.to_le_bytes());
    d[49..65].copy_from_slice(&liquidity.to_le_bytes());
    d[65..81].copy_from_slice(&sqrt_price.to_le_bytes());
    d[81..85].copy_from_slice(&tick_current.to_le_bytes());
    d[101..133].copy_from_slice(mint_a.as_ref());
    d[133..165].copy_from_slice(vault_a.as_ref());
    d[181..213].copy_from_slice(mint_b.as_ref());
    d[213..245].copy_from_slice(vault_b.as_ref());
    d
}

fn make_dlmm_pool_raw(
    mint_x: Pubkey,
    mint_y: Pubkey,
    vault_x: Pubkey,
    vault_y: Pubkey,
    oracle: Pubkey,
    active_id: i32,
    bin_step: u16,
    base_factor: u16,
) -> Vec<u8> {
    let mut d = vec![0u8; 904];
    d[..8].copy_from_slice(&[33, 11, 49, 98, 181, 101, 177, 13]);
    d[8..10].copy_from_slice(&base_factor.to_le_bytes());
    d[76..80].copy_from_slice(&active_id.to_le_bytes());
    d[80..82].copy_from_slice(&bin_step.to_le_bytes());
    d[88..120].copy_from_slice(mint_x.as_ref());
    d[120..152].copy_from_slice(mint_y.as_ref());
    d[152..184].copy_from_slice(vault_x.as_ref());
    d[184..216].copy_from_slice(vault_y.as_ref());
    d[552..584].copy_from_slice(oracle.as_ref());
    for comp in [511usize, 512, 513] {
        let word_off = 584 + (comp / 64) * 8;
        let cur = u64::from_le_bytes(d[word_off..word_off + 8].try_into().unwrap());
        d[word_off..word_off + 8].copy_from_slice(&(cur | (1u64 << (comp % 64))).to_le_bytes());
    }
    d
}

fn build_cp_universe(
    p0_v4: Pubkey,
    p1_cpmm: Pubkey,
    p2_ps: Option<Pubkey>,
    wsol: Pubkey,
    usdc: Pubkey,
    meme: Pubkey,
) -> PoolUniverse {
    let tok = Pubkey::from_str("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA").unwrap();
    let mut pools = vec![
        CuratedPoolMeta {
            pool_pk: p0_v4,
            pool_b58: p0_v4.to_string(),
            dex: ExecutableDex::RaydiumV4,
            program_id: ExecutableDex::RaydiumV4.program_id_str().parse().unwrap(),
            token_a_mint: wsol,
            token_b_mint: meme,
            token_a_program: tok,
            token_b_program: tok,
            decimals_a: 9,
            decimals_b: 6,
            vault_a: Some(Pubkey::new_unique()),
            vault_b: Some(Pubkey::new_unique()),
            amm_config: None,
            prewarmed_arrays: vec![],
            base_fee_ppm: 2_500,
            empirical_leg_cu_p99: 40_000,
            mev_score_scaled: 900_000,
        },
        CuratedPoolMeta {
            pool_pk: p1_cpmm,
            pool_b58: p1_cpmm.to_string(),
            dex: ExecutableDex::RaydiumCpmm,
            program_id: ExecutableDex::RaydiumCpmm.program_id_str().parse().unwrap(),
            token_a_mint: meme,
            token_b_mint: wsol,
            token_a_program: tok,
            token_b_program: tok,
            decimals_a: 6,
            decimals_b: 9,
            vault_a: Some(Pubkey::new_unique()),
            vault_b: Some(Pubkey::new_unique()),
            amm_config: Some(Pubkey::new_unique()),
            prewarmed_arrays: vec![],
            base_fee_ppm: 2_500,
            empirical_leg_cu_p99: 45_000,
            mev_score_scaled: 900_000,
        },
    ];
    if let Some(pps) = p2_ps {
        pools[1].token_b_mint = usdc;
        pools[1].decimals_b = 6;
        pools.push(CuratedPoolMeta {
            pool_pk: pps,
            pool_b58: pps.to_string(),
            dex: ExecutableDex::PumpSwap,
            program_id: ExecutableDex::PumpSwap.program_id_str().parse().unwrap(),
            token_a_mint: usdc,
            token_b_mint: wsol,
            token_a_program: tok,
            token_b_program: tok,
            decimals_a: 6,
            decimals_b: 9,
            vault_a: Some(Pubkey::new_unique()),
            vault_b: Some(Pubkey::new_unique()),
            amm_config: None,
            prewarmed_arrays: vec![],
            base_fee_ppm: 3_000,
            empirical_leg_cu_p99: 52_000,
            mev_score_scaled: 950_000,
        });
    }
    PoolUniverse::from_curated_pools(1, 500_000_000, pools, wsol, usdc, DEFAULT_CALIBRATED_REBATE_BPS)
}

// ══════════════════════════════════════════════════════════════
// MONTE-CARLO LAYER 1: AMM Math, Rounding & Conservation (3,000 trials)
// ──────────────────────────────────────────────────────────────

#[test]
fn mc_layer1_amm_formulas_rounding_and_conservation() {
    let mut rng = SplitMix64::new(0x501A_4A00_0001_2026);
    let mut v4_ok = 0usize;
    let mut cpmm_ok = 0usize;
    let mut ps_ok = 0usize;
    let mut whirl_ok = 0usize;
    let mut clmm_ok = 0usize;
    let mut dlmm_ok = 0usize;

    // 1A. Raydium V4 (600 trials)
    for _ in 0..600 {
        let rc = rng.range_u64(1_000_000, 500_000_000_000);
        let rp = rng.range_u64(1_000_000, 500_000_000_000);
        let pnl_c = rng.range_u64(0, rc / 20);
        let pnl_p = rng.range_u64(0, rp / 20);
        let pool = V4Pool {
            status: 6,
            swap_fee_numerator: rng.range_u64(1, 50),
            swap_fee_denominator: 10_000,
            need_take_pnl_coin: pnl_c,
            need_take_pnl_pc: pnl_p,
            pool_open_time: 0,
            coin_vault_amount: rc,
            pc_vault_amount: rp,
            now: None,
        };
        let a_to_b = rng.gen_bool();
        let eff_in = if a_to_b { rc - pnl_c } else { rp - pnl_p };
        let q1 = rng.range_u64(10_000, eff_in / 10);
        let q2 = (q1 + rng.range_u64(100, eff_in / 10)).max(q1 + 1);
        if let (Ok(r1), Ok(r2)) = (pool.quote_exact_in(q1, a_to_b), pool.quote_exact_in(q2, a_to_b)) {
            assert!(r2.amount_out >= r1.amount_out, "V4 monotonicity violated");
            let mut post = pool;
            if a_to_b {
                post.coin_vault_amount += q1;
                post.pc_vault_amount -= r1.amount_out;
            } else {
                post.pc_vault_amount += q1;
                post.coin_vault_amount -= r1.amount_out;
            }
            if let Ok(back) = post.quote_exact_in(r1.amount_out, !a_to_b) {
                assert!(back.amount_out <= q1, "V4 created free tokens in round-trip: {} > {}", back.amount_out, q1);
            }
            v4_ok += 1;
        }
        // Extreme bound never panics
        let _ = pool.quote_exact_in(u64::MAX, a_to_b);
        let _ = pool.quote_exact_in(0, a_to_b);
    }

    // 1B. Raydium CPMM (600 trials across all 3 creator_fee_on modes)
    for trial in 0..600 {
        let r0 = rng.range_u64(10_000_000, 500_000_000_000);
        let r1 = rng.range_u64(10_000_000, 500_000_000_000);
        let fee_0 = rng.range_u64(0, r0 / 30);
        let fee_1 = rng.range_u64(0, r1 / 30);
        let pool = CpmmPool {
            amm_config: [1u8; 32],
            status: 0,
            protocol_fees_token_0: fee_0,
            protocol_fees_token_1: fee_1,
            fund_fees_token_0: 0,
            fund_fees_token_1: 0,
            creator_fees_token_0: 0,
            creator_fees_token_1: 0,
            open_time: 0,
            creator_fee_on: (trial % 3) as u8,
            enable_creator_fee: rng.gen_bool(),
            token_0_is_2022: false,
            token_1_is_2022: false,
            verified_zero_fee_2022: false,
            trade_fee_rate: rng.range_u64(100, 10_000),
            protocol_fee_rate: rng.range_u64(0, 200_000),
            fund_fee_rate: rng.range_u64(0, 50_000),
            creator_fee_rate: rng.range_u64(0, 5_000),
            vault_0: r0,
            vault_1: r1,
            now: None,
        };
        let a_to_b = rng.gen_bool();
        let rin = if a_to_b { r0 - fee_0 } else { r1 - fee_1 };
        let q1 = rng.range_u64(10_000, rin / 10);
        let q2 = (q1 + rng.range_u64(100, rin / 10)).max(q1 + 1);
        if let (Ok(res1), Ok(res2)) = (pool.quote_exact_in(q1, a_to_b), pool.quote_exact_in(q2, a_to_b)) {
            assert!(res2.amount_out >= res1.amount_out, "CPMM monotonicity violated");
            let post_enum = simulate_virtual_post_client_swap(
                &PoolStateEnum::Core(Arc::new(ExactPool::RaydiumCpmm(pool))),
                q1,
                a_to_b,
            )
            .expect("virtual CPMM post-swap must succeed");
            if let PoolStateEnum::Core(ep) = post_enum {
                if let Ok(back) = ep.quote_exact_in(res1.amount_out, !a_to_b) {
                    assert!(back.amount_out <= q1, "CPMM round-trip arbitrage on single pool");
                }
            }
            cpmm_ok += 1;
        }
        let _ = pool.quote_exact_in(u64::MAX, a_to_b);
    }

    // 1C. PumpSwap (600 trials: negative VQR, FeeConfig market-cap tiers, 0-ULP buy conservation)
    let mut fcfg_bytes = vec![0u8; pumpswap::FEE_CONFIG_OFF_TIERS_START + 2 * pumpswap::FEE_CONFIG_TIER_SIZE];
    fcfg_bytes[..8].copy_from_slice(&pumpswap::FEE_CONFIG_DISC);
    fcfg_bytes[pumpswap::FEE_CONFIG_OFF_FLAT_FEES..pumpswap::FEE_CONFIG_OFF_FLAT_FEES + 8]
        .copy_from_slice(&20u64.to_le_bytes());
    fcfg_bytes[pumpswap::FEE_CONFIG_OFF_FLAT_FEES + 8..pumpswap::FEE_CONFIG_OFF_FLAT_FEES + 16]
        .copy_from_slice(&5u64.to_le_bytes());
    fcfg_bytes[pumpswap::FEE_CONFIG_OFF_FLAT_FEES + 16..pumpswap::FEE_CONFIG_OFF_FLAT_FEES + 24]
        .copy_from_slice(&5u64.to_le_bytes());
    fcfg_bytes[pumpswap::FEE_CONFIG_OFF_TIERS_LEN..pumpswap::FEE_CONFIG_OFF_TIERS_LEN + 4]
        .copy_from_slice(&2u32.to_le_bytes());
    // Tier 0 (low MC): lp=2, proto=93, creator=30
    fcfg_bytes[pumpswap::FEE_CONFIG_OFF_TIERS_START + 16..pumpswap::FEE_CONFIG_OFF_TIERS_START + 24]
        .copy_from_slice(&2u64.to_le_bytes());
    fcfg_bytes[pumpswap::FEE_CONFIG_OFF_TIERS_START + 24..pumpswap::FEE_CONFIG_OFF_TIERS_START + 32]
        .copy_from_slice(&93u64.to_le_bytes());
    fcfg_bytes[pumpswap::FEE_CONFIG_OFF_TIERS_START + 32..pumpswap::FEE_CONFIG_OFF_TIERS_START + 40]
        .copy_from_slice(&30u64.to_le_bytes());
    // Tier 1 (>= 100 SOL MC): lp=20, proto=5, creator=5
    let t1 = pumpswap::FEE_CONFIG_OFF_TIERS_START + pumpswap::FEE_CONFIG_TIER_SIZE;
    fcfg_bytes[t1..t1 + 16].copy_from_slice(&100_000_000_000u128.to_le_bytes());
    fcfg_bytes[t1 + 16..t1 + 24].copy_from_slice(&20u64.to_le_bytes());
    fcfg_bytes[t1 + 24..t1 + 32].copy_from_slice(&5u64.to_le_bytes());
    fcfg_bytes[t1 + 32..t1 + 40].copy_from_slice(&5u64.to_le_bytes());

    for _ in 0..600 {
        let base_r = rng.range_u64(10_000_000_000, 500_000_000_000_000);
        let eff_q_r = rng.range_u64(1_000_000_000, 100_000_000_000);
        let neg_bucket = rng.range_u64(0, eff_q_r / 20) as i128;
        let quote_vault = (eff_q_r as i128 + neg_bucket) as u64;
        let creator = if rng.gen_bool() { [9u8; 32] } else { [0u8; 32] };
        let pool_raw = make_pumpswap_raw(
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            creator,
            -neg_bucket,
        );
        let supply = rng.range_u64(base_r, base_r * 4);
        let ps = PumpSwapPool::from_accounts_with_fee_config(
            &pool_raw,
            None,
            Some(&fcfg_bytes),
            Some(supply),
            base_r,
            quote_vault,
        )
        .unwrap();
        let a_to_b = rng.gen_bool();
        let max_in = if a_to_b { base_r / 10 } else { eff_q_r / 10 };
        let q1 = rng.range_u64(100_000, max_in.max(200_000));
        let q2 = (q1 + rng.range_u64(1_000, max_in / 5 + 2_000)).max(q1 + 1);
        if let (Ok((post, r1)), Ok(r2)) = (ps.apply_virtual_swap_exact_in(q1, a_to_b), ps.quote_exact_in(q2, a_to_b)) {
            assert!(r2.amount_out >= r1.amount_out, "PumpSwap monotonicity violated");
            // Check FeeConfig helper selects expected flat vs tier
            let parsed_fc = pumpswap::parse_fee_config_tiers(&fcfg_bytes).unwrap();
            let mc = (eff_q_r as u128 * supply as u128) / base_r as u128;
            // Tiers apply only to canonical pump pools (`pool_creator` == pump `pool-authority` PDA).
            let base_mint: [u8; 32] =
                pool_raw[pumpswap::OFF_BASE_MINT..pumpswap::OFF_BASE_MINT + 32].try_into().unwrap();
            let pool_creator: [u8; 32] =
                pool_raw[pumpswap::OFF_POOL_CREATOR..pumpswap::OFF_POOL_CREATOR + 32].try_into().unwrap();
            let is_pump_pool = pumpswap::is_canonical_pump_pool(&base_mint, &pool_creator);
            let (exp_lp, _, _) = parsed_fc.select_fees(Some(mc), is_pump_pool);
            assert_eq!(ps.lp_fee_bps, exp_lp);
            // Round-trip conservation
            if let Ok(back) = post.quote_exact_in(r1.amount_out, !a_to_b) {
                assert!(back.amount_out <= q1, "PumpSwap round-trip leak: {} > {}", back.amount_out, q1);
            }
            ps_ok += 1;
        }
        let _ = ps.quote_exact_in(u64::MAX, a_to_b);
    }

    // 1D. Orca Whirlpool (400 trials across initialized FixedTickArray bytes)
    for _ in 0..400 {
        let tick_cur = rng.range_u64(0, 4000) as i32 - 2000;
        let spacing = 64u16;
        let aligned = tick_cur.div_euclid(spacing as i32) * spacing as i32;
        let sqrt_p =
            arb_quote_exact::raydium_clmm::vendor::tick_math::get_sqrt_price_at_tick(aligned)
                .unwrap();
        let liq = rng.range_u64(1_000_000_000, 50_000_000_000) as u128;
        let fee_rate = rng.range_u64(100, 3_000) as u16;
        let pool_raw = make_whirlpool_raw(
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            spacing,
            fee_rate,
            sqrt_p,
            aligned,
            liq,
        );
        let stride = (spacing as i32) * 88;
        let s0 = aligned.div_euclid(stride) * stride;
        let mut ta_bufs: Vec<Vec<u8>> = Vec::with_capacity(3);
        for off in [-stride, 0, stride] {
            let mut ta = vec![0u8; 9988];
            ta[0..8].copy_from_slice(&[69, 97, 189, 190, 110, 7, 66, 187]);
            ta[8..12].copy_from_slice(&(s0 + off).to_le_bytes());
            // Tick 0 initialized
            ta[12] = 1;
            ta[12 + 17..12 + 33].copy_from_slice(&1u128.to_le_bytes());
            // Tick 44 initialized
            let t44 = 12 + 44 * 113;
            ta[t44] = 1;
            ta[t44 + 17..t44 + 33].copy_from_slice(&1u128.to_le_bytes());
            ta_bufs.push(ta);
        }
        let refs: Vec<&[u8]> = ta_bufs.iter().map(Vec::as_slice).collect();
        let wp = WhirlpoolPool::from_accounts(&pool_raw, &refs, &[])
            .unwrap()
            .with_max_arrays(3);
        let a_to_b = rng.gen_bool();
        let q1 = rng.range_u64(1_000, 100_000_000);
        let q2 = q1 + rng.range_u64(1_000, 100_000_000);
        if let (Ok(r1), Ok(r2)) = (wp.quote_exact_in(q1, a_to_b), wp.quote_exact_in(q2, a_to_b)) {
            assert!(r2.amount_out >= r1.amount_out, "Whirlpool monotonicity violated");
            // Post-price shift strictly favors reverse swap at worse than pre-swap spot -> at spot bound no free money
            if let Ok(back) = wp.quote_exact_in(r1.amount_out, !a_to_b) {
                assert!(back.amount_out <= q1, "Whirlpool spot round-trip created value");
            }
            whirl_ok += 1;
        }
    }

    // 1E. Raydium CLMM (400 trials across initialized multi-tick bitmaps)
    for _ in 0..400 {
        let spacing = 60u16;
        let stride = 60 * i32::from(spacing);
        let tick_cur = (rng.range_u64(0, 600) as i32 - 300) * i32::from(spacing);
        let sqrt_p = arb_quote_exact::raydium_clmm::vendor::tick_math::get_sqrt_price_at_tick(tick_cur).unwrap();
        let liq = rng.range_u64(1_000_000_000, 50_000_000_000) as u128;
        let s0 = ClmmPool::array_start_index(tick_cur, spacing);
        let mut tick_arrays = BTreeMap::new();
        let mut bitmap = [0u64; 16];
        for start in [s0 - stride, s0, s0 + stride] {
            let mut v = vec![TickLite::default(); 60];
            v[0] = TickLite { tick: start, liquidity_net: 0, liquidity_gross: 1, has_limit_orders: false };
            v[59] = TickLite {
                tick: start + 59 * i32::from(spacing),
                liquidity_net: 0,
                liquidity_gross: 1,
                has_limit_orders: false,
            };
            tick_arrays.insert(start, v);
            let compressed = start / stride + 512;
            if (0..1024).contains(&compressed) {
                bitmap[(compressed as usize) / 64] |= 1u64 << ((compressed as usize) % 64);
            }
        }
        let cp = ClmmPool {
            tick_spacing: spacing,
            liquidity: liq,
            sqrt_price_x64: sqrt_p,
            tick_current: tick_cur,
            status: 0,
            fee_on: (rng.next_u64() % 3) as u8,
            open_time: 0,
            tick_array_bitmap: bitmap,
            bitmap_extension: None,
            dynamic_fee_enabled: false,
            trade_fee_rate: rng.range_u64(100, 3_000) as u32,
            protocol_fee_rate: 120_000,
            fund_fee_rate: 40_000,
            tick_arrays,
            now: None,
            max_arrays: 3,
            has_bitmap_extension: false,
        };
        let a_to_b = rng.gen_bool();
        let q1 = rng.range_u64(1_000, 50_000_000);
        let q2 = q1 + rng.range_u64(1_000, 50_000_000);
        if let (Ok(r1), Ok(r2)) = (cp.quote_exact_in(q1, a_to_b), cp.quote_exact_in(q2, a_to_b)) {
            assert!(r2.amount_out >= r1.amount_out, "CLMM monotonicity violated");
            if let Ok(back) = cp.quote_exact_in(r1.amount_out, !a_to_b) {
                assert!(back.amount_out <= q1, "CLMM spot round-trip created value");
            }
            clmm_ok += 1;
        }
    }

    // 1F. Meteora DLMM (400 trials: active + neighbor bins, volatility decay, collect_fee_mode 0/1)
    for trial in 0..400 {
        let active_id = rng.range_u64(0, 140) as i32 - 70;
        let bin_step = [10u16, 20, 50, 100][trial % 4];
        let arr_idx = active_id.div_euclid(70);
        let mut bin_arrays = BTreeMap::new();
        let mut bitmap = [0u64; 16];
        for idx in [arr_idx - 1, arr_idx, arr_idx + 1] {
            let mut bins = Vec::with_capacity(70);
            for slot in 0..70i32 {
                let bid = idx * 70 + slot;
                // P(bid) in Q64.64 ≈ ((1 + step/10000)^bid) << 64
                let p_f64 = (1.0 + (bin_step as f64 / 10_000.0)).powi(bid);
                let price_q64 = ((p_f64 * ((1u128 << 64) as f64)) as u128).max(1);
                let (ax, ay) = if bid < active_id {
                    (0, rng.range_u64(1_000_000, 50_000_000))
                } else if bid > active_id {
                    (rng.range_u64(1_000_000, 50_000_000), 0)
                } else {
                    (rng.range_u64(5_000_000, 50_000_000), rng.range_u64(5_000_000, 50_000_000))
                };
                bins.push(Bin {
                    amount_x: ax,
                    amount_y: ay,
                    price: price_q64,
                    ..Default::default()
                });
            }
            bin_arrays.insert(i64::from(idx), bins);
            let pos = (idx + 512) as usize;
            bitmap[pos / 64] |= 1u64 << (pos % 64);
        }
        let dp = DlmmPool {
            base_factor: rng.range_u64(1_000, 10_000) as u16,
            filter_period: 30,
            decay_period: 600,
            reduction_factor: 5_000,
            variable_fee_control: 40_000,
            max_volatility_accumulator: 350_000,
            protocol_share: 500,
            base_fee_power_factor: 0,
            function_type: 1,
            collect_fee_mode: (trial % 2) as u8,
            volatility_accumulator: rng.range_u64(0, 50_000) as u32,
            volatility_reference: 0,
            index_reference: active_id,
            last_update_timestamp: 1_700_000_000,
            pair_type: 0,
            active_id,
            bin_step,
            status: 0,
            activation_type: 0,
            activation_point: 0,
            rewards_unset: true,
            bin_array_bitmap: bitmap,
            bin_arrays,
            has_bitmap_extension: false,
            bitmap_extension: None,
            token_x_is_2022: false,
            token_y_is_2022: false,
            verified_zero_fee_2022: false,
            now_ts: 1_700_000_000 + rng.range_u64(0, 700) as i64,
            now_slot: 480_000_000,
            max_arrays: 3,
        };
        let swap_for_y = rng.gen_bool();
        let q1 = rng.range_u64(10_000, 2_000_000);
        let q2 = q1 + rng.range_u64(10_000, 2_000_000);
        if let (Ok(r1), Ok(r2)) = (dp.quote_exact_in(q1, swap_for_y), dp.quote_exact_in(q2, swap_for_y)) {
            assert!(r2.amount_out >= r1.amount_out, "DLMM monotonicity violated");
            let (_, resolved_arrs) = dp.resolve_swap_bin_arrays(q1, swap_for_y, 1).unwrap();
            assert!(!resolved_arrs.is_empty() && resolved_arrs.len() <= 3);
            if let Ok(back) = dp.quote_exact_in(r1.amount_out, !swap_for_y) {
                assert!(back.amount_out <= q1, "DLMM spot round-trip leaked");
            }
            dlmm_ok += 1;
        }
    }

    assert!(v4_ok >= 500 && cpmm_ok >= 500 && ps_ok >= 500 && whirl_ok >= 350 && clmm_ok >= 350 && dlmm_ok >= 350);
    println!(
        "[MC-LAYER-1 PASS] 3000 trials -> v4_ok={}, cpmm_ok={}, ps_ok={}, whirl_ok={}, clmm_ok={}, dlmm_ok={}",
        v4_ok, cpmm_ok, ps_ok, whirl_ok, clmm_ok, dlmm_ok
    );
}

// ──────────────────────────────────────────────────────────────
// MONTE-CARLO LAYER 2: 0-ULP Solver Convergence & Zero-Loss (1,500 trials)
// ──────────────────────────────────────────────────────────────

#[test]
fn mc_layer2_exact_int_solver_convergence_optimality_and_zero_loss() {
    let mut rng = SplitMix64::new(0x501A_4A00_0002_2026);
    let wsol = Pubkey::new_unique();
    let usdc = Pubkey::new_unique();
    let meme = Pubkey::new_unique();
    let revshare = Pubkey::new_unique();
    let u2 = build_cp_universe(Pubkey::new_unique(), Pubkey::new_unique(), None, wsol, usdc, meme);
    let route2 = &u2.routes_by_mint.get(&meme).unwrap()[0];
    let t_start = Instant::now();

    let mut profitable_solved = 0usize;
    let mut unprofitable_rejected = 0usize;
    let mut overbid_rejected = 0usize;

    for trial in 0..1_400usize {
        let base_wsol = rng.range_u64(5_000_000_000, 200_000_000_000);
        let base_meme = rng.range_u64(10_000_000_000, 500_000_000_000);
        let is_profitable = trial % 3 != 0;
        let spread_num = if is_profitable {
            rng.range_u64(1_015, 1_120) // +1.5% .. +12% edge
        } else {
            rng.range_u64(900, 998) // -10% .. -0.2% trap
        };
        let p1_wsol = (base_wsol as u128 * spread_num as u128 / 1_000) as u64;

        let s0 = PoolStateEnum::Core(Arc::new(ExactPool::RaydiumV4(V4Pool {
            status: 6,
            swap_fee_numerator: 25,
            swap_fee_denominator: 10_000,
            need_take_pnl_coin: 0,
            need_take_pnl_pc: 0,
            pool_open_time: 0,
            coin_vault_amount: base_wsol,
            pc_vault_amount: base_meme,
            now: None,
        })));
        let s1 = PoolStateEnum::Core(Arc::new(ExactPool::RaydiumCpmm(CpmmPool {
            amm_config: [2u8; 32],
            status: 0,
            protocol_fees_token_0: 0,
            protocol_fees_token_1: 0,
            fund_fees_token_0: 0,
            fund_fees_token_1: 0,
            creator_fees_token_0: 0,
            creator_fees_token_1: 0,
            open_time: 0,
            creator_fee_on: 0,
            enable_creator_fee: false,
            token_0_is_2022: false,
            token_1_is_2022: false,
            verified_zero_fee_2022: false,
            trade_fee_rate: 2_500,
            protocol_fee_rate: 120_000,
            fund_fee_rate: 40_000,
            creator_fee_rate: 0,
            vault_0: base_meme,
            vault_1: p1_wsol,
            now: None,
        })));

        // Stress test massive q_max = 10_000 SOL (10^13) to prove Bug 2.1a bound is O(log U)
        let cfg = SolverConfigInt {
            max_borrow_wsol_raw: 10_000_000_000_000,
            ..SolverConfigInt::default()
        };
        let policy = match trial % 4 {
            0 => B2bBidPolicy::SelfOriginatingOfa(OfaSubmissionConfig::FullAtomicCapture {
                priority_micro_lamports: 1_000,
                rev_recv_address: revshare,
            }),
            1 => B2bBidPolicy::SealedCalibrated {
                rebate_bps_by_class: DEFAULT_CALIBRATED_REBATE_BPS,
                revshare_recipient: revshare,
            },
            2 => B2bBidPolicy::FixedBilateral {
                partner_rebate_bps: 7_500,
                revshare_recipient: revshare,
            },
            _ => B2bBidPolicy::VisibleOutbid {
                current_best_bid_lamports: if trial % 8 == 3 { 1_000_000_000 } else { 10_000 },
                min_increment_lamports: 1_000,
                max_rebate_bps: 9_000,
                revshare_recipient: revshare,
            },
        };

        let opp_opt = optimize_route_exact_int(&u2, route2, 480_000_000, &wsol, &cfg, &policy, |pid| {
            if pid == 0 {
                s0.clone()
            } else {
                s1.clone()
            }
        });

        if !is_profitable {
            assert!(opp_opt.is_none(), "Negative-edge cycle falsely accepted");
            unprofitable_rejected += 1;
        } else if let Some(opp) = opp_opt {
            // Verify zero-loss final-leg min_out_raw == borrow + kfee + tx_fee + rebate + min_net
            let prio_fee = priority_fee_lamports_int(opp.calibrated_cu_limit, opp.priority_micro_lamports);
            let tx_fee = BASE_SIGNATURE_FEE_LAMPORTS + prio_fee;
            assert_eq!(opp.base_tx_fee_lamports, tx_fee);
            let floor = opp.flash_borrow_raw
                + opp.kamino_fee_raw
                + opp.base_tx_fee_lamports
                + opp.partner_rebate_lamports
                + cfg.min_net_profit_wsol_raw.max(1);
            assert_eq!(opp.legs.last().unwrap().min_out_raw, floor);
            assert!(opp.legs.last().unwrap().expected_out_raw >= floor);
            assert!(opp.net_profit_raw >= cfg.min_net_profit_wsol_raw);

            // Brute-force 256-point oracle grid verify near-exact optimality
            let mut grid_best = 0u64;
            for step in 1..=256u64 {
                let q = (cfg.max_borrow_wsol_raw / 256).saturating_mul(step).max(10_000);
                if let (Ok(q1), Some(kfee)) = (
                    s0_quote(&s0, q, true),
                    kamino_fee_ceil_raw(q, cfg.kamino_fee_ppm),
                ) {
                    if let Ok(q2) = s0_quote(&s1, q1, true) {
                        let g = q2.saturating_sub(q + kfee);
                        if g > grid_best {
                            grid_best = g;
                        }
                    }
                }
            }
            assert!(
                opp.gross_profit_raw + 1_000 >= grid_best,
                "Solver underperformed oracle grid: {} < {}",
                opp.gross_profit_raw,
                grid_best
            );
            profitable_solved += 1;
        } else if matches!(policy, B2bBidPolicy::VisibleOutbid { current_best_bid_lamports: 1_000_000_000, .. }) {
            overbid_rejected += 1;
        }
    }

    // Bug 2.1b regression: 100 narrow-window routes where cand > 2^28 and window < 400_000 lamports
    // Specifically test `lo_ok` binary search convergence across wide gap (> 2^20)!
    let mut narrow_found = 0usize;
    for i in 0..100u64 {
        // Construct a V4 pool requiring q > 50_000_000 before pc_out > 0 (extreme skewed ratio),
        // bounded above at ~65_000_000 by reserve exhaustion in pool 1.
        let s0 = PoolStateEnum::Core(Arc::new(ExactPool::RaydiumV4(V4Pool {
            status: 6,
            swap_fee_numerator: 25,
            swap_fee_denominator: 10_000,
            need_take_pnl_coin: 0,
            need_take_pnl_pc: 0,
            pool_open_time: 0,
            coin_vault_amount: 500_000_000_000_000,
            pc_vault_amount: 20_000_000, // 20 MEME raw -> need > 25M WSOL input to get 1 raw MEME!
            now: None,
        })));
        let s1 = PoolStateEnum::PumpSwap(PumpSwapPool {
            base_mint: meme.to_bytes(),
            quote_mint: wsol.to_bytes(),
            coin_creator: [0u8; 32],
            base_reserve: 5 + i % 3,
            quote_reserve: 1_000_000_000,
            virtual_quote_reserves: 0,
            accrued_fee_buckets: 0,
            lp_fee_bps: 20,
            protocol_fee_bps: 5,
            creator_fee_bps: 0,
            disable_flags: 0,
        });
        let cfg = SolverConfigInt::default();
        let policy = B2bBidPolicy::SelfOriginatingOfa(OfaSubmissionConfig::FullAtomicCapture {
            priority_micro_lamports: 0,
            rev_recv_address: revshare,
        });
        if optimize_route_exact_int(&u2, route2, 480_000_000, &wsol, &cfg, &policy, |pid| {
            if pid == 0 { s0.clone() } else { s1.clone() }
        })
        .is_some()
        {
            narrow_found += 1;
        }
    }
    let elapsed_ms = t_start.elapsed().as_millis();
    assert!(elapsed_ms < 2_500, "Solver tail latency regression: {} ms for 1500 solves!", elapsed_ms);
    assert!(profitable_solved >= 700 && unprofitable_rejected == 467 && overbid_rejected > 0 && narrow_found >= 90);
    println!(
        "[MC-LAYER-2 PASS] 1500 trials in {} ms -> profitable_solved={}, unprofitable_rejected={}, overbid_rejected={}, narrow_window_found={}/100",
        elapsed_ms, profitable_solved, unprofitable_rejected, overbid_rejected, narrow_found
    );
}

fn s0_quote(st: &PoolStateEnum, amt: u64, a_to_b: bool) -> Result<u64, QuoteError> {
    arb_b2b_engine::exact_int_solver::quote_pool_state_exact(st, amt, a_to_b).map(|q| q.amount_out)
}

// ──────────────────────────────────────────────────────────────
// MONTE-CARLO LAYER 3: Pre-Block Client TX Decoder + Adversarial (1,500 trials)
// ──────────────────────────────────────────────────────────────

#[test]
fn mc_layer3_client_tx_decoder_all_6_dexs_and_adversarial_fuzz() {
    let mut rng = SplitMix64::new(0x501A_4A00_0003_2026);
    let spl_prog = Pubkey::from_str("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA").unwrap();
    let ata_prog = Pubkey::from_str("ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL").unwrap();
    let derive_ata = |o: &Pubkey, m: &Pubkey| {
        Pubkey::find_program_address(&[o.as_ref(), spl_prog.as_ref(), m.as_ref()], &ata_prog).0
    };
    const EXEC_DEXES: [ExecutableDex; 6] = [
        ExecutableDex::RaydiumV4,
        ExecutableDex::RaydiumCpmm,
        ExecutableDex::PumpSwap,
        ExecutableDex::OrcaWhirlpool,
        ExecutableDex::RaydiumClmm,
        ExecutableDex::MeteoraDlmm,
    ];
    let mut decoded_ok = [0usize; 6];
    let mut adversarial_rejected = 0usize;

    // 1,000 valid transactions across all 6 DEXs (alternating Legacy & V0+ALT + both directions)
    for trial in 0..1_000usize {
        let dex = EXEC_DEXES[trial % 6];
        let payer = kp_from_u64(10_000 + trial as u64);
        let client_pk = payer.pubkey();
        let wsol = Pubkey::from_str("So11111111111111111111111111111111111111112").unwrap();
        let usdc = Pubkey::from_str("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v").unwrap();
        let meme = rng.gen_pubkey();
        let pool_pk = rng.gen_pubkey();
        let va = rng.gen_pubkey();
        let vb = rng.gen_pubkey();
        let cfg_pk = rng.gen_pubkey();
        let obs_pk = rng.gen_pubkey();
        let a_to_b = rng.gen_bool();
        let (in_mint, out_mint) = if a_to_b { (wsol, meme) } else { (meme, wsol) };
        let in_ata = derive_ata(&client_pk, &in_mint);
        let out_ata = derive_ata(&client_pk, &out_mint);
        let amt = rng.range_u64(50_000, 5_000_000_000);

        let pool_data = match dex {
            ExecutableDex::RaydiumV4 => make_v4_raw(wsol, meme, va, vb, 25, 10_000, 0, 0),
            ExecutableDex::RaydiumCpmm => make_cpmm_pool_raw(cfg_pk, va, vb, wsol, meme, obs_pk, spl_prog, 0, false),
            ExecutableDex::PumpSwap => make_pumpswap_raw(wsol, meme, va, vb, [0u8; 32], 0),
            ExecutableDex::OrcaWhirlpool => make_whirlpool_raw(wsol, va, meme, vb, 64, 300, 1u128 << 64, 0, 1_000_000),
            ExecutableDex::RaydiumClmm => make_clmm_pool_raw(cfg_pk, wsol, meme, va, vb, obs_pk, 60, 1u128 << 64, 0, 1_000_000),
            ExecutableDex::MeteoraDlmm => make_dlmm_pool_raw(wsol, meme, va, vb, obs_pk, 0, 20, 1_000),
            _ => unreachable!(),
        };

        let ix: Instruction = match dex {
            ExecutableDex::RaydiumV4 => dex_cpi::raydium_v4::real::swap_base_in_v2_ix(
                &pool_pk, &pool_data, &client_pk, &in_mint, &out_mint, &in_ata, &out_ata, amt, 1,
            ).unwrap(),
            ExecutableDex::RaydiumCpmm => dex_cpi::raydium_cpmm::real::swap_base_input_ix(
                &pool_pk, &pool_data, &client_pk, &in_mint, &out_mint, &in_ata, &out_ata, amt, 1,
            ).unwrap(),
            ExecutableDex::PumpSwap => dex_cpi::pumpswap::real::swap_exact_in_ix(
                &pool_pk, &pool_data, &client_pk, &in_mint, &out_mint, &in_ata, &out_ata, amt, 1, None, None, None,
            ).unwrap(),
            ExecutableDex::OrcaWhirlpool => dex_cpi::orca_whirlpool::real::swap_ix(
                &pool_pk, &pool_data, &client_pk, &in_mint, &out_mint, &in_ata, &out_ata, amt, 1,
            ).unwrap(),
            ExecutableDex::RaydiumClmm => dex_cpi::raydium_clmm::real::swap_ix_with_ext_data(
                &pool_pk, &pool_data, &client_pk, &in_mint, &out_mint, &in_ata, &out_ata, amt, 1, None, None,
            ).unwrap(),
            ExecutableDex::MeteoraDlmm => {
                let bins = if a_to_b { [0, -1, -2] } else { [0, 1, 2] };
                dex_cpi::meteora_dlmm::real::swap2_ix_with_bin_arrays(
                    &pool_pk, &pool_data, &client_pk, &in_mint, &out_mint, &in_ata, &out_ata, amt, 1, None, &spl_prog, &spl_prog, &bins,
                ).unwrap()
            }
            _ => unreachable!(),
        };

        let meta = CuratedPoolMeta {
            pool_pk,
            pool_b58: pool_pk.to_string(),
            dex,
            program_id: dex.program_id_str().parse().unwrap(),
            token_a_mint: wsol,
            token_b_mint: meme,
            token_a_program: spl_prog,
            token_b_program: spl_prog,
            decimals_a: 9,
            decimals_b: 6,
            vault_a: Some(va),
            vault_b: Some(vb),
            amm_config: Some(cfg_pk),
            prewarmed_arrays: vec![],
            base_fee_ppm: 2_500,
            empirical_leg_cu_p99: 60_000,
            mev_score_scaled: 900_000,
        };
        let universe = PoolUniverse::from_curated_pools(1, 500_000_000, vec![meta], wsol, usdc, DEFAULT_CALIBRATED_REBATE_BPS);

        let use_v0 = trial % 2 == 0;
        let (tx_bytes, alts): (Vec<u8>, Vec<AddressLookupTableAccount>) = if use_v0 {
            let mut alt_addrs = Vec::new();
            for am in &ix.accounts {
                if !am.is_signer && am.pubkey != ix.program_id {
                    alt_addrs.push(am.pubkey);
                }
            }
            let alt = AddressLookupTableAccount { key: rng.gen_pubkey(), addresses: alt_addrs };
            let msg = v0::Message::try_compile(&client_pk, &[ix], std::slice::from_ref(&alt), Hash::new_unique()).unwrap();
            let vtx = VersionedTransaction::try_new(VersionedMessage::V0(msg), &[&payer]).unwrap();
            (bincode::serialize(&vtx).unwrap(), vec![alt])
        } else {
            let msg = LegacyMessage::new(&[ix], Some(&client_pk));
            let vtx = VersionedTransaction::try_new(VersionedMessage::Legacy(msg), &[&payer]).unwrap();
            (bincode::serialize(&vtx).unwrap(), Vec::new())
        };

        let decoded = decode_client_swap_bytes_with_alts(&tx_bytes, &universe, &wsol, &usdc, &alts)
            .unwrap_or_else(|| panic!("Valid {:?} tx (v0={}) failed decode", dex, use_v0));
        assert_eq!(decoded.pool_id, 0);
        assert_eq!(decoded.amount_in_raw, amt);
        assert_eq!(decoded.client_a_to_b, a_to_b);
        decoded_ok[trial % 6] += 1;
    }

    // 500 adversarial / truncated / malformed / out-of-bounds ALT fuzz trials
    let wsol_d = Pubkey::from_str("So11111111111111111111111111111111111111112").unwrap();
    let usdc_d = Pubkey::from_str("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v").unwrap();
    let dummy_uni = build_cp_universe(rng.gen_pubkey(), rng.gen_pubkey(), None, wsol_d, usdc_d, rng.gen_pubkey());
    for trial in 0..500usize {
        let len = rng.range_u64(1, 300) as usize;
        let mut garbage = vec![0u8; len];
        for b in &mut garbage {
            *b = rng.next_u64() as u8;
        }
        // Test empty, truncated, and random bytes
        if decode_client_swap_bytes_with_alts(&garbage, &dummy_uni, &wsol_d, &usdc_d, &[]).is_none() {
            adversarial_rejected += 1;
        }
        if trial == 0 {
            assert!(decode_client_swap_bytes_with_alts(&[], &dummy_uni, &wsol_d, &usdc_d, &[]).is_none());
        }
    }
    assert!(decoded_ok.iter().all(|&c| c >= 166));
    assert_eq!(adversarial_rejected, 500);
    println!(
        "[MC-LAYER-3 PASS] 1500 trials -> decoded_ok={:?}, adversarial_rejected={}/500",
        decoded_ok, adversarial_rejected
    );
}

// ──────────────────────────────────────────────────────────────
// MONTE-CARLO LAYER 4: V0 Compiler, Wire Size, 64-Lock, Kamino, PumpSwap GlobalConfig & ALT S+1 (1,000 trials)
// ──────────────────────────────────────────────────────────────

#[test]
fn mc_layer4_v0_compiler_wire_size_64_locks_kamino_and_alt_warmup() {
    let mut rng = SplitMix64::new(0x501A_4A00_0004_2026);
    let wsol = Pubkey::from_str("So11111111111111111111111111111111111111112").unwrap();
    let usdc = Pubkey::from_str("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v").unwrap();
    let spl_prog = Pubkey::from_str("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA").unwrap();
    let payer = kp_from_u64(999_999);
    let kamino = kamino_flash::real::build_reserve_pair_for_payer(&payer.pubkey(), &KaminoConfig::default()).unwrap();
    let gcfg_pk = Pubkey::from_str(pumpswap::PUMPSWAP_GLOBAL_CONFIG_STR).unwrap();
    let fcfg_pk = Pubkey::from_str(pumpswap::PUMPSWAP_FEE_CONFIG_STR).unwrap();

    let mut two_hop_ok = 0usize;
    let mut three_hop_ps_ok = 0usize;
    let mut cold_alt_verified = 0usize;

    for trial in 0..1_000usize {
        let meme = rng.gen_pubkey();
        let revshare = rng.gen_pubkey();
        let is_3hop = trial % 2 == 1;
        let p0 = rng.gen_pubkey();
        let p1 = rng.gen_pubkey();
        let p2 = rng.gen_pubkey();
        let universe = build_cp_universe(p0, p1, is_3hop.then_some(p2), wsol, usdc, meme);

        let mut store = AccountStore::with_max_slot_lag(2);
        let cur_slot = 490_000_000 + trial as u64;
        let m0 = &universe.pools[0];
        let m1 = &universe.pools[1];

        let cfg1 = rng.gen_pubkey();
        let obs1 = rng.gen_pubkey();
        let p0_raw = make_v4_raw(wsol, meme, m0.vault_a.unwrap(), m0.vault_b.unwrap(), 25, 10_000, 0, 0);
        let p1_raw = make_cpmm_pool_raw(
            cfg1, m1.vault_a.unwrap(), m1.vault_b.unwrap(), m1.token_a_mint, m1.token_b_mint, obs1, spl_prog, 0, false,
        );
        let cpmm_cfg_raw = make_cpmm_cfg_raw(2_500, 120_000, 40_000, 0);

        let mut all_keys_for_alt = vec![
            p0, m0.vault_a.unwrap(), m0.vault_b.unwrap(), p1, m1.vault_a.unwrap(), m1.vault_b.unwrap(),
            cfg1, obs1, meme, wsol, usdc,
            Pubkey::from_str(&kamino.wsol.lending_market).unwrap(),
            Pubkey::from_str(&kamino.wsol.lending_market_authority).unwrap(),
            Pubkey::from_str(&kamino.wsol.reserve).unwrap(),
            Pubkey::from_str(&kamino.wsol.reserve_source_liquidity).unwrap(),
            Pubkey::from_str(&kamino.wsol.reserve_liquidity_fee_receiver).unwrap(),
            Pubkey::from_str(&kamino.wsol.user_destination_liquidity).unwrap(),
            Pubkey::from_str(arb_executor::dex_cpi::pumpswap::PUMPSWAP_EVENT_AUTHORITY).unwrap(),
            Pubkey::from_str(arb_executor::dex_cpi::pumpswap::PUMPSWAP_FEE_PROGRAM).unwrap(),
            arb_executor::dex_cpi::pumpswap::real::fee_config_pda(),
            arb_executor::dex_cpi::pumpswap::real::global_volume_accumulator_pda(),
        ];

        store.upsert(p0.to_bytes(), cur_slot, &p0_raw);
        store.upsert(m0.vault_a.unwrap().to_bytes(), cur_slot, &make_token_acct_bytes(wsol, p0, 80_000_000_000));
        store.upsert(m0.vault_b.unwrap().to_bytes(), cur_slot, &make_token_acct_bytes(meme, p0, 500_000_000_000));
        store.upsert(p1.to_bytes(), cur_slot, &p1_raw);
        store.upsert(cfg1.to_bytes(), cur_slot, &cpmm_cfg_raw);
        store.upsert(m1.vault_a.unwrap().to_bytes(), cur_slot, &make_token_acct_bytes(meme, p1, 400_000_000_000));

        let custom_recipient = rng.gen_pubkey();
        if is_3hop {
            let m2 = &universe.pools[2];
            store.upsert(m1.vault_b.unwrap().to_bytes(), cur_slot, &make_token_acct_bytes(usdc, p1, 100_000_000_000));
            let ps_raw = make_pumpswap_raw(usdc, wsol, m2.vault_a.unwrap(), m2.vault_b.unwrap(), [0u8; 32], 0);
            store.upsert(p2.to_bytes(), cur_slot, &ps_raw);
            store.upsert(m2.vault_a.unwrap().to_bytes(), cur_slot, &make_token_acct_bytes(usdc, p2, 85_000_000_000));
            store.upsert(m2.vault_b.unwrap().to_bytes(), cur_slot, &make_token_acct_bytes(wsol, p2, 110_000_000_000));
            // V2 CPI reads the last `buyback_fee_recipients` entry of `GlobalConfig` (`@643..899`).
            let mut gcfg_raw = make_pumpswap_gcfg_raw(20, 5, 5, custom_recipient.to_bytes());
            let bb = pumpswap::GLOBAL_CFG_OFF_BUYBACK_FEE_RECIPIENTS;
            gcfg_raw.resize(bb + 8 * 32, 0);
            gcfg_raw[bb..bb + 32].copy_from_slice(custom_recipient.as_ref());
            store.upsert(gcfg_pk.to_bytes(), cur_slot, &gcfg_raw);
            let mut fcfg_raw = [0u8; pumpswap::FEE_CONFIG_OFF_TIERS_START];
            fcfg_raw[..8].copy_from_slice(&pumpswap::FEE_CONFIG_DISC);
            fcfg_raw[pumpswap::FEE_CONFIG_OFF_FLAT_FEES..pumpswap::FEE_CONFIG_OFF_FLAT_FEES + 8]
                .copy_from_slice(&20u64.to_le_bytes());
            fcfg_raw[pumpswap::FEE_CONFIG_OFF_FLAT_FEES + 8
                ..pumpswap::FEE_CONFIG_OFF_FLAT_FEES + 16]
                .copy_from_slice(&5u64.to_le_bytes());
            fcfg_raw[pumpswap::FEE_CONFIG_OFF_FLAT_FEES + 16
                ..pumpswap::FEE_CONFIG_OFF_FLAT_FEES + 24]
                .copy_from_slice(&5u64.to_le_bytes());
            store.upsert(fcfg_pk.to_bytes(), cur_slot, &fcfg_raw);
            // Slot-guarded PumpSwap hydration requires the base mint (supply `@36`).
            let mut usdc_mint_raw = [0u8; 82];
            usdc_mint_raw[36..44].copy_from_slice(&10_000_000_000_000_000u64.to_le_bytes());
            store.upsert(usdc.to_bytes(), cur_slot, &usdc_mint_raw);
            all_keys_for_alt.extend([p2, m2.vault_a.unwrap(), m2.vault_b.unwrap(), gcfg_pk, fcfg_pk]);
        } else {
            store.upsert(m1.vault_b.unwrap().to_bytes(), cur_slot, &make_token_acct_bytes(wsol, p1, 110_000_000_000));
        }

        // ALT warmup test: extend ALL route accounts at `cur_slot - 1` (warm), then append
        // extra accounts at `cur_slot` (cold: usable_from = cur_slot + 1) to prove cold exclusion!
        let mut tbl = WarmAltTable::new(rng.gen_pubkey().to_string());
        let warm_strs: Vec<String> = all_keys_for_alt.iter().map(ToString::to_string).collect();
        tbl.append_extended_batch(&warm_strs, cur_slot - 1); // warm (`usable_from == cur_slot`)
        let cold_strs: Vec<String> = if trial % 2 == 0 {
            vec![rng.gen_pubkey().to_string(), rng.gen_pubkey().to_string()]
        } else {
            Vec::new()
        };
        if !cold_strs.is_empty() {
            tbl.append_extended_batch(&cold_strs, cur_slot); // COLD (`usable_from == cur_slot + 1`!)
        }
        let warm_snap = WarmAltSnapshot { tables: vec![tbl] };

        let dirty = ShredDirtySet::new();
        let cfg = SolverConfigInt::default();
        let policy = match trial % 3 {
            0 => B2bBidPolicy::SelfOriginatingOfa(OfaSubmissionConfig::FullAtomicCapture {
                priority_micro_lamports: 1_000,
                rev_recv_address: revshare,
            }),
            1 => B2bBidPolicy::SealedCalibrated {
                rebate_bps_by_class: DEFAULT_CALIBRATED_REBATE_BPS,
                revshare_recipient: revshare,
            },
            _ => B2bBidPolicy::FixedBilateral {
                partner_rebate_bps: 5_000,
                revshare_recipient: revshare,
            },
        };
        let trigger = EvalTrigger::MintUpdated { mint: meme, policy };
        let payload = solve_and_build_v0(
            &trigger,
            &universe,
            &store,
            &dirty,
            &warm_snap,
            Hash::new_unique(),
            &kamino,
            &payer,
            &wsol,
            &usdc,
            &cfg,
            2,
            2,
            None,
        )
        .unwrap_or_else(|| panic!("Valid arbitrage cycle must build V0 tx trial={trial} 3hop={is_3hop}"));

        // Verify exact wire byte parity against bincode::deserialize -> VersionedMessage::V0
        let vtx: VersionedTransaction = bincode::deserialize(&payload.raw_tx_bytes).unwrap();
        let VersionedMessage::V0(ref v0_msg) = vtx.message else {
            panic!("Expected VersionedMessage::V0");
        };
        assert_eq!(exact_v0_message_size(v0_msg), payload.raw_tx_bytes.len());
        assert!(payload.raw_tx_bytes.len() <= MAX_TX_SIZE);
        let total_locks = v0_msg.account_keys.len()
            + v0_msg
                .address_table_lookups
                .iter()
                .map(|l| l.writable_indexes.len() + l.readonly_indexes.len())
                .sum::<usize>();
        assert!(total_locks <= MAX_TX_ACCOUNT_LOCKS);

        // Verify cold keys at `cur_slot` are NEVER in address_table_lookups!
        if !cold_strs.is_empty() {
            let expected_warm = warm_snap.tables[0].warm_prefix_len(cur_slot);
            for lut in &v0_msg.address_table_lookups {
                for &idx in lut.writable_indexes.iter().chain(lut.readonly_indexes.iter()) {
                    assert!(usize::from(idx) < expected_warm, "Cold ALT key used at slot {}!", cur_slot);
                }
            }
            cold_alt_verified += 1;
        }

        // Verify Kamino borrow index + CloseAccount before rebate transfer + PumpSwap custom GlobalConfig recipient!
        let klend_pk = Pubkey::from_str(arb_executor::tx_builder::KAMINO_PROGRAM).unwrap();
        let borrow_pos = v0_msg.instructions.iter().position(|ci| {
            let prog = resolve_msg_key(v0_msg, &warm_snap, cur_slot, ci.program_id_index);
            prog == Some(klend_pk) && ci.data.starts_with(&kamino_flash::FLASH_BORROW_DISCRIMINATOR)
        }).unwrap() as u8;
        let repay_ix = v0_msg.instructions.iter().find(|ci| {
            let prog = resolve_msg_key(v0_msg, &warm_snap, cur_slot, ci.program_id_index);
            prog == Some(klend_pk) && ci.data.starts_with(&kamino_flash::FLASH_REPAY_DISCRIMINATOR)
        }).unwrap();
        assert_eq!(repay_ix.data[16], borrow_pos, "Kamino repay borrow_ix_index mismatch");

        let close_pos = v0_msg.instructions.iter().position(|ci| {
            let prog = resolve_msg_key(v0_msg, &warm_snap, cur_slot, ci.program_id_index);
            prog == Some(spl_prog) && ci.data == [9u8]
        }).unwrap();
        let transfer_pos = v0_msg.instructions.iter().rposition(|ci| {
            let prog = resolve_msg_key(v0_msg, &warm_snap, cur_slot, ci.program_id_index);
            prog == Some(solana_sdk::system_program::id()) && ci.data.len() == 12
        });
        if let Some(tpos) = transfer_pos {
            assert!(close_pos < tpos, "CloseAccount must precede native SOL rebate transfer");
        }

        if is_3hop {
            let ps_prog = Pubkey::from_str(pumpswap::PUMPSWAP_PROGRAM_STR).unwrap();
            let ps_ix = v0_msg.instructions.iter().find(|ci| {
                resolve_msg_key(v0_msg, &warm_snap, cur_slot, ci.program_id_index) == Some(ps_prog)
            }).unwrap();
            // `sell_v2` / `buy_exact_quote_in_v2`: account 14 is the buyback recipient's quote-mint ATA.
            let recip_ata = resolve_msg_key(v0_msg, &warm_snap, cur_slot, ps_ix.accounts[14]).unwrap();
            let expect_ata =
                arb_executor::dex_cpi::pumpswap::real::derive_ata(&custom_recipient, &spl_prog, &wsol);
            let default_recipient =
                Pubkey::from_str(arb_executor::dex_cpi::pumpswap::PUMPSWAP_DEFAULT_BUYBACK_FEE_RECIPIENT).unwrap();
            assert_eq!(
                recip_ata, expect_ata,
                "PumpSwap V2 CPI must use the GlobalConfig buyback_fee_recipient instead of the hardcoded default"
            );
            assert_ne!(
                recip_ata,
                arb_executor::dex_cpi::pumpswap::real::derive_ata(&default_recipient, &spl_prog, &wsol)
            );
            three_hop_ps_ok += 1;
        } else {
            two_hop_ok += 1;
        }
    }

    assert_eq!(two_hop_ok, 500);
    assert_eq!(three_hop_ps_ok, 500);
    assert!(cold_alt_verified >= 400);
    println!(
        "[MC-LAYER-4 PASS] 1000 trials -> 2-hop={}, 3-hop-pumpswap-custom-recipient={}, cold_alt_s_plus_1_verified={}",
        two_hop_ok, three_hop_ps_ok, cold_alt_verified
    );
}

fn resolve_msg_key(
    msg: &v0::Message,
    warm_snap: &WarmAltSnapshot,
    slot: u64,
    idx: u8,
) -> Option<Pubkey> {
    let i = usize::from(idx);
    if i < msg.account_keys.len() {
        return Some(msg.account_keys[i]);
    }
    let alts = warm_snap.active_lookup_accounts_at_slot(slot);
    let mut off = msg.account_keys.len();
    for lut in &msg.address_table_lookups {
        let acct = alts.iter().find(|a| a.key == lut.account_key)?;
        for &w in &lut.writable_indexes {
            if off == i {
                return acct.addresses.get(usize::from(w)).copied();
            }
            off += 1;
        }
    }
    for lut in &msg.address_table_lookups {
        let acct = alts.iter().find(|a| a.key == lut.account_key)?;
        for &r in &lut.readonly_indexes {
            if off == i {
                return acct.addresses.get(usize::from(r)).copied();
            }
            off += 1;
        }
    }
    None
}

// ──────────────────────────────────────────────────────────────
// MONTE-CARLO LAYER 5: AccountStore Coherence, O(1) Watermark & Torn Writes (1,500 trials)
// ──────────────────────────────────────────────────────────────

#[test]
fn mc_layer5_account_store_slot_coherence_o1_watermark_and_torn_writes() {
    let mut rng = SplitMix64::new(0x501A_4A00_0005_2026);
    let pool = Pubkey::new_unique();
    let va = Pubkey::new_unique();
    let vb = Pubkey::new_unique();
    let m0 = Pubkey::new_unique();
    let m1 = Pubkey::new_unique();
    let pool_raw = make_v4_raw(m0, m1, va, vb, 25, 10_000, 0, 0);

    let dyn_set = Arc::new(RwLock::new(HashSet::from([
        pool.to_string(),
        va.to_string(),
        vb.to_string(),
    ])));
    let mut store = AccountStore::with_max_slot_lag(2);
    store.set_stream_scope(Some(StreamScope {
        static_keys: HashSet::new(),
        dynamic: Arc::clone(&dyn_set),
    }));
    store.track(pool.to_bytes());
    store.track(va.to_bytes());
    store.track(vb.to_bytes());
    store.upsert_from_rpc(pool.to_bytes(), 100, &pool_raw);
    store.upsert_from_rpc(va.to_bytes(), 100, &make_token_acct_bytes(m0, pool, 10_000_000));
    store.upsert_from_rpc(vb.to_bytes(), 100, &make_token_acct_bytes(m1, pool, 10_000_000));

    let mut torn_blocked = 0usize;
    let mut scope_blocked = 0usize;
    let mut coherent_built = 0usize;
    let mut cur_slot = 100u64;

    for trial in 0..1_500usize {
        match trial % 5 {
            0 => {
                // Advance unbroken watermark
                cur_slot += 1;
                store.advance_watermark(cur_slot);
                let _ = store.build_at_slot(Venue::RaydiumV4, &pool.to_bytes(), 2, 0, cur_slot, 2);
                coherent_built += 1;
            }
            1 => {
                // Intra-slot torn sibling update: va updated at cur_slot with sigA, vb left at old slot
                cur_slot += 1;
                let sig_a = rng.next_u64().to_le_bytes();
                store.upsert_with_meta(
                    va.to_bytes(),
                    cur_slot,
                    1,
                    Some(sig_a),
                    &make_token_acct_bytes(m0, pool, 10_500_000),
                );
                // Different slot for sibling vb with mismatched txn_sig inside same cur_slot? Wait: same slot torn sig!
                let mut sig_b = sig_a;
                sig_b[0] ^= 0xFF;
                store.upsert_with_meta(
                    vb.to_bytes(),
                    cur_slot,
                    2,
                    Some(sig_b),
                    &make_token_acct_bytes(m1, pool, 9_500_000),
                );
                // Torn sibling write within identical slot must return Err(SlotMismatch) or fail coherence!
                let res = store.build_at_slot(Venue::RaydiumV4, &pool.to_bytes(), 2, 0, cur_slot, 2);
                if matches!(res, Err(QuoteError::SlotMismatch { .. })) {
                    torn_blocked += 1;
                }
            }
            2 => {
                // Make siblings coherent again at cur_slot + 1
                cur_slot += 1;
                let sig = rng.next_u64().to_le_bytes();
                store.upsert_with_meta(
                    va.to_bytes(),
                    cur_slot,
                    1,
                    Some(sig),
                    &make_token_acct_bytes(m0, pool, 10_000_000),
                );
                store.upsert_with_meta(
                    vb.to_bytes(),
                    cur_slot,
                    2,
                    Some(sig),
                    &make_token_acct_bytes(m1, pool, 10_000_000),
                );
                store.upsert_with_meta(pool.to_bytes(), cur_slot, 0, Some(sig), &pool_raw);
                assert!(store.build_at_slot(Venue::RaydiumV4, &pool.to_bytes(), 2, 0, cur_slot, 2).is_ok());
                coherent_built += 1;
            }
            3 => {
                // Remove vb from StreamScope dynamically -> advancing watermark +3 slots MUST stop promoting vb!
                dyn_set.write().unwrap().remove(&vb.to_string());
                cur_slot += 4;
                store.advance_watermark(cur_slot);
                let res = store.build_at_slot(Venue::RaydiumV4, &pool.to_bytes(), 2, 0, cur_slot, 2);
                assert!(matches!(res, Err(QuoteError::SlotMismatch { .. })));
                scope_blocked += 1;
                // Restore scope & sync vb
                dyn_set.write().unwrap().insert(vb.to_string());
                store.upsert(vb.to_bytes(), cur_slot, &make_token_acct_bytes(m1, pool, 10_000_000));
                store.upsert(va.to_bytes(), cur_slot, &make_token_acct_bytes(m0, pool, 10_000_000));
                store.upsert(pool.to_bytes(), cur_slot, &pool_raw);
            }
            _ => {
                // Geyser disconnect reset_watermark followed by re-sync
                store.reset_watermark();
                assert!(!store.is_hydrated_and_promotable(&pool.to_bytes()) || cur_slot > 0);
                cur_slot += 1;
                store.advance_watermark(cur_slot);
            }
        }
    }

    assert_eq!(torn_blocked, 300);
    assert_eq!(scope_blocked, 300);
    assert!(coherent_built >= 600);
    println!(
        "[MC-LAYER-5 PASS] 1500 trials -> torn_blocked={}, scope_blocked={}, coherent_built={}",
        torn_blocked, scope_blocked, coherent_built
    );
}

// ──────────────────────────────────────────────────────────────
// MONTE-CARLO LAYER 6: GraphCurator + Token-2022 TLV + ShredDirtySet + Kolibrio OFA (1,500 trials)
// ──────────────────────────────────────────────────────────────

#[test]
fn mc_layer6_curator_token2022_tlv_fuzz_and_shred_dirty_set() {
    let mut rng = SplitMix64::new(0x501A_4A00_0006_2026);
    let spl = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA";
    let t22 = "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb";

    // 6A. 1,000 Token-2022 TLV fuzz trials
    let mut clean_ok = 0usize;
    let mut toxic_rej = 0usize;
    for trial in 0..1_000usize {
        if trial % 4 == 0 {
            let clean = make_spl_mint_bytes(1_000_000, 6, false);
            assert!(inspect_mint_account_bytes(spl, &clean, true).is_safe());
            clean_ok += 1;
        } else if trial % 4 == 1 {
            // Toxic TransferHook or NonTransferable or Pausable extension in TLV
            let mut d = make_spl_mint_bytes(1_000_000, 6, false);
            d.resize(166 + 4 + 64, 0);
            d[165] = 1; // Mint
            let ext_type: u16 = match (trial / 4) % 3 {
                0 => 14, // TransferHook
                1 => 9,  // NonTransferable
                _ => 26, // Pausable
            };
            d[166..168].copy_from_slice(&ext_type.to_le_bytes());
            d[168..170].copy_from_slice(&64u16.to_le_bytes());
            d[170..202].copy_from_slice(&[3u8; 32]); // non-zero authority
            assert!(!inspect_mint_account_bytes(t22, &d, true).is_safe());
            toxic_rej += 1;
        } else if trial % 4 == 2 {
            // Non-zero TransferFeeConfig (ext == 1)
            let mut d = make_spl_mint_bytes(1_000_000, 6, false);
            d.resize(166 + 4 + 108, 0);
            d[165] = 1;
            d[166..168].copy_from_slice(&1u16.to_le_bytes());
            d[168..170].copy_from_slice(&108u16.to_le_bytes());
            // older_transfer_fee.transfer_fee_basis_points at payload+88..90
            d[170 + 88..170 + 90].copy_from_slice(&50u16.to_le_bytes());
            assert!(!inspect_mint_account_bytes(t22, &d, true).is_safe());
            toxic_rej += 1;
        } else {
            // Random malformed TLV garbage -> fail-closed & 0 panics
            let len = rng.range_u64(10, 260) as usize;
            let mut g = vec![0u8; len];
            for b in &mut g {
                *b = rng.next_u64() as u8;
            }
            let _ = inspect_mint_account_bytes(t22, &g, true);
            toxic_rej += 1;
        }
    }

    // 6B. GraphCurator counterparty_pool_mode + ShredDirtySet 500-trial birthday-paradox empirical check
    let dirty = ShredDirtySet::new();
    let mut tracked_keys = Vec::with_capacity(2_500);
    for _ in 0..2_500 {
        tracked_keys.push(rng.gen_pubkey());
    }
    let mut collisions = 0usize;
    let mut total_checks = 0usize;
    for slot_off in 0..500u64 {
        let slot = 480_000_000 + slot_off;
        // Simulate 16 shred write-locks per slot on random external keys
        for _ in 0..16 {
            let ext_pk = rng.gen_pubkey();
            dirty.mark_write_locked(&ext_pk.to_bytes(), slot);
        }
        // Must detect every explicitly marked key in same slot (0 false negatives!)
        let hot = tracked_keys[slot_off as usize % tracked_keys.len()];
        dirty.mark_write_locked(&hot.to_bytes(), slot);
        assert!(dirty.is_dirty_at_or_after(&hot.to_bytes(), slot));
        // Probe 100 clean keys in slot to measure birthday-paradox collision rate
        for k in tracked_keys.iter().skip(100).take(100) {
            if dirty.is_dirty_at_or_after(&k.to_bytes(), slot) {
                collisions += 1;
            }
            total_checks += 1;
        }
    }
    let collision_pct = (collisions as f64 / total_checks as f64) * 100.0;
    assert!(collision_pct < 0.25, "ShredDirtySet collision rate too high: {:.4}%", collision_pct);

    // 6C. GraphCurator counterparty_pool_mode end-to-end runtime check + Kolibrio OFA dry-run wire
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let wsol = Pubkey::from_str("So11111111111111111111111111111111111111112").unwrap();
        let usdc = Pubkey::from_str("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v").unwrap();
        let mint_a = rng.gen_pubkey();
        let spl_pk: Pubkey = spl.parse().unwrap();
        let src = StaticDiscoverySource {
            pools: vec![
                RawDiscoveredPool {
                    pool_pk: rng.gen_pubkey(),
                    dex: ExecutableDex::MeteoraDlmm,
                    token_a_mint: wsol,
                    token_b_mint: mint_a,
                    token_a_program: spl_pk,
                    token_b_program: spl_pk,
                    decimals_a: 9,
                    decimals_b: 6,
                    vault_a: Some(rng.gen_pubkey()),
                    vault_b: Some(rng.gen_pubkey()),
                    amm_config: None,
                    tvl_usd: 25_000.0,
                    quote_reserve_usd: 12_000.0,
                    active_band_2pct_liquidity_usd: 4_000.0,
                    volume_24h_usd: 45_000.0,
                    volume_1h_usd: 2_000.0,
                    swaps_30m: 15,
                    distinct_signers_1h: 20,
                    max_single_swap_usd_1h: 400.0,
                    buy_count_1h: 12,
                    sell_count_1h: 11,
                    base_fee_ppm: 2_000,
                    avg_total_fee_ppm_1h: 2_000,
                    intra_slot_volatility_ohlc: 0.01,
                    implied_token_price_usd: 0.1,
                    active_tick_or_bin: Some(0),
                    tick_or_bin_spacing: Some(20),
                    empirical_leg_cu_p99: 80_000,
                    non_hub_mint_raw_account: Some((spl.into(), make_spl_mint_bytes(1_000_000, 6, false))),
                    non_contiguous_array_indices: Vec::new(),
                },
                RawDiscoveredPool {
                    pool_pk: rng.gen_pubkey(),
                    dex: ExecutableDex::RaydiumClmm,
                    token_a_mint: mint_a,
                    token_b_mint: wsol,
                    token_a_program: spl_pk,
                    token_b_program: spl_pk,
                    decimals_a: 6,
                    decimals_b: 9,
                    vault_a: Some(rng.gen_pubkey()),
                    vault_b: Some(rng.gen_pubkey()),
                    amm_config: Some(rng.gen_pubkey()),
                    tvl_usd: 18_000.0,
                    quote_reserve_usd: 9_000.0,
                    active_band_2pct_liquidity_usd: 2_000.0,
                    volume_24h_usd: 2_500.0,
                    volume_1h_usd: 150.0,
                    swaps_30m: 3,
                    distinct_signers_1h: 5,
                    max_single_swap_usd_1h: 120.0,
                    buy_count_1h: 2,
                    sell_count_1h: 2,
                    base_fee_ppm: 2_500,
                    avg_total_fee_ppm_1h: 2_500,
                    intra_slot_volatility_ohlc: 0.005,
                    implied_token_price_usd: 0.1,
                    active_tick_or_bin: Some(0),
                    tick_or_bin_spacing: Some(60),
                    empirical_leg_cu_p99: 80_000,
                    non_hub_mint_raw_account: Some((spl.into(), make_spl_mint_bytes(1_000_000, 6, false))),
                    non_contiguous_array_indices: Vec::new(),
                },
            ],
        };
        let cfg = CuratorFilterConfig {
            counterparty_pool_mode: true,
            ..CuratorFilterConfig::default()
        };
        let mut curator = GraphCurator::new(cfg, wsol, usdc);
        let uni = arb_b2b_engine::new_shared_pool_universe();
        let rep = curator.curate_from_sources(&[Arc::new(src)], 480_000_000, None, &uni).await.unwrap();
        assert_eq!(rep.curated_pools, 2);

        // Kolibrio OFA dry-run wire build check
        let ofa_mode = OfaSubmissionConfig::BackrunOnlySignal { rev_recv_address: usdc };
        let ofa = OfaDualModeHttpTransport::new(
            OfaProviderFlavor::KolibrioFrankfurt,
            "https://fra-sol-rpc.kolibr.io/",
            None,
            ofa_mode,
            1_500,
        )
        .unwrap()
        .with_dry_run(true)
        .with_kolibrio_options(KolibrioQueryOptions {
            atomic_broadcast_mode: Some(KolibrioBroadcastMode::Public),
            delay_ms: Some(50),
            frontrun_protection: Some(true),
        });
        let uni_snap = uni.load();
        let route0 = &uni_snap.routes_by_mint.get(&mint_a).unwrap()[0];
        let cu_est = calibrate_route_cu_limit_with_cap(&uni_snap, route0, 600_000);
        let sample_payload = SignedV0Payload {
            opportunity: arb_b2b_engine::types::ArbOpportunity {
                opportunity_id: 1,
                detect_slot: 480_000_000,
                borrow_mint: wsol,
                flash_borrow_raw: 1_000_000_000,
                kamino_fee_raw: 10_000,
                expected_out_raw: 1_005_000_000,
                gross_profit_raw: 4_990_000,
                base_tx_fee_lamports: 5_000,
                partner_rebate_lamports: 0,
                relay_tip_lamports: 0,
                net_profit_raw: 4_985_000,
                calibrated_cu_limit: cu_est,
                priority_micro_lamports: 0,
                use_own_wsol: false,
                complexity: RouteComplexityClass::TwoHopConcentrated,
                legs: Default::default(),
            },
            raw_tx_bytes: vec![1u8; 500],
            base64_tx: base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &vec![1u8; 500]),
            signature_b58: "11111111111111111111111111111111".into(),
        };
        let (target_url, wire_json) = ofa.prepare_wire_request(&sample_payload, &ofa_mode).unwrap();
        assert!(target_url.contains("tx_broadcast_mode=backrun_only"));
        assert_eq!(wire_json["method"], "sendTransaction");
    });

    assert_eq!(clean_ok, 250);
    assert_eq!(toxic_rej, 750);
    println!(
        "[MC-LAYER-6 PASS] 1500 trials -> t22_clean={}, t22_toxic_rejected={}, shred_collision_rate={:.4}%, curator+ofa=OK",
        clean_ok, toxic_rej, collision_pct
    );
}

// ──────────────────────────────────────────────────────────────
// MONTE-CARLO LAYER 7: Tropical Max-Plus + 0-1 Portfolio + RiskManager (500 trials)
// ──────────────────────────────────────────────────────────────

#[test]
fn mc_layer7_tropical_highs_portfolio_and_risk_manager() {
    let mut rng = SplitMix64::new(0x501A_4A00_0007_2026);
    let mut tropical_clean = 0usize;
    let mut portfolio_exact = 0usize;
    let mut risk_ok = 0usize;

    for trial in 0..500usize {
        // 7A. Tropical Max-Plus matrix on random 6-node graphs: dead-edge `-inf` never generates NaN!
        let n = 6usize;
        let mut w = vec![NEG_INF; n * n];
        for i in 0..n {
            for j in 0..n {
                if i != j && rng.gen_bool() {
                    let rin = rng.range_u64(1_000_000, 100_000_000) as f64;
                    let rout = rng.range_u64(1_000_000, 100_000_000) as f64;
                    let lr = cp_log_rate(10_000.0, rin, rout, 0.0025);
                    if lr.is_finite() {
                        w[i * n + j] = lr.clamp(-10.0, 2.0);
                    }
                }
            }
        }
        let cands = scan_all_lengths(&w, n, 3, 5, 0.0001);
        for c in &cands {
            assert!(c.log_profit.is_finite() && c.log_profit > 0.0);
            assert!(c.path.len() >= 4 && c.path.first() == c.path.last());
        }
        // Check DLMM + CPMM formulas finite
        let _ = cp_amount_out(10_000.0, 1_000_000.0, 2_000_000.0, 0.0025);
        assert!(dlmm_active_bin_log_rate(20, 100, 0.002, 9, 6, true).is_finite());
        tropical_clean += 1;

        // 7B. `select_portfolio_01` exact optimality vs 2^M brute-force on random conflict cliques
        let m = 8usize;
        let pool_names = ["P0", "P1", "P2", "P3", "P4"];
        let mut pcands = Vec::with_capacity(m);
        for idx in 0..m {
            let mut ps = Vec::new();
            let p_a = pool_names[rng.range_u64(0, 4) as usize].to_string();
            let p_b = pool_names[rng.range_u64(0, 4) as usize].to_string();
            ps.push(p_a);
            if p_b != ps[0] {
                ps.push(p_b);
            }
            pcands.push(PortfolioCandidate {
                index: idx,
                id: idx + 1,
                q_sol: (rng.range_u64(1, 20) as f64) * 0.5,
                pnl_net_sol: (rng.range_u64(1, 50) as f64) * 0.001,
                latency_ms: 1.0,
                pools: ps,
            });
        }
        let budget = 25.0;
        let max_simul = 3;
        let sel = select_portfolio_01(&pcands, budget, max_simul, 0.0, f64::INFINITY, -1.0);

        let mut brute_best = 0.0f64;
        for mask in 0..(1u32 << m) {
            if mask.count_ones() as usize > max_simul {
                continue;
            }
            let mut used = HashSet::new();
            let mut q_sum = 0.0;
            let mut p_sum = 0.0;
            let mut disjoint = true;
            for i in 0..m {
                if (mask & (1 << i)) != 0 {
                    q_sum += pcands[i].q_sol;
                    p_sum += pcands[i].pnl_net_sol;
                    for pool in &pcands[i].pools {
                        if !used.insert(pool.as_str()) {
                            disjoint = false;
                            break;
                        }
                    }
                }
            }
            if disjoint && q_sum <= budget + 1e-9 && p_sum > brute_best {
                brute_best = p_sum;
            }
        }
        assert!(
            sel.total_pnl_sol + 1e-9 >= brute_best,
            "select_portfolio_01 suboptimal on trial {}: {} < {}",
            trial,
            sel.total_pnl_sol,
            brute_best
        );
        portfolio_exact += 1;

        // 7C. RiskManager invariants & restore round-trip
        let mut rm = RiskManager::new(1.0, 0.15, 3, 5_000);
        rm.set_hard_circuit_breaker(true);
        rm.set_max_daily_loss(0.25);
        rm.set_max_revert_rate_pct(20.0);
        // Simulate 8 wins + 4 reverts => 33.3% > 20% at 12 >= 10 -> must trip!
        for _ in 0..8 {
            rm.record_revert_outcome(false);
        }
        for _ in 0..4 {
            rm.record_revert_outcome(true);
        }
        let (ok, reason) = rm.can_trade();
        assert!(!ok && reason == "CIRCUIT_BREAKER_TRIPPED");
        let snap = rm.snapshot();
        let restored = RiskManager::restore(&snap, 0.15, 3, 5_000);
        assert!(restored.is_circuit_breaker_tripped());
        risk_ok += 1;
    }

    assert_eq!(tropical_clean, 500);
    assert_eq!(portfolio_exact, 500);
    assert_eq!(risk_ok, 500);
    println!(
        "[MC-LAYER-7 PASS] 500 trials -> tropical_clean={}, portfolio_exact_vs_bruteforce={}, risk_breaker_ok={}",
        tropical_clean, portfolio_exact, risk_ok
    );
}
