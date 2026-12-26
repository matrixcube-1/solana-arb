"""Stages E2, E3, E4, E5, E6, E7, E9 & E10 24/7 survival, config, cache-bound & risk rules."""

from __future__ import annotations

import re

from .models import Finding, InMemoryRepoSnapshot, ParsedFile, RustSyntaxIR


def check_e2_client_alt_hygiene(ir: RustSyntaxIR) -> list[Finding]:
    """V-E2.3: flush_alt_batch must clear per-key unresolved items and clean last_refresh_ms on eviction."""
    findings: list[Finding] = []
    pf = ir.files.get("src/bin/frankfurt_b2b_engine.rs")
    if not pf:
        return findings
    pos = pf.masked_src.find("async fn flush_alt_batch")
    if pos == -1:
        return findings
    win = pf.masked_src[pos : min(len(pf.masked_src), pos + 4500)]
    if "last_refresh_ms.remove" not in win or "seen_attempted.remove" not in win:
        line = pf.offset_to_line(pos)
        findings.append(
            Finding(
                probe_id="V-E2.3",
                stage="E2",
                severity="P1",
                file=pf.rel_path,
                line=line,
                symbol="flush_alt_batch",
                message="`flush_alt_batch` missing per-key `seen_attempted.remove` or `last_refresh_ms.remove`",
            )
        )
    return findings


def check_e3_anti_tearing_and_bounded_caches(ir: RustSyntaxIR) -> list[Finding]:
    """V-E3.2 & V-E3.4: Anti-tearing effective_max_lag/PumpSwap pinning + 24/7 collection bounds."""
    findings: list[Finding] = []

    store_pf = ir.files.get("crates/arb-quote-exact/src/store.rs")
    if store_pf:
        # V-E3.2a: live paths must enforce bounded `effective_live_max_lag` (never map 0 -> u64::MAX on live path)
        has_live_lag = False
        for fd in store_pf.fn_defs:
            if fd.name == "effective_live_max_lag":
                has_live_lag = True
                body = store_pf.masked_src[fd.body_start_byte : fd.body_end_byte]
                if "u64::MAX" in body:
                    findings.append(
                        Finding(
                            probe_id="V-E3.2",
                            stage="E3",
                            severity="P1",
                            file=store_pf.rel_path,
                            line=fd.line,
                            symbol="AccountStore::effective_live_max_lag",
                            message="`effective_live_max_lag` must never return `u64::MAX` on live trading paths",
                            evidence="u64::MAX",
                        )
                    )
        if not has_live_lag:
            findings.append(
                Finding(
                    probe_id="V-E3.2",
                    stage="E3",
                    severity="P1",
                    file=store_pf.rel_path,
                    line=194,
                    symbol="AccountStore::effective_live_max_lag",
                    message="`AccountStore::effective_live_max_lag` missing; live callers fall back to `effective_max_lag(0) -> u64::MAX`",
                    evidence="if config_lag == 0 { u64::MAX }",
                )
            )
        for live_rel in ("crates/arb-b2b-engine/src/blackbox_v0.rs", "src/bin/frankfurt_b2b_engine.rs"):
            lpf = ir.files.get(live_rel)
            if lpf:
                for m in re.finditer(r"\beffective_max_lag\s*\(", lpf.masked_src):
                    if lpf.is_in_test(m.start()):
                        continue
                    line = lpf.offset_to_line(m.start())
                    findings.append(
                        Finding(
                            probe_id="V-E3.2",
                            stage="E3",
                            severity="P1",
                            file=live_rel,
                            line=line,
                            symbol="effective_max_lag",
                            message="Live hot-path calls unbounded `effective_max_lag` instead of bounded `effective_live_max_lag`",
                            evidence=lpf.norm_src.splitlines()[line - 1].strip(),
                        )
                    )
        for fd in store_pf.fn_defs:
            # V-E3.2b: build_*_at_slot* unpinned self.get(...)
            if fd.name.startswith("build_") and "_at_slot" in fd.name:
                body = store_pf.masked_src[fd.body_start_byte : fd.body_end_byte]
                for m in re.finditer(r"\bself\s*\.\s*get\s*\(", body):
                    line = store_pf.offset_to_line(fd.body_start_byte + m.start())
                    findings.append(
                        Finding(
                            probe_id="V-E3.2",
                            stage="E3",
                            severity="P1",
                            file=store_pf.rel_path,
                            line=line,
                            symbol=fd.name,
                            message=f"`{fd.name}` reads account via unpinned `self.get()` instead of `get_at_slot`",
                            evidence=store_pf.norm_src.splitlines()[line - 1].strip(),
                        )
                    )

        # V-E3.4a: AccountStore pda_cache & ext_pda_cache unbounded in 24/7 run
        for cache_name in ("pda_cache", "ext_pda_cache"):
            decl = re.search(rf"\b{cache_name}\s*:", store_pf.masked_src)
            if decl:
                evict_hits = len(re.findall(rf"\b{cache_name}\b[^;]*\.(?:retain|clear|remove|pop)\s*\(", store_pf.masked_src))
                # Also check write().retain / write().clear across newline
                block_evict = re.search(
                    rf"\b{cache_name}\b[\s\S]{{0,120}}\.(?:retain|clear|remove)\s*\(",
                    store_pf.masked_src,
                )
                if evict_hits == 0 and not block_evict:
                    line = store_pf.offset_to_line(decl.start())
                    findings.append(
                        Finding(
                            probe_id="V-E3.4",
                            stage="E3",
                            severity="P1",
                            file=store_pf.rel_path,
                            line=line,
                            symbol=f"AccountStore::{cache_name}",
                            message=f"`AccountStore::{cache_name}` has zero eviction/prune/cap across 24/7 epochs",
                            evidence=store_pf.norm_src.splitlines()[line - 1].strip(),
                        )
                    )

    # V-E3.4b: VaultTracker.balances unbounded
    vt_pf = ir.files.get("crates/arb-network/src/vault_tracker.rs")
    if vt_pf:
        decl = re.search(r"\bbalances\s*:", vt_pf.masked_src)
        if decl and not re.search(r"\b(?:retain|clear|remove|pop_front|truncate)\s*\(", vt_pf.masked_src):
            line = vt_pf.offset_to_line(decl.start())
            findings.append(
                Finding(
                    probe_id="V-E3.4",
                    stage="E3",
                    severity="P1",
                    file=vt_pf.rel_path,
                    line=line,
                    symbol="VaultTracker::balances",
                    message="`VaultTracker::balances` grows unboundedly (`insert` with no eviction/cap)",
                    evidence=vt_pf.norm_src.splitlines()[line - 1].strip(),
                )
            )

    # V-E3.4c: SubstreamsCursorTracker::unfinalized_ring unbounded on finality stall
    reg_pf = ir.files.get("crates/arb-graph-curator/src/dex_registry.rs")
    if reg_pf:
        decl = re.search(r"\bunfinalized_ring\s*:", reg_pf.masked_src)
        if decl and not re.search(r"\bMAX_UNFINALIZED", reg_pf.masked_src):
            line = reg_pf.offset_to_line(decl.start())
            findings.append(
                Finding(
                    probe_id="V-E3.4",
                    stage="E3",
                    severity="P1",
                    file=reg_pf.rel_path,
                    line=line,
                    symbol="SubstreamsCursorTracker::unfinalized_ring",
                    message="`SubstreamsCursorTracker::unfinalized_ring` has no hard capacity cap on stalled finality",
                )
            )

    # V-E3.4d: grpc_stream::orca_tick_spacing MUST have eviction when full
    grpc_pf = ir.files.get("crates/arb-network/src/grpc_stream.rs")
    if grpc_pf:
        pos = grpc_pf.masked_src.find("MAX_ORCA_TICK_SPACING_CACHE")
        if pos != -1:
            # Verify `.retain(` or `.clear(` occurs near `orca_tick_spacing.len() >= MAX_ORCA_TICK_SPACING_CACHE`
            check_idx = grpc_pf.masked_src.find("orca_tick_spacing.len()")
            if check_idx == -1 or (
                "retain(" not in grpc_pf.masked_src[check_idx : check_idx + 800]
                and "clear()" not in grpc_pf.masked_src[check_idx : check_idx + 800]
            ):
                findings.append(
                    Finding(
                        probe_id="V-E3.4",
                        stage="E3",
                        severity="P0",
                        file=grpc_pf.rel_path,
                        line=grpc_pf.offset_to_line(pos),
                        symbol="orca_tick_spacing",
                        message="`orca_tick_spacing` lacks cap eviction and freezes new Whirlpool pools at 16,384",
                    )
                )

    # V-E3.5: Token-2022 TLV discriminant accuracy (`InterestBearingConfig == 10`, never `15`)
    t22_pf = ir.files.get("crates/arb-graph-curator/src/token2022_shield.rs")
    if t22_pf:
        m_ib = re.search(r"const\s+EXT_INTEREST_BEARING_MINT\s*:\s*u16\s*=\s*(\d+)\s*;", t22_pf.masked_src)
        if not m_ib or int(m_ib.group(1)) != 10:
            findings.append(
                Finding(
                    probe_id="V-E3.5",
                    stage="E3",
                    severity="P1",
                    file=t22_pf.rel_path,
                    line=t22_pf.offset_to_line(m_ib.start()) if m_ib else 1,
                    symbol="EXT_INTEREST_BEARING_MINT",
                    message="`EXT_INTEREST_BEARING_MINT` must equal `10` (`spl-token-2022` `InterestBearingConfig`, not `15` `TransferHookAccount`)",
                )
            )

    return findings


