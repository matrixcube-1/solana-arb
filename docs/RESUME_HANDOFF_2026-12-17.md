# Fiche de Reprise — `solana-arb` (Pause du 2026-12-17)

## 1. État exact du dépôt & clôture infrastructure

- **Branche / commit de base** : `main` à partir de `b4933fc396c4030b378c6bed69425c1c60e7fe9c` (plus ce document de reprise).
- **Serveur Ubuntu 24.04 Francfort** : arrêté (`PGREP=NONE`), instrumentation de diagnostic nettoyée (`git status --short` vide) et **tous les actifs récupérables rapatriés** vers `5EH6qM4b3mqW2WnagpakTj4YJgyVUCKiJFqr6GoDY6Fe` :
  - WSOL ATA (`HHLcbu9qZ5hbma2D3qh34hw3ybfrkPhsrDBrsbeNxh3C`) fermé & unwrap (`0.045000000 SOL` récupérés)
  - ProgramData du routeur Pinocchio (`5fTgtX11eHqJekQHesYE6R2BJFi9zBjdf2ty64Z9sG3V` / `4L2YndBDKbz3Ubu8YKAQqnJihuyjbQT2J22CvUYpWY9r`) fermé (`0.036392475 SOL` récupérés)
  - ALT chaude (`5FpixoXr2Bg9JRpyaFzHwsjQcgjEtutdebHZLMdaLVgJ`) désactivée et fermée (`0.009620200 SOL` récupérés)
  - Solde SOL natif transféré (`ALL`) vers `5EH6qM4b3mqW2WnagpakTj4YJgyVUCKiJFqr6GoDY6Fe`.

---

## 2. Synthèse de la session Canary #3 & Inspection forensique (0 SOL)

### Volet 1 — Autopsie on-chain des tirs `#4`, `#5`, `#6`

ShredStream était actif et continu sur toute la fenêtre (`shred_cands = 0` sur la session). Les 3 opportunités ont été déclenchées par des swaps encapsulés en **CPI externe (`Bucket B`)**, rejetés par `decode_client_swap_bytes_with_alts_and_store`, puis **refermées dans le slot `+0`** (1 à 33 transactions après le déclencheur) :

| Cas | Slot détect / land | Déclencheur (`slot +0`) | Raison rejet Shred | Arbitrage gagnant (`slot +0`) | Profit gagnant (WSOL) |
|---|---|---|---|---|---:|
| `#4` | `482707052` → `482707053` (`tx[31/681]`) | `tx[80/498]` (`ver=1`, `6Vo3245e...` → CPI `PumpSwap`) | `B_OUTER_CPI` (`n_top_dex=0`, `ver=1`) | `tx[113/498]` (`w - k = +33`, `ver=1`, `SoLS1k73...`, tip `35 133 L`) | `+8 376 917 L` |
| `#5` | `482707182` → `482707183` (`tx[21/618]`) | `tx[400/484]` (`ver=1`, `DFlow` + `6JM5ERw7...` → CPI `MeteoraDLMM` + `PumpSwap`) | `B_OUTER_CPI` (`n_top_dex=0`, `ver=1`) | `tx[401/484]` (`w - k = +1`, `ver=1`, `Arby1Hsj...`, tip Jito `8 622 630 L`) | `+86 242 686 L` |
| `#6` | `482707186` → `482707187` (`tx[133/592]`) | `tx[447/510]` (`ver=0`, `JupiterV6` → CPI `PumpSwap`, 4/4 ALTs chaudes) | `B_OUTER_CPI` (`n_top_dex=0`, ALTs OK) | `tx[452/510]` (`w - k = +5`, `ver=1`, `SoLS1k73...`, tip `17 399 L`) | `+2 814 047 L` |

### Volet 2 — Capture passive ShredStream 5 minutes (`43 034` TXs rejetées, 0 SOL)

- Au dernier pulse (`18:52:49Z`) : `shred_txs = 45 383`, `shred_pool = 274`, `shred_dec = 123`, `shred_alt_hits = 289 024`, `shred_alt_misses = 838` (**99,71 %** de hit ALT).
- Répartition exacte des `43 034` TXs rejetées (`70,05 %` SIMD-0385 `v1`, `29,95 %` `v0`/legacy) :
  - **Bucket B (`B_OUTER_CPI`)** : **`41 018` (`95,32 %`)** (`28 974` `v1`, `12 044` `v0`/leg) — et **`144 / 146` (`98,63 %`)** même sur le sous-ensemble `in_shred_pool=true` (`client_alt_misses > 0`). Principaux programmes externes : `EHbpdi8W...` (15,12 %), `7pgPoPsN...` (10,32 %), `Jupiter V6` (`JUP6LkbZ...`, 8,08 %), `DiabLokx...` (6,89 %), `6Vo3245e...` (5,75 %), `8Tww5R7Z...` (5,75 %), `MEViEnsc...` (3,25 %), `KLend2g3...` (1,46 %), `DFlow` (`DF1ow4ts...`, 1,20 %), `OKX` (`proVF4pM...`), `Titan` (`T1TANpTe...`).
  - **Bucket A (`A_AUX_PROGRAM`)** : **`1 624` (`3,77 %`)** (`GKybPT5Z...`, `hydHwdP5...`, `9VFiimgx...`, `DvtCHYiz...`, pools DLMM/PumpSwap hors `PoolUniverse`, etc.).
  - **`OTHER_DEX_OR_DIR`** : **`370` (`0,86 %`)** (instructions non-swap sur pools suivis).
  - **`OTHER_MULTI_LEG`** : **`20` (`0,05 %`)** (>1 leg swap top-level sur pools suivis).
  - **Bucket C (`C_ALT_MISS` pur)** : **`2` (`0,00 %`)** (+ `144` autres TXs avec `client_alt_misses > 0` mais déjà bloquées par `Bucket B`).

