"""Stage E2 compile-without-cargo checks: call-site arity & lexical identifier scope."""

from __future__ import annotations

import re

from .models import Finding, FnDef, ParsedFile, RustSyntaxIR

_STD_VALUE_MACROS = frozenset(
    {
        "info",
        "warn",
        "error",
        "debug",
        "trace",
        "format",
        "println",
        "eprintln",
        "print",
        "eprint",
        "write",
        "writeln",
        "vec",
        "matches",
        "assert",
        "assert_eq",
        "assert_ne",
        "debug_assert",
        "debug_assert_eq",
        "debug_assert_ne",
        "bail",
        "ensure",
        "anyhow",
        "panic",
        "unreachable",
        "todo",
        "unimplemented",
    }
)

_IGNORED_CALL_NAMES = frozenset(
    {
        "Some",
        "None",
        "Ok",
        "Err",
        "Box",
        "Arc",
        "Rc",
        "Vec",
        "String",
        "format",
        "vec",
        "println",
        "eprintln",
        "assert",
        "matches",
        "cfg",
        "main",
        "default",
        "new",
        "from",
        "into",
        "try_from",
        "try_into",
        "clone",
        "drop",
    }
)

_RUST_LANG_TOKENS = frozenset(
    {
        "self",
        "super",
        "crate",
        "true",
        "false",
        "as",
        "async",
        "await",
        "break",
        "const",
        "continue",
        "dyn",
        "else",
        "enum",
        "extern",
        "fn",
        "for",
        "if",
        "impl",
        "in",
        "let",
        "loop",
        "match",
        "mod",
        "move",
        "mut",
        "pub",
        "ref",
        "return",
        "static",
        "struct",
        "trait",
        "type",
        "unsafe",
        "use",
        "where",
        "while",
        "try",
        "box",
        "yield",
    }
)


def cfg_active_for_linux_solana(cfg_preds: tuple[str, ...]) -> bool:
    """Return True if a #[cfg(...)] stack is active under Linux + --features solana."""
    for c in cfg_preds:
        c_compact = re.sub(r"\s+", "", c)
        if 'not(feature="solana")' in c_compact:
            return False
        if "target_os=\"windows\"" in c_compact or c_compact == "windows":
            return False
        if "kani" in c_compact or "fuzzing" in c_compact:
            return False
        if re.search(r"(?<![a-zA-Z_])test(?![a-zA-Z_])", c_compact) and "not(test)" not in c_compact:
            return False
    return True


def _extract_pattern_idents(pat: str, out: set[str]) -> None:
    """Extract bound variable names from a Rust pattern."""
    # Remove type annotations inside `ident: Type` when clearly a single param or typed let
    for m in re.finditer(r"\b([a-z_][A-Za-z0-9_]*)\b", pat):
        tok = m.group(1)
        if tok in _RUST_LANG_TOKENS or tok == "_":
            continue
        # If immediately followed by `::`, it's a path/enum/mod prefix, not a binder
        end = m.end()
        rest = pat[end:].lstrip()
        if rest.startswith("::"):
            continue
        # In `Struct { field: binder }`, `field` followed by single `:` is a field label, not binder
        if rest.startswith(":") and not rest.startswith("::"):
            # Wait: `let x: u64` -> `x` IS the binder! Distinguish struct field vs let-typed:
            # In `Struct { field: pat }`, there is `{` in pat before `m.start()` at brace depth > 0
            before = pat[: m.start()]
            if before.count("{") > before.count("}"):
                continue
        out.add(tok)


