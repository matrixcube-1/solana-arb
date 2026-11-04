//! Exact top-k **simple-cycle** search for the log-rate graph.
//!
//! `W^L` diagonal entries maximise over *walks* — sub-cycles may repeat
//! pools and intermediate nodes, inflating values (observed: best walk
//! twice the best simple cycle). This module performs the exact search:
//! DFS from the hub with distinct intermediate nodes (≠ hub, pairwise)
//! and distinct pools, pruned by the admissible bound
//! `b̄_r(v) = max_{1≤j≤r} b_j(v)` where `b_j(v)` is the best walk
//! `v → hub` of exactly `j` edges (vector-hub, `O(L·|E|)`).
//!
//! Synthetic (hub-composite) edges are excluded: a synthetic `u→v`
//! already routes through a hub, which is not allowed as an
//! intermediate node of a simple cycle anyway.
//!
//! Reference: SOLANA-ARB chemins ouverts v2.1, §3.1–3.2 (Prop. 1, oracle
//! exactness: relaxation by walks majorises any simple completion).

use std::collections::{HashMap, HashSet};

/// A simple closed cycle, executable as a single atomic transaction.
#[derive(Clone, Debug)]
pub struct OracleCycle {
    /// Mint indices, `nodes[0] == nodes.last() == hub`.
    pub nodes: Vec<u32>,
    /// Per-leg pool identifiers (parallel to `nodes[..len-1]`).
    pub pools: Vec<u32>,
    /// Σ leg log-rates (marginal, evaluated at the probe size).
    pub log_profit: f64,
}

/// Result cap when `max_expansions` trips before exhaustion.
pub struct OracleResult {
    pub cycles: Vec<OracleCycle>,
    /// `true` when the DFS hit the expansion budget — the returned
    /// list is still correct but may not contain the full top-k.
    pub truncated: bool,
}

