//! Raydium CLMM exact-in quote.
//!
//! Math: vendored upstream libraries (`vendor/`, byte-for-byte).
//! Loop: port of `instructions/swap.rs::swap_internal` +
//! `exact_internal` (raydium-clmm @6d7a0f8) for the classic path.
//! Fail-closed (`Unsupported`) on: dynamic-fee pools, crossing a tick
//! that carries limit orders, ranges that need the tick-array bitmap
//! extension account.
#[allow(warnings)] // vendored upstream code kept verbatim
pub mod vendor;

use std::collections::BTreeMap;

use crate::bytes::*;
use crate::{ExactQuote, Quote, QuoteError};
use vendor::shim::ErrorCode;
use vendor::{
    big_num::U1024, liquidity_math, swap_math, tick_array_bit_map, tick_math,
};

const POOL_DISC: [u8; 8] = [247, 237, 227, 245, 215, 195, 222, 70];
const CONFIG_DISC: [u8; 8] = [218, 244, 33, 104, 203, 203, 43, 111];
const TICK_ARRAY_DISC: [u8; 8] = [192, 155, 85, 205, 49, 249, 129, 42];
pub const POOL_LEN: usize = 1544;
pub const TICK_ARRAY_LEN: usize = 10240;
pub const TICK_ARRAY_SIZE: i32 = 60;
pub const TICK_ARRAY_BITMAP_EXT_LEN: usize = 1832;
pub const EXTENSION_TICKARRAY_BITMAP_SIZE: usize = 14;
const TICK_ARRAY_BITMAP_SIZE: i32 = 512;
const MAX_EXT_SLOT_INCL: i32 = 512 + (EXTENSION_TICKARRAY_BITMAP_SIZE as i32) * 512 - 1;
const MIN_EXT_SLOT_INCL: i32 = -(512 + (EXTENSION_TICKARRAY_BITMAP_SIZE as i32) * 512);
/// Max tick arrays carried by a single Direct-CPI `swap_v2` instruction (`tx_array_budget`).
pub const MAX_TX_ARRAYS: usize = crate::MAX_TX_ARRAYS;
const TICK_STRIDE: usize = 168;
const TICKS_OFFSET: usize = 44;

