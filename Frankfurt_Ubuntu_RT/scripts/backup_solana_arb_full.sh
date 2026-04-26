#!/bin/bash
# Backup complet état runtime Frankfurt :
# - /opt/solana-arb (sources + configs + keypair, sans target)
# - /tmp/jx_m4_*.log (run logs récents)
# - /tmp/*.sh (scripts ops)
# - /etc/sysctl.d/99-* (RT tuning si présent)
# - ~/.bashrc
set -e
DATE=$(date +%Y-%m-%d_%H%M)
STAGING=/tmp/backup_staging_${DATE}
BACKUP=/tmp/solana-arb-FULL-backup-${DATE}.tar.gz

rm -rf "$STAGING" "$BACKUP"
mkdir -p "$STAGING"

# 1. Sources + configs + keypair (sans build artifacts)
mkdir -p "$STAGING/opt"
cp -r /opt/solana-arb "$STAGING/opt/" 2>/dev/null
rm -rf "$STAGING/opt/solana-arb/target" 2>/dev/null
rm -rf "$STAGING/opt/solana-arb/test-validator" 2>/dev/null
rm -rf "$STAGING/opt/solana-arb/test-ledger" 2>/dev/null
rm -f "$STAGING/opt/solana-arb"/*.log 2>/dev/null
rm -f "$STAGING/opt/solana-arb"/build* 2>/dev/null

# 2. Run logs récents (au cas où ils dépasseraient 50 MB on les coupe)
mkdir -p "$STAGING/runtime_logs"
for f in /tmp/jx_m4_run.log /tmp/jx_m4_tests.log /tmp/jx_m4_*.txt; do
    if [ -f "$f" ]; then
        # Copy si <50MB, sinon tail dernières 5000 lignes
        SZ=$(stat -c %s "$f" 2>/dev/null)
        if [ "${SZ:-0}" -lt 52428800 ]; then
            cp "$f" "$STAGING/runtime_logs/"
        else
            tail -5000 "$f" > "$STAGING/runtime_logs/$(basename $f).tail-5000"
        fi
    fi
done

# 3. Scripts ops
mkdir -p "$STAGING/scripts"
cp /tmp/launch.sh "$STAGING/scripts/" 2>/dev/null || true
cp /tmp/poll.sh "$STAGING/scripts/" 2>/dev/null || true
cp /tmp/backup.sh "$STAGING/scripts/" 2>/dev/null || true

# 4. RT system tuning
mkdir -p "$STAGING/system"
cp -r /etc/sysctl.d "$STAGING/system/" 2>/dev/null || true
cp /etc/systemd/system/*.service "$STAGING/system/" 2>/dev/null || true
cp ~/.bashrc "$STAGING/system/bashrc" 2>/dev/null || true
cp /etc/security/limits.d/*.conf "$STAGING/system/" 2>/dev/null || true
[ -f /proc/cmdline ] && cp /proc/cmdline "$STAGING/system/cmdline.txt"
uname -r > "$STAGING/system/uname-r.txt"
ls /sys/devices/system/cpu/isolated > "$STAGING/system/isolcpus_check.txt" 2>/dev/null || true
cat /sys/devices/system/cpu/isolated > "$STAGING/system/isolated_cpus.txt" 2>/dev/null || true

# 5. Manifest
cat > "$STAGING/MANIFEST.txt" <<EOF
Backup created: $(date)
Hostname: $(hostname)
Kernel: $(uname -r)
Uptime: $(uptime -p)
Disk usage: $(df -h / | tail -1)

Contents:
- opt/solana-arb/    : sources + configs + keypair (sans target)
- runtime_logs/      : /tmp/jx_m4_*.log
- scripts/           : ops scripts (launch, poll, backup)
- system/            : RT tuning (sysctl.d, systemd units, bashrc, cmdline)

JX/M4 dry-run boot validated 2026-04-26 18:27-18:37 UTC.
gRPC AllenHark resolved: http://185.191.118.175:10001
EOF

# 6. Tarball
cd /tmp
tar czf "$BACKUP" "$(basename $STAGING)/"

# 7. Cleanup staging
rm -rf "$STAGING"

# 8. Report
echo "=== BACKUP_RESULT ==="
ls -lh "$BACKUP"
echo "=== HASH ==="
sha256sum "$BACKUP" | cut -d' ' -f1
echo "=== FILE_COUNT ==="
tar -tzf "$BACKUP" | wc -l
echo "=== TOP_LEVEL ==="
tar -tzf "$BACKUP" | head -5
echo "=== BACKUP_PATH ==="
echo "$BACKUP"
