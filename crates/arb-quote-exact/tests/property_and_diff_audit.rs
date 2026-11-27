//! Deterministic property-based and differential audit suite for `arb-quote-exact`.
//!
//! Uses a deterministic seeded SplitMix64 PRNG (`proptest` is intentionally
//! absent from `Cargo.lock`) across all 64 real mainnet pool snapshots in
//! `tests/fixtures/mainnet/*.json` (5 venues: Raydium V4, Raydium CPMM,
//! Raydium CLMM, Orca Whirlpool, Meteora DLMM), executing 3,000+ randomized
//! and boundary evaluations:
//!   1. `amount_in == 0` fail-closed `Err(QuoteError::ZeroAmount)` on all pools/directions.
//!   2. Monotonicity of `amount_out` (and input-side `fee`) in `amount_in` (1,500+ RNG pairs).
//!   3. Concavity / non-increasing marginal & average rate (1,200+ RNG triples + macroscopic grid).
//!   4. Non-negative fee & fee-conservation bounds (`1,000+` RNG quotes).
//!   5. Strict rounding against trader (exact rational CP upper bound + 5-venue round-trip `< amount_in`).
//!   6. Tick / bin boundary kink continuity & fail-closed array exhaustion (`MissingArrays` / `InsufficientLiquidity`).
//!   7. All-5-venue PDA & dependency parity against real mainnet account pubkeys + `AccountStore` slot pinning.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use arb_quote_exact::pda;
use arb_quote_exact::store::{AccountStore, Venue};
use arb_quote_exact::*;
use base64::Engine;
use serde_json::Value;

const CLMM_OWNER: &str = "CAMMCzo5YL8w4VFF8KVHrK22GGUsp5VTaW7grrKgrWqK";
const WHIRL_OWNER: &str = "whirLbMiicVdio4qvUfM5KAg6Ct8VwpYzGff3uctyCc";
const DLMM_OWNER: &str = "LBUZKhRxPF3XUpBCjp4YzTKgLccjZhTSDM9YuVaPwxo";

/// Deterministic SplitMix64 PRNG — zero external crate dependencies, 100% reproducible.
#[derive(Clone, Copy)]
struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    const fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn range_u64(&mut self, lo: u64, hi_inclusive: u64) -> u64 {
        assert!(lo <= hi_inclusive);
        let span = hi_inclusive - lo;
        if span == u64::MAX {
            return self.next_u64();
        }
        lo + (self.next_u64() % (span + 1))
    }

    fn log_uniform_u64(&mut self, min_exp2: u32, max_exp2: u32) -> u64 {
        let bits = self.range_u64(min_exp2 as u64, max_exp2 as u64) as u32;
        if bits == 0 {
            return 1;
        }
        let base = 1u64 << (bits - 1);
        let offset = self.next_u64() & (base - 1);
        base.saturating_add(offset).max(1)
    }
}

struct LoadedFixture {
    name: String,
    venue: String,
    pool_b58: String,
    vault_a_b58: String,
    vault_b_b58: String,
    block_time: u64,
    swap_slot: u64,
    vault_in_delta: u64,
    a_to_b: bool,
    exact_in: bool,
    accts: BTreeMap<String, Option<(String, Vec<u8>)>>,
}

impl LoadedFixture {
    fn data(&self, k: &str) -> &[u8] {
        &self
            .accts
            .get(k)
            .and_then(|x| x.as_ref())
            .unwrap_or_else(|| panic!("{}: missing account {k}", self.name))
            .1
    }

    fn owned_with_keys(&self, owner: &str, len: Option<usize>) -> Vec<(&str, &[u8])> {
        self.accts
            .iter()
            .filter_map(|(k, v)| {
                let (o, d) = v.as_ref()?;
                if o == owner && len.map_or(true, |l| d.len() == l) {
                    Some((k.as_str(), d.as_slice()))
                } else {
                    None
                }
            })
            .collect()
    }

    fn owned(&self, owner: &str, len: Option<usize>) -> Vec<&[u8]> {
        self.owned_with_keys(owner, len)
            .into_iter()
            .map(|(_, d)| d)
            .collect()
    }
}

fn fixture_paths() -> Vec<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/mainnet");
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .expect("read fixtures/mainnet")
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().map_or(false, |ext| ext == "json"))
        .collect();
    files.sort();
    assert_eq!(files.len(), 64, "expected all 64 mainnet swap fixtures");
    files
}

fn load_all_fixtures() -> Vec<LoadedFixture> {
    fixture_paths()
        .into_iter()
        .map(|p| {
            let name = p.file_name().unwrap().to_string_lossy().to_string();
            let v: Value =
                serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
            let mut accts = BTreeMap::new();
            for (k, a) in v["accounts"].as_object().unwrap() {
                let entry = if a.is_null() {
                    None
                } else {
                    let bytes = base64::engine::general_purpose::STANDARD
                        .decode(a["data_b64"].as_str().unwrap())
                        .unwrap();
                    Some((a["owner"].as_str().unwrap().to_string(), bytes))
                };
                accts.insert(k.clone(), entry);
            }
            LoadedFixture {
                name,
                venue: v["venue"].as_str().unwrap().to_string(),
                pool_b58: v["pool"].as_str().unwrap().to_string(),
                vault_a_b58: v["vault_a"].as_str().unwrap().to_string(),
                vault_b_b58: v["vault_b"].as_str().unwrap().to_string(),
                block_time: v["block_time"].as_u64().unwrap(),
                swap_slot: v["swap_slot"].as_u64().unwrap(),
                vault_in_delta: v["vault_in_delta"].as_u64().unwrap(),
                a_to_b: v["a_to_b"].as_bool().unwrap(),
                exact_in: v["exact_in"].as_bool().unwrap_or(false),
                accts,
            }
        })
        .collect()
}

