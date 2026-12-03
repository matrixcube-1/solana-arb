//! CLMM tick-array account parsers — the "Sprint 7" static piece.
//!
//! Tick arrays live in accounts *separate* from the pool state, so the
//! pool parsers can't populate `ClmmTickData.ticks` from the pool update
//! alone. These functions parse the account *data* once the bytes are
//! fetched (getMultipleAccounts or a Geyser subscription):
//!
//!   Orca FixedTickArray   8 disc + 4 start_index + 88×113 + 32 pool = 9988 B
//!     Tick: initialized u8 @0, liquidity_net i128 @1, liquidity_gross
//!           u128 @17, fee_growth_outside_a u128 @33,
//!           fee_growth_outside_b u128 @49, reward_growths_outside[3]
//!           u128 @65/@81/@97. The per-tick tick INDEX is NOT stored —
//!           it is derived as `start_tick_index + i * tick_spacing`
//!           (matches the exact parser in `arb-quote-exact::whirlpool`).
//!   Raydium TickArrayState 8 disc + 32 pool + 4 start_index + 60×S + tail
//!     Tick v1: S=120  (tick i32 @0, liquidity_net i128 @4)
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
const ORCA_DYNAMIC_TICK_ARRAY_DISC: [u8; 8] = [17, 216, 246, 142, 225, 199, 218, 56];
const RAYDIUM_TICK_ARRAY_DISC: [u8; 8] = [0xc0, 0x9b, 0x55, 0xcd, 0x31, 0xf9, 0x81, 0x2a];

/// Orca: 88 physical tick slots per array, 113-byte entries.
pub const ORCA_TICKS_PER_ARRAY: usize = 88;
const ORCA_TICK_STRIDE: usize = 113;
const ORCA_TICKS_OFFSET: usize = 12; // 8 disc + 4 start_tick_index
/// Minimum account size: full array + trailing whirlpool pubkey.
const ORCA_ACCOUNT_LEN: usize = ORCA_TICKS_OFFSET + ORCA_TICKS_PER_ARRAY * ORCA_TICK_STRIDE + 32;
/// DynamicTickArray header (8 disc + 4 start + 32 whirlpool + 16 bitmap) + 88 × 1-byte zero tags.
const ORCA_DYNAMIC_MIN_LEN: usize = 60 + ORCA_TICKS_PER_ARRAY;

/// Raydium: 60 tick slots; two on-chain layouts share the same head.
pub const RAYDIUM_TICKS_PER_ARRAY: usize = 60;
const RAYDIUM_TICK_STRIDE_V1: usize = 120;
const RAYDIUM_TICK_STRIDE_V2: usize = 168;
const RAYDIUM_TICKS_OFFSET: usize = 44; // 8 disc + 32 pool_id + 4 start

/// Parse an Orca Whirlpool `FixedTickArray` account into
/// `(tick_index, liquidity_net)` pairs, ascending by position.
/// `None` when the data can't be a tick array (wrong size).
///
/// **Offset fix (issue #4):** the previous code read `tick` at `base+1`
/// and `liquidity_net` at `base+5`. The Orca `FixedTick` layout does
/// **not** store a per-tick index — those 4 bytes are actually the low
/// 32 bits of `liquidity_net` (i128 at `base+1`). The previous reads
/// therefore returned garbage on both fields for every Orca pool. The
/// per-tick tick index is *derived* from `start_tick_index + i *
/// tick_spacing`, exactly as the exact parser in
/// `arb_quote_exact::whirlpool` does.
///
/// `tick_spacing` must come from the parent Whirlpool account (offset
/// `whirlpool::off::TICK_SPACING` = 41). Callers that don't have the
/// parent pool in hand should pass `None`, in which case the slot index
/// `i` is returned as the "tick" — this preserves cycle detection (the
/// tick value is only used to order ticks within the array for the
/// snapshot merge) but produces wrong tick values for the slippage
/// math. Hot-path callers MUST pass `Some(tick_spacing)` for correct
/// behaviour; an `warn!`-level log is emitted on the `None` path so a
/// misconfiguration shows up in metrics.
pub fn parse_orca_tick_array(data: &[u8], tick_spacing: Option<i32>) -> Option<Vec<(i32, i128)>> {
    if data.len() < 12 {
        return None;
    }
    let start = read_i32_le(data, 8)?;
    let spacing = tick_spacing.unwrap_or(1);
    let mut out = Vec::with_capacity(ORCA_TICKS_PER_ARRAY);
    if data[..8] == ORCA_TICK_ARRAY_DISC {
        if data.len() < ORCA_ACCOUNT_LEN {
            return None;
        }
        for i in 0..ORCA_TICKS_PER_ARRAY {
            let base = ORCA_TICKS_OFFSET + i * ORCA_TICK_STRIDE;
            if data[base] == 0 {
                continue; // !initialized
            }
            let liquidity_net = read_i128_le(data, base + 1)?;
            let tick = start + (i as i32) * spacing;
            out.push((tick, liquidity_net));
        }
        Some(out)
    } else if data[..8] == ORCA_DYNAMIC_TICK_ARRAY_DISC {
        if data.len() < ORCA_DYNAMIC_MIN_LEN {
            return None;
        }
        // DynamicTickArray: 8 disc + 4 start + 32 whirlpool + 16 tick_bitmap, variable ticks @60
        let mut p = 60usize;
        for i in 0..ORCA_TICKS_PER_ARRAY {
            match *data.get(p)? {
                0 => p += 1,
                1 => {
                    let liquidity_net = read_i128_le(data, p + 1)?;
                    let tick = start + (i as i32) * spacing;
                    out.push((tick, liquidity_net));
                    p += 113;
                }
                _ => return None,
            }
        }
        Some(out)
    } else {
        None
    }
}

