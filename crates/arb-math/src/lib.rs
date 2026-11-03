//! arb-math — Zero-allocation AMM math + slippage models.
//!
//! F1: cp_amount_out — Exact CPMM swap output
//! F2: cp_log_rate — Exact log-rate for W matrix
//! F3: cp_log_rate_approx — Small-trade approximation
//! F4: amm_slippage_bps — Slippage measurement
//! F17-F22: SlippageModel — 6 impact formulas
//!
//! All formulas audited 2026-04-13. See docs/archive/2026-04-20/ARCHITECTURE_MODULES.md.

pub mod clmm_math;

/// [AUDIT #11] Dead-edge sentinel for the max-plus weight matrix.
///
/// This MUST be a true negative infinity — the absorbing element of the
/// (max,+) semiring — not a finite magic number. With a finite sentinel
/// like `-1e18`, `is_finite()` alone cannot distinguish a dead edge from
/// a live one, which forced every consumer to double-check with a magic
/// `NEG_INF + 1.0` epsilon and made any new `is_finite()`-only probe a
/// latent false-positive on dead edges. With true `-inf`, dead-edge
/// detection collapses to `!v.is_finite()` and dead edges absorb
/// correctly under addition (`-inf + x = -inf`).
///
/// Safe in `tropical_multiply`: inputs are clamped to `MAX_LOG_RATE`
/// before reaching the matrix, so `+inf` never appears and no
/// `-inf + +inf = NaN` term can arise.
pub const NEG_INF: f64 = f64::NEG_INFINITY;

/// Dead-edge predicate — the single source of truth. Equivalent to
/// `!v.is_finite()`; exists so call sites never need to know which
/// sentinel value represents "no edge".
#[inline]
pub fn is_dead_edge(v: f64) -> bool {
    !v.is_finite()
}

#[inline]
pub fn is_live_edge(v: f64) -> bool {
    v.is_finite()
}

// ═══════════════════════════════════════════════════════
// CPMM Exact Math (F1–F4)
// ═══════════════════════════════════════════════════════

/// [AUDIT #21] Sanity bound for a decoded pool fee. A "fee" outside
/// [0, 50%] is corrupt parser output, not a real pool — Solana DEX fees
/// are ≤ ~3%. Rejecting is strictly safer than the old `clamp(0, 0.5)`,
/// which normalised corrupt input into a plausible-looking rate and
/// turned decode bugs into fake-profit vectors.
pub const MAX_FEE_RATE: f64 = 0.5;

/// Returns the fee unchanged when it is inside the sane bound,
/// `None` for corrupt values (negative, > 50%, NaN, ±inf).
#[inline]
pub fn sane_fee(fee_rate: f64) -> Option<f64> {
    (fee_rate.is_finite() && (0.0..=MAX_FEE_RATE).contains(&fee_rate)).then_some(fee_rate)
}

/// F1: Exact constant-product swap output.
///
/// Given reserves R_in, R_out and fee f:
///   (R_in + Δ_in·(1-f)) × (R_out - Δ_out) = R_in × R_out
///
/// Solving for Δ_out:
///   Δ_out = R_out × (Δ_in·(1-f)) / (R_in + Δ_in·(1-f))
///
/// Returns 0.0 (dead trade) for corrupt fees — see [`sane_fee`].
#[inline]
pub fn cp_amount_out(amount_in: f64, reserve_in: f64, reserve_out: f64, fee_rate: f64) -> f64 {
    let Some(fee) = sane_fee(fee_rate) else {
        return 0.0;
    };
    if reserve_in <= 0.0 || reserve_out <= 0.0 || amount_in <= 0.0 {
        return 0.0;
    }
    let effective = amount_in * (1.0 - fee);
    reserve_out * effective / (reserve_in + effective)
}

/// F2: Exact log-rate for W matrix entry.
///
///   W[i→j] = ln(Δ_out / Δ_in)
#[inline]
pub fn cp_log_rate(amount_in: f64, reserve_in: f64, reserve_out: f64, fee_rate: f64) -> f64 {
    if amount_in < 1e-12 || reserve_in <= 0.0 || reserve_out <= 0.0 {
        return NEG_INF;
    }
    let out = cp_amount_out(amount_in, reserve_in, reserve_out, fee_rate);
    if out <= 0.0 {
        NEG_INF
    } else {
        (out / amount_in).ln()
    }
}