/// Search all simple cycles `hub → … → hub` of length `l_min..=l_max`,
/// keeping the `top_k` best above `threshold`.
///
/// * `w` — collapsed log-rate matrix (row-major `n×n`), `NEG_INF` = dead.
/// * `edge_pool` — `(u,v)` → pool id for the pool realising `w[u,v]`
///   (direct edges only; do NOT include synthetic composites).
/// * `max_expansions` — hard bound on DFS expansions (safety brake).
pub fn find_simple_cycles(
    w: &[f64],
    edge_pool: &HashMap<(u32, u32), u32>,
    n: usize,
    hub: usize,
    l_min: usize,
    l_max: usize,
    top_k: usize,
    threshold: f64,
    max_expansions: u64,
) -> OracleResult {
    // ── 1. Adjacency by descending weight (good candidates early → τ rises
    //        → pruning tightens). Only direct edges with a known pool —
    //        i.e. edges the caller marked executable. Non-routable pools
    //        are absent from `edge_pool`, so both the DFS traversal and
    //        the bounds below exclude them (PDF A22: mask inside the
    //        propagation, not only at candidate emission).
    let neg = f64::NEG_INFINITY;
    let mut adj: Vec<Vec<(u32, f64, u32)>> = vec![Vec::new(); n];
    for (&(u, v), &pool) in edge_pool {
        let wgt = w[u as usize * n + v as usize];
        if wgt.is_finite() && (u as usize) < n && (v as usize) < n {
            adj[u as usize].push((v, wgt, pool));
        }
    }
    for list in adj.iter_mut() {
        list.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    }

    // ── 2. Backward vector-hub bounds b_j(v) = best walk v→hub in j edges
    //       over the SAME executable edge set the DFS traverses — sparse
    //       relaxation over adjacency lists: O(L·|E|), not O(L·n²).
    //       b_1(v) = wgt(v→hub);  b_j(v) = max_{(v→u)} wgt + b_{j-1}(u).
    let mut b: Vec<Vec<f64>> = vec![vec![neg; n]; l_max + 1];
    for v in 0..n {
        for &(u, wgt, _) in &adj[v] {
            if u as usize == hub {
                if wgt > b[1][v] {
                    b[1][v] = wgt;
                }
            }
        }
    }
    for j in 2..=l_max {
        for v in 0..n {
            let mut best = neg;
            for &(u, wgt, _) in &adj[v] {
                let prev = b[j - 1][u as usize];
                if prev.is_finite() {
                    let val = wgt + prev;
                    if val > best {
                        best = val;
                    }
                }
            }
            b[j][v] = best;
        }
    }
    // b̄_r(v) = max over j≤r — best closing walk in ≤ r edges.
    let mut bbar: Vec<Vec<f64>> = vec![vec![neg; n]; l_max + 1];
    for r in 1..=l_max {
        for v in 0..n {
            bbar[r][v] = bbar[r - 1][v].max(b[r][v]);
        }
    }
    bbar[0] = b[0].clone();

    // ── 3. DFS with top-k threshold pruning.
    struct St {
        visited_nodes: Vec<bool>,
        visited_pools: HashSet<u32>,
        path: Vec<u32>,
        pools: Vec<u32>,
        top: Vec<OracleCycle>, // sorted desc, len ≤ top_k
        expansions: u64,
        truncated: bool,
    }
    impl St {
        #[inline]
        fn tau(&self, top_k: usize, threshold: f64) -> f64 {
            if self.top.len() < top_k {
                threshold
            } else {
                threshold.max(self.top[top_k - 1].log_profit)
            }
        }
        fn push(&mut self, c: OracleCycle, top_k: usize) {
            let pos = self
                .top
                .iter()
                .position(|x| x.log_profit <= c.log_profit)
                .unwrap_or(self.top.len());
            if pos < top_k {
                self.top.insert(pos, c);
                self.top.truncate(top_k);
            }
        }
    }

    fn dfs(
        st: &mut St,
        adj: &[Vec<(u32, f64, u32)>],
        bbar: &[Vec<f64>],
        w: &[f64],
        n: usize,
        hub: u32,
        l_min: usize,
        l_max: usize,
        top_k: usize,
        threshold: f64,
        max_expansions: u64,
        v: u32,
        s: f64,
    ) {
        if st.truncated {
            return;
        }
        st.expansions += 1;
        if st.expansions > max_expansions {
            st.truncated = true;
            return;
        }
        let d = st.path.len() - 1; // edges so far
        let tau = st.tau(top_k, threshold);
        // Prop. 1: any simple completion of this prefix is majorised by
        // a walk → s + b̄_{l_max-d}(v) bounds it. ≤ τ → definitive prune.
        let r = l_max - d;
        if s + bbar[r][v as usize] <= tau {
            return;
        }

        // Closing edge v→hub: a complete simple cycle (hub is only
        // allowed at both ends; pool must not repeat either).
        let wclose = w[v as usize * n + hub as usize];
        if wclose.is_finite() && d + 1 >= l_min {
            if let Some(&cpool) = adj[v as usize]
                .iter()
                .find(|(u2, _, _)| *u2 == hub)
                .map(|(_, _, p)| p)
            {
                if !st.visited_pools.contains(&cpool) {
                    let val = s + wclose;
                    if val > tau {
                        let mut nodes = st.path.clone();
                        nodes.push(hub);
                        let mut pools = st.pools.clone();
                        pools.push(cpool);
                        st.push(
                            OracleCycle {
                                nodes,
                                pools,
                                log_profit: val,
                            },
                            top_k,
                        );
                    }
                }
            }
        }

        if d >= l_max {
            return;
        }
        let r2 = l_max - d - 1;
        for &(u, wgt, pool) in &adj[v as usize] {
            if u == hub || st.visited_nodes[u as usize] || st.visited_pools.contains(&pool) {
                continue;
            }
            let s2 = s + wgt;
            // Same admissible bound applied one hop early.
            if s2 + bbar[r2][u as usize] <= tau {
                continue;
            }
            st.visited_nodes[u as usize] = true;
            st.visited_pools.insert(pool);
            st.path.push(u);
            st.pools.push(pool);
            dfs(
                st, adj, bbar, w, n, hub, l_min, l_max, top_k, threshold, max_expansions, u, s2,
            );
            st.pools.pop();
            st.path.pop();
            st.visited_pools.remove(&pool);
            st.visited_nodes[u as usize] = false;
            if st.truncated {
                return;
            }
        }
    }

    let mut st = St {
        visited_nodes: vec![false; n],
        visited_pools: HashSet::new(),
        path: vec![hub as u32],
        pools: Vec::new(),
        top: Vec::new(),
        expansions: 0,
        truncated: false,
    };
    st.visited_nodes[hub] = true;
    dfs(
        &mut st, &adj, &bbar, w, n, hub as u32, l_min, l_max, top_k, threshold,
        max_expansions, hub as u32, 0.0,
    );

    OracleResult {
        cycles: st.top,
        truncated: st.truncated,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap as Map;

    /// Build a collapsed W + edge_pool where each directed pair has one
    /// pool (ids arbitrary).
    fn graph(n: usize, edges: &[(usize, usize, f64, u32)]) -> (Vec<f64>, Map<(u32, u32), u32>) {
        let mut w = vec![f64::NEG_INFINITY; n * n];
        let mut ep = Map::new();
        for &(u, v, wgt, pool) in edges {
            w[u * n + v] = wgt;
            ep.insert((u as u32, v as u32), pool);
        }
        (w, ep)
    }

    #[test]
    fn finds_known_simple_cycle() {
        // 0→1→2→0 with product ~1.04 → log ≈ 0.0392
        let (w, ep) = graph(
            3,
            &[
                (0, 1, 0.02_f64.ln_1p(), 10),
                (1, 2, 0.02_f64.ln_1p(), 11),
                (2, 0, 0.02_f64.ln_1p(), 12),
            ],
        );
        let res = find_simple_cycles(&w, &ep, 3, 0, 3, 3, 8, 0.0, 1_000_000);
        assert_eq!(res.cycles.len(), 1);
        assert_eq!(res.cycles[0].nodes, vec![0, 1, 2, 0]);
        assert_eq!(res.cycles[0].pools, vec![10, 11, 12]);
        assert!((res.cycles[0].log_profit - 3.0 * 0.02_f64.ln_1p()).abs() < 1e-12);
    }

    #[test]
    fn rejects_walk_repeating_hub_mid_path() {
        // Strong 2-cycle 0↔1 (α=ln 1.02 each way): a walk 0→1→0→1→0 of
        // length 4 scores 4α ≈ 0.0792 in W⁴, but is NOT simple. The only
        // valid simple cycle here is the 2-cycle itself (L<l_min anyway)
        // and a 3-cycle needs a third node — none profitable exists.
        let (w, ep) = graph(
            3,
            &[
                (0, 1, 0.02_f64.ln_1p(), 10),
                (1, 0, 0.02_f64.ln_1p(), 11),
                // weak filler 3-cycle, negative net
                (1, 2, 0.05_f64.ln(), 12),
                (2, 0, 0.05_f64.ln(), 13),
                (0, 2, 0.05_f64.ln(), 14),
                (2, 1, 0.05_f64.ln(), 15),
            ],
        );
        let res = find_simple_cycles(&w, &ep, 3, 0, 3, 4, 8, 0.0, 1_000_000);
        // No simple 3/4-cycle can be positive: best = 2α + 2·ln0.95 < 0.
        assert!(
            res.cycles.is_empty(),
            "walk-inflated values must not leak as cycles: {:?}",
            res.cycles
        );
        // The 2-cycle IS a valid simple cycle at L=2 (outside our range).
        let res2 = find_simple_cycles(&w, &ep, 3, 0, 2, 2, 8, 0.0, 1_000_000);
        assert_eq!(res2.cycles.len(), 1);
        assert!((res2.cycles[0].log_profit - 2.0 * 0.02_f64.ln_1p()).abs() < 1e-12);
    }

    #[test]
    fn forbids_pool_reuse_across_legs() {
        // 0→1 and 2→0 share the SAME pool — the round trip on one pool
        // always loses; the cycle must be rejected even if rates look ok.
        let (w, ep) = graph(
            3,
            &[
                (0, 1, 0.02_f64.ln_1p(), 7),
                (1, 2, 0.02_f64.ln_1p(), 8),
                (2, 0, 0.02_f64.ln_1p(), 7), // same pool as leg 1
            ],
        );
        let res = find_simple_cycles(&w, &ep, 3, 0, 3, 3, 8, 0.0, 1_000_000);
        assert!(res.cycles.is_empty(), "pool reuse must be rejected");
    }

    #[test]
    fn distinct_intermediate_nodes_required() {
        // 0→1→2→1→0 repeats node 1 — not simple, must be excluded even
        // though its product may exceed threshold.
        let (w, ep) = graph(
            3,
            &[
                (0, 1, 0.03_f64.ln_1p(), 10),
                (1, 2, 0.03_f64.ln_1p(), 11),
                (2, 1, 0.03_f64.ln_1p(), 12),
                (1, 0, 0.03_f64.ln_1p(), 13),
            ],
        );
        let res = find_simple_cycles(&w, &ep, 3, 0, 4, 4, 8, 0.0, 1_000_000);
        assert!(
            res.cycles.is_empty(),
            "node-repeating walk must not be emitted"
        );
    }

    #[test]
    fn top_k_respected_and_sorted() {
        // Two disjoint 3-cycles through hub 0 with different profits.
        let (w, ep) = graph(
            5,
            &[
                (0, 1, 0.02_f64.ln_1p(), 10),
                (1, 2, 0.02_f64.ln_1p(), 11),
                (2, 0, 0.02_f64.ln_1p(), 12),
                (0, 3, 0.03_f64.ln_1p(), 20),
                (3, 4, 0.03_f64.ln_1p(), 21),
                (4, 0, 0.03_f64.ln_1p(), 22),
            ],
        );
        let res = find_simple_cycles(&w, &ep, 5, 0, 3, 3, 1, 0.0, 1_000_000);
        assert_eq!(res.cycles.len(), 1);
        assert_eq!(res.cycles[0].nodes, vec![0, 3, 4, 0], "k=1 keeps the best");
    }

    /// Brute-force reference: enumerate all simple cycles ≤ n small and
    /// compare the oracle's top-k exactly (per PDF §3.1, 300/300 check).
    #[test]
    fn matches_brute_force_on_random_graphs() {
        use std::collections::HashSet as Hs;
        // Deterministic xorshift for reproducibility without extra deps.
        let mut seed = 0x9E3779B97F4A7C15u64;
        let mut rng = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % 1_000_000) as f64 / 1_000_000.0
        };
        for case in 0..120 {
            let n = 3 + (rng() * 4.0) as usize; // 3..=6
            let mut w = vec![f64::NEG_INFINITY; n * n];
            let mut ep = Map::new();
            let mut pool_id = 0u32;
            for u in 0..n {
                for v in 0..n {
                    if u != v && rng() < 0.55 {
                        let wgt = (rng() - 0.42) * 0.06; // mixed signs
                        w[u * n + v] = wgt;
                        ep.insert((u as u32, v as u32), pool_id);
                        pool_id += 1;
                    }
                }
            }
            let l_min = 3usize;
            let l_max = 3 + (rng() * 2.0) as usize; // 3..=4
            let top_k = 1 + (rng() * 4.0) as usize;

            // Brute force: enumerate simple cycles from hub with pools
            // dedup via (u,v) directed-pair set (1 pool per pair here).
            let mut brute: Vec<(Vec<u32>, f64)> = Vec::new();
            let mut nodes = vec![0u32];
            let mut used_pairs: Hs<(u32, u32)> = Hs::new();
            fn rec(
                w: &[f64], n: usize, nodes: &mut Vec<u32>,
                pairs: &mut Hs<(u32, u32)>, l_min: usize, l_max: usize,
                cur: f64, out: &mut Vec<(Vec<u32>, f64)>,
            ) {
                let v = *nodes.last().unwrap() as usize;
                for u in 0..n {
                    let wgt = w[v * n + u];
                    if !wgt.is_finite() {
                        continue;
                    }
                    if u == 0 {
                        let l = nodes.len();
                        if l >= l_min && l <= l_max && !pairs.contains(&(v as u32, 0)) {
                            let mut nn = nodes.clone();
                            nn.push(0);
                            out.push((nn, cur + wgt));
                        }
                    } else if !nodes.contains(&(u as u32))
                        && nodes.len() < l_max
                        && !pairs.contains(&(v as u32, u as u32))
                    {
                        pairs.insert((v as u32, u as u32));
                        nodes.push(u as u32);
                        rec(w, n, nodes, pairs, l_min, l_max, cur + wgt, out);
                        nodes.pop();
                        pairs.remove(&(v as u32, u as u32));
                    }
                }
            }
            rec(&w, n, &mut nodes, &mut used_pairs, l_min, l_max, 0.0, &mut brute);
            brute.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
            brute.truncate(top_k);
            brute.retain(|x| x.1 > 0.0);

            let res = find_simple_cycles(&w, &ep, n, 0, l_min, l_max, top_k, 0.0, 5_000_000);
            let oracle: Vec<f64> = res.cycles.iter().map(|c| c.log_profit).collect();
            let expected: Vec<f64> = brute.iter().map(|x| x.1).collect();
            assert_eq!(
                oracle, expected,
                "case {case}: oracle top-k ≠ brute force\nw={:?}\nep={:?}\nl={l_min}..{l_max} k={top_k}",
                w, ep
            );
        }
    }

    #[test]
    fn expansion_budget_marks_truncated() {
        let (w, ep) = graph(
            4,
            &[
                (0, 1, 0.01_f64.ln_1p(), 1),
                (1, 2, 0.01_f64.ln_1p(), 2),
                (2, 0, 0.01_f64.ln_1p(), 3),
                (0, 2, 0.01_f64.ln_1p(), 4),
                (2, 3, 0.01_f64.ln_1p(), 5),
                (3, 0, 0.01_f64.ln_1p(), 6),
            ],
        );
        let res = find_simple_cycles(&w, &ep, 4, 0, 3, 8, 8, -1.0, 2);
        assert!(res.truncated, "budget=2 must truncate");
    }
}
