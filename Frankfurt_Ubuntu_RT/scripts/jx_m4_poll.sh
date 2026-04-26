#!/bin/bash
# JX/M4 polling — snapshot bot state pour reporting 60s
LOG=/tmp/jx_m4_run.log

if pgrep -f 'solana-arb config' >/dev/null 2>&1; then
    BOT_STATE="RUNNING (pid=$(pgrep -f 'solana-arb config' | head -1))"
else
    BOT_STATE="STOPPED"
fi

LOG_LINES=$(wc -l < "$LOG" 2>/dev/null || echo 0)
LOG_BYTES=$(stat -c %s "$LOG" 2>/dev/null || echo 0)

GRPC_CONNECTED=$(grep -c '\[GRPC\] Connected' "$LOG" 2>/dev/null || echo 0)
GRPC_SUBSCRIBED=$(grep -c 'Subscribed to' "$LOG" 2>/dev/null || echo 0)
STREAM_BROKEN=$(grep -c 'Stream broken' "$LOG" 2>/dev/null || echo 0)
RECONNECTS=$(grep -c 'Reconnecting' "$LOG" 2>/dev/null || echo 0)
POOL_UPDATES=$(grep -cE 'pool.update|PoolUpdate|update received' "$LOG" 2>/dev/null || echo 0)
DRY_SIGNED=$(grep -c '\[JX/M2c-DRY\]' "$LOG" 2>/dev/null || echo 0)
PANICS=$(grep -ciE 'panic|FATAL|thread.*panicked' "$LOG" 2>/dev/null || echo 0)
ALT_CREATED=$(grep -c '\[JX/M3\].*ensure_alt_or_create' "$LOG" 2>/dev/null || echo 0)

LAST_GRPC=$(grep -E '\[GRPC\]' "$LOG" 2>/dev/null | tail -1 | sed 's/^[^A-Z]*//' | cut -c1-100)
LAST_ERR=$(grep -E 'ERROR' "$LOG" 2>/dev/null | tail -1 | sed 's/^[^A-Z]*//' | cut -c1-150)

echo "=========================================="
echo "T=$(date +%H:%M:%S) | BOT=$BOT_STATE"
echo "LOG: $LOG_LINES lines / $LOG_BYTES bytes"
echo "------ GRPC ------"
echo "  connected:    $GRPC_CONNECTED"
echo "  subscribed:   $GRPC_SUBSCRIBED"
echo "  stream_broken:$STREAM_BROKEN"
echo "  reconnects:   $RECONNECTS"
echo "------ HOT LOOP ------"
echo "  pool_updates: $POOL_UPDATES"
echo "  dry_signed:   $DRY_SIGNED"
echo "  alt_created:  $ALT_CREATED"
echo "  panics:       $PANICS"
echo "------ LAST ------"
echo "  grpc: $LAST_GRPC"
echo "  err:  $LAST_ERR"
echo "=========================================="