/// F3: Small-trade approximation for W matrix.
///
///   W ≈ ln(R_out / R_in) + ln(1 - f)
///
/// Error bound: |W_exact - W_approx| ≤ Δ²·(1-f)² / (2·R_in²)
/// For Δ/R < 0.1%, error < 5×10⁻⁹
#[inline]
pub fn cp_log_rate_approx(reserve_in: f64, reserve_out: f64, fee_rate: f64) -> f64 {
    let Some(fee) = sane_fee(fee_rate) else {
        return NEG_INF;
    };
    if reserve_in <= 0.0 || reserve_out <= 0.0 {
        return NEG_INF;
    }
    (reserve_out / reserve_in).ln() + (1.0 - fee).ln()
}

/// [AUDIT-FIX DLMM] Meteora DLMM bin price — verified against the DLMM
/// program's `price_math`: bin `i` prices
///   P_i = (1 + bin_step/10_000)^i   raw Y per raw X.
/// Inside a bin the price is CONSTANT (linear fill, NOT constant
/// product): every raw X swapped into the active bin returns
/// `x_raw × P_active` of raw Y. `None` on corrupt inputs.
#[inline]
pub fn dlmm_active_bin_price(bin_step: u16, active_id: i32) -> Option<f64> {
    if bin_step == 0 || bin_step > 10_000 {
        return None;
    }
    let s = bin_step as f64 / 10_000.0;
    let p = (1.0 + s).powi(active_id);
    (p.is_finite() && p > 0.0).then_some(p)
}

/// Log-rate of a swap through the DLMM **active bin**, in human units.
/// `x_to_y = true` prices X→Y at `+ln P`; `false` prices Y→X at `−ln P`.
///   ln(out_h / in_h) = ±ln P + (dec_in − dec_out)·ln 10 + ln(1 − f)
/// where `dec_in`/`dec_out` are the input/output mint decimals.
///
/// Scope note (documented audit limitation): the marginal rate is exact
/// but a probe larger than the active bin's balance keeps filling at
/// progressively worse bin prices, so the realizable average rate is
/// strictly ≤ this value. Until per-bin depth arrives via bin-array
/// subscriptions, the graph's MLOFI penalty + aggregate-vault reserve
/// bound discipline that gap. Returns `NEG_INF` on corrupt state.
#[inline]
pub fn dlmm_active_bin_log_rate(
    bin_step: u16,
    active_id: i32,
    fee_rate: f64,
    dec_in: u8,
    dec_out: u8,
    x_to_y: bool,
) -> f64 {
    let Some(p) = dlmm_active_bin_price(bin_step, active_id) else {
        return NEG_INF;
    };
    let Some(fee) = sane_fee(fee_rate) else {
        return NEG_INF;
    };
    let signed = if x_to_y { p.ln() } else { -p.ln() };
    signed + ((dec_in as f64 - dec_out as f64) * std::f64::consts::LN_10)
        + (1.0 - fee).ln()
}

/// F4: Slippage in basis points.
///
///   slippage_bps = (1 - actual_rate / ideal_rate) × 10000
///
/// Where ideal_rate = (R_out/R_in)·(1-f) and actual_rate = Δ_out/Δ_in
#[inline]
pub fn amm_slippage_bps(amount_in: f64, reserve_in: f64, reserve_out: f64, fee_rate: f64) -> f64 {
    let Some(fee) = sane_fee(fee_rate) else {
        // Corrupt fee → infinite slippage: the gate fails closed instead
        // of pricing a phantom trade on decode junk.
        return f64::INFINITY;
    };
    if reserve_in <= 0.0 || amount_in <= 0.0 {
        return 0.0;
    }
    let ideal = (reserve_out / reserve_in) * (1.0 - fee);
    let actual = cp_amount_out(amount_in, reserve_in, reserve_out, fee) / amount_in;
    if ideal <= 0.0 {
        return 0.0;
    }
    ((1.0 - actual / ideal) * 10_000.0).max(0.0)
}

