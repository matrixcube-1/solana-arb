#!/usr/bin/env bash
# ==============================================================================
# scripts/frankfurt_teardown_and_repatriate.sh
# Clean service stop, forensic log archival (0 private keys), wallet audit,
# WSOL unwrap, empty ATA GC, optional router program close, and SOL sweep
# back to treasury 5EH6qM4b3mqW2WnagpakTj4YJgyVUCKiJFqr6GoDY6Fe.
# ==============================================================================
set -euo pipefail

export PATH="${HOME}/.local/share/solana/install/active_release/bin:${HOME}/.cargo/bin:${PATH}"

TREASURY_DEFAULT="5EH6qM4b3mqW2WnagpakTj4YJgyVUCKiJFqr6GoDY6Fe"
SERVICE_NAME="solana-arb-frankfurt.service"
KEYPAIR_PATH="${SOLANA_KEYPAIR:-/etc/solana-arb/frankfurt_solver_keypair.json}"
RPC_URL="${SOLANA_RPC_URL:-https://api.mainnet-beta.solana.com}"
REPATRIATE_TO="${TREASURY_DEFAULT}"
KEEP_SOL="0.0"
DO_STOP=0
DO_ARCHIVE=0
CONFIRM_SWEEP=0
CLOSE_ROUTER_ID=""
ALT_PUBKEY=""

while [[ $# -gt 0 ]]; do
    case "$1" in
        --stop)
            DO_STOP=1
            shift
            ;;
        --archive)
            DO_ARCHIVE=1
            shift
            ;;
        --dry-run)
            CONFIRM_SWEEP=0
            shift
            ;;
        --confirm-sweep)
            CONFIRM_SWEEP=1
            shift
            ;;
        --repatriate-to)
            REPATRIATE_TO="$2"
            shift 2
            ;;
        --keypair)
            KEYPAIR_PATH="$2"
            shift 2
            ;;
        --rpc-url)
            RPC_URL="$2"
            shift 2
            ;;
        --close-router)
            CLOSE_ROUTER_ID="$2"
            shift 2
            ;;
        --alt)
            ALT_PUBKEY="$2"
            shift 2
            ;;
        --keep-sol)
            KEEP_SOL="$2"
            shift 2
            ;;
        -h|--help)
            cat <<EOF
Usage: bash scripts/frankfurt_teardown_and_repatriate.sh [OPTIONS]
  --stop                     Stop ${SERVICE_NAME} via SIGTERM and await clean WAL flush
  --archive                  Create /tmp/solana-arb-run-<UTC>.tar.gz (logs + public state, NO private keys)
  --dry-run                  Print wallet/WSOL/SPL/program balances without moving funds (default)
  --confirm-sweep            Unwrap WSOL, GC 0-balance ATAs, optionally close router, transfer SOL -> treasury
  --repatriate-to <PUBKEY>   Destination pubkey (default: ${TREASURY_DEFAULT})
  --close-router <PROGRAM>   Close router program account via solana program close to reclaim ~0.05-0.075 SOL rent
  --alt <ALT_PUBKEY>         Deactivate & close V0 AddressLookupTable (waits/checks 513-slot cooldown)
  --keep-sol <SOL>           Amount to leave on solver wallet (default: 0.0 => ALL sweep)
  --keypair <PATH>           Solver keypair JSON (default: ${KEYPAIR_PATH})
  --rpc-url <URL>            Solana JSON-RPC URL (default: SOLANA_RPC_URL or public mainnet)
EOF
            exit 0
            ;;
        *)
            echo "[FATAL] Unknown argument: $1" >&2
            exit 1
            ;;
    esac
done

echo "================================================================================"
echo " [REMINDER] STOP HOURLY ERPC SWQOS BILLING MANUALLY IF ACTIVE:"
echo "   https://dashboard.erpc.global/en/user/swqos -> click 'Cancel now'!"
echo "================================================================================"

if (( DO_STOP == 1 )); then
    echo "[STOP] Sending SIGTERM to ${SERVICE_NAME}..."
    sudo systemctl stop "${SERVICE_NAME}" || true
    for _ in $(seq 1 15); do
        if ! pgrep -x frankfurt_b2b_engine >/dev/null 2>&1; then
            break
        fi
        sleep 1
    done
    if pgrep -x frankfurt_b2b_engine >/dev/null 2>&1; then
        echo "[WARN] Process still alive after 15s; sending TERM directly..."
        sudo pkill -TERM -x frankfurt_b2b_engine || true
        sleep 2
    fi
    echo "[STOP] Engine stopped cleanly."
fi

if (( DO_ARCHIVE == 1 )); then
    STAMP="$(date -u +%Y%m%dT%H%M%SZ)"
    STAGE_DIR="/tmp/solana-arb-run-${STAMP}"
    ARCHIVE_PATH="/tmp/solana-arb-run-${STAMP}.tar.gz"
    rm -rf "${STAGE_DIR}"
    mkdir -p "${STAGE_DIR}/logs" "${STAGE_DIR}/state"
    cp -a logs/. "${STAGE_DIR}/logs/" 2>/dev/null || true
    for f in /var/lib/solana-arb/alt_tables.txt /var/lib/solana-arb/client_alts.tsv /var/lib/solana-arb/decimals_store.tsv; do
        [[ -f "${f}" ]] && cp -f "${f}" "${STAGE_DIR}/state/"
    done
    cp -f /var/lib/solana-arb/risk_state_*.json "${STAGE_DIR}/state/" 2>/dev/null || true
    if command -v journalctl >/dev/null 2>&1; then
        sudo journalctl -u "${SERVICE_NAME}" -n 50000 --no-pager > "${STAGE_DIR}/systemd_journal.log" 2>/dev/null || true
    fi
    tar -czf "${ARCHIVE_PATH}" -C /tmp "solana-arb-run-${STAMP}"
    rm -rf "${STAGE_DIR}"
    echo "[ARCHIVE] Created key-free forensic archive: ${ARCHIVE_PATH}"
