#!/usr/bin/env bash
# ==============================================================================
# scripts/surfpool_v1_calibrate.sh
# Local Surfpool SIMD-0385 Transaction v1 (0x81) calibration harness (0 SOL spent).
#
# Usage:
#   bash scripts/surfpool_v1_calibrate.sh [ROUTER_SO_PATH]
# ==============================================================================
set -euo pipefail

ROUTER_SO="${1:-/var/lib/solana-arb/programs/arb_pinocchio_router.so}"
SURFPOOL_PORT="${SURFPOOL_PORT:-8899}"
RPC_URL="http://127.0.0.1:${SURFPOOL_PORT}"

command -v surfpool >/dev/null 2>&1 || {
    echo "[ERROR] surfpool CLI not found. Install via: curl -sL https://run.surfpool.run/ | bash" >&2
    exit 1
}

echo "=== Surfpool Transaction v1 (SIMD-0385) Calibration (0 SOL) ==="
echo "Router ELF: ${ROUTER_SO} | Local RPC: ${RPC_URL}"

if [[ -f "${ROUTER_SO}" ]]; then
    echo "ELF size: $(wc -c < "${ROUTER_SO}") bytes"
else
    echo "[WARN] Router ELF not found at ${ROUTER_SO}; run cargo-build-sbf first."
fi

cat <<EOF
Start Surfpool in another terminal (or background) with:
  surfpool start --port ${SURFPOOL_PORT} --no-tui

Then run offline simulation/calibration tests against local fork:
  SOLANA_RPC_URL=${RPC_URL} cargo test --locked -p arb-b2b-engine --features solana lot_l2_l3_tests -- --nocapture

Verify v1 wire checks via erpc_sdk::swqos::check_transaction (covered by arb-b2b-engine unit tests).
EOF
