# AUDIT PART 1 — arb-config, arb-math, arb-graph (ligne par ligne)

---

## 1.1 arb-config — lib.rs (256L) + tokens.rs (264L)

### lib.rs L9-24 : AppConfig
12 sous-structs TOML. Chaque champ typé. ✅ Correct.

### lib.rs L33-35 : profit_threshold_log()
`(1.0 + 0.3/100.0).ln()` = `0.002996`. ✅ Exact.

### lib.rs L91-98 : FeesConfig
`kamino_flash_fee_bps: f64` = 9.0 dans TOML. Mais **jamais lu** dans le code — la flash fee est hardcodée `0.0009` dans pipeline.rs:54 et tx_builder.rs:86. 🟡 Config ignorée.

### lib.rs L100-106 : ExecutionConfig
config.toml = `compute_unit_limit = 800000`. config_tokyo.toml = `400000`. Le 800K par défaut est excessif pour L=3 (~490K CU). 🟡 Gaspillage CU.

### lib.rs L156-171 : OracleConfig
`pyth_sol_usd_feed` configuré mais **aucun code ne le lit**. 🔴 Module Pyth absent → `sol_price_usd` = 0.0 → filtre `min_pool_liquidity_usd` inopérant → le bot trade des micro-pools.

### lib.rs L209-224 : Constantes
- KAMINO_PROGRAM match tx_builder.rs ✅
- JITO_TIP_ACCOUNTS = 8 adresses ✅ (vérifié Jito docs)
- SOL_MINT correct ✅

### tokens.rs L71-156 : 49 tokens
3 Hub + 4 YieldStable + 9 LST + 11 BlueChip + 11 Memecoin + 11 Emerging = 49.
Mints vérifiés : SOL ✅, USDC ✅, JitoSOL ✅, WIF ✅.

### tokens.rs L184-187 : tier_for_mint()
Appelle `build_mint_map()` à chaque invocation → alloue HashMap(49) à chaque appel. 🟠 Doit être pré-calculé.

---

## 1.2 arb-math — lib.rs (498L)

### L25-32 : cp_amount_out() (F1)
Formule : `R_out × Δ(1-f) / (R_in + Δ(1-f))`
- L29 : `fee.clamp(0.0, 0.5)` ✅ Fix F11/F20
- Vérif numérique : `amount=1, R_in=1000, R_out=50000, fee=0.003` → eff=0.997, out=49.800 ✅
- Invariant K : `(R_in+eff)×(R_out-out) = R_in×R_out` vérifié à 1e-6 près ✅

### L38-48 : cp_log_rate() (F2)
`ln(out/in)`. Guard: amount < 1e-12 → NEG_INF. ✅ Pas de div/0.

### L57-63 : cp_log_rate_approx() (F3)
`ln(R_out/R_in) + ln(1-f)`. ⚠️ **Jamais utilisée en production** — graph builder utilise cp_log_rate() (exact). Code mort documentairement trompeur.

### L71-82 : amm_slippage_bps() (F4)
`(1 - actual/ideal) × 10000`. ✅ Correct.

### L99-229 : SlippageModel (F17-F22)
6 formules avec guards depth≤0 → 0. ✅ Pas de div/0.
L204 : `spread_base = current_spread * 0.5` → spread_adj double-compte modérément. ✅ Cohérent.

### L238-264 : compute_vwap()
Parcours de niveaux orderbook. ✅ Mais en mode AMM (seul mode), jamais appelé avec de vraies données. 🟡 Code mort.

---

## 1.3 arb-graph — lib.rs (444L) + snapshot.rs (249L) + pipeline.rs (250L)

### lib.rs L60-97 : build_log_matrix_from_vectors()
W[i,j] = ln(bid[i]) + ln(1-f[i]) - ln(ask[j]) + ln(1-f[j]).
- L66 : init NEG_INF ✅ (Fix F7)
- L73 : ask=0 → `f64::INFINITY` (pas `-inf`). Puis L88 `base - INFINITY = -INFINITY`. ✅ Safe mais sémantique confuse.

### lib.rs L104-225 : build_log_matrix_from_pools()
- L132-136 : Pour non-hubs, `ref_amount = reserve * 0.001`. 🟠 Arbitraire → slippage pré-inclus pour des trades de 0.1% de la réserve. Favorise excessivement les routes hub.
- L137 : `cp_log_rate(ref_a, reserve_a, reserve_b, fee)` avec reserves en f64. 🟠 Perte précision u64>2^53.
- L179-212 : Synthétiques via hub. Guard `< NEG_INF + 1.0`. ✅ Fix F8.

### snapshot.rs L78-119 : apply_update()
- L106 : `reserve_a: update.reserve_a as f64`. 🟠 Cast u64→f64, perte pour >2^53.
- L109 : `liquidity_usd: 0.0` TOUJOURS. 🔴 Oracle Pyth absent.

### snapshot.rs L122-136 : build_snapshot()
`.clone()` sur tokens+mints+pools toutes les 200ms. 🟠 Allocations RT-hostile.

### pipeline.rs L25-91 : candidates_to_solver_inputs()
- L54 : Kamino fee hardcodée 0.0009 (config ignorée) 🟡
- L59 : Tip = max(alpha×50%, config_min) ✅ Fix F1/F2
- L74 : Pas de depth → exclude ✅ Fix F18
