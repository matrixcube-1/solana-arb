#!/usr/bin/env bash
# ==============================================================================
# scripts/linux_kolibrio_preflight.sh
# Bare-Metal Frankfurt (`x86_64-unknown-linux-gnu`) Pre-Flight, Release Build,
# Test & Kolibrio OFA Day-1 Readiness Script (`LF` Unix line endings).
#
# Usage:
#   bash scripts/linux_kolibrio_preflight.sh [CONFIG_TOML_PATH] [--skip-build]
# ==============================================================================
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"
cd "${REPO_ROOT}"

CONFIG_PATH="config.kolibrio.frankfurt.example.toml"
SKIP_BUILD=0

for arg in "$@"; do
    case "${arg}" in
        --skip-build)
            SKIP_BUILD=1
            ;;
        -h|--help)
            echo "Usage: bash scripts/linux_kolibrio_preflight.sh [CONFIG_TOML_PATH] [--skip-build]"
            exit 0
            ;;
        -*)
            echo "[ERROR] Unknown flag '${arg}' (expected [CONFIG_TOML_PATH] and/or --skip-build)" >&2
            exit 1
            ;;
        *)
            CONFIG_PATH="${arg}"
            ;;
    esac
done

if [[ -f "${HOME}/.cargo/env" ]]; then
    # shellcheck disable=SC1091
    source "${HOME}/.cargo/env"
fi

echo "================================================================================"
echo " SOLANA-ARB FRANKFURT (x86_64-unknown-linux-gnu) + KOLIBRIO OFA PRE-FLIGHT"
echo "================================================================================"
echo " Workspace : ${REPO_ROOT}"
echo " Config    : ${CONFIG_PATH}"
echo " Timestamp : $(date -u +"%Y-%m-%dT%H:%M:%SZ")"
echo "================================================================================"

if [[ ! -f "${CONFIG_PATH}" ]]; then
    echo "[FATAL] Config file not found: ${CONFIG_PATH}" >&2
    exit 1
fi

# ------------------------------------------------------------------------------
# 1. Linux Kernel, CPU Isolation, RLIMIT_MEMLOCK & Real-Time Capability Audit
# ------------------------------------------------------------------------------
echo ""
echo "[1/6] Auditing Linux Kernel, CPU Isolation, ulimit -l & RT Capabilities..."

OS_NAME="$(uname -s)"
ARCH_NAME="$(uname -m)"
KERNEL_REL="$(uname -r)"
ONLINE_CPUS="$(command -v nproc >/dev/null 2>&1 && nproc || getconf _NPROCESSORS_ONLN || echo 1)"

echo "  - Host Platform     : ${OS_NAME} / ${ARCH_NAME} (kernel ${KERNEL_REL}, ${ONLINE_CPUS} online CPUs)"
if [[ "${OS_NAME}" != "Linux" || "${ARCH_NAME}" != "x86_64" ]]; then
    echo "  [WARN] Expected bare-metal Linux x86_64 (detected ${OS_NAME}/${ARCH_NAME})."
fi

if [[ -r /proc/version ]]; then
    if grep -Eqi "PREEMPT_RT|PREEMPT" /proc/version; then
        echo "  - Kernel Preemption : $(cut -d' ' -f1-4 /proc/version) (PREEMPT detected)"
    else
        echo "  [WARN] /proc/version does not indicate PREEMPT_RT; consider linux-image-rt-amd64 for <50 us jitter."
    fi
fi

if [[ -r /proc/cmdline ]]; then
    CMDLINE="$(cat /proc/cmdline)"
    ISOL_STATUS="no"
    NOHZ_STATUS="no"
    [[ "${CMDLINE}" == *"isolcpus="* ]] && ISOL_STATUS="yes"
    [[ "${CMDLINE}" == *"nohz_full="* ]] && NOHZ_STATUS="yes"
    echo "  - Kernel Isolation  : isolcpus=${ISOL_STATUS}, nohz_full=${NOHZ_STATUS}"
    if [[ "${ISOL_STATUS}" == "no" ]]; then
        echo "    [HINT] For sub-2ms p99 determinism on 8+ core bare-metal Frankfurt hosts, add:"
        echo "           GRUB_CMDLINE_LINUX=\"isolcpus=2,3,4 nohz_full=2,3,4 rcu_nocbs=2,3,4 idle=poll\""
    fi
fi

if [[ -r /sys/devices/system/cpu/cpu0/cpufreq/scaling_governor ]]; then
    GOV="$(cat /sys/devices/system/cpu/cpu0/cpufreq/scaling_governor)"
    echo "  - CPU0 Governor     : ${GOV}"
    if [[ "${GOV}" != "performance" ]]; then
        echo "    [HINT] Lock C-states/P-states to performance: sudo cpupower frequency-set -g performance"
    fi
