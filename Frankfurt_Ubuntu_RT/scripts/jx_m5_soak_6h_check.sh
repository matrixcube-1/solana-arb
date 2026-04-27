#!/usr/bin/env bash
# JX/M5 PROD 2026-04-27 — Soak 6h G' final check.
# One-shot diagnostic: bot + monitor + machine + log + CSV + fixes validation.
set -u

BOT_PID_FILE="/tmp/soak_6h_gprime.pid"
MON_PID_FILE="/tmp/soak_6h_gprime_monitor.pid"
LOG="/tmp/soak_6h_gprime.log"
CSV="/tmp/soak_6h_gprime_metrics.csv"
MLOG="/tmp/soak_6h_gprime_monitor.log"

echo "=============================================="
echo "JX/M5 PROD — Soak 6h G' check @ $(date -Iseconds)"
echo "=============================================="

echo
echo "=== BOT STATUS ==="
if [ -f "$BOT_PID_FILE" ]; then
    BOT=$(cat "$BOT_PID_FILE")
    if ps -p "$BOT" > /dev/null 2>&1; then
        echo "STILL_RUNNING pid=$BOT"
        ps -p "$BOT" -o pid,stat,etime,pcpu,pmem,rss,vsz --no-headers
    else
        echo "BOT_EXITED pid was $BOT"
    fi
else
    echo "BOT_PID_FILE MISSING"
fi

echo
echo "=== MONITOR STATUS ==="
if [ -f "$MON_PID_FILE" ]; then
    MON=$(cat "$MON_PID_FILE")
    if ps -p "$MON" > /dev/null 2>&1; then
        echo "STILL_RUNNING pid=$MON"
        ps -p "$MON" -o pid,stat,etime,comm --no-headers
    else
        echo "MONITOR_DONE pid was $MON"
    fi
fi

echo
echo "=== MACHINE HEALTH ==="
uptime
free -m | head -2
df -h / | tail -1

echo
echo "=== FILES ==="
ls -lh "$LOG" "$CSV" "$MLOG" 2>/dev/null

echo
echo "=== CSV SAMPLES ==="
wc -l "$CSV"
echo "--- head ---"
head -3 "$CSV"
echo "--- tail ---"
tail -5 "$CSV"

echo
echo "=== BOT LOG — critical counters ==="
echo "panic:              $(grep -c 'panic' "$LOG" 2>/dev/null || echo 0)"
echo "fatal:              $(grep -c -i 'fatal' "$LOG" 2>/dev/null || echo 0)"
echo "ERROR:              $(grep -c 'ERROR' "$LOG" 2>/dev/null || echo 0)"
echo "[FL5] seed line:    $(grep -c 'FL5' "$LOG" 2>/dev/null || echo 0)"
echo "Router no provider: $(grep -c 'Router returned no provider' "$LOG" 2>/dev/null || echo 0)"
echo "partial PoolInfo:   $(grep -c 'partial PoolInfo' "$LOG" 2>/dev/null || echo 0)"
echo "[DRY] cycles:       $(grep -c '\[DRY\]' "$LOG" 2>/dev/null || echo 0)"
echo "real TX compiled:   $(grep -c 'real TX compiled' "$LOG" 2>/dev/null || echo 0)"
echo "STATUS ticks:       $(grep -c '^\[STATUS\]' "$LOG" 2>/dev/null || echo 0)"

echo
echo "=== LAST STATUS BLOCK ==="
grep -B 0 -A 8 '\[STATUS\]' "$LOG" | tail -20

echo
echo "=== LOG TAIL (last 15 lines) ==="
tail -15 "$LOG"

echo
echo "=== MONITOR LOG TAIL ==="
tail -10 "$MLOG"

echo
echo "=== DONE @ $(date -Iseconds) ==="
