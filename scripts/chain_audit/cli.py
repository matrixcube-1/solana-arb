"""CLI and orchestration for `python -m scripts.chain_audit`."""

from __future__ import annotations

import argparse
import datetime as dt
import os
import subprocess
import sys
import time
from pathlib import Path

from . import EXIT_BLIND_SPOT, EXIT_OPEN_CIRCUIT, EXIT_PASS, __version__
from .dynamite import collect_all_findings, run_dynamite
from .models import AuditReport, Finding, InMemoryRepoSnapshot, ProofResult, StageStatus
from .report import STAGE_LABELS, render_json, render_markdown, render_terminal
from .rust_parser import detect_capabilities, parse_snapshot
from .z3_proofs import run_formal_proofs


def load_repo_snapshot(repo_root: str) -> InMemoryRepoSnapshot:
    root_path = Path(repo_root).resolve()
    files: dict[str, str] = {}
    for top in ("crates", "src", "tests", "scripts"):
        tdir = root_path / top
        if not tdir.is_dir():
            continue
        for dp, dns, fns in os.walk(tdir):
            dns[:] = [d for d in dns if d not in ("target", ".git", "node_modules", "__pycache__")]
            for fn in sorted(fns):
                if not fn.endswith((".rs", ".py", ".toml")):
                    continue
                fp = Path(dp) / fn
                rel = fp.relative_to(root_path).as_posix()
                try:
                    files[rel] = fp.read_text(encoding="utf-8")
                except UnicodeDecodeError:
                    files[rel] = fp.read_text(encoding="utf-8", errors="replace")
    return InMemoryRepoSnapshot(root=str(root_path), files=files)


def _git_head(repo_root: str) -> str:
    try:
        return subprocess.check_output(
            ["git", "rev-parse", "HEAD"], cwd=repo_root, text=True, stderr=subprocess.DEVNULL
        ).strip()
    except Exception:
        return "unknown"


def _compute_stages(findings: list[Finding]) -> list[StageStatus]:
    stages: list[StageStatus] = []
    for i in range(1, 11):
        st = f"E{i}"
        st_findings = [f for f in findings if f.stage == st]
        p0 = sum(1 for f in st_findings if f.severity == "P0")
        p1 = sum(1 for f in st_findings if f.severity == "P1")
        p2 = sum(1 for f in st_findings if f.severity == "P2")
        status = "FAIL" if (p0 > 0 or p1 > 0) else ("WARN" if p2 > 0 else "PASS")
        top = ""
        if st_findings:
            first = sorted(st_findings, key=lambda x: (x.severity, x.file, x.line))[0]
            top = f"{first.probe_id} {first.file}:{first.line}"
        stages.append(
            StageStatus(
                stage=st,
                label=STAGE_LABELS[st],
                status=status,
                p0_count=p0,
                p1_count=p1,
                p2_count=p2,
                top_finding=top,
            )
        )
    return stages


def run_audit(
    repo_root: str,
    mode: str = "auto",
    with_z3: bool = True,
    with_dynamite: bool = False,
) -> tuple[AuditReport, int]:
    caps = detect_capabilities()
    resolved_mode = mode
    use_z3 = False
    if mode == "auto":
        resolved_mode = "enhanced" if (caps.tree_sitter_rust and caps.z3) else "core"
        use_z3 = caps.z3
    elif mode == "enhanced":
        use_z3 = caps.z3
    elif mode == "core":
        use_z3 = False

    snapshot = load_repo_snapshot(repo_root)
    sha_before = snapshot.tree_sha256()

    t0 = time.perf_counter()
    ir = parse_snapshot(snapshot)
    findings = collect_all_findings(ir, snapshot)
    parse_ms = (time.perf_counter() - t0) * 1000.0

    proofs: list[ProofResult] = run_formal_proofs(ir, use_z3=use_z3) if with_z3 else []
    dynamite_summary = run_dynamite(snapshot, findings, proofs, use_z3=use_z3) if with_dynamite else None

    sha_after = load_repo_snapshot(repo_root).tree_sha256()
    stages = _compute_stages(findings)

    report = AuditReport(
        schema_version=__version__,
        timestamp_utc=dt.datetime.now(dt.timezone.utc).isoformat(),
        git_head=_git_head(repo_root),
        mode=resolved_mode,
        capabilities=caps,
        file_count=len(ir.files),
        total_loc=ir.total_loc,
        parse_ms=parse_ms,
        fs_sha256=sha_after,
        stages=stages,
        findings=findings,
        proofs=proofs,
        dynamite=dynamite_summary,
    )

    if sha_before != sha_after:
        return report, EXIT_BLIND_SPOT
    if dynamite_summary and (not dynamite_summary.fs_unchanged or dynamite_summary.killed < dynamite_summary.total):
        return report, EXIT_BLIND_SPOT
    has_blocking = any(f.severity in ("P0", "P1") for f in findings)
    if has_blocking:
        return report, EXIT_OPEN_CIRCUIT
    return report, EXIT_PASS


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Semantic Chain-Control auditor for solana-arb")
    parser.add_argument("--repo", default=".", help="Path to solana-arb repository root")
    parser.add_argument("--mode", choices=("auto", "core", "enhanced"), default="auto")
    parser.add_argument("--z3", action="store_true", help="Run formal SMT / bounded proofs (Z3-P1..Z3-P10)")
    parser.add_argument("--dynamite", action="store_true", help="Run 42 In-RAM sabotage mutants")
    parser.add_argument("--strict", action="store_true", help="Exit non-zero on P2 warnings too")
    parser.add_argument("--json-out", default="", help="Optional JSON output path")
    parser.add_argument("--md-out", default="", help="Optional Markdown output path")
    parser.add_argument("--no-color", action="store_true", help="Disable ANSI colors")
    args = parser.parse_args(argv)

    report, exit_code = run_audit(
        repo_root=args.repo,
        mode=args.mode,
        with_z3=args.z3 or True,
        with_dynamite=args.dynamite,
    )

    if args.strict and exit_code == EXIT_PASS and report.findings:
        exit_code = EXIT_OPEN_CIRCUIT

    # Safe stdout printing on Windows CP1252
    term = render_terminal(report, no_color=args.no_color)
    try:
        sys.stdout.write(term + "\n")
    except UnicodeEncodeError:
        sys.stdout.buffer.write((term + "\n").encode("utf-8", errors="replace"))

    if args.json_out:
        out_p = Path(args.json_out)
        out_p.parent.mkdir(parents=True, exist_ok=True)
        out_p.write_text(render_json(report), encoding="utf-8")
    if args.md_out:
        out_p = Path(args.md_out)
        out_p.parent.mkdir(parents=True, exist_ok=True)
        out_p.write_text(render_markdown(report), encoding="utf-8")

    return exit_code
