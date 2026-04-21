//! B1: Concentrated Liquidity Math (CLMM) — Exact swap formulas.
//!
//! Source: Raydium CLMM swap_math.rs + Uniswap V3 whitepaper
//! Verified against: docs.raydium.io/concepts/concentrated-vs-constant-product
//!
//! For a CLMM pool with current sqrt_price P, liquidity L, and fee_rate f:
//!
//! Token0→Token1 (zero_for_one):
//!   √P_next = (L × √P) / (L + Δx_eff × √P)
//!   Δy = L × (√P - √P_next)
//!
//! Token1→Token0 (one_for_zero):
//!   √P_next = √P + Δy_eff / L
//!   Δx = L × (1/√P_next - 1/√P)
//!
//! Where Δx_eff = Δx × (1 - fee_rate)
//!
//! Q64.64 fixed-point: sqrt_price_x64 = sqrt_price × 2^64

/// Convert sqrt_price_x64 (Q64.64) to f64 sqrt_price.
#[inline]
pub fn sqrt_price_x64_to_f64(sqrt_price_x64: u128) -> f64 {
    sqrt_price_x64 as f64 / (1u128 << 64) as f64
}

/// CLMM swap: token0 → token1 (zero_for_one).
///
/// Given amount_in of token0, returns amount_out of token1.
/// Single tick-range computation (no tick traversal).
#[inline]
pub fn clmm_amount_out_0_to_1(
    amount_in: f64,
    sqrt_price: f64,
    liquidity: f64,
    fee_rate: f64,
) -> f64 {
    if amount_in <= 0.0 || sqrt_price <= 0.0 || liquidity <= 0.0 {
        return 0.0;
    }
    let fee = fee_rate.clamp(0.0, 0.5);
    let effective = amount_in * (1.0 - fee);

    // √P_next = (L × √P) / (L + Δx_eff × √P)
    let denominator = liquidity + effective * sqrt_price;
    if denominator <= 0.0 {
        return 0.0;
    }
    let sqrt_price_next = (liquidity * sqrt_price) / denominator;
    if sqrt_price_next <= 0.0 || sqrt_price_next >= sqrt_price {
        return 0.0;
    }

    // Δy = L × (√P - √P_next)
    let amount_out = liquidity * (sqrt_price - sqrt_price_next);
    amount_out.max(0.0)
}

/// CLMM swap: token1 → token0 (one_for_zero).
///
/// Given amount_in of token1, returns amount_out of token0.
/// Single tick-range computation.
#[inline]
pub fn clmm_amount_out_1_to_0(
    amount_in: f64,
    sqrt_price: f64,
    liquidity: f64,
    fee_rate: f64,
) -> f64 {
    if amount_in <= 0.0 || sqrt_price <= 0.0 || liquidity <= 0.0 {
        return 0.0;
    }
    let fee = fee_rate.clamp(0.0, 0.5);
    let effective = amount_in * (1.0 - fee);

    // √P_next = √P + Δy_eff / L
    let sqrt_price_next = sqrt_price + effective / liquidity;

    // Δx = L × (1/√P - 1/√P_next)
    if sqrt_price_next <= 0.0 {
        return 0.0;
    }
    let amount_out = liquidity * (1.0 / sqrt_price - 1.0 / sqrt_price_next);
    amount_out.max(0.0)
}

