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
MAX_PARALLEL="${MAX_PARALLEL:-2}"
MAX_RETRIES="${MAX_RETRIES:-3}"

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

chunk_is_valid() {
  local idx="$1"
  local err="$WORK_DIR/extract_${idx}.err"
  local gz="$WORK_DIR/tape_${idx}.jsonl.gz"
  [ -f "$err" ] \
    && grep -q "Completed successfully" "$err" \
    && ! grep -q "no data received" "$err" \
    && [ -s "$gz" ] \
    && [ "$(wc -c < "$gz")" -gt 1024 ]
}

extract_chunk() {
  local i="$1"
  local pkg="$KIT_DIR/spkg/arb_replay_chunk_${i}.spkg"
  local err="$WORK_DIR/extract_${i}.err"
  local gz="$WORK_DIR/tape_${i}.jsonl.gz"
  local tmp="${gz}.tmp"

  if chunk_is_valid "$i"; then
    echo "[chunk_$i] CACHED OK"
    return 0
  fi

  local attempt
  for attempt in $(seq 1 "$MAX_RETRIES"); do
    rm -f "$tmp" "$err"
    echo "[chunk_$i] start $(date -u +%H:%M:%S) (attempt ${attempt}/${MAX_RETRIES})"
    local pipe_rc
    set +e
    substreams run -e "$ENDPOINT" "$pkg" filtered_accounts \
      -s "$START_SLOT" -t "$END_SLOT" \
      --limit-processed-blocks "$LIMIT_BLOCKS" -o jsonl \
      2>"$err" | gzip > "$tmp"
    pipe_rc=("${PIPESTATUS[@]}")
    set -e

    if [ "${pipe_rc[0]}" -eq 0 ] \
      && [ "${pipe_rc[1]}" -eq 0 ] \
      && [ -f "$err" ] \
      && grep -q "Completed successfully" "$err" \
      && ! grep -q "no data received" "$err" \
      && [ -s "$tmp" ] \
      && [ "$(wc -c < "$tmp")" -gt 1024 ]; then
      mv -f "$tmp" "$gz"
      echo "[chunk_$i] OK"
      return 0
    fi

    rm -f "$tmp"
    echo "[chunk_$i] attempt ${attempt} FAILED (rc=${pipe_rc[*]}, tail below):"
    [ -f "$err" ] && tail -n 5 "$err" || true
    if [ "$attempt" -lt "$MAX_RETRIES" ]; then
      sleep 15
    fi
  done

  echo "[chunk_$i] FAILED after ${MAX_RETRIES} attempts (see $err)"
  return 1
}

echo "[Test A] Extracting chunks 0..4 over slots [$START_SLOT, $END_SLOT) (limit=$LIMIT_BLOCKS, max_parallel=$MAX_PARALLEL)..."
for i in 0 1 2 3 4; do
  PKG="$KIT_DIR/spkg/arb_replay_chunk_${i}.spkg"
  if [ ! -f "$PKG" ]; then
    echo "ERROR: missing $PKG"
    exit 1
  fi
done

TODO_CHUNKS=()
for i in 0 1 2 3 4; do
  if chunk_is_valid "$i"; then
    echo "[chunk_$i] CACHED OK"
  else
    TODO_CHUNKS+=("$i")
  fi
done

idx=0
total_todo="${#TODO_CHUNKS[@]}"
while [ "$idx" -lt "$total_todo" ]; do
  pids=()
  batch_count=0
  while [ "$idx" -lt "$total_todo" ] && [ "$batch_count" -lt "$MAX_PARALLEL" ]; do
    c="${TODO_CHUNKS[$idx]}"
    extract_chunk "$c" &
    pids+=($!)
    idx=$((idx + 1))
    batch_count=$((batch_count + 1))
  done

  failed=0
  for pid in "${pids[@]}"; do
    wait "$pid" || failed=1
  done
  if [ "$failed" -ne 0 ]; then
    echo "ERROR: one or more chunk extractions in batch failed"
    exit 1
  fi

  if [ "$idx" -lt "$total_todo" ]; then
    sleep 5
  fi
done

for i in 0 1 2 3 4; do
  if ! chunk_is_valid "$i"; then
    echo "ERROR: chunk_${i} missing or incomplete before merge (see $WORK_DIR/extract_${i}.err)"
    exit 1
  fi
done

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
print(
    f"evals={evals} exact_accepted={acc} exact_attempts={s.get('exact_attempts', 0)} "
    f"exact_unsizable={s.get('exact_unsizable', 0)} exact_unprofitable={s.get('exact_unprofitable', 0)} "
    f"exact_slot_mismatches={s.get('exact_slot_mismatches', 0)} lambda_true_est={lam_day:.2f}/day "
    f"exact_pnl_sum={s.get('exact_pnl_sum', 0.0):.6f} SOL "
    f"scan_ms_avg={s.get('scan_ms_avg', 0.0):.3f} scan_ms_max={s.get('scan_ms_max', 0.0):.3f} hist={hist}"
)
PY
