//! arb-tropical — Max-Plus algebra cycle detection (L=3..8).
//!
//! Source: quantum_brain/tropical.rs (compilé, 0 data race)
//! Optimizations: rayon parallel outer loop + 8x unroll + B transposition
//!
//! F10: Max-plus multiplication C[i,j] = max_k(A[i,k] + B[k,j])
//! F11: Exponentiation scheme W²..W⁸ in 7 multiplications
//! F12: diag(W^L) > 0 ⟺ profitable cycle of length L
//! F13-F14: Path reconstruction L=3..8

use rayon::prelude::*;

pub mod oracle;

#[derive(Clone, Debug)]
pub struct CycleCandidate {
    pub hub: u32,
    pub length: u8,
    pub log_profit: f64,
    pub roi_pct: f64,
    pub path: Vec<u32>,
}

/// F10: Tropical (max-plus) matrix multiplication with parent tracking.
/// B is pre-transposed for cache-friendly access. Parallel via rayon (zero contention).
pub fn tropical_multiply(a: &[f64], b: &[f64], n: usize) -> (Vec<f64>, Vec<i32>) {
    let mut b_t = vec![0.0f64; n * n];
    for i in 0..n {
        for j in 0..n {
            b_t[j * n + i] = b[i * n + j];
        }
    }

    let rows: Vec<(Vec<f64>, Vec<i32>)> = (0..n)
        .into_par_iter()
        .map(|i| {
            let a_row = &a[i * n..(i + 1) * n];
            let mut c_row = vec![f64::NEG_INFINITY; n];
            let mut p_row = vec![-1i32; n];

            for j in 0..n {
                let bt_row = &b_t[j * n..(j + 1) * n];
                let mut max_val = f64::NEG_INFINITY;
                let mut best_k: i32 = -1;

                let mut k = 0;
                while k + 8 <= n {
                    let v0 = a_row[k] + bt_row[k];
                    let v1 = a_row[k + 1] + bt_row[k + 1];
                    let v2 = a_row[k + 2] + bt_row[k + 2];
                    let v3 = a_row[k + 3] + bt_row[k + 3];
                    let v4 = a_row[k + 4] + bt_row[k + 4];
                    let v5 = a_row[k + 5] + bt_row[k + 5];
                    let v6 = a_row[k + 6] + bt_row[k + 6];
                    let v7 = a_row[k + 7] + bt_row[k + 7];

                    if v0 > max_val { max_val = v0; best_k = k as i32; }
                    if v1 > max_val { max_val = v1; best_k = (k + 1) as i32; }
                    if v2 > max_val { max_val = v2; best_k = (k + 2) as i32; }
                    if v3 > max_val { max_val = v3; best_k = (k + 3) as i32; }
                    if v4 > max_val { max_val = v4; best_k = (k + 4) as i32; }
                    if v5 > max_val { max_val = v5; best_k = (k + 5) as i32; }
                    if v6 > max_val { max_val = v6; best_k = (k + 6) as i32; }
                    if v7 > max_val { max_val = v7; best_k = (k + 7) as i32; }

                    k += 8;
                }
                while k < n {
                    let v = a_row[k] + bt_row[k];
                    if v > max_val { max_val = v; best_k = k as i32; }
                    k += 1;
                }

                c_row[j] = max_val;
                p_row[j] = best_k;
            }

            (c_row, p_row)
        })
        .collect();

    let mut c = vec![f64::NEG_INFINITY; n * n];
    let mut p = vec![-1i32; n * n];
    for (i, (c_row, p_row)) in rows.into_iter().enumerate() {
        c[i * n..(i + 1) * n].copy_from_slice(&c_row);
        p[i * n..(i + 1) * n].copy_from_slice(&p_row);
    }

    (c, p)
}

