#!/usr/bin/env bash
# ==============================================================================
# scripts/hft_profile_linux.sh
# Turnkey Linux HFT profiling recipes (zero Cargo.toml / Cargo.lock edits):
#   - Isolated target dirs: target-prof / target-uprobe
#   - samply, perf, cargo-show-asm
#   - Zero-vpmadd52 AVX-512 IFMA verification check
#   - Corrected bpftrace recipes (sys_enter_sendmsg, udp_fail_queue_rcv_skb)
#
# Usage:
#   bash scripts/hft_profile_linux.sh <build-prof|build-uprobe|check-no-vpmadd52|bpftrace-recipes>
# ==============================================================================
set -euo pipefail

MODE="${1:-bpftrace-recipes}"
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"
cd "${REPO_ROOT}"

case "${MODE}" in
    build-prof)
        CARGO_TARGET_DIR="${REPO_ROOT}/target-prof" \
        CARGO_PROFILE_RELEASE_DEBUG=line-tables-only \
        RUSTFLAGS="${RUSTFLAGS:--C target-cpu=native -C target-feature=-avx512ifma -C force-frame-pointers=yes}" \
            cargo build --release --locked --bin frankfurt_b2b_engine --features solana
        echo "Built target-prof/release/frankfurt_b2b_engine"
        echo "Record with: samply record target-prof/release/frankfurt_b2b_engine <config.toml>"
        echo "Or perf    : perf record -F 999 -g --call-graph fp -- target-prof/release/frankfurt_b2b_engine <config.toml>"
        ;;
    build-uprobe)
        CARGO_TARGET_DIR="${REPO_ROOT}/target-uprobe" \
        CARGO_PROFILE_RELEASE_DEBUG=true \
        RUSTFLAGS="${RUSTFLAGS:--C target-cpu=native -C target-feature=-avx512ifma -C force-frame-pointers=yes}" \
            cargo build --release --locked --bin frankfurt_b2b_engine --features solana
        echo "Built target-uprobe/release/frankfurt_b2b_engine"
        ;;
    check-no-vpmadd52)
        BIN="${2:-${REPO_ROOT}/target/release/frankfurt_b2b_engine}"
        [[ -f "${BIN}" ]] || { echo "[ERROR] Binary not found: ${BIN}" >&2; exit 1; }
        COUNT="$(objdump -d "${BIN}" | grep -c "vpmadd52" || true)"
        echo "vpmadd52 instructions in ${BIN}: ${COUNT}"
        if [[ "${COUNT}" != "0" ]]; then
            echo "[FAIL] Found AVX-512 IFMA vpmadd52 instructions (ensure -C target-feature=-avx512ifma)" >&2
            exit 1
        fi
        echo "[OK] Zero vpmadd52 instructions"
        ;;
    bpftrace-recipes)
        cat <<'EOF'
=== Corrected Linux bpftrace Recipes ===
# 1) UDP kernel receive queue drops (ShredStream / Raw Shreds UDP):
sudo bpftrace -e 'tracepoint:udp:udp_fail_queue_rcv_skb { @drops[comm] = count(); }'

# 2) QUIC/UDP outbound sendmsg latency (ERPC SWQoS):
sudo bpftrace -e 'tracepoint:syscalls:sys_enter_sendmsg /comm == "fra-exec-rt"/ { @ts[tid] = nsecs; }
                  tracepoint:syscalls:sys_exit_sendmsg /@ts[tid]/ { @us = hist((nsecs - @ts[tid]) / 1000); delete(@ts[tid]); }'

# 3) Inspect hot Rust symbols with cargo-show-asm:
cargo asm --locked -p arb-b2b-engine --release exact_int_solver::optimize_route_exact_int
EOF
        ;;
    *)
        echo "Usage: bash scripts/hft_profile_linux.sh <build-prof|build-uprobe|check-no-vpmadd52|bpftrace-recipes>" >&2
        exit 1
        ;;
esac
