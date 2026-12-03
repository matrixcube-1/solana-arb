//! Concave optimal sizing + runner-up retry (BLOCKERS B1 / B2).
//!
//! # Why this module exists
//!
//! `solve_mip` maximises the *linear* objective `(α−β)·q − γ·z` with
//! `q ∈ [0, depth]` (see `lib.rs`, F15). A linear objective on a box is
//! always optimal at a vertex, so whenever `α > β` the MILP sets
//! `q = min(depth, remaining budget)` — the size where AMM slippage is
//! maximal. That is the "bang-bang" defect (BLOCKERS.md §B1).
//!
//! The real per-cycle PnL is **not** linear: chaining AMM swaps gives an
//! output function `out(q)` that is increasing and concave (every CP /
//! CLMM / DLMM leg has a non-increasing marginal rate, and a composition
//! of increasing concave functions is increasing concave). Hence
//!
//! ```text
//! gross(q) = out(q) − (1+β)·q          (β = flash-loan fee rate)
//! ```
//!
//! is concave with a unique maximiser `q*` where `out'(q*) = 1+β`.
//! The MILP keeps doing what it is good at (choosing *which* cycles under
//! budget / latency / max-simul constraints, on the cheap f64 model); this
//! module re-sizes each candidate on its curve **after** selection.
//!
//! * Pure constant-product chains have a closed form ([`CpChain`]): any
//!   chain of CP swaps is a Möbius map `out(x) = a·x / (1 + c·x)`.
//! * Anything else (CLMM tick traversal, future exact quotes) goes
//!   through [`argmax_unimodal`] — golden-section search, which is exact
//!   for any unimodal function, including piecewise-smooth concave curves
//!   with kinks at tick / bin boundaries.
//!
//! The runner-up retry ([`try_in_order`], [`rank_attempts`]) fixes B2:
//! a gate rejection on the top candidate moves on to the next candidate
//! of the same tick instead of dropping the whole tick.

/// Default cap on how many candidates one tick may walk through the
/// gate stack (B2 retry budget). Gates are µs-scale; 16 bounds the
/// per-tick cost while covering the head of the observed 5–64
/// candidates per tick.
pub const DEFAULT_MAX_ATTEMPTS_PER_TICK: usize = 16;

/// How a size was obtained — surfaced in logs / replay rows so a run can
/// be audited (closed form vs numeric search vs infeasible).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SizingMethod {
    /// Analytic optimum of a pure constant-product chain.
    ClosedFormCp,
    /// Golden-section search on a unimodal (concave) PnL curve.
    GoldenSection,
    /// Golden-section on **integer** base units over the bit-exact
    /// on-chain quotes (`arb-quote-exact`): `q*`, `out(q*)` and `gross`
    /// are what the programs would produce on the current state.
    ExactInteger,
    /// No positive-gross size exists in `(0, q_max]`.
    NoProfitableSize,
}

/// Output of a sizing call. `gross` is `out(q) − (1+β)·q` (before fixed
/// costs and tip); `out` is the chained output at `q`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sized {
    pub q: f64,
    pub q_raw: Option<u64>,
    pub out: f64,
    pub gross: f64,
    pub evals: u32,
    pub method: SizingMethod,
}

// ═══════════════════════════════════════════════════════
// Closed form: constant-product chains
// ═══════════════════════════════════════════════════════

/// A chain of constant-product swaps in Möbius form
/// `out(x) = a·x / (1 + c·x)`.
///
/// One CP leg with reserves `(R_in, R_out)` and fee `f` (γ = 1−f):
/// `out = γ·x·R_out / (R_in + γ·x)` ⇒ `a = γ·R_out/R_in`, `c = γ/R_in`.
///
/// Composition (`self` then `next`): `a = a₁·a₂`, `c = c₁ + c₂·a₁`.
/// `a` is the marginal rate at zero size (the "spot" cycle rate the
/// graph sees); `c` encodes how fast slippage eats it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CpChain {
    pub a: f64,
    pub c: f64,
}

impl CpChain {
    /// Identity map (empty chain).
    pub fn identity() -> Self {
        Self { a: 1.0, c: 0.0 }
    }

    /// One CP leg. `None` on non-positive reserves or a fee outside [0,1).
    pub fn leg(reserve_in: f64, reserve_out: f64, fee_rate: f64) -> Option<Self> {
        if !(reserve_in > 0.0 && reserve_out > 0.0) || !(0.0..1.0).contains(&fee_rate) {
            return None;
        }
        let g = 1.0 - fee_rate;
        Some(Self { a: g * reserve_out / reserve_in, c: g / reserve_in })
    }

    /// `self` followed by `next`.
    pub fn then(self, next: CpChain) -> CpChain {
        CpChain { a: self.a * next.a, c: self.c + next.c * self.a }
    }

    /// Chained output for input `x`.
    pub fn out(&self, x: f64) -> f64 {
        if x <= 0.0 {
            return 0.0;
        }
        self.a * x / (1.0 + self.c * x)
    }

    /// Unconstrained maximiser of `out(q) − (1+β)·q`:
    /// `out'(q) = a/(1+cq)² = 1+β` ⇒ `q* = (√(a/(1+β)) − 1)/c`.
    /// Returns 0 when the zero-size marginal rate does not beat `1+β`.
    pub fn unconstrained_optimum(&self, linear_cost_rate: f64) -> f64 {
        let k = 1.0 + linear_cost_rate;
        if self.c <= 0.0 || self.a <= k {
            return 0.0;
        }
        ((self.a / k).sqrt() - 1.0) / self.c
    }

