#!/bin/bash
exec > /tmp/probe_both.log 2>&1

echo "======================================================"
echo " AllenHark RELAY (QUIC/UDP + HTTPS) — 84.32.223.83"
echo "======================================================"
echo "--- ICMP RTT ---"
ping -c 10 -i 0.1 -W 1 84.32.223.83 | tail -2

echo "--- UDP port 4433 (QUIC) probe via bash /dev/udp ---"
# UDP has no handshake; we just send a dummy byte and check no ICMP unreachable comes back.
for i in 1 2 3; do
  echo -n "probe$i: "
  exec 3<>/dev/udp/84.32.223.83/4433 && echo "a" >&3 && echo "UDP_SEND_OK" && exec 3<&- && exec 3>&- || echo "UDP_FAIL"
done

echo "--- HTTPS endpoint (TLS handshake + HEAD) ---"
curl -sS -o /dev/null -w "http_code=%{http_code}  connect=%{time_connect}s  tls=%{time_appconnect}s  total=%{time_total}s\n" \
  --max-time 5 \
  -H "Authorization: Bearer ${ALLENHARK_API_KEY:?set ALLENHARK_API_KEY}" \
  -I https://relay.allenhark.com/
curl -sS -o /tmp/ah_root.html -w "GET /  http_code=%{http_code}\n" \
  --max-time 5 \
  -H "Authorization: Bearer ${ALLENHARK_API_KEY:?set ALLENHARK_API_KEY}" \
  https://relay.allenhark.com/ | head -5
echo "--- first 200 bytes of body ---"
head -c 200 /tmp/ah_root.html
echo

echo "======================================================"
echo " AllenHark gRPC YELLOWSTONE (TCP/h2c) — 84.32.223.12:10001"
echo "======================================================"
echo "--- ICMP RTT ---"
ping -c 10 -i 0.1 -W 1 84.32.223.12 | tail -2

echo "--- TCP handshake (5 tries) ---"
for i in 1 2 3 4 5; do
  /usr/bin/time -f "connect$i: %e s" bash -c "exec 3<>/dev/tcp/84.32.223.12/10001 && exec 3<&- && exec 3>&-" 2>&1
done

echo "======================================================"
echo " DONE"
echo "======================================================"
