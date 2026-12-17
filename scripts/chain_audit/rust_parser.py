"""Dual-backend Rust parser producing normalized RustSyntaxIR.

Core Mode runs 100% on Python 3.13 stdlib (zero pip, zero cargo).
Enhanced Mode hooks tree-sitter-rust / ast-grep-py / Joern when present.
"""

from __future__ import annotations

import hashlib
import importlib.util
import re
import sys
from bisect import bisect_right

from .models import (
    BackendCapabilities,
    CallSite,
    ConstDef,
    EnumDef,
    FnDef,
    FnParam,
    InMemoryRepoSnapshot,
    ParsedFile,
    RustSyntaxIR,
)

# Per-(rel_path, sha256) parse cache for sub-5s 34-mutant Dynamite runs.
_PARSE_CACHE: dict[tuple[str, str], ParsedFile] = {}

_RUST_KEYWORDS = frozenset(
    {
        "as",
        "async",
        "await",
        "break",
        "const",
        "continue",
        "crate",
        "dyn",
        "else",
        "enum",
        "extern",
        "false",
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
        "self",
        "Self",
        "static",
        "struct",
        "super",
        "trait",
        "true",
        "type",
        "unsafe",
        "use",
        "where",
        "while",
        "try",
        "abstract",
        "become",
        "box",
        "do",
        "final",
        "macro",
        "override",
        "priv",
        "typeof",
        "unsized",
        "virtual",
        "yield",
    }
)


def detect_capabilities() -> BackendCapabilities:
    return BackendCapabilities(
        python_version=sys.version.split()[0],
        tree_sitter=importlib.util.find_spec("tree_sitter") is not None,
        tree_sitter_rust=importlib.util.find_spec("tree_sitter_rust") is not None,
        ast_grep_py=importlib.util.find_spec("ast_grep_py") is not None,
        z3=importlib.util.find_spec("z3") is not None,
        cpgqls_client=importlib.util.find_spec("cpgqls_client") is not None,
    )


def mask_rust_source(src: str) -> str:
    """Return a 1:1 offset- & newline-preserving shadow copy with comments/strings blanked."""
    n = len(src)
    out = list(src)
    i = 0
    while i < n:
        ch = src[i]
        # Line comment //
        if ch == "/" and i + 1 < n and src[i + 1] == "/":
            j = src.find("\n", i)
            if j == -1:
                j = n
            for k in range(i, j):
                out[k] = " "
            i = j + 1
            continue
        # Nested block comment /* ... */
        if ch == "/" and i + 1 < n and src[i + 1] == "*":
            depth = 1
            out[i] = " "
            out[i + 1] = " "
            i += 2
            while i < n and depth > 0:
                if src[i] == "\n":
                    i += 1
                elif i + 1 < n and src[i] == "/" and src[i + 1] == "*":
                    out[i] = " "
                    out[i + 1] = " "
                    depth += 1
                    i += 2
                elif i + 1 < n and src[i] == "*" and src[i + 1] == "/":
                    out[i] = " "
                    out[i + 1] = " "
                    depth -= 1
                    i += 2
                else:
                    out[i] = " "
                    i += 1
            continue
        # Raw strings: r"...", r#"..."#, br#"..."#, cr#"..."#
        if (ch == "r" or (ch in ("b", "c") and i + 1 < n and src[i + 1] == "r")) and (
            i == 0 or not (src[i - 1].isalnum() or src[i - 1] == "_")
        ):
            r_pos = i if ch == "r" else i + 1
            j = r_pos + 1
            hashes = 0
            while j < n and src[j] == "#":
                hashes += 1
                j += 1
            if j < n and src[j] == '"':
                end_tok = '"' + ("#" * hashes)
                end_pos = src.find(end_tok, j + 1)
                if end_pos == -1:
                    end_pos = n - len(end_tok)
                for k in range(i, min(n, end_pos + len(end_tok))):
                    if out[k] != "\n":
                        out[k] = " "
                out[j] = '"'
                if end_pos < n:
                    out[end_pos] = '"'
                i = min(n, end_pos + len(end_tok))
                continue
        # Normal / byte / c strings: "...", b"...", c"..."
        if ch == '"' or (
            ch in ("b", "c")
            and i + 1 < n
            and src[i + 1] == '"'
            and (i == 0 or not (src[i - 1].isalnum() or src[i - 1] == "_"))
        ):
            q_start = i if ch == '"' else i + 1
            if q_start > i:
                out[i] = " "
            k = q_start + 1
            while k < n:
                if src[k] == "\\":
                    if out[k] != "\n":
                        out[k] = " "
                    if k + 1 < n and out[k + 1] != "\n":
                        out[k + 1] = " "
                    k += 2
                    continue
                if src[k] == '"':
                    k += 1
                    break
                if out[k] != "\n":
                    out[k] = " "
                k += 1
            i = k
            continue
        # Char / byte-char literal vs lifetime ('a / 'static)
        if ch == "'" or (
            ch == "b"
            and i + 1 < n
            and src[i + 1] == "'"
            and (i == 0 or not (src[i - 1].isalnum() or src[i - 1] == "_"))
        ):
            q_pos = i if ch == "'" else i + 1
            if q_pos + 1 < n and src[q_pos + 1] == "\\":
                j = q_pos + 2
                while j < n and src[j] != "'" and src[j] != "\n":
                    j += 1
                if j < n and src[j] == "'":
                    for k in range(i, j + 1):
                        out[k] = " "
                    i = j + 1
                    continue
            if (
                q_pos + 2 < n
                and src[q_pos + 1] not in ("'", "\n")
                and src[q_pos + 2] == "'"
            ):
                for k in range(i, q_pos + 3):
                    out[k] = " "
                i = q_pos + 3
                continue
        i += 1
    return "".join(out)


