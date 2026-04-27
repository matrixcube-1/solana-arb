#!/usr/bin/env bash
# JX/M5 PROD 2026-04-27 PHASE G' — Soak 6h monitor.
# Samples bot health every 10 min for 6 h (36 samples), writes a CSV row
# per sample so the operator can plot RSS, CPU, drift after the fact.
#
# Required environment: BOT_PID (path to the .pid of the running solana-arb).
# Output: /tmp/soak_6h_gprime_metrics.csv
#         /tmp/soak_6h_gprime_monitor.log

set -u

BOT_PID_FILE="/tmp/soak_6h_gprime.pid"
LOG_FILE="/tmp/soak_6h_gprime.log"
CSV_FILE="/tmp/soak_6h_gprime_metrics.csv"
MON_LOG="/tmp/soak_6h_gprime_monitor.log"

if [ ! -f "$BOT_PID_FILE" ]; then
    echo "FATAL: $BOT_PID_FILE not found. Bot is not running?" >&2
    exit 1
fi

BOT_PID=$(cat "$BOT_PID_FILE")
echo "[monitor] starting; bot pid=$BOT_PID; csv=$CSV_FILE" >> "$MON_LOG"

# Header (only if the file is empty / new).
if [ ! -s "$CSV_FILE" ]; then
    echo "ts,etime,pcpu,pmem_pct,rss_kb,load1m,partial_count,dry_count" > "$CSV_FILE"
fi

# 36 samples × 600 s = 21 600 s = 6 h.
for i in $(seq 1 36); do
    sleep 600

    if ! ps -p "$BOT_PID" > /dev/null 2>&1; then
        ts=$(date -Iseconds)
        echo "$ts,DEAD,,,,,," >> "$CSV_FILE"
        echo "[monitor] bot pid=$BOT_PID is dead at sample $i; stopping" >> "$MON_LOG"
        break
    fi

    ts=$(date -Iseconds)
    etime=$(ps -p "$BOT_PID" -o etime= | tr -d ' ')
    pcpu=$(ps -p "$BOT_PID" -o pcpu= | tr -d ' ')
    pmem=$(ps -p "$BOT_PID" -o pmem= | tr -d ' ')
    rss=$(ps -p "$BOT_PID" -o rss= | tr -d ' ')
    load1m=$(uptime | awk -F'load average:' '{print $2}' | awk '{print $1}' | tr -d ',')
    partial=$(grep -c 'partial PoolInfo' "$LOG_FILE" 2>/dev/null || echo 0)
    dry=$(grep -c '\[DRY\]' "$LOG_FILE" 2>/dev/null || echo 0)

    echo "$ts,$etime,$pcpu,$pmem,$rss,$load1m,$partial,$dry" >> "$CSV_FILE"
    echo "[monitor] sample $i/36 written" >> "$MON_LOG"
done

echo "[monitor] complete at $(date -Iseconds)" >> "$MON_LOG"
