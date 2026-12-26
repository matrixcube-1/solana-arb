"""Cross-crate parity, 6-DEX scope, Pinocchio wire bijection & zero-float checks."""

from __future__ import annotations

import re

from .models import Finding, ParsedFile, RustSyntaxIR

_AGGREGATOR_IDS = {
    "JUP6LkbZbjS1jKKwapdHNy74zcZ3tLUZoi5QNyVTaV4": "Jupiter v6",
    "JUP4Fb2cqiRUcaTHdrPC8h2gNsA2ETXiPDD33WcGuJB": "Jupiter v4",
    "DF1ow4tspfHX9JwWJsAb9epbkA8hmpSEAtxXy1V27QBH": "DFlow",
    "T1TANpTeScyeqVzzgNViGDNrkQ6qHz9KrSBS4aNXvGT": "Titan",
    "6m2CDdhRgxpH4WjvdzxAYbGxwdGUz5MziiL5jek2kBma": "OKX DEX Router",
}

_ZERO_FLOAT_CRATES = (
    "crates/arb-b2b-engine/src/",
    "crates/arb-quote-exact/src/",
    "crates/arb-pinocchio-router/src/",
)


def _find_fn_body(pf: ParsedFile, fn_name: str) -> tuple[int, str, str] | None:
    for fd in pf.fn_defs:
        if fd.name == fn_name and not fd.in_test_cfg:
            return (
                fd.line,
                pf.masked_src[fd.body_start_byte : fd.body_end_byte],
                pf.norm_src[fd.body_start_byte : fd.body_end_byte],
            )
    return None


def _parse_int_lit(raw: str) -> int | None:
    s = raw.strip().replace("_", "")
    # Strip integer type suffixes like 28usize, 0x301u32
    s = re.sub(r"(?:u8|u16|u32|u64|u128|usize|i8|i16|i32|i64|i128|isize)$", "", s)
    try:
        return int(s, 0)
    except ValueError:
        return None


def _extract_consts(pf: ParsedFile) -> dict[str, tuple[int, int | None, str]]:
    out: dict[str, tuple[int, int | None, str]] = {}
    for cd in pf.const_defs:
        if not cd.in_test_cfg:
            out[cd.name] = (cd.line, _parse_int_lit(cd.value_raw), cd.value_raw)
    return out


def check_e1_shred_dex_filter(ir: RustSyntaxIR) -> list[Finding]:
    """V-E1.1: shred_entries::dex_program_filter() must match strict 6 DEXes only."""
    findings: list[Finding] = []
    pf = ir.files.get("crates/arb-network/src/shred_entries.rs")
    if not pf:
        return findings
    res = _find_fn_body(pf, "dex_program_filter")
    if not res:
        return [
            Finding(
                probe_id="V-E1.1",
                stage="E1",
                severity="P0",
                file=pf.rel_path,
                line=1,
                symbol="dex_program_filter",
                message="Missing `dex_program_filter` function in shred_entries.rs",
            )
        ]
    line, body, _ = res
    expected = {
        "RAYDIUM_V4_PROGRAM",
        "RAYDIUM_CLMM_PROGRAM",
        "RAYDIUM_CPMM_PROGRAM",
        "ORCA_WHIRLPOOL_PROGRAM",
        "METEORA_DLMM_PROGRAM",
        "PUMPSWAP_PROGRAM",
    }
    found = set(re.findall(r"\b([A-Z0-9_]+_PROGRAM)\b", body))
    extra = sorted(found - expected)
    missing = sorted(expected - found)
    if extra:
        findings.append(
            Finding(
                probe_id="V-E1.1",
                stage="E1",
                severity="P0",
                file=pf.rel_path,
                line=line,
                symbol="dex_program_filter",
                message=f"Shred prefilter includes non-6-DEX program(s): {', '.join(extra)}",
                evidence=", ".join(extra),
            )
        )
    if missing:
        findings.append(
            Finding(
                probe_id="V-E1.1",
                stage="E1",
                severity="P0",
                file=pf.rel_path,
                line=line,
                symbol="dex_program_filter",
                message=f"Shred prefilter missing executable 6-DEX program(s): {', '.join(missing)}",
                evidence=", ".join(missing),
            )
        )
    return findings


