#!/usr/bin/env bash
# ==============================================================================
# deploy/frankfurt-b2b/install_ubuntu_frankfurt.sh
# Idempotent turnkey provisioner for Ubuntu 22.04 / 24.04 x86_64 (Frankfurt)
# Builds the Pinocchio sBPF router ELF + native release binary (--locked),
# generates the ERPC SWQoS QUIC identity if absent, installs systemd unit,
# and verifies --check-only readiness on the 0.25 SOL + SWQoS profile.
# ==============================================================================
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/../.." && pwd)"
cd "${REPO_ROOT}"

echo "[0/8] Tuning Linux UDP receive buffers (256 MiB), busy_poll=50, ICMP ping_group_range & memlock..."
sudo tee /etc/sysctl.d/99-solana-arb.conf >/dev/null <<'EOF'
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
echo "  -> Verified UDP buffers: rmem_max=$(sysctl -n net.core.rmem_max), busy_poll=$(sysctl -n net.core.busy_poll)"

echo "[1/8] Installing Ubuntu build dependencies..."
sudo apt-get update -qq
sudo apt-get install -y -qq \
    build-essential clang libclang-dev cmake pkg-config libssl-dev \
    perl protobuf-compiler ca-certificates curl git python3 libcap2-bin jq chrony

for tool in g++ cmake clang protoc pkg-config; do
    command -v "${tool}" >/dev/null 2>&1 || { echo "[FATAL] Missing required build tool: ${tool}" >&2; exit 1; }
done

if ! command -v cargo >/dev/null 2>&1; then
    echo "[2/8] Installing Rust stable toolchain via rustup..."
    curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --default-toolchain stable
fi
if [[ -f "${HOME}/.cargo/env" ]]; then
    # shellcheck disable=SC1091
    source "${HOME}/.cargo/env"
fi

SOLANA_ACTIVE_BIN="${HOME}/.local/share/solana/install/active_release/bin"
if [[ -d "${SOLANA_ACTIVE_BIN}" ]]; then
    export PATH="${SOLANA_ACTIVE_BIN}:${PATH}"
fi
if ! command -v cargo-build-sbf >/dev/null 2>&1 || ! command -v solana >/dev/null 2>&1; then
    echo "[3/8] Installing Agave / Solana CLI (cargo-build-sbf + solana + spl-token)..."
    sh -c "$(curl -sSfL https://release.anza.xyz/stable/install)"
    export PATH="${SOLANA_ACTIVE_BIN}:${PATH}"
else
    echo "[3/8] Agave / Solana CLI already installed ($(solana --version))."
fi

SBF_RUSTC_VER="$(cargo-build-sbf --version 2>/dev/null | sed -nE 's/.*rustc[[:space:]]+([0-9]+\.[0-9]+\.[0-9]+).*/\1/p' | head -n1 || true)"
if [[ -n "${SBF_RUSTC_VER}" ]]; then
    if ! printf '%s\n%s\n' "1.89.0" "${SBF_RUSTC_VER}" | sort -V -C; then
        echo "  [WARN] platform-tools rustc ${SBF_RUSTC_VER} < 1.89.0; upgrading Anza CLI..."
        sh -c "$(curl -sSfL https://release.anza.xyz/stable/install)"
        export PATH="${SOLANA_ACTIVE_BIN}:${PATH}"
        echo "  -> Upgraded cargo-build-sbf: $(cargo-build-sbf --version)"
    fi
fi

echo "[4/8] Provisioning /etc/solana-arb, /var/lib/solana-arb/programs, and logs/..."
RUN_USER="${SUDO_USER:-$(id -un)}"
RUN_GROUP="$(id -gn "${RUN_USER}")"
sudo mkdir -p /etc/solana-arb /var/lib/solana-arb/programs
sudo chown -R "${RUN_USER}:${RUN_GROUP}" /etc/solana-arb /var/lib/solana-arb
sudo chmod 750 /etc/solana-arb
mkdir -p "${REPO_ROOT}/logs"
sudo tee /etc/security/limits.d/99-solana-arb.conf >/dev/null <<EOF
${RUN_USER} soft memlock unlimited
${RUN_USER} hard memlock unlimited
${RUN_USER} soft nofile 65536
${RUN_USER} hard nofile 65536
EOF

if [[ ! -f /etc/solana-arb/env ]]; then
    cp deploy/frankfurt-b2b/env.example /etc/solana-arb/env
    chmod 600 /etc/solana-arb/env
    echo "  -> Created /etc/solana-arb/env (fill provider tokens before starting)."
fi
if [[ ! -f /etc/solana-arb/config.toml ]]; then
    cp config.kolibrio.frankfurt.live_025sol.example.toml /etc/solana-arb/config.toml
    chmod 640 /etc/solana-arb/config.toml
    echo "  -> Created /etc/solana-arb/config.toml (Stage-1 safe default, 0.25 SOL + Pure ERPC)."
fi
if [[ ! -f /etc/solana-arb/erpc-swqos-identity.json ]]; then
    solana-keygen new --no-bip39-passphrase --silent --outfile /etc/solana-arb/erpc-swqos-identity.json
    chmod 600 /etc/solana-arb/erpc-swqos-identity.json
    echo "  -> Generated NEW ERPC SWQoS QUIC identity: $(solana-keygen pubkey /etc/solana-arb/erpc-swqos-identity.json)"
    echo "     Register THIS public key in https://dashboard.erpc.global/en/user/swqos (Region: Frankfurt)!"
