//! arb-graph — Directed log-rate matrix W construction.
//!
//! Sources: quantum_brain/graph.rs (compilé, ln pre-calc)
//!        + Formule math/graph_builder.rs (EdgeInfo, synthetic guard)
//!
//! F6: Hub route W[i,j] = ln(bid[i]) - ln(ask[j]) + ln(1-fee[i]) + ln(1-fee[j])
//! F7: Diagonal W[i,i] = NEG_INF (FIX: was 0.0 in quantum_brain)
//! F8: Synthetic edges with NEG_INF guard
//! F9: MLOFI slippage pre-adjustment

pub mod cycle_dedup;
pub mod snapshot;
pub mod pipeline;

pub use cycle_dedup::RecentPoolTracker;
pub use pipeline::{filter_non_overlapping_cycles, extract_cycle_pools};

use arb_math::NEG_INF;
use std::collections::HashMap;

/// [JX/M5 PROD 2026-04-27 PHASE G' — TR2 fix] Maximum allowed
/// per-edge log-rate. Values above this are mathematically possible
/// only when a pool reports reserves of the form `(epsilon, very_large)`
/// — which never happens on a healthy mainnet pool but routinely
/// happens during cold-start or with mis-parsed accounts.
///
/// `5.0` corresponds to a per-edge yield factor of `e^5 ≈ 148×`. Any
/// real Solana DEX maxes out at ~10× per swap (the most pathological
/// memecoin pumps), so 148× is **20× past the realistic ceiling**.
///
/// Frankfurt soak 2026-04-27 observed cycle yields of `1.18e122 %`
/// (122-digit numbers). Those poisoned the tropical scan and
/// blew its latency from 5 ms to 10 s. Clamping here drops the
/// poisoned edges to NEG_INF before they can enter `W`, restoring
/// sub-100 ms scan times.
pub const MAX_LOG_RATE: f64 = 5.0;

/// [JX/M5 PROD 2026-04-27 PHASE G' — TR2 fix] Sanitise a log-rate
/// produced by `arb_math::cp_log_rate` / `clmm_log_rate` before it
/// is folded into `W`. Returns `NEG_INF` for non-finite values
/// (NaN, ±∞) and for values strictly above [`MAX_LOG_RATE`]; passes
/// through any other value unchanged.
///
/// This is the single upstream guard that protects the entire
/// downstream tropical pipeline from numerical poisoning. Keep it
/// branchless / inlined — it is on the hot edge-build path.
#[inline]
pub fn clamp_log_rate(r: f64) -> f64 {
    if r.is_finite() && r <= MAX_LOG_RATE {
        r
    } else {
        NEG_INF
    }
}

// ═══════════════════════════════════════════════════════
// Types
// ═══════════════════════════════════════════════════════