/// F11-F12: Scan all lengths L=3..8, detect profitable cycles on diagonal.
pub fn scan_all_lengths(
    w: &[f64],
    n: usize,
    l_min: usize,
    l_max: usize,
    profit_threshold: f64,
) -> Vec<CycleCandidate> {
    let mut candidates = Vec::new();
    let mut powers: Vec<Option<Vec<f64>>> = vec![None; 9];
    let mut parents: Vec<Option<Vec<i32>>> = vec![None; 9];

    let (w2, p2) = tropical_multiply(w, w, n);
    powers[2] = Some(w2.clone());
    parents[2] = Some(p2);

    if l_max >= 3 {
        let (w3, p3) = tropical_multiply(&w2, w, n);
        if l_min <= 3 { scan_diagonal(&w3, n, 3, profit_threshold, &mut candidates); }
        powers[3] = Some(w3);
        parents[3] = Some(p3);
    }

    if l_max >= 4 {
        let (w4, p4) = tropical_multiply(&w2, &w2, n);
        if l_min <= 4 { scan_diagonal(&w4, n, 4, profit_threshold, &mut candidates); }
        powers[4] = Some(w4.clone());
        parents[4] = Some(p4);

        if l_max >= 5 {
            let (w5, p5) = tropical_multiply(&w4, w, n);
            if l_min <= 5 { scan_diagonal(&w5, n, 5, profit_threshold, &mut candidates); }
            powers[5] = Some(w5);
            parents[5] = Some(p5);
        }

        if l_max >= 6 {
            let (w6, p6) = tropical_multiply(&w4, &w2, n);
            if l_min <= 6 { scan_diagonal(&w6, n, 6, profit_threshold, &mut candidates); }
            powers[6] = Some(w6.clone());
            parents[6] = Some(p6);

            if l_max >= 7 {
                let (w7, p7) = tropical_multiply(&w6, w, n);
                if l_min <= 7 { scan_diagonal(&w7, n, 7, profit_threshold, &mut candidates); }
                powers[7] = Some(w7);
                parents[7] = Some(p7);
            }

            if l_max >= 8 {
                let (w8, p8) = tropical_multiply(&w6, &w2, n);
                if l_min <= 8 { scan_diagonal(&w8, n, 8, profit_threshold, &mut candidates); }
                powers[8] = Some(w8);
                parents[8] = Some(p8);
            }
        }
    }

    candidates.sort_by(|a, b| b.roi_pct.partial_cmp(&a.roi_pct).unwrap_or(std::cmp::Ordering::Equal));

    for cand in candidates.iter_mut() {
        cand.path = reconstruct_path(cand.hub as usize, cand.length as usize, &parents, n);
    }

    candidates
}

fn scan_diagonal(wl: &[f64], n: usize, length: usize, threshold: f64, candidates: &mut Vec<CycleCandidate>) {
    for i in 0..n {
        let diag = wl[i * n + i];
        if diag > threshold {
            candidates.push(CycleCandidate {
                hub: i as u32,
                length: length as u8,
                log_profit: diag,
                roi_pct: (diag.exp() - 1.0) * 100.0,
                path: Vec::new(),
            });
        }
    }
}

/// [AUDIT #14] Checked parent-matrix read. Entries are `i32` with `-1`
/// as the no-parent sentinel; a raw `as usize` cast would wrap `-1` to
/// `usize::MAX`, and the surrounding `hub * n + idx` arithmetic would
/// then wrap into an in-bounds-but-wrong cell — silently corrupting the
/// emitted cycle path. Return `None` instead so the caller drops the
/// candidate rather than fabricating a path through wrong pools.
#[inline]
fn parent_at(p: &[i32], idx: usize) -> Option<usize> {
    let v = p[idx];
    (v >= 0).then_some(v as usize)
}

