#!/usr/bin/env bash
# ==============================================================================
# scripts/linux_bootstrap_ubuntu24.sh
# Turnkey, reproducible zero-to-production setup on a fresh Ubuntu 24.04 x86_64
# bare-metal or VPS host (`LF` Unix line endings).
#
# Usage:
#   bash scripts/linux_bootstrap_ubuntu24.sh [CONFIG_TEMPLATE_PATH]
#
# What this script does:
#   1. Installs OS build/runtime dependencies (clang, cmake, libssl, libcap2-bin).
#   2. Configures non-root ICMP ping (`net.ipv4.ping_group_range`) & `memlock=unlimited`.
#   3. Installs Rust toolchain + Agave/Solana CLI (`solana`, `spl-token`, `cargo-build-sbf`) if missing.
#   4. Builds the sBPF Pinocchio router (`arb_pinocchio_router.so`) and dumps the 10 Mainnet
#      DEX / Kamino / SPL ELF fixtures (5-DEX profile; meteora_dlmm disabled) for exact LiteSVM CU calibration.
#   5. Builds `frankfurt_b2b_engine` and `b2b_shadow_auditor` (`--release --locked --features solana`)
#      with AMD Zen AVX-512 ifma-safe `RUSTFLAGS` and applies `CAP_SYS_NICE,CAP_IPC_LOCK,CAP_NET_ADMIN`.
#   6. Creates `/etc/solana-arb/` (Stage-1 `dry_run = true` safe default) and installs a
#      disabled `solana-arb-frankfurt.service` systemd unit ready for `--check-only`.
# ==============================================================================
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"
cd "${REPO_ROOT}"

CONFIG_TEMPLATE="${1:-config.kolibrio.frankfurt.live_025sol.example.toml}"
RPC_FIXTURE_URL="${SOLANA_RPC_URL:-https://api.mainnet-beta.solana.com}"
PROGRAMS_DIR="/var/lib/solana-arb/programs"
ETC_DIR="/etc/solana-arb"
SERVICE_FILE="/etc/systemd/system/solana-arb-frankfurt.service"
TARGET_USER="${SUDO_USER:-$(id -un)}"

if [[ ! -f "${CONFIG_TEMPLATE}" ]]; then
    echo "[FATAL] Config template not found: ${CONFIG_TEMPLATE}" >&2
    exit 1
fi

echo "================================================================================"
echo " SOLANA-ARB FRANKFURT — UBUNTU 24.04 REPRODUCIBLE BOOTSTRAP"
echo "================================================================================"
echo " Repo     : ${REPO_ROOT}"
echo " User     : ${TARGET_USER}"
echo " Template : ${CONFIG_TEMPLATE}"
echo "================================================================================"

echo ""
echo "[1/6] Installing OS packages & configuring kernel sysctl / memlock..."
sudo apt-get update
sudo apt-get install -y \
    build-essential clang libclang-dev cmake pkg-config libssl-dev \
    perl python3 chrony protobuf-compiler libcap2-bin curl jq ca-certificates git

sudo tee /etc/sysctl.d/99-solana-arb.conf >/dev/null <<EOF
net.ipv4.ping_group_range = 0 2147483647
net.core.rmem_max = 268435456
net.core.rmem_default = 16777216
net.core.wmem_max = 268435456
net.core.wmem_default = 16777216
net.core.optmem_max = 4194304
net.core.netdev_max_backlog = 250000
net.ipv4.udp_rmem_min = 16384
net.ipv4.udp_wmem_min = 16384
net.core.busy_read = 50
net.core.busy_poll = 50
EOF
sudo sysctl -p /etc/sysctl.d/99-solana-arb.conf >/dev/null || true

# Best-effort NIC ring/coalescing/offload & CPU governor tuning (graceful fallback on VPS/virtual NICs)
if command -v cpupower >/dev/null 2>&1; then
    sudo cpupower frequency-set -g performance >/dev/null 2>&1 || true
fi
DEFAULT_NIC="$(ip route show default 2>/dev/null | awk '/default/ {print $5; exit}' || true)"
if [[ -n "${DEFAULT_NIC}" ]] && command -v ethtool >/dev/null 2>&1; then
    sudo ethtool -G "${DEFAULT_NIC}" rx 4096 tx 4096 >/dev/null 2>&1 || true
    sudo ethtool -C "${DEFAULT_NIC}" rx-usecs 0 tx-usecs 0 >/dev/null 2>&1 || true
    sudo ethtool -K "${DEFAULT_NIC}" gro off lro off >/dev/null 2>&1 || true
fi

sudo tee /etc/security/limits.d/99-solana-arb.conf >/dev/null <<EOF
${TARGET_USER} soft memlock unlimited
${TARGET_USER} hard memlock unlimited
${TARGET_USER} soft nofile 65536
${TARGET_USER} hard nofile 65536
EOF

echo ""
echo "[2/6] Verifying Rust & Agave/Solana sBPF toolchains..."
if [[ -f "${HOME}/.cargo/env" ]]; then
    # shellcheck disable=SC1091
    source "${HOME}/.cargo/env"
