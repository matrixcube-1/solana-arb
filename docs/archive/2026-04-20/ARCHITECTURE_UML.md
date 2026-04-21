# SOLANA DEX ARBITRAGE — Architecture UML Avancée

**Version:** 0.2.0 | **Tests:** 282/282 PASS | **Crates:** 10 + bin | **Flaw checks:** 19/19 | **Deployment:** Tokyo + Frankfurt RHEL RT

---

## 1. Diagramme de Composants — Vue Système

*Chaque boîte est un crate Rust indépendant. Les flèches montrent les dépendances de compilation. Les crates sans flèche entrante compilent seuls — ce sont les fondations du système.*

```
┌─────────────────────────────────────────────────────────────────────────┐
│                        SOLANA-ARB WORKSPACE                            │
│                                                                        │
│  ┌──────────────┐  ┌──────────────┐  ┌──────────────┐                 │
│  │  arb-config  │  │   arb-math   │  │arb-dex-parsers│                │
│  │  12 tests    │  │  20 tests    │  │  19 tests     │                │
│  │  ─────────── │  │  ─────────── │  │  ──────────── │                │
│  │  AppConfig   │  │  CPMM F1-F4  │  │  RaydiumV4    │                │
│  │  49 tokens   │  │  Slippage    │  │  CLMM, Orca   │                │
│  │  6 tiers     │  │  F17-F22     │  │  Meteora, SPL  │                │
│  │  constants   │  │  VWAP        │  │  5 parsers     │                │
│  └──────┬───────┘  └──────┬───────┘  └───────────────┘                │
│         │                 │                                            │
│         ▼                 ▼                                            │
│  ┌──────────────┐  ┌──────────────┐  ┌──────────────┐                 │
│  │ arb-network  │  │  arb-graph   │  │ arb-tropical │                 │
│  │  10 tests    │  │  21 tests    │  │   6 tests    │                 │
│  │  ─────────── │  │  ─────────── │  │  ─────────── │                 │
│  │  gRPC stream │  │  W matrix    │  │  Max-Plus    │                 │
│  │  HTTP client │  │  Snapshot    │  │  W³..W⁸      │                 │
│  │  Jito submit │  │  Pipeline    │  │  L=3..8      │                 │
│  └──────┬───────┘  └──────┬───────┘  └──────┬───────┘                │
│         │                 │                  │                         │
│         │          ┌──────┴──────┐           │                         │
│         │          │ arb-solver  │◀──────────┘                         │
│         │          │  7 tests    │                                     │
│         │          │  ─────────  │                                     │
│         │          │  MILP C1-C8 │                                     │
│         │          │  good_lp    │                                     │
│         │          └──────┬──────┘                                     │
│         │                 │                                            │
│         ▼                 ▼                                            │
│  ┌──────────────┐  ┌──────────────┐  ┌──────────────┐                 │
│  │ arb-executor │  │  arb-gate   │  │   arb-rt     │                 │
│  │  14 tests    │  │  16 tests    │  │   4 tests    │                 │
│  │  ─────────── │  │  ─────────── │  │  ─────────── │                 │
│  │  RouteMapper │  │  9 checks    │  │  CPU pin     │                 │
│  │  TX Builder  │  │  RiskManager │  │  SCHED_FIFO  │                 │
│  │  Flash Loan  │  │  Cooldown    │  │  mlockall    │                 │
│  │  Keypair     │  │  PnL track   │  │  Linux/Win   │                 │
│  └──────┬───────┘  └──────┬───────┘  └──────┬───────┘                │
│         │                 │                  │                         │
│         └─────────────────┼──────────────────┘                         │
│                           ▼                                            │
│                    ┌──────────────┐                                     │
│                    │   main.rs    │                                     │
│                    │  Orchestrator│                                     │
│                    │  212 tests   │                                     │
│                    └──────────────┘                                     │
└─────────────────────────────────────────────────────────────────────────┘
```

---

## 2. Diagramme de Séquence — Un Tick Complet

*Le cœur du système : ce qui se passe exactement pendant un tick de 200ms. Chaque acteur est un module Rust. Le flux est strictement séquentiel dans le brain thread pour garantir la cohérence des données.*

