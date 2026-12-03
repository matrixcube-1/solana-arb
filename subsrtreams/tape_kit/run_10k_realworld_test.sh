#!/usr/bin/env bash
# Turnkey Phase In-Simple Test A: 10,000-slot real mainnet Substreams slice + replay --exact
# Usage:
#   export SUBSTREAMS_API_KEY="server_..."
#   ./subsrtreams/tape_kit/run_10k_realworld_test.sh [START_SLOT=463000000] [SLOTS=10000] [EVAL_EVERY=1]
set -euo pipefail

REPO_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
KIT_DIR="$REPO_DIR/subsrtreams/tape_kit"
START_SLOT="${1:-463000000}"
NUM_SLOTS="${2:-10000}"
EVAL_EVERY="${3:-1}"
END_SLOT=$((START_SLOT + NUM_SLOTS))
WARMUP_SLOTS=$((NUM_SLOTS / 5))
EVAL_START=$((START_SLOT + WARMUP_SLOTS))
LIMIT_BLOCKS=$((NUM_SLOTS + 2000))

: "${SUBSTREAMS_API_KEY:?export SUBSTREAMS_API_KEY first (The Graph / StreamingFast API key)}"
command -v substreams >/dev/null 2>&1 || {
  echo "ERROR: substreams CLI not found on PATH (install StreamingFast substreams CLI >= v1.27.0)"
  exit 1
}

REPLAY_BIN="$REPO_DIR/target/release/replay"
if [ ! -x "$REPLAY_BIN" ]; then
  echo "Building release replay binary (--features solana)..."
  (cd "$REPO_DIR" && cargo build --release --features solana --bin replay)
fi

WORK_DIR="${WORK_DIR:-$KIT_DIR/run_${START_SLOT}_${END_SLOT}}"
mkdir -p "$WORK_DIR"
ENDPOINT="accounts.mainnet.sol.streamingfast.io:443"

echo "[Test A] Extracting chunks 0..4 over slots [$START_SLOT, $END_SLOT) (limit=$LIMIT_BLOCKS)..."
for i in 0 1 2 3 4; do
  PKG="$KIT_DIR/spkg/arb_replay_chunk_${i}.spkg"
  if [ ! -f "$PKG" ]; then
    echo "ERROR: missing $PKG"
    exit 1
  fi
  (
    echo "[chunk_$i] start $(date -u +%H:%M:%S)"
    substreams run -e "$ENDPOINT" "$PKG" filtered_accounts \
      -s "$START_SLOT" -t "$END_SLOT" \
      --limit-processed-blocks "$LIMIT_BLOCKS" -o jsonl \
      2>"$WORK_DIR/extract_${i}.err" | gzip > "$WORK_DIR/tape_${i}.jsonl.gz"
    grep -qE "Completed successfully|Usage Report" "$WORK_DIR/extract_${i}.err" || {
      echo "[chunk_$i] FAILED (see $WORK_DIR/extract_${i}.err)"
      exit 1
    }
    echo "[chunk_$i] OK"
  ) &
done
wait

echo "[Test A] Merging 5 chunks into tape_merged.jsonl.gz..."
python3 "$KIT_DIR/merge.py" "$WORK_DIR/tape_merged.jsonl.gz" \
  "$WORK_DIR/tape_0.jsonl.gz" "$WORK_DIR/tape_1.jsonl.gz" "$WORK_DIR/tape_2.jsonl.gz" \
  "$WORK_DIR/tape_3.jsonl.gz" "$WORK_DIR/tape_4.jsonl.gz"

echo "[Test A] Running bit-exact replay (--exact, WINNER_params.json overlay)..."
AMM_ARGS=()
if [ -f "$KIT_DIR/amm_configs.json" ]; then
  AMM_ARGS=(--amm-configs "$KIT_DIR/amm_configs.json")
fi
"$REPLAY_BIN" \
  --tape "$WORK_DIR/tape_merged.jsonl.gz" \
  --config "$REPO_DIR/config_live_minimal.toml" \
  --params "$REPO_DIR/calibration/WINNER_params.json" \
  --decimals "$KIT_DIR/decimals.json" \
  "${AMM_ARGS[@]}" \
  --out "$WORK_DIR/replay_exact.jsonl" \
  --eval_start "$EVAL_START" \
  --eval_end "$END_SLOT" \
  --eval_every "$EVAL_EVERY" \
  --exact

echo "[Test A] Summary JSON:"
tail -n 1 "$WORK_DIR/replay_exact.jsonl"
python3 - "$WORK_DIR/replay_exact.jsonl" <<'PY'
import json, sys
with open(sys.argv[1], "r", encoding="utf-8") as f:
    last = None
    for line in f:
        if line.strip():
            last = json.loads(line)
if not last:
    sys.exit("empty replay output")
s = last.get("stats", last)
evals = max(1, s.get("evals", 1))
acc = s.get("exact_accepted", 0)
lam_day = acc * 216000.0 / evals
hist = s.get("slot_persistence_histogram", s.get("persistence_buckets", {}))
print(f"evals={evals} exact_accepted={acc} lambda_true_est={lam_day:.2f}/day exact_pnl_sum={s.get('exact_pnl_sum', 0.0):.6f} SOL hist={hist}")
PY
