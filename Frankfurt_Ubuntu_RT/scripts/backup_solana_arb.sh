#!/bin/bash
# Backup /opt/solana-arb sans target/test-validator/test-ledger/logs
set -e
DATE=$(date +%Y-%m-%d)
BACKUP=/tmp/solana-arb-backup-${DATE}.tar.gz

rm -f "$BACKUP"

cd /opt
tar czf "$BACKUP" \
    --exclude='solana-arb/target' \
    --exclude='solana-arb/test-validator' \
    --exclude='solana-arb/test-ledger' \
    --exclude='solana-arb/*.log' \
    --exclude='solana-arb/build*' \
    solana-arb/

echo "=== BACKUP_RESULT ==="
ls -lh "$BACKUP"
echo "=== HASH ==="
sha256sum "$BACKUP" | cut -d' ' -f1
echo "=== FILE_COUNT ==="
tar -tzf "$BACKUP" | wc -l
echo "=== BACKUP_PATH ==="
echo "$BACKUP"
