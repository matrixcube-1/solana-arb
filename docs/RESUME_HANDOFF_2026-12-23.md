# Solana Arb — Resume Handoff (2026-12-23)

État propre **pré-suppression du VPS Ubuntu 24.04 Francfort** après validation des lots **0A → 0B → 0C → 0C-bis → 0C-ter** et des campagnes **P1 / P1b / P1c à `0 SOL` (`dry_run = true`, `live_enabled = false`)**.

---

## 1. Chaîne de commits (sur `main`)

| Lot | Commit | Résumé |
|---|---|---|
| Base | `fc9e9687fb4a59ceb179b7ac0a191d09dde70154` | Tag local de rollback `pre-lot-0c` (post Lot 0A + Lot 0B : ERPC pur + UDP Raw Shreds natif Ed25519/RS32:32) |
| Lot 0C | `17f18057b05d5def3aa2d2688c7cdf329999d900` | `ShredDirtySet` anti-ABA `(slot, tx_sig8)` avec anneau circulaire `[u64; 16]`, filtre overlay `shred_overlay_filtered`, FIFO `preblock_tx` (`16_384`) avec filtrage `is_writable` & backpressure fail-closed, `leader_geo_skips` sans fuite dirty, failover RPC 11 méthodes bloquées (`confirmation.rs` sans `isBlockhashValid`, ALT pending idempotent), profil 5 DEXs (sans `meteora_dlmm`) |
| Lot 0C-bis | `fe051e2727b79a199fdf2c8ef4213a4d27d41b27` | Préchargement `inram_svm` en `dry_run` (`7/7` ELFs DEX/Kamino + `3/3` SPL/Token-2022/ATA), instrumentation `[SHRED PROFILE]` par sous-étape, `pred_vaults=` (`0-ULP`), `DryInramVerdict` (throttle `5 ms`), `pair_slot_dedup` en `dry_run`, `PersistentPoolStateCache` dans `fra-brain-rt` |
| **Lot 0C-ter** | *(ce commit)* | Correction des **2 bugs critiques de décodage routeur** détectés par P1b (`client_tx_decoder.rs`) + bornage `opt_borrow_us` (`blackbox_v0.rs`) + alignement du test `v37` |

**Invariant dépendances** : `Cargo.toml` et `Cargo.lock` **strictement inchangés** (`--locked` systématique).
**Invariant sécurité** : aucune IP serveur, mot de passe, clé API ni keypair privé dans le dépôt.

---

## 2. Correctifs clés du Lot 0C-ter

### `crates/arb-b2b-engine/src/client_tx_decoder.rs`
1. **Hub mint `USDT` + résolution unique stricte (`is_hub_mint`, `find_unique_non_hub_pool_in_ix`)** :
   - Les paires hub-hub (`WSOL`/`USDC`/`USDT`, ex. `RaydiumV4 7Xawhb` SOL/USDT et `7TbGqz` USDT/USDC) sont exclues du matching des instructions de routeurs multi-hop (le décodage direct top-level 6-DEX reste inchangé).
   - `required_dex: Option<ExecutableDex>` interdit tout fallback vers un autre DEX.
   - Rejet fail-closed (`None`) si `> 1` pool `PoolUniverse` distinct matche dans `acct_indices`.
2. **Bug A (`decode_dflow_v4_ix`) éliminé** :
   - Suppression complète du fallback non vérifié `invert_pool_input_for_output`.
   - Accepte uniquement les actions PumpSwap prouvées (`0x52` / `0x53`) sur un unique pool `ExecutableDex::PumpSwap` non-hub, avec contrôle croisé `quote_pool_state_exact` vs `quoted_out` (tolérance `<= 50 %`).
3. **Bug B (`decode_jupiter_v6_ix`) éliminé** :
   - Parseur Borsh zero-alloc exact `parse_jup6_route_plan` aligné sur l'IDL Anchor on-chain live `C88XWfp26heEmDkmfSzeXP7Fd7GQJ2j9dDTUsyiZbUTa` (**230 variants `Swap`**, gestion des 6 variants variables dont `WhirlpoolSwapV2` / `MeteoraDlmmSwapV2` / `JupiterRfqV2`).
   - Rejet fail-closed sur `DynamicV1` (`111`), `DynamicV2` (`146`), variants `>= 230` et octets résiduels.
   - Exige exactement `1` step actif (`bps > 0`) correspondant au DEX du pool résolu, vérifie `input_index == 0` (Case 1) ou l'absence de consommateur aval (Case 2), et croise les indices de sens (`Whirlpool a_to_b`, `PumpSwap buy/sell`).
4. **Durcissement `decode_pump_app_ix` & `decode_okx_or_titan_ix`** :
   - Pool unique strict + `required_dex = Some(PumpSwap)` sur Pump App ; rejet sur OKX/Titan si les deux mints sont `None` ou identiques.
5. **Tests de régression** : `lot0cter_jup6_route_plan_parser_and_strict_dflow_reject_p1b_ghosts` + parité `CASE4_RAW`/`CASE5_RAW`/`CASE6_RAW` (`< 3 %`).

### `crates/arb-b2b-engine/src/blackbox_v0.rs`
- `MAX_TWO_HOP_EVALS_PER_MINT = 6`
- `MAX_THREE_HOP_EVALS_PER_MINT = 4` (était `6` ; assertion `v37` alignée)
- `MAX_TOTAL_CANDIDATE_EVALS_PER_MINT = 8`

---

## 3. Résultats des campagnes Dry-Run (`0 SOL`)