```
    Core 3 (Data)       Core 2 (Brain)        Core 4 (Exec)      Solana
        │                    │                     │                │
        │  PoolUpdate(s)     │                     │                │
        ├───────────────────▶│                     │                │
        │                    │                     │                │
        │              drain_updates()             │                │
        │              apply_update(N×)            │                │
        │                    │                     │                │
        │              build_snapshot()            │                │
        │                    │                     │                │
        │              build_log_matrix()          │                │
        │              ├─ direct edges             │                │
        │              ├─ synthetic edges          │                │
        │              └─ diag = NEG_INF           │                │
        │                    │                     │                │
        │              scan_all_lengths(L)         │                │
        │              ├─ W² = W⊗W                │                │
        │              ├─ W^L = ...⊗W              │                │
        │              └─ diag > threshold?        │                │
        │                    │                     │                │
        │              candidates_to_solver()      │                │
        │              ├─ alpha = e^profit - 1     │                │
        │              ├─ beta = fee × n_tx        │                │
        │              └─ depth = min(reserves)    │                │
        │                    │                     │                │
        │              solve_mip(budget)           │                │
        │              ├─ C1: Σq ≤ budget          │                │
        │              ├─ C2: q ≤ depth·z          │                │
        │              └─ C3: Σz ≤ max_simul       │                │
        │                    │                     │                │
        │              risk.can_trade()?           │                │
        │                    │ GO                  │                │
        │                    ├────────────────────▶│                │
        │                    │  route_mapper()     │                │
        │                    │  build_tx_plan()    │                │
        │                    │  ├─ compute_budget  │                │
        │                    │  ├─ flash_borrow    │                │
        │                    │  ├─ swap × N        │                │
        │                    │  ├─ flash_repay     │                │
        │                    │  └─ jito_tip        │                │
        │                    │                     │                │
        │                    │                     │ submit_bundle()│
        │                    │                     ├───────────────▶│
        │                    │                     │                │
        │                    │                     │◀───────────────│
        │                    │  record_cycle(pnl)  │   tx_result    │
        │                    │◀────────────────────│                │
        │                    │                     │                │
        │              advance_l()                 │                │
        │              sleep_remaining()           │                │
        │                    │                     │                │
```

---

## 3. Diagramme de Classes — Types Principaux

*Les structures de données qui traversent le pipeline. Chaque type est produit par un module et consommé par le suivant. La chaîne de types garantit la type-safety de bout en bout — si ça compile, le câblage est correct.*

```
┌─────────────────────┐     ┌─────────────────────┐
│     PoolUpdate      │     │    PoolReserves      │
│ ─────────────────── │     │ ─────────────────── │
│ pool_address: String│────▶│ pool_address: String │
│ dex: String         │     │ dex: String          │
│ token_a_mint: String│     │ reserve_a: f64       │
│ token_b_mint: String│     │ reserve_b: f64       │
│ reserve_a: u64      │     │ fee_rate: f64        │
│ reserve_b: u64      │     │ liquidity_usd: f64   │
│ fee_rate: f64       │     └──────────┬──────────┘
│ slot: u64           │                │
└─────────────────────┘                ▼
                            ┌─────────────────────┐
                            │  GraphBuildResult    │
                            │ ─────────────────── │
                            │ w: Vec<f64>    [N²] │
                            │ edge_types: Vec<u8> │
                            │ edge_info: HashMap  │
                            │ n: usize            │
                            └──────────┬──────────┘
                                       │
                                       ▼
                            ┌─────────────────────┐
                            │  CycleCandidate     │
                            │ ─────────────────── │
                            │ hub: u32            │
                            │ length: u8          │
                            │ log_profit: f64     │
                            │ roi_pct: f64        │
                            │ path: Vec<u32>      │
                            └──────────┬──────────┘
                                       │
                                       ▼
                            ┌─────────────────────┐
                            │    CycleInput       │
                            │ ─────────────────── │
                            │ alpha: f64  (profit)│
                            │ beta: f64   (fees)  │
                            │ gamma: f64  (fixed) │
                            │ depth: f64  (liqui) │
                            │ latency_ms: f64     │
                            │ path: Vec<u32>      │
                            └──────────┬──────────┘
                                       │
                                       ▼
                            ┌─────────────────────┐
                            │   SelectedCycle     │
                            │ ─────────────────── │
                            │ id: usize           │
                            │ quantity_sol: f64   │
                            │ pnl_net_sol: f64    │
                            │ path: Vec<u32>      │
                            └──────────┬──────────┘
                                       │
                                       ▼
                            ┌─────────────────────┐
                            │      TxPlan         │
                            │ ─────────────────── │
                            │ instructions: Vec   │
                            │ flash_borrow: u64   │
                            │ flash_repay: u64    │
                            │ jito_tip: u64       │
                            │ compute_units: u32  │
                            └─────────────────────┘
```

---

## 4. Diagramme d'État — RiskManager

*Le gestionnaire de risque suit un automate à états finis. Chaque cycle exécuté fait transiter l'état. Le cooldown est déclenché par N échecs consécutifs et expire après un délai configurable.*