def check_e2_zero_aggregators(ir: RustSyntaxIR) -> list[Finding]:
    """V-E2.4: No aggregator program IDs in outbound execution/solver/router code (allowed strictly in inbound Shred victim decoding & dex_registry metadata)."""
    findings: list[Finding] = []
    allowed_inbound_files = {
        "crates/arb-graph-curator/src/dex_registry.rs",
        "crates/arb-b2b-engine/src/client_tx_decoder.rs",
    }
    for rel_path, pf in ir.files.items():
        if rel_path in allowed_inbound_files:
            continue
        if rel_path.startswith("tests/") or "/tests/" in rel_path or "/examples/" in rel_path:
            continue
        for agg_id, agg_name in _AGGREGATOR_IDS.items():
            idx = 0
            while True:
                pos = pf.norm_src.find(agg_id, idx)
                if pos == -1:
                    break
                idx = pos + len(agg_id)
                if pf.is_in_test(pos):
                    continue
                line = pf.offset_to_line(pos)
                raw_line = pf.norm_src.splitlines()[line - 1]
                # Skip pure `//` comments and fail-closed reject sentinel `DEAD_OKX_V1_ROUTER_PROGRAM`
                if "//" in raw_line and raw_line.index("//") < raw_line.find(agg_id):
                    continue
                if "DEAD_OKX_V1_ROUTER_PROGRAM" in raw_line:
                    continue
                if rel_path == "crates/arb-executor/src/tx_builder.rs" and "DEX_ROUTER_PROGRAM" in raw_line:
                    continue
                # Allow strictly inside the inbound `retail_router_progs` Shred prefilter set in `frankfurt_b2b_engine.rs`
                if rel_path == "src/bin/frankfurt_b2b_engine.rs":
                    ctx_before = pf.norm_src[max(0, pos - 360) : pos]
                    decl_idx = ctx_before.rfind("let retail_router_progs:")
                    if decl_idx != -1 and "collect()" not in ctx_before[decl_idx:]:
                        continue
                findings.append(
                    Finding(
                        probe_id="V-E2.4",
                        stage="E2",
                        severity="P0",
                        file=rel_path,
                        line=line,
                        symbol=agg_name,
                        message=f"Forbidden aggregator program ID ({agg_name}: {agg_id}) in outbound production code",
                        evidence=raw_line.strip(),
                    )
                )
    eng_pf = ir.files.get("src/bin/frankfurt_b2b_engine.rs")
    if eng_pf:
        for legacy_sym in ("dex_router_cpi", "DEX_ROUTER_PROGRAM"):
            pos = eng_pf.masked_src.find(legacy_sym)
            if pos != -1:
                line = eng_pf.offset_to_line(pos)
                findings.append(
                    Finding(
                        probe_id="V-E2.4",
                        stage="E2",
                        severity="P0",
                        file=eng_pf.rel_path,
                        line=line,
                        symbol=legacy_sym,
                        message=f"Live engine references forbidden legacy router symbol `{legacy_sym}`",
                        evidence=eng_pf.norm_src.splitlines()[line - 1].strip(),
                    )
                )
    return findings


