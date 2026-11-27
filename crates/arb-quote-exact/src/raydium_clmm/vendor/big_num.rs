// SPDX-License-Identifier: Apache-2.0
// Modified from raydium-io/raydium-clmm (`programs/amm/src/libraries/big_num.rs`) for
// off-chain `arb-quote-exact` compilation (`U1024` via `uint::construct_uint!`). See `mod.rs`.

///! 128 and 256 bit numbers
///! U128 is more efficient that u128
///! https://github.com/solana-labs/solana/issues/19549
use uint::construct_uint;
construct_uint! {
    pub struct U128(2);
}

construct_uint! {
    pub struct U256(4);
}

construct_uint! {
    pub struct U512(8);
}

// [arb-quote-exact] Upstream builds U1024 with a fork-local
// `construct_bignum!` macro (raydium-io/parity-common). Stock
// `uint::construct_uint!` provides the same ops used here
// (shl/shr/bitand/leading_zeros/trailing_zeros/is_zero).
construct_uint! {
    pub struct U1024(16);
}
