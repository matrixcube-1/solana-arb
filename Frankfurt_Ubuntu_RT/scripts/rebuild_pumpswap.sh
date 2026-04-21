#!/bin/bash
# Rebuild only what's needed after PUMPSWAP_PROGRAM pubkey fix.
# Launches cargo in the background, redirects to /tmp/rebuild_pumpswap.log.
export PATH=$HOME/.cargo/bin:$PATH
cd /opt/solana-arb
LOG=/tmp/rebuild_pumpswap.log
date > "$LOG"
echo "=== Build start ===" >> "$LOG"
setsid bash -c "cargo build --release -p solana-arb >> $LOG 2>&1 ; echo BUILD_EXIT=\$? >> $LOG ; date >> $LOG" < /dev/null > /dev/null 2>&1 &
disown
sleep 2
echo "PIDs:"
pgrep -af cargo | head -5
echo ""
echo "Log file:"
ls -la "$LOG"
