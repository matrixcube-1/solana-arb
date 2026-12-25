#!/usr/bin/env bash
# ==============================================================================
# scripts/slv_erpc_bench.sh
# Benchmark ERPC Frankfurt Geyser/ShredStream using ValidatorsDAO/testing-tools
# (`tools/geyserbench-rs`) — NOT `solstackapp/geyserbench`.
#
# Usage:
#   bash scripts/slv_erpc_bench.sh [CLONE_DIR]
# ==============================================================================
set -euo pipefail

CLONE_DIR="${1:-${HOME}/.cache/validatorsdao-testing-tools}"
REPO_URL="https://github.com/ValidatorsDAO/testing-tools.git"

echo "=== ERPC Frankfurt Benchmark Setup (ValidatorsDAO/testing-tools) ==="
if [[ ! -d "${CLONE_DIR}/.git" ]]; then
    mkdir -p "$(dirname "${CLONE_DIR}")"
    git clone --depth 1 "${REPO_URL}" "${CLONE_DIR}"
fi

BENCH_DIR="${CLONE_DIR}/tools/geyserbench-rs"
if [[ ! -d "${BENCH_DIR}" ]]; then
    echo "[ERROR] Expected ${BENCH_DIR} inside ValidatorsDAO/testing-tools" >&2
    exit 1
fi

echo "Building tools/geyserbench-rs (--release)..."
(cd "${BENCH_DIR}" && cargo build --release --locked)

echo "Built: ${BENCH_DIR}/target/release/geyserbench-rs"
echo "Run with your ERPC_API_KEY env var (never pass secrets on shared command histories):"
echo "  ERPC_ENDPOINT=https://grpc-fra1-1.erpc.global ${BENCH_DIR}/target/release/geyserbench-rs"
