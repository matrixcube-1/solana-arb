# AUDIT PART 2 — arb-tropical, arb-solver, arb-network, arb-gate

---

## 2.1 arb-tropical — lib.rs (336L)

### L24-88 : tropical_multiply()
Max-plus matmul avec B transposé + rayon parallel + 8× unroll.
- Complexité : O(n³) par multiplication, 7 multiplications pour L=3..8.
- Pour n=5000 : 7×125×10⁹ ops. 🔴 **Infaisable en 200ms**. Viable seulement pour n<300.
- Pour n=100 : ~7M ops ≈ 1ms ✅

### L91-155 : scan_all_lengths()
Schéma exponentiation : W², W³=W²×W, W⁴=W²², W⁵=W⁴×W, W⁶=W⁴×W², W⁷=W⁶×W, W⁸=W⁶×W².
7 multiplications = optimal pour couvrir 6 puissances. ✅

### L157-170 : scan_diagonal()
diag(W^L) > threshold → cycle profitable. ✅ Théorème Bellman-Ford tropical exact.

### L173-236 : reconstruct_path()
Backtracking parent matrices pour L=3..8.
- L=3 (L178-181) : p3 → k2, p2 → k1. ✅ Vérifié par test.
- L=4 (L183-188) : p4 → mid, p2 → a,b. ✅ Vérifié par test.
- L=5..8 (L190-233) : 🟠 **Non-testé** avec des données réalistes. Les tests `test_path_reconstruction_l3` et `test_exponentiation_scheme_l4` ne couvrent que L=3,4. Un bug de backtracking L≥5 pourrait produire des chemins invalides (nœuds hors range, cycles non-fermés) sans être détecté.

---

## 2.2 arb-solver — lib.rs (268L)

### L49-158 : solve_mip()

**L72 : Variables z_c** : `variable().bounds(0.0..=1.0)` = CONTINU, pas binaire.
🔴 **Bug critique** : `minilp` ne supporte pas les variables entières. z_c peut valoir 0.37 → "37% d'un cycle actif" = non-sens exécutoire. La ligne 130 `if z_val > 0.5` arrondit a posteriori, mais le q_val associé est optimisé pour z=0.37, pas z=1.0. Résultat : allocations sous-optimales.

**Mitigation** : Passer `good_lp` features de `["minilp"]` à `["highs"]` sur RHEL. HiGHS supporte MILP natif.

### L88-120 : Objectif et contraintes
- Objectif : max Σ[(α-β)q - (γ+min_profit)z] ✅
- C1 : Σq ≤ budget ✅
- C2 : q ≤ depth×z ✅
- C3 : Σz ≤ max_simul ✅
- C8 : Latency budget (Σlat×z ≤ budget) ✅ mais latency_ms = n_txs×0.4 est approximatif.

### L124-157 : Résultats
- L130 : `z_val > 0.5 && q_val > 1e-6`. ✅ Filtre les non-sélectionnés.
- L131 : `pnl = q × (α-β) - γ`. ✅ Match la formule théorique.
- L140 : Tri descendant par PnL. ✅

---

## 2.3 arb-network — 6 fichiers sources (14 tests)

### grpc_stream.rs L26-57 : run_yellowstone_stream()
Boucle reconnexion + backoff exponentiel. ✅ Standard.

### grpc_stream.rs L63-186 : connect_and_stream() [feature="grpc"]
- L77-85 : GeyserGrpcClient connexion TLS. ✅
- L90-100 : Subscribe 6 program IDs. ✅ Match arb-dex-parsers::all_program_ids().
- L137-146 : Parse via arb-dex-parsers + emit PoolUpdate. ✅
- L155 : fee_rate conversion bps→fraction. ✅

🔴 **Feature "grpc" COMMENTÉ** dans Cargo.toml → 0 données marché.

### jito_submitter.rs L26-65 : submit_bundle()
- L37 : modulo rotation tip accounts. ✅
- L44 : `"encoding": "base64"`. ✅ Fix C2.
- L55 : Parse `result` comme string UUID. ✅

### jito_submitter.rs L69-105 : send_transaction() (I5)
`bundleOnly=true` pour protection revert. ✅

### tip_oracle.rs L31-58 : fetch_tip_floor()
HTTP GET vers `bundles.jito.wtf/api/v1/bundles/tip_floor`. Parse percentiles. ✅
🟡 **Non-streamé** : devrait utiliser WSS pour tip data en temps réel.

### tip_oracle.rs L62-74 : calculate_dynamic_tip()
`max(pnl × share%, floor_p75)`, plancher min_tip. ✅

---

## 2.4 arb-gate — pre_trade.rs (236L) + risk_manager.rs (155L)

### pre_trade.rs L59-141 : check() — 9 checks

| Check | Code | En mode AMM |
|-------|------|-------------|
| 1. fat_finger_qty | L71-73 ✅ | **Actif** |
| 2. fat_finger_notional | L75-77 ✅ | **Actif** |
| 3. exposure_instrument | L79-81 ✅ | **Actif** |
| 4. exposure_portfolio | L83-85 ✅ | **Actif** |
| 5. insufficient_margin | (absent) | **Absent** |
| 6. price_drift | L87-92 ✅ | **Actif** |
| 7. stale_book | L107-109 | **Bypassé** (empty levels) |
| 8. thin_wall | L114-120 | **Bypassé** |
| 9. excessive_slippage | L123-136 | **Bypassé** |

**Résultat** : En AMM, seuls 4/9 checks sont actifs. Pas de vérification de slippage pre-trade sur AMM. 🟠

### risk_manager.rs L51-66 : record_cycle()
- L56 : `pnl >= 0.0` → win ✅ Fix F4 (breakeven = win)
- L62 : Cooldown trigger après max_consecutive_failures ✅
- L88-93 : `now_ms()` utilise `unwrap_or_default()` ✅ Fix F7
