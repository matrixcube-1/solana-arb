#!/bin/bash
# Diagnostic complet de connectivité AllenHark depuis Frankfurt
echo "=== MY_PUBLIC_IP ==="
curl -s -4 ifconfig.me
echo
echo "=== DNS_RESOLVE ==="
getent hosts relay.allenhark.com

echo "=== TCP_TESTS ==="
for HP in 84.32.223.83:4433 84.32.223.12:10001 84.32.223.12:10000 84.32.223.12:443 84.32.223.83:443 84.32.223.83:10001 84.32.223.12:80 84.32.223.83:80; do
    H=$(echo "$HP" | cut -d: -f1)
    P=$(echo "$HP" | cut -d: -f2)
    printf '%-30s ' "$HP"
    timeout 3 bash -c "echo > /dev/tcp/$H/$P" 2>/dev/null && echo OPEN || echo REFUSED
done

echo "=== UDP_QUIC_4433 ==="
timeout 3 nc -zuv 84.32.223.83 4433 2>&1

echo "=== HTTPS_RELAY ==="
curl -sI --max-time 5 https://relay.allenhark.com 2>&1 | head -8

echo "=== GRPC_HTTP2_84.32.223.12:10001 ==="
curl -sIv --max-time 5 --http2-prior-knowledge http://84.32.223.12:10001 2>&1 | tail -12

echo "=== PING_223.12 ==="
ping -c 3 -W 2 84.32.223.12 2>&1 | tail -4
echo "=== PING_223.83 ==="
ping -c 3 -W 2 84.32.223.83 2>&1 | tail -4

echo "=== TRACEROUTE_223.12 (max 8 hops) ==="
which traceroute >/dev/null 2>&1 && timeout 15 traceroute -m 8 -w 2 84.32.223.12 2>&1 | head -10 || echo "traceroute not installed"

echo "=== AWS_SG_8001_INBOUND (info only) ==="
echo "Outbound only check needed for client-side gRPC connect (we initiate the connection)."
