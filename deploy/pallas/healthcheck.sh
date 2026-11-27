#!/usr/bin/env bash
# ==============================================================================
# healthcheck.sh — Loopback Ops Readiness Probe for OKX Pallas (:9100)
# ==============================================================================
# Queries METRICS_PORT (default http://127.0.0.1:9100):
#   1. GET /health  (200 = process alive)
#   2. GET /ready   (200 = gRPC/pool cache synced; 503 = warming up)
#   3. GET /status  (200 = slot & pool diagnostics)
#
# NOTE: Health endpoints live on :9100 (METRICS_PORT), NOT :8080 (Business API)!
# Security: Never prints unmasked URLs or error payloads containing api-key/token.
# ==============================================================================
set -euo pipefail

PALLAS_OPS_URL="${PALLAS_OPS_URL:-http://127.0.0.1:9100}"
PALLAS_OPS_URL="${PALLAS_OPS_URL%/}"
PALLAS_TIMEOUT_SECS="${PALLAS_TIMEOUT_SECS:-3}"

redact_stream() {
    sed -E \
        -e 's#(://[^:/@[:space:]]+:)[^@[:space:]]+@#\1<REDACTED>@#g' \
        -e 's/([Aa][Pp][Ii][-_]?[Kk][Ee][Yy]|[Xx][-_]?[Aa][Pp][Ii][-_]?[Kk][Ee][Yy]|[Xx]?[-_]?[Tt][Oo][Kk][Ee][Nn]|[Ss][Ee][Cc][Rr][Ee][Tt]|[Pp][Aa][Ss][Ss][Pp][Hh][Rr][Aa][Ss][Ee]|[Pp][Aa][Ss][Ss][Ww][Oo][Rr][Dd])([=:][[:space:]]*["'\'']?)[^]&"'\''[:space:],;)}]+/\1\2<REDACTED>/g'
}

safe_print() {
    printf '%s\n' "$*" | redact_stream
}

safe_err() {
    printf '%s\n' "$*" | redact_stream >&2
}

# Hard block forbidden legacy endpoint IP
case "${PALLAS_OPS_URL}" in
    *104.238.181.77*)
        safe_err "[healthcheck] FAIL: Refusing to contact forbidden host in PALLAS_OPS_URL"
        exit 2
        ;;
esac

probe_endpoint() {
    local path="$1"
    local url="${PALLAS_OPS_URL}${path}"
    local raw_out=""
    local http_code="000"

    if raw_out="$(curl --silent --show-error \
        --max-time "${PALLAS_TIMEOUT_SECS}" \
        --connect-timeout "${PALLAS_TIMEOUT_SECS}" \
        --write-out $'\n%{http_code}' \
        "${url}" 2>&1)"; then
        :
    else
        local curl_rc=$?
        local err_msg
        err_msg="$(printf '%s' "${raw_out}" | tr '\r\n' '  ' | redact_stream)"
        safe_err "[healthcheck] FAIL ${path}: curl exit=${curl_rc} (${err_msg})"
        return 1
    fi

    http_code="$(printf '%s\n' "${raw_out}" | tail -n 1 | tr -d '\r[:space:]')"
    local body_snippet
    body_snippet="$(printf '%s\n' "${raw_out}" | sed '$d' | head -c 300 | tr '\r\n' '  ' | redact_stream)"

    if [ "${http_code}" != "200" ]; then
        if [ "${path}" = "/ready" ] && [ "${http_code}" = "503" ]; then
            safe_err "[healthcheck] WARMING ${path}: HTTP 503 (pool cache / gRPC stream not yet synced) body=${body_snippet}"
        else
            safe_err "[healthcheck] FAIL ${path}: HTTP ${http_code} body=${body_snippet}"
        fi
        return 1
    fi

    LAST_BODY_SNIPPET="${body_snippet}"
    return 0
}

LAST_BODY_SNIPPET=""

probe_endpoint "/health"
safe_print "[healthcheck] OK /health (HTTP 200)"

probe_endpoint "/ready"
safe_print "[healthcheck] OK /ready  (HTTP 200 — synced)"

probe_endpoint "/status"
if [ -z "${LAST_BODY_SNIPPET//[[:space:]]/}" ]; then
    safe_err "[healthcheck] FAIL /status: HTTP 200 but empty response body"
    exit 1
fi
safe_print "[healthcheck] OK /status (HTTP 200) summary=${LAST_BODY_SNIPPET}"
safe_print "[healthcheck] PASS ops_url=${PALLAS_OPS_URL}"
