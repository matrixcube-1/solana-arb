//! CLMM tick-array account parsers — the "Sprint 7" static piece.
//!
//! Tick arrays live in accounts *separate* from the pool state, so the
//! pool parsers can't populate `ClmmTickData.ticks` from the pool update
//! alone. These functions parse the account *data* once the bytes are
//! fetched (getMultipleAccounts or a Geyser subscription):
//!
//!   Orca FixedTickArray   8 disc + 4 start_index + 88×113 + 32 pool = 9988 B
//!     Tick: initialized u8 @0, tick i32 @1, liquidity_net i128 @5
//!   Raydium TickArrayState 8 disc + 32 pool + 4 start_index + 60×S + tail
//!     Tick v1: S=120  (liquidity_net i128 @4)
//!     Tick v2: S=168  (same head layout + limit-order tail)
//!     → version detected from account length; head fields are stable.
//!
//! Only *initialized* ticks are returned — sparse arrays are the norm
//! (most tick slots never carried liquidity).

use crate::helpers::*;

/// Anchor discriminators — the same owner program serves pools, tick
/// arrays, positions and configs on one filter, so account-type checks
/// are mandatory before parsing (verified: sha256("account:X")[0..8]).
const ORCA_TICK_ARRAY_DISC: [u8; 8] = [0x45, 0x61, 0xbd, 0xbe, 0x6e, 0x07, 0x42, 0xbb];
const RAYDIUM_TICK_ARRAY_DISC: [u8; 8] = [0xc0, 0x9b, 0x55, 0xcd, 0x31, 0xf9, 0x81, 0x2a];

/// Orca: 88 physical tick slots per array, 113-byte entries.
pub const ORCA_TICKS_PER_ARRAY: usize = 88;
const ORCA_TICK_STRIDE: usize = 113;
const ORCA_TICKS_OFFSET: usize = 12; // 8 disc + 4 start_tick_index
/// Minimum account size: full array + trailing whirlpool pubkey.
const ORCA_ACCOUNT_LEN: usize = ORCA_TICKS_OFFSET + ORCA_TICKS_PER_ARRAY * ORCA_TICK_STRIDE + 32;

/// Raydium: 60 tick slots; two on-chain layouts share the same head.
pub const RAYDIUM_TICKS_PER_ARRAY: usize = 60;
const RAYDIUM_TICK_STRIDE_V1: usize = 120;
const RAYDIUM_TICK_STRIDE_V2: usize = 168;
const RAYDIUM_TICKS_OFFSET: usize = 44; // 8 disc + 32 pool_id + 4 start

/// Parse an Orca Whirlpool `FixedTickArray` account into
/// `(tick_index, liquidity_net)` pairs, ascending by position.
/// `None` when the data can't be a tick array (wrong size).
pub fn parse_orca_tick_array(data: &[u8]) -> Option<Vec<(i32, i128)>> {
    if data.len() < ORCA_ACCOUNT_LEN || data[..8] != ORCA_TICK_ARRAY_DISC {
        return None;
    }
    let mut out = Vec::with_capacity(ORCA_TICKS_PER_ARRAY);
    for i in 0..ORCA_TICKS_PER_ARRAY {
        let base = ORCA_TICKS_OFFSET + i * ORCA_TICK_STRIDE;
        if data[base] == 0 {
            continue; // !initialized
        }
        let tick = read_i32_le(data, base + 1)?;
        let liquidity_net = read_i128_le(data, base + 5)?;
        out.push((tick, liquidity_net));
    }
    Some(out)
}

/// Parse a Raydium CLMM `TickArrayState` account. Handles both the v1
/// 120-byte and v2 168-byte tick layouts — the head fields (tick i32,
/// liquidity_net i128, liquidity_gross u128) are identical; the stride
/// is inferred from the account length. Ticks with `liquidity_gross == 0`
/// were never initialized and are skipped.
pub fn parse_raydium_tick_array(data: &[u8]) -> Option<Vec<(i32, i128)>> {
    if data[..8] != RAYDIUM_TICK_ARRAY_DISC {
        return None;
    }
    let stride = [RAYDIUM_TICK_STRIDE_V1, RAYDIUM_TICK_STRIDE_V2]
        .into_iter()
        .find(|s| data.len() >= RAYDIUM_TICKS_OFFSET + RAYDIUM_TICKS_PER_ARRAY * s)?;
    let mut out = Vec::with_capacity(RAYDIUM_TICKS_PER_ARRAY);
    for i in 0..RAYDIUM_TICKS_PER_ARRAY {
        let base = RAYDIUM_TICKS_OFFSET + i * stride;
        let liquidity_gross = read_u128_le(data, base + 20)?;
        if liquidity_gross == 0 {
            continue;
        }
        let tick = read_i32_le(data, base)?;
        let liquidity_net = read_i128_le(data, base + 4)?;
        out.push((tick, liquidity_net));
    }
    Some(out)
}