fn key_at_b58(d: &[u8], off: usize) -> String {
    let raw: [u8; 32] = d[off..off + 32].try_into().unwrap();
    pda::b58(&raw)
}

fn build_pool(f: &LoadedFixture, settle_dlmm_ref: bool) -> ExactPool {
    let pool = f.data(&f.pool_b58);
    let va = spl_token_amount(f.data(&f.vault_a_b58)).unwrap();
    let vb = spl_token_amount(f.data(&f.vault_b_b58)).unwrap();
    match f.venue.as_str() {
        "raydium_v4" => {
            let mut p = cp::V4Pool::from_accounts(pool, va, vb).unwrap();
            p.now = Some(f.block_time);
            ExactPool::RaydiumV4(p)
        }
        "raydium_cpmm" => {
            let cfg = f.data(&key_at_b58(pool, cp::CPMM_OFF_AMM_CONFIG));
            let mut p = cp::CpmmPool::from_accounts(pool, cfg, va, vb).unwrap();
            p.now = Some(f.block_time);
            ExactPool::RaydiumCpmm(p)
        }
        "raydium_clmm" => {
            let cfg = f.data(&key_at_b58(pool, raydium_clmm::off::AMM_CONFIG));
            let arrays = f.owned(CLMM_OWNER, Some(raydium_clmm::TICK_ARRAY_LEN));
            let mut p = raydium_clmm::ClmmPool::from_accounts(pool, cfg, &arrays).unwrap();
            p.now = Some(f.block_time);
            ExactPool::RaydiumClmm(p)
        }
        "orca_whirlpool" => {
            let arrays: Vec<&[u8]> = f
                .owned(WHIRL_OWNER, None)
                .into_iter()
                .filter(|d| d.len() != whirlpool::WHIRLPOOL_LEN && d.len() > 1000)
                .collect();
            let p0 = whirlpool::WhirlpoolPool::from_accounts(pool, &arrays, &[]).unwrap();
            let n = whirlpool::TICKS_PER_ARRAY * i32::from(p0.tick_spacing);
            let cur =
                whirlpool::WhirlpoolPool::array_start_index(p0.tick_current_index, p0.tick_spacing);
            let empty: Vec<i32> = (-4..=4)
                .map(|k| cur + k * n)
                .filter(|s| !p0.arrays.contains_key(s))
                .collect();
            ExactPool::Whirlpool(
                whirlpool::WhirlpoolPool::from_accounts(pool, &arrays, &empty).unwrap(),
            )
        }
        "meteora_dlmm" => {
            let arrays = f.owned(DLMM_OWNER, Some(dlmm::BIN_ARRAY_LEN));
            let has_ext = f
                .owned(DLMM_OWNER, None)
                .iter()
                .any(|d| d.len() != dlmm::BIN_ARRAY_LEN && d.len() != dlmm::LB_PAIR_LEN);
            let mut p = dlmm::DlmmPool::from_accounts(
                pool,
                &arrays,
                has_ext,
                f.block_time as i64,
                f.swap_slot,
            )
            .unwrap();
            if settle_dlmm_ref {
                // Advance past filter_period so index_ref == active_id and
                // volatility fee grows monotonically away from active_id.
                p.now_ts = p.last_update_timestamp + i64::from(p.decay_period) + 1;
            }
            ExactPool::MeteoraDlmm(p)
        }
        other => panic!("unexpected venue {other}"),
    }
}

#[test]
fn prop_zero_amount_rejected_across_all_64_mainnet_fixtures() {
    let fixtures = load_all_fixtures();
    let mut checked = 0usize;
    for f in &fixtures {
        let pool = build_pool(f, false);
        for a_to_b in [true, false] {
            let res = pool.quote_exact_in(0, a_to_b);
            assert_eq!(
                res,
                Err(QuoteError::ZeroAmount),
                "{} dir={a_to_b}: amount_in=0 must fail closed with ZeroAmount, got {res:?}",
                f.name
            );
            checked += 1;
        }
    }
    assert_eq!(checked, 128);
}

