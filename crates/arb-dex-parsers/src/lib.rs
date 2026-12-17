//! arb-dex-parsers — Binary account parsers for 6 Solana DEX protocols.
//!
//! Source: V3 Implémentation en Rust.rs L10035-13071 (audité, 0 bug)
//!
//! Each DEX stores pool data differently on-chain. These parsers decode
//! the raw account bytes into a unified ParsedPool struct.
//!
//! Supported (parsed + subscribed): Raydium V4, Raydium CLMM, Raydium
//!            CPMM, Orca Whirlpool, Meteora DLMM, PumpSwap + SPL Token
//!            vaults.
//!
//! Not yet parsed (program id defined for future use, deliberately
//! omitted from [`all_program_ids`] to avoid paying ingestion
//! bandwidth for accounts we cannot decode — see the NOTE next to
//! [`METEORA_POOLS_PROGRAM`]): Meteora Pools (dynamic vault pools).

pub mod helpers;
pub mod raydium_v4;
pub mod raydium_clmm;
pub mod orca_whirlpool;
pub mod meteora_dlmm;
pub mod pumpswap;
pub mod raydium_cpmm;
pub mod spl_token;
pub mod tick_array;

pub use helpers::{read_pubkey_bs58, read_u64_le, read_u128_le, read_u16_le, read_i32_le};

// ── Program IDs ──

pub const RAYDIUM_V4_PROGRAM: &str = "675kPX9MHTjS2zt1qfr1NYHuzeLXfQM9H24wFSUt1Mp8";
pub const RAYDIUM_CLMM_PROGRAM: &str = "CAMMCzo5YL8w4VFF8KVHrK22GGUsp5VTaW7grrKgrWqK";
pub const RAYDIUM_CPMM_PROGRAM: &str = "CPMMoo8L3F4NbTegBCKVNunggL7H1ZpdTHKxQB5qKP1C";
pub const ORCA_WHIRLPOOL_PROGRAM: &str = "whirLbMiicVdio4qvUfM5KAg6Ct8VwpYzGff3uctyCc";
pub const METEORA_DLMM_PROGRAM: &str = "LBUZKhRxPF3XUpBCjp4YzTKgLccjZhTSDM9YuVaPwxo";
pub const METEORA_POOLS_PROGRAM: &str = "Eo7WjKq67rjJQSZxS6z3YkapzY3eMj6Xy8X5EQVn5UaB";
pub const PUMPSWAP_PROGRAM: &str = "pAMMBay6oceH9fJKBRHGP5D4bD4sWpmSwMn52FMfXEA";
pub const SPL_TOKEN_PROGRAM: &str = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA";

// ── Pool types ──

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PoolType {
    ConstantProduct,
    ConcentratedLiq,
    BinLiquidity,
}

// ── Parsed pool ──

/// [AUDIT #2] Initialized-tick data for CLMM pools.
///
/// `ticks` is sorted ascending by index; each entry is
/// `(tick_index, liquidity_net)` using the Uniswap V3 convention
/// (signed ΔL applied when the price crosses the tick left→right).
/// Populated once tick-array account subscriptions land (Sprint 7
/// parser work); `None` on `ParsedPool`/empty `ticks` means the swap
/// math falls back to the single-range approximation.
#[derive(Debug, Clone, Default)]
pub struct ClmmTickData {
    pub tick_spacing: u16,
    /// Sorted `(tick_index, liquidity_net)` across all known arrays.
    pub ticks: Vec<(i32, i128)>,
    /// `Some(start_tick_index)` only on tick-array *envelopes* (a parsed
    /// tick-array account forwarded by the stream) — identifies which
    /// array the `ticks` payload replaces. `None` on pool-sourced data.
    pub array_start: Option<i32>,
}

