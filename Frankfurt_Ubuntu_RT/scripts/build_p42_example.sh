#!/bin/bash
# P4.2 — Build the Kamino flash loan localnet test example.
# Runs in /opt/solana-arb with the solana feature enabled.
set -e
cd /opt/solana-arb
source "$HOME/.cargo/env"
echo "=== cargo build --release --example p42_flash_test --features solana -p arb-executor ==="
date
cargo build --release --example p42_flash_test --features solana -p arb-executor 2>&1
echo "=== build done ==="
date
ls -la /opt/solana-arb/target/release/examples/ 2>&1 | head -20
