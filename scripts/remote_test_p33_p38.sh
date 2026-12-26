#!/usr/bin/env bash
# Remote test runner for P3.3 ALT manager + P3.8 flashloan on Frankfurt.
# Uploaded via scp, executed with: ssh ... bash /tmp/remote_test_p33_p38.sh
set -e
source "$HOME/.cargo/env"
cd /opt/solana-arb
cargo test --locked -p arb-executor --features solana --lib alt_manager flashloan > /tmp/test_p33_p38.log 2>&1
echo "EXIT=$?" >> /tmp/test_p33_p38.log
tail -n 30 /tmp/test_p33_p38.log
