# Spécification Quantitative Institutionnelle — Audit Multi-Axes, Formules V0 / ALT (3× Agents) & Contrôle Économique eRPC (`2026-12-03`)

<div align="center">

[![Head Commit](https://img.shields.io/badge/main-%40%202687cb7-7C3AED?style=flat-square)](#6-matrice-de-traçabilité--vérification-interne)
[![Live Readiness](https://img.shields.io/badge/quant__live__readiness-9%2F9%20%2B%202%2F2%20PASS-06B6D4?style=flat-square)](#6-matrice-de-traçabilité--vérification-interne)
[![Quant Suite](https://img.shields.io/badge/quant__math__alt__audit-12%2F12%20PASS%20(0.02s)-10B981?style=flat-square)](#6-matrice-de-traçabilité--vérification-interne)
[![HiGHS HFT](https://img.shields.io/badge/highs__hft__audit-10%2F10%20PASS%20(3--19%CE%BCs)-6366F1?style=flat-square)](#33-architecture-hft-zéro-allocation-highsengine-c-api--portefeuille-0-1-set-packing-par-cliques)
[![Workspace Solana](https://img.shields.io/badge/workspace--solana-844%20passed%20%2F%200%20failed-14F195?style=flat-square)](#6-matrice-de-traçabilité--vérification-interne)
[![eRPC Guard](https://img.shields.io/badge/eRPC-%5BCREDIT--GUARD%5D%201M%2Fday-38BDF8?style=flat-square)](#5-économie-rpc--auto-limitation-à-1-000-000-crédits-erpc)

</div>

> [!IMPORTANT]
> **Statut de Certification (`2026-12-03`, Base `origin/main @ 2687cb7`).**
> Ce document complète [`GO_PRODUCTION_VERDICT_2026-11-27.md`](GO_PRODUCTION_VERDICT_2026-11-27.md) en formalisant la synthèse des cinq campagnes postérieures au verdict initial :
> 1. **`577f060`** — Colocation Linux 100 % gRPC & Phase In-Simple Tests A / B / C clé en main ([`REAL_WORLD_TEST_PLAYBOOK.md`](REAL_WORLD_TEST_PLAYBOOK.md)).
> 2. **`62f5526`** — Discipline budgétaire eRPC (`1 000 000` tokens/jour : `[CREDIT-GUARD]`, `[RPC-METER]` pondéré, `0` burn `dry_run` passif).
> 3. **`ed333e0`** — Audit Quantitatif Spécialisé sur **5 axes** + **Triple Vérification Multi-Agents (3/3)** des formules binaires Solana `VersionedMessage::V0` / `AddressLookupTable`, des variétés AMM `Q64.64`, de la linéarisation MILP et du bilan dual `wSOL` / `SOL` neutre en loyer ATA (`12 / 12` [`quant_math_alt_audit.rs`](../tests/quant_math_alt_audit.rs)).
> 4. **`74f68d8`** — Moteur C-API persistant zéro-allocation `HighsEngine` (`0` thread OS), Branch-and-Bound exact de Dantzig (`3–12 µs p50`, `843x` speedup) et Optimiseur Post-Sizing `0-1` Set-Packing par Cliques (`3–19 µs p50`, `10 / 10` [`highs_hft_audit.rs`](../tests/highs_hft_audit.rs)).
> 5. **`2687cb7`** — Durcissement Pré-Live Grandeur Nature : Direct-CPI borné aux seuls arrays initialisés (`swap_ix_bounded` / `swap2_ix_bounded`), clamp Orca Splash (`32 896`), éviction Geyser des pools désactivés, rejet SPL `state == 2` gelé, isolation PumpSwap, BlockRazor `"fast"` sans `"revertProtection"`, requeue `Processed -> Confirmed` et coupe-circuit `max_daily_loss_sol` (`9 / 9` [`quant_live_readiness_audit.rs`](../tests/quant_live_readiness_audit.rs), **`844 / 0 / 1`** `--features solana`, **`814 / 0 / 1`** défaut, `0` warning `rustc`).

---

## 0. Synthèse Exécutive des 5 Axes Quantitatifs

| Axe Quantitatif | Diagnostic Premier Principe | Failles Critiques & Hautes Éliminées (`ed333e0` / `62f5526` / `577f060`) | Preuve & Invariant Certifié |
|---|---|---|---|
| **Axe 1 — Géométrie Binaire V0, ALT & Locks Agave** | La compilation V0 détermine simultanément le respect du MTU UDP (`1 232 B`) et du plafond de locks runtime (`64`). | Correction du socle V0 (`104 B` sans ALT, `138 B` avec `1` ALT, `-31 B/clé`), exclusion des clés ALT sur Jito/BlockRazor tips et `sysvar::instructions`, passage complet `&candidates` au rollover `> 256`, synthèse déterministe ALT en `dry_run = true`, canonisation `"RaydiumCPMM"` (`10` comptes / `24 B`). | `0` octet d'écart face à `bincode::serialize` sur 2, 3 et 4 legs (`~680–990 B <= 1 232 B`, `34–56 locks <= 64`). |
| **Axe 2 — Variétés AMM `Q64.64`, Frais & Direct-CPI** | Toute divergence d'arrondi entier ou d'offset vault/frais fabrique un arbitrage fantôme ou un revert coûteux. | Déduction de `protocol_fees + fund_fees + creator_fees` dans `raydium_cpmm::parse` (purge `+34,8 %` d'inflation spot), priorité stride V2 `168 B` sur Raydium CLMM, correction `MAX_SQRT_PRICE_X64` CLMM + `sqrt_price_limit_x64 = 0` (anti-*partial fill*), support Orca `DynamicTickArray`, frais de volatilité Meteora DLMM (`1e9`), bornage `power_factor <= 18`. | `63/63` swaps mainnet à `0` lamport d'écart + `quant_cpmm_*`, `quant_dlmm_*`, `quant_orca_*`, `quant_raydium_clmm_*`. |
| **Axe 3 — Oracle Tropical, MILP Linéaire & Sizing Concave** | Le solveur HiGHS sélectionne un portefeuille avant la maximisation concave ; toute distorsion entre objectif MILP et fonction de coût réelle casse le ranking. | Remplacement du diviseur biaisé `1 + s` (qui surestimait le profit net de **`+50,85 %`** au ratio Optuna $s = 0{,}580308$) par la linéarisation exacte $\alpha_o = \beta + (1 - s)(\alpha - \beta)$, découpage `poolA|poolB` dans `extract_cycle_pools`, `Sized.q_raw: Option<u64>` sans perte flottante, garde `[ANCHOR]` WSOL. | Parité algébrique $< 10^{-12}$ entre objectif MILP et `net_after_costs` à $q = 1\text{ SOL}$ (`quant_milp_gross_tip_*`). |
| **Axe 4 — Bilan Flashloan `wSOL`/`SOL` & Neutralité Loyer ATA** | En exécution atomique, Kamino opère dans le compte wSOL ATA tandis que `tx_fee`, `tip` et `CreateIdempotent` débitent le SOL natif. | Neutralisation de `2 039 280` lamports/ATA dans `realized_delta_sol_with_ata_rent` (supprime les fausses pertes enregistrées par `RiskManager` sur nouveaux mints) + désemballage automatique `close_wsol_ata_ix` (`tag = 9`) via `maybe_unwrap_wsol_if_native_low` sous `0,05 SOL`. | Comptabilité exacte SOL + wSOL + ATA rent + protection anti-famine gaz native (`quant_confirmation_ata_*`). |
| **Axe 5 — Budget Crédits eRPC & Isolation Linux RT** | Un flux Geyser non borné ou un re-fetch décimales/blockhash en boucle épuise 1M crédits avant toute convergence Canary. | Disjoncteur horaire & journalier `[CREDIT-GUARD]`, compteur pondéré `[RPC-METER]`, `0` appel RPC en attente `dry_run`, coalescence des requêtes `decimals`, `poll_slot_leaders = false` par défaut, isolation RT `[1, 0, 0]`. | Plafond strict `< 1 000 000` crédits/j (`~255–268k/j` en régime normal Francfort). |

---

## 1. Dérivation Triple-Agents des Formules Binaires Solana `V0` & `ALT`

### 1.1 Équation Binaire Exacte de `VersionedTransaction(VersionedMessage::V0)`

Trois agents indépendants ont audité les formats de sérialisation `bincode` / `short_u16` de `solana_sdk::message::v0::Message` et `solana_sdk::transaction::VersionedTransaction`. Ils ont convergé vers l'équation identique implémentée dans `exact_v0_wire_size_formula` et `exact_v0_message_size` ([`crates/arb-executor/src/alt_manager.rs`](../crates/arb-executor/src/alt_manager.rs#L36-L130)) :

$$\text{Bytes}(\text{V0}) = \operatorname{short\_u16}(S) + 64S + 4 + \operatorname{short\_u16}(K_{\text{static}}) + 32K_{\text{static}} + 32 + \operatorname{short\_u16}(M) + \sum_{m=1}^{M}\Bigl(1 + \operatorname{short\_u16}(A_m) + A_m + \operatorname{short\_u16}(D_m) + D_m\Bigr) + \operatorname{short\_u16}(T) + \sum_{t=1}^{T}\Bigl(32 + \operatorname{short\_u16}(W_t) + W_t + \operatorname{short\_u16}(R_t) + R_t\Bigr)$$

où l'encodage `short_u16(n)` consomme :

$$\operatorname{short\_u16}(n) = \begin{cases} 1\text{ B} & \text{si } 0 \le n \le 127 \\ 2\text{ B} & \text{si } 128 \le n \le 16\,383 \\ 3\text{ B} & \text{si } n \ge 16\,384 \end{cases}$$

**Décomposition des constantes canoniques ($S = 1$ signataire, tous compteurs $< 128$)** :

| Composant | Taille exacte | Origine Wire Solana V0 |
|---|---|---|
| Signatures (`short_u16(1) + 1 × 64`) | `65 B` | Préfixe signatures Ed25519 |
| Marqueur version + `MessageHeader` (`0x80` + 3 octets) | `4 B` | Préfixe V0 (`1 B`) + 3 compteurs signataires/readonly (`3 B`) |
| Framing `short_u16(K_static)` + `recent_blockhash` | `1 + 32 = 33 B` | Longueur vecteur clés statiques + bloc SHA-256 |
| Framing vecteurs `short_u16(M)` + `short_u16(T)` | `1 + 1 = 2 B` | Nombre d'instructions + nombre de tables ALT |
| **Socle fixe sans ALT (`V0_BASE_OVERHEAD_BYTES`)** | **`104 B`** | $65 + 4 + 33 + 2 = 104\text{ B}$ exact |
| **Surcoût fixe par table ALT (`V0_ALT_TABLE_OVERHEAD_BYTES`)** | **`+34 B / table`** | `32 B` adresse ALT + `short_u16(W_t)` (`1 B`) + `short_u16(R_t)` (`1 B`) |
| **Coût marginal clé statique vs clé ALT** | **`32 B` vs `1 B`** | **Économie nette exacte : `-31 B / clé` déplacée dans l'ALT** |

<div align="center">
  <img src="../assets/v0-alt-wire-anatomy.svg" alt="Triple-Verified Solana V0 Wire Formula, Agave 64-Lock Budget &amp; Dual-Ledger Atomic Settlement" width="100%"/>
</div>

### 1.2 Pourquoi l'Ancienne Heuristique Sous-Estimait les Transactions de `+68` à `+137 B`

L'ancienne estimation (`TX_FIXED_OVERHEAD = 179 B`) omettait `5 B` d'octets de cadrage (`104 B` socle réel au lieu de `99 B`), tout en ne provisionnant que `75 B` forfaitaires pour l'enveloppe d'instructions ($3M + \sum A_m$). Or un cycle Direct-CPI moderne équipé de `CreateIdempotent` ATAs et de 3 à 4 swaps CLMM/DLMM porte $3M + \sum A_m \in [114\text{ B}, 196\text{ B}]$, générant un décalage de **`68` à `137` octets**.

| Topologie Cycle Atomic V0 | $K_{\text{static}}$ | Clés ALT ($W + R$) | Total Locks Agave ($\le 64$) | Taille Exacte V0 ($\le 1\,232\text{ B}$) | Écart vs `bincode` |
|---|---:|---:|---:|---:|---:|
| **2-Hop CPI** (`2 CB + 2 ATA + Borrow + 2 Swaps + Repay + Tip`) | `~15` | `~19` | **`~34 <= 64`** | **`~680 B`** (`55 %` MTU) | **`0 B`** |
| **3-Hop DLMM / CLMM Mix** (`2 CB + 3 ATA + Borrow + 3 Swaps + Repay + Tip`) | `~17` | `~28` | **`~45 <= 64`** | **`~835 B`** (`68 %` MTU) | **`0 B`** |
| **4-Hop DLMM / CLMM Plein** (`2 CB + 4 ATA + Borrow + 4 Swaps + Repay + Tip`) | `~19` | `~37` | **`~56 <= 64`** | **`~990 B`** (`80 %` MTU) | **`0 B`** |

### 1.3 Loi du Plafond Agave `64` Locks & Règles d'Épinglage Statique

1. **Parité exacte des verrous (`exact_ixs_account_locks`)** :
   $$\text{Locks}_{\text{Agave}} = \left|\,\{\text{payer}\} \cup \bigcup_{m=0}^{M-1}\bigl(\{\text{ix}_m.\text{program\_id}\} \cup \{\text{meta}.\text{pubkey} \in \text{ix}_m\}\bigr)\,\right| = K_{\text{static}} + \sum_{t=1}^{T}(W_t + R_t) \le 64$$
   La table ALT elle-même pèse `32 B` sur le réseau mais **ne consomme aucun lock**. La suppression du faux test `ix_accounts + 8 > 64` (ainsi que du compteur partiel cassé `alt_addr_count` dans `hot_loop.rs`) rétablit l'exécution complète des cycles 3 et 4 sauts DLMM/CLMM (`43–56` locks $\le 64$).
2. **Clés interdites en ALT (`K_static` obligatoire)** :
   - Tous les signataires (`payer`) et tous les `program_id` appelés au top-level.
   - `sysvar::instructions` (utilisé par l'introspection Kamino KLend).
   - **Tous les comptes de tip Jito et BlockRazor** : les validateurs et moteurs de bundle inspectent statiquement le destinataire de tip dans `account_keys` sans résoudre les ALT on-chain.
3. **Cycle de vie ALT & Synthèse Déterministe `dry_run`** :
   - En production live : séquencement strict `active_from_slot = extend_slot + 1`, et lors d'un rollover de table pleine (`> 256` clés), passage de **`&candidates` complet** (et non plus `&to_extend` seul) à `ensure_alt_or_create` afin que la nouvelle table conserve toutes les clés partagées (`Kamino`, `wSOL`, `Tokenkeg`).
   - En `dry_run = true` ([`src/hot_loop.rs`](../src/hot_loop.rs#L2218-L2264)) : construction **en mémoire et hors chaîne** d'un `AddressLookupTableAccount` déterministe, permettant de tracer la vraie taille V0 compilée et le vrai compteur `K_static <= max_accounts_per_tx` dès le Test B/C sans écrire `1` lamport sur le ledger.

---

## 2. Variétés AMM `Q64.64`, Frais Dynamiques & Direct-CPI

### 2.1 Audit des Décodeurs & Quotations (`arb-dex-parsers` & `arb-quote-exact`)

| Venue | Correction Chirurgicale | Impact Quantitatif | Référence Code |
|---|---|---|---|
| **Raydium CPMM** | Extraction de `protocol_fees` (`@341/@349`), `fund_fees` (`@357/@365`) et `creator_fees` (`@397/@405`) dans `vault_deduct` au lieu de `(0, 0)`. | Jusqu'à **`25,8 %`** des coffres réels sont des frais protocolaires non négociables ; sans déduction, les réserves effectives étaient gonflées jusqu'à **`+34,8 %`** (arbitrage fantôme). | [`raydium_cpmm.rs`](../crates/arb-dex-parsers/src/raydium_cpmm.rs) |
| **Raydium CPMM Quoter** | Gardes `r0 == 0 \|\| r1 == 0`, `swapped >= rout`, addition `u128` sécurisée des taux et garde `creator_rate == 0 => 0`. | Élimine le bug `0 / 0` sur pools à frais nul et toute panique / soustraction négative près de l'épuisement de réserve. | [`cp.rs`](../crates/arb-quote-exact/src/cp.rs) |
| **Raydium CLMM Parser** | Priorité stride V2 (`168 B`, `>= 10 124 B`) **avant** V1 (`120 B`) dans `parse_raydium_tick_array`. | Évite la lecture d'octets corrompus sur les slots de ticks `1..59` des comptes tick-arrays mainnet v2 de `10 240 B`. | [`tick_array.rs`](../crates/arb-dex-parsers/src/tick_array.rs) |
| **Raydium CLMM Direct-CPI** | Constante `MAX_SQRT_PRICE_X64` corrigée vers Raydium `79_226_673_521_066_979_257_578_248_090` (était celle d'Orca Whirlpool) + forçage `sqrt_price_limit_x64 = 0` + `bitmap_extension` read-only. | Empêche le programme CLMM d'exécuter un **partial fill silencieux** à borne tronquée (`amount_remaining > 0`), garantissant le rollback si l'intégralité d'`amount_in` n'est pas consommée. | [`raydium_clmm.rs`](../crates/arb-executor/src/dex_cpi/raydium_clmm.rs) |
| **Orca Whirlpool** | Support complet des comptes `DynamicTickArray` (discriminateur `[17, 216, 246, 142, 225, 199, 218, 56]`, bitmap 16 B, encodage sparse par tag). | Permet de lire et de traverser les tick arrays dynamiques récents d'Orca Whirlpool dans `AccountStore`. | [`tick_array.rs`](../crates/arb-dex-parsers/src/tick_array.rs) |
| **Meteora DLMM** | Calcul des frais dynamiques complets en échelle $10^9$ (`variable_fee_control` `@16` + `volatility_accumulator` `@40`) dans `meteora_dlmm::parse` + borne `base_fee_power_factor <= 18` & `saturating_pow` dans `dlmm.rs`. | Capture fidèle des frais variables en régime de forte volatilité intra-bloc et immunité contre les débordements `10u128.pow`. | [`meteora_dlmm.rs`](../crates/arb-dex-parsers/src/meteora_dlmm.rs)<br>[`dlmm.rs`](../crates/arb-quote-exact/src/dlmm.rs)<br>[`helpers.rs`](../crates/arb-dex-parsers/src/helpers.rs) |
| **Canonisation Plan TX** | Ajout de `canonical_plan_dex_name` mappant `"raydium_cpmm" -> "RaydiumCPMM"` (`10` comptes, `24 B`). | Supprime la confusion historique `"RaydiumCPMM"` $\to$ `"RaydiumSwap"` (`7` comptes, `17 B`) dans l'estimateur de plan. | [`dex_router_cpi.rs`](../crates/arb-executor/src/dex_router_cpi.rs) |

---

## 3. Solveur MILP, Linéarisation du Tip Brut & Déduplication Synthétique

### 3.1 Correction du Biais `+50,85 %` sur la Fonction Objectif HiGHS

Avant l'audit quantitatif, [`candidates_to_solver_inputs`](../crates/arb-graph/src/pipeline.rs) modélisait le partage de tip $s \in [0, 0{,}95]$ en divisant l'alpha par $k = 1 + s$. Pour un profit brut $G_q = (\alpha - \beta) q$, le profit net réel après tip proportionnel et frais fixes `base_fee` est :

$$\Pi_{\text{net}}(q) = (1 - s)(\alpha - \beta) q - F_{\text{base}} = \Bigl(\bigl[\beta + (1 - s)(\alpha - \beta)\bigr] - \beta\Bigr) q - F_{\text{base}}$$

Le modèle divisant par $(1 + s)$ surévaluait donc le rendement net marginal d'un facteur relatif :

$$\frac{1/(1+s)}{1-s} - 1 = \frac{s^2}{1 - s^2} \xrightarrow{s = 0{,}580308} \mathbf{+50{,}85\,\%}$$

La linéarisation exacte dans `candidates_to_solver_inputs` pose désormais :

$$\alpha_o = \beta + (1 - s)(\alpha - \beta), \qquad \gamma = F_{\text{base}}$$

garantissant une coïncidence exacte (`< 1e-12` SOL sur `quant_milp_gross_tip_linearization_matches_net_after_costs`) entre l'objectif HiGHS et `arb_solver::sizing::net_after_costs`.

### 3.2 Intégrité Structurelle du Graphe & Précision Entière `q_raw`

- **Déduplication des arêtes synthétiques** : `extract_cycle_pools` découpe `ei.pool_ref.split('|')`, désormais câblé en production dans [`plan_attempts_exact_portfolio`](../crates/arb-graph/src/sizing.rs) afin d'interdire toute collision implicite sur un pool intermédiaire.
- **Zéro dérive `u64 -> f64 -> u64`** : `arb_solver::sizing::Sized` et `arb_graph::sizing` propagent `pub q_raw: Option<u64>`, éliminant l'arrondi flottant lors de la construction des `leg_amounts_raw` injectés en Direct-CPI.
- **Garde `[ANCHOR]` WSOL** : `hot_loop.rs` rejette fail-closed tout cycle dont les sommets d'ouverture/fermeture ne coïncident pas strictement avec `WSOL_MINT`, protégeant l'invariant comptable du prêt flash Kamino.

### 3.3 Architecture HFT Zéro-Allocation `HighsEngine` C-API & Portefeuille `0-1` Set-Packing par Cliques

L'audit intégral du code source C++ HiGHS (`561 733` lignes) a révélé deux goulots majeurs dans l'ancien couplage `good_lp` (`2,53 ms p50 / 9,52 ms p99 / 43,75 ms max`) : (1) `HighsTaskExecutor` étant `thread_local`, chaque `thread::spawn` par tick déclenchait la création de `N_cores - 1` threads C++ `std::thread`, et (2) `mip_heuristic_run_feasibility_jump = true` consommait ~`95 ms` de recherche locale pré-racine avant même les 4 itérations simplex. L'architecture implémentée dans [`crates/arb-solver/src/highs_ffi.rs`](../crates/arb-solver/src/highs_ffi.rs) et [`crates/arb-solver/src/lib.rs`](../crates/arb-solver/src/lib.rs) combine :

1. **`solve_mip*` (`3–12 µs` `p50` en `--release`, gain `843x`)** : resserrement exact Big-$M$ $d_{\text{eff},c} = \min(d_c, B)$ + Branch-and-Bound exact de Dantzig sur sac à dos continu (`try_dantzig_bnb_mip`), avec escalade automatique vers l'instance persistante `thread_local!` `HighsEngine` (`threads = 1`, `parallel = "off"`, `feasibility_jump = 0`, `Highs_zeroAllClocks`, interruption coopérative `kCallbackMipInterrupt`, `0` thread OS créé).
2. **`select_portfolio_01` (`3–19 µs` `p50` en `--release` sur $M \in [16, 64]$)** : après le sizing concave exact produisant $(q_c^*, \Pi_{\text{net},c}^*)$, sélectionne le portefeuille globalement optimal disjoint en pools :
   $$\max_{z \in \{0,1\}^M} \sum_{c=1}^M \Pi_{\text{net},c}^*\, z_c \quad \text{s.c.} \quad \sum_{c \ni p} z_c \le 1\ (\forall p),\quad \sum_c q_c^* z_c \le B,\quad \sum_c z_c \le K_{\max},\quad \sum_c \Delta\ell_c z_c \le L - 80\text{ ms}$$
   via une cascade exacte à 3 étages (`O(M)` dominance de préfixe `< 6 µs` $\to$ `u128` Bitmask Clique B&B `11–19 µs` $\to$ `HighsEngine` CSC Clique MIP), alignée sur `effective_bundle_rate_limit_ms` dans [`src/hot_loop.rs`](../src/hot_loop.rs) et conservant les cycles non retenus en queue pour le failover B2.

---

## 4. Règlement Atomique Dual-Ledger & Neutralité Loyer ATA

Sur Solana, un arbitrage flash via Kamino crée un couplage strict entre **deux grands livres** au sein de la même transaction :

$$\Delta_{\text{totale}} = \Delta_{\text{SOL natif}} + \Delta_{\text{wSOL ATA}} + \sum_{a \in \text{ATAs}_{\text{créés}}} \text{Rent}_a$$

1. **Neutralité du loyer ATA (`2 039 280` lamports / ATA)** : lorsqu'une transaction gagnante exécute `CreateIdempotent` pour ouvrir un ou plusieurs ATAs intermédiaires appartenant au `payer` ($2 \times 2\,039\,280 = 4\,078\,560\text{ lamports}$), cette immobilisation capitalisée réduisait le solde SOL natif et était comptabilisée à tort comme une **perte de trading** par `RiskManager`. `realized_delta_sol_with_ata_rent` ([`confirmation.rs`](../crates/arb-executor/src/confirmation.rs)) neutralise désormais le loyer des nouveaux ATAs appartenant au bot.
2. **Recyclage automatique wSOL $\to$ SOL (`maybe_unwrap_wsol_if_native_low`)** : les gains nets des swaps atterrissant dans `user_wsol_ata` tandis que les tips et frais gaz consomment le SOL natif, une instruction `SPL Token::CloseAccount` (`tag = 9`, `close_wsol_ata_ix`) désalloue automatiquement l'ATA wSOL après un `ConfirmedOk` dès que le solde SOL natif passe sous `0,05 SOL` (`MIN_NATIVE_GAS_RESERVE_LAMPORTS`), prévenant toute famine de frais de transaction en exploitation prolongée.

---

## 5. Économie RPC & Auto-Limitation à `1 000 000` Crédits eRPC

Introduit par le commit **`62f5526`** dans [`crates/arb-network/`](../crates/arb-network/src/lib.rs), [`crates/arb-config/`](../crates/arb-config/src/lib.rs) et [`src/hot_loop.rs`](../src/hot_loop.rs) :

1. **Plafond dur `[CREDIT-GUARD]`** : disjoncteurs horaire et journalier pondérés (`1 000 000` crédits/j par défaut, coupe-circuit explicite dès épuisement ou HTTP `401/429`).
2. **Compteur pondéré `[RPC-METER]`** : pondération réaliste par coût méthode eRPC (notamment `getMultipleAccounts = 420` crédits).
3. **`0` burn passif en `dry_run`** : suppression des appels `get_latest_blockhash`, du sondage récurrent `get_slot_leaders` (`poll_slot_leaders = false` par défaut) et des rafraîchissements de solde boot inutiles lorsque l'exécution réelle est désactivée.
4. **Coalescence & `Processed` commitment** : regroupement des requêtes `decimals`, engagement `Processed` et backoff exponentiel scopé sur `exact_fetch`.

---

## 6. Matrice de Traçabilité & Vérification Interne

### Suite Dédiée [`tests/quant_math_alt_audit.rs`](../tests/quant_math_alt_audit.rs) (`12 / 12 PASS` en `0.02s` sous `--features solana`)

| Test Interne | Propriété Mathématique / Système Prouvée | Modules Cibles Couverts |
|---|---|---|
| `quant_v0_short_u16_and_formula_boundaries` | Seuils `short_u16` (`127`/`128`, `16383`/`16384`), socles `104 B` / `34 B` | `arb_executor::alt_manager` |
| `quant_v0_wire_size_and_locks_match_bincode_to_zero_bytes` | Parité exacte `0 B` vs `bincode::serialize` sur cycles 2, 3 et 4 legs + `locks == K_static + W + R <= 64` + épinglage statique `tip_pk` & `sysvar::instructions` | `arb_executor::{alt_manager, tx_builder}` |
| `quant_canonical_cpmm_plan_dex_name` | Mapping canonique `"raydium_cpmm"` $\to$ `"RaydiumCPMM"` (`10` comptes / `24 B`) | `arb_executor::dex_router_cpi` |
| `quant_cpmm_vault_deduct_and_zero_liquidity_guards` | Soustraction `protocol/fund/creator_fees` + gardes `rin == 0` & `creator_rate == 0` | `arb_dex_parsers::raydium_cpmm`, `arb_quote_exact::cp` |
| `quant_dlmm_variable_fee_and_power_factor_bounds` | Frais de volatilité `1e9` (`19 bps = 1 900 ppm`) + rejet `power_factor = 40 > 18` | `arb_dex_parsers::meteora_dlmm`, `arb_quote_exact::dlmm` |
| `quant_orca_dynamic_tick_array_parsing` | Décodage `DynamicTickArray` sparse d'Orca Whirlpool | `arb_dex_parsers::tick_array` |
| `quant_raydium_clmm_max_sqrt_price_and_zero_limit` | `MAX_SQRT_PRICE_X64` Raydium + `sqrt_price_limit_x64 = 0` + `bitmap_ext` read-only | `arb_executor::dex_cpi::raydium_clmm` |
| `quant_milp_gross_tip_linearization_matches_net_after_costs` | Parité $< 10^{-12}$ à $s = 0{,}580308$ entre MILP et `net_after_costs` | `arb_graph::pipeline`, `arb_solver::sizing` |
| `quant_extract_cycle_pools_splits_synth_refs` | Découpage `poolA\|poolB` sur arête synthétique multi-sauts | `arb_graph::pipeline` |
| `quant_sizing_q_raw_avoids_float_roundtrip` | Présence et exactitude de `Sized.q_raw: Option<u64>` | `arb_solver::sizing`, `arb_graph::sizing` |
| `quant_confirmation_ata_rent_neutrality` | Neutralité exacte de `4 078 560` lamports de loyer sur 2 nouveaux ATAs (`+0,000950 SOL`) | `arb_executor::confirmation` |
| `quant_close_wsol_ata_ix_layout` | Disposition SPL Token `CloseAccount` (`tag = 9`, comptes writables & signer) | `arb_executor::confirmation` |

### Comptage Global Certifié sur Workspace (`2026-12-03`, `main @ 2687cb7`)

- **`cargo test --workspace --features solana --no-fail-fast`** : **`844 passed, 0 failed, 1 ignored`** (`41` cibles de test dont `9 / 9` [`quant_live_readiness_audit.rs`](../tests/quant_live_readiness_audit.rs), `10 / 10` [`highs_hft_audit.rs`](../tests/highs_hft_audit.rs) et `12 / 12` [`quant_math_alt_audit.rs`](../tests/quant_math_alt_audit.rs), `0` warning `rustc`).
- **`cargo test --workspace --no-fail-fast`** : **`814 passed, 0 failed, 1 ignored`** (`38` cibles de test, `0` warning `rustc`).
- **`cargo test -p arb-solver --no-default-features --features minilp`** : **`35 passed, 0 failed`**.
- **Hygiène & Sécurité** : `11/11` `config*.toml` sous `dry_run = true` et `simulate_before_send = true`, `68/68` scripts `.sh` sans CRLF (`bash -n` OK), `0` secret ni IP live dans git.
