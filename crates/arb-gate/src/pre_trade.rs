//! PreTradeChecker — 9 checks from quantum_risk, adapted for Solana DEX.
//!
//! Checks: fat_finger_qty, fat_finger_notional, exposure_instrument,
//!   exposure_portfolio, insufficient_margin, price_drift,
//!   stale_book, thin_wall, excessive_slippage

use arb_math::compute_vwap;

#[derive(Debug, Clone)]
pub struct CheckResult {
    pub passed: bool,
    pub reject_code: &'static str,
    pub estimated_slippage_bps: f64,
    pub vwap_price: f64,
}

impl CheckResult {
    fn pass(slip: f64, vwap: f64) -> Self {
        Self { passed: true, reject_code: "PASSED", estimated_slippage_bps: slip, vwap_price: vwap }
    }
    fn reject(code: &'static str) -> Self {
        Self { passed: false, reject_code: code, estimated_slippage_bps: 0.0, vwap_price: 0.0 }
    }
}

#[derive(Debug, Clone)]
pub struct PreTradeChecker {
    pub max_order_sol: f64,
    pub max_notional_usd: f64,
    pub max_position_sol: f64,
    pub max_portfolio_usd: f64,
    pub max_price_drift_bps: f64,
    pub min_wall_usd: f64,
    pub max_book_age_ms: i64,
    pub max_slippage_bps: f64,
    pub min_levels: usize,
    pub impact_k: f64,
    /// [JX/M5 PROD 2026-04-27] PT7 fix: flashloan mode flag.
    /// When `true`, the INSUFFICIENT_MARGIN check (notional/portfolio > 0.5)
    /// is skipped because in flashloan mode our portfolio is untouched
    /// until repay — only gas+tip is at risk. The borrowed quantity ÷
    /// our balance ratio is meaningless. Defaults to `false` for legacy
    /// spot-trading callers.
    pub flashloan_mode: bool,
    /// [JX/M5 PROD 2026-04-27] PT7 fix: configurable margin ratio threshold
    /// for non-flashloan mode. Was hardcoded to 0.5 (50% of portfolio).
    /// Kept at 0.5 for back-compat; operators can tighten to 0.3 or
    /// loosen to 0.7 depending on risk appetite.
    pub max_margin_ratio: f64,
    /// [FIX-2 exact quotes] Keep the legacy `impact_k·√(q/depth)` AMM
    /// slippage proxy **in addition to** the exact-PnL check for cycles
    /// sized on bit-exact quotes. Default `false`: an exactly-quoted
    /// cycle is judged on its exact net PnL at `q*` only. Cycles without
    /// exact quotes always keep the √ proxy (fallback).
    pub legacy_sqrt_slippage_gate: bool,
    /// [issue #3] Cold-start fail-closed. When `true`, a cycle whose
    /// `exact` argument is `None` (the `AccountStore` couldn't build
    /// the bit-exact quoter — typically because `wanted_keys` hasn't
    /// filled yet for a pool first seen this tick) is rejected with
    /// `COLD_START_NO_EXACT_QUOTE` instead of falling back to the
    /// `impact_k·√(q/depth)` proxy.
    ///
    /// Rationale: the √ proxy is a magic-number estimate unrelated to
    /// the real curve impact. Trading a cycle on the proxy while the
    /// exact store is warming up means the gate judges a PnL it cannot
    /// actually compute — the cold-start window is exactly when the
    /// detection f64 reserves are most likely stale (the pool was just
    /// added). Fail-closed skips the cycle; the next tick the store is
    /// warm and the cycle is judged on its real exact PnL.
    ///
    /// Default `false`: preserves back-compat with existing operators
    /// who accept the √ proxy on cold-start. Pre-canary operators
    /// SHOULD set this to `true` — the cost is a few skipped cycles
    /// per cold-start pool, the benefit is no trades judged on a
    /// known-bad estimate.
    pub skip_cold_start_cycles: bool,
}

/// Exact sizing result for the AMM gate: net PnL at `q*` computed from
/// the bit-exact on-chain quotes of every leg (`arb-quote-exact`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExactPnl {
    pub pnl_net_sol: f64,
    pub min_profit_sol: f64,
}