def _compute_pairs(masked: str) -> tuple[dict[int, int], dict[int, int], dict[int, int]]:
    brace_pairs: dict[int, int] = {}
    paren_pairs: dict[int, int] = {}
    bracket_pairs: dict[int, int] = {}
    b_stack: list[int] = []
    p_stack: list[int] = []
    k_stack: list[int] = []
    for i, ch in enumerate(masked):
        if ch == "{":
            b_stack.append(i)
        elif ch == "}":
            if b_stack:
                brace_pairs[b_stack.pop()] = i
        elif ch == "(":
            p_stack.append(i)
        elif ch == ")":
            if p_stack:
                paren_pairs[p_stack.pop()] = i
        elif ch == "[":
            k_stack.append(i)
        elif ch == "]":
            if k_stack:
                bracket_pairs[k_stack.pop()] = i
    return brace_pairs, paren_pairs, bracket_pairs


def _skip_ws(s: str, i: int) -> int:
    n = len(s)
    while i < n and s[i].isspace():
        i += 1
    return i


def _skip_generic_angles(s: str, i: int) -> int:
    n = len(s)
    i = _skip_ws(s, i)
    if i >= n or s[i] != "<":
        return i
    depth = 0
    while i < n:
        if s[i] == "<":
            depth += 1
        elif s[i] == ">":
            # Avoid consuming '=>' inside trait bounds rarely; '>' closes angle
            depth -= 1
            if depth == 0:
                return i + 1
        elif s[i] in "{;":
            return i
        i += 1
    return i


def _split_top_level_commas(s: str) -> list[str]:
    parts: list[str] = []
    depth_p = depth_b = depth_k = depth_a = 0
    in_pipe = False
    start = 0
    n = len(s)
    i = 0
    while i < n:
        c = s[i]
        if c == "|" and depth_p == 0 and depth_b == 0 and depth_k == 0 and depth_a == 0:
            prev_pipe = i > 0 and s[i - 1] == "|"
            next_pipe = i + 1 < n and s[i + 1] == "|"
            if not prev_pipe and not next_pipe:
                if in_pipe:
                    in_pipe = False
                elif s[start:i].strip() in ("", "move", "async move"):
                    in_pipe = True
            i += 1
            continue
        if in_pipe:
            i += 1
            continue
        if c == "(":
            depth_p += 1
        elif c == ")":
            depth_p = max(0, depth_p - 1)
        elif c == "{":
            depth_b += 1
        elif c == "}":
            depth_b = max(0, depth_b - 1)
        elif c == "[":
            depth_k += 1
        elif c == "]":
            depth_k = max(0, depth_k - 1)
        elif (
            c == "<"
            and depth_b == 0
            and (i == 0 or s[i - 1] not in "-=")
            and not (i > 0 and i + 1 < n and s[i - 1].isspace() and s[i + 1].isspace())
        ):
            depth_a += 1
        elif (
            c == ">"
            and depth_b == 0
            and (i == 0 or s[i - 1] not in "-=")
            and not (i > 0 and i + 1 < n and s[i - 1].isspace() and s[i + 1].isspace())
        ):
            if depth_a > 0:
                depth_a -= 1
        elif c == "," and depth_p == 0 and depth_b == 0 and depth_k == 0 and depth_a == 0:
            part = s[start:i].strip()
            if part:
                parts.append(part)
            start = i + 1
        i += 1
    tail = s[start:].strip()
    if tail:
        parts.append(tail)
    return parts


