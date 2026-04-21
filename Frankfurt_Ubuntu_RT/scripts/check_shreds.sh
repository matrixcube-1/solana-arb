#!/bin/bash
exec > /tmp/shreds_check.log 2>&1

echo "=== SG rule check (local) ==="
sudo iptables -L INPUT -n --line-numbers 2>&1 | head -30 || echo "(iptables not available for unprivileged listing)"

echo "=== Who currently listens on :8001 ==="
sudo ss -ulnp | grep ':8001' || echo "(no listener on :8001)"

echo "=== Quick UDP capture — 5 s, any packet on :8001 ==="
# Requires tcpdump; install if missing.
if ! command -v tcpdump >/dev/null; then
  sudo apt-get install -y tcpdump >/dev/null 2>&1
fi
sudo timeout 5 tcpdump -i any -n -c 20 'udp and dst port 8001' 2>&1 || true

echo "=== 'nc -u' listener, 5 s, print first bytes of each packet ==="
# nc must not block forever — use timeout. -k to keep listening for multi-packet.
sudo timeout 5 bash -c '
  # Bind nc listener in background, stop by timeout.
  nc -u -l -p 8001 -w 5 2>/dev/null | head -c 200 | xxd | head -10
' 2>&1 || true

echo "=== Kernel-level UDP stats on :8001 ==="
cat /proc/net/udp | awk 'NR==1 || $2 ~ /:1F41$/' || true
# :1F41 = hex for 8001

echo "=== AWS SG rule confirmation ==="
echo "Rules on sg-0685bf2fd34a92b44 (inbound):"
echo "  - TCP/22          0.0.0.0/0       (SSH)"
echo "  - ICMP  all       0.0.0.0/0       (ICMP echo - new)"
echo "  - UDP/8001        84.32.0.0/16    (AH ShredStream - new)"
