#!/bin/bash
# Fix the grpc_endpoint: AllenHark's gRPC is on 84.32.223.83:10001 (same IP as Relay),
# NOT 84.32.223.12:10001 as initially configured.
set -e
CFG=/opt/solana-arb/config.toml
cp "$CFG" "$CFG.bak-$(date +%Y%m%d-%H%M%S)"
sed -i 's|http://84.32.223.12:10001|http://84.32.223.83:10001|g' "$CFG"
echo "--- patched lines ---"
grep -E 'grpc_endpoint|223\.83|223\.12' "$CFG" | head -10
