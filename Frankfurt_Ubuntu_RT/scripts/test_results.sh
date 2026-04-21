#!/bin/bash
export PATH=$HOME/.cargo/bin:$PATH
cd /opt/solana-arb
cargo test --workspace 2>&1 > /tmp/test_run.log
echo "=== SUMMARY ==="
grep -E "^test result" /tmp/test_run.log
echo "=== TOTAL ==="
grep -E "^test result" /tmp/test_run.log | awk '{p+=$4; f+=$6} END {print "passed="p" failed="f}'
echo "=== FAILURES ==="
grep -E "^failures:$|^    [a-z0-9_:]+$" /tmp/test_run.log | head -40
echo "=== PANICS ==="
grep -E "panicked at|thread.*panicked" /tmp/test_run.log | head -10
