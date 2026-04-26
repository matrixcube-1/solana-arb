#!/bin/bash
# Probe gRPC : tester si .12:10001 (officiel) ou .83:10001 (autre) parlent gRPC HTTP/2
# avec le bon framing. Inclut un test "Subscribe" minimal Yellowstone.

echo "=== TEST 1 : TCP CONNECT  ==="
for HP in 84.32.223.12:10001 84.32.223.83:10001; do
    H=$(echo "$HP" | cut -d: -f1)
    P=$(echo "$HP" | cut -d: -f2)
    printf '%-30s ' "$HP"
    timeout 3 bash -c "echo > /dev/tcp/$H/$P" 2>/dev/null && echo "TCP_OPEN" || echo "TCP_REFUSED"
done

echo ""
echo "=== TEST 2 : HTTP/2 PRIOR KNOWLEDGE handshake ==="
for HP in 84.32.223.12:10001 84.32.223.83:10001; do
    echo "--- $HP ---"
    curl -sIv --max-time 5 --http2-prior-knowledge "http://$HP" 2>&1 | grep -E "^[*<>]|Connection|HTTP" | head -15
    echo ""
done

echo "=== TEST 3 : grpcurl reflection (if available) ==="
if which grpcurl >/dev/null 2>&1; then
    for HP in 84.32.223.12:10001 84.32.223.83:10001; do
        echo "--- $HP ---"
        timeout 5 grpcurl -plaintext -max-time 4 "$HP" list 2>&1 | head -10
        echo ""
    done
else
    echo "grpcurl not installed; skipping"
fi

echo "=== TEST 4 : Reachability summary from this Frankfurt IP $(curl -s -4 ifconfig.me) ==="
echo "  84.32.223.12: ports tested → see above"
echo "  84.32.223.83: ports tested → see above"
