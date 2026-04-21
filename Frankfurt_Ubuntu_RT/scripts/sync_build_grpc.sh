#!/bin/bash
set +e
export PATH=$HOME/.cargo/bin:$PATH
sudo rsync -a \
  --exclude=target/ --exclude='build*.log' --exclude='test*.log' --exclude='.git/' \
  /tmp/solana-arb-sync/ /opt/solana-arb/
sudo chown -R ubuntu:ubuntu /opt/solana-arb
cd /opt/solana-arb

echo "=== BUILD (features grpc+quic) $(date -u +%T) ==="
cargo build --release -p solana-arb 2>&1 | tail -30
BUILD_EXIT=${PIPESTATUS[0]}
echo "BUILD_EXIT=$BUILD_EXIT"
if [ $BUILD_EXIT -ne 0 ]; then exit 1; fi

echo "=== LS release binary ==="
ls -la target/release/solana-arb
file target/release/solana-arb | head -1

echo "=== SMOKE TEST: 8s dry-run using config_frankfurt.toml ==="
# Copy config into place. main.rs expects config.toml.
cp -f /opt/solana-arb/config_frankfurt.toml /opt/solana-arb/config.toml
# Run 8 seconds, capture logs.
timeout 8 ./target/release/solana-arb 2>&1 | head -80
echo "=== smoke test end ==="
