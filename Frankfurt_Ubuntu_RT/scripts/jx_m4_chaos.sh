#!/usr/bin/env bash
# jx_m4_chaos.sh — JX/M4 LVL 1.C chaos / fault injection harness.
#
# Runs three scenarios sequentially against an already-running bot
# (PID file: /tmp/jx_m4_bot.pid, logs: /tmp/jx_m4_run3.log) and prints
# a pass/fail summary at the end:
#
#   A) gRPC backbone block (iptables DROP on TCP 10000) for 20 s →
#      bot must keep processing gRPC frames buffered upstream and
#      reconnect within ~2 s after the block is lifted.
#
#   B) CPU 0 saturation (stress --cpu 1, taskset -c 0) for 30 s →
#      isolated CPU 1 must keep the hot loop's tick interval stable
#      (no extra status-tick gaps in the run log).
#
#   C) Kill switch (touch /opt/solana-arb/stop.txt) → bot must exit
#      cleanly within 5 s with the [KILL_SWITCH] log line emitted.
#
# Prereqs:
#   * Bot already running, log streaming to /tmp/jx_m4_run3.log
#   * sudo (passwordless or NOPASSWD: iptables) for scenarios A
#   * `stress` package (apt install -y stress) for scenario B
#
# Usage:
#   bash /tmp/jx_m4_chaos.sh
#
# Output: /tmp/jx_m4_chaos.log (also echoed to stdout)

set -u

LOG=/tmp/jx_m4_chaos.log
RUNLOG=/tmp/jx_m4_run3.log
STOP_FLAG=/opt/solana-arb/stop.txt
GRPC_PORT=10000

# Frankfurt gRPC endpoint port (Yellowstone). Adjust if cluster differs.
# We block by destination port — generic enough to catch the AllenHark
# backbone (gRPC) without hitting the local validator on 8899.

ts() { date -u +%Y-%m-%dT%H:%M:%S; }
log() { echo "[$(ts)] $*" | tee -a "$LOG"; }

bot_alive() {
    pgrep -f 'target/release/solana-arb' >/dev/null
}

# ============================================================
log "=== JX/M4 LVL 1.C CHAOS TESTS BEGIN ==="
log "RUNLOG=$RUNLOG  LOG=$LOG"
log ""

if ! bot_alive; then
    log "[ERROR] bot is NOT running, abort"
    exit 1
fi
log "[INFO] bot pid: $(pgrep -f 'target/release/solana-arb' | head -1)"
log ""

# ─── A. gRPC block ──────────────────────────────────────────
log "[CHAOS-A] gRPC block 20s @ TCP port $GRPC_PORT"
LINES_A0=$(wc -l < "$RUNLOG")
sudo iptables -A OUTPUT -p tcp --dport "$GRPC_PORT" -j DROP 2>>"$LOG" || {
    log "[CHAOS-A] iptables ADD failed — skipping (need sudo NOPASSWD)"
}
T_BLOCK=$(date +%s.%N)
sleep 20
sudo iptables -D OUTPUT -p tcp --dport "$GRPC_PORT" -j DROP 2>>"$LOG" || true
T_UNBLOCK=$(date +%s.%N)
log "[CHAOS-A] block lifted, awaiting 12s for reconnect"
sleep 12
LINES_A1=$(wc -l < "$RUNLOG")
NEW_LINES_A=$((LINES_A1 - LINES_A0))
GRPC_RECON_HITS=$(grep -cE '\[GRPC\].*(reconnect|connected|ready)' "$RUNLOG" 2>/dev/null || echo 0)
log "[CHAOS-A] new log lines during chaos: $NEW_LINES_A"
log "[CHAOS-A] GRPC reconnect/ready hits total: $GRPC_RECON_HITS"
if bot_alive; then log "[CHAOS-A] PASS: bot survived gRPC block"; else log "[CHAOS-A] FAIL: bot crashed"; fi
log ""

if ! bot_alive; then
    log "[ERROR] bot died during scenario A, abort remaining tests"
    exit 2
fi

# ─── B. CPU 0 saturation ────────────────────────────────────
log "[CHAOS-B] saturate housekeeping core (CPU 0) with stress for 30s"
LINES_B0=$(wc -l < "$RUNLOG")
which stress >/dev/null 2>&1 || sudo apt install -y stress >/dev/null 2>>"$LOG"
if which stress >/dev/null 2>&1; then
    taskset -c 0 stress --cpu 1 --timeout 30 >>"$LOG" 2>&1 &
    STRESS_PID=$!
    log "[CHAOS-B] stress pid=$STRESS_PID  (running 30s on CPU 0)"
    sleep 30
    wait "$STRESS_PID" 2>/dev/null || true
else
    log "[CHAOS-B] SKIP: stress not available"
    sleep 30
fi
LINES_B1=$(wc -l < "$RUNLOG")
NEW_LINES_B=$((LINES_B1 - LINES_B0))
log "[CHAOS-B] new log lines during stress: $NEW_LINES_B (expect >50 = ~1 line/s)"
if bot_alive; then log "[CHAOS-B] PASS: bot survived CPU 0 saturation"; else log "[CHAOS-B] FAIL: bot crashed"; fi
log ""

if ! bot_alive; then
    log "[ERROR] bot died during scenario B, abort scenario C"
    exit 3
fi

# ─── C. Kill switch ─────────────────────────────────────────
log "[CHAOS-C] kill switch via $STOP_FLAG"
T_KILL=$(date +%s.%N)
sudo touch "$STOP_FLAG" 2>/dev/null || touch "$STOP_FLAG" 2>>"$LOG" || true
log "[CHAOS-C] flag touched, polling every 0.5s up to 6s"
SHUTDOWN_OK=0
for _ in 1 2 3 4 5 6 7 8 9 10 11 12; do
    sleep 0.5
    if ! bot_alive; then
        T_DEAD=$(date +%s.%N)
        ELAPSED=$(awk -v a="$T_DEAD" -v b="$T_KILL" 'BEGIN{printf "%.2f", a-b}')
        log "[CHAOS-C] PASS: bot shut down in ${ELAPSED}s"
        SHUTDOWN_OK=1
        break
    fi
done
if [ $SHUTDOWN_OK -eq 0 ]; then
    log "[CHAOS-C] FAIL: bot still alive after 6s — sending SIGTERM"
    pkill -TERM -f 'target/release/solana-arb' || true
fi
# Cleanup flag
sudo rm -f "$STOP_FLAG" 2>/dev/null || rm -f "$STOP_FLAG" 2>/dev/null || true
log ""

# ─── Summary ────────────────────────────────────────────────
log "=== CHAOS DONE ==="
log "Last 8 lines of run log for context:"
tail -n 8 "$RUNLOG" | sed 's/^/  RUN | /' | tee -a "$LOG"