def check_e4_solver_and_fee_oracle(ir: RustSyntaxIR) -> list[Finding]:
    """V-E4.2 & V-E4.4: Own-WSOL/Kamino floor split (#H1) + Shred F3 fee anti-spoof."""
    findings: list[Finding] = []
    sol_pf = ir.files.get("crates/arb-b2b-engine/src/exact_int_solver.rs")
    if sol_pf:
        if "opp_meets_min_gross_floor" not in sol_pf.masked_src or "min_gross_profit_own_wsol_lamports" not in sol_pf.masked_src:
            findings.append(
                Finding(
                    probe_id="V-E4.2",
                    stage="E4",
                    severity="P1",
                    file=sol_pf.rel_path,
                    line=1,
                    symbol="opp_meets_min_gross_floor",
                    message="`exact_int_solver.rs` missing per-path Own-WSOL vs Kamino min gross floor filter (#H1)",
                )
            )

    eng_pf = ir.files.get("src/bin/frankfurt_b2b_engine.rs")
    if eng_pf:
        # V-E4.4: Check per-pool SIMD-0170 `PoolFeeOracle` (`winsorized_p90_micro_per_cu_for_pools_in_epoch` + non-blocking `try_write`)
        if (
            "PoolFeeOracle" not in eng_pf.masked_src
            or "winsorized_p90_micro_per_cu_for_pools_in_epoch" not in eng_pf.masked_src
            or "fee_oracle_shred.try_write()" not in eng_pf.masked_src
        ):
            findings.append(
                Finding(
                    probe_id="V-E4.4",
                    stage="E4",
                    severity="P1",
                    file=eng_pf.rel_path,
                    line=200,
                    symbol="PoolFeeOracle",
                    message="Per-pool SIMD-0170 `PoolFeeOracle` (`winsorized_p90_micro_per_cu_for_pools_in_epoch` / `try_write`) missing or blocking",
                )
            )
    return findings


