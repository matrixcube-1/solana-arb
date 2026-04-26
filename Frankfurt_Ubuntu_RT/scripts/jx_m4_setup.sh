#!/bin/bash
# JX/M4 setup: keypair + airdrop + config_localnet.toml
set -e
SOL=/home/ubuntu/.local/share/solana/install/active_release/bin
RPC=http://127.0.0.1:8899
KEYPAIR=/opt/solana-arb/keypair.json
CFG_SRC=/opt/solana-arb/config_frankfurt.toml
CFG_DST=/opt/solana-arb/config_localnet.toml

echo "=== KEYGEN ==="
if [ ! -f "$KEYPAIR" ]; then
  $SOL/solana-keygen new --no-bip39-passphrase --silent -o "$KEYPAIR" --force
else
  echo "keypair exists, reusing"
fi
PUBKEY=$($SOL/solana-keygen pubkey "$KEYPAIR")
echo "PUBKEY=$PUBKEY"

echo "=== AIRDROP ==="
$SOL/solana airdrop 100 "$PUBKEY" -u "$RPC" || true
sleep 2
$SOL/solana airdrop 100 "$PUBKEY" -u "$RPC" || true
echo "=== BALANCE ==="
$SOL/solana balance "$PUBKEY" -u "$RPC"

echo "=== CONFIG_LOCALNET ==="
cp "$CFG_SRC" "$CFG_DST"
# Override RPC -> localnet
sed -i 's|^rpc_url = .*|rpc_url = "http://127.0.0.1:8899"|' "$CFG_DST"
sed -i 's|^rpc_ws_url = .*|rpc_ws_url = "ws://127.0.0.1:8900"|' "$CFG_DST"
# Override keypair path
sed -i "s|^keypair_path = .*|keypair_path = \"$KEYPAIR\"|" "$CFG_DST"
# Yellowstone -> AllenHark Geyser endpoint (compat protocol)
sed -i 's|^endpoint = "http://your-frankfurt-yellowstone:10000"|endpoint = "http://84.32.223.12:10001"|' "$CFG_DST"
# Mark dry_run explicit (already true normally)
sed -i 's|^dry_run = .*|dry_run = true|' "$CFG_DST"

echo "--- diff vs frankfurt ---"
diff "$CFG_SRC" "$CFG_DST" || true
echo "--- key fields ---"
grep -E '^(rpc_url|rpc_ws_url|keypair_path|endpoint|dry_run|mode)' "$CFG_DST"
