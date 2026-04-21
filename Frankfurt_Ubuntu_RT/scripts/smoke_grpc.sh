#!/bin/bash
exec > /tmp/grpc_smoke.log 2>&1
set +e
export PATH=$HOME/.cargo/bin:$PATH
cd /opt/solana-arb

# Ensure a throwaway dry-run keypair exists (unfunded, no private key reuse).
KP=/home/ubuntu/.config/solana/arb-wallet.json
if [ ! -f "$KP" ]; then
  mkdir -p "$(dirname $KP)"
  # Install solana-keygen if missing, else fallback to python ed25519 stub.
  if ! command -v solana-keygen >/dev/null; then
    # Create a deterministic 64-byte JSON array with random bytes. Unfunded.
    python3 -c "import os, json; b=os.urandom(64); print(json.dumps(list(b)))" > "$KP"
  else
    solana-keygen new --no-bip39-passphrase --silent --outfile "$KP"
  fi
  echo "Generated throwaway keypair at $KP (UNFUNDED — dry-run only)"
fi
ls -la "$KP"

echo "=== SMOKE TEST 15s (dry_run=true, gRPC → 84.32.223.12:10001) ==="
timeout 15 ./target/release/solana-arb 2>&1 | grep -E "INFO|ERROR|WARN|grpc|GRPC|connected|Connected|stream|Subscribe|Pool" | head -60
echo "=== end ==="
