# AUDIT PART 3 — arb-executor, arb-dex-parsers, arb-rt, main.rs, Tests, Verdict

---

## 3.1 arb-executor — 7 fichiers (47 tests)

### tx_builder.rs L21-24 : Program IDs
- DEX_ROUTER = `6m2CDdhRgxpH4WjvdzxAYbGxwdGUz5MziiL5jek2kBma` ✅ Match STRATEGIC_INTEL.md
- KAMINO = `KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD` ✅ Match
- KAMINO_MARKET = `7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF` ✅ Match
- BORROW_IX_INDEX = 2 ✅

### tx_builder.rs L67-130 : build_tx_plan()
- L86 : flash_fee = ceil(borrow × 0.0009). ✅ 9bps arrondi up.
- L93 : ComputeUnitPrice(0) ✅ Fix C5
- L106-108 : `amount_in: 0, min_return: 0, dex_type: "RaydiumSwap"`. 🔴 **Valeurs placeholders** — jamais remplies avec des données réelles. En production, chaque leg nécessite le montant exact et min_return basé sur le slippage tolerance.

### kamino_flash.rs L27-30 : Discriminateurs
```
FLASH_BORROW: [0x49, 0x02, 0xdb, 0xc2, 0xe3, 0x64, 0xde, 0x23]
FLASH_REPAY:  [0x4d, 0x3c, 0x08, 0x9a, 0x3d, 0x43, 0xdb, 0x21]
```
🔴 **FABRIQUÉS** — Le vrai Anchor discriminator = sha256("global:flash_borrow_reserve_liquidity")[0..8]. Ces octets sont des placeholders. Toute TX avec ces discriminateurs sera rejetée par le programme Kamino on-chain.

### kamino_flash.rs L108-175 : real::flash_borrow_ix()
11 AccountMetas. Ordre plausible basé sur la documentation Kamino, mais :
- L140-141 : referrer_token_state et referrer_account = SystemProgram. 🟡 Certaines versions KLend exigent des comptes réels même si optionnels.
- L143 : sysvar::instructions::id() pour account #9. ✅ Nécessaire pour borrowIxIndex validation.

### dex_router_cpi.rs L27 : SWAP_DISCRIMINATOR
`[0xf8, 0xc6, 0x9e, 0x91, 0xe1, 0x75, 0x87, 0xc8]`
🔴 **FABRIQUÉ** — sha256("global:swap")[0..8] nécessaire.

### dex_router_cpi.rs L97-103 : encode_swap_data()
Layout : discriminator(8) + amount_in(8) + min_return(8) + dex(1) = 25 bytes.
🟠 Le vrai IDL DEX Router a un champ `routes: Vec<SwapRoute>` sérialisé Borsh. Layout simplifié → potentiellement incompatible.

### tx_compiler.rs L137-142 : get_recent_blockhash()
`RpcClient::get_latest_blockhash()` = appel RPC **synchrone** bloquant. 🟠 Sur brain thread SCHED_FIFO, un appel réseau bloquant viole les garanties temps-réel.

### tx_compiler.rs L180 : V0 Message compile
`v0::Message::try_compile(&payer, &instructions, &[], blockhash)` — `&[]` = pas d'ALTs. 🟠 TX >4 legs dépasseront 1232 bytes sans ALTs.

### solana_tx.rs L15-20 : Constantes
- WSOL_MINT match SOL_MINT ✅
- JITODONTFRONT = `"jitodontfront111111111111111111111111111111"` 🟠 Adresse placeholder avec padding de '1'. À vérifier que Jito l'accepte.

### solana_tx.rs L107-152 : build_production_instructions()
Produit un ProductionTxPlan avec ATA plans + wSOL wrap plan + sandwich protection. 🔴 Mais **aucun code ne convertit ces plans en Instruction réelles**. Le `tx_compiler::plan_to_instructions()` gère TxInstruction (le plan basique), pas les ATAs/wSOL additionnels.

### route_mapper.rs L30-61 : map_route() + swap_pairs()
Validation : non-vide, indices in bounds, start==end (cycle). ✅ Solide.

### keypair.rs L24-49 : load_keypair_path()
Env SOLANA_KEYPAIR → fichier. Tronque 8 chars pour le log. ✅ Fix G10.

---

## 3.2 arb-dex-parsers — 7 fichiers (19 tests)

