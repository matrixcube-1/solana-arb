#!/usr/bin/env bash
# jx_m4_run3.sh — Launch JX/M4 Run #3 with HOTFIX v2 binary.
# Robust: absolute paths, kill old, redirect, disown.
set -u
LOG=/tmp/jx_m4_run3.log
BIN=/opt/solana-arb/target/release/solana-arb
CFG=/opt/solana-arb/config_localnet.toml

pkill -9 -f 'target/release/solana-arb' 2>/dev/null || true
sleep 2

if [[ ! -x "$BIN" ]]; then
  echo "FATAL: binary not executable: $BIN" >&2
  exit 1
fi
if [[ ! -f "$CFG" ]]; then
  echo "FATAL: config not found: $CFG" >&2
  exit 1
fi

rm -f "$LOG"

# Foreground 6 seconds → see early errors immediately, then background if alive.
( cd /opt/solana-arb && \
    RUST_BACKTRACE=1 \
    RUST_LOG=info,arb_solver=debug,arb_graph=debug \
    nohup "$BIN" "$CFG" > "$LOG" 2>&1 < /dev/null & \
    echo "PID=$!" )

sleep 6
PID=$(pgrep -f 'target/release/solana-arb' | head -1 || true)
if [[ -n "$PID" ]]; then
  echo "ALIVE pid=$PID"
  echo "--- first 25 lines ---"
  head -n 25 "$LOG"
else
  echo "DEAD — full log:"
  cat "$LOG"
fi