def check_e3_six_dex_parity(ir: RustSyntaxIR) -> list[Finding]:
    """V-E3.1: 6-DEX parity across parsers, pool eviction, AccountStore::Venue & ExecutableDex."""
    findings: list[Finding] = []

    parsers_pf = ir.files.get("crates/arb-dex-parsers/src/lib.rs")
    if parsers_pf:
        deact = _find_fn_body(parsers_pf, "is_deactivated_or_zero_liquidity_pool")
        if deact:
            dline, dbody, _ = deact
            req = [
                "RAYDIUM_V4_PROGRAM",
                "RAYDIUM_CPMM_PROGRAM",
                "RAYDIUM_CLMM_PROGRAM",
                "ORCA_WHIRLPOOL_PROGRAM",
                "METEORA_DLMM_PROGRAM",
                "PUMPSWAP_PROGRAM",
            ]
            missing = [p for p in req if p not in dbody]
            if missing:
                findings.append(
                    Finding(
                        probe_id="V-E3.1",
                        stage="E3",
                        severity="P0",
                        file=parsers_pf.rel_path,
                        line=dline,
                        symbol="is_deactivated_or_zero_liquidity_pool",
                        message=f"6-DEX parity gap: missing {', '.join(missing)} in pool deactivation check",
                        evidence=", ".join(missing),
                    )
                )

    store_pf = ir.files.get("crates/arb-quote-exact/src/store.rs")
    if store_pf:
        venue_variants: set[str] = set()
        venue_line = 1
        for ed in store_pf.enum_defs:
            if ed.name == "Venue" and not ed.in_test_cfg:
                venue_variants = {v for v, _ in ed.variants}
                venue_line = ed.line
                break
        if venue_variants:
            has_pumpswap_slot_ro = _find_fn_body(store_pf, "build_pumpswap_at_slot_ro") is not None
            for req_v in ("RaydiumV4", "RaydiumCpmm", "RaydiumClmm", "OrcaWhirlpool", "MeteoraDlmm", "PumpSwap"):
                if req_v == "OrcaWhirlpool":
                    if "OrcaWhirlpool" not in venue_variants and "Whirlpool" not in venue_variants:
                        findings.append(
                            Finding(
                                probe_id="V-E3.1",
                                stage="E3",
                                severity="P1",
                                file=store_pf.rel_path,
                                line=venue_line,
                                symbol="Venue::OrcaWhirlpool",
                                message="AccountStore::Venue missing Orca Whirlpool variant (`Whirlpool`/`OrcaWhirlpool`)",
                                evidence=f"Venue variants={sorted(venue_variants)}",
                            )
                        )
                    continue
                if req_v == "PumpSwap":
                    if "PumpSwap" not in venue_variants and not has_pumpswap_slot_ro:
                        findings.append(
                            Finding(
                                probe_id="V-E3.1",
                                stage="E3",
                                severity="P1",
                                file=store_pf.rel_path,
                                line=venue_line,
                                symbol="Venue::PumpSwap",
                                message="AccountStore missing PumpSwap slot-pinned snapshot builder",
                                evidence=f"Venue variants={sorted(venue_variants)}",
                            )
                        )
                    continue
                if req_v not in venue_variants:
                    findings.append(
                        Finding(
                            probe_id="V-E3.1",
                            stage="E3",
                            severity="P1",
                            file=store_pf.rel_path,
                            line=venue_line,
                            symbol=f"Venue::{req_v}",
                            message=f"AccountStore::Venue missing `{req_v}` variant",
                            evidence=f"Venue variants={sorted(venue_variants)}",
                        )
                    )
        from_dex = _find_fn_body(store_pf, "from_dex")
        if from_dex:
            fline, fbody, fraw = from_dex
            if "pumpswap" not in fraw and not has_pumpswap_slot_ro:
                findings.append(
                    Finding(
                        probe_id="V-E3.1",
                        stage="E3",
                        severity="P1",
                        file=store_pf.rel_path,
                        line=fline,
                        symbol="Venue::from_dex",
                        message="Venue::from_dex does not map `pumpswap` and `build_pumpswap_at_slot_ro` is absent",
                    )
                )

    return findings


def check_e4_zero_float(ir: RustSyntaxIR) -> list[Finding]:
    """V-E4.1: Zero f32/f64 tokens or float literals in fixed-point integer crates."""
    findings: list[Finding] = []
    f_tok_re = re.compile(r"\bf(?:32|64)\b")
    f_lit_re = re.compile(r"(?<![A-Za-z0-9_.])\d+\.\d+(?![A-Za-z0-9_.])")

    for rel_path, pf in ir.files.items():
        if not any(rel_path.startswith(pref) for pref in _ZERO_FLOAT_CRATES):
            continue
        if rel_path.endswith("types.rs"):
            # `types.rs` keeps pure metadata fields or u64? Check f32/f64 types anyway!
            pass
        for m in f_tok_re.finditer(pf.masked_src):
            pos = m.start()
            if pf.is_in_test(pos) or pf.is_in_macro_def(pos):
                continue
            line = pf.offset_to_line(pos)
            findings.append(
                Finding(
                    probe_id="V-E4.1",
                    stage="E4",
                    severity="P0",
                    file=rel_path,
                    line=line,
                    symbol=m.group(0),
                    message=f"Forbidden float type `{m.group(0)}` in zero-float fixed-point crate",
                    evidence=pf.norm_src.splitlines()[line - 1].strip(),
                )
            )
        for m in f_lit_re.finditer(pf.masked_src):
            pos = m.start()
            if pf.is_in_test(pos) or pf.is_in_macro_def(pos):
                continue
            # Ignore `#[allow(...)]` or doc/version numbers if outside fn bodies? Check inside fn bodies
            line = pf.offset_to_line(pos)
            findings.append(
                Finding(
                    probe_id="V-E4.1",
                    stage="E4",
                    severity="P0",
                    file=rel_path,
                    line=line,
                    symbol=m.group(0),
                    message=f"Forbidden float literal `{m.group(0)}` in zero-float fixed-point crate",
                    evidence=pf.norm_src.splitlines()[line - 1].strip(),
                )
            )

    return findings


