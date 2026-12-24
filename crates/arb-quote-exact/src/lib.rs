//! Bit-exact swap quotes: integer arithmetic with the same rounding as
//! the on-chain programs, so `quote_exact_in(q)` is the amount the
//! *output vault* releases for `q` landing in the *input vault*, given
//! the same pre-state.
//!
//! Scope / conventions (all venues):
//! * `a_to_b` — token_a → token_b where token_a is Raydium V4 `coin`,
//!   CPMM/CLMM `token_0`, Whirlpool `token_a`, DLMM `token_x` (the same
//!   order the `arb-dex-parsers` emit as `token_a_mint`).
//! * Amounts are *pool-side*: Token-2022 transfer fees on the user leg
//!   are not modelled (callers must net them or skip such mints).
//! * Fail-closed: any state we cannot reproduce exactly (missing tick /
//!   bin arrays, bitmap-extension ranges, dynamic-fee / adaptive-fee /
//!   limit-order features we did not port) returns `Err`, never an
//!   approximation.
//!
//! Sources (pinned):
//! * Raydium V4 — raydium-io/raydium-amm @91739d8 `process_swap_base_in(_v2)`,
//!   `Calculator::swap_token_amount_base_in` (Apache-2.0), re-implemented.
//! * Raydium CPMM — raydium-io/raydium-cp-swap @3d69122 `curve/*`,
//!   `swap_base_input.rs` (Apache-2.0), re-implemented.
//! * Raydium CLMM — raydium-io/raydium-clmm @6d7a0f8 `libraries/*`
//!   **vendored** (Apache-2.0) + swap loop ported from `swap_internal`.
//! * Orca Whirlpool — `orca_whirlpools_core =1.0.4` (last Apache-2.0).
//! * Meteora DLMM — algorithm of MeteoraAg/dlmm-sdk @1532e54
//!   `commons/src/quote.rs` (repo declares no licence: re-implemented
//!   here, flagged in the report).