#[derive(Debug, Clone)]
pub struct EdgeInfo {
    pub log_rate: f64,
    pub dex: String,
    pub pool_ref: String,
    pub edge_type: u8, // 1=direct, 2=synthetic via hub
    pub fee_rate: f64,
    pub reserve_in: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PoolMathType {
    ConstantProduct,    // CPMM: Raydium V4, CPMM, Meteora Pools
    ConcentratedLiq,    // CLMM: Raydium CLMM, Orca Whirlpool
    BinLiquidity,       // DLMM: Meteora DLMM
}

#[derive(Debug, Clone)]
pub struct PoolReserves {
    pub pool_address: String,
    pub dex: String,
    pub token_a_mint: String,
    pub token_b_mint: String,
    pub reserve_a: u64,
    pub reserve_b: u64,
    pub fee_rate: f64,
    pub liquidity_usd: f64,
    pub pool_math: PoolMathType,       // B1: determines which swap formula to use
    pub sqrt_price_x64: Option<u128>,  // B1: CLMM only
    pub liquidity: Option<u128>,       // B1: CLMM only
    /// JX/M2c-hot-loop: owner program of the pool account, propagated
    /// from `PoolUpdate::pool_program`. Empty string in legacy test
    /// fixtures and on the stub path. Used by
    /// `arb-executor::account_resolver::pool_info_from_pool_data` to
    /// build a `PoolInfo` without an additional RPC round-trip.
    pub pool_program: String,
    /// JX/M2c-hot-loop: pool source vault for token_a (`None` when the
    /// upstream parser does not surface it).
    pub vault_a: Option<String>,
    /// JX/M2c-hot-loop: pool destination vault for token_b.
    pub vault_b: Option<String>,
}

pub struct GraphBuildResult {
    pub w: Vec<f64>,       // N×N flat row-major
    pub edge_types: Vec<u8>,
    pub edge_info: HashMap<(usize, usize), EdgeInfo>,
    pub n: usize,
}

// ═══════════════════════════════════════════════════════
// F6: Build log-rate matrix from bid/ask/fee vectors
// Source: quantum_brain/graph.rs (pre-calc ln vectors)
// ═══════════════════════════════════════════════════════

/// Build W matrix from per-token bid, ask, fee vectors (hub-routed).
///
/// W[i,j] = ln(bid[i]) + ln(1-fee[i]) - ln(ask[j]) + ln(1-fee[j])
///
/// FIX F7: diagonal is NEG_INF (not 0.0)
pub fn build_log_matrix_from_vectors(
    bids: &[f64],
    asks: &[f64],
    fees: &[f64],
    n: usize,
) -> (Vec<f64>, Vec<u8>) {
    let mut w = vec![NEG_INF; n * n];
    let mut edge_types = vec![0u8; n * n];

    let ln_bid: Vec<f64> = bids
        .iter()
        .map(|&b| if b > 0.0 { b.ln() } else { f64::NEG_INFINITY })
        .collect();
    let ln_ask: Vec<f64> = asks
        .iter()
        .map(|&a| if a > 0.0 { a.ln() } else { f64::INFINITY })
        .collect();
    let ln_fee: Vec<f64> = fees.iter().map(|&f| (1.0 - f).ln()).collect();

    for i in 0..n {
        let base = ln_bid[i] + ln_fee[i];
        let row_offset = i * n;

        for j in 0..n {
            if i == j {
                // FIX F7: diagonal stays NEG_INF to prevent degenerate cycles
                continue;
            }
            let val = base - ln_ask[j] + ln_fee[j];
            if val.is_finite() {
                w[row_offset + j] = val;
                edge_types[row_offset + j] = 2;
            }
        }
    }

    (w, edge_types)
}

// ═══════════════════════════════════════════════════════
// Build from pool reserves (AMM-native, source: Formule math)
// ═══════════════════════════════════════════════════════

/// Build W matrix from AMM pool reserves with exact CPMM log-rate.
pub fn build_log_matrix_from_pools(
    mints: &[String],
    pools: &HashMap<String, Vec<PoolReserves>>,
    ref_amount: f64,
    hub_indices: &[usize],
    synth_penalty_log: f64,
) -> GraphBuildResult {
    let n = mints.len();
    let mint_to_idx: HashMap<_, _> = mints
        .iter()
        .enumerate()
        .map(|(i, m)| (m.clone(), i))
        .collect();
    let mut w = vec![NEG_INF; n * n];
    let mut et = vec![0u8; n * n];
    let mut edge_info: HashMap<(usize, usize), EdgeInfo> = HashMap::new();

    // Direct edges from pools (keep best rate per direction)
    for pool_list in pools.values() {
        for p in pool_list {
            let Some(&ia) = mint_to_idx.get(&p.token_a_mint) else {
                continue;
            };
            let Some(&ib) = mint_to_idx.get(&p.token_b_mint) else {
                continue;
            };

            // A → B
            let ra = p.reserve_a as f64;
            let rb = p.reserve_b as f64;
            let ref_a = if hub_indices.contains(&ia) {
                ref_amount
            } else if ra > 0.0 {
                (ref_amount * ra / rb.max(1.0)).clamp(ref_amount * 0.001, ref_amount * 10.0)
            } else {
                ref_amount
            };
            // B1: Dispatch to correct swap math based on pool type
            let w_ab = match p.pool_math {
                PoolMathType::ConcentratedLiq => {
                    if let (Some(sp_x64), Some(liq)) = (p.sqrt_price_x64, p.liquidity) {
                        let sp = arb_math::clmm_math::sqrt_price_x64_to_f64(sp_x64);
                        arb_math::clmm_math::clmm_log_rate(ref_a, sp, liq as f64, p.fee_rate, true)
                    } else {
                        NEG_INF
                    }
                }
                _ => arb_math::cp_log_rate(ref_a, ra, rb, p.fee_rate),
            };
            // [JX/M5 PROD 2026-04-27 PHASE G' — TR2 fix] Clamp pathological
            // values (NaN, ±∞, > MAX_LOG_RATE) to NEG_INF so the cycle is
            // dropped at matrix-build time instead of poisoning the scan.
            let w_ab = clamp_log_rate(w_ab);
            if w_ab > w[ia * n + ib] {
                w[ia * n + ib] = w_ab;
                et[ia * n + ib] = 1;
                edge_info.insert(
                    (ia, ib),
                    EdgeInfo {
                        log_rate: w_ab,
                        dex: p.dex.clone(),
                        pool_ref: p.pool_address.clone(),
                        edge_type: 1,
                        fee_rate: p.fee_rate,
                        reserve_in: ra,
                    },
                );
            }

            // B → A
            let ref_b = if hub_indices.contains(&ib) {
                ref_amount
            } else if rb > 0.0 {
                (ref_amount * rb / ra.max(1.0)).clamp(ref_amount * 0.001, ref_amount * 10.0)
            } else {
                ref_amount
            };
            // B1: Dispatch B→A (one_for_zero)
            let w_ba = match p.pool_math {
                PoolMathType::ConcentratedLiq => {
                    if let (Some(sp_x64), Some(liq)) = (p.sqrt_price_x64, p.liquidity) {
                        let sp = arb_math::clmm_math::sqrt_price_x64_to_f64(sp_x64);
                        arb_math::clmm_math::clmm_log_rate(ref_b, sp, liq as f64, p.fee_rate, false)
                    } else {
                        NEG_INF
                    }
                }
                _ => arb_math::cp_log_rate(ref_b, rb, ra, p.fee_rate),
            };
            // [JX/M5 PROD 2026-04-27 PHASE G' — TR2 fix] Same clamp as A→B.
            let w_ba = clamp_log_rate(w_ba);
            if w_ba > w[ib * n + ia] {
                w[ib * n + ia] = w_ba;
                et[ib * n + ia] = 1;
                edge_info.insert(
                    (ib, ia),
                    EdgeInfo {
                        log_rate: w_ba,
                        dex: p.dex.clone(),
                        pool_ref: p.pool_address.clone(),
                        edge_type: 1,
                        fee_rate: p.fee_rate,
                        reserve_in: rb,
                    },
                );
            }
        }
    }

    // F8: Synthetic edges via hub (guard NEG_INF + 1.0)
    let sp = synth_penalty_log;
    for &h in hub_indices {
        for i in 0..n {
            if i == h || w[i * n + h] < NEG_INF + 1.0 {
                continue;
            }
            for j in 0..n {
                if j == h || j == i || w[h * n + j] < NEG_INF + 1.0 {
                    continue;
                }
                let synth = w[i * n + h] + w[h * n + j] + sp;
                if synth > w[i * n + j] {
                    w[i * n + j] = synth;
                    et[i * n + j] = 2;
                    if let (Some(e1), Some(e2)) =
                        (edge_info.get(&(i, h)), edge_info.get(&(h, j)))
                    {
                        edge_info.insert(
                            (i, j),
                            EdgeInfo {
                                log_rate: synth,
                                dex: format!("{}+{}", e1.dex, e2.dex),
                                pool_ref: format!("{}|{}", e1.pool_ref, e2.pool_ref),
                                edge_type: 2,
                                fee_rate: e1.fee_rate + e2.fee_rate,
                                reserve_in: e1.reserve_in.min(e2.reserve_in),
                            },
                        );
                    }
                }
            }
        }
    }

    // Diagonal = NEG_INF (F7)
    for i in 0..n {
        w[i * n + i] = NEG_INF;
    }

    GraphBuildResult {
        w,
        edge_types: et,
        edge_info,
        n,
    }
}

// ═══════════════════════════════════════════════════════
// F9: MLOFI slippage pre-adjustment
// ═══════════════════════════════════════════════════════

/// Adjust W matrix for estimated slippage.
/// W_adj[i,j] = W[i,j] - ln(1 + k·√(capital/depth))
pub fn mlofi_adjust(w: &mut [f64], n: usize, depths: &[f64], capital: f64, k: f64) {
    for idx in 0..n * n {
        if !w[idx].is_finite() || w[idx] <= NEG_INF + 1.0 {
            continue;
        }
        let depth = depths[idx];
        if depth > 0.0 && capital > 0.0 {
            let ratio = capital / depth;
            let slip_frac = k * ratio.sqrt();
            let slip_log = if slip_frac < 1.0 {
                (1.0 + slip_frac).ln()
            } else {
                slip_frac
            };
            w[idx] -= slip_log;
        }
    }
}

// ═══════════════════════════════════════════════════════
// Utility functions
// ═══════════════════════════════════════════════════════

/// Inject direct cross-pairs (replaces hub route only if better).
pub fn inject_cross_pairs(
    w: &mut [f64],
    edge_types: &mut [u8],
    n: usize,
    cross_pairs: &[(usize, usize, f64, f64, f64)],
) {
    for &(base_idx, quote_idx, bid, ask, fee) in cross_pairs {
        let ln_1mf = (1.0 - fee).ln();

        if bid > 0.0 {
            let direct_w = bid.ln() + ln_1mf;
            let idx = base_idx * n + quote_idx;
            if direct_w > w[idx] {
                w[idx] = direct_w;
                edge_types[idx] = 1;
            }
        }

        if ask > 0.0 {
            let direct_w = (1.0 / ask).ln() + ln_1mf;
            let idx = quote_idx * n + base_idx;
            if direct_w > w[idx] {
                w[idx] = direct_w;
                edge_types[idx] = 1;
            }
        }
    }
}

/// Count transactions for a path. Hub edge (type=2) = 2 tx, direct = 1 tx.
pub fn count_transactions(path: &[u32], edge_types: &[u8], n: usize) -> u32 {
    let mut total = 0u32;
    for k in 0..path.len().saturating_sub(1) {
        let i = path[k] as usize;
        let j = path[k + 1] as usize;
        if i < n && j < n {
            let et = edge_types[i * n + j];
            total += if et == 2 { 2 } else { 1 };
        }
    }
    total
}

/// Count valid (finite, non-NEG_INF) edges in W.
pub fn count_valid_edges(w: &[f64], _n: usize) -> usize {
    w.iter()
        .filter(|&&v| v.is_finite() && v > NEG_INF + 1.0)
        .count()
}

// ═══════════════════════════════════════════════════════
// Tests
// ═══════════════════════════════════════════════════════

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_f7_diagonal_is_neg_inf() {
        let bids = vec![100.0, 50.0, 200.0];
        let asks = vec![101.0, 51.0, 201.0];
        let fees = vec![0.003, 0.003, 0.003];
        let (w, _) = build_log_matrix_from_vectors(&bids, &asks, &fees, 3);
        for i in 0..3 {
            assert!(
                w[i * 3 + i] <= NEG_INF + 1.0,
                "F7: diagonal W[{},{}] should be NEG_INF, got {}",
                i,
                i,
                w[i * 3 + i]
            );
        }
    }

