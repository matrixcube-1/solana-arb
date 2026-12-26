"""Stages E1, E3, E4, E5, E7 & E9 control-flow, select!-arm drain, lock-span & rail-parity probes."""

from __future__ import annotations

from bisect import bisect_right
import re

from .models import Finding, ParsedFile, RustSyntaxIR


def _find_select_arm(pf: ParsedFile, arm_marker: str) -> tuple[int, str, str] | None:
    """Locate a tokio::select! arm (such as `BrainWake::Shred(...) => { ... }`)."""
    idx = pf.masked_src.find(arm_marker)
    if idx == -1:
        return None
    arrow = pf.masked_src.find("=>", idx)
    if arrow == -1:
        return None
    open_b = pf.masked_src.find("{", arrow)
    if open_b == -1 or open_b not in pf.brace_pairs:
        return None
    close_b = pf.brace_pairs[open_b]
    return open_b, pf.masked_src[open_b : close_b + 1], pf.norm_src[open_b : close_b + 1]


def check_e1_select_drain_bypass(ir: RustSyntaxIR) -> list[Finding]:
    """V-E1.2: No early `continue`/`return` inside select! arms after secondary drain before epilogue."""
    findings: list[Finding] = []
    pf = ir.files.get("src/bin/frankfurt_b2b_engine.rs")
    if not pf:
        return findings

    arm = (
        _find_select_arm(pf, "BrainWake::Shred(PreBlockShredEvent::DecodedSwap")
        or _find_select_arm(pf, "BrainWake::Shred(PreBlockShredSwap")
    )
    if not arm:
        return findings
    open_b, body, _ = arm

    drain_pos = body.find("drain_and_commit_geyser_updates")
    dirty_pos = body.find("mark_shred_dirty_guarded")
    if dirty_pos == -1:
        dirty_pos = body.find("mark_write_locked")
    handoff_pos = body.find("let merged_meta =")
    if handoff_pos == -1:
        handoff_pos = body.find("let Some((bs, bw)) = drained_meta")
    if drain_pos == -1:
        return findings
    if dirty_pos == -1:
        findings.append(
            Finding(
                probe_id="V-E1.2",
                stage="E1",
                severity="P0",
                file=pf.rel_path,
                line=pf.offset_to_line(open_b + drain_pos),
                symbol="mark_shred_dirty_guarded",
                message="`BrainWake::Shred` missing `mark_shred_dirty_guarded` / `mark_write_locked` epilogue mark",
                evidence="missing mark_shred_dirty_guarded",
            )
        )
        return findings

    epilogue_pos = min(dirty_pos, handoff_pos if handoff_pos != -1 else dirty_pos)
    middle = body[drain_pos:epilogue_pos]

    # Look for bare `continue;` or `return` directly inside the arm body (not inside an inner `for`/`while`/`loop` or nested `async`)
    # Specifically detect `has_intra_slot_shred_lock(...) { continue; }` or any `continue;` outside inner loops
    for m in re.finditer(r"\bcontinue\s*;", middle):
        abs_pos = open_b + drain_pos + m.start()
        # Check whether an inner `for`/`while`/`loop` directly wraps `m.start()` inside `middle`
        # Using a local brace scan: track loop keyword depth before each `{`
        preceding = middle[: m.start()]
        # Heuristic precise check on enclosing `if` vs `for`/`loop`/`while`
        ctx_win = preceding[max(0, len(preceding) - 240) :]
        if re.search(r"\b(?:for|while|loop)\b[^{;]*\{[^}]*$", ctx_win):
            continue
        line = pf.offset_to_line(abs_pos)
        # Compute inner-loop `continue` outside local for/while/loop
        findings.append(
            Finding(
                probe_id="V-E1.2",
                stage="E1",
                severity="P0",
                file=pf.rel_path,
                line=line,
                symbol="BrainWake::Shred::continue",
                message=(
                    "Early `continue;` inside `BrainWake::Shred` arm after `drain_and_commit_geyser_updates` "
                    "skips `dirty_ing.mark_write_locked` and coalesced Geyser `touched_mints` evaluation"
                ),
                evidence=pf.norm_src.splitlines()[line - 1].strip(),
            )
        )
    if "mark_shred_dirty_guarded" not in body[drain_pos:] and "mark_write_locked" not in body[drain_pos:]:
        findings.append(
            Finding(
                probe_id="V-E1.2",
                stage="E1",
                severity="P0",
                file=pf.rel_path,
                line=pf.offset_to_line(open_b + drain_pos),
                symbol="mark_shred_dirty_guarded",
                message="`BrainWake::Shred` missing `mark_shred_dirty_guarded` epilogue mark",
                evidence="missing mark_shred_dirty_guarded",
            )
        )
    return findings


