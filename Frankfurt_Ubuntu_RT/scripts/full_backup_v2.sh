#!/bin/bash
# Full Frankfurt Ubuntu RT backup v2 — 2026-04-21
# Reproducibility-grade: enough to rebuild the same instance elsewhere.
# Tarballs critical paths + inventories runtime config + AWS metadata.
#
# Output: /tmp/frankfurt-full-backup-<UTCTS>.tar.gz
set -e
DATE=$(date -u +%Y%m%d-%H%M%S)
OUT=/tmp/frankfurt-full-$DATE
FINAL="/tmp/frankfurt-full-$DATE.tar.gz"
mkdir -p "$OUT" "$OUT/inventory"

echo "=== Frankfurt Ubuntu RT full backup — $DATE UTC ==="
echo "Staging dir: $OUT"
date

# ───────────────────── 1) Codebase ─────────────────────
echo "[1/10] /opt/solana-arb (code only, no target/)"
sudo tar czf "$OUT/opt-solana-arb.tar.gz" \
  --exclude='opt/solana-arb/target' \
  --exclude='opt/solana-arb/**/target' \
  --exclude='opt/solana-arb/.git/objects/pack' \
  --exclude='opt/solana-arb/**/*.rlib' \
  --exclude='opt/solana-arb/**/*.rmeta' \
  -C / opt/solana-arb 2>/dev/null || true

# ───────────────────── 2) Config files ─────────────────────
echo "[2/10] /etc (configs, sysctl, systemd units)"
sudo tar czf "$OUT/etc.tar.gz" -C / etc 2>/dev/null || true

echo "[3/10] /boot (kernel config for RT)"
sudo tar czf "$OUT/boot.tar.gz" -C / boot 2>/dev/null || true

# ───────────────────── 4) User home ─────────────────────
echo "[4/10] /home/ubuntu (wallets, bash, solana CLI)"
sudo tar czf "$OUT/home-ubuntu.tar.gz" \
  --exclude='home/ubuntu/.cargo/registry' \
  --exclude='home/ubuntu/.cargo/git' \
  --exclude='home/ubuntu/.rustup/toolchains/*/share' \
  --exclude='home/ubuntu/.rustup/toolchains/*/lib/rustlib' \
  -C / home/ubuntu 2>/dev/null || true

echo "[5/10] /root"
sudo tar czf "$OUT/root.tar.gz" -C / root 2>/dev/null || true

# ───────────────────── 6) Logs ─────────────────────
echo "[6/10] /tmp logs + /var/log/syslog"
sudo mkdir -p "$OUT/logs"
for f in /tmp/shreds_deploy.log /tmp/decoder_deploy.log /tmp/sync_run.log \
         /tmp/bot_keepalive_10min.log /tmp/bot_postbuild.log \
         /tmp/rebuild_p37_p35.log /tmp/rebuild_pumpswap.log ; do
  sudo cp -f "$f" "$OUT/logs/" 2>/dev/null || true
done
sudo cp -f /var/log/syslog "$OUT/logs/" 2>/dev/null || true
sudo cp -f /var/log/kern.log "$OUT/logs/" 2>/dev/null || true

# ───────────────────── 7) Runtime inventory ─────────────────────
echo "[7/10] Runtime inventory (system-info.txt)"
{
  echo "### Timestamp"; date -u
  echo ; echo "### uname"; uname -a
  echo ; echo "### /proc/cmdline"; cat /proc/cmdline
  echo ; echo "### CPU isolation"; cat /sys/devices/system/cpu/isolated
  echo ; echo "### nohz_full"; cat /sys/devices/system/cpu/nohz_full 2>/dev/null || echo '(none)'
  echo ; echo "### HugePages"; grep -i huge /proc/meminfo
  echo ; echo "### sysctl shredstream"; sudo cat /etc/sysctl.d/99-shredstream.conf 2>/dev/null || echo '(missing)'
  echo ; echo "### sysctl live net.core"; sysctl net.core.rmem_max net.core.wmem_max net.core.netdev_max_backlog net.core.busy_poll 2>/dev/null
  echo ; echo "### sysctl live net.ipv4"; sysctl net.ipv4.tcp_congestion_control net.ipv4.tcp_fastopen 2>/dev/null
  echo ; echo "### disks"; df -h
  echo ; echo "### ip addr"; ip -br addr
  echo ; echo "### ip route"; ip -br route
  echo ; echo "### mounts"; mount | column -t
  echo ; echo "### memory"; free -h
  echo ; echo "### lscpu"; lscpu
  echo ; echo "### PTP device"; ls -la /dev/ptp0 2>/dev/null || echo '(no ptp)'
  echo ; echo "### chrony sources"; chronyc sources -v 2>/dev/null | head -30
} > "$OUT/inventory/system-info.txt" 2>&1

