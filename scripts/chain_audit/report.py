"""Terminal dashboard, JSON & Mermaid Markdown report emitters."""

from __future__ import annotations

import json
from dataclasses import asdict

from .models import AuditReport

STAGE_LABELS = {
    "E1": "Ingestion Shred/Geyser & Locks",
    "E2": "Compile Arity/Scope, Decoder & Client ALT",
    "E3": "GraphCurator 180s, 6-DEX & AccountStore",
    "E4": "Zero-ULP Solver, Parite Shred/Geyser & F3",
    "E5": "LiteSVM CoW Overlay, Clock & #H2",
    "E6": "Builder V0, Kamino, ALT Ring & Wire",
    "E7": "Routeur Geo, Slot Budget & Config/RT",
    "E8": "On-Chain Pinocchio sBPF (#![no_std])",
    "E9": "Reconciliateur & RiskManager 24/7",
    "E10": "Hygiene 24/7 (Balancer SOL/WSOL & Reaper)",
}


def render_terminal(report: AuditReport, no_color: bool = True) -> str:
    lines: list[str] = []
    lines.append("=" * 84)
    lines.append(
        f"CONTRÔLE EN CHAÎNE v{report.schema_version} | mode={report.mode} | "
        f"parser={report.capabilities.parser_backend_name} | smt={report.capabilities.smt_backend_name}"
    )
    lines.append(
        f"HEAD={report.git_head[:12]} | files={report.file_count} | loc={report.total_loc} | "
        f"parse={report.parse_ms:.1f} ms | fs_sha256={report.fs_sha256[:16]}"
    )
    lines.append("=" * 84)
    lines.append("STAGE BUS MATRIX (E1 -> E10):")
    for st in report.stages:
        lamp = f"[{st.status}]"
        counts = f"P0={st.p0_count} P1={st.p1_count} P2={st.p2_count}"
        top = f" | {st.top_finding}" if st.top_finding else ""
        lines.append(f"  {st.stage:3s} {lamp:6s} {st.label:42s} ({counts}){top}")

    if report.findings:
        lines.append("-" * 84)
        lines.append(f"FINDINGS ({len(report.findings)}):")
        for f in sorted(report.findings, key=lambda x: (x.severity, x.stage, x.file, x.line)):
            lines.append(
                f"  [{f.severity}] {f.probe_id:6s} {f.stage:3s} {f.file}:{f.line} ({f.symbol}) -> {f.message}"
            )

    if report.proofs:
        lines.append("-" * 84)
        lines.append(f"FORMAL SMT / BOUNDED PROOFS ({len(report.proofs)}):")
        for p in report.proofs:
            lines.append(
                f"  [{p.status:14s}] {p.proof_id:6s} {p.stage:5s} ({p.backend}) | {p.title} -> {p.witness}"
            )

    if report.dynamite:
        d = report.dynamite
        lines.append("-" * 84)
        lines.append(
            f"IN-RAM DYNAMITE MATRIX: {d.killed}/{d.total} KILLED "
            f"({(100.0 * d.killed / max(d.total, 1)):.1f}%) | "
            f"FS_SHA256={'UNCHANGED' if d.fs_unchanged else 'MODIFIED!'}"
        )
        for r in d.results:
            tag = "KILL" if r.killed else "BLIND"
            trig = ", ".join(r.triggered_by) if r.triggered_by else r.detail
            lines.append(f"  [{tag:5s}] {r.mutant_id:6s} ({r.stage:2s}) {r.rel_path} -> {trig}")

    lines.append("=" * 84)
    return "\n".join(lines)


def render_json(report: AuditReport) -> str:
    payload = asdict(report)
    return json.dumps(payload, indent=2, ensure_ascii=False)


def render_markdown(report: AuditReport) -> str:
    lines: list[str] = []
    lines.append("# Rapport d'Audit Sémantique « Contrôle en Chaîne » (`solana-arb`)")
    lines.append("")
    lines.append(
        f"- **HEAD Git** : `{report.git_head}` | **Mode** : `{report.mode}` (`{report.capabilities.parser_backend_name}` / `{report.capabilities.smt_backend_name}`)"
    )
    lines.append(
        f"- **Périmètre analysé** : `{report.file_count}` fichiers `.rs`, `{report.total_loc}` lignes (`{report.parse_ms:.1f} ms`)"
    )
    lines.append(f"- **Intégrité disque SHA-256** : `{report.fs_sha256}`")
    lines.append("")
    lines.append("## 1. Circuit E1 -> E10")
    lines.append("")
    lines.append("```mermaid")
    lines.append("flowchart TD")
    for idx, st in enumerate(report.stages):
        node = st.stage
        label = f"{st.stage} {st.status}: {st.label} (P0={st.p0_count}, P1={st.p1_count})"
        lines.append(f'    {node}["{label}"]')
        if idx + 1 < len(report.stages):
            lines.append(f"    {node} --> {report.stages[idx + 1].stage}")
    lines.append("```")
    lines.append("")
    lines.append("## 2. Découvertes P0 / P1 / P2")
    lines.append("")
    lines.append("| Sev | Voyant | Étage | Emplacement | Symbole | Diagnostic |")
    lines.append("|---|---|---|---|---|---|")
    for f in sorted(report.findings, key=lambda x: (x.severity, x.stage, x.file, x.line)):
        msg = f.message.replace("|", "\\|")
        lines.append(f"| `{f.severity}` | `{f.probe_id}` | `{f.stage}` | `{f.file}:{f.line}` | `{f.symbol}` | {msg} |")

    if report.proofs:
        lines.append("")
        lines.append("## 3. Preuves Formelles (`Z3-P1..Z3-P10`)")
        lines.append("")
        lines.append("| Preuve | Étage | Statut | Backend | Témoin / Détail |")
        lines.append("|---|---|---|---|---|")
        for p in report.proofs:
            w = p.witness.replace("|", "\\|")
            lines.append(f"| `{p.proof_id}` | `{p.stage}` | `{p.status}` | `{p.backend}` | {w} |")

    if report.dynamite:
        d = report.dynamite
        lines.append("")
        lines.append(
            f"## 4. Matrice « Dynamite en RAM » ({d.killed}/{d.total} tués, disque `{'UNCHANGED' if d.fs_unchanged else 'CHANGED'}`)"
        )
        lines.append("")
        lines.append("| Mutant | Étage | Fichier Cible | Résultat | Déclenché par |")
        lines.append("|---|---|---|---|---|")
        for r in d.results:
            trig = ", ".join(r.triggered_by) if r.triggered_by else r.detail
            lines.append(
                f"| `{r.mutant_id}` | `{r.stage}` | `{r.rel_path}` | `{'KILLED' if r.killed else 'BLIND-SPOT'}` | `{trig}` |"
            )

    return "\n".join(lines) + "\n"
