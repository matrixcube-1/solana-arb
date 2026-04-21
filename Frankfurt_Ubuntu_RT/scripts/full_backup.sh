#!/bin/bash
# Full Frankfurt Ubuntu RT backup — 2026-04-20
# Tarballs critical paths with sensible excludes and prints sizes.
set -e
DATE=$(date -u +%Y%m%d-%H%M)
OUT=/tmp/frankfurt-backup-$DATE
mkdir -p "$OUT"
cd /

# 1) Working codebase (without target/ and git objects)
sudo tar czf "$OUT/opt-solana-arb.tar.gz" \
  --exclude='opt/solana-arb/target' \
  --exclude='opt/solana-arb/**/target' \
  --exclude='opt/solana-arb/.git/objects/pack' \
  --exclude='opt/solana-arb/**/*.rlib' \
  --exclude='opt/solana-arb/**/*.rmeta' \
  opt/solana-arb 2>/dev/null || true

# 2) Source mirror from /tmp (our latest sync) — same excludes
sudo tar czf "$OUT/tmp-solana-arb-sync.tar.gz" \
  --exclude='tmp/solana-arb-sync/target' \
  --exclude='tmp/solana-arb-sync/**/target' \
  tmp/solana-arb-sync 2>/dev/null || true

# 3) /etc (configs, sysctl, systemd)
sudo tar czf "$OUT/etc.tar.gz" etc 2>/dev/null || true

# 4) /home/ubuntu (user configs, bash history, solana wallet — careful: private key included)
sudo tar czf "$OUT/home-ubuntu.tar.gz" \
  --exclude='home/ubuntu/.cargo/registry' \
  --exclude='home/ubuntu/.cargo/git' \
  --exclude='home/ubuntu/.rustup' \
  home/ubuntu 2>/dev/null || true

# 5) /root selective
sudo tar czf "$OUT/root.tar.gz" root 2>/dev/null || true

# 6) Recent logs we care about
sudo mkdir -p "$OUT/logs"
sudo cp -f /tmp/shreds_deploy.log /tmp/decoder_deploy.log /tmp/sync_run.log "$OUT/logs/" 2>/dev/null || true

# 7) Snapshots kernel/runtime info
{
  echo "=== uname ==="
  uname -a
  echo "=== kernel cmdline ==="
  cat /proc/cmdline
  echo "=== isolcpus ==="
  cat /sys/devices/system/cpu/isolated
  echo "=== hugepages ==="
  cat /proc/meminfo | grep -i huge
  echo "=== sysctl shredstream ==="
  sudo cat /etc/sysctl.d/99-shredstream.conf 2>/dev/null || echo 'no shredstream sysctl'
  echo "=== rmem/wmem live ==="
  sysctl net.core.rmem_max net.core.wmem_max net.core.netdev_max_backlog
  echo "=== services ==="
  systemctl list-unit-files --state=enabled 2>/dev/null | head -40
  echo "=== disk ==="
  df -h
  echo "=== ip addr ==="
  ip -br addr
} > "$OUT/system-info.txt" 2>&1

# Build final tarball of tarballs
cd /tmp
sudo tar czf "/tmp/frankfurt-backup-$DATE.tar.gz" "frankfurt-backup-$DATE"
sudo rm -rf "$OUT"

ls -lh "/tmp/frankfurt-backup-$DATE.tar.gz"
echo "BACKUP_FILE=/tmp/frankfurt-backup-$DATE.tar.gz"