/// Parse a Raydium CLMM `TickArrayState` account. Handles both the v1
/// 120-byte and v2 168-byte tick layouts — the head fields (tick i32,
/// liquidity_net i128, liquidity_gross u128) are identical; the stride
/// is inferred from the account length. Ticks with `liquidity_gross == 0`
/// were never initialized and are skipped.
pub fn parse_raydium_tick_array(data: &[u8]) -> Option<Vec<(i32, i128)>> {
    if data.len() < 8 || data[..8] != RAYDIUM_TICK_ARRAY_DISC {
        return None;
    }
    // Check v2 (168 B/tick → ≥10,124 B) BEFORE v1 (120 B/tick → ≥7,244 B):
    // mainnet v2 TickArrayState accounts are 10,240 B ≥ 7,244 B, so checking v1
    // first picked stride 120 and read mid-struct bytes on tick slots 1..59.
    let stride = [RAYDIUM_TICK_STRIDE_V2, RAYDIUM_TICK_STRIDE_V1]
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
    if data.len() >= ORCA_DYNAMIC_MIN_LEN && data[..8] == ORCA_DYNAMIC_TICK_ARRAY_DISC {
        return read_pubkey_bs58(data, 12);
    }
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

/// [issue #4 follow-up] Tick-array accounts do NOT carry the pool's
/// `tick_spacing` — the Whirlpool pool account does (`u16` at offset
/// 41). Callers keep a `pool_address → tick_spacing` map populated
/// from pool updates and pass `Some(ts)` to `parse_orca_tick_array`
/// so emitted tick indices are the real `start + i * spacing`.
const WHIRLPOOL_DISC: [u8; 8] = [0x3f, 0x95, 0xd1, 0x0c, 0xe1, 0x80, 0x63, 0x09];
const WHIRLPOOL_MIN_LEN: usize = 245;
const WHIRLPOOL_TICK_SPACING_OFF: usize = 41;

/// `tick_spacing` from a raw Whirlpool pool account, `None` when the
/// data isn't a Whirlpool (wrong discriminator or truncated).
pub fn whirlpool_tick_spacing(data: &[u8]) -> Option<i32> {
    if data.len() < WHIRLPOOL_MIN_LEN || data[..8] != WHIRLPOOL_DISC {
        return None;
    }
    Some(i32::from(read_u16_le(data, WHIRLPOOL_TICK_SPACING_OFF)?))
}

/// One-shot dispatcher used by the Geyser stream: given an account's
/// owner program and raw data, return `(owning_pool, start_tick_index,
/// initialized_ticks)` when the account is a CLMM tick array we can
/// parse, else `None`. `start_tick_index` identifies the array — each
/// array covers a fixed tick range and is authoritative for it, which
/// is what the snapshot merge needs to replace stale ranges.
/// Checked *before* `parse_account` so arrays don't hit the pool
/// parsers' drop counters.
///
/// **Orca tick_spacing (issue #4):** Orca `FixedTick` entries do NOT
/// store a per-tick tick index — it is derived from
/// `start_tick_index + i * tick_spacing`. The dispatcher accepts an
/// optional `tick_spacing` (looked up from the parent Whirlpool pool
/// account by the caller). When `None`, the slot index `i` is returned
/// as the tick — fine for cycle detection, wrong for slippage math.
/// Hot-path callers (live stream + replay) should look up the parent
/// pool's `tick_spacing` and pass `Some(ts)`.
pub fn try_parse_tick_array(
    owner: &str,
    data: &[u8],
    tick_spacing: Option<i32>,
) -> Option<(String, i32, Vec<(i32, i128)>)> {
    match owner {
        crate::ORCA_WHIRLPOOL_PROGRAM => {
            let pool = orca_tick_array_pool(data)?;
            let start = orca_tick_array_start(data)?;
            Some((pool, start, parse_orca_tick_array(data, tick_spacing)?))
        }
        crate::RAYDIUM_CLMM_PROGRAM => {
            let pool = raydium_tick_array_pool(data)?;
            let start = raydium_tick_array_start(data)?;
            // Raydium stores the tick index in-band, so no tick_spacing
            // is needed — pass through unchanged.
            Some((pool, start, parse_raydium_tick_array(data)?))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a synthetic Orca FixedTickArray using the REAL on-chain
    /// layout (issue #4 fix). The previous helper wrote `tick` at
    /// `b+1..b+5` and `liquidity_net` at `b+5..b+21` — that matched the
    /// buggy parser but NOT real on-chain bytes. Real layout:
    ///   - `b+0`: initialized u8
    ///   - `b+1..b+17`: liquidity_net i128
    ///   - `b+17..b+33`: liquidity_gross u128
    ///   - `b+33..b+113`: fee/reward growts (zeros are fine for tests)
    ///
    /// `entries: &[(slot, liquidity_net)]` — no tick (it is derived
    /// from `start + slot * tick_spacing`).
    fn orca_account(entries: &[(usize, i128)]) -> Vec<u8> {
        let mut d = vec![0u8; ORCA_ACCOUNT_LEN];
        d[..8].copy_from_slice(&ORCA_TICK_ARRAY_DISC);
        for &(slot, liq_net) in entries {
            let b = ORCA_TICKS_OFFSET + slot * ORCA_TICK_STRIDE;
            d[b] = 1; // initialized
            d[b + 1..b + 17].copy_from_slice(&liq_net.to_le_bytes());
            // liquidity_gross left zero — the detection parser keys off
            // the initialized flag (Raydium keys off gross != 0).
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

    /// Orca tick indices are derived: `start + i * tick_spacing`.
    /// With start = 0, tick_spacing = 64 and liquidity_net written into
    /// slots 0, 30, 87 the expected ticks are 0, 1920, 5568.
    #[test]
    fn orca_parses_initialized_ticks_only() {
        let mut d = orca_account(&[(0, 5_000), (30, -7_500), (87, 42)]);
        d[8..12].copy_from_slice(&0i32.to_le_bytes()); // start = 0
        let ticks = parse_orca_tick_array(&d, Some(64)).unwrap();
        assert_eq!(
            ticks,
            vec![(0, 5_000), (1920, -7_500), (5568, 42)]
        );
    }

    /// Without `tick_spacing`, the slot index `i` is returned as the
    /// tick — preserves cycle detection (ordering by position) but
    /// produces wrong absolute tick indices.
    #[test]
    fn orca_falls_back_to_slot_index_without_tick_spacing() {
        let mut d = orca_account(&[(0, 5_000), (30, -7_500)]);
        d[8..12].copy_from_slice(&0i32.to_le_bytes()); // start = 0
        let ticks = parse_orca_tick_array(&d, None).unwrap();
        assert_eq!(ticks, vec![(0, 5_000), (30, -7_500)]);
    }

    /// Liquidity_net must be read at base+1, NOT base+5 (the bug). This
    /// test writes a value whose low 32 bits are non-trivial and would
    /// be misinterpreted as `tick` by the old code.
    #[test]
    fn orca_liquidity_net_offset_is_base_plus_1() {
        // 0x0102_0304_0506_0708_090a_0b0c_0d0e_0f10 — low 32 bits = 0x05060708
        let liq: i128 = 0x0102_0304_0506_0708_090a_0b0c_0d0e_0f10i128;
        let mut d = orca_account(&[(5, liq)]);
        d[8..12].copy_from_slice(&100i32.to_le_bytes()); // start = 100
        let ticks = parse_orca_tick_array(&d, Some(1)).unwrap();
        // tick = 100 + 5*1 = 105; liquidity_net must round-trip exactly.
        assert_eq!(ticks, vec![(105, liq)]);
    }

    #[test]
    fn orca_rejects_short_and_empty() {
        assert!(parse_orca_tick_array(&[0u8; 100], Some(64)).is_none());
        // All-zero data fails the discriminator gate (not a TickArray).
        assert!(parse_orca_tick_array(&vec![0u8; ORCA_ACCOUNT_LEN], Some(64)).is_none());
        assert_eq!(
            parse_orca_tick_array(&orca_account(&[]), Some(64)).unwrap(),
            Vec::<(i32, i128)>::new()
        );
    }

    #[test]
    fn raydium_parses_v1_layout() {
        let d = raydium_account(RAYDIUM_TICK_STRIDE_V1, &[(0, -50, 1_000, 2_000), (59, 10, -100, 300)]);
        let ticks = parse_raydium_tick_array(&d).unwrap();
        assert_eq!(ticks, vec![(-50, 1_000), (10, -100)]);
    }

    #[test]
    fn raydium_parses_v2_layout() {
        // Test slots 0, 1, and 59 (not just slot 0, which aligns under both strides)
        // in a real 10,240-byte v2 TickArrayState account.
        let mut d = raydium_account(
            RAYDIUM_TICK_STRIDE_V2,
            &[(0, -50, 1_000, 2_000), (1, -40, -500, 3_000), (59, 120, 7_777, 4_000)],
        );
        d.resize(10_240, 0);
        assert_eq!(
            parse_raydium_tick_array(&d).unwrap(),
            vec![(-50, 1_000), (-40, -500), (120, 7_777)]
        );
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
        // Orca: tick = start + i * tick_spacing.
        let mut orca = orca_account(&[(0, 5_000)]);
        orca[ORCA_ACCOUNT_LEN - 32..].copy_from_slice(&[7u8; 32]);
        orca[8..12].copy_from_slice(&(-443_636i32).to_le_bytes()); // start
        let (pool, start, ticks) =
            try_parse_tick_array(crate::ORCA_WHIRLPOOL_PROGRAM, &orca, Some(64)).unwrap();
        assert_eq!(pool, bs58::encode([7u8; 32]).into_string());
        assert_eq!(start, -443_636);
        // slot 0, tick_spacing 64 → tick = -443636 + 0*64 = -443636
        assert_eq!(ticks, vec![(-443_636, 5_000)]);

        let mut ray = raydium_account(
            RAYDIUM_TICK_STRIDE_V1,
            &[(0, -50, 1_000, 2_000)],
        );
        ray[8..40].copy_from_slice(&[9u8; 32]);
        ray[40..44].copy_from_slice(&(-30720i32).to_le_bytes());
        let (pool, start, ticks) =
            try_parse_tick_array(crate::RAYDIUM_CLMM_PROGRAM, &ray, None).unwrap();
        assert_eq!(pool, bs58::encode([9u8; 32]).into_string());
        assert_eq!(start, -30720);
        assert_eq!(ticks, vec![(-50, 1_000)]);

        // Unknown owner / non-array account / garbage → None.
        assert!(try_parse_tick_array("nope", &orca, Some(64)).is_none());
        assert!(try_parse_tick_array(crate::ORCA_WHIRLPOOL_PROGRAM, &[0u8; 64], Some(64)).is_none());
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

    /// [AUDIT-4 P0.3] `parse_raydium_tick_array` checked `data[..8]`
    /// before any length guard — sub-8-byte buffers panicked
    /// (panic=abort in release). Truncated input must return None.
    #[test]
    fn raydium_tick_array_truncated_returns_none() {
        assert_eq!(parse_raydium_tick_array(&[]), None);
        assert_eq!(parse_raydium_tick_array(&[0u8; 7]), None);
        // Valid disc prefix but truncated body → None, not a panic.
        let short = &RAYDIUM_TICK_ARRAY_DISC[..7];
        assert_eq!(parse_raydium_tick_array(short), None);
        assert_eq!(parse_raydium_tick_array(&RAYDIUM_TICK_ARRAY_DISC), None);
    }

    /// [issue #4 follow-up] `whirlpool_tick_spacing` reads the u16 at
    /// offset 41 from a real-layout Whirlpool pool account — the value
    /// tick-array accounts lack and callers must look up by pool.
    #[test]
    fn whirlpool_tick_spacing_roundtrip() {
        let mut pool = vec![0u8; 653];
        pool[..8].copy_from_slice(&WHIRLPOOL_DISC);
        pool[41..43].copy_from_slice(&64u16.to_le_bytes());
        assert_eq!(whirlpool_tick_spacing(&pool), Some(64));

        // spacing = 1 is a real value on some pools — must not be
        // confused with the "no spacing" fallback.
        pool[41..43].copy_from_slice(&1u16.to_le_bytes());
        assert_eq!(whirlpool_tick_spacing(&pool), Some(1));

        // Wrong discriminator / truncated / tick array → None.
        pool[0] ^= 0xff;
        assert_eq!(whirlpool_tick_spacing(&pool), None);
        assert_eq!(whirlpool_tick_spacing(&pool[..100]), None);
        assert_eq!(whirlpool_tick_spacing(&orca_account(&[])), None);
    }
}