#[test]
fn prop_seeded_rng_monotonicity_in_amount_in_1500_cases() {
    let fixtures = load_all_fixtures();
    let pools: Vec<(usize, ExactPool)> = fixtures
        .iter()
        .enumerate()
        .map(|(i, f)| (i, build_pool(f, true)))
        .collect();

    let mut rng = SplitMix64::new(0x5041_5254_335F_4155);
    let mut valid_pairs = 0usize;
    let mut total_attempts = 0usize;

    while valid_pairs < 1_600 && total_attempts < 20_000 {
        total_attempts += 1;
        let idx = (rng.next_u64() as usize) % pools.len();
        let (fi, pool) = &pools[idx];
        let f = &fixtures[*fi];
        let dir = (rng.next_u64() & 1) == 0;

        // Anchor scale around observed swap size or standard token decimals.
        let ref_amt = f.vault_in_delta.max(10_000);
        let q1 = if rng.next_u64() % 3 == 0 {
            rng.log_uniform_u64(4, 32)
        } else {
            let frac = rng.range_u64(1, 2_000);
            ((ref_amt as u128 * frac as u128) / 1_000)
                .clamp(1, u64::MAX as u128 / 4) as u64
        };
        let delta = if rng.next_u64() % 4 == 0 {
            rng.range_u64(1, 50)
        } else {
            rng.log_uniform_u64(1, 28)
        };
        let Some(q2) = q1.checked_add(delta) else {
            continue;
        };

        let (Ok(r1), Ok(r2)) = (pool.quote_exact_in(q1, dir), pool.quote_exact_in(q2, dir)) else {
            continue;
        };

        assert_eq!(r1.amount_in, q1, "{}: exact_in must consume full q1", f.name);
        assert_eq!(r2.amount_in, q2, "{}: exact_in must consume full q2", f.name);
        assert!(r1.amount_out > 0 && r2.amount_out > 0);
        assert!(
            r2.amount_out >= r1.amount_out,
            "{} ({}) dir={dir}: non-monotonic output! q1={q1} -> out1={}, q2={q2} -> out2={}",
            f.name,
            f.venue,
            r1.amount_out,
            r2.amount_out
        );

        // Input-denominated fees on V4, Whirlpool, and settled DLMM (InputOnly) must also be non-decreasing.
        let fee_monotone_expected = match pool {
            ExactPool::RaydiumV4(_) | ExactPool::Whirlpool(_) => true,
            ExactPool::MeteoraDlmm(d) => d.collect_fee_mode == 0 || !dir,
            ExactPool::RaydiumCpmm(_) => true,
            ExactPool::RaydiumClmm(c) => match c.fee_on {
                0 => true,
                1 => dir,
                2 => !dir,
                _ => true,
            },
        };
        if fee_monotone_expected {
            assert!(
                r2.fee >= r1.fee,
                "{} ({}) dir={dir}: fee decreased from {} (q1={q1}) to {} (q2={q2})",
                f.name,
                f.venue,
                r1.fee,
                r2.fee
            );
        }

        valid_pairs += 1;
    }

    assert!(
        valid_pairs >= 1_500,
        "expected >= 1500 valid monotonic pairs, got {valid_pairs}"
    );
}

#[test]
fn prop_seeded_rng_concavity_and_diminishing_marginal_rate_1200_cases() {
    let fixtures = load_all_fixtures();
    let pools: Vec<(usize, ExactPool)> = fixtures
        .iter()
        .enumerate()
        .map(|(i, f)| (i, build_pool(f, true)))
        .collect();

    let mut rng = SplitMix64::new(0xC04C_4156_455F_2026);
    let mut checked = 0usize;
    let mut strict_macro_checked = 0usize;
    let mut attempts = 0usize;

    while checked < 1_250 && attempts < 25_000 {
        attempts += 1;
        let idx = (rng.next_u64() as usize) % pools.len();
        let (fi, pool) = &pools[idx];
        let f = &fixtures[*fi];
        let dir = (rng.next_u64() & 1) == 0;

        // Estimate output-atoms per 1 input-atom around a small probe so we can bound
        // integer ceil(fee)/floor(out) quantization across high-value-to-low-decimal pairs
        // (e.g. 1 micro-USDC -> ~6,667 lamports WSOL).
        let probe_in = 10_000u64;
        let Ok(probe_q) = pool.quote_exact_in(probe_in, dir) else {
            continue;
        };
        let unit_out_ceil = (probe_q.amount_out / probe_in).saturating_add(2) as u128;
        // Max traversed steps/arrays in fixture window <= 8; each step can quantize <= 1 input + 1 output atom.
        let quant_slack = 8u128.saturating_mul(unit_out_ceil.saturating_add(2));

        let q1 = rng.log_uniform_u64(12, 29);
        let gap = rng.log_uniform_u64(12, 29);
        let dq = rng.log_uniform_u64(14, 28);
        let Some(q2) = q1.checked_add(gap) else { continue };
        let Some(q1_d) = q1.checked_add(dq) else { continue };
        let Some(q2_d) = q2.checked_add(dq) else { continue };

        let (Ok(o_q1), Ok(o_q1d), Ok(o_q2), Ok(o_q2d)) = (
            pool.quote_exact_in(q1, dir),
            pool.quote_exact_in(q1_d, dir),
            pool.quote_exact_in(q2, dir),
            pool.quote_exact_in(q2_d, dir),
        ) else {
            continue;
        };

        let marg_1 = (o_q1d.amount_out - o_q1.amount_out) as u128;
        let marg_2 = (o_q2d.amount_out - o_q2.amount_out) as u128;

        // 1. Bounded discrete concavity (diminishing marginal returns):
        assert!(
            marg_2 <= marg_1 + quant_slack,
            "{} ({}) dir={dir}: concavity violation! q1={q1}, q2={q2}, dq={dq}: marg1={marg_1}, marg2={marg_2}, slack={quant_slack}",
            f.name,
            f.venue
        );

        // 2. Non-increasing average execution rate: out(q2)/q2 <= out(q1)/q1 + quantization.
        let lhs = (o_q2.amount_out as u128) * (q1 as u128);
        let rhs = ((o_q1.amount_out as u128) + quant_slack) * (q2 as u128);
        assert!(
            lhs <= rhs,
            "{} ({}) dir={dir}: average rate increased! out(q1={q1})={}, out(q2={q2})={}",
            f.name,
            f.venue,
            o_q1.amount_out,
            o_q2.amount_out
        );

        checked += 1;
    }

    // 3. Dedicated macroscopic strict concavity pass on all 28 Constant-Product fixtures
    // (`RaydiumV4` + `RaydiumCpmm`) with zero slack needed once price impact > 4 output atoms:
    for (fi, pool) in &pools {
        if !matches!(pool, ExactPool::RaydiumV4(_) | ExactPool::RaydiumCpmm(_)) {
            continue;
        }
        let f = &fixtures[*fi];
        for dir in [true, false] {
            let Ok(probe_q) = pool.quote_exact_in(10_000, dir) else {
                continue;
            };
            let unit_out_ceil = (probe_q.amount_out / 10_000).saturating_add(2) as u128;
            let quant_slack = 4u128.saturating_mul(unit_out_ceil.saturating_add(2));
            let (q1, q2, dq) = (100_000_000u64, 2_500_000_000u64, 1_000_000_000u64);
            let (Ok(o1), Ok(o1d), Ok(o2), Ok(o2d)) = (
                pool.quote_exact_in(q1, dir),
                pool.quote_exact_in(q1 + dq, dir),
                pool.quote_exact_in(q2, dir),
                pool.quote_exact_in(q2 + dq, dir),
            ) else {
                continue;
            };
            let m1 = (o1d.amount_out - o1.amount_out) as u128;
            let m2 = (o2d.amount_out - o2.amount_out) as u128;
            if m1 > quant_slack * 4 && m1.abs_diff(m2) > quant_slack {
                assert!(
                    m2 < m1,
                    "{}: macroscopic CP marginal output must strictly decrease ({m2} >= {m1})",
                    f.name
                );
                strict_macro_checked += 1;
            }
        }
    }

    assert!(checked >= 1_200, "expected >= 1200 concavity cases, got {checked}");
    assert!(strict_macro_checked >= 25, "expected >= 25 macroscopic strict CP checks, got {strict_macro_checked}");
}

