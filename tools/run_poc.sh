#!/usr/bin/env bash
set -euo pipefail
REPO_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$REPO_DIR"
if [ -f "${SECRETS_ENV:-/home/ubuntu/secrets.env}" ]; then
  # shellcheck disable=SC1090
  source "${SECRETS_ENV:-/home/ubuntu/secrets.env}"
fi
export RUST_LOG="${RUST_LOG:-info}"
CONFIG="${1:-config_poc_fork.toml}"
exec timeout "${POC_TIMEOUT_SEC:-180}" "$REPO_DIR/target/release/solana-arb" "$CONFIG"