    #[test]
    fn test_f6_hub_route_formula() {
        // 2 tokens: bid[0]=100, ask[1]=50, fee=0
        // W[0,1] = ln(100) - ln(50) + 0 + 0 = ln(2) ≈ 0.693
        let bids = vec![100.0, 50.0];
        let asks = vec![100.0, 50.0];
        let fees = vec![0.0, 0.0];
        let (w, et) = build_log_matrix_from_vectors(&bids, &asks, &fees, 2);
        let w01 = w[0 * 2 + 1];
        assert!(
            (w01 - 2.0_f64.ln()).abs() < 1e-10,
            "F6: W[0,1] should be ln(2), got {}",
            w01
        );
        assert_eq!(et[0 * 2 + 1], 2); // hub route
    }

    #[test]
    fn test_f6_with_fee() {
        // W[i,j] = ln(bid[i]) + ln(1-f[i]) - ln(ask[j]) + ln(1-f[j])
        let bids = vec![100.0, 50.0];
        let asks = vec![100.0, 50.0];
        let fees = vec![0.003, 0.003];
        let (w, _) = build_log_matrix_from_vectors(&bids, &asks, &fees, 2);
        let expected = 100.0_f64.ln() + 0.997_f64.ln() - 50.0_f64.ln() + 0.997_f64.ln();
        assert!(
            (w[0 * 2 + 1] - expected).abs() < 1e-10,
            "F6+fee: expected {}, got {}",
            expected,
            w[0 * 2 + 1]
        );
    }