    /// Optimal size clamped to `[0, q_max]` (concavity ⇒ clamping the
    /// unconstrained optimum is the constrained optimum).
    pub fn size(&self, linear_cost_rate: f64, q_max: f64) -> Sized {
        let q = self.unconstrained_optimum(linear_cost_rate).min(q_max.max(0.0));
        let out = self.out(q);
        let gross = out - (1.0 + linear_cost_rate) * q;
        if q <= 0.0 || !(gross > 0.0) {
            return Sized { q: 0.0, q_raw: None, out: 0.0, gross: 0.0, evals: 1, method: SizingMethod::NoProfitableSize };
        }
        Sized { q, q_raw: None, out, gross, evals: 1, method: SizingMethod::ClosedFormCp }
    }
}

// ═══════════════════════════════════════════════════════
// Numeric: golden-section on a unimodal curve
// ═══════════════════════════════════════════════════════

const INV_PHI: f64 = 0.618_033_988_749_894_9; // 1/φ

/// Maximise a unimodal `f` on `[lo, hi]` by golden-section search.
///
/// `f` returns `None` where the quote is unavailable (e.g. size beyond
/// the liquidity the quote can see); `None` is treated as `−∞`, which
/// keeps the function unimodal as long as the unavailable region is a
/// suffix of the interval (true for "ran out of ticks/bins").
///
/// The endpoints are evaluated too, so monotone curves (optimum at a
/// bound) are handled. Stops when the bracket is below
/// `abs_tol + rel_tol·hi` or after `max_evals` evaluations.
/// Returns `(x*, f(x*), evals)`, or `None` if `f` is never finite.
pub fn argmax_unimodal<F: FnMut(f64) -> Option<f64>>(
    mut f: F,
    lo: f64,
    hi: f64,
    abs_tol: f64,
    rel_tol: f64,
    max_evals: u32,
) -> Option<(f64, f64, u32)> {
    if !(hi >= lo) || !lo.is_finite() || !hi.is_finite() {
        return None;
    }
    let mut evals = 0u32;
    let mut eval = |x: f64, evals: &mut u32| -> f64 {
        *evals += 1;
        match f(x) {
            Some(v) if v.is_finite() => v,
            _ => f64::NEG_INFINITY,
        }
    };
    let f_lo = eval(lo, &mut evals);
    let f_hi = eval(hi, &mut evals);
    let mut best = if f_hi > f_lo { (hi, f_hi) } else { (lo, f_lo) };

    let tol = abs_tol.max(0.0) + rel_tol.max(0.0) * hi.abs();
    let (mut a, mut b) = (lo, hi);
    let mut x1 = b - INV_PHI * (b - a);
    let mut x2 = a + INV_PHI * (b - a);
    let mut f1 = eval(x1, &mut evals);
    let mut f2 = eval(x2, &mut evals);
    while (b - a) > tol && evals < max_evals {
        if f1 >= f2 {
            b = x2;
            x2 = x1;
            f2 = f1;
            x1 = b - INV_PHI * (b - a);
            f1 = eval(x1, &mut evals);
        } else {
            a = x1;
            x1 = x2;
            f1 = f2;
            x2 = a + INV_PHI * (b - a);
            f2 = eval(x2, &mut evals);
        }
    }
    for (x, v) in [(x1, f1), (x2, f2)] {
        if v > best.1 {
            best = (x, v);
        }
    }
    if best.1.is_finite() {
        Some((best.0, best.1, evals))
    } else {
        None
    }
}

/// Size a cycle on an arbitrary chained-output curve `out(q)`.
///
/// Maximises `gross(q) = out(q) − (1+β)·q` on `[0, q_max]`. `out` must
/// be increasing and concave in `q` (true for any chain of AMM legs);
/// it may return `None` where the quote is unavailable.
pub fn size_on_curve<F: FnMut(f64) -> Option<f64>>(
    mut out: F,
    linear_cost_rate: f64,
    q_max: f64,
) -> Sized {
    let none = |evals| Sized { q: 0.0, q_raw: None, out: 0.0, gross: 0.0, evals, method: SizingMethod::NoProfitableSize };
    if !(q_max > 0.0) || !q_max.is_finite() {
        return none(0);
    }
    let k = 1.0 + linear_cost_rate;
    // 1e-9 relative ≈ 1 lamport on a 1 SOL bracket; 200 evals is a
    // hard ceiling (golden section needs ~45 for 1e-9).
    let res = argmax_unimodal(|q| out(q).map(|o| o - k * q), 0.0, q_max, 1e-12, 1e-9, 200);
    match res {
        Some((q, g, evals)) if q > 0.0 && g > 0.0 => {
            let o = out(q).unwrap_or(0.0);
            Sized { q, q_raw: None, out: o, gross: g, evals: evals + 1, method: SizingMethod::GoldenSection }
        }
        Some((_, _, evals)) => none(evals),
        None => none(0),
    }
}

