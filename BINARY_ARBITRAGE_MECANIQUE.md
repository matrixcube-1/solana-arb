# SOLANA-ARB — Mécanique complète du binaire d'arbitrage
### Document technique de référence — pipeline de détection et d'exécution
**Version** : `main @ ea70b4c` — 4 novembre 2026
**Dépôt** : `github.com/matrixcube-1/solana-arb`

---

# Table des matières

1. Vue d'ensemble : la stratégie en une page
2. Architecture du système (schéma ASCII)
3. Le modèle de données : mints, pools, réserves
4. Le graphe fermé : construction de la matrice des log-taux
5. Le déclencheur : hot-scan « shred-following »
6. Le scan tropical : algèbre max-plus et cycles fermés
7. Du candidat au solver : alpha, profondeur, q_max
8. Le MILP : dimensionnement optimal et PnL net
9. L'exécution : la transaction atomique flash-loan
10. Soumission et comptabilité réelle
11. Le design fail-closed : toutes les portes
12. Exemple complet chiffré, de la détection au profit
13. Paramètres opérationnels
14. Limites connues et feuille de route

---

# 1. Vue d'ensemble : la stratégie en une page

Le binaire exploite les **désynchronisations de prix entre DEX** de Solana mainnet. Quand un pool bouge (gros swap, nouveau listing), son prix devient incohérent avec les autres pools portant les mêmes jetons pendant quelques secondes. Le bot :

1. **Observe** en continu l'état de ~5000 jetons via Geyser gRPC (comptes) et le Shredstream (transactions pré-bloc) ;
2. **Modélise** chaque pool comme une arête orientée d'un graphe de taux de change logarithmiques ;
3. **Détecte** les cycles fermés dont le produit des taux excède 1 — un parcours qui rapporte plus qu'il ne coûte ;
4. **Exécute** le cycle gagnant dans **une seule transaction atomique** financée par un flash loan : emprunt → swaps → remboursement → profit résiduel ;
5. **Mesure** le résultat réel on-chain, jamais l'estimation.

Propriété fondamentale : **atomicité**. Soit tout le cycle s'exécute et le prêt est remboursé, soit la transaction revert intégralement. Le capital à risque par tentative se limite aux frais de gas et au tip du relais.

---

# 2. Architecture du système

