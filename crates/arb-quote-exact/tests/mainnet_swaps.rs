//! Replays real mainnet swaps against `arb-quote-exact`.
//!
//! Each fixture (collected by `tools/quote_validation/collect.py`) holds
//! the pool + vaults + config + tick/bin arrays fetched in ONE
//! `getMultipleAccounts` call at slot S, and the first later transaction
//! that swapped on the pool whose vault *pre*-balances equal the
//! snapshot — i.e. the swap provably executed against that exact state.
//! Expected = vault deltas (input vault +, output vault −).
use std::collections::BTreeMap;
use std::path::Path;

use arb_quote_exact::*;
use base64::Engine;
use serde_json::Value;

struct Case {
    v: Value,
    accts: BTreeMap<String, Option<(String, Vec<u8>)>>,
}

impl Case {
    fn acct(&self, k: &str) -> Option<&(String, Vec<u8>)> {
        self.accts.get(k).and_then(|x| x.as_ref())
    }
    fn data(&self, k: &str) -> &[u8] {
        &self.acct(k).unwrap_or_else(|| panic!("account {k} missing")).1
    }
    fn s(&self, k: &str) -> &str {
        self.v[k].as_str().unwrap()
    }
    fn u(&self, k: &str) -> u64 {
        self.v[k].as_u64().unwrap()
    }
    fn owned(&self, owner: &str, len: Option<usize>) -> Vec<&[u8]> {
        self.accts
            .values()
            .flatten()
            .filter(|(o, d)| o == owner && len.map_or(true, |l| d.len() == l))
            .map(|(_, d)| d.as_slice())
            .collect()
    }
}

fn load(p: &Path) -> Case {
    let v: Value = serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap();
    let mut accts = BTreeMap::new();
    for (k, a) in v["accounts"].as_object().unwrap() {
        let e = if a.is_null() {
            None
        } else {
            let d = base64::engine::general_purpose::STANDARD
                .decode(a["data_b64"].as_str().unwrap())
                .unwrap();
            Some((a["owner"].as_str().unwrap().to_string(), d))
        };
        accts.insert(k.clone(), e);
    }
    Case { v, accts }
}

fn b58(k: [u8; 32]) -> String {
    // tiny base58 encoder (test-only; avoids an extra dependency)
    const A: &[u8] = b"123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";
    let mut digits: Vec<u8> = vec![];
    for &b in k.iter() {
        let mut carry = b as u32;
        for d in digits.iter_mut() {
            carry += (*d as u32) << 8;
            *d = (carry % 58) as u8;
            carry /= 58;
        }
        while carry > 0 {
            digits.push((carry % 58) as u8);
            carry /= 58;
        }
    }
    let mut s: String = k.iter().take_while(|&&b| b == 0).map(|_| '1').collect();
    s.extend(digits.iter().rev().map(|&d| A[d as usize] as char));
    s
}

fn key_at(d: &[u8], o: usize) -> String {
    b58(d[o..o + 32].try_into().unwrap())
}

const CLMM: &str = "CAMMCzo5YL8w4VFF8KVHrK22GGUsp5VTaW7grrKgrWqK";
const WHIRL: &str = "whirLbMiicVdio4qvUfM5KAg6Ct8VwpYzGff3uctyCc";
const DLMM: &str = "LBUZKhRxPF3XUpBCjp4YzTKgLccjZhTSDM9YuVaPwxo";

fn build(c: &Case) -> Result<ExactPool, QuoteError> {
    let pool = c.data(c.s("pool"));
    let va = spl_token_amount(c.data(c.s("vault_a"))).unwrap();
    let vb = spl_token_amount(c.data(c.s("vault_b"))).unwrap();
    match c.s("venue") {
        "raydium_v4" => Ok(ExactPool::RaydiumV4(cp::V4Pool::from_accounts(pool, va, vb)?)),
        "raydium_cpmm" => {
            let cfg = c.data(&key_at(pool, 8));
            let mut p = cp::CpmmPool::from_accounts(pool, cfg, va, vb)?;
            p.now = Some(c.u("block_time"));
            Ok(ExactPool::RaydiumCpmm(p))
        }
        "raydium_clmm" => {
            let cfg = c.data(&key_at(pool, raydium_clmm::off::AMM_CONFIG));
            let arrays = c.owned(CLMM, Some(raydium_clmm::TICK_ARRAY_LEN));
            let mut p = raydium_clmm::ClmmPool::from_accounts(pool, cfg, &arrays)?;
            p.now = Some(c.u("block_time"));
            Ok(ExactPool::RaydiumClmm(p))
        }
        "orca_whirlpool" => {
            let arrays: Vec<&[u8]> = c
                .owned(WHIRL, None)
                .into_iter()
                .filter(|d| d.len() != whirlpool::WHIRLPOOL_LEN && d.len() > 1000)
                .collect();
            let p0 = whirlpool::WhirlpoolPool::from_accounts(pool, &arrays, &[])?;
            // The collector requested the ±4 array PDAs around the current
            // one; those that came back null do not exist on chain.
            let n = whirlpool::TICKS_PER_ARRAY * i32::from(p0.tick_spacing);
            let cur = whirlpool::WhirlpoolPool::array_start_index(p0.tick_current_index, p0.tick_spacing);
            let empty: Vec<i32> = (-4..=4)
                .map(|k| cur + k * n)
                .filter(|s| !p0.arrays.contains_key(s))
                .collect();
            Ok(ExactPool::Whirlpool(whirlpool::WhirlpoolPool::from_accounts(pool, &arrays, &empty)?))
        }
        "meteora_dlmm" => {
            let arrays = c.owned(DLMM, Some(dlmm::BIN_ARRAY_LEN));
            let has_ext = c
                .owned(DLMM, None)
                .iter()
                .any(|d| d.len() != dlmm::BIN_ARRAY_LEN && d.len() != dlmm::LB_PAIR_LEN);
            Ok(ExactPool::MeteoraDlmm(dlmm::DlmmPool::from_accounts(
                pool,
                &arrays,
                has_ext,
                c.u("block_time") as i64,
                c.u("swap_slot"),
            )?))
        }
        v => panic!("venue {v}"),
    }
}

