# Tape kit — extraction Substreams (The Graph) → replay tape

Tapes live on the server at `~/substreams/*.jsonl.gz` (NOT in git — ~1.7 GB total).
All tapes start at block 463000000; chunks split the 8 039-address watchset,
merged into `tape_merged.jsonl.gz` covering [463000000, 463060000).

| File | Size | First block |
|---|---|---|
| tape_merged.jsonl.gz | 1 748 MB | 463000000 (full window) |
| tape_0..4.jsonl.gz | 382–414 MB | 463000000 (per-chunk) |
| tape_3b.jsonl.gz | 179 MB | 463029349 (repair chunk 3) |
| discovery.jsonl.gz | 196 MB | 463000000 |
| mini500.jsonl.gz | 37 MB | 463000000 (500-block smoke) |

## Contents

- `substreams.yaml` — watchset param file for `filtered_accounts` (8 039 addresses:
  2 458 pools + 665 CLMM tick arrays + 4 916 vaults)
- `substreams_2000.yaml`, `discovery.yaml`, `chunk_0.yaml.example` — variants
- `watchset.json`, `mints.txt`, `decimals.json` — address set, mint list,
  mint→decimals map (1 184 entries, feeds `--decimals` in replay)
- `build_watchset.py`, `fetch_decimals.py`, `merge*.py` — set builders
- `extract*.sh` — extraction drivers. `SUBSTREAMS_API_KEY` must be in env
  (see `~/secrets.env` on server — never committed).

## Replay invocation (holdout, Convention A)

```
./target/release/replay   --tape ~/substreams/tape_merged.jsonl.gz   --config config.toml --params ~/optuna/WINNER_params.json   --decimals ~/substreams/decimals.json   --eval_start 463040000 --eval_end 463060000   --exact --out replay_holdout_exact.json
```

Splits Convention A : warmup [463000000,463010000) · train [463010000,463040000)
· holdout [463040000,463060000) — évalué UNE fois (calibration t#23).
