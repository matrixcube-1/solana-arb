//! Orca Whirlpool exact-in quote via `orca_whirlpools_core =1.0.4`
//! (`compute_swap`, Apache-2.0) fed from raw account bytes.
//!
//! Handles both tick-array layouts (FixedTickArray 9 988 B and
//! DynamicTickArray). Fail-closed on adaptive-fee pools
//! (`fee_tier_index != tick_spacing`: the 1.0.4 core has no adaptive
//! fee). `fee_rate` is used at full precision (hundredths of a bp /
//! 1e6) — the old parser's `fee_rate / 100` truncated 650 → 6 bps.
use std::collections::{BTreeMap, BTreeSet};

use crate::bytes::*;
use crate::{ExactQuote, Quote, QuoteError};
use orca_whirlpools_core as owc;

const WHIRLPOOL_DISC: [u8; 8] = [63, 149, 209, 12, 225, 128, 99, 9];
const FIXED_TA_DISC: [u8; 8] = [69, 97, 189, 190, 110, 7, 66, 187];
const DYNAMIC_TA_DISC: [u8; 8] = [17, 216, 246, 142, 225, 199, 218, 56];
pub const WHIRLPOOL_LEN: usize = 653;
pub const TICKS_PER_ARRAY: i32 = 88;
const FIXED_TA_LEN: usize = 9988;
const TICK_LEN: usize = 113;
/// Max arrays one swap may traverse (swap_v2: 3 + 3 supplemental).
pub const MAX_ARRAYS: usize = 6;
/// Max arrays carried by a single Direct-CPI `swap` instruction (`tx_array_budget`).
pub const MAX_TX_ARRAYS: usize = crate::MAX_TX_ARRAYS;

pub mod off {
    pub const TICK_SPACING: usize = 41;
    pub const FEE_TIER_INDEX_SEED: usize = 43;
    pub const FEE_RATE: usize = 45;
    pub const PROTOCOL_FEE_RATE: usize = 47;
    pub const LIQUIDITY: usize = 49;
    pub const SQRT_PRICE: usize = 65;
    pub const TICK_CURRENT: usize = 81;
    pub const MINT_A: usize = 101;
    pub const VAULT_A: usize = 133;
    pub const MINT_B: usize = 181;
    pub const VAULT_B: usize = 213;
}

#[derive(Debug, Clone)]
pub struct WhirlpoolPool {
    pub tick_spacing: u16,
    pub fee_tier_index: u16,
    /// hundredths of a basis point (denominator 1e6)
    pub fee_rate: u16,
    pub protocol_fee_rate: u16,
    pub liquidity: u128,
    pub sqrt_price: u128,
    pub tick_current_index: i32,
    pub arrays: BTreeMap<i32, owc::TickArrayFacade>,
    /// starts proven not to exist on chain (treated as all-uninitialised)
    pub empty_arrays: BTreeSet<i32>,
    /// Maximum tick arrays a swap may traverse (`MAX_ARRAYS` by default;
    /// set to `MAX_TX_ARRAYS = 3` via `with_max_arrays` for Direct-CPI sizing).
    pub max_arrays: usize,
}

fn tick_from(d: &[u8], o: usize, initialized: bool) -> Option<owc::TickFacade> {
    Some(owc::TickFacade {
        initialized,
        liquidity_net: i128_at(d, o)?,
        liquidity_gross: u128_at(d, o + 16)?,
        fee_growth_outside_a: u128_at(d, o + 32)?,
        fee_growth_outside_b: u128_at(d, o + 48)?,
        reward_growths_outside: [u128_at(d, o + 64)?, u128_at(d, o + 80)?, u128_at(d, o + 96)?],
    })
}

/// Parse a Fixed or Dynamic tick array → facade.
pub fn parse_tick_array(d: &[u8]) -> Result<owc::TickArrayFacade, QuoteError> {
    let e = QuoteError::BadAccount("whirlpool tick array");
    let start = i32_at(d, 8).ok_or(e)?;
    let mut ticks = [owc::TickFacade::default(); 88];
    if disc_ok(d, &FIXED_TA_DISC) && d.len() == FIXED_TA_LEN {
        for (i, t) in ticks.iter_mut().enumerate() {
            let b = 12 + i * TICK_LEN;
            *t = tick_from(d, b + 1, d[b] != 0).ok_or(e)?;
        }
    } else if disc_ok(d, &DYNAMIC_TA_DISC) {
        // start @8, whirlpool @12, tick_bitmap u128 @44, ticks @60
        let mut p = 60;
        for t in ticks.iter_mut() {
            match *d.get(p).ok_or(e)? {
                0 => p += 1,
                1 => {
                    *t = tick_from(d, p + 1, true).ok_or(e)?;
                    p += 1 + 112;
                }
                _ => return Err(e),
            }
        }
    } else {
        return Err(e);
    }
    Ok(owc::TickArrayFacade { start_tick_index: start, ticks })
}

#[derive(Clone, Copy)]
enum BorrowedTickArray<'a> {
    Loaded(&'a owc::TickArrayFacade),
    Empty(i32),
}