def check_e5_svm_clock_and_datasize(ir: RustSyntaxIR) -> list[Finding]:
    """V-E5.1 & V-E5.4: Clock.slot 3-tuple (#H3) + LoadedAccountsDataSizeLimit (#H2)."""
    findings: list[Finding] = []
    svm_pf = ir.files.get("crates/arb-svm-sim/src/lib.rs")
    if svm_pf:
        m = re.search(r"last_clock\s*:\s*Mutex\s*<\s*\(([^)]+)\)\s*>", svm_pf.masked_src)
        if not m or len(m.group(1).split(",")) < 3:
            findings.append(
                Finding(
                    probe_id="V-E5.1",
                    stage="E5",
                    severity="P0",
                    file=svm_pf.rel_path,
                    line=svm_pf.offset_to_line(m.start()) if m else 1,
                    symbol="last_clock",
                    message="`InRamSvmSimulator::last_clock` missing 3-tuple `(slot, unix_timestamp, epoch)` (#H3)",
                )
            )

    bb_pf = ir.files.get("crates/arb-b2b-engine/src/blackbox_v0.rs")
    if bb_pf:
        if "set_loaded_accounts_data_size_limit" not in bb_pf.masked_src:
            findings.append(
                Finding(
                    probe_id="V-E5.4",
                    stage="E5",
                    severity="P2",
                    file=bb_pf.rel_path,
                    line=1066,
                    symbol="set_loaded_accounts_data_size_limit",
                    message="Stage-2 `#H2` `ComputeBudget::set_loaded_accounts_data_size_limit` not yet emitted in V0 builder",
                )
            )
    return findings


def check_e6_close_guard_and_alt_ring(ir: RustSyntaxIR) -> list[Finding]:
    """V-E6.4: No inline memecoin CloseAccount in V0 builder + ALT lifecycle recycling (#E5)."""
    findings: list[Finding] = []
    bb_pf = ir.files.get("crates/arb-b2b-engine/src/blackbox_v0.rs")
    if bb_pf:
        for fd in bb_pf.fn_defs:
            if fd.name in ("compile_v0_message_with_cache", "compile_v0_message_and_core_ixs_with_cache"):
                body = bb_pf.masked_src[fd.body_start_byte : fd.body_end_byte]
                for m in re.finditer(r"close_account\s*\(", body):
                    ctx = body[max(0, m.start() - 400) : m.start() + 200]
                    if "borrow_ata" not in ctx and "wsol" not in ctx.lower():
                        line = bb_pf.offset_to_line(fd.body_start_byte + m.start())
                        findings.append(
                            Finding(
                                probe_id="V-E6.4",
                                stage="E6",
                                severity="P0",
                                file=bb_pf.rel_path,
                                line=line,
                                symbol="close_account",
                                message="Inline `close_account` on non-WSOL memecoin ATA risks `0x6 NonNativeHasBalance` revert",
                            )
                        )
                # Also check explicit `[9u8]` or `spl_token::instruction::close_account` targeting `out_atas`
                if re.search(r"close_account[\s\S]{0,120}\bout_atas\b", body):
                    line = fd.line
                    findings.append(
                        Finding(
                            probe_id="V-E6.4",
                            stage="E6",
                            severity="P0",
                            file=bb_pf.rel_path,
                            line=line,
                            symbol="close_account",
                            message="Inline `close_account` targeting `out_atas` risks `0x6 NonNativeHasBalance` revert",
                        )
                    )

    alt_pf = ir.files.get("crates/arb-executor/src/alt_manager.rs")
    if alt_pf and "deactivate_lookup_table" not in alt_pf.masked_src:
        findings.append(
            Finding(
                probe_id="V-E6.4",
                stage="E6",
                severity="P1",
                file=alt_pf.rel_path,
                line=220,
                symbol="AltManager",
                message="`AltManager` lacks `deactivate_lookup_table` / `close_lookup_table` ring recycling (`#E5`, stalls >48h at MAX_MANAGED_ALTS)",
            )
        )

    # V-E6.5: Kamino live reserve & lending-market kill-switches + non-bleed USDC fee
    kf_pf = ir.files.get("crates/arb-executor/src/kamino_flash.rs")
    if kf_pf:
        for req_sym in (
            "KaminoLendingMarketLiveState",
            "KaminoReserveLiveState",
            "KAMINO_LENDING_MARKET_DISCRIMINATOR",
            "KAMINO_RESERVE_DISCRIMINATOR",
            "KAMINO_FLASH_LOAN_DISABLED_SF",
            "is_flash_loan_enabled",
        ):
            if req_sym not in kf_pf.masked_src:
                findings.append(
                    Finding(
                        probe_id="V-E6.5",
                        stage="E6",
                        severity="P0",
                        file=kf_pf.rel_path,
                        line=60,
                        symbol=req_sym,
                        message=f"`kamino_flash.rs` missing live Kamino safety guard `{req_sym}`",
                    )
                )
    if bb_pf:
        found_clamp = False
        for fd in bb_pf.fn_defs:
            if fd.name == "clamp_solver_config_to_live_kamino_state":
                found_clamp = True
                body = bb_pf.masked_src[fd.body_start_byte : fd.body_end_byte]
                if (
                    "orig_usdc_base" not in body
                    or "resolve_live_kamino_reserve_limit_and_fee" not in body
                    or "kamino_fee_usdc_ppm" not in body
                ):
                    findings.append(
                        Finding(
                            probe_id="V-E6.5",
                            stage="E6",
                            severity="P0",
                            file=bb_pf.rel_path,
                            line=fd.line,
                            symbol="clamp_solver_config_to_live_kamino_state",
                            message="`clamp_solver_config_to_live_kamino_state` missing `orig_usdc_base` non-bleed fee guard or live reserve clamp",
                        )
                    )
        if not found_clamp:
            findings.append(
                Finding(
                    probe_id="V-E6.5",
                    stage="E6",
                    severity="P0",
                    file=bb_pf.rel_path,
                    line=2500,
                    symbol="clamp_solver_config_to_live_kamino_state",
                    message="`blackbox_v0.rs` missing `clamp_solver_config_to_live_kamino_state`",
                )
            )
    eng_pf = ir.files.get("src/bin/frankfurt_b2b_engine.rs")
    if eng_pf and "clamp_solver_config_to_live_kamino_state" not in eng_pf.masked_src:
        findings.append(
            Finding(
                probe_id="V-E6.5",
                stage="E6",
                severity="P0",
                file=eng_pf.rel_path,
                line=1,
                symbol="clamp_solver_config_to_live_kamino_state",
                message="`frankfurt_b2b_engine.rs` does not wire `clamp_solver_config_to_live_kamino_state`",
            )
        )
    return findings