---

## 3. Prochaine étape technique prioritaire à la reprise

1. **Débloquer le pipeline `send_on_shred` sans dépendre d'un décodeur par routeur** :
   - Aujourd'hui, `decode_client_swap_bytes_with_alts_and_store` n'accepte que les swaps 6-DEX top-level et ignore les >95 % de flux passant via CPI (`Bucket B`).
   - Piste prioritaire à concevoir en `/plan` avant la prochaine session live : **exécuter spéculativement dans LiteSVM en RAM (`CoW` sur l'`AccountStore`) les transactions ShredStream `Bucket B` / `Bucket A` touchant `>= 2` comptes wrappés de pools suivis** (en `v0` comme en `v1` SIMD-0385), pour capturer l'état post-TX réel sans coder un parseur propriétaire par routeur/terminal, tout en conservant nos routes d'arbitrage strictement **6-DEX via le routeur Pinocchio**.
2. Conserver le garde-fou `geyser_swqos_max_prio_lamports = 145_000` tant que les atterrissages `+0` via `send_on_shred` ne sont pas validés en réel.

---

## 4. Procédure clé en main de réinstallation sur un nouveau serveur Ubuntu 24.04

### A. Provisionnement et compilation (script automatisé)

```bash
git clone <URL_DU_DEPOT> ~/solana-arb
cd ~/solana-arb
git checkout main
bash deploy/frankfurt-b2b/install_ubuntu_frankfurt.sh
```

Ce script ([`deploy/frankfurt-b2b/install_ubuntu_frankfurt.sh`](../deploy/frankfurt-b2b/install_ubuntu_frankfurt.sh)) installe :
- Les dépendances système, Rust stable et Agave/Solana CLI (`solana`, `spl-token`, `cargo-build-sbf`) ;
- Le routeur on-chain Pinocchio (`cargo build-sbf --manifest-path crates/arb-pinocchio-router/Cargo.toml --features bpf-entrypoint --arch v0 --optimize-size`) copié dans `/var/lib/solana-arb/programs/arb_pinocchio_router.so` ;
- Le binaire natif release `--locked --features solana` (`frankfurt_b2b_engine`, `b2b_shadow_auditor`) avec `setcap 'cap_sys_nice,cap_ipc_lock=ep'` ;
- Une nouvelle identité QUIC `/etc/solana-arb/erpc-swqos-identity.json` et le modèle `/etc/solana-arb/kolibrio.toml` (issu de `config.kolibrio.frankfurt.live_025sol.example.toml`) ainsi que le service `systemd` `solana-arb-frankfurt.service`.

### B. Wallet, routeur Pinocchio, WSOL & endpoints

1. **Générer le keypair payeur solver** (ou restaurer une sauvegarde locale dédiée) :
   ```bash
   solana-keygen new --no-bip39-passphrase --outfile /etc/solana-arb/frankfurt_solver_keypair.json
   chmod 600 /etc/solana-arb/frankfurt_solver_keypair.json
   ```
   Financer cette adresse (ex. `0.25 SOL` pour une session canary).
2. **Déployer le routeur Pinocchio** (utiliser `--max-len` exact affiché par l'étape `[5/8]` de `install_ubuntu_frankfurt.sh`) :
   ```bash
   solana-keygen new --no-bip39-passphrase --outfile /etc/solana-arb/pinocchio_router_keypair.json
   chmod 600 /etc/solana-arb/pinocchio_router_keypair.json
   solana -u <RPC_URL> -k /etc/solana-arb/frankfurt_solver_keypair.json program deploy \
     /var/lib/solana-arb/programs/arb_pinocchio_router.so \
     --program-id /etc/solana-arb/pinocchio_router_keypair.json \
     --max-len <ELF_BYTES>
   ```
   Reporter le nouveau Program ID affiché dans `/etc/solana-arb/kolibrio.toml` (`pinocchio_router_program_id = "..."`) et repartir d'une **nouvelle ALT** (ne pas réutiliser l'ancienne ALT fermée `5FpixoXr...`).
3. **Wrapper `0.045 SOL` en WSOL** pour le flash-loan / arbitrage :
   ```bash
   spl-token -u <RPC_URL> --owner /etc/solana-arb/frankfurt_solver_keypair.json \
     --fee-payer /etc/solana-arb/frankfurt_solver_keypair.json wrap 0.045
   ```
4. **Configurer les accès ERPC dans `/etc/solana-arb/kolibrio.toml` & `/etc/solana-arb/env`** :
   - Renseigner `rpc_url`, gRPC Geyser, ShredStream (`shreds-fra6-1`), endpoint QUIC ERPC SWQoS ;
   - Enregistrer la clé publique `/etc/solana-arb/erpc-swqos-identity.json` sur `https://dashboard.erpc.global/en/user/swqos` (région Frankfurt).
5. **Validation obligatoire Dry-Run avant tout live** :
   - Vérifier `dry_run = true`, `live_enabled = false` dans `/etc/solana-arb/kolibrio.toml` ;
   - Valider `./target/release/frankfurt_b2b_engine --check-only /etc/solana-arb/kolibrio.toml` puis observer 2–3 minutes de `[STREAM PULSE]` sans erreur avant d'activer `dry_run = false` / `live_enabled = true`.
