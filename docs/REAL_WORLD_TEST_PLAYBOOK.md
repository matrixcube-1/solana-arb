# Playbook « Phase In-Simple » — Validation Réelle Zéro-Risque (`solana-arb`)

Ce guide regroupe les **3 tests réels séquencés** permettant de certifier le **calibrage marché**, l'**exécution on-chain SVM** et l'**exploitation colocalisée à Francfort (100 % Linux gRPC)** avant d'engager le moindre capital mainnet en `dry_run = false`.

### Étape 0 — Pré-contrôle Quantitatif & Colocation Linux Francfort

Avant tout test réseau, vérifiez sur Linux la parité mathématique, HiGHS HFT et pré-production live (`quant_math_alt_audit` `12/12`, `highs_hft_audit` `10/10`, `quant_live_readiness_audit` `9/9` + suite complète `844/0/1`), puis exécutez le vérificateur sans fuite de secrets :

```bash
cargo test --test quant_math_alt_audit --features solana -- --nocapture         # 12/12 PASS (0.02s)
cargo test --test highs_hft_audit --features solana -- --nocapture              # 10/10 PASS (3-19 us p50)
cargo test --test quant_live_readiness_audit --features solana -- --nocapture   # 9/9 PASS (0.03s)
./tools/preflight_linux_coloc.sh
```

`preflight_linux_coloc.sh` vérifie le noyau (`PREEMPT_RT` ou standard), les vCPUs, `ulimit -l`, les outils (`cargo`, `rustc`, `tmux`, `substreams`, `surfpool`), la présence des variables d'environnement (sans jamais afficher leurs valeurs), la latence TCP/TLS vers `grpc-far-point.erpc.global` / `edge.erpc.global` / Jito / BlockRazor Francfort, les graines (`decimals_store.seed.tsv`, `amm_configs.json`, `spkg/`), et lance `cargo check --workspace --bins --tests --examples --features solana` nativement sous Linux (validant `crates/arb-rt`).

---

## Vue d'ensemble des 3 tests

| Test | Objectif Principal | Fonds Mainnet Requis | Variables / Entrées Requises | Coût RPC / API |
|---|---|---|---|---|
| **Test A** — *Substreams 10k + `replay --exact`* | Mesurer $\hat{\lambda}_{\text{true}}/\text{jour}$ et `slot_persistence_histogram` sur vraie bande mainnet vs [monte_carlo_verdict.json](../calibration/monte_carlo_verdict.json) | **`0 SOL`** | `SUBSTREAMS_API_KEY`, CLI `substreams >= v1.27.0` | ~50k blocs traités (`~290 Mo`) |
| **Test B** — *Surfpool Mainnet-Fork + Live Geyser* | Prouver `dex_cpi/`, flashloan Kamino `0,1 bp`, V0/ALT et rollback `min_return_last_leg` sur vraie SVM locale | **`0 SOL`** *(keypair `./poc_fork_kp.json` jetable)* | Hôte Linux/WSL2 + `surfpool >= 1.7.0` + 1 RPC mainnet **non facturé** *(jamais `edge.erpc.global`)* + `ERPC_API_KEY` *(étape B3 uniquement)* | **`0` crédit eRPC** en B1/B2 ; borné `180 s` en B3 |
| **Test C** — *Shadow Live Francfort (`dry_run = true`)* | Valider `mlockall`/`SCHED_FIFO`, flux Geyser Francfort, `AccountStore` watermark, sobriété crédits eRPC et kill-switch | **`0 SOL` réel** *(ou `>= 0,50 SOL` si pré-chargement Canary)* | Serveur Ubuntu 24.04 Francfort + `ERPC_API_KEY` + `ERPC_EDGE_KEY` | `< 270k crédits/j` (`vault_rpc_poller = false`, cache `leader_cache` asynchrone) |

---

## Test A — Calibrage Marché Réel (10 000 slots The Graph / Substreams)

Le script clé en main [`subsrtreams/tape_kit/run_10k_realworld_test.sh`](../subsrtreams/tape_kit/run_10k_realworld_test.sh) extrait `10 000` slots (`2 000` warmup + `8 000` eval à `--eval_every 1`) via les 5 `.spkg` pré-assemblés, fusionne les chunks, précharge automatiquement les `47` [`amm_configs.json`](../subsrtreams/tape_kit/amm_configs.json) mainnet (requis pour que CPMM & CLMM quotent en `--exact` sur une bande delta) et lance `replay --exact` avec surcharge [`WINNER_params.json`](../calibration/WINNER_params.json) (`l_span = 1` $\implies l_{\max} = 4$ vérifié ; `--exact-max-slot-lag <N>` disponible en diagnostic si une bande présente des trous de blocs vides) :