fi

if [[ -r /sys/kernel/mm/transparent_hugepage/enabled ]]; then
    THP="$(cat /sys/kernel/mm/transparent_hugepage/enabled)"
    echo "  - Transparent THP   : ${THP}"
fi

if command -v chronyc >/dev/null 2>&1; then
    CHRONY_OFFSET="$(chronyc tracking 2>/dev/null | awk -F: '/System time/ {gsub(/^[ \t]+/, "", $2); print $2}' || true)"
    if [[ -n "${CHRONY_OFFSET}" ]]; then
        echo "  - NTP (chrony)      : System time offset ${CHRONY_OFFSET}"
    fi
elif command -v timedatectl >/dev/null 2>&1; then
    NTP_SYNC="$(timedatectl show -p NTPSynchronized --value 2>/dev/null || echo unknown)"
    echo "  - NTP (timedatectl) : NTPSynchronized=${NTP_SYNC}"
fi

MEMLOCK_RAW="$(ulimit -l || echo "0")"
echo "  - ulimit -l (KiB)   : ${MEMLOCK_RAW}"
if [[ "${MEMLOCK_RAW}" != "unlimited" ]]; then
    if [[ "${MEMLOCK_RAW}" =~ ^[0-9]+$ ]] && (( MEMLOCK_RAW < 524288 )); then
        echo "  [WARN] RLIMIT_MEMLOCK is ${MEMLOCK_RAW} KiB (< 524288 KiB / 512 MiB)."
        echo "         arb-rt will safely skip mlockall(MCL_FUTURE) with a warning instead of crashing."
        echo "         To enable full RAM page-locking on Frankfurt bare-metal:"
        echo "           1) /etc/security/limits.d/99-solana-arb.conf -> '* soft memlock unlimited' & '* hard memlock unlimited'"
        echo "           2) systemd unit -> 'LimitMEMLOCK=infinity'"
    fi
fi

