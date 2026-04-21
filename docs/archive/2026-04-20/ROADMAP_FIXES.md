# ROADMAP CORRECTIONS — Windows R&D vs RHEL RT Prod

**Date :** 14 avril 2026 | **Basé sur :** AUDIT_REAL_WORLD (7 fatals, 12 majeurs, 8 warnings)

---

## LÉGENDE

- **🟢 WINDOWS** = Faisable maintenant sur Windows R&D, sans Solana SDK, sans réseau
- **🟡 WINDOWS+RPC** = Faisable sur Windows avec un accès RPC mainnet (read-only, pas de TX)
- **🔴 RHEL ONLY** = Nécessite Linux + feature flags `solana`/`grpc` + réseau prod

---

## TABLEAU COMPLET

| # | Sévérité | Issue | Env | Effort | Détail action |
|---|----------|-------|-----|--------|---------------|
| **F7** | 🔴 FATAL | `init_rt()` jamais appelé dans main.rs | 🟢 WIN | **10 min** | Ajouter `arb_rt::init_rt(config.rt.enabled, config.rt.brain_cpu, config.rt.brain_priority, config.rt.mlockall)?;` après le load config dans `main.rs` |
| **F6** | 🔴 FATAL | Code exécution réelle commenté (main.rs:246-248) | 🟢 WIN | **2h** | Dé-commenter et wirer `tx_compiler::stub::compile_and_sign()` en dry_run=false. Ajouter le vrai path derrière `cfg(feature="solana")` |
| **M10** | 🟠 MAJEUR | tx_builder swap amounts=0, min_return=0, dex_type hardcodé | 🟢 WIN | **4h** | Propager les montants réels depuis le solver (quantity_sol) à travers route_mapper → build_tx_plan. Calculer min_return = amount × (1 - max_slippage_bps/10000) |
| **M11** | 🟠 MAJEUR | ProductionTxPlan (ATA/wSOL) non-converti en Instructions | 🟢 WIN | **1j** | Écrire `production_plan_to_instructions()` dans solana_tx.rs qui génère les IX create_ata_idempotent + system_transfer + sync_native |
| **M1** | 🟠 MAJEUR | Solver LP relaxation ≠ vrai MILP (minilp) | 🟢 WIN | **1h** | Ajouter post-processing: pour chaque z>0.5, re-optimiser q avec z=1 fixé. Ou simplement forcer `z = if z_val > 0.5 { 1.0 } else { 0.0 }` puis `q = min(q_val, depth)` |
| **W1** | 🟡 WARN | Config kamino_flash_fee_bps ignorée (hardcodé 0.0009) | 🟢 WIN | **30 min** | Lire `config.fees.kamino_flash_fee_bps / 10000.0` au lieu de 0.0009 dans pipeline.rs:54 et tx_builder.rs:86 |
| **W3** | 🟡 WARN | tier_for_mint() alloue HashMap à chaque appel | 🟢 WIN | **30 min** | Créer un `lazy_static` ou `OnceCell` pour le mint_map. Ou passer la map en paramètre |
| **W4** | 🟡 WARN | SOL seul hub (USDC non-hub) | 🟢 WIN | **15 min** | Changer `hub_indices = vec![0]` → `vec![0, 1]` dans main.rs:96 |
| **W5** | 🟡 WARN | Check #5 insufficient_margin absent | 🟢 WIN | **1h** | Ajouter check entre L85-87 dans pre_trade.rs |
| **W8** | 🟡 WARN | Dynamic tip (tip_oracle) jamais appelé dans main.rs | 🟢 WIN | **1h** | Ajouter `fetch_tip_floor()` au démarrage + `calculate_dynamic_tip()` avant chaque build_tx_plan |
| **M7** | 🟠 MAJEUR | worker_threads=4 sur 3 CPUs isolés | 🟢 WIN | **5 min** | Changer `worker_threads = 4` → `3` dans main.rs:16 (ou lire depuis config) |
| **M12** | 🟠 MAJEUR | Reconstruction chemin L≥5 non-testée | 🟢 WIN | **3h** | Écrire des tests avec des matrices W 6×6 ayant des cycles L=5,6,7,8 connus et vérifier path[0]==path[L], tous indices in bounds, et le cycle est réellement profitable |
| **M6** | 🟠 MAJEUR | Snapshot clone() toutes les 200ms | 🟢 WIN | **4h** | Remplacer `pools: HashMap` cloné par un `Arc<RwLock<HashMap>>` partagé, ou builder le graph directement depuis la ref sans clone |
| **W2** | 🟡 WARN | ref_amount = reserve×0.001 arbitraire pour non-hubs | 🟢 WIN | **1h** | Utiliser `config.brain.reference_trade_sol × prix_token_en_SOL` (approximé via les réserves du pool SOL↔token) |
| **W7** | 🟡 WARN | f64 perte précision pour u64>2^53 | 🟢 WIN | **2h** | Garder les réserves en u64 dans PoolReserves, ne convertir en f64 qu'au moment du calcul cp_amount_out |
| **W6** | 🟡 WARN | JITODONTFRONT adresse placeholder | 🟡 WIN+RPC | **30 min** | Vérifier l'adresse jitodontfront réelle sur Solana Explorer et remplacer |
| **F1** | 🔴 FATAL | Discriminateurs Anchor fabriqués | 🟡 WIN+RPC | **1j** | Fetcher les IDL Kamino KLend et DEX Router via `anchor idl fetch <program_id> --provider.cluster mainnet`. Calculer sha256("global:\<fn_name\>")[0..8] pour chaque instruction |
| **M3** | 🟠 MAJEUR | Oracle Pyth absent → sol_price_usd=0 → filtre liquidité mort | 🟡 WIN+RPC | **2j** | Implémenter un module `pyth_oracle.rs` qui lit le feed Pyth SOL/USD on-chain via RPC getAccountInfo + décode le prix |
| **F5** | 🔴 FATAL | Meteora DLMM reserves=0, vault tracker absent | 🟡 WIN+RPC | **3j** | Implémenter un VaultTracker qui subscribe aux comptes SPL Token des vaults Meteora (via gRPC ou polling RPC) et met à jour les réserves via `spl_token::parse_balance()` |
| **M9** | 🟠 MAJEUR | tip_oracle HTTP au lieu de WebSocket stream | 🟡 WIN+RPC | **4h** | Ajouter un task tokio qui maintient une connexion WSS vers `wss://bundles.jito.wtf/api/v1/bundles/tip_stream` et met à jour un `Arc<RwLock<TipFloor>>` |
| **M2** | 🟠 MAJEUR | Pas de simulateTransaction avant envoi | 🟡 WIN+RPC | **4h** | Ajouter `rpc_client.simulate_transaction(&tx)` avant `submit_bundle()`. Si simulation échoue → skip (pas d'envoi = 0 gas perdu) |
| **F4** | 🔴 FATAL | Maths CPMM appliquées aux pools CLMM | 🟡 WIN+RPC | **5j** | Deux options : (A) Exclure tous les CLMM/Whirlpool du graph (simple, perd ~60% des pools), ou (B) Implémenter la formule CLMM tick-traversal (complexe mais complet). Option A faisable en 2h, option B en 5j |
| **F2** | 🔴 FATAL | Pas de résolution de comptes runtime | 🟡 WIN+RPC | **5j** | Créer `account_resolver.rs` : pour chaque pool dans le cycle sélectionné, fetcher via RPC les vault addresses, PDAs, ATAs. Cache les résultats. Dépend de solana-sdk pour les PDA derivations mais peut être stubé sur Windows |
| **M4** | 🟠 MAJEUR | Pas d'Address Lookup Tables | 🟡 WIN+RPC | **2j** | Créer ou utiliser une ALT existante contenant les program IDs fréquents (Kamino, DEX Router, SPL Token, System). Passer dans `v0::Message::try_compile(..., &[alt])` |
| **M5** | 🟠 MAJEUR | Slippage checks bypassés en mode AMM | 🟢 WIN | **3h** | Ajouter un check AMM-spécifique dans pre_trade.rs : calculer `amm_slippage_bps(quantity, reserve_in, reserve_out, fee)` et rejeter si > max_slippage_bps |
| **M8** | 🟠 MAJEUR | Tropical O(n³) infaisable pour n>300 | 🟢 WIN | **2j** | Implémenter un pré-filtre : ne garder que les top-K tokens par liquidité avant de construire W. Ou utiliser sparse matrix (seuls les edges avec pools réels) |
| **F3** | 🔴 FATAL | gRPC yellowstone deps commentées | 🔴 RHEL | **2j** | Sur RHEL, aligner solana-sdk version avec yellowstone-grpc-proto (soit downgrade sdk, soit yellowstone from git master). Dé-commenter deps + feature `grpc` |
| **—** | — | Compiler avec feature `solana` | 🔴 RHEL | **1h** | `cargo build --release --features "arb-executor/solana"` — vérifie que le code réel (Keypair, Instruction, V0 Message) compile |
| **—** | — | Compiler avec feature `grpc` | 🔴 RHEL | **1h** | `cargo build --release --features "arb-network/grpc"` — vérifie la connexion Yellowstone |
| **—** | — | Test devnet Kamino Staging | 🔴 RHEL | **1j** | Wallet devnet + Kamino Staging `SLendK7ySfcEzyaFqy93gDnD3RtrpXJcnRwb6zFHJSh` + dry_run=false sur devnet |
| **—** | — | Test mainnet dry_run=false | 🔴 RHEL | **1j** | Petit budget (0.05 SOL), 1 cycle, vérifier TX lands on-chain |

---

## RÉSUMÉ PAR ENVIRONNEMENT

| Environnement | Items faisables | Effort total | Blockers résolus |
|---------------|----------------|--------------|-----------------|
| 🟢 **Windows R&D (maintenant)** | 16 items | **~4 jours** | F6, F7 + 6 majeurs + 8 warnings |
| 🟡 **Windows + RPC mainnet** | 9 items | **~8 jours** | F1, F2, F4, F5 + 4 majeurs |
| 🔴 **RHEL RT prod** | 4 items | **~3 jours** | F3 + compilation features + tests devnet/mainnet |
| | **TOTAL** | **~15 jours** | **7/7 fatals + 12/12 majeurs + 8/8 warnings** |

---

## ORDRE D'EXÉCUTION RECOMMANDÉ

### Sprint 1 — Windows R&D immédiat (4 jours)
```
Jour 1 matin  : F7 (10min) + M7 (5min) + W1 (30min) + W3 (30min) + W4 (15min)
Jour 1 après  : F6 (2h) + M1 (1h) + W5 (1h) + W8 (1h)
Jour 2        : M10 (4h) + M5 (3h)
Jour 3        : M11 (8h)
Jour 4 matin  : M12 (3h) + M6 (4h)
Jour 4 après  : W2 (1h) + W7 (2h)
→ Résultat : 293 → ~310+ tests, pipeline complet en stub mode
```

### Sprint 2 — Windows + RPC mainnet (8 jours)
```
Jour 5        : F1 discriminateurs (8h) — fetch IDL + calcul sha256
Jour 6-7      : F2 AccountResolver (2×8h) — PDA derivation + RPC fetch + cache
Jour 8        : F4 option A (2h exclure CLMM) ou début option B (CLMM math)
Jour 9-10     : F5 VaultTracker Meteora (2×8h)
Jour 11       : M3 Pyth oracle (8h)
Jour 12       : M2 simulate (4h) + M9 tip WSS (4h) + M4 ALTs (bonus)
→ Résultat : toutes les TX sont construisables et validables en simulation
```

### Sprint 3 — RHEL RT (3 jours)
```
Jour 13       : F3 yellowstone deps + compile features solana+grpc
Jour 14       : Test devnet Kamino Staging
Jour 15       : Test mainnet dry_run=false, petit budget
→ Résultat : premier trade réel sur Solana mainnet
```