/// Pool pubkey the tick array belongs to — needed to route a streamed
/// tick-array account back to its `PoolRecord`.
/// Raydium: `pool_id` at offset 8. Orca: `whirlpool` is the last field.
pub fn raydium_tick_array_pool(data: &[u8]) -> Option<String> {
    read_pubkey_bs58(data, 8)
}

pub fn orca_tick_array_pool(data: &[u8]) -> Option<String> {
    if data.len() < ORCA_ACCOUNT_LEN {
        return None;
    }
    read_pubkey_bs58(data, data.len() - 32)
}

/// `start_tick_index` stored in the array header — combined with
/// `tick_spacing` it bounds the tick range the array covers.
/// Raydium offset 40; Orca offset 8.
pub fn raydium_tick_array_start(data: &[u8]) -> Option<i32> {
    read_i32_le(data, 40)
}

pub fn orca_tick_array_start(data: &[u8]) -> Option<i32> {
    read_i32_le(data, 8)
}

/// One-shot dispatcher used by the Geyser stream: given an account's
/// owner program and raw data, return `(owning_pool, start_tick_index,
/// initialized_ticks)` when the account is a CLMM tick array we can
/// parse, else `None`. `start_tick_index` identifies the array — each
/// array covers a fixed tick range and is authoritative for it, which
/// is what the snapshot merge needs to replace stale ranges.
/// Checked *before* `parse_account` so arrays don't hit the pool
/// parsers' drop counters.
pub fn try_parse_tick_array(
    owner: &str,
    data: &[u8],
) -> Option<(String, i32, Vec<(i32, i128)>)> {
    match owner {
        crate::ORCA_WHIRLPOOL_PROGRAM => {
            let pool = orca_tick_array_pool(data)?;
            let start = orca_tick_array_start(data)?;
            Some((pool, start, parse_orca_tick_array(data)?))
        }
        crate::RAYDIUM_CLMM_PROGRAM => {
            let pool = raydium_tick_array_pool(data)?;
            let start = raydium_tick_array_start(data)?;
            Some((pool, start, parse_raydium_tick_array(data)?))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn orca_account(entries: &[(usize, i32, i128)]) -> Vec<u8> {
        let mut d = vec![0u8; ORCA_ACCOUNT_LEN];
        d[..8].copy_from_slice(&ORCA_TICK_ARRAY_DISC);
        for &(slot, tick, liq_net) in entries {
            let b = ORCA_TICKS_OFFSET + slot * ORCA_TICK_STRIDE;
            d[b] = 1;
            d[b + 1..b + 5].copy_from_slice(&tick.to_le_bytes());
            d[b + 5..b + 21].copy_from_slice(&liq_net.to_le_bytes());
        }
        d
    }

    fn raydium_account(stride: usize, entries: &[(usize, i32, i128, u128)]) -> Vec<u8> {
        let mut d = vec![0u8; RAYDIUM_TICKS_OFFSET + RAYDIUM_TICKS_PER_ARRAY * stride + 116];
        d[..8].copy_from_slice(&RAYDIUM_TICK_ARRAY_DISC);
        for &(slot, tick, liq_net, liq_gross) in entries {
            let b = RAYDIUM_TICKS_OFFSET + slot * stride;
            d[b..b + 4].copy_from_slice(&tick.to_le_bytes());
            d[b + 4..b + 20].copy_from_slice(&liq_net.to_le_bytes());
            d[b + 20..b + 36].copy_from_slice(&liq_gross.to_le_bytes());
        }
        d
    }

    #[test]
    fn orca_parses_initialized_ticks_only() {
        let d = orca_account(&[(0, -100, 5_000), (30, 200, -7_500), (87, 1, 42)]);
        let ticks = parse_orca_tick_array(&d).unwrap();
        assert_eq!(ticks, vec![(-100, 5_000), (200, -7_500), (1, 42)]);
    }

    #[test]
    fn orca_rejects_short_and_empty() {
        assert!(parse_orca_tick_array(&[0u8; 100]).is_none());
        // All-zero data fails the discriminator gate (not a TickArray).
        assert!(parse_orca_tick_array(&vec![0u8; ORCA_ACCOUNT_LEN]).is_none());
        assert_eq!(parse_orca_tick_array(&orca_account(&[])).unwrap(), Vec::<(i32, i128)>::new());
    }

    #[test]
    fn raydium_parses_v1_layout() {
        let d = raydium_account(RAYDIUM_TICK_STRIDE_V1, &[(0, -50, 1_000, 2_000), (59, 10, -100, 300)]);
        let ticks = parse_raydium_tick_array(&d).unwrap();
        assert_eq!(ticks, vec![(-50, 1_000), (10, -100)]);
    }

    #[test]
    fn raydium_parses_v2_layout() {
        let d = raydium_account(RAYDIUM_TICK_STRIDE_V2, &[(0, -50, 1_000, 2_000)]);
        assert_eq!(parse_raydium_tick_array(&d).unwrap(), vec![(-50, 1_000)]);
    }

    #[test]
    fn raydium_skips_uninitialized_gross() {
        // tick fields non-zero but liquidity_gross==0 → never initialized
        let d = raydium_account(RAYDIUM_TICK_STRIDE_V1, &[(0, 99, 5, 0), (1, -5, 7, 1)]);
        assert_eq!(parse_raydium_tick_array(&d).unwrap(), vec![(-5, 7)]);
    }

    #[test]
    fn raydium_rejects_short() {
        assert!(parse_raydium_tick_array(&[0u8; 1000]).is_none());
    }

    #[test]
    fn pool_routing_reads_back_embedded_key() {
        let mut orca = orca_account(&[]);
        orca[ORCA_ACCOUNT_LEN - 32..].copy_from_slice(&[7u8; 32]);
        assert_eq!(
            orca_tick_array_pool(&orca).unwrap(),
            bs58::encode([7u8; 32]).into_string()
        );
        assert!(orca_tick_array_pool(&orca[..100]).is_none());

        let mut ray = raydium_account(RAYDIUM_TICK_STRIDE_V1, &[]);
        ray[8..40].copy_from_slice(&[9u8; 32]);
        assert_eq!(
            raydium_tick_array_pool(&ray).unwrap(),
            bs58::encode([9u8; 32]).into_string()
        );
    }

    #[test]
    fn try_parse_dispatches_by_owner() {
        let mut orca = orca_account(&[(0, -100, 5_000)]);
        orca[ORCA_ACCOUNT_LEN - 32..].copy_from_slice(&[7u8; 32]);
        orca[8..12].copy_from_slice(&(-443_636i32).to_le_bytes());
        let (pool, start, ticks) =
            try_parse_tick_array(crate::ORCA_WHIRLPOOL_PROGRAM, &orca).unwrap();
        assert_eq!(pool, bs58::encode([7u8; 32]).into_string());
        assert_eq!(start, -443_636);
        assert_eq!(ticks, vec![(-100, 5_000)]);

        let mut ray = raydium_account(
            RAYDIUM_TICK_STRIDE_V1,
            &[(0, -50, 1_000, 2_000)],
        );
        ray[8..40].copy_from_slice(&[9u8; 32]);
        ray[40..44].copy_from_slice(&(-30720i32).to_le_bytes());
        let (pool, start, ticks) =
            try_parse_tick_array(crate::RAYDIUM_CLMM_PROGRAM, &ray).unwrap();
        assert_eq!(pool, bs58::encode([9u8; 32]).into_string());
        assert_eq!(start, -30720);
        assert_eq!(ticks, vec![(-50, 1_000)]);

        // Unknown owner / non-array account / garbage → None.
        assert!(try_parse_tick_array("nope", &orca).is_none());
        assert!(try_parse_tick_array(crate::ORCA_WHIRLPOOL_PROGRAM, &[0u8; 64]).is_none());
    }

    #[test]
    fn start_index_offsets() {
        let mut orca = orca_account(&[]);
        orca[8..12].copy_from_slice(&(-443_636i32).to_le_bytes());
        assert_eq!(orca_tick_array_start(&orca), Some(-443_636));

        let mut ray = raydium_account(RAYDIUM_TICK_STRIDE_V1, &[]);
        ray[40..44].copy_from_slice(&(-30720i32).to_le_bytes());
        assert_eq!(raydium_tick_array_start(&ray), Some(-30720));
    }
}
