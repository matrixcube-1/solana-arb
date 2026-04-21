#!/bin/bash
# P0.5 — Keep-alive test: run bot for 10 min, verify 0 reconnect, 0 error.
export PATH=$HOME/.cargo/bin:$PATH
cd /opt/solana-arb
LOG=/tmp/bot_keepalive_10min.log
date > "$LOG"
echo "=== Keep-alive 10 min start ===" >> "$LOG"
setsid bash -c "RUST_LOG=info timeout 600 ./target/release/solana-arb >> $LOG 2>&1 ; echo BOT_EXIT=\$? >> $LOG ; date >> $LOG" < /dev/null > /dev/null 2>&1 &
disown
sleep 2
echo "Bot PIDs:"
pgrep -af solana-arb | head -3
echo ""
echo "Log:"
ls -la "$LOG"
