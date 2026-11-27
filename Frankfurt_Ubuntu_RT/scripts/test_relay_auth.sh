#!/bin/bash
exec > /tmp/relay_auth.log 2>&1
KEY="${ALLENHARK_API_KEY:?set ALLENHARK_API_KEY}"
URL="https://relay.allenhark.com/v1/sendTx"

echo "=== POST $URL with valid api-key, invalid tx body ==="
echo "Expected: 4xx with JSON describing the invalid tx body"
echo "   (proves auth passes; error is logical, not authentication)"
echo
curl -sS -w "\nhttp_code=%{http_code}  connect=%{time_connect}s  tls=%{time_appconnect}s  total=%{time_total}s\n" \
  --max-time 5 \
  -X POST "$URL" \
  -H "Content-Type: application/json" \
  -H "x-api-key: $KEY" \
  -d '{"tx":"AA==","simulate":false}'
echo

echo "=== POST with WRONG api-key (sanity: should be 401/403) ==="
curl -sS -w "\nhttp_code=%{http_code}\n" \
  --max-time 5 \
  -X POST "$URL" \
  -H "Content-Type: application/json" \
  -H "x-api-key: wrong_key_xxx" \
  -d '{"tx":"AA==","simulate":false}'
echo

echo "=== POST with NO api-key (should be 401/403) ==="
curl -sS -w "\nhttp_code=%{http_code}\n" \
  --max-time 5 \
  -X POST "$URL" \
  -H "Content-Type: application/json" \
  -d '{"tx":"AA==","simulate":false}'