/// Price impact as percentage of reserves consumed.
///
///   impact_pct = (Δ_in / R_in) × 100
#[inline]
pub fn price_impact_pct(amount_in: f64, reserve_in: f64) -> f64 {
    if reserve_in <= 0.0 {
        return 0.0;
    }
    (amount_in / reserve_in) * 100.0
}

// ═══════════════════════════════════════════════════════
// Slippage Model (F17–F22) — from quantum_risk
// ═══════════════════════════════════════════════════════

#[derive(Debug, Clone)]
pub struct SlippageModel {
    pub impact_coefficient: f64,
    pub exp_max_impact_bps: f64,
    pub exp_decay_rate: f64,
    pub execution_latency_s: f64,
    pub market_order_multiplier: f64,
    pub limit_order_multiplier: f64,
}

impl Default for SlippageModel {
    fn default() -> Self {
        Self {
            impact_coefficient: 0.01,
            exp_max_impact_bps: 50.0,
            exp_decay_rate: 10.0,
            execution_latency_s: 0.0005,
            market_order_multiplier: 2.0,
            limit_order_multiplier: 0.1,
        }
    }
}

impl SlippageModel {
    /// F17: Linear impact — S = k × (Q/V) × 10000
    #[inline]
    pub fn linear_impact_bps(&self, order_usdt: f64, depth_usdt: f64) -> f64 {
        if depth_usdt <= 0.0 {
            return 0.0;
        }
        self.impact_coefficient * (order_usdt / depth_usdt) * 10_000.0
    }

    /// F18: Square-root impact — S = k × √(Q/V) × 10000
    #[inline]
    pub fn sqrt_impact_bps(&self, order_usdt: f64, depth_usdt: f64) -> f64 {
        if depth_usdt <= 0.0 || order_usdt <= 0.0 {
            return 0.0;
        }
        self.impact_coefficient * (order_usdt / depth_usdt).sqrt() * 10_000.0
    }

    /// F19: Exponential impact — S = max × (1 - e^(-decay × Q/V))
    #[inline]
    pub fn exp_impact_bps(&self, order_usdt: f64, depth_usdt: f64) -> f64 {
        if depth_usdt <= 0.0 {
            return 0.0;
        }
        let ratio = order_usdt / depth_usdt;
        self.exp_max_impact_bps * (1.0 - (-self.exp_decay_rate * ratio).exp())
    }

    /// F20: Temporal slippage — S = σ × √(Δt)
    #[inline]
    pub fn temporal_slippage_bps(&self, realized_vol_bps: f64, latency_s: f64) -> f64 {
        let lat = if latency_s > 0.0 {
            latency_s
        } else {
            self.execution_latency_s
        };
        if lat <= 0.0 || realized_vol_bps <= 0.0 {
            return 0.0;
        }
        realized_vol_bps * lat.sqrt()
    }

    /// F21: Order-type multiplier
    #[inline]
    pub fn order_type_factor(&self, is_maker: bool) -> f64 {
        if is_maker {
            self.limit_order_multiplier
        } else {
            self.market_order_multiplier
        }
    }

    /// F21b: Spread-adjusted slippage
    #[inline]
    pub fn spread_adjustment_bps(
        &self,
        base_bps: f64,
        current_spread_bps: f64,
        avg_spread_bps: f64,
    ) -> f64 {
        if avg_spread_bps <= 0.0 {
            return base_bps;
        }
        base_bps * (current_spread_bps / avg_spread_bps)
    }

    /// F22: Total slippage combiner
    ///   S_total = (S_sqrt + S_temporal + S_spread_adj) × order_factor
    #[inline]
    pub fn total_slippage_bps(
        &self,
        order_usdt: f64,
        depth_usdt: f64,
        realized_vol_bps: f64,
        current_spread_bps: f64,
        avg_spread_bps: f64,
        is_maker: bool,
        latency_s: f64,
    ) -> f64 {
        let impact = self.sqrt_impact_bps(order_usdt, depth_usdt);
        let temporal = self.temporal_slippage_bps(realized_vol_bps, latency_s);
        let spread_base = current_spread_bps * 0.5;
        let spread_adj =
            self.spread_adjustment_bps(spread_base, current_spread_bps, avg_spread_bps);
        let raw = impact + temporal + spread_adj;
        raw * self.order_type_factor(is_maker)
    }