def check_e7_config_and_quic_watchdog(ir: RustSyntaxIR) -> list[Finding]:
    """V-E7.2 & V-E7.3: QUIC RTT watchdog (#H5), validate_live_ready completeness, overrides & metrics cap."""
    findings: list[Finding] = []

    sw_pf = ir.files.get("crates/arb-network/src/erpc_swqos.rs")
    eng_pf = ir.files.get("src/bin/frankfurt_b2b_engine.rs")
    if sw_pf and eng_pf:
        if "max_swqos_rtt_ms" not in eng_pf.masked_src and "rtt > 5" not in sw_pf.masked_src:
            findings.append(
                Finding(
                    probe_id="V-E7.2",
                    stage="E7",
                    severity="P1",
                    file=sw_pf.rel_path,
                    line=100,
                    symbol="max_swqos_rtt_ms",
                    message="Missing QUIC tunnel RTT <= 5 ms runtime watchdog (`#H5`)",
                )
            )

    cfg_pf = ir.files.get("crates/arb-config/src/lib.rs")
    if cfg_pf:
        for fd in cfg_pf.fn_defs:
            if fd.name == "validate_live_ready":
                body = cfg_pf.masked_src[fd.body_start_byte : fd.body_end_byte]
                if "self.b2b.ofa.validate_ready" not in body:
                    findings.append(
                        Finding(
                            probe_id="V-E7.3",
                            stage="E7",
                            severity="P0",
                            file=cfg_pf.rel_path,
                            line=fd.line,
                            symbol="b2b.ofa.validate_ready",
                            message="`AppConfig::validate_live_ready` omits `self.b2b.ofa.validate_ready`",
                            evidence="missing b2b.ofa.validate_ready",
                        )
                    )
                if "self.b2b.validate_ready" not in body:
                    findings.append(
                        Finding(
                            probe_id="V-E7.3",
                            stage="E7",
                            severity="P1",
                            file=cfg_pf.rel_path,
                            line=fd.line,
                            symbol="validate_live_ready",
                            message="`AppConfig::validate_live_ready` validates `self.b2b.ofa` but omits `self.b2b.validate_ready(...)`",
                        )
                    )

    if eng_pf:
        if re.search(r"simgate_min_slot_retry_ms\s*:\s*0\b", eng_pf.masked_src) and "config.execution.simgate_min_slot_retry_ms" not in eng_pf.masked_src:
            pos = eng_pf.masked_src.find("simgate_min_slot_retry_ms")
            findings.append(
                Finding(
                    probe_id="V-E7.3",
                    stage="E7",
                    severity="P2",
                    file=eng_pf.rel_path,
                    line=eng_pf.offset_to_line(pos),
                    symbol="simgate_min_slot_retry_ms",
                    message="`simgate_min_slot_retry_ms` is overridden to `0` unconditionally instead of honoring config",
                )
            )
        if "max_leader_rtt_ms" not in eng_pf.masked_src or re.search(
            r"max_leader_rtt_ms\s*=\s*999\b", eng_pf.masked_src
        ):
            findings.append(
                Finding(
                    probe_id="V-E7.3",
                    stage="E7",
                    severity="P0",
                    file=eng_pf.rel_path,
                    line=4350,
                    symbol="max_leader_rtt_ms",
                    message="`max_leader_rtt_ms` overridden or unwired in `frankfurt_b2b_engine.rs`",
                    evidence="max_leader_rtt_ms",
                )
            )
        if "preblock_skip_window_ms" not in eng_pf.masked_src:
            findings.append(
                Finding(
                    probe_id="V-E7.3",
                    stage="E7",
                    severity="P2",
                    file=eng_pf.rel_path,
                    line=4350,
                    symbol="preblock_skip_window_ms",
                    message="ExecutionConfig `preblock_skip_window_ms` is unused in `frankfurt_b2b_engine.rs`",
                )
            )

    met_pf = ir.files.get("crates/arb-metrics/src/lib.rs")
    if met_pf:
        serve_checked = False
        for target_fn in ("serve_with_shutdown", "serve"):
            for fd in met_pf.fn_defs:
                if fd.name == target_fn:
                    body = met_pf.masked_src[fd.body_start_byte : fd.body_end_byte]
                    if "Semaphore" not in body:
                        findings.append(
                            Finding(
                                probe_id="V-E7.3",
                                stage="E7",
                                severity="P1",
                                file=met_pf.rel_path,
                                line=fd.line,
                                symbol=f"arb_metrics::{target_fn}",
                                message="`arb_metrics::serve` spawns unbounded TCP tasks without Semaphore cap or shutdown signal",
                            )
                        )
                    serve_checked = True
                    break
            if serve_checked:
                break

    # V-E7.5: RPC Failover distinct-from-primary guard (`ERPC_EDGE_KEY` != primary) & plan-unsupported codes
    if eng_pf:
        found_rf = False
        for fd in eng_pf.fn_defs:
            if fd.name == "resolve_failover_rpc_url_with_edge_key":
                found_rf = True
                body = eng_pf.masked_src[fd.body_start_byte : fd.body_end_byte]
                has_edge_env_distinct = bool(
                    re.search(r"edge\.trim_end_matches\([^)]*\)\s*!=\s*primary_norm", body)
                )
                if not has_edge_env_distinct or "edge_norm != primary_norm" not in body:
                    findings.append(
                        Finding(
                            probe_id="V-E7.5",
                            stage="E7",
                            severity="P0",
                            file=eng_pf.rel_path,
                            line=fd.line,
                            symbol="resolve_failover_rpc_url_with_edge_key",
                            message="`resolve_failover_rpc_url_with_edge_key` missing distinct-from-primary Edge check (`!= primary_norm`)",
                        )
                    )
        if not found_rf:
            findings.append(
                Finding(
                    probe_id="V-E7.5",
                    stage="E7",
                    severity="P0",
                    file=eng_pf.rel_path,
                    line=2740,
                    symbol="resolve_failover_rpc_url_with_edge_key",
                    message="`frankfurt_b2b_engine.rs` missing `resolve_failover_rpc_url_with_edge_key` failover deduplication",
                )
            )
        if "-32601" not in eng_pf.masked_src or "-32011" not in eng_pf.masked_src:
            findings.append(
                Finding(
                    probe_id="V-E7.5",
                    stage="E7",
                    severity="P1",
                    file=eng_pf.rel_path,
                    line=2685,
                    symbol="RpcFailoverGuard::is_plan_unsupported",
                    message="`RpcFailoverGuard::is_plan_unsupported` missing `-32601` / `-32011` ERPC plan-restriction detection",
                )
            )

    # V-E7.6: Live boot parity (env keys, router ELF, outbound rails), whale_trap deadspot, Linux RT prefault & ICMP EPOLLET drain
    if eng_pf:
        for boot_fn in ("validate_live_env_keys", "validate_live_router_prereqs", "validate_live_outbound_rails"):
            call_pat = rf"(?<!fn )\b{boot_fn}\s*\("
            if not re.search(call_pat, eng_pf.masked_src):
                findings.append(
                    Finding(
                        probe_id="V-E7.6",
                        stage="E7",
                        severity="P0",
                        file=eng_pf.rel_path,
                        line=5225,
                        symbol=boot_fn,
                        message=f"`frankfurt_b2b_engine.rs` does not call `{boot_fn}` on live boot path",
                    )
                )
        main_fd = next((fd for fd in eng_pf.fn_defs if fd.name == "main"), None)
        if main_fd:
            mbody = eng_pf.masked_src[main_fd.body_start_byte : main_fd.body_end_byte]
            for boot_fn in ("validate_live_env_keys(", "validate_live_router_prereqs("):
                if boot_fn not in mbody:
                    findings.append(
                        Finding(
                            probe_id="V-E7.6",
                            stage="E7",
                            severity="P0",
                            file=eng_pf.rel_path,
                            line=main_fd.line,
                            symbol=boot_fn.rstrip("("),
                            message=f"`main()` omits `{boot_fn.rstrip('(')}` checked by `--check-only`",
                        )
                    )
        if "is_inram_svm_ready_for_router(" not in eng_pf.masked_src or "router_elf_ready" not in eng_pf.masked_src:
            findings.append(
                Finding(
                    probe_id="V-E7.6",
                    stage="E7",
                    severity="P0",
                    file=eng_pf.rel_path,
                    line=6160,
                    symbol="is_inram_svm_ready_for_router",
                    message="`frankfurt_b2b_engine.rs` missing router ELF `has_program` gate on `boot_ready` / `shred_inram_ready`",
                )
            )

    if cfg_pf:
        vlr = next((fd for fd in cfg_pf.fn_defs if fd.name == "validate_live_ready"), None)
        if vlr:
            vbody = cfg_pf.masked_src[vlr.body_start_byte : vlr.body_end_byte]
            if "whale_trap_gross_lamports" not in vbody or "whale_trap_max_prio_lamports" not in vbody:
                findings.append(
                    Finding(
                        probe_id="V-E7.6",
                        stage="E7",
                        severity="P1",
                        file=cfg_pf.rel_path,
                        line=vlr.line,
                        symbol="validate_live_ready",
                        message="`validate_live_ready` missing Pure-ERPC Geyser `whale_trap` zero-prio deadspot guard",
                    )
                )

    rt_pf = ir.files.get("crates/arb-rt/src/lib.rs")
    if rt_pf:
        pf_fd = next((fd for fd in rt_pf.fn_defs if fd.name == "prefault_stack"), None)
        if pf_fd:
            pbody = rt_pf.masked_src[pf_fd.body_start_byte : pf_fd.body_end_byte]
            if "touch_pages(rem_pages)" not in pbody or "prefault_plan(" not in pbody:
                findings.append(
                    Finding(
                        probe_id="V-E7.6",
                        stage="E7",
                        severity="P1",
                        file=rt_pf.rel_path,
                        line=pf_fd.line,
                        symbol="prefault_stack",
                        message="`arb_rt::prefault_stack` missing `prefault_plan` / `touch_pages(rem_pages)` for `<64 KiB` and tail pages",
                    )
                )

    ls_pf = ir.files.get("crates/arb-network/src/leader_schedule.rs")
    if ls_pf:
        icmp_fd = next((fd for fd in ls_pf.fn_defs if fd.name == "probe_icmp_rtt_us"), None)
        if icmp_fd:
            ibody = ls_pf.masked_src[icmp_fd.body_start_byte : icmp_fd.body_end_byte]
            if (
                "ErrorKind::WouldBlock" not in ibody
                or "is_matching_icmp_echo_reply(" not in ibody
                or "guard.clear_ready()" not in ibody
            ):
                findings.append(
                    Finding(
                        probe_id="V-E7.6",
                        stage="E7",
                        severity="P1",
                        file=ls_pf.rel_path,
                        line=icmp_fd.line,
                        symbol="probe_icmp_rtt_us",
                        message="`probe_icmp_rtt_us` missing `EPOLLET` `WouldBlock` drain loop before `guard.clear_ready()`",
                    )
                )

    return findings


