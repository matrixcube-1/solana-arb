//! Vendored from `raydium-io/raydium-clmm` @ `6d7a0f8`
//! (`programs/amm/src/libraries/*`, licensed under the Apache License,
//! Version 2.0 — see `./LICENSE-raydium-clmm`).
//!
//! Apache-2.0 §4(b) Prominent Modification Notice (2026):
//! Modified from upstream `raydium-io/raydium-clmm` for standalone off-chain
//! deterministic quote evaluation in `arb-quote-exact`:
//! 1. `mod.rs`: Replaced Anchor `Result` / `ErrorCode` / `require*!` / `err!`
//!    macros and `TickArrayState` / `TickState` helpers with a self-contained
//!    pure-Rust `shim` module (`solana-sdk` / `anchor-lang` dependencies removed).
//! 2. `big_num.rs`: Constructed `U128` / `U256` / `U512` / `U1024` via stock
//!    `uint::construct_uint!` without Anchor serialization derives; removed
//!    upstream `#[cfg(test)]` modules.
//! 3. `tick_array_bit_map.rs`: Replaced three ambiguous `.try_into()` shift
//!    coercions with `usize::try_from(..)` for `uint` `Shl`/`Shr` resolution;
//!    removed upstream `#[cfg(test)]` modules.
//! 4. `{fixed_point_64, full_math, liquidity_math, sqrt_price_math, swap_math,
//!    tick_math, unsafe_math}.rs`: Re-pointed `anchor_lang` / crate-local imports
//!    to `super::shim::*` and removed upstream `#[cfg(test)]` modules; core Q64.64
//!    swap and tick arithmetic is preserved bit-for-bit with upstream.
#![allow(dead_code, unused_imports, unused_macros, clippy::all, unused_doc_comments)]

macro_rules! require {
    ($c:expr, $e:expr $(,)?) => {
        if !($c) {
            return Err($e);
        }
    };
}
macro_rules! require_gt {
    ($a:expr, $b:expr $(,)?) => {
        if !($a > $b) {
            return Err(ErrorCode::RequireViolated);
        }
    };
    ($a:expr, $b:expr, $e:expr $(,)?) => {
        if !($a > $b) {
            return Err($e);
        }
    };
}
macro_rules! require_gte {
    ($a:expr, $b:expr $(,)?) => {
        if !($a >= $b) {
            return Err(ErrorCode::RequireViolated);
        }
    };
    ($a:expr, $b:expr, $e:expr $(,)?) => {
        if !($a >= $b) {
            return Err($e);
        }
    };
}
macro_rules! require_eq {
    ($a:expr, $b:expr $(,)?) => {
        if !($a == $b) {
            return Err(ErrorCode::RequireViolated);
        }
    };
    ($a:expr, $b:expr, $e:expr $(,)?) => {
        if !($a == $b) {
            return Err($e);
        }
    };
}
macro_rules! err {
    ($e:expr) => {
        Err($e)
    };
}
macro_rules! error {
    ($e:expr) => {
        $e
    };
}

pub mod shim {
    pub use super::tick_math::{MAX_TICK, MIN_TICK};

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum ErrorCode {
        CalculateOverflow,
        InvalidTickArrayBoundary,
        InvalidTickIndex,
        LiquidityAddValueErr,
        LiquiditySubValueErr,
        MaxTokenOverflow,
        SqrtPriceLimitOverflow,
        SqrtPriceX64,
        TickUpperOverflow,
        ZeroLiquidity,
        ZeroSqrtPrice,
        RequireViolated,
    }
    pub type Result<T> = core::result::Result<T, ErrorCode>;

    pub const FEE_RATE_DENOMINATOR_VALUE: u32 = 1_000_000;
    pub const TICK_ARRAY_SIZE: i32 = 60;

    /// Minimal stand-ins for the upstream state helpers that the
    /// vendored bitmap code calls (same formulas as `states/tick_array.rs`).
    pub struct TickArrayState;
    impl TickArrayState {
        pub fn tick_count(tick_spacing: u16) -> i32 {
            TICK_ARRAY_SIZE * i32::from(tick_spacing)
        }
        pub fn get_array_start_index(tick_index: i32, tick_spacing: u16) -> i32 {
            let ticks_in_array = Self::tick_count(tick_spacing);
            let mut start = tick_index / ticks_in_array;
            if tick_index < 0 && tick_index % ticks_in_array != 0 {
                start -= 1
            }
            start * ticks_in_array
        }
        pub fn check_is_valid_start_index(tick_index: i32, tick_spacing: u16) -> bool {
            if TickState::check_is_out_of_boundary(tick_index) {
                if tick_index > MAX_TICK {
                    return false;
                }
                let min_start_index = Self::get_array_start_index(MIN_TICK, tick_spacing);
                return tick_index == min_start_index;
            }
            tick_index % Self::tick_count(tick_spacing) == 0
        }
    }
    pub struct TickState;
    impl TickState {
        pub fn check_is_out_of_boundary(tick: i32) -> bool {
            tick < MIN_TICK || tick > MAX_TICK
        }
    }
}

pub mod big_num;
pub mod fixed_point_64;
pub mod full_math;
pub mod liquidity_math;
pub mod sqrt_price_math;
pub mod swap_math;
pub mod tick_array_bit_map;
pub mod tick_math;
pub mod unsafe_math;

pub use big_num::*;
pub use fixed_point_64::*;
pub use full_math::*;
pub use liquidity_math::*;
pub use sqrt_price_math::*;
pub use swap_math::*;
pub use tick_array_bit_map::*;
pub use tick_math::*;
pub use unsafe_math::*;