```
                        ═══════════ SOLANA MAINNET ═══════════
   shreds pré-bloc      comptes pools (7 programmes DEX)   vaults SPL
        │                      │                            │
        ▼                      ▼                            ▼
┌────────────────┐   ┌──────────────────────────────────────────────┐
│ eRPC Shredstream│  │        eRPC Yellowstone Geyser gRPC           │
│  entries + txs  │  │   (pool accounts + subscription vaults dyn.)  │
└───────┬────────┘   └──────────┬───────────────────────┬───────────┘
        │                       │ PoolUpdate            │ balance SPL
        │                       ▼                       │
        │              ┌───────────────────┐            │
        │              │ arb-dex-parsers   │            │
        │              │ raydium_v4/clmm/  │            │
        │              │ cpmm · whirlpool  │            │
        │              │ meteora_dlmm      │            │
        │              │ pumpswap · spl    │            │
        │              └────────┬──────────┘            │
        │                       │ ParsedPool            │ vault→pool
        │                       ▼                       ▼
        │   signal pré-bloc  ┌──────────────────────────────┐
        └───────────────────►│   SnapshotService (arb-graph) │
            (watch set)      │ pools par paire de mints      │
                             │ réserves NORMALISÉES          │
                             │ fraîcheur par vault           │
                             │ liquidity_usd · watch set     │
                             └──────────────┬───────────────┘
                                            │
                       ┌────────────────────┼─────────────────────┐
                       │ HOT SCAN (tick ~200 ms)      FULL SCAN     │
                       │ étoile des pools bougés <2 s (150 ticks)   │
                       ▼                                            ▼
              ┌────────────────────────────────────────────────────────┐
              │  build_log_matrix_from_pools → W (n×n log-taux)        │
              │  arb-tropical : puissances W²…W⁸ (max-plus)            │
              │  diagonale Wᴸ[i][i] = meilleur cycle fermé de long. L  │
              └───────────────────────────┬────────────────────────────┘
                                          │ candidats (alpha brut)
                                          ▼
              ┌────────────────────────────────────────────────────────┐
              │  arb-solver — MILP via good_lp/HiGHS                    │
              │  q_max, profondeur, expected_pnl NET                    │
              └───────────────────────────┬────────────────────────────┘
                                          │ cycles net > 0
                                          ▼
              ┌────────────────────────────────────────────────────────┐
              │  arb-gate RiskManager                                   │
              │  ≤64 locks · dry_run · budget · kill switch             │
              └───────────────────────────┬────────────────────────────┘
                                          ▼
              ┌────────────────────────────────────────────────────────┐
              │  arb-executor                                           │
              │  account_resolver (PDA, vaults orientés)                │
              │  tx_builder (dex réel/jambe, min_return ≥ repay)        │
              │  tx_compiler (ALT, locks exacts) → SignedTx             │
              └───────────────────────────┬────────────────────────────┘
                                          │ tx signée base64
                                          ▼
                          ┌──────────────────────────────────┐
                          │ BlockRazor Francfort (SWQoS)      │
                          │ Jito bundles (fallback)           │
                          └───────────────┬──────────────────┘
                                          │ landed ?
                                          ▼
              ┌────────────────────────────────────────────────────────┐
              │  confirmation.rs — pending_txs → delta SOL ON-CHAIN    │
              │  → RiskManager (PnL compté sur le réel)                │
              └────────────────────────────────────────────────────────┘

   Services latéraux : oracle décimales (getMultipleAccounts, retry+pace)
   ALT manager · kill.txt · risk_state.json · arb-metrics · arb-rt
```

---

# 3. Le modèle de données

## 3.1 Mint et index

Chaque jeton (mint SPL) est un **nœud** du graphe. Le `SnapshotService` maintient :

- `mints: Vec<String>` — l'index i d'un mint est sa position dans ce vecteur ;
- `pools: HashMap<pair_key, Vec<PoolReserves>>` où `pair_key = "mintA_mintB"` (ordre trié) ;
- `decimals: HashMap<mint, u8>` — résolues par l'oracle RPC (`decimals` = octet 44 du compte mint) ;
- `price_updated_at: HashMap<pool_addr, Instant>` — fraîcheur du prix ;
- `confirmed_at`, `tick_arrays`, `watch_dirty`.

**Indices de hub** : `hub_indices = [0, 1]` — SOL (`So111…112`) en position 0 et USDC (`EPjFWdd…`) en position 1 du vecteur de mints. Les cycles se ferment sur ces hubs.

## 3.2 PoolReserves : l'arête élémentaire

```
pool_address · dex · token_a_mint · token_b_mint
reserve_a, reserve_b   (unités HUMAINES normalisées, jamais brutes)
reserves_normalized    (les deux décimales sont connues → sinon exclu)
fee_rate               (bps)
liquidity_usd          (2 × côté ancré : USDC×$1 ou SOL×sol_usd_price)
pool_math              ∈ { ConstantProduct, ConcentratedLiq, BinLiquidity }
sqrt_price_x64, liquidity, clmm_tick_data   (CLMM)
active_id, bin_step                          (DLMM)
pool_program, vault_a, vault_b               (exécution)
```

## 3.3 Normalisation — pourquoi elle est vitale

Les réserves on-chain sont en **unités de base** (lamports SOL = 10⁻⁹, USDC = 10⁻⁶, memecoins arbitraires). Comparer des réserves brutes entre mints n'a aucun sens. À l'ingestion :

```
reserve_human = reserve_raw / 10^decimals(mint)
```

Règle fail-closed : **les deux décimales doivent être connues**. Sinon la pool reste en unités brutes et `reserves_normalized = false` → l'arête n'entre pas dans le graphe. Un mint non résolu après 3 tentatives RPC est abandonné pour la session — on ne devine jamais une décimale.

