#!/usr/bin/env bash
set -euo pipefail
REPO_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$REPO_DIR"
CONFIG="${1:-config_shadow_frankfurt.toml}"
mkdir -p "$REPO_DIR/logs"
LOG="$REPO_DIR/logs/soak_$(date +%Y%m%d_%H%M).log"
if [ -f "${SECRETS_ENV:-/home/ubuntu/secrets.env}" ]; then
  # shellcheck disable=SC1090
  source "${SECRETS_ENV:-/home/ubuntu/secrets.env}"
fi
tmux kill-session -t engine 2>/dev/null || true
tmux new-session -d -s engine "cd '$REPO_DIR' && RUST_LOG=info '$REPO_DIR/target/release/solana-arb' '$CONFIG' 2>&1 | tee '$LOG'"
echo "engine started ($CONFIG), log: $LOG"