/// Integer golden-section: maximise a unimodal `f` on `[lo, hi]` (base
/// units). `None` = −∞ (unavailable prefix/suffix, e.g. tiny input rounding
/// to zero on a 6-decimal leg or large input walking past the 3 tick/bin
/// arrays we hold).
///
/// Three-stage exact domain + plateau-safe search:
/// 1. **Feasible domain bracketing**: when `f(lo)` and/or `f(hi)` is `None`,
///    exponential probing + binary search locates `[lo_feas, hi_feas]` to the
///    single base unit in `O(log(hi - lo))` evaluations (`<= 37` at 100 SOL)
///    instead of burning golden-section steps across a wide `None` suffix.
/// 2. **Plateau-aware golden section**: when `f(x1) == f(x2)` on a discrete
///    floor-rounded plateau, inspects the midpoint and endpoint heights
///    `(f(a), f(b))` so ties never discard the half of a plateau containing
///    a narrow peak.
/// 3. **Exhaustive terminal scan**: scans the final `<= SCAN + 1` points so
///    `±1`-lamport floor/ceil sawtooth ripples cannot strand the optimizer.
///
/// Returns `(x*, f(x*), evals)`.
pub fn argmax_unimodal_int<F: FnMut(u64) -> Option<i128>>(
    mut f: F,
    lo: u64,
    hi: u64,
    max_evals: u32,
) -> Option<(u64, i128, u32)> {
    if hi < lo || max_evals == 0 {
        return None;
    }
    let mut evals = 0u32;
    let mut eval = |x: u64, evals: &mut u32| -> Option<i128> {
        *evals += 1;
        f(x)
    };
    let mut best: Option<(u64, i128)> = None;
    let note = |x: u64, v: Option<i128>, best: &mut Option<(u64, i128)>| {
        if let Some(v) = v {
            if best.map_or(true, |(_, b)| v > b) {
                *best = Some((x, v));
            }
        }
    };

    let (mut a, mut b) = (lo, hi);
    let mut fa = eval(a, &mut evals);
    note(a, fa, &mut best);
    if a == b {
        return best.map(|(x, v)| (x, v, evals));
    }
    let mut fb = if evals < max_evals {
        let v = eval(b, &mut evals);
        note(b, v, &mut best);
        v
    } else {
        None
    };

    // Stage 1a: If `fa` is `None`, locate `lo_feas` (smallest feasible input).
    let mut right_none_bound: Option<u64> = fb.is_none().then_some(b);
    if fa.is_none() {
        if fb.is_some() {
            let (mut bad, mut ok, mut fok) = (a, b, fb);
            while ok - bad > 1 && evals < max_evals {
                let mid = bad + (ok - bad) / 2;
                let fm = eval(mid, &mut evals);
                note(mid, fm, &mut best);
                if fm.is_some() {
                    ok = mid;
                    fok = fm;
                } else {
                    bad = mid;
                }
            }
            a = ok;
            fa = fok;
        } else {
            // Both endpoints `None`: probe geometric steps (~1.5x) from `lo` so even a
            // narrow interior feasible window `[lo_feas, hi_feas]` is hit reliably.
            let mut prev_bad = a;
            let mut step = 1u64;
            let mut anchor: Option<(u64, Option<i128>)> = None;
            while evals < max_evals {
                let probe = a.saturating_add(step);
                if probe >= b {
                    break;
                }
                let fp = eval(probe, &mut evals);
                note(probe, fp, &mut best);
                if fp.is_some() {
                    anchor = Some((probe, fp));
                    break;
                }
                prev_bad = probe;
                let next = step.saturating_add((step >> 1).max(1));
                if next <= step {
                    break;
                }
                step = next;
            }
            let Some((mut ok, mut fok)) = anchor else {
                return best.map(|(x, v)| (x, v, evals));
            };
            let mut bad = prev_bad;
            while ok - bad > 1 && evals < max_evals {
                let mid = bad + (ok - bad) / 2;
                let fm = eval(mid, &mut evals);
                note(mid, fm, &mut best);
                if fm.is_some() {
                    ok = mid;
                    fok = fm;
                } else {
                    bad = mid;
                }
            }
            a = ok;
            fa = fok;
            right_none_bound = Some(b);
        }
    }

    // Stage 1b: `fa` is `Some`. If `fb` is `None` (wide `InsufficientLiquidity`
    // suffix), bisect `(a, bad_hi)` to pinpoint the exact feasible `hi_feas`.
    if fb.is_none() {
        let mut ok = a;
        let mut fok = fa;
        let mut bad = right_none_bound.unwrap_or(b);
        while bad - ok > 1 && evals < max_evals {
            let mid = ok + (bad - ok) / 2;
            let fm = eval(mid, &mut evals);
            note(mid, fm, &mut best);
            if fm.is_some() {
                ok = mid;
                fok = fm;
            } else {
                bad = mid;
            }
        }
        b = ok;
        fb = fok;
    }

    // Stage 2: Golden-section on feasible `[a, b]` with discrete plateau handling.
    const SCAN: u64 = 24;
    let golden = |a: u64, b: u64| -> (u64, u64) {
        let w = ((b - a) as f64 * INV_PHI).round() as u64;
        let w = w.clamp(1, b - a);
        let x2 = a + w;
        let x1 = b - w;
        (x1.min(x2), x1.max(x2))
    };
    if b - a > SCAN && evals < max_evals {
        let (mut x1, mut x2) = golden(a, b);
        let mut f1 = eval(x1, &mut evals);
        note(x1, f1, &mut best);
        let mut f2 = if x2 == x1 {
            f1
        } else if evals < max_evals {
            let v = eval(x2, &mut evals);
            note(x2, v, &mut best);
            v
        } else {
            None
        };

        while b - a > SCAN && evals < max_evals {
            let mut reused = true;
            match (f1, f2) {
                (Some(v1), Some(v2)) if v1 > v2 => {
                    b = x2;
                    fb = f2;
                }
                (Some(v1), Some(v2)) if v1 < v2 => {
                    a = x1;
                    fa = f1;
                }
                (Some(v), Some(_)) => {
                    // `f1 == f2 == Some(v)` — discrete plateau across `[x1, x2]`.
                    reused = false;
                    let mid = x1 + (x2 - x1) / 2;
                    let fmid = if mid > x1 && mid < x2 && evals < max_evals {
                        let m = eval(mid, &mut evals);
                        note(mid, m, &mut best);
                        m
                    } else {
                        Some(v)
                    };
                    if matches!(fmid, Some(mv) if mv > v) {
                        // Strictly higher level inside `(x1, x2)` -> bracket `[x1, x2]`.
                        a = x1;
                        fa = f1;
                        b = x2;
                        fb = f2;
                    } else if matches!(fa, Some(va) if va > v) {
                        b = x1;
                        fb = f1;
                    } else if matches!(fb, Some(vb) if vb > v) {
                        a = x2;
                        fa = f2;
                    } else if fa < Some(v) && fb >= Some(v) {
                        a = x1;
                        fa = f1;
                    } else if fb < Some(v) && fa >= Some(v) {
                        b = x2;
                        fb = f2;
                    } else {
                        // Both endpoints `<= v`: probe outer midpoints to tighten
                        // unimodal lower tails or center symmetrically on the plateau.
                        let m1 = a + (x1 - a) / 2;
                        let m2 = x2 + (b - x2) / 2;
                        let fm1 = if m1 > a && m1 < x1 && evals < max_evals {
                            let m = eval(m1, &mut evals);
                            note(m1, m, &mut best);
                            m
                        } else {
                            fa
                        };
                        let fm2 = if m2 > x2 && m2 < b && evals < max_evals {
                            let m = eval(m2, &mut evals);
                            note(m2, m, &mut best);
                            m
                        } else {
                            fb
                        };
                        if matches!(fm1, Some(mv) if mv > v) {
                            b = x1;
                            fb = f1;
                        } else if matches!(fm2, Some(mv) if mv > v) {
                            a = x2;
                            fa = f2;
                        } else {
                            let left_below = fm1 < Some(v);
                            let right_below = fm2 < Some(v);
                            if left_below && right_below {
                                a = m1;
                                fa = fm1;
                                b = m2;
                                fb = fm2;
                            } else if left_below {
                                a = m1;
                                fa = fm1;
                            } else if right_below {
                                b = m2;
                                fb = fm2;
                            } else if m2 > m1 {
                                a = m1;
                                fa = fm1;
                                b = m2;
                                fb = fm2;
                            } else {
                                b = x2;
                                fb = f2;
                            }
                        }
                    }
                }
                (Some(_), None) | (None, None) => {
                    b = x2;
                    fb = f2;
                }
                (None, Some(_)) => {
                    a = x1;
                    fa = f1;
                }
            }

            if b - a <= SCAN || evals >= max_evals {
                break;
            }
            let (n1, n2) = golden(a, b);
            if reused {
                let (old_x1, old_f1, old_x2, old_f2) = (x1, f1, x2, f2);
                f1 = if n1 == old_x1 {
                    old_f1
                } else if n1 == old_x2 {
                    old_f2
                } else {
                    let v = eval(n1, &mut evals);
                    note(n1, v, &mut best);
                    v
                };
                f2 = if n2 == n1 {
                    f1
                } else if n2 == old_x2 {
                    old_f2
                } else if n2 == old_x1 {
                    old_f1
                } else if evals < max_evals {
                    let v = eval(n2, &mut evals);
                    note(n2, v, &mut best);
                    v
                } else {
                    None
                };
            } else {
                f1 = eval(n1, &mut evals);
                note(n1, f1, &mut best);
                f2 = if n2 == n1 {
                    f1
                } else if evals < max_evals {
                    let v = eval(n2, &mut evals);
                    note(n2, v, &mut best);
                    v
                } else {
                    None
                };
            }
            x1 = n1;
            x2 = n2;
        }
    }

    // Stage 3: Exhaustive terminal scan on `a..=b`.
    for x in a..=b {
        if evals >= max_evals.saturating_add(SCAN as u32 + 1) {
            break;
        }
        let v = eval(x, &mut evals);
        note(x, v, &mut best);
    }
    best.map(|(x, v)| (x, v, evals))
}