/// PoolState offsets (repr(C, packed)).
pub mod off {
    pub const AMM_CONFIG: usize = 9;
    pub const MINT_0: usize = 73;
    pub const MINT_1: usize = 105;
    pub const VAULT_0: usize = 137;
    pub const VAULT_1: usize = 169;
    pub const TICK_SPACING: usize = 235;
    pub const LIQUIDITY: usize = 237;
    pub const SQRT_PRICE: usize = 253;
    pub const TICK_CURRENT: usize = 269;
    pub const STATUS: usize = 389;
    pub const FEE_ON: usize = 390;
    pub const TICK_ARRAY_BITMAP: usize = 904;
    pub const OPEN_TIME: usize = 1080;
    pub const DYNAMIC_FEE_INFO: usize = 1096;
    pub const DYNAMIC_FEE_INFO_LEN: usize = 80;
    /// AmmConfig (borsh): bump u8 @8, index u16 @9, owner @11,
    /// protocol_fee_rate u32 @43, trade_fee_rate u32 @47,
    /// tick_spacing u16 @51, fund_fee_rate u32 @53.
    pub const CFG_PROTOCOL_FEE_RATE: usize = 43;
    pub const CFG_TRADE_FEE_RATE: usize = 47;
    pub const CFG_TICK_SPACING: usize = 51;
    pub const CFG_FUND_FEE_RATE: usize = 53;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TickLite {
    pub tick: i32,
    pub liquidity_net: i128,
    pub liquidity_gross: u128,
    pub has_limit_orders: bool,
}
impl TickLite {
    fn is_initialized(&self) -> bool {
        self.liquidity_gross > 0 || self.has_limit_orders
    }
}

#[derive(Debug, Clone)]
pub struct ClmmBitmapExtension {
    pub positive_tick_array_bitmap: [[u64; 8]; EXTENSION_TICKARRAY_BITMAP_SIZE],
    pub negative_tick_array_bitmap: [[u64; 8]; EXTENSION_TICKARRAY_BITMAP_SIZE],
}

impl ClmmBitmapExtension {
    #[inline]
    pub fn is_slot_set(&self, slot_idx: i32) -> bool {
        if (TICK_ARRAY_BITMAP_SIZE..=MAX_EXT_SLOT_INCL).contains(&slot_idx) {
            let rel = (slot_idx - TICK_ARRAY_BITMAP_SIZE) as usize;
            let seg = rel / 512;
            let bit = rel % 512;
            ((self.positive_tick_array_bitmap[seg][bit / 64] >> (bit % 64)) & 1) != 0
        } else if (MIN_EXT_SLOT_INCL..-TICK_ARRAY_BITMAP_SIZE).contains(&slot_idx) {
            let dist = (-TICK_ARRAY_BITMAP_SIZE - 1 - slot_idx) as usize;
            let seg = dist / 512;
            let rem = dist % 512;
            let bit = 511 - rem;
            ((self.negative_tick_array_bitmap[seg][bit / 64] >> (bit % 64)) & 1) != 0
        } else {
            false
        }
    }
}

pub fn parse_bitmap_extension(d: &[u8]) -> Result<ClmmBitmapExtension, QuoteError> {
    if d.len() < TICK_ARRAY_BITMAP_EXT_LEN {
        return Err(QuoteError::BadAccount("raydium_clmm TickArrayBitmapExtension"));
    }
    let e = QuoteError::BadAccount("raydium_clmm bitmap_ext read");
    let mut pos = [[0u64; 8]; EXTENSION_TICKARRAY_BITMAP_SIZE];
    let mut neg = [[0u64; 8]; EXTENSION_TICKARRAY_BITMAP_SIZE];
    for c in 0..EXTENSION_TICKARRAY_BITMAP_SIZE {
        for w in 0..8 {
            pos[c][w] = u64_at(d, 40 + (c * 8 + w) * 8).ok_or(e)?;
            neg[c][w] = u64_at(d, 936 + (c * 8 + w) * 8).ok_or(e)?;
        }
    }
    Ok(ClmmBitmapExtension {
        positive_tick_array_bitmap: pos,
        negative_tick_array_bitmap: neg,
    })
}

#[derive(Debug, Clone)]
pub struct ClmmPool {
    pub tick_spacing: u16,
    pub liquidity: u128,
    pub sqrt_price_x64: u128,
    pub tick_current: i32,
    pub status: u8,
    pub fee_on: u8,
    pub open_time: u64,
    pub tick_array_bitmap: [u64; 16],
    pub bitmap_extension: Option<ClmmBitmapExtension>,
    pub dynamic_fee_enabled: bool,
    pub trade_fee_rate: u32,
    pub protocol_fee_rate: u32,
    pub fund_fee_rate: u32,
    /// start_tick_index → 60 ticks
    pub tick_arrays: BTreeMap<i32, Vec<TickLite>>,
    pub now: Option<u64>,
    /// Maximum tick arrays a swap may traverse (`usize::MAX` by default;
    /// set to `MAX_TX_ARRAYS = 3` via `with_max_arrays` for Direct-CPI sizing).
    pub max_arrays: usize,
    /// `true` unless RPC/store explicitly confirmed the bitmap extension PDA absent.
    pub has_bitmap_extension: bool,
}

pub fn parse_tick_array(data: &[u8]) -> Result<(i32, Vec<TickLite>), QuoteError> {
    if data.len() != TICK_ARRAY_LEN || !disc_ok(data, &TICK_ARRAY_DISC) {
        return Err(QuoteError::BadAccount("raydium_clmm TickArrayState"));
    }
    let e = QuoteError::BadAccount("raydium_clmm tick read");
    let start = i32_at(data, 40).ok_or(e)?;
    let mut ticks = Vec::with_capacity(60);
    for i in 0..TICK_ARRAY_SIZE as usize {
        let b = TICKS_OFFSET + i * TICK_STRIDE;
        ticks.push(TickLite {
            tick: i32_at(data, b).ok_or(e)?,
            liquidity_net: i128_at(data, b + 4).ok_or(e)?,
            liquidity_gross: u128_at(data, b + 20).ok_or(e)?,
            // order_phase @116, orders_amount @124, part_filled_orders_remaining @132
            has_limit_orders: u64_at(data, b + 124).ok_or(e)? > 0
                || u64_at(data, b + 132).ok_or(e)? > 0,
        });
    }
    Ok((start, ticks))
}

impl ClmmPool {
    pub fn from_accounts(pool: &[u8], config: &[u8], tick_arrays: &[&[u8]]) -> Result<Self, QuoteError> {
        if pool.len() != POOL_LEN || !disc_ok(pool, &POOL_DISC) {
            return Err(QuoteError::BadAccount("raydium_clmm PoolState"));
        }
        if !disc_ok(config, &CONFIG_DISC) || config.len() < 57 {
            return Err(QuoteError::BadAccount("raydium_clmm AmmConfig"));
        }
        let e = QuoteError::BadAccount("raydium_clmm read");
        let mut bitmap = [0u64; 16];
        for (i, w) in bitmap.iter_mut().enumerate() {
            *w = u64_at(pool, off::TICK_ARRAY_BITMAP + 8 * i).ok_or(e)?;
        }
        let dfi = &pool[off::DYNAMIC_FEE_INFO..off::DYNAMIC_FEE_INFO + off::DYNAMIC_FEE_INFO_LEN];
        let mut arrays = BTreeMap::new();
        for d in tick_arrays {
            let (start, ticks) = parse_tick_array(d)?;
            arrays.insert(start, ticks);
        }
        let ts = u16_at(pool, off::TICK_SPACING).ok_or(e)?;
        if ts == 0 {
            return Err(QuoteError::BadAccount("raydium_clmm tick_spacing == 0"));
        }
        if u16_at(config, off::CFG_TICK_SPACING).ok_or(e)? != ts {
            return Err(QuoteError::BadAccount("raydium_clmm config/pool tick_spacing mismatch"));
        }
        let trade_fee_rate = u32_at(config, off::CFG_TRADE_FEE_RATE).ok_or(e)?;
        if trade_fee_rate >= 1_000_000 {
            return Err(QuoteError::BadAccount("raydium_clmm trade_fee_rate >= 1e6"));
        }
        Ok(Self {
            tick_spacing: ts,
            liquidity: u128_at(pool, off::LIQUIDITY).ok_or(e)?,
            sqrt_price_x64: u128_at(pool, off::SQRT_PRICE).ok_or(e)?,
            tick_current: i32_at(pool, off::TICK_CURRENT).ok_or(e)?,
            status: u8_at(pool, off::STATUS).ok_or(e)?,
            fee_on: u8_at(pool, off::FEE_ON).ok_or(e)?,
            open_time: u64_at(pool, off::OPEN_TIME).ok_or(e)?,
            tick_array_bitmap: bitmap,
            bitmap_extension: None,
            dynamic_fee_enabled: dfi.iter().any(|b| *b != 0),
            trade_fee_rate,
            protocol_fee_rate: u32_at(config, off::CFG_PROTOCOL_FEE_RATE).ok_or(e)?,
            fund_fee_rate: u32_at(config, off::CFG_FUND_FEE_RATE).ok_or(e)?,
            tick_arrays: arrays,
            now: None,
            max_arrays: usize::MAX,
            has_bitmap_extension: true,
        })
    }

