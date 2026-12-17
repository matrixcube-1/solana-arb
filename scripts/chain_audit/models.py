"""Shared immutable data models for scripts.chain_audit."""

from __future__ import annotations

import hashlib
from dataclasses import dataclass, field
from typing import Callable


@dataclass(frozen=True)
class BackendCapabilities:
    python_version: str
    tree_sitter: bool = False
    tree_sitter_rust: bool = False
    ast_grep_py: bool = False
    z3: bool = False
    cpgqls_client: bool = False

    @property
    def parser_backend_name(self) -> str:
        if self.tree_sitter and self.tree_sitter_rust:
            return "ENHANCED-TREESITTER"
        return "CORE-STDLIB"

    @property
    def smt_backend_name(self) -> str:
        return "Z3-SOLVER" if self.z3 else "STDLIB-BOUNDED-SOLVER"


@dataclass
class InMemoryRepoSnapshot:
    """In-memory snapshot of workspace Rust/config/script files. Never writes to disk."""

    root: str
    files: dict[str, str]

    def get(self, rel_path: str) -> str | None:
        return self.files.get(rel_path)

    def with_override(self, rel_path: str, new_content: str) -> "InMemoryRepoSnapshot":
        updated = dict(self.files)
        updated[rel_path] = new_content
        return InMemoryRepoSnapshot(root=self.root, files=updated)

    def tree_sha256(self) -> str:
        h = hashlib.sha256()
        for rel_path in sorted(self.files):
            h.update(rel_path.encode("utf-8"))
            h.update(b"\0")
            h.update(self.files[rel_path].encode("utf-8", errors="surrogatepass"))
            h.update(b"\0")
        return h.hexdigest()


@dataclass(frozen=True)
class FnParam:
    name: str
    pattern_raw: str
    type_raw: str


@dataclass(frozen=True)
class FnDef:
    file: str
    name: str
    qual_name: str
    line: int
    end_line: int
    start_byte: int
    end_byte: int
    body_start_byte: int
    body_end_byte: int
    params: tuple[FnParam, ...]
    has_self: bool
    is_method: bool
    is_async: bool
    is_pub: bool
    in_test_cfg: bool
    cfg_predicates: tuple[str, ...]
    impl_target: str | None = None

    @property
    def non_self_param_count(self) -> int:
        return len(self.params)


@dataclass(frozen=True)
class CallSite:
    file: str
    callee: str
    qual_callee: str
    line: int
    byte_offset: int
    arg_count: int
    is_method_call: bool
    enclosing_fn: str | None
    enclosing_fn_line: int | None
    in_test_cfg: bool
    in_macro: bool
    cfg_predicates: tuple[str, ...]


@dataclass(frozen=True)
class ConstDef:
    file: str
    name: str
    type_raw: str
    value_raw: str
    line: int
    in_test_cfg: bool


@dataclass(frozen=True)
class EnumDef:
    file: str
    name: str
    variants: tuple[tuple[str, str | None], ...]
    line: int
    in_test_cfg: bool


@dataclass
class ParsedFile:
    rel_path: str
    sha256: str
    raw_src: str
    norm_src: str
    masked_src: str
    newline_offsets: list[int]
    test_ranges: list[tuple[int, int]]
    macro_def_ranges: list[tuple[int, int]]
    brace_pairs: dict[int, int]
    paren_pairs: dict[int, int]
    fn_defs: list[FnDef] = field(default_factory=list)
    call_sites: list[CallSite] = field(default_factory=list)
    const_defs: list[ConstDef] = field(default_factory=list)
    enum_defs: list[EnumDef] = field(default_factory=list)
    top_level_idents: set[str] = field(default_factory=set)
    imports: set[str] = field(default_factory=set)

    def offset_to_line(self, pos: int) -> int:
        import bisect

        return bisect.bisect_right(self.newline_offsets, pos) + 1

    def is_in_test(self, pos: int) -> bool:
        if self.rel_path.startswith("tests/") or "/tests/" in self.rel_path:
            return True
        if "/examples/" in self.rel_path or self.rel_path.startswith("fuzz/"):
            return True
        return any(s <= pos < e for s, e in self.test_ranges)

    def is_in_macro_def(self, pos: int) -> bool:
        return any(s <= pos < e for s, e in self.macro_def_ranges)


@dataclass
class RustSyntaxIR:
    files: dict[str, ParsedFile]
    fn_index: dict[str, list[FnDef]]
    const_index: dict[str, list[ConstDef]]
    enum_index: dict[str, list[EnumDef]]
    total_loc: int


@dataclass(frozen=True)
class Finding:
    probe_id: str
    stage: str
    severity: str  # "P0" | "P1" | "P2"
    file: str
    line: int
    symbol: str
    message: str
    evidence: str = ""

    def signature(self) -> tuple[str, str, int, str, str]:
        return (self.probe_id, self.file, self.line, self.symbol, self.evidence)


@dataclass(frozen=True)
class ProofResult:
    proof_id: str
    stage: str
    title: str
    backend: str
    status: str  # "PROVEN" | "BOUNDED_PROVEN" | "COUNTEREXAMPLE"
    witness: str
    detail: str


@dataclass(frozen=True)
class MutantSpec:
    mutant_id: str
    stage: str
    rel_path: str
    target_probes: tuple[str, ...]
    description: str
    mutate_fn: Callable[[str], str]


@dataclass(frozen=True)
class DynamiteResult:
    mutant_id: str
    stage: str
    rel_path: str
    target_probes: tuple[str, ...]
    description: str
    killed: bool
    mutation_applied: bool
    triggered_by: tuple[str, ...]
    detail: str


@dataclass
class DynamiteSummary:
    total: int
    killed: int
    blind_spots: list[str]
    results: list[DynamiteResult]
    sha256_before: str
    sha256_after: str

    @property
    def fs_unchanged(self) -> bool:
        return self.sha256_before == self.sha256_after


@dataclass
class StageStatus:
    stage: str
    label: str
    status: str  # "PASS" | "WARN" | "FAIL"
    p0_count: int
    p1_count: int
    p2_count: int
    top_finding: str


@dataclass
class AuditReport:
    schema_version: str
    timestamp_utc: str
    git_head: str
    mode: str
    capabilities: BackendCapabilities
    file_count: int
    total_loc: int
    parse_ms: float
    fs_sha256: str
    stages: list[StageStatus]
    findings: list[Finding]
    proofs: list[ProofResult]
    dynamite: DynamiteSummary | None = None
