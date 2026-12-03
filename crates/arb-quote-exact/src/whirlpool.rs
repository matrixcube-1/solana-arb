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

    /// Consecutive known arrays from the current one in swap direction,
    /// capped at `budget` (`<= MAX_ARRAYS`). Also returns `true` when the
    /// sequence stopped strictly because `budget` was reached (rather than a
    /// missing array in the store).
    fn sequence_bounded(
        &self,
        a_to_b: bool,
        budget: usize,
    ) -> ([Option<owc::TickArrayFacade>; MAX_ARRAYS], bool) {
        let cap = budget.min(MAX_ARRAYS);
        let n = TICKS_PER_ARRAY * i32::from(self.tick_spacing);
        if n <= 0 {
            return ([None; MAX_ARRAYS], false);
        }
        let (min_start, max_start) = Self::valid_array_start_bounds(self.tick_spacing);
        let mut start = Self::array_start_index(self.tick_current_index, self.tick_spacing);
        let mut out: [Option<owc::TickArrayFacade>; MAX_ARRAYS] = [None; MAX_ARRAYS];
        let mut count = 0usize;
        for slot in out.iter_mut().take(cap) {
            if start < min_start || start > max_start {
                break;
            }
            *slot = if let Some(a) = self.arrays.get(&start) {
                Some(*a)
            } else if self.empty_arrays.contains(&start) {
                Some(owc::TickArrayFacade {
                    start_tick_index: start,
                    ticks: [owc::TickFacade::default(); 88],
                })
            } else {
                return (out, false);
            };
            count += 1;
            start = start.saturating_add(if a_to_b { -n } else { n });
        }
        let capped_by_budget = count == cap && budget < MAX_ARRAYS;
        (out, capped_by_budget)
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

    pub fn quote_exact_in_with_limit_and_budget(
        &self,
        amount_in: u64,
        a_to_b: bool,
        sqrt_price_limit: u128,
        max_arrays: usize,
    ) -> Result<Quote, QuoteError> {
        if self.is_adaptive_fee() {
            return Err(QuoteError::Unsupported("whirlpool adaptive fee"));
        }
        if amount_in == 0 {
            return Err(QuoteError::ZeroAmount);
        }
        if max_arrays == 0 {
            return Err(QuoteError::InsufficientLiquidity);
        }
        let (seq, capped_by_budget) = self.sequence_bounded(a_to_b, max_arrays);
        if seq[0].is_none() {
            return Err(QuoteError::MissingArrays);
        }
        let seq = owc::TickArraySequence::new(seq, self.tick_spacing)
            .map_err(|_| QuoteError::MissingArrays)?;
        // Stop at the edge of the known/budgeted arrays: the 1.0.4 core keeps
        // returning the sequence edge as next tick (it would spin there),
        // and the program itself errors past the arrays it was given.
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
        let facade = owc::WhirlpoolFacade {
            tick_spacing: self.tick_spacing,
            fee_rate: self.fee_rate,
            protocol_fee_rate: self.protocol_fee_rate,
            liquidity: self.liquidity,
            sqrt_price: self.sqrt_price,
            tick_current_index: self.tick_current_index,
            ..Default::default()
        };
        let r = owc::compute_swap(amount_in, limit, facade, seq, a_to_b, true, 0).map_err(|e| {
            if e == owc::TICK_INDEX_OUT_OF_BOUNDS || e == owc::TICK_ARRAY_NOT_EVENLY_SPACED || e == owc::TICK_INDEX_NOT_IN_ARRAY {
                if capped_by_budget {
                    QuoteError::InsufficientLiquidity
                } else {
                    QuoteError::MissingArrays
                }
            } else {
                QuoteError::Math
            }
        })?;
        let (consumed, out) = if a_to_b { (r.token_a, r.token_b) } else { (r.token_b, r.token_a) };
        if consumed != amount_in && !user_limit_binds {
            // stopped at the known/budgeted array edge (or the global price bound)
            return Err(if capped_by_budget {
                QuoteError::InsufficientLiquidity
            } else {
                QuoteError::MissingArrays
            });
        }
        if out == 0 || consumed == 0 {
            return Err(QuoteError::ZeroAmount);
        }
        Ok(Quote { amount_in: consumed, amount_out: out, fee: r.trade_fee })
    }
}