    pub fn with_max_arrays(mut self, max_arrays: usize) -> Self {
        self.max_arrays = max_arrays;
        self
    }

    pub fn with_bitmap_extension(mut self, ext: Option<ClmmBitmapExtension>) -> Self {
        self.bitmap_extension = ext;
        if self.bitmap_extension.is_some() {
            self.has_bitmap_extension = true;
        }
        self
    }

    pub fn with_has_bitmap_extension(mut self, has_ext: bool) -> Self {
        self.has_bitmap_extension = has_ext;
        self
    }

    #[inline]
    fn is_slot_initialized(&self, slot_idx: i32) -> bool {
        if (-TICK_ARRAY_BITMAP_SIZE..TICK_ARRAY_BITMAP_SIZE).contains(&slot_idx) {
            let bit_pos = (slot_idx + TICK_ARRAY_BITMAP_SIZE) as usize;
            ((self.tick_array_bitmap[bit_pos / 64] >> (bit_pos % 64)) & 1) != 0
        } else {
            self.bitmap_extension
                .as_ref()
                .is_some_and(|ext| ext.is_slot_set(slot_idx))
        }
    }

    pub fn array_start_index(tick: i32, tick_spacing: u16) -> i32 {
        vendor::shim::TickArrayState::get_array_start_index(tick, tick_spacing)
    }

    fn is_fee_on_input(&self, zero_for_one: bool) -> Result<bool, QuoteError> {
        match self.fee_on {
            0 => Ok(true),
            1 => Ok(zero_for_one),
            2 => Ok(!zero_for_one),
            _ => Err(QuoteError::Unsupported("raydium_clmm unknown fee_on")),
        }
    }