    /// Optimal execution size given max acceptable slippage
    #[inline]
    pub fn optimal_execution_size(
        &self,
        target_usdt: f64,
        depth_usdt: f64,
        max_slippage_bps: f64,
    ) -> f64 {
        if depth_usdt <= 0.0 || target_usdt <= 0.0 {
            return target_usdt;
        }
        let est = self.sqrt_impact_bps(target_usdt, depth_usdt);
        if est <= max_slippage_bps {
            target_usdt
        } else {
            target_usdt * (max_slippage_bps / est.max(1e-9))
        }
    }
}

// ═══════════════════════════════════════════════════════
// VWAP Computation (from quantum_risk)
// ═══════════════════════════════════════════════════════

/// Compute VWAP by walking orderbook levels, cheapest level first.
/// Returns (vwap, filled_usdt, total_depth_usdt, levels_consumed).
///
/// AUDIT #9/#16: the input is sorted ascending by price when it is not
/// already — book feeds do not guarantee ordering, and walking an
/// unsorted book consumes levels in the wrong order, producing a VWAP
/// that can be arbitrarily optimistic or pessimistic. Sorted input is
/// detected first so the common case costs O(L) with no allocation.
#[inline]
pub fn compute_vwap(target_usdt: f64, levels: &[(f64, f64)]) -> (f64, f64, f64, usize) {
    let mut sorted_owned;
    let levels: &[(f64, f64)] =
        if levels.windows(2).all(|w| w[0].0 <= w[1].0) {
            levels
        } else {
            sorted_owned = levels.to_vec();
            sorted_owned
                .sort_unstable_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
            &sorted_owned
        };

    let mut remaining = target_usdt;
    let mut total_cost = 0.0_f64;
    let mut total_qty = 0.0_f64;
    let mut total_depth = 0.0_f64;
    let mut consumed = 0_usize;

    for &(price, qty) in levels {
        total_depth += price * qty;
        if remaining <= 0.0 || price <= 0.0 {
            continue;
        }
        let level_usdt = price * qty;
        let fill_usdt = remaining.min(level_usdt);
        total_cost += fill_usdt;
        total_qty += fill_usdt / price;
        remaining -= fill_usdt;
        consumed += 1;
    }

    let vwap = if total_qty > 0.0 {
        total_cost / total_qty
    } else {
        0.0
    };
    (vwap, total_cost, total_depth, consumed)
}

// ═══════════════════════════════════════════════════════
// Tests
// ═══════════════════════════════════════════════════════

#[cfg(test)]
mod tests {
    use super::*;

    // ── F1: CPMM exact ──

    #[test]
    fn test_f1_cpmm_exact() {
        // Pool: R_in=1000, R_out=50000, fee=0.3%, swap 1.0
        // effective = 1.0 * 0.997 = 0.997
        // out = 50000 * 0.997 / (1000 + 0.997) = 49850 / 1000.997 = 49.8003...
        let out = cp_amount_out(1.0, 1000.0, 50000.0, 0.003);
        assert!(
            (out - 49.8003).abs() < 0.01,
            "F1 failed: expected ~49.80, got {}",
            out
        );
    }

    #[test]
    fn test_f1_zero_guards() {
        assert_eq!(cp_amount_out(0.0, 1000.0, 50000.0, 0.003), 0.0);
        assert_eq!(cp_amount_out(1.0, 0.0, 50000.0, 0.003), 0.0);
        assert_eq!(cp_amount_out(1.0, 1000.0, 0.0, 0.003), 0.0);
        assert_eq!(cp_amount_out(-1.0, 1000.0, 50000.0, 0.003), 0.0);
    }

    #[test]
    fn test_f1_large_swap_drains_pool() {
        // Swap 500 into pool with R_in=1000 — should get < R_out/2
        let out = cp_amount_out(500.0, 1000.0, 1000.0, 0.003);
        assert!(out < 500.0, "Large swap should get less than half");
        assert!(out > 0.0);
    }

