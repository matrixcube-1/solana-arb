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

## Reinstall on a fresh host (2026-11-14)

Local copies (no server needed): `chunks/chunk_{0..4}.yaml` — regenerated from
`watchset.json` (9 308 addrs, via `make_chunks.py`) — and `spkg/arb_replay_chunk_{0..4}.spkg`.

```bash
mkdir -p ~/bin ~/substreams
curl -sL https://github.com/streamingfast/substreams/releases/download/v1.27.0/substreams_linux_x86_64.tar.gz \
  | tar xz -C /tmp substreams && mv /tmp/substreams ~/bin/ && chmod +x ~/bin/substreams
# scp chunks/*.yaml spkg/*.spkg -> ~/substreams/
umask 077; echo 'export SUBSTREAMS_API_KEY=server_...' > ~/secrets.env

# verify (needs key):
cd ~/substreams && . ~/secrets.env
~/bin/substreams run -e accounts.mainnet.sol.streamingfast.io:443 \
  arb_replay_chunk_0.spkg filtered_accounts -s 463000000 -t 463000100 -o jsonl | head -3
```

Re-pack if watchset changes: `~/bin/substreams pack chunk_$i.yaml` →
`mv arb-replay-v0.1.0.spkg arb_replay_chunk_$i.spkg`.

## Replay invocation (holdout, Convention A)

```
./target/release/replay   --tape ~/substreams/tape_merged.jsonl.gz   --config config.toml --params ~/optuna/WINNER_params.json   --decimals ~/substreams/decimals.json   --eval_start 463040000 --eval_end 463060000   --exact --out replay_holdout_exact.json
```

Splits Convention A : warmup [463000000,463010000) · train [463010000,463040000)
· holdout [463040000,463060000) — évalué UNE fois (calibration t#23).