```bash
cargo build --release --features solana --bin replay
export SUBSTREAMS_API_KEY="server_VOTRE_CLE"
chmod +x subsrtreams/tape_kit/run_10k_realworld_test.sh
./subsrtreams/tape_kit/run_10k_realworld_test.sh 463000000 10000 1
```

**Critères de réussite Test A** :
- Extraction `5/5` chunks OK sans dépassement quota (`--limit-processed-blocks 12000`).
- Rejeu `replay --exact` terminé avec `0` erreur de décodage et affichage de `lambda_true_est` (à situer sur la frontière 2D `5..500/jour` de [`calibration/monte_carlo_verdict.json`](../calibration/monte_carlo_verdict.json)) et de `slot_persistence_histogram`.

---

## Test B — Exécution On-Chain Réelle sur Surfpool (`0 SOL`)

```bash
cargo build --release --features solana --bins
```

### B1 — Swap Direct CPI + Preuve Revert `SlippageExceeded` (`0` crédit eRPC)
```bash
# Passez --venue cpmm pour Raydium CPMM ou --venue v4 pour Raydium AMM V4
surfpool start --no-tui --rpc-url https://api.mainnet-beta.solana.com --port 8899 --db ./surfpool-db &
./target/release/poc_cpmm_swap --rpc http://127.0.0.1:8899 --keypair ./poc_fork_kp.json --pool <POOL_CPMM_OU_V4> --venue cpmm --amount-in 100000000 --min-out 1 --allow-mainnet --skip-preflight
./target/release/poc_cpmm_swap --rpc http://127.0.0.1:8899 --keypair ./poc_fork_kp.json --pool <POOL_CPMM_OU_V4> --venue cpmm --amount-in 100000000 --min-out 999999999999 --allow-mainnet --skip-preflight --expect-revert
```

### B2 — Cycle Flash Kamino `0,1 bp` + Plancher `min_return_last_leg` (`0` crédit eRPC)
```bash
# Marché honnête -> revert atomique attendu (0 perte de principal)
./target/release/poc_fork --rpc http://127.0.0.1:8899 --keypair ./poc_fork_kp.json --pool-a <POOL_A> --pool-b <POOL_B> --dex-a raydium_v4 --dex-b orca_whirlpool --borrow 1000000000 --leg-amounts 1000000000,<USDC_RAW> --allow-mainnet --skip-preflight --expect-revert
```
Après injection d'un déséquilibre synthétique sur le vault B via Surfpool Studio (`:18488`, `surfnet_setAccount`), relancer sans `--expect-revert` et vérifier `[POC 2/7] land: PASS` et le delta positif `(SOL + wSOL)` calculé sur le compte réel.

