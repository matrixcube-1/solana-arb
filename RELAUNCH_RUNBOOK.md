# Runbook de Relance — Solana Multi-DEX Atomic Arbitrage (`v0.1.0`)

Ce guide permet de redéployer et relancer le bot en quelques minutes sur n'importe quel nouveau serveur Linux Ubuntu (ex. Francfort `x86_64`), après suppression de l'ancienne VM.

---

## 0. Relance Express — Moteur `frankfurt_b2b_engine` (`0-ULP` `< 2 ms` + Kolibrio OFA + ShredStream)

### Sauvegarde locale hors Git (`C:\Users\EVROSIS\.config\solana-arb-backup\frankfurt-b2b-2026-12-09\`)
Avant suppression de la VM de Francfort, les fichiers de production ont été sauvegardés sur ce PC Windows (strictement hors Git) :
- `frankfurt_solver_keypair.json` — Wallet principal (`CBgNSpqFjErBgrQqePgeabtjpVYd4pJ3AYB8Tw2LGrKw`, ~`0,1117 SOL` + autorité de l'ALT `ChgZaqCPD3PTvxaEQrWdAoRdYEwgg6DsUXFpxmLrZ3Lh`)
- `env` — Clés API (`ERPC_API_KEY`, `ERPC_EDGE_KEY`, `THEGRAPH_TOKEN_API_JWT`, `SOLANA_KEYPAIR`)
- `kolibrio.toml` — Configuration Stage-2 active (`simgate_min_slot_retry_ms`, `shredstream_endpoint`, `pumpswap`, etc.)
- `alt_tables.txt` & `decimals_store.tsv` — Tables ALT chaudes et cache décimales SPL
- `logs/` — Journaux `trades_b2b_wal.jsonl`, `trades_b2b_sqlite.sql` et `b2b_universe_snapshot.json`

### Provisionnement & compilation `--locked` sur un nouveau serveur Ubuntu (22.04 / 24.04 x86_64)
```bash
git clone https://github.com/matrixcube-1/solana-arb.git /opt/solana-arb
cd /opt/solana-arb
bash deploy/frankfurt-b2b/install_ubuntu_frankfurt.sh
```
Puis depuis PowerShell Windows (remplacer `<NEW_IP>`) pour restaurer clés, env, config et ALT :
```powershell
$vault = "C:\Users\EVROSIS\.config\solana-arb-backup\frankfurt-b2b-2026-12-09"
scp "$vault\frankfurt_solver_keypair.json" ubuntu@<NEW_IP>:/etc/solana-arb/frankfurt_solver_keypair.json
scp "$vault\env" ubuntu@<NEW_IP>:/etc/solana-arb/env
scp "$vault\kolibrio.toml" ubuntu@<NEW_IP>:/etc/solana-arb/kolibrio.toml
scp "$vault\alt_tables.txt" ubuntu@<NEW_IP>:/var/lib/solana-arb/alt_tables.txt
scp "$vault\decimals_store.tsv" ubuntu@<NEW_IP>:/opt/solana-arb/decimals_store.tsv
ssh ubuntu@<NEW_IP> "chmod 600 /etc/solana-arb/frankfurt_solver_keypair.json /etc/solana-arb/env && chmod 640 /etc/solana-arb/kolibrio.toml"
```
Ensuite sur la VM Linux :
1. Mettre à jour la **whitelist IP** eRPC (`grpc-fra1-1.erpc.global`, `shreds-fra6-1.erpc.global`, `edge.erpc.global` / endpoint illimité) avec `<NEW_IP>`.
2. Exécuter le pré-vol complet :
   ```bash
   set -a && source /etc/solana-arb/env && set +a
   bash scripts/linux_kolibrio_preflight.sh /etc/solana-arb/kolibrio.toml
   ```
3. Démarrer et observer :
   ```bash
   sudo systemctl enable --now solana-arb-frankfurt.service
   sudo journalctl -u solana-arb-frankfurt.service -f
   ```

---

## 1. Fichiers locaux sauvegardés sur ce PC Windows (hors Git, héritage Canary)

Avant l'arrêt de la VM de Francfort, tous les fichiers privés et d'état ont été sauvegardés localement hors Git dans :
- `C:\Users\EVROSIS\.config\solana-arb-backup\micro_canary_kp.json` — Wallet canary (`HNZT1MmhRzetvtaUZ8h2cbBcD618GuYeABxVDTsPNfqq`, ~`0.032445 SOL` + autorité des 2 ALTs `2ByuMi1Hh8bKZB2ZJh7U7KYHbVcoMskmwfdjZkSnnqE8` et `7mM2D8s9ePFqUATSNK3E5xQCJmTsj2LsndfwEQCbVWk5`)
- `C:\Users\EVROSIS\.config\solana-arb-backup\secrets.env` — Variables `ERPC_EDGE_KEY`, `BLOCKRAZOR_API_KEY`, `SUBSTREAMS_API_KEY`
- `C:\Users\EVROSIS\.config\solana-arb-backup\risk_state_micro_canary.json` & `risk_state_micro_canary.alts.json`
- `C:\Users\EVROSIS\.config\solana-arb-backup\capture_journal_20261204.jsonl` — Journal JSONL de la session d'observation
- `C:\Users\EVROSIS\OneDrive\Desktop\solana-arb\decimals_store.tsv` — Cache des 680 décimales SPL vérifiées (0 crédit RPC au démarrage)
- `C:\Users\EVROSIS\OneDrive\Desktop\solana-arb\config_live_micro_canary.toml` — Configuration prête à l'emploi (sans secret en clair)

> **Important (IP Whitelist eRPC)** : si votre abonnement Geyser `grpc-fra1-1.erpc.global` utilise le filtrage par IP, pensez à déclarer la nouvelle IP publique du nouveau serveur Linux dans le dashboard eRPC (ou à renseigner `ERPC_API_KEY` dans `secrets.env`).

---

## 2. Provisionnement d'un nouveau serveur Ubuntu (22.04 / 24.04)

```bash
# 1. Dépendances système + Rust stable
sudo apt-get update && sudo apt-get install -y build-essential pkg-config libssl-dev cmake clang git python3
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
source "$HOME/.cargo/env"

# 2. Cloner le dépôt GitHub
git clone https://github.com/matrixcube-1/solana-arb.git ~/solana-arb
cd ~/solana-arb

# 3. Compiler les binaires de production (LTO fat + feature solana)
cargo build --release --features solana --bin solana-arb --bin forensic_replay
```

---

## 3. Restauration des clés et de la configuration depuis Windows

Depuis PowerShell sur votre PC Windows (remplacer `<NEW_IP>`) :

```powershell
ssh ubuntu@<NEW_IP> "mkdir -p ~/.config/solana ~/solana-arb && chmod 700 ~/.config/solana"
scp C:\Users\EVROSIS\.config\solana-arb-backup\micro_canary_kp.json ubuntu@<NEW_IP>:~/.config/solana/micro_canary_kp.json
scp C:\Users\EVROSIS\.config\solana-arb-backup\secrets.env ubuntu@<NEW_IP>:~/secrets.env
scp C:\Users\EVROSIS\OneDrive\Desktop\solana-arb\decimals_store.tsv ubuntu@<NEW_IP>:~/solana-arb/decimals_store.tsv
scp C:\Users\EVROSIS\OneDrive\Desktop\solana-arb\config_live_micro_canary.toml ubuntu@<NEW_IP>:~/solana-arb/config_live_micro_canary.toml
ssh ubuntu@<NEW_IP> "chmod 600 ~/.config/solana/micro_canary_kp.json ~/secrets.env"
```

---

## 4. Lancement (Observation vs Live Plafonné)

### Mode A — Observation (`live_enabled = false`, défaut sécurisé)
Exécute toute la chaîne temps réel (`Geyser` + `SysvarClock` -> `Tropical/MILP` -> `[SIZE]` exact -> compilation V0 Multi-ALT -> `[SIM]` `simulateTransaction` -> re-signature `SIM × 1,10` -> journal JSONL), **sans diffuser aucune transaction**.

```bash
cd ~/solana-arb
set -a && source ~/secrets.env && set +a
nohup ./target/release/solana-arb ~/solana-arb/config_live_micro_canary.toml > ~/micro_canary_live.log 2>&1 < /dev/null &
```

### Mode B — Passage en Live Plafonné (`live_enabled = true`)
Après validation d'au moins 1 h en observation :
1. Passer `live_enabled = true` dans `~/solana-arb/config_live_micro_canary.toml` (les garde-fous `max_tip_lamports = 250000`, `max_daily_loss_sol = 0.005`, `max_consecutive_failures = 3` et `circuit_breaker_on_max_failures = true` restent actifs).
2. Redémarrer proprement :
```bash
pkill -TERM -x solana-arb && sleep 2
cd ~/solana-arb
set -a && source ~/secrets.env && set +a
nohup ./target/release/solana-arb ~/solana-arb/config_live_micro_canary.toml > ~/micro_canary_live.log 2>&1 < /dev/null &
```

---

## 5. Commandes de suivi & d'audit

```bash
# Suivre les exécutions et simulations en direct
tail -f ~/micro_canary_live.log | grep --line-buffered -E '\[(OBS-DEX|SIM|EXEC|CONFIRM|STATUS|RISK)\]'

# Synthèse du taux de capture, d'atterrissage, CU et concurrence
python3 ~/solana-arb/scripts/analyze_capture_journal.py ~/solana-arb/capture_journal.jsonl

# Audit bit-exact 0-ULP (DLMM + Whirlpool) ou replay forensique des échecs SIM
set -a && source ~/secrets.env && set +a
~/solana-arb/target/release/forensic_replay --audit-live
~/solana-arb/target/release/forensic_replay --replay-jsonl ~/solana-arb/forensic_sim_failures.jsonl

# Arrêt propre avec flush des stores
pkill -TERM -x solana-arb
```
