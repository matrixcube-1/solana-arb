"""In-RAM "Dynamite" sabotage verification engine (42 mutants, zero disk writes)."""

from __future__ import annotations

import re

from .chain_graph import run_chain_graph_probes
from .models import (
    DynamiteResult,
    DynamiteSummary,
    Finding,
    InMemoryRepoSnapshot,
    MutantSpec,
    ProofResult,
    RustSyntaxIR,
)
from .rust_parser import parse_snapshot
from .scope_arity import run_scope_arity_probes
from .survival_rules import run_survival_probes
from .wire_parity import run_wire_parity_probes
from .z3_proofs import run_formal_proofs


def _sub_once(src: str, target: str, replacement: str) -> str:
    if target not in src:
        return src
    return src.replace(target, replacement, 1)


def _re_sub_once(src: str, pattern: str, replacement: str) -> str:
    out, n = re.subn(pattern, replacement, src, count=1)
    return out if n > 0 else src


def build_mutants() -> list[MutantSpec]:
    return [
        MutantSpec(
            "DYN-01",
            "E2",
            "crates/arb-b2b-engine/src/client_tx_decoder.rs",
            ("V-E2.1",),
            "Drop 6th arg `None` in `decode_client_swap_bytes_with_alts_and_store` delegation",
            lambda s: _re_sub_once(
                s,
                r"decode_client_swap_bytes_with_alts_and_store\s*\(\s*raw_bytes,\s*universe,\s*wsol_mint,\s*usdc_mint,\s*known_alts,\s*None,?\s*\)",
                "decode_client_swap_bytes_with_alts_and_store(raw_bytes, universe, wsol_mint, usdc_mint, known_alts)",
            ),
        ),
        MutantSpec(
            "DYN-02",
            "E2",
            "crates/arb-b2b-engine/src/blackbox_v0.rs",
            ("V-E2.2",),
            "Inject unbound `undeclared_stage_dyn.min_gross_profit_lamports` in `build_synthetic_preblock_victim_v0`",
            lambda s: _sub_once(
                s,
                "let batch = decode_client_swaps_option_b_with_alts_and_store(",
                "let _ = undeclared_stage_dyn.min_gross_profit_lamports;\n    let batch = decode_client_swaps_option_b_with_alts_and_store(",
            ),
        ),
        MutantSpec(
            "DYN-03",
            "E2",
            "crates/arb-b2b-engine/src/blackbox_v0.rs",
            ("V-E2.1",),
            "Add unpropagated parameter `_dyn_extra: u8` to `build_synthetic_preblock_victim_v0_from_batch`",
            lambda s: _re_sub_once(
                s,
                r"(pub fn build_synthetic_preblock_victim_v0_from_batch\([\s\S]{0,450}?array_radius: i32,)\r?\n(\) -> Option<\()",
                r"\1\n    _dyn_extra: u8,\n\2",
            ),
        ),
        MutantSpec(
            "DYN-04",
            "E1",
            "src/bin/frankfurt_b2b_engine.rs",
            ("V-E1.2",),
            "Inject early `continue;` right after `drain_and_commit_geyser_updates` in `BrainWake::Shred`",
            lambda s: _sub_once(
                s,
                "let shred_outbound_armed = dry_run",
                "if cfg!(unix) { continue; }\n                                let shred_outbound_armed = dry_run",
            ),
        ),
        MutantSpec(
            "DYN-05",
            "E1",
            "src/bin/frankfurt_b2b_engine.rs",
            ("V-E1.2",),
            "Delete `mark_shred_dirty_guarded` epilogue inside `BrainWake::Shred(DecodedSwap)`",
            lambda s: _re_sub_once(
                s,
                r"mark_shred_dirty_guarded\(\s*&dirty_ing,\s*&st_ro,\s*&writable_watched,\s*shred_slot,\s*shred_sig8_u64,\s*\);",
                "// mutated_out",
            ),
        ),
        MutantSpec(
            "DYN-06",
            "E7",
            "src/bin/frankfurt_b2b_engine.rs",
            ("V-E7.1",),
            "Mutate `>= max_per_slot` to `> max_per_slot` inside `slot_tx_budget_exhausted`",
            lambda s: _sub_once(
                s,
                "(cur >> 16) == slot && ((cur & 0xFFFF) as u32) >= max_per_slot",
                "(cur >> 16) == slot && ((cur & 0xFFFF) as u32) > max_per_slot",
            ),
        ),
        MutantSpec(
            "DYN-07",
            "E7",
            "src/bin/frankfurt_b2b_engine.rs",
            ("V-E7.1",),
            "Bypass `try_claim_slot_tx_budget` calls before `submit_erpc_swqos_and_record`",
            lambda s: re.sub(r"(?<!fn )\btry_claim_slot_tx_budget\(", "_dyn_bypass_budget(", s),
        ),
        MutantSpec(
            "DYN-08",
            "E9",
            "src/bin/frankfurt_b2b_engine.rs",
            ("V-E9.1",),
            "Remove `infl_rec.fetch_sub(1` from reconciler 150-slot TTL expiry",
            lambda s: _re_sub_once(
                s,
                r"(if let Some\(it\) = inflight\.remove\(&s\) \{\s*)infl_rec\.fetch_sub\(1, Ordering::Relaxed\);",
                r"\1// dyn skipped infl_rec.fetch_sub",
            ),
        ),
        MutantSpec(
            "DYN-09",
            "E9",
            "crates/arb-ofa-b2b/src/ws_b2b.rs",
            ("V-E9.1",),
            "Remove `parsed.deadline_ms == Some(0)` pre-solve guard in `ws_b2b.rs`",
            lambda s: _sub_once(
                s,
                "if parsed.deadline_ms == Some(0) {\n                    continue;\n                }",
                "// dyn deadline_0 removed",
            ),
        ),
        MutantSpec(
            "DYN-10",
            "E1",
            "crates/arb-network/src/grpc_stream.rs",
            ("V-E1.3",),
            "Hold new `TokioMutex` guard across `yield_now().await` in `grpc_stream.rs`",
            lambda s: _sub_once(
                s,
                "let mut delay = Duration::from_millis(1000);",
                "if let Some(ref vault_feed_dyn) = vault_feed { let _dyn_lock = vault_feed_dyn.lock().await; tokio::task::yield_now().await; }\n    let mut delay = Duration::from_millis(1000);",
            ),
        ),
        MutantSpec(
            "DYN-11",
            "E1",
            "crates/arb-network/src/leader_schedule.rs",
            ("V-E1.3",),
            "Hold `addrs_cache.lock().await` across `tokio::task::yield_now().await` in `leader_schedule.rs`",
            lambda s: _sub_once(
                s,
                "let sem = Arc::new(tokio::sync::Semaphore::new(64));",
                "let _dyn_ac = addrs_cache.lock().await;\n    let sem = Arc::new(tokio::sync::Semaphore::new(64));\n    tokio::task::yield_now().await;",
            ),
        ),
        MutantSpec(
            "DYN-12",
            "E1",
            "crates/arb-network/src/shred_entries.rs",
            ("V-E1.1",),
            "Drop `PUMPSWAP_PROGRAM` from `dex_program_filter()`",
            lambda s: _sub_once(
                s,
                "arb_dex_parsers::PUMPSWAP_PROGRAM,",
                "// removed pumpswap",
            ),
        ),
        MutantSpec(
            "DYN-13",
            "E3",
            "crates/arb-dex-parsers/src/lib.rs",
            ("V-E3.1",),
            "Drop `ORCA_WHIRLPOOL_PROGRAM` arm in `is_deactivated_or_zero_liquidity_pool`",
            lambda s: _sub_once(
                s,
                "ORCA_WHIRLPOOL_PROGRAM => {",
                "\"DISABLED_ORCA\" => {",
            ),
        ),
        MutantSpec(
            "DYN-14",
            "E3",
            "crates/arb-quote-exact/src/store.rs",
            ("V-E3.1",),
            "Remove `RaydiumCpmm` variant from `AccountStore::Venue`",
            lambda s: _sub_once(
                s,
                "pub enum Venue {\n    RaydiumV4,\n    RaydiumCpmm,",
                "pub enum Venue {\n    RaydiumV4,",
            ),
        ),
        MutantSpec(
            "DYN-15",
            "E3",
            "crates/arb-quote-exact/src/store.rs",
            ("V-E3.2",),
            "Replace `get_at_slot` with unpinned `self.get` inside `build_at_slot_inner_ro`",
            lambda s: _re_sub_once(
                s,
                r"(fn build_at_slot_inner_ro[\s\S]{0,1500}?)get_at_slot\(",
                r"\1get(",
            ),
        ),
        MutantSpec(
            "DYN-16",
            "E3",
            "src/bin/frankfurt_b2b_engine.rs",
            ("V-E3.3",),
            "Move `retain_tracked` before `uni_cur.store` in `GraphCurator`",
            lambda s: _sub_once(
                s,
                "uni_cur.store(Arc::clone(&staged_snap));",
                "store_cur.write().retain_tracked(&active_bytes);\n                                uni_cur.store(Arc::clone(&staged_snap));",
            ),
        ),
        MutantSpec(
            "DYN-17",
            "E3",
            "crates/arb-network/src/grpc_stream.rs",
            ("V-E3.4",),
            "Remove `orca_tick_spacing` bounded eviction",
            lambda s: s.replace("orca_tick_spacing.retain(", "// dyn skip retain(").replace(
                "orca_tick_spacing.clear();", "// dyn skip clear;"
            ),
        ),
        MutantSpec(
            "DYN-18",
            "E9",
            "crates/arb-gate/src/risk_manager.rs",
            ("V-E9.3",),
            "Strip `circuit_breaker_tripped` check inside `RiskManager::can_trade`",
            lambda s: _re_sub_once(
                s,
                r"(pub fn can_trade[\s\S]{0,400}?)self\.circuit_breaker_tripped",
                r"\1false",
            ),
        ),
        MutantSpec(
            "DYN-19",
            "E9",
            "src/bin/frankfurt_b2b_engine.rs",
            ("V-E9.3",),
            "Strip `rm.set_hard_circuit_breaker` enforcement at boot",
            lambda s: _sub_once(
                s,
                "rm.set_hard_circuit_breaker(",
                "// rm.set_hard_circuit_breaker(",
            ),
        ),
        MutantSpec(
            "DYN-20",
            "E9",
            "src/bin/frankfurt_b2b_engine.rs",
            ("V-E9.2",),
            "Inject second speculative `item.expected_net_raw as i64` fallback in USDC settle path",
            lambda s: _sub_once(
                s,
                "realized_net_usdc_micro: 0,",
                "realized_net_usdc_micro: item.expected_net_raw as i64,",
            ),
        ),
        MutantSpec(
            "DYN-21",
            "E7",
            "crates/arb-config/src/lib.rs",
            ("V-E7.3",),
            "Remove `self.b2b.ofa.validate_ready` inside `AppConfig::validate_live_ready`",
            lambda s: _sub_once(
                s,
                "self.b2b.ofa.validate_ready(self.execution.dry_run)?;",
                "// dyn removed b2b.ofa.validate_ready",
            ),
        ),
        MutantSpec(
            "DYN-22",
            "E7",
            "src/bin/frankfurt_b2b_engine.rs",
            ("V-E7.3",),
            "Hardcode `max_leader_rtt_ms = 999` overriding Frankfurt config",
            lambda s: _sub_once(
                s,
                "let max_leader_rtt_ms =",
                "let max_leader_rtt_ms = 999; let _orig_max_leader_rtt_ms =",
            ),
        ),
        MutantSpec(
            "DYN-23",
            "E4",
            "crates/arb-b2b-engine/src/exact_int_solver.rs",
            ("V-E4.1",),
            "Inject `as f64` float cast inside `exact_int_solver.rs`",
            lambda s: _sub_once(
                s,
                "fn opp_meets_min_gross_floor(",
                "fn _dyn_bad_float(v: u64) -> u64 { (v as f64) as u64 }\nfn opp_meets_min_gross_floor(",
            ),
        ),
        MutantSpec(
            "DYN-24",
            "E4",
            "crates/arb-quote-exact/src/cp.rs",
            ("V-E4.1",),
            "Inject float constant `0.0025` inside `arb-quote-exact/src/cp.rs`",
            lambda s: _sub_once(
                s,
                "pub fn from_accounts(",
                "fn _dyn_fee_cp() { let _f: f64 = 0.0025; }\n    pub fn from_accounts(",
            ),
        ),
        MutantSpec(
            "DYN-25",
            "E5",
            "crates/arb-svm-sim/src/lib.rs",
            ("V-E5.1", "Z3-P7"),
            "Revert `last_clock` to 2-tuple `(i64, u64)` dropping `clk.slot`",
            lambda s: _sub_once(
                s,
                "last_clock: Mutex<(u64, i64, u64)>",
                "last_clock: Mutex<(i64, u64)>",
            ),
        ),
        MutantSpec(
            "DYN-26",
            "E5",
            "src/bin/frankfurt_b2b_engine.rs",
            ("V-E5.2",),
            "Bypass `simulate_v0_with_preblock_victim_from_store` in `BrainWake::Shred`",
            lambda s: s.replace(".simulate_v0_with_preblock_victim_from_store(", "._dyn_disabled_sim("),
        ),
        MutantSpec(
            "DYN-27",
            "E5",
            "crates/arb-svm-sim/src/lib.rs",
            ("V-E5.3",),
            "Remove `synced_guard.remove` CoW rollback cleanup in `simulate_v0_internal`",
            lambda s: s.replace("synced_guard.remove(&pk);", "// dyn skip rollback remove").replace(
                "synced_guard.remove(pk);", "// dyn skip rollback remove"
            ),
        ),
        MutantSpec(
            "DYN-28",
            "E6",
            "crates/arb-pinocchio-router/src/wire.rs",
            ("V-E6.1", "Z3-P4"),
            "Desync on-chain `HEADER_LEN` from `28` to `32`",
            lambda s: _sub_once(s, "pub const HEADER_LEN: usize = 28;", "pub const HEADER_LEN: usize = 32;"),
        ),
        MutantSpec(
            "DYN-29",
            "E6",
            "crates/arb-pinocchio-router/src/wire.rs",
            ("V-E6.1",),
            "Change `ERR_KAMINO_REPAY_SHORTFALL` from `0x301` to `0x302`",
            lambda s: _sub_once(
                s,
                "pub const ERR_KAMINO_REPAY_SHORTFALL: u32 = 0x301;",
                "pub const ERR_KAMINO_REPAY_SHORTFALL: u32 = 0x302;",
            ),
        ),
        MutantSpec(
            "DYN-30",
            "E6",
            "crates/arb-executor/src/pinocchio_router.rs",
            ("V-E6.1", "Z3-P4"),
            "Set `MAX_ROUTER_UNIQUE_ACCOUNTS = 300` (> 255 u8 overflow)",
            lambda s: _sub_once(
                s,
                "pub const MAX_ROUTER_UNIQUE_ACCOUNTS: usize = 96;",
                "pub const MAX_ROUTER_UNIQUE_ACCOUNTS: usize = 300;",
            ),
        ),
        MutantSpec(
            "DYN-31",
            "E6",
            "crates/arb-b2b-engine/src/blackbox_v0.rs",
            ("V-E6.3",),
            "Hardcode `borrow_ix_index = 2` instead of `u8::try_from(ixs.len())`",
            lambda s: _re_sub_once(
                s,
                r"let\s+borrow_ix_index\s*(?::\s*u8\s*)?=\s*u8::try_from\s*\(\s*ixs\.len\s*\(\s*\)\s*\)",
                "let borrow_ix_index: u8 = 2; let _ignored = u8::try_from(0usize)",
            ),
        ),
        MutantSpec(
            "DYN-32",
            "E6",
            "crates/arb-b2b-engine/src/blackbox_v0.rs",
            ("V-E6.4", "Z3-P5"),
            "Inject inline `close_account` on `out_atas` in `compile_v0_message_with_cache`",
            lambda s: _sub_once(
                s,
                "if inline_close_wsol_ata && !use_own_wsol && &opp.borrow_mint == wsol_mint {",
                "let _dyn_c = spl_token::instruction::close_account(&out_atas[0]); if inline_close_wsol_ata && !use_own_wsol && &opp.borrow_mint == wsol_mint {",
            ),
        ),
        MutantSpec(
            "DYN-33",
            "E8",
            "crates/arb-pinocchio-router/src/router.rs",
            ("V-E8.1", "V-E8.2"),
            "Strip `ERR_SLIPPAGE_BELOW_MIN_DELTA` and inject `.unwrap()` inside `execute_with_invoker`",
            lambda s: _sub_once(
                s,
                "ProgramError::Custom(ERR_SLIPPAGE_BELOW_MIN_DELTA)",
                "Some(ERR_SLIPPAGE_BELOW_MIN_DELTA).map(ProgramError::Custom).unwrap()",
            ),
        ),
        MutantSpec(
            "DYN-34",
            "E2",
            "crates/arb-b2b-engine/src/blackbox_v0.rs",
            ("V-E2.4",),
            "Inject forbidden Jupiter v6 aggregator ID `JUP6LkbZbjS1jKKwapdHNy74zcZ3tLUZoi5QNyVTaV4`",
            lambda s: _sub_once(
                s,
                "fn compile_v0_message_with_cache(",
                'const _DYN_JUP6: &str = "JUP6LkbZbjS1jKKwapdHNy74zcZ3tLUZoi5QNyVTaV4";\nfn compile_v0_message_with_cache(',
            ),
        ),
        MutantSpec(
            "DYN-35",
            "E6",
            "crates/arb-b2b-engine/src/blackbox_v0.rs",
            ("V-E6.5",),
            "Strip `orig_usdc_base` cross-asset fee bleed guard in `clamp_solver_config_to_live_kamino_state`",
            lambda s: s.replace("orig_usdc_base", "_dyn_bleed_fee"),
        ),
        MutantSpec(
            "DYN-36",
            "E7",
            "src/bin/frankfurt_b2b_engine.rs",
            ("V-E7.5",),
            "Drop `edge.trim_end_matches('/') != primary_norm` check in `resolve_failover_rpc_url_with_edge_key`",
            lambda s: _sub_once(
                s,
                "if edge.trim_end_matches('/') != primary_norm {",
                "if true {",
            ),
        ),
        MutantSpec(
            "DYN-37",
            "E7",
            "src/bin/frankfurt_b2b_engine.rs",
            ("V-E7.6",),
            "Strip `validate_live_outbound_rails` call at live boot (0-rail silent start)",
            lambda s: re.sub(r"(?<!fn )\bvalidate_live_outbound_rails\(", "_dyn_skip_rails(", s),
        ),
        MutantSpec(
            "DYN-38",
            "E7",
            "crates/arb-network/src/leader_schedule.rs",
            ("V-E7.6",),
            "Break `EPOLLET` `ErrorKind::WouldBlock` drain loop inside `probe_icmp_rtt_us`",
            lambda s: _sub_once(
                s,
                "std::io::ErrorKind::WouldBlock",
                "std::io::ErrorKind::Other",
            ),
        ),
        MutantSpec(
            "DYN-39",
            "E7",
            "crates/arb-rt/src/lib.rs",
            ("V-E7.6",),
            "Remove `touch_pages(rem_pages)` tail/small-stack prefault inside `prefault_stack`",
            lambda s: s.replace("touch_pages(rem_pages)", "let _ = rem_pages"),
        ),
        MutantSpec(
            "DYN-40",
            "E10",
            "src/bin/frankfurt_b2b_engine.rs",
            ("V-E10.4",),
            "Remove `usdc_mint` from `#E2` dust ATA reaper `protected_hub_mints`",
            lambda s: _sub_once(
                s,
                "let protected_hub_mints = [wsol_mint, usdc_mint];",
                "let protected_hub_mints = [wsol_mint];",
            ),
        ),
        MutantSpec(
            "DYN-41",
            "E10",
            "src/bin/frankfurt_b2b_engine.rs",
            ("V-E10.5", "Z3-P10"),
            "Strip `compute_e8_wsol_reserve_lamports` and `own_wsol_hyg.fetch_min` in `#E8` rebalancer",
            lambda s: _sub_once(
                _sub_once(
                    s,
                    "let e8_wsol_reserve = compute_e8_wsol_reserve_lamports(",
                    "let e8_wsol_reserve = 5_000_000; let _dyn_e8 = (",
                ),
                "own_wsol_hyg.fetch_min(",
                "let _ = (",
            ),
        ),
        MutantSpec(
            "DYN-42",
            "E10",
            "src/bin/frankfurt_b2b_engine.rs",
            ("V-E10.5", "Z3-P10"),
            "Bypass `plan_affordable_alt_batch` solvency truncation in ALT worker",
            lambda s: re.sub(r"(?<!fn )\bplan_affordable_alt_batch\(", "_dyn_skip_alt_plan(", s),
        ),
    ]