    fn overflows_default_bitmap(&self, tick: i32) -> bool {
        let bound = tick_array_bit_map::max_tick_in_tickarray_bitmap(self.tick_spacing);
        let start = Self::array_start_index(tick, self.tick_spacing);
        start >= bound || start < -bound
    }

    /// `next_tick_array_index_with_extension_info`, supporting `TickArrayBitmapExtension` when present.
    fn next_array_start(&self, last: i32, zero_for_one: bool) -> Result<Option<i32>, QuoteError> {
        let last = Self::array_start_index(last, self.tick_spacing);
        if self.bitmap_extension.is_none() {
            if !self.has_bitmap_extension {
                if self.overflows_default_bitmap(last) {
                    return Ok(None);
                }
                let (found, start) = tick_array_bit_map::next_initialized_tick_array_start_index(
                    U1024(self.tick_array_bitmap),
                    last,
                    self.tick_spacing,
                    zero_for_one,
                )
                .map_err(|_| QuoteError::Math)?;
                return Ok(found.then_some(start));
            }
            if self.overflows_default_bitmap(last) {
                return Err(QuoteError::Unsupported("raydium_clmm tick-array bitmap extension"));
            }
            let (found, start) = tick_array_bit_map::next_initialized_tick_array_start_index(
                U1024(self.tick_array_bitmap),
                last,
                self.tick_spacing,
                zero_for_one,
            )
            .map_err(|_| QuoteError::Math)?;
            if found {
                return Ok(Some(start));
            }
            if self.tick_spacing >= 15 {
                return Ok(None);
            }
            return Err(QuoteError::Unsupported("raydium_clmm tick-array bitmap extension"));
        }

        let stride = TICK_ARRAY_SIZE * i32::from(self.tick_spacing);
        let last_slot = last.div_euclid(stride);
        let min_tick_slot =
            Self::array_start_index(tick_math::MIN_TICK, self.tick_spacing).div_euclid(stride);
        let max_tick_slot =
            Self::array_start_index(tick_math::MAX_TICK, self.tick_spacing).div_euclid(stride);
        let min_search = MIN_EXT_SLOT_INCL.max(min_tick_slot);
        let max_search = MAX_EXT_SLOT_INCL.min(max_tick_slot);

        if zero_for_one {
            let mut s = last_slot.saturating_sub(1).min(max_search);
            while s >= min_search {
                if self.is_slot_initialized(s) {
                    return Ok(Some(s * stride));
                }
                s -= 1;
            }
        } else {
            let mut s = last_slot.saturating_add(1).max(min_search);
            while s <= max_search {
                if self.is_slot_initialized(s) {
                    return Ok(Some(s * stride));
                }
                s += 1;
            }
        }
        Ok(None)
    }

    fn array(&self, start: i32) -> Result<&Vec<TickLite>, QuoteError> {
        self.tick_arrays.get(&start).ok_or(QuoteError::MissingArrays)
    }

    fn next_initialized_in_slice(
        &self,
        ticks: &[TickLite],
        arr_start: i32,
        tick: i32,
        zero_for_one: bool,
    ) -> Option<TickLite> {
        if Self::array_start_index(tick, self.tick_spacing) != arr_start {
            return None;
        }
        let off_in = (tick - arr_start) / i32::from(self.tick_spacing);
        let found = if zero_for_one {
            (0..=off_in).rev().find(|&i| ticks[i as usize].is_initialized())
        } else {
            ((off_in + 1)..TICK_ARRAY_SIZE).find(|&i| ticks[i as usize].is_initialized())
        };
        found.map(|i| ticks[i as usize])
    }

    fn first_initialized_in_slice(
        ticks: &[TickLite],
        zero_for_one: bool,
    ) -> Result<TickLite, QuoteError> {
        let t = if zero_for_one {
            ticks.iter().rev().find(|t| t.is_initialized())
        } else {
            ticks.iter().find(|t| t.is_initialized())
        };
        t.copied().ok_or(QuoteError::BadAccount("raydium_clmm empty tick array in bitmap"))
    }
}

fn m<T>(r: Result<T, ErrorCode>) -> Result<T, QuoteError> {
    r.map_err(|e| match e {
        ErrorCode::ZeroLiquidity => QuoteError::InsufficientLiquidity,
        _ => QuoteError::Math,
    })
}

impl ExactQuote for ClmmPool {
    /// `a_to_b` = token_0 → token_1 (`zero_for_one`), base input,
    /// `sqrt_price_limit_x64 = 0` (MIN+1 / MAX−1, no partial fill).
    fn quote_exact_in(&self, amount_in: u64, zero_for_one: bool) -> Result<Quote, QuoteError> {
        self.quote_exact_in_with_limit_and_budget(amount_in, zero_for_one, 0, self.max_arrays)
    }

