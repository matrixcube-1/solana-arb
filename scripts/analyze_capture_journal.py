#!/usr/bin/env python3
"""
Task 6 Synthesis Script: analyze_capture_journal.py

Computes from `capture_journal.jsonl`:
- Opportunity funnel (total evaluated, SIM PASS / FAIL / SKIPPED_BUNDLE, sent, landed)
- Realized capture_rate = realized_pnl_sol / sim_pnl_sol (both overall and live-eligible)
- Landing rate = landed_count / sent_count
- Error code breakdown (3005, 6003, 6036, 6018, EXPIRED, etc.)
- Compute budget calibration (cu_used / cu_limit ratio, non-bundle cu_price > 0)
- Per-stage latency percentiles (p50 / p95: detect_to_size -> size -> compile -> sim -> send -> total)
- On-chain competitor forensics (tip_lamports, fee_lamports, block tx_index)
"""

import argparse
import json
import statistics
import sys
from collections import Counter
from pathlib import Path


def pct(vals: list[float], q: float) -> float:
    if not vals:
        return 0.0
    s = sorted(vals)
    idx = min(len(s) - 1, max(0, int(round((len(s) - 1) * q))))
    return s[idx]


def analyze(path: Path, as_json: bool = False) -> dict:
    if not path.exists():
        raise FileNotFoundError(f"Journal file not found: {path}")

    records = []
    with path.open("r", encoding="utf-8", errors="replace") as f:
        for line_no, raw in enumerate(f, 1):
            raw = raw.strip()
            if not raw:
                continue
            try:
                records.append(json.loads(raw))
            except json.JSONDecodeError as exc:
                print(f"[WARN] Skipping malformed line {line_no}: {exc}", file=sys.stderr)

    total = len(records)
    # Support both legacy flat capture_journal schema and `frankfurt_b2b_engine` WAL schema
    # (`TelemetryEvent::V0Dispatched` / `TelemetryEvent::ExecutionReconciled`).
    normalized: list[dict] = []
    dispatched_by_sig: dict[str, dict] = {}
    reconciled_by_sig: dict[str, dict] = {}
    for r in records:
        if "V0Dispatched" in r or "ExecutionReconciled" in r:
            if isinstance(r.get("V0Dispatched"), dict):
                ev = r["V0Dispatched"]
                sig = str(ev.get("signature_b58") or "")
                dispatched_by_sig[sig] = ev
            elif isinstance(r.get("ExecutionReconciled"), dict):
                ev = r["ExecutionReconciled"]
                sig = str(ev.get("signature_b58") or "")
                reconciled_by_sig[sig] = ev
        elif str(r.get("event") or r.get("type") or "") in ("V0Dispatched", "ExecutionReconciled"):
            ev_kind = str(r.get("event") or r.get("type"))
            sig = str(r.get("signature_b58") or "")
            if ev_kind == "V0Dispatched":
                dispatched_by_sig[sig] = r
            else:
                reconciled_by_sig[sig] = r
        else:
            normalized.append(r)

    if dispatched_by_sig or reconciled_by_sig:
        for sig, ev in dispatched_by_sig.items():
            rec = reconciled_by_sig.get(sig, {})
            landed = bool(rec.get("landed"))
            reverted = bool(rec.get("reverted"))
            exp_sol = float(ev.get("expected_net_profit_raw") or 0) / 1e9
            realized_sol = float(rec.get("realized_net_wsol_lamports") or 0) / 1e9
            normalized.append(
                {
                    "signature_b58": sig,
                    "channel": ev.get("channel", "unknown"),
                    "sent": ev.get("channel") not in ("dry_run", "shred_shadow"),
                    "landed_slot": rec.get("landed_slot") if landed else None,
                    "success": landed and not reverted,
                    "outcome": "landed" if (landed and not reverted) else ("reverted" if reverted else "dispatched"),
                    "sim_result": "PASS",
                    "expected_pnl_sol": exp_sol,
                    "realized_pnl_sol": realized_sol,
                }
            )
        records = normalized
        total = len(records)

    outcomes = Counter(r.get("outcome", "unknown") for r in records)
    channels = Counter(r.get("channel", "unknown") for r in records)
    sim_results = Counter(r.get("sim_result", "unknown") for r in records)
    err_codes = Counter(
        r["error_code"] for r in records if r.get("error_code") is not None
    )

    sent_recs = [r for r in records if r.get("sent")]
    landed_recs = [r for r in sent_recs if r.get("landed_slot") is not None]
    landed_ok_recs = [r for r in landed_recs if r.get("success")]

    # Sim PnL = expected_pnl_sol across opportunities passing pre-send check (or sent directly via bundle)
    sim_pass_all = [
        r
        for r in records
        if str(r.get("sim_result", "")).upper() in ("PASS", "SKIPPED_BUNDLE")
    ]
    sim_pnl_all_sol = sum(float(r.get("expected_pnl_sol") or 0.0) for r in sim_pass_all)
    sim_pnl_sent_window_sol = sum(
        float(r.get("expected_pnl_sol") or 0.0) for r in sent_recs
    )
    realized_pnl_sol = sum(
        float(r.get("realized_pnl_sol") or 0.0) for r in sent_recs
    )

    landing_rate = (len(landed_recs) / len(sent_recs)) if sent_recs else 0.0
    capture_rate_all = (
        (realized_pnl_sol / sim_pnl_all_sol) if sim_pnl_all_sol > 0 else 0.0
    )
    capture_rate_live_sent = (
        (realized_pnl_sol / sim_pnl_sent_window_sol)
        if sim_pnl_sent_window_sol > 0
        else 0.0
    )

    cu_ratios = [
        float(r["cu_used"]) / float(r["cu_limit"])
        for r in records
        if r.get("cu_used") and r.get("cu_limit")
    ]
    non_bundle_recs = [
        r
        for r in records
        if "jito" not in str(r.get("channel", "")).lower()
    ]
    non_bundle_nonzero_cu_price = sum(
        1 for r in non_bundle_recs if int(r.get("cu_price_micro_lamports") or 0) > 0
    )

    stage_keys = [
        "detect_to_size_ms",
        "size_ms",
        "compile_ms",
        "sim_ms",
        "send_ms",
        "total_ms",
    ]
    lat_summary = {}
    for k in stage_keys:
        vals = [
            float(r["latencies_ms"][k])
            for r in records
            if isinstance(r.get("latencies_ms"), dict) and k in r["latencies_ms"]
        ]
        lat_summary[k] = {
            "p50": round(pct(vals, 0.50), 3),
            "p95": round(pct(vals, 0.95), 3),
        }

    competitors = [r["competitor"] for r in records if r.get("competitor")]
    comp_tips = [int(c.get("tip_lamports") or 0) for c in competitors]
    comp_fees = [int(c.get("fee_lamports") or 0) for c in competitors]
    comp_pos = [
        int(c["tx_index"]) for c in competitors if c.get("tx_index") is not None
    ]

    summary = {
        "journal_path": str(path),
        "total_opportunities": total,
        "sim_results": dict(sim_results),
        "outcomes": dict(outcomes),
        "channels": dict(channels),
        "error_codes": dict(err_codes),
        "sent_count": len(sent_recs),
        "landed_count": len(landed_recs),
        "landed_success_count": len(landed_ok_recs),
        "landing_rate_pct": round(landing_rate * 100.0, 2),
        "sim_pnl_all_sol": round(sim_pnl_all_sol, 9),
        "sim_pnl_sent_sol": round(sim_pnl_sent_window_sol, 9),
        "realized_pnl_sol": round(realized_pnl_sol, 9),
        "capture_rate_vs_all_sim_pct": round(capture_rate_all * 100.0, 2),
        "capture_rate_vs_sent_sim_pct": round(capture_rate_live_sent * 100.0, 2),
        "cu_used_over_limit_median": round(statistics.median(cu_ratios), 4)
        if cu_ratios
        else None,
        "non_bundle_records": len(non_bundle_recs),
        "non_bundle_nonzero_cu_price": non_bundle_nonzero_cu_price,
        "latencies_ms": lat_summary,
        "competitor_samples": len(competitors),
        "competitor_median_tip_lamports": int(statistics.median(comp_tips))
        if comp_tips
        else None,
        "competitor_max_tip_lamports": max(comp_tips) if comp_tips else None,
        "competitor_median_fee_lamports": int(statistics.median(comp_fees))
        if comp_fees
        else None,
        "competitor_median_tx_index": int(statistics.median(comp_pos))
        if comp_pos
        else None,
    }

    if as_json:
        print(json.dumps(summary, indent=2))
    else:
        print("=== CAPTURE JOURNAL SYNTHESIS ===")
        print(f"File:                  {summary['journal_path']}")
        print(f"Total opportunities:   {summary['total_opportunities']}")
        print(f"SIM results:           {summary['sim_results']}")
        print(f"Outcomes:              {summary['outcomes']}")
        print(f"Channels:              {summary['channels']}")
        print(f"Error codes:           {summary['error_codes']}")
        print(
            f"Sent / Landed / OK:    {summary['sent_count']} / {summary['landed_count']} / {summary['landed_success_count']} "
            f"(landing_rate = {summary['landing_rate_pct']:.2f}%)"
        )
        print(
            f"PnL (SOL):             realized={summary['realized_pnl_sol']:+.6f} | "
            f"sim_sent={summary['sim_pnl_sent_sol']:+.6f} | sim_all={summary['sim_pnl_all_sol']:+.6f}"
        )
        print(
            f"Capture rate:          vs_sent={summary['capture_rate_vs_sent_sim_pct']:.2f}% | "
            f"vs_all_sim={summary['capture_rate_vs_all_sim_pct']:.2f}%"
        )
        print(
            f"Compute calibration:   median(cu_used/cu_limit)={summary['cu_used_over_limit_median']} | "
            f"non_bundle cu_price>0: {summary['non_bundle_nonzero_cu_price']}/{summary['non_bundle_records']}"
        )
        print(f"Stage latencies (ms):  {summary['latencies_ms']}")
        print(
            f"Competitor forensics:  n={summary['competitor_samples']} | "
            f"median_tip={summary['competitor_median_tip_lamports']} lamports | "
            f"max_tip={summary['competitor_max_tip_lamports']} lamports | "
            f"median_tx_index={summary['competitor_median_tx_index']}"
        )
    return summary


def main() -> None:
    parser = argparse.ArgumentParser(description="Analyze Solana arb capture_journal.jsonl")
    parser.add_argument(
        "path",
        nargs="?",
        default="capture_journal.jsonl",
        help="Path to capture_journal.jsonl",
    )
    parser.add_argument("--json", action="store_true", help="Emit JSON output")
    args = parser.parse_args()
    analyze(Path(args.path), as_json=args.json)


if __name__ == "__main__":
    main()