fi
if ! command -v cargo >/dev/null 2>&1; then
    curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --default-toolchain stable
    # shellcheck disable=SC1091
    source "${HOME}/.cargo/env"
fi

SOLANA_BIN_DIR="${HOME}/.local/share/solana/install/active_release/bin"
export PATH="${SOLANA_BIN_DIR}:${HOME}/.cargo/bin:${PATH}"
if ! command -v solana >/dev/null 2>&1 || ! command -v cargo-build-sbf >/dev/null 2>&1; then
    echo "  Installing Agave/Solana CLI toolchain..."
    sh -c "$(curl -sSfL https://release.anza.xyz/stable/install)"
    export PATH="${SOLANA_BIN_DIR}:${PATH}"
fi
echo "  rustc          : $(rustc --version)"
echo "  solana         : $(solana --version)"
echo "  cargo-build-sbf: $(cargo-build-sbf --version)"

# Ensure platform-tools rustc >= 1.89.0 (auto-upgrade Anza CLI if stale)
SBF_RUSTC_VER="$(cargo-build-sbf --version 2>/dev/null | sed -nE 's/.*rustc[[:space:]]+([0-9]+\.[0-9]+\.[0-9]+).*/\1/p' | head -n1 || true)"
if [[ -n "${SBF_RUSTC_VER}" ]]; then
    if ! printf '%s\n%s\n' "1.89.0" "${SBF_RUSTC_VER}" | sort -V -C; then
        echo "  [WARN] platform-tools rustc ${SBF_RUSTC_VER} < 1.89.0; upgrading Anza CLI..."
        sh -c "$(curl -sSfL https://release.anza.xyz/stable/install)"
        export PATH="${SOLANA_BIN_DIR}:${PATH}"
        echo "  upgraded cargo-build-sbf: $(cargo-build-sbf --version)"
    fi
fi

echo ""
echo "[3/6] Building sBPF Pinocchio router & staging Mainnet LiteSVM fixtures..."
sudo mkdir -p "${PROGRAMS_DIR}" "${ETC_DIR}" "${REPO_ROOT}/logs"
sudo chown -R "${TARGET_USER}:${TARGET_USER}" /var/lib/solana-arb "${ETC_DIR}" "${REPO_ROOT}/logs"

# Guard against edition2024 crate versions breaking SBF builds
python3 - <<'PY'
import re, sys
from pathlib import Path
lock = Path("crates/arb-pinocchio-router/Cargo.lock").read_text(encoding="utf-8")
banned = [
    ("blake3", (1, 8, 3)),
    ("constant_time_eq", (0, 4, 2)),
    ("base64ct", (1, 8, 3)),
    ("indexmap", (2, 13, 0)),
]
def parse_ver(v):
    nums = re.findall(r"\d+", v)
    return tuple(int(x) for x in (nums + ["0", "0", "0"])[:3])
for m in re.finditer(r'\[\[package\]\]\s+name\s*=\s*"([^"]+)"\s+version\s*=\s*"([^"]+)"', lock):
    name, ver = m.group(1), m.group(2)
    pv = parse_ver(ver)
    for bname, bmin in banned:
        if name == bname and pv >= bmin:
            print(f"[FATAL] edition2024-breaking crate {name} {ver} >= {'.'.join(map(str, bmin))} found in crates/arb-pinocchio-router/Cargo.lock", file=sys.stderr)
            sys.exit(1)
print("  Pinocchio Cargo.lock edition2024 guard: OK")
PY

cargo-build-sbf --manifest-path crates/arb-pinocchio-router/Cargo.toml --arch v0 -- --locked --features bpf-entrypoint
SBPF_SO=""
for cand in \
    "crates/arb-pinocchio-router/target/sbpf-solana-solana/release/arb_pinocchio_router.so" \
    "crates/arb-pinocchio-router/target/deploy/arb_pinocchio_router.so" \
    "target/deploy/arb_pinocchio_router.so"; do
    if [[ -f "${cand}" ]]; then
        SBPF_SO="${cand}"
        break
    fi
done
if [[ -z "${SBPF_SO}" ]]; then
    echo "[FATAL] Failed to locate compiled arb_pinocchio_router.so" >&2
    exit 1
fi
cp -f "${SBPF_SO}" "${PROGRAMS_DIR}/arb_pinocchio_router.so"
echo "  Staged Pinocchio sBPF ELF -> ${PROGRAMS_DIR}/arb_pinocchio_router.so ($(wc -c < "${PROGRAMS_DIR}/arb_pinocchio_router.so") bytes)"