impl<'a> BorrowedTickArray<'a> {
    #[inline]
    fn start_tick_index(&self) -> i32 {
        match *self {
            Self::Loaded(a) => a.start_tick_index,
            Self::Empty(start) => start,
        }
    }
}

/// Zero-copy borrowed replacement for `owc::TickArraySequence<MAX_ARRAYS>` (~120 B on stack
/// instead of ~67,776 B of copied `TickArrayFacade` arrays).
struct BorrowedTickArraySequence<'a> {
    slots: [Option<BorrowedTickArray<'a>>; MAX_ARRAYS],
    len: usize,
    tick_spacing: u16,
    stride: i32,
    first_start_unclamped: i32,
}

impl<'a> BorrowedTickArraySequence<'a> {
    fn new(
        mut slots: [Option<BorrowedTickArray<'a>>; MAX_ARRAYS],
        len: usize,
        tick_spacing: u16,
        a_to_b: bool,
    ) -> Result<Self, owc::CoreError> {
        let stride = TICKS_PER_ARRAY.checked_mul(i32::from(tick_spacing)).ok_or(owc::TICK_INDEX_OUT_OF_BOUNDS)?;
        if len == 0 || stride <= 0 {
            return Err(owc::TICK_SEQUENCE_EMPTY);
        }
        if a_to_b {
            slots[..len].reverse();
        }
        let Some(first) = slots[0] else {
            return Err(owc::TICK_SEQUENCE_EMPTY);
        };
        for i in 0..len.saturating_sub(1) {
            let cur_s = slots[i].map(|s| s.start_tick_index()).unwrap_or(i32::MAX);
            let next_s = slots[i + 1].map(|s| s.start_tick_index()).unwrap_or(i32::MAX);
            if next_s != i32::MAX && i64::from(next_s) - i64::from(cur_s) != i64::from(stride) {
                return Err(owc::TICK_ARRAY_NOT_EVENLY_SPACED);
            }
        }
        Ok(Self {
            slots,
            len,
            tick_spacing,
            stride,
            first_start_unclamped: first.start_tick_index(),
        })
    }

    #[inline]
    fn start_index(&self) -> i32 {
        self.first_start_unclamped.max(owc::MIN_TICK_INDEX)
    }

    #[inline]
    fn end_index(&self) -> i32 {
        let last_start = self.slots[self.len - 1]
            .map(|s| s.start_tick_index())
            .unwrap_or(self.first_start_unclamped);
        let end_i64 = i64::from(last_start) + i64::from(self.stride) - 1;
        end_i64.min(i64::from(owc::MAX_TICK_INDEX)) as i32
    }

    #[inline]
    fn slot_for_tick(&self, tick_index: i32) -> Result<Option<BorrowedTickArray<'a>>, owc::CoreError> {
        let diff = i64::from(tick_index) - i64::from(self.first_start_unclamped);
        let idx = diff / i64::from(self.stride);
        if idx < 0 || idx >= self.len as i64 {
            return Err(owc::TICK_INDEX_OUT_OF_BOUNDS);
        }
        Ok(self.slots[idx as usize])
    }

    fn next_initialized_tick(
        &self,
        tick_index: i32,
    ) -> Result<(Option<&'a owc::TickFacade>, i32), owc::CoreError> {
        let array_start_index = self.start_index();
        let array_end_index = self.end_index();
        let spacing = i64::from(self.tick_spacing);
        let stride = i64::from(self.stride);
        let mut next_index = {
            let t = i64::from(tick_index);
            let rem = t.rem_euclid(spacing);
            t - rem + spacing
        };
        loop {
            if next_index > i64::from(array_end_index) {
                return Ok((None, array_end_index));
            }
            if next_index < i64::from(array_start_index) {
                return Err(owc::TICK_INDEX_OUT_OF_BOUNDS);
            }
            let next_i32 = next_index as i32;
            let Some(slot) = self.slot_for_tick(next_i32)? else {
                return Err(owc::TICK_INDEX_OUT_OF_BOUNDS);
            };
            match slot {
                BorrowedTickArray::Empty(arr_start) => {
                    next_index = i64::from(arr_start) + stride;
                }
                BorrowedTickArray::Loaded(arr) => {
                    let mut idx_in_arr =
                        ((i64::from(next_i32) - i64::from(arr.start_tick_index)) / spacing) as usize;
                    while idx_in_arr < TICKS_PER_ARRAY as usize {
                        let tick = &arr.ticks[idx_in_arr];
                        if tick.initialized {
                            let found_tick = arr.start_tick_index + (idx_in_arr as i32) * i32::from(self.tick_spacing);
                            if found_tick > array_end_index {
                                return Ok((None, array_end_index));
                            }
                            return Ok((Some(tick), found_tick));
                        }
                        idx_in_arr += 1;
                    }
                    next_index = i64::from(arr.start_tick_index) + stride;
                }
            }
        }
    }

