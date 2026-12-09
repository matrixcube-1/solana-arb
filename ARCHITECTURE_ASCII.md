# Architecture cible — Réconciliation État Actuel (`main @ ed333e0`, `2026-12-03`)

> [!IMPORTANT]
> **Note de Réconciliation (`2026-12-03`, `main @ ed333e0`) :** Le schéma historique ci-dessous (daté du 8 novembre 2026) explorait une délégation DEX vers OKX Pallas en tant que routeur principal. Depuis les jalons [`bda165c`..`ed333e0`](CHANGELOG.md), l'architecture certifiée en production (`824 / 0 / 1` `--features solana`, `12/12` `quant_math_alt_audit`) repose sur :
> 1. **Noyau DEX Natif Rust Direct-CPI** (`crates/arb-dex-parsers/` + `crates/arb-quote-exact/` + `crates/arb-executor/src/dex_cpi/`) sur les **5 venues routables** (Raydium V4, CPMM `vault_deduct`, CLMM V2 `limit=0`, Orca Whirlpool `DynamicTickArray`, Meteora DLMM `VolFee`) + PumpSwap en valorisation non-éclipsante.
> 2. **Compilateur V0/ALT Triple-Vérifié à `0 B` d'écart** (`104 B` socle / `138 B` 1-ALT / `-31 B/clé`, cap Agave `K_static + W + R <= 64`, épinglage statique tip/`sysvar`, synthèse ALT `dry_run`, neutralité loyer ATA `2 039 280` lamports & unwrap automatique `wSOL`).
> 3. **Discipline eRPC `1,000,000` Crédits (`[CREDIT-GUARD]` & `[RPC-METER]`)** + boucle RT Linux `SCHED_FIFO` + exécution primaire **BlockRazor** / repli **Jito** anti-double-soumission.
> 4. **Sidecar OKX Pallas (`:8080`/`:9100`) strictement stagé** hors chemin chaud jusqu'au franchissement empirique du **Gate T1** ([`docs/PALLAS_EXECUTION_MATRIX.md`](docs/PALLAS_EXECUTION_MATRIX.md)).
>
> *Diagramme conceptuel de migration du 8 novembre 2026 conservé ci-dessous à titre d'archive technique locale.*

---

# Architecture cible — Migration Pallas + BlockRazor

**Diagramme ASCII complet :** flux de données, flux d'exécution, composants, ports, fallbacks, et limites de responsabilité Pallas vs BlockRazor vs binary maison.

**Date :** 8 novembre 2026
**Auteur :** matrixcube
**Référence :** `ANNEXE_MIGRATION_PALLAS.pdf` (annexe technique détaillée)

---

## Sommaire

