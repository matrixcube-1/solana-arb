# Calibration suite — Optuna × replay tape

Reproducible parameter calibration for the production binary. Optimizes the
17-dimension config space on the Substreams account tape, validates the winner
on a single held-out window, and locks the result into the live TOML.

**→ How to launch/calibrate a campaign (samplers, temporal split, pitfalls,
scaling to 5M blocks): [`OPTUNA_PLAYBOOK.md`](OPTUNA_PLAYBOOK.md).**

## Artifacts

| File | Role |
|---|---|
| `optuna_arb.py` | Driver: `run N` (TPE) · `random N` · `gp N` · `pareto N` · `robust <study> <top>` · `holdout <params.json>` · `importance <study>` · `best <study> <out>` |
| `monitor.py` | 60 s telemetry over all studies → `monitor.status` |
| `chain_after_tpe.sh` | Waits for `optuna_arb.py run` to exit → launches the trio → `robust arb_tpe 5` |
| `chain_final.sh` | Waits `[chain] ALL DONE` → `best` → `holdout` → `importance` → `VERDICT.txt` |
| `chain_p23_holdout.sh` | Fires the pareto-winner holdout once the TPE holdout lands |
| `VERDICT.txt` | Final report (2026-11-05) |
| `WINNER_params.json` | Locked params = `arb_pareto` trial #23 |

## Protocol (temporal separation, Convention A)

```
tape [463000000, 463060000)
  ├── [463000000, 463010000)  warmup   (state build, never scored)
  ├── [463010000, 463040000)  train    (Optuna objective, eval_every=2)
  └── [463040000, 463060000)  holdout  (scored ONCE, eval_every=1, final configs only)
```

1. `run 100` — TPE, MedianPruner with 25/50/75% step reports.
2. Trio `random 50 | gp 40 | pareto 60` — sampler ablation; pareto is
   bi-objective `(pnl_per_cycle, cycles_per_hour)`.
3. `robust arb_tpe 5` — top-5 feasible re-scored on the two disjoint train
   halves (stability gate before burning the holdout).
4. `holdout` — one evaluation per chosen config, full slot resolution.
5. `importance` — PedAnova on the TPE study.

## Verdict (2026-11-05) — see VERDICT.txt

**Winner: `arb_pareto` t#23** (HFT profile). Holdout `pnl_sum=2176.18`,
~7 770 modeled cycles/h, ~0 % train→holdout pnl/h degradation. Dominated
`arb_tpe` t#24 (1 220.80, −17 %) on unseen data.

Winner params are wired into `config_live5.toml` (sections `[brain]`,
`[scanner]`, `[solver]`, `[execution]`, `[fees]`). The three hot-scan knobs
(`hot_window_ms`, `hot_pool_cap`, `full_scan_every`) were promoted from
`hot_loop` compile-time constants to `ExecutionConfig` fields for parity.

## Pitfalls hit (kept for institutional memory)

- `trial.report()` is unsupported in multi-objective studies — pass
  `trial=None` to `run_replay` for pareto (fixed 2026-11-05).
- Launch monitors via files, never `bash -c` heredocs: `pgrep -f` self-matches
  the wrapper cmdline and goes blind.
- Config schema ↔ binary must be checked together: a renamed required TOML
  field burned ~150 trial numbers before the parse error was seen.
- `n_trials` counts pruned trials — instant `rc=1` failures consume budget.

## Server layout (reference)

```
/home/ubuntu/optuna/{optuna_arb.py,monitor.py,chain_*.sh,optuna_arb.db,*.log,VERDICT.txt,WINNER_params.json}
/home/ubuntu/substreams/{tape_merged.jsonl.gz,decimals.json}
```