    fn quote_exact_in_bounded(
        &self,
        amount_in: u64,
        zero_for_one: bool,
        max_arrays: usize,
    ) -> Result<Quote, QuoteError> {
        self.quote_exact_in_with_limit_and_budget(amount_in, zero_for_one, 0, max_arrays)
    }
}

impl ClmmPool {
    /// Base-input swap capped to `max_arrays` traversed initialized tick arrays
    /// (`tx_array_budget`, default `MAX_TX_ARRAYS = 3` for Direct-CPI).
    pub fn quote_exact_in_bounded(
        &self,
        amount_in: u64,
        zero_for_one: bool,
        max_arrays: usize,
    ) -> Result<Quote, QuoteError> {
        self.quote_exact_in_with_limit_and_budget(amount_in, zero_for_one, 0, max_arrays)
    }

    /// Base-input swap with an explicit `sqrt_price_limit_x64` (0 = none).
    /// With a limit the program allows a partial fill: `Quote::amount_in`
    /// is then the input actually consumed.
    pub fn quote_exact_in_with_limit(
        &self,
        amount_in: u64,
        zero_for_one: bool,
        sqrt_price_limit_x64: u128,
    ) -> Result<Quote, QuoteError> {
        self.quote_exact_in_with_limit_and_budget(
            amount_in,
            zero_for_one,
            sqrt_price_limit_x64,
            self.max_arrays,
        )
    }

    pub fn quote_exact_in_with_limit_and_budget(
        &self,
        amount_in: u64,
        zero_for_one: bool,
        sqrt_price_limit_x64: u128,
        max_arrays: usize,
    ) -> Result<Quote, QuoteError> {
        self.swap_internal_with_end_state(
            amount_in,
            zero_for_one,
            sqrt_price_limit_x64,
            max_arrays,
            None,
        )
        .map(|(q, _, _, _)| q)
    }

    /// Resolve exact traversed `TickArrayState` `start_tick_index` values for `amount_in`,
    /// appending up to `margin_arrays` additional next initialized starts ONLY when those
    /// neighbor arrays are already hydrated in `self.tick_arrays` (capped at `6` total).
    /// Prevents attaching unhydrated distant bitmap arrays that would trigger `IncompleteState`.
    pub fn resolve_swap_tick_arrays(
        &self,
        amount_in: u64,
        zero_for_one: bool,
        margin_arrays: usize,
    ) -> Result<(Quote, Vec<i32>), QuoteError> {
        let mut starts: Vec<i32> = Vec::with_capacity(4);
        let (q, _, _, _) = self.swap_internal_with_end_state(
            amount_in,
            zero_for_one,
            0,
            self.max_arrays,
            Some(&mut starts),
        )?;
        for _ in 0..margin_arrays {
            if starts.len() >= 6 {
                break;
            }
            let Some(&last) = starts.last() else {
                break;
            };
            match self.next_array_start(last, zero_for_one) {
                Ok(Some(nxt)) if self.tick_arrays.contains_key(&nxt) && !starts.contains(&nxt) => {
                    starts.push(nxt);
                }
                _ => break,
            }
        }
        Ok((q, starts))
    }

    /// Apply a client swap virtually to a cloned [`ClmmPool`] (`0-ULP`), returning the updated
    /// pool (`sqrt_price_x64`, `tick_current`, `liquidity`) and the exact [`Quote`].
    pub fn apply_virtual_swap_exact_in(
        &self,
        amount_in: u64,
        zero_for_one: bool,
        max_arrays: usize,
    ) -> Result<(Self, Quote), QuoteError> {
        self.apply_virtual_swap_exact_in_with_limit(amount_in, zero_for_one, 0, max_arrays)
    }