    fn prev_initialized_tick(
        &self,
        tick_index: i32,
    ) -> Result<(Option<&'a owc::TickFacade>, i32), owc::CoreError> {
        let array_start_index = self.start_index();
        let array_end_index = self.end_index();
        let spacing = i64::from(self.tick_spacing);
        let mut prev_index = i64::from(tick_index).div_euclid(spacing) * spacing;
        loop {
            if prev_index < i64::from(array_start_index) {
                return Ok((None, array_start_index));
            }
            if prev_index > i64::from(array_end_index) {
                return Err(owc::TICK_INDEX_OUT_OF_BOUNDS);
            }
            let prev_i32 = prev_index as i32;
            let Some(slot) = self.slot_for_tick(prev_i32)? else {
                return Err(owc::TICK_INDEX_OUT_OF_BOUNDS);
            };
            match slot {
                BorrowedTickArray::Empty(arr_start) => {
                    prev_index = i64::from(arr_start) - spacing;
                }
                BorrowedTickArray::Loaded(arr) => {
                    let mut idx_in_arr =
                        ((i64::from(prev_i32) - i64::from(arr.start_tick_index)) / spacing) as isize;
                    while idx_in_arr >= 0 {
                        let tick = &arr.ticks[idx_in_arr as usize];
                        if tick.initialized {
                            let found_tick = arr.start_tick_index + (idx_in_arr as i32) * i32::from(self.tick_spacing);
                            if found_tick < array_start_index {
                                return Ok((None, array_start_index));
                            }
                            return Ok((Some(tick), found_tick));
                        }
                        idx_in_arr -= 1;
                    }
                    prev_index = i64::from(arr.start_tick_index) - spacing;
                }
            }
        }
    }
}

impl WhirlpoolPool {
    pub fn from_accounts(
        pool: &[u8],
        tick_arrays: &[&[u8]],
        known_empty_starts: &[i32],
    ) -> Result<Self, QuoteError> {
        if pool.len() < WHIRLPOOL_LEN || !disc_ok(pool, &WHIRLPOOL_DISC) {
            return Err(QuoteError::BadAccount("whirlpool"));
        }
        let e = QuoteError::BadAccount("whirlpool read");
        let mut arrays = BTreeMap::new();
        for d in tick_arrays {
            let ta = parse_tick_array(d)?;
            arrays.insert(ta.start_tick_index, ta);
        }
        Ok(Self {
            tick_spacing: u16_at(pool, off::TICK_SPACING).ok_or(e)?,
            fee_tier_index: u16_at(pool, off::FEE_TIER_INDEX_SEED).ok_or(e)?,
            fee_rate: u16_at(pool, off::FEE_RATE).ok_or(e)?,
            protocol_fee_rate: u16_at(pool, off::PROTOCOL_FEE_RATE).ok_or(e)?,
            liquidity: u128_at(pool, off::LIQUIDITY).ok_or(e)?,
            sqrt_price: u128_at(pool, off::SQRT_PRICE).ok_or(e)?,
            tick_current_index: i32_at(pool, off::TICK_CURRENT).ok_or(e)?,
            arrays,
            empty_arrays: known_empty_starts.iter().copied().collect(),
            max_arrays: MAX_ARRAYS,
        })
    }

    pub fn with_max_arrays(mut self, max_arrays: usize) -> Self {
        self.max_arrays = max_arrays;
        self
    }

    pub fn array_start_index(tick: i32, tick_spacing: u16) -> i32 {
        let n = TICKS_PER_ARRAY * i32::from(tick_spacing);
        tick.div_euclid(n) * n
    }

    pub fn valid_array_start_bounds(tick_spacing: u16) -> (i32, i32) {
        let n = TICKS_PER_ARRAY * i32::from(tick_spacing);
        if n <= 0 {
            return (0, 0);
        }
        (
            owc::MIN_TICK_INDEX.div_euclid(n) * n,
            owc::MAX_TICK_INDEX.div_euclid(n) * n,
        )
    }

    pub fn is_adaptive_fee(&self) -> bool {
        self.fee_tier_index != self.tick_spacing
    }

    /// Fee in exact parts-per-million (no truncation to bps).
    pub fn fee_ppm(&self) -> u32 {
        u32::from(self.fee_rate)
    }

