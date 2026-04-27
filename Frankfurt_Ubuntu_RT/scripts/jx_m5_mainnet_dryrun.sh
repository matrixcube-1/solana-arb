#!/usr/bin/env bash
# JX/M5 PROD 2026-04-27 — Lance le bot MAINNET DRY-RUN avec config_frankfurt.toml.
# Usage: bash jx_m5_mainnet_dryrun.sh
# Safety: config has dry_run = true. NO TX is submitted on-chain.
set -u
cd /opt/solana-arb
pkill -9 -f 'target/release/solana-arb' 2>/dev/null || true
sleep 1
rm -f /tmp/mainnet_dryrun.log
setsid nohup ./target/release/solana-arb /opt/solana-arb/config_frankfurt.toml \
  > /tmp/mainnet_dryrun.log 2>&1 < /dev/null &
PID=$!
disown -h $PID 2>/dev/null || true
echo "MAINNET_DRYRUN_PID=$PID"
echo "tail with: tail -f /tmp/mainnet_dryrun.log"