def check_e1_locks_across_await(ir: RustSyntaxIR) -> list[Finding]:
    """V-E1.3: Detect Mutex/RwLock guard bindings held across `.await` in same lexical block."""
    findings: list[Finding] = []
    # Match `let [mut] guard = ... .(lock|read|write)(...) [.await] [.unwrap()/expect()/ok()] [?];`
    # Exclude immediate chain calls like `.read().max_slot()` or `.read().map(...)` where the guard drops at `;`.
    guard_bind_re = re.compile(
        r"\blet\s+(?:mut\s+)?([A-Za-z_][A-Za-z0-9_]*)\s*(?::[^=;]+)?=\s*([^;\n]*?\.(?:lock|read|write)\s*\([^;)\n]*\))(?:\s*\.await\b)?(?:\s*\.(?:unwrap|expect|ok)\s*\(\s*\))?(?:\s*\?)?\s*;"
    )

    for rel_path, pf in ir.files.items():
        if rel_path.startswith("tests/") or "/tests/" in rel_path or "/examples/" in rel_path:
            continue
        braces_sorted = sorted(pf.brace_pairs.items())
        brace_starts = [b[0] for b in braces_sorted]
        for fd in pf.fn_defs:
            if fd.in_test_cfg or not fd.is_async:
                continue
            body = pf.masked_src[fd.body_start_byte : fd.body_end_byte]
            if ".await" not in body:
                continue
            for gm in guard_bind_re.finditer(body):
                gvar = gm.group(1)
                rhs = gm.group(2)
                if not re.search(r"\b(lock|read|write)\s*\(", rhs):
                    continue
                bind_abs = fd.body_start_byte + gm.start()
                enclosing_open = -1
                enclosing_close = -1
                idx_b = bisect_right(brace_starts, bind_abs) - 1
                while idx_b >= 0:
                    ob, cb = braces_sorted[idx_b]
                    if ob < fd.body_start_byte:
                        break
                    if cb > bind_abs:
                        enclosing_open = ob
                        enclosing_close = cb
                        break
                    idx_b -= 1
                if enclosing_open == -1:
                    continue
                after_bind = pf.masked_src[fd.body_start_byte + gm.end() : enclosing_close]
                drop_m = re.search(rf"\bdrop\s*\(\s*{re.escape(gvar)}\s*\)\s*;", after_bind)
                await_m = re.search(r"\.await\b", after_bind)
                if not await_m:
                    continue
                if drop_m and drop_m.start() < await_m.start():
                    continue
                if "tokio::sync::" in rhs or "Mutex" in rhs or re.search(
                    r"(?:vault_feed|exact_control|addrs_cache|store|risk|alt_mgr|cache|client_alt|dirty)", rhs
                ):
                    line = pf.offset_to_line(fd.body_start_byte + gm.start())
                    await_line = pf.offset_to_line(fd.body_start_byte + gm.end() + await_m.start())
                    findings.append(
                        Finding(
                            probe_id="V-E1.3",
                            stage="E1",
                            severity="P1",
                            file=rel_path,
                            line=line,
                            symbol=gvar,
                            message=(
                                f"Lock guard `{gvar}` acquired at L{line} remains live across `.await` "
                                f"at L{await_line} inside `{fd.qual_name}`"
                            ),
                            evidence=pf.norm_src.splitlines()[line - 1].strip(),
                        )
                    )
        continue
    return findings


def check_e1_shred_bad_batches(ir: RustSyntaxIR) -> list[Finding]:
    """V-E1.4: Ensure shred_bad_batches telemetry is surfaced in [STREAM PULSE]."""
    findings: list[Finding] = []
    pf = ir.files.get("src/bin/frankfurt_b2b_engine.rs")
    if not pf:
        return findings
    pulse_pos = pf.norm_src.find("[STREAM PULSE]")
    if pulse_pos == -1 or "shred_bad_batches" not in pf.norm_src[pulse_pos : pulse_pos + 3000]:
        findings.append(
            Finding(
                probe_id="V-E1.4",
                stage="E1",
                severity="P1",
                file=pf.rel_path,
                line=pf.offset_to_line(pulse_pos) if pulse_pos != -1 else 1,
                symbol="shred_bad_batches",
                message="Telemetry `[STREAM PULSE]` does not expose `shred_bad_batches`",
            )
        )
    return findings