impl Default for PreTradeChecker {
    fn default() -> Self {
        Self {
            max_order_sol: 100.0,
            max_notional_usd: 50_000.0,
            max_position_sol: 50.0,
            max_portfolio_usd: 100_000.0,
            max_price_drift_bps: 50.0,
            min_wall_usd: 5_000.0,
            max_book_age_ms: 2000,
            max_slippage_bps: 80.0,
            min_levels: 1,
            impact_k: 0.01,
            flashloan_mode: false,
            max_margin_ratio: 0.5,
            legacy_sqrt_slippage_gate: false,
            // [issue #3] Conservative default — fail-closed on cold-start
            // cycles. Operators who explicitly want the legacy √ proxy
            // fallback can set this to false in their TOML.
            skip_cold_start_cycles: true,
        }
    }
}

impl PreTradeChecker {
    /// Run all 10 checks (9 original + AMM slippage).
    pub fn check(
        &self,
        quantity_sol: f64,
        notional_usd: f64,
        current_position_sol: f64,
        portfolio_usd: f64,
        best_price: f64,
        exec_price: f64,
        book_levels: Option<&[(f64, f64)]>,
        book_age_ms: i64,
        // [AUDIT #6] Measured input-side pool depth **in the same units
        // as `quantity_sol`** (e.g. `CycleInput.depth` / `SelectedCycle`
        // quantity basis). Only used by the AMM branch when `levels` is
        // empty; ignored on the orderbook path — pass `0.0` there.
        // `<= 0.0` (unknown depth) fails safe with `UNKNOWN_POOL_DEPTH`
        // rather than trusting the legacy `best_price * 1000` proxy.
        pool_depth: f64,
    ) -> CheckResult {
        self.check_exact(
            quantity_sol,
            notional_usd,
            current_position_sol,
            portfolio_usd,
            best_price,
            exec_price,
            book_levels,
            book_age_ms,
            pool_depth,
            None,
        )
    }

