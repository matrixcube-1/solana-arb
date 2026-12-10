#!/usr/bin/env bash
# ==============================================================================
# deploy/frankfurt-b2b/install_ubuntu_frankfurt.sh
# Idempotent turnkey provisioner for Ubuntu 22.04 / 24.04 x86_64 (Frankfurt)
# Builds the native Zen/x86_64 release binary (--locked), installs systemd
# service + /etc/solana-arb skeleton, and verifies --check-only readiness.
# ==============================================================================
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/../.." && pwd)"
cd "${REPO_ROOT}"

echo "[1/6] Installing Ubuntu build dependencies..."
sudo apt-get update -qq
sudo apt-get install -y -qq \
    build-essential clang libclang-dev cmake pkg-config libssl-dev \
    perl protobuf-compiler curl git python3 libcap2-bin

if ! command -v cargo >/dev/null 2>&1; then
    echo "[2/6] Installing Rust stable toolchain via rustup..."
    curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --default-toolchain stable
fi
if [[ -f "${HOME}/.cargo/env" ]]; then
    # shellcheck disable=SC1091
    source "${HOME}/.cargo/env"
fi

echo "[3/6] Provisioning /etc/solana-arb, /var/lib/solana-arb, and logs/..."
RUN_USER="${SUDO_USER:-$(id -un)}"
RUN_GROUP="$(id -gn "${RUN_USER}")"
sudo mkdir -p /etc/solana-arb /var/lib/solana-arb
sudo chown -R "${RUN_USER}:${RUN_GROUP}" /etc/solana-arb /var/lib/solana-arb
sudo chmod 750 /etc/solana-arb
mkdir -p "${REPO_ROOT}/logs"

if [[ ! -f /etc/solana-arb/env ]]; then
    cp deploy/frankfurt-b2b/env.example /etc/solana-arb/env
    chmod 600 /etc/solana-arb/env
    echo "  -> Created /etc/solana-arb/env (fill provider tokens before starting)."
fi
if [[ ! -f /etc/solana-arb/kolibrio.toml ]]; then
    cp config.kolibrio.frankfurt.example.toml /etc/solana-arb/kolibrio.toml
    chmod 640 /etc/solana-arb/kolibrio.toml
    echo "  -> Created /etc/solana-arb/kolibrio.toml (Stage-1 Shadow safe default)."
fi

echo "[4/6] Building native release binaries (--locked --features solana)..."
RUSTFLAGS="${RUSTFLAGS:--C target-cpu=native}" cargo build --release --locked \
    --bin frankfurt_b2b_engine --bin b2b_shadow_auditor --features solana

echo "[5/6] Installing systemd unit solana-arb-frankfurt.service..."
sudo cp deploy/frankfurt-b2b/solana-arb-frankfurt.service /etc/systemd/system/solana-arb-frankfurt.service
sudo sed -i "s|^User=.*|User=${RUN_USER}|; s|^Group=.*|Group=${RUN_GROUP}|; s|^WorkingDirectory=.*|WorkingDirectory=${REPO_ROOT}|; s|^ExecStartPre=.*|ExecStartPre=${REPO_ROOT}/target/release/frankfurt_b2b_engine --check-only /etc/solana-arb/kolibrio.toml|; s|^ExecStart=.*|ExecStart=${REPO_ROOT}/target/release/frankfurt_b2b_engine /etc/solana-arb/kolibrio.toml|" \
    /etc/systemd/system/solana-arb-frankfurt.service
sudo systemctl daemon-reload

echo "[6/6] Running zero-network --check-only readiness gate..."
./target/release/frankfurt_b2b_engine --check-only config.kolibrio.frankfurt.example.toml || true

echo ""
echo "Setup complete. Next steps:"
echo "  1) Copy backed-up frankfurt_solver_keypair.json, env, kolibrio.toml -> /etc/solana-arb/"
echo "  2) Copy alt_tables.txt -> /var/lib/solana-arb/alt_tables.txt"
echo "  3) Whitelist this server's public IP on eRPC (grpc-fra1-1, shreds-fra6-1, edge)"
echo "  4) Verify: set -a && source /etc/solana-arb/env && set +a && ./target/release/frankfurt_b2b_engine --check-only /etc/solana-arb/kolibrio.toml"
echo "  5) Launch: sudo systemctl enable --now solana-arb-frankfurt.service"
