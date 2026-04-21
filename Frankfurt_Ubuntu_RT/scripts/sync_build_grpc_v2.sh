#!/bin/bash
exec > /tmp/grpc_build.log 2>&1
set +e
export PATH=$HOME/.cargo/bin:$PATH
sudo rsync -a \
  --exclude=target/ --exclude='build*.log' --exclude='test*.log' --exclude='.git/' \
  /tmp/solana-arb-sync/ /opt/solana-arb/
sudo chown -R ubuntu:ubuntu /opt/solana-arb
cd /opt/solana-arb

echo "=== BUILD release $(date -u +%T) ==="
cargo build --release -p solana-arb 2>&1 | tail -40
BUILD_EXIT=${PIPESTATUS[0]}
echo "BUILD_EXIT=$BUILD_EXIT"
if [ "$BUILD_EXIT" != "0" ]; then exit 1; fi

echo "=== BINARY ==="
ls -la target/release/solana-arb

cp -f /opt/solana-arb/config_frankfurt.toml /opt/solana-arb/config.toml

echo "=== SMOKE TEST 10s ==="
timeout 10 ./target/release/solana-arb 2>&1 | head -120
echo "=== SMOKE TEST end ==="
