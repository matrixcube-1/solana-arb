#!/bin/bash
echo "=== PUBLIC IP (external echo) ==="
curl -s -4 https://checkip.amazonaws.com
echo

echo "=== EC2 METADATA IMDSv2 ==="
TOKEN=$(curl -s -X PUT "http://169.254.169.254/latest/api/token" -H "X-aws-ec2-metadata-token-ttl-seconds: 60")
echo -n "public-ipv4      : "; curl -s -H "X-aws-ec2-metadata-token: $TOKEN" http://169.254.169.254/latest/meta-data/public-ipv4; echo
echo -n "local-ipv4       : "; curl -s -H "X-aws-ec2-metadata-token: $TOKEN" http://169.254.169.254/latest/meta-data/local-ipv4; echo
echo -n "availability-zone: "; curl -s -H "X-aws-ec2-metadata-token: $TOKEN" http://169.254.169.254/latest/meta-data/placement/availability-zone; echo
echo -n "region           : "; curl -s -H "X-aws-ec2-metadata-token: $TOKEN" http://169.254.169.254/latest/meta-data/placement/region; echo
echo -n "instance-type    : "; curl -s -H "X-aws-ec2-metadata-token: $TOKEN" http://169.254.169.254/latest/meta-data/instance-type; echo
echo -n "instance-id      : "; curl -s -H "X-aws-ec2-metadata-token: $TOKEN" http://169.254.169.254/latest/meta-data/instance-id; echo
echo -n "mac              : "; curl -s -H "X-aws-ec2-metadata-token: $TOKEN" http://169.254.169.254/latest/meta-data/mac; echo

echo "=== ASN / WHOIS ==="
curl -s https://ipinfo.io/$(curl -s -4 https://checkip.amazonaws.com)/json 2>/dev/null

echo
echo "=== LISTENING PORTS (tcp+udp) ==="
sudo ss -tlnup | head -30

echo "=== UFW ==="
sudo ufw status verbose 2>/dev/null | head -20

echo "=== iptables INPUT ==="
sudo iptables -L INPUT -n -v 2>/dev/null | head -15

echo "=== Route to AllenHark relay ==="
ip route get 84.32.223.83