1. [Architecture complète (vue globale)](#1-architecture-complète-vue-globale)
2. [Couche données (entrée)](#2-couche-données-entrée)
3. [Couche DEX (déléguée à Pallas)](#3-couche-dex-déléguée-à-pallas)
4. [Couche maison (binary Rust)](#4-couche-maison-binary-rust)
5. [Couche exécution (BlockRazor + fallbacks)](#5-couche-exécution-blockrazor--fallbacks)
6. [Solana mainnet + confirmation tracking](#6-solana-mainnet--confirmation-tracking)
7. [Diagramme de flux — une détection de cycle](#7-diagramme-de-flux--une-détection-de-cycle)
8. [Limites de responsabilité](#8-limites-de-responsabilité)
9. [Tier 3 — oracle de contre-vérification](#9-tier-3--oracle-de-contre-vérification)
10. [Notes de lecture](#10-notes-de-lecture)

---

## 1. Architecture complète (vue globale)

```
╔══════════════════════════════════════════════════════════════════════════════════════════════════════════════╗
║                                                                                                              ║
║   ARCHITECTURE COMPLÈTE — Solana DEX Arbitrage (post-migration Pallas + BlockRazor)                         ║
║                                                                                                              ║
║   3 couches externes :  ERPC (données)  ·  Pallas (DEX)  ·  BlockRazor (exécution)                           ║
║   1 couche maison    :  binary Rust (décision + portes + signature)                                          ║
║                                                                                                              ║
╚══════════════════════════════════════════════════════════════════════════════════════════════════════════════╝
```

**Principe directeur :** Pallas gère le swap de bout en bout (état + cotation + construction CPI). BlockRazor gère l'exécution de bout en bout (routage leaders, SWQoS, sandwichMitigation, bundle/revert protection). Le binary Rust garde la décision, les portes fail-closed, la signature et le tracking du PnL réalisé.

---

## 2. Couche données (entrée)

```
─── COUCHE DONNÉES (entrée) ──────────────────────────────────────────────────────────────────────────────────

  ┌─────────────────────────┐
  │  ERPC gRPC Yellowstone  │  flux Geyser slot-only (pas de parsing de comptes — juste l'horloge)
  │  endpoints: Francfort,  │  canal 1, capacité 16 384
  │  Amsterdam, Tokyo, NY   │  reconnect backoff 500ms→30s, watchdog 30s
  └────────────┬────────────┘
               │  slot stamps (current_slot)
               │
               │   ╔═════════════════════════════════════════════════════════════════════╗
               │   ║  FLUX PARALLÈLE (Tier 3 — oracle de contre-vérification)            ║
               │   ║  Le binary consomme EN PARALLÈLE un flux Geyser complet sur les     ║
               │   ║  5 venues cœur, alimente les quoters bit-exact shelvés.             ║
               │   ║  HORS chemin chaud — compare en continu out Pallas vs out local.    ║
               │   ╚═════════════════════════════════════════════════════════════════════╝
               │
               ▼
```

**Détails techniques :**

- **Source :** ERPC gRPC Yellowstone (ou Richat), endpoints régionaux Francfort / Amsterdam / Tokyo / New York
- **Configuration slot-only :** 1 sub-stream (vs 12 dans la v1), capacity 16 384
- **Reconnect :** backoff exponentiel 500 ms → 30 s max, watchdog stale-stream à 30 s
- **Tier 3 parallèle :** un second flux Geyser complet alimente les quoters bit-exact shelvés (hors chemin chaud) — voir §9

---

## 3. Couche DEX (déléguée à Pallas)

```
─── COUCHE DEX (déléguée à Pallas, binary OKX local) ─────────────────────────────────────────────────────────

  ┌──────────────────────────────────────────────────────────────────────────────────────────────────────┐
  │                                            PALLAS  (127.0.0.1:8080)                                  │
  │                                                                                                      │
  │  État interne  : ~40 venues (Orca Whirlpool, Raydium V4/CPMM/CLMM, Meteora DLMM,                     │
  │                  PumpSwap, Phoenix, Manifest, etc.)                                                  │
  │  Sources       : gRPC Geyser (son propre flux) + RPC polling (fallback)                              │
  │  Ce qu'elle fait (bout-en-bout) :                                                                    │
  │    • maintient l'état des pools (parsers, tick arrays, bin arrays)                                   │
  │    • calcule les cotations bit-exact                                                                 │
  │    • calcule les routes multi-hop / cycliques                                                        │
  │    • dérive les PDA (tick_array_pda, oracle_pda, bin_array_pda, observation_pda)                     │
  │    • construit les instructions CPI (discriminators, layouts, comptes)                               │
  │  Ce qu'elle NE fait PAS : décider, signer, envoyer, gérer le risque, le flash-loan                   │
  │                                                                                                      │
  │  ┌──────────────────────────────────────────────────────────────────────────────────────────────┐    │
  │  │  HTTP API                                                                                   │    │
  │  │  ┌─────────────────────┐  ┌──────────────────────┐  ┌────────────────────────────────────┐   │    │
  │  │  │  POST /swap         │  │  POST /swap-instruc.  │  │  GET  /health   /ready   /status  │   │    │
  │  │  │  (TX complète       │  │  (instructions seules │  │  GET  /metrics   /program-id-     │   │    │
  │  │  │   base64 signée par │  │   — caller assemble)  │  │       to-label                   │   │    │
  │  │  │   Pallas ATA)       │  │                       │  │  POST /evict-pools               │   │    │
  │  │  └─────────────────────┘  └──────────────────────┘  └────────────────────────────────────┘   │    │
  │  │                                                                                              │    │
  │  │  Paramètres clés :                                                                          │    │
  │  │    inputMint, outputMint, amount, slippageBps                                               │    │
  │  │    allowedPools [], directRoute (bool)                                                      │    │
  │  │    priceImpactProtectionPercentage, contextSlot                                             │    │
  │  │    intermediateMints [] (cyclique)                                                          │    │
  │  │                                                                                              │    │
  │  │  Réponse : { contextSlot, outAmount, outAmountRaw, priceImpactPct,                          │    │
  │  │             instructions[], routePlan[], transaction? }                                     │    │
  │  └──────────────────────────────────────────────────────────────────────────────────────────────┘    │
  └──────────────────────────────────────────────────────────────────────────────────────────────────────┘
                                             │
                                             │  /swap-instruction (3 tailles : 0.05 / 0.2 / 1.0 SOL)
                                             │  + contextSlot + routePlan
                                             ▼
```

**Endpoints Pallas (HTTP, port 8080) :**

| Méthode | Endpoint | Usage |
|---|---|---|
| POST | `/swap` | TX complète base64 (signée par Pallas ATA) |
| POST | `/swap-instruction` | Instructions seules — caller assemble |
| GET | `/health` | Liveness probe |
| GET | `/ready` | Readiness (sync pools done) |
| GET | `/status` | Runtime diagnostics |
| GET | `/metrics` | Prometheus |
| GET | `/program-id-to-label` | DEX program ID → protocol name |
| POST | `/evict-pools` | Ops endpoint (evict caches) |

**Paramètres clés :**

- `inputMint`, `outputMint`, `amount`, `slippageBps`
- `allowedPools` (vide = tous), `directRoute` (bool)
- `priceImpactProtectionPercentage`, `contextSlot`
- `intermediateMints[]` (cyclique)

**Réponse type :**

```json
{
  "contextSlot": 123456789,
  "outAmount": "1000000",
  "outAmountRaw": 1000000,
  "priceImpactPct": 0.05,
  "instructions": [...],
  "routePlan": [...],
  "transaction": "<base64>"
}
```

---

## 4. Couche maison (binary Rust)

```
─── COUCHE MAISON (binary Rust) ───────────────────────────────────────────────────────────────────────────────

  ┌──────────────────────────────────────────────────────────────────────────────────────────────────────┐
  │                              BINARY RUST — hot_loop 8 étapes                                        │
  │                                                                                                      │
  │  ┌────────────────────────────────────────────────────────────────────────────────────────────────┐  │
  │  │  ÉTAPE 1 : KILL SWITCH                                                                        │  │
  │  │  Si /opt/solana-arb/stop.txt existe → flush decimals + risk_state.json + break                │  │
  │  └────────────────────────────────────────────────────────────────────────────────────────────────┘  │
  │                                          │                                                           │
  │                                          ▼                                                           │
  │  ┌────────────────────────────────────────────────────────────────────────────────────────────────┐  │
  │  │  ÉTAPE 2 : SETTLE PENDING TXs                                                                  │  │
  │  │  probe_status (rpc, sig) pour chaque PendingTx                                                │  │
  │  │    ├── ConfirmedOk  → fetch_realized_delta_sol (pre/post lamports + wSOL delta)                │  │
  │  │    │                  risk.record_cycle(delta, balance+delta)                                  │  │
  │  │    │                  revert_window.push_back(delta < 0.0)                                     │  │
  │  │    ├── ConfirmedErr → risk.record_cycle(-base_fee, balance-base_fee)                           │  │
  │  │    │                  revert_window.push_back(true)                                            │  │
  │  │    ├── Pending !expired → keep                                                                │  │
  │  │    └── Pending expiré → warn (zero cost)                                                      │  │
  │  └────────────────────────────────────────────────────────────────────────────────────────────────┘  │
  │                                          │                                                           │
  │                                          ▼                                                           │
  │  ┌────────────────────────────────────────────────────────────────────────────────────────────────┐  │
  │  │  ÉTAPE 3 : DRAIN SLOT-ONLY GEYSER                                                              │  │
  │  │  ys_rx.try_recv() → stamp current_slot (pas de parsing de PoolUpdate)                          │  │
  │  └────────────────────────────────────────────────────────────────────────────────────────────────┘  │
  │                                          │                                                           │
  │                                          ▼                                                           │
  │  ┌────────────────────────────────────────────────────────────────────────────────────────────────┐  │
  │  │  ÉTAPE 4 : SCAN CYCLES FIXES (table [cycles].fixed_cycles)                                    │  │
  │  │  Pour chaque cycle [A→B→C→A] dans la liste :                                                  │  │
  │  │    Pour chaque size dans [0.05, 0.2, 1.0] SOL :                                                │  │
  │  │      pallas.quote_swap_instruction(cycle, size, current_slot)                                  │  │
  │  │      net = out - size - flash_fee(size) - tip - base_fee                                       │  │
  │  │      best = max(net) sur les 3 tailles                                                         │  │
  │  │  → Vec<ScanResult> trié par net_pnl_sol desc                                                   │  │
  │  └────────────────────────────────────────────────────────────────────────────────────────────────┘  │
  │                                          │                                                           │
  │                                          ▼                                                           │
  │  ┌────────────────────────────────────────────────────────────────────────────────────────────────┐  │
  │  │  ÉTAPE 5 : PORTES FAIL-CLOSED (12 gates — intacts de la v1)                                    │  │
  │  │                                                                                                 │  │
  │  │  GATE 1  Risk            cooldown actif ou balance < min                          → break      │  │
  │  │  GATE 2  Revert rate     revert_rate > 30% (après 10 landed)                     → break      │  │
  │  │  GATE 3  Tip vs PnL      tip + base_fee >= pnl_net                               → continue   │  │
  │  │  GATE 4  Balance         balance < tip + base_fee * 10                           → break      │  │
  │  │  GATE 5  PreTradeChecker FAT_FINGER_QTY / NOTIONAL / PRICE_DRIFT / STALE_BOOK    → continue   │  │
  │  │  GATE 6  Cold-start      !pallas.is_ready()                                     → continue   │  │
  │  │  GATE 7  SlotMismatch    current_slot - pallas.context_slot > 1                  → continue   │  │
  │  │  GATE 8  Rate limit      now - last_bundle < 334ms (BlockRazor floor)            → continue   │  │
  │  │  GATE 9  Pool claim      pool déjà claimé ce tick ou 30s                         → continue   │  │
  │  │  GATE 10 Preblock stale  pool touché < 800ms                                     → continue   │  │
  │  │  GATE 11 Account lock    unique_accounts + 8 > 64                                → continue   │  │
  │  │  GATE 12 TX size         size > 1232 bytes                                       → continue   │  │
  │  │                                                                                                 │  │
  │  │  ┌──────────────────────────────────────────────────────────────────────────────────────────┐  │  │
  │  │  │  EXACT_PNL  (porte 10a — bit-exact, mais via Pallas)                                    │  │  │
  │  │  │  pnl_net < min_profit_threshold (0.067 = 6.7 bps après Optuna t#23)                   │  │  │
  │  │  │  → continue                                                                             │  │  │
  │  │  └──────────────────────────────────────────────────────────────────────────────────────────┘  │  │
  │  └────────────────────────────────────────────────────────────────────────────────────────────────┘  │
  │                                          │                                                           │
  │                                          ▼                                                           │
  │  ┌────────────────────────────────────────────────────────────────────────────────────────────────┐  │
  │  │  ÉTAPE 6 : BUILD + COMPILE + SIGN + SIMULATE                                                   │  │
  │  │                                                                                                 │  │
  │  │  build_tx_plan_with_pallas :                                                                   │  │
  │  │    [ComputeUnitLimit, ComputeUnitPrice,                                                        │  │
  │  │     FlashBorrow   (Kamino 0.1bp, disc 0x87e734a70734d4c1)                                      │  │
  │  │     PallasInstruction (raw bytes — instruction CPI construite par Pallas, 1 par leg)           │  │
  │  │     FlashRepay    (Kamino, disc 0xb97500cb60f5b4ba, K1 fix : borrow_lamports pas repay_amt)    │  │
  │  │     JitoTip       (max(share*pre/(1+share), tip_floor.p75), share=58.03%)]                     │  │
  │  │                                                                                                 │  │
  │  │  Issue #2 — min_return profit floor sur DERNIER leg Pallas :                                   │  │
  │  │    min_return = repay_amount + expected_profit_lamports                                        │  │
  │  │    (si cycle lands à exactement repay → revert atomique, pas de gas+tip pour 0 PnL)            │  │
  │  │                                                                                                 │  │
  │  │  compiler :                                                                                     │  │
  │  │    plan_to_instructions → Vec<Instruction>                                                      │  │
  │  │    compile V0 message + Address Lookup Tables (AltManager, MAX_TX_ACCOUNT_LOCKS=64)            │  │
  │  │    sign with keypair (SOLANA_KEYPAIR env var, mode 600)                                        │  │
  │  │    encode base64                                                                                │  │
  │  │                                                                                                 │  │
  │  │  POST-COMPILE GATES :                                                                           │  │
  │  │    G-AUDIT  account locks ≤ 64                                                                  │  │
  │  │    G-TC2     serialized size ≤ 1232 bytes                                                       │  │
  │  │                                                                                                 │  │
  │  │  simulate_before_send :                                                                        │  │
  │  │    simulateTransaction(signed) → si !ok → continue (skip)                                       │  │
  │  └────────────────────────────────────────────────────────────────────────────────────────────────┘  │
  │                                          │                                                           │
  │                                          ▼                                                           │
  │  ┌────────────────────────────────────────────────────────────────────────────────────────────────┐  │
  │  │  ÉTAPE 7 : SUBMIT — chaîne BlockRazor → Jito → QUIC TPU                                       │  │
  │  └────────────────────────────────────────────────────────────────────────────────────────────────┘  │
  │                                                                                                      │
  └──────────────────────────────────────────────────────────────────────────────────────────────────────┘
```

### Pipeline 8 étapes (vs 12 dans la v1)

| Étape | Action | Source |
|---|---|---|
| 1 | Kill switch check | inchangé |
| 2 | Settle pending TXs | inchangé |
| 3 | Drain slot-only Geyser | ADAPTER (avant : drain complet + parsing) |
| 4 | Scan cycles fixes | NOUVEAU (remplace DFS oracle + log matrix) |
| 5 | 12 portes fail-closed | EXTRAIRE (intact) |
| 6 | Build + compile + sign + simulate | ADAPTER (instructions Pallas au lieu de dex_cpi) |
| 7 | Submit BlockRazor → Jito → QUIC | ADAPTER (chaîne 3 échelons) |
| 8 | Track pending TX + health checks | EXTRAIRE + NOUVEAU |

### Les 12 portes fail-closed (détail)

| Gate | Trigger | Action | Code |
|---|---|---|---|
| 1 | cooldown actif ou balance < min | break | `risk.can_trade()` |
| 2 | revert rate > 30% (après 10 landed) | break | `revert_window` |
| 3 | tip + base_fee >= pnl_net_sol | continue | F5 fix |
| 4 | balance < tip + base_fee * 10 | break | `min_balance_for_tx` |
| 5 | any PreTradeChecker check fails | continue | `amm_gate.check_exact` |
| 6 | `!pallas.is_ready()` | continue | COLD_START |
| 7 | `current_slot - pallas.context_slot > 1` | continue | SlotMismatch |
| 8 | `now - last_bundle < 334ms` | continue | BlockRazor floor |
| 9 | pool déjà claimé ce tick ou 30s | continue | RecentPoolTracker |
| 10 | pool touché < 800ms | continue | preblock_stale |
| 11 | `unique_accounts + 8 > 64` | continue | exceeds_account_lock |
| 12 | `size > 1232 bytes` | continue | H-5 pre-flight |

### Plan de transaction (TxPlan)

```rust
[
  ComputeUnitLimit,              // 800 000 CU
  ComputeUnitPrice,              // priority fee
  FlashBorrow,                   // Kamino 0.1 bp, disc 0x87e734a70734d4c1
  PallasInstruction (leg 1),     // raw bytes — Pallas a construit l'instruction CPI
  PallasInstruction (leg 2),     //   "                            "
  PallasInstruction (leg 3),     //   "                            "
  FlashRepay,                    // Kamino, disc 0xb97500cb60f5b4ba
                                 // K1 fix : borrow_lamports (pas repay_amount)
  JitoTip,                       // max(share*pre/(1+share), tip_floor.p75)
                                 // share = 58.03 % (Optuna t#23)
]
```

**Issue #2 — min_return profit floor sur dernier leg Pallas :**

```
min_return = repay_amount + expected_profit_lamports
```

Si le cycle land à exactement le repay → revert atomique. Pas de gas+tip brûlés pour 0 PnL.

---

## 5. Couche exécution (BlockRazor + fallbacks)

```
─── COUCHE EXÉCUTION (déléguée à BlockRazor, fallback Jito, dernier recours QUIC) ────────────────────────────

  ┌──────────────────────────────────────────────────────────────────────────────────────────────────────┐
  │  CHAÎNE D'ENVOI À 3 ÉCHELONS (essai dans l'ordre, fallback au suivant si échec)                     │
  │                                                                                                      │
  │  ┌────────────────────────────────────────────────────────────────────────────────────────────────┐  │
  │  │  ÉCHELON 1 : BlockRazor (PRIMAIRE)                                                             │  │
  │  │  ──────────────────────────────────────                                                        │  │
  │  │  POST https://solana-frankfurt.blockrazor.io/sendTransaction                                   │  │
  │  │  Headers : apikey: $BLOCKRAZOR_API_KEY                                                         │  │
  │  │  Body : { transaction, mode, safeWindow?, revertProtection? }                                  │  │
  │  │                                                                                                 │  │
  │  │  Modes :                                                                                       │  │
  │  │    • fast                (latence minimale, défaut)                                            │  │
  │  │    • sandwichMitigation  (safe_window=3-13, anti-sandwich)                                     │  │
  │  │                                                                                                 │  │
  │  │  Routage interne BlockRazor (transparent pour le caller) :                                     │  │
  │  │    ├── Jito relay                  (bundles)                                                   │  │
  │  │    ├── Harmonic                    (chemins alternatifs)                                       │  │
  │  │    ├── SWQoS staking               (stake-weighted QoS)                                        │  │
  │  │    └── high-stake validators       (bande passante directe)                                    │  │
  │  │                                                                                                 │  │
  │  │  Endpoints régionaux (auto-sélection selon latence) :                                          │  │
  │  │    Francfort · Amsterdam · Tokyo · New York · + 6 autres                                       │  │
  │  │                                                                                                 │  │
  │  │  Plan floor : 3 TPS = 334ms min entre submits                                                  │  │
  │  │  Health keepalive : GET /health toutes les 30s                                                 │  │
  │  │  Tip accounts : GET /tipAccounts (POST retourne 405)                                           │  │
  │  └────────────────────────────────────────────────────────────────────────────────────────────────┘  │
  │                                          │                                                           │
  │                                  si fail / timeout                                                       │
  │                                          ▼                                                           │
  │  ┌────────────────────────────────────────────────────────────────────────────────────────────────┐  │
  │  │  ÉCHELON 2 : Jito (FALLBACK)                                                                   │  │
  │  │  ──────────────────────────────────────                                                        │  │
  │  │  POST https://mainnet.blockrazor-quic.com/api/v1/transactions                                  │  │
  │  │  Body : { jsonrpc:"2.0", method:"sendTransaction",                                             │  │
  │  │           params:[tx_base64, {encoding:"base64", maxRetries:0}], id:1 }                        │  │
  │  │                                                                                                 │  │
  │  │  bundleOnly=true → revert protection (TX inclus seulement si succès — sinon dropped, 0 cost)   │  │
  │  │                                                                                                 │  │
  │  │  Alternative : POST /api/v1/bundles  (bundle de plusieurs TX)                                  │  │
  │  │  Tip floor : GET bundles.jito.wtf/api/v1/bundles/tip_floor                                     │  │
  │  │    p25=6k · p50=10k · p75=36k · p95=1.4M · p99=10M  (lamports)                                │  │
  │  │    refresh 60s, utilisé comme floor du dynamic tip                                              │  │
  │  └────────────────────────────────────────────────────────────────────────────────────────────────┘  │
  │                                          │                                                           │
  │                                  si fail / timeout                                                       │
  │                                          ▼                                                           │
  │  ┌────────────────────────────────────────────────────────────────────────────────────────────────┐  │
  │  │  ÉCHELON 3 : QUIC TPU direct (DERNIER RECOUPS)                                                 │  │
  │  │  ──────────────────────────────────────                                                        │  │
  │  │  Envoi direct au leader TPU via QUIC (UDP 8003)                                                │  │
  │  │  Pas de revert protection, pas de bundle, latence minimale mais risque élevé de non-inclusion  │  │
  │  │  Résolution leader : GET /api/v1/leader-schedule                                               │  │
  │  └────────────────────────────────────────────────────────────────────────────────────────────────┘  │
  └──────────────────────────────────────────────────────────────────────────────────────────────────────┘
```

### Chaîne d'envoi à 3 échelons

| Échelon | Provider | Endpoint | Revert protection | Latence | Fiabilité |
|---|---|---|---|---|---|
| 1 (primaire) | BlockRazor | `POST /sendTransaction` | optionnelle (`revertProtection`) | min | haute (SWQoS + multi-chemins) |
| 2 (fallback) | Jito | `POST /api/v1/transactions` | oui (`bundleOnly=true`) | moyenne | haute (relay) |
| 3 (recours) | QUIC TPU direct | UDP 8003 leader | non | min | basse (selon leader) |

### Modes BlockRazor

| Mode | `safe_window` | Usage |
|---|---|---|
| `fast` | n/a | Latence minimale (défaut) |
| `sandwichMitigation` | 3-13 | Anti-sandwich, route vers trusted SWQoS, skip slot |

### Routage interne BlockRazor (transparent)

- Jito relay (bundles)
- Harmonic (chemins alternatifs)
- SWQoS staking (stake-weighted QoS)
- High-stake validators (bande passante directe)

### Endpoints régionaux

Francfort · Amsterdam · Tokyo · New York · + 6 autres (10 total)

### Tip floor (Jito, refresh 60 s)

| Percentile | Lamports | Usage |
|---|---|---|
| p25 | 6 000 | — |
| p50 | 10 000 | — |
| p75 | 36 000 | **floor du dynamic tip** |
| p95 | 1 448 000 | — |
| p99 | 10 008 000 | — |

### Dynamic tip (formule)

```
pre   = gross - base_fee
share = tip_share.clamp(0, 0.95)        // 58.03 % Optuna t#23
tip   = max(share * pre / (1 + share), tip_floor.p75)
net   = pre - tip = pre / (1 + share)
```

---

## 6. Solana mainnet + confirmation tracking

```
─── SOLANA MAINNET ───────────────────────────────────────────────────────────────────────────────────────────

  ┌──────────────────────────────────────────────────────────────────────────────────────────────────────┐
  │                                            SOLANA                                                   │
  │                                                                                                      │
  │  Leader schedule (400ms/slot)                                                                       │
  │    │                                                                                                 │
  │    ├── TX atterrit dans un slot                                                                      │
  │    │     ├── Atomic execution (borrow → swaps → repay → tip)                                        │
  │    │     │     ├── Succès → flash-loan repayé, profit réalisé, tip vers leader                      │
  │    │     │     └── Échec  → revert atomique, seul base_fee est perdu (0.000005 SOL)                 │
  │    │     └── Confirmation dans 1-3 slots                                                             │
  │    │                                                                                                 │
  │    └── TX expirée après 90s (CONFIRM_TIMEOUT) → recorded as failure, zero cost                      │
  └──────────────────────────────────────────────────────────────────────────────────────────────────────┘
                                             │
                                             │  getSignatureStatuses / getTransaction
                                             │  (poll depuis étape 2 du tick suivant)
                                             ▼
─── CONFIRMATION TRACKING (retour au binary, étape 2) ────────────────────────────────────────────────────────

  ┌──────────────────────────────────────────────────────────────────────────────────────────────────────┐
  │  fetch_realized_delta_sol                                                                          │
  │    delta = (post_lamports - pre_lamports) / 1e9  +  wSOL_delta                                     │
  │    (compte seulement les wSOL ATAs du payer, pas les vaults des pools)                             │
  │                                                                                                      │
  │  RiskManager (AUDIT #8 cooldown monotonic, AUDIT #19 sim/real separation)                          │
  │    ├── record_cycle(delta, new_balance)                                                             │
  │    │     ├── cycles_executed++, cycles_won++ si delta > 0                                           │
  │    │     ├── consecutive_failures = delta > 0 ? 0 : consecutive_failures + 1                        │
  │    │     └── if consecutive_failures >= 3 → cooldown_deadline = Instant::now() + 30s                │
  │    ├── revert_window.push_back(delta < 0.0)  (VecDeque cap 21)                                      │
  │    └── Prometheus : arb_cycles_scanned_total, arb_dryrun_pnl_sol, arb_grpc_lag_seconds, ...        │
  └──────────────────────────────────────────────────────────────────────────────────────────────────────┘
```

### Atomicité Solana — protection du principal

| Scénario | Résultat | Coût |
|---|---|---|
| Succès | Flash-loan repayé, profit réalisé, tip vers leader | 0 (profit net) |
| Échec (slippage, drain, etc.) | Revert atomique | base_fee seul = 0.000005 SOL |
| Expiration (90 s sans land) | Recorded as failure | 0 (TX dropped, zéro cost) |

### Confirmation tracking (AUDIT-FIX E)

- **PnL crédité uniquement** depuis les deltas on-chain (jamais estimé)
- `fetch_realized_delta_sol` : pre/post lamports + wSOL ATA delta
- `CONFIRM_TIMEOUT = 90 s` (TX expire ~150 slots / 60-75 s)
- `probe_status` : single non-blocking RPC call

### RiskManager (AUDIT #8 + #19)

- **#8** : cooldown en `Option<Instant>` (monotonic) — immunité au clock-before-epoch et NTP backward step
- **#19** : `record_simulated` touche uniquement les champs sim — jamais balance, failures, cooldown, win-rate

---

## 7. Diagramme de flux — une détection de cycle

```
╔══════════════════════════════════════════════════════════════════════════════════════════════════════════════╗
║  DIAGRAMME DE FLUX — une détection de cycle (vue temporelle, ~10-15 ms de bout en bout)                      ║
╚══════════════════════════════════════════════════════════════════════════════════════════════════════════════╝

  T+0.0ms  ┌─ ERPC gRPC ──┐  slot stamp
           └──────────────┘
  T+0.5ms        │
                 ▼
  T+1.0ms  ┌─ ÉTAPE 4 : scan cycles ─────────────────────────────────────────────────────┐
           │  Pour chaque cycle dans fixed_cycles :                                       │
           │    pallas.quote_swap_instruction(cycle, 0.05, slot)  ──► HTTP 8080           │
           │    pallas.quote_swap_instruction(cycle, 0.2,  slot)  ──► HTTP 8080           │
           │    pallas.quote_swap_instruction(cycle, 1.0,  slot)  ──► HTTP 8080           │
           │    compute_net_pnl(out, size)                                                 │
           │  best = max(net) sur 3 tailles × 20 cycles                                    │
  T+5.0ms  └───────────────────────────────────────────────────────────────────────────────┘
                 │
                 ▼
  T+5.5ms  ┌─ ÉTAPE 5 : 12 portes fail-closed ────────────────────────────────────────────┐
           │  risk.can_trade() && revert_rate < 30% && tip+pnl_ok && ...                  │
  T+6.0ms  └───────────────────────────────────────────────────────────────────────────────┘
                 │
                 ▼
  T+6.5ms  ┌─ ÉTAPE 6 : build + compile + sign ───────────────────────────────────────────┐
           │  build_tx_plan_with_pallas :                                                 │
           │    [CUlimit, CUprice, FlashBorrow, PallasIx1, PallasIx2, PallasIx3,          │
           │     FlashRepay, JitoTip]                                                      │
           │  compile V0 + ALT + sign → base64 (~600-1000 bytes)                          │
  T+8.0ms  └───────────────────────────────────────────────────────────────────────────────┘
                 │
                 ▼
  T+8.5ms  ┌─ simulate_before_send ────────────────────────────────────────────────────────┐
           │  simulateTransaction(signed) → ok ?                                          │
  T+12ms   └───────────────────────────────────────────────────────────────────────────────┘
                 │ ok
                 ▼
  T+12.5ms ┌─ ÉTAPE 7 : submit BlockRazor ────────────────────────────────────────────────┐
           │  POST /sendTransaction (mode=fast, revert_protection=true)                  │
           │  └─ si fail → POST Jito /api/v1/transactions (bundleOnly=true)              │
           │     └─ si fail → QUIC TPU direct au leader                                   │
  T+15ms   └───────────────────────────────────────────────────────────────────────────────┘
                 │
                 ▼
           ┌─ PendingTx pushed (sig, expected_pnl) ─┐
           │  tick suivant → étape 2 : probe_status │
           └────────────────────────────────────────┘
                 │
                 ▼  (1-3 slots plus tard)
           ╔═══════════════════════════════════════════════════════════════════╗
           ║  Solana leader inclut la TX                                       ║
           ║    ├── Succès → fetch_realized_delta_sol → risk.record_cycle     ║
           ║    └── Échec  → revert_window.push_back(true)                    ║
           ╚═══════════════════════════════════════════════════════════════════╝
```

### Budget temporel (~15 ms de bout en bout)

| Étape | T | Durée | Action |
|---|---|---|---|
| 1 | T+0.0 ms | 0.5 ms | ERPC gRPC slot stamp |
| 4 | T+1.0 ms | 4.0 ms | Scan cycles (3 tailles × 20 cycles via Pallas) |
| 5 | T+5.5 ms | 0.5 ms | 12 portes fail-closed |
| 6 | T+6.5 ms | 1.5 ms | Build + compile + sign |
| simulate | T+8.5 ms | 3.5 ms | simulateTransaction |
| 7 | T+12.5 ms | 2.5 ms | Submit BlockRazor (ou fallback) |
| total | **T+15 ms** | **15 ms** | Détection → envoi |

Puis 1-3 slots (400-1200 ms) pour la confirmation on-chain.

---

## 8. Limites de responsabilité

```
╔══════════════════════════════════════════════════════════════════════════════════════════════════════════════╗
║  LIMITES DE RESPONSABILITÉ                                                                                    ║
╚══════════════════════════════════════════════════════════════════════════════════════════════════════════════╝

  ┌─────────────────┬─────────────────┬─────────────────┬─────────────────────────────────────────────┐
  │   ERPC          │     Pallas      │   Binary Rust   │   BlockRazor (+ Jito + QUIC fallback)        │
  ├─────────────────┼─────────────────┼─────────────────┼─────────────────────────────────────────────┤
  │ données Geyser  │ état pools      │ décision        │ acheminement TX signée                      │
  │ slot stamps     │ cotations       │ portes fail-cl. │ routage leaders (Jito+Harm+SWQoS)           │
  │ (slot-only)     │ routes          │ flash-loan      │ modes fast / sandwichMitigation             │
  │                 │ construction    │ signature       │ endpoints régionaux (10)                    │
  │                 │ CPI             │ simulate        │ revert protection (bundleOnly)              │
  │                 │                 │ tracking PnL    │ health keepalive 30s                        │
  └─────────────────┴─────────────────┴─────────────────┴─────────────────────────────────────────────┘
```

### Tableau détaillé des responsabilités

| Couche | Fait | Ne fait PAS |
|---|---|---|
| **ERPC** | données Geyser, slot stamps (slot-only) | parsing de comptes (délégué à Pallas) |
| **Pallas** | état pools, cotations, routes, construction CPI, dérivation PDA, discriminators | décider, signer, envoyer, gérer le risque, flash-loan |
| **Binary Rust** | décision, portes fail-closed, flash-loan (Kamino/Solend), signature, simulate, tracking PnL réalisé | parsing DEX, cotations, construction CPI, envoi vers leaders |
| **BlockRazor** | acheminement TX signée, routage leaders (Jito+Harmonic+SWQoS), modes fast/sandwichMitigation, endpoints régionaux, revert protection, health keepalive | décision, signature, gestion du risque |

---

## 9. Tier 3 — oracle de contre-vérification

```
╔══════════════════════════════════════════════════════════════════════════════════════════════════════════════╗
║  TIER 3 — ORACLE DE CONTRE-VÉRIFICATION (en parallèle, hors chemin chaud)                                    ║
╚══════════════════════════════════════════════════════════════════════════════════════════════════════════════╝

  ┌─ ERPC gRPC complet (5 venues cœur, tick arrays inclus) ─┐
  │                                                          │
  │  arb-dex-parsers (shelved)  →  arb-quote-exact (shelved)│
  │     1 100 lignes                 3 500 lignes            │
  │  6 parsers DEX                   5 quoters bit-exact     │
  │                                  validés sur 12 tx        │
  └────────────────────────────┬─────────────────────────────┘
                               │
                               │  Pour chaque cycle chaud détecté :
                               │    local_out = quoter_bit_exact(cycle, size, slot)
                               │    pallas_out = pallas_out_du_chemin_chaud
                               │    diff_bps = (pallas - local) / local * 10_000
                               │
                               ▼
  ┌─ Métriques Prometheus ───────────────────────────────────────────────────────────┐
  │  pallas_fee_diff_bps (histogram)                                                 │
  │    |diff| < 0.5 bp → OK                                                          │
  │    diff < -1 bp   → ALERTE : frais cachés Pallas, intégrer dans min_return       │
  │    diff > +1 bp   → bonus positive slippage capté                                │
  │  pallas_quote_latency_seconds (p50/p95/p99)                                      │
  │  blockrazor_landed_total / reverted_total / expired_total                        │
  │  system_state : 0=Loading, 1=Normal, 2=Degraded                                  │
  └──────────────────────────────────────────────────────────────────────────────────┘
```

### Rôle du Tier 3

Vos quoters bit-exact shelvés (validés sur 12 transactions mainnet avec zéro lamport d'écart) tournent en **parallèle du chemin chaud**, alimentés par un flux Geyser complet sur les 5 venues cœur. Pour chaque cycle détecté, ils recalculent le `out` attendu et le comparent au `out` Pallas.

### Interprétation des écarts

| `diff_bps` | Interprétation | Action |
|---|---|---|
| `|diff| < 0.5 bp` | OK — Pallas cohérente | rien |
| `diff < -1 bp` | frais cachés Pallas (routeur preleve) | intégrer dans `min_return` |
| `diff > +1 bp` | positive slippage capté par Pallas | bonus |

### Métriques Prometheus ajoutées

| Métrique | Type | Description |
|---|---|---|
| `pallas_quote_latency_seconds` | histogram | Latence `/swap-instruction` (p50/p95/p99) |
| `pallas_quote_count_total` | counter | Total quotes demandées |
| `pallas_quote_fail_count_total` | counter | Échecs (timeout, 5xx, parse) |
| `pallas_context_slot_lag` | gauge | `current_slot - pallas_context_slot` (doit être ≤ 1) |
| `pallas_fee_diff_bps` | histogram | Écart out Pallas vs quoter local |
| `blockrazor_send_latency_seconds` | histogram | Latence `send_transaction` |
| `blockrazor_landed_total` | counter | TX atterries (confirmed) |
| `blockrazor_reverted_total` | counter | TX rejetées |
| `blockrazor_expired_total` | counter | TX expirées (90 s sans confirmation) |

---

## 10. Notes de lecture

### Latence totale bout-en-bout

~12-15 ms (détection → envoi), puis 1-3 slots (400-1200 ms) pour la confirmation on-chain.

### Le binary Rust reste le cerveau

Il décide, gère le risque, signe, simule, track le PnL réalisé. Il ne touche jamais un parser DEX, un discriminator, un PDA, un tick array.

### Pallas fait la plomberie DEX

État + cotations + routes + construction CPI. Elle ne signe pas, n'envoie pas, ne décide pas.

### BlockRazor fait l'exécution

3 échelons (BlockRazor primaire → Jito fallback → QUIC TPU dernier recours), pour éviter tout point de défaillance unique.

### Le Tier 3 tourne en parallèle, hors chemin chaud

Vos quoters bit-exact shelvés valident en continu que Pallas ne dérive pas et ne cache pas de frais. C'est votre scanner de fraude intégré — et votre filet de sécurité pour réinterioriser le chemin chaud en 24-48 h si Pallas meurt ou dérive.

### L'atomicité Solana protège le principal

Si une instruction échoue (slippage, pool drain, etc.), toute la TX revert — seul le base_fee (0.000005 SOL) est perdu.

---

## Annexe — code des modules clés

### A.1 `pallas.rs` — client HTTP Pallas (~400 lignes)

```rust
// arb-network/src/pallas.rs — NOUVEAU
use reqwest::Client;
use serde::{Deserialize, Serialize};

pub struct PallasClient {
    client: Client,
    base_url: String,
    ready: Arc<AtomicBool>,  // /ready result
}

#[derive(Deserialize)]
pub struct QuoteResponse {
    pub context_slot: u64,
    pub out_amount: String,       // string (u64 as decimal)
    pub out_amount_raw: u64,
    pub price_impact_pct: f64,
    pub instructions: Vec<Instruction>,  // pour /swap-instruction
    pub transaction: String,       // base64 — pour /swap
    pub route_plan: Vec<RouteLeg>, // debug + rayon X frais
}

#[derive(Deserialize)]
pub struct RouteLeg {
    pub pool_address: String,
    pub dex: String,
    pub in_amount: String,
    pub out_amount: String,
}

impl PallasClient {
    pub async fn quote_swap_instruction(
        &self, cycle: &Cycle, size_sol: f64, slot: u64,
    ) -> Result<QuoteResponse, PallasError> {
        // POST /swap-instruction
        // body: { input_mint, output_mint, amount, allowed_pools?,
        //         direct_route?, price_impact_protection_percentage?,
        //         context_slot? }
    }

    pub async fn build_full_swap(
        &self, cycle: &Cycle, size_sol: f64, slot: u64,
    ) -> Result<String, PallasError> {
        // POST /swap — retourne transaction base64 complète
    }

    pub async fn health(&self) -> bool { /* GET /health */ }
    pub async fn ready(&self) -> bool { /* GET /ready — set self.ready */ }
    pub async fn status(&self) -> PallasStatus { /* GET /status */ }
}

// Rayon X des frais — compare out Pallas vs out quoter bit-exact
// (Tier 3, en arrière-plan)
pub async fn diff_pallas_vs_local_quote(
    pallas: &PallasClient,
    local: &AccountStore,  // shelved mais vivant pour Tier 3
    cycle: &Cycle, size: f64, slot: u64,
) -> Result<FeeDiff, Error> { /* ... */ }
```

### A.2 `scan.rs` — scanneur de cycles fixes (~150 lignes)

```rust
// arb-graph/src/scan.rs — NOUVEAU
// Remplace arb-tropical (DFS oracle) + arb-graph/graph.rs (log matrix)

pub struct CycleScanner {
    cycles: Vec<FixedCycle>,  // depuis [cycles].fixed_cycles
    sizes: Vec<f64>,          // [0.05, 0.2, 1.0]
    pallas: Arc<PallasClient>,
}

pub struct ScanResult {
    pub cycle: FixedCycle,
    pub best_size: f64,
    pub best_quote: QuoteResponse,
    pub net_pnl_sol: f64,  // après flash_fee + tip + base_fee
}

impl CycleScanner {
    pub async fn scan(&self, slot: u64) -> Vec<ScanResult> {
        let mut results = Vec::new();
        for cycle in &self.cycles {
            let mut best = None;
            for size in &self.sizes {
                let q = self.pallas.quote_swap_instruction(
                    cycle, *size, slot).await?;
                let net = compute_net_pnl(q.out_amount_raw, *size);
                if net > 0.0 && (best.is_none() || net > best.as_ref().unwrap().net_pnl_sol) {
                    best = Some(ScanResult { cycle: cycle.clone(),
                        best_size: *size, best_quote: q, net_pnl_sol: net });
                }
            }
            if let Some(b) = best { results.push(b); }
        }
        results.sort_by(|a, b| b.net_pnl_sol.partial_cmp(&a.net_pnl_sol).unwrap());
        results
    }
}

fn compute_net_pnl(out_raw: u64, in_sol: f64) -> f64 {
    let gross = (out_raw as f64) / 1e9 - in_sol;
    let flash_fee = (in_sol * 1e-5).ceil() / 1e9;  // Kamino 0.1 bp
    let base_fee = 0.000005;
    let tip = max(gross * 0.5803 / 1.5803, tip_floor_p75);  // 58.03 % share
    gross - flash_fee - base_fee - tip
}
```

### A.3 `blockrazor.rs` étendu — modes + revert protection (~150 lignes)

```rust
// arb-network/src/blockrazor.rs — ADAPTER
pub enum BlockRazorMode {
    Fast,
    SandwichMitigation { safe_window: u8 },  // 3-13
}

pub struct BlockRazorClient { /* ... */ }

impl BlockRazorClient {
    pub async fn send_transaction(
        &self, tx_base64: &str, mode: &BlockRazorMode,
        revert_protection: bool,
    ) -> Result<Signature, BlockRazorError> {
        // POST /sendTransaction
        // body: { transaction, mode, safeWindow?, revertProtection? }
    }

    pub async fn get_tip_accounts(&self) -> Vec<TipAccount> {
        // GET /tipAccounts (POST returns 405)
    }

    pub async fn health(&self) -> bool { /* GET /health */ }
}
```

### A.4 Configuration TOML — sections à ajouter

```toml
# Nouvelle section — Pallas
[pallas]
base_url       = "http://127.0.0.1:8080"   # local binary
health_check_s = 5                          # GET /health
ready_check_s  = 10                         # GET /ready
status_check_s = 30                         # GET /status
quote_timeout_ms   = 80                     # GET /swap-instruction timeout
build_timeout_ms   = 120                    # POST /swap timeout
max_concurrent_quotes = 32                  # pool de connexions HTTP
allowed_pools   = []                        # vide = tous (Pallas décide)
direct_route    = true                      # forcer pool unique (debug)
price_impact_protection_pct = 0.0           # 0 = pas de cap (on gère)

# Nouvelle section — BlockRazor (étendue)
[blockrazor]
endpoint        = "https://solana-frankfurt.blockrazor.io/sendTransaction"
api_key_env     = "BLOCKRAZOR_API_KEY"
mode            = "fast"                    # fast | sandwichMitigation
safe_window     = 0                         # 0 = fast; 3-13 = sandwichMitigation
revert_protection = true                    # bundleOnly pour Jito fallback
health_keepalive_s = 30
rate_limit_ms   = 334                       # plan floor 3 TPS
fallback_jito_url = "https://mainnet.blockrazor-quic.com"  # ou jito relay
fallback_quic_tpu  = true                   # dernier recours

# Nouvelle section — Cycles à scanner
[cycles]
hub_mints = [
  "So11111111111111111111111111111111111111112",   # wSOL
  "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v",  # USDC
]
intermediate_mints = [
  "Es9vMFrzaCERmJfrF4H2FYD4KCoNkY11McCe8BenwNYB",  # USDT
  "J1toso1uCk3RLmjorhTtrVwY9HJ7X8V9yYac6Y7kGCPn",  # JitoSOL
  "JUP6LkbZbjS1jKKwapdHNy74zcZ3tLUZoi5QNyVTaV4",   # JUP
  "MeteoraDLDDUv0Lwf7g7NnwYqY7RJ7JW7r7J7r7J7r7J",  # MET (placeholder)
]
fixed_cycles = [
  # [mint_a, mint_b, mint_c]  →  A→B→C→A
  ["wSOL", "USDC", "USDT"],
  ["wSOL", "USDC", "JUP"],
  ["wSOL", "USDC", "JitoSOL"],
  ["wSOL", "USDT", "JUP"],
  ["wSOL", "USDT", "JitoSOL"],
  ["wSOL", "JUP", "JitoSOL"],
  # ... ~20 cycles au total
]
sizes_to_probe = [0.05, 0.2, 1.0]   # SOL — petite/moyenne/grande
scan_interval_ms = 200              # cadence du scanner
```

### A.5 Pseudocode du nouveau hot_loop (8 étapes)

```rust
// NOUVEAU hot_loop — 8 étapes
loop {
  // 1. Kill switch
  if kill_switch_path.exists() { flush; break; }

  // 2. Settle pending TXs (inchangé)
  for tx in pending_txs.drain() {
    match probe_status(rpc, tx.sig) {
      ConfirmedOk => { delta = fetch_realized_delta_sol(...);
                       risk.record_cycle(delta, balance+delta);
                       revert_window.push_back(delta < 0.0); }
      ConfirmedErr(_) => { risk.record_cycle(-base_fee, balance-base_fee);
                           revert_window.push_back(true); }
      Pending if !tx.expired() => keep,
      Pending => warn("expired"),
    }
  }

  // 3. Drain slot-only Geyser (sans parsing comptes)
  let current_slot = drain_slot_only(ys_rx);

  // 4. Scan cycles fixes — table [cycles].fixed_cycles
  for cycle in config.cycles.fixed_cycles {
    // 5. Pour chaque cycle : 3 quotes Pallas
    let mut best = None;
    for size in config.cycles.sizes_to_probe {
      let quote = pallas.quote_swap_instruction(cycle, size, current_slot)?;
      let net = quote.out - size - flash_fee(size) - tip - base_fee;
      if net > 0 && (best.is_none() || net > best.net) { best = Some(quote); }
    }
    if best.is_none() { continue; }

    // 6. Portes fail-closed + build + compile + sign + simulate
    if !risk.can_trade() { break; }
    if revert_rate(revert_window) > max_revert_rate_pct { break; }
    if tip + base_fee >= best.net { continue; }
    if balance < min_balance_for_tx { break; }
    // SlotMismatch : slot Pallas vs current_slot ≤ 1
    if current_slot - best.context_slot > 1 { continue; }
    // Cold-start Pallas : /ready doit être true
    if !pallas.is_ready() { continue; }

    // Build : borrow + [pallas_ix] + repay + tip
    let plan = build_tx_plan_with_pallas(best, flashloan_provider);
    let ixs = plan_to_instructions(plan, ...);  // flashloan + pallas raw ix + repay + tip
    let signed = compile_sign_encode_with_alts(ixs, keypair, blockhash, alts);

    // simulate_before_send (inchangé)
    if config.execution.simulate_before_send && !simulate(signed).ok { continue; }

    // 7. Submit BlockRazor + fallback Jito + fallback QUIC
    let sig = blockrazor.send_transaction(signed, mode, revert_protection)
                .or_else(|_| jito.send_transaction(signed, bundle_only=true))
                .or_else(|_| quic_tpu.send(signed))?;
    pending_txs.push(PendingTx::new(sig, best.net));
  }

  // 8. Health checks (toutes les N ticks)
  if tick_count % 50 == 0 {
    pallas.health_check();   // /health, /ready, /status
    blockrazor.health_keepalive();
  }
}
```

---

## Références

- **Annexe PDF détaillée :** `download/ANNEXE_MIGRATION_PALLAS.pdf` (20 pages, plan 5 jours, test T1 prêt à l'emploi)
- **Décision d'architecture :** `download/DECISION_ARCHITECTURE_PALLAS.md`
- **Whitepaper complet :** `download/solana-arb-whitepaper.pdf` (56 pages, 21 500 mots)
- **Dépôt Pallas :** https://github.com/okx/dex-solana-binary (v0.3.13 du 5 nov 2026)
- **BlockRazor :** https://blockrazor.io (Solana Transaction Sending, Shred Stream)

---

*Document généré le 8 novembre 2026 par matrixcube. Architecture cible post-migration Pallas + BlockRazor.*