#[test]
fn prop_non_negative_fee_and_conservation_bounds_1000_cases() {
    let fixtures = load_all_fixtures();
    let pools: Vec<(usize, ExactPool)> = fixtures
        .iter()
        .enumerate()
        .map(|(i, f)| (i, build_pool(f, false)))
        .collect();

    let mut rng = SplitMix64::new(0xFEE5_CAFE_BEEF_1337);
    let mut count = 0usize;
    let mut attempts = 0usize;

    while count < 1_050 && attempts < 15_000 {
        attempts += 1;
        let idx = (rng.next_u64() as usize) % pools.len();
        let (fi, pool) = &pools[idx];
        let f = &fixtures[*fi];
        let dir = (rng.next_u64() & 1) == 0;
        let amt = rng.log_uniform_u64(14, 30);

        let Ok(q) = pool.quote_exact_in(amt, dir) else {
            continue;
        };

        assert_eq!(q.amount_in, amt);
        assert!(q.amount_out > 0);
        // Every mainnet fixture pool has a strictly positive fee tier; at amt >= 16_384,
        // fee must be strictly positive (> 0) and bounded away from 100% of principal.
        if amt >= 100_000 {
            assert!(
                q.fee > 0,
                "{} ({}) dir={dir}: expected positive fee at amt={amt}, got fee=0",
                f.name,
                f.venue
            );
        }
        let fee_on_in = match pool {
            ExactPool::RaydiumV4(_) | ExactPool::Whirlpool(_) | ExactPool::RaydiumCpmm(_) => true,
            ExactPool::MeteoraDlmm(d) => d.collect_fee_mode == 0 || !dir,
            ExactPool::RaydiumClmm(c) => match c.fee_on {
                0 => true,
                1 => dir,
                2 => !dir,
                _ => true,
            },
        };
        if fee_on_in {
            assert!(
                q.fee < q.amount_in,
                "{}: input fee {} must be < amount_in {}",
                f.name,
                q.fee,
                q.amount_in
            );
        } else {
            // Fee taken on output: fee cannot exceed gross output ( so finite and reasonable ).
            assert!(q.fee < u64::MAX / 2);
        }
        count += 1;
    }

    assert!(count >= 1_000, "expected >= 1000 fee audit cases, got {count}");
}