def collect_all_findings(ir: RustSyntaxIR, snapshot: InMemoryRepoSnapshot) -> list[Finding]:
    findings: list[Finding] = []
    findings.extend(run_scope_arity_probes(ir))
    findings.extend(run_chain_graph_probes(ir))
    findings.extend(run_survival_probes(ir, snapshot))
    findings.extend(run_wire_parity_probes(ir))
    return findings


def run_dynamite(
    base_snapshot: InMemoryRepoSnapshot,
    base_findings: list[Finding],
    base_proofs: list[ProofResult],
    use_z3: bool = False,
) -> DynamiteSummary:
    sha_before = base_snapshot.tree_sha256()
    base_sigs = {f.signature() for f in base_findings}
    base_proof_map = {p.proof_id: p.status for p in base_proofs}

    mutants = build_mutants()
    results: list[DynamiteResult] = []
    blind_spots: list[str] = []

    for mut in mutants:
        orig_src = base_snapshot.get(mut.rel_path)
        if orig_src is None:
            results.append(
                DynamiteResult(
                    mutant_id=mut.mutant_id,
                    stage=mut.stage,
                    rel_path=mut.rel_path,
                    target_probes=mut.target_probes,
                    description=mut.description,
                    killed=False,
                    mutation_applied=False,
                    triggered_by=(),
                    detail=f"Target file missing: {mut.rel_path}",
                )
            )
            blind_spots.append(mut.mutant_id)
            continue

        mut_src = mut.mutate_fn(orig_src)
        if mut_src == orig_src:
            results.append(
                DynamiteResult(
                    mutant_id=mut.mutant_id,
                    stage=mut.stage,
                    rel_path=mut.rel_path,
                    target_probes=mut.target_probes,
                    description=mut.description,
                    killed=False,
                    mutation_applied=False,
                    triggered_by=(),
                    detail="Mutation pattern did not match target source (no-op)",
                )
            )
            blind_spots.append(mut.mutant_id)
            continue

        mut_snapshot = base_snapshot.with_override(mut.rel_path, mut_src)
        mut_ir = parse_snapshot(mut_snapshot)
        mut_findings = collect_all_findings(mut_ir, mut_snapshot)
        mut_sigs = {f.signature() for f in mut_findings}
        new_findings = mut_sigs - base_sigs

        # Check newly appearing findings matching target_probes
        triggered: list[str] = []
        for f_sig in sorted(new_findings):
            if f_sig[0] in mut.target_probes:
                triggered.append(f"{f_sig[0]}@{f_sig[1]}:{f_sig[2]}({f_sig[3]})")

        # Also check proofs flipping to COUNTEREXAMPLE
        if any(tp.startswith("Z3-") for tp in mut.target_probes):
            mut_proofs = run_formal_proofs(mut_ir, use_z3=use_z3)
            for p in mut_proofs:
                if (
                    p.proof_id in mut.target_probes
                    and p.status == "COUNTEREXAMPLE"
                    and base_proof_map.get(p.proof_id) != "COUNTEREXAMPLE"
                ):
                    triggered.append(f"{p.proof_id}->COUNTEREXAMPLE")

        killed = len(triggered) > 0
        if not killed:
            blind_spots.append(mut.mutant_id)
        results.append(
            DynamiteResult(
                mutant_id=mut.mutant_id,
                stage=mut.stage,
                rel_path=mut.rel_path,
                target_probes=mut.target_probes,
                description=mut.description,
                killed=killed,
                mutation_applied=True,
                triggered_by=tuple(triggered),
                detail="KILLED" if killed else f"BLIND-SPOT: none of {mut.target_probes} triggered a new finding",
            )
        )

    sha_after = base_snapshot.tree_sha256()
    killed_count = sum(1 for r in results if r.killed)
    return DynamiteSummary(
        total=len(results),
        killed=killed_count,
        blind_spots=blind_spots,
        results=results,
        sha256_before=sha_before,
        sha256_after=sha_after,
    )