/// [`SYN-M08`] Exact `u128` ceiling repayment `q + ceil(q * linear_cost_rate)`
/// without IEEE-754 `1.0_f64 + rate` mantissa inflation (which previously
/// overcharged 1 SOL @ 0.1 bps by 1 lamport: `1_000_010_001` vs `1_000_010_000`)
/// or `u64 -> f64` precision loss above `2^53`.
#[inline]
pub fn repay_ceil_u128(q: u64, linear_cost_rate: f64) -> i128 {
    const FEE_SCALE: u128 = 1_000_000_000_000; // 1e12 => 1e-8 bps resolution
    if !(linear_cost_rate > 0.0) || !linear_cost_rate.is_finite() {
        return q as i128;
    }
    let fee_num = (linear_cost_rate * (FEE_SCALE as f64)).round() as u128;
    let fee = (q as u128).saturating_mul(fee_num).div_ceil(FEE_SCALE);
    (q as u128).saturating_add(fee) as i128
}

/// Size a cycle on an **integer** chained output `out(q)` (base units of
/// the cycle mint, e.g. lamports): maximise `out(q) − ⌈(1+β)·q⌉` on
/// `[1, q_max]`. `scale` converts base units to the f64 unit of
/// [`Sized`] (e.g. 1e9 for SOL).
pub fn size_on_int_curve<F: FnMut(u64) -> Option<u64>>(
    out: F,
    linear_cost_rate: f64,
    q_max: u64,
    scale: f64,
) -> Sized {
    size_on_int_curve_range(out, linear_cost_rate, 1, q_max, scale)
}