    #[test]
    fn test_cross_pair_injection() {
        let mut w = vec![NEG_INF; 4];
        let mut et = vec![0u8; 4];
        w[0 * 2 + 1] = 0.5; // existing hub rate
        et[0 * 2 + 1] = 2;

        // Direct rate: ln(2.0) + ln(0.997) ≈ 0.6901
        inject_cross_pairs(&mut w, &mut et, 2, &[(0, 1, 2.0, 0.5, 0.003)]);
        assert!(w[0 * 2 + 1] > 0.5, "Cross-pair should beat hub rate");
        assert_eq!(et[0 * 2 + 1], 1);
    }

    #[test]
    fn test_count_transactions() {
        let et = vec![0, 2, 1, 0]; // 2×2: [0,1]=hub(2tx), [1,0]=direct(1tx)
        let path = vec![0u32, 1, 0];
        let count = count_transactions(&path, &et, 2);
        assert_eq!(count, 3, "hub(2) + direct(1) = 3 transactions");
    }

    /// [JX/M5 PROD 2026-04-27 PHASE G' — TR2] `clamp_log_rate` must
    /// pass through legitimate rates (small positive, small negative,
    /// zero) and replace pathological values with `NEG_INF`.
    #[test]
    fn test_g_tr2_clamp_log_rate_passthrough() {
        // Realistic arbitrage rates: ±5 % per swap → log ≈ ±0.05.
        assert!((clamp_log_rate(0.05) - 0.05).abs() < 1e-12);
        assert!((clamp_log_rate(-0.05) - (-0.05)).abs() < 1e-12);
        assert_eq!(clamp_log_rate(0.0), 0.0);
        // Edge: exactly at the cap is allowed.
        assert!((clamp_log_rate(MAX_LOG_RATE) - MAX_LOG_RATE).abs() < 1e-12);
    }

