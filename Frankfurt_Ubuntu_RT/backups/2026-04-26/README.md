# Backup Linux RT — 2026-04-26

## Tarball

- **Fichier** : `solana-arb-FULL-backup-2026-04-26_1858.tar.gz`
- **Taille** : 455 KB
- **SHA256** : `F8EFD9F4FB3DFA43A41CB16D2042844814BC88ED23830E01435ADF3A2FA47083`
- **Source** : `ubuntu@18.199.22.32:/opt/solana-arb` + `/tmp/jx_m4_*.log` + `/etc/sysctl.d/` + `/etc/systemd/system/*.service`
- **Date capture** : 2026-04-26 18:58 UTC+02:00 (post run JX/M4 dry-run 10 min)
- **167 fichiers** dans le tarball

## Contenu

```
backup_staging_2026-04-26_1858/
├── MANIFEST.txt              # Date, hostname, kernel, contenu
├── opt/solana-arb/           # Sources runtime + configs + keypair
│   ├── Cargo.toml
│   ├── Cargo.lock
│   ├── STATUS.md
│   ├── src/                  # main.rs + libs (100K)
│   ├── crates/               # 11 crates runtime (824K)
│   ├── tests/                # tests intégration (108K)
│   ├── config.toml*          # configs prod + backups historiques
│   ├── config_localnet.toml  # config dry-run JX/M4 (gRPC AllenHark patché)
│   ├── config_frankfurt.toml
│   ├── config_tokyo.toml
│   ├── keypair.json          # localnet keypair (200 SOL airdrop)
│   └── shredstream.rs        # ⚠️ orphan file at root
├── runtime_logs/
│   ├── jx_m4_run.log         # 3 MB log du run 18:27-18:37 (boot, gRPC, brain)
│   └── jx_m4_tests.log       # cargo test --workspace --features solana (510+ PASS)
├── scripts/
│   ├── launch.sh             # Lance bot avec timeout 600s
│   ├── poll.sh               # Snapshot bot state (60s polling)
│   └── backup.sh             # Le script qui a généré ce tarball
└── system/
    ├── sysctl.d/             # RT tuning kernel
    ├── *.service             # systemd units
    ├── bashrc                # ~/.bashrc ubuntu
    ├── isolated_cpus.txt     # Confirmation isolcpus
    ├── cmdline.txt           # /proc/cmdline (kernel boot args)
    ├── uname-r.txt           # Version kernel
    └── *.conf                # /etc/security/limits.d/
```

## Restauration (procédure)

Pour restaurer ce backup sur une nouvelle instance Frankfurt RT :

```bash
# 1. Dézipper
cd /tmp
tar xzf solana-arb-FULL-backup-2026-04-26_1858.tar.gz

# 2. Restaurer source
sudo mkdir -p /opt
sudo cp -r backup_staging_*/opt/solana-arb /opt/
sudo chown -R ubuntu:ubuntu /opt/solana-arb

# 3. Rebuild binary
cd /opt/solana-arb
cargo build --release --features solana  # ~33 min sur r7i.xlarge

# 4. Restaurer configs system (RT tuning)
sudo cp backup_staging_*/system/*.service /etc/systemd/system/ 2>/dev/null
sudo cp backup_staging_*/system/sysctl.d/* /etc/sysctl.d/ 2>/dev/null
sudo systemctl daemon-reload

# 5. Reboot pour appliquer kernel cmdline (isolcpus, etc.)
# Voir backup_staging_*/system/cmdline.txt pour args attendus
```

## État référence au moment du backup

- **Bot status** : STOPPED (timeout naturel à 18:37:27)
- **Run précédent** : 600s sans panic, 0 stream broken, 329k+ pool updates parsés
- **Validation** : JX/M4 boot complet ✅, gRPC live ✅, brain tropical actif ✅
- **Pending** : `dry_signed=0` (pipeline post-tropical à débugger next session)
- **Tests Linux RT** : 510+ PASS / 0 FAIL (`cargo test --workspace --features solana`)
- **Disk** : 15/29 GB (51%)
- **Load** : ~7.78 (post-run, calme)

## Lien commit GitHub correspondant

Commit `4caab00` poussé sur `origin/main` :
```
[JX/M4 partial] Localnet boot validated + gRPC AllenHark resolved + 510 tests Linux RT
```

URL : https://github.com/matrixcube-1/solana-arb/commit/4caab00
