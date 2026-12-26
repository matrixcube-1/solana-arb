#!/usr/bin/env bash
# ==============================================================================
# scripts/linux_erpc_preflight.sh
# Pure ERPC Frankfurt (x86_64-unknown-linux-gnu) Pre-Flight & Release Check
# Zero Jito / Zero BlockRazor / Zero Kolibrio.
#
# Usage:
#   bash scripts/linux_erpc_preflight.sh [CONFIG_TOML_PATH] [--skip-build]
# ==============================================================================
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"
cd "${REPO_ROOT}"

CONFIG_PATH="config.kolibrio.frankfurt.live_025sol.example.toml"
SKIP_BUILD=0

for arg in "$@"; do
    case "${arg}" in
        --skip-build) SKIP_BUILD=1 ;;
        -h|--help)
            echo "Usage: bash scripts/linux_erpc_preflight.sh [CONFIG_TOML_PATH] [--skip-build]"
            exit 0
            ;;
        -*)
            echo "[ERROR] Unknown flag '${arg}'" >&2
            exit 1
            ;;
        *) CONFIG_PATH="${arg}" ;;
    esac
done

[[ -f "${CONFIG_PATH}" ]] || { echo "[FATAL] Config not found: ${CONFIG_PATH}" >&2; exit 1; }
[[ -f "${HOME}/.cargo/env" ]] && source "${HOME}/.cargo/env"

echo "=== SOLANA-ARB PURE ERPC FRANKFURT PRE-FLIGHT ==="
echo "Config: ${CONFIG_PATH} | Host: $(uname -s)/$(uname -m) ($(uname -r))"

if [[ -r /proc/version ]]; then
    if grep -Eq "PREEMPT_RT|-rt[0-9]" /proc/version; then
        echo "[OK] PREEMPT_RT kernel detected"
    else
        echo "[WARN] Non-RT kernel (consider linux-image-rt-amd64 for <50 us jitter)"
    fi
fi

if [[ -r /proc/cmdline ]]; then
    grep -q "isolcpus=" /proc/cmdline && echo "[OK] isolcpus active" || echo "[HINT] Consider isolcpus=1,2,3 nohz_full=1,2,3 rcu_nocbs=1,2,3"
fi

echo "Secret env status (redacted):"
for v in ERPC_API_KEY ERPC_EDGE_KEY ERPC_SWQOS_ENDPOINT THEGRAPH_TOKEN_API_JWT SOLANA_KEYPAIR; do
    [[ -n "${!v:-}" ]] && echo "  ${v}=SET" || echo "  ${v}=UNSET"
done

for key in rmem_max rmem_default wmem_max wmem_default optmem_max netdev_max_backlog busy_read busy_poll; do
    val="$(sysctl -n "net.core.${key}" 2>/dev/null || echo unavailable)"
    echo "  net.core.${key} = ${val}"
done

echo "Probing ERPC Frankfurt TLS handshakes..."
for ep in "https://grpc-fra1-1.erpc.global" "https://shreds-fra6-1.erpc.global" "https://edge.erpc.global"; do
    out="$(curl -o /dev/null -sS --connect-timeout 3 --max-time 5 -w "tcp=%{time_connect}s tls=%{time_appconnect}s code=%{http_code}" "${ep}" 2>/dev/null || echo "unreachable")"
    echo "  ${ep}: ${out}"
done

TARGET_ROOT="${CARGO_TARGET_DIR:-${REPO_ROOT}/target}"
ENGINE_BIN="${TARGET_ROOT}/release/frankfurt_b2b_engine"

if (( SKIP_BUILD == 0 )); then
    for tool in g++ cmake clang protoc pkg-config openssl; do
        command -v "${tool}" >/dev/null 2>&1 || { echo "[FATAL] Missing required native build tool: ${tool}" >&2; exit 1; }
    done
    RUSTFLAGS="${RUSTFLAGS:--C target-cpu=native -C target-feature=-avx512ifma}" \
        cargo build --release --locked --bin frankfurt_b2b_engine --bin b2b_shadow_auditor --features solana
    if command -v objdump >/dev/null 2>&1; then
        if objdump -d "${ENGINE_BIN}" | grep -q "vpmadd52"; then
            echo "[FATAL] Forbidden AVX-512 IFMA instruction (vpmadd52) detected in ${ENGINE_BIN}!" >&2
            exit 1
        fi
        echo "[OK] check-no-vpmadd52 verified on ${ENGINE_BIN}"
    fi
    cargo test --manifest-path crates/arb-pinocchio-router/Cargo.toml --locked
    cargo test --locked -p arb-config -p arb-rt -p arb-quote-exact -p arb-svm-sim -p arb-gate
    cargo test --locked -p arb-network --features grpc,swqos
    cargo test --locked -p arb-executor -p arb-b2b-engine --features arb-executor/solana,arb-b2b-engine/solana
    cargo test --locked -p solana-arb --features solana --bin frankfurt_b2b_engine
    if [[ -f /var/lib/solana-arb/programs/arb_pinocchio_router.so || -f crates/arb-pinocchio-router/target/sbpf-solana-solana/release/arb_pinocchio_router.so || -f target/deploy/arb_pinocchio_router.so ]]; then
        PINOCCHIO_ROUTER_REQUIRE_SBPF=1 cargo test --locked -p arb-svm-sim --test pinocchio_router_sbpf_e2e
    else
        echo "[WARN] Pinocchio sBPF ELF not staged yet — skipping PINOCCHIO_ROUTER_REQUIRE_SBPF=1 check"
    fi
fi

[[ -x "${ENGINE_BIN}" ]] || { echo "[FATAL] Binary missing: ${ENGINE_BIN}" >&2; exit 1; }
"${ENGINE_BIN}" --check-only "${CONFIG_PATH}"
echo "=== PURE ERPC PRE-FLIGHT COMPLETE ==="