/// Like [`size_on_int_curve`], searching an explicit feasible base-unit
/// interval `[q_min, q_max]`.
pub fn size_on_int_curve_range<F: FnMut(u64) -> Option<u64>>(
    mut out: F,
    linear_cost_rate: f64,
    q_min: u64,
    q_max: u64,
    scale: f64,
) -> Sized {
    let none = |evals| Sized { q: 0.0, q_raw: None, out: 0.0, gross: 0.0, evals, method: SizingMethod::NoProfitableSize };
    let lo = q_min.max(1);
    if q_max < lo || !(scale > 0.0) {
        return none(0);
    }
    let cost = |q: u64| -> i128 { repay_ceil_u128(q, linear_cost_rate) };
    let res = argmax_unimodal_int(|q| out(q).map(|o| o as i128 - cost(q)), lo, q_max, 256);
    match res {
        Some((q, g, evals)) if g > 0 => {
            let o = out(q).unwrap_or(0);
            Sized {
                q: q as f64 / scale,
                q_raw: Some(q),
                out: o as f64 / scale,
                gross: g as f64 / scale,
                evals: evals + 1,
                method: SizingMethod::ExactInteger,
            }
        }
        Some((_, _, evals)) => none(evals),
        None => none(0),
    }
}

/// Net PnL after non-flash TX fee (`base_fee`, including priority fee) and
/// the dynamic relay tip (`tip = max(share · gross, tip_floor)`), matching
/// `arb_network::calculate_dynamic_tip(pnl_gross_sol.max(0.0), ...)` and
/// `hot_loop.rs` (`real_net_sol = pnl_gross_sol - tip_sol - tx_fee_sol`).
///
/// Monotone increasing in `gross` (`share` clamped to `[0, 0.95]`), so
/// maximising `gross` on `[1, q_max]` also maximises `net_after_costs`.
pub fn net_after_costs(gross: f64, base_fee: f64, tip_floor: f64, tip_share: f64) -> f64 {
    let share = tip_share.clamp(0.0, 0.95);
    let tip = (share * gross.max(0.0)).max(tip_floor.max(0.0));
    gross - base_fee - tip
}

// ═══════════════════════════════════════════════════════
// B2: runner-up retry
// ═══════════════════════════════════════════════════════

/// Order candidates for the per-tick gate walk: drop non-positive
/// PnL, sort by PnL descending (stable — ties keep input order, so the
/// MILP's own choice wins a tie), cap at `max_attempts`.
pub fn rank_attempts<T, P: Fn(&T) -> f64>(mut cands: Vec<T>, pnl: P, max_attempts: usize) -> Vec<T> {
    cands.retain(|c| pnl(c) > 0.0 && pnl(c).is_finite());
    cands.sort_by(|a, b| pnl(b).partial_cmp(&pnl(a)).unwrap_or(std::cmp::Ordering::Equal));
    cands.truncate(max_attempts);
    cands
}

/// Result of a retry walk.
#[derive(Debug, Clone, PartialEq)]
pub struct RetryOutcome<R> {
    /// Index (in the attempt list) and payload of the first accepted
    /// candidate, if any.
    pub accepted: Option<(usize, R)>,
    /// Reject codes of the candidates tried before acceptance / budget.
    pub rejections: Vec<&'static str>,
    pub attempts: usize,
}

/// Walk `cands` in order, calling `attempt` until one is accepted
/// (`Ok`) or `max_attempts` candidates were tried. This is the B2 fix:
/// a rejected argmax no longer ends the tick.
pub fn try_in_order<T, R, F: FnMut(&T) -> Result<R, &'static str>>(
    cands: &[T],
    max_attempts: usize,
    mut attempt: F,
) -> RetryOutcome<R> {
    let mut rejections = Vec::new();
    for (i, c) in cands.iter().take(max_attempts).enumerate() {
        match attempt(c) {
            Ok(r) => return RetryOutcome { accepted: Some((i, r)), rejections, attempts: i + 1 },
            Err(code) => rejections.push(code),
        }
    }
    let attempts = rejections.len();
    RetryOutcome { accepted: None, rejections, attempts }
}

// ═══════════════════════════════════════════════════════
// Tests
// ═══════════════════════════════════════════════════════

#[cfg(test)]
mod tests {
    use super::*;

    fn cp_out(x: f64, rin: f64, rout: f64, fee: f64) -> f64 {
        let e = x * (1.0 - fee);
        rout * e / (rin + e)
    }

