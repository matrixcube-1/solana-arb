#!/bin/bash
# Run cargo tests on Frankfurt RT in background
set -e
export PATH=$HOME/.cargo/bin:$PATH
cd /opt/solana-arb

# Kill any old cargo
pkill -9 -f "cargo" 2>/dev/null || true
sleep 2

# Launch tests detached
echo "Starting tests at $(date)..."
setsid nohup bash -c "
export PATH=\$HOME/.cargo/bin:\$PATH
cd /opt/solana-arb
cargo test --workspace --release 2>&1
echo \"TESTS_DONE_EXIT_CODE=\$?\" >> test.log
date >> test.log
" > test.log 2>&1 < /dev/null &

TEST_PID=$!
disown $TEST_PID 2>/dev/null || true
sleep 3
echo "Test PID: $TEST_PID"
pgrep -af cargo | head -3
tail -5 test.log 2>/dev/null || echo "No output yet"
