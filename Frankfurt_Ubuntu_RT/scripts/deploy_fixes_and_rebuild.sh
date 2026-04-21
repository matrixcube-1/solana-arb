#!/bin/bash
# Deploy shred_decoder + arb-solver (P3.7) + slipstream (P3.5) fixes
# and rebuild the release binary + run unit tests for the 3 touched crates.
set -e
export PATH=$HOME/.cargo/bin:$PATH
cd /opt/solana-arb

LOG=/tmp/rebuild_p37_p35.log
date > "$LOG"

echo "=== Deploy source files ===" | tee -a "$LOG"
cp /tmp/shred_decoder.rs   crates/arb-network/src/shred_decoder.rs
cp /tmp/slipstream.rs      crates/arb-network/src/slipstream.rs
cp /tmp/lib.rs             crates/arb-solver/src/lib.rs
md5sum crates/arb-network/src/shred_decoder.rs crates/arb-network/src/slipstream.rs crates/arb-solver/src/lib.rs | tee -a "$LOG"

echo "" | tee -a "$LOG"
echo "=== Unit tests: arb-network (shred_decoder + slipstream) ===" | tee -a "$LOG"
cargo test --release -p arb-network shred_decoder 2>&1 | tail -20 | tee -a "$LOG"
cargo test --release -p arb-network slipstream 2>&1 | tail -25 | tee -a "$LOG"

echo "" | tee -a "$LOG"
echo "=== Unit tests: arb-solver (P3.7) ===" | tee -a "$LOG"
cargo test --release -p arb-solver 2>&1 | tail -25 | tee -a "$LOG"

echo "" | tee -a "$LOG"
echo "=== Release build solana-arb ===" | tee -a "$LOG"
cargo build --release -p solana-arb 2>&1 | tail -10 | tee -a "$LOG"
BUILD_EXIT=${PIPESTATUS[0]}
echo "BUILD_EXIT=$BUILD_EXIT" | tee -a "$LOG"

date | tee -a "$LOG"
