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
    let Some(fee) = crate::sane_fee(fee_rate) else {
        return 0.0;
    };
    if amount_in <= 0.0 || sqrt_price <= 0.0 || liquidity <= 0.0 {
        return 0.0;
    }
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
    let Some(fee) = crate::sane_fee(fee_rate) else {
        return 0.0;
    };
    if amount_in <= 0.0 || sqrt_price <= 0.0 || liquidity <= 0.0 {
        return 0.0;
    }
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
    clmm_log_rate_ticks(amount_in, sqrt_price, liquidity, fee_rate, zero_for_one, &[])
}

// ═══════════════════════════════════════════════════════════════
// [AUDIT #2] Multi-range traversal through initialized ticks.
//
// The single-range formulas above assume `liquidity` is constant for
// the whole price move. On real CLMM pools (Raydium CLMM, Orca
// Whirlpool) a swap routinely crosses initialized ticks where net
// liquidity changes — the single-range answer then materially
// over- or under-estimates output, which poisons the W matrix with
// fake arb edges.
//
// Traversal follows Uniswap V3 semantics: the swap consumes input
// range by range; at each initialized tick `liquidity_net` is applied
// (added when crossing left→right / price up, subtracted when
// crossing right→left / price down). Gaps with zero active liquidity
// are skipped for free.
// ═══════════════════════════════════════════════════════════════

/// Hard cap on tick crossings per swap — bounds hot-loop latency even
/// with adversarial tick lists. Remaining input beyond the cap is
/// consumed unbounded at the last active liquidity.
const MAX_TICK_CROSSINGS: usize = 512;

/// √P at a tick index: 1.0001^(tick/2) — Uniswap V3 tick→price.
#[inline]
pub fn sqrt_price_at_tick(tick: i32) -> f64 {
    (tick as f64 * 0.5 * 1.0001f64.ln()).exp()
}

/// Current tick index at sqrt_price (floor): ln(P)/ln(1.0001).
#[inline]
pub fn tick_at_sqrt_price(sqrt_price: f64) -> i32 {
    if sqrt_price <= 0.0 || !sqrt_price.is_finite() {
        return i32::MIN;
    }
    let t = (2.0 * sqrt_price.ln() / 1.0001f64.ln()).floor() as i32;
    // Boundary self-correction: for a price sitting exactly on a tick,
    // ln/exp rounding can yield `t` one below the true index
    // (e.g. raw = 0.9999999975 for tick 1). Compare against the exact
    // next-tick price instead of adding a magic epsilon.
    if t < i32::MAX && sqrt_price_at_tick(t + 1) <= sqrt_price {
        t + 1
    } else {
        t
    }
}

/// Greatest initialized tick ≤ `tick` — next boundary going down.
#[inline]
fn next_tick_down(ticks: &[(i32, i128)], tick: i32) -> Option<(i32, i128)> {
    let pp = ticks.partition_point(|&(t, _)| t <= tick);
    if pp == 0 { None } else { Some(ticks[pp - 1]) }
}

/// Smallest initialized tick > `tick` — next boundary going up.
#[inline]
fn next_tick_up(ticks: &[(i32, i128)], tick: i32) -> Option<(i32, i128)> {
    let pp = ticks.partition_point(|&(t, _)| t <= tick);
    ticks.get(pp).copied()
}

/// Consume `eff_in` (fee already applied) inside a single range.
/// Returns (amount_out, sqrt_price_next). Mirrors the 0→1 formula.
#[inline]
fn swap_0_to_1_in_range(eff_in: f64, sqrt_price: f64, liquidity: f64) -> (f64, f64) {
    if eff_in <= 0.0 || liquidity <= 0.0 {
        return (0.0, sqrt_price);
    }
    let sp_next = (liquidity * sqrt_price) / (liquidity + eff_in * sqrt_price);
    (liquidity * (sqrt_price - sp_next), sp_next)
}

/// Same for 1→0.
#[inline]
fn swap_1_to_0_in_range(eff_in: f64, sqrt_price: f64, liquidity: f64) -> (f64, f64) {
    if eff_in <= 0.0 || liquidity <= 0.0 {
        return (0.0, sqrt_price);
    }
    let sp_next = sqrt_price + eff_in / liquidity;
    (liquidity * (1.0 / sqrt_price - 1.0 / sp_next), sp_next)
}