def _parse_fn_params(param_text: str) -> tuple[bool, tuple[FnParam, ...]]:
    has_self = False
    params: list[FnParam] = []
    for raw_part in _split_top_level_commas(param_text):
        p = raw_part.strip()
        if not p:
            continue
        # Handle &self, &mut self, mut self, self, self: Type
        p_clean = re.sub(r"\s+", " ", p)
        if re.fullmatch(r"(?:&\s*(?:'[A-Za-z_][A-Za-z0-9_]*\s+)?(?:mut\s+)?|mut\s+)?self(?:\s*:\s*.*)?", p_clean):
            has_self = True
            continue
        # Split on top-level ':' for pat: Type
        depth_p = depth_b = depth_k = depth_a = 0
        colon_idx = -1
        for idx, ch in enumerate(p):
            if ch == "(":
                depth_p += 1
            elif ch == ")":
                depth_p = max(0, depth_p - 1)
            elif ch == "{":
                depth_b += 1
            elif ch == "}":
                depth_b = max(0, depth_b - 1)
            elif ch == "[":
                depth_k += 1
            elif ch == "]":
                depth_k = max(0, depth_k - 1)
            elif ch == "<":
                depth_a += 1
            elif ch == ">" and depth_a > 0:
                depth_a -= 1
            elif ch == ":" and depth_p == 0 and depth_b == 0 and depth_k == 0 and depth_a == 0:
                if idx + 1 < len(p) and p[idx + 1] == ":":
                    continue
                if idx > 0 and p[idx - 1] == ":":
                    continue
                colon_idx = idx
                break
        if colon_idx != -1:
            pat = p[:colon_idx].strip()
            typ = p[colon_idx + 1 :].strip()
        else:
            pat = p
            typ = ""
        # Strip leading mut / ref if simple identifier
        m = re.fullmatch(r"(?:mut\s+|ref\s+)*([A-Za-z_][A-Za-z0-9_]*)", pat)
        name = m.group(1) if m else pat
        params.append(FnParam(name=name, pattern_raw=pat, type_raw=typ))
    return has_self, tuple(params)


def _extract_leading_attrs_and_cfg(
    raw_src: str, masked: str, close_to_open_bracket: dict[int, int], decl_pos: int
) -> tuple[bool, tuple[str, ...]]:
    """Inspect attributes #[...] immediately preceding `decl_pos`."""
    # Look back up to 2500 chars for attributes directly attached (separated only by ws/attrs/pub/async/unsafe)
    win_start = max(0, decl_pos - 2500)
    prefix = masked[win_start:decl_pos]
    # Walk backwards skipping qualifiers & attributes
    pos = len(prefix)
    attrs: list[str] = []
    # Strip trailing qualifiers like `pub(crate) async unsafe const extern "C"`
    qual_re = re.compile(
        r"(?:\b(?:pub(?:\s*\([^)]*\))?|async|unsafe|const|default)\b|\bextern\s*(?:\"[^\"]*\")?)\s*$"
    )
    while pos > 0:
        sub = prefix[:pos].rstrip()
        if not sub:
            break
        m = qual_re.search(sub)
        if m:
            pos = m.start()
            continue
        if sub.endswith("]"):
            close_abs = win_start + len(sub) - 1
            open_abs = close_to_open_bracket.get(close_abs, -1)
            if open_abs >= win_start + 1 and masked[open_abs - 1] == "#":
                attr_text = raw_src[open_abs + 1 : close_abs].strip()
                attrs.append(attr_text)
                pos = (open_abs - 1) - win_start
                continue
        break

    attrs.reverse()
    is_test = False
    cfgs: list[str] = []
    for a in attrs:
        al = re.sub(r"\s+", "", a)
        if al == "test" or al.endswith("::test"):
            is_test = True
        if a.startswith("cfg(") and a.endswith(")"):
            inner = a[4:-1].strip()
            cfgs.append(inner)
            if re.search(r"\btest\b", inner) and not re.search(r"not\s*\(\s*test\s*\)", inner):
                is_test = True
    return is_test, tuple(cfgs)