### raydium_v4.rs L9-48
Offsets : status(0), state(48), fee_num(144), fee_den(152), vaults(336,368), mints(400,432), reserves(192-240).
- 🟠 Offsets basés sur le layout AmmInfo V4. Non-vérifié contre données on-chain réelles. Un décalage d'un seul champ = toutes les données fausses.
- L18-20 : `fee = fee_num/fee_den × 10000`. ✅ Logique correcte.
- L27-33 : Fallback deposit_coin → need_take_coin pour reserves. 🟡 Sémantique ambiguë.

### raydium_clmm.rs L20-22 + orca_whirlpool.rs L22-24
```rust
let reserve_a = (liquidity as f64 / sqrt_price) as u64;
let reserve_b = (liquidity as f64 * sqrt_price) as u64;
```
🔴 **CRITIQUE — MATHS FAUSSES** : Cette formule est pour le tick actif uniquement. Les CLMM/Whirlpool ont de la liquidité sur multiples tick ranges. Ces "réserves" sont ensuite injectées dans cp_amount_out() (CPMM) qui a une courbe différente de CLMM. Résultat : **prix faux pour ~60% des pools Solana**.

### meteora_dlmm.rs L25
`reserve_a: 0, reserve_b: 0` avec commentaire "filled by vault tracker".
🔴 **Le vault tracker N'EXISTE PAS.** Les réserves sont toujours 0 → `is_valid()` retourne false → **aucun pool Meteora n'est traité**.

### spl_token.rs L7-11
Offset 64 pour balance, 108 pour state. ✅ Match layout SPL Token Account standard.

---

## 3.3 arb-rt — lib.rs (126L)

L19-34 : init_rt() — mlockall + CPU pin + SCHED_FIFO. ✅ Code correct.
🔴 **JAMAIS APPELÉ** : main.rs ne contient aucun `arb_rt::init_rt()`. Les optimisations RT ne sont pas activées même sur RHEL.

---

## 3.4 main.rs (280L)

- L16 : `worker_threads = 4` sur 3 CPUs isolés → context switching. 🟡
- L63-67 : Spawn gRPC stub → dort 1h → 0 données.
- L96 : `hub_indices = vec![0]` → SOL seul hub. 🟡 USDC (index 1) non-hub = routes manquées.
- L168-173 : AMM gate bypass slippage checks 🟠
- L235-250 : Dry run log ✅. Mode réel = commenté. 🔴

---

## 3.5 Tests (293 PASS) — Ce qu'ils prouvent et ce qu'ils NE prouvent PAS

### ✅ Prouvé par les tests
- Invariant CPMM (K=const) pour toutes les tailles de trade
- Round-trip A→B→A perd toujours de l'argent (pas de free money)
- Fees correctement composées (pas additives)
- Fix F1-F20 tous vérifiés individuellement
- Pipeline type-safe (graph→tropical→solver→executor)
- Configs parsent correctement
- Pas de secrets hardcodés
- Pas de Keypair::new() dans le code

### 🔴 NON prouvé
- Discriminateurs Anchor corrects (non-testable sans IDL réel)
- Offsets binaires des parsers (non-testable sans données on-chain)
- gRPC fonctionne (feature commenté)
- Reconstruction chemin L≥5 (testé seulement L=3,4)
- Exécution réelle (dry_run=true toujours)
- Maths CLMM/Whirlpool (les tests utilisent CPMM synthétique)
- Performance tropicale pour n>100

---

## 3.6 UML ARCHITECTURE_UML.md vs Code

| Diagramme | Claim | Réalité |
|-----------|-------|---------|
| §1 10 crates | 10 crates + main | ✅ Match exact |
| §2 Séquence tick | drain→snap→W→tropical→solver→gate→exec | ✅ main.rs L79-253 |
| §5 TX atomique | ix[0..7] ordre exact | ✅ build_tx_plan() |
| §6 RHEL RT | CPU pin + SCHED_FIFO actif | 🔴 init_rt() jamais appelé |
| §10 Tests | 282 → 293 | ✅ 293 PASS |

---

# PARTIE 4 — VERDICT FINAL

---

## 🔴 BLOCKERS FATALS — Le bot NE PEUT PAS trader (7 items)

