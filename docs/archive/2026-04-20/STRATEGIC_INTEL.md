# INTELLIGENCE STRATÉGIQUE — Sources Externes Analysées en Profondeur

## TABLEAU MAÎTRE — Ce qui est utile pour une exécution réussie

| # | Source | Info Stratégique Clé | Impact | Action |
|---|--------|---------------------|--------|--------|
| **1** | **DEX-Router-V1** | Programme ON-CHAIN Anchor. Program ID: `6m2CDdhRgxpH4WjvdzxAYbGxwdGUz5MziiL5jek2kBma`. 30+ DEX. CPI direct = 0ms latence routing. SwapArgs: amountIn, minReturn, routes[][]. Enum Dex: SplTokenSwap, StableSwap, Whirlpool, MeteoraDynamicpool, RaydiumSwap, RaydiumClmmSwap | 🔴 CRITIQUE | Réécrire tx_builder avec CPI vers 6m2C |
| **2** | **Jito sendBundle** | Max 5 TX atomiques séquentielles. Auction toutes les 50ms. Encoding: **base64** (pas base58). Endpoint: `mainnet.block-engine.jito.wtf:443/api/v1/bundles` | 🔴 CRITIQUE | Forcer base64 dans jito_submitter |
| **3** | **Jito Tips** | sendBundle = SEUL le tip compte (pas priority fee). Tip floor 50th pctl = **10 µSOL**. Notre 0.001 SOL = 100× trop. WS stream: `wss://bundles.jito.wtf/api/v1/bundles/tip_stream`. **NE PAS utiliser ALT pour tip accounts** | 🔴 CRITIQUE | Tip dynamique ~40 µSOL, priority_fee=0 |
| **4** | **Jito Rate Limit** | 1 req/sec/IP sans auth. Custom rate sur demande | 🟡 IMPORTANT | Max 1 bundle/sec OU custom limit |
| **5** | **Kamino Flash** | SDK: `getFlashLoanInstructions({borrowIxIndex})`. `borrowIxIndex` = position du borrow dans la TX. Market: `7u3HeHxYDLhn...`. Program: `KLend2g3cP87b...`. Pattern: [borrow, ...vos ix, repay] | 🔴 CRITIQUE | borrowIxIndex=2 (après 2× compute budget) |
| **6** | **Yellowstone Jet** | TX sender QUIC, PAS gRPC streamer. TPU proxy. SwQoS. Shield policies. Triton Cascade network. Alternative à Jito pour envoi direct au leader | 🟡 UTILE | Option envoi TX complémentaire |
| **7** | **SynergiaOS Bot** | Target: >50 USD/day. Latency <300ms. Raydium↔Orca cross-DEX. GEPA genetic algo pour optimization | 📊 BENCHMARK | Notre 8ms >> leur 300ms. 50$/j réaliste |
| **8** | **ChangeYourself Bot** | "On-chain arb is educational, NOT production". Recommande: off-chain detect + MEV-aware RPC. CPI pattern: `dex::raydium::swap(ctx, amount_in, min_out)` | ✅ CONFIRME | Notre archi (off-chain brain + on-chain exec) est correcte |
| **9** | **IBQ Flash Bot** | Pattern standard: flash borrow→swap→repay. Simulate avant envoi | ✅ CONFIRME | Notre design est standard |
| **10** | **Pyth Network** | 128+ publishers. Prix on-chain SVM natif. SOL/USD feed ID connu | 🟢 INTÉGRÉ | Déjà dans config [oracle] |
| **11** | **OKX Web3** | Frontend du programme 6m2C. API REST pour quotes off-chain | 🟢 OPTIONNEL | Pré-calcul route possible |

---

## 7 CORRECTIONS CRITIQUES

| # | Bug dans notre code | Fix exact |
|---|-------------------|-----------|
| **C1** | tx_builder: Swap = placeholder string | → CPI vers `6m2CDdhRgxpH4WjvdzxAYbGxwdGUz5MziiL5jek2kBma` avec SwapArgs sérialisés |
| **C2** | jito_submitter: encoding implicite | → Ajouter `"encoding": "base64"` dans payload sendBundle |
| **C3** | tx_builder: borrowIxIndex absent | → Kamino exige `borrowIxIndex = 2` (après ix[0] compute_limit + ix[1] compute_price) |
| **C4** | config: jito_tip = 0.001 SOL (100× trop) | → `jito_tip_sol = 0.00004` (40 µSOL, 75th percentile tip floor) |
| **C5** | config: priority_fee = 50000 | → `priority_fee_lamports = 0` (inutile pour sendBundle, seul le tip compte) |
| **C6** | jito_submitter: pas de tip dynamique | → Fetch `bundles.jito.wtf/api/v1/bundles/tip_floor` avant chaque bundle |
| **C7** | main.rs: pas de rate limiting Jito | → Max 1 bundle/sec (sleep 1s entre envois) OU demander custom rate |

---

## TX CORRIGÉE (version finale)

```
VersionedTransaction V0 (encodée base64 pour Jito)

ix[0] ComputeBudget::set_compute_unit_limit(800_000)
ix[1] ComputeBudget::set_compute_unit_price(0)     ← PAS de priority fee
ix[2] Kamino::flash_borrow(amount)                  ← borrowIxIndex = 2
      program: KLend2g3cP87ber41GXWsSZQz2jLm6FtAw2HYvMU53d
ix[3] DEXRouter::swap(SOL → A)                      ← CPI direct
      program: 6m2CDdhRgxpH4WjvdzxAYbGxwdGUz5MziiL5jek2kBma
ix[4] DEXRouter::swap(A → B)
ix[5] DEXRouter::swap(B → SOL)
ix[6] Kamino::flash_repay(amount + 9bps)
ix[7] SystemProgram::transfer(~40µSOL → random_jito_tip_account)
      ⚠️ PAS dans Address Lookup Table
```