else
    echo "  -> Existing ERPC SWQoS QUIC identity: $(solana-keygen pubkey /etc/solana-arb/erpc-swqos-identity.json)"
fi

echo "[5/8] Compiling Pinocchio on-chain sBPF router ELF (--locked) & dumping 10 Mainnet ELFs..."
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
print("  -> Pinocchio Cargo.lock edition2024 guard: OK")
PY
cargo-build-sbf --manifest-path crates/arb-pinocchio-router/Cargo.toml --arch v0 -- --locked --features bpf-entrypoint
SBPF_OUT=""
for cand in \
    "crates/arb-pinocchio-router/target/sbpf-solana-solana/release/arb_pinocchio_router.so" \
    "crates/arb-pinocchio-router/target/deploy/arb_pinocchio_router.so" \
    "target/deploy/arb_pinocchio_router.so"; do
    if [[ -f "${cand}" ]]; then
        SBPF_OUT="${cand}"
        break
    fi
done
if [[ -z "${SBPF_OUT}" ]]; then
    echo "[FATAL] Expected compiled sBPF ELF not found" >&2
    exit 1
fi
cp -f "${SBPF_OUT}" /var/lib/solana-arb/programs/arb_pinocchio_router.so
chmod 644 /var/lib/solana-arb/programs/arb_pinocchio_router.so
ELF_BYTES="$(stat -c%s /var/lib/solana-arb/programs/arb_pinocchio_router.so)"
ELF_SHA256="$(sha256sum /var/lib/solana-arb/programs/arb_pinocchio_router.so | awk '{print $1}')"
# SIMD-0437 Mainnet rent-exempt byte cost: 5,080 lamports/byte
MAX_LEN_RENT_LAMPORTS=$(( ((128 + 45 + ELF_BYTES) * 5080) + ((128 + 36) * 5080) ))
echo "  -> Installed /var/lib/solana-arb/programs/arb_pinocchio_router.so (${ELF_BYTES} B, sha256=${ELF_SHA256})"
echo "  -> Exact --max-len Mainnet deploy rent (SIMD-0437 @ 5,080 L/B): ${MAX_LEN_RENT_LAMPORTS} lamports"

RPC_FIXTURE_URL="${SOLANA_RPC_URL:-https://api.mainnet-beta.solana.com}"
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
    out_so="/var/lib/solana-arb/programs/${pid}.so"
    if [[ ! -s "${out_so}" ]]; then
        echo "  -> Dumping Mainnet ELF ${pid}..."
        solana program dump "${pid}" "${out_so}" --url "${RPC_FIXTURE_URL}"
    fi
done

echo "[6/8] Building native release binaries (--locked --features solana)..."
RUSTFLAGS="${RUSTFLAGS:--C target-cpu=native -C target-feature=-avx512ifma}" cargo build --release --locked \
    --bin frankfurt_b2b_engine --bin b2b_shadow_auditor --features solana
sudo setcap 'cap_sys_nice,cap_ipc_lock,cap_net_admin=ep' "${REPO_ROOT}/target/release/frankfurt_b2b_engine" || true

echo "[7/8] Installing systemd unit solana-arb-frankfurt.service (disabled by default)..."
sudo cp deploy/frankfurt-b2b/solana-arb-frankfurt.service /etc/systemd/system/solana-arb-frankfurt.service
sudo sed -i "s|^User=.*|User=${RUN_USER}|; s|^Group=.*|Group=${RUN_GROUP}|; s|^WorkingDirectory=.*|WorkingDirectory=${REPO_ROOT}|; s|^ExecStartPre=.*|ExecStartPre=${REPO_ROOT}/target/release/frankfurt_b2b_engine --check-only /etc/solana-arb/config.toml|; s|^ExecStart=.*|ExecStart=${REPO_ROOT}/target/release/frankfurt_b2b_engine /etc/solana-arb/config.toml|" \
    /etc/systemd/system/solana-arb-frankfurt.service
sudo systemctl daemon-reload
sudo systemctl disable solana-arb-frankfurt.service >/dev/null 2>&1 || true

echo "[8/8] Running zero-network --check-only readiness gate..."
./target/release/frankfurt_b2b_engine --check-only config.kolibrio.frankfurt.live_025sol.example.toml

echo ""
echo "Setup complete. Next steps:"
echo "  1) Copy backed-up frankfurt_solver_keypair.json -> /etc/solana-arb/ (DO NOT restore stale risk_state_*.json!)"
echo "  2) Copy alt_tables.txt -> /var/lib/solana-arb/alt_tables.txt & decimals_store.tsv -> /var/lib/solana-arb/decimals_store.tsv"
echo "  3) Register ERPC SWQoS QUIC pubkey ($(solana-keygen pubkey /etc/solana-arb/erpc-swqos-identity.json)) in dashboard.erpc.global"
echo "  4) Whitelist this server's public IP on eRPC (grpc-fra1-1, shreds-fra6-1 / Raw Shreds UDP UFW /32, edge, unlimited)"
echo "  5) Run: set -a && source /etc/solana-arb/env && set +a && bash scripts/linux_erpc_preflight.sh /etc/solana-arb/config.toml --skip-build"
echo "  6) Test QUIC handshake: ./target/release/frankfurt_b2b_engine --check-swqos /etc/solana-arb/config.toml"