    /// Apply a client swap with an explicit `sqrt_price_limit_x64` (`0` = unlimited) to a cloned
    /// [`ClmmPool`] (`0-ULP`), rejecting already-crossed price limits via `InsufficientLiquidity`.
    pub fn apply_virtual_swap_exact_in_with_limit(
        &self,
        amount_in: u64,
        zero_for_one: bool,
        sqrt_price_limit_x64: u128,
        max_arrays: usize,
    ) -> Result<(Self, Quote), QuoteError> {
        let (q, end_sqrt_price, end_tick, end_liquidity) = self.swap_internal_with_end_state(
            amount_in,
            zero_for_one,
            sqrt_price_limit_x64,
            max_arrays,
            None,
        )?;
        let mut next = self.clone();
        next.sqrt_price_x64 = end_sqrt_price;
        next.tick_current = end_tick;
        next.liquidity = end_liquidity;
        Ok((next, q))
    }

    fn swap_internal_with_end_state(
        &self,
        amount_in: u64,
        zero_for_one: bool,
        sqrt_price_limit_x64: u128,
        max_arrays: usize,
        mut traversed_out: Option<&mut Vec<i32>>,
    ) -> Result<(Quote, u128, i32, u128), QuoteError> {
        if amount_in == 0 {
            return Err(QuoteError::ZeroAmount);
        }
        if max_arrays == 0 {
            return Err(QuoteError::InsufficientLiquidity);
        }
        if self.status & (1 << 4) != 0 {
            // PoolStatusBitIndex::Swap = 4 (OpenPositionOrIncreaseLiquidity,
            // DecreaseLiquidity, CollectFee, CollectReward, Swap)
            return Err(QuoteError::Disabled);
        }
        if let Some(now) = self.now {
            if !(now > self.open_time) {
                return Err(QuoteError::Disabled);
            }
        }
        if self.dynamic_fee_enabled {
            return Err(QuoteError::Unsupported("raydium_clmm dynamic fee"));
        }
        let is_fee_on_input = self.is_fee_on_input(zero_for_one)?;
        let limit = if sqrt_price_limit_x64 != 0 {
            sqrt_price_limit_x64
        } else if zero_for_one {
            tick_math::MIN_SQRT_PRICE_X64 + 1
        } else {
            tick_math::MAX_SQRT_PRICE_X64 - 1
        };
        let ok = if zero_for_one {
            limit < self.sqrt_price_x64 && limit > tick_math::MIN_SQRT_PRICE_X64
        } else {
            limit > self.sqrt_price_x64 && limit < tick_math::MAX_SQRT_PRICE_X64
        };
        if !ok {
            return Err(QuoteError::InsufficientLiquidity); // SqrtPriceLimitOverflow
        }
        // first_tick_array_index_with_extension_info
        let (init, start) = if self.overflows_default_bitmap(self.tick_current) {
            if self.bitmap_extension.is_none() {
                return Err(QuoteError::Unsupported("raydium_clmm tick-array bitmap extension"));
            }
            let cur_start = Self::array_start_index(self.tick_current, self.tick_spacing);
            let stride = TICK_ARRAY_SIZE * i32::from(self.tick_spacing);
            let slot_idx = cur_start.div_euclid(stride);
            if !(MIN_EXT_SLOT_INCL..=MAX_EXT_SLOT_INCL).contains(&slot_idx) {
                return Err(QuoteError::Unsupported("raydium_clmm tick-array bitmap extension"));
            }
            (self.is_slot_initialized(slot_idx), cur_start)
        } else {
            m(tick_array_bit_map::check_current_tick_array_is_initialized(
                U1024(self.tick_array_bitmap),
                self.tick_current,
                self.tick_spacing,
            ))?
        };
        let (mut first_contains_tick, mut cur_start) = if init {
            (true, start)
        } else {
            let cur = Self::array_start_index(self.tick_current, self.tick_spacing);
            match self.next_array_start(cur, zero_for_one)? {
                Some(s) => (false, s),
                None => return Err(QuoteError::InsufficientLiquidity),
            }
        };
        let mut cur_ticks: &[TickLite] = self.array(cur_start)?.as_slice();
        if let Some(out) = traversed_out.as_deref_mut() {
            out.push(cur_start);
        }
        let mut arrays_used: usize = 1;

        let fee_rate = self.trade_fee_rate;
        let mut remaining = amount_in;
        let mut calculated: u64 = 0;
        let mut fee_total: u64 = 0;
        let mut sqrt_price = self.sqrt_price_x64;
        let mut tick = self.tick_current;
        let mut liquidity = self.liquidity;

        while remaining != 0 && sqrt_price != limit {
            let next_tick = if let Some(t) =
                self.next_initialized_in_slice(cur_ticks, cur_start, tick, zero_for_one)
            {
                t
            } else if !first_contains_tick {
                first_contains_tick = true;
                Self::first_initialized_in_slice(cur_ticks, zero_for_one)?
            } else {
                let nxt = match self.next_array_start(cur_start, zero_for_one)? {
                    Some(s) => s,
                    None => return Err(QuoteError::InsufficientLiquidity),
                };
                arrays_used = arrays_used.saturating_add(1);
                if arrays_used > max_arrays {
                    return Err(QuoteError::InsufficientLiquidity);
                }
                cur_start = nxt;
                cur_ticks = self.array(cur_start)?.as_slice();
                if let Some(out) = traversed_out.as_deref_mut() {
                    out.push(cur_start);
                }
                Self::first_initialized_in_slice(cur_ticks, zero_for_one)?
            };
            // get_target_price_based_on_next_tick
            let tick_next = next_tick.tick.clamp(tick_math::MIN_TICK, tick_math::MAX_TICK);
            let sqrt_next = m(tick_math::get_sqrt_price_at_tick(tick_next))?;
            let target = if (zero_for_one && sqrt_next < limit) || (!zero_for_one && sqrt_next > limit) {
                limit
            } else {
                sqrt_next
            };
            let mut liquidity_next = liquidity;
            // inner loop collapses to one step without dynamic fee
            let step = if sqrt_price != target {
                let r = m(swap_math::compute_swap(
                    sqrt_price,
                    target,
                    liquidity,
                    remaining,
                    fee_rate,
                    true,
                    zero_for_one,
                    is_fee_on_input,
                ))?;
                // apply_swap_amounts (base input)
                let consumed = if is_fee_on_input {
                    r.amount_in.checked_add(r.fee_amount).ok_or(QuoteError::Math)?
                } else {
                    r.amount_in
                };
                remaining = remaining.checked_sub(consumed).ok_or(QuoteError::Math)?;
                calculated = calculated.checked_add(r.amount_out).ok_or(QuoteError::Math)?;
                fee_total = fee_total.checked_add(r.fee_amount).ok_or(QuoteError::Math)?;
                r
            } else {
                swap_math::SwapComputationResult::new(target)
            };
            if sqrt_next == step.sqrt_price_next_x64 {
                if next_tick.has_limit_orders {
                    return Err(QuoteError::Unsupported("raydium_clmm limit orders on crossed tick"));
                }
                if next_tick.liquidity_gross > 0 {
                    let mut net = next_tick.liquidity_net;
                    if zero_for_one {
                        net = -net;
                    }
                    liquidity_next = m(liquidity_math::add_delta(liquidity, net))?;
                }
                tick = if zero_for_one { tick_next - 1 } else { tick_next };
            } else if sqrt_price != step.sqrt_price_next_x64 {
                tick = m(tick_math::get_tick_at_sqrt_price(step.sqrt_price_next_x64))?;
            }
            sqrt_price = step.sqrt_price_next_x64;
            liquidity = liquidity_next;
        }
        // exact_internal: with limit 0 no partial fill; both legs non-zero
        if remaining != 0 && sqrt_price_limit_x64 == 0 {
            return Err(QuoteError::InsufficientLiquidity);
        }
        let consumed = amount_in - remaining;
        if calculated == 0 || consumed == 0 {
            return Err(QuoteError::ZeroAmount);
        }
        Ok((
            Quote { amount_in: consumed, amount_out: calculated, fee: fee_total },
            sqrt_price,
            tick,
            liquidity,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_tick_array(start_tick: i32, init_ticks: &[(usize, i32, i128, u128)]) -> Vec<u8> {
        let mut d = vec![0u8; TICK_ARRAY_LEN];
        d[..8].copy_from_slice(&TICK_ARRAY_DISC);
        d[40..44].copy_from_slice(&start_tick.to_le_bytes());
        for &(slot_off, tick, net, gross) in init_ticks {
            let b = TICKS_OFFSET + slot_off * TICK_STRIDE;
            d[b..b + 4].copy_from_slice(&tick.to_le_bytes());
            d[b + 4..b + 20].copy_from_slice(&net.to_le_bytes());
            d[b + 20..b + 36].copy_from_slice(&gross.to_le_bytes());
        }
        d
    }

    fn mk_pool_and_cfg(tick_current: i32) -> (Vec<u8>, Vec<u8>) {
        let mut pool = vec![0u8; POOL_LEN];
        pool[..8].copy_from_slice(&POOL_DISC);
        pool[off::TICK_SPACING..off::TICK_SPACING + 2].copy_from_slice(&1u16.to_le_bytes());
        pool[off::LIQUIDITY..off::LIQUIDITY + 16].copy_from_slice(&10_000_000_000u128.to_le_bytes());
        let sqrt_p = tick_math::get_sqrt_price_at_tick(tick_current).unwrap();
        pool[off::SQRT_PRICE..off::SQRT_PRICE + 16].copy_from_slice(&sqrt_p.to_le_bytes());
        pool[off::TICK_CURRENT..off::TICK_CURRENT + 4].copy_from_slice(&tick_current.to_le_bytes());

        let mut cfg = vec![0u8; 64];
        cfg[..8].copy_from_slice(&CONFIG_DISC);
        cfg[off::CFG_TICK_SPACING..off::CFG_TICK_SPACING + 2].copy_from_slice(&1u16.to_le_bytes());
        cfg[off::CFG_TRADE_FEE_RATE..off::CFG_TRADE_FEE_RATE + 4]
            .copy_from_slice(&2_500u32.to_le_bytes());
        (pool, cfg)
    }

    fn set_ext_slot_bit(ext: &mut [u8], slot_idx: i32) {
        if slot_idx >= TICK_ARRAY_BITMAP_SIZE {
            let rel = (slot_idx - TICK_ARRAY_BITMAP_SIZE) as usize;
            let seg = rel / 512;
            let bit = rel % 512;
            let off = 40 + seg * 64 + (bit / 64) * 8;
            let mut w = u64::from_le_bytes(ext[off..off + 8].try_into().unwrap());
            w |= 1u64 << (bit % 64);
            ext[off..off + 8].copy_from_slice(&w.to_le_bytes());
        } else {
            let dist = (-TICK_ARRAY_BITMAP_SIZE - 1 - slot_idx) as usize;
            let seg = dist / 512;
            let rem = dist % 512;
            let bit = 511 - rem;
            let off = 936 + seg * 64 + (bit / 64) * 8;
            let mut w = u64::from_le_bytes(ext[off..off + 8].try_into().unwrap());
            w |= 1u64 << (bit % 64);
            ext[off..off + 8].copy_from_slice(&w.to_le_bytes());
        }
    }

    #[test]
    fn clmm_quotes_with_bitmap_extension_positive_and_negative_ranges() {
        // 1. Positive extension slot 600 (start = 36_000, tick_current = 36_010)
        let (pool_pos, cfg) = mk_pool_and_cfg(36_010);
        let ta_pos = mk_tick_array(36_000, &[(0, 36_000, 10_000_000_000, 10_000_000_000)]);
        let mut ext_pos_bytes = vec![0u8; TICK_ARRAY_BITMAP_EXT_LEN];
        set_ext_slot_bit(&mut ext_pos_bytes, 600);
        let ext_pos = parse_bitmap_extension(&ext_pos_bytes).unwrap();

        let no_ext = ClmmPool::from_accounts(&pool_pos, &cfg, &[&ta_pos]).unwrap();
        assert!(matches!(
            no_ext.quote_exact_in(100_000, true),
            Err(QuoteError::Unsupported(_))
        ));

        let with_ext = no_ext.with_bitmap_extension(Some(ext_pos));
        let q_pos = with_ext.quote_exact_in(100_000, true).unwrap();
        assert!(q_pos.amount_out > 0);

        // 2. Negative extension slot -600 (start = -36_000, tick_current = -35_990)
        let (pool_neg, _) = mk_pool_and_cfg(-35_990);
        let ta_neg = mk_tick_array(-36_000, &[(59, -35_941, -10_000_000_000, 10_000_000_000)]);
        let mut ext_neg_bytes = vec![0u8; TICK_ARRAY_BITMAP_EXT_LEN];
        set_ext_slot_bit(&mut ext_neg_bytes, -600);
        let ext_neg = parse_bitmap_extension(&ext_neg_bytes).unwrap();

        let q_neg = ClmmPool::from_accounts(&pool_neg, &cfg, &[&ta_neg])
            .unwrap()
            .with_bitmap_extension(Some(ext_neg))
            .quote_exact_in(100_000, false)
            .unwrap();
        assert!(q_neg.amount_out > 0);
    }
}