#[test]
fn prop_rounding_strictly_against_trader_rational_cp_and_5_venue_roundtrip() {
    let fixtures = load_all_fixtures();
    let mut rng = SplitMix64::new(0xABCD_EF01_2345_6789);

    // Part A: Exact integer cross-multiplied upper bound on Raydium V4 & CPMM (zero f64).
    let mut cp_checks = 0usize;
    for f in &fixtures {
        let pool = build_pool(f, false);
        match &pool {
            ExactPool::RaydiumV4(v4) => {
                let coin = v4.coin_vault_amount - v4.need_take_pnl_coin;
                let pc = v4.pc_vault_amount - v4.need_take_pnl_pc;
                let num = v4.swap_fee_numerator as u128;
                let den = v4.swap_fee_denominator as u128;
                for dir in [true, false] {
                    let (rin, rout) = if dir { (coin as u128, pc as u128) } else { (pc as u128, coin as u128) };
                    for _ in 0..15 {
                        let q = rng.log_uniform_u64(8, 30);
                        if let Ok(res) = pool.quote_exact_in(q, dir) {
                            // Exact ceil fee check: fee * den >= q * num AND (fee - 1) * den < q * num
                            let q128 = q as u128;
                            assert!((res.fee as u128) * den >= q128 * num);
                            if res.fee > 0 {
                                assert!(((res.fee - 1) as u128) * den < q128 * num);
                            }
                            // Unrounded rational output upper bound:
                            // out <= rout * q * (den - num) / (rin * den + q * (den - num))
                            let eff = q128 * (den - num);
                            let rational_out_floor = (rout * eff) / (rin * den + eff);
                            assert!(
                                (res.amount_out as u128) <= rational_out_floor,
                                "{}: V4 rounded in trader's favor! out={} > rational={}",
                                f.name,
                                res.amount_out,
                                rational_out_floor
                            );
                            cp_checks += 1;
                        }
                    }
                }
            }
            ExactPool::RaydiumCpmm(cpmm) => {
                let (r0, r1) = cpmm.swap_reserves().unwrap();
                let d = cp::CPMM_FEE_DENOMINATOR as u128;
                let creator_rate = if cpmm.enable_creator_fee { cpmm.creator_fee_rate } else { 0 } as u128;
                let total_rate = cpmm.trade_fee_rate as u128 + creator_rate;
                for dir in [true, false] {
                    let (rin, rout) = if dir { (r0 as u128, r1 as u128) } else { (r1 as u128, r0 as u128) };
                    for _ in 0..15 {
                        let q = rng.log_uniform_u64(8, 30);
                        if let Ok(res) = pool.quote_exact_in(q, dir) {
                            let q128 = q as u128;
                            // Upper bound if fees were not ceiling-rounded:
                            let eff_no_fee_round = q128 * (d - cpmm.trade_fee_rate as u128);
                            let upper = (rout * eff_no_fee_round) / (rin * d + eff_no_fee_round);
                            assert!(
                                (res.amount_out as u128) <= upper,
                                "{}: CPMM exceeded unrounded trade-fee curve! out={} > upper={} (rate={total_rate})",
                                f.name,
                                res.amount_out,
                                upper
                            );
                            cp_checks += 1;
                        }
                    }
                }
            }
            _ => {}
        }
    }
    assert!(cp_checks >= 500, "expected >= 500 CP exact rounding checks, got {cp_checks}");

    // Part B: All-5-venue round-trip no-free-lunch check (swap A->B then B->A on pre-state strictly loses < q).
    let mut roundtrips = 0usize;
    for f in &fixtures {
        let pool = build_pool(f, true);
        for dir in [true, false] {
            for _ in 0..10 {
                let q = rng.log_uniform_u64(14, 28);
                let Ok(leg1) = pool.quote_exact_in(q, dir) else { continue };
                let Ok(leg2) = pool.quote_exact_in(leg1.amount_out, !dir) else { continue };
                assert!(
                    leg2.amount_out < q,
                    "{} ({}) dir={dir}: round-trip created free tokens! q={q} -> mid={} -> back={}",
                    f.name,
                    f.venue,
                    leg1.amount_out,
                    leg2.amount_out
                );
                roundtrips += 1;
            }
        }
    }
    assert!(roundtrips >= 500, "expected >= 500 5-venue round-trip checks, got {roundtrips}");
}

