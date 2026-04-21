#!/bin/bash
# Launch cargo build in fully detached mode
# Script to be run on Frankfurt RT instance

set -e

export PATH=$HOME/.cargo/bin:$PATH
cd /opt/solana-arb

# Kill any lingering cargo processes
pkill -9 -f "cargo build" 2>/dev/null || true
sleep 2

# Verify rust is available
which cargo || { echo "ERROR: cargo not in PATH"; exit 1; }
rustc --version

# Clean old target dir from Windows artifacts (if any)
if [ -d "target" ]; then
  echo "Target dir exists, checking for Windows artifacts..."
  # Don't rm -rf, let cargo handle it
fi

# Clear old build log
rm -f build.log

# Launch build with setsid + nohup + disown for full detachment
echo "Starting cargo build at $(date)..."
setsid nohup bash -c "
export PATH=\$HOME/.cargo/bin:\$PATH
cd /opt/solana-arb
cargo build --release --workspace 2>&1
echo \"BUILD_DONE_EXIT_CODE=\$?\" >> build.log
date >> build.log
" > build.log 2>&1 < /dev/null &

BUILD_PID=$!
disown $BUILD_PID 2>/dev/null || true

sleep 3

# Verify process is running
if ps -p $BUILD_PID > /dev/null 2>&1; then
  echo "✅ Build started with PID $BUILD_PID"
  echo "$BUILD_PID" > /opt/solana-arb/build.pid
else
  # Check if child process is running
  CHILD_PID=$(pgrep -f "cargo build --release" | head -1)
  if [ -n "$CHILD_PID" ]; then
    echo "✅ Build running with child PID $CHILD_PID"
    echo "$CHILD_PID" > /opt/solana-arb/build.pid
  else
    echo "❌ Build failed to start"
    tail build.log
    exit 1
  fi
fi

echo ""
echo "=== Initial build log ==="
sleep 5
tail -20 build.log