    /// [`check`](Self::check) with an optional exact-quote PnL. AMM mode
    /// (empty book): `Some(exact)` replaces the √ slippage proxy by
    /// `exact.pnl_net_sol ≥ exact.min_profit_sol` (`EXACT_PNL_BELOW_MIN`);
    /// the proxy still runs when `exact` is `None` or
    /// `legacy_sqrt_slippage_gate` is set.
    #[allow(clippy::too_many_arguments)]
    pub fn check_exact(
        &self,
        quantity_sol: f64,
        notional_usd: f64,
        current_position_sol: f64,
        portfolio_usd: f64,
        best_price: f64,
        exec_price: f64,
        book_levels: Option<&[(f64, f64)]>,
        book_age_ms: i64,
        pool_depth: f64,
        exact: Option<ExactPnl>,
    ) -> CheckResult {
        // Check 1: Fat finger qty
        if quantity_sol > self.max_order_sol {
            return CheckResult::reject("FAT_FINGER_QTY");
        }
        // Check 2: Fat finger notional
        if notional_usd > self.max_notional_usd {
            return CheckResult::reject("FAT_FINGER_NOTIONAL");
        }
        // Check 3: Exposure instrument
        // [JX/M5 PROD 2026-04-27 PHASE G — G2 fix] Skip in flashloan mode.
        // The "instrument exposure" check assumes `quantity_sol` is a
        // long-term position taken on a venue. In a flashloan arbitrage,
        // the borrowed quantity is repaid atomically inside the same TX;
        // it never lives on our books past slot N. Treating it as
        // exposure rejected every cycle on Frankfurt 2026-04-27 dry-run
        // (`borrowed=100 SOL` vs `max_position_sol=50 SOL` → reject).
        // Symmetric with the PT7 fix that already skips INSUFFICIENT_MARGIN
        // for the same reason (Check 5 below).
        if !self.flashloan_mode
            && current_position_sol.abs() + quantity_sol > self.max_position_sol
        {
            return CheckResult::reject("EXPOSURE_INSTRUMENT");
        }
        // Check 4: Portfolio exposure
        // [JX/M5 PROD 2026-04-27 PHASE G — G2 fix] Same rationale as
        // Check 3: in flashloan mode the "notional" is a borrow, not a
        // capital commitment, so it cannot inflate portfolio exposure.
        if !self.flashloan_mode && portfolio_usd + notional_usd > self.max_portfolio_usd {
            return CheckResult::reject("EXPOSURE_PORTFOLIO");
        }
        // Check 5: Insufficient margin (W5 FIX: was missing)
        // [JX/M5 PROD 2026-04-27] PT7 fix: skip in flashloan mode where
        // portfolio is untouched until repay. Use configurable threshold
        // for spot-trading mode.
        if !self.flashloan_mode && notional_usd > 0.0 && portfolio_usd > 0.0 {
            let margin_ratio = notional_usd / portfolio_usd;
            if margin_ratio > self.max_margin_ratio {
                return CheckResult::reject("INSUFFICIENT_MARGIN");
            }
        }
        // Check 6: Price drift
        if best_price > 0.0 && exec_price > 0.0 {
            let drift = ((exec_price - best_price).abs() / best_price) * 10_000.0;
            if drift > self.max_price_drift_bps {
                return CheckResult::reject("PRICE_DRIFT");
            }
        }
        // Check 7-9: Book-based checks
        let levels = match book_levels {
            Some(l) if l.len() >= self.min_levels => l,
            Some(_) => return CheckResult::reject("INSUFFICIENT_BOOK_LEVELS"),
            None => return CheckResult::reject("MISSING_BOOK_LEVELS"),
        };

        // AMM mode: if min_levels=0 and empty book, use AMM slippage estimate
        let mut est_slip = 0.0_f64;
        let mut vwap_price = exec_price;

        if levels.is_empty() {
            // M5 FIX: AMM slippage check — use impact_k × sqrt(Q/depth).
            // [AUDIT #6] The depth is now the *measured* input-side
            // reserve of the binding pool leg (`pool_depth` param, same
            // units as `quantity_sol` so the ratio is a true utilization
            // fraction). The old `best_price * 1000.0` proxy was a magic
            // number unrelated to real depth: it passed shallow pools
            // blind and could reject nothing. Unknown depth → fail safe.
            if let Some(x) = exact {
                // Bit-exact: the curve impact is already inside pnl_net.
                if !(x.pnl_net_sol >= x.min_profit_sol) {
                    return CheckResult::reject("EXACT_PNL_BELOW_MIN");
                }
            } else if self.skip_cold_start_cycles {
                // [issue #3] Cold-start fail-closed: `exact = None` means
                // the AccountStore couldn't build the bit-exact quoter
                // (typically `wanted_keys` hasn't filled yet for a pool
                // first seen this tick). Reject rather than fall back to
                // the √ proxy — the proxy is a magic number unrelated to
                // the real curve impact, and the cold-start window is
                // exactly when detection f64 reserves are most stale.
                return CheckResult::reject("COLD_START_NO_EXACT_QUOTE");
            }
            if (exact.is_none() || self.legacy_sqrt_slippage_gate)
                && notional_usd > 0.0
                && quantity_sol > 0.0
            {
                if pool_depth <= 0.0 {
                    return CheckResult::reject("UNKNOWN_POOL_DEPTH");
                }
                let amm_slip =
                    self.impact_k * (quantity_sol / pool_depth).sqrt() * 10_000.0;
                est_slip = amm_slip;
                if amm_slip > self.max_slippage_bps {
                    return CheckResult::reject("AMM_SLIPPAGE_TOO_HIGH");
                }
            }
        } else if !levels.is_empty() {
            // Check 7: Stale book
            if book_age_ms > self.max_book_age_ms {
                return CheckResult::reject("STALE_BOOK");
            }

            // VWAP computation
            let (vwap, filled, total_depth, _consumed) = compute_vwap(notional_usd, levels);

            // Check 8: Thin wall
            if total_depth < self.min_wall_usd {
                return CheckResult::reject("THIN_WALL");
            }
            if filled < notional_usd * 0.95 {
                return CheckResult::reject("THIN_WALL");
            }

            // Check 9: Excessive slippage
            let slip_bps = if best_price > 0.0 && vwap > 0.0 {
                ((vwap - best_price).abs() / best_price) * 10_000.0
            } else {
                0.0
            };

            let depth = total_depth.max(1.0);
            let impact = self.impact_k * (notional_usd / depth).sqrt() * 10_000.0;
            est_slip = (slip_bps + impact).max(slip_bps);
            vwap_price = vwap;

            if est_slip > self.max_slippage_bps {
                return CheckResult::reject("EXCESSIVE_SLIPPAGE");
            }
        }

        CheckResult::pass(est_slip, vwap_price)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn default_checker() -> PreTradeChecker {
        PreTradeChecker::default()
    }

    fn good_levels() -> Vec<(f64, f64)> {
        vec![(100.0, 100.0), (101.0, 100.0), (102.0, 100.0)] // 30K depth
    }

    #[test]
    fn test_check1_fat_finger_qty() {
        let c = default_checker();
        let r = c.check(999.0, 100.0, 0.0, 0.0, 100.0, 100.0, Some(&good_levels()), 0, 0.0);
        assert!(!r.passed);
        assert_eq!(r.reject_code, "FAT_FINGER_QTY");
    }

    #[test]
    fn test_check2_fat_finger_notional() {
        let c = default_checker();
        let r = c.check(1.0, 999_999.0, 0.0, 0.0, 100.0, 100.0, Some(&good_levels()), 0, 0.0);
        assert!(!r.passed);
        assert_eq!(r.reject_code, "FAT_FINGER_NOTIONAL");
    }

    #[test]
    fn test_check3_exposure_instrument() {
        let c = default_checker();
        let r = c.check(30.0, 100.0, 30.0, 0.0, 100.0, 100.0, Some(&good_levels()), 0, 0.0);
        assert!(!r.passed);
        assert_eq!(r.reject_code, "EXPOSURE_INSTRUMENT");
    }

    #[test]
    fn test_check4_exposure_portfolio() {
        let c = default_checker();
        let r = c.check(1.0, 40_000.0, 0.0, 70_000.0, 100.0, 100.0, Some(&good_levels()), 0, 0.0);
        assert!(!r.passed);
        assert_eq!(r.reject_code, "EXPOSURE_PORTFOLIO");
    }

    /// [JX/M5 PROD 2026-04-27 PHASE G — G2] flashloan_mode skips
    /// EXPOSURE_INSTRUMENT (Check 3). The same input that rejects in
    /// spot mode must pass in flashloan mode because the borrowed
    /// quantity is repaid atomically.
    #[test]
    fn test_g2_flashloan_skips_exposure_instrument() {
        let c = PreTradeChecker {
            flashloan_mode: true,
            ..Default::default()
        };
        // qty=30 + position=30 = 60 > max_position_sol=50 → would reject
        // in spot mode. flashloan_mode=true must skip the check entirely.
        let r = c.check(30.0, 100.0, 30.0, 0.0, 100.0, 100.0, Some(&good_levels()), 0, 0.0);
        assert!(r.passed, "flashloan_mode should skip EXPOSURE_INSTRUMENT, got {:?}", r);
    }

    /// [JX/M5 PROD 2026-04-27 PHASE G — G2] flashloan_mode also skips
    /// EXPOSURE_PORTFOLIO (Check 4) for the same reason.
    #[test]
    fn test_g2_flashloan_skips_exposure_portfolio() {
        let c = PreTradeChecker {
            flashloan_mode: true,
            ..Default::default()
        };
        // notional=40k + portfolio=70k = 110k > max_portfolio_usd=100k → would
        // reject in spot mode. flashloan_mode=true must skip the check.
        // Use a deep book so the downstream THIN_WALL check is not the
        // failure cause (the goal is to isolate Check 4 behaviour).
        let deep_book = vec![(100.0, 1000.0), (101.0, 1000.0), (102.0, 1000.0)]; // 300k depth
        let r = c.check(1.0, 40_000.0, 0.0, 70_000.0, 100.0, 100.0, Some(&deep_book), 0, 0.0);
        assert!(r.passed, "flashloan_mode should skip EXPOSURE_PORTFOLIO, got {:?}", r);
    }

    #[test]
    fn test_check6_price_drift() {
        let c = default_checker();
        let r = c.check(1.0, 100.0, 0.0, 0.0, 100.0, 101.0, Some(&good_levels()), 0, 0.0);
        // 1% drift = 100 bps > 50 bps max
        assert!(!r.passed);
        assert_eq!(r.reject_code, "PRICE_DRIFT");
    }

    #[test]
    fn test_check7_stale_book() {
        let c = default_checker();
        let r = c.check(1.0, 100.0, 0.0, 0.0, 100.0, 100.0, Some(&good_levels()), 5000, 0.0);
        assert!(!r.passed);
        assert_eq!(r.reject_code, "STALE_BOOK");
    }

    #[test]
    fn test_check8_thin_wall() {
        let c = PreTradeChecker { min_wall_usd: 999_999.0, ..Default::default() };
        let r = c.check(1.0, 100.0, 0.0, 0.0, 100.0, 100.0, Some(&good_levels()), 0, 0.0);
        assert!(!r.passed);
        assert_eq!(r.reject_code, "THIN_WALL");
    }

    #[test]
    fn test_check9_excessive_slippage() {
        let c = PreTradeChecker { max_slippage_bps: 0.001, ..Default::default() };
        let r = c.check(1.0, 100.0, 0.0, 0.0, 100.0, 100.0, Some(&good_levels()), 0, 0.0);
        assert!(!r.passed);
        assert_eq!(r.reject_code, "EXCESSIVE_SLIPPAGE");
    }

    #[test]
    fn test_missing_book_levels() {
        let c = default_checker();
        let r = c.check(1.0, 100.0, 0.0, 0.0, 100.0, 100.0, None, 0, 0.0);
        assert!(!r.passed);
        assert_eq!(r.reject_code, "MISSING_BOOK_LEVELS");
    }

    #[test]
    fn test_all_checks_pass() {
        let c = default_checker();
        let r = c.check(1.0, 100.0, 0.0, 0.0, 100.0, 100.0, Some(&good_levels()), 100, 0.0);
        assert!(r.passed, "Should pass with good data, got: {}", r.reject_code);
        assert!(r.estimated_slippage_bps >= 0.0);
    }

    // ── AUDIT #6: AMM branch uses measured pool_depth ──

    fn amm_checker() -> PreTradeChecker {
        // Mirrors src/main.rs `amm_gate`: empty book, min_levels=0.
        // [issue #3] Tests that exercise the √ slippage proxy need
        // `skip_cold_start_cycles = false` — otherwise `exact = None`
        // short-circuits to `COLD_START_NO_EXACT_QUOTE` before the
        // depth check runs. The production default is `true`
        // (fail-closed); this helper explicitly opts back into the
        // legacy behaviour so the depth-based tests still pass.
        PreTradeChecker {
            min_levels: 0,
            min_wall_usd: 0.0,
            max_slippage_bps: 500.0,
            flashloan_mode: true,
            skip_cold_start_cycles: false,
            ..Default::default()
        }
    }

    #[test]
    fn test_amm_slippage_uses_measured_depth() {
        let c = amm_checker();
        // quantity=10 vs depth=100 → utilization 10% → slip ≈ 0.01·√0.1·10⁴ ≈ 31.6 bps < 500
        let r = c.check(10.0, 100.0, 0.0, 0.0, 1.0, 1.0, Some(&[]), 0, 100.0);
        assert!(r.passed, "10% utilisation must pass, got {}", r.reject_code);
        // quantity=95 vs depth=100 → 95% → slip ≈ 97 bps < 500 still pass
        let r = c.check(95.0, 100.0, 0.0, 0.0, 1.0, 1.0, Some(&[]), 0, 100.0);
        assert!(r.passed, "95% utilisation under 500bps cap, got {}", r.reject_code);
    }

    #[test]
    fn test_amm_slippage_rejects_overconsumption() {
        let c = PreTradeChecker {
            max_slippage_bps: 80.0, // tighter book-style cap
            ..amm_checker()
        };
        // quantity=10 vs depth=100 → 31.6 bps < 80 → pass
        let r = c.check(10.0, 100.0, 0.0, 0.0, 1.0, 1.0, Some(&[]), 0, 100.0);
        assert!(r.passed);
        // quantity=81 vs depth=100 → utilisation 81% → slip = 0.01·√0.81·10⁴ = 90 bps > 80 → reject
        let r = c.check(81.0, 100.0, 0.0, 0.0, 1.0, 1.0, Some(&[]), 0, 100.0);
        assert!(!r.passed);
        assert_eq!(r.reject_code, "AMM_SLIPPAGE_TOO_HIGH");
    }

    #[test]
    fn test_amm_unknown_depth_fails_safe() {
        let c = amm_checker();
        // pool_depth = 0 → cannot estimate slippage → fail closed, not
        // silently trust the old best_price × 1000 proxy.
        let r = c.check(10.0, 100.0, 0.0, 0.0, 1.0, 1.0, Some(&[]), 0, 0.0);
        assert!(!r.passed);
        assert_eq!(r.reject_code, "UNKNOWN_POOL_DEPTH");
    }

    #[test]
    fn exact_pnl_replaces_sqrt_proxy_unless_legacy_flag() {
        let c = amm_checker();
        // q = depth/4 → √ proxy = 0.01·0.5·1e4 = 50 bps > 10 bps → reject
        let c = PreTradeChecker { max_slippage_bps: 10.0, ..c };
        let legacy = c.check(1.0, 1.0, 0.0, 1.0, 1.0, 1.0, Some(&[]), 0, 4.0);
        assert_eq!(legacy.reject_code, "AMM_SLIPPAGE_TOO_HIGH");
        let ok = ExactPnl { pnl_net_sol: 0.002, min_profit_sol: 0.001 };
        let r = c.check_exact(1.0, 1.0, 0.0, 1.0, 1.0, 1.0, Some(&[]), 0, 4.0, Some(ok));
        assert!(r.passed, "{}", r.reject_code);
        let low = ExactPnl { pnl_net_sol: 0.0005, min_profit_sol: 0.001 };
        let r = c.check_exact(1.0, 1.0, 0.0, 1.0, 1.0, 1.0, Some(&[]), 0, 4.0, Some(low));
        assert_eq!(r.reject_code, "EXACT_PNL_BELOW_MIN");
        let c2 = PreTradeChecker { legacy_sqrt_slippage_gate: true, ..c };
        let r = c2.check_exact(1.0, 1.0, 0.0, 1.0, 1.0, 1.0, Some(&[]), 0, 4.0, Some(ok));
        assert_eq!(r.reject_code, "AMM_SLIPPAGE_TOO_HIGH");
    }

    // ── [issue #3] Cold-start fail-closed ──

    /// When `skip_cold_start_cycles = true` and `exact = None`, the gate
    /// rejects with `COLD_START_NO_EXACT_QUOTE` before the √ proxy runs.
    /// This is the production default — fail-closed on cycles whose
    /// exact quote is unavailable (AccountStore not yet warm).
    #[test]
    fn cold_start_rejects_when_skip_cold_start_cycles_is_true() {
        // Same baseline as amm_checker but with the production default
        // (skip_cold_start_cycles = true).
        let c = PreTradeChecker {
            min_levels: 0,
            min_wall_usd: 0.0,
            max_slippage_bps: 500.0,
            flashloan_mode: true,
            skip_cold_start_cycles: true,
            ..Default::default()
        };
        // A cycle that would normally pass the √ proxy (10% utilisation
        // → 31.6 bps < 500 bps) is rejected because `exact = None`.
        let r = c.check_exact(10.0, 100.0, 0.0, 0.0, 1.0, 1.0, Some(&[]), 0, 100.0, None);
        assert!(!r.passed);
        assert_eq!(r.reject_code, "COLD_START_NO_EXACT_QUOTE");
    }

    /// When `skip_cold_start_cycles = false` (legacy operator opt-in),
    /// cold-start cycles fall back to the √ proxy — back-compat.
    #[test]
    fn cold_start_falls_back_to_sqrt_proxy_when_disabled() {
        let c = amm_checker(); // skip_cold_start_cycles = false
        // 10% utilisation → 31.6 bps < 500 bps cap → passes.
        let r = c.check_exact(10.0, 100.0, 0.0, 0.0, 1.0, 1.0, Some(&[]), 0, 100.0, None);
        assert!(r.passed, "legacy mode must accept cold-start via √ proxy, got {}", r.reject_code);
    }

    /// When `exact = Some(_)` is provided (warm store), the cold-start
    /// check is bypassed entirely — the gate judges on the exact PnL.
    #[test]
    fn cold_start_check_bypassed_when_exact_quote_available() {
        let c = PreTradeChecker {
            min_levels: 0,
            min_wall_usd: 0.0,
            max_slippage_bps: 500.0,
            flashloan_mode: true,
            skip_cold_start_cycles: true,
            ..Default::default()
        };
        let ok = ExactPnl { pnl_net_sol: 0.002, min_profit_sol: 0.001 };
        let r = c.check_exact(10.0, 100.0, 0.0, 0.0, 1.0, 1.0, Some(&[]), 0, 100.0, Some(ok));
        assert!(r.passed, "warm store must bypass cold-start check, got {}", r.reject_code);
        // Even with skip_cold_start_cycles = true, an exact quote below
        // min_profit still rejects — with the correct code, not COLD_START.
        let low = ExactPnl { pnl_net_sol: 0.0005, min_profit_sol: 0.001 };
        let r = c.check_exact(10.0, 100.0, 0.0, 0.0, 1.0, 1.0, Some(&[]), 0, 100.0, Some(low));
        assert_eq!(r.reject_code, "EXACT_PNL_BELOW_MIN");
    }

    /// Production default: `skip_cold_start_cycles = true`. Operators
    /// who explicitly want the legacy √ proxy on cold-start must opt
    /// in by setting the field to `false`. This test guards against
    /// accidentally flipping the default back.
    #[test]
    fn default_skip_cold_start_cycles_is_true() {
        assert!(
            PreTradeChecker::default().skip_cold_start_cycles,
            "Production default must be fail-closed on cold-start"
        );
    }
}