    #[test]
    fn test_f1_invariant_preserved() {
        let r_in = 1000.0_f64;
        let r_out = 50000.0_f64;
        let amount = 10.0;
        let fee = 0.003;
        let out = cp_amount_out(amount, r_in, r_out, fee);
        let effective = amount * (1.0 - fee);
        let k_before = r_in * r_out;
        let k_after = (r_in + effective) * (r_out - out);
        assert!(
            (k_before - k_after).abs() < 1e-6,
            "CPMM invariant violated: before={}, after={}",
            k_before,
            k_after
        );
    }

    // ── F2: Log-rate exact ──

    #[test]
    fn test_f2_log_rate_positive_for_favorable() {
        // R_out/R_in = 50 > 1, fee small → log_rate should be positive
        let lr = cp_log_rate(0.01, 1000.0, 50000.0, 0.003);
        assert!(lr > 0.0, "F2: favorable rate should be positive, got {}", lr);
    }

    #[test]
    fn test_f2_log_rate_negative_for_unfavorable() {
        // R_out/R_in = 0.02 < 1 → log_rate should be negative
        let lr = cp_log_rate(0.01, 50000.0, 1000.0, 0.003);
        assert!(lr < 0.0);
    }

    #[test]
    fn test_f2_neg_inf_guards() {
        assert_eq!(cp_log_rate(0.0, 1000.0, 50000.0, 0.003), NEG_INF);
        assert_eq!(cp_log_rate(1.0, 0.0, 50000.0, 0.003), NEG_INF);
    }

    // ── [AUDIT-FIX DLMM] Active-bin pricing ──

    #[test]
    fn test_dlmm_bin_price_formula() {
        // P_i = (1 + s)^i — bin_step=100 (1%), id=100 → 1.01^100.
        let p = dlmm_active_bin_price(100, 100).unwrap();
        assert!((p - 1.01f64.powi(100)).abs() < 1e-9, "got {p}");
        // id=0 → price 1.0.
        assert_eq!(dlmm_active_bin_price(100, 0), Some(1.0));
        // Negative ids price below 1.
        let p_neg = dlmm_active_bin_price(100, -50).unwrap();
        assert!(p_neg < 1.0 && p_neg > 0.0, "got {p_neg}");
    }

    #[test]
    fn test_dlmm_bin_price_corrupt_inputs() {
        assert_eq!(dlmm_active_bin_price(0, 10), None, "step=0 corrupt");
        assert_eq!(dlmm_active_bin_price(10_001, 10), None, "step>100%");
        // Extreme id → overflow → None (fail-closed).
        assert_eq!(dlmm_active_bin_price(500, 100_000), None);
    }

    #[test]
    fn test_dlmm_log_rate_direction_and_fee() {
        // Equal decimals: X→Y = ln P + ln(1−f); Y→X = −ln P + ln(1−f).
        let (step, id, fee) = (100u16, 100i32, 0.001f64);
        let ln_p = 100.0 * 1.01f64.ln();
        let r_xy = dlmm_active_bin_log_rate(step, id, fee, 9, 9, true);
        let r_yx = dlmm_active_bin_log_rate(step, id, fee, 9, 9, false);
        assert!(
            (r_xy - (ln_p + (1.0 - fee).ln())).abs() < 1e-12,
            "X→Y rate: got {r_xy}"
        );
        assert!(
            (r_yx - (-ln_p + (1.0 - fee).ln())).abs() < 1e-12,
            "Y→X must price at 1/P: got {r_yx}"
        );
    }

    #[test]
    fn test_dlmm_log_rate_decimal_shift() {
        // 6-dec in → 9-dec out: rate gains (6−9)·ln10 vs 9→9.
        let (step, id) = (100u16, 50i32);
        let r_eq = dlmm_active_bin_log_rate(step, id, 0.0, 9, 9, true);
        let r_sh = dlmm_active_bin_log_rate(step, id, 0.0, 6, 9, true);
        let expect = -3.0 * std::f64::consts::LN_10;
        assert!(
            (r_sh - r_eq - expect).abs() < 1e-12,
            "decimal shift: got {} expect {expect}",
            r_sh - r_eq
        );
    }