def check_e3_curator_order(ir: RustSyntaxIR) -> list[Finding]:
    """V-E3.3: GraphCurator must publish `uni_cur.store` BEFORE `retain_tracked`."""
    findings: list[Finding] = []
    pf = ir.files.get("src/bin/frankfurt_b2b_engine.rs")
    if not pf:
        return findings
    idx_store = pf.masked_src.find("uni_cur.store(")
    idx_ret = pf.masked_src.find(".retain_tracked(")
    if idx_store == -1 or idx_ret == -1:
        return findings
    if idx_ret < idx_store:
        line = pf.offset_to_line(idx_ret)
        findings.append(
            Finding(
                probe_id="V-E3.3",
                stage="E3",
                severity="P0",
                file=pf.rel_path,
                line=line,
                symbol="retain_tracked",
                message="GraphCurator calls `retain_tracked` BEFORE `uni_cur.store(staged_snap)` (zombie window hazard)",
                evidence=pf.norm_src.splitlines()[line - 1].strip(),
            )
        )
    return findings


def check_e4_shred_geyser_parity(ir: RustSyntaxIR) -> list[Finding]:
    """V-E4.3: Check parity between BrainWake::Shred and BrainWake::Geyser paths."""
    findings: list[Finding] = []
    pf = ir.files.get("src/bin/frankfurt_b2b_engine.rs")
    if not pf:
        return findings
    arm = (
        _find_select_arm(pf, "BrainWake::Shred(PreBlockShredEvent::DecodedSwap")
        or _find_select_arm(pf, "BrainWake::Shred(PreBlockShredSwap")
    )
    if not arm:
        return findings
    open_b, sbody, _ = arm

    # Check if Shred Dry-Run emits TelemetryEvent (via record_dispatch_and_maybe_queue_reconcile)
    dry_marker = sbody.find("[SHRED PRE-BLOCK SHADOW]")
    if dry_marker != -1:
        dry_win = sbody[dry_marker : min(len(sbody), dry_marker + 1200)]
        if "record_dispatch_and_maybe_queue_reconcile" not in dry_win:
            line = pf.offset_to_line(open_b + dry_marker)
            findings.append(
                Finding(
                    probe_id="V-E4.3",
                    stage="E4",
                    severity="P1",
                    file=pf.rel_path,
                    line=line,
                    symbol="ShredDryRunWAL",
                    message=(
                        "Shred Dry-Run path logs `[SHRED PRE-BLOCK SHADOW]` without calling "
                        "`record_dispatch_and_maybe_queue_reconcile` (no WAL/SQL parity with Geyser Dry-Run)"
                    ),
                    evidence=pf.norm_src.splitlines()[line - 1].strip(),
                )
            )

    # Check cooldown coverage on Geyser Jito & BlockRazor non-fast dispatches
    geyser_start = pf.masked_src.find("let geyser_outbound_armed =")
    if geyser_start != -1:
        geyser_tail = pf.masked_src[geyser_start : min(len(pf.masked_src), geyser_start + 55000)]
        jito_disp = geyser_tail.find("submit_jito_and_kolibrio_and_record(")
        if jito_disp != -1:
            jwin = geyser_tail[max(0, jito_disp - 2500) : min(len(geyser_tail), jito_disp + 1500)]
            if "record_dispatch_cooldowns" not in jwin:
                line = pf.offset_to_line(geyser_start + jito_disp)
                findings.append(
                    Finding(
                        probe_id="V-E4.3",
                        stage="E4",
                        severity="P1",
                        file=pf.rel_path,
                        line=line,
                        symbol="record_dispatch_cooldowns",
                        message="Geyser Jito dispatch path does not call `record_dispatch_cooldowns` (asymmetric vs Shred)",
                    )
                )

    return findings