#[derive(Debug, Clone)]
pub struct ParsedPool {
    pub pool_address: String,
    pub dex_name: &'static str,
    pub token_a_mint: String,
    pub token_b_mint: String,
    pub reserve_a: u64,
    pub reserve_b: u64,
    pub fee_rate_bps: u16,
    /// [AUDIT-4 P1.1] Fee in millionths (1e-6 units) — full-precision
    /// counterpart of `fee_rate_bps`. Whirlpool's on-chain `fee_rate` is
    /// already in 1e-6 units ("hundredths of a bip"), so pools with
    /// fee < 1 bps (e.g. raw=50 → 0.5 bps) are no longer truncated to 0.
    /// Consumers converting to f64 MUST use `fee_ppm as f64 / 1e6`.
    pub fee_ppm: u32,
    /// [AUDIT-4 P1.1b] `amm_config` pubkey for CPMM (@8) / CLMM (@9)
    /// `PoolState` accounts — its `trade_fee_rate` overrides the
    /// heuristic `fee_rate_bps` once the config account lands. `None`
    /// for venues without a separate config account.
    pub amm_config: Option<String>,
    pub pool_type: PoolType,
    pub vault_a: Option<String>,
    pub vault_b: Option<String>,
    pub slot: u64,
    pub sqrt_price_x64: Option<u128>, // B1: CLMM pools only (Q64.64 fixed-point)
    pub liquidity: Option<u128>,      // B1: CLMM pools only (active liquidity)
    /// [AUDIT #2] Initialized ticks for multi-range CLMM swap math.
    pub clmm_tick_data: Option<ClmmTickData>,
    /// [AUDIT-FIX DLMM] Active bin id (LbPair @76) — the only bin whose
    /// price `(1 + bin_step/10_000)^active_id` is guaranteed on-chain.
    /// `None` for non-DLMM pools.
    pub active_id: Option<i32>,
    /// [AUDIT-FIX DLMM] Bin step in basis points (LbPair @80).
    pub bin_step: Option<u16>,
    /// [V4-FIX] Amounts to subtract from the raw vault balances
    /// (`vault_a`, `vault_b`) to obtain swap reserves. Raydium V4:
    /// `(need_take_pnl_coin, need_take_pnl_pc)` — the program prices
    /// swaps on `vault − need_take_pnl`. `(0, 0)` for every other venue.
    pub vault_deduct: (u64, u64),
}

// ── [JX/M5 PROD 2026-04-27 PHASE G' — GR1] Drop diagnostic ──
//
// The Frankfurt soak (T+1h55) showed only 19.7 % of incoming gRPC pool
// updates reach `Some(ParsedPool)`. The remaining 80 % return `None`
// silently — we have no idea which program IDs they belong to. This
// counter records, per `owner`, how many times we hit the `_ => None`
// fall-through, plus a separate counter for "owner matched but parser
// returned None" (data layout mismatch). Operators can dump the top-N
// via `drain_drop_stats()` to decide which parsers to add or fix.
//
// The implementation uses `OnceLock<Mutex<BTreeMap<…>>>`. The mutex
// is contended on every drop (≈ 80 % of updates) but the critical
// section is a `+= 1` on a primitive integer, so the lock-free
// alternative would be premature optimisation. If profiling shows
// this hot, swap to `DashMap` or sharded counters.

use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};

/// Drop categories tracked separately so the operator can tell
/// "we don't know this program" from "we know it but parsing failed".
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum DropCategory {
    /// `parse_account`'s `_ => None` fall-through (program ID not in
    /// our dispatch).
    UnknownOwner,
    /// Owner matched, parser returned `None` (data layout / size
    /// mismatch, sentinel data, etc.).
    ParserFailed,
}

fn drop_table() -> &'static Mutex<BTreeMap<(DropCategory, String), u64>> {
    static TABLE: OnceLock<Mutex<BTreeMap<(DropCategory, String), u64>>> = OnceLock::new();
    TABLE.get_or_init(|| Mutex::new(BTreeMap::new()))
}

#[inline]
fn record_drop(cat: DropCategory, owner: &str) {
    if let Ok(mut t) = drop_table().lock() {
        *t.entry((cat, owner.to_string())).or_insert(0) += 1;
    }
}

/// Return the current drop counters and **leave the table intact**.
/// Callers that want to clear the counters should use
/// [`drain_drop_stats`] instead. Returned tuples are sorted by count
/// descending, ties broken by `(category, owner)`.
pub fn snapshot_drop_stats() -> Vec<(DropCategory, String, u64)> {
    let t = match drop_table().lock() {
        Ok(g) => g,
        Err(_) => return Vec::new(),
    };
    let mut v: Vec<_> = t
        .iter()
        .map(|((c, o), n)| (*c, o.clone(), *n))
        .collect();
    v.sort_by(|a, b| b.2.cmp(&a.2));
    v
}