/// F13-F14: Reconstruct cycle path via parent matrix backtracking (L=3..8).
fn reconstruct_path(hub: usize, length: usize, parents: &[Option<Vec<i32>>], n: usize) -> Vec<u32> {
    let p2 = match &parents[2] { Some(p) => p, None => return vec![hub as u32, hub as u32] };

    // Every parent read goes through `parent_at` (Option), so a single
    // `?` anywhere below bails to `vec![]` instead of wrapping a `-1`
    // sentinel into usize::MAX and corrupting the path.
    (|| {
        Some(match length {
            3 => {
                let p3 = parents[3].as_ref()?;
                let k2 = parent_at(p3, hub * n + hub)?;
                let k1 = parent_at(p2, hub * n + k2)?;
                vec![hub as u32, k1 as u32, k2 as u32, hub as u32]
            }
            4 => {
                let p4 = parents[4].as_ref()?;
                let mid = parent_at(p4, hub * n + hub)?;
                let a = parent_at(p2, hub * n + mid)?;
                let b = parent_at(p2, mid * n + hub)?;
                vec![hub as u32, a as u32, mid as u32, b as u32, hub as u32]
            }
            5 => {
                let p5 = parents[5].as_ref()?;
                let p4 = parents[4].as_ref()?;
                let k4 = parent_at(p5, hub * n + hub)?;
                let mid = parent_at(p4, hub * n + k4)?;
                let a = parent_at(p2, hub * n + mid)?;
                let b = parent_at(p2, mid * n + k4)?;
                vec![hub as u32, a as u32, mid as u32, b as u32, k4 as u32, hub as u32]
            }
            6 => {
                let p6 = parents[6].as_ref()?;
                let p4 = parents[4].as_ref()?;
                let k = parent_at(p6, hub * n + hub)?;
                let mid1 = parent_at(p4, hub * n + k)?;
                let a = parent_at(p2, hub * n + mid1)?;
                let b = parent_at(p2, mid1 * n + k)?;
                let c = parent_at(p2, k * n + hub)?;
                vec![hub as u32, a as u32, mid1 as u32, b as u32, k as u32, c as u32, hub as u32]
            }
            7 => {
                let p7 = parents[7].as_ref()?;
                let p6 = parents[6].as_ref()?;
                let p4 = parents[4].as_ref()?;
                let k6 = parent_at(p7, hub * n + hub)?;
                let mid = parent_at(p6, hub * n + k6)?;
                let pm = parent_at(p4, hub * n + mid)?;
                let a = parent_at(p2, hub * n + pm)?;
                let b = parent_at(p2, pm * n + mid)?;
                let c = parent_at(p2, mid * n + k6)?;
                vec![hub as u32, a as u32, pm as u32, b as u32, mid as u32, c as u32, k6 as u32, hub as u32]
            }
            8 => {
                let p8 = parents[8].as_ref()?;
                let p6 = parents[6].as_ref()?;
                let p4 = parents[4].as_ref()?;
                let k6 = parent_at(p8, hub * n + hub)?;
                let mid = parent_at(p6, hub * n + k6)?;
                let pm = parent_at(p4, hub * n + mid)?;
                let a = parent_at(p2, hub * n + pm)?;
                let b = parent_at(p2, pm * n + mid)?;
                let c = parent_at(p2, mid * n + k6)?;
                let d = parent_at(p2, k6 * n + hub)?;
                vec![hub as u32, a as u32, pm as u32, b as u32, mid as u32, c as u32, k6 as u32, d as u32, hub as u32]
            }
            _ => vec![hub as u32, hub as u32],
        })
    })()
    .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_test_matrix(n: usize) -> Vec<f64> {
        let mut w = vec![arb_math::NEG_INF; n * n];
        // Create a profitable 3-cycle: 0→1→2→0
        // Rates: 0→1 = 1.02, 1→2 = 1.01, 2→0 = 1.01
        // Product = 1.02*1.01*1.01 = 1.0405 > 1.0 → profitable
        w[0 * n + 1] = 1.02_f64.ln();   // 0→1
        w[1 * n + 2] = 1.01_f64.ln();   // 1→2
        w[2 * n + 0] = 1.01_f64.ln();   // 2→0
        // Add some non-profitable edges
        w[1 * n + 0] = 0.98_f64.ln();   // 1→0 (loss)
        w[2 * n + 1] = 0.99_f64.ln();   // 2→1 (loss)
        w[0 * n + 2] = 0.97_f64.ln();   // 0→2 (loss)
        w
    }

    #[test]
    fn test_tropical_multiply_identity() {
        // 2×2 identity-like test
        let n = 2;
        let a = vec![0.0, f64::NEG_INFINITY, f64::NEG_INFINITY, 0.0];
        let (c, _p) = tropical_multiply(&a, &a, n);
        assert!((c[0] - 0.0).abs() < 1e-10);
        assert!((c[3] - 0.0).abs() < 1e-10);
    }

    #[test]
    fn test_scan_detects_profitable_cycle() {
        let n = 4;
        let mut w = vec![arb_math::NEG_INF; n * n];
        // Cycle 0→1→2→0 with product 1.02*1.02*1.02 = 1.0612 → ~6.1% ROI
        w[0 * n + 1] = 0.02_f64.ln_1p();
        w[1 * n + 2] = 0.02_f64.ln_1p();
        w[2 * n + 0] = 0.02_f64.ln_1p();

        let candidates = scan_all_lengths(&w, n, 3, 3, 0.0);
        assert!(
            !candidates.is_empty(),
            "Should detect the profitable L=3 cycle"
        );
        assert!(candidates[0].roi_pct > 5.0, "ROI should be ~6.1%");
    }

    #[test]
    fn test_reconstruct_path_bails_on_missing_parent() {
        // #14: a `-1` parent sentinel cast `as usize` would wrap to
        // usize::MAX; the index arithmetic then wraps into a wrong but
        // in-bounds cell, silently corrupting the path. Must bail to [].
        let n = 4;
        let mut p2 = vec![-1i32; n * n];
        let mut p3 = vec![-1i32; n * n];
        // p3 says the L=3 split at hub 0 is k=1, but p2 has no valid
        // parent for (0,1) — the chain is broken mid-reconstruction.
        p3[0 * n + 0] = 1;
        p2[0 * n + 1] = -1;
        let parents: Vec<Option<Vec<i32>>> = (0..9)
            .map(|i| {
                if i == 2 {
                    Some(p2.clone())
                } else if i == 3 {
                    Some(p3.clone())
                } else {
                    None
                }
            })
            .collect();
        let path = reconstruct_path(0, 3, &parents, n);
        assert!(
            path.is_empty(),
            "broken parent chain must drop the candidate, got {:?}",
            path
        );
    }

    #[test]
    fn test_scan_no_false_positives_without_cycles() {
        let n = 3;
        // All edges are losses
        let mut w = vec![arb_math::NEG_INF; n * n];
        w[0 * n + 1] = 0.98_f64.ln();
        w[1 * n + 2] = 0.97_f64.ln();
        w[2 * n + 0] = 0.99_f64.ln();

        let candidates = scan_all_lengths(&w, n, 3, 8, 0.0);
        assert!(candidates.is_empty(), "No profitable cycle should be found");
    }

    #[test]
    fn test_path_reconstruction_l3() {
        let n = 4;
        let w = make_test_matrix(n);
        let candidates = scan_all_lengths(&w, n, 3, 3, 0.0);
        assert!(!candidates.is_empty());

        let c = &candidates[0];
        assert_eq!(c.length, 3);
        assert_eq!(c.path.len(), 4, "L=3 path should have 4 nodes (hub→a→b→hub)");
        assert_eq!(c.path[0], c.path[3], "Path should be a cycle (start==end)");
    }

    #[test]
    fn test_exponentiation_scheme_l4() {
        let n = 5;
        let mut w = vec![arb_math::NEG_INF; n * n];
        // Create a profitable 4-cycle: 0→1→2→3→0
        w[0 * n + 1] = 1.015_f64.ln();
        w[1 * n + 2] = 1.015_f64.ln();
        w[2 * n + 3] = 1.015_f64.ln();
        w[3 * n + 0] = 1.015_f64.ln();

        let candidates = scan_all_lengths(&w, n, 4, 4, 0.0);
        assert!(!candidates.is_empty(), "Should detect L=4 cycle");
        assert_eq!(candidates[0].length, 4);
        assert_eq!(candidates[0].path.len(), 5); // hub + 3 intermediates + hub
    }

    #[test]
    fn test_sorted_by_roi_descending() {
        let n = 4;
        let w = make_test_matrix(n);
        let candidates = scan_all_lengths(&w, n, 3, 8, 0.0);
        for i in 1..candidates.len() {
            assert!(candidates[i - 1].roi_pct >= candidates[i].roi_pct);
        }
    }

    // M12 FIX: Test path reconstruction for L=5,6,7,8

    fn make_cycle_matrix(n: usize, cycle: &[usize], rate: f64) -> Vec<f64> {
        let mut w = vec![arb_math::NEG_INF; n * n];
        for k in 0..cycle.len() - 1 {
            w[cycle[k] * n + cycle[k + 1]] = rate.ln();
        }
        w
    }

    fn validate_path(path: &[u32], n: usize, expected_len: usize) {
        assert_eq!(path.len(), expected_len + 1, "L={} path should have {} nodes, got {}", expected_len, expected_len + 1, path.len());
        assert_eq!(path[0], path[path.len() - 1], "Path must be a cycle (start==end)");
        for &node in path {
            assert!((node as usize) < n, "Node {} out of bounds (n={})", node, n);
        }
        // Check all nodes in path are distinct (except first==last)
        let inner = &path[..path.len() - 1];
        let unique: std::collections::HashSet<u32> = inner.iter().copied().collect();
        assert_eq!(unique.len(), inner.len(), "L={} path has duplicate nodes: {:?}", expected_len, path);
    }

    #[test]
    fn test_path_reconstruction_l5() {
        let n = 6;
        let w = make_cycle_matrix(n, &[0, 1, 2, 3, 4, 0], 1.012);
        let candidates = scan_all_lengths(&w, n, 5, 5, 0.0);
        assert!(!candidates.is_empty(), "Should detect L=5 cycle");
        let c = &candidates[0];
        assert_eq!(c.length, 5);
        validate_path(&c.path, n, 5);
    }

    #[test]
    fn test_path_reconstruction_l6() {
        let n = 7;
        let w = make_cycle_matrix(n, &[0, 1, 2, 3, 4, 5, 0], 1.01);
        let candidates = scan_all_lengths(&w, n, 6, 6, 0.0);
        assert!(!candidates.is_empty(), "Should detect L=6 cycle");
        let c = &candidates[0];
        assert_eq!(c.length, 6);
        validate_path(&c.path, n, 6);
    }

    #[test]
    fn test_path_reconstruction_l7() {
        let n = 8;
        let w = make_cycle_matrix(n, &[0, 1, 2, 3, 4, 5, 6, 0], 1.009);
        let candidates = scan_all_lengths(&w, n, 7, 7, 0.0);
        assert!(!candidates.is_empty(), "Should detect L=7 cycle");
        let c = &candidates[0];
        assert_eq!(c.length, 7);
        validate_path(&c.path, n, 7);
    }

    #[test]
    fn test_path_reconstruction_l8() {
        let n = 9;
        let w = make_cycle_matrix(n, &[0, 1, 2, 3, 4, 5, 6, 7, 0], 1.008);
        let candidates = scan_all_lengths(&w, n, 8, 8, 0.0);
        assert!(!candidates.is_empty(), "Should detect L=8 cycle");
        let c = &candidates[0];
        assert_eq!(c.length, 8);
        validate_path(&c.path, n, 8);
    }
}