def check_e5_shred_simgate_and_cow_isolation(ir: RustSyntaxIR) -> list[Finding]:
    """V-E5.2 & V-E5.3: Zero unsimulated All-Pay Shred SWQoS & isolated third-party keys."""
    findings: list[Finding] = []
    pf = ir.files.get("src/bin/frankfurt_b2b_engine.rs")
    if not pf:
        return findings

    arm = (
        _find_select_arm(pf, "BrainWake::Shred(PreBlockShredEvent::DecodedSwap")
        or _find_select_arm(pf, "BrainWake::Shred(PreBlockShredSwap")
    )
    if arm:
        open_b, sbody, _ = arm
        # V-E5.2: Look at Live tx_swqos block inside BrainWake::Shred
        idx_ready = sbody.find("let shred_inram_ready =")
        idx_live = sbody.find("if !dry_run && shredstream_live_send", idx_ready if idx_ready != -1 else 0)
        if idx_ready != -1 and idx_live != -1:
            live_blk = sbody[idx_live : min(len(sbody), idx_live + 14000)]
            has_fail_closed = bool(
                re.search(
                    r"if\s+!shred_inram_ready\s*\{[^}]*dual\.tx_swqos\s*=\s*None",
                    live_blk,
                    flags=re.DOTALL,
                )
            )
            if not has_fail_closed:
                line = pf.offset_to_line(open_b + idx_ready)
                findings.append(
                    Finding(
                        probe_id="V-E5.2",
                        stage="E5",
                        severity="P0",
                        file=pf.rel_path,
                        line=line,
                        symbol="shred_inram_ready",
                        message=(
                            "Live `BrainWake::Shred` does not clear `dual.tx_swqos = None` when "
                            "`!shred_inram_ready` — unsimulated All-Pay SWQoS TXs can fire live"
                        ),
                        evidence=pf.norm_src.splitlines()[line - 1].strip(),
                    )
                )
            if "simulate_v0_with_preblock_victim_from_store" not in sbody[idx_ready:]:
                line = pf.offset_to_line(open_b + idx_live)
                findings.append(
                    Finding(
                        probe_id="V-E5.2",
                        stage="E5",
                        severity="P0",
                        file=pf.rel_path,
                        line=line,
                        symbol="CoW_sim_missing",
                        message="Live `BrainWake::Shred` missing `simulate_v0_with_preblock_victim_from_store` CoW gate",
                        evidence="missing simulate_v0_with_preblock_victim_from_store",
                    )
                )

    # V-E5.3: Ensure 0-eviction `CowOverlayGuard` rollback + fallback `synced_guard.remove` + synthetic ALT compression
    svm_pf = ir.files.get("crates/arb-svm-sim/src/lib.rs")
    if svm_pf:
        for fd in svm_pf.fn_defs:
            if fd.name == "simulate_v0_internal":
                sbody = svm_pf.masked_src[fd.body_start_byte : fd.body_end_byte]
                has_cow_rollback = "CowOverlayGuard" in sbody and "guard.rollback()" in sbody
                has_remove_fallback = "synced_guard.remove(" in sbody
                if not has_cow_rollback or not has_remove_fallback:
                    findings.append(
                        Finding(
                            probe_id="V-E5.3",
                            stage="E5",
                            severity="P0",
                            file=svm_pf.rel_path,
                            line=fd.line,
                            symbol="simulate_v0_internal",
                            message="CoW pre-block overlay missing `CowOverlayGuard::rollback` or `synced_accounts.remove` fallback isolation",
                        )
                    )
    return findings