def _find_body_open_brace(masked: str, after_ret_pos: int, paren_pairs: dict[int, int]) -> int | None:
    """Find `{` opening a fn body, returning None for declarations ending in `;`."""
    n = len(masked)
    i = after_ret_pos
    depth_a = 0
    depth_p = 0
    depth_k = 0
    while i < n:
        c = masked[i]
        if c == "(":
            if i in paren_pairs:
                i = paren_pairs[i] + 1
                continue
            depth_p += 1
        elif c == ")":
            depth_p = max(0, depth_p - 1)
        elif c == "[":
            depth_k += 1
        elif c == "]":
            depth_k = max(0, depth_k - 1)
        elif c == "<" and (i == 0 or masked[i - 1] not in "-="):
            depth_a += 1
        elif c == ">" and (i == 0 or masked[i - 1] not in "-="):
            if depth_a > 0:
                depth_a -= 1
        elif depth_p == 0 and depth_k == 0 and depth_a == 0:
            if c == ";":
                return None
            if c == "{":
                return i
        i += 1
    return None


def _count_args_in_parens(masked: str, open_paren: int, close_paren: int) -> int:
    inner = masked[open_paren + 1 : close_paren]
    if not inner.strip():
        return 0
    return len(_split_top_level_commas(inner))


def _collect_block_ranges(
    raw_src: str,
    masked: str,
    brace_pairs: dict[int, int],
    paren_pairs: dict[int, int],
    bracket_pairs: dict[int, int],
    close_to_open_bracket: dict[int, int],
) -> tuple[list[tuple[int, int]], list[tuple[int, int]], list[tuple[int, int, str, tuple[str, ...]]]]:
    """Find macro_rules! spans, #[cfg(test)] / mod tests spans, and impl blocks."""
    macro_ranges: list[tuple[int, int]] = []
    for m in re.finditer(r"\bmacro_rules\s*!\s*[A-Za-z_][A-Za-z0-9_]*\s*([\{\(\[])", masked):
        opener = m.start(1)
        ch = masked[opener]
        close = (
            brace_pairs.get(opener)
            if ch == "{"
            else paren_pairs.get(opener)
            if ch == "("
            else bracket_pairs.get(opener)
        )
        if close is not None:
            macro_ranges.append((m.start(), close + 1))

    test_ranges: list[tuple[int, int]] = []
    for m in re.finditer(r"\bmod\s+([A-Za-z_][A-Za-z0-9_]*)\s*\{", masked):
        mod_name = m.group(1)
        opener = m.end() - 1
        close = brace_pairs.get(opener)
        if close is None:
            continue
        is_test, _ = _extract_leading_attrs_and_cfg(raw_src, masked, close_to_open_bracket, m.start())
        if is_test or mod_name == "tests" or mod_name.endswith("_tests"):
            test_ranges.append((m.start(), close + 1))

    # Also standalone #[cfg(test)] blocks / items if not mod
    for m in re.finditer(r"#\s*\[\s*cfg\s*\(\s*test\s*\)\s*\]", masked):
        # Scan ahead to next `{` or `;`
        j = m.end()
        while j < len(masked) and masked[j] not in "{;":
            j += 1
        if j < len(masked) and masked[j] == "{" and j in brace_pairs:
            test_ranges.append((m.start(), brace_pairs[j] + 1))

    # Track impl blocks to determine is_method & impl_target
    impl_blocks: list[tuple[int, int, str, tuple[str, ...]]] = []
    for m in re.finditer(r"\bimpl\b", masked):
        pos = m.start()
        if any(s <= pos < e for s, e in macro_ranges):
            continue
        # Ensure not `impl Trait` as return/param type (preceded by -> or :)
        prev = masked[max(0, pos - 20) : pos].rstrip()
        if prev.endswith("->") or prev.endswith(":") or prev.endswith("(") or prev.endswith(","):
            continue
        # Find opening '{'
        j = _skip_generic_angles(masked, m.end())
        # Scan until '{' at angle/paren depth 0 (bail on ';')
        depth_a = depth_p = 0
        brace_pos = -1
        while j < len(masked):
            c = masked[j]
            if c == "(":
                depth_p += 1
            elif c == ")":
                depth_p = max(0, depth_p - 1)
            elif c == "<" and (j == 0 or masked[j - 1] not in "-="):
                depth_a += 1
            elif c == ">" and (j == 0 or masked[j - 1] not in "-=") and depth_a > 0:
                depth_a -= 1
            elif depth_a == 0 and depth_p == 0:
                if c == ";":
                    break
                if c == "{":
                    brace_pos = j
                    break
            j += 1
        if brace_pos != -1 and brace_pos in brace_pairs:
            header = re.sub(r"\s+", " ", masked[m.end() : brace_pos]).strip()
            _, cfgs = _extract_leading_attrs_and_cfg(raw_src, masked, close_to_open_bracket, pos)
            impl_blocks.append((brace_pos, brace_pairs[brace_pos] + 1, header, cfgs))

    return macro_ranges, test_ranges, impl_blocks