    /// [JX/M5 PROD 2026-04-27 PHASE G' — TR2] The clamp must reject
    /// values strictly above `MAX_LOG_RATE`, NaN, +∞, and pass NEG_INF
    /// through unchanged (it is its own absorbing element).
    #[test]
    fn test_g_tr2_clamp_log_rate_rejects_pathological() {
        // 1.18e122 % yield → log ≈ ln(1.18e120) ≈ 277. Frankfurt-observed.
        let log_of_122_digit_yield = 277.0_f64;
        assert_eq!(clamp_log_rate(log_of_122_digit_yield), NEG_INF);
        // NaN must not propagate.
        assert_eq!(clamp_log_rate(f64::NAN), NEG_INF);
        // +∞ must not propagate.
        assert_eq!(clamp_log_rate(f64::INFINITY), NEG_INF);
        // NEG_INF stays NEG_INF (absorbing).
        assert_eq!(clamp_log_rate(NEG_INF), NEG_INF);
        // Just above the cap is rejected.
        assert_eq!(clamp_log_rate(MAX_LOG_RATE + 1e-9), NEG_INF);
    }

    /// [JX/M5 PROD 2026-04-27 PHASE G' — TR2] End-to-end: a pool with
    /// pathological reserves (`reserve_a=1, reserve_b=1e18`) used to
    /// produce a log-rate around `+41` and pollute `W`. After the fix,
    /// the matrix entry must be `NEG_INF` and the edge must NOT be
    /// inserted into `edge_info`.
    #[test]
    fn test_g_tr2_pathological_pool_is_dropped() {
        let mints = vec!["A".to_string(), "B".to_string()];
        let mut pools: HashMap<String, Vec<PoolReserves>> = HashMap::new();
        pools.insert(
            "ray".to_string(),
            vec![PoolReserves {
                pool_address: "pathological".into(),
                dex: "ray".into(),
                token_a_mint: "A".into(),
                token_b_mint: "B".into(),
                reserve_a: 1,                  // 1 lamport
                reserve_b: 1_000_000_000_000_000_000, // 1e18 — wildly skewed
                fee_rate: 0.003,
                liquidity_usd: 0.0,
                pool_math: PoolMathType::ConstantProduct,
                sqrt_price_x64: None,
                liquidity: None,
                pool_program: String::new(),
                vault_a: None,
                vault_b: None,
            }],
        );
        let result = build_log_matrix_from_pools(&mints, &pools, 1.0, &[], 0.0);
        // A→B direction: ratio = 1e18 / 1 → log ≈ +41 → must be clamped.
        let w_ab = result.w[0 * 2 + 1];
        assert!(
            w_ab <= NEG_INF + 1.0,
            "TR2: pathological A→B should be NEG_INF, got {}",
            w_ab
        );
        // Edge_info must not even contain the rejected edge.
        assert!(
            result.edge_info.get(&(0, 1)).is_none(),
            "TR2: pathological edge must not enter edge_info"
        );
    }

