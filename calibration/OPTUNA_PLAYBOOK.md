# Optuna Calibration Playbook — solana-arb

> Field-tested on the 60k-slot campaign (2026-11-05 → 2026-11-06), winner
> `arb_pareto` t#23 locked (`VERDICT.txt`). Written for the next campaign:
> 5M-block tape on the 32-core EPYC / 64 GB box. Every pitfall below was hit
> in production, not hypothesized.

---

## 1. Architecture of a run

```
optuna_arb.py <subcommand>
  │  creates/loads optuna study (SQLite → optuna_arb.db)
  │  per trial: samples 17-dim params → writes /tmp/params.json
  │  → subprocess: target/release/replay
  │       --tape tape_merged.jsonl.gz --config config_live5.toml
  │       --decimals decimals.json --params /tmp/params.json
  │       --out /tmp/out.jsonl
  │       --eval_start S --eval_end E --eval_every K
  │  → parses last summary record → trial.report → tell()
  └── constraints (min_cycles, gate_rate) via set_constraint
```

One driver process per study, `n_jobs`-less parallelism = **N parallel
replay subprocesses spawned by one driver loop** — SQLite serializes the
`tell()` writes.

## 2. Temporal discipline (non-negotiable)

| Window | Role | Rule |
|---|---|---|
| `[tape_start, warmup_end)` | State warmup (vaults/decimals/registry fill) | Never scored |
| `(warmup_end, train_end)` | Optimization target | Steps for pruner (`eval_every=2` standard) |
| `(train_end, holdout_end)` | **Holdout — evaluated ONCE**, `eval_every=1` | Never re-used for tuning |

- `eval_every=K` → one eval slot every K slots; total evals ≈ `(E−S)/K`.
- Campaign used: warmup 10 000 / train 30 000 (15 000 evals @2) / holdout
  20 000 (20 000 evals @1).
- **Selection-bias caveat**: comparing N>1 candidates ON the holdout makes it
  a selector, not a pure evaluator. We compared 2 — mild bias, declared.
  For the 5M run: pick the winner by train+robustness, then holdout once.

## 3. Sampler map (what actually works)

| Sampler | Verdict | Notes |
|---|---|---|
| `TPESampler` (multivariate) | ✅ primary | Best ROI at ~20+ trials; 26 completes sufficed for a basin |
| `RandomSampler` | ✅ control only | Proves optimization ≠ luck (best 623 vs 2213) |
| multi-objective TPE | ✅ **produced the winner** | `directions=[maximize pnl_per_cycle, maximize cycles_per_hour]` — found the HFT basin the scalar study ranked #5 |
| `GPSampler` | ⚠️ **needs torch** | Lazy `import torch` at fit time → `ModuleNotFoundError`; trials die in *suggest*, FAIL with **no error attr**. Install `torch` (CPU wheel ~900 MB) BEFORE launching or don't use it |

- Multi-objective trials **cannot report intermediate values**
  (`trial.report` raises) → pass `trial=None` to `run_replay`; Pareto
  trials therefore can't be pruned — budget accordingly.
- `n_trials` counts **all** resolved trials incl. PRUNED/FAIL — a 40-trial
  quota with 30 instant failures is only 10 real evaluations.

## 4. Constraints

```python
study.set_constraint(
    lambda t: (t.user_attrs.get("executed_model", 0) - MIN_CYCLES,
               0.30 - t.user_attrs.get("gate_rate", 1.0))
)
```

Negative = violation. Gate-rate cap (stale+synth ≤30 %) keeps configs from
"winning" by rejecting everything. `MIN_CYCLES=30` floors executability.

## 5. Determinism

Same params + same tape → same PnL (MILP solution is deterministic).
Verified: robustness halves re-run twice, delta <0,2 %. Consequence:
**no need for seed averaging** — every trial is exact; noise is zero. Spend
the budget on coverage, not repeats.

## 6. Pitfalls — all hit for real

| # | Symptom | Root cause | Fix |
|---|---|---|---|
| P1 | Trials die in ~5 s → PRUNED, zero intermediates | TOML config key renamed (`priority_fee_lamports`→`micro_lamports`), binary rejects | Serde **alias** in `ExecutionConfig` + keep one canonical key |
| P2 | "Watchdog sees nothing" for hours | `pgrep -f` self-matched the `bash -c` heredoc | Patterns with `[.]` (e.g. `replay.*tape`), watchers in real files not inline |
| P3 | `ValueError: Cannot tell a PRUNED trial` | Optuna+SQLite race under parallel `_tell` | Expected upstream race; chain must detect *process exit*, not trial count |
| P4 | Multi-objective trial dies at first step | `trial.report()` forbidden for multi-objective | `run_replay(..., trial=None)` |
| P5 | Log looks frozen for 30 min | Python stdout buffered + replay scans warmup to `eval_start` first | Check CPU% + `wc -l` output file growth, not log silence |
| P6 | 10 FAILs with no error attr | GP fit → lazy `import torch` → ModuleNotFoundError | Install torch or don't use GPSampler |
| P7 | Trial numbers ≫ real data | n_trials quota counts pruned+failed | Read `Counter(state)` not trial count |
| P8 | Duplicate-field TOML error | serde alias + canonical key both in one TOML table | One canonical key per file; alias is for old files |