def parse_rust_file(rel_path: str, raw_src: str) -> ParsedFile:
    norm_src = raw_src.replace("\r\n", "\n").replace("\r", "\n")
    digest = hashlib.sha256(norm_src.encode("utf-8", errors="surrogatepass")).hexdigest()
    cache_key = (rel_path, digest)
    cached = _PARSE_CACHE.get(cache_key)
    if cached is not None:
        return cached

    masked = mask_rust_source(norm_src)
    newline_offsets = [i for i, ch in enumerate(norm_src) if ch == "\n"]
    brace_pairs, paren_pairs, bracket_pairs = _compute_pairs(masked)
    close_to_open_bracket = {v: k for k, v in bracket_pairs.items()}
    macro_ranges, test_ranges, impl_blocks = _collect_block_ranges(
        norm_src, masked, brace_pairs, paren_pairs, bracket_pairs, close_to_open_bracket
    )

    pf = ParsedFile(
        rel_path=rel_path,
        sha256=digest,
        raw_src=raw_src,
        norm_src=norm_src,
        masked_src=masked,
        newline_offsets=newline_offsets,
        test_ranges=test_ranges,
        macro_def_ranges=macro_ranges,
        brace_pairs=brace_pairs,
        paren_pairs=paren_pairs,
    )

    # Extract top-level imports and item names
    for m in re.finditer(r"\buse\s+([^;]+);", masked):
        if pf.is_in_macro_def(m.start()):
            continue
        stmt = m.group(1)
        for id_m in re.finditer(r"\b([A-Za-z_][A-Za-z0-9_]*)\b", stmt):
            tok = id_m.group(1)
            if tok not in ("self", "super", "crate", "as"):
                pf.imports.add(tok)

    for m in re.finditer(r"\b(?:struct|enum|trait|type|mod|static|const)\s+([A-Za-z_][A-Za-z0-9_]*)", masked):
        if not pf.is_in_macro_def(m.start()):
            pf.top_level_idents.add(m.group(1))

    for m in re.finditer(r"\bconst\s+([A-Z_][A-Z0-9_]*)\s*:\s*([^=]+)=\s*([^;]+);", masked):
        if pf.is_in_macro_def(m.start()):
            continue
        in_test = pf.is_in_test(m.start())
        pf.const_defs.append(
            ConstDef(
                file=rel_path,
                name=m.group(1),
                type_raw=m.group(2).strip(),
                value_raw=m.group(3).strip(),
                line=pf.offset_to_line(m.start()),
                in_test_cfg=in_test,
            )
        )

    for m in re.finditer(r"\benum\s+([A-Za-z_][A-Za-z0-9_]*)\s*(?:<[^>]*>\s*)?\{", masked):
        if pf.is_in_macro_def(m.start()):
            continue
        open_b = m.end() - 1
        close_b = brace_pairs.get(open_b)
        if close_b is None:
            continue
        body = masked[open_b + 1 : close_b]
        variants: list[tuple[str, str | None]] = []
        depth_p = depth_b = 0
        for line_txt in body.splitlines():
            s = line_txt.strip()
            if s and depth_p == 0 and depth_b == 0 and not s.startswith("#"):
                vm = re.match(r"([A-Z][A-Za-z0-9_]*)(?:\s*=\s*([^,{(\s]+))?", s)
                if vm:
                    variants.append((vm.group(1), vm.group(2)))
            depth_p += line_txt.count("(") - line_txt.count(")")
            depth_b += line_txt.count("{") - line_txt.count("}")
        pf.enum_defs.append(
            EnumDef(
                file=rel_path,
                name=m.group(1),
                variants=tuple(variants),
                line=pf.offset_to_line(m.start()),
                in_test_cfg=pf.is_in_test(m.start()),
            )
        )

    # Extract FnDefs
    fn_re = re.compile(r"\bfn\s+([A-Za-z_][A-Za-z0-9_]*)\s*(?=[<(])")
    fn_spans_for_calls: list[tuple[int, int, str, int]] = []
    for m in fn_re.finditer(masked):
        pos = m.start()
        if pf.is_in_macro_def(pos):
            continue
        # Ensure `fn` is not part of a type annotation (`: fn(...)` or `-> fn(...)`)
        prev = masked[max(0, pos - 24) : pos].rstrip()
        if prev.endswith("->") or (prev.endswith(":") and not prev.endswith("::")):
            continue
        fn_name = m.group(1)
        pf.top_level_idents.add(fn_name)
        after_name = _skip_generic_angles(masked, m.end())
        if after_name >= len(masked) or masked[after_name] != "(":
            continue
        close_p = paren_pairs.get(after_name)
        if close_p is None:
            continue
        body_open = _find_body_open_brace(masked, close_p + 1, paren_pairs)
        if body_open is None:
            continue
        body_close = brace_pairs.get(body_open)
        if body_close is None:
            continue

        param_text = masked[after_name + 1 : close_p]
        has_self, params = _parse_fn_params(param_text)
        attr_test, cfgs = _extract_leading_attrs_and_cfg(norm_src, masked, close_to_open_bracket, pos)

        # Find innermost enclosing impl block if any
        enclosing_impl: str | None = None
        impl_cfgs: tuple[str, ...] = ()
        for is_pos, ie_pos, target, icfgs in impl_blocks:
            if is_pos < pos < ie_pos:
                enclosing_impl = target
                impl_cfgs = icfgs

        all_cfgs = impl_cfgs + cfgs
        in_test = attr_test or pf.is_in_test(pos)
        if in_test and body_close + 1 > pos:
            # Record standalone #[test] fn range as test range so calls inside #[test] don't pollute prod
            test_ranges.append((pos, body_close + 1))

        # Check pub/async qualifiers immediately before `fn`
        qual_win = masked[max(0, pos - 80) : pos]
        is_pub = bool(re.search(r"\bpub(?:\s*\([^)]*\))?\s+(?:async\s+|unsafe\s+|const\s+)*$", qual_win))
        is_async = bool(re.search(r"\basync\s+(?:unsafe\s+)?$", qual_win))
        is_method = has_self

        start_line = pf.offset_to_line(pos)
        end_line = pf.offset_to_line(body_close)
        qual_name = f"{enclosing_impl}::{fn_name}" if enclosing_impl else fn_name

        fdef = FnDef(
            file=rel_path,
            name=fn_name,
            qual_name=qual_name,
            line=start_line,
            end_line=end_line,
            start_byte=pos,
            end_byte=body_close + 1,
            body_start_byte=body_open,
            body_end_byte=body_close + 1,
            params=params,
            has_self=has_self,
            is_method=is_method,
            is_async=is_async,
            is_pub=is_pub,
            in_test_cfg=in_test,
            cfg_predicates=all_cfgs,
            impl_target=enclosing_impl,
        )
        pf.fn_defs.append(fdef)
        fn_spans_for_calls.append((body_open, body_close + 1, fn_name, start_line))

    # Build enclosing fn index sorted by span start for O(log F) lookup
    fn_spans_for_calls.sort(key=lambda t: t[0])

    def _find_enclosing(offset: int) -> tuple[str | None, int | None]:
        best: tuple[int, str, int] | None = None
        for bs, be, fname, fline in fn_spans_for_calls:
            if bs > offset:
                break
            if bs <= offset < be:
                if best is None or (be - bs) < best[0]:
                    best = (be - bs, fname, fline)
        return (best[1], best[2]) if best else (None, None)

    # Track macro invocation paren/brace/bracket spans
    macro_call_spans: list[tuple[int, int]] = []
    for mm in re.finditer(r"\b[A-Za-z_][A-Za-z0-9_]*\s*!\s*([\(\[\{])", masked):
        op = mm.start(1)
        ch = masked[op]
        cl = paren_pairs.get(op) if ch == "(" else bracket_pairs.get(op) if ch == "[" else brace_pairs.get(op)
        if cl is not None:
            macro_call_spans.append((op, cl + 1))

    def _in_macro_call(offset: int) -> bool:
        return any(ms <= offset < me for ms, me in macro_call_spans)

    # Extract CallSites
    call_re = re.compile(r"((?:[A-Za-z_][A-Za-z0-9_]*\s*::\s*)*)([A-Za-z_][A-Za-z0-9_]*)\s*(?:::\s*<[^>]*>\s*)?\(")
    for cm in call_re.finditer(masked):
        cpos = cm.start(2)
        if pf.is_in_macro_def(cpos):
            continue
        callee = cm.group(2)
        if callee in _RUST_KEYWORDS:
            continue
        # Skip `fn foo(...)` signatures
        prev_before_full = masked[max(0, cm.start() - 16) : cm.start()].rstrip()
        if re.search(r"\bfn$", prev_before_full):
            continue
        # Find open paren offset
        open_p = cm.end() - 1
        close_p = paren_pairs.get(open_p)
        if close_p is None:
            continue
        prefix_ws = masked[max(0, cm.start() - 20) : cm.start()].rstrip()
        is_method = prefix_ws.endswith(".") and not prefix_ws.endswith("..")
        qual_prefix = re.sub(r"\s+", "", cm.group(1))
        qual_callee = f"{qual_prefix}{callee}" if qual_prefix else callee
        argc = _count_args_in_parens(masked, open_p, close_p)
        enc_fn, enc_line = _find_enclosing(cm.start())
        in_test = pf.is_in_test(cm.start())
        in_mac = _in_macro_call(cm.start())
        pf.call_sites.append(
            CallSite(
                file=rel_path,
                callee=callee,
                qual_callee=qual_callee,
                line=pf.offset_to_line(cpos),
                byte_offset=cm.start(),
                arg_count=argc,
                is_method_call=is_method,
                enclosing_fn=enc_fn,
                enclosing_fn_line=enc_line,
                in_test_cfg=in_test,
                in_macro=in_mac,
                cfg_predicates=(),
            )
        )

    _PARSE_CACHE[cache_key] = pf
    return pf


