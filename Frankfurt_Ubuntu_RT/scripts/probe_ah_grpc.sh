#!/bin/bash
echo "=== PING 84.32.223.12 ==="
ping -c 10 -i 0.1 -W 1 84.32.223.12 | tail -2
echo "=== TCP :10001 reachability ==="
for i in 1 2 3; do
  timeout 2 bash -c "cat </dev/tcp/84.32.223.12/10001 >/dev/null 2>&1 &
  sleep 0.3; kill %1 2>/dev/null" && echo "connect $i: OK" || echo "connect $i: ?"
done
echo "=== TCP connect latency (ncat) ==="
for i in 1 2 3 4 5; do
  /usr/bin/time -f "connect$i: %e s" bash -c "exec 3<>/dev/tcp/84.32.223.12/10001 && exec 3<&- && exec 3>&-" 2>&1
done
echo "=== DNS ==="
dig +short grpc.allenhark.com A 2>&1
dig +short relay.allenhark.com A 2>&1