MAINNET_PROGRAMS=(
    "675kPX9MHTjS2zt1qfr1NYHuzeLXfQM9H24wFSUt1Mp8" # Raydium V4
    "CPMMoo8L3F4NbTegBCKVNunggL7H1ZpdTHKxQB5qKP1C" # Raydium CPMM
    "CAMMCzo5YL8w4VFF8KVHrK22GGUsp5VTaW7grrKgrWqK" # Raydium CLMM
    "whirLbMiicVdio4qvUfM5KAg6Ct8VwpYzGff3uctyCc"  # Orca Whirlpool
    "pAMMBay6oceH9fJKBRHGP5D4bD4sWpmSwMn52FMfXEA"  # PumpSwap
    "pfeeUxB6jkeY1Hxd7CsFCAjcbHA9rWtchMGdZ6VojVZ"  # PumpFees
    "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD" # Kamino Lend
    "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA" # SPL Token
    "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb" # Token-2022
    "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL" # Associated Token
)
for pid in "${MAINNET_PROGRAMS[@]}"; do
    out_so="${PROGRAMS_DIR}/${pid}.so"
    if [[ ! -s "${out_so}" ]]; then
        echo "  Dumping Mainnet ELF ${pid}..."
        solana program dump "${pid}" "${out_so}" --url "${RPC_FIXTURE_URL}"
    fi
done

echo ""
echo "[4/6] Building frankfurt_b2b_engine & b2b_shadow_auditor (--release --locked --features solana)..."
export RUSTFLAGS="${RUSTFLAGS:--C target-cpu=native -C target-feature=-avx512ifma}"
cargo build --release --locked --bin frankfurt_b2b_engine --bin b2b_shadow_auditor --features solana
sudo setcap 'cap_sys_nice,cap_ipc_lock,cap_net_admin=ep' "${REPO_ROOT}/target/release/frankfurt_b2b_engine"
getcap "${REPO_ROOT}/target/release/frankfurt_b2b_engine" || true

echo ""
echo "[5/6] Staging Stage-1 safe /etc/solana-arb/ config, env & disabled systemd unit..."
if [[ ! -f "${ETC_DIR}/config.toml" ]]; then
    cp "${CONFIG_TEMPLATE}" "${ETC_DIR}/config.toml"
fi
if [[ ! -f "${ETC_DIR}/env" ]]; then
    cat > "${ETC_DIR}/env" <<'EOF'
# Populate before starting service (100% Pure ERPC Frankfurt):
ERPC_API_KEY=
ERPC_EDGE_KEY=
ERPC_SWQOS_ENDPOINT=
THEGRAPH_TOKEN_API_JWT=
SOLANA_KEYPAIR=/etc/solana-arb/frankfurt_solver_keypair.json
EOF
fi
chmod 750 "${ETC_DIR}"
chmod 600 "${ETC_DIR}/env"

sudo tee "${SERVICE_FILE}" >/dev/null <<EOF
[Unit]
Description=Solana-Arb Frankfurt 0-ULP Pure-ERPC Engine
After=network-online.target
Wants=network-online.target

[Service]
Type=simple
User=${TARGET_USER}
Group=${TARGET_USER}
WorkingDirectory=${REPO_ROOT}
EnvironmentFile=${ETC_DIR}/env
Environment=RUST_LOG=info
ExecStartPre=${REPO_ROOT}/target/release/frankfurt_b2b_engine --check-only ${ETC_DIR}/config.toml
ExecStart=${REPO_ROOT}/target/release/frankfurt_b2b_engine ${ETC_DIR}/config.toml
KillSignal=SIGTERM
TimeoutStopSec=15
Restart=on-failure
RestartSec=3
LimitMEMLOCK=infinity
LimitNOFILE=65536
AmbientCapabilities=CAP_SYS_NICE CAP_IPC_LOCK CAP_NET_ADMIN
CapabilityBoundingSet=CAP_SYS_NICE CAP_IPC_LOCK CAP_NET_ADMIN
NoNewPrivileges=true
StandardOutput=journal
StandardError=journal

[Install]
WantedBy=multi-user.target
EOF
sudo systemctl daemon-reload
sudo systemctl disable solana-arb-frankfurt.service >/dev/null 2>&1 || true

echo ""
echo "[6/6] Running Stage-1 --check-only verification..."
if [[ -f "${ETC_DIR}/frankfurt_solver_keypair.json" ]]; then
    set -a; source "${ETC_DIR}/env"; set +a
    "${REPO_ROOT}/target/release/frankfurt_b2b_engine" --check-only "${ETC_DIR}/config.toml"
else
    echo "  [INFO] Place your keypairs under ${ETC_DIR}/ then run:"
    echo "         ${REPO_ROOT}/target/release/frankfurt_b2b_engine --check-only ${ETC_DIR}/config.toml"
fi

echo ""
echo "================================================================================"
echo " BOOTSTRAP COMPLETE (Service disabled; Stage-1 dry_run=true default preserved)"
echo " Next steps when launching on a fresh host:"
echo "   1) Restore /etc/solana-arb/{frankfurt_solver_keypair,erpc-swqos-identity}.json"
echo "   2) Deploy Pinocchio router if needed & set pinocchio_router_program_id in config.toml"
echo "   3) Run: bash scripts/linux_erpc_preflight.sh /etc/solana-arb/config.toml --skip-build"
echo "================================================================================"