/// CLMM log-rate for W matrix (analogous to cp_log_rate for CPMM).
///
/// Returns ln(amount_out / amount_in) for a given swap direction.
#[inline]
pub fn clmm_log_rate(
    amount_in: f64,
    sqrt_price: f64,
    liquidity: f64,
    fee_rate: f64,
    zero_for_one: bool,
) -> f64 {
    if amount_in < 1e-12 {
        return crate::NEG_INF;
    }
    let out = if zero_for_one {
        clmm_amount_out_0_to_1(amount_in, sqrt_price, liquidity, fee_rate)
    } else {
        clmm_amount_out_1_to_0(amount_in, sqrt_price, liquidity, fee_rate)
    };
    if out <= 0.0 {
        crate::NEG_INF
    } else {
        (out / amount_in).ln()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sqrt_price_x64_conversion() {
        // sqrt_price = 1.0 → sqrt_price_x64 = 2^64
        let sp = sqrt_price_x64_to_f64(1u128 << 64);
        assert!((sp - 1.0).abs() < 1e-10, "1.0 conversion: got {}", sp);

        // sqrt_price = 2.0 → sqrt_price_x64 = 2×2^64
        let sp2 = sqrt_price_x64_to_f64(2u128 << 64);
        assert!((sp2 - 2.0).abs() < 1e-10, "2.0 conversion: got {}", sp2);
    }

    #[test]
    fn test_clmm_0_to_1_basic() {
        // Pool: sqrt_price=100 (price=10000), L=1000, fee=0.3%
        // Small swap should produce positive output
        let out = clmm_amount_out_0_to_1(1.0, 100.0, 1000.0, 0.003);
        assert!(out > 0.0, "Output must be positive: got {}", out);
        assert!(out < 1.0 * 100.0 * 100.0, "Output must be bounded");
    }

    #[test]
    fn test_clmm_1_to_0_basic() {
        let out = clmm_amount_out_1_to_0(100.0, 100.0, 1000.0, 0.003);
        assert!(out > 0.0, "Output must be positive: got {}", out);
    }

    #[test]
    fn test_clmm_zero_guards() {
        assert_eq!(clmm_amount_out_0_to_1(0.0, 100.0, 1000.0, 0.003), 0.0);
        assert_eq!(clmm_amount_out_0_to_1(1.0, 0.0, 1000.0, 0.003), 0.0);
        assert_eq!(clmm_amount_out_0_to_1(1.0, 100.0, 0.0, 0.003), 0.0);
        assert_eq!(clmm_amount_out_1_to_0(0.0, 100.0, 1000.0, 0.003), 0.0);
    }

    #[test]
    fn test_clmm_fee_reduces_output() {
        let no_fee = clmm_amount_out_0_to_1(1.0, 100.0, 1000.0, 0.0);
        let with_fee = clmm_amount_out_0_to_1(1.0, 100.0, 1000.0, 0.003);
        assert!(with_fee < no_fee, "Fee must reduce output: {} vs {}", with_fee, no_fee);
    }

    #[test]
    fn test_clmm_log_rate_positive_for_favorable() {
        // token0 cheap relative to token1 → buying token1 is favorable
        let lr = clmm_log_rate(0.001, 100.0, 10000.0, 0.003, true);
        assert!(lr > 0.0, "Favorable rate: got {}", lr);
    }

    #[test]
    fn test_clmm_no_free_money_roundtrip() {
        // Swap 0→1 then 1→0 must lose money (fees)
        let sqrt_p = 100.0;
        let liq = 10000.0;
        let fee = 0.003;
        let amount = 1.0;

        let out_01 = clmm_amount_out_0_to_1(amount, sqrt_p, liq, fee);
        // After swap, sqrt_price changed — compute new sqrt_price
        let effective = amount * (1.0 - fee);
        let sqrt_p_new = (liq * sqrt_p) / (liq + effective * sqrt_p);
        let out_10 = clmm_amount_out_1_to_0(out_01, sqrt_p_new, liq, fee);

        assert!(out_10 < amount,
            "Roundtrip must lose money: in={}, out={}", amount, out_10);
    }

    #[test]
    fn test_clmm_vs_cpmm_same_pool() {
        // For a balanced pool with huge liquidity and tiny trade,
        // CLMM and CPMM should give similar results
        let sqrt_p = 1.0; // price = 1.0
        let liq = 1_000_000.0;
        let amount = 0.001;
        let fee = 0.003;

        let clmm_out = clmm_amount_out_0_to_1(amount, sqrt_p, liq, fee);
        let cpmm_out = crate::cp_amount_out(amount, liq, liq, fee);

        // They should be close for tiny trades (both approximate to rate×(1-fee))
        let ratio = clmm_out / cpmm_out;
        assert!(ratio > 0.9 && ratio < 1.1,
            "CLMM vs CPMM should be similar for tiny trades: clmm={}, cpmm={}, ratio={}",
            clmm_out, cpmm_out, ratio);
    }
}