#[derive(Default, Debug)]
struct Tally {
    exact: u32,
    mismatch: u32,
    max_err: u64,
    unsupported: Vec<String>,
    skipped_exact_out: u32,
    partial_fill: u32,
}

fn hex(s: &str) -> Vec<u8> {
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}

#[test]
fn mainnet_swaps_reproduce_bit_exact() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/mainnet");
    let mut files: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()).collect();
    files.sort();
    let mut by_venue: BTreeMap<String, Tally> = BTreeMap::new();
    let mut failures = vec![];
    for f in &files {
        if f.extension().map_or(true, |e| e != "json") {
            continue;
        }
        let c = load(f);
        let t = by_venue.entry(c.s("venue").to_string()).or_default();
        if c.v["exact_in"].as_bool() != Some(true) {
            t.skipped_exact_out += 1;
            continue;
        }
        let a_to_b = c.v["a_to_b"].as_bool().unwrap();
        let amount_in = c.u("vault_in_delta");
        let expected = c.u("vault_out_delta");
        let name = f.file_name().unwrap().to_string_lossy().to_string();
        // CLMM / Whirlpool swaps may carry a binding sqrt_price_limit
        // (ix data: amount u64 @8, limit u128 @24) → partial fill; then
        // replay the *instruction* (specified amount + limit) and check
        // both consumed input and output.
        let ix = hex(c.s("ix_data_hex"));
        let limited = match c.s("venue") {
            "raydium_clmm" | "orca_whirlpool" if ix.len() >= 40 => {
                let amt = u64::from_le_bytes(ix[8..16].try_into().unwrap());
                let lim = u128::from_le_bytes(ix[24..40].try_into().unwrap());
                (amt != amount_in).then_some((amt, lim))
            }
            _ => None,
        };
        let res = build(&c).and_then(|p| match (limited, &p) {
            (Some((amt, lim)), ExactPool::RaydiumClmm(x)) => x.quote_exact_in_with_limit(amt, a_to_b, lim),
            (Some((amt, lim)), ExactPool::Whirlpool(x)) => x.quote_exact_in_with_limit(amt, a_to_b, lim),
            _ => p.quote_exact_in(amount_in, a_to_b),
        });
        if limited.is_some() {
            t.partial_fill += 1;
        }
        match res {
            Ok(q) => {
                if q.amount_in != amount_in {
                    failures.push(format!("{name}: consumed {} != vault_in {amount_in}", q.amount_in));
                }
                let err = q.amount_out.abs_diff(expected);
                t.max_err = t.max_err.max(err);
                if err == 0 {
                    t.exact += 1;
                } else {
                    t.mismatch += 1;
                    failures.push(format!("{name}: in={amount_in} a_to_b={a_to_b} quote={} actual={expected} diff={}", q.amount_out, q.amount_out as i128 - expected as i128));
                }
            }
            Err(e) => t.unsupported.push(format!("{name}: {e:?}")),
        }
    }
    for (v, t) in &by_venue {
        eprintln!(
            "[exact-quote] {v:15} exact={} (price-limited partial fills: {}) mismatch={} max_err={} fail_closed={} exact_out_skipped={}",
            t.exact, t.partial_fill, t.mismatch, t.max_err, t.unsupported.len(), t.skipped_exact_out
        );
        for u in &t.unsupported {
            eprintln!("    fail-closed {u}");
        }
    }
    for f in &failures {
        eprintln!("    MISMATCH {f}");
    }
    assert!(failures.is_empty(), "{} mismatching swaps", failures.len());
}