## 3.4 Fraîcheur par vault

Chaque vault a son propre timestamp ; la fraîcheur du **pool** est le minimum des deux :

```
freshness(pool) = min(ts_vault_a, ts_vault_b)
```

Une seule moitié de la paire rafraîchie ne suffit pas : un côté vieux = un prix potentiellement stalé. TTL actif : `stale_pool_ttl_ms` (défaut 60 s, 15 s en config live).

---

# 4. Le graphe fermé : la matrice des log-taux

## 4.1 Définition de l'arête

Pour une arête i→j (pool entre mint i et mint j), le poids est le **log-taux de change** :

```
W[i,j] = ln( montant_j_obtenu / montant_i_investi )
```

calculé pour un trade de référence `q_ref` (config : `reference_trade_sol = 0.1` SOL-équivalent), **frais inclus**. Un poids positif signifie « je reçois plus de valeur en j que je n'investis en i » (mesurée dans l'unité du prix du pool).

Pourquoi le logarithme : un cycle fermé i→j→k→i rapporte `R = r₁·r₂·r₃` ; en log, `ln R = Σ W` — un **produit de taux devient une somme de poids**, ce qui transforme la détection d'arbitrage en un problème de plus long chemin fermé, soluble en algèbre max-plus (§6).

## 4.2 CPMM — produit constant

Pool de réserves `(x, y)`, frais `f` (fraction). Montant investi `a` en X :

```
a_eff = a · (1 − f)
out_y = y · a_eff / (x + a_eff)
W_X→Y = ln( out_y / a )
```

L'arête inverse se calcule symétriquement. Cas réels : Raydium v4, Raydium CPMM, PumpSwap, Meteora pools.

## 4.3 CLMM — liquidité concentrée

Le prix est porté par `sqrt_price_x64` (racine du prix, format Q64.64) et la liquidité active `L`. Le swap traverse les ticks initialisés ; chaque pas dϕ respecte :

```
Δx = L · (1/√p₁ − 1/√p₀)        Δy = L · (√p₁ − √p₀)
```

avec frais appliqués par tranche. **Problème d'unités corrigé** : `sqrt_price_x64` et `L` sont en unités *brutes*. Le wrapper `clmm_log_rate_scaled` convertit :

```
a_raw   = a_human · 10^dec_in
out_raw = traverse_ticks(sqrt_price_x64, L, ticks, a_raw)
W       = ln( out_raw / a_human · 10^−dec_out )
        = ln(out_raw/a_raw) + (dec_in − dec_out)·ln 10
```

Direction : `token_a` ≡ `mint_0` dans les deux parsers CLMM → A→B = `zero_for_one`.

## 4.4 DLMM — liquidité par bins

Pool Meteora : liquidité répartie en bins discrets de prix `P_i`. Seul le **bin actif** (`active_id`, pas `bin_step`) sert la marge courante :

```
P_active = (1 + bin_step/10_000)^active_id

X→Y :  W = +ln P_active + ln(1 − f) + (dec_X − dec_Y)·ln 10
Y→X :  W = −ln P_active + ln(1 − f) + (dec_Y − dec_X)·ln 10
```

Limite connue : traverser plusieurs bins (gros ordres) n'est pas modélisé — approximation bin actif uniquement.

## 4.5 Slippage MLOFI

L'arête de base suppose une taille de référence. La profondeur réelle pénalise :

```
W[i,j]  −=  ln( 1 + k · √( q_ref / reserve_i ) )
```

avec `k = mlofi_k` (config). Petite profondeur → forte pénalité → l'arête meurt.

## 4.6 Conditions de mort d'une arête (`NEG_INF`)

Une arête est tuée (jamais empruntable) si **l'une** des conditions est vraie :