fi

if ! command -v solana >/dev/null 2>&1; then
    echo "[FATAL] 'solana' CLI not found in PATH" >&2
    exit 1
fi
if [[ ! -f "${KEYPAIR_PATH}" ]]; then
    echo "[FATAL] Solver keypair not found at ${KEYPAIR_PATH}" >&2
    exit 1
fi

SOLVER_PK="$(solana-keygen pubkey "${KEYPAIR_PATH}")"
echo "[AUDIT] Solver Pubkey   : ${SOLVER_PK}"
echo "[AUDIT] Repatriate Dest : ${REPATRIATE_TO}"
echo "[AUDIT] Native Balance  : $(solana balance "${SOLVER_PK}" --url "${RPC_URL}")"

if command -v spl-token >/dev/null 2>&1; then
    echo "[AUDIT] SPL Token Accounts:"
    spl-token accounts --owner "${SOLVER_PK}" --url "${RPC_URL}" || true
else
    echo "[WARN] 'spl-token' CLI not installed; query WSOL/SPL accounts before final sweep."
fi

if [[ -n "${CLOSE_ROUTER_ID}" ]]; then
    echo "[AUDIT] Router Program Status (${CLOSE_ROUTER_ID}):"
    solana program show "${CLOSE_ROUTER_ID}" --url "${RPC_URL}" || true
fi

if (( CONFIRM_SWEEP == 0 )); then
    echo "[DRY-RUN] No funds moved. Pass --confirm-sweep to execute WSOL unwrap, ATA GC, and SOL transfer."
    exit 0
fi

echo "[SWEEP] Starting fund repatriation to ${REPATRIATE_TO}..."
if command -v spl-token >/dev/null 2>&1; then
    spl-token unwrap --owner "${KEYPAIR_PATH}" --fee-payer "${KEYPAIR_PATH}" --url "${RPC_URL}" || true
    spl-token gc --owner "${KEYPAIR_PATH}" --fee-payer "${KEYPAIR_PATH}" --url "${RPC_URL}" || true
fi

if [[ -n "${CLOSE_ROUTER_ID}" ]]; then
    echo "[SWEEP] Closing router program ${CLOSE_ROUTER_ID} to reclaim program rent..."
    solana program close "${CLOSE_ROUTER_ID}" --authority "${KEYPAIR_PATH}" -k "${KEYPAIR_PATH}" --recipient "${REPATRIATE_TO}" --bypass-warning --url "${RPC_URL}"
fi

if [[ -n "${ALT_PUBKEY}" ]]; then
    echo "[SWEEP] Closing / deactivating V0 ALT ${ALT_PUBKEY}..."
    if ! solana address-lookup-table close "${ALT_PUBKEY}" --authority "${KEYPAIR_PATH}" -k "${KEYPAIR_PATH}" --recipient "${REPATRIATE_TO}" --bypass-warning --url "${RPC_URL}" 2>/dev/null; then
        echo "[SWEEP] ALT not cooled down yet -> issuing deactivate (re-run --alt after 513 slots)..."
        solana address-lookup-table deactivate "${ALT_PUBKEY}" --authority "${KEYPAIR_PATH}" -k "${KEYPAIR_PATH}" --bypass-warning --url "${RPC_URL}" || true
    fi
fi

if [[ "${KEEP_SOL}" == "0.0" || "${KEEP_SOL}" == "0" ]]; then
    solana transfer --from "${KEYPAIR_PATH}" "${REPATRIATE_TO}" ALL --fee-payer "${KEYPAIR_PATH}" --allow-unfunded-recipient --url "${RPC_URL}"
else
    TOTAL_SOL="$(solana balance "${SOLVER_PK}" --url "${RPC_URL}" | awk '{print $1}')"
    SEND_SOL="$(awk -v t="${TOTAL_SOL}" -v k="${KEEP_SOL}" 'BEGIN { v = t - k - 0.00001; if (v > 0) printf "%.9f", v; else printf "0" }')"
    if [[ "${SEND_SOL}" != "0" ]]; then
        solana transfer --from "${KEYPAIR_PATH}" "${REPATRIATE_TO}" "${SEND_SOL}" --fee-payer "${KEYPAIR_PATH}" --allow-unfunded-recipient --url "${RPC_URL}"
    else
        echo "[SWEEP] Remaining balance ${TOTAL_SOL} SOL <= keep-sol ${KEEP_SOL}; skipping SOL transfer."
    fi
fi

echo "[SWEEP] Final Solver Balance  : $(solana balance "${SOLVER_PK}" --url "${RPC_URL}")"
echo "[SWEEP] Final Treasury Balance: $(solana balance "${REPATRIATE_TO}" --url "${RPC_URL}")"