| # | Problème | Fichier | Effort fix |
|---|----------|---------|------------|
| F1 | Discriminateurs Anchor fabriqués | kamino_flash.rs:27, dex_router_cpi.rs:27 | 1 jour (fetch IDL réels) |
| F2 | Pas de résolution comptes runtime | tx_compiler.rs | 5 jours (AccountResolver + RPC) |
| F3 | gRPC yellowstone deps commentées | arb-network/Cargo.toml | 2 jours (aligner solana-sdk) |
| F4 | Maths CPMM sur pools CLMM | raydium_clmm.rs, orca_whirlpool.rs | 5 jours (formule CLMM tick-aware) |
| F5 | Meteora reserves=0, vault tracker absent | meteora_dlmm.rs:25 | 3 jours |
| F6 | Code exécution réelle commenté | main.rs:246-248 | 2 jours (wire tx_compiler) |
| F7 | init_rt() jamais appelé | main.rs (absent) | 10 min |

## 🟠 PROBLÈMES MAJEURS (12 items)

| # | Problème | Impact |
|---|----------|--------|
| M1 | Solver LP relaxation ≠ MILP | Allocations sous-optimales |
| M2 | Pas de simulateTransaction | Gas gaspillé |
| M3 | Oracle Pyth absent | Filtre liquidité inopérant |
| M4 | Pas d'ALTs | TX trop grosses pour 4+ legs |
| M5 | Slippage checks bypassés en AMM | Trade sans protection slippage |
| M6 | Snapshot clone() toutes 200ms | Latency spikes RT |
| M7 | worker_threads=4 sur 3 CPUs | Context switching |
| M8 | Tropical O(n³) infaisable n>300 | Scalabilité limitée |
| M9 | tip_oracle HTTP pas streamé | Tip data stale |
| M10 | tx_builder amounts=0 (placeholders) | Montants swap non-remplis |
| M11 | ATA/wSOL wrap plans non-convertis | Instructions manquantes |
| M12 | Chemin L≥5 non-testé | Risque chemins invalides |

## 🟡 AVERTISSEMENTS (8 items)

| # | Problème |
|---|----------|
| W1 | Config kamino_flash_fee_bps ignorée (hardcodé 0.0009) |
| W2 | ref_amount = reserve×0.001 arbitraire pour non-hubs |
| W3 | tier_for_mint() alloue HashMap à chaque appel |
| W4 | SOL seul hub (USDC non-hub = routes manquées) |
| W5 | check #5 (insufficient_margin) absent dans gate |
| W6 | JITODONTFRONT adresse placeholder |
| W7 | f64 perte précision pour u64>2^53 |
| W8 | dynamic tip jamais appelé dans main.rs |

---

## CONCLUSION

**Le système est un framework de simulation de haute qualité architecturale, mais il est NON EXÉCUTABLE en production.**

### Ce qui est excellent (note 9/10) :
- Architecture 10 crates modulaire et propre
- Mathématiques CPMM exactes et testées (F1-F4)
- Algèbre tropicale correcte et performante (L=3..8)
- 293 tests avec couverture de régression des 20 failles
- Pre-trade gate et risk manager robustes
- Jito submitter correctement implémenté
- Configs dual-region complètes

### Ce qui manque pour la production (note 2/10) :
- **Aucune TX valide ne peut être construite** (discriminateurs faux, comptes non-résolus, code commenté)
- **Aucune donnée de marché ne rentre** (gRPC non-fonctionnel)
- **60% des pools ont des prix faux** (CLMM traité comme CPMM)
- **Les optimisations RT ne sont pas activées** (init_rt jamais appelé)

### Estimation effort restant
- Blockers F1-F7 : **~18 jours** développeur senior Solana
- Problèmes M1-M12 : **~12 jours** supplémentaires
- **Total : ~30 jours** avant le premier trade mainnet réel

### Recommandation prioritaire
1. **F7** (init_rt, 10 min) → activer RT
2. **F3** (gRPC, 2j) → avoir des données
3. **F1** (discriminateurs, 1j) → avoir des IX valides
4. **F2** (AccountResolver, 5j) → pouvoir construire des TX
5. **F6** (wire exécution, 2j) → pouvoir envoyer
6. **F4** (CLMM math, 5j) → prix corrects

---

*Rapport généré le 14 avril 2026. Audit exhaustif basé sur la lecture de 41 fichiers sources (5,837 lignes), 5 suites de tests (1,831 lignes), 3 configs (319 lignes), 3 documents (655 lignes).*