pub mod bytes;
pub mod cp;
pub mod dlmm;
pub mod pda;
pub mod pumpswap;
pub mod raydium_clmm;
pub mod store;
pub mod whirlpool;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuoteError {
    /// Account bytes do not match the expected layout / discriminator.
    BadAccount(&'static str),
    /// Pool feature we deliberately do not model (fail-closed).
    Unsupported(&'static str),
    /// Swap walks into a tick/bin array we were not given.
    MissingArrays,
    /// Program would reject: not enough liquidity / price limit hit.
    InsufficientLiquidity,
    /// Pool status forbids swapping (or not yet open).
    Disabled,
    /// Program would reject: zero in / zero out.
    ZeroAmount,
    /// Checked arithmetic failed where the program would abort.
    Math,
    /// [issue #5] Slot pinning: a dependency's stored slot is outside
    /// the `[requested - max_lag, requested]` window. The quote is
    /// computed against mixed-vintage state that may never have
    /// coexisted in any single slot — fail-closed rather than guess.
    /// `stored` is the slot of the offending account; `requested` is
    /// the slot the caller wanted to pin (typically `max_slot()` or
    /// the estimated landing slot).
    SlotMismatch { stored: u64, requested: u64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Quote {
    /// Amount the input vault receives (== requested amount for exact-in).
    pub amount_in: u64,
    /// Amount the output vault releases.
    pub amount_out: u64,
    /// Total trade fee charged (in the fee token; input for most pools).
    pub fee: u64,
}

/// Maximum tick/bin arrays a single Direct-CPI swap instruction packs on-chain.
pub const MAX_TX_ARRAYS: usize = 3;

pub trait ExactQuote {
    fn quote_exact_in(&self, amount_in: u64, a_to_b: bool) -> Result<Quote, QuoteError>;

    /// Exact-in quote capped to at most `max_arrays` traversed tick/bin arrays
    /// (`tx_array_budget`, default [`MAX_TX_ARRAYS`] = 3 for Direct-CPI).
    /// Constant-product venues ignore `max_arrays`.
    fn quote_exact_in_bounded(
        &self,
        amount_in: u64,
        a_to_b: bool,
        _max_arrays: usize,
    ) -> Result<Quote, QuoteError> {
        self.quote_exact_in(amount_in, a_to_b)
    }
}

/// One pool of any supported venue.
#[derive(Debug, Clone)]
pub enum ExactPool {
    RaydiumV4(cp::V4Pool),
    RaydiumCpmm(cp::CpmmPool),
    RaydiumClmm(raydium_clmm::ClmmPool),
    Whirlpool(whirlpool::WhirlpoolPool),
    MeteoraDlmm(dlmm::DlmmPool),
}

impl ExactPool {
    /// Attach an on-chain transaction array traversal cap (`tx_array_budget`)
    /// so every subsequent [`ExactQuote::quote_exact_in`] call on this pool
    /// fails closed with [`QuoteError::InsufficientLiquidity`] past `max_arrays`.
    pub fn with_max_arrays(self, max_arrays: usize) -> Self {
        match self {
            ExactPool::RaydiumV4(p) => ExactPool::RaydiumV4(p),
            ExactPool::RaydiumCpmm(p) => ExactPool::RaydiumCpmm(p),
            ExactPool::RaydiumClmm(p) => ExactPool::RaydiumClmm(p.with_max_arrays(max_arrays)),
            ExactPool::Whirlpool(p) => ExactPool::Whirlpool(p.with_max_arrays(max_arrays)),
            ExactPool::MeteoraDlmm(p) => ExactPool::MeteoraDlmm(p.with_max_arrays(max_arrays)),
        }
    }

    /// Enable or disable `0-bps` certified `Token-2022` quoting on `RaydiumCpmm` and `MeteoraDlmm`.
    pub fn with_verified_zero_fee_2022(self, verified: bool) -> Self {
        match self {
            ExactPool::RaydiumV4(p) => ExactPool::RaydiumV4(p),
            ExactPool::RaydiumCpmm(p) => {
                ExactPool::RaydiumCpmm(p.with_verified_zero_fee_2022(verified))
            }
            ExactPool::RaydiumClmm(p) => ExactPool::RaydiumClmm(p),
            ExactPool::Whirlpool(p) => ExactPool::Whirlpool(p),
            ExactPool::MeteoraDlmm(p) => {
                ExactPool::MeteoraDlmm(p.with_verified_zero_fee_2022(verified))
            }
        }
    }

    pub fn quote_exact_in_bounded(
        &self,
        amount_in: u64,
        a_to_b: bool,
        max_arrays: usize,
    ) -> Result<Quote, QuoteError> {
        match self {
            ExactPool::RaydiumV4(p) => p.quote_exact_in(amount_in, a_to_b),
            ExactPool::RaydiumCpmm(p) => p.quote_exact_in(amount_in, a_to_b),
            ExactPool::RaydiumClmm(p) => p.quote_exact_in_bounded(amount_in, a_to_b, max_arrays),
            ExactPool::Whirlpool(p) => p.quote_exact_in_bounded(amount_in, a_to_b, max_arrays),
            ExactPool::MeteoraDlmm(p) => p.quote_exact_in_bounded(amount_in, a_to_b, max_arrays),
        }
    }

    /// Resolve exact traversed + margin `BinArray` indices for Meteora DLMM `swap2`.
    /// Returns `None` on non-DLMM venues.
    pub fn dlmm_resolve_swap_bin_arrays(
        &self,
        amount_in: u64,
        swap_for_y: bool,
        margin_arrays: usize,
    ) -> Option<Result<(Quote, Vec<i32>), QuoteError>> {
        match self {
            ExactPool::MeteoraDlmm(p) => {
                Some(p.resolve_swap_bin_arrays(amount_in, swap_for_y, margin_arrays))
            }
            _ => None,
        }
    }

    /// Resolve exact traversed + hydrated-margin `TickArrayState` start indices for Raydium CLMM.
    /// Returns `None` on non-CLMM venues.
    pub fn clmm_resolve_swap_tick_arrays(
        &self,
        amount_in: u64,
        zero_for_one: bool,
        margin_arrays: usize,
    ) -> Option<Result<(Quote, Vec<i32>), QuoteError>> {
        match self {
            ExactPool::RaydiumClmm(p) => {
                Some(p.resolve_swap_tick_arrays(amount_in, zero_for_one, margin_arrays))
            }
            _ => None,
        }
    }

    /// Resolve exact traversed + tracked-margin `TickArray` start indices for Orca Whirlpool.
    /// Returns `None` on non-Whirlpool venues.
    pub fn whirlpool_resolve_swap_tick_arrays(
        &self,
        amount_in: u64,
        a_to_b: bool,
        margin_arrays: usize,
    ) -> Option<Result<(Quote, Vec<i32>), QuoteError>> {
        match self {
            ExactPool::Whirlpool(p) => {
                Some(p.resolve_swap_tick_arrays(amount_in, a_to_b, margin_arrays))
            }
            _ => None,
        }
    }
}

impl ExactQuote for ExactPool {
    fn quote_exact_in(&self, amount_in: u64, a_to_b: bool) -> Result<Quote, QuoteError> {
        match self {
            ExactPool::RaydiumV4(p) => p.quote_exact_in(amount_in, a_to_b),
            ExactPool::RaydiumCpmm(p) => p.quote_exact_in(amount_in, a_to_b),
            ExactPool::RaydiumClmm(p) => p.quote_exact_in(amount_in, a_to_b),
            ExactPool::Whirlpool(p) => p.quote_exact_in(amount_in, a_to_b),
            ExactPool::MeteoraDlmm(p) => p.quote_exact_in(amount_in, a_to_b),
        }
    }

    fn quote_exact_in_bounded(
        &self,
        amount_in: u64,
        a_to_b: bool,
        max_arrays: usize,
    ) -> Result<Quote, QuoteError> {
        ExactPool::quote_exact_in_bounded(self, amount_in, a_to_b, max_arrays)
    }
}

/// SPL token account `amount` (offset 64) — vault balances.
/// On full SPL token accounts (`>= 109` bytes), requires `AccountState::Initialized`
/// (`data[108] == 1`) so uninitialized (`0`) and frozen (`2`) vaults fail closed.
pub fn spl_token_amount(data: &[u8]) -> Option<u64> {
    if data.len() >= 109 && data[108] != 1 {
        return None;
    }
    bytes::u64_at(data, 64)
}