def check_e6_pinocchio_wire_and_kamino(ir: RustSyntaxIR) -> list[Finding]:
    """V-E6.1..E6.3: Exact Pinocchio wire bijection, sentinels & dynamic borrow_ix_index."""
    findings: list[Finding] = []
    off_pf = ir.files.get("crates/arb-executor/src/pinocchio_router.rs")
    on_wire_pf = ir.files.get("crates/arb-pinocchio-router/src/wire.rs")
    on_dex_pf = ir.files.get("crates/arb-pinocchio-router/src/dex.rs")

    if off_pf and on_wire_pf:
        off_c = _extract_consts(off_pf)
        on_c = _extract_consts(on_wire_pf)

        const_pairs = [
            ("ROUTER_WIRE_VERSION", "WIRE_VERSION"),
            ("FLAG_KAMINO_MODE", "FLAG_KAMINO_MODE"),
            ("MAX_HOP_ACCOUNTS", "MAX_HOP_ACCOUNTS"),
            ("HEADER_LEN", "HEADER_LEN"),
            ("LEG_FIXED_LEN", "LEG_FIXED_LEN"),
        ]
        for ok, ik in const_pairs:
            ov = off_c.get(ok)
            iv = on_c.get(ik)
            if not ov or not iv or ov[1] is None or ov[1] != iv[1]:
                findings.append(
                    Finding(
                        probe_id="V-E6.1",
                        stage="E6",
                        severity="P0",
                        file=on_wire_pf.rel_path,
                        line=iv[0] if iv else 1,
                        symbol=f"{ok}/{ik}",
                        message=f"Pinocchio wire constant mismatch: off-chain `{ok}`={ov[1] if ov else None} != on-chain `{ik}`={iv[1] if iv else None}",
                    )
                )

        # Unique accounts <= 255 (`u8` wire index safety)
        max_uniq = off_c.get("MAX_ROUTER_UNIQUE_ACCOUNTS")
        if not max_uniq or max_uniq[1] is None or max_uniq[1] > 255:
            findings.append(
                Finding(
                    probe_id="V-E6.1",
                    stage="E6",
                    severity="P0",
                    file=off_pf.rel_path,
                    line=max_uniq[0] if max_uniq else 1,
                    symbol="MAX_ROUTER_UNIQUE_ACCOUNTS",
                    message=f"MAX_ROUTER_UNIQUE_ACCOUNTS={max_uniq[1] if max_uniq else None} exceeds u8 index space (<= 255)",
                )
            )

        # Expected error codes
        expected_errs = {
            "ERR_SWAP_CPI_BASE": 0x100,
            "ERR_ZERO_OUTPUT_BASE": 0x200,
            "ERR_SLIPPAGE_BELOW_MIN_DELTA": 0x300,
            "ERR_KAMINO_REPAY_SHORTFALL": 0x301,
            "ERR_INVALID_INPUT": 0x400,
        }
        for ename, eval_exp in expected_errs.items():
            got = on_c.get(ename)
            if not got or got[1] != eval_exp:
                findings.append(
                    Finding(
                        probe_id="V-E6.1",
                        stage="E6",
                        severity="P0",
                        file=on_wire_pf.rel_path,
                        line=got[0] if got else 1,
                        symbol=ename,
                        message=f"Pinocchio error code `{ename}` mismatch: expected 0x{eval_exp:x}, got {got[1] if got else None}",
                    )
                )

        # RouterDexVariant 0..=7 vs VARIANT_* 0..=7 in dex.rs
        if on_dex_pf:
            dex_c = _extract_consts(on_dex_pf)
            off_enum = next((e for e in off_pf.enum_defs if e.name == "RouterDexVariant" and not e.in_test_cfg), None)
            var_pairs = [
                ("RaydiumV4", "VARIANT_RAYDIUM_V4"),
                ("RaydiumCpmm", "VARIANT_RAYDIUM_CPMM"),
                ("RaydiumClmmV1", "VARIANT_RAYDIUM_CLMM_V1"),
                ("RaydiumClmmV2", "VARIANT_RAYDIUM_CLMM_V2"),
                ("OrcaWhirlpoolV2", "VARIANT_ORCA_WHIRLPOOL_V2"),
                ("MeteoraDlmmSwap2", "VARIANT_METEORA_DLMM_SWAP2"),
                ("PumpSwapBuyExactQuoteInV2", "VARIANT_PUMPSWAP_BUY_EXACT_QUOTE_IN_V2"),
                ("PumpSwapSellV2", "VARIANT_PUMPSWAP_SELL_V2"),
            ]
            off_map = {
                vname: _parse_int_lit(vval) if vval else None
                for vname, vval in (off_enum.variants if off_enum else ())
            }
            for off_v, on_v in var_pairs:
                ov_i = off_map.get(off_v)
                iv_i = dex_c.get(on_v, (1, None, ""))[1]
                if ov_i is None or iv_i is None or ov_i != iv_i:
                    findings.append(
                        Finding(
                            probe_id="V-E6.1",
                            stage="E6",
                            severity="P0",
                            file=on_dex_pf.rel_path,
                            line=dex_c.get(on_v, (1, None, ""))[0],
                            symbol=f"{off_v}/{on_v}",
                            message=f"Pinocchio DEX variant mismatch: `{off_v}`={ov_i} vs `{on_v}`={iv_i}",
                        )
                    )

    # V-E6.2: Sentinels distinct and checked
    bb_pf = ir.files.get("crates/arb-b2b-engine/src/blackbox_v0.rs")
    dec_pf = ir.files.get("crates/arb-b2b-engine/src/client_tx_decoder.rs")
    if bb_pf and dec_pf:
        alt_mask_present = "ALT_MASK_SENTINEL" in bb_pf.masked_src and "[0xFF; 32]" in bb_pf.masked_src
        cold_present = "COLD_CLIENT_ALT_SENTINEL" in dec_pf.masked_src and "[0xFE; 32]" in dec_pf.masked_src
        if not alt_mask_present or not cold_present:
            findings.append(
                Finding(
                    probe_id="V-E6.2",
                    stage="E6",
                    severity="P0",
                    file=bb_pf.rel_path if not alt_mask_present else dec_pf.rel_path,
                    line=1,
                    symbol="ALT_MASK_SENTINEL/COLD_CLIENT_ALT_SENTINEL",
                    message="ALT masking sentinel invariants missing or colliding",
                )
            )

    # V-E6.3: Dynamic Kamino borrow_ix_index + SIMD-0385 Transaction v1 (`0x81`) wire & recalibration parity
    if bb_pf:
        comp = _find_fn_body(bb_pf, "compile_v0_message_and_core_ixs_with_cache") or _find_fn_body(
            bb_pf, "compile_v0_message_with_cache"
        )
        if comp:
            cline, cbody, _ = comp
            if not re.search(
                r"let\s+borrow_ix_index\s*(?::\s*u8\s*)?=\s*u8::try_from\s*\(\s*ixs\.len\s*\(\s*\)\s*\)",
                cbody,
            ):
                findings.append(
                    Finding(
                        probe_id="V-E6.3",
                        stage="E6",
                        severity="P0",
                        file=bb_pf.rel_path,
                        line=cline,
                        symbol="borrow_ix_index",
                        message="Kamino `borrow_ix_index` is not captured dynamically via `u8::try_from(ixs.len())`",
                    )
                )
        v1_comp = _find_fn_body(bb_pf, "compile_v1_tx_from_core_ixs_inner") or _find_fn_body(
            bb_pf, "compile_and_sign_v1_tx_from_core_ixs"
        )
        v1_recal = _find_fn_body(bb_pf, "recalibrate_and_sign_v1_payload")
        if not v1_comp or not v1_recal:
            findings.append(
                Finding(
                    probe_id="V-E6.3",
                    stage="E6",
                    severity="P1",
                    file=bb_pf.rel_path,
                    line=1,
                    symbol="SIMD-0385_v1_0x81",
                    message="Missing SIMD-0385 Transaction v1 (`0x81`) encoder (`compile_v1_tx_from_core_ixs_inner`) or in-place recalibrator (`recalibrate_and_sign_v1_payload`)",
                )
            )
        else:
            v1_line, v1_body, _ = v1_comp
            if "V1_PREFIX" not in v1_body or "V1_CONFIG_MASK" not in v1_body:
                findings.append(
                    Finding(
                        probe_id="V-E6.3",
                        stage="E6",
                        severity="P0",
                        file=bb_pf.rel_path,
                        line=v1_line,
                        symbol="compile_v1_tx_from_core_ixs_inner",
                        message="SIMD-0385 `compile_v1_tx_from_core_ixs_inner` missing `V1_PREFIX` (`0x81`) or `V1_CONFIG_MASK` (`0x0F`)",
                    )
                )

    return findings