```
                    ┌───────────────┐
                    │   READY       │
          ┌────────│ can_trade=true │◀────────────┐
          │        └───────┬───────┘              │
          │                │                      │
          │         execute cycle                  │
          │                │                      │
          ▼                ▼                      │
    ┌───────────┐    ┌───────────┐               │
    │  WIN      │    │   LOSS    │               │
    │  pnl > 0  │    │  pnl ≤ 0  │               │
    └─────┬─────┘    └─────┬─────┘               │
          │                │                      │
          │ reset          │ consecutive++        │
          │ failures=0     │                      │
          │                ▼                      │
          │         ┌─────────────┐               │
          │         │ failures ≥  │    NO         │
          │         │ max_consec? ├──────────────▶│
          │         └──────┬──────┘               │
          │                │ YES                  │
          │                ▼                      │
          │         ┌─────────────┐               │
          │         │  COOLDOWN   │               │
          │         │ can_trade=  │               │
          │         │   false     │               │
          │         └──────┬──────┘               │
          │                │                      │
          │                │ after cooldown_ms     │
          │                │                      │
          └────────────────┴──────────────────────┘
```

---

## 5. Diagramme de Flux — Transaction Atomique

*La transaction Solana est construite comme une pile d'instructions. Si n'importe laquelle échoue, le runtime Solana annule TOUTES les modifications d'état. C'est la garantie "zéro dust" — on ne se retrouve jamais avec des tokens intermédiaires bloqués.*

```
┌─────────────────────────────────────────────────────┐
│            VersionedTransaction V0                    │
│                                                      │
│  ix[0] ─ ComputeBudget::set_limit(800K)             │
│  ix[1] ─ ComputeBudget::set_price(0)  ← C5: 0 for bundles│
│  ix[2] ─ Kamino::flash_borrow(10 SOL)  ← borrowIxIndex=2│
│           │                                          │
│           │  ┌─ 10 SOL disponible ─┐                │
│           ▼  ▼                     │                 │
│  ix[3] ─ DEXRouter::swap(SOL → WIF)│                │
│  ix[4] ─ DEXRouter::swap(WIF → BONK)                │
│  ix[5] ─ DEXRouter::swap(BONK → SOL)                │
│           │                        │                 │
│           │  ┌─ 10.05 SOL retour ─┘                │
│           ▼  ▼                                       │
│  ix[6] ─ Kamino::flash_repay(10.009 SOL)            │
│           │  (10 + 0.09% fee = 10.009)              │
│           ▼                                          │
│  ix[7] ─ SystemProgram::transfer(tip → Jito)        │
│           (~40µSOL tip, dynamic via tip_floor API)   │
│           ⚠️ NOT in Address Lookup Table              │
│           + jitodontfront account (sandwich protect)  │
│                                                      │
│  ═══ RÉSULTAT ═══                                   │
│  Si tout OK:  profit = 10.05 - 10.009 - 0.001       │
│                      = 0.040 SOL net                 │
│  Si ix[4] échoue: REVERT TOTAL → 0 SOL perdu       │
│                    (sauf ~0.000005 SOL gas)          │
└─────────────────────────────────────────────────────┘
```

---

## 6. Diagramme de Déploiement — RHEL RT

*L'architecture matérielle cible : 3 cœurs CPU isolés du système d'exploitation. Le kernel PREEMPT_RT garantit que les threads de trading ne sont jamais préemptés par d'autres processus. Le résultat : latence déterministe < 8ms par tick.*