- `reserves_normalized = false` (décimales inconnues) ;
- `price_updated_at` plus vieux que `stale_pool_ttl_ms` ;
- `liquidity_usd < min_pool_liquidity_usd` (plancher >0 → les non-mesurables sont exclus) ;
- état CLMM/DLMM invalide (sqrt_price=0, L=0, bin_step=0 ou >10000, fee NaN/≥1) ;
- timestamp vault manquant.

C'est la propriété **fail-closed** : une donnée douteuse ne produit jamais un faux profit, elle supprime une route.

---

# 5. Le déclencheur : hot-scan « shred-following »

## 5.1 Le problème de latence

Un scan complet W²…W⁸ sur n≈5000 mints coûte ~30 s — à cette cadence, tout spread détecté est déjà refermé. La latence de décision dominait le réseau (critique revue le 3 nov.).

## 5.2 La solution : l'étoile des pools chauds

À chaque tick (~200 ms) :

```
hot_pools = { p | now − price_updated_at[p] ≤ 2 s }   (cap : 200 plus récents)
hot_mints = ∪ mints de hot_pools
scan_pools = { p | token_a_mint(p) ∈ hot_mints ∨ token_b_mint(p) ∈ hot_mints }
scan_mints = [SOL, USDC] ∪ mints de scan_pools     (hubs forcés en 0,1)
```

On reconstruit la matrice W **uniquement sur ce sous-ensemble** (n passe de ~5000 à quelques centaines) → le scan tombe à ~ms–s. Les cycles trouvés sont ceux qui **passent par les mints qui viennent de bouger** — exactement là où naissent les spreads.

Toutes les 150 ticks : scan complet, pour les écarts permanents et la remise à jour de la carte.

Effet mesuré en live : 7–13 candidats nets par scan (vs ~3), cycles à `expected_pnl > 0` réels (~0.4/min), contre 0 en scan horloge pur.

---

# 6. Le scan tropical : algèbre max-plus

## 6.1 Le semi-anneau

On remplace l'algèbre classique `(+, ×)` par le **semi-anneau tropical** `(⊕, ⊗)` :

```
a ⊕ b = max(a, b)        (le "plus" tropical = le max)
a ⊗ b = a + b            (la "fois" tropicale = l'addition)
```