def check_e7_slot_budget_and_rt_locks(ir: RustSyntaxIR) -> list[Finding]:
    """V-E7.1 & V-E7.4: Monotonic slot_tx_packed on all rails + RT blocking checks."""
    findings: list[Finding] = []
    pf = ir.files.get("src/bin/frankfurt_b2b_engine.rs")
    if not pf:
        return findings

    # V-E7.1a: Monotonicity of try_claim_slot_tx_budget
    for fd in pf.fn_defs:
        if fd.name == "slot_tx_budget_exhausted":
            fbody = pf.masked_src[fd.body_start_byte : fd.body_end_byte]
            if ">= max_per_slot" not in fbody or "(cur >> 16) == slot" not in fbody:
                findings.append(
                    Finding(
                        probe_id="V-E7.1",
                        stage="E7",
                        severity="P0",
                        file=pf.rel_path,
                        line=fd.line,
                        symbol="slot_tx_budget_exhausted",
                        message="`slot_tx_budget_exhausted` wrong slot mask or threshold (`>= max_per_slot` required)",
                        evidence="slot_tx_budget_exhausted",
                    )
                )
        if fd.name == "try_claim_slot_tx_budget":
            fbody = pf.masked_src[fd.body_start_byte : fd.body_end_byte]
            if re.search(r"\bcur_slot\s*!=\s*slot\b", fbody):
                m = re.search(r"\bcur_slot\s*!=\s*slot\b", fbody)
                line = pf.offset_to_line(fd.body_start_byte + m.start())
                findings.append(
                    Finding(
                        probe_id="V-E7.1",
                        stage="E7",
                        severity="P0",
                        file=pf.rel_path,
                        line=line,
                        symbol="try_claim_slot_tx_budget",
                        message=(
                            "`try_claim_slot_tx_budget` checks `cur_slot != slot`, allowing older Geyser(S) "
                            "dispatches to reset Shred(S+1) slot budget"
                        ),
                        evidence=pf.norm_src.splitlines()[line - 1].strip(),
                    )
                )

    # V-E7.1b: Multi-rail enforcement of try_claim_slot_tx_budget
    claims_for = {
        "submit_blockrazor_and_record": False,
        "submit_jito_and_kolibrio_and_record": False,
        "submit_erpc_swqos_and_record": False,
    }
    for cs in pf.call_sites:
        if cs.in_test_cfg:
            continue
        if cs.callee in claims_for and cs.enclosing_fn in ("main", "run_frankfurt_b2b_engine"):
            # Look at 4000-char context before callsite for `try_claim_slot_tx_budget`
            ctx = pf.masked_src[max(0, cs.byte_offset - 4000) : cs.byte_offset]
            if "try_claim_slot_tx_budget" in ctx:
                claims_for[cs.callee] = True

    for rail_fn, claimed in claims_for.items():
        if not claimed:
            findings.append(
                Finding(
                    probe_id="V-E7.1",
                    stage="E7",
                    severity="P0",
                    file=pf.rel_path,
                    line=1,
                    symbol=rail_fn,
                    message=f"Live outbound rail `{rail_fn}` bypasses `try_claim_slot_tx_budget` (`slot_tx_packed`)",
                )
            )

    # Check WsB2b bypass
    ws_idx = pf.masked_src.find("run_b2b_websocket_supervisor_with_hooks")
    if ws_idx == -1:
        ws_idx = pf.masked_src.find("run_b2b_websocket_supervisor_with_dry_run")
    if ws_idx != -1:
        ws_win = pf.masked_src[ws_idx : min(len(pf.masked_src), ws_idx + 8000)]
        if "try_claim_slot_tx_budget" not in ws_win:
            line = pf.offset_to_line(ws_idx)
            findings.append(
                Finding(
                    probe_id="V-E7.1",
                    stage="E7",
                    severity="P0",
                    file=pf.rel_path,
                    line=line,
                    symbol="WsB2b",
                    message="B2B WebSocket dispatch closure bypasses `try_claim_slot_tx_budget` (`slot_tx_packed`)",
                )
            )

    # V-E7.4: RT SCHED_FIFO thread hazard check (sync fs write or reqwest blocking in fra-brain-rt)
    rt_pos = pf.norm_src.find("fra-brain-rt")
    if rt_pos != -1:
        rt_win = pf.masked_src[rt_pos : min(len(pf.masked_src), rt_pos + 65000)]
        if "reqwest::blocking" in rt_win:
            findings.append(
                Finding(
                    probe_id="V-E7.4",
                    stage="E7",
                    severity="P1",
                    file=pf.rel_path,
                    line=pf.offset_to_line(rt_pos),
                    symbol="fra-brain-rt",
                    message="Blocking HTTP call inside RT `fra-brain-rt` scope",
                )
            )

    return findings


