//! Meteora DLMM (lb_clmm) exact-in quote.
//!
//! Re-implementation of the algorithm in MeteoraAg/dlmm-sdk @1532e54
//! `commons/src/quote.rs` + `extensions/{lb_pair,bin,bin_array}.rs` +
//! `math/*` (the SDK the program team tests against the real program
//! with litesvm). The repo declares no licence, so nothing is copied
//! verbatim; formulas/rounding follow it 1:1:
//! * base fee  = base_factor · bin_step · 10 · 10^base_fee_power_factor
//! * var. fee  = ceil(variable_fee_control · (va · bin_step)² / 1e11)
//! * total     = min(base + var, MAX_FEE_RATE=1e8), precision 1e9
//! * `update_references(now)` once, `update_volatility_accumulator()` per bin
//! * bin fill: MM liquidity, then processed / open limit orders
//! * fee on input (InputOnly) or on Y only (`collect_fee_mode = OnlyY`).
//! Fail-closed: bitmap-extension ranges, missing bin arrays.
use std::collections::BTreeMap;

use crate::bytes::*;
use crate::raydium_clmm::vendor::big_num::{U1024, U256};
use crate::{ExactQuote, Quote, QuoteError};

const LB_PAIR_DISC: [u8; 8] = [33, 11, 49, 98, 181, 101, 177, 13];
const BIN_ARRAY_DISC: [u8; 8] = [92, 142, 92, 220, 5, 148, 70, 181];
const BITMAP_EXT_DISC: [u8; 8] = [80, 111, 124, 113, 55, 237, 18, 5];
pub const LB_PAIR_LEN: usize = 904;
pub const BIN_ARRAY_LEN: usize = 10136;
pub const BIN_ARRAY_BITMAP_EXT_LEN: usize = 1576;
pub const EXTENSION_BINARRAY_BITMAP_SIZE: usize = 12;
pub const MAX_BIN_PER_ARRAY: i32 = 70;
/// Max bin arrays carried by a single Direct-CPI `swap2` instruction (`tx_array_budget`).
pub const MAX_TX_ARRAYS: usize = crate::MAX_TX_ARRAYS;
const BIN_LEN: usize = 144;
const BASIS_POINT_MAX: u64 = 10_000;
const MAX_FEE_RATE: u128 = 100_000_000;
const FEE_PRECISION: u128 = 1_000_000_000;
const MIN_BIN_ID: i32 = -443636;
const MAX_BIN_ID: i32 = 443636;
const BIN_ARRAY_BITMAP_SIZE: i32 = 512;
#[allow(dead_code)] // maker/taker fee split: not part of the taker amount_out
const LIMIT_ORDER_FEE_SHARE: u64 = 5000;
const SCALE_OFFSET: u32 = 64;
const ONE: u128 = 1u128 << SCALE_OFFSET;

