# Verdict Officiel de Mise en Production — Audit Mathématique E2E, Émulation de Latence & Monte Carlo (`2026-11-27`)

- **Date de certification** : `2026-11-27` *(Addendum institutionnel postérieur : `2026-12-03` — `main @ ed333e0`)*
- **Base Git auditée** : `origin/main @ aeae41f` (`aeae41f3c743c82d59484d9755be672fdf7cdecf`) + Stream 1–4 (`8262bc1`) $\to$ prolongée par AUDIT-4 (`c0fe81c` / `1d6c0bc`), Green Light Linux Colocation (`577f060`), eRPC 1M-Credit Guard (`62f5526`), et **Audit Quantitatif 5 Axes + Triple Vérification V0/ALT (`ed333e0`)**.
- **Périmètre vérifié de manière indépendante (`ed333e0`)** : `13` packages Cargo (`12` crates + binaire racine `solana-arb`), `4` binaires, `2` exemples, `39` cibles de tests (**`824 passed / 0 failed / 1 ignored`** sous `--features solana` ; **`795 / 0 / 1`** défaut ; **`12 / 12 PASS`** sur [`tests/quant_math_alt_audit.rs`](../tests/quant_math_alt_audit.rs) ; `0` warning `rustc`), `11` profils `config*.toml`, `0` secret ou clé brute, `dry_run = true` et `simulate_before_send = true` sur 100 % des configurations.

