#!/bin/bash
# Revert: AH confirms official gRPC endpoint is 84.32.223.12:10001
# (even though TCP currently refuses — whitelist not yet active on their side).
set -e
CFG=/opt/solana-arb/config.toml
cp "$CFG" "$CFG.bak-$(date +%Y%m%d-%H%M%S)"
sed -i 's|http://84.32.223.83:10001|http://84.32.223.12:10001|g' "$CFG"
echo "--- current grpc_endpoint ---"
grep -E 'grpc_endpoint|223\.12|223\.83' "$CFG" | head -10