def check_e9_reconciler_and_risk_survival(ir: RustSyntaxIR) -> list[Finding]:
    """V-E9.2 & V-E9.3: Reconciler honesty + frozen-slot TTL; RiskManager atomic save, fail-closed & #H6."""
    findings: list[Finding] = []
    eng_pf = ir.files.get("src/bin/frankfurt_b2b_engine.rs")
    if eng_pf:
        # V-E9.2a: expected_net_raw fallback inside reconciler
        for m in re.finditer(r"\bitem\.expected_net_raw\s+as\s+i64\b", eng_pf.masked_src):
            line = eng_pf.offset_to_line(m.start())
            findings.append(
                Finding(
                    probe_id="V-E9.2",
                    stage="E9",
                    severity="P0",
                    file=eng_pf.rel_path,
                    line=line,
                    symbol="expected_net_raw",
                    message=(
                        "Reconciler credits speculative `item.expected_net_raw` as realized PnL when both "
                        "`getTransaction` and `get_balance` fail"
                    ),
                    evidence=eng_pf.norm_src.splitlines()[line - 1].strip(),
                )
            )
        # V-E9.2b: Reconciler TTL expiration relies only on store_rec.read().max_slot() without Instant fallback
        ttl_pos = eng_pf.masked_src.find("it.slot + 150 < cur_slot")
        if ttl_pos != -1:
            ttl_win = eng_pf.masked_src[max(0, ttl_pos - 400) : min(len(eng_pf.masked_src), ttl_pos + 600)]
            if "dispatched_at" not in ttl_win and "elapsed()" not in ttl_win:
                line = eng_pf.offset_to_line(ttl_pos)
                findings.append(
                    Finding(
                        probe_id="V-E9.2",
                        stage="E9",
                        severity="P1",
                        file=eng_pf.rel_path,
                        line=line,
                        symbol="reconcile_ttl",
                        message="Reconciler 150-slot expiry depends solely on Geyser `max_slot()` with no monotonic `Instant` fallback on Geyser stall",
                    )
                )

        # V-E9.3a: Boot get_balance Err => 0 deadlock + unwrap_or_else RiskManager::new
        boot_pos = eng_pf.masked_src.find("Initial SOL balance check skipped")
        if boot_pos != -1:
            line = eng_pf.offset_to_line(boot_pos)
            findings.append(
                Finding(
                    probe_id="V-E9.3",
                    stage="E9",
                    severity="P0",
                    file=eng_pf.rel_path,
                    line=line,
                    symbol="initial_bal_lamports",
                    message=(
                        "Boot `get_balance` RPC error falls back to `0` (`set_hub_balance(0.0)`) and disables "
                        "`initial_equity_lamports` stop-loss, deadlocking `RiskManager` forever (`INSUFFICIENT_BALANCE`)"
                    ),
                )
            )
        rm_load = eng_pf.masked_src.find("RiskManager::load_state_strict(")
        if rm_load == -1:
            rm_load = eng_pf.masked_src.find("RiskManager::load_state(")
        if rm_load != -1:
            load_win = eng_pf.masked_src[rm_load : min(len(eng_pf.masked_src), rm_load + 1200)]
            if ".unwrap_or_else(" in load_win:
                line = eng_pf.offset_to_line(rm_load)
                findings.append(
                    Finding(
                        probe_id="V-E9.3",
                        stage="E9",
                        severity="P0",
                        file=eng_pf.rel_path,
                        line=line,
                        symbol="RiskManager::load_state",
                        message="Boot `RiskManager::load_state(...).unwrap_or_else(...)` resets silently to clean `RiskManager::new` if state file is corrupt (Fail-OPEN)",
                    )
                )
            if "set_hard_circuit_breaker(" not in load_win:
                findings.append(
                    Finding(
                        probe_id="V-E9.3",
                        stage="E9",
                        severity="P0",
                        file=eng_pf.rel_path,
                        line=eng_pf.offset_to_line(rm_load),
                        symbol="set_hard_circuit_breaker",
                        message="`RiskManager` missing `set_hard_circuit_breaker` enforcement at boot",
                        evidence="missing set_hard_circuit_breaker",
                    )
                )

    # V-E9.3b: risk_manager.rs POSIX remove_file before rename, strict load_state, UTC rollover & PF_50
    rm_pf = ir.files.get("crates/arb-gate/src/risk_manager.rs")
    if rm_pf:
        for fd in rm_pf.fn_defs:
            if fd.name == "can_trade":
                body = rm_pf.masked_src[fd.body_start_byte : fd.body_end_byte]
                if "circuit_breaker_tripped" not in body or "max_daily_loss_sol" not in body:
                    findings.append(
                        Finding(
                            probe_id="V-E9.3",
                            stage="E9",
                            severity="P0",
                            file=rm_pf.rel_path,
                            line=fd.line,
                            symbol="RiskManager::can_trade",
                            message="`RiskManager::can_trade` missing `circuit_breaker_tripped` or `max_daily_loss_sol` guard",
                            evidence="can_trade guard stripped",
                        )
                    )
            if fd.name == "save_snapshot":
                body = rm_pf.masked_src[fd.body_start_byte : fd.body_end_byte]
                if "remove_file" in body and "#[cfg(windows)]" not in rm_pf.norm_src[fd.body_start_byte : fd.body_end_byte]:
                    findings.append(
                        Finding(
                            probe_id="V-E9.3",
                            stage="E9",
                            severity="P0",
                            file=rm_pf.rel_path,
                            line=fd.line,
                            symbol="RiskManager::save_snapshot",
                            message="`save_snapshot` calls `remove_file(path)` unconditionally on Linux before `rename` without `sync_all` (crash destroys state -> Fail-OPEN)",
                        )
                    )
            if fd.name == "load_state":
                body = rm_pf.masked_src[fd.body_start_byte : fd.body_end_byte]
                if "serde_json::from_slice(&body).ok()?" in body:
                    findings.append(
                        Finding(
                            probe_id="V-E9.3",
                            stage="E9",
                            severity="P0",
                            file=rm_pf.rel_path,
                            line=fd.line,
                            symbol="RiskManager::load_state",
                            message="`load_state` collapses corrupt JSON parse errors into `None`, enabling Fail-OPEN restart",
                        )
                    )
        if "utc_day" not in rm_pf.masked_src or "profit_factor" not in rm_pf.masked_src:
            findings.append(
                Finding(
                    probe_id="V-E9.3",
                    stage="E9",
                    severity="P1",
                    file=rm_pf.rel_path,
                    line=145,
                    symbol="RiskManager",
                    message="`RiskManager` lacks UTC `utc_day` rollover + `i64` lamports + rolling `PF_50` Profit Factor (`#H6`)",
                )
            )

    return findings


