#!/bin/bash
# Quick port scan on 84.32.223.12 to find the actual gRPC Geyser service
# Test ports: around 10001, Yellowstone defaults (50051), common HTTP (443, 8080, 9090)
HOST=${1:-84.32.223.12}
PORTS="80 443 8080 9000 9090 9091 9999 10000 10001 10002 10003 10100 10443 50051 50052"
echo "=== Port scan $HOST ==="
for p in $PORTS; do
    result=$(nc -zv -w 2 "$HOST" "$p" 2>&1)
    if echo "$result" | grep -q "succeeded\|open"; then
        echo "[ OPEN ]  $HOST:$p"
    fi
done
echo "=== done ==="