/// The live `AccountStore` (PDA derivation + dependency discovery) must
/// rebuild the very same quoter from the fixture accounts: feed it every
/// fixture account, mark requested-but-null keys absent, and requote.
#[test]
fn account_store_rebuilds_fixture_pools() {
    use arb_quote_exact::pda;
    use arb_quote_exact::store::{AccountStore, Venue};
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/mainnet");
    let mut n = 0;
    for f in std::fs::read_dir(&dir).unwrap() {
        let path = f.unwrap().path();
        let c = load(&path);
        if c.v.get("exact_in").and_then(|v| v.as_bool()) != Some(true) {
            continue;
        }
        let venue = Venue::from_dex(c.s("venue")).unwrap();
        let mut st = AccountStore::new();
        for (k, a) in &c.accts {
            let key = pda::from_b58(k).unwrap();
            match a {
                Some((_, d)) => st.upsert(key, 1, d),
                None => st.mark_absent(key),
            }
        }
        let pool = pda::from_b58(c.s("pool")).unwrap();
        // collector fetched ±4 arrays; every ±3 dependency must be known
        let wanted = st.wanted_keys(venue, &pool, 3);
        assert!(wanted.is_empty(), "{}: PDA/dependency mismatch, unknown {:?}", path.display(),
            wanted.iter().map(pda::b58).collect::<Vec<_>>());
        let a = build(&c).and_then(|p| p.quote_exact_in(c.u("vault_in_delta"), c.v["a_to_b"].as_bool().unwrap()));
        let b = st
            .build(venue, &pool, 4, c.u("block_time") as i64, c.u("swap_slot"))
            .and_then(|p| p.quote_exact_in(c.u("vault_in_delta"), c.v["a_to_b"].as_bool().unwrap()));
        // Whirlpool: the store only treats null-fetched PDAs as empty, as the test builder does
        assert_eq!(a.ok().map(|q| q.amount_out), b.ok().map(|q| q.amount_out), "{}", path.display());
        n += 1;
    }
    assert!(n > 40);
}

#[test]
fn mainnet_virtual_swaps_concentrated_match_and_move_price() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/mainnet");
    let mut files: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()).collect();
    files.sort();
    let mut tested_clmm = 0usize;
    let mut tested_whirl = 0usize;
    let mut tested_dlmm = 0usize;
    for f in &files {
        if f.extension().map_or(true, |e| e != "json") {
            continue;
        }
        let c = load(f);
        if c.v.get("exact_in").and_then(|v| v.as_bool()) != Some(true) {
            continue;
        }
        let ix = hex(c.s("ix_data_hex"));
        let a_to_b = c.v["a_to_b"].as_bool().unwrap();
        let amount_in = c.u("vault_in_delta");
        let is_limited = matches!(c.s("venue"), "raydium_clmm" | "orca_whirlpool")
            && ix.len() >= 40
            && u64::from_le_bytes(ix[8..16].try_into().unwrap()) != amount_in;
        if is_limited {
            continue;
        }
        match build(&c) {
            Ok(ExactPool::RaydiumClmm(p)) => {
                if let Ok((virt, qv)) = p.apply_virtual_swap_exact_in(amount_in, a_to_b, 3) {
                    let q0 = p.quote_exact_in_bounded(amount_in, a_to_b, 3).unwrap();
                    assert_eq!(qv, q0);
                    if a_to_b {
                        assert!(virt.sqrt_price_x64 <= p.sqrt_price_x64);
                    } else {
                        assert!(virt.sqrt_price_x64 >= p.sqrt_price_x64);
                    }
                    tested_clmm += 1;
                }
            }
            Ok(ExactPool::Whirlpool(p)) => {
                if let Ok((virt, qv)) = p.apply_virtual_swap_exact_in(amount_in, a_to_b, 3) {
                    let q0 = p.quote_exact_in_bounded(amount_in, a_to_b, 3).unwrap();
                    assert_eq!(qv, q0);
                    if a_to_b {
                        assert!(virt.sqrt_price <= p.sqrt_price);
                    } else {
                        assert!(virt.sqrt_price >= p.sqrt_price);
                    }
                    tested_whirl += 1;
                }
            }
            Ok(ExactPool::MeteoraDlmm(p)) => {
                if let Ok((virt, qv)) = p.apply_virtual_swap_exact_in(amount_in, a_to_b, 3) {
                    let q0 = p.quote_exact_in_bounded(amount_in, a_to_b, 3).unwrap();
                    assert_eq!(qv, q0);
                    if a_to_b {
                        assert!(virt.active_id <= p.active_id);
                    } else {
                        assert!(virt.active_id >= p.active_id);
                    }
                    tested_dlmm += 1;
                }
            }
            _ => {}
        }
    }
    assert!(tested_clmm > 0 && tested_whirl > 0 && tested_dlmm > 0,
        "clmm={tested_clmm} whirl={tested_whirl} dlmm={tested_dlmm}");
}
