#!/usr/bin/env bash
# JX/M5 PROD PHASE G — 24h soak in dry_run=true on Frankfurt RT.
#
# Launches the bot detached, with a long-lived log + a sampling monitor that
# captures key counters every 10 minutes into a CSV. Designed to survive SSH
# session loss and produce a post-mortem-friendly artefact set.
#
# Usage:  bash jx_m5_soak_24h.sh
# Reads:  /opt/solana-arb/config_frankfurt.toml  (must have dry_run = true)
# Writes: /tmp/soak_24h.log                       — full bot stdout/stderr
#         /tmp/soak_24h_metrics.csv               — sampled counters
#         /tmp/soak_24h.pid                       — bot PID for kill
#         /tmp/soak_24h_monitor.pid               — monitor PID for kill
#         /tmp/soak_24h_started_at                — epoch seconds at start

set -u

cd /opt/solana-arb

CONFIG=/opt/solana-arb/config_frankfurt.toml
LOG=/tmp/soak_24h.log
CSV=/tmp/soak_24h_metrics.csv
PID_FILE=/tmp/soak_24h.pid
MON_PID_FILE=/tmp/soak_24h_monitor.pid
START_FILE=/tmp/soak_24h_started_at

# ── Safety: enforce dry_run=true in the config ────────────────
if ! grep -qE '^dry_run\s*=\s*true' "$CONFIG"; then
    echo "REFUSING TO START: $CONFIG must have dry_run = true for soak."
    grep -E '^dry_run' "$CONFIG" || echo "(dry_run line not found)"
    exit 1
fi

# ── Clean previous soak (if any) ──────────────────────────────
if [ -f "$PID_FILE" ]; then
    OLD=$(cat "$PID_FILE")
    if kill -0 "$OLD" 2>/dev/null; then
        echo "Killing previous soak bot PID=$OLD"
        kill -9 "$OLD" 2>/dev/null || true
    fi
fi
if [ -f "$MON_PID_FILE" ]; then
    OLD=$(cat "$MON_PID_FILE")
    if kill -0 "$OLD" 2>/dev/null; then
        echo "Killing previous monitor PID=$OLD"
        kill -9 "$OLD" 2>/dev/null || true
    fi
fi
pkill -9 -f 'target/release/solana-arb' 2>/dev/null || true
sleep 1

# ── Start the bot ─────────────────────────────────────────────
rm -f "$LOG" "$CSV"
echo "ts,pid_alive,rss_kb,etime,grpc_parsed,brain_optimal,gate_nogo,dry_logs,real_tx_compiled,partial_poolinfo" > "$CSV"

date +%s > "$START_FILE"

setsid nohup ./target/release/solana-arb "$CONFIG" \
    > "$LOG" 2>&1 < /dev/null &
BOT_PID=$!
disown -h "$BOT_PID" 2>/dev/null || true
echo "$BOT_PID" > "$PID_FILE"

# ── Start monitor (samples every 10 minutes for 24 h + a bit) ─
# 144 ten-minute samples = 24 h ; we run 150 to overlap an extra 60 min.
setsid nohup bash -c '
LOG=/tmp/soak_24h.log
CSV=/tmp/soak_24h_metrics.csv
PID_FILE=/tmp/soak_24h.pid
for i in $(seq 1 150); do
    sleep 600
    BOT_PID=$(cat "$PID_FILE" 2>/dev/null || echo 0)
    TS=$(date +%s)
    if kill -0 "$BOT_PID" 2>/dev/null; then
        ALIVE=1
        RSS=$(ps -p "$BOT_PID" -o rss= 2>/dev/null | tr -d " ")
        ETIME=$(ps -p "$BOT_PID" -o etime= 2>/dev/null | tr -d " ")
    else
        ALIVE=0; RSS=0; ETIME=DEAD
    fi
    GRPC=$(grep -cE "\[GRPC\] Parsed" "$LOG" 2>/dev/null || echo 0)
    BRAIN=$(grep -cE "MILP status=optimal" "$LOG" 2>/dev/null || echo 0)
    NOGO=$(grep -cE "\[GATE\] NOGO" "$LOG" 2>/dev/null || echo 0)
    DRY=$(grep -cE "\[DRY\] L=" "$LOG" 2>/dev/null || echo 0)
    RTC=$(grep -cE "real TX compiled" "$LOG" 2>/dev/null || echo 0)
    PARTIAL=$(grep -cE "partial PoolInfo" "$LOG" 2>/dev/null || echo 0)
    echo "$TS,$ALIVE,$RSS,$ETIME,$GRPC,$BRAIN,$NOGO,$DRY,$RTC,$PARTIAL" >> "$CSV"
    if [ "$ALIVE" = "0" ]; then
        echo "Bot died at sample $i — exiting monitor" >> "$CSV"
        break
    fi
done
' < /dev/null > /dev/null 2>&1 &
MON_PID=$!
disown -h "$MON_PID" 2>/dev/null || true
echo "$MON_PID" > "$MON_PID_FILE"

echo "SOAK_STARTED_AT=$(cat "$START_FILE")"
echo "BOT_PID=$BOT_PID  (saved to $PID_FILE)"
echo "MONITOR_PID=$MON_PID  (saved to $MON_PID_FILE)"
echo "Log:    $LOG"
echo "CSV:    $CSV (one row every 10 min, ~144 rows over 24 h)"
echo ""
echo "Quick checks:"
echo "  tail -f $LOG"
echo "  cat $CSV"
echo "  ps -p \$(cat $PID_FILE) -o stat,etime,rss"
echo ""
echo "Stop the soak:"
echo "  kill -9 \$(cat $PID_FILE) \$(cat $MON_PID_FILE) 2>/dev/null"
