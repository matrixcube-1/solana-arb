"""Regression & FS-immutability tests for scripts.chain_audit."""

from __future__ import annotations

import sys
from pathlib import Path

REPO_ROOT = str(Path(__file__).resolve().parents[3])
if REPO_ROOT not in sys.path:
    sys.path.insert(0, REPO_ROOT)

from scripts.chain_audit import EXIT_BLIND_SPOT, EXIT_PASS
from scripts.chain_audit.cli import load_repo_snapshot, run_audit


def test_core_audit_green_all_stages_bounded_proven_and_42_dynamite_killed():
    before_sha = load_repo_snapshot(REPO_ROOT).tree_sha256()
    report, code = run_audit(
        repo_root=REPO_ROOT,
        mode="core",
        with_z3=True,
        with_dynamite=True,
    )
    after_sha = load_repo_snapshot(REPO_ROOT).tree_sha256()

    assert before_sha == after_sha
    assert report.file_count >= 115
    assert report.parse_ms < 30_000.0

    # All P0/P1/P2 findings closed -> must return EXIT_PASS (0), never EXIT_BLIND_SPOT
    assert code == EXIT_PASS, f"Unexpected non-zero audit exit code {code}; findings={report.findings}"
    assert code != EXIT_BLIND_SPOT
    assert report.findings == [], f"Expected 0 remaining findings, got: {report.findings}"

    # Verify all 10 formal proofs are PROVEN / BOUNDED_PROVEN with 0 counterexamples
    assert len(report.proofs) == 10
    bad_proofs = [p for p in report.proofs if p.status not in ("PROVEN", "BOUNDED_PROVEN")]
    assert not bad_proofs, f"Unproven claims: {bad_proofs}"

    # Verify 42/42 Dynamite kill matrix with zero blind spots
    assert report.dynamite is not None
    assert report.dynamite.fs_unchanged
    assert report.dynamite.total == 42
    assert report.dynamite.killed == 42, f"Blind spots: {report.dynamite.blind_spots}"
