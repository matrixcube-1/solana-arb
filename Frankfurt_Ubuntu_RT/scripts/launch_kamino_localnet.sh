#!/bin/bash
# P4.2 Bloc B — Launch isolated solana-test-validator with Kamino main market cloned.
# All data isolated in /tmp/kamino_localnet/. Does not touch /opt/solana-arb or prod.
set -e
export PATH="$HOME/.local/share/solana/install/active_release/bin:$PATH"

LEDGER=/tmp/kamino_localnet/ledger
LOG=/tmp/kamino_localnet/validator.log
PIDFILE=/tmp/kamino_localnet/validator.pid
mkdir -p "$LEDGER"
# Safety: if a validator is already running, do NOT start another one.
if [ -f "$PIDFILE" ] && kill -0 "$(cat "$PIDFILE")" 2>/dev/null; then
  echo "Validator already running pid=$(cat $PIDFILE)"
  exit 0
fi

# Kamino main market + wSOL reserve accounts (verified via getProgramAccounts)
KLEND=KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD
MARKET=7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF
RESERVE=d4A2prbA2whesmvHaL88BH6Ewn5N4bTSU2Ze8P6Bc4Q
SUPPLY=GafNuUXj9rxGLn4y79dPu6MHSuPWeJR6UtTWuexpGh3U
FEE=3JNof8s453bwG5UqiXBLJc77NRQXezYYEBbk3fqnoKph
WSOL=So11111111111111111111111111111111111111112

echo "=== Launching solana-test-validator ==="
date
cd /tmp/kamino_localnet

# --clone-upgradeable-program for the program (clones programdata + executable data)
# --clone for regular accounts
# --url = upstream RPC to fetch from
# --reset to start fresh
# --bind-address 127.0.0.1 + --rpc-port 8899 (default, explicit)
# --quiet to reduce log noise
setsid nohup solana-test-validator \
  --ledger "$LEDGER" \
  --url https://api.mainnet-beta.solana.com \
  --clone-upgradeable-program "$KLEND" \
  --clone "$MARKET" \
  --clone "$RESERVE" \
  --clone "$SUPPLY" \
  --clone "$FEE" \
  --clone "$WSOL" \
  --bind-address 127.0.0.1 \
  --rpc-port 8899 \
  --reset \
  --log > "$LOG" 2>&1 &
echo $! > "$PIDFILE"
sleep 2
echo "validator pid=$(cat $PIDFILE)"
echo "log=$LOG"
echo "ledger=$LEDGER"
ls -la "$LEDGER" 2>/dev/null | head -5
echo "--- first log lines ---"
head -20 "$LOG" 2>/dev/null || true
echo "=== Started. Poll via: tail -f $LOG ==="
