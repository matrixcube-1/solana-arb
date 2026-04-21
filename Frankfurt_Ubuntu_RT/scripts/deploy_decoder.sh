#!/bin/bash
exec > /tmp/decoder_deploy.log 2>&1
set +e
export PATH=$HOME/.cargo/bin:$PATH

sudo rsync -a \
  --exclude=target/ --exclude='build*.log' --exclude='test*.log' --exclude='.git/' \
  /tmp/solana-arb-sync/ /opt/solana-arb/
sudo chown -R ubuntu:ubuntu /opt/solana-arb
cd /opt/solana-arb

echo "=== UNIT TESTS arb-network shred_decoder + arb-config ==="
cargo test --release -p arb-network shred_decoder 2>&1 | tail -20
cargo test --release -p arb-config 2>&1 | tail -20

echo "=== BUILD release ==="
cargo build --release -p solana-arb 2>&1 | tail -10
BUILD_EXIT=${PIPESTATUS[0]}
echo "BUILD_EXIT=$BUILD_EXIT"
[ "$BUILD_EXIT" != "0" ] && exit 1

cp -f /opt/solana-arb/config_frankfurt.toml /opt/solana-arb/config.toml

echo "=== LIVE SMOKE 15s (shredstream + decoder) ==="
timeout 15 ./target/release/solana-arb 2>&1 | grep -E "SHRED|SHRED-DEC|INFO|ERROR|WARN" | head -80
echo "=== done ==="