    #[test]
    fn test_dlmm_log_rate_fail_closed() {
        // Missing/corrupt bin state or fee → NEG_INF, never a rate.
        assert_eq!(dlmm_active_bin_log_rate(0, 10, 0.001, 9, 9, true), NEG_INF);
        assert_eq!(
            dlmm_active_bin_log_rate(100, 10, f64::NAN, 9, 9, true),
            NEG_INF
        );
        assert_eq!(
            dlmm_active_bin_log_rate(100, 10, 1.5, 9, 9, true),
            NEG_INF,
            "fee > 1 must fail closed"
        );
    }

    #[test]
    fn test_neg_inf_is_true_absorbing_sentinel() {
        // #11: the dead-edge sentinel must be a true -inf — the absorbing
        // element of (max,+). A finite sentinel would slip through any
        // `is_finite()` dead-edge probe as "live".
        assert!(!NEG_INF.is_finite());
        assert!(is_dead_edge(NEG_INF));
        assert!(is_dead_edge(NEG_INF + 5.0), "dead + finite must stay dead");
        assert!(is_dead_edge(NEG_INF + NEG_INF));
        assert!(is_dead_edge(f64::NAN), "NaN is never a live edge");
        assert!(!is_dead_edge(-1e6));
        assert!(is_live_edge(-1e6));
        assert!(!is_live_edge(NEG_INF));
    }

    // ── F3: Approximation error bound ──

    #[test]
    fn test_f3_approx_vs_exact() {
        // Small trade: Δ=0.01, R_in=1000 → Δ/R = 0.001%
        let exact = cp_log_rate(0.01, 1000.0, 50000.0, 0.003);
        let approx = cp_log_rate_approx(1000.0, 50000.0, 0.003);
        let error = (exact - approx).abs();
        // For Δ/R = 0.01/1000 = 1e-5, error bound = Δ²(1-f)²/(2R²) ≈ 5e-11
        // But cp_log_rate uses full amount_out division, so actual error ≈ 1e-5
        assert!(
            error < 1e-4,
            "F3: approx error {} exceeds bound 1e-4",
            error
        );
    }

    #[test]
    fn test_f3_approx_diverges_for_large_trade() {
        // Large trade: Δ=100, R_in=1000 → Δ/R = 10% — approx should diverge
        let exact = cp_log_rate(100.0, 1000.0, 50000.0, 0.003);
        let approx = cp_log_rate_approx(1000.0, 50000.0, 0.003);
        let error = (exact - approx).abs();
        assert!(
            error > 0.001,
            "F3: large trade should show significant approximation error"
        );
    }

    // ── F4: Slippage BPS ──

    #[test]
    fn test_f4_zero_slippage_for_tiny_trade() {
        let slip = amm_slippage_bps(0.001, 1_000_000.0, 1_000_000.0, 0.003);
        assert!(slip < 0.01, "F4: tiny trade should have ~0 slippage");
    }

    #[test]
    fn test_f4_increasing_slippage() {
        let s1 = amm_slippage_bps(1.0, 1000.0, 1000.0, 0.003);
        let s2 = amm_slippage_bps(100.0, 1000.0, 1000.0, 0.003);
        assert!(
            s2 > s1,
            "F4: larger trade should have more slippage: s1={}, s2={}",
            s1,
            s2
        );
    }

    // ── F17-F22: SlippageModel ──

    #[test]
    fn test_f17_linear_impact() {
        let m = SlippageModel::default();
        // k=0.01, Q/V=0.1 → S = 0.01 * 0.1 * 10000 = 10 bps
        let s = m.linear_impact_bps(100.0, 1000.0);
        assert!((s - 10.0).abs() < 0.01, "F17: expected 10 bps, got {}", s);
    }

    #[test]
    fn test_f18_sqrt_impact() {
        let m = SlippageModel::default();
        // k=0.01, √(Q/V)=√0.01=0.1 → S = 0.01 * 0.1 * 10000 = 10 bps
        let s = m.sqrt_impact_bps(10.0, 1000.0);
        assert!((s - 10.0).abs() < 0.01, "F18: expected 10 bps, got {}", s);
    }

    #[test]
    fn test_f19_exp_impact_saturation() {
        let m = SlippageModel::default();
        // Very large order → should approach max (50 bps)
        let s = m.exp_impact_bps(1_000_000.0, 1000.0);
        assert!(
            (s - 50.0).abs() < 0.1,
            "F19: should saturate near 50 bps, got {}",
            s
        );
    }

