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

echo "[0/8] Tuning Linux UDP receive buffers (128 MiB for ShredStream burst protection)..."
sudo tee /etc/sysctl.d/99-solana-arb-udp.conf >/dev/null <<'EOF'
net.core.rmem_max=134217728
net.core.rmem_default=134217728
EOF
sudo sysctl -w net.core.rmem_max=134217728
sudo sysctl -w net.core.rmem_default=134217728
echo "  -> Verified UDP buffers: rmem_max=$(sysctl -n net.core.rmem_max), rmem_default=$(sysctl -n net.core.rmem_default)"

echo "[1/8] Installing Ubuntu build dependencies..."
sudo apt-get update -qq
sudo apt-get install -y -qq \
    build-essential clang libclang-dev cmake pkg-config libssl-dev \
    perl protobuf-compiler curl git python3 libcap2-bin jq chrony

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

echo "[4/8] Provisioning /etc/solana-arb, /var/lib/solana-arb/programs, and logs/..."
RUN_USER="${SUDO_USER:-$(id -un)}"
RUN_GROUP="$(id -gn "${RUN_USER}")"
sudo mkdir -p /etc/solana-arb /var/lib/solana-arb/programs
sudo chown -R "${RUN_USER}:${RUN_GROUP}" /etc/solana-arb /var/lib/solana-arb
sudo chmod 750 /etc/solana-arb
mkdir -p "${REPO_ROOT}/logs"

if [[ ! -f /etc/solana-arb/env ]]; then
    cp deploy/frankfurt-b2b/env.example /etc/solana-arb/env
    chmod 600 /etc/solana-arb/env
    echo "  -> Created /etc/solana-arb/env (fill provider tokens before starting)."
fi
if [[ ! -f /etc/solana-arb/kolibrio.toml ]]; then
    cp config.kolibrio.frankfurt.live_025sol.example.toml /etc/solana-arb/kolibrio.toml
    chmod 640 /etc/solana-arb/kolibrio.toml
    echo "  -> Created /etc/solana-arb/kolibrio.toml (Stage-1 safe default, 0.25 SOL + ERPC SWQoS)."
fi
if [[ ! -f /etc/solana-arb/erpc-swqos-identity.json ]]; then
    solana-keygen new --no-bip39-passphrase --silent --outfile /etc/solana-arb/erpc-swqos-identity.json
    chmod 600 /etc/solana-arb/erpc-swqos-identity.json
    echo "  -> Generated NEW ERPC SWQoS QUIC identity: $(solana-keygen pubkey /etc/solana-arb/erpc-swqos-identity.json)"
    echo "     Register THIS public key in https://dashboard.erpc.global/en/user/swqos (Region: Frankfurt)!"
else
    echo "  -> Existing ERPC SWQoS QUIC identity: $(solana-keygen pubkey /etc/solana-arb/erpc-swqos-identity.json)"
fi

echo "[5/8] Compiling Pinocchio on-chain sBPF router ELF..."
cargo build-sbf --manifest-path crates/arb-pinocchio-router/Cargo.toml --features bpf-entrypoint --arch v0 --optimize-size
SBPF_OUT="crates/arb-pinocchio-router/target/deploy/arb_pinocchio_router.so"
if [[ ! -f "${SBPF_OUT}" ]]; then
    echo "[FATAL] Expected compiled sBPF ELF not found at ${SBPF_OUT}" >&2
    exit 1
fi
cp -f "${SBPF_OUT}" /var/lib/solana-arb/programs/arb_pinocchio_router.so
chmod 644 /var/lib/solana-arb/programs/arb_pinocchio_router.so
ELF_BYTES="$(stat -c%s /var/lib/solana-arb/programs/arb_pinocchio_router.so)"
ELF_SHA256="$(sha256sum /var/lib/solana-arb/programs/arb_pinocchio_router.so | awk '{print $1}')"
MAX_LEN_RENT_LAMPORTS=$(( ((128 + 45 + ELF_BYTES) * 6960) + ((128 + 36) * 6960) ))
echo "  -> Installed /var/lib/solana-arb/programs/arb_pinocchio_router.so (${ELF_BYTES} B, sha256=${ELF_SHA256})"
echo "  -> Exact --max-len Mainnet deploy rent: ${MAX_LEN_RENT_LAMPORTS} lamports"

echo "[6/8] Building native release binaries (--locked --features solana)..."
RUSTFLAGS="${RUSTFLAGS:--C target-cpu=native -C target-feature=-avx512ifma}" cargo build --release --locked \
    --bin frankfurt_b2b_engine --bin b2b_shadow_auditor --features solana
sudo setcap 'cap_sys_nice,cap_ipc_lock=ep' "${REPO_ROOT}/target/release/frankfurt_b2b_engine" || true

echo "[7/8] Installing systemd unit solana-arb-frankfurt.service..."
sudo cp deploy/frankfurt-b2b/solana-arb-frankfurt.service /etc/systemd/system/solana-arb-frankfurt.service
sudo sed -i "s|^User=.*|User=${RUN_USER}|; s|^Group=.*|Group=${RUN_GROUP}|; s|^WorkingDirectory=.*|WorkingDirectory=${REPO_ROOT}|; s|^ExecStartPre=.*|ExecStartPre=${REPO_ROOT}/target/release/frankfurt_b2b_engine --check-only /etc/solana-arb/kolibrio.toml|; s|^ExecStart=.*|ExecStart=${REPO_ROOT}/target/release/frankfurt_b2b_engine /etc/solana-arb/kolibrio.toml|" \
    /etc/systemd/system/solana-arb-frankfurt.service
sudo systemctl daemon-reload

echo "[8/8] Running zero-network --check-only readiness gate..."
./target/release/frankfurt_b2b_engine --check-only config.kolibrio.frankfurt.live_025sol.example.toml || true

echo ""
echo "Setup complete. Next steps:"
echo "  1) Copy backed-up frankfurt_solver_keypair.json -> /etc/solana-arb/ (DO NOT restore old kolibrio.toml or risk_state_*.json!)"
echo "  2) Copy alt_tables.txt -> /var/lib/solana-arb/alt_tables.txt & decimals_store.tsv -> /var/lib/solana-arb/decimals_store.tsv"
echo "  3) Register ERPC SWQoS QUIC pubkey ($(solana-keygen pubkey /etc/solana-arb/erpc-swqos-identity.json)) in dashboard.erpc.global"
echo "  4) Whitelist this server's public IP on eRPC (grpc-fra1-1, shreds-fra6-1, edge, unlimited)"
echo "  5) Run: set -a && source /etc/solana-arb/env && set +a && bash scripts/linux_kolibrio_preflight.sh /etc/solana-arb/kolibrio.toml"
echo "  6) Test QUIC handshake: ./target/release/frankfurt_b2b_engine --check-swqos /etc/solana-arb/kolibrio.toml"