| Métrique | P1 (Lot 0C, 10m04s) | P1b (Lot 0C-bis, 7m04s) | **P1c (Lot 0C-ter, 10m04s)** |
|---|---:|---:|---:|
| Paquets UDP `rx` / `sig_ok` | `3 326 720` / `51 980` | `2 495 936` / `38 999` | **`4 381 441` / `68 461`** |
| `sig_rej` / `seg_drop` / `ch_drop` / `shred_ch_drop` | `0 / 0 / 0 / 0` | `0 / 0 / 0 / 0` | **`0 / 0 / 0 / 0`** |
| `RcvbufErrors` delta | `0` | `0` | **`0`** (`1144 → 1144`) |
| `shred_dec` / `leader_geo_skips` | `3 391` / `1 374` | `1 623` / `566` | `4 455` / `1 439` |
| `shred_overlay_filtered` / `shred_dirty_collided` | `115 424` / `12 091` | `88 093` / `6 813` | `148 803` / `19 012` |
| `shred_cands` | `10` | `7` | **`4`** (0 fantôme DFlow/JUP6 !) |
| `inram_sim_ok` / `rej` / `fb` | *(non préchargé)* | `7 / 0 / 0` | **`0 / 2 / 0`** (2/2 `Custom(6038)` bloqués) |
| `[SHRED PROFILE]` global `sum_us` p50 / p95 | `408 / 1 031` (90s) | `273 / 2 372` | **`86 / 1 538` (`max=2 062`, n=82)** |
| `cand.solve_us` p50 / p95 / max | — | `2 276 / 2 998 / 2 998` | **`1 549 / 1 776 / 1 776`** (`-32 % / -41 %`) |
| `cand.route_scan_us` min–max | — | `224–450` | **`11–86`** |
| `cand.opt_borrow_us` p50 / max | — | `1 381 / 2 472` | `1 362 / 1 393` |
| Exactitude on-chain | `6/10 err=None`, `4/10` reverts | `1/7` exact (`#5`, `0,0000 %`, winner `+538k L`), `6/7` fantômes | **`0` fantôme ; `4/4` étaient de vrais reverts `Custom(6038)` (concurrents brûlent `0,219 SOL` !), `2` filtrés par CoW (`396–608 µs`)** |
| `sudo ss -tnp` (connexions tiers) | — | `0` tiers (ERPC + RPC public) | **`0` tiers (ERPC RPC + ERPC Geyser uniquement)** |
| Envois live / SOL engagé | `0 / 0 SOL` | `0 / 0 SOL` | **`0 / 0 SOL`** |

### Détail notable P1c
- **0 faux positif** sur `4 455` swaps décodés en `10` minutes.
- Les `4` candidats P1c (`485161434` ×2, `485161436` ×2) étaient des tentatives réelles `OrcaWhirlpool SwapV2` qui ont reverté on-chain en `Custom(6038) TickArraySequenceInvalidIndex` (les concurrents ont payé `117,8M L`, `33,8M L`, `33,8M L`, `33,8M L`). `LiteSVM CoW` a rejeté `#1` (`608 µs`) et `#3` (`396 µs`) avec l'erreur exacte `InstructionError(0, Custom(6038))`. (`#2` et `#4` sont tombés dans le throttle `5 ms` de `DryInramVerdict` sur les mêmes slots.)
- **Point restant à traiter avant Live P2/P3** :
  1. `tx_v0_realistic_bytes` sur les routes CLMM/Orca multi-tick (`1 307 B` en 2-hop et `1 509 B` en 3-hop) dépassait `1 232 B` car les TickArrays dynamiques n'étaient pas inclus dans l'estimation d'ALT statique (`0` ALT pré-configurée). En P2 Live, vérifier la couverture ALT effective (créer/étendre une ALT incluant les TickArrays actifs ou rejeter les routes `> 1 232 B`).
  2. `cand.solve_us` (`p50=1 549 µs`, `p95=1 776 µs`) est encore légèrement au-dessus de la cible `< 1 000 / < 1 500 µs` (`opt_borrow_us = 1 362 µs` sur `10–13` routes candidates). Optionnel : affiner le pruning golden-section / borner à `4–5` routes.
  3. **Économie** : la clé `edge.erpc.global` testée avait renvoyé `HTTP 402` (supprimée du serveur). Le moteur fonctionne proprement avec `AUTO_PUBLIC_FALLBACK` → `https://api.mainnet-beta.solana.com`.

---

## 4. Reprise propre sur un nouveau VPS Ubuntu 24.04 (Francfort)

```bash
git clone https://github.com/matrixcube-1/solana-arb.git
cd solana-arb
git log -n 5 --oneline

# Vérifier les tests et compiler en --locked
cargo test --locked -p arb-b2b-engine --features solana
cargo test --locked --bin frankfurt_b2b_engine --features solana
RUSTFLAGS="-C target-cpu=native -C target-feature=-avx512ifma" \
  cargo build --release --locked --bin frankfurt_b2b_engine --features solana

sudo setcap 'cap_sys_nice,cap_ipc_lock,cap_net_admin=ep' ./target/release/frankfurt_b2b_engine
./target/release/frankfurt_b2b_engine --check-only /etc/solana-arb/dryrun_erpc.toml
```

Rappels avant tout passage Live P2/P3 :
- Appliquer le tuning kernel UDP (`sysctl` buffers `268435456`) et le firewall UFW `/32` pour les IPs sources ERPC Raw Shreds UDP.
- Provisionner `/etc/solana-arb/dryrun_erpc.toml` (puis config live dédiée), la clé `SWQoS Premium` uniquement après décision explicite, et vérifier `dry_run = true`, `live_enabled = false` pour tout test à `0 SOL`.
- Ne jamais activer `meteora_dlmm` tant que son ELF SBPFv3 n'est pas supporté par LiteSVM.
- Ne jamais commiter `.env`, IPs serveur, mots de passe ni keypairs JSON.