    /// Two pools, same pair, 1% price dislocation, 25 bps fee each —
    /// the textbook two-pool arb.
    fn two_pool() -> (CpChain, impl Fn(f64) -> f64) {
        // Pool A: SOL→X at 100 X/SOL, 1 000 SOL deep.
        // Pool B: X→SOL at 1/99 SOL/X (X is 1% richer there), 990 SOL deep.
        let (ra_in, ra_out) = (1_000.0, 100_000.0);
        let (rb_in, rb_out) = (99_000.0, 1_000.0);
        let fee = 0.0025;
        let chain = CpChain::leg(ra_in, ra_out, fee)
            .unwrap()
            .then(CpChain::leg(rb_in, rb_out, fee).unwrap());
        let f = move |x: f64| cp_out(cp_out(x, ra_in, ra_out, fee), rb_in, rb_out, fee);
        (chain, f)
    }

    #[test]
    fn mobius_composition_matches_direct_chain() {
        let (chain, f) = two_pool();
        for &x in &[0.001, 0.5, 1.0, 3.0, 10.0, 250.0] {
            let a = chain.out(x);
            let b = f(x);
            assert!((a - b).abs() <= 1e-9 * b.max(1.0), "x={x}: mobius {a} vs direct {b}");
        }
    }

    #[test]
    fn closed_form_optimum_is_interior_not_depth() {
        // B1 regression: the linear MILP would take q = depth (~990 SOL).
        let (chain, _) = two_pool();
        let s = chain.size(0.0, 990.0);
        assert_eq!(s.method, SizingMethod::ClosedFormCp);
        assert!(s.q > 0.0 && s.q < 10.0, "q* should be a few SOL, got {}", s.q);
        assert!(s.gross > 0.0);
        // At q = depth the same cycle is a large loss — what the MILP proposed.
        let at_depth = chain.out(990.0) - 990.0;
        assert!(at_depth < -100.0, "full-depth trade must lose heavily, got {at_depth}");
    }

    #[test]
    fn closed_form_matches_brute_force_grid() {
        let (chain, f) = two_pool();
        let beta = 0.0009; // Kamino 9 bps
        let s = chain.size(beta, 50.0);
        let mut best = (0.0, f64::NEG_INFINITY);
        let n = 200_000;
        for i in 0..=n {
            let q = 50.0 * i as f64 / n as f64;
            let g = f(q) - (1.0 + beta) * q;
            if g > best.1 {
                best = (q, g);
            }
        }
        assert!((s.q - best.0).abs() < 1e-3, "closed {} vs grid {}", s.q, best.0);
        assert!(s.gross >= best.1 - 1e-12, "closed gross {} < grid {}", s.gross, best.1);
    }

    #[test]
    fn golden_section_matches_closed_form() {
        let (chain, f) = two_pool();
        let cf = chain.size(0.0009, 990.0);
        let gs = size_on_curve(|q| Some(f(q)), 0.0009, 990.0);
        assert_eq!(gs.method, SizingMethod::GoldenSection);
        assert!((cf.q - gs.q).abs() < 1e-5 * cf.q.max(1.0), "cf {} gs {}", cf.q, gs.q);
        assert!((cf.gross - gs.gross).abs() < 1e-9);
        assert!(gs.evals < 120, "golden section used {} evals", gs.evals);
    }

    #[test]
    fn golden_section_on_piecewise_concave_with_kinks() {
        // Piecewise-linear concave output (tick/bin-like: price steps
        // worse at each boundary). Segments [0,2]@1.004, [2,3]@1.001,
        // [3,5]@0.999 … → marginal rate drops below 1 at q=3: the
        // optimum sits exactly on that kink.
        let segs = [(2.0, 1.004), (3.0, 1.001), (5.0, 0.999), (f64::INFINITY, 0.99)];
        let out = |q: f64| {
            let (mut rem, mut acc, mut prev) = (q, 0.0, 0.0);
            for &(end, rate) in &segs {
                let w = (end - prev).min(rem);
                acc += w * rate;
                rem -= w;
                prev = end;
                if rem <= 0.0 {
                    break;
                }
            }
            Some(acc)
        };
        let s = size_on_curve(out, 0.0, 20.0);
        assert!((s.q - 3.0).abs() < 1e-6, "optimum at the 3.0 kink, got {}", s.q);
        assert!((s.gross - (2.0 * 0.004 + 1.0 * 0.001)).abs() < 1e-8, "gross {}", s.gross);
    }

    #[test]
    fn unavailable_quote_suffix_is_handled() {
        // Quote coverage ends at q=4 (missing tick arrays): None beyond.
        let (_, f) = two_pool();
        let s = size_on_curve(|q| if q <= 4.0 { Some(f(q)) } else { None }, 0.0, 990.0);
        assert!(s.q > 0.0 && s.q <= 4.0);
    }

    #[test]
    fn budget_cap_binds_when_optimum_exceeds_it() {
        let (chain, _) = two_pool();
        let free = chain.size(0.0, 1e9).q;
        let capped = chain.size(0.0, free / 2.0);
        assert!((capped.q - free / 2.0).abs() < 1e-12);
        assert!(capped.gross > 0.0);
    }

    #[test]
    fn no_edge_no_size() {
        // Same price both pools: the fees make every size a loss.
        let chain = CpChain::leg(1_000.0, 100_000.0, 0.0025)
            .unwrap()
            .then(CpChain::leg(100_000.0, 1_000.0, 0.0025).unwrap());
        assert_eq!(chain.size(0.0, 100.0).method, SizingMethod::NoProfitableSize);
        let f = |q: f64| Some(chain.out(q));
        assert_eq!(size_on_curve(f, 0.0, 100.0).method, SizingMethod::NoProfitableSize);
    }

