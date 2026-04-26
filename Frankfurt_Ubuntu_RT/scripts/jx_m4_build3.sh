#!/usr/bin/env bash
# jx_m4_build3.sh — Rebuild + relaunch JX/M4 with arb-solver fix.
set -u
cd /opt/solana-arb
pkill -9 -f 'target/release/solana-arb' 2>/dev/null || true
sleep 1
echo "=== build start $(date -u +%H:%M:%S) ==="
source ~/.cargo/env 2>/dev/null || true
nohup cargo build --release --features solana > /tmp/jx_m4_build3.log 2>&1 &
BUILD_PID=$!
disown
echo "BUILD_PID=$BUILD_PID"
echo "tail with: tail -f /tmp/jx_m4_build3.log"