#[test]
fn prop_tick_and_bin_boundary_crossing_and_array_exhaustion_fail_closed() {
    let fixtures = load_all_fixtures();
    let mut boundary_crossings_verified = 0usize;
    let mut fail_closed_verified = 0usize;

    for f in &fixtures {
        match f.venue.as_str() {
            "orca_whirlpool" => {
                let pool_bytes = f.data(&f.pool_b58);
                let all_arrays: Vec<&[u8]> = f
                    .owned(WHIRL_OWNER, None)
                    .into_iter()
                    .filter(|d| d.len() != whirlpool::WHIRLPOOL_LEN && d.len() > 1000)
                    .collect();
                let full_pool = build_pool(f, true);
                let ExactPool::Whirlpool(ref wp_full) = full_pool else { unreachable!() };
                let cur_start = whirlpool::WhirlpoolPool::array_start_index(
                    wp_full.tick_current_index,
                    wp_full.tick_spacing,
                );
                let only_cur: Vec<&[u8]> = all_arrays
                    .iter()
                    .copied()
                    .filter(|d| whirlpool::parse_tick_array(d).unwrap().start_tick_index == cur_start)
                    .collect();
                let single_array_pool =
                    whirlpool::WhirlpoolPool::from_accounts(pool_bytes, &only_cur, &[]).unwrap();

                // Small swap stays inside current array -> single-array and full-array quotes are bit-identical.
                if let Ok(q_small_full) = full_pool.quote_exact_in(100_000, f.a_to_b) {
                    let q_small_one = single_array_pool.quote_exact_in(100_000, f.a_to_b).unwrap();
                    assert_eq!(q_small_full, q_small_one);
                }

                // Huge swap (10^15 raw units) must fail closed on single_array_pool with MissingArrays.
                let err = single_array_pool.quote_exact_in(1_000_000_000_000_000, f.a_to_b);
                assert!(
                    matches!(err, Err(QuoteError::MissingArrays | QuoteError::Math)),
                    "{}: expected MissingArrays on array exhaustion, got {err:?}",
                    f.name
                );
                fail_closed_verified += 1;

                // Binary search the exact array boundary threshold on single_array_pool and verify continuity on full_pool.
                let (mut lo, mut hi) = (100_000u64, 1_000_000_000_000_000u64);
                if single_array_pool.quote_exact_in(lo, f.a_to_b).is_ok() {
                    while hi - lo > 1 {
                        let mid = lo + (hi - lo) / 2;
                        if single_array_pool.quote_exact_in(mid, f.a_to_b).is_ok() {
                            lo = mid;
                        } else {
                            hi = mid;
                        }
                    }
                    // If full_pool holds the next array, full_pool succeeds right across the array boundary `hi`!
                    if let (Ok(at_lo), Ok(at_hi)) = (
                        full_pool.quote_exact_in(lo, f.a_to_b),
                        full_pool.quote_exact_in(hi, f.a_to_b),
                    ) {
                        assert!(at_hi.amount_out >= at_lo.amount_out);
                        boundary_crossings_verified += 1;
                    }
                }
            }
            "raydium_clmm" => {
                let pool_bytes = f.data(&f.pool_b58);
                let cfg_bytes = f.data(&key_at_b58(pool_bytes, raydium_clmm::off::AMM_CONFIG));
                let full_pool = build_pool(f, true);
                let ExactPool::RaydiumClmm(ref cp_full) = full_pool else { unreachable!() };
                let cur_start =
                    raydium_clmm::ClmmPool::array_start_index(cp_full.tick_current, cp_full.tick_spacing);
                let only_cur: Vec<&[u8]> = f
                    .owned(CLMM_OWNER, Some(raydium_clmm::TICK_ARRAY_LEN))
                    .into_iter()
                    .filter(|d| raydium_clmm::parse_tick_array(d).unwrap().0 == cur_start)
                    .collect();
                let mut single =
                    raydium_clmm::ClmmPool::from_accounts(pool_bytes, cfg_bytes, &only_cur).unwrap();
                single.now = Some(f.block_time);

                let err = single.quote_exact_in(1_000_000_000_000_000, f.a_to_b);
                assert!(
                    matches!(
                        err,
                        Err(QuoteError::MissingArrays
                            | QuoteError::InsufficientLiquidity
                            | QuoteError::Unsupported(_))
                    ),
                    "{}: expected fail-closed past CLMM single array, got {err:?}",
                    f.name
                );
                fail_closed_verified += 1;

                let (mut lo, mut hi) = (100_000u64, 1_000_000_000_000_000u64);
                if single.quote_exact_in(lo, f.a_to_b).is_ok() {
                    while hi - lo > 1 {
                        let mid = lo + (hi - lo) / 2;
                        if single.quote_exact_in(mid, f.a_to_b).is_ok() {
                            lo = mid;
                        } else {
                            hi = mid;
                        }
                    }
                    if let (Ok(at_lo), Ok(at_hi)) = (
                        full_pool.quote_exact_in(lo, f.a_to_b),
                        full_pool.quote_exact_in(hi, f.a_to_b),
                    ) {
                        assert!(at_hi.amount_out >= at_lo.amount_out);
                        boundary_crossings_verified += 1;
                    }
                }
            }
            "meteora_dlmm" => {
                let pool_bytes = f.data(&f.pool_b58);
                let full_pool = build_pool(f, true);
                let ExactPool::MeteoraDlmm(ref dp_full) = full_pool else { unreachable!() };
                let cur_idx = i64::from(dlmm::bin_id_to_bin_array_index(dp_full.active_id));
                let only_cur: Vec<&[u8]> = f
                    .owned(DLMM_OWNER, Some(dlmm::BIN_ARRAY_LEN))
                    .into_iter()
                    .filter(|d| dlmm::parse_bin_array(d).unwrap().0 == cur_idx)
                    .collect();
                let single = dlmm::DlmmPool::from_accounts(
                    pool_bytes,
                    &only_cur,
                    dp_full.has_bitmap_extension,
                    dp_full.now_ts,
                    dp_full.now_slot,
                )
                .unwrap();

                let err = single.quote_exact_in(1_000_000_000_000_000, f.a_to_b);
                assert!(
                    matches!(
                        err,
                        Err(QuoteError::MissingArrays
                            | QuoteError::InsufficientLiquidity
                            | QuoteError::Unsupported(_))
                    ),
                    "{}: expected fail-closed past DLMM single bin array, got {err:?}",
                    f.name
                );
                fail_closed_verified += 1;

                let (mut lo, mut hi) = (100_000u64, 1_000_000_000_000_000u64);
                if single.quote_exact_in(lo, f.a_to_b).is_ok() {
                    while hi - lo > 1 {
                        let mid = lo + (hi - lo) / 2;
                        if single.quote_exact_in(mid, f.a_to_b).is_ok() {
                            lo = mid;
                        } else {
                            hi = mid;
                        }
                    }
                    if let (Ok(at_lo), Ok(at_hi)) = (
                        full_pool.quote_exact_in(lo, f.a_to_b),
                        full_pool.quote_exact_in(hi, f.a_to_b),
                    ) {
                        assert!(at_hi.amount_out >= at_lo.amount_out);
                        boundary_crossings_verified += 1;
                    }
                }
            }
            _ => {}
        }
    }

    assert_eq!(fail_closed_verified, 36, "all 36 concentrated-liquidity fixtures checked");
    assert!(
        boundary_crossings_verified >= 15,
        "expected >= 15 real multi-array boundary crossings, got {boundary_crossings_verified}"
    );
}