/// CLMM swap token0→token1 with tick traversal.
///
/// `ticks` = initialized ticks sorted ascending, `(tick_index,
/// liquidity_net)` where `liquidity_net` is the signed ΔL applied when
/// crossing the tick left→right (Uniswap V3 convention). An empty
/// slice falls back to the single-range formula.
#[inline]
pub fn clmm_amount_out_0_to_1_ticks(
    amount_in: f64,
    sqrt_price: f64,
    liquidity: f64,
    fee_rate: f64,
    ticks: &[(i32, i128)],
) -> f64 {
    if amount_in <= 0.0 || sqrt_price <= 0.0 || liquidity <= 0.0 {
        return 0.0;
    }
    if ticks.is_empty() {
        return clmm_amount_out_0_to_1(amount_in, sqrt_price, liquidity, fee_rate);
    }
    debug_assert!(
        ticks.windows(2).all(|w| w[0].0 < w[1].0),
        "clmm ticks must be sorted ascending by index"
    );
    let Some(fee) = crate::sane_fee(fee_rate) else {
        return 0.0;
    };
    let mut remaining = amount_in * (1.0 - fee);
    let mut sp = sqrt_price;
    let mut liq = liquidity;
    let mut out = 0.0f64;
    let mut t_cur = tick_at_sqrt_price(sp);

    for _ in 0..MAX_TICK_CROSSINGS {
        if remaining <= 0.0 {
            return out.max(0.0);
        }
        match next_tick_down(ticks, t_cur) {
            None => break, // unbounded tail — handled after the loop
            Some((bound_tick, net)) => {
                let sp_b = sqrt_price_at_tick(bound_tick);
                // Input needed to push √P down to this boundary.
                let dx_needed = if liq > 0.0 {
                    (liq * (1.0 / sp_b - 1.0 / sp)).max(0.0)
                } else {
                    0.0
                };
                if liq > 0.0 && remaining <= dx_needed {
                    let (o, _) = swap_0_to_1_in_range(remaining, sp, liq);
                    return (out + o).max(0.0);
                }
                if liq > 0.0 {
                    out += liq * (sp - sp_b);
                    remaining -= dx_needed;
                }
                sp = sp_b;
                // Crossing downward: subtract liquidity_net (V3 sign rule).
                liq = (liq - net as f64).max(0.0);
                t_cur = bound_tick - 1;
            }
        }
    }
    let (o, _) = swap_0_to_1_in_range(remaining, sp, liq);
    (out + o).max(0.0)
}

/// CLMM swap token1→token0 with tick traversal. See
/// [`clmm_amount_out_0_to_1_ticks`] for the `ticks` contract.
#[inline]
pub fn clmm_amount_out_1_to_0_ticks(
    amount_in: f64,
    sqrt_price: f64,
    liquidity: f64,
    fee_rate: f64,
    ticks: &[(i32, i128)],
) -> f64 {
    if amount_in <= 0.0 || sqrt_price <= 0.0 || liquidity <= 0.0 {
        return 0.0;
    }
    if ticks.is_empty() {
        return clmm_amount_out_1_to_0(amount_in, sqrt_price, liquidity, fee_rate);
    }
    debug_assert!(
        ticks.windows(2).all(|w| w[0].0 < w[1].0),
        "clmm ticks must be sorted ascending by index"
    );
    let Some(fee) = crate::sane_fee(fee_rate) else {
        return 0.0;
    };
    let mut remaining = amount_in * (1.0 - fee);
    let mut sp = sqrt_price;
    let mut liq = liquidity;
    let mut out = 0.0f64;
    let mut t_cur = tick_at_sqrt_price(sp);

    for _ in 0..MAX_TICK_CROSSINGS {
        if remaining <= 0.0 {
            return out.max(0.0);
        }
        match next_tick_up(ticks, t_cur) {
            None => break,
            Some((bound_tick, net)) => {
                let sp_b = sqrt_price_at_tick(bound_tick);
                // Input needed to push √P up to this boundary.
                let dy_needed = if liq > 0.0 {
                    (liq * (sp_b - sp)).max(0.0)
                } else {
                    0.0
                };
                if liq > 0.0 && remaining <= dy_needed {
                    let (o, _) = swap_1_to_0_in_range(remaining, sp, liq);
                    return (out + o).max(0.0);
                }
                if liq > 0.0 {
                    out += liq * (1.0 / sp - 1.0 / sp_b);
                    remaining -= dy_needed;
                }
                sp = sp_b;
                // Crossing upward: add liquidity_net (V3 sign rule).
                liq = (liq + net as f64).max(0.0);
                t_cur = bound_tick;
            }
        }
    }
    let (o, _) = swap_1_to_0_in_range(remaining, sp, liq);
    (out + o).max(0.0)
}