    #[test]
    fn three_leg_triangle_closed_form_vs_grid() {
        let legs = [(500.0, 75_000.0, 0.003), (80_000.0, 2_000_000.0, 0.0025), (1_950_000.0, 530.0, 0.0001)];
        let chain = legs.iter().fold(CpChain::identity(), |acc, &(i, o, f)| acc.then(CpChain::leg(i, o, f).unwrap()));
        let f = |x: f64| legs.iter().fold(x, |a, &(i, o, fe)| cp_out(a, i, o, fe));
        let s = chain.size(0.0, 500.0);
        let mut best = (0.0, f64::NEG_INFINITY);
        for i in 0..=100_000 {
            let q = 50.0 * i as f64 / 100_000.0;
            let g = f(q) - q;
            if g > best.1 {
                best = (q, g);
            }
        }
        assert_eq!(s.method, SizingMethod::ClosedFormCp);
        assert!(s.q < 50.0, "grid below must bracket q*={}", s.q);
        assert!((s.q - best.0).abs() < 1e-3, "closed {} grid {}", s.q, best.0);
    }

    #[test]
    fn net_after_costs_matches_tip_formula() {
        // Share binds on GROSS PnL: tip = 0.5803 * 1.0 = 0.5803,
        // net = 1.0 - 0.000005 - 0.5803 = 0.419695 (matches live calculate_dynamic_tip(gross)).
        let net = net_after_costs(1.0, 0.000005, 0.001, 0.5803);
        assert!((net - (1.0 - 0.000005 - 0.5803)).abs() < 1e-12, "got {net}");
        // Floor binds: gross=0.001005, share*gross=0.0005025 < floor 0.0008 → net = 0.0002.
        assert!((net_after_costs(0.001005, 0.000005, 0.0008, 0.5) - 0.0002).abs() < 1e-12);
    }

    #[test]
    fn rank_attempts_sorts_and_filters() {
        let c = vec![(0, 0.1), (1, -0.2), (2, 0.5), (3, 0.0), (4, 0.3)];
        let r = rank_attempts(c, |x| x.1, 10);
        assert_eq!(r.iter().map(|x| x.0).collect::<Vec<_>>(), vec![2, 4, 0]);
        let c = vec![(0, 0.1), (2, 0.5), (4, 0.3)];
        assert_eq!(rank_attempts(c, |x| x.1, 2).len(), 2);
    }

    #[test]
    fn retry_picks_second_when_first_rejected() {
        // B2 regression: argmax rejected → runner-up must be tried.
        let cands = vec!["best", "second", "third"];
        let out = try_in_order(&cands, 16, |c| match *c {
            "best" => Err("AMM_SLIPPAGE_TOO_HIGH"),
            other => Ok(other),
        });
        assert_eq!(out.accepted, Some((1, "second")));
        assert_eq!(out.rejections, vec!["AMM_SLIPPAGE_TOO_HIGH"]);
        assert_eq!(out.attempts, 2);
    }

    #[test]
    fn retry_respects_budget() {
        let cands = vec![1, 2, 3, 4, 5];
        let mut calls = 0;
        let out: RetryOutcome<()> = try_in_order(&cands, 3, |_| {
            calls += 1;
            Err("NOGO")
        });
        assert_eq!(calls, 3);
        assert!(out.accepted.is_none());
        assert_eq!(out.attempts, 3);
    }

    #[test]
    fn integer_golden_section_matches_brute_force_on_floor_cp_chain() {
        // two floor-rounded CP legs, 25 bps ceil fee each — the kind of
        // stepped curve exact quotes produce
        let leg = |x: u64, ri: u64, ro: u64| -> Option<u64> {
            let fee = (x as u128 * 25).div_ceil(10_000) as u64;
            let xin = (x - fee) as u128;
            let o = xin * ro as u128 / (ri as u128 + xin);
            (o > 0).then_some(o as u64)
        };
        let out = |q: u64| leg(q, 1_000_000, 101_000_000).and_then(|y| leg(y, 99_000_000, 1_000_000));
        let s = size_on_int_curve(out, 0.0009, 50_000, 1.0);
        assert_eq!(s.method, SizingMethod::ExactInteger);
        let brute = (1..=50_000u64)
            .filter_map(|q| out(q).map(|o| (q, o as i128 - (q as f64 * 1.0009).ceil() as i128)))
            .max_by_key(|&(_, g)| g)
            .unwrap();
        // Floor/ceil rounding makes the staircase only *approximately*
        // unimodal (±1-unit ripples), so the search may stop one ripple
        // away from the global max: allow a couple of base units.
        let gap = brute.1 - s.gross as i128;
        assert!((0..=2).contains(&gap), "gap {gap} (search {} vs brute {})", s.gross, brute.1);
        assert!(s.evals < 120, "evals {}", s.evals);
    }

    #[test]
    fn integer_sizing_unprofitable_is_none() {
        let s = size_on_int_curve(|q| Some(q * 99 / 100), 0.0, 1_000_000, 1.0);
        assert_eq!(s.method, SizingMethod::NoProfitableSize);
    }