# ───────────────────── 8) Package / toolchain inventory ─────────────────────
echo "[8/10] Package + Rust toolchain inventory"
{
  echo "### apt installed (dpkg -l)"
  dpkg -l 2>/dev/null
} > "$OUT/inventory/dpkg-l.txt"

{
  echo "### snap list"
  snap list 2>/dev/null || echo '(no snap)'
  echo
  echo "### cargo --version"
  cargo --version 2>/dev/null || echo '(no cargo for this user)'
  echo
  echo "### rustc --version"
  rustc --version 2>/dev/null || echo '(no rustc for this user)'
  echo
  echo "### rustup show (ubuntu)"
  sudo -u ubuntu bash -lc 'rustup show 2>&1' || echo '(no rustup)'
  echo
  echo "### solana --version"
  sudo -u ubuntu bash -lc 'solana --version 2>&1' || echo '(no solana)'
} > "$OUT/inventory/toolchains.txt" 2>&1

# ───────────────────── 9) Services + crontab + iptables ─────────────────────
echo "[9/10] Systemd, crontab, iptables snapshot"
{
  echo "### Enabled units"
  systemctl list-unit-files --state=enabled
  echo
  echo "### Running services"
  systemctl list-units --type=service --state=running
  echo
  echo "### Failed units"
  systemctl --failed
  echo
  echo "### Custom unit files /etc/systemd/system/*.service"
  ls -la /etc/systemd/system/*.service 2>/dev/null | head -30
} > "$OUT/inventory/systemd.txt" 2>&1

{
  echo "### crontab -l (ubuntu)"
  sudo -u ubuntu crontab -l 2>&1 || echo '(no crontab for ubuntu)'
  echo
  echo "### crontab -l (root)"
  sudo crontab -l 2>&1 || echo '(no crontab for root)'
  echo
  echo "### /etc/cron.*"
  ls -R /etc/cron.* 2>/dev/null | head -60
} > "$OUT/inventory/crontab.txt" 2>&1

{
  echo "### iptables -L -n -v"
  sudo iptables -L -n -v 2>&1 || echo '(no iptables or no rules)'
  echo
  echo "### ss -tulnp"
  sudo ss -tulnp 2>&1 | head -40
} > "$OUT/inventory/network-rules.txt" 2>&1

# ───────────────────── 10) AWS metadata (self-reproducibility) ─────────────────────
echo "[10/10] AWS instance metadata (for reproducibility)"
{
  TOKEN=$(curl -s -X PUT "http://169.254.169.254/latest/api/token" \
    -H "X-aws-ec2-metadata-token-ttl-seconds: 30" 2>/dev/null)
  if [ -n "$TOKEN" ]; then
    echo "### instance-id"
    curl -s -H "X-aws-ec2-metadata-token: $TOKEN" \
      http://169.254.169.254/latest/meta-data/instance-id
    echo
    echo "### instance-type"
    curl -s -H "X-aws-ec2-metadata-token: $TOKEN" \
      http://169.254.169.254/latest/meta-data/instance-type
    echo
    echo "### ami-id"
    curl -s -H "X-aws-ec2-metadata-token: $TOKEN" \
      http://169.254.169.254/latest/meta-data/ami-id
    echo
    echo "### placement/availability-zone"
    curl -s -H "X-aws-ec2-metadata-token: $TOKEN" \
      http://169.254.169.254/latest/meta-data/placement/availability-zone
    echo
    echo "### placement/group-name"
    curl -s -H "X-aws-ec2-metadata-token: $TOKEN" \
      http://169.254.169.254/latest/meta-data/placement/group-name 2>/dev/null || echo '(none)'
    echo
    echo "### public-ipv4"
    curl -s -H "X-aws-ec2-metadata-token: $TOKEN" \
      http://169.254.169.254/latest/meta-data/public-ipv4
    echo
    echo "### local-ipv4"
    curl -s -H "X-aws-ec2-metadata-token: $TOKEN" \
      http://169.254.169.254/latest/meta-data/local-ipv4
    echo
    echo "### security-groups"
    curl -s -H "X-aws-ec2-metadata-token: $TOKEN" \
      http://169.254.169.254/latest/meta-data/security-groups
    echo
  else
    echo '(no IMDSv2 token — not on AWS?)'
  fi
} > "$OUT/inventory/aws-metadata.txt" 2>&1

# Manifest + checksum
(
  cd "$OUT"
  find . -type f | sort > MANIFEST.txt
  sha256sum $(find . -type f -name '*.tar.gz') > CHECKSUMS.sha256 2>/dev/null || true
  du -sh ./* | sort -h > SIZES.txt
)

# Final archive (tarball of tarballs)
echo
echo "=== Building final archive ==="
cd /tmp
sudo tar czf "$FINAL" "frankfurt-full-$DATE"
sudo chown ubuntu:ubuntu "$FINAL"
sudo rm -rf "$OUT"
ls -lh "$FINAL"
sha256sum "$FINAL"
echo "BACKUP_FILE=$FINAL"
date
