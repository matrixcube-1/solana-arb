#!/bin/bash
# Check build status on Frankfurt RT
export PATH=$HOME/.cargo/bin:$PATH
cd /opt/solana-arb

echo "=== BUILD PROCESSES ==="
ps aux | grep -E 'cargo|rustc' | grep -v grep | wc -l
echo "active cargo/rustc processes"

echo ""
echo "=== BUILD LOG (last 40 lines) ==="
tail -40 build.log 2>/dev/null || echo "No build.log"

echo ""
echo "=== TARGET SIZE ==="
du -sh target 2>/dev/null || echo "No target dir"

echo ""
echo "=== RLIB FILES ==="
find target -name '*.rlib' 2>/dev/null | wc -l
echo "rlib files"

echo ""
echo "=== BINARIES ==="
ls -lh target/release/ 2>/dev/null | head -20 || echo "No release dir"

echo ""
echo "=== BUILD START TIME ==="
stat -c '%y' build.log 2>/dev/null || echo "No log file"

echo ""
echo "=== CURRENT TIME ==="
date