pub mod off {
    // StaticParameters @8
    pub const BASE_FACTOR: usize = 8;
    pub const FILTER_PERIOD: usize = 10;
    pub const DECAY_PERIOD: usize = 12;
    pub const REDUCTION_FACTOR: usize = 14;
    pub const VARIABLE_FEE_CONTROL: usize = 16;
    pub const MAX_VOLATILITY_ACCUMULATOR: usize = 20;
    pub const PROTOCOL_SHARE: usize = 32;
    pub const BASE_FEE_POWER_FACTOR: usize = 34;
    pub const FUNCTION_TYPE: usize = 35;
    pub const COLLECT_FEE_MODE: usize = 36;
    // VariableParameters @40
    pub const VOLATILITY_ACCUMULATOR: usize = 40;
    pub const VOLATILITY_REFERENCE: usize = 44;
    pub const INDEX_REFERENCE: usize = 48;
    pub const LAST_UPDATE_TIMESTAMP: usize = 56;
    pub const PAIR_TYPE: usize = 75;
    pub const ACTIVE_ID: usize = 76;
    pub const BIN_STEP: usize = 80;
    pub const STATUS: usize = 82;
    pub const ACTIVATION_TYPE: usize = 86;
    pub const TOKEN_X_MINT: usize = 88;
    pub const TOKEN_Y_MINT: usize = 120;
    pub const RESERVE_X: usize = 152;
    pub const RESERVE_Y: usize = 184;
    pub const REWARD_INFOS: usize = 264; // 2 × 144, mint @0
    pub const BIN_ARRAY_BITMAP: usize = 584;
    pub const ACTIVATION_POINT: usize = 816;
    pub const TOKEN_MINT_X_PROGRAM_FLAG: usize = 880;
    pub const TOKEN_MINT_Y_PROGRAM_FLAG: usize = 881;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Bin {
    pub amount_x: u64,
    pub amount_y: u64,
    pub price: u128,
    pub open_order_amount: u64,
    pub processed_order_remaining_amount: u64,
    pub limit_order_ask_side: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BinArrayBitmapExtension {
    pub positive_bin_array_bitmap: [[u64; 8]; EXTENSION_BINARRAY_BITMAP_SIZE],
    pub negative_bin_array_bitmap: [[u64; 8]; EXTENSION_BINARRAY_BITMAP_SIZE],
}

impl BinArrayBitmapExtension {
    pub const MIN_EXT_INDEX: i32 =
        -BIN_ARRAY_BITMAP_SIZE * (EXTENSION_BINARRAY_BITMAP_SIZE as i32 + 1); // -6656
    pub const MAX_EXT_INDEX: i32 =
        BIN_ARRAY_BITMAP_SIZE * (EXTENSION_BINARRAY_BITMAP_SIZE as i32 + 1) - 1; // +6655

    pub fn bit(&self, index: i32) -> bool {
        if index >= BIN_ARRAY_BITMAP_SIZE && index <= Self::MAX_EXT_INDEX {
            let rel = (index - BIN_ARRAY_BITMAP_SIZE) as usize;
            let chunk = rel / (BIN_ARRAY_BITMAP_SIZE as usize);
            let bit_in_chunk = rel % (BIN_ARRAY_BITMAP_SIZE as usize);
            ((self.positive_bin_array_bitmap[chunk][bit_in_chunk / 64] >> (bit_in_chunk % 64)) & 1)
                != 0
        } else if index < -BIN_ARRAY_BITMAP_SIZE && index >= Self::MIN_EXT_INDEX {
            let rel = (-index - BIN_ARRAY_BITMAP_SIZE - 1) as usize;
            let chunk = rel / (BIN_ARRAY_BITMAP_SIZE as usize);
            let bit_in_chunk = rel % (BIN_ARRAY_BITMAP_SIZE as usize);
            ((self.negative_bin_array_bitmap[chunk][bit_in_chunk / 64] >> (bit_in_chunk % 64)) & 1)
                != 0
        } else {
            false
        }
    }

    pub fn next_positive(&self, swap_for_y: bool, start: i32) -> Option<i32> {
        let mut idx = start.clamp(BIN_ARRAY_BITMAP_SIZE, Self::MAX_EXT_INDEX);
        if swap_for_y {
            while idx >= BIN_ARRAY_BITMAP_SIZE {
                if self.bit(idx) {
                    return Some(idx);
                }
                idx -= 1;
            }
        } else {
            while idx <= Self::MAX_EXT_INDEX {
                if self.bit(idx) {
                    return Some(idx);
                }
                idx += 1;
            }
        }
        None
    }

    pub fn next_negative(&self, swap_for_y: bool, start: i32) -> Option<i32> {
        let mut idx = start.clamp(Self::MIN_EXT_INDEX, -BIN_ARRAY_BITMAP_SIZE - 1);
        if swap_for_y {
            while idx >= Self::MIN_EXT_INDEX {
                if self.bit(idx) {
                    return Some(idx);
                }
                idx -= 1;
            }
        } else {
            while idx <= -BIN_ARRAY_BITMAP_SIZE - 1 {
                if self.bit(idx) {
                    return Some(idx);
                }
                idx += 1;
            }
        }
        None
    }
}

pub fn parse_bitmap_extension(d: &[u8]) -> Result<BinArrayBitmapExtension, QuoteError> {
    if d.len() != BIN_ARRAY_BITMAP_EXT_LEN || !disc_ok(d, &BITMAP_EXT_DISC) {
        return Err(QuoteError::BadAccount("dlmm BinArrayBitmapExtension"));
    }
    let e = QuoteError::BadAccount("dlmm bitmap_ext read");
    let mut pos = [[0u64; 8]; EXTENSION_BINARRAY_BITMAP_SIZE];
    let mut neg = [[0u64; 8]; EXTENSION_BINARRAY_BITMAP_SIZE];
    for c in 0..EXTENSION_BINARRAY_BITMAP_SIZE {
        for w in 0..8 {
            pos[c][w] = u64_at(d, 40 + (c * 8 + w) * 8).ok_or(e)?;
            neg[c][w] = u64_at(d, 808 + (c * 8 + w) * 8).ok_or(e)?;
        }
    }
    Ok(BinArrayBitmapExtension {
        positive_bin_array_bitmap: pos,
        negative_bin_array_bitmap: neg,
    })
}

#[derive(Debug, Clone)]
pub struct DlmmPool {
    pub base_factor: u16,
    pub filter_period: u16,
    pub decay_period: u16,
    pub reduction_factor: u16,
    pub variable_fee_control: u32,
    pub max_volatility_accumulator: u32,
    pub protocol_share: u16,
    pub base_fee_power_factor: u8,
    pub function_type: u8,
    pub collect_fee_mode: u8,
    pub volatility_accumulator: u32,
    pub volatility_reference: u32,
    pub index_reference: i32,
    pub last_update_timestamp: i64,
    pub pair_type: u8,
    pub active_id: i32,
    pub bin_step: u16,
    pub status: u8,
    pub activation_type: u8,
    pub activation_point: u64,
    pub rewards_unset: bool,
    pub bin_array_bitmap: [u64; 16],
    pub bin_arrays: BTreeMap<i64, Vec<Bin>>,
    /// Bitmap extension account exists on-chain.
    pub has_bitmap_extension: bool,
    /// Parsed `BinArrayBitmapExtension` when present in `AccountStore`.
    pub bitmap_extension: Option<BinArrayBitmapExtension>,
    pub token_x_is_2022: bool,
    pub token_y_is_2022: bool,
    /// Explicitly certified `0-bps` transfer-fee Token-2022 mint (via `token2022_shield`).
    pub verified_zero_fee_2022: bool,
    /// Clock of the slot the swap lands in (fees decay with time).
    pub now_ts: i64,
    pub now_slot: u64,
    /// Maximum bin arrays a swap may traverse (`usize::MAX` by default;
    /// set to `MAX_TX_ARRAYS = 3` via `with_max_arrays` for Direct-CPI sizing).
    pub max_arrays: usize,
}

pub fn parse_bin_array(d: &[u8]) -> Result<(i64, Vec<Bin>), QuoteError> {
    if d.len() != BIN_ARRAY_LEN || !disc_ok(d, &BIN_ARRAY_DISC) {
        return Err(QuoteError::BadAccount("dlmm BinArray"));
    }
    let e = QuoteError::BadAccount("dlmm bin read");
    let index = i64_at(d, 8).ok_or(e)?;
    let mut bins = Vec::with_capacity(70);
    for i in 0..MAX_BIN_PER_ARRAY as usize {
        let b = 56 + i * BIN_LEN;
        bins.push(Bin {
            amount_x: u64_at(d, b).ok_or(e)?,
            amount_y: u64_at(d, b + 8).ok_or(e)?,
            price: u128_at(d, b + 16).ok_or(e)?,
            open_order_amount: u64_at(d, b + 112).ok_or(e)?,
            processed_order_remaining_amount: u64_at(d, b + 128).ok_or(e)?,
            limit_order_ask_side: u8_at(d, b + 140).ok_or(e)?,
        });
    }
    Ok((index, bins))
}

pub fn bin_id_to_bin_array_index(bin_id: i32) -> i32 {
    bin_id.div_euclid(MAX_BIN_PER_ARRAY)
}

// ── u64x64 math ─────────────────────────────────────────────────────
fn mul_div(x: u128, y: u128, den: u128, up: bool) -> Option<u128> {
    if den == 0 {
        return None;
    }
    let prod = U256::from(x).checked_mul(U256::from(y))?;
    let den = U256::from(den);
    let (q, r) = prod.div_mod(den);
    let q = if up && !r.is_zero() { q.checked_add(U256::one())? } else { q };
    if q > U256::from(u128::MAX) {
        return None;
    }
    Some(q.as_u128())
}
fn mul_shr(x: u128, y: u128, up: bool) -> Option<u128> {
    mul_div(x, y, ONE, up)
}
fn shl_div(x: u128, y: u128, up: bool) -> Option<u128> {
    mul_div(x, ONE, y, up)
}
fn to_u64(x: Option<u128>) -> Result<u64, QuoteError> {
    x.and_then(|v| u64::try_from(v).ok()).ok_or(QuoteError::Math)
}

/// `pow(base, exp)` in Q64.64, bit-for-bit with the program's version.
pub fn pow(base: u128, exp: i32) -> Option<u128> {
    let mut invert = exp.is_negative();
    if exp == 0 {
        return Some(ONE);
    }
    let exp: u32 = exp.unsigned_abs();
    if exp >= 0x80000 {
        return None;
    }
    let mut squared_base = base;
    let mut result = ONE;
    if squared_base >= result {
        squared_base = u128::MAX.checked_div(squared_base)?;
        invert = !invert;
    }
    for bit in 0..19u32 {
        if bit > 0 {
            squared_base = squared_base.checked_mul(squared_base)? >> SCALE_OFFSET;
        }
        if exp & (1 << bit) > 0 {
            result = result.checked_mul(squared_base)? >> SCALE_OFFSET;
        }
    }
    if result == 0 {
        return None;
    }
    if invert {
        result = u128::MAX.checked_div(result)?;
    }
    Some(result)
}

pub fn get_price_from_id(active_id: i32, bin_step: u16) -> Option<u128> {
    let bps = (u128::from(bin_step) << SCALE_OFFSET) / u128::from(BASIS_POINT_MAX);
    pow(ONE.checked_add(bps)?, active_id)
}

fn bin_amount_out(amount_in: u64, price: u128, swap_for_y: bool, up: bool) -> Result<u64, QuoteError> {
    if swap_for_y {
        to_u64(mul_shr(price, amount_in.into(), up))
    } else {
        to_u64(shl_div(amount_in.into(), price, up))
    }
}
fn bin_amount_in(amount_out: u64, price: u128, swap_for_y: bool, up: bool) -> Result<u64, QuoteError> {
    if swap_for_y {
        to_u64(shl_div(amount_out.into(), price, up))
    } else {
        to_u64(mul_shr(amount_out.into(), price, up))
    }
}

struct Fill {
    amount_in: u64,
    amount_left: u64,
    out: u64,
}

impl Bin {
    fn lo_amounts(&self, swap_for_y: bool) -> (u64, u64) {
        let ask = self.limit_order_ask_side != 0;
        if (swap_for_y && !ask) || (!swap_for_y && ask) {
            (self.open_order_amount, self.processed_order_remaining_amount)
        } else {
            (0, 0)
        }
    }
    fn max_out(&self, swap_for_y: bool, lo: bool) -> u64 {
        let mm = if swap_for_y { self.amount_y } else { self.amount_x };
        if !lo {
            return mm;
        }
        let (o, p) = self.lo_amounts(swap_for_y);
        mm.saturating_add(o).saturating_add(p)
    }
}

fn fill(price: u128, amount: u64, max_out: u64, swap_for_y: bool) -> Result<Fill, QuoteError> {
    if max_out == 0 {
        return Ok(Fill { amount_in: 0, amount_left: amount, out: 0 });
    }
    let max_in = bin_amount_in(max_out, price, swap_for_y, true)?;
    if amount >= max_in {
        Ok(Fill { amount_in: max_in, amount_left: amount - max_in, out: max_out })
    } else {
        let out = bin_amount_out(amount, price, swap_for_y, false)?;
        Ok(Fill { amount_in: amount, amount_left: 0, out })
    }
}

fn dlmm_variable_fee(
    variable_fee_control: u32,
    bin_step: u16,
    va: u32,
) -> Result<u128, QuoteError> {
    if variable_fee_control == 0 {
        return Ok(0);
    }
    let v = U256::from(va) * U256::from(bin_step);
    let sq = v.checked_mul(v).ok_or(QuoteError::Math)?;
    let num = U256::from(variable_fee_control)
        .checked_mul(sq)
        .and_then(|p| p.checked_add(U256::from(99_999_999_999u128)))
        .ok_or(QuoteError::Math)?;
    let res = num / U256::from(100_000_000_000u128);
    if res >= U256::from(MAX_FEE_RATE) {
        Ok(MAX_FEE_RATE)
    } else {
        Ok(res.low_u128())
    }
}

fn dlmm_compute_fee(
    base_fee: u128,
    variable_fee_control: u32,
    bin_step: u16,
    va: u32,
    amount: u64,
) -> Result<u64, QuoteError> {
    let rate = base_fee
        .saturating_add(dlmm_variable_fee(variable_fee_control, bin_step, va)?)
        .min(MAX_FEE_RATE);
    let den = FEE_PRECISION - rate;
    to_u64(Some((u128::from(amount) * rate + den - 1) / den))
}

fn dlmm_compute_fee_from_amount(
    base_fee: u128,
    variable_fee_control: u32,
    bin_step: u16,
    va: u32,
    amount: u64,
) -> Result<u64, QuoteError> {
    let rate = base_fee
        .saturating_add(dlmm_variable_fee(variable_fee_control, bin_step, va)?)
        .min(MAX_FEE_RATE);
    to_u64(Some((u128::from(amount) * rate + FEE_PRECISION - 1) / FEE_PRECISION))
}

impl DlmmPool {
    pub fn from_accounts(
        lb_pair: &[u8],
        bin_arrays: &[&[u8]],
        has_bitmap_extension: bool,
        now_ts: i64,
        now_slot: u64,
    ) -> Result<Self, QuoteError> {
        if lb_pair.len() != LB_PAIR_LEN || !disc_ok(lb_pair, &LB_PAIR_DISC) {
            return Err(QuoteError::BadAccount("dlmm LbPair"));
        }
        let d = lb_pair;
        let e = QuoteError::BadAccount("dlmm read");
        let mut bitmap = [0u64; 16];
        for (i, w) in bitmap.iter_mut().enumerate() {
            *w = u64_at(d, off::BIN_ARRAY_BITMAP + 8 * i).ok_or(e)?;
        }
        let mut arrays = BTreeMap::new();
        for a in bin_arrays {
            let (idx, bins) = parse_bin_array(a)?;
            arrays.insert(idx, bins);
        }
        let base_fee_power_factor = u8_at(d, off::BASE_FEE_POWER_FACTOR).ok_or(e)?;
        if base_fee_power_factor > 18 {
            return Err(QuoteError::BadAccount("dlmm base_fee_power_factor"));
        }
        let reward_mint = |i: usize| key_at(d, off::REWARD_INFOS + i * 144);
        Ok(Self {
            base_factor: u16_at(d, off::BASE_FACTOR).ok_or(e)?,
            filter_period: u16_at(d, off::FILTER_PERIOD).ok_or(e)?,
            decay_period: u16_at(d, off::DECAY_PERIOD).ok_or(e)?,
            reduction_factor: u16_at(d, off::REDUCTION_FACTOR).ok_or(e)?,
            variable_fee_control: u32_at(d, off::VARIABLE_FEE_CONTROL).ok_or(e)?,
            max_volatility_accumulator: u32_at(d, off::MAX_VOLATILITY_ACCUMULATOR).ok_or(e)?,
            protocol_share: u16_at(d, off::PROTOCOL_SHARE).ok_or(e)?,
            base_fee_power_factor,
            function_type: u8_at(d, off::FUNCTION_TYPE).ok_or(e)?,
            collect_fee_mode: u8_at(d, off::COLLECT_FEE_MODE).ok_or(e)?,
            volatility_accumulator: u32_at(d, off::VOLATILITY_ACCUMULATOR).ok_or(e)?,
            volatility_reference: u32_at(d, off::VOLATILITY_REFERENCE).ok_or(e)?,
            index_reference: i32_at(d, off::INDEX_REFERENCE).ok_or(e)?,
            last_update_timestamp: i64_at(d, off::LAST_UPDATE_TIMESTAMP).ok_or(e)?,
            pair_type: u8_at(d, off::PAIR_TYPE).ok_or(e)?,
            active_id: i32_at(d, off::ACTIVE_ID).ok_or(e)?,
            bin_step: u16_at(d, off::BIN_STEP).ok_or(e)?,
            status: u8_at(d, off::STATUS).ok_or(e)?,
            activation_type: u8_at(d, off::ACTIVATION_TYPE).ok_or(e)?,
            activation_point: u64_at(d, off::ACTIVATION_POINT).ok_or(e)?,
            rewards_unset: reward_mint(0).ok_or(e)? == [0; 32] && reward_mint(1).ok_or(e)? == [0; 32],
            bin_array_bitmap: bitmap,
            bin_arrays: arrays,
            has_bitmap_extension,
            bitmap_extension: None,
            token_x_is_2022: u8_at(d, off::TOKEN_MINT_X_PROGRAM_FLAG).ok_or(e)? != 0,
            token_y_is_2022: u8_at(d, off::TOKEN_MINT_Y_PROGRAM_FLAG).ok_or(e)? != 0,
            verified_zero_fee_2022: false,
            now_ts,
            now_slot,
            max_arrays: usize::MAX,
        })
    }

    pub fn with_max_arrays(mut self, max_arrays: usize) -> Self {
        self.max_arrays = max_arrays;
        self
    }

    pub fn with_bitmap_extension(mut self, ext: Option<BinArrayBitmapExtension>) -> Self {
        self.bitmap_extension = ext;
        self
    }

    pub const fn with_verified_zero_fee_2022(mut self, verified: bool) -> Self {
        self.verified_zero_fee_2022 = verified;
        self
    }

    fn support_limit_order(&self) -> bool {
        match self.function_type {
            2 => true,
            1 => false,
            0 => self.rewards_unset,
            _ => false,
        }
    }
    fn fee_on_input(&self, swap_for_y: bool) -> Result<bool, QuoteError> {
        match self.collect_fee_mode {
            0 => Ok(true),
            1 => Ok(!swap_for_y),
            _ => Err(QuoteError::Unsupported("dlmm unknown collect_fee_mode")),
        }
    }
    pub fn base_fee(&self) -> u128 {
        let pow10 = 10u128.saturating_pow(u32::from(self.base_fee_power_factor));
        (u128::from(self.base_factor) * u128::from(self.bin_step) * 10).saturating_mul(pow10)
    }
    #[cfg(test)]
    fn variable_fee(&self, va: u32) -> Result<u128, QuoteError> {
        dlmm_variable_fee(self.variable_fee_control, self.bin_step, va)
    }
    #[cfg(test)]
    fn total_fee(&self, va: u32) -> Result<u128, QuoteError> {
        Ok(self.base_fee().saturating_add(self.variable_fee(va)?).min(MAX_FEE_RATE))
    }
    fn compute_fee(&self, va: u32, amount: u64) -> Result<u64, QuoteError> {
        dlmm_compute_fee(
            self.base_fee(),
            self.variable_fee_control,
            self.bin_step,
            va,
            amount,
        )
    }
    fn compute_fee_from_amount(&self, va: u32, amount: u64) -> Result<u64, QuoteError> {
        dlmm_compute_fee_from_amount(
            self.base_fee(),
            self.variable_fee_control,
            self.bin_step,
            va,
            amount,
        )
    }

    /// Next bin-array index with liquidity in the internal bitmap.
    fn next_array_internal(&self, swap_for_y: bool, start: i32) -> (i32, bool) {
        let bm = U1024(self.bin_array_bitmap);
        let offset = (start + BIN_ARRAY_BITMAP_SIZE) as usize;
        if swap_for_y {
            let shifted = bm << (1023usize - offset);
            if shifted.is_zero() {
                (-BIN_ARRAY_BITMAP_SIZE - 1, false)
            } else {
                (start - shifted.leading_zeros() as i32, true)
            }
        } else {
            let shifted = bm >> offset;
            if shifted.is_zero() {
                (BIN_ARRAY_BITMAP_SIZE, false)
            } else {
                (start + shifted.trailing_zeros() as i32, true)
            }
        }
    }

    fn next_array_from_idx(&self, start: i32, swap_for_y: bool) -> Result<i32, QuoteError> {
        if swap_for_y {
            if start >= BIN_ARRAY_BITMAP_SIZE {
                if !self.has_bitmap_extension {
                    return Err(QuoteError::InsufficientLiquidity);
                }
                let ext = self
                    .bitmap_extension
                    .as_ref()
                    .ok_or(QuoteError::Unsupported("dlmm bin-array bitmap extension"))?;
                if start > BinArrayBitmapExtension::MAX_EXT_INDEX {
                    return Err(QuoteError::InsufficientLiquidity);
                }
                if let Some(idx) = ext.next_positive(true, start) {
                    return Ok(idx);
                }
                let (idx, found) = self.next_array_internal(true, BIN_ARRAY_BITMAP_SIZE - 1);
                if found {
                    return Ok(idx);
                }
                return ext
                    .next_negative(true, -BIN_ARRAY_BITMAP_SIZE - 1)
                    .ok_or(QuoteError::InsufficientLiquidity);
            } else if start >= -BIN_ARRAY_BITMAP_SIZE {
                let (idx, found) = self.next_array_internal(true, start);
                if found {
                    return Ok(idx);
                }
                if !self.has_bitmap_extension {
                    return Err(QuoteError::InsufficientLiquidity);
                }
                let ext = self
                    .bitmap_extension
                    .as_ref()
                    .ok_or(QuoteError::Unsupported("dlmm bin-array bitmap extension"))?;
                return ext
                    .next_negative(true, -BIN_ARRAY_BITMAP_SIZE - 1)
                    .ok_or(QuoteError::InsufficientLiquidity);
            } else {
                if !self.has_bitmap_extension {
                    return Err(QuoteError::InsufficientLiquidity);
                }
                let ext = self
                    .bitmap_extension
                    .as_ref()
                    .ok_or(QuoteError::Unsupported("dlmm bin-array bitmap extension"))?;
                if start < BinArrayBitmapExtension::MIN_EXT_INDEX {
                    return Err(QuoteError::InsufficientLiquidity);
                }
                return ext
                    .next_negative(true, start)
                    .ok_or(QuoteError::InsufficientLiquidity);
            }
        } else if start < -BIN_ARRAY_BITMAP_SIZE {
            if !self.has_bitmap_extension {
                return Err(QuoteError::InsufficientLiquidity);
            }
            let ext = self
                .bitmap_extension
                .as_ref()
                .ok_or(QuoteError::Unsupported("dlmm bin-array bitmap extension"))?;
            if start < BinArrayBitmapExtension::MIN_EXT_INDEX {
                return Err(QuoteError::InsufficientLiquidity);
            }
            if let Some(idx) = ext.next_negative(false, start) {
                return Ok(idx);
            }
            let (idx, found) = self.next_array_internal(false, -BIN_ARRAY_BITMAP_SIZE);
            if found {
                return Ok(idx);
            }
            return ext
                .next_positive(false, BIN_ARRAY_BITMAP_SIZE)
                .ok_or(QuoteError::InsufficientLiquidity);
        } else if start < BIN_ARRAY_BITMAP_SIZE {
            let (idx, found) = self.next_array_internal(false, start);
            if found {
                return Ok(idx);
            }
            if !self.has_bitmap_extension {
                return Err(QuoteError::InsufficientLiquidity);
            }
            let ext = self
                .bitmap_extension
                .as_ref()
                .ok_or(QuoteError::Unsupported("dlmm bin-array bitmap extension"))?;
            return ext
                .next_positive(false, BIN_ARRAY_BITMAP_SIZE)
                .ok_or(QuoteError::InsufficientLiquidity);
        } else {
            if !self.has_bitmap_extension {
                return Err(QuoteError::InsufficientLiquidity);
            }
            let ext = self
                .bitmap_extension
                .as_ref()
                .ok_or(QuoteError::Unsupported("dlmm bin-array bitmap extension"))?;
            if start > BinArrayBitmapExtension::MAX_EXT_INDEX {
                return Err(QuoteError::InsufficientLiquidity);
            }
            return ext
                .next_positive(false, start)
                .ok_or(QuoteError::InsufficientLiquidity);
        }
    }

    fn next_array_with_liquidity(&self, active_id: i32, swap_for_y: bool) -> Result<i32, QuoteError> {
        let start = bin_id_to_bin_array_index(active_id);
        self.next_array_from_idx(start, swap_for_y)
    }
}

impl ExactQuote for DlmmPool {
    /// `a_to_b` = X → Y (`swap_for_y`), exact in.
    fn quote_exact_in(&self, amount_in: u64, swap_for_y: bool) -> Result<Quote, QuoteError> {
        self.quote_exact_in_bounded(amount_in, swap_for_y, self.max_arrays)
    }

    fn quote_exact_in_bounded(
        &self,
        amount_in: u64,
        swap_for_y: bool,
        max_arrays: usize,
    ) -> Result<Quote, QuoteError> {
        DlmmPool::quote_exact_in_bounded(self, amount_in, swap_for_y, max_arrays)
    }
}

impl DlmmPool {
    /// Exact-in swap capped to `max_arrays` traversed bin arrays (`tx_array_budget`).
    pub fn quote_exact_in_bounded(
        &self,
        amount_in: u64,
        swap_for_y: bool,
        max_arrays: usize,
    ) -> Result<Quote, QuoteError> {
        self.quote_exact_in_with_arrays(amount_in, swap_for_y, max_arrays)
            .map(|(q, _)| q)
    }

    /// Exact-in swap returning `(Quote, traversed_plus_margin_bin_arrays)` ordered
    /// strictly in the direction expected by Meteora DLMM `swap2` (`remaining_accounts`):
    /// includes **every** `BinArray` traversed by the local quote plus up to `margin_arrays`
    /// (`1..=2`) additional initialized `BinArray`s in the swap direction verified present
    /// in `self.bin_arrays` (so Anchor never hits `3005 AccountNotEnoughKeys` OR
    /// `3012 AccountNotInitialized`).
    pub fn resolve_swap_bin_arrays(
        &self,
        amount_in: u64,
        swap_for_y: bool,
        margin_arrays: usize,
    ) -> Result<(Quote, Vec<i32>), QuoteError> {
        let (quote, mut arrays) =
            self.quote_exact_in_with_arrays(amount_in, swap_for_y, self.max_arrays)?;
        if margin_arrays == 0 || arrays.is_empty() {
            return Ok((quote, arrays));
        }
        let step = if swap_for_y { -1i32 } else { 1i32 };
        let mut cursor = *arrays.last().unwrap();
        let mut added = 0usize;
        // Walk forward in swap direction: check contiguous initialized arrays in `self.bin_arrays`
        // first (covers newly funded adjacent array), then bitmap-active non-contiguous arrays.
        for _ in 0..16 {
            if added >= margin_arrays {
                break;
            }
            let Some(next_contig) = cursor.checked_add(step) else {
                break;
            };
            if self.bin_arrays.contains_key(&i64::from(next_contig)) {
                arrays.push(next_contig);
                cursor = next_contig;
                added += 1;
                continue;
            }
            match self.next_array_from_idx(next_contig, swap_for_y) {
                Ok(bm_idx) if self.bin_arrays.contains_key(&i64::from(bm_idx)) => {
                    arrays.push(bm_idx);
                    cursor = bm_idx;
                    added += 1;
                }
                _ => break,
            }
        }
        Ok((quote, arrays))
    }

    /// Exact-in swap returning both `Quote` and the exact ordered list of traversed `BinArray` indices.
    pub fn quote_exact_in_with_arrays(
        &self,
        amount_in: u64,
        swap_for_y: bool,
        max_arrays: usize,
    ) -> Result<(Quote, Vec<i32>), QuoteError> {
        if amount_in == 0 {
            return Err(QuoteError::ZeroAmount);
        }
        if (self.token_x_is_2022 || self.token_y_is_2022) && !self.verified_zero_fee_2022 {
            return Err(QuoteError::Unsupported("dlmm token-2022 transfer fee"));
        }
        if max_arrays == 0 {
            return Err(QuoteError::InsufficientLiquidity);
        }
        // validate_swap_activation
        if self.status != 0 {
            return Err(QuoteError::Disabled);
        }
        if matches!(self.pair_type, 1 | 2 | 3) {
            let point = if self.activation_type == 0 {
                self.now_slot
            } else {
                u64::try_from(self.now_ts).unwrap_or(0)
            };
            if point < self.activation_point {
                return Err(QuoteError::Disabled);
            }
        }
        let mut va = self.volatility_accumulator;
        let mut vr = self.volatility_reference;
        let mut index_ref = self.index_reference;
        let elapsed = self.now_ts.saturating_sub(self.last_update_timestamp).max(0);
        if elapsed >= i64::from(self.filter_period) {
            index_ref = self.active_id;
            if elapsed < i64::from(self.decay_period) {
                vr = ((u64::from(va) * u64::from(self.reduction_factor)) / BASIS_POINT_MAX) as u32;
            } else {
                vr = 0;
            }
        }
        let lo = self.support_limit_order();
        let fee_on_input = self.fee_on_input(swap_for_y)?;
        let mut active_id = self.active_id;
        let mut left = amount_in;
        let mut total_out: u64 = 0;
        let mut total_fee: u64 = 0;
        let mut traversed_arrays: Vec<i32> = Vec::with_capacity(max_arrays.min(8));
        let mut last_arr_idx: Option<i32> = None;

        while left > 0 {
            let arr_idx = self.next_array_with_liquidity(active_id, swap_for_y)?;
            if last_arr_idx != Some(arr_idx) {
                if traversed_arrays.len() >= max_arrays {
                    return Err(QuoteError::InsufficientLiquidity);
                }
                traversed_arrays.push(arr_idx);
                last_arr_idx = Some(arr_idx);
            }
            let bins = self.bin_arrays.get(&i64::from(arr_idx)).ok_or(QuoteError::MissingArrays)?;
            let lower = arr_idx * MAX_BIN_PER_ARRAY;
            let upper = lower + MAX_BIN_PER_ARRAY - 1;
            // shift_active_bin_if_empty_gap
            if bin_id_to_bin_array_index(active_id) != arr_idx {
                active_id = if swap_for_y { upper } else { lower };
            }
            loop {
                if !(lower..=upper).contains(&active_id) || left == 0 {
                    break;
                }
                let bin = &bins[(active_id - lower) as usize];
                let max_out = bin.max_out(swap_for_y, lo);
                if max_out > 0 {
                    // update_volatility_accumulator
                    let delta = (i64::from(index_ref) - i64::from(active_id)).unsigned_abs();
                    let acc = u64::from(vr) + delta * BASIS_POINT_MAX;
                    va = acc.min(u64::from(self.max_volatility_accumulator)) as u32;

                    let price = if bin.price == 0 {
                        get_price_from_id(active_id, self.bin_step).ok_or(QuoteError::Math)?
                    } else {
                        bin.price
                    };
                    // swap_exact_in_quote_at_bin
                    let mut trading_fee = 0u64;
                    let mut excl_in = left;
                    if fee_on_input {
                        trading_fee = self.compute_fee_from_amount(va, left)?;
                        excl_in = left.checked_sub(trading_fee).ok_or(QuoteError::Math)?;
                    }
                    let mm = if swap_for_y { bin.amount_y } else { bin.amount_x };
                    let mm_fill = fill(price, excl_in, mm, swap_for_y)?;
                    let (mut f_in, mut f_out) = (mm_fill.amount_in, mm_fill.out);
                    if lo && mm_fill.amount_left > 0 {
                        let (open, processed) = bin.lo_amounts(swap_for_y);
                        let pf = fill(price, mm_fill.amount_left, processed, swap_for_y)?;
                        f_in = f_in.checked_add(pf.amount_in).ok_or(QuoteError::Math)?;
                        f_out = f_out.checked_add(pf.out).ok_or(QuoteError::Math)?;
                        if pf.amount_left > 0 {
                            let of = fill(price, pf.amount_left, open, swap_for_y)?;
                            f_in = f_in.checked_add(of.amount_in).ok_or(QuoteError::Math)?;
                            f_out = f_out.checked_add(of.out).ok_or(QuoteError::Math)?;
                        }
                    }
                    let amount_left_bin = excl_in.checked_sub(f_in).ok_or(QuoteError::Math)?;
                    let mut incl_in = left;
                    if amount_left_bin > 0 {
                        excl_in = excl_in.checked_sub(amount_left_bin).ok_or(QuoteError::Math)?;
                        if fee_on_input {
                            trading_fee = self.compute_fee(va, excl_in)?;
                            incl_in = excl_in.checked_add(trading_fee).ok_or(QuoteError::Math)?;
                        } else {
                            incl_in = excl_in;
                        }
                    }
                    let mut out = f_out;
                    if !fee_on_input {
                        trading_fee = self.compute_fee_from_amount(va, f_out)?;
                        out = f_out.checked_sub(trading_fee).ok_or(QuoteError::Math)?;
                    }
                    if incl_in > 0 {
                        left = left.checked_sub(incl_in).ok_or(QuoteError::Math)?;
                        total_out = total_out.checked_add(out).ok_or(QuoteError::Math)?;
                        total_fee = total_fee.checked_add(trading_fee).ok_or(QuoteError::Math)?;
                    }
                }
                if left > 0 {
                    active_id = if swap_for_y { active_id - 1 } else { active_id + 1 };
                    if !(MIN_BIN_ID..=MAX_BIN_ID).contains(&active_id) {
                        return Err(QuoteError::InsufficientLiquidity);
                    }
                }
            }
        }
        if total_out == 0 {
            return Err(QuoteError::ZeroAmount);
        }
        Ok((
            Quote { amount_in, amount_out: total_out, fee: total_fee },
            traversed_arrays,
        ))
    }

    /// Apply a client swap virtually to a cloned [`DlmmPool`] (`0-ULP`), updating traversed bin
    /// liquidity, `active_id`, and volatility accumulator state without touching `AccountStore`.
    pub fn apply_virtual_swap_exact_in(
        &self,
        amount_in: u64,
        swap_for_y: bool,
        max_arrays: usize,
    ) -> Result<(Self, Quote), QuoteError> {
        if amount_in == 0 {
            return Err(QuoteError::ZeroAmount);
        }
        if (self.token_x_is_2022 || self.token_y_is_2022) && !self.verified_zero_fee_2022 {
            return Err(QuoteError::Unsupported("dlmm token-2022 transfer fee"));
        }
        if max_arrays == 0 {
            return Err(QuoteError::InsufficientLiquidity);
        }
        if self.status != 0 {
            return Err(QuoteError::Disabled);
        }
        if matches!(self.pair_type, 1 | 2 | 3) {
            let point = if self.activation_type == 0 {
                self.now_slot
            } else {
                u64::try_from(self.now_ts).unwrap_or(0)
            };
            if point < self.activation_point {
                return Err(QuoteError::Disabled);
            }
        }
        let mut next = self.clone();
        let mut va = next.volatility_accumulator;
        let mut vr = next.volatility_reference;
        let mut index_ref = next.index_reference;
        let elapsed = next.now_ts.saturating_sub(next.last_update_timestamp).max(0);
        if elapsed >= i64::from(next.filter_period) {
            index_ref = next.active_id;
            if elapsed < i64::from(next.decay_period) {
                vr = ((u64::from(va) * u64::from(next.reduction_factor)) / BASIS_POINT_MAX) as u32;
            } else {
                vr = 0;
            }
        }
        let lo = next.support_limit_order();
        let fee_on_input = next.fee_on_input(swap_for_y)?;
        let mut active_id = next.active_id;
        let mut left = amount_in;
        let mut total_out: u64 = 0;
        let mut total_fee: u64 = 0;
        let mut traversed_count = 0usize;
        let mut last_arr_idx: Option<i32> = None;

        while left > 0 {
            let arr_idx = next.next_array_with_liquidity(active_id, swap_for_y)?;
            if last_arr_idx != Some(arr_idx) {
                if traversed_count >= max_arrays {
                    return Err(QuoteError::InsufficientLiquidity);
                }
                traversed_count += 1;
                last_arr_idx = Some(arr_idx);
            }
            let lower = arr_idx * MAX_BIN_PER_ARRAY;
            let upper = lower + MAX_BIN_PER_ARRAY - 1;
            if bin_id_to_bin_array_index(active_id) != arr_idx {
                active_id = if swap_for_y { upper } else { lower };
            }
            let base_fee = next.base_fee();
            let vf_ctrl = next.variable_fee_control;
            let bin_step = next.bin_step;
            let max_va = next.max_volatility_accumulator;
            let compute_fee_local = |v: u32, amt: u64| -> Result<u64, QuoteError> {
                dlmm_compute_fee(base_fee, vf_ctrl, bin_step, v, amt)
            };
            let compute_fee_from_amount_local = |v: u32, amt: u64| -> Result<u64, QuoteError> {
                dlmm_compute_fee_from_amount(base_fee, vf_ctrl, bin_step, v, amt)
            };

            let bins = next
                .bin_arrays
                .get_mut(&i64::from(arr_idx))
                .ok_or(QuoteError::MissingArrays)?;

            loop {
                if !(lower..=upper).contains(&active_id) || left == 0 {
                    break;
                }
                let bin = &mut bins[(active_id - lower) as usize];
                let max_out = bin.max_out(swap_for_y, lo);
                if max_out > 0 {
                    let delta = (i64::from(index_ref) - i64::from(active_id)).unsigned_abs();
                    let acc = u64::from(vr) + delta * BASIS_POINT_MAX;
                    va = acc.min(u64::from(max_va)) as u32;

                    let price = if bin.price == 0 {
                        get_price_from_id(active_id, bin_step).ok_or(QuoteError::Math)?
                    } else {
                        bin.price
                    };
                    let mut trading_fee = 0u64;
                    let mut excl_in = left;
                    if fee_on_input {
                        trading_fee = compute_fee_from_amount_local(va, left)?;
                        excl_in = left.checked_sub(trading_fee).ok_or(QuoteError::Math)?;
                    }
                    let mm = if swap_for_y { bin.amount_y } else { bin.amount_x };
                    let mm_fill = fill(price, excl_in, mm, swap_for_y)?;
                    if lo && mm_fill.amount_left > 0 {
                        return Err(QuoteError::Unsupported("dlmm virtual limit order fill"));
                    }
                    let (f_in, f_out) = (mm_fill.amount_in, mm_fill.out);
                    let amount_left_bin = excl_in.checked_sub(f_in).ok_or(QuoteError::Math)?;
                    let mut incl_in = left;
                    if amount_left_bin > 0 {
                        excl_in = excl_in.checked_sub(amount_left_bin).ok_or(QuoteError::Math)?;
                        if fee_on_input {
                            trading_fee = compute_fee_local(va, excl_in)?;
                            incl_in = excl_in.checked_add(trading_fee).ok_or(QuoteError::Math)?;
                        } else {
                            incl_in = excl_in;
                        }
                    }
                    let mut out = f_out;
                    if !fee_on_input {
                        trading_fee = compute_fee_from_amount_local(va, f_out)?;
                        out = f_out.checked_sub(trading_fee).ok_or(QuoteError::Math)?;
                    }
                    if incl_in > 0 {
                        if swap_for_y {
                            bin.amount_y = bin.amount_y.saturating_sub(f_out);
                            bin.amount_x = bin.amount_x.saturating_add(f_in);
                        } else {
                            bin.amount_x = bin.amount_x.saturating_sub(f_out);
                            bin.amount_y = bin.amount_y.saturating_add(f_in);
                        }
                        left = left.checked_sub(incl_in).ok_or(QuoteError::Math)?;
                        total_out = total_out.checked_add(out).ok_or(QuoteError::Math)?;
                        total_fee = total_fee.checked_add(trading_fee).ok_or(QuoteError::Math)?;
                    }
                }
                if left > 0 {
                    active_id = if swap_for_y { active_id - 1 } else { active_id + 1 };
                    if !(MIN_BIN_ID..=MAX_BIN_ID).contains(&active_id) {
                        return Err(QuoteError::InsufficientLiquidity);
                    }
                }
            }
        }
        if total_out == 0 {
            return Err(QuoteError::ZeroAmount);
        }
        next.active_id = active_id;
        next.volatility_accumulator = va;
        next.volatility_reference = vr;
        next.index_reference = index_ref;
        if next.now_ts > 0 {
            next.last_update_timestamp = next.now_ts;
        }
        Ok((
            next,
            Quote { amount_in, amount_out: total_out, fee: total_fee },
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn price_from_id_matches_closed_form() {
        // bin_step 10 bps, id 0 → 1.0; id ±100 ≈ 1.001^±100
        assert_eq!(get_price_from_id(0, 10), Some(ONE));
        let p = get_price_from_id(100, 10).unwrap() as f64 / ONE as f64;
        assert!((p - 1.001f64.powi(100)).abs() < 1e-9, "{p}");
        let p = get_price_from_id(-100, 10).unwrap() as f64 / ONE as f64;
        assert!((p - 1.001f64.powi(-100)).abs() < 1e-9, "{p}");
    }

    #[test]
    fn fee_includes_power_factor_and_variable_part() {
        let mut p = DlmmPool {
            base_factor: 10_000,
            filter_period: 30,
            decay_period: 600,
            reduction_factor: 5000,
            variable_fee_control: 7500,
            max_volatility_accumulator: 150_000,
            protocol_share: 500,
            base_fee_power_factor: 1,
            function_type: 0,
            collect_fee_mode: 0,
            volatility_accumulator: 0,
            volatility_reference: 0,
            index_reference: 0,
            last_update_timestamp: 0,
            pair_type: 0,
            active_id: 0,
            bin_step: 10,
            status: 0,
            activation_type: 0,
            activation_point: 0,
            rewards_unset: true,
            bin_array_bitmap: [0; 16],
            bin_arrays: BTreeMap::new(),
            has_bitmap_extension: false,
            bitmap_extension: None,
            token_x_is_2022: false,
            token_y_is_2022: false,
            verified_zero_fee_2022: false,
            now_ts: 0,
            now_slot: 0,
            max_arrays: usize::MAX,
        };
        // base = 10000·10·10·10^1 = 10_000_000 / 1e9 = 1 %
        assert_eq!(p.base_fee(), 10_000_000);
        // va = 10_000 (one bin away): var = ceil(7500·(1e4·10)²/1e11) = 750
        assert_eq!(p.variable_fee(10_000).unwrap(), 750);
        p.base_fee_power_factor = 0;
        assert_eq!(p.total_fee(10_000).unwrap(), 1_000_000 + 750);
    }

    #[test]
    fn quote_exact_in_bounded_enforces_tx_array_budget() {
        let mut bin_arrays = BTreeMap::new();
        let mut bitmap = [0u64; 16];
        // Initialize 4 consecutive bin arrays at indices 0, 1, 2, 3 (offset 512..515 in bitmap)
        for arr_idx in 0..4i32 {
            let bit = (arr_idx + BIN_ARRAY_BITMAP_SIZE) as usize;
            bitmap[bit / 64] |= 1u64 << (bit % 64);
            let mut bins = vec![Bin::default(); MAX_BIN_PER_ARRAY as usize];
            let bin_id = arr_idx * MAX_BIN_PER_ARRAY;
            bins[0] = Bin {
                amount_x: 1_000,
                amount_y: 1_000,
                price: get_price_from_id(bin_id, 10).unwrap(),
                ..Default::default()
            };
            bin_arrays.insert(i64::from(arr_idx), bins);
        }
        let p = DlmmPool {
            base_factor: 1_000,
            filter_period: 30,
            decay_period: 600,
            reduction_factor: 5000,
            variable_fee_control: 0,
            max_volatility_accumulator: 150_000,
            protocol_share: 0,
            base_fee_power_factor: 0,
            function_type: 1,
            collect_fee_mode: 0,
            volatility_accumulator: 0,
            volatility_reference: 0,
            index_reference: 0,
            last_update_timestamp: 0,
            pair_type: 0,
            active_id: 0,
            bin_step: 10,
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
            now_ts: 0,
            now_slot: 0,
            max_arrays: usize::MAX,
        };
        // Swapping Y -> X (`swap_for_y = false`) across 4 arrays (~3_500 Y in):
        // unbounded succeeds across all 4 arrays; budget=3 fails closed!
        assert!(p.quote_exact_in(3_500, false).is_ok());
        assert_eq!(
            p.quote_exact_in_bounded(3_500, false, MAX_TX_ARRAYS),
            Err(QuoteError::InsufficientLiquidity)
        );
        // Smaller trade staying within 3 arrays succeeds under budget=3:
        assert!(p.quote_exact_in_bounded(2_500, false, MAX_TX_ARRAYS).is_ok());
    }

    #[test]
    fn variable_fee_extreme_inputs_never_panic() {
        let p = DlmmPool {
            base_factor: 1_000,
            filter_period: 30,
            decay_period: 600,
            reduction_factor: 5000,
            variable_fee_control: u32::MAX,
            max_volatility_accumulator: u32::MAX,
            protocol_share: 0,
            base_fee_power_factor: 0,
            function_type: 1,
            collect_fee_mode: 0,
            volatility_accumulator: u32::MAX,
            volatility_reference: 0,
            index_reference: 0,
            last_update_timestamp: 0,
            pair_type: 0,
            active_id: 0,
            bin_step: 400,
            status: 0,
            activation_type: 0,
            activation_point: 0,
            rewards_unset: true,
            bin_array_bitmap: [0; 16],
            bin_arrays: BTreeMap::new(),
            has_bitmap_extension: false,
            bitmap_extension: None,
            token_x_is_2022: false,
            token_y_is_2022: false,
            verified_zero_fee_2022: false,
            now_ts: 0,
            now_slot: 0,
            max_arrays: usize::MAX,
        };
        assert_eq!(p.total_fee(u32::MAX).unwrap(), MAX_FEE_RATE);
    }

    #[test]
    fn variable_fee_time_decay_and_bin_crossing_regimes() {
        let mut bin_arrays = BTreeMap::new();
        let mut bitmap = [0u64; 16];
        bitmap[8] = 1u64; // array 0 (bins 0..69)
        let mut bins = vec![Bin::default(); MAX_BIN_PER_ARRAY as usize];
        // Active bin 5 and adjacent bin 4 for X -> Y (`swap_for_y = true`)
        bins[5] = Bin {
            amount_x: 500_000,
            amount_y: 500_000,
            price: get_price_from_id(5, 20).unwrap(),
            ..Default::default()
        };
        bins[4] = Bin {
            amount_x: 500_000,
            amount_y: 500_000,
            price: get_price_from_id(4, 20).unwrap(),
            ..Default::default()
        };
        bin_arrays.insert(0, bins);

        let mk_pool = |now_ts: i64| DlmmPool {
            base_factor: 1_000, // base = 1000 * 20 * 10 = 200_000 (2 bps)
            filter_period: 30,
            decay_period: 120,
            reduction_factor: 5_000, // 50%
            variable_fee_control: 40_000,
            max_volatility_accumulator: 350_000,
            protocol_share: 0,
            base_fee_power_factor: 0,
            function_type: 1,
            collect_fee_mode: 0,
            volatility_accumulator: 100_000, // 10 bins prior spike
            volatility_reference: 80_000,
            index_reference: 10, // 5 bins away from active_id=5
            last_update_timestamp: 1_700_000_000,
            pair_type: 0,
            active_id: 5,
            bin_step: 20,
            status: 0,
            activation_type: 0,
            activation_point: 0,
            rewards_unset: true,
            bin_array_bitmap: bitmap,
            bin_arrays: bin_arrays.clone(),
            has_bitmap_extension: false,
            bitmap_extension: None,
            token_x_is_2022: false,
            token_y_is_2022: false,
            verified_zero_fee_2022: false,
            now_ts,
            now_slot: 100,
            max_arrays: MAX_TX_ARRAYS,
        };

        // 1) Inside filter_period (`elapsed = 10 < 30`):
        //    vr = 80_000, index_ref = 10 -> at active_id=5, delta=5 -> va = 80_000 + 50_000 = 130_000 (highest fee)
        let q_hot = mk_pool(1_700_000_010).quote_exact_in(100_000, true).unwrap();

        // 2) Negative clock skew (`now_ts = last_update_timestamp - 2`):
        //    Must NOT error; saturates elapsed to 0 and matches hot regime bit-for-bit!
        let q_skew = mk_pool(1_699_999_998).quote_exact_in(100_000, true).unwrap();
        assert_eq!(q_skew, q_hot);

        // 3) Between filter_period and decay_period (`elapsed = 60 in [30, 120)`):
        //    index_ref = 5, vr = 100_000 * 5000 / 10000 = 50_000 -> at active_id=5, va = 50_000 (decayed fee)
        let q_decaying = mk_pool(1_700_000_060).quote_exact_in(100_000, true).unwrap();
        assert!(q_decaying.fee < q_hot.fee && q_decaying.amount_out > q_hot.amount_out);

        // 4) Past decay_period (`elapsed = 150 >= 120`):
        //    index_ref = 5, vr = 0 -> at active_id=5, va = 0 (pure base fee: ceil(100_000 * 200_000 / 1e9) = 20)
        let q_cool = mk_pool(1_700_000_150).quote_exact_in(100_000, true).unwrap();
        assert_eq!(q_cool.fee, 20);
        assert!(q_cool.fee < q_decaying.fee && q_cool.amount_out > q_decaying.amount_out);

        // 5) Multi-bin crossing from cool state (`600_000` X crosses bin 5 into bin 4 -> delta=1 -> va=10_000 on bin 4):
        let q_cross = mk_pool(1_700_000_150).quote_exact_in(600_000, true).unwrap();
        let pure_base_fee_600k = (600_000u128 * 200_000).div_ceil(1_000_000_000) as u64; // 120
        assert!(
            q_cross.fee > pure_base_fee_600k,
            "crossing into bin 4 must accrue dynamic variable fee: got fee={} vs base={}",
            q_cross.fee,
            pure_base_fee_600k
        );
    }

    #[test]
    fn resolve_swap_bin_arrays_includes_all_traversed_plus_margin_in_swap2_order() {
        let mut bin_arrays = BTreeMap::new();
        let mut bitmap = [0u64; 16];
        // Initialize 5 bin arrays at [-3, -2, -1, 0, 1] around price = 1.0 (`active_id = 0`)
        for arr_idx in [-3i32, -2, -1, 0, 1] {
            let bit = (arr_idx + BIN_ARRAY_BITMAP_SIZE) as usize;
            bitmap[bit / 64] |= 1u64 << (bit % 64);
            let mut bins = vec![Bin::default(); MAX_BIN_PER_ARRAY as usize];
            let lower = arr_idx * MAX_BIN_PER_ARRAY;
            bins[0] = Bin {
                amount_x: 1_000,
                amount_y: 1_000,
                price: get_price_from_id(lower, 10).unwrap(),
                ..Default::default()
            };
            bins[69] = Bin {
                amount_x: 1_000,
                amount_y: 1_000,
                price: get_price_from_id(lower + 69, 10).unwrap(),
                ..Default::default()
            };
            bin_arrays.insert(i64::from(arr_idx), bins);
        }

        // Start at bin 0 (`array 0`), swap_for_y = true (descending: 0 -> -1 -> -2 -> -3)
        let pool_desc = DlmmPool {
            base_factor: 1_000,
            filter_period: 30,
            decay_period: 600,
            reduction_factor: 5_000,
            variable_fee_control: 0,
            max_volatility_accumulator: 150_000,
            protocol_share: 0,
            base_fee_power_factor: 0,
            function_type: 1,
            collect_fee_mode: 0,
            volatility_accumulator: 0,
            volatility_reference: 0,
            index_reference: 0,
            last_update_timestamp: 100,
            pair_type: 0,
            active_id: 0,
            bin_step: 10,
            status: 0,
            activation_type: 0,
            activation_point: 0,
            rewards_unset: true,
            bin_array_bitmap: bitmap,
            bin_arrays: bin_arrays.clone(),
            has_bitmap_extension: false,
            bitmap_extension: None,
            token_x_is_2022: false,
            token_y_is_2022: false,
            verified_zero_fee_2022: false,
            now_ts: 200,
            now_slot: 1,
            max_arrays: 3,
        };
        // Trade 1_500 X at price ~1.0 -> drains bin 0 (1_000 Y) in array 0 and fills ~500 Y in array -1:
        let (q_trav, trav_only) = pool_desc.quote_exact_in_with_arrays(1_500, true, 3).unwrap();
        assert_eq!(trav_only, vec![0, -1]);
        let (q_res, with_margin_2) = pool_desc.resolve_swap_bin_arrays(1_500, true, 2).unwrap();
        assert_eq!(q_res, q_trav);
        assert_eq!(with_margin_2, vec![0, -1, -2, -3]);
        let (_, with_margin_1) = pool_desc.resolve_swap_bin_arrays(1_500, true, 1).unwrap();
        assert_eq!(with_margin_1, vec![0, -1, -2]);

        // Opposite direction (`swap_for_y = false`, ascending: -2 -> -1 -> 0 -> 1)
        let mut pool_asc = pool_desc.clone();
        pool_asc.active_id = -2 * 70 + 69; // top bin of array -2, immediately crosses into -1
        let (_, asc_trav) = pool_asc.quote_exact_in_with_arrays(1_500, false, 3).unwrap();
        assert_eq!(asc_trav, vec![-2, -1]);
        let (_, asc_margin_2) = pool_asc.resolve_swap_bin_arrays(1_500, false, 2).unwrap();
        assert_eq!(asc_margin_2, vec![-2, -1, 0, 1]);

        let spl_q = pool_desc.quote_exact_in(1_500, true).unwrap();
        let (virt_pool, virt_q) = pool_desc.apply_virtual_swap_exact_in(1_500, true, 3).unwrap();
        assert_eq!(virt_q, spl_q);
        assert_eq!(virt_pool.active_id, -1);

        // With large bin reserves (100_000 per bin, bin_step = 100 bps = 1%), virtual swap cleanly shifts
        // reverse quote higher and same-direction quote lower.
        let mut large_pool = pool_desc.clone();
        large_pool.bin_step = 100;
        for (arr_idx, bins) in large_pool.bin_arrays.iter_mut() {
            let lower = (*arr_idx as i32) * MAX_BIN_PER_ARRAY;
            bins[0] = Bin {
                amount_x: 100_000,
                amount_y: 100_000,
                price: get_price_from_id(lower, 100).unwrap(),
                ..Default::default()
            };
            bins[69] = Bin {
                amount_x: 100_000,
                amount_y: 100_000,
                price: get_price_from_id(lower + 69, 100).unwrap(),
                ..Default::default()
            };
        }
        let (virt_large, q_large) = large_pool.apply_virtual_swap_exact_in(150_000, true, 3).unwrap();
        assert_eq!(q_large, large_pool.quote_exact_in_bounded(150_000, true, 3).unwrap());
        assert_eq!(virt_large.active_id, -1);
        let rev_before = large_pool.quote_exact_in(50_000, false).unwrap();
        let rev_after = virt_large.quote_exact_in(50_000, false).unwrap();
        assert!(rev_after.amount_out > rev_before.amount_out);
        let fwd_before = large_pool.quote_exact_in(50_000, true).unwrap();
        let fwd_after = virt_large.quote_exact_in(50_000, true).unwrap();
        assert!(fwd_after.amount_out < fwd_before.amount_out);

        let mut t22_pool = pool_desc;
        t22_pool.token_x_is_2022 = true;
        assert_eq!(
            t22_pool.quote_exact_in(1_500, true),
            Err(QuoteError::Unsupported("dlmm token-2022 transfer fee"))
        );
        assert_eq!(
            t22_pool.with_verified_zero_fee_2022(true).quote_exact_in(1_500, true).unwrap(),
            spl_q
        );
    }
}
