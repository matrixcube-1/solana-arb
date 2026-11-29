//! End-to-end regression for BLOCKERS B1 (bang-bang sizing) and B2
//! (no runner-up retry): MILP → resize → AMM gate → runner-up.

use arb_graph::sizing::{plan_attempts, CostModel};
use arb_graph::{EdgeInfo, PoolMathType, PoolReserves};
use arb_solver::{solve_mip, CycleInput};
use std::collections::HashMap;

fn cp_pool(addr: &str, a: &str, b: &str, ra: f64, rb: f64) -> PoolReserves {
    PoolReserves {
        pool_address: addr.into(),
        amm_config: None,
        dex: "raydium_v4".into(),
        token_a_mint: a.into(),
        token_b_mint: b.into(),
        reserve_a: ra,
        reserve_b: rb,
        reserves_normalized: true,
        fee_rate: 0.0025,
        liquidity_usd: 1e6,
        pool_math: PoolMathType::ConstantProduct,
        sqrt_price_x64: None,
        liquidity: None,
        pool_program: String::new(),
        vault_a: None,
        vault_b: None,
        clmm_tick_data: None,
        decimals_a: Some(9),
        decimals_b: Some(9),
        active_id: None,
        bin_step: None,
    }
}

fn edge(pool: &str, reserve_in: f64) -> EdgeInfo {
    EdgeInfo {
        log_rate: 0.0,
        dex: "raydium_v4".into(),
        pool_ref: pool.into(),
        edge_type: 1,
        fee_rate: 0.0025,
        reserve_in,
        synth_hub_idx: None,
    }
}

/// Mirrors `src/main.rs` `amm_gate` with the shipped config (50 bps).
/// [issue #3] skip_cold_start_cycles=false: this test suite exercises the
/// √ slippage proxy path (exact=None is the default in `gate.check`).
/// The production default is `true` (fail-closed); tests that need the
/// proxy must opt back in explicitly.
fn amm_gate() -> arb_gate::PreTradeChecker {
    arb_gate::PreTradeChecker {
        min_levels: 0,
        min_wall_usd: 0.0,
        max_slippage_bps: 50.0,
        flashloan_mode: true,
        skip_cold_start_cycles: false,
        ..Default::default()
    }
}

#[test]
fn milp_sizes_at_depth_gate_rejects_resize_passes() {
    // 2-pool cycle, 8 SOL-deep pools, 1.5% dislocation, budget 10 SOL.
    let pools = [cp_pool("p1", "SOL", "X", 8.0, 800.0), cp_pool("p2", "X", "SOL", 788.0, 8.0)];
    let mints = vec!["SOL".to_string(), "X".to_string()];
    let mut ei = HashMap::new();
    ei.insert((0, 1), edge("p1", 8.0));
    ei.insert((1, 0), edge("p2", 788.0));
    let input = CycleInput {
        id: 0, alpha: 0.010, beta: 0.0009, gamma: 1e-5, depth: 8.0, latency_ms: 80.0, path: vec![0, 1, 0],
    };
    // B1: the linear MILP takes the whole depth.
    let milp = solve_mip(&[input.clone()], 10.0, 4, 0.0, 400.0);
    assert_eq!(milp.cycles.len(), 1);
    assert!((milp.cycles[0].quantity_sol - 8.0).abs() < 1e-6, "bang-bang q = depth");
    let gate = amm_gate();
    let g = gate.check(milp.cycles[0].quantity_sol, 1.0, 0.0, 0.0, 1.0, 1.0, Some(&[]), 0, input.depth);
    assert_eq!(g.reject_code, "AMM_SLIPPAGE_TOO_HIGH", "q = depth → 100 bps > 50 bps");

    // Fix: resize on the curve.
    let cost = CostModel { beta: 0.0009, budget: 10.0, base_fee: 5e-6, tip_floor: 1e-5, tip_share: 0.5, min_profit: 0.0 };
    let plan = plan_attempts(&milp.cycles, &[input.clone()], &mints, &ei, |a| pools.iter().find(|p| p.pool_address == a), &cost, 16);
    assert_eq!(plan.attempts.len(), 1);
    let q = plan.attempts[0].quantity_sol;
    assert!(q > 0.0 && q < 0.5, "q* well inside depth, got {q}");
    assert!(plan.attempts[0].pnl_net_sol > 0.0);
    let g = gate.check(q, 1.0, 0.0, 0.0, 1.0, 1.0, Some(&[]), 0, input.depth);
    assert!(g.passed, "resized size clears the gate, got {}", g.reject_code);
}

#[test]
fn runner_up_tried_after_argmax_rejected() {
    // Two candidates; the higher-PnL one is rejected by a downstream
    // check (e.g. pool already claimed). The walk must reach #2.
    let pools = [
        cp_pool("a1", "SOL", "X", 1_000.0, 100_000.0),
        cp_pool("a2", "X", "SOL", 97_000.0, 1_000.0),
        cp_pool("b1", "SOL", "Y", 1_000.0, 100_000.0),
        cp_pool("b2", "Y", "SOL", 98_500.0, 1_000.0),
    ];
    let mints = vec!["SOL".to_string(), "X".to_string(), "Y".to_string()];
    let mut ei = HashMap::new();
    ei.insert((0, 1), edge("a1", 1_000.0));
    ei.insert((1, 0), edge("a2", 97_000.0));
    ei.insert((0, 2), edge("b1", 1_000.0));
    ei.insert((2, 0), edge("b2", 98_500.0));
    let ci = |id, mid| CycleInput { id, alpha: 0.02, beta: 0.0009, gamma: 1e-5, depth: 1_000.0, latency_ms: 80.0, path: vec![0, mid, 0] };
    let inputs = vec![ci(0, 1), ci(1, 2)];
    let milp = solve_mip(&inputs, 10.0, 1, 0.0, 400.0);
    let cost = CostModel { beta: 0.0009, budget: 10.0, base_fee: 5e-6, tip_floor: 1e-5, tip_share: 0.5, min_profit: 0.0 };
    let plan = plan_attempts(&milp.cycles, &inputs, &mints, &ei, |a| pools.iter().find(|p| p.pool_address == a), &cost, 16);
    assert_eq!(plan.attempts.len(), 2, "runner-up kept in the walk");
    assert_eq!(plan.attempts[0].id, 0);
    let out = arb_solver::sizing::try_in_order(&plan.attempts, 16, |c| {
        if c.id == 0 { Err("H8_POOL_CLAIMED") } else { Ok(c.id) }
    });
    assert_eq!(out.accepted, Some((1, 1)));
}