/// Log-rate variant of the traversal — same contract as
/// [`clmm_log_rate`], plus the sorted initialized-tick list.
#[inline]
pub fn clmm_log_rate_ticks(
    amount_in: f64,
    sqrt_price: f64,
    liquidity: f64,
    fee_rate: f64,
    zero_for_one: bool,
    ticks: &[(i32, i128)],
) -> f64 {
    if amount_in < 1e-12 {
        return crate::NEG_INF;
    }
    let out = if zero_for_one {
        clmm_amount_out_0_to_1_ticks(amount_in, sqrt_price, liquidity, fee_rate, ticks)
    } else {
        clmm_amount_out_1_to_0_ticks(amount_in, sqrt_price, liquidity, fee_rate, ticks)
    };
    if out <= 0.0 {
        crate::NEG_INF
    } else {
        (out / amount_in).ln()
    }
}

/// [AUDIT-FIX CLMM] Decimal-aware log-rate.
///
/// On-chain CLMM fields — `sqrt_price_x64`, `liquidity`, tick
/// `liquidity_net` — live in **raw base units** of each mint, while the
/// graph's probe `amount_in` is denominated in human units. Feeding a
/// human-unit input into the raw-unit V3 formulas understates slippage
/// by ~10^dec_in and overstates `out/in` by ~10^dec_in — the source of
/// phantom CLMM edges observed in the audit.
///
/// This wrapper converts `amount_in` to raw (`× 10^dec_in`), runs the
/// native tick traversal, then reports `ln(y_human / amount_in)` with
/// `y_human = y_raw × 10^-dec_out`. `dec_in`/`dec_out` are the input /
/// output mint decimals for the chosen direction.
#[inline]
#[allow(clippy::too_many_arguments)]
pub fn clmm_log_rate_scaled(
    amount_in: f64,
    sqrt_price: f64,
    liquidity: f64,
    fee_rate: f64,
    zero_for_one: bool,
    ticks: &[(i32, i128)],
    dec_in: u8,
    dec_out: u8,
) -> f64 {
    if amount_in < 1e-12 {
        return crate::NEG_INF;
    }
    let x_raw = amount_in * 10f64.powi(dec_in as i32);
    let y_raw = if zero_for_one {
        clmm_amount_out_0_to_1_ticks(x_raw, sqrt_price, liquidity, fee_rate, ticks)
    } else {
        clmm_amount_out_1_to_0_ticks(x_raw, sqrt_price, liquidity, fee_rate, ticks)
    };
    if y_raw <= 0.0 {
        crate::NEG_INF
    } else {
        let y_human = y_raw / 10f64.powi(dec_out as i32);
        (y_human / amount_in).ln()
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

    // ── [AUDIT-FIX CLMM] Decimal-aware scaled log-rate ────────────────

    #[test]
    fn test_scaled_mixed_decimals_shifts_by_dec_diff() {
        // Hold the RAW input size constant so both traversals produce
        // the identical y_raw; then the human-unit log rate must differ
        // by exactly (dec_in − dec_out)·ln10:
        //   rate_h = ln(y_raw/x_raw) + (dec_in − dec_out)·ln10.
        // 1e-6 human @ 6 dec = 1 raw unit; 1e-9 human @ 9 dec = 1 raw.
        let (sp, liq, fee) = (100.0, 1e15, 0.003);
        let ticks: &[(i32, i128)] = &[];
        let r_69 = clmm_log_rate_scaled(1e-6, sp, liq, fee, true, ticks, 6, 9);
        let r_99 = clmm_log_rate_scaled(1e-9, sp, liq, fee, true, ticks, 9, 9);
        let expect = -3.0 * std::f64::consts::LN_10;
        assert!(
            (r_69 - r_99 - expect).abs() < 1e-9,
            "dec mismatch must shift rate by (dec_in-dec_out)·ln10: \
             r69={r_69} r99={r_99} diff={} expect={expect}",
            r_69 - r_99
        );
    }

    #[test]
    fn test_scaled_equals_unscaled_when_decimals_match_zero() {
        // dec_in = dec_out = 0 → human == raw; scaled must equal the
        // raw traversal rate exactly.
        let (sp, liq, fee) = (100.0, 10000.0, 0.003);
        let ticks: &[(i32, i128)] = &[];
        let scaled = clmm_log_rate_scaled(1.0, sp, liq, fee, true, ticks, 0, 0);
        let raw = clmm_log_rate_ticks(1.0, sp, liq, fee, true, ticks);
        assert_eq!(scaled, raw, "0/0 decimals must not rescale the rate");
    }

    #[test]
    fn test_scaled_guards() {
        let ticks: &[(i32, i128)] = &[];
        assert_eq!(
            clmm_log_rate_scaled(0.0, 100.0, 1e6, 0.003, true, ticks, 6, 9),
            crate::NEG_INF,
            "zero amount → dead edge"
        );
        assert_eq!(
            clmm_log_rate_scaled(1.0, 100.0, 0.0, 0.003, true, ticks, 6, 9),
            crate::NEG_INF,
            "zero liquidity → dead edge"
        );
    }

    // ── [AUDIT #2] Tick traversal (Uniswap V3 semantics) ──────────────
    //
    // `liquidity_net` convention (Uniswap V3 `tick.cross`): signed ΔL
    // applied when the price crosses the tick left→right (increasing).
    // Going right→left the sign flips.

    #[test]
    fn test_sqrt_price_tick_roundtrip() {
        for t in [-200_000i32, -20_000, 0, 1, 92_107, 300_000] {
            let sp = sqrt_price_at_tick(t);
            assert_eq!(
                tick_at_sqrt_price(sp),
                t,
                "roundtrip failed for tick {t}: sp={sp}"
            );
        }
    }

    #[test]
    fn test_traversal_empty_ticks_matches_single_range() {
        // Degenerate case: no initialized ticks → identical to the
        // single-range formulas (backward compatibility).
        let sp = 100.0;
        let l = 1_000.0;
        let a = 50.0;
        let f = 0.003;
        assert_eq!(
            clmm_amount_out_0_to_1(a, sp, l, f),
            clmm_amount_out_0_to_1_ticks(a, sp, l, f, &[])
        );
        assert_eq!(
            clmm_amount_out_1_to_0(a, sp, l, f),
            clmm_amount_out_1_to_0_ticks(a, sp, l, f, &[])
        );
        // Ticks that are all on the *other* side also leave the move
        // unbounded → still identical.
        let t_cur = tick_at_sqrt_price(sp);
        let ticks_above = vec![(t_cur + 500, 10_000i128)];
        assert_eq!(
            clmm_amount_out_0_to_1(a, sp, l, f),
            clmm_amount_out_0_to_1_ticks(a, sp, l, f, &ticks_above)
        );
        let ticks_below = vec![(t_cur - 500, -10_000i128)];
        assert_eq!(
            clmm_amount_out_1_to_0(a, sp, l, f),
            clmm_amount_out_1_to_0_ticks(a, sp, l, f, &ticks_below)
        );
    }

    #[test]
    fn test_traversal_liquidity_drop_reduces_output() {
        // tick_at_sqrt_price(100) = 92107 → boundary just below sp=100.
        // liquidity_net = +500: crossing downward subtracts → L: 1000→500.
        // A large swap must produce strictly less than the constant-L
        // single-range answer (single-range wrongly keeps L=1000 below).
        let sp = 100.0;
        let t_cur = tick_at_sqrt_price(sp);
        let ticks = vec![(t_cur, 500i128)];
        let out_single = clmm_amount_out_0_to_1(50.0, sp, 1_000.0, 0.003);
        let out_multi = clmm_amount_out_0_to_1_ticks(50.0, sp, 1_000.0, 0.003, &ticks);
        assert!(
            out_multi < out_single * 0.75,
            "crossing into half liquidity must slash output: multi={out_multi}, single={out_single}"
        );
        assert!(out_multi > 0.0);
    }

    #[test]
    fn test_traversal_liquidity_increase_raises_output() {
        // liquidity_net = -500 at current tick: crossing downward
        // subtracts a *negative* net → L: 1000→1500 → more output.
        let sp = 100.0;
        let t_cur = tick_at_sqrt_price(sp);
        let ticks = vec![(t_cur, -500i128)];
        let out_single = clmm_amount_out_0_to_1(50.0, sp, 1_000.0, 0.003);
        let out_multi = clmm_amount_out_0_to_1_ticks(50.0, sp, 1_000.0, 0.003, &ticks);
        assert!(
            out_multi > out_single * 1.25,
            "crossing into deeper liquidity must raise output: multi={out_multi}, single={out_single}"
        );
    }

    #[test]
    fn test_traversal_one_for_zero_crossing() {
        // Going up (token1→token0): first boundary is the smallest
        // initialized tick > current. liquidity_net=-990 is *added*
        // when crossing upward → L: 1000→10 → output collapses vs the
        // single-range answer that wrongly keeps L=1000.
        // (For fixed input, out = Δy/(√P_a·√P_b): a liquidity drop
        // pushes √P_b far up, crushing output.)
        let sp = 100.0;
        let t_cur = tick_at_sqrt_price(sp);
        let ticks = vec![(t_cur + 1, -990i128)];
        let out_single = clmm_amount_out_1_to_0(5_000.0, sp, 1_000.0, 0.003);
        let out_multi =
            clmm_amount_out_1_to_0_ticks(5_000.0, sp, 1_000.0, 0.003, &ticks);
        assert!(
            out_multi < out_single * 0.5,
            "upward crossing into thin liquidity must slash output: multi={out_multi}, single={out_single}"
        );
        assert!(out_multi > 0.0);
    }

    #[test]
    fn test_traversal_zero_liquidity_gap_is_skipped() {
        // Band with zero liquidity between two initialized ticks:
        // crossing t_cur downward consumes L (1000-1000=0), then at
        // t_cur-100 liquidity_net=-800 → L = 0+800 resumes.
        // `ticks` must be sorted ascending (contract of the API).
        let sp = 100.0;
        let t_cur = tick_at_sqrt_price(sp);
        let ticks = vec![(t_cur - 100, -800i128), (t_cur, 1_000i128)];
        let out = clmm_amount_out_0_to_1_ticks(50.0, sp, 1_000.0, 0.003, &ticks);
        let out_single = clmm_amount_out_0_to_1(50.0, sp, 1_000.0, 0.003);
        assert!(out > 0.0, "must resume after zero-liq gap");
        assert!(
            out < out_single,
            "gap band yields nothing: out={out} vs single={out_single}"
        );
    }

    #[test]
    fn test_traversal_tiny_swap_stays_in_range() {
        // Swap too small to reach the first boundary → output equals
        // single-range (tick data irrelevant).
        let sp = 100.0;
        let t_cur = tick_at_sqrt_price(sp);
        // Distance from sp to bound: tiny; even a small amount crosses.
        // Put boundary far below instead.
        let ticks = vec![(t_cur - 50_000, 500i128)];
        let out_single = clmm_amount_out_0_to_1(0.001, sp, 1_000.0, 0.003);
        let out_multi =
            clmm_amount_out_0_to_1_ticks(0.001, sp, 1_000.0, 0.003, &ticks);
        assert!(
            (out_multi - out_single).abs() < out_single * 1e-9,
            "in-range swap must match single-range: {out_multi} vs {out_single}"
        );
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
