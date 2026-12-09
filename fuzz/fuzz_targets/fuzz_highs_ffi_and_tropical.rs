#![no_main]

use arbitrary::Arbitrary;
use arb_gate::RiskManager;
use arb_math::{
    amm_slippage_bps, cp_amount_out, cp_log_rate, cp_log_rate_approx, dlmm_active_bin_log_rate,
    NEG_INF,
};
use arb_solver::{
    select_portfolio_01, solve_mip_with_timeout_and_gap, CycleInput, PortfolioCandidate,
};
use arb_tropical::scan_all_lengths;
use libfuzzer_sys::fuzz_target;
use std::collections::HashSet;

#[derive(Arbitrary, Debug)]
struct FfiCandidate {
    q_sol: f64,
    pnl_net_sol: f64,
    latency_ms: f64,
    pool_a: u8,
    pool_b: u8,
}

#[derive(Arbitrary, Debug)]
struct HighsTropicalFuzzInput {
    n_nodes: u8,
    edges: Vec<(u8, u8, f64, f64, f64)>,
    candidates: Vec<FfiCandidate>,
    budget_sol: f64,
    max_simul: u8,
    outcomes: Vec<(bool, f64)>,
}

fuzz_target!(|input: HighsTropicalFuzzInput| {
    let n = usize::from(input.n_nodes % 7) + 2; // 2..=8 nodes
    let mut w = vec![NEG_INF; n * n];
    for &(u, v, rin, rout, fee) in input.edges.iter().take(32) {
        let i = usize::from(u) % n;
        let j = usize::from(v) % n;
        let _ = cp_amount_out(1.0, rin, rout, fee);
        let _ = amm_slippage_bps(1.0, rin, rout, fee);
        let _ = cp_log_rate_approx(rin, rout, fee);
        let _ = dlmm_active_bin_log_rate(u16::from(u), i32::from(v), fee, 9, 6, true);
        let lr = cp_log_rate(0.1, rin, rout, fee);
        if i != j && lr.is_finite() {
            w[i * n + j] = lr.clamp(-10.0, 2.0);
        }
    }
    let cycles = scan_all_lengths(&w, n, 3, 5, 0.0001);
    for c in &cycles {
        assert!(c.log_profit.is_finite());
        assert!(!c.path.is_empty());
    }

    // 2. HiGHS C++ FFI MIP & 0-1 Portfolio selector under ASan
    let pool_tags = ["P0", "P1", "P2", "P3", "P4", "P5", "P6", "P7"];
    let mut pcands = Vec::with_capacity(input.candidates.len().min(14));
    let mut mip_cands = Vec::with_capacity(input.candidates.len().min(14));
    for (idx, fc) in input.candidates.iter().take(14).enumerate() {
        let pa = pool_tags[usize::from(fc.pool_a % 8)].to_string();
        let pb = pool_tags[usize::from(fc.pool_b % 8)].to_string();
        let pools = if pa == pb { vec![pa] } else { vec![pa, pb] };
        let q = if fc.q_sol.is_finite() && fc.q_sol > 0.0 {
            fc.q_sol.clamp(0.01, 100.0)
        } else {
            1.0
        };
        let pnl = if fc.pnl_net_sol.is_finite() {
            fc.pnl_net_sol.clamp(-1.0, 10.0)
        } else {
            0.0
        };
        let lat = if fc.latency_ms.is_finite() && fc.latency_ms >= 0.0 {
            fc.latency_ms.clamp(0.0, 50.0)
        } else {
            1.0
        };
        pcands.push(PortfolioCandidate {
            index: idx,
            id: idx + 1,
            q_sol: q,
            pnl_net_sol: pnl,
            latency_ms: lat,
            pools,
        });
        mip_cands.push(CycleInput {
            id: idx + 1,
            alpha: (pnl / q).clamp(0.0, 0.20),
            beta: 0.00001,
            gamma: 0.0001,
            depth: q,
            latency_ms: lat,
            path: vec![0, (idx as u32 % 5) + 1, 0],
        });
    }

    let budget = if input.budget_sol.is_finite() && input.budget_sol > 0.0 {
        input.budget_sol.clamp(0.01, 1_000.0)
    } else {
        10.0
    };
    let max_simul = usize::from(input.max_simul % 6);

    let sel = select_portfolio_01(&pcands, budget, max_simul, 0.0, f64::INFINITY, -1.0);
    assert!(sel.total_pnl_sol.is_finite());
    assert!(sel.selected_indices.len() <= max_simul);
    let mut used_pools = HashSet::new();
    let mut q_total = 0.0;
    for &idx in &sel.selected_indices {
        let c = &pcands[idx];
        q_total += c.q_sol;
        for p in &c.pools {
            assert!(used_pools.insert(p.as_str()), "Portfolio overlap on pool {p}");
        }
    }
    assert!(q_total <= budget + 1e-5);

    let mip = solve_mip_with_timeout_and_gap(&mip_cands, budget, max_simul, 0.0, f64::INFINITY, 20.0, -1.0);
    for cyc in &mip.cycles {
        assert!(cyc.pnl_net_sol.is_finite());
        assert!(cyc.quantity_sol.is_finite() && cyc.quantity_sol >= 0.0);
    }

    // 3. RiskManager state machine
    let mut rm = RiskManager::new(1.0, 0.1, 3, 1_000);
    rm.set_hard_circuit_breaker(true);
    rm.set_max_daily_loss(0.5);
    rm.set_max_revert_rate_pct(25.0);
    for &(rev, pnl) in input.outcomes.iter().take(24) {
        let safe_pnl = if pnl.is_finite() { pnl.clamp(-1.0, 1.0) } else { -0.01 };
        rm.record_cycle(safe_pnl, (rm.balance() + safe_pnl).max(0.0));
        rm.record_revert_outcome(rev);
        let _ = rm.can_trade();
    }
    let snap = rm.snapshot();
    let _ = RiskManager::restore(&snap, 0.1, 3, 1_000);
});
