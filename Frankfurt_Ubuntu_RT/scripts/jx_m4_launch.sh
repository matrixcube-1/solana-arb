#!/bin/bash
# JX/M4 — relance bot avec gRPC AllenHark corrigé (185.191.118.175:10001)
# Sortie : LAUNCHED=HH:MM:SS si OK, ERROR=... sinon.
set -e

# 1. Kill anciennes instances
pkill -f 'solana-arb config' 2>/dev/null || true
sleep 1

# 2. Confirme que le binary et le config existent
[ -x /opt/solana-arb/target/release/solana-arb ] || { echo "ERROR=binary_missing"; exit 1; }
[ -f /opt/solana-arb/config_localnet.toml ]      || { echo "ERROR=config_missing"; exit 1; }

# 3. Confirme que le config pointe sur le bon endpoint
GRPC=$(grep -E '^endpoint' /opt/solana-arb/config_localnet.toml | head -1 | awk -F'"' '{print $2}')
echo "CONFIG_GRPC=$GRPC"
[ "$GRPC" = "http://185.191.118.175:10001" ] || { echo "WARN=wrong_endpoint:$GRPC"; }

# 4. Reset log
rm -f /tmp/jx_m4_run.log

# 5. Lance bot en background, timeout 600s (10 min)
cd /opt/solana-arb
nohup timeout 600 ./target/release/solana-arb config_localnet.toml > /tmp/jx_m4_run.log 2>&1 < /dev/null &
BOT_PID=$!
disown

# 6. Vérifie qu'il tourne après 2s (sinon il a crashé immédiatement)
sleep 2
if kill -0 "$BOT_PID" 2>/dev/null; then
    echo "LAUNCHED=$(date +%H:%M:%S) PID=$BOT_PID"
    echo "FIRST_LOG_LINES:"
    head -5 /tmp/jx_m4_run.log
else
    echo "ERROR=bot_died_within_2s"
    tail -20 /tmp/jx_m4_run.log
    exit 1
fi