def check_e10_treasury_reaper_and_scripts(
    ir: RustSyntaxIR, snapshot: InMemoryRepoSnapshot
) -> list[Finding]:
    """V-E10.1..E10.3: Ephemeral WSOL->SOL balancer (#E8), ATA Reaper (#E2), WAL script parity."""
    findings: list[Finding] = []
    eng_pf = ir.files.get("src/bin/frankfurt_b2b_engine.rs")
    conf_pf = ir.files.get("crates/arb-executor/src/confirmation.rs")

    if eng_pf:
        if "maybe_rebalance_wsol_to_native_ephemeral" not in eng_pf.masked_src:
            findings.append(
                Finding(
                    probe_id="V-E10.1",
                    stage="E10",
                    severity="P1",
                    file=eng_pf.rel_path,
                    line=8344,
                    symbol="maybe_rebalance_wsol_to_native_ephemeral",
                    message="`maybe_rebalance_wsol_to_native_ephemeral` not wired (`#E8` native SOL starvation under Own-WSOL wins)",
                )
            )
        if "reclaim_dust_intermediate_atas" not in eng_pf.masked_src and "ZeroBalanceAtaReaper" not in eng_pf.masked_src:
            findings.append(
                Finding(
                    probe_id="V-E10.3",
                    stage="E10",
                    severity="P1",
                    file=eng_pf.rel_path,
                    line=1,
                    symbol="reclaim_dust_intermediate_atas",
                    message="`Zero-Balance ATA Reaper` (`reclaim_dust_intermediate_atas`) not wired in `frankfurt_b2b_engine.rs` (`#E2`)",
                )
            )

    if conf_pf:
        pos = conf_pf.masked_src.find("fn maybe_unwrap_wsol_if_native_low")
        if pos != -1:
            win = conf_pf.masked_src[pos : min(len(conf_pf.masked_src), pos + 2000)]
            if "close_wsol_ata_ix(&payer, &wsol_ata)" in win and "ephemeral" not in win:
                findings.append(
                    Finding(
                        probe_id="V-E10.1",
                        stage="E10",
                        severity="P1",
                        file=conf_pf.rel_path,
                        line=conf_pf.offset_to_line(pos),
                        symbol="maybe_unwrap_wsol_if_native_low",
                        message="`maybe_unwrap_wsol_if_native_low` closes canonical `wsol_ata` directly (unsafe while Own-WSOL loop runs)",
                    )
                )
        if "fn maybe_rebalance_wsol_to_native_ephemeral" not in conf_pf.masked_src:
            findings.append(
                Finding(
                    probe_id="V-E10.1",
                    stage="E10",
                    severity="P1",
                    file=conf_pf.rel_path,
                    line=540,
                    symbol="maybe_rebalance_wsol_to_native_ephemeral",
                    message="`confirmation.rs` missing safe `maybe_rebalance_wsol_to_native_ephemeral` (#E8)",
                )
            )

    ana = snapshot.get("scripts/analyze_capture_journal.py")
    if ana is not None and "V0Dispatched" not in ana and "ExecutionReconciled" not in ana:
        findings.append(
            Finding(
                probe_id="V-E10.2",
                stage="E10",
                severity="P2",
                file="scripts/analyze_capture_journal.py",
                line=1,
                symbol="analyze_capture_journal.py",
                message="`scripts/analyze_capture_journal.py` expects legacy schema and cannot parse `frankfurt_b2b_engine` WAL (`V0Dispatched`/`ExecutionReconciled`)",
            )
        )

    # V-E10.4: #E2 dust ATA reaper canonical WSOL+USDC hub protection & equity conservation
    if conf_pf and "fn reclaim_dust_intermediate_atas_excluding_mints_with_read_rpc" not in conf_pf.masked_src:
        findings.append(
            Finding(
                probe_id="V-E10.4",
                stage="E10",
                severity="P0",
                file=conf_pf.rel_path,
                line=1,
                symbol="reclaim_dust_intermediate_atas_excluding_mints_with_read_rpc",
                message="`confirmation.rs` missing `reclaim_dust_intermediate_atas_excluding_mints_with_read_rpc` hub-mint guard",
            )
        )
    if eng_pf:
        if (
            "protected_hub_mints = [wsol_mint, usdc_mint]" not in eng_pf.masked_src
            or "apply_reclaimed_ata_hygiene(" not in eng_pf.masked_src
            or "effective_initial_equity_lamports(" not in eng_pf.masked_src
        ):
            findings.append(
                Finding(
                    probe_id="V-E10.4",
                    stage="E10",
                    severity="P0",
                    file=eng_pf.rel_path,
                    line=6970,
                    symbol="protected_hub_mints",
                    message="`#E2` dust ATA reaper missing canonical `[wsol_mint, usdc_mint]` protection or equity conservation hook",
                )
            )
        if "wal_hyg.store(" in eng_pf.masked_src:
            pos = eng_pf.masked_src.find("wal_hyg.store(")
            findings.append(
                Finding(
                    probe_id="V-E10.4",
                    stage="E10",
                    severity="P0",
                    file=eng_pf.rel_path,
                    line=eng_pf.offset_to_line(pos),
                    symbol="wal_hyg.store",
                    message="`#E2/#E8` hygiene task writes non-monotonic `wal_hyg.store(...)` instead of `update_native_wal_monotonic`",
                )
            )

    # V-E10.5: #E8 Own-WSOL reserve preservation & atomic RAM sync + P0-1 ALT solvency (24-key wire batch)
    alt_pf = ir.files.get("crates/arb-executor/src/alt_manager.rs")
    if alt_pf:
        for sym in ("ALT_TX_FEE_LAMPORTS", "estimate_alt_provisioning_cost_lamports", "max_affordable_alt_keys"):
            if sym not in alt_pf.masked_src:
                findings.append(
                    Finding(
                        probe_id="V-E10.5",
                        stage="E10",
                        severity="P0",
                        file=alt_pf.rel_path,
                        line=230,
                        symbol=sym,
                        message=f"`alt_manager.rs` missing wire-accurate ALT solvency helper `{sym}`",
                    )
                )
    if eng_pf:
        has_live_alt_plan = any(
            not eng_pf.is_in_test(m.start())
            for m in re.finditer(r"(?<!fn )\bplan_affordable_alt_batch\s*\(", eng_pf.masked_src)
        )
        if not has_live_alt_plan or "MIN_NEW_ALT_BATCH_KEYS" not in eng_pf.masked_src:
            findings.append(
                Finding(
                    probe_id="V-E10.5",
                    stage="E10",
                    severity="P0",
                    file=eng_pf.rel_path,
                    line=11710,
                    symbol="plan_affordable_alt_batch",
                    message="`frankfurt_b2b_engine.rs` ALT worker missing `plan_affordable_alt_batch` solvency & anti-fragmentation guard",
                )
            )
        has_live_e8_reserve = any(
            not eng_pf.is_in_test(m.start())
            for m in re.finditer(r"(?<!fn )\bcompute_e8_wsol_reserve_lamports\s*\(", eng_pf.masked_src)
        )
        e8_pos = eng_pf.masked_src.find("maybe_rebalance_wsol_to_native_ephemeral_detailed_with_read_rpc(")
        e8_win = eng_pf.masked_src[max(0, e8_pos - 400) : min(len(eng_pf.masked_src), e8_pos + 1200)] if e8_pos != -1 else ""
        if (
            not has_live_e8_reserve
            or e8_pos == -1
            or "compute_e8_wsol_reserve_lamports(" not in e8_win
            or "own_wsol_hyg.fetch_min(rep.post_wsol_lamports" not in e8_win
        ):
            findings.append(
                Finding(
                    probe_id="V-E10.5",
                    stage="E10",
                    severity="P0",
                    file=eng_pf.rel_path,
                    line=7010,
                    symbol="compute_e8_wsol_reserve_lamports",
                    message="`#E8` rebalancer missing dynamic Own-WSOL reserve preservation or atomic `own_wsol_hyg.fetch_min` RAM sync",
                )
            )

    return findings


def run_survival_probes(ir: RustSyntaxIR, snapshot: InMemoryRepoSnapshot) -> list[Finding]:
    findings: list[Finding] = []
    findings.extend(check_e2_client_alt_hygiene(ir))
    findings.extend(check_e3_anti_tearing_and_bounded_caches(ir))
    findings.extend(check_e4_solver_and_fee_oracle(ir))
    findings.extend(check_e5_svm_clock_and_datasize(ir))
    findings.extend(check_e6_close_guard_and_alt_ring(ir))
    findings.extend(check_e7_config_and_quic_watchdog(ir))
    findings.extend(check_e9_reconciler_and_risk_survival(ir))
    findings.extend(check_e10_treasury_reaper_and_scripts(ir, snapshot))
    return findings