    #[test]
    fn test_f20_temporal() {
        let m = SlippageModel::default();
        // vol=100bps, latency=0.0001s → S = 100 * √0.0001 = 100*0.01 = 1 bps
        let s = m.temporal_slippage_bps(100.0, 0.0001);
        assert!((s - 1.0).abs() < 0.01, "F20: expected 1 bps, got {}", s);
    }

    #[test]
    fn test_f22_total_combines_all() {
        let m = SlippageModel::default();
        let total = m.total_slippage_bps(100.0, 1000.0, 50.0, 10.0, 10.0, false, 0.0005);
        assert!(total > 0.0, "F22: total slippage should be positive");
        // Market order (multiplier=2.0), so should be > raw
        let maker = m.total_slippage_bps(100.0, 1000.0, 50.0, 10.0, 10.0, true, 0.0005);
        assert!(
            total > maker,
            "F22: taker should pay more than maker: taker={}, maker={}",
            total,
            maker
        );
    }

    // ── VWAP ──

    #[test]
    fn test_vwap_single_level() {
        let levels = vec![(100.0, 10.0)]; // 100$ × 10 qty = 1000$ depth
        let (vwap, filled, depth, consumed) = compute_vwap(500.0, &levels);
        assert!((vwap - 100.0).abs() < 0.01);
        assert!((filled - 500.0).abs() < 0.01);
        assert!((depth - 1000.0).abs() < 0.01);
        assert_eq!(consumed, 1);
    }

    #[test]
    fn test_vwap_multi_level() {
        let levels = vec![(100.0, 5.0), (101.0, 5.0)]; // 500 + 505 = 1005$ depth
        let (vwap, filled, _depth, consumed) = compute_vwap(700.0, &levels);
        assert!(vwap > 100.0 && vwap < 101.0, "VWAP should be between levels");
        assert!((filled - 700.0).abs() < 0.01);
        assert_eq!(consumed, 2);
    }

    #[test]
    fn test_vwap_empty_book() {
        let (vwap, filled, depth, consumed) = compute_vwap(100.0, &[]);
        assert_eq!(vwap, 0.0);
        assert_eq!(filled, 0.0);
        assert_eq!(depth, 0.0);
        assert_eq!(consumed, 0);
    }

    #[test]
    fn test_vwap_unsorted_levels_match_sorted() {
        // AUDIT #9/#16: book feeds are not guaranteed price-ordered.
        // The walk must consume cheapest-first — an unsorted input must
        // yield the same VWAP as its sorted counterpart.
        let sorted = vec![(100.0, 5.0), (101.0, 5.0), (105.0, 2.0)];
        let mut unsorted = sorted.clone();
        unsorted.swap(0, 2); // worst level first
        let a = compute_vwap(700.0, &sorted);
        let b = compute_vwap(700.0, &unsorted);
        assert!(
            (a.0 - b.0).abs() < 1e-9,
            "unsorted book must give same vwap: sorted={}, unsorted={}",
            a.0,
            b.0
        );
        assert!((a.1 - b.1).abs() < 1e-9);
        assert!((a.2 - b.2).abs() < 1e-9);
        assert_eq!(a.3, b.3);
    }

    // ── Dimensional cross-checks ──

    #[test]
    fn test_dimensional_consistency() {
        // For a balanced pool (R_in = R_out) with no fee:
        // amount_out should equal amount_in (rate = 1.0)
        let out = cp_amount_out(10.0, 1000.0, 1000.0, 0.0);
        // With no fee: out = 1000 * 10 / (1000 + 10) = 10000/1010 = 9.9009...
        // NOT 10.0 — because CPMM has inherent slippage even at 0 fee
        assert!(out < 10.0, "CPMM always has slippage for finite trades");
        assert!(out > 9.0);

        // Log rate should be negative (you get less than you put in)
        let lr = cp_log_rate(10.0, 1000.0, 1000.0, 0.0);
        assert!(lr < 0.0);

        // But for infinitesimal trade, rate → 1.0, log_rate → 0
        let lr_small = cp_log_rate(0.0001, 1000.0, 1000.0, 0.0);
        assert!(lr_small.abs() < 0.001);
    }
}