/// Atomically read **and clear** the drop counters. Use this to emit
/// a periodic log of "the top-N un-parsed program IDs since last drain"
/// without doing the diff yourself.
pub fn drain_drop_stats() -> Vec<(DropCategory, String, u64)> {
    let mut v: Vec<(DropCategory, String, u64)> = match drop_table().lock() {
        Ok(mut t) => {
            // Read + clear under the same critical section so we don't
            // lose drops that arrive between the read and the clear.
            let snapshot: Vec<_> = t
                .iter()
                .map(|((c, o), n)| (*c, o.clone(), *n))
                .collect();
            t.clear();
            snapshot
        }
        Err(_) => return Vec::new(),
    };
    v.sort_by(|a, b| b.2.cmp(&a.2));
    v
}

/// Total number of `parse_account` calls that returned `None` since
/// last drain. Cheap convenience over [`snapshot_drop_stats`].
pub fn total_drops() -> u64 {
    drop_table()
        .lock()
        .map(|t| t.values().copied().sum())
        .unwrap_or(0)
}

/// Route account data to the correct parser based on owner program ID.
///
/// [JX/M5 PROD 2026-04-27 PHASE G' — GR1 fix] Every `None` return is
/// recorded into the per-owner drop table so operators can quantify
/// what they are missing. See [`snapshot_drop_stats`].
pub fn parse_account(owner: &str, pubkey: &str, data: &[u8], slot: u64) -> Option<ParsedPool> {
    let parsed = match owner {
        RAYDIUM_V4_PROGRAM => raydium_v4::parse(pubkey, data, slot),
        RAYDIUM_CLMM_PROGRAM => raydium_clmm::parse(pubkey, data, slot),
        RAYDIUM_CPMM_PROGRAM => raydium_cpmm::parse(pubkey, data, slot),
        ORCA_WHIRLPOOL_PROGRAM => orca_whirlpool::parse(pubkey, data, slot),
        // NOTE: METEORA_POOLS_PROGRAM (dynamic vault pools) is NOT parsed —
        // its `Pool` layout differs from `LbPair` and always fails the
        // DLMM discriminator. The program id is deliberately left out of
        // `all_program_ids` so we don't pay ingestion bandwidth for
        // unparsable accounts. A dedicated parser can re-add it.
        METEORA_DLMM_PROGRAM => meteora_dlmm::parse(pubkey, data, slot),
        PUMPSWAP_PROGRAM => pumpswap::parse(pubkey, data, slot),
        _ => {
            record_drop(DropCategory::UnknownOwner, owner);
            return None;
        }
    };
    if parsed.is_none() {
        record_drop(DropCategory::ParserFailed, owner);
    }
    parsed
}

/// [AUDIT-4 P1.1b] Anchor `AmmConfig` discriminator
/// `sha256("account:AmmConfig")[..8]` — shared by the Raydium CPMM and
/// CLMM programs (verified against `arb_quote_exact::{cp,raydium_clmm}`
/// constants, identical bytes).
const AMM_CONFIG_DISC: [u8; 8] = [218, 244, 33, 104, 203, 203, 43, 111];

/// [AUDIT-4 P1.1b] Extract `trade_fee_rate` (1e-6 units) from a Raydium
/// `AmmConfig` account owned by the CPMM or CLMM program.
///
/// Layout source of truth is `arb_quote_exact` (kept inline here so
/// this crate stays free of that dependency):
/// * CPMM `AmmConfig`: `trade_fee_rate u64 @12` (`cp.rs`), min len 116.
/// * CLMM `AmmConfig`: `trade_fee_rate u32 @47` (`raydium_clmm::off`),
///   min len 57.
///
/// `None` for any other owner, wrong discriminator, or truncated data.
pub fn parse_amm_config_fee_ppm(owner_program: &str, data: &[u8]) -> Option<u32> {
    if data.len() < 8 || data[..8] != AMM_CONFIG_DISC {
        return None;
    }
    match owner_program {
        RAYDIUM_CPMM_PROGRAM => {
            if data.len() < 116 {
                return None;
            }
            let trade_rate = u64::from_le_bytes(data[12..20].try_into().ok()?);
            trade_rate.try_into().ok()
        }
        RAYDIUM_CLMM_PROGRAM => {
            if data.len() < 57 {
                return None;
            }
            Some(u32::from_le_bytes(data[47..51].try_into().ok()?))
        }
        _ => None,
    }
}

