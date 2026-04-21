#!/bin/bash
# P4.1 — Generate dedicated devnet wallet + airdrop 0.1 SOL
set -e
export PATH="/home/ubuntu/.local/share/solana/install/active_release/bin:$PATH"

WALLET_DIR=/home/ubuntu/.config/solana
WALLET=$WALLET_DIR/arb-wallet-devnet.json
mkdir -p "$WALLET_DIR"

echo "=== P4.1: Devnet wallet bootstrap ==="
date

# 1) Generate fresh keypair (refuse to overwrite)
if [ -f "$WALLET" ]; then
  echo "[keep] $WALLET already exists (not overwriting)"
else
  echo "[new]  Generating keypair → $WALLET"
  solana-keygen new --no-passphrase --force --silent -o "$WALLET"
fi
chmod 600 "$WALLET"
ls -la "$WALLET"

PUBKEY=$(solana-keygen pubkey "$WALLET")
echo "PUBKEY=$PUBKEY"

# 2) Configure solana CLI for devnet (separate config file to not clobber default)
CONF=/home/ubuntu/.config/solana/cli/devnet.yml
mkdir -p "$(dirname "$CONF")"
cat > "$CONF" <<EOF
---
json_rpc_url: https://api.devnet.solana.com
websocket_url: ''
keypair_path: $WALLET
address_labels:
  '11111111111111111111111111111111': ''
commitment: confirmed
EOF
echo "[conf] wrote $CONF"

# 3) Sanity — balance on devnet (will be 0 initially)
echo "=== Pre-airdrop balance ==="
solana --config "$CONF" balance "$PUBKEY" || true

# 4) Airdrop 0.1 SOL (devnet faucet limit is 2 SOL/req, 24h cooldown per IP)
echo "=== Requesting airdrop 0.1 SOL ==="
# Retry loop: devnet faucet often returns 429 — retry up to 5 times with backoff
for i in 1 2 3 4 5; do
  if solana --config "$CONF" airdrop 0.1 "$PUBKEY" 2>&1 | tee /tmp/p41_airdrop.log; then
    if grep -q 'Signature' /tmp/p41_airdrop.log ; then
      echo "[airdrop OK on attempt $i]"
      break
    fi
  fi
  echo "[airdrop attempt $i failed, sleep 10s]"
  sleep 10
done

# 5) Final balance
echo "=== Final devnet balance ==="
solana --config "$CONF" balance "$PUBKEY"

# 6) Log pubkey to a persistent file (for later reference)
cat > /home/ubuntu/.config/solana/arb-wallet-devnet.info <<EOF
# P4.1 devnet wallet — created $(date -u)
PUBKEY=$PUBKEY
KEYFILE=$WALLET
CONF=$CONF
RPC=https://api.devnet.solana.com
EOF
cat /home/ubuntu/.config/solana/arb-wallet-devnet.info
echo "=== DONE ==="
date