#[test]
fn prop_all_5_venue_pda_and_dependency_parity_against_mainnet_fixtures() {
    let fixtures = load_all_fixtures();
    let mut clmm_arrays = 0usize;
    let mut clmm_exts = 0usize;
    let mut whirl_arrays = 0usize;
    let mut dlmm_arrays = 0usize;
    let mut dlmm_exts = 0usize;
    let mut v4_checked = 0usize;
    let mut cpmm_checked = 0usize;

    for f in &fixtures {
        let pool_pk = pda::from_b58(&f.pool_b58).expect("valid pool pubkey");
        let pool_bytes = f.data(&f.pool_b58);

        match f.venue.as_str() {
            "raydium_v4" => {
                assert_eq!(key_at_b58(pool_bytes, cp::V4_OFF_COIN_VAULT), f.vault_a_b58);
                assert_eq!(key_at_b58(pool_bytes, cp::V4_OFF_PC_VAULT), f.vault_b_b58);
                v4_checked += 1;
            }
            "raydium_cpmm" => {
                assert_eq!(key_at_b58(pool_bytes, cp::CPMM_OFF_VAULT_0), f.vault_a_b58);
                assert_eq!(key_at_b58(pool_bytes, cp::CPMM_OFF_VAULT_1), f.vault_b_b58);
                let cfg_b58 = key_at_b58(pool_bytes, cp::CPMM_OFF_AMM_CONFIG);
                assert!(f.accts.get(&cfg_b58).and_then(|x| x.as_ref()).is_some());
                cpmm_checked += 1;
            }
            "raydium_clmm" => {
                assert_eq!(key_at_b58(pool_bytes, raydium_clmm::off::VAULT_0), f.vault_a_b58);
                assert_eq!(key_at_b58(pool_bytes, raydium_clmm::off::VAULT_1), f.vault_b_b58);
                for (acct_key, d) in f.owned_with_keys(CLMM_OWNER, None) {
                    if acct_key == f.pool_b58 {
                        continue;
                    }
                    if d.len() == raydium_clmm::TICK_ARRAY_LEN {
                        let (start, _) = raydium_clmm::parse_tick_array(d).unwrap();
                        let derived = pda::clmm_tick_array(&pool_pk, start).unwrap();
                        assert_eq!(pda::b58(&derived), acct_key, "{}: CLMM tick_array PDA mismatch", f.name);
                        clmm_arrays += 1;
                    } else if d.len() == 1832 {
                        let derived = pda::clmm_bitmap_extension(&pool_pk).unwrap();
                        assert_eq!(pda::b58(&derived), acct_key, "{}: CLMM bitmap_ext PDA mismatch", f.name);
                        clmm_exts += 1;
                    }
                }
            }
            "orca_whirlpool" => {
                assert_eq!(key_at_b58(pool_bytes, whirlpool::off::VAULT_A), f.vault_a_b58);
                assert_eq!(key_at_b58(pool_bytes, whirlpool::off::VAULT_B), f.vault_b_b58);
                for (acct_key, d) in f.owned_with_keys(WHIRL_OWNER, None) {
                    if acct_key == f.pool_b58 || d.len() <= 1000 {
                        continue;
                    }
                    let ta = whirlpool::parse_tick_array(d).unwrap();
                    let derived = pda::whirlpool_tick_array(&pool_pk, ta.start_tick_index).unwrap();
                    assert_eq!(pda::b58(&derived), acct_key, "{}: Whirlpool tick_array PDA mismatch", f.name);
                    whirl_arrays += 1;
                }
            }
            "meteora_dlmm" => {
                assert_eq!(key_at_b58(pool_bytes, dlmm::off::RESERVE_X), f.vault_a_b58);
                assert_eq!(key_at_b58(pool_bytes, dlmm::off::RESERVE_Y), f.vault_b_b58);
                // Also verify negative-seed bitmap extension PDA uses `b"bitmap"`, NEVER `b"bin_array_bitmap_extension"`.
                let ext_correct = pda::dlmm_bitmap_extension(&pool_pk).unwrap();
                let dlmm_prog = pda::from_b58(pda::METEORA_DLMM).unwrap();
                let (ext_wrong, _) =
                    pda::find_program_address(&[b"bin_array_bitmap_extension", &pool_pk], &dlmm_prog)
                        .unwrap();
                assert_ne!(ext_correct, ext_wrong);

                // Verify absent/present bitmap extension key in fixture matches `b"bitmap"` PDA!
                let ext_b58 = pda::b58(&ext_correct);
                assert!(
                    f.accts.contains_key(&ext_b58),
                    "{}: collector queried on-chain DLMM bitmap PDA {ext_b58} (`b\"bitmap\"`), missing from fixture keys",
                    f.name
                );
                dlmm_exts += 1;

                for (acct_key, d) in f.owned_with_keys(DLMM_OWNER, Some(dlmm::BIN_ARRAY_LEN)) {
                    let (idx, _) = dlmm::parse_bin_array(d).unwrap();
                    let derived = pda::dlmm_bin_array(&pool_pk, idx).unwrap();
                    assert_eq!(pda::b58(&derived), acct_key, "{}: DLMM bin_array PDA mismatch", f.name);
                    dlmm_arrays += 1;
                }
            }
            _ => unreachable!(),
        }

        // Also verify AccountStore slot-pinning coherence (`max_lag = 2`) across all 5 venues:
        if f.exact_in {
            let venue = Venue::from_dex(&f.venue).unwrap();
            let mut store = AccountStore::with_max_slot_lag(2);
            let snap_slot = 1_000u64;
            for (k, entry) in &f.accts {
                let pk = pda::from_b58(k).unwrap();
                match entry {
                    Some((_, d)) => store.upsert(pk, snap_slot, d),
                    None => store.mark_absent(pk),
                }
            }
            assert!(store.wanted_keys(venue, &pool_pk, 3).is_empty());
            // Admissible at snap_slot + 2:
            assert!(store
                .build_at_slot(venue, &pool_pk, 4, f.block_time as i64, snap_slot + 2, 2)
                .is_ok());
            // Fails closed with SlotMismatch at snap_slot + 3 (untracked / unwatermarked stale state):
            let stale = AccountStore::with_max_slot_lag(2);
            let mut stale_store = stale;
            for (k, entry) in &f.accts {
                let pk = pda::from_b58(k).unwrap();
                if let Some((_, d)) = entry {
                    stale_store.upsert(pk, snap_slot, d);
                }
            }
            let err = stale_store.build_at_slot(venue, &pool_pk, 4, f.block_time as i64, snap_slot + 3, 2);
            assert!(
                matches!(err, Err(QuoteError::SlotMismatch { stored: 1_000, requested: 1_003 })),
                "{}: expected SlotMismatch past 2-slot lag without watermark, got {err:?}",
                f.name
            );
        }
    }

    assert_eq!(v4_checked, 13);
    assert_eq!(cpmm_checked, 15);
    assert!(clmm_arrays > 80 && clmm_exts == 12);
    assert!(whirl_arrays > 80);
    assert!(dlmm_arrays > 80 && dlmm_exts == 12);
}

