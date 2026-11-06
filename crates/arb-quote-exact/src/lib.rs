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

pub trait ExactQuote {
    fn quote_exact_in(&self, amount_in: u64, a_to_b: bool) -> Result<Quote, QuoteError>;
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
}

/// SPL token account `amount` (offset 64) — vault balances.
pub fn spl_token_amount(data: &[u8]) -> Option<u64> {
    bytes::u64_at(data, 64)
}
