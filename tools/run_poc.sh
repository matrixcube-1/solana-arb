#!/usr/bin/env bash
set -euo pipefail
REPO_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$REPO_DIR"
if [ ! -f "$REPO_DIR/decimals_store.tsv" ] && [ -f "$REPO_DIR/decimals_store.seed.tsv" ]; then
  cp "$REPO_DIR/decimals_store.seed.tsv" "$REPO_DIR/decimals_store.tsv"
fi
CONFIG="${1:-config_poc_fork.toml}"
KP_FILE=$(python3 - "$CONFIG" <<'PY' 2>/dev/null || echo ""
import sys, tomllib
with open(sys.argv[1], "rb") as f:
    d = tomllib.load(f)
if d.get("execution", {}).get("dry_run", True):
    print(d.get("wallet", {}).get("keypair_path", ""))
PY
)
if [ -n "$KP_FILE" ] && [ ! -f "$KP_FILE" ] && [[ "$KP_FILE" != "~"* ]]; then
  if command -v solana-keygen >/dev/null 2>&1; then
    solana-keygen new --no-bip39-passphrase --silent --outfile "$KP_FILE"
  elif command -v openssl >/dev/null 2>&1; then
    python3 - "$KP_FILE" <<'PY'
import json, os, subprocess, tempfile, sys
out = sys.argv[1]
with tempfile.NamedTemporaryFile(delete=False) as tf:
    p = tf.name
try:
    subprocess.check_call(["openssl", "genpkey", "-algorithm", "ed25519", "-outform", "DER", "-out", p], stderr=subprocess.DEVNULL)
    priv = open(p, "rb").read()
    pub = subprocess.check_output(["openssl", "pkey", "-inform", "DER", "-in", p, "-pubout", "-outform", "DER"], stderr=subprocess.DEVNULL)
    kp = list(priv[-32:] + pub[-32:])
    assert len(kp) == 64
    fd = os.open(out, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
    with os.fdopen(fd, "w") as wf:
        json.dump(kp, wf)
finally:
    if os.path.exists(p):
        os.unlink(p)
PY
  fi
fi
if [ -f "${SECRETS_ENV:-/home/ubuntu/secrets.env}" ]; then
  # shellcheck disable=SC1090
  source "${SECRETS_ENV:-/home/ubuntu/secrets.env}"
fi
export RUST_LOG="${RUST_LOG:-info}"
exec timeout "${POC_TIMEOUT_SEC:-180}" "$REPO_DIR/target/release/solana-arb" "$CONFIG"
