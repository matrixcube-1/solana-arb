#!/bin/bash
# Guardian: dès la fin du driver TPE, swap le binaire replay vers le build
# target_next (fixes audit) AVANT que le watcher ne lance le trio.
LOG=~/optuna/guardian.log
NEW=/home/ubuntu/target_next/release/replay
DST=/home/ubuntu/solana-arb/target/release/replay
echo "[guardian] armed $(date -u +%H:%M:%S)" >> $LOG
while pgrep -f "optuna_arb.py run" > /dev/null; do sleep 3; done
echo "[guardian] TPE ended $(date -u +%H:%M:%S)" >> $LOG
if [ -x "$NEW" ]; then
  cp "$NEW" "$DST.new" && mv -f "$DST.new" "$DST" \
    && echo "[guardian] swapped replay -> target_next $(date -u +%H:%M:%S)" >> $LOG \
    || echo "[guardian] SWAP FAILED" >> $LOG
else
  echo "[guardian] ERROR: $NEW missing/broken — old binary kept" >> $LOG
fi
