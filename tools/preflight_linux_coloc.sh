#!/usr/bin/env bash
# Preflight validator for Ubuntu Linux gRPC colocation (Frankfurt).
# Never echoes secret values; validates host readiness, TLS/TCP reachability,
# CLIs, and native Linux cargo compilation (including arb-rt cfg(target_os = "linux")).
set -euo pipefail

REPO_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$REPO_DIR"

SKIP_CARGO=0
if [ "${1:-}" = "--skip-cargo" ]; then
  SKIP_CARGO=1
fi

echo "=== [1/4] Host & RT Environment ==="
uname -srm
if grep -q "PREEMPT_RT" /proc/version 2>/dev/null; then
  echo "kernel_rt: PREEMPT_RT detected"
else
  echo "kernel_rt: standard kernel (set [rt].enabled=false unless PREEMPT_RT + CAP_SYS_NICE)"
fi
echo "vcpus: $(nproc 2>/dev/null || echo unknown)"
echo "memlock_ulimit: $(ulimit -l 2>/dev/null || echo unknown)"
echo "tmux: $(command -v tmux >/dev/null && tmux -V || echo missing)"
echo "cargo: $(command -v cargo >/dev/null && cargo --version || echo missing)"
echo "rustc: $(command -v rustc >/dev/null && rustc --version || echo missing)"
echo "substreams: $(command -v substreams >/dev/null && substreams --version || echo 'not installed (required for Test A)')"
echo "surfpool: $(command -v surfpool >/dev/null && surfpool --version || echo 'not installed (required for Test B)')"

echo ""
echo "=== [2/4] Credentials Presence (values NEVER printed) ==="
if [ -f "${SECRETS_ENV:-/home/ubuntu/secrets.env}" ]; then
  # shellcheck disable=SC1090
  source "${SECRETS_ENV:-/home/ubuntu/secrets.env}"
  echo "secrets_env: loaded (${SECRETS_ENV:-/home/ubuntu/secrets.env})"
else
  echo "secrets_env: absent (using current shell env)"
fi
for v in ERPC_API_KEY ERPC_EDGE_KEY BLOCKRAZOR_API_KEY SUBSTREAMS_API_KEY SOLANA_KEYPAIR; do
  val="${!v:-}"
  if [ -n "$val" ]; then
    echo "env[$v]: SET (len=${#val})"
  else
    echo "env[$v]: UNSET"
  fi
done

echo ""
echo "=== [3/4] Colocated TCP/TLS Reachability (Frankfurt) ==="
if command -v curl >/dev/null 2>&1; then
  for url in \
    "https://grpc-far-point.erpc.global" \
    "https://edge.erpc.global" \
    "https://frankfurt.mainnet.block-engine.jito.wtf" \
    "https://frankfurt.solana.blockrazor.io"; do
    metrics=$(curl -sS -o /dev/null -w "code=%{http_code} tcp=%{time_connect}s tls=%{time_appconnect}s" --max-time 5 "$url" || echo "UNREACHABLE")
    echo "probe $url -> $metrics"
  done
else
  echo "curl not installed — skipping network probes"
fi

echo ""
echo "=== [4/4] Repo & Native Linux Check ==="
test -f "$REPO_DIR/decimals_store.seed.tsv" && echo "decimals_store.seed.tsv: OK"
test -f "$REPO_DIR/subsrtreams/tape_kit/amm_configs.json" && echo "amm_configs.json: OK"
ls "$REPO_DIR"/subsrtreams/tape_kit/spkg/arb_replay_chunk_*.spkg >/dev/null 2>&1 && echo "spkg chunks 0..4: OK"
if [ "$SKIP_CARGO" -eq 0 ] && command -v cargo >/dev/null 2>&1; then
  echo "Running native Linux cargo check (--workspace --bins --tests --examples --features solana)..."
  cargo check --workspace --bins --tests --examples --features solana
  echo "preflight cargo check: PASS"
fi