> [!NOTE]
> **Addendum de Certification Institutionnelle (`2026-12-03`, `main @ ed333e0`) — Synthèse des Campagnes `577f060` · `62f5526` · `ed333e0` :**
> Toutes les conclusions `GO PRODUCTION VALIDÉ` (Code/Formules) et `GO CANARY SÉQUENCÉ` (Capital) du verdict `2026-11-27` ci-dessous demeurent en vigueur et sont **renforcées** par [`QUANT_AUDIT_AND_ALT_SPEC_2026-12-03.md`](QUANT_AUDIT_AND_ALT_SPEC_2026-12-03.md) :
> 1. **Colocation Linux gRPC (`577f060`)** : priorité stride V2 `168 B` CLMM, conservation des `vault_deductions`, `5` `.spkg` + `47` `AmmConfig` + `tools/preflight_linux_coloc.sh` clé en main pour les Tests A/B/C.
> 2. **Protection 1M Crédits eRPC (`62f5526`)** : `[CREDIT-GUARD]`, `[RPC-METER]` pondéré (`getMultipleAccounts = 420`), `0` burn `dry_run` passif, coalescence `decimals`.
> 3. **Audit Quant 5 Axes & Triple-ALT (`ed333e0`)** : équation binaire V0 exacte (`104 B` / `138 B` / `-31 B/clé`, `0 B` d'écart vs `bincode`), cap Agave `64` locks exact, épinglage statique des tips/`sysvar::instructions`, déduction `vault_deduct` CPMM (`+34,8 %` fantôme purgé), `MAX_SQRT_PRICE_X64` + `limit = 0` CLMM, `DynamicTickArray` Orca, volatilité DLMM, linéarisation MILP exacte $\alpha_o = \beta + (1-s)(\alpha-\beta)$ (`+50,85 %` biais corrigé), `q_raw: Option<u64>`, et neutralité loyer ATA (`2 039 280` lamports/ATA) + unwrap wSOL automatique (`tag = 9`).

---

## 0. Décision Exécutive — Double Verdict Officiel

| Axe d'Évaluation | Verdict Officiel (`2026-11-27`) | Fondement Quantitatif & Preuve Certifiée |
|---|---|---|
| **1. Architecture Logicielle, Formules & Sécurité Atomique** | **`GO PRODUCTION VALIDÉ`** | `777 / 0 / 1` tests passés (`--features solana`), `757 / 0 / 1` (défaut), `0` warning `rustc` ; élimination mathématique intégrale des **Bug Classes A, B et C** ; `0` transaction `ConfirmedOk` déficitaire sur `1 000 000` de jours-régimes simulés ; latence E2E `p50 = 30,13 ms` / `p99 = 50,05 ms` (`100,0 % < 151,8 ms`). |
| **2. Déploiement Capital Live** | **`GO CANARY SÉQUENCÉ (0.50 SOL / 2.00 SOL Flash → Promotion 2.00 SOL / 28.48 SOL Flash)`** | Rentabilité espérée strictement positive sur `R1..R5` (`+0,04866 SOL/j` Canary / `+0,15767 SOL/j` Prod en régime de base Francfort `R3`, Sharpe `32,09` / `25,60`, `DD99_30j = 0,000020 SOL`, `< 270k` crédits eRPC/j) ; promotion vers `28,48 SOL` Flash strictement verrouillée sur télémétrie Canary empirique (`>= 48h`, `>= 50 TXs`, win rate `>= 70 %`, revert `<= 15 %`, `0` TX `ConfirmedOk < 0`, ratio réalisé/modélisé `>= 0,50`, `< 500k` crédits eRPC/j). |

---

## 1. Architecture d'Audit Bout-en-Bout (`12` Crates & `9` Étages d'Exécution)

### 1.1 Cartographie Fonctionnelle des `12` Crates Métier (+ Racine `solana-arb`)

| Crate / Package | Responsabilité HFT Critique | Invariants de Production Vérifiés |
|---|---|---|
| [`arb-config`](../crates/arb-config/src/lib.rs) | Schéma TOML strict (`deny_unknown_fields`), expansion `{VAR}`/`${VAR}`, registre de tokens, masquage d'URL | `validate_live_ready()` fail-closed (`exact_max_slot_lag == 0` interdit en live), `redact_url` sur logs/`Debug`, `0` mint synthétique. |
| [`arb-rt`](../crates/arb-rt/src/lib.rs) | Isolation Linux temps réel (affinité CPU, `SCHED_FIFO`, `mlockall`, pré-faute de pile) | Exécution avant création du pool Tokio, `prefault_stack` borné (`<= 8 MiB` + `2 MiB` de marge), no-op sûr sous Windows. |
| [`arb-dex-parsers`](../crates/arb-dex-parsers/src/lib.rs) | Décodage binaire zéro-allocation de 6 programmes DEX souscrits + coffres SPL + tick/bin arrays | Garde bit-4 Raydium CLMM, facteur $10^{\text{power}}$ Meteora DLMM, compteurs de rejets thread-safe (`OnceLock`). |
| [`arb-network`](../crates/arb-network/src/lib.rs) | Flux Yellowstone Geyser eRPC, `VaultTracker`, `MintDecimals`, BlockRazor, Jito, `TipOracle`, client Pallas stagé | Push Geyser exclusif (`vault_rpc_poller = false`), `redact_url` intégral sur flux gRPC, plancher d'envoi BlockRazor `334 ms` (3 TPS), anti-double-soumission. |
| [`arb-math`](../crates/arb-math/src/lib.rs) | Noyaux analytiques CPMM, CLMM et DLMM pour détection rapide | Protection contre réserves nulles/dénormalisées, bornage des frais $f \in (0, 1)$, absence de `NaN`/`±inf`. |
| [`arb-graph`](../crates/arb-graph/src/lib.rs) | `SnapshotService`, graphe de log-taux routable $W$, fraîcheur conjointe, pont de dimensionnement exact | `PumpSwap` valuation-only non-éclipsant (`SYN-H01`), `check_cycle_joint_freshness` (`|\Delta\text{slot}| \le 2`), bracketing exact 3-régions (`size_legs_exact`). |
| [`arb-tropical`](../crates/arb-tropical/src/lib.rs) | Semi-anneau max-plus $(\mathbb{R} \cup \{-\infty\}, \max, +)$ & oracle DFS branch-and-bound | Énumération bornée de cycles simples fermés sur wSOL ($l_{\min} \dots l_{\max}$), plafonds CU et `max_candidates`. |
| [`arb-solver`](../crates/arb-solver/src/lib.rs) | Sélection de portefeuille MILP binaire HiGHS + optimiseur concave entier (`argmax_unimodal_int`) | Variables binaires $z_c \in \{0,1\}$, `mip_time_limit` + `mip_rel_gap`, repli déterministe `tropical_top1_fallback`, propagation explicite de `pnl_gross_sol`, `repay_ceil_u128`. |
| [`arb-quote-exact`](../crates/arb-quote-exact/src/lib.rs) | Quoters entiers bit-exacts (5 venues routables) & `AccountStore` à watermark de flux | `63/63` swaps mainnet à `0` lamport d'erreur, `8 520` ticks Orca à `0` écart, `MAX_TX_ARRAYS = 3`, dissociation `write_slot` / watermark Geyser (`SYN-F04`). |
| [`arb-gate`](../crates/arb-gate/src/lib.rs) | `PreTradeChecker::check_exact` & machine d'état persistante `RiskManager` | Rejet fail-closed au démarrage à froid, suivi du solde hub, cooldown après `5` échecs consécutifs (`10 s`), persistance atomique sur arrêt propre. |
| [`arb-executor`](../crates/arb-executor/src/lib.rs) | Constructeurs Direct-CPI 5 venues (`dex_cpi/`), Kamino Flashloan `0,1 bp`, `AltManager`, compilateur/confirmation V0, inspecteur `pallas_tob` | Frais flash `u128` exacts, priorité Agave `div_ceil`, plancher `min_return = repay + tx_fee + tip + min_profit`, settle ALT $s > s_0$, confirmation V0 `i128`-first. |
| [`arb-metrics`](../crates/arb-metrics/src/lib.rs) | Compteurs atomiques sans verrou (`AtomicU64` / `AtomicI64`) & exporteur HTTP Prometheus `:9091` | PnL signé en lamports (`AtomicI64`), télémétrie par relais (`Blockrazor` / `Jito`), compteurs d'appels RPC et Pallas. |
| `solana-arb` (`src/*`) | Orchestration HFT (`main.rs`, `hot_loop.rs`), rejeu exact (`bin/replay.rs`) & PoC fork (`bin/poc_*`) | Zéro verrou `std::sync` détenu à travers `.await`, parité mathématique exacte entre `hot_loop.rs` et `replay.rs`, garde de hash genesis mainnet sur PoC. |

### 1.2 Pipeline Séquentiel des `9` Étages d'Exécution (Cycle HFT)

```mermaid
flowchart LR
    S1["1. Boot RT & Fail-Closed (main.rs, arb-config, arb-rt)"] --> S2["2. Ingestion Geyser Push & Parsers 6 DEX (arb-network, arb-dex-parsers)"]
    S2 --> S3["3. AccountStore Watermark & Graphe Log-Taux W (arb-quote-exact, arb-graph)"]
    S3 --> S4["4. Oracle Tropical DFS Cycles Simples wSOL (arb-tropical)"]
    S4 --> S5["5. Sélection Portefeuille MILP Binaire HiGHS (arb-solver)"]
    S5 --> S6["6. Sizing Concave Entier q* & Marche Runner-Up (arb-quote-exact, sizing)"]
    S6 --> S7["7. Tip Brut, Frais Agave & Portes Fail-Closed (arb-gate, hot_loop)"]
    S7 --> S8["8. Compilation V0 Atomique Kamino + 5-Venue CPI + ALT (arb-executor)"]
    S8 --> S9["9. Double Sim, Envoi BlockRazor/Jito & Règlement V0 i128 (confirmation)"]
```

1. **Étage 1 — Initialisation Fail-Closed & Isolation Temps Réel (`src/main.rs`, `arb-config`, `arb-rt`)** : Chargement TOML avec expansion d'environnement, vérification `--features solana` et `AppConfig::validate_live_ready()`, test pré-boot du kill-switch, verrouillage mémoire `arb_rt::init_rt` (`mlockall`), puis construction explicite d'un runtime Tokio à 3 workers épinglés sur `[brain_cpu, network_cpu, execution_cpu]` (`SCHED_FIFO` sur worker `0`, `prefault_stack`).
2. **Étage 2 — Ingestion Yellowstone Geyser & Décodage Binaire (`arb-network`, `arb-dex-parsers`)** : Réception en flux poussé depuis eRPC Francfort des mises à jour de pools, coffres SPL (`VaultTracker`) et tick/bin arrays sur les 6 programmes DEX souscrits, complétée hors boucle chaude par l'oracle persistant `decimals_store.tsv`.
3. **Étage 3 — Snapshot Watermarké & Matrice Log-Taux Routable (`arb-quote-exact`, `arb-graph`)** : Mise à jour de `SnapshotService` et de l'`AccountStore` à watermark monotone (`exact_max_slot_lag = 2`, réinitialisé sur coupure de flux) ; construction de la matrice routable $W_{ij} = \ln(r_{ij})$ filtrée par `scanner.dexes`, `stale_pool_ttl_ms`, `min_pool_liquidity_usd` et pénalité d'impact MLOFI (`mlofi_k`).
4. **Étage 4 — Énumération Tropicale DFS (`arb-tropical`)** : Recherche branch-and-bound `find_simple_cycles` de cycles simples fermés sur wSOL de longueur $l \in [l_{\min}, l_{\max}^{\text{CU}}]$ dans la bande $\alpha \in (0, 0{,}20]$, plafonnée par `brain.max_candidates`.
5. **Étage 5 — Sélection Portefeuille MILP Binaire HiGHS (`arb-solver`)** : Résolution du programme mixte en nombres entiers $\max \sum_c [(\alpha_c - \beta_c) q_c - (\gamma_c + \varepsilon) z_c]$ sous contraintes de budget $B$, couplage big-M $q_c \le d_c z_c$, cardinalité $\sum z_c \le K_{\max}$ et budget de latence $\sum \ell_c z_c \le 151{,}8\text{ ms}$, avec repli déterministe `tropical_top1_fallback`.
6. **Étage 6 — Redimensionnement Concave Entier Bit-Exact & Marche Runner-Up (`arb-quote-exact`, `arb-graph::sizing`, `arb-solver::sizing`)** : Construction des quoters bornés à `MAX_TX_ARRAYS = 3` (`build_at_slot_bounded`), encadrement binaire exact du domaine réalisable $[q_{\text{lo}}, q_{\text{hi}}]$, maximisation entière $q^*$ de $G(q) = \text{out}_{\text{last}}(q) - R(q)$, propagation de `pnl_gross_sol` et `leg_amounts_raw`, et marche B2 sur les seconds choix jusqu'à `16` tentatives.
7. **Étage 7 — Calcul du Tip sur Brut, Frais Agave & Portes Fail-Closed (`arb-gate`, `src/hot_loop.rs`)** : Calcul de `dynamic_tip` sur `pnl_gross_sol`, calcul entier de `tx_fee_lamports` (base + priorité Agave `div_ceil`), validation `real_net_sol >= min_profit`, coupe-circuit glissant `[REVERT-GATE]` (`40 %` sur 20 TXs), `PreTradeChecker::check_exact`, `check_cycle_joint_freshness`, `RouteMapper` scopé et rejet strict Token-2022.
8. **Étage 8 — Compilation V0 Atomique Kamino + Direct-CPI (`arb-executor`)** : Assemblage `[ComputeUnitLimit, ComputeUnitPrice, Kamino::FlashBorrow, DexCpiSwap x L, Kamino::FlashRepay, TipTransfer]` avec `min_return` final couvrant intégralement `repay + tx_fee + dynamic_tip + min_profit`, compression `AltManager` (attente de slot $s > s_0$ post-extension), vérification des plafonds V0 ($\le 1232\text{ octets}$, $\le 64$ comptes verrouillés) et signature via blockhash caché asynchrone (TTL `2 s`).
9. **Étage 9 — Double Simulation, Envoi Anti-Double-Soumission & Règlement V0 (`arb-network`, `arb-executor::confirmation`)** : Simulation `simulateTransaction` (`Processed`, `sig_verify: true`) exigée sur la TX primaire BlockRazor **et** sur la TX signée distincte de repli Jito ; soumission primaire BlockRazor ; bascule vers Jito uniquement si `BlockrazorError::is_definitely_not_accepted()` est vrai ; confirmation V0 (`maxSupportedTransactionVersion: 0`) créditant le delta réel `i128` uniquement après `ConfirmedOk`.

---

## 2. Analyse Mathématique & Chirurgie des Bugs Corrigés (Stream 1)

### 2.1 Bug Class A — Critique Argent Réel : Double Déduction du Tip, Porte Inversée & Vecteur de Perte On-Chain `min_return`

Soit $q^* \in \mathbb{N}^*$ le montant optimal emprunté en lamports de wSOL auprès de Kamino Lend, $R(q^*) = q^* + F_{\text{flash}}(q^*)$ le montant exact à rembourser en wSOL, et $\text{out}_{\text{last}}(q^*)$ la sortie en lamports de wSOL du dernier swap du cycle. Le surplus brut du cycle (avant frais réseau SOL natif et tip validateur) vaut :

$$G_{\text{lamports}}(q^*) = \text{out}_{\text{last}}(q^*) - R(q^*), \qquad G_{\text{SOL}}(q^*) = \frac{G_{\text{lamports}}(q^*)}{10^9}$$

#### A1 — Perte structurelle du PnL brut dans `SelectedCycle`
- **Fichiers corrigés** : [`crates/arb-solver/src/lib.rs`](../crates/arb-solver/src/lib.rs) (lignes `39-54`, `240-265`, `450-457`) et [`crates/arb-graph/src/sizing.rs`](../crates/arb-graph/src/sizing.rs) (lignes `425-445`).
- **Diagnostic** : `resize_cycle` calculait exactement `r.sized.gross` ($G_{\text{SOL}}$) ainsi que `r.pnl_net` après déduction d'une estimation de frais et de part de tip, mais `SelectedCycle` ne transportait que `pnl_net_sol`.
- **Remédiation** : Ajout du champ explicite `pub pnl_gross_sol: f64` à `arb_solver::SelectedCycle`, renseigné par `r.sized.gross` lors du redimensionnement exact/courbe (`plan_attempts_exact`) et par $(\alpha_c - \beta_c) \cdot q_c$ dans le modèle linéaire MILP et `tropical_top1_fallback`.

#### A2 — Double déduction du tip dynamique (`24,35 %` au lieu de `58,03 %` du brut)
- **Fichiers corrigés** : [`src/hot_loop.rs`](../src/hot_loop.rs) (lignes `1148-1153`), [`crates/arb-network/src/tip_oracle.rs`](../crates/arb-network/src/tip_oracle.rs), [`crates/arb-solver/src/sizing.rs`](../crates/arb-solver/src/sizing.rs) (lignes `628-632`), [`src/bin/replay.rs`](../src/bin/replay.rs).
- **Équation avant correction (fausse)** : En injectant $\Pi_{\text{net,init}} \approx (1 - s) G_{\text{SOL}}$ (avec $s = 0{,}580308$) dans `calculate_dynamic_tip`, l'enchère calculée hors plancher devenait :
  $$T_{\text{avant}} = s \cdot \Pi_{\text{net,init}} \approx s(1 - s) G_{\text{SOL}} = 0{,}580308 \times 0{,}419692 \, G_{\text{SOL}} \approx 0{,}24355 \, G_{\text{SOL}}$$
  soit une **sous-enchère systématique d'un facteur $1 / (1 - s) \approx 2{,}38\times$** face aux searchers concurrents sur Jito/BlockRazor.
- **Équation après correction (exacte)** :
  $$T_{\text{lamports}} = \max\!\Big(\text{round}\big(\text{clamp}(s, 0, 0{,}95) \cdot \max(G_{\text{SOL}}, 0) \cdot 10^9\big),\; T_{\text{p75}},\; T_{\min}\Big)$$

#### A3 — Omission des frais de priorité Agave `div_ceil` & inversion logique de la porte `[TIP] cycle skipped`
- **Fichiers corrigés** : [`crates/arb-executor/src/tx_builder.rs`](../crates/arb-executor/src/tx_builder.rs) (lignes `59-87`), [`src/hot_loop.rs`](../src/hot_loop.rs) (lignes `1159-1171`), [`src/bin/replay.rs`](../src/bin/replay.rs).
- **Frais de priorité exacts Agave** : Conformément à `PrioritizationFeeDetails::calculate_fee` du runtime Agave/Solana, le coût en lamports de `ComputeUnitPrice` est un plafond entier sur `u128` :
  $$F_{\text{prio}} = \left\lceil \frac{\text{CU}_{\text{limit}} \times P_{\mu\text{lamports}}}{1\,000\,000} \right\rceil = \texttt{(cu\_limit as u128 * micro\_lamports as u128).div\_ceil(1\_000\_000)}$$
  $$F_{\text{tx}} = \text{round}(F_{\text{base,SOL}} \cdot 10^9) + F_{\text{prio}}, \qquad F_{\text{tx,SOL}} = \frac{F_{\text{tx}}}{10^9}$$
- **Porte de rentabilité avant vs après** : L'ancienne condition rejetait tout cycle vérifiant `tip_sol + base_tx_fee_sol >= selected.pnl_net_sol`, soit $s G + F_{\text{base}} \ge (1 - s) G - F_{\text{base}} \iff (2s - 1) G + 2 F_{\text{base}} \ge 0$, ce qui est **mathématiquement toujours vrai dès que $s > 0{,}50$** ($s = 0{,}580308$). La porte corrigée évalue directement l'identité comptable exacte :
  $$\Pi_{\text{net,SOL}} = G_{\text{SOL}} - \frac{T_{\text{lamports}}}{10^9} - F_{\text{tx,SOL}}, \qquad \text{Cycle accepté} \iff \big(\Pi_{\text{net,SOL}} > 0\big) \land \big(\Pi_{\text{net,SOL}} \ge \Pi_{\min,\text{SOL}}\big)$$

#### A4 — Vecteur critique de perte réelle en SOL natif sur le `min_return` wSOL du dernier leg
- **Fichiers corrigés** : [`crates/arb-executor/src/tx_builder.rs`](../crates/arb-executor/src/tx_builder.rs) (lignes `99-112`, `258-289`), [`src/hot_loop.rs`](../src/hot_loop.rs) (lignes `1627-1651`).
- **Preuve du vecteur de perte pré-fix** : Sur Solana, l'emprunt et le remboursement Kamino s'exécutent dans le compte **wSOL ATA** du bot, tandis que $F_{\text{tx}}$ et le transfert `JitoTip` ($T$) sont débités du compte **SOL natif** du signataire :
  $$\Delta_{\text{wSOL}} = \text{out}_{\text{last}} - R(q^*), \qquad \Delta_{\text{SOL natif}} = -(F_{\text{tx}} + T), \qquad \Delta_{\text{richesse totale}} = \text{out}_{\text{last}} - \big(R(q^*) + F_{\text{tx}} + T\big)$$
  Or le code pré-fix fixait $\text{min\_return}_{\text{last}} = R(q^*) + \lfloor \Pi_{\text{net}} \cdot 10^9 \rfloor$. Puisque $s = 58{,}03 \% > 50 \%$, on a $\Pi_{\text{net}} = (1-s)G - F_{\text{tx}} < sG + F_{\text{tx}} = T + F_{\text{tx}}$. Par conséquent, tout glissement adverse intra-slot plaçant la sortie effective dans l'intervalle ouvert à droite :
  $$\text{out}_{\text{last}} \in \Big[\, R(q^*) + \lfloor \Pi_{\text{net}} \cdot 10^9 \rfloor,\;\; R(q^*) + F_{\text{tx}} + T \,\Big)$$
  satisfaisait $\text{out}_{\text{last}} \ge \text{min\_return}_{\text{last}}$ et $\text{out}_{\text{last}} \ge R(q^*)$ : **la transaction réussissait on-chain (`ConfirmedOk`), payait intégralement le tip $T$ et les frais $F_{\text{tx}}$, et infligeait une perte nette certaine $\Delta_{\text{richesse totale}} < 0$** (jusqu'à $-(2s - 1)G - 2 F_{\text{tx}}$ par transaction).
- **Invariant atomique post-fix** : `compute_min_last_leg_surplus_lamports` impose désormais :
  $$\text{min\_return}_{\text{last}} = R(q^*) + F_{\text{tx}} + T + \lceil \Pi_{\min,\text{SOL}} \cdot 10^9 \rceil$$
  Dès lors, pour toute exécution non révertie ($\text{out}_{\text{last}} \ge \text{min\_return}_{\text{last}}$) :
  $$\Delta_{\text{richesse totale}} = \text{out}_{\text{last}} - R(q^*) - F_{\text{tx}} - T \ge \lceil \Pi_{\min,\text{SOL}} \cdot 10^9 \rceil \ge 0$$
  Tout glissement sous ce seuil déclenche l'échec immédiat de l'instruction finale de swap CPI et le **rollback atomique complet** de l'emprunt Kamino et du transfert de tip.

---

### 2.2 Bug Class B — Parité Entière `u128` des Frais Flashloan Kamino (`0,1 bp`)

- **Fichiers corrigés** : [`crates/arb-executor/src/tx_builder.rs`](../crates/arb-executor/src/tx_builder.rs) (lignes `41-52`, `312-313`), [`crates/arb-executor/src/flashloan.rs`](../crates/arb-executor/src/flashloan.rs), en parité avec [`crates/arb-solver/src/sizing.rs`](../crates/arb-solver/src/sizing.rs) (lignes `566-574`).
- **Diagnostic** : L'expression flottante `(borrow_lamports as f64 * fee_bps / 10_000.0).ceil() as u64` perdait des bits significatifs lors de la conversion `u64 -> f64` au-delà de $2^{53} = 9\,007\,199\,254\,740\,992$ (produisant un écart de $-1$ lamport dès $q = 10\,000\,000\,000\,000\,001$, soit un risque d'échec `FlashRepay` on-chain) et exposait aux imprécisions de représentation binaire de `0.1 / 10_000.0`.
- **Formule entière exacte `u128` (`compute_flash_fee_lamports`)** : Avec $\text{BPS\_SCALE} = 10^8$ et $\text{DENOM} = 10\,000 \times 10^8 = 10^{12}$ :
  $$F_{\text{flash}}(q, f_{\text{bps}}) = \left\lceil \frac{q \times \text{round}(f_{\text{bps}} \cdot 10^8)}{10^{12}} \right\rceil$$
  Pour Kamino Lend ($f_{\text{bps}} = 0{,}1\text{ bp} \iff \text{rate} = 10^{-5}$, $\text{fee\_num} = 10^7$), $\frac{10^7}{10^{12}} = \frac{1}{100\,000}$ exact, identique bit-à-bit à `repay_ceil_u128(q, 1e-5) - q` sur tout le domaine `0..=u64::MAX`.

---

### 2.3 Bug Class C — Algorithmes de Dimensionnement Discret, Précision de Confirmation & Hygiène Concurrency

| Sous-classe | Fichiers & Lignes | Défaut Identifié | Correction & Garantie Mathématique |
|---|---|---|---|
| **C1a — Écrasement `old_f1` dans `argmax_unimodal_int`** | [`crates/arb-solver/src/sizing.rs:507-532`](../crates/arb-solver/src/sizing.rs) | Lors d'une réduction d'intervalle où le nouveau point droit `n2` coïncidait avec l'ancien `x1`, `f1` était réévalué avant d'être recopié dans `f2`, corrompant la mémoïsation de la section dorée. | Sauvegarde tuple `(old_x1, old_f1, old_x2, old_f2)` avant mise à jour de `f1` et `f2`. |
| **C1b — Bracketing 3-régions à `q_max = 100 SOL` sur pools 3-arrays fins** | [`crates/arb-solver/src/sizing.rs:259-559`](../crates/arb-solver/src/sizing.rs), [`crates/arb-graph/src/sizing.rs:222-330`](../crates/arb-graph/src/sizing.rs) | À `q_max = 100 SOL`, un préfixe `ZeroAmount` (ex. `1` lamport SOL $\to 0$ unité $6$-décimales) combiné à un large suffixe `InsufficientLiquidity` au-delà de `MAX_TX_ARRAYS = 3` pouvait faire manquer une fenêtre étroite ou stagner sur un plateau discret d'arrondi entier. | Partition monotone `TooSmall` / `Valid(out)` / `TooLarge`, recherche exponentielle + dichotomie exacte $O(\log Q)$ ($\le 37$ évaluations à $10^{11}$ lamports), résolution explicite des plateaux $f(x_1) = f(x_2)$ et scan terminal exhaustif (`SCAN = 24`). |
| **C2 — Delta de confirmation V0 entier `i128` prioritaire** | [`crates/arb-executor/src/confirmation.rs:60-81, 184-193`](../crates/arb-executor/src/confirmation.rs) | L'utilisation prioritaire de `ui_amount: Option<f64>` introduisait une perte de précision flottante JSON sur les grands soldes SPL/wSOL avant soustraction. | `token_balance_delta_ui` parse d'abord `amount` brut en `i128` et calcule $(r_{\text{post}} - r_{\text{pre}}) / 10^d$ avant tout repli `ui_amount` ; `redact_url` ajouté sur les erreurs `getTransaction`. |
| **C3 — Masquage systématique d'URLs gRPC & gardes numériques** | [`crates/arb-network/src/grpc_stream.rs:33-36, 252-255, 284-288, 359-362`](../crates/arb-network/src/grpc_stream.rs), [`tip_oracle.rs`](../crates/arb-network/src/tip_oracle.rs), [`solana_tx.rs`](../crates/arb-executor/src/solana_tx.rs) | Risque d'exposition de paramètres de requête dans les logs de connexion/erreur Yellowstone gRPC ; conversions flottantes de PnL vers `u64`. | Enveloppement systématique dans `arb_config::redact_url(...)` ; clamps finis non négatifs et `.round() as u64`. |
| **C4 — Compteur global de rejets parser sans condition de course** | [`crates/arb-dex-parsers/src/lib.rs:306-340`](../crates/arb-dex-parsers/src/lib.rs) | `assert_eq!(after - before, 1)` sur le compteur global partagé `OnceLock` pouvait échouer aléatoirement lorsque d'autres tests unitaires exécutaient `parse_account` en parallèle. | Remplacement par l'invariant monotone concurrent-safe `assert!(after - before >= 1)` (et `>= 3`). |

---

## 3. Tableau de Bord Exact des Tests Cargo & Preuve E2E de Latence

### 3.1 Vérification Séquentielle Sans Contention CPU (`CARGO_TARGET_DIR=C:/arb-target`)

| Suite / Commande Exécutée | Résultat Vérifié | Détail des Cibles |
|---|---|---|
| `cargo check --workspace --bins --tests --examples --features solana` | **`EXIT 0` (`0` erreur, `0` warning `rustc`)** | `13` packages, `4` binaires, `2` exemples, `27` cibles de test. |
| `cargo test --workspace --features solana --no-fail-fast` | **`777 passed, 0 failed, 1 ignored`** | `27` exécutables de tests + `11` suites de doc-tests (seul ignoré : sonde live payante `erpc_probe_plain_vs_bidi_subscribe`). |
| `cargo test --workspace --no-fail-fast` *(features par défaut)* | **`757 passed, 0 failed, 1 ignored`** | `24` exécutables de tests + `11` suites de doc-tests. |
| `python deploy/pallas/t1_smoke_test.py --self-test` | **`12 / 12 PASS` (`EXIT 0`)** | Validation hors-ligne 2 ports (`:8080`/`:9100`), `redact`, `maxIn = u64::MAX`, rejet routeur mort `6m2CDdhR...`. |
| `python tools/monte_carlo_production_sim.py --self-test` | **`6 / 6 PASS` (`EXIT 0`, `85,12 s`)** | Reproductibilité bit-à-bit, monotonie $\partial\mathbb{E}[\text{PnL}]/\partial\tau > 0$ et $\partial\mathbb{E}[\text{PnL}]/\partial\lambda > 0$, dominance d'ablation `post >= pre`, machine de risque & audit zéro secret. |
| `python tools/monte_carlo_production_sim.py` | **`EXIT 0` (`596,23 s`)** | `100 000` jours/régime $\times$ `5` régimes $\times$ `2` paliers + `4 000` trajectoires 30j + grille frontière `8 x 9` (`zero_secrets = PASS`). |

#### Ventilation complète des `777` tests (`--features solana`) vs `757` tests (défaut)

| Cible Cargo | Défaut (`passed/failed/ignored`) | `--features solana` (`passed/failed/ignored`) |
|---|---:|---:|
| `arb-config` (`lib`) | `40 / 0 / 0` | `40 / 0 / 0` |
| `arb-dex-parsers` (`lib`) | `51 / 0 / 0` | `51 / 0 / 0` |
| `arb-executor` (`lib`) | `151 / 0 / 0` | `154 / 0 / 0` |
| `arb-gate` (`lib`) | `34 / 0 / 0` | `34 / 0 / 0` |
| `arb-graph` (`lib`) | `118 / 0 / 0` | `118 / 0 / 0` |
| `arb-math` (`lib`) | `45 / 0 / 0` | `45 / 0 / 0` |
| `arb-metrics` (`lib`) | `18 / 0 / 0` | `18 / 0 / 0` |
| `arb-network` (`lib`) | `61 / 0 / 1` | `61 / 0 / 1` |
| `arb-quote-exact` (`lib` + `mainnet_swaps` + `orca_detection_crossval` + `property_and_diff_audit`) | `28 / 0 / 0` (`16+2+1+9`) | `28 / 0 / 0` (`16+2+1+9`) |
| `arb-rt` (`lib`) | `5 / 0 / 0` | `5 / 0 / 0` |
| `arb-solver` (`lib`) | `36 / 0 / 0` | `36 / 0 / 0` |
| `arb-tropical` (`lib`) | `18 / 0 / 0` | `18 / 0 / 0` |
| `solana-arb` (`src/main.rs` + `src/bin/replay.rs` + `poc_fork` + `poc_cpmm_swap`) | `4 / 0 / 0` *(bins `solana` gardés)* | `12 / 0 / 0` (`4+8+0+0`) |
| `tests/flaw_verification.rs` | `19 / 0 / 0` | `19 / 0 / 0` |
| `tests/integration.rs` | `23 / 0 / 0` | `23 / 0 / 0` |
| `tests/phase_a_part3_verification.rs` | `7 / 0 / 0` | `11 / 0 / 0` |
| `tests/pre_deploy_audit.rs` | `34 / 0 / 0` | `34 / 0 / 0` |
| `tests/production_readiness.rs` | `34 / 0 / 0` | `34 / 0 / 0` |
| `tests/sizing_retry.rs` | `2 / 0 / 0` | `2 / 0 / 0` |
| `tests/trading_flow_audit.rs` | `26 / 0 / 0` | `26 / 0 / 0` |
| [`tests/ultra_e2e_latency_emulation.rs`](../tests/ultra_e2e_latency_emulation.rs) *(nouveau Stream 2)* | `3 / 0 / 0` | `8 / 0 / 0` |
| Doc-tests (`11` crates librairies) | `0 / 0 / 0` | `0 / 0 / 0` |
| **TOTAL CERTIFIÉ** | **`757 / 0 / 1`** | **`777 / 0 / 1`** |

---

### 3.2 Preuve d'Intégration Bout-en-Bout sur Cluster Mock Localhost (`tests/ultra_e2e_latency_emulation.rs`)

La suite [`tests/ultra_e2e_latency_emulation.rs`](../tests/ultra_e2e_latency_emulation.rs) instancie sur `127.0.0.1:0` un cluster complet émulant **eRPC Edge JSON-RPC**, **BlockRazor Francfort**, **Jito Block Engine** et **OKX Pallas (`:8080`/`:9100`)** avec injection déterministe de latence LogNormale (`SplitMix64` + `Box-Muller`) :

1. **`test_0` (Déterminisme `SplitMix64` / `Box-Muller`)** : Reproductibilité exacte des échantillons LogNormaux et du skew inter-slots sans `ln(0)`.
2. **`test_1` (Happy-Path Multi-DEX 6 Venues & Parité Exacte `1` Lamport)** : Injection de fixtures binaires mainnet réelles des 6 venues $\to$ `AccountStore` watermarké $\to$ `arb-graph` $\to$ `find_simple_cycles` $\to$ MILP HiGHS $\to$ `plan_attempts_exact` $\to$ `calculate_dynamic_tip(pnl_gross_sol)` $\to$ `PreTradeChecker::check_exact` $\to$ compilation V0 signée (`1 116 octets <= 1 232 octets`, `<= 60` verrous) $\to$ `simulateTransaction` (`10–25 ms`) $\to$ BlockRazor `/sendTransaction` $\to$ `getTransaction(maxSupportedTransactionVersion: 0)` $\to$ parité exacte au lamport près entre `fetch_realized_delta_sol`, `RiskManager` et le profit entier attendu.
3. **`test_2` (Skew Inter-DEX & Reset Watermark Reconnexion Geyser)** : Injection de mises à jour d'âges mixtes (`|\Delta\text{slot}| > 2`) et de régressions de slot à la reconnexion $\to$ blocage à `100 %` par `build_at_slot_bounded` et `check_cycle_joint_freshness` (`0` TX compilée/envoyée).
4. **`test_3` (Front-Run Concurrent dans la Fenêtre de Perte Pré-Fix `[repay + pnl_net_old, repay + tx_fee + tip)`)** : Déplétion partielle du pool pendant `L_geyser + L_compute` plaçant exactement la sortie finale dans la zone qui réussissait à perte avant le correctif **A4** $\to$ violation du nouveau `min_return` détectée par `simulateTransaction`, **`0` TX soumise, `0` SOL perdu**.
5. **`test_4` (Anti-Double-Soumission BlockRazor `502` vs Repli Jito Dual-Sim sur `400`)** : Une erreur ambiguë `502 Bad Gateway` / timeout bloque strictement le repli Jito (`!is_definitely_not_accepted()`), tandis qu'un rejet explicite `400` déclenche la simulation dédiée de la TX Jito puis sa livraison propre au Block Engine.
6. **`test_5` (Course Post-Sim Revert `-5 000` Lamports & Coupe-Circuit `[REVERT-GATE]`)** : Séquence de `12` TXs atterries avec `> 40 %` de reverts post-simulation (`lamports_post = lamports_pre - 5_000`) $\to$ comptabilisation exacte `-0,000005 SOL`, activation du cooldown `RiskManager` et arrêt automatique par `[REVERT-GATE]`.
7. **`test_6` (Boucle Locale OKX Pallas `:8080`/`:9100` & Garde `swap_tob_v3` Zéro Commission)** : Validation Borsh des instructions `swap_tob_v3`, acceptation à commission nulle, rejet dur de toute commission/trim non nulle, du routeur mort `6m2CDdhR...` et de tout décalage de slot `> 1`.
8. **`test_7` (Benchmark `1 000` Ticks & Preuve du Budget `151,8 ms`)** : Mesure wall-clock réelle des 7 étages de calcul Rust combinée aux RTT Francfort émulés (`calibration/e2e_latency_emulation_report.json`).

---

### 3.3 Distribution Empirique des Latences par Étage vs Budget `151,8 ms`

Mesures issues de [`calibration/e2e_latency_emulation_report.json`](../calibration/e2e_latency_emulation_report.json) (`1 000` ticks mesurés après `20` ticks de chauffe, graine `0x20261127B34C1000`, profil `debug` non optimisé — borne supérieure conservatrice du binaire `--release` où `compute_total` médian est de `~2,60 ms` selon [`docs/p37b_bench_results.md`](p37b_bench_results.md)) :

| Étage Mesuré / Émulé | `min` (ms) | `mean` (ms) | `p50` (ms) | `p95` (ms) | `p99` (ms) | `max` (ms) |
|---|---:|---:|---:|---:|---:|---:|
| `parse` (décodage binaire 6 DEX) | `0,552` | `0,636` | `0,597` | `0,850` | `0,959` | `6,091` |
| `snapshot` (`SnapshotService` + `AccountStore`) | `0,236` | `0,320` | `0,286` | `0,525` | `0,588` | `0,992` |
| `graph_matrix` (matrice routable log-taux $W$) | `0,056` | `0,073` | `0,065` | `0,116` | `0,127` | `0,184` |
| `tropical_dfs` (`find_simple_cycles`) | `0,035` | `0,044` | `0,039` | `0,066` | `0,078` | `0,144` |
| `highs_milp` (solveur binaire HiGHS) | `1,844` | `2,905` | `2,529` | `4,350` | `9,517` | `43,746` |
| `exact_resize` (quoters entiers 3-arrays + section dorée) | `2,961` | `3,954` | `3,562` | `6,534` | `7,783` | `17,409` |
| `gate_tx_compile` (portes + compilation/signature V0 `1116 B`) | `3,559` | `4,440` | `4,031` | `6,824` | `7,830` | `26,981` |
| **Sous-total `compute_total` *(profil `debug`)* ** | **`9,597`** | **`12,372`** | **`10,977`** | **`19,684`** | **`29,734`** | **`57,891`** |
| `L_geyser` (livraison flux eRPC Francfort) | `0,875` | `2,530` | `2,370` | `4,230` | `5,388` | `7,933` |
| `L_sim` (RTT Edge `simulateTransaction` + SVM) | `6,335` | `14,989` | `14,390` | `22,828` | `26,423` | `35,433` |
| `L_relay` (ingress HTTP/QUIC BlockRazor / Jito Francfort) | `0,582` | `1,460` | `1,397` | `2,303` | `2,946` | `3,607` |
| **TOTAL BOUT-EN-BOUT `e2e_total`** | **`20,055`** | **`31,351`** | **`30,131`** | **`41,664`** | **`50,045`** | **`77,198`** |
| **Marge résiduelle vs budget `151,800 ms`** | `+131,745` | `+120,449` | **`+121,669`** | **`+110,136`** | **`+101,755`** | **`+74,602`** |

> **Conformité au budget calibré (`151,769 ms` / `151,8 ms`)** : **`1 000 / 1 000` ticks (`100,0 %`)** respectent strictement le budget de latence, même en binaire `debug` non optimisé (`p99 = 50,045 ms`, soit **33,0 %** du budget total et **12,5 %** de la période de slot Solana de `400 ms`).

---

## 4. Résultats Monte Carlo de Production (`100 000` Jours/Régime, `R1..R5`)

Simulation vectorisée exécutée via [`tools/monte_carlo_production_sim.py`](../tools/monte_carlo_production_sim.py) et enregistrée dans [`calibration/monte_carlo_verdict.json`](../calibration/monte_carlo_verdict.json) :
- **Graine déterministe** : `20261127` (`100 000` journées de 24h par régime $\times$ `5` régimes $\times$ `2` paliers de capital + `4 000` trajectoires séquentielles AR(1) sur 30 jours + `72` cellules de frontière 2D à variables aléatoires communes CRN).
- **Provenance de calibration** : `calibration/part3_offline_verdict.json` (`21` logs live, `1 943 674` lignes, élimination gratuite de `69,54 %` soit `1 362,98/jour` de fantômes multi-slots par `SYN-F04`/`SYN-H09`), `calibration/WINNER_params.json` ($s = 58{,}0308 \%$, $B = 28{,}4772\text{ SOL}$), `calibration/e2e_latency_emulation_report.json` détecté et chargé dans `sources_loaded` avec prior de calcul `--release` Francfort (`compute_p50_ms_used = 2,60 ms` issu de `docs/p37b_bench_results.md`).
- **Modèle de survie concurrentielle** : Loi de Weibull $S(t) = \exp(-(t / \tau_{\text{comp}})^{1{,}35})$ évaluée en $t_{\text{sim}}$ (préemptions antérieures filtrées gratuitement par `simulate_before_send`) puis survie conditionnelle $S(t_{\text{exec}})/S(t_{\text{sim}})$ pondérée par la probabilité de gain d'enchère de tip.

### 4.1 Palier `Canary` (`0,50 SOL` Wallet / `2,00 SOL` Flash / Plancher Hub `0,25 SOL`)

| Régime ($\lambda_{\text{true}} = 80/\text{j}$) | $\mathbb{E}[\text{PnL/j}]$ (SOL) | Médiane (SOL) | `p5` / `p1` (SOL) | `VaR99` / `CVaR99` (SOL) | `DD99` 30j (SOL) | $\mathbb{E}[\text{PnL 30j}]$ (SOL) | `P(+1j)` / `P(+30j)` | `P(halt)` | Wins/j (`Win %`) | Sim Caught / Reverts / j | Crédits eRPC/j | Sharpe Ann. |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| **`R1` Hostile** ($\tau=25\text{ ms}$, floor `75k`) | **`+0,004258`** | `+0,003165` | `-0,000015` / `-0,000035` | `0,000035` / `0,000042` | `0,000090` | `+0,1278` | `87,69 %` / `100 %` | `27,71 %` | `2,42` (`36,25 %`) | `35,39` / `4,26` | `262 261` | `17,63` |
| **`R2` Conservateur Francfort** ($\tau=50\text{ ms}$, `50k`) | **`+0,020946`** | `+0,017147` | `+0,003798` / `+0,001089` | `0,000000` / `0,000000` | `0,000035` | `+0,6295` | `99,71 %` / `100 %` | `20,70 %` | `11,83` (`72,67 %`) | `21,39` / `4,45` | `264 110` | `25,97` |
| **`R3` Base Calibré RT** ($\tau=85\text{ ms}$, `36k`) | **`+0,048657`** | `+0,043404` | `+0,011710` / `+0,005075` | `0,000000` / `0,000000` | `0,000020` | `+1,4632` | `99,98 %` / `100 %` | `0,65 %` | `27,43` (`89,24 %`) | `14,54` / `3,31` | `267 186` | `32,09` |
| **`R4` Colocalisé + Pallas** ($\tau=120\text{ ms}$, `36k`) | **`+0,074717`** | `+0,067335` | `+0,020616` / `+0,010313` | `0,000000` / `0,000000` | `0,000015` | `+2,2442` | `99,996 %` / `100 %` | `0,001 %` | `42,06` (`96,92 %`) | `7,34` / `1,34` | `267 979` | `34,02` |
| **`R5` Stress Reverts Non-Protégés** (`100 %` burn `5k`, `150k`) | **`+0,004723`** | `+0,003734` | `-0,000010` / `-0,000050` | `0,000050` / `0,000050` | `0,000130` | `+0,1422` | `94,83 %` / `100 %` | `92,62 %` | `2,62` (`26,66 %`) | `10,89` / `7,21` | `255 719` | `19,53` |

### 4.2 Palier `Prod` (`2,00 SOL` Wallet / `28,48 SOL` Flash / Plancher Hub `0,50 SOL`)

| Régime ($\lambda_{\text{true}} = 80/\text{j}$) | $\mathbb{E}[\text{PnL/j}]$ (SOL) | Médiane (SOL) | `p5` / `p95` (SOL) | `VaR99` / `CVaR99` (SOL) | `DD99` 30j (SOL) | $\mathbb{E}[\text{PnL 30j}]$ (SOL) | `P(+1j)` / `P(+30j)` | `P(halt)` | Wins/j (`Win %`) | TXs `ConfirmedOk < 0` | Crédits eRPC/j (`p99`) | Sharpe Ann. |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| **`R1` Hostile** ($\tau=25\text{ ms}$) | **`+0,013918`** | `+0,005917` | `-0,000015` / `+0,052829` | `0,000035` / `0,000042` | `0,000090` | `+0,4159` | `87,69 %` / `100 %` | `27,71 %` | `2,42` (`36,25 %`) | **`0`** | `262 261` (`468 561`) | `10,19` |
| **`R2` Conservateur Francfort** ($\tau=50\text{ ms}$) | **`+0,067892`** | `+0,049326` | `+0,005898` / `+0,190112` | `0,000000` / `0,000000` | `0,000035` | `+2,0434` | `99,71 %` / `100 %` | `20,71 %` | `11,83` (`72,67 %`) | **`0`** | `264 111` (`477 556`) | `19,18` |
| **`R3` Base Calibré RT** ($\tau=85\text{ ms}$) | **`+0,157672`** | `+0,131876` | `+0,026173` / `+0,372333` | `0,000000` / `0,000000` | `0,000020` | `+4,7523` | `99,98 %` / `100 %` | `0,65 %` | `27,43` (`89,24 %`) | **`0`** | `267 188` (`489 410`) | `25,60` |
| **`R4` Colocalisé + Pallas** ($\tau=120\text{ ms}$) | **`+0,242191`** | `+0,208792` | `+0,050952` / `+0,543030` | `0,000000` / `0,000000` | `0,000015` | `+7,2768` | `99,996 %` / `100 %` | `0,001 %` | `42,07` (`96,92 %`) | **`0`** | `267 981` (`490 040`) | `28,49` |
| **`R5` Stress Reverts Non-Protégés** ($\tau=45\text{ ms}$) | **`+0,015466`** | `+0,007536` | `-0,000010` / `+0,055014` | `0,000050` / `0,000050` | `0,000130` | `+0,4644` | `94,83 %` / `100 %` | `92,62 %` | `2,62` (`26,66 %`) | **`0`** | `255 719` (`452 816`) | `10,99` |

> **Maîtrise du Risque de Queue & des Crédits RPC** :
> - Même sous le régime adversarial **`R5`** (où **100 %** des transactions battues après simulation brûlent `5 000` lamports on-chain et où le tip plancher grimpe à `150 000` lamports), le disjoncteur `[REVERT-GATE]` (`40 %` sur fenêtre glissante de `20` TXs après `10` échantillons) coupe le moteur après `7,21` reverts moyens, bornant la `VaR99` journalière à **`0,000050 SOL` (`50 000` lamports $\approx 0{,}0075\text{ \$}$)** et le drawdown `p99` sur 30 jours à **`0,000130 SOL`**.
> - La consommation eRPC moyenne reste comprise entre **`255 719` et `267 981` crédits/jour** (`< 270k`, `p99 <= 490 040`), soit **moins de `27 %`** du plafond contractuel de `1 000 000 crédits/jour` (`P(> 1M) = 0,0 %` sur l'ensemble des régimes).

---

### 4.3 Étude d'Ablation Avant vs Après Chirurgie **Bug Class A**

| Régime (`Prod 28,48 SOL`) | Pré-Fix Complet (A1+A2+A3+A4) $\mathbb{E}[\text{PnL/j}]$ | Pré-Fix A4 Seul (`min_return` non protégé) $\mathbb{E}[\text{PnL/j}]$ | **Post-Fix Stream 1** $\mathbb{E}[\text{PnL/j}]$ | Gain Net Récupéré / Jour (et `/ 30j`) | TXs `ConfirmedOk` en Perte / Jour (A4 seul $\to$ Post-Fix) |
|---|---:|---:|---:|---:|---:|
| `R1` Hostile ($\tau=25\text{ ms}$) | `+0,005116 SOL` | `+0,013375 SOL` | **`+0,013918 SOL`** | **`+0,008801 SOL/j`** (`+0,264 SOL/30j`) | `0,2244 / j` $\to$ **`0,0000 / j`** |
| `R2` Conservateur ($\tau=50\text{ ms}$) | `+0,006900 SOL` | `+0,067239 SOL` | **`+0,067892 SOL`** | **`+0,060993 SOL/j`** (`+1,830 SOL/30j`) | `0,8918 / j` $\to$ **`0,0000 / j`** |
| `R3` Base Calibré ($\tau=85\text{ ms}$) | `+0,010710 SOL` | `+0,155671 SOL` | **`+0,157672 SOL`** | **`+0,146961 SOL/j`** (`+4,409 SOL/30j`) | `1,7999 / j` $\to$ **`0,0000 / j`** |
| `R4` Colocalisé Pallas ($\tau=120\text{ ms}$) | `+0,024397 SOL` | `+0,240078 SOL` | **`+0,242191 SOL`** | **`+0,217794 SOL/j`** (`+6,534 SOL/30j`) | `1,7130 / j` $\to$ **`0,0000 / j`** |
| `R5` Stress Reverts (`150k` floor) | `+0,002185 SOL` | `+0,014089 SOL` | **`+0,015466 SOL`** | **`+0,013280 SOL/j`** (`+0,398 SOL/30j`) | `0,3447 / j` $\to$ **`0,0000 / j`** |

1. **Correction A2+A3 (Enchère sur brut + porte non inversée)** : Multiplie par **`14,7x`** le PnL journalier espéré en régime `R3 Prod` (`+0,010710` $\to$ `+0,157672 SOL/j`, victoires atterries passant de `1,07/j` à `27,43/j`).
2. **Correction A4 (`min_return` couvrant `tx_fee + tip + min_profit`)** : Élimine **100 %** des `0,22` à `1,80` transactions quotidiennes qui atterrissaient auparavant avec `ConfirmedOk` mais un delta SOL+wSOL négatif (`0` occurrence sur `1 000 000` de journées simulées).

---

### 4.4 Frontière de Rentabilité 2D ($\lambda_{\text{true}} \times \tau_{\text{comp}}$) — Palier `Prod` (`SOL / jour`)

Espérance $\mathbb{E}[\text{PnL/jour}]$ (en SOL, `4 000` jours CRN par cellule) en fonction du taux d'arrivée de vraies dislocations $\lambda_{\text{true}}$ (`/jour`) et de la demi-vie de compétition $\tau_{\text{comp}}$ (`ms`) :

| $\lambda_{\text{true}}$ \ $\tau_{\text{comp}}$ | `15 ms` | `25 ms` | `40 ms` | `50 ms` | `75 ms` | `85 ms` | `100 ms` | `120 ms` | `160 ms` |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| **`5 / j`** | `+0,00036` | `+0,00134` | `+0,00394` | `+0,00564` | `+0,00864` | `+0,00950` | `+0,01074` | `+0,01191` | `+0,01365` |
| **`10 / j`** | `+0,00063` | `+0,00275` | `+0,00822` | `+0,01157` | `+0,01732` | `+0,01894` | `+0,02125` | `+0,02371` | `+0,02714` |
| **`20 / j`** | `+0,00106` | `+0,00537` | `+0,01629` | `+0,02294` | `+0,03510` | `+0,03850` | `+0,04305` | `+0,04782` | `+0,05463` |
| **`40 / j`** | `+0,00225` | `+0,01077` | `+0,03049` | `+0,04413` | `+0,07084` | `+0,07840` | `+0,08784` | `+0,09759` | `+0,11113` |
| **`80 / j`** *(calibré)* | `+0,00437` | `+0,01817` | **`+0,05362`** | **`+0,08424`** | **`+0,14225`** | **`+0,15813`** | **`+0,17726`** | **`+0,19650`** | **`+0,22267`** |
| **`150 / j`** | `+0,00768` | `+0,02419` | **`+0,08394`** | **`+0,14765`** | **`+0,26710`** | **`+0,29726`** | **`+0,33380`** | **`+0,36988`** | **`+0,41825`** |
| **`300 / j`** | `+0,01067` | `+0,02733` | **`+0,12678`** | **`+0,26596`** | **`+0,53138`** | **`+0,59361`** | **`+0,66558`** | **`+0,73755`** | **`+0,83433`** |
| **`500 / j`** | `+0,01156` | `+0,02892` | **`+0,15662`** | **`+0,38472`** | **`+0,88475`** | **`+0,98960`** | **`+1,10655`** | **`+1,22770`** | **`+1,38954`** |

- **Point mort on-chain pur ($\mathbb{E}[\text{PnL}] > 0$)** : Atteint sur **100 % de la grille** (jusqu'à $\tau_{\text{comp}} = 15\text{ ms}$, `+0,00437 SOL/j` à $\lambda = 80/\text{j}$ en `Prod` et `+0,00141 SOL/j` en `Canary`) car l'asymétrie pay-off (`simulate_before_send` gratuit en SOL + rollback atomique Kamino + `[REVERT-GATE]`) plafonne structurellement les pertes de revert.
- **Seuil de rentabilité opérationnelle nette d'infrastructure (`>= +0,05 SOL/j` et `P(halt) < 25 %`)** : Requiert $\tau_{\text{comp}} \ge 45\text{–}50\text{ ms}$ à $\lambda_{\text{true}} = 80/\text{j}$ en palier `Prod` (`+0,08424 SOL/j`, `P(halt) = 13,7 %` à `50 ms`), ou $\tau_{\text{comp}} \ge 85\text{ ms}$ en palier `Canary` (`+0,04891 SOL/j`, `P(halt) = 0,60 %`).

---

## 5. Protocole de Déploiement Live & Portes de Promotion `Canary → Prod`

### 5.1 Configuration des Deux Paliers Séquencés

| Paramètre | Étape 1 — `Canary Mainnet` | Étape 2 — `Production Calibrée` |
|---|---|---|
| **Binaire requis** | `cargo build --release --features solana` | `cargo build --release --features solana` |
| **Hôte cible** | Serveur Ubuntu 24.04 LTS dédié Francfort (`8 vCPU / 16 Go`, isolé de tout serveur tiers existant) | Même hôte Francfort avec isolation RT (`[rt] enabled = true`, `SCHED_FIFO`, `mlockall`) |
| **Capital Wallet (`SOL` natif + ATA wSOL)** | **`0,50 SOL`** (`min_hub_balance_sol = 0,25 SOL`) | **`2,00 SOL`** (`min_hub_balance_sol = 0,50 SOL`) |
| **Budget Flashloan Kamino (`budget_sol`)** | **`2,00 SOL`** (`0,1 bp`) | **`28,48 SOL`** (`28,4772 SOL` `arb_pareto` t#23) |
| **Garde-fous d'exécution actifs** | `simulate_before_send = true`, `exact_max_slot_lag = 2`, `MAX_TX_ARRAYS = 3`, `max_revert_rate_pct = 15 %..40 %` | Identiques + optionnel Pallas `:8080`/`:9100` après passage empirique de la **Gate T1** |

### 5.2 Portes Quantitatives Obligatoires de Promotion (`Canary → Prod`)

La bascule de `budget_sol = 2,00 SOL` vers `budget_sol = 28,48 SOL` est autorisée **uniquement si les 7 conditions conjointes suivantes sont validées** sur la télémétrie Canary réelle :

1. **Fenêtre minimale d'observation** : $\ge 48\text{ heures}$ continues en ligne **et** $\ge 50$ transactions soumises au relais.
2. **Taux de victoire des transactions atterries** : $\text{WinRate}_{\text{landed}} \ge 70{,}0\,\%$ (référence Monte Carlo : `72,67 %` en `R2`, `89,24 %` en `R3`).
3. **Taux de revert on-chain post-simulation** : $\text{RevertRate}_{\text{landed}} \le 15{,}0\,\%$ (avec coupe-circuit automatique dur `[REVERT-GATE]` à `40,0 %` sur 20 TXs).
4. **Intégrité absolue du plancher `min_return` (Invariant A4)** : **`0` transaction `ConfirmedOk` présentant un delta net réalisé `(SOL natif + wSOL) < 0 lamport`**.
5. **Fidélité du modèle de profit** : PnL net cumulé réalisé $\ge +0{,}025\text{ SOL}$ **et** ratio $\frac{\text{PnL réalisé}}{\text{PnL exact modélisé}} \ge 0{,}50$.
6. **Stabilité de la machine de risque** : **`0` événement d'arrêt critique `RiskManager` / `[REVERT-GATE]`** sur la fenêtre de qualification.
7. **Sobriété en crédits RPC** : Consommation eRPC mesurée $< 500\,000\text{ crédits/jour}$ (sous le coupe-circuit dur de `1 000 000 crédits/jour`).

### 5.3 Déclencheurs Automatiques d'Arrêt Immédiat (`Kill / Demotion Triggers`)

- **Violation d'atomicité financière** : Toute transaction `ConfirmedOk` unique affichant $\Delta_{\text{SOL}} + \Delta_{\text{wSOL}} < 0$ déclenche l'arrêt immédiat (`kill.txt`) et l'audit du carnet d'instructions.
- **Dérive de compétition / reverts** : Taux de revert glissant sur 20 TXs $> 40{,}0\,\%$ après $\ge 10$ échantillons (`[REVERT-GATE]` auto-halt).
- **Protection du capital de frais** : Franchissement à la baisse de `min_hub_balance_sol` (`0,25 SOL` en Canary / `0,50 SOL` en Prod).
- **Dérive quota fournisseur** : Dépassement soutenu de `500 000 crédits eRPC/jour` sans PnL net positif correspondant, ou atteinte du plafond dur `1 000 000 crédits/jour`.

---

## 6. Certificat de Sécurité, d'Hygiène Git & de Conformité Opérationnelle

- **Audit Zéro Secret (`PASS — 0 fuite`)** : Inspection exhaustive de `git status -sb`, `git diff`, [`tests/ultra_e2e_latency_emulation.rs`](../tests/ultra_e2e_latency_emulation.rs), [`tools/monte_carlo_production_sim.py`](../tools/monte_carlo_production_sim.py), [`calibration/e2e_latency_emulation_report.json`](../calibration/e2e_latency_emulation_report.json), [`calibration/monte_carlo_verdict.json`](../calibration/monte_carlo_verdict.json), [`README.md`](../README.md) et du présent document : **`0` clé API réelle (`ak_`, `server_`, `?api-key=`), `0` keypair brute, `0` fuite d'environnement `build_env.bat`, `0` connexion ou référence active vers un hôte tiers de production hors périmètre**.
- **Verrouillage des Profils de Configuration (`10 / 10 PASS`)** : Les `9` fichiers `config*.toml` versionnés ainsi que le profil local ignoré `config_live5.toml` conservent explicitement **`dry_run = true`** et **`simulate_before_send = true`**.
- **Intégrité Multi-Plateforme `Cargo.lock` (`PASS`)** : `Cargo.toml` inchangé (`0` diff), `Cargo.lock` propre conservant intégralement les entrées `source` et `checksum` du registre `crates.io` pour `autotools` et `protobuf-src` (compatibilité Linux Francfort garantie).

---

### Conclusion Certifiée

1. **Architecture Logicielle, Formules & Sécurité Atomique : `GO PRODUCTION VALIDÉ`**
2. **Déploiement Capital Live : `GO CANARY SÉQUENCÉ (0.50 SOL / 2.00 SOL Flash → Promotion 2.00 SOL / 28.48 SOL Flash)`**
