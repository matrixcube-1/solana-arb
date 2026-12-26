#!/usr/bin/env bash
# ==============================================================================
# DEPRECATED SHIM: scripts/linux_kolibrio_preflight.sh
# Kolibrio OFA / Jito / BlockRazor rails are disabled in the Pure-ERPC Frankfurt
# architecture. This shim forwards directly to `scripts/linux_erpc_preflight.sh`.
# ==============================================================================
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
echo "[DEPRECATED] scripts/linux_kolibrio_preflight.sh -> forwarding to scripts/linux_erpc_preflight.sh" >&2
exec bash "${SCRIPT_DIR}/linux_erpc_preflight.sh" "$@"