def _collect_local_binders(pf: ParsedFile, fd: FnDef) -> tuple[set[str], set[str]]:
    """Collect (bound_vars_before_any_use, shadowed_fn_names) inside `fd`."""
    bound: set[str] = set()
    for prm in fd.params:
        _extract_pattern_idents(prm.pattern_raw, bound)
    if fd.has_self:
        bound.add("self")

    body = pf.masked_src[fd.body_start_byte : fd.body_end_byte]

    # 1. `let [mut] PAT [: Type] [= ...];` (use balanced scan from `let `)
    for m in re.finditer(r"\blet\b", body):
        j = m.end()
        n = len(body)
        dp = db = dk = da = 0
        pat_end = n
        while j < n:
            ch = body[j]
            if ch == "(":
                dp += 1
            elif ch == ")":
                dp = max(0, dp - 1)
            elif ch == "{":
                db += 1
            elif ch == "}":
                db = max(0, db - 1)
            elif ch == "[":
                dk += 1
            elif ch == "]":
                dk = max(0, dk - 1)
            elif ch == "<":
                da += 1
            elif ch == ">" and da > 0:
                da -= 1
            elif dp == 0 and db == 0 and dk == 0 and da == 0:
                if ch == "=" or ch == ";":
                    pat_end = j
                    break
            j += 1
        pat_raw = body[m.end() : pat_end]
        # Strip top-level `: Type` annotation in `let x: Type`
        dp = db = dk = da = 0
        colon_cut = len(pat_raw)
        for idx, ch in enumerate(pat_raw):
            if ch == "(":
                dp += 1
            elif ch == ")":
                dp = max(0, dp - 1)
            elif ch == "{":
                db += 1
            elif ch == "}":
                db = max(0, db - 1)
            elif ch == "[":
                dk += 1
            elif ch == "]":
                dk = max(0, dk - 1)
            elif ch == "<":
                da += 1
            elif ch == ">" and da > 0:
                da -= 1
            elif ch == ":" and dp == 0 and db == 0 and dk == 0 and da == 0:
                if not (idx + 1 < len(pat_raw) and pat_raw[idx + 1] == ":") and not (
                    idx > 0 and pat_raw[idx - 1] == ":"
                ):
                    colon_cut = idx
                    break
        _extract_pattern_idents(pat_raw[:colon_cut], bound)

    # 2. `for PAT in`
    for m in re.finditer(r"\bfor\b(.*?)\bin\b", body, flags=re.DOTALL):
        if len(m.group(1)) < 240:
            _extract_pattern_idents(m.group(1), bound)

    # 3. `if let PAT =` / `while let PAT =` handled by rule 1 (`let ... =`)!

    # 4. Linear O(N) `match` / enum / struct / select! arm pattern scanner (zero regex backtracking)
    idx_arrow = body.find("=>")
    n_body = len(body)
    while idx_arrow != -1:
        look_start = max(0, idx_arrow - 700)
        dp = db = dk = 0
        arm_start_rel = look_start
        idx = idx_arrow - 1
        while idx >= look_start:
            ch = body[idx]
            if ch == ")":
                dp += 1
            elif ch == "(":
                if dp == 0:
                    arm_start_rel = idx + 1
                    break
                dp -= 1
            elif ch == "}":
                if dp == 0 and db == 0 and dk == 0:
                    after = body[idx + 1 : idx_arrow].lstrip()
                    # Previous match-arm `{ ... }` block closes BEFORE current arm unless followed by `,`, `|`, `)`, or `if`
                    if after and not (
                        after.startswith("if ")
                        or after.startswith("if\n")
                        or after.startswith("|")
                        or after.startswith(",")
                        or after.startswith(")")
                    ):
                        arm_start_rel = idx + 1
                        break
                db += 1
            elif ch == "{":
                if db == 0:
                    arm_start_rel = idx + 1
                    break
                db -= 1
            elif ch == "]":
                dk += 1
            elif ch == "[":
                if dk == 0:
                    arm_start_rel = idx + 1
                    break
                dk -= 1
            elif dp == 0 and db == 0 and dk == 0:
                if ch == ";" or (ch == "," and idx > look_start):
                    arm_start_rel = idx + 1
                    break
                if ch == ">" and idx > look_start and body[idx - 1] == "=":
                    arm_start_rel = idx + 1
                    break
            idx -= 1
        arm_hdr = body[arm_start_rel:idx_arrow]
        guard_cut = len(arm_hdr)
        for im in re.finditer(r"\bif\b", arm_hdr):
            sub_before = arm_hdr[: im.start()]
            if (
                sub_before.count("(") == sub_before.count(")")
                and sub_before.count("{") == sub_before.count("}")
                and sub_before.count("[") == sub_before.count("]")
            ):
                guard_cut = im.start()
                break
        _extract_pattern_idents(arm_hdr[:guard_cut], bound)
        idx_arrow = body.find("=>", idx_arrow + 2)
        if idx_arrow >= n_body:
            break

    # 5. Closure args `|a, b|` or multi-line `|q: u64,\n memo: &mut ...|`
    for m in re.finditer(r"(?<![|])\|([^|;{}]{1,600})\|(?![|])", body):
        cand = m.group(1)
        if "=>" in cand:
            continue
        if "." in cand and ":" not in cand:
            continue
        _extract_pattern_idents(cand, bound)

    # 6. Local `fn`, `const`, `static`, `use` inside body
    for m in re.finditer(r"\b(?:fn|const|static)\s+([A-Za-z_][A-Za-z0-9_]*)", body):
        bound.add(m.group(1))
    for m in re.finditer(r"\buse\s+([^;]+);", body):
        for idm in re.finditer(r"\b([A-Za-z_][A-Za-z0-9_]*)\b", m.group(1)):
            bound.add(idm.group(1))

    return bound, set(bound)