    #[test]
    fn repay_ceil_u128_avoids_f64_mantissa_overcharge_and_large_u64_drift() {
        // 1 SOL @ 0.1 bps (1e-5): exact fee is 10_000 lamports -> repay = 1_000_010_000
        // (whereas `(1e9_f64 * (1.0 + 1e-5)).ceil()` evaluated to `1_000_010_001`!).
        assert_eq!(repay_ceil_u128(1_000_000_000, 1e-5), 1_000_010_000);
        assert_eq!(repay_ceil_u128(1_000, 1e-5), 1_001);
        assert_eq!(repay_ceil_u128(500_000_000_000, 1e-5), 500_005_000_000);
        // Above 2^53 (~9e15): u128 ceiling remains exact to the single base unit.
        let big_q: u64 = 10_000_000_000_000_001;
        assert_eq!(repay_ceil_u128(big_q, 0.0), big_q as i128);
        assert_eq!(repay_ceil_u128(big_q, 1e-5), (big_q as i128) + 100_000_000_001);
    }

    #[test]
    fn argmax_unimodal_int_100_sol_thin_3_array_pool_with_prefix_and_wide_none_suffix() {
        // Adversarial thin 3-array pool at q_max = 100 SOL (100_000_000_000 lamports):
        // - Small inputs q < 45_000 lamports round to 0 raw units on a 6-dec leg (`None`).
        // - 3 tick/bin arrays hold liquidity only up to q_cap = 120_000_000 lamports (0.12 SOL);
        //   all q > 120_000_000 return `None` (`InsufficientLiquidity`).
        // - Inside [45_000, 120_000_000], piecewise-concave floor-rounded curve with interior optimum.
        let q_max: u64 = 100_000_000_000; // 100 SOL
        let q_min_ok: u64 = 45_000;
        let q_cap: u64 = 120_000_000; // 0.12 SOL across 3 thin arrays
        let out = |q: u64| -> Option<u64> {
            if q < q_min_ok || q > q_cap {
                return None;
            }
            // Concave CP-like output: 1.5% edge at zero size, depleting over 4 SOL virtual reserve
            let r_in: u128 = 4_000_000_000;
            let r_out: u128 = 4_060_000_000;
            let o = (q as u128 * r_out) / (r_in + q as u128);
            Some(o as u64)
        };

        let s = size_on_int_curve(out, 1e-5, q_max, 1e9);
        assert_eq!(s.method, SizingMethod::ExactInteger);
        let q_star = (s.q * 1e9).round() as u64;
        assert!(
            (q_min_ok..=q_cap).contains(&q_star),
            "q*={q_star} must lie inside feasible 3-array window [{q_min_ok}, {q_cap}]"
        );
        // Closed-form continuous peak of (q * R_out)/(R_in + q) - (1 + 1e-5)*q is ~29.88M lamports:
        let g_at = |q: u64| -> i128 { out(q).unwrap() as i128 - repay_ceil_u128(q, 1e-5) };
        let g_star = g_at(q_star);
        assert!(g_star > 200_000, "expected >0.0002 SOL gross profit, got {g_star} lamports");
        for neighbor in [q_star.saturating_sub(100), q_star.saturating_sub(1), (q_star + 1).min(q_cap), (q_star + 100).min(q_cap), q_cap] {
            assert!(
                g_star >= g_at(neighbor) - 1,
                "q*={q_star} (g={g_star}) beaten by neighbor {neighbor} (g={})",
                g_at(neighbor)
            );
        }
        assert!(s.evals <= 260, "expected bounded eval count, got {}", s.evals);
    }

    #[test]
    fn argmax_unimodal_int_handles_discrete_plateaus_without_missing_peak() {
        // 1. Smooth concave quadratic floored to integer:
        //    h(x) = 6.02 - 0.00055 * (x - 78)^2 on [0, 100].
        //    f(0)=2, f(38)=5, f(62)=5, unique global peak f(78)=6, f(100)=5.
        //    Naive `f1 >= f2` sets b = 62 and misses x* = 78!
        let quad_plateau = |x: u64| -> Option<i128> {
            let dx = x as f64 - 78.0;
            Some((6.02 - 0.00055 * dx * dx).floor() as i128)
        };
        let (x_best, v_best, _) = argmax_unimodal_int(quad_plateau, 0, 100, 200).unwrap();
        assert_eq!(v_best, 6, "must find peak value 6 at x~78 (got x={x_best}, v={v_best})");

        // 2. Wide staircase plateau (1,000-lamport steps, 5,000-lamport flat summit
        //    [250_000_000, 250_005_000] at value 250_000) with wide `None` suffix
        //    beyond 400_000_000 up to q_max = 100 SOL (also exercises left-step `old_f1`
        //    reuse without overwriting `f2`):
        let tent_plateau = |q: u64| -> Option<i128> {
            if q > 400_000_000 {
                None
            } else {
                Some((q.min(500_005_000 - q).min(250_000_000) / 1_000) as i128)
            }
        };
        let (q_best, tv_best, evals) =
            argmax_unimodal_int(tent_plateau, 1, 100_000_000_000, 256).unwrap();
        assert!(
            (250_000_000..=250_005_000).contains(&q_best),
            "q_best={q_best} must land on summit plateau [250_000_000, 250_005_000]"
        );
        assert_eq!(tv_best, 250_000);
        assert!(evals <= 260, "evals={evals}");
    }
}
