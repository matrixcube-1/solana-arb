#!/usr/bin/env bash
# JX/M5 PROD 2026-04-27 — Lance le bot devnet en arrière-plan détaché.
# Usage: bash jx_m5_devnet_launch.sh
set -u
cd /opt/solana-arb
pkill -9 -f 'target/release/solana-arb' 2>/dev/null || true
sleep 1
rm -f /tmp/devnet_run.log
setsid nohup ./target/release/solana-arb /opt/solana-arb/config_devnet.toml \
  > /tmp/devnet_run.log 2>&1 < /dev/null &
PID=$!
disown -h $PID 2>/dev/null || true
echo "DEVNET_PID=$PID"
echo "tail with: tail -f /tmp/devnet_run.log"