    #[test]
    fn test_mlofi_preserves_neg_inf() {
        let mut w = vec![NEG_INF, 0.5, 0.3, NEG_INF];
        let depths = vec![0.0, 1000.0, 500.0, 0.0];
        mlofi_adjust(&mut w, 2, &depths, 10.0, 0.01);
        assert!(w[0] <= NEG_INF + 1.0, "NEG_INF should be preserved");
        assert!(w[1] < 0.5, "Adjusted rate should decrease");
        assert!(w[1] > 0.0, "But should stay positive");
    }

    #[test]
    fn test_pool_build_synthetic_guard() {
        let mints = vec!["SOL".into(), "A".into(), "B".into()];
        let mut pools = HashMap::new();
        pools.insert(
            "SOL-A".into(),
            vec![PoolReserves {
                pool_address: "p1".into(),
                dex: "ray".into(),
                token_a_mint: "SOL".into(),
                token_b_mint: "A".into(),
                reserve_a: 1000,
                reserve_b: 50000,
                fee_rate: 0.003,
                liquidity_usd: 100000.0,
                pool_math: PoolMathType::ConstantProduct,
                sqrt_price_x64: None, liquidity: None,
                pool_program: String::new(), vault_a: None, vault_b: None,
            }],
        );
        pools.insert(
            "SOL-B".into(),
            vec![PoolReserves {
                pool_address: "p2".into(),
                dex: "orca".into(),
                token_a_mint: "SOL".into(),
                token_b_mint: "B".into(),
                reserve_a: 1000,
                reserve_b: 30000,
                fee_rate: 0.003,
                liquidity_usd: 80000.0,
                pool_math: PoolMathType::ConstantProduct,
                sqrt_price_x64: None, liquidity: None,
                pool_program: String::new(), vault_a: None, vault_b: None,
            }],
        );

        let result = build_log_matrix_from_pools(&mints, &pools, 0.1, &[0], -0.00025);

        // A→B synthetic should exist (via SOL hub)
        let w_ab = result.w[1 * 3 + 2];
        assert!(
            w_ab > NEG_INF + 1.0,
            "Synthetic A→B should exist, got {}",
            w_ab
        );
        assert_eq!(result.edge_types[1 * 3 + 2], 2);

        // Diagonal must be NEG_INF
        for i in 0..3 {
            assert!(result.w[i * 3 + i] <= NEG_INF + 1.0);
        }
    }
}