/// Effective fee rate (`1e-6` ppm) for a Raydium CPMM pool given its `AmmConfig`
/// bytes and `PoolState.enable_creator_fee` (`pool[390] != 0`): matches on-chain
/// `raydium-cp-swap` (`arb_quote_exact::cp::CpmmPool`), adding `creator_fee_rate`
/// (`u64 @108`) ONLY when `enable_creator_fee` is enabled on the pool.
pub fn parse_cpmm_effective_fee_ppm(amm_config_data: &[u8], enable_creator_fee: bool) -> Option<u32> {
    if amm_config_data.len() < 116 || amm_config_data[..8] != AMM_CONFIG_DISC {
        return None;
    }
    let trade_rate = u64::from_le_bytes(amm_config_data[12..20].try_into().ok()?);
    let creator_rate = if enable_creator_fee {
        u64::from_le_bytes(amm_config_data[108..116].try_into().ok()?)
    } else {
        0
    };
    trade_rate.saturating_add(creator_rate).try_into().ok()
}

/// Detect when an on-chain pool account belonging to one of the 5 Direct-CPI
/// DEX programs carries a valid pool layout/discriminator that has transitioned
/// into a non-swappable state (`liquidity == 0` on CLMM/Whirlpool, or disabled
/// status bits on V4/CPMM/CLMM/DLMM). Used by Geyser ingestion to evict stale
/// pre-swap pool entries immediately instead of keeping stale prices for 60s.
pub fn is_deactivated_or_zero_liquidity_pool(owner: &str, data: &[u8]) -> bool {
    const CLMM_CPMM_POOL_DISC: [u8; 8] = [0xf7, 0xed, 0xe3, 0xf5, 0xd7, 0xc3, 0xde, 0x46];
    const WHIRLPOOL_DISC: [u8; 8] = [0x3f, 0x95, 0xd1, 0x0c, 0xe1, 0x80, 0x63, 0x09];
    const LBPAIR_DISC: [u8; 8] = [0x21, 0x0b, 0x31, 0x62, 0xb5, 0x65, 0xb1, 0x0d];

    match owner {
        RAYDIUM_CLMM_PROGRAM => {
            if data.len() < 390 || data[..8] != CLMM_CPMM_POOL_DISC {
                return false;
            }
            let swap_disabled = (data[389] & (1 << 4)) != 0;
            let liq = helpers::read_u128_le(data, 237).unwrap_or(0);
            let sp = helpers::read_u128_le(data, 253).unwrap_or(0);
            swap_disabled || liq == 0 || sp == 0
        }
        ORCA_WHIRLPOOL_PROGRAM => {
            if data.len() < 245 || data[..8] != WHIRLPOOL_DISC {
                return false;
            }
            let liq = helpers::read_u128_le(data, 49).unwrap_or(0);
            let sp = helpers::read_u128_le(data, 65).unwrap_or(0);
            liq == 0 || sp == 0
        }
        METEORA_DLMM_PROGRAM => {
            if data.len() < 232 || data[..8] != LBPAIR_DISC {
                return false;
            }
            data[82] != 0
        }
        RAYDIUM_CPMM_PROGRAM => {
            if data.len() < 637 || data[..8] != CLMM_CPMM_POOL_DISC {
                return false;
            }
            (data[329] & 0b0000_0100) != 0
        }
        RAYDIUM_V4_PROGRAM => {
            if data.len() != raydium_v4::AMM_INFO_LEN {
                return false;
            }
            let status = helpers::read_u64_le(data, raydium_v4::OFF_STATUS).unwrap_or(0);
            let state = helpers::read_u64_le(data, raydium_v4::OFF_STATE).unwrap_or(0);
            state == 0 || (status != 1 && status != 6)
        }
        PUMPSWAP_PROGRAM => {
            if data.len() < pumpswap::MIN_LEN || data[..8] != pumpswap::POOL_DISC {
                return false;
            }
            helpers::read_u64_le(data, 203).unwrap_or(0) == 0
        }
        _ => false,
    }
}

/// Convenience pool-first entry point `(pubkey, owner, data, slot)` delegating
/// to [`parse_account`].
#[inline]
pub fn parse_pool_account(
    pubkey: &str,
    owner: &str,
    data: &[u8],
    slot: u64,
) -> Option<ParsedPool> {
    parse_account(owner, pubkey, data, slot)
}