### B3 — Boucle Complète Geyser Live $\to$ Surfpool `:8899` + Shim `:8080` (`timeout 180 s`)
```bash
python3 tools/fork_shim.py &
export ERPC_API_KEY="VOTRE_CLE_GEYSER"
./tools/run_poc.sh config_poc_fork.toml
```
*(Attention : en mode hybride Geyser live + fork local, `exact_max_slot_lag = 2` déclenchera volontairement `COLD_START_NO_EXACT_QUOTE` / `JOINT_FRESHNESS_STALE` dès que le slot local Surfpool diverge de $> 2$ slots du mainnet — ce comportement prouve l'intégrité du garde-fou anti-fantômes.)*

---

## Test C — Shadow Live Colocation Francfort ([`config_shadow_frankfurt.toml`](../config_shadow_frankfurt.toml))

Ce profil verrouille les paramètres `arb_pareto` t#23 (`max_tokens = 200`, `l_min = 3`, `l_max = 4`, `hot_window_ms = 1524`, `tip_profit_share_pct = 58.03%`, `vault_rpc_poller = false`) avec `dry_run = true`, `blockrazor.enabled = false`, et `[rt].enabled = false` par défaut afin de démarrer sur **tout nombre de vCPUs** sans erreur d'affinité `EINVAL`.

```bash
# run_engine.sh copie decimals_store.seed.tsv -> decimals_store.tsv si absent,
# crée un ./shadow_kp.json jetable 0 SOL si absent (en dry_run = true), et
# injecte ERPC_API_KEY / ERPC_EDGE_KEY dans tmux sans exposer de secrets dans /proc/*/cmdline
export ERPC_API_KEY="VOTRE_CLE_GEYSER"
export ERPC_EDGE_KEY="VOTRE_CLE_EDGE"
./tools/run_engine.sh config_shadow_frankfurt.toml
```

### Contrôle de Santé & Arrêt Propre (1h–4h)
```bash
curl -s http://127.0.0.1:9091/metrics | grep -E "arb_cycles_detected|arb_tick_latency|arb_tx_submitted"
grep -E "\[(VAULT|BRAIN|SIZE|ANCHOR|GATE|TIP|ALT|JX/M2c-DRY|DRY-SIM|DRY|CREDIT-GUARD|RPC-METER|UNWRAP|WATCHDOG|RISK|SHUTDOWN)\]" logs/soak_*.log | tail -n 80

# Test du kill-switch : arrêt propre et flush risk_state_shadow.json / decimals_store.tsv
touch kill.txt
```

**Critères PASS Test C** :
- `arb_tx_submitted_total == 0`, `arb_tick_latency_ms_avg < 50 ms`, `0` blocage sur `risk.balance()` même avec wallet à `0 SOL` en `dry_run`.
- `[ALT]` affiche une taille V0 compilée exacte (`<= 1 232 B`) grâce à la synthèse déterministe d'ALT en mémoire en mode `dry_run = true`.
- `[RPC-METER]` & `[CREDIT-GUARD]` confirment `grpc_msgs > 0` continu, `0` burn Edge passif au repos, `getMultipleAccounts` chutant vers `0/min` après warmup, et projection strictement `< 500k/jour` (`< 270k` cible, plafond dur `1 000 000`).
- Sortie coopérative propre sous `touch kill.txt`.

*(En option pour tester aussi `simulateTransaction` à blanc sans aucun envoi on-chain : passez `simulate_in_dry_run = true` dans [`config_shadow_frankfurt.toml`](../config_shadow_frankfurt.toml) pour observer `[DRY-SIM] PASS/REVERT`.)*

---

## Étape D — Micro-Canary Live Supervisé (`0,10 SOL` dépôt frais & loyers)

Une fois **Étape 0**, **Test A**, **Test B** et **Test C** certifiés *Green Line*, un démarrage réel sur capital minimal repose sur **Kamino Lend (`0,1 bp` flashloan)** : le principal d'arbitrage (`1,0 SOL`) est emprunté et remboursé atomiquement dans la même transaction V0, de sorte que le dépôt wallet ne couvre que les **loyers one-time + gaz/tips**.

### Répartition réelle d'un dépôt `0,10 SOL` (`100 000 000` lamports)
- **Loyers ATA & ALT one-time (`~0,025 – 0,035 SOL`)** : création idempotente wSOL ATA + ~5–8 ATAs intermédiaires (`~0,002039 SOL`/ATA) + création/extension de l'ALT V0 (`1` table on-chain réutilisée sur tout le run).
- **Réserve gaz + tips BlockRazor/Jito (`~0,065 – 0,075 SOL`)** : couvre plusieurs centaines d'essais (`5 000` lamports base tx fee + plancher tip `100 000` lamports `= 0,0001 SOL` seulement si la TX atterrit avec profit `>= 0,0001 SOL` net et passe `simulate_before_send = true`).

### Paramétrage opérateur local (jamais versionné avec `dry_run = false`)
```bash
cd ~/solana-arb
cp config_mainnet_canary.toml config_live_micro_canary.toml
# Dans config_live_micro_canary.toml (fichier local non suivi par git) :
#   [wallet]     keypair_path        = "<CHEMIN_WALLET_CANARY_0_1_SOL>"
#   [execution]  dry_run             = false   # garde simulate_before_send = true !
#   [risk]       min_hub_balance_sol = 0.025   # OBLIGATOIRE (0.5 bloquerait tout avec 0.10 SOL !)
#                max_daily_loss_sol  = 0.03    # coupe-circuit perte cumulée stricte
#   [brain]      budget_sol          = 1.0
```

> [!CAUTION]
> **Règle critique `0,10 SOL`** : laissez impérativement `min_hub_balance_sol = 0.025` dans votre copie locale — avec la valeur par défaut `0.5` du profil canary complet, `RiskManager` bloquerait `100 %` des transactions dès le boot (`INSUFFICIENT_BALANCE`). En outre, `maybe_unwrap_wsol_if_native_low` rapatrie automatiquement le wSOL dès que le solde natif descend sous `0,15 SOL` et qu'au moins `0,05 SOL` de wSOL s'est accumulé.

### Lancement supervisé, télémétrie & arrêt d'urgence
```bash
./tools/run_engine.sh config_live_micro_canary.toml

# Surveillance temps réel :
tail -f logs/soak_*.log | grep -E '\[(RISK|CONFIRM|UNWRAP|BLOCKRAZOR|GATE|EXEC|RPC-METER|SHUTDOWN)\]'
curl -s http://127.0.0.1:9091/metrics | grep -E 'arb_tx_submitted|arb_tx_confirmed|arb_pnl_lamports|arb_rpc_credits'

# Arrêt coopératif instantané (flush risk_state_canary.json + decimals_store.tsv) :
touch kill.txt
```