def run_arity_probe(ir: RustSyntaxIR) -> list[Finding]:
    """V-E2.1: Workspace call-site arity verification without cargo."""
    findings: list[Finding] = []

    # 1. Workspace-unique long functions/methods (>= 12 chars, unique arity across all active defs)
    active_defs_by_name: dict[str, list[FnDef]] = {}
    for name, defs in ir.fn_index.items():
        if name in _IGNORED_CALL_NAMES:
            continue
        act = [d for d in defs if not d.in_test_cfg and cfg_active_for_linux_solana(d.cfg_predicates)]
        if act:
            active_defs_by_name[name] = act

    unique_ws_sigs: dict[str, FnDef] = {}
    for name, defs in active_defs_by_name.items():
        if len(name) < 12:
            continue
        arities = {(d.has_self, d.non_self_param_count) for d in defs}
        if len(arities) == 1:
            unique_ws_sigs[name] = defs[0]

    # 2. Per-file unique free functions (no impl_target)
    for rel_path, pf in ir.files.items():
        if rel_path.startswith("tests/") or "/tests/" in rel_path or "/examples/" in rel_path:
            continue
        free_by_name: dict[str, list[FnDef]] = {}
        method_names_in_file: set[str] = set()
        for fd in pf.fn_defs:
            if fd.in_test_cfg or not cfg_active_for_linux_solana(fd.cfg_predicates):
                continue
            if fd.impl_target is not None or fd.has_self:
                method_names_in_file.add(fd.name)
            else:
                free_by_name.setdefault(fd.name, []).append(fd)

        unique_file_free: dict[str, FnDef] = {}
        for name, fds in free_by_name.items():
            if name in _IGNORED_CALL_NAMES or name in method_names_in_file:
                continue
            arities = {d.non_self_param_count for d in fds}
            if len(arities) == 1:
                unique_file_free[name] = fds[0]

        # Cache local binders per enclosing fn to avoid shadowing false positives
        local_cache: dict[tuple[str, int], set[str]] = {}
        fn_by_key = {(fd.name, fd.line): fd for fd in pf.fn_defs}

        for cs in pf.call_sites:
            if cs.in_test_cfg or cs.in_macro:
                continue
            enc_fd = (
                fn_by_key.get((cs.enclosing_fn, cs.enclosing_fn_line))
                if cs.enclosing_fn and cs.enclosing_fn_line
                else None
            )
            if enc_fd is not None and not cfg_active_for_linux_solana(enc_fd.cfg_predicates):
                continue

            # Local free function check (only bare or `self::` calls)
            if not cs.is_method_call and cs.callee in unique_file_free:
                if "::" not in cs.qual_callee or cs.qual_callee.startswith("self::"):
                    target_fd = unique_file_free[cs.callee]
                    # Skip if shadowed by local variable/closure in enclosing fn
                    if enc_fd is not None:
                        lkey = (enc_fd.name, enc_fd.line)
                        if lkey not in local_cache:
                            local_cache[lkey], _ = _collect_local_binders(pf, enc_fd)
                        if cs.callee in local_cache[lkey]:
                            continue
                    if cs.arg_count != target_fd.non_self_param_count:
                        findings.append(
                            Finding(
                                probe_id="V-E2.1",
                                stage="E2",
                                severity="P0",
                                file=rel_path,
                                line=cs.line,
                                symbol=cs.callee,
                                message=(
                                    f"Arity mismatch calling `{cs.callee}`: got {cs.arg_count} args, "
                                    f"definition at `{target_fd.file}:{target_fd.line}` expects "
                                    f"{target_fd.non_self_param_count}"
                                ),
                                evidence=pf.norm_src.splitlines()[cs.line - 1].strip(),
                            )
                        )
                        continue

            # Workspace-unique long function/method check
            if cs.callee in unique_ws_sigs:
                target_fd = unique_ws_sigs[cs.callee]
                if cs.is_method_call == target_fd.has_self and cs.arg_count != target_fd.non_self_param_count:
                    findings.append(
                        Finding(
                            probe_id="V-E2.1",
                            stage="E2",
                            severity="P0",
                            file=rel_path,
                            line=cs.line,
                            symbol=cs.callee,
                            message=(
                                f"Cross-crate arity mismatch calling `{cs.qual_callee}`: got {cs.arg_count} args, "
                                f"workspace definition at `{target_fd.file}:{target_fd.line}` expects "
                                f"{target_fd.non_self_param_count}"
                            ),
                            evidence=pf.norm_src.splitlines()[cs.line - 1].strip(),
                        )
                    )

    return findings