Élément neutre de ⊕ : `−∞` (`NEG_INF`, l'arête morte). Élément neutre de ⊗ : `0`.

## 6.2 Le produit matriciel tropical

```
(A ⊗ B)[i,j] = max_k ( A[i,k] + B[k,j] )
```

Lecture : « le meilleur chemin i→j en deux étapes = max sur tous les relais k de (taux i→k + taux k→j) ».

## 6.3 Les puissances et la diagonale — cœur de la détection

```
W²[i,j] = meilleur log-taux i→j en 2 swaps
W³[i,j] = meilleur log-taux i→j en 3 swaps
…
Wᴸ[i,j] = meilleur log-taux i→j en L swaps
```

**La diagonale** `Wᴸ[i][i]` = meilleur log-taux pour partir de `i` et **revenir à `i`** en L swaps — c'est exactement un **cycle fermé d'arbitrage de longueur L**.

```
alpha_i = Wᴸ[i][i]
ROI_brut = exp(alpha_i) − 1
```

Un `alpha > profit_threshold` (≈ 0, seuil log du profit net requis) produit un `CycleCandidate` : séquence de mints + arêtes (retrouvées via les matrices de parents `p` propagées à chaque produit).

## 6.4 Exemple numérique (3 nœuds)

Mints : `[0]=SOL, [1]=USDC, [2]=BONK`. Matrice W (log-taux, simplifiée) :

```
            →SOL      →USDC     →BONK
SOL    [    −∞        +4.550    +13.80   ]
USDC   [    −4.561    −∞        +9.24    ]
BONK   [    −13.82    −9.25     −∞       ]
```

(Ex : SOL→USDC ≈ +4.55 ≈ ln(94.7 USDC/SOL) ; les arêtes inverses portent les frais d'où −4.561 et non −4.550.)

Calcul de `W²[SOL,USDC]` :

```
max_k ( W[SOL,k] + W[k,USDC] )
= max( −∞ + 4.550,            k=SOL
       4.550 + (−∞),          k=USDC
       13.80 + (−9.25) )      k=BONK
= +4.550   (chemin direct)
```

Diagonale de `W³` — cas d'un spread de 0.5 % entre deux pools SOL↔USDC :

```
W³[SOL,SOL] = W[SOL,USDC] + W[USDC,BONK] + W[BONK,SOL]
            = 4.550 + 9.24 + (−13.82)  = −0.03          (perte)
Variante    = 4.561 + 9.25 + (−13.79)  = +0.021         (profit ~2.1 %)
```

Le candidat `+0.021` passe le seuil → solver.

## 6.5 Complexité et rotation

Chaque produit matriciel est `O(n³)`. Sept puissances pour L=2…8 → le scan complet est la partie la plus chère (d'où le hot-scan, §5). Les longueurs L sont **scannées en rotation** (un L par scan) pour lisser le coût.

---

# 7. Du candidat au solver

Chaque `CycleCandidate` est converti en `solver_input` par `candidates_to_solver_inputs` :

```
alpha   = log-taux du cycle (brut)
beta    = coût fixe total (fees tx + tip + flash, en log)
gamma   = sensibilité slippage
depth   = profondeur minimale des arêtes (SOL-équivalent, via sol_log_prices)
q_max   = taille d'entrée max avant que slippage > marge
```

`sol_log_prices[i] = W[i, sol_idx]` — le meilleur taux i→SOL du graphe, pour exprimer la profondeur de chaque arête en SOL.

Filtrage : `top_k_for_solver` meilleurs candidats par alpha.

---

# 8. Le MILP : dimensionnement et PnL net

## 8.1 Variables et objectif

Pour chaque cycle sélectionné, le solveur (HiGHS via `good_lp`) choisit la taille d'entrée `q` :

```
maximize    PnL(q) = q · (exp(alpha(q)) − 1) − coûts(q)
sous        0 ≤ q ≤ q_max
            q ≤ budget_disponible
            coûts unitaires décroissants en q (fee fixe dilué)
```

`alpha(q)` décroit avec q via le terme MLOFI — il existe un optimum intérieur (trop petit : les coûts fixes dominent ; trop grand : le slippage tue la marge).

## 8.2 Le modèle de coûts complet

```
coûts(q) = Σ_jambes  fee_DEX(q_j)                 (inclus dans W déjà)
         + flash_fee = 9 bps · q                  (Kamino ; Solend 30 bps backup)
         + base_fee  ≈ 0.000005 SOL               (priorité incluse côté config)
         + tip_relais (BlockRazor/Jito, config fees.jito_tip_sol)
         + slippage MLOFI(q)
```

```
expected_pnl = q·exp(alpha) − q − flash_fee·q − base_fee − tip − slippage(q)
```

## 8.3 Verdicts du solveur

- `optimal` — MILP a prouvé l'optimum, `cycles_selected = k` ;
- `timeout_fallback` — délai dépassé → top-1 tropical retenu (approximation acceptée, tracée) ;
- `infeasible` / `nothing_profitable` — rejet, correct.

Règle absolue : **on ne signe rien tant que `expected_pnl ≤ 0`** — ce qui, à tip explicite, garantit qu'aucune opportunité ne dépend d'un tip à zéro pour être saine.

---

# 9. L'exécution : la transaction atomique

## 9.1 Structure de la transaction

```
┌─ Transaction Solana (versionnée, ≤ 1232 octets, ≤ 64 locks) ────────┐
│ ix1  Kamino flashBorrow : +q SOL sur le compte payer                 │
│ ix2  Swap jambe 1 : SOL → tokenA       (pool choisi par le graphe)   │
│ ix3  Swap jambe 2 : tokenA → tokenB                                  │
│  …                                                                    │
│ ixN  Swap jambe L : … → SOL            min_return ≥ flash_repay      │
│ ixN+1 Kamino flashRepay : −(q + 9bps·q) SOL                          │
│                                                                      │
│ Résultat : solde + (SOL_final − q − fees) = profit                  │
│ Si une ix échoue → TOUT revert, y compris le prêt                   │
└──────────────────────────────────────────────────────────────────────┘
```

Le flash loan rend le capital quasi nul : seuls gas + tip sont à risque.

## 9.2 Comptes exacts par DEX

Pour chaque jambe, `account_resolver` construit les comptes réels du protocole :

| DEX | Autorité `pool_authority` |
|---|---|
| Raydium V4 | PDA global `5Q544fKrFoe6tsEbD7S8EmxGTJYAKtTVhAW5Q5pge4j1` |
| Raydium CLMM | le `pool_state` lui-même |
| Raydium CPMM | PDA `["vault_and_lp_mint_auth_seed"]` |
| Orca Whirlpool | le compte whirlpool |
| Meteora DLMM | le `lb_pair` |
| PumpSwap | PDA `["pool-authority", base_mint]` |

**Orientation des vaults** : pour une jambe A→B, source=`vault_a`, dest=`vault_b` ; pour B→A, inversés. Convention vérifiée parser par parser (`vault_a` ↔ `token_a`).

## 9.3 Le plan de transaction

`build_tx_plan_for_provider_with_dex` propage le **DEX réel de chaque jambe** (`DexType` routeur, mapping `dex_name` → enum) — fini l'encodage uniforme `RaydiumSwap`. La dernière jambe porte `min_return ≥ flash_repay_amount` (garantie économique, plus `min_return=1` symbolique). Taille mismatch → `DexTypeMismatch` (fail-closed).

## 9.4 Les gates pré-signature

1. **64 locks** (règle Agave mainnet : 64 comptes read+write max par tx ; la feature 128 est inactive) — vérifié **avant** le provisioning ALT et **exactement** au `try_compile` (clés statiques + chargées) ;
2. **≤ 1232 octets** sérialisés (MTU Solana) ;
3. **dry_run = true** → **aucune écriture on-chain** : pas d'envoi, pas de création/extend ALT (cache en lecture seule) ;
4. Solde hub ≥ `min_hub_balance_sol`, compteur d'échecs consécutifs, cooldown, `kill.txt` file-switch ;
5. `state_path` persiste PnL/solde/compteurs entre redémarrages.

## 9.5 Soumission

- **BlockRazor Francfort** (`frankfurt.solana.blockrazor.io`) — SWQoS, mode `fast`, fenêtre sûre 3, rate-limit clampé au plan (3 TPS → 334 ms) ;
- **Jito bundles** en fallback — canal d'enchère de tips : ne s'arme que si le net couvre le tip.

---

# 10. Soumission et comptabilité réelle

À l'acceptation backend, **rien n'est comptabilisé**. La signature entre dans `pending_txs` ; à chaque tick, `confirmation.rs` :

```
status = getSignatureStatuses(sig)
confirmé → balance(wallet).after − before = delta réel → RiskManager
expiré/échoué → échec enregistré, cooldown éventuel
```

Le PnL officiel est le **delta SOL mesuré on-chain** — l'`expected_pnl` du modèle reste une estimation. C'est la différence entre « le backtest dit +0.03 » et « le wallet a gagné +0.03 ».

---

# 11. Le design fail-closed

| Inconnue / doute | Comportement |
|---|---|
| Décimale mint inconnue | Pool en unités brutes → **hors graphe** |
| Vault frais d'un seul côté | Fraîcheur = min des deux → peut expirer |
| Prix > TTL | Arête morte (`NEG_INF`) |
| Liquidité non mesurable | `liquidity_usd = 0` → sous le plancher >0 → exclue |
| État CLMM/DLMM invalide | `NEG_INF` |
| Mint/lock/fees hors bornes | Rejet au parse ou au build |
| Adresse « mint » non-mint (bug parser historique) | Rejetée par validation owner+len+init |
| Erreur transport RPC | Batch → `None`, retry borné — jamais de décimale inventée |
| DEX non mappé au routeur | `DexTypeMismatch` → pas de plan |
| dry_run | **Zéro** écriture on-chain |

Principe : **une donnée absente supprime une opportunité ; elle n'en crée jamais**.

---

# 12. Exemple complet chiffré

Cycle détecté en hot-scan à 18:12 (live15) :

```
cycle[0] : SOL → tokenX → SOL   (via 2 pools, L=3)
alpha = 0.108243   beta = 0.0369   gamma = 0.00406
depth = 6.09 SOL   q_max = 6.09
expected_pnl = +0.430457 SOL
```

Lecture :
- `alpha ≈ 10.8 %` : le produit brut des taux sur le cycle ≈ e^0.108 ≈ 1.114 → +11.4 % brut.
- `beta ≈ 3.7 %` : coûts fixes logarithmiques (fees + flash + tip).
- `q_max ≈ 6.09` : au-delà de ~6 SOL d'entrée, le slippage efface la marge (profondeur du maillon le plus faible).
- `expected_pnl = +0.43` : net modélisé pour le `q` optimal choisi par le solveur.

Exécution (si live) :

```
ix1  Kamino flashBorrow 6.09 SOL
ix2  swap SOL→X  (pool A : raydium_cpmm, comptes réels résolus)
ix3  swap X→SOL  (pool B : orca_whirlpool, min_return ≥ 6.09·1.0009)
ix4  flashRepay 6.0955 SOL
profit résiduel ≈ +0.43 SOL (modèle) → mesuré on-chain à la confirmation
```

---

# 13. Paramètres opérationnels

| Paramètre | Rôle | Valeur live |
|---|---|---|
| `[scanner].min_pool_liquidity_usd` | plancher de profondeur | 1000 |
| `[scanner].sol_usd_price` | ancre SOL→USD (opérateur, pas Pyth) | 95.0 |
| `[scanner].poll_interval_ms` | tick | 200 |
| `[execution].stale_pool_ttl_ms` | fraîcheur max du prix | 15000 |
| `[execution].preblock_skip_window_ms` | garde pré-bloc | 800 |
| `[execution].dry_run` | aucune écriture on-chain | true |
| `[brain].l_min/l_max` | longueurs de cycle | 3..8 |
| `[brain].reference_trade_sol` | taille de référence des arêtes | 0.1 |
| `[brain].mlofi_k` | coefficient slippage | config |
| `[brain].budget_sol` | plafond d'engagement | 10 |
| HOT_WINDOW / HOT_POOL_CAP / FULL_SCAN_EVERY | hot-scan | 2 s / 200 / 150 ticks (constantes) |

---

# 14. Limites connues et feuille de route

| Limite | Impact | Prochaine étape |
|---|---|---|
| Aucune TX réelle jamais exécutée | Exécution non prouvée on-chain | Canary `dry_run=false`, 0.05 SOL |
| MILP `timeout_fallback` | Sélection approximative | Timeout ↑ ou présélection plus stricte |
| DLMM : bin actif seul | Gros ordres DLMM mal modélisés | Traversal multi-bins |
| `sol_usd_price` manuel | Ancre non-oracle | Lecteur Pyth on-chain |
| Meteora `pools` (non-DLMM) non parsés | Couverture DEX partielle | Parser dédié |
| Hot-scan 5–21 s/L | Toujours plus lent que le slot | Sous-échantillonnage, GPU ou n↓ |
| VPS Windows laptop | Pas de 24/7, latence ~30-80 ms | **Colocation Frankfurt** |

## Séquence de mise en production

```
1. ✅ Pipeline correct + fail-closed + 709 tests      (fait)
2. ✅ Hot-scan shred-following + candidats net+ live   (fait)
3. → Migration Frankfurt (latence shred→submit ≈ 1–5 ms)
4. → Canary réel 0.05 SOL : taux de capture mesuré
5. → Pyth oracle + monitoring + alerting
6. → Production 24/7
```

---

*Document généré pour référence opérationnelle — `solana-arb`, `main @ ea70b4c`.*
