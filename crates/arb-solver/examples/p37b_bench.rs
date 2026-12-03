//! P3.7b — MILP vs tropical fallback microbenchmark.
//!
//! Runs on Frankfurt (and on any dev box) with:
//!
//!     cargo run --release -p arb-solver --example p37b_bench
//!
//! Why an example and not a `criterion` bench:
//!
//!   * We only need millisecond resolution — `Instant::now()` is enough.
//!   * Avoids pulling ~50 dev-deps (criterion, plotters, rayon, …) into the
//!     workspace just for one solver bench.
//!   * Deterministic output format (one CSV-like block per scenario) is
//!     easier to paste into the STATUS changelog than criterion's HTML.
//!
//! What we measure (cold-cache included, warm-up excluded):
//!
//!   1. `solve_mip` (no timeout, baseline) for N ∈ {10, 50, 100, 500}
//!   2. `solve_mip_with_timeout` with `time_limit_ms = 50` for the same N
//!   3. `solve_mip_with_timeout` with `time_limit_ms = 2` (aggressive → forces
//!      the tropical top-1 fallback on large N)
//!   4. `tropical_top1_fallback` alone for N ∈ {100, 500, 1000}
//!
//! No-degradation guarantee: this example is dev-only. It never runs in
//! production and never touches the pipeline's submission path.

use arb_solver::{
    select_portfolio_01, solve_mip, solve_mip_with_timeout, tropical_top1_fallback, CycleInput,
    PortfolioCandidate,
};
use std::time::Instant;

// ──────────────────────────────────────────────────────────────
// Synthetic candidate generator
// ──────────────────────────────────────────────────────────────

/// Produce `n` synthetic candidates with a stable pseudo-random-but-seeded
/// profile so successive bench runs are comparable across machines.
///
/// Profile (roughly matches what the live tropical layer emits at mainnet
/// pool sizes):
///
///   * `alpha` in [0.5, 5] %
///   * `beta`  in [0.1, 0.6] %
///   * `gamma` in [1, 8] μSOL (tip + priority fee)
///   * `depth` in [0.05, 10] SOL
///   * `latency_ms` in [0.2, 1.8] ms
fn make_candidates(n: usize) -> Vec<CycleInput> {
    // Tiny LCG — deterministic, fast, no `rand` dep needed.
    let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut next_u64 = || {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        state
    };
    let mut next_uniform = || (next_u64() as f64) / (u64::MAX as f64);

    (0..n)
        .map(|i| CycleInput {
            id: i,
            alpha: 0.005 + next_uniform() * 0.045,   // 0.5 – 5 %
            beta: 0.001 + next_uniform() * 0.005,    // 0.1 – 0.6 %
            gamma: 1e-6 + next_uniform() * 7e-6,     // 1 – 8 μSOL
            depth: 0.05 + next_uniform() * 9.95,     // 0.05 – 10 SOL
            latency_ms: 0.2 + next_uniform() * 1.6,  // 0.2 – 1.8 ms
            path: vec![0, 1, 2, 0],
        })
        .collect()
}

// ──────────────────────────────────────────────────────────────
// Timing harness
// ──────────────────────────────────────────────────────────────

struct Stats {
    n_iter: usize,
    min_ms: f64,
    p50_ms: f64,
    p95_ms: f64,
    p99_ms: f64,
    max_ms: f64,
    mean_ms: f64,
}

fn stats_from(samples: &mut Vec<f64>) -> Stats {
    let n_iter = samples.len();
    samples.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let pct = |p: f64| samples[((n_iter as f64 * p) as usize).min(n_iter - 1)];
    Stats {
        n_iter,
        min_ms: samples[0],
        p50_ms: pct(0.50),
        p95_ms: pct(0.95),
        p99_ms: pct(0.99),
        max_ms: samples[n_iter - 1],
        mean_ms: samples.iter().sum::<f64>() / n_iter as f64,
    }
}

fn print_row(label: &str, s: &Stats) {
    println!(
        "  {:<48} n={:>4}  min={:>7.3}  p50={:>7.3}  p95={:>7.3}  p99={:>7.3}  max={:>7.3}  mean={:>7.3}",
        label, s.n_iter, s.min_ms, s.p50_ms, s.p95_ms, s.p99_ms, s.max_ms, s.mean_ms
    );
}

/// Run `f` `warmup` times (discarded), then `iters` more times, returning
/// per-iteration ms timings.
fn bench<F: FnMut()>(warmup: usize, iters: usize, mut f: F) -> Stats {
    for _ in 0..warmup {
        f();
    }
    let mut samples = Vec::with_capacity(iters);
    for _ in 0..iters {
        let t0 = Instant::now();
        f();
        samples.push(t0.elapsed().as_secs_f64() * 1_000.0);
    }
    stats_from(&mut samples)
}

// ──────────────────────────────────────────────────────────────
// Scenarios
// ──────────────────────────────────────────────────────────────

const BUDGET: f64 = 10.0;
const MAX_SIMUL: usize = 3;
const MIN_PROFIT: f64 = 1e-4;
const LATENCY_BUDGET_MS: f64 = 5.0;