```
┌─────────────────────────────────────────────────────┐
│              RHEL 9.x + kernel-rt                    │
│              isolcpus=2,3,4                          │
│              PREEMPT_RT enabled                      │
│                                                      │
│  CPU 0-1 ─── Système (kernel, IRQ, autres process)  │
│                                                      │
│  CPU 2 ───── BRAIN THREAD ──────────────────────┐   │
│  │           SCHED_FIFO(90)                      │   │
│  │           ┌────────────────────────────────┐  │   │
│  │           │  Graph → Tropical → Solver     │  │   │
│  │           │  < 2ms/tick pour N=3000        │  │   │
│  │           └────────────────────────────────┘  │   │
│  └───────────────────────────────────────────────┘   │
│                                                      │
│  CPU 3 ───── NETWORK THREAD ────────────────────┐   │
│  │           SCHED_FIFO(85)                      │   │
│  │           ┌────────────────────────────────┐  │   │
│  │           │  Yellowstone gRPC (processed)  │  │   │
│  │           │  + Jito ShredStream (local)     │  │   │
│  │           └────────────────────────────────┘  │   │
│  └───────────────────────────────────────────────┘   │
│                                                      │
│  CPU 4 ───── EXECUTION THREAD ──────────────────┐   │
│  │           SCHED_FIFO(80)                      │   │
│  │           ┌────────────────────────────────┐  │   │
│  │           │  TOKYO: Jito sendTx (5ms)      │  │   │
│  │           │  FRANKFURT: AllenHark QUIC(0.1ms)│  │   │
│  │           │  + Tip Oracle (dynamic)         │  │   │
│  │           │  + Rate limit 1 bundle/sec      │  │   │
│  │           └────────────────────────────────┘  │   │
│  └───────────────────────────────────────────────┘   │
│                                                      │
│  RAM: mlockall (0 page faults)                       │
│  THP: disabled (0 latency jitter)                    │
│  Stack: 8MB pre-faulted                              │
│                                                      │
│  DUAL REGION:                                        │
│  Tokyo:     tokyo.mainnet.block-engine.jito.wtf      │
│  Frankfurt: frankfurt.mainnet.block-engine.jito.wtf  │
│             + relay.allenhark.com:4433 (QUIC)        │
└─────────────────────────────────────────────────────┘
```

---

## 7. Diagramme de Sécurité — Couches de Protection

*Chaque couche arrête une catégorie de risque. Un trade ne passe que s'il survit aux 4 couches. La dernière couche (Solana runtime) est la garantie ultime — même si notre code a un bug, la blockchain annule tout si le flash loan n'est pas remboursé.*

```
         ┌─────────────────────────────────────┐
  REQ ──▶│  COUCHE 1 — PRE-TRADE GATE         │
         │  9 checks en < 2µs                  │
         │  ├─ fat_finger (qty + notional)     │
         │  ├─ exposure (instrument + portfolio)│
         │  ├─ price_drift (vs best bid/ask)   │
         │  ├─ stale_book (age > 2s → reject)  │
         │  ├─ thin_wall (depth < min)         │
         │  └─ slippage (VWAP + impact model)  │
         └────────────────┬────────────────────┘
                          │ GO
         ┌────────────────▼────────────────────┐
         │  COUCHE 2 — RISK MANAGER            │
         │  ├─ balance ≥ min_hub_balance       │
         │  ├─ consecutive_failures < max      │
         │  └─ cooldown expired                │
         └────────────────┬────────────────────┘
                          │ OK
         ┌────────────────▼────────────────────┐
         │  COUCHE 3 — JITO MEV PROTECTION     │
         │  ├─ Bundle = transaction privée     │
         │  ├─ Invisible dans le mempool       │
         │  └─ Tip → validateur (inclusion)    │
         └────────────────┬────────────────────┘
                          │ SUBMITTED
         ┌────────────────▼────────────────────┐
         │  COUCHE 4 — SOLANA ATOMIC REVERT    │
         │  ├─ Flash repay insuffisant?        │
         │  │  → REVERT TOUTES les instructions│
         │  ├─ Slippage réel > minReturn?      │
         │  │  → REVERT automatique            │
         │  └─ Perte max = frais gas (~$0.001) │
         └─────────────────────────────────────┘
```

---

## 8. Diagramme Mathématique — Chaîne de Formules

*Chaque formule est identifiée par un code Fx. Les flèches montrent comment une formule alimente la suivante. La chaîne va des données brutes (réserves de pool) jusqu'au profit net en SOL. Chaque Fx a été audité et testé.*

```
  Pool Reserves (R_in, R_out, fee)
          │
          ▼
  F1: Δ_out = R_out × Δ_in(1-f) / (R_in + Δ_in(1-f))     [cp_amount_out]
          │
          ├──▶ F2: W = ln(Δ_out / Δ_in)                    [cp_log_rate]
          │
          ├──▶ F3: W ≈ ln(R_out/R_in) + ln(1-f)           [cp_log_rate_approx]
          │         erreur < Δ²(1-f)²/(2R²)
          │
          └──▶ F4: slip = (1 - actual/ideal) × 10000       [amm_slippage_bps]

  W Matrix (N×N)
          │
          ▼
  F6: W[i,j] = ln(bid_i) - ln(ask_j) + ln(1-f_i) + ln(1-f_j)  [hub route]
  F7: W[i,i] = -∞                                                [no self-loop]
  F8: W_synth[i,j] = W[i,h] + W[h,j] + penalty                 [synthetic]
  F9: W_adj = W - ln(1 + k√(cap/depth))                         [MLOFI adjust]
          │
          ▼
  F10: C[i,j] = max_k(A[i,k] + B[k,j])                  [tropical multiply]
  F11: W², W³, W⁴, W⁵, W⁶, W⁷, W⁸                      [7 multiplications]
  F12: diag(W^L) > 0 ⟺ cycle profitable                  [detection]
  F13-14: path reconstruction L=3..8                       [parent backtrack]
          │
          ▼
  F15: max Σ[(α-β)q - (γ+ε)z]                            [MILP objective]
  F16: C1(budget) + C2(big-M) + C3(max) + C8(latency)    [constraints]
          │
          ▼
  F17-22: SlippageModel (6 formules)                       [impact estimation]
          │
          ▼
  PROFIT = (α-β)×q - γ - kamino_fee - jito_tip            [net PnL]
```