/// All program IDs we subscribe to via Yellowstone.
pub fn all_program_ids() -> Vec<&'static str> {
    vec![
        RAYDIUM_V4_PROGRAM,
        RAYDIUM_CLMM_PROGRAM,
        RAYDIUM_CPMM_PROGRAM,
        ORCA_WHIRLPOOL_PROGRAM,
        METEORA_DLMM_PROGRAM,
        PUMPSWAP_PROGRAM,
    ]
}

/// Program IDs scoped to `scanner.dexes` when non-empty (falling back to
/// [`all_program_ids`] when `dexes` is empty or matches no supported parser).
/// Prevents unrequested high-churn valuation venues (`pumpswap`) from flooding
/// Geyser stream windows and exhausting `MAX_VAULT_WATCH_ACCOUNTS`.
pub fn program_ids_for_dexes(dexes: &[String]) -> Vec<&'static str> {
    if dexes.is_empty() {
        return all_program_ids();
    }
    let mut out: Vec<&'static str> = Vec::with_capacity(6);
    for d in dexes {
        let prog = match d.as_str() {
            "raydium_v4" => Some(RAYDIUM_V4_PROGRAM),
            "raydium_clmm" => Some(RAYDIUM_CLMM_PROGRAM),
            "raydium_cpmm" => Some(RAYDIUM_CPMM_PROGRAM),
            "orca_whirlpool" => Some(ORCA_WHIRLPOOL_PROGRAM),
            "meteora_dlmm" => Some(METEORA_DLMM_PROGRAM),
            "pumpswap" => Some(PUMPSWAP_PROGRAM),
            _ => None,
        };
        if let Some(p) = prog {
            if !out.contains(&p) {
                out.push(p);
            }
        }
    }
    if out.is_empty() {
        all_program_ids()
    } else {
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `all_program_ids()` lists every DEX program we actually parse and
    /// subscribe to. Meteora Pools (`METEORA_POOLS_PROGRAM`) is defined as
    /// a constant for future use but deliberately NOT registered (its
    /// `Pool` layout differs from `LbPair` and would always fail the DLMM
    /// discriminator — see the NOTE in [`parse_account`]). PumpSwap is the
    /// 6th entry; the count must stay in sync with the parsers wired in
    /// `parse_account`'s match.
    #[test]
    fn test_program_ids_count() {
        assert_eq!(all_program_ids().len(), 6);
    }

    /// Cross-check: every program id in `all_program_ids()` is also
    /// dispatched in `parse_account` (no subscribed program left without
    /// a parser — that would silently drop every account of that venue).
    #[test]
    fn test_all_subscribed_programs_have_parser() {
        let subscribed = all_program_ids();
        // METEORA_POOLS_PROGRAM is the only constant that is intentionally
        // NOT in `all_program_ids()`; if it ever gets added back, a
        // dedicated parser must be wired in `parse_account` first.
        assert!(
            !subscribed.contains(&METEORA_POOLS_PROGRAM),
            "METEORA_POOLS_PROGRAM must not be subscribed until a parser exists"
        );
        // PumpSwap is the most recently added venue — guard against
        // accidental removal.
        assert!(subscribed.contains(&PUMPSWAP_PROGRAM));
    }

    #[test]
    fn test_parse_unknown_owner_returns_none() {
        assert!(parse_account("unknown_program", "pool1", &[0u8; 100], 0).is_none());
    }

    /// [JX/M5 PROD 2026-04-27 PHASE G' — GR1] Calling `parse_account`
    /// with an unknown owner records a drop in the `UnknownOwner`
    /// category and `total_drops` reflects it.
    #[test]
    fn test_g_gr1_unknown_owner_is_counted() {
        // Use a unique owner string per test to avoid cross-test pollution
        // of the global drop table (tests run in parallel and share the
        // OnceLock-backed counter).
        let owner = "g_gr1_test_unknown_owner_aXyZ";
        let before = snapshot_drop_stats()
            .iter()
            .filter(|(c, o, _)| *c == DropCategory::UnknownOwner && o == owner)
            .map(|(_, _, n)| *n)
            .next()
            .unwrap_or(0);
        for _ in 0..3 {
            assert!(parse_account(owner, "p", &[0u8; 100], 0).is_none());
        }
        let after = snapshot_drop_stats()
            .iter()
            .filter(|(c, o, _)| *c == DropCategory::UnknownOwner && o == owner)
            .map(|(_, _, n)| *n)
            .next()
            .unwrap_or(0);
        assert!(
            after - before >= 3,
            "at least 3 unknown-owner drops must be recorded (got {})",
            after - before
        );
    }

    /// [JX/M5 PROD 2026-04-27 PHASE G' — GR1] Calling a known parser
    /// with too-short data returns `None` and records a drop in the
    /// `ParserFailed` category, **not** `UnknownOwner`.
    #[test]
    fn test_g_gr1_parser_failure_is_counted_separately() {
        // Use the real Raydium V4 program ID; pass too-short data so the
        // parser is forced to return None. `>= 1` keeps the assertion race-free
        // when parallel unit tests also exercise `RAYDIUM_V4_PROGRAM`.
        let owner = RAYDIUM_V4_PROGRAM;
        let before = snapshot_drop_stats()
            .iter()
            .filter(|(c, o, _)| *c == DropCategory::ParserFailed && o == owner)
            .map(|(_, _, n)| *n)
            .next()
            .unwrap_or(0);
        assert!(parse_account(owner, "p", &[0u8; 8], 0).is_none());
        let after = snapshot_drop_stats()
            .iter()
            .filter(|(c, o, _)| *c == DropCategory::ParserFailed && o == owner)
            .map(|(_, _, n)| *n)
            .next()
            .unwrap_or(0);
        assert!(
            after - before >= 1,
            "ParserFailed drop must be recorded (delta={})",
            after - before
        );
    }

    #[test]
    fn test_parse_too_short_data_returns_none() {
        assert!(parse_account(RAYDIUM_V4_PROGRAM, "pool1", &[0u8; 10], 0).is_none());
    }

    /// [AUDIT-4 P1.1b] `parse_amm_config_fee_ppm` reads the real
    /// `trade_fee_rate` from both AmmConfig layouts sharing the
    /// `sha256("account:AmmConfig")` discriminator:
    /// CPMM u64@12, CLMM u32@47.
    #[test]
    fn test_parse_amm_config_fee_ppm_both_layouts() {
        // CPMM AmmConfig: trade_fee_rate u64 @12, 1e6 units.
        let mut cpmm = vec![0u8; 116];
        cpmm[..8].copy_from_slice(&[218, 244, 33, 104, 203, 203, 43, 111]);
        cpmm[12..20].copy_from_slice(&10_000u64.to_le_bytes()); // 1%
        assert_eq!(
            parse_amm_config_fee_ppm(RAYDIUM_CPMM_PROGRAM, &cpmm),
            Some(10_000)
        );
        // CLMM AmmConfig: trade_fee_rate u32 @47, 1e6 units.
        let mut clmm = vec![0u8; 57];
        clmm[..8].copy_from_slice(&[218, 244, 33, 104, 203, 203, 43, 111]);
        clmm[47..51].copy_from_slice(&2_500u32.to_le_bytes()); // 0.25%
        assert_eq!(
            parse_amm_config_fee_ppm(RAYDIUM_CLMM_PROGRAM, &clmm),
            Some(2_500)
        );
        // Wrong owner / wrong disc / truncated → None.
        assert_eq!(parse_amm_config_fee_ppm(ORCA_WHIRLPOOL_PROGRAM, &clmm), None);
        assert_eq!(parse_amm_config_fee_ppm(RAYDIUM_CPMM_PROGRAM, &[0u8; 116]), None);
        assert_eq!(parse_amm_config_fee_ppm(RAYDIUM_CPMM_PROGRAM, &cpmm[..100]), None);
        assert_eq!(parse_amm_config_fee_ppm(RAYDIUM_CLMM_PROGRAM, &clmm[..50]), None);
        assert_eq!(parse_amm_config_fee_ppm(RAYDIUM_CPMM_PROGRAM, &[]), None);
    }

    #[test]
    fn test_is_deactivated_or_zero_liquidity_pool_all_6_dexes() {
        const CLMM_CPMM_DISC: [u8; 8] = [0xf7, 0xed, 0xe3, 0xf5, 0xd7, 0xc3, 0xde, 0x46];
        const WHIRLPOOL_DISC: [u8; 8] = [0x3f, 0x95, 0xd1, 0x0c, 0xe1, 0x80, 0x63, 0x09];
        const LBPAIR_DISC: [u8; 8] = [0x21, 0x0b, 0x31, 0x62, 0xb5, 0x65, 0xb1, 0x0d];

        // 1. Raydium CLMM: active vs swap_disabled / liq==0 / sp==0
        let mut clmm = vec![0u8; 390];
        clmm[..8].copy_from_slice(&CLMM_CPMM_DISC);
        clmm[237..253].copy_from_slice(&100u128.to_le_bytes());
        clmm[253..269].copy_from_slice(&1_000_000u128.to_le_bytes());
        assert!(!is_deactivated_or_zero_liquidity_pool(RAYDIUM_CLMM_PROGRAM, &clmm));
        clmm[389] = 1 << 4;
        assert!(is_deactivated_or_zero_liquidity_pool(RAYDIUM_CLMM_PROGRAM, &clmm));
        clmm[389] = 0;
        clmm[237..253].copy_from_slice(&0u128.to_le_bytes());
        assert!(is_deactivated_or_zero_liquidity_pool(RAYDIUM_CLMM_PROGRAM, &clmm));

        // 2. Orca Whirlpool: active vs liq==0 / sp==0
        let mut orca = vec![0u8; 245];
        orca[..8].copy_from_slice(&WHIRLPOOL_DISC);
        orca[49..65].copy_from_slice(&50u128.to_le_bytes());
        orca[65..81].copy_from_slice(&1_000u128.to_le_bytes());
        assert!(!is_deactivated_or_zero_liquidity_pool(ORCA_WHIRLPOOL_PROGRAM, &orca));
        orca[65..81].copy_from_slice(&0u128.to_le_bytes());
        assert!(is_deactivated_or_zero_liquidity_pool(ORCA_WHIRLPOOL_PROGRAM, &orca));

        // 3. Meteora DLMM: status @82 != 0
        let mut dlmm = vec![0u8; 232];
        dlmm[..8].copy_from_slice(&LBPAIR_DISC);
        assert!(!is_deactivated_or_zero_liquidity_pool(METEORA_DLMM_PROGRAM, &dlmm));
        dlmm[82] = 1;
        assert!(is_deactivated_or_zero_liquidity_pool(METEORA_DLMM_PROGRAM, &dlmm));

        // 4. Raydium CPMM: bit 2 @329
        let mut cpmm = vec![0u8; 637];
        cpmm[..8].copy_from_slice(&CLMM_CPMM_DISC);
        assert!(!is_deactivated_or_zero_liquidity_pool(RAYDIUM_CPMM_PROGRAM, &cpmm));
        cpmm[329] = 0b0000_0100;
        assert!(is_deactivated_or_zero_liquidity_pool(RAYDIUM_CPMM_PROGRAM, &cpmm));

        // 5. Raydium V4: state==0 or status not in {1, 6}
        let mut v4 = vec![0u8; raydium_v4::AMM_INFO_LEN];
        v4[raydium_v4::OFF_STATUS..raydium_v4::OFF_STATUS + 8].copy_from_slice(&6u64.to_le_bytes());
        v4[raydium_v4::OFF_STATE..raydium_v4::OFF_STATE + 8].copy_from_slice(&1u64.to_le_bytes());
        assert!(!is_deactivated_or_zero_liquidity_pool(RAYDIUM_V4_PROGRAM, &v4));
        v4[raydium_v4::OFF_STATUS..raydium_v4::OFF_STATUS + 8].copy_from_slice(&2u64.to_le_bytes());
        assert!(is_deactivated_or_zero_liquidity_pool(RAYDIUM_V4_PROGRAM, &v4));

        // 6. PumpSwap: lp_supply @203 == 0
        let mut ps = vec![0u8; pumpswap::MIN_LEN];
        ps[..8].copy_from_slice(&pumpswap::POOL_DISC);
        assert!(is_deactivated_or_zero_liquidity_pool(PUMPSWAP_PROGRAM, &ps));
        ps[203..211].copy_from_slice(&10_000u64.to_le_bytes());
        assert!(!is_deactivated_or_zero_liquidity_pool(PUMPSWAP_PROGRAM, &ps));
    }
}