fn main() {
    println!("P3.7b — MILP vs tropical fallback microbenchmark");
    println!("Build profile: {}",
        if cfg!(debug_assertions) { "DEBUG (expect slow)" } else { "release" }
    );
    println!(
        "Budget={:.1} SOL  max_simul={}  min_profit={:.0e}  latency_budget={} ms",
        BUDGET, MAX_SIMUL, MIN_PROFIT, LATENCY_BUDGET_MS
    );
    println!();

    // 1) Baseline MILP (no timeout) — the production path until P3.7-bis.
    println!("═══ 1) solve_mip (no timeout, baseline) ═══");
    for &n in &[10usize, 50, 100, 500] {
        let candidates = make_candidates(n);
        let s = bench(5, 50, || {
            let _ = solve_mip(&candidates, BUDGET, MAX_SIMUL, MIN_PROFIT, LATENCY_BUDGET_MS);
        });
        print_row(&format!("solve_mip N={}", n), &s);
    }
    println!();

    // 2) Wrapped MILP with generous 50 ms deadline — P3.7-bis's nominal path.
    println!("═══ 2) solve_mip_with_timeout, 50 ms deadline (prod-default) ═══");
    for &n in &[10usize, 50, 100, 500] {
        let candidates = make_candidates(n);
        let s = bench(5, 50, || {
            let _ = solve_mip_with_timeout(
                &candidates, BUDGET, MAX_SIMUL, MIN_PROFIT, LATENCY_BUDGET_MS, 50.0,
            );
        });
        print_row(&format!("solve_mip_with_timeout(50ms) N={}", n), &s);
    }
    println!();

    // 3) Aggressive 2 ms deadline — designed to force the tropical fallback
    //    on the 500-candidate case; validates the fallback path latency.
    println!("═══ 3) solve_mip_with_timeout, 2 ms deadline (fallback path) ═══");
    for &n in &[10usize, 50, 100, 500] {
        let candidates = make_candidates(n);
        let mut fallback_count = 0usize;
        let mut optimal_count = 0usize;
        let s = bench(5, 50, || {
            let r = solve_mip_with_timeout(
                &candidates, BUDGET, MAX_SIMUL, MIN_PROFIT, LATENCY_BUDGET_MS, 2.0,
            );
            if r.status == "timeout_fallback" {
                fallback_count += 1;
            } else {
                optimal_count += 1;
            }
        });
        print_row(
            &format!(
                "solve_mip_with_timeout(2ms) N={} [fallback={}/{}]",
                n, fallback_count, fallback_count + optimal_count
            ),
            &s,
        );
    }
    println!();

    // 4) Pure tropical fallback for reference — this is the floor we pay
    //    when the MILP times out and the system goes into "don't miss this
    //    slot" mode.
    println!("═══ 4) tropical_top1_fallback (pure reference) ═══");
    for &n in &[100usize, 500, 1000] {
        let candidates = make_candidates(n);
        let s = bench(5, 100, || {
            // Signature: (candidates, budget, min_profit). The fallback doesn't
            // enforce C8 (latency budget) — by design it returns at most one
            // cycle, so latency is bounded by that single cycle's `latency_ms`.
            let _ = tropical_top1_fallback(&candidates, BUDGET, MIN_PROFIT);
        });
        print_row(&format!("tropical_top1_fallback N={}", n), &s);
    }
    println!();

    // 5) Post-sizing pure 0-1 Set-Packing Clique Portfolio Optimizer
    //    (`select_portfolio_01`) — both contended pool-clique MIP and O(M) fast-path.
    println!("═══ 5) select_portfolio_01 (0-1 Set-Packing Clique MIP & fast-path) ═══");
    for &m in &[16usize, 32, 64, 128] {
        let mut state: u64 = 0xD1B5_4A32_D192_ED03 ^ (m as u64);
        let mut next_u64 = || {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            state
        };
        let n_pools = (m / 2).max(4);
        let contended: Vec<PortfolioCandidate> = (0..m)
            .map(|i| {
                let u1 = (next_u64() as f64) / (u64::MAX as f64);
                let u2 = (next_u64() as f64) / (u64::MAX as f64);
                let p_a = (next_u64() as usize) % n_pools;
                let p_b = (p_a + 1 + ((next_u64() as usize) % (n_pools - 1))) % n_pools;
                PortfolioCandidate {
                    index: i,
                    id: i,
                    q_sol: 1.5 + u1 * 6.5,
                    pnl_net_sol: 0.0005 + u2 * 0.025,
                    latency_ms: 80.0 + ((i % 4) as f64) * 10.0,
                    pools: vec![format!("pool_{p_a}"), format!("pool_{p_b}")],
                }
            })
            .collect();
        let s = bench(5, 100, || {
            let _ = select_portfolio_01(&contended, 25.0, 4, 200.0, 50.0, 0.0);
        });
        print_row(&format!("select_portfolio_01(contended) M={}", m), &s);

        let disjoint: Vec<PortfolioCandidate> = contended
            .iter()
            .enumerate()
            .map(|(i, c)| PortfolioCandidate {
                pools: vec![format!("uniq_pool_{i}")],
                q_sol: 2.0,
                ..c.clone()
            })
            .collect();
        let s_fast = bench(5, 100, || {
            let _ = select_portfolio_01(&disjoint, 25.0, 4, 200.0, 50.0, 0.0);
        });
        print_row(&format!("select_portfolio_01(fast_path) M={}", m), &s_fast);
    }
    println!();

    println!("Done. These numbers feed P3.7b/Gate G3 latency budget (SLO-C8).");
}