    /// Consecutive known borrowed arrays from the current one in swap direction,
    /// capped at `budget` (`<= MAX_ARRAYS`). Also returns `true` when the
    /// sequence stopped strictly because `budget` was reached (rather than a
    /// missing array in the store).
    fn sequence_bounded(
        &self,
        a_to_b: bool,
        budget: usize,
    ) -> ([Option<BorrowedTickArray<'_>>; MAX_ARRAYS], usize, bool) {
        let cap = budget.min(MAX_ARRAYS);
        let Some(n) = TICKS_PER_ARRAY.checked_mul(i32::from(self.tick_spacing)) else {
            return ([None; MAX_ARRAYS], 0, false);
        };
        if n <= 0 {
            return ([None; MAX_ARRAYS], 0, false);
        }
        let (min_start, max_start) = Self::valid_array_start_bounds(self.tick_spacing);
        let mut start = Self::array_start_index(self.tick_current_index, self.tick_spacing);
        let step = if a_to_b { -n } else { n };
        let mut out: [Option<BorrowedTickArray<'_>>; MAX_ARRAYS] = [None; MAX_ARRAYS];
        let mut count = 0usize;
        for slot in out.iter_mut().take(cap) {
            if start < min_start || start > max_start {
                break;
            }
            *slot = if let Some(a) = self.arrays.get(&start) {
                Some(BorrowedTickArray::Loaded(a))
            } else if self.empty_arrays.contains(&start) {
                Some(BorrowedTickArray::Empty(start))
            } else {
                return (out, count, false);
            };
            count += 1;
            match start.checked_add(step) {
                Some(next) => start = next,
                None => break,
            }
        }
        let capped_by_budget = count == cap && budget < MAX_ARRAYS;
        (out, count, capped_by_budget)
    }
}

impl ExactQuote for WhirlpoolPool {
    /// `a_to_b` = token_a → token_b, amount_specified_is_input,
    /// sqrt_price_limit = MIN/MAX (full fill required).
    fn quote_exact_in(&self, amount_in: u64, a_to_b: bool) -> Result<Quote, QuoteError> {
        self.quote_exact_in_with_limit_and_budget(amount_in, a_to_b, 0, self.max_arrays)
    }

    fn quote_exact_in_bounded(
        &self,
        amount_in: u64,
        a_to_b: bool,
        max_arrays: usize,
    ) -> Result<Quote, QuoteError> {
        self.quote_exact_in_with_limit_and_budget(amount_in, a_to_b, 0, max_arrays)
    }
}

impl WhirlpoolPool {
    /// Exact-in capped to `max_arrays` traversed tick arrays (`tx_array_budget`).
    pub fn quote_exact_in_bounded(
        &self,
        amount_in: u64,
        a_to_b: bool,
        max_arrays: usize,
    ) -> Result<Quote, QuoteError> {
        self.quote_exact_in_with_limit_and_budget(amount_in, a_to_b, 0, max_arrays)
    }

    /// Exact-in with an explicit `sqrt_price_limit` (0 = MIN/MAX). A
    /// limit inside the known arrays may partially fill: `Quote::amount_in`
    /// is then the input actually consumed.
    pub fn quote_exact_in_with_limit(
        &self,
        amount_in: u64,
        a_to_b: bool,
        sqrt_price_limit: u128,
    ) -> Result<Quote, QuoteError> {
        self.quote_exact_in_with_limit_and_budget(
            amount_in,
            a_to_b,
            sqrt_price_limit,
            self.max_arrays,
        )
    }

    /// Resolve exact traversed Orca Whirlpool `TickArray` start indices for `amount_in`,
    /// accounting for the `!a_to_b` upper-boundary crossing (`end_sqrt_price >
    /// tick_index_to_sqrt_price((last_traversed + stride - 1).min(MAX_TICK_INDEX))`)
    /// so `Custom(6023) InvalidTickArraySequence` cannot trigger on boundary fills,
    /// and appending up to `margin_arrays` tracked neighbor arrays (capped at `self.max_arrays`).
    pub fn resolve_swap_tick_arrays(
        &self,
        amount_in: u64,
        a_to_b: bool,
        margin_arrays: usize,
    ) -> Result<(Quote, Vec<i32>), QuoteError> {
        let cap = self.max_arrays.min(MAX_ARRAYS);
        let (q, end_sqrt_price, end_tick, _) =
            self.swap_internal_with_end_state(amount_in, a_to_b, 0, self.max_arrays)?;
        let stride = TICKS_PER_ARRAY * i32::from(self.tick_spacing);
        if stride <= 0 {
            return Err(QuoteError::BadAccount("whirlpool tick_spacing"));
        }
        let (min_start, max_start) = Self::valid_array_start_bounds(self.tick_spacing);
        let first_start =
            Self::array_start_index(self.tick_current_index, self.tick_spacing).clamp(min_start, max_start);
        let mut last_traversed =
            Self::array_start_index(end_tick, self.tick_spacing).clamp(min_start, max_start);

        if !a_to_b && last_traversed < max_start {
            let boundary_tick = last_traversed
                .saturating_add(stride - 1)
                .clamp(owc::MIN_TICK_INDEX, owc::MAX_TICK_INDEX);
            let boundary_sqrt_price: u128 = owc::tick_index_to_sqrt_price(boundary_tick).into();
            if end_sqrt_price > boundary_sqrt_price {
                last_traversed = last_traversed.saturating_add(stride).clamp(min_start, max_start);
            }
        }

        let step = if a_to_b { -stride } else { stride };
        let mut starts = Vec::with_capacity(cap.max(1));
        let mut cur = first_start;
        loop {
            if !starts.contains(&cur) {
                starts.push(cur);
            }
            if cur == last_traversed || starts.len() >= cap {
                break;
            }
            let nxt = cur.saturating_add(step).clamp(min_start, max_start);
            if nxt == cur {
                break;
            }
            cur = nxt;
        }

        for _ in 0..margin_arrays {
            if starts.len() >= cap {
                break;
            }
            let Some(&last) = starts.last() else {
                break;
            };
            let nxt = last.saturating_add(step);
            if nxt < min_start || nxt > max_start || starts.contains(&nxt) {
                break;
            }
            if self.arrays.contains_key(&nxt) || self.empty_arrays.contains(&nxt) {
                starts.push(nxt);
            } else {
                break;
            }
        }

        Ok((q, starts))
    }

    pub fn quote_exact_in_with_limit_and_budget(
        &self,
        amount_in: u64,
        a_to_b: bool,
        sqrt_price_limit: u128,
        max_arrays: usize,
    ) -> Result<Quote, QuoteError> {
        self.swap_internal_with_end_state(amount_in, a_to_b, sqrt_price_limit, max_arrays)
            .map(|(q, _, _, _)| q)
    }

    /// Apply a client swap virtually to a cloned [`WhirlpoolPool`] (`0-ULP`), returning the
    /// updated pool (`sqrt_price`, `tick_current_index`, `liquidity`) and the exact [`Quote`].
    pub fn apply_virtual_swap_exact_in(
        &self,
        amount_in: u64,
        a_to_b: bool,
        max_arrays: usize,
    ) -> Result<(Self, Quote), QuoteError> {
        self.apply_virtual_swap_exact_in_with_limit(amount_in, a_to_b, 0, max_arrays)
    }

    /// Apply a client swap with an explicit `sqrt_price_limit` (`0` = unlimited) to a cloned
    /// [`WhirlpoolPool`] (`0-ULP`), failing closed when an already-crossed limit violates bounds.
    pub fn apply_virtual_swap_exact_in_with_limit(
        &self,
        amount_in: u64,
        a_to_b: bool,
        sqrt_price_limit: u128,
        max_arrays: usize,
    ) -> Result<(Self, Quote), QuoteError> {
        let (q, end_sqrt_price, end_tick, end_liquidity) =
            self.swap_internal_with_end_state(amount_in, a_to_b, sqrt_price_limit, max_arrays)?;
        let mut next = self.clone();
        next.sqrt_price = end_sqrt_price;
        next.tick_current_index = end_tick;
        next.liquidity = end_liquidity;
        Ok((next, q))
    }

    fn swap_internal_with_end_state(
        &self,
        amount_in: u64,
        a_to_b: bool,
        sqrt_price_limit: u128,
        max_arrays: usize,
    ) -> Result<(Quote, u128, i32, u128), QuoteError> {
        if self.is_adaptive_fee() {
            return Err(QuoteError::Unsupported("whirlpool adaptive fee"));
        }
        if amount_in == 0 {
            return Err(QuoteError::ZeroAmount);
        }
        if max_arrays == 0 {
            return Err(QuoteError::InsufficientLiquidity);
        }
        if sqrt_price_limit != 0 {
            let ok = if a_to_b {
                sqrt_price_limit < self.sqrt_price && sqrt_price_limit >= owc::MIN_SQRT_PRICE
            } else {
                sqrt_price_limit > self.sqrt_price && sqrt_price_limit <= owc::MAX_SQRT_PRICE
            };
            if !ok {
                return Err(QuoteError::InsufficientLiquidity);
            }
        }
        let (raw_slots, slot_len, capped_by_budget) = self.sequence_bounded(a_to_b, max_arrays);
        if slot_len == 0 || raw_slots[0].is_none() {
            return Err(QuoteError::MissingArrays);
        }
        let seq = BorrowedTickArraySequence::new(raw_slots, slot_len, self.tick_spacing, a_to_b)
            .map_err(|_| QuoteError::MissingArrays)?;
        let edge_tick = if a_to_b { seq.start_index() } else { seq.end_index() };
        let edge_tick = edge_tick.clamp(owc::MIN_TICK_INDEX, owc::MAX_TICK_INDEX);
        let mut limit: u128 = owc::tick_index_to_sqrt_price(edge_tick).into();
        limit = limit.clamp(owc::MIN_SQRT_PRICE, owc::MAX_SQRT_PRICE);
        if (a_to_b && limit >= self.sqrt_price) || (!a_to_b && limit <= self.sqrt_price) {
            return Err(QuoteError::MissingArrays);
        }
        let user_limit_binds = sqrt_price_limit != 0
            && if a_to_b { sqrt_price_limit >= limit } else { sqrt_price_limit <= limit };
        if user_limit_binds {
            limit = sqrt_price_limit;
        }

        let map_err = |e: owc::CoreError| {
            if e == owc::TICK_INDEX_OUT_OF_BOUNDS
                || e == owc::TICK_ARRAY_NOT_EVENLY_SPACED
                || e == owc::TICK_INDEX_NOT_IN_ARRAY
            {
                if capped_by_budget {
                    QuoteError::InsufficientLiquidity
                } else {
                    QuoteError::MissingArrays
                }
            } else {
                QuoteError::Math
            }
        };

        let mut amount_remaining = amount_in;
        let mut amount_calculated: u64 = 0;
        let mut trade_fee: u64 = 0;
        let mut current_sqrt_price = self.sqrt_price;
        let mut current_tick_index = self.tick_current_index;
        let mut current_liquidity = self.liquidity;

        while amount_remaining > 0 && limit != current_sqrt_price {
            let (next_tick, next_tick_index) = if a_to_b {
                seq.prev_initialized_tick(current_tick_index)
                    .map_err(map_err)?
            } else {
                seq.next_initialized_tick(current_tick_index)
                    .map_err(map_err)?
            };
            let next_tick_sqrt_price: u128 =
                owc::tick_index_to_sqrt_price(next_tick_index.into()).into();
            let target_sqrt_price = if a_to_b {
                next_tick_sqrt_price.max(limit)
            } else {
                next_tick_sqrt_price.min(limit)
            };

            let initial_fixed_delta = if a_to_b {
                owc::try_get_amount_delta_a(
                    current_sqrt_price,
                    target_sqrt_price,
                    current_liquidity,
                    true,
                )
            } else {
                owc::try_get_amount_delta_b(
                    current_sqrt_price,
                    target_sqrt_price,
                    current_liquidity,
                    true,
                )
            };
            let is_initial_overflow = initial_fixed_delta == Err(owc::AMOUNT_EXCEEDS_MAX_U64);
            let amount_after_fee =
                owc::try_apply_swap_fee(amount_remaining, self.fee_rate).map_err(map_err)?;
            let next_sqrt_price: u128 =
                if !is_initial_overflow && initial_fixed_delta.map_err(map_err)? <= amount_after_fee
                {
                    target_sqrt_price
                } else if a_to_b {
                    owc::try_get_next_sqrt_price_from_a(
                        current_sqrt_price,
                        current_liquidity,
                        amount_after_fee,
                        true,
                    )
                    .map_err(map_err)?
                } else {
                    owc::try_get_next_sqrt_price_from_b(
                        current_sqrt_price,
                        current_liquidity,
                        amount_after_fee,
                        true,
                    )
                    .map_err(map_err)?
                };
            let is_max_swap = next_sqrt_price == target_sqrt_price;
            let step_out = if a_to_b {
                owc::try_get_amount_delta_b(
                    current_sqrt_price,
                    next_sqrt_price,
                    current_liquidity,
                    false,
                )
                .map_err(map_err)?
            } else {
                owc::try_get_amount_delta_a(
                    current_sqrt_price,
                    next_sqrt_price,
                    current_liquidity,
                    false,
                )
                .map_err(map_err)?
            };
            let step_in = if !is_max_swap || is_initial_overflow {
                if a_to_b {
                    owc::try_get_amount_delta_a(
                        current_sqrt_price,
                        next_sqrt_price,
                        current_liquidity,
                        true,
                    )
                    .map_err(map_err)?
                } else {
                    owc::try_get_amount_delta_b(
                        current_sqrt_price,
                        next_sqrt_price,
                        current_liquidity,
                        true,
                    )
                    .map_err(map_err)?
                }
            } else {
                initial_fixed_delta.map_err(map_err)?
            };
            let step_fee = if !is_max_swap {
                amount_remaining
                    .checked_sub(step_in)
                    .ok_or(QuoteError::Math)?
            } else {
                let pre_fee =
                    owc::try_reverse_apply_swap_fee(step_in, self.fee_rate).map_err(map_err)?;
                pre_fee.checked_sub(step_in).ok_or(QuoteError::Math)?
            };

            trade_fee = trade_fee.checked_add(step_fee).ok_or(QuoteError::Math)?;
            amount_remaining = amount_remaining
                .checked_sub(step_in)
                .ok_or(QuoteError::Math)?
                .checked_sub(step_fee)
                .ok_or(QuoteError::Math)?;
            amount_calculated = amount_calculated
                .checked_add(step_out)
                .ok_or(QuoteError::Math)?;

            if next_sqrt_price == next_tick_sqrt_price {
                let liq_net = next_tick.map(|t| t.liquidity_net).unwrap_or(0);
                let abs = liq_net.unsigned_abs();
                let add_pos = if a_to_b { liq_net < 0 } else { liq_net >= 0 };
                current_liquidity = if add_pos {
                    current_liquidity.checked_add(abs).ok_or(QuoteError::Math)?
                } else {
                    current_liquidity.checked_sub(abs).ok_or(QuoteError::Math)?
                };
                current_tick_index = if a_to_b {
                    next_tick_index - 1
                } else {
                    next_tick_index
                };
            } else if next_sqrt_price != current_sqrt_price {
                current_tick_index = owc::sqrt_price_to_tick_index(next_sqrt_price).into();
            }
            current_sqrt_price = next_sqrt_price;
        }

        let consumed = amount_in - amount_remaining;
        if consumed != amount_in && !user_limit_binds {
            return Err(if capped_by_budget {
                QuoteError::InsufficientLiquidity
            } else {
                QuoteError::MissingArrays
            });
        }
        if amount_calculated == 0 || consumed == 0 {
            return Err(QuoteError::ZeroAmount);
        }
        Ok((
            Quote {
                amount_in: consumed,
                amount_out: amount_calculated,
                fee: trade_fee,
            },
            current_sqrt_price,
            current_tick_index,
            current_liquidity,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_pool_with_arrays(
        tick_spacing: u16,
        tick_current_index: i32,
        sqrt_price: u128,
        liquidity: u128,
        array_starts: &[i32],
    ) -> WhirlpoolPool {
        let mut arrays = BTreeMap::new();
        for &s in array_starts {
            arrays.insert(
                s,
                owc::TickArrayFacade {
                    start_tick_index: s,
                    ticks: [owc::TickFacade::default(); 88],
                },
            );
        }
        WhirlpoolPool {
            tick_spacing,
            fee_tier_index: tick_spacing,
            fee_rate: 3_000,
            protocol_fee_rate: 0,
            liquidity,
            sqrt_price,
            tick_current_index,
            arrays,
            empty_arrays: BTreeSet::new(),
            max_arrays: MAX_TX_ARRAYS,
        }
    }

    #[test]
    fn resolve_swap_tick_arrays_deduplicates_single_and_adds_tracked_margin() {
        let ts = 64u16;
        let stride = TICKS_PER_ARRAY * i32::from(ts); // 5632
        let s0 = 0;
        let s1 = stride;
        let s2 = stride * 2;
        let mid_tick = 1000;
        let sqrt_p: u128 = owc::tick_index_to_sqrt_price(mid_tick).into();
        let pool = mk_pool_with_arrays(ts, mid_tick, sqrt_p, 10_000_000_000_000, &[s0, s1, s2]);

        let (q_small, starts_no_margin) = pool.resolve_swap_tick_arrays(100_000, false, 0).unwrap();
        assert_eq!(starts_no_margin, vec![s0]);
        assert!(q_small.amount_out > 0);

        let (_, starts_with_margin) = pool.resolve_swap_tick_arrays(100_000, false, 1).unwrap();
        assert_eq!(starts_with_margin, vec![s0, s1]);

        // Only s0 tracked: margin must NOT attach untracked s1.
        let pool_only_s0 = mk_pool_with_arrays(ts, mid_tick, sqrt_p, 10_000_000_000_000, &[s0]);
        let (_, starts_only_s0) = pool_only_s0
            .resolve_swap_tick_arrays(100_000, false, 1)
            .unwrap();
        assert_eq!(starts_only_s0, vec![s0]);
    }

    #[test]
    fn resolve_swap_tick_arrays_includes_next_array_on_b_to_a_boundary_crossing() {
        let ts = 64u16;
        let stride = TICKS_PER_ARRAY * i32::from(ts); // 5632
        let s0 = 0;
        let s1 = stride;
        // Start just below the top of s0 (`s0 + stride - 1 = 5631`).
        let boundary_tick = s0 + stride - 1;
        let start_sqrt: u128 = owc::tick_index_to_sqrt_price(boundary_tick).into();
        let pool = mk_pool_with_arrays(ts, boundary_tick, start_sqrt, 1_000_000_000, &[s0, s1]);

        let (q, starts) = pool.resolve_swap_tick_arrays(10_000_000, false, 0).unwrap();
        assert!(q.amount_out > 0);
        // Any upward swap from `boundary_tick` pushes `end_sqrt_price > tick_to_sqrt(5631)`,
        // requiring `s1` even if `sqrt_price_to_tick_index` still floors to `5631`.
        assert!(
            starts.contains(&s1),
            "expected boundary crossing to include next array {s1}, got {starts:?}"
        );
    }

    #[test]
    fn resolve_swap_tick_arrays_handles_a_to_b_direction_and_caps_at_max_arrays() {
        let ts = 64u16;
        let stride = TICKS_PER_ARRAY * i32::from(ts); // 5632
        let s0 = 0;
        let sm1 = -stride;
        let sm2 = -stride * 2;
        let start_tick = 100;
        let start_sqrt: u128 = owc::tick_index_to_sqrt_price(start_tick).into();
        let pool = mk_pool_with_arrays(
            ts,
            start_tick,
            start_sqrt,
            1_000_000_000_000,
            &[sm2, sm1, s0],
        );

        let (_, starts) = pool.resolve_swap_tick_arrays(100_000, true, 1).unwrap();
        assert_eq!(starts, vec![s0, sm1]);
    }

    #[test]
    fn borrowed_tick_array_sequence_0ulp_parity_with_owc() {
        assert!(
            std::mem::size_of::<BorrowedTickArraySequence<'_>>() <= 256,
            "BorrowedTickArraySequence stack footprint bloated: {}",
            std::mem::size_of::<BorrowedTickArraySequence<'_>>()
        );

        let make_ticks = |start: i32, ts: u16, seed: i32| -> owc::TickArrayFacade {
            let mut ticks = [owc::TickFacade::default(); 88];
            for (i, t) in ticks.iter_mut().enumerate() {
                if ((i as i32) + seed) % 5 == 0 {
                    t.initialized = true;
                    t.liquidity_net = if (i % 2) == 0 { 100_000 } else { -50_000 };
                    t.liquidity_gross = 100_000;
                }
            }
            let _ = ts;
            owc::TickArrayFacade { start_tick_index: start, ticks }
        };

        // Case 1: first_start < MIN_TICK_INDEX with Empty arrays in both directions.
        let ts = 64u16;
        let stride = TICKS_PER_ARRAY * i32::from(ts); // 5632
        let (min_start, _) = WhirlpoolPool::valid_array_start_bounds(ts);
        assert!(min_start < owc::MIN_TICK_INDEX);
        let s0 = min_start;
        let s1 = s0 + stride;
        let s2 = s1 + stride;
        let s3 = s2 + stride;
        let a0 = make_ticks(s0, ts, 1);
        let a2 = make_ticks(s2, ts, 3);
        let a3 = make_ticks(s3, ts, 4);
        let empty = owc::TickArrayFacade {
            start_tick_index: s1,
            ticks: [owc::TickFacade::default(); 88],
        };

        for a_to_b in [false, true] {
            let (raw_borrowed, len, _) = if a_to_b {
                (
                    [
                        Some(BorrowedTickArray::Loaded(&a3)),
                        Some(BorrowedTickArray::Loaded(&a2)),
                        Some(BorrowedTickArray::Empty(s1)),
                        Some(BorrowedTickArray::Loaded(&a0)),
                        None,
                        None,
                    ],
                    4,
                    false,
                )
            } else {
                (
                    [
                        Some(BorrowedTickArray::Loaded(&a0)),
                        Some(BorrowedTickArray::Empty(s1)),
                        Some(BorrowedTickArray::Loaded(&a2)),
                        Some(BorrowedTickArray::Loaded(&a3)),
                        None,
                        None,
                    ],
                    4,
                    false,
                )
            };
            let bseq = BorrowedTickArraySequence::new(raw_borrowed, len, ts, a_to_b).unwrap();
            let oseq = owc::TickArraySequence::new(
                [Some(a0), Some(empty), Some(a2), Some(a3), None, None],
                ts,
            )
            .unwrap();
            assert_eq!(bseq.start_index(), oseq.start_index());
            assert_eq!(bseq.end_index(), oseq.end_index());
            for probe in [
                owc::MIN_TICK_INDEX - 10,
                owc::MIN_TICK_INDEX,
                s0 + stride - 1,
                s1,
                s1 + ts as i32 * 40,
                s2,
                s3 + stride - 1,
                s3 + stride + 10,
            ] {
                let b_next = bseq.next_initialized_tick(probe).map(|(t, i)| (t.copied(), i));
                let o_next = oseq.next_initialized_tick(probe).map(|(t, i)| (t.copied(), i));
                assert_eq!(b_next, o_next, "next mismatch a_to_b={a_to_b} probe={probe}");

                let b_prev = bseq.prev_initialized_tick(probe).map(|(t, i)| (t.copied(), i));
                let o_prev = oseq.prev_initialized_tick(probe).map(|(t, i)| (t.copied(), i));
                assert_eq!(b_prev, o_prev, "prev mismatch a_to_b={a_to_b} probe={probe}");
            }
        }

        // Case 2: Splash pool extreme tick_spacing = 32896 (i64 end_index guard).
        let splash_ts = 32_896u16;
        let splash_stride = TICKS_PER_ARRAY * i32::from(splash_ts);
        let sp_neg = make_ticks(-splash_stride, splash_ts, 0);
        let sp_zero = make_ticks(0, splash_ts, 2);
        let sp_pos = make_ticks(splash_stride, splash_ts, 4);
        let bseq = BorrowedTickArraySequence::new(
            [
                Some(BorrowedTickArray::Loaded(&sp_neg)),
                Some(BorrowedTickArray::Loaded(&sp_zero)),
                Some(BorrowedTickArray::Loaded(&sp_pos)),
                None,
                None,
                None,
            ],
            3,
            splash_ts,
            false,
        )
        .unwrap();
        let oseq = owc::TickArraySequence::new(
            [Some(sp_neg), Some(sp_zero), Some(sp_pos), None, None, None],
            splash_ts,
        )
        .unwrap();
        assert_eq!(bseq.start_index(), oseq.start_index());
        assert_eq!(bseq.end_index(), oseq.end_index());
        for probe in [-427_648, -32_896, 0, 32_896, 427_648, owc::MAX_TICK_INDEX] {
            assert_eq!(
                bseq.next_initialized_tick(probe).map(|(t, i)| (t.copied(), i)),
                oseq.next_initialized_tick(probe).map(|(t, i)| (t.copied(), i))
            );
            assert_eq!(
                bseq.prev_initialized_tick(probe).map(|(t, i)| (t.copied(), i)),
                oseq.prev_initialized_tick(probe).map(|(t, i)| (t.copied(), i))
            );
        }

        // Case 3: capped_by_budget preserves InsufficientLiquidity vs MissingArrays.
        let mut pool = mk_pool_with_arrays(ts, s0 + stride * 2, owc::tick_index_to_sqrt_price(s0 + stride * 2).into(), 10_000, &[s0, s2, s3]);
        pool.empty_arrays.insert(s1);
        let (_, len_cap, capped) = pool.sequence_bounded(true, 2);
        assert_eq!(len_cap, 2);
        assert!(capped);
        assert!(matches!(
            pool.quote_exact_in_bounded(u64::MAX / 16, true, 2),
            Err(QuoteError::InsufficientLiquidity)
        ));
    }
}