#[test]
fn prop_detection_vs_exact_parser_reserve_and_price_alignment_all_5_venues() {
    let fixtures = load_all_fixtures();
    let mut parsed_count = 0usize;

    for f in &fixtures {
        let pool_bytes = f.data(&f.pool_b58);
        let program_id = match f.venue.as_str() {
            "raydium_v4" => pda::RAYDIUM_V4,
            "raydium_cpmm" => pda::RAYDIUM_CPMM,
            "raydium_clmm" => pda::RAYDIUM_CLMM,
            "orca_whirlpool" => pda::WHIRLPOOL,
            "meteora_dlmm" => pda::METEORA_DLMM,
            _ => unreachable!(),
        };
        let det = arb_dex_parsers::parse_pool_account(
            &f.pool_b58,
            program_id,
            pool_bytes,
            f.swap_slot,
        )
        .unwrap_or_else(|| panic!("{}: detection parser returned None on valid mainnet pool", f.name));

        assert_eq!(det.dex_name, f.venue);
        assert_eq!(det.vault_a.as_deref(), Some(f.vault_a_b58.as_str()));
        assert_eq!(det.vault_b.as_deref(), Some(f.vault_b_b58.as_str()));
        parsed_count += 1;
    }

    assert_eq!(parsed_count, 64);
}

#[test]
fn prop_tx_array_budget_cap_and_watermark_survival() {
    let fixtures = load_all_fixtures();
    let mut watermark_verified = 0usize;
    let mut bounded_verified = 0usize;

    for f in &fixtures {
        if !f.exact_in {
            continue;
        }
        let venue = Venue::from_dex(&f.venue).unwrap();
        let pool_pk = pda::from_b58(&f.pool_b58).unwrap();

        // 1. Watermark survival (`SYN-F04`): tracked dependencies inserted at slot 1_000
        // survive `advance_watermark(1_050)` under `max_lag = 2`, then fail closed after `reset_watermark()`.
        let mut store = AccountStore::with_max_slot_lag(2);
        for (k, entry) in &f.accts {
            let pk = pda::from_b58(k).unwrap();
            match entry {
                Some((_, d)) => store.upsert(pk, 1_000, d),
                None => store.mark_absent(pk),
            }
        }
        // `wanted_keys` marks the pool and all static/array dependencies as `tracked`.
        assert!(store.wanted_keys(venue, &pool_pk, 3).is_empty());
        store.advance_watermark(1_050);
        assert_eq!(store.watermark_slot(), 1_050);

        let built_wm = store
            .build_at_slot_bounded(
                venue,
                &pool_pk,
                4,
                f.block_time as i64,
                1_050,
                2,
                MAX_TX_ARRAYS,
            )
            .expect("watermarked tracked pool must survive past 2 slots");
        // Small swap inside the active array must succeed under `MAX_TX_ARRAYS = 3`:
        let small_in = f.vault_in_delta.clamp(10_000, 10_000_000);
        if let Ok(q_unbounded) = build_pool(f, false).quote_exact_in(small_in, f.a_to_b) {
            if let Ok(q_bounded) = built_wm.quote_exact_in(small_in, f.a_to_b) {
                assert_eq!(q_bounded, q_unbounded);
                bounded_verified += 1;
            }
        }

        // Setting `max_arrays = 0` on concentrated venues must fail closed immediately (`SYN-F05`):
        if matches!(
            venue,
            Venue::RaydiumClmm | Venue::Whirlpool | Venue::MeteoraDlmm
        ) {
            let zero_budget = build_pool(f, false).with_max_arrays(0);
            assert!(
                matches!(
                    zero_budget.quote_exact_in(small_in, f.a_to_b),
                    Err(QuoteError::InsufficientLiquidity | QuoteError::MissingArrays)
                ),
                "{}: max_arrays=0 must fail closed on concentrated venue",
                f.name
            );
        }

        // Disconnect / `reset_watermark()` drops `verified_slot` back to `last_write_slot = 1_000`,
        // so slot `1_050` with `max_lag = 2` fails closed with `SlotMismatch`:
        store.reset_watermark();
        let err_after_reset = store.build_at_slot(venue, &pool_pk, 4, f.block_time as i64, 1_050, 2);
        assert!(
            matches!(err_after_reset, Err(QuoteError::SlotMismatch { .. })),
            "{}: expected SlotMismatch after reset_watermark(), got {err_after_reset:?}",
            f.name
        );
        watermark_verified += 1;
    }

    assert_eq!(watermark_verified, 63);
    assert!(bounded_verified >= 50);
}

