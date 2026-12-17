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

## 3. Verdict Pre-Flight Check, Audit `PoolUniverse` & Implémentation Option B (Canary #4)

### A. Pre-Flight Check & Audit Lecture Seule `PoolUniverse`
- **Verdict Check 1 (`NO-GO` sur LiteSVM CoW externe)** : `AccountStore` en RAM ne contient que `PoolUniverse`, les comptes bot et les ALTs — pas les wallets/ATAs des clients externes ni les binaires BPF des routeurs (`JUP6`, `6Vo3245e`, `DFlow`, etc.).
- **Verdict Check 2 (`shred_worker` & Bucket A/B)** : suppression du faux dispatch ALT (`COLD_CLIENT_ALT_SENTINEL`), exclusion zero-alloc des `15` programmes MEV/flashloan/gardes de `should_mark_undecoded_dirty` (dont `Prism8hs...` vérifié on-chain comme bot MEV), et complétion `PumpSwap` (`2b644913` multi-hop, `b817ee61` `buy_v2`, `66063d12` `buy`).
- **Verdict Check 3 (`bundleOnly=true` + Anti-Dust-Trap)** : co-send `Jito Public` (`sendTransaction?bundleOnly=true`, `0 L` de coût en cas de revert) avec plancher Pinocchio WSOL `min_gross_delta = kamino_fee + rebate + tip + base_fee + prio_fee + min_net_margin`.
- **Verdict Audit `PoolUniverse` / Scanner** : `GraphCurator` tourne déjà en live (Epoch 1 `+25 s`, rafraîchissement toutes les `180 s`). **Décision Canary #4 : conserver `PoolUniverse` et le scanner figés** (les `41` TXs PumpSwap + `69` TXs MeteoraDlmm hors `PoolUniverse` ne représentent que `0,25 %` du flux Bucket A/rejeté vs `95,32 %` pour Bucket B, et Câble A/D comportent une petite race condition d'ordre à ne pas élargir avant validation Option B).

### B. Résumé technique implémenté (Option B — `0` nouvelle dépendance, routeur/SVM/Kamino inchangés)
1. **Décodeurs calldata zero-alloc (`crates/arb-b2b-engine/src/client_tx_decoder.rs`)** :
   - Compatibilité `v1` SIMD-0385 (`0x81`), `v0` (résolution ALT en RAM) et `Legacy`.
   - Support des `5` routeurs retail : `Jupiter V6` (`route_v2` `bb64facc`, `shared_accounts_route_v2` `d1985393`, `route_v2`+attestation `a0752c34`/`252ef97e`, `route` `e517cb97`, `shared_accounts_route` `c1209b33`, `exact_out_route*`), `Pump App` (`6Vo3245e`: `e034828d`, `3c5e474a`, `34213c1e`, `cfa2f612`, `af051981`), `DFlow V4` (`f8c69e91` + footer), `OKX` (`0ebf2cf6`/`aa2955b1`) et `Titan` (`0x2a`).
   - Cas dernier hop `USDC`/`USDT` : estimation `WSOL` par prix spot `USDC/SOL` en RAM bornée et recoupée par inversion de courbe constante (rejet si divergence `> 5 %` sur hop non splitté).
   - Assouplissement Bucket A (isolation par comptes `writable` sur `PoolUniverse`) & collecte séquentielle multi-leg (`DecodedClientSwapBatch`).
2. **Enchères Option B, Anti-Dust-Trap & Multi-Leg Solver (`crates/arb-b2b-engine/src/blackbox_v0.rs`)** :
   - SWQoS Shred EU Tier-1 (`RTT <= 12 ms`, `G >= 160k L` Kamino / `110k L` Own-WSOL) : `clamp(12% * G, 15_000, 200_000)` L.
   - SWQoS Shred EU Tier-2 (`12 < RTT <= 25 ms`, `G >= 200k L`) : `clamp(10% * G, 10_000, 120_000)` L.
   - `RTT > 25 ms` ou inconnu : SWQoS bloqué (`None`), Jito `bundleOnly` reste armé sur `G >= 500_000 L` (`prio 5_000-10_000 L` + tip conditionnel `45%-65%`, min `25_000 L`, plancher anti-dust-trap WSOL recalculé).
   - Compteur `shred_dirty_collided` + rejeu multi-leg dans `solve_best_opportunity_int_with_cache_and_dirty_counter` et `build_synthetic_preblock_victim_v0`.
3. **Orchestrateur ShredStream & Config (`src/bin/frankfurt_b2b_engine.rs`, `config.kolibrio.frankfurt.live_025sol.example.toml`)** :
   - `geyser_send_enabled = false` (Geyser dédié à la resynchronisation d'`AccountStore`).
   - Exclusion des `15` programmes MEV de `should_mark_undecoded_dirty`, suppression du dispatch sur faux `COLD_CLIENT_ALT_SENTINEL`, dédup intra-slot `(pool_pair, detect_slot)`, plancher `Kamino flash_repay` (`>= 225_000 CU`), co-send `SWQoS` + `Jito ?bundleOnly=true` (`jito_bundle_min_interval_ms = 1100`), métriques `[STREAM PULSE]` par routeur et disjoncteur dur `max_session_loss_lamports = 3_000_000` (`0,003 SOL`).

---

## 4. Protocole de validation Canary #4 sur nouveau serveur Linux Francfort

1. **Étape 0 — Kernel UDP (incluse dans `install_ubuntu_frankfurt.sh`)** :
   ```bash
   sudo sysctl -w net.core.rmem_max=134217728 net.core.rmem_default=134217728
   ```
2. **Étape A — Tests unitaires offline (`0 SOL`)** :
   ```bash
   cargo test -p arb-b2b-engine --features solana decodes_real_canary3_cases_4_5_6_and_matches_onchain_post_reserves_within_3pct -- --nocapture
   cargo test -p arb-b2b-engine --features solana option_b_ -- --nocapture
   cargo test -p arb-config stage2a_execution_and_risk_guards_parse_from_live_025sol_profile
   ```
   Critère GO Étape A : les `3` TXs Canary #3 (`#4` `BUMh6Yeb`, `#5` `DFlow`, `#6` `Fe7bpDYC`) décodent sans erreur et les réserves post-swap estimées reproduisent le post-state on-chain à `< 3 %` d'écart.
3. **Étape B — Dry-Run Mainnet 5 minutes (`0 SOL`, `dry_run = true`, `live_enabled = false`)** :
   - Observer `shred_txs`, `shred_dec` ventilé (`shred_dec_direct`, `shred_dec_jup`, `shred_dec_pumpapp`, `shred_dec_dflow`, `shred_dec_okx`, `shred_dec_titan`), `shred_cands`, `shred_dirty_collided`, latence `p50`/`p95` en µs (SLA `p50 < 1 000 µs` / `p95 < 1 500 µs`) et auditer a posteriori `5` candidats via `getTransaction`.
4. **STOP OBLIGATOIRE après l'Étape B** :
   - **NE PAS activer de tir live Canary #4 sans GO explicite.**
   - Juste avant d'ouvrir le tir, **vérifier votre quota horaire ERPC SWQoS sur `https://dashboard.erpc.global/en/user/swqos`**.

---

## 5. Procédure clé en main de réinstallation sur un nouveau serveur Ubuntu 24.04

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