def _compute_safe_macro_ranges(pf: ParsedFile, fn_start: int, fn_end: int) -> list[tuple[int, int]]:
    """Return spans of non-standard DSL macro invocations inside fn so custom DSL macros aren't false-flagged."""
    ranges: list[tuple[int, int]] = []
    sub = pf.masked_src[fn_start:fn_end]
    for mm in re.finditer(r"\b([A-Za-z_][A-Za-z0-9_]*)\s*!\s*([\(\[\{])", sub):
        mname = mm.group(1)
        if mname in _STD_VALUE_MACROS:
            continue
        op = fn_start + mm.start(2)
        ch = pf.masked_src[op]
        cl = pf.paren_pairs.get(op) if ch == "(" else pf.brace_pairs.get(op)
        if cl is not None:
            ranges.append((op, cl + 1))
    return ranges


_SCOPE_CACHE: dict[tuple[str, str], list[Finding]] = {}


def run_scope_probe(ir: RustSyntaxIR) -> list[Finding]:
    """V-E2.2: Unbound identifier scope verification for member accesses & struct updates."""
    findings: list[Finding] = []
    member_root_re = re.compile(r"(?<![A-Za-z0-9_.:'])\b([a-z_][a-z0-9_]*)\s*\.\s*(?=[A-Za-z_][A-Za-z0-9_]*)")
    struct_update_re = re.compile(r",\s*\.\.\s*\*?\s*([a-z_][a-z0-9_]*)\s*\}")

    for rel_path, pf in ir.files.items():
        if rel_path.startswith("tests/") or "/tests/" in rel_path or "/examples/" in rel_path:
            continue
        ckey = (rel_path, pf.sha256)
        cached = _SCOPE_CACHE.get(ckey)
        if cached is not None:
            findings.extend(cached)
            continue
        file_findings: list[Finding] = []
        file_globals = pf.top_level_idents | pf.imports

        for fd in pf.fn_defs:
            if fd.in_test_cfg or not cfg_active_for_linux_solana(fd.cfg_predicates):
                continue

            bound, _ = _collect_local_binders(pf, fd)
            allowed = bound | file_globals | _RUST_LANG_TOKENS
            body = pf.masked_src[fd.body_start_byte : fd.body_end_byte]
            dsl_macro_spans = _compute_safe_macro_ranges(pf, fd.body_start_byte, fd.body_end_byte)
            nested_fn_spans = [
                (child.start_byte, child.end_byte)
                for child in pf.fn_defs
                if child is not fd
                and fd.body_start_byte <= child.start_byte < child.end_byte <= fd.body_end_byte
            ]

            seen_in_fn: set[tuple[str, int]] = set()

            for pat_re, label in (
                (member_root_re, "member access"),
                (struct_update_re, "struct update"),
            ):
                for m in pat_re.finditer(body):
                    ident = m.group(1)
                    if ident in allowed:
                        continue
                    abs_pos = fd.body_start_byte + m.start(1)
                    if pf.is_in_test(abs_pos) or pf.is_in_macro_def(abs_pos):
                        continue
                    if any(ms <= abs_pos < me for ms, me in dsl_macro_spans):
                        continue
                    if any(ns <= abs_pos < ne for ns, ne in nested_fn_spans):
                        continue
                    # Ignore `ident` if immediately preceded by `..` (range operator) or `pub(` or `#`
                    pre = pf.masked_src[max(0, abs_pos - 4) : abs_pos]
                    if pre.endswith("..") and label == "member access":
                        continue
                    line = pf.offset_to_line(abs_pos)
                    key = (ident, line)
                    if key in seen_in_fn:
                        continue
                    seen_in_fn.add(key)
                    file_findings.append(
                        Finding(
                            probe_id="V-E2.2",
                            stage="E2",
                            severity="P0",
                            file=rel_path,
                            line=line,
                            symbol=ident,
                            message=(
                                f"Unbound identifier `{ident}` in {label} inside `{fd.qual_name}` "
                                f"({pf.rel_path}:{fd.line})"
                            ),
                            evidence=pf.norm_src.splitlines()[line - 1].strip(),
                        )
                    )
        _SCOPE_CACHE[ckey] = file_findings
        findings.extend(file_findings)

    return findings


def run_scope_arity_probes(ir: RustSyntaxIR) -> list[Finding]:
    return run_arity_probe(ir) + run_scope_probe(ir)