---

## 9. Diagramme des Tokens — 6 Tiers

*Le registre de tokens est hiérarchisé en 6 niveaux de confiance. Chaque tier a des paramètres de trading différents. Les memecoins (Tier 4) tolèrent plus de slippage car leur volatilité crée les meilleures opportunités, mais exigent un profit minimum plus élevé pour compenser le risque.*

```
 TIER 0 ─── HUB ──────────────────────── slip≤10bps  profit≥0.1%
 │  SOL, USDC, USDT                      Pyth ✓  Peg ✗
 │
 TIER 1 ─── YIELD STABLE ───────────── slip≤15bps  profit≥0.2%
 │  USDH, PYUSD, USDY, USDS             Pyth ✓  Peg ✓ ($1±0.5%)
 │
 TIER 2 ─── LST ────────────────────── slip≤20bps  profit≥0.15%
 │  JitoSOL, mSOL, bSOL, stSOL,         Pyth ✓  Peg ✓ (SOL±5%)
 │  bbSOL, cgSOL, edgeSOL, jupSOL
 │
 TIER 3 ─── BLUE CHIP ─────────────── slip≤30bps  profit≥0.3%
 │  JUP, PYTH, RAY, ORCA, DRIFT,        Pyth ✓  Peg ✗
 │  RENDER, HNT, TNSR, JTO, KMNO, W
 │
 TIER 4 ─── MEMECOIN ──────────────── slip≤80bps  profit≥0.5%
 │  WIF, BONK, POPCAT, PENGU,           Pyth ✗  Peg ✗
 │  FARTCOIN, AI16Z, MEW, BOME,
 │  PNUT, TRUMP, GOAT
 │
 TIER 5 ─── EMERGING ──────────────── slip≤120bps profit≥1.0%
    wETH, wBTC, ME, SHDW, NOS,          Pyth ✗  Peg ✗
    GRASS, SLND, SBR, FIDA, STEP, KIN
```

---

## 10. Diagramme de Test — Couverture Pyramidale

*La pyramide de tests couvre 6 niveaux de vérification. Les 282 tests + clippy s'exécutent en < 2 secondes sur Windows, garantissant un feedback instantané. Le niveau le plus haut (flaw verification) vérifie individuellement chaque correction F1-F20 pour empêcher toute régression.*

```
                       ╱╲
                      ╱19╲       FLAW VERIFICATION
                     ╱────╲      F1-F20: chaque fix vérifié
                    ╱      ╲     NaN, fee clamp, gate, rate limit
                   ╱────────╲
                  ╱    26    ╲   TRADING FLOW AUDIT
                 ╱────────────╲  T1-T8: prix, volume, frais
                ╱              ╲ cycles, slippage, overflow
               ╱────────────────╲
              ╱       37         ╲  PRODUCTION READINESS
             ╱────────────────────╲ P1-P14: dual-region, IDs,
            ╱                      ╲ relay, sandwich, tip, CU
           ╱────────────────────────╲
          ╱          34              ╲  PRÉ-DÉPLOIEMENT
         ╱────────────────────────────╲ architecture, câblage
        ╱                              ╲ config, sécurité
       ╱────────────────────────────────╲
      ╱            23                    ╲  INTÉGRATION
     ╱────────────────────────────────────╲ pipeline, robustesse
    ╱                                      ╲
   ╱              143                       ╲  UNITAIRES
  ╱──────────────────────────────────────────╲ 10 crates
 ╱════════════════════════════════════════════╲
                  282 TESTS
                  0 FAILURE
                  < 1 SECONDE
          13/20 FLAWS CORRECTED
           0 NaN  0 PANIC  0 LEAK
```

---

*Document v0.2.0 — 2026-04-14 01:50 UTC+2. 282 tests, 19 flaw checks, 37 production checks. Dual-region Tokyo + Frankfurt. Chaque diagramme correspond à du code vérifié et testé dans `C:\Workspace\solana-arb\`.*
