#!/bin/bash
# P4.2 — Orchestrateur UNIQUE, end-to-end, Frankfurt side.
# Tout écrit dans /tmp/p42_progress.log (suivi en streaming) +
# /tmp/p42_result.json (résultat final machine-readable).
# Aucun besoin de SSH multiple côté Windows. Poll /tmp/p42_progress.log en boucle.
set -u
export PATH="$HOME/.local/share/solana/install/active_release/bin:$PATH"
source "$HOME/.cargo/env" 2>/dev/null || true

LOG=/tmp/p42_progress.log
RESULT=/tmp/p42_result.json
CSV=/tmp/p42_loops.csv
: > "$LOG"
: > "$RESULT"
: > "$CSV"

log() { echo "[$(date +%H:%M:%S)] $*" | tee -a "$LOG"; }

log "=== P4.2 ORCHESTRATOR START ==="
log "host=$(hostname) kernel=$(uname -r)"

# ─── Step 0: kill stale cargo/rustc ────────────────────────────
log "[step0] kill stale cargo/rustc"
pkill -9 -f 'cargo ' 2>/dev/null && log "  killed cargo" || log "  no stale cargo"
pkill -9 -f 'rustc ' 2>/dev/null && log "  killed rustc" || log "  no stale rustc"
sleep 2

# ─── Step 1: verify validator ──────────────────────────────────
log "[step1] verify solana-test-validator"
if [ ! -f /tmp/kamino_localnet/validator.pid ]; then
  log "  FATAL: no validator.pid"
  echo '{"status":"fail","step":"step1","reason":"no validator pid"}' > "$RESULT"
  exit 1
fi
VAL_PID=$(cat /tmp/kamino_localnet/validator.pid)
if ! kill -0 "$VAL_PID" 2>/dev/null; then
  log "  FATAL: validator pid $VAL_PID not alive"
  echo '{"status":"fail","step":"step1","reason":"validator dead"}' > "$RESULT"
  exit 1
fi
log "  validator alive pid=$VAL_PID uptime=$(ps -p $VAL_PID -o etime= | tr -d ' ')"
RPC_VER=$(timeout 5 solana --url http://localhost:8899 cluster-version 2>&1 || echo "RPC_FAIL")
log "  RPC version: $RPC_VER"
if [ "$RPC_VER" = "RPC_FAIL" ]; then
  echo '{"status":"fail","step":"step1","reason":"RPC dead"}' > "$RESULT"
  exit 1
fi

# ─── Step 2: verify clones + patches ───────────────────────────
log "[step2] verify clones + patches"
for acct in 7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF \
            d4A2prbA2whesmvHaL88BH6Ewn5N4bTSU2Ze8P6Bc4Q \
            GafNuUXj9rxGLn4y79dPu6MHSuPWeJR6UtTWuexpGh3U \
            3JNof8s453bwG5UqiXBLJc77NRQXezYYEBbk3fqnoKph; do
  if timeout 5 solana --url http://localhost:8899 account "$acct" 2>&1 | grep -q "Balance"; then
    log "  clone OK: $acct"
  else
    log "  FATAL: clone missing: $acct"
    echo "{\"status\":\"fail\",\"step\":\"step2\",\"reason\":\"clone missing: $acct\"}" > "$RESULT"
    exit 1
  fi
done
if grep -q '^bincode' /opt/solana-arb/crates/arb-executor/Cargo.toml; then
  log "  patch1 (bincode dep) OK"
else
  log "  FATAL: patch1 bincode missing"
  echo '{"status":"fail","step":"step2","reason":"patch1 missing"}' > "$RESULT"
  exit 1
fi
if grep -q 'encode_swap_data(leg.amount_in, leg.min_return, leg.min_return, leg.dex, 0)' /opt/solana-arb/crates/arb-executor/src/dex_router_cpi.rs; then
  log "  patch2 (encode_swap_data 5 args) OK"
else
  log "  FATAL: patch2 encode_swap_data missing"
  echo '{"status":"fail","step":"step2","reason":"patch2 missing"}' > "$RESULT"
  exit 1
fi

# ─── Step 3: cargo build ───────────────────────────────────────
log "[step3] cargo build --release --example p42_flash_test --features solana -p arb-executor"
cd /opt/solana-arb
BUILD_T0=$(date +%s)
if cargo build --release --example p42_flash_test --features solana -p arb-executor 2>&1 | tee -a "$LOG" | grep -E '^(error|warning: unused|Compiling |Finished|    Finished)' | tail -200 >> "$LOG".compile_tail; then
  :
fi
BUILD_EXIT=${PIPESTATUS[0]}
BUILD_DT=$(( $(date +%s) - BUILD_T0 ))
log "[step3] cargo exit=$BUILD_EXIT duration=${BUILD_DT}s"
if [ "$BUILD_EXIT" != "0" ]; then
  echo "{\"status\":\"fail\",\"step\":\"step3\",\"reason\":\"cargo build exit $BUILD_EXIT\",\"duration_s\":$BUILD_DT}" > "$RESULT"
  exit 1
fi
BIN=/opt/solana-arb/target/release/examples/p42_flash_test
if [ ! -x "$BIN" ]; then
  log "  FATAL: binary not found at $BIN"
  echo '{"status":"fail","step":"step3","reason":"binary missing"}' > "$RESULT"
  exit 1
fi
log "  binary OK: $BIN ($(stat -c%s "$BIN") bytes)"

# ─── Step 4: run flash loan test ───────────────────────────────
log "[step4] run p42_flash_test (10 loops × flash_borrow+repay)"
RUN_T0=$(date +%s)
"$BIN" 2>&1 | tee -a "$LOG"
RUN_EXIT=${PIPESTATUS[0]}
RUN_DT=$(( $(date +%s) - RUN_T0 ))
log "[step4] p42_flash_test exit=$RUN_EXIT duration=${RUN_DT}s"

# Extract summary counts from log
OK_COUNT=$(grep -cE '^[0-9]+,OK,' "$LOG" || true)
FAIL_COUNT=$(grep -cE '^[0-9]+,FAIL,' "$LOG" || true)

cat > "$RESULT" <<EOF
{
  "status": "$( [ "$RUN_EXIT" = "0" ] && echo 'pass' || echo 'fail' )",
  "exit_code": $RUN_EXIT,
  "build_duration_s": $BUILD_DT,
  "run_duration_s": $RUN_DT,
  "loops_total": 10,
  "loops_ok": ${OK_COUNT:-0},
  "loops_fail": ${FAIL_COUNT:-0},
  "binary": "$BIN",
  "log": "$LOG"
}
EOF

log "=== P4.2 ORCHESTRATOR DONE ==="
log "RESULT:"
cat "$RESULT" | tee -a "$LOG"