if [[ -r /proc/self/status ]]; then
    CAP_EFF_HEX="$(awk '/^CapEff:/ {print $2}' /proc/self/status || echo "0")"
    if [[ -n "${CAP_EFF_HEX}" ]]; then
        CAP_EFF_DEC=$((16#${CAP_EFF_HEX}))
        HAS_SYS_NICE=$(( (CAP_EFF_DEC >> 23) & 1 ))
        HAS_IPC_LOCK=$(( (CAP_EFF_DEC >> 14) & 1 ))
        echo "  - Shell CapEff      : 0x${CAP_EFF_HEX} (CAP_SYS_NICE=${HAS_SYS_NICE}, CAP_IPC_LOCK=${HAS_IPC_LOCK})"
        if (( HAS_SYS_NICE == 0 )); then
            echo "    [INFO] Shell lacks CAP_SYS_NICE (normal for non-root build shells)."
            echo "           After building, grant file capabilities to the binary (or via systemd AmbientCapabilities):"
            echo "             sudo setcap 'cap_sys_nice,cap_ipc_lock=ep' target/release/frankfurt_b2b_engine"
        fi
    fi
fi

# ------------------------------------------------------------------------------
# 2. Toolchain & Native Build Library Audit
# ------------------------------------------------------------------------------
echo ""
echo "[2/6] Verifying Rust & Native Build Toolchain (rustc, cargo, clang, cmake, pkg-config, libssl-dev)..."

MISSING_TOOLS=()
for tool in rustc cargo clang cmake pkg-config curl; do
    if ! command -v "${tool}" >/dev/null 2>&1; then
        MISSING_TOOLS+=("${tool}")
    fi
done

OPENSSL_OK=0
if command -v pkg-config >/dev/null 2>&1 && pkg-config --exists openssl; then
    OPENSSL_OK=1
elif [[ -f /usr/include/openssl/ssl.h || -f /usr/include/x86_64-linux-gnu/openssl/opensslconf.h ]]; then
    OPENSSL_OK=1
fi
if (( OPENSSL_OK == 0 )); then
    MISSING_TOOLS+=("libssl-dev")
fi

if (( ${#MISSING_TOOLS[@]} > 0 )); then
    echo "[FATAL] Missing required build tools/libraries: ${MISSING_TOOLS[*]}" >&2
    echo "        Debian/Ubuntu fix:" >&2
    echo "          sudo apt-get update && sudo apt-get install -y build-essential clang libclang-dev cmake pkg-config libssl-dev protobuf-compiler curl" >&2
    echo "        RHEL/Rocky fix:" >&2
    echo "          sudo dnf install -y gcc gcc-c++ make clang clang-libs cmake pkgconf-pkg-config openssl-devel protobuf-compiler curl" >&2
    exit 1
fi

RUSTC_VER="$(rustc --version)"
CARGO_VER="$(cargo --version)"
CLANG_VER="$(clang --version | head -n 1)"
RUST_HOST="$(rustc -vV | awk '/^host:/ {print $2}')"
echo "  - rustc             : ${RUSTC_VER} (host=${RUST_HOST})"
echo "  - cargo             : ${CARGO_VER}"
echo "  - clang             : ${CLANG_VER}"
echo "  - cmake             : $(cmake --version | head -n 1)"
echo "  - pkg-config/ssl    : OK ($(pkg-config --modversion openssl 2>/dev/null || echo 'headers present'))"

echo "  - Secret Env Status (redacted):"
for var_name in ERPC_API_KEY ERPC_EDGE_KEY ERPC_SWQOS_ENDPOINT THEGRAPH_TOKEN_API_JWT SOLANA_KEYPAIR KOLIBRIO_AUTH_HEADER KOLIBRIO_WS_TOKEN BLOCKRAZOR_API_KEY; do
    if [[ -n "${!var_name:-}" ]]; then
        echo "      ${var_name} = SET"
    else
        echo "      ${var_name} = UNSET"
    fi
done
if [[ -f /etc/solana-arb/erpc-swqos-identity.json ]]; then
    if command -v solana-keygen >/dev/null 2>&1; then
        echo "      ERPC_SWQOS_IDENTITY_PUBKEY = $(solana-keygen pubkey /etc/solana-arb/erpc-swqos-identity.json)"
    else
        echo "      /etc/solana-arb/erpc-swqos-identity.json = PRESENT"
    fi
else
    echo "      /etc/solana-arb/erpc-swqos-identity.json = MISSING"
fi

# ------------------------------------------------------------------------------
# 3. TLS & Frankfurt Colocation RTT Probes (ERPC, Pinax, Kolibrio OFA)
# ------------------------------------------------------------------------------
echo ""
echo "[3/6] Probing TLS & Handshake RTT to ERPC Frankfurt, Pinax & Kolibrio OFA..."

probe_https_endpoint() {
    local label="$1"
    local url="$2"
    local out
    if out="$(curl -o /dev/null -sS --connect-timeout 3 --max-time 5 \
        -w "%{time_connect} %{time_appconnect} %{time_total} %{http_code}" "${url}" 2>/dev/null)"; then
        awk -v lbl="${label}" -v u="${url}" '{
            tcp_ms = $1 * 1000.0;
            tls_ms = $2 * 1000.0;
            tot_ms = $3 * 1000.0;
            code   = $4;
            printf("  - %-26s : TCP=%6.2f ms | TLS=%6.2f ms | Total=%6.2f ms | HTTP=%s (%s)\n", lbl, tcp_ms, tls_ms, tot_ms, code, u);
        }' <<< "${out}"
    else
        echo "  - $(printf '%-26s' "${label}") : [WARN] Unreachable or timed out (${url})"
    fi
}

probe_https_endpoint "eRPC Frankfurt Geyser" "https://grpc-fra1-1.erpc.global"
probe_https_endpoint "eRPC Frankfurt ShredStream" "https://shreds-fra6-1.erpc.global"
probe_https_endpoint "eRPC JSON-RPC Edge" "https://edge.erpc.global"
probe_https_endpoint "Pinax Substreams API" "https://api.pinax.network"
probe_https_endpoint "Kolibrio OFA Frankfurt" "https://fra-sol-rpc.kolibr.io/"
probe_https_endpoint "Kolibrio OFA Global (AMS)" "https://sol-rpc.kolibr.io/"
probe_https_endpoint "BlockRazor Frankfurt" "https://frankfurt.solana.blockrazor.io"

# ------------------------------------------------------------------------------
# 4. Release Build & Workspace Library Unit Test Gate
# ------------------------------------------------------------------------------
TARGET_ROOT="${CARGO_TARGET_DIR:-${REPO_ROOT}/target}"
ENGINE_BIN="${TARGET_ROOT}/release/frankfurt_b2b_engine"
AUDITOR_BIN="${TARGET_ROOT}/release/b2b_shadow_auditor"

echo ""
if (( SKIP_BUILD == 0 )); then
    echo "[4/6] Building Release Binaries (frankfurt_b2b_engine + b2b_shadow_auditor --locked --features solana)..."
    RUSTFLAGS="${RUSTFLAGS:--C target-cpu=native -C target-feature=-avx512ifma}" cargo build --release --locked --bin frankfurt_b2b_engine --bin b2b_shadow_auditor --features solana

    echo ""
    echo "[5/6] Checking All Workspace Targets & Running Full Verification Suite (--locked)..."
    cargo check --workspace --all-targets --locked --features solana
    cargo test --manifest-path crates/arb-pinocchio-router/Cargo.toml
    cargo test --workspace --locked --features solana --lib --bin frankfurt_b2b_engine
    cargo test --locked -p arb-quote-exact --tests
    if [[ -f /var/lib/solana-arb/programs/arb_pinocchio_router.so ]]; then
        PINOCCHIO_ROUTER_REQUIRE_SBPF=1 PINOCCHIO_ROUTER_ELF_PATH=/var/lib/solana-arb/programs/arb_pinocchio_router.so \
            cargo test --locked -p arb-svm-sim --test pinocchio_router_sbpf_e2e -- --nocapture
        PINOCCHIO_ROUTER_ELF_PATH=/var/lib/solana-arb/programs/arb_pinocchio_router.so \
            cargo test --locked --features solana --test b2b_zero_slot_pipeline_e2e -- --nocapture
    else
        echo "  [WARN] /var/lib/solana-arb/programs/arb_pinocchio_router.so missing — skipping strict sBPF E2E check"
        cargo test --locked --features solana --test b2b_zero_slot_pipeline_e2e
    fi
    cargo test --locked --features solana --test flaw_verification --test pre_deploy_audit --test production_readiness --test monte_carlo_multilayer_audit --test phase_a_part3_verification --test quant_live_readiness_audit
else
    echo "[4/6] Skipping cargo build (--skip-build set)."
    echo "[5/6] Skipping cargo test (--skip-build set)."
fi

if [[ ! -x "${ENGINE_BIN}" ]]; then
    echo "[FATAL] Release binary not found or not executable at: ${ENGINE_BIN}" >&2
    exit 1
fi

# ------------------------------------------------------------------------------
# 5. Binary Zero-Network Readiness Check (--check-only)
# ------------------------------------------------------------------------------
echo ""
echo "[6/6] Running frankfurt_b2b_engine --check-only \"${CONFIG_PATH}\"..."
"${ENGINE_BIN}" --check-only "${CONFIG_PATH}"

# ------------------------------------------------------------------------------
# 6. Turnkey Stage-1 Shadow & Stage-2 Live Kolibrio OFA Launch Runbook
# ------------------------------------------------------------------------------
cat <<EOF

================================================================================
 PRE-FLIGHT COMPLETE — STAGE-1 SHADOW & STAGE-2 LIVE LAUNCH COMMANDS
================================================================================

1) Grant Linux RT Capabilities to Release Binary (SCHED_FIFO + mlockall):
   sudo setcap 'cap_sys_nice,cap_ipc_lock=ep' "${ENGINE_BIN}"
   getcap "${ENGINE_BIN}"

2) Export Frankfurt Provider Credentials & Solver Keypair:
   export ERPC_API_KEY="<your-erpc-geyser-token>"
   export ERPC_EDGE_KEY="<your-erpc-edge-key>"
   export THEGRAPH_TOKEN_API_JWT="<your-pinax-jwt>"
   export SOLANA_KEYPAIR="/etc/solana-arb/frankfurt_solver_keypair.json"
   # Optional Kolibrio GUID (for subsidy/tips_rebate modes or B2B WS):
   # export KOLIBRIO_AUTH_HEADER="<your-app.kolibrio.xyz-guid>"

3) STAGE-1 LAUNCH — 24h Zero-Risk Shadow Soak (dry_run = true):
   mkdir -p logs
   RUST_LOG=info "${ENGINE_BIN}" "${CONFIG_PATH}"
   # Verify p99 < 2000 us & wire_bytes <= 1232 B in logs/trades_b2b_wal.jsonl,
   # and run offline shadow PnL audit:
   "${AUDITOR_BIN}" --demo

4) STAGE-2 LAUNCH — Supervised Live Kolibrio OFA Execution (dry_run = false):
   cp "${CONFIG_PATH}" config.kolibrio.frankfurt.live.toml
   sed -i 's/^dry_run = true/dry_run = false/' config.kolibrio.frankfurt.live.toml
   sed -i 's/^live_enabled = false/live_enabled = true/' config.kolibrio.frankfurt.live.toml
   "${ENGINE_BIN}" --check-only config.kolibrio.frankfurt.live.toml
   RUST_LOG=info "${ENGINE_BIN}" config.kolibrio.frankfurt.live.toml

5) Clean Shutdown (flushes WAL JSONL + SQLite SQL OS thread with zero data loss):
   - systemd / process signal : kill -TERM <PID>   (or: sudo systemctl stop solana-arb-frankfurt)
   - Emergency kill-switch    : touch /opt/solana-arb/stop.txt
================================================================================
EOF