def check_e9_inflight_leaks(ir: RustSyntaxIR) -> list[Finding]:
    """V-E9.1: `inflight_txs` must NOT increment before fallible `reconcile_tx.try_send` or WS send."""
    findings: list[Finding] = []
    pf = ir.files.get("src/bin/frankfurt_b2b_engine.rs")
    if pf:
        # 1. Silent `let _ = tx.try_send(...)` inside `record_dispatch_and_maybe_queue_reconcile`
        for fd in pf.fn_defs:
            if fd.name == "record_dispatch_and_maybe_queue_reconcile":
                fbody = pf.masked_src[fd.body_start_byte : fd.body_end_byte]
                m = re.search(r"let\s+_\s*=\s*[A-Za-z_][A-Za-z0-9_]*\.try_send\s*\(", fbody)
                if m:
                    line = pf.offset_to_line(fd.body_start_byte + m.start())
                    findings.append(
                        Finding(
                            probe_id="V-E9.1",
                            stage="E9",
                            severity="P0",
                            file=pf.rel_path,
                            line=line,
                            symbol="record_dispatch_and_maybe_queue_reconcile",
                            message=(
                                "`record_dispatch_and_maybe_queue_reconcile` discards `reconcile_tx.try_send` result "
                                "after `inflight_txs.fetch_add(1)` — permanent `inflight_txs` leak disables equity stop-loss"
                            ),
                            evidence=pf.norm_src.splitlines()[line - 1].strip(),
                        )
                    )

        # 2. WsB2b increments infl_ws INSIDE solve_fn BEFORE ws_b2b deadline / sink.send
        ws_idx = pf.masked_src.find("infl_ws.fetch_add(1")
        if ws_idx != -1:
            line = pf.offset_to_line(ws_idx)
            findings.append(
                Finding(
                    probe_id="V-E9.1",
                    stage="E9",
                    severity="P0",
                    file=pf.rel_path,
                    line=line,
                    symbol="infl_ws",
                    message=(
                        "WS B2B increments `inflight_txs` inside `solve_fn` prior to `deadline_ms` drop and "
                        "`sink.send` in `ws_b2b.rs` — leaked phantom TXs disable equity stop-loss"
                    ),
                    evidence=pf.norm_src.splitlines()[line - 1].strip(),
                )
            )

        # 3. Ensure reconciler TTL expiry decrements `infl_rec` (`inflight_txs`)
        exp_pos = pf.masked_src.find("for s in expired_sigs")
        if exp_pos != -1:
            ewin = pf.masked_src[exp_pos : min(len(pf.masked_src), exp_pos + 350)]
            if "infl_rec.fetch_sub" not in ewin:
                line = pf.offset_to_line(exp_pos)
                findings.append(
                    Finding(
                        probe_id="V-E9.1",
                        stage="E9",
                        severity="P0",
                        file=pf.rel_path,
                        line=line,
                        symbol="infl_rec_expiry",
                        message="Reconciler 150-slot TTL expiry leaks `inflight_txs` (missing `infl_rec.fetch_sub`)",
                        evidence="missing infl_rec.fetch_sub",
                    )
                )

    ws_pf = ir.files.get("crates/arb-ofa-b2b/src/ws_b2b.rs")
    if ws_pf:
        solve_pos = ws_pf.masked_src.find("solve_fn(&parsed)")
        dl0_pos = ws_pf.masked_src.find("parsed.deadline_ms == Some(0)")
        dl_pos = ws_pf.masked_src.find("deadline_ms", solve_pos if solve_pos != -1 else 0)
        if solve_pos != -1 and (dl0_pos == -1 or dl0_pos > solve_pos):
            findings.append(
                Finding(
                    probe_id="V-E9.1",
                    stage="E9",
                    severity="P0",
                    file=ws_pf.rel_path,
                    line=ws_pf.offset_to_line(solve_pos),
                    symbol="deadline_ms_zero_guard",
                    message="B2B WS `solve_fn` executes when `deadline_ms == Some(0)` before pre-solve drop",
                    evidence="deadline_ms == Some(0)",
                )
            )
        if solve_pos != -1 and dl_pos != -1 and pf and "infl_ws.fetch_add(1" in pf.masked_src:
            line = ws_pf.offset_to_line(solve_pos)
            findings.append(
                Finding(
                    probe_id="V-E9.1",
                    stage="E9",
                    severity="P0",
                    file=ws_pf.rel_path,
                    line=line,
                    symbol="solve_fn",
                    message="`solve_fn(&parsed)` precedes `deadline_ms` / `sink.send` drop points while dispatch side effects occur inside `solve_fn`",
                    evidence=ws_pf.norm_src.splitlines()[line - 1].strip(),
                )
            )

    return findings


def run_chain_graph_probes(ir: RustSyntaxIR) -> list[Finding]:
    findings: list[Finding] = []
    findings.extend(check_e1_select_drain_bypass(ir))
    findings.extend(check_e1_locks_across_await(ir))
    findings.extend(check_e1_shred_bad_batches(ir))
    findings.extend(check_e3_curator_order(ir))
    findings.extend(check_e4_shred_geyser_parity(ir))
    findings.extend(check_e5_shred_simgate_and_cow_isolation(ir))
    findings.extend(check_e7_slot_budget_and_rt_locks(ir))
    findings.extend(check_e9_inflight_leaks(ir))
    return findings