## 7. Monitoring recipe

`monitor.py` (versioned here) every 60 s writes `monitor.status`:
- per-study `Counter(state)` + best,
- driver PIDs via `pgrep -f optuna_arb.py` (excluding `bash -c`/`monitor`),
- `stall_minutes` = minutes since last newly-completed trial.
Alert thresholds used: stall >90 min OR (no COMPLETE growth AND no replay
workers with CPU>10 %).

## 8. Winner-selection protocol (what we ran)

1. Train study completes → take top trials that satisfy constraints.
2. **Robustness**: re-run each candidate on 2 disjoint train halves
   (`eval_every=2`); worst-half must remain competitive. t#24 worst-half
   (1252,93) beat every other trial's best.
3. **Holdout once** per finalist, `eval_every=1`. t#23: +2176,18, ~0 %
   degradation → locked.
4. `PedAnova` for parameter importances (mechanical params like
   `budget_sol` dominate — interpret as "size matters", not skill).
5. Emit `WINNER_params.json` + `VERDICT.txt`; deploy params verbatim into
   `[execution]`/`[brain]`/`[solver]` of the live TOML.

## 9. Scaling to 5M blocks — 32-core EPYC / 64 GB

### Cost model
`replay_time ≈ parse(eval_start→eval_end warmup-to-window) + evals × slot_cost`.
Warmup parse dominates on long tapes — **pre-slice the tape** so workers
don't rescan 4.9M blocks of warmup per trial:

```
split tape into: warm_tape + train_tape + holdout_tape
run: replay --tape train_tape --warmup_source warm_tape (or splice)
```

If the binary lacks a warmup-source flag, slice the tape so each worker's
`--tape` starts near its `eval_start` (state warm-up still needed — don't
starve it; 10k-slot warmup sufficed on the 60k run, size it empirically).

### Throughput plan

| Lever | 60k campaign | 5M campaign |
|---|---|---|
| `eval_every` | 2 (15k evals/trial) | **64–128** (~20–40k evals/trial) — eval density, not block count, drives trial cost |
| Parallel workers | 4–6 | **16–24** (1 core/replay parse + HiGHS bounded threads; 64 GB ≫ ~0.5 GB/worker) |
| Storage | SQLite | SQLite ≤8 writers OK; **PostgreSQL above** (`postgresql://` storage URL) — SQLite lock contention was already visible (P3) |
| Trial wall-time | 30–50 min | Similar if evals/trial held constant |
| Throughput | ~1.5 trials/h/worker | ~30–40 trials/h total at 20 workers → **200+ trials/day** |

### Disk/hygiene at scale
- `/tmp/params*.json` + `/tmp/out*.jsonl` accumulate per trial — delete in
  `run_replay` finally-block (already done; verify on the new box).
- `optuna_arb.db` stays small (KBs/trial); the **tape** is the big file —
  mmap-friendly, workers share the page cache, 64 GB is plenty.

### Sizing honesty
- `budget_sol` will re-calibrate; do **not** extrapolate the 0,12 SOL
  canary to the 28,5 SOL modeled budget — capital sizing is a separate
  decision after landing-rate measurement.
- 5M blocks ≠ 5M opportunities: hold `eval_every` so evals/trial stays
  ~15–40k; resolution is what buys information, span buys regime coverage.

## 10. Reproducibility checklist

Before launch record: binary sha256 · tape sha256 + slot range ·
`config_live5.toml` sha256 · study name · sampler + seed · `eval_every` ·
git commit. Every artifact in this folder is versioned; the DB is the
audit trail (`trial.user_attrs` carries executed/gates/scan_ms).

## 11. Commands

```bash
# env (server): /home/ubuntu/optuna_env/bin/python
python optuna_arb.py run 50            # TPE study (arb_tpe)
python optuna_arb.py random 50         # control
python optuna_arb.py pareto 60         # multi-objective
python optuna_arb.py gp 40             # needs torch installed!
python optuna_arb.py robust arb_tpe 5  # halves robustness, top-5
python optuna_arb.py holdout arb_tpe   # one-shot holdout eval_every=1
python optuna_arb.py best arb_tpe      # print best feasible
python optuna_arb.py importance arb_tpe
python monitor.py                      # telemetry loop
```

Env vars consumed by `run_replay`: `TAPE`, `DECIMALS`, `EVAL_START`,
`EVAL_END`, `EVAL_EVERY`, `MIN_CYCLES`, `REPLAY`, `CONFIG`.
