#!/bin/bash
# Sync /tmp/solana-arb-sync → /opt/solana-arb, build + test workspace
set -e
export PATH=$HOME/.cargo/bin:$PATH

echo "=== SYNC START $(date) ==="
sudo rsync -a --delete \
  --exclude=target/ \
  --exclude=test.log \
  --exclude=build.log \
  --exclude='.git/' \
  /tmp/solana-arb-sync/ /opt/solana-arb/
sudo chown -R ubuntu:ubuntu /opt/solana-arb

echo "=== SYNC OK ==="

# Clean only arb-* crate artifacts to force rebuild without nuking deps
cd /opt/solana-arb
cargo clean -p arb-config -p arb-network -p arb-config -p arb-executor -p arb-graph -p arb-math -p arb-metrics -p arb-rt -p arb-solver -p arb-tropical -p arb-gate -p arb-dex-parsers -p solana-arb 2>/dev/null || true

echo "=== BUILD START $(date) ==="
pkill -9 -f 'cargo|rustc' 2>/dev/null || true
sleep 2

# Launch detached build so the SSH session returns quickly.
setsid nohup bash -c "
export PATH=\$HOME/.cargo/bin:\$PATH
cd /opt/solana-arb
echo BUILD_PHASE_1_DEFAULT: >> build_ah.log
cargo build --workspace 2>&1 | tee -a build_ah.log
echo BUILD_PHASE_1_EXIT=\$? >> build_ah.log
echo BUILD_PHASE_2_TESTS: >> build_ah.log
cargo test --workspace 2>&1 | tee -a build_ah.log
echo BUILD_PHASE_2_EXIT=\$? >> build_ah.log
echo BUILD_DONE $(date) >> build_ah.log
" > build_ah.log 2>&1 < /dev/null &
BUILD_PID=$!
disown $BUILD_PID 2>/dev/null || true

sleep 3
echo "=== BUILD PID: $BUILD_PID ==="
pgrep -af cargo | head -3
tail -5 build_ah.log 2>/dev/null || echo "(waiting)"
