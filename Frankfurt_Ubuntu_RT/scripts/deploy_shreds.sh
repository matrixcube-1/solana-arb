#!/bin/bash
exec > /tmp/shreds_deploy.log 2>&1
set +e
export PATH=$HOME/.cargo/bin:$PATH

echo "=== SYSCTL: raise net.core.rmem_max to 32 MB (so our 16 MB SO_RCVBUF sticks) ==="
sudo sysctl -w net.core.rmem_max=33554432
sudo sysctl -w net.core.wmem_max=33554432
sudo sysctl -w net.core.netdev_max_backlog=10000
# Persist
sudo tee /etc/sysctl.d/99-shredstream.conf >/dev/null <<EOF
net.core.rmem_max = 33554432
net.core.wmem_max = 33554432
net.core.netdev_max_backlog = 10000
EOF
sudo sysctl --system 2>&1 | grep -E 'rmem_max|wmem_max|netdev_max_backlog' | head -5

echo "=== SYNC source ==="
sudo rsync -a \
  --exclude=target/ --exclude='build*.log' --exclude='test*.log' --exclude='.git/' \
  /tmp/solana-arb-sync/ /opt/solana-arb/
sudo chown -R ubuntu:ubuntu /opt/solana-arb
cd /opt/solana-arb

echo "=== BUILD release ==="
cargo build --release -p solana-arb 2>&1 | tail -15
BUILD_EXIT=${PIPESTATUS[0]}
echo "BUILD_EXIT=$BUILD_EXIT"
[ "$BUILD_EXIT" != "0" ] && exit 1

cp -f /opt/solana-arb/config_frankfurt.toml /opt/solana-arb/config.toml

echo "=== SMOKE TEST 12s (shredstream + grpc retries) ==="
timeout 12 ./target/release/solana-arb 2>&1 | grep -E "INFO|ERROR|WARN|SHRED|GRPC|shred" | head -60

echo "=== Post-smoke: kernel UDP stats on :8001 ==="
cat /proc/net/udp | awk 'NR==1 || $2 ~ /:1F41$/'

echo "=== DONE ==="