def parse_snapshot(snapshot: InMemoryRepoSnapshot) -> RustSyntaxIR:
    files: dict[str, ParsedFile] = {}
    fn_index: dict[str, list[FnDef]] = {}
    const_index: dict[str, list[ConstDef]] = {}
    enum_index: dict[str, list[EnumDef]] = {}
    total_loc = 0

    for rel_path, src in sorted(snapshot.files.items()):
        if not rel_path.endswith(".rs"):
            continue
        if rel_path.startswith(("fuzz/", "Solana-Arbitrage-Bot-master/", "target/")):
            continue
        if "/vendor/" in rel_path:
            continue
        pf = parse_rust_file(rel_path, src)
        files[rel_path] = pf
        total_loc += len(pf.newline_offsets) + (1 if pf.norm_src and not pf.norm_src.endswith("\n") else 0)
        for fd in pf.fn_defs:
            fn_index.setdefault(fd.name, []).append(fd)
        for cd in pf.const_defs:
            const_index.setdefault(cd.name, []).append(cd)
        for ed in pf.enum_defs:
            enum_index.setdefault(ed.name, []).append(ed)

    return RustSyntaxIR(
        files=files,
        fn_index=fn_index,
        const_index=const_index,
        enum_index=enum_index,
        total_loc=total_loc,
    )