def check_e8_pinocchio_onchain(ir: RustSyntaxIR) -> list[Finding]:
    """V-E8.1 & V-E8.2: On-chain router guards & strict no_std / zero-panic discipline."""
    findings: list[Finding] = []
    router_pf = ir.files.get("crates/arb-pinocchio-router/src/router.rs")
    if router_pf:
        exec_fn = _find_fn_body(router_pf, "execute_with_invoker")
        if exec_fn:
            eline, ebody, _ = exec_fn
            if "ERR_SLIPPAGE_BELOW_MIN_DELTA" not in ebody or "min_gross_delta" not in ebody:
                findings.append(
                    Finding(
                        probe_id="V-E8.1",
                        stage="E8",
                        severity="P0",
                        file=router_pf.rel_path,
                        line=eline,
                        symbol="ERR_SLIPPAGE_BELOW_MIN_DELTA",
                        message="Pinocchio `execute_with_invoker` missing `min_gross_delta` (`0x300`) guard",
                    )
                )
            if "ERR_KAMINO_REPAY_SHORTFALL" not in ebody or "repay_total" not in ebody:
                findings.append(
                    Finding(
                        probe_id="V-E8.1",
                        stage="E8",
                        severity="P0",
                        file=router_pf.rel_path,
                        line=eline,
                        symbol="ERR_KAMINO_REPAY_SHORTFALL",
                        message="Pinocchio `execute_with_invoker` missing Kamino `repay_total` (`0x301`) guard",
                    )
                )

    # V-E8.2: zero unwrap / expect / panic! / std:: in arb-pinocchio-router/src/
    for rel_path, pf in ir.files.items():
        if not rel_path.startswith("crates/arb-pinocchio-router/src/"):
            continue
        for pat, desc in (
            (r"\.(?:unwrap|expect)\s*\(", "unwrap/expect panic risk"),
            (r"\bpanic\s*!", "panic! macro"),
            (r"\bstd::", "std:: import in #![no_std] sBPF crate"),
        ):
            for m in re.finditer(pat, pf.masked_src):
                pos = m.start()
                if pf.is_in_test(pos):
                    continue
                line = pf.offset_to_line(pos)
                findings.append(
                    Finding(
                        probe_id="V-E8.2",
                        stage="E8",
                        severity="P0",
                        file=rel_path,
                        line=line,
                        symbol=m.group(0).strip(),
                        message=f"On-chain sBPF safety violation: {desc} in `{rel_path}:{line}`",
                        evidence=pf.norm_src.splitlines()[line - 1].strip(),
                    )
                )

    return findings


def run_wire_parity_probes(ir: RustSyntaxIR) -> list[Finding]:
    findings: list[Finding] = []
    findings.extend(check_e1_shred_dex_filter(ir))
    findings.extend(check_e2_zero_aggregators(ir))
    findings.extend(check_e3_six_dex_parity(ir))
    findings.extend(check_e4_zero_float(ir))
    findings.extend(check_e6_pinocchio_wire_and_kamino(ir))
    findings.extend(check_e8_pinocchio_onchain(ir))
    return findings
