# 🗺️ ROADMAP COMPLÈTE — JX/M1 → Premier Dry-Run End-to-End

> **⚠️ SUPERSEDED 2026-11-05** — ère AllenHark/Slipstream. Stack actuelle :
> eRPC Geyser + BlockRazor primaire + Jito fallback. Historique uniquement.

> **Auteur** : session 24 avril 2026
> **État de départ** : commit `31095e3` (JX/M1 livré)
> **Objectif final** : `cargo run --release --features solana -- config.toml` exécute une boucle complète où chaque candidate d'arbitrage produit un `SignedTxResult` sous `--features solana` en mode `dry_run = true`, **sans soumission on-chain**, mais avec toutes les étapes réelles (keypair, blockhash, plan_to_instructions, compile_sign_encode_with_alts).
> **Pas de push on-chain** tant que ce gate n'est pas atteint.

---

## 0. Contexte — État actuel (après `31095e3`)

### Infrastructure

- **Frankfurt** `i-0ecf43c3ededd255e` running, `target/` cache warm 9.3 GB, kernel RT `6.8.1-1047-realtime`.
- **GitHub remote** `https://github.com/matrixcube-1/solana-arb.git`, 14 commits push cette session.
- **Tests** : 509 PASS default / 97 PASS `-p arb-executor --features solana --lib`.
- **`cargo check -p solana-arb --features arb-executor/solana`** : EXIT 0 depuis FX `8bf0f62`.

### Ce qui est **déjà livré** (session 24/04)

| Livraison | Description | Commit |
|---|---|---|
| `[audit]` The Graph v4 | Audit écosystème complet, Token API REST, Substreams non compétitif live | `7fcb204` |
| `[J2-M]` FlashloanRouter Kamino | Provider-tagged `TxInstruction`, `build_tx_plan_for_provider`, Kamino forcé au boot | `5b155c8` |
| `[FX]` Binary `--features solana` compile | Façade `compile_and_sign` feature-dispatchée, `p42_flash_test` gated | `8bf0f62` |
| `[J1-M]` ALT warning observability | `estimate_unique_accounts` + `[ALT]` warn log dans hot loop | `db03660` |
| `[J0-M]` Slipstream cascade | `SlipstreamClient` wiré boot + hot loop avec fallback gracieux | `b5b6cb5` |
| `[J1-E/M2]` `compile_sign_encode_with_alts` | V0 message ALT-aware, legacy wrapper préservé | `cd3fd3a` |
| `[J1-E/M1]` `AltManager::ensure_alt_or_create` async | Create + extend + wait 1 slot, cache-hit fast path | `eacacdb` |
| `[J2-E/M1]` Module `solend_flash` | `SolendFlashAccounts` + `real::flash_borrow_ix/flash_repay_ix` | `77fbe82` |
| `[J2-E/M2]` Dispatch `"solend"` activé | `tx_compiler::real::plan_to_instructions` + `solend_accounts: Option<&>` | `d2b6862` |
| `[J2-E/M3]` SolendProvider registered | `FlashloanRouter` dual-provider avec invariant Kamino gagne | `4317696` |
| `[JX/M1]` `SignContext` + `compile_and_sign_real` | Bundle + orchestrateur real, self-contained | `31095e3` |

### Ce qui **manque** pour dry-run réel

1. **Adresses Kamino statiques mainnet** (market, reserve wSOL, vault, fee receiver) non externalisées dans `config.toml`.
2. **`account_resolver` non wiré** : aucun appel depuis `main.rs` → `SwapLeg[]` et `DexRouterSwapAccounts[]` non construits.
3. **Hot loop appelle toujours `compile_and_sign` façade** (stub par défaut, erreur `"pending JX-main-integration"` sous feature solana).
4. **`AltManager` instancié mais jamais utilisé dans la hot loop** (J1-E/M3).
5. **Pas de test end-to-end du path real** (toutes les validations actuelles sont au niveau unit).

---

## 1. Architecture cible — Pipeline dry-run complet

```
main() async
│
├─ 1. Boot
│   ├─ load AppConfig
│   ├─ load Keypair from config.wallet.keypair_path
│   ├─ build Arc<AllenHarkConfig> + SlipstreamClient (J0-M ✅)
│   ├─ build FlashloanRouter { Kamino, Solend } (J2-M, J2-E/M3 ✅)
│   ├─ build Arc<KaminoStaticAccounts> from config.kamino (JX/M2a ✅ b7c409b + JX/M2c scaffold ✅ 3f7b5f1)
│   ├─ build Arc<RwLock<AltManager>> (J1-E/M3 🔴 blocked by JX/M2c-hot-loop)
│   ├─ build Arc<AccountResolverCache> (JX/M2b ✅ 3f711f4 — helpers ready, cache wiring pending)
│   └─ spawn Yellowstone stream + snapshot service (✅ existant)
│
├─ 2. Hot loop (per tick, ~100 ms)
│   ├─ pop candidates from solver
│   ├─ for each candidate:
│   │   ├─ flash_router.pick(borrow_lamports) → (provider_name, fee_bps)
│   │   ├─ build_tx_plan_for_provider(..., provider_name, fee_bps) → TxPlan (J2-M ✅)
│   │   ├─ estimate_unique_accounts + warn if >32 (J1-M ✅)
│   │   ├─ **[JX/M2b ✅ helpers] extract_swap_bundles_from_plan(plan, resolved) → (Vec<SwapLeg>, Vec<DexRouterSwapAccounts>)**
│   │   ├─ **[JX/M2c-hot-loop 🔴] build SignContext { kamino, solend: None, swap_legs, swap_accts, tip, alts: &[] } — pending snapshot_svc PoolInfo exposure**
│   │   ├─ if config.execution.dry_run:
│   │   │   ├─ **[JX/M1 ✅ 31095e3] compile_and_sign_real(plan, kp_path, rpc_url, &ctx) → SignedTxResult (helper ready, invocation pending)**
│   │   │   ├─ log "[DRY] TX compiled: {size} bytes, {accs} accounts, sig={sig}"
│   │   │   └─ DO NOT submit
│   │   └─ else:
│   │       ├─ compile_and_sign_real(...) (same)
│   │       └─ slipstream.submit(base64_tx) (J0-M ✅)
│   └─ tick metrics
│
└─ shutdown gracefully
```

---

## 2. Plan détaillé — 5 sous-étapes pour atteindre dry-run

### JX/M2a — Configuration statique Kamino ✅ **LIVRÉ** (`b7c409b`, 2026-04-24)

**But** : externaliser les adresses Kamino mainnet dans `config.toml` pour que `KaminoFlashAccounts` puisse être construit au boot sans RPC.

**Fichiers** :
- `crates/arb-config/src/lib.rs` : ajout `KaminoConfig` struct + `AppConfig::kamino: KaminoConfig`.
- `crates/arb-executor/src/kamino_flash.rs` (ou helper dédié) : `fn build_accounts_for_payer(payer: &Pubkey, cfg: &KaminoConfig) -> KaminoFlashAccounts`.
- `config.toml` exemples : ajouter la section `[kamino]`.

**Contenu `KaminoConfig`** (valeurs mainnet connues) :
```toml
[kamino]
program = "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD"
main_market = "7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF"
wsol_reserve = "d4A2prbA2whesmvHaL88BH6Ewn5N4bTSU2Ze8P6Bc4Q"
wsol_reserve_source_liquidity = "Bgq7trRgVMeq33yt235zM2onQ4bRDBsY5EWiTetF4qw6"
wsol_reserve_fee_vault = "EHvzr4tGzFjHgZCKVJ4WuNrrDxefV3MEgHMyUZD8ivHB"
```

**Fonction helper** (dans `kamino_flash.rs::real`) :
```rust
pub fn build_accounts_for_payer(
    payer: &Pubkey,
    cfg: &KaminoConfig,
) -> Result<KaminoFlashAccounts, KaminoError> {
    let market_pk = Pubkey::from_str(&cfg.main_market)?;
    let market_authority = derive_lending_market_authority(&market_pk)?;
    let user_wsol_ata = get_associated_token_address(payer, &spl_token::native_mint::id());
    Ok(KaminoFlashAccounts {
        user_authority: payer.to_string(),
        lending_market_authority: market_authority.to_string(),
        lending_market: cfg.main_market.clone(),
        reserve: cfg.wsol_reserve.clone(),
        reserve_liquidity_mint: spl_token::native_mint::id().to_string(),
        reserve_source_liquidity: cfg.wsol_reserve_source_liquidity.clone(),
        user_destination_liquidity: user_wsol_ata.to_string(),
        reserve_liquidity_fee_receiver: cfg.wsol_reserve_fee_vault.clone(),
    })
}
```

**Tests** :
- `test_kamino_config_defaults_to_mainnet_addresses`
- `test_build_accounts_for_payer_derives_market_authority`
- `test_build_accounts_for_payer_computes_user_wsol_ata`
- `test_missing_kamino_section_toml_uses_defaults`

**Gate** : `cargo test --workspace --lib --tests` doit donner 509 → **513 PASS**. Feature solana : 97 → **99+**.

**Sortie** : commit `[JX/M2a]` + push.

---

### JX/M2b — Adapter helpers TxPlan → SignContext ✅ **LIVRÉ** (`3f711f4`, 2026-04-24)

Helpers purs livrés (`parse_dex_type`, `extract_swap_bundles_from_plan`). Wire réel dans hot loop = JX/M2c-hot-loop ci-dessous.

---

### JX/M2c-hot-loop — Wire dans main.rs (~3-4h, risque moyen) 🔴 **PROCHAINE PRIORITÉ**

**But** : résoudre dynamiquement les `SwapLeg[]` et `DexRouterSwapAccounts[]` pour chaque candidate.

**Contexte** : le module `account_resolver` existe déjà (`crates/arb-executor/src/account_resolver.rs`) avec :
- `resolve_cycle_accounts(rpc, pool_infos) -> ResolvedAccounts`
- `PoolInfo` (pool address, type, mints, vaults)

Ce qu'il manque : l'appel depuis `main.rs` + la conversion `ResolvedAccounts → (Vec<SwapLeg>, Vec<DexRouterSwapAccounts>)`.

**Fichiers** :
- `crates/arb-executor/src/account_resolver.rs` : ajout conversion helper `pub fn to_swap_bundles(&self) -> (Vec<SwapLeg>, Vec<DexRouterSwapAccounts>)`.
- `src/main.rs` : ajout `Arc<NonblockingRpcClient>` boot + appel `resolve_cycle_accounts` dans hot loop.

**Nouvelles dépendances** :
- `AccountResolverCache` : wrapper autour d'un `HashMap<Pubkey, PoolInfo>` alimenté par `snapshot_svc` pour éviter les RPC repétés.

**Design du cache** :
```rust
pub struct AccountResolverCache {
    pools: DashMap<String, PoolInfo>,       // pool_address → PoolInfo (from snapshot)
    resolved: DashMap<String, ResolvedAccounts>, // cycle_key → vaults (cache TTL 30s)
}
```

**Flux par candidate** :
1. Extraire les pool addresses du `candidate.cycle`.
2. Lookup dans `cache.pools` (déjà peuplé par `snapshot_svc`).
3. Si cache hit → construire `ResolvedAccounts` avec les vaults déjà connus.
4. Si cache miss → RPC `getMultipleAccounts` pour récupérer les vaults → peupler cache.
5. `resolve_cycle_accounts(&rpc, &pool_infos).await → ResolvedAccounts`.
6. `resolved.to_swap_bundles() → (Vec<SwapLeg>, Vec<DexRouterSwapAccounts>)`.

**Tests** :
- `test_account_resolver_cache_hit_skips_rpc` (no-network canary test).
- `test_to_swap_bundles_aligns_swap_legs_with_swap_accts`.
- `test_resolve_cycle_accounts_handles_missing_vaults_gracefully`.

**Gate** : `cargo test --workspace --lib --tests` 513 → **516 PASS**. Check `cargo build --release --features solana` EXIT 0.

**Sortie** : commit `[JX/M2b]` + push.

---

### JX/M2c scaffold — Boot resolution ✅ **LIVRÉ** (`3f7b5f1`, 2026-04-24)

Racine `Cargo.toml` : `[features] solana = ["arb-executor/solana"]`. Boot resolve `Arc<KaminoFlashAccounts>`.

---

### JX/M2c hot-loop (suite) — Wire `compile_and_sign_real` dans hot loop (~1h, faible risque)

**But** : remplacer l'appel à la façade stub par `compile_and_sign_real` sous `feature solana`, en gardant la façade pour default features.

**Fichiers** :
- `src/main.rs` : introduire un dispatch `#[cfg(feature = "solana")]` autour de l'appel existant.

**Diff attendu** (~30 lignes, façade de dispatch) :
```rust
#[cfg(not(feature = "solana"))]
let signed = arb_executor::tx_compiler::compile_and_sign(
    &tx_plan, &kp_path, &rpc_url,
);
#[cfg(feature = "solana")]
let signed = {
    let ctx = arb_executor::tx_compiler::real::SignContext {
        kamino_accounts: &kamino_static.build_accounts_for_payer(payer)?,
        solend_accounts: None, // Solend activé uniquement si router pick change
        swap_legs: &resolved.swap_legs,
        swap_accts: &resolved.swap_accts,
        jito_tip_account: &tip_account,
        alts: &[], // J1-E/M3 : à remplir au prochain milestone
    };
    arb_executor::tx_compiler::real::compile_and_sign_real(
        &tx_plan, &kp_path, &rpc_url, &ctx,
    )
};
```

**Tests end-to-end** :
- Nouveau test d'intégration `tests/dryrun_e2e.rs::test_dry_run_compiles_kamino_cycle_without_submission`.
- Requiert `solana-test-validator` local + keypair + pool mocks.

**Gate** : dry-run réel produit un `SignedTxResult` avec `tx_size_bytes > 0`, `signature` valide, **pas de submission**.

**Sortie** : commit `[JX/M2c]` + push.

---

### JX/M3 — Wire `AltManager` dans hot loop (J1-E/M3 finalement débloqué) (~1h, faible risque)

**But** : activer le path ALT pour les cycles 3+ legs qui dépasseraient 1232 B sans ALT.

**Fichiers** :
- `src/main.rs` : instancier `Arc<RwLock<AltManager>>` au boot, appeler `ensure_alt_or_create` dans la hot loop.

**Flux** :
1. Boot : `let alt_mgr = Arc::new(RwLock::new(AltManager::new()));`
2. Hot loop, après `resolve_cycle_accounts` :
```rust
let unique_accs_for_alt: Vec<Pubkey> = resolved.collect_unique_pubkeys();
let alt_record = if arb_executor::should_use_alt(unique_accs, ix_data) {
    let mgr = alt_mgr.read().await;
    Some(arb_executor::alt_manager::real::ensure_alt_or_create(
        &rpc, &mgr, &keypair, &unique_accs_for_alt
    ).await?)
    // note: drop read lock, acquire write lock to insert
} else {
    None
};
let alts: Vec<AddressLookupTableAccount> = alt_record
    .map(|r| vec![load_alt_on_chain(&rpc, &r).await?])
    .unwrap_or_default();
```
3. Passer `&alts[..]` dans `SignContext.alts`.

**Helper nécessaire** : `load_alt_on_chain(rpc, record) -> Result<AddressLookupTableAccount, AltError>` qui fetch le compte et le parse (solana-sdk fournit le parser).

**Tests** :
- `test_alt_wire_end_to_end_2leg_no_alt_path` : 2-leg cycle, `should_use_alt=false`, path direct sans ALT, 509 PASS stub compat.
- `test_alt_wire_end_to_end_4leg_triggers_alt_creation` : 4-leg cycle, `should_use_alt=true`, path ALT.

**Gate** : cargo test workspace → **516 → 518+ PASS**. `cargo build --release --features solana` EXIT 0.

**Sortie** : commit `[JX/M3]` + push. **J1-E/M3 est formellement fermé**.

---

### JX/M4 — Test dry-run end-to-end complet (~1h, validation critique)

**But** : valider l'intégration en exécutant le binaire sous feature solana contre un localnet.

**Prérequis** :
- `solana-test-validator` lancé en arrière-plan sur Frankfurt (bin solana CLI standard).
- Keypair de test avec ~10 SOL funded (via `solana airdrop 10`).
- `config.toml` de test pointant sur `http://localhost:8899`.
- `dry_run = true` pour éviter toute submission.

**Scénario de test** :
1. `solana-test-validator --reset` en background.
2. `solana airdrop 10 <test_pubkey>`.
3. Créer quelques comptes pool mockés (via `solana program invoke` ou scripts Python).
4. `cargo run --release --features solana -- tests/e2e_config.toml`.
5. Observer les logs :
   - Boot : "FlashLoan: 2 providers", "SLIPSTREAM: disabled" (localnet), "AltManager: 0 cached".
   - Premier tick : Yellowstone mock ou snapshot préchargé.
   - Candidates détectées → TxPlan construit → `compile_and_sign_real` → `[DRY] TX compiled: NNN bytes, M accounts, sig=XXXX`.
6. Valider : aucune ligne `[EXEC] ✓ TX sent` ou `[EXEC] ✗ TX rejected` (dry_run ne soumet pas).

**Métriques de succès** :

| Gate | Cible | Méthode |
|---|---|---|
| Boot sans erreur | 0 `ERROR` dans logs | `grep ERROR` |
| `tx_size_bytes` < 1232 | Tous les TX compilés dans la limite | parse logs |
| `num_accounts` < 64 | Pas d'explosion d'accounts | parse logs |
| Latence compile | p99 < 50 ms | instrumenter `compile_and_sign_real` |
| `cargo test --workspace --release --features solana` | 518+ PASS / 0 FAIL | Frankfurt |
| ALT warning déclenche sur 3+ legs | `[ALT]` lines dans logs | parse logs |
| Slipstream fallback actif | `[SLIPSTREAM] Cascade disabled — direct Jito` au boot | logs |

**Gate final** : 1 cycle complet de **10 minutes** sous `dry_run=true` avec 0 panic, 0 erreur fatale, ≥1 TX compilée avec succès.

**Sortie** : commit `[JX/M4]` + docs `docs/DRYRUN_VALIDATION_RESULTS.md` avec les logs + métriques.

---

## 3. Matrice de risques par milestone

| Milestone | Risque | Mitigation |
|---|---|---|
| JX/M2a | ⚪ Quasi-nul | Adresses mainnet publiques, PDA derivation déjà testée |
| JX/M2b | 🟡 Moyen | RPC batching + error handling autour `resolve_cycle_accounts`. Fallback : skip candidate si unresolved. |
| JX/M2c | 🟡 Moyen | Breaking change hot loop : garder `#[cfg(not(feature=solana))]` branch pour la compat stub. |
| JX/M3 | 🟡 Moyen | `ensure_alt_or_create` créé un vrai compte on-chain : sur localnet OK, sur mainnet coût ~0.0013 SOL + 1 TX. |
| JX/M4 | 🟠 Élevé | Integration : N'importe quel bug précédent émerge ici. Validation itérative recommandée. |

---

## 4. Timeline estimée

| Session | Scope | Durée | Livrables |
|---|---|---|---|
| **Session 1** (demain) | JX/M2a + JX/M2b | ~4 h | `[JX/M2a]` config + `[JX/M2b]` account_resolver wire |
| **Session 2** | JX/M2c + JX/M3 | ~3 h | `[JX/M2c]` compile_and_sign_real wire + `[JX/M3]` ALT wire |
| **Session 3** | JX/M4 validation | ~3 h | `[JX/M4]` localnet dry-run validé + docs |
| **Session 4** (post-AH8) | Mainnet dry-run | ~2 h | Config mainnet + 1 cycle complet **sans submission** sur AllenHark AH8 RPC |
| **Session 5** | **Go-live** | ~1 h | dry_run=false + N cycles réels + $0.01 de coût test |

**Total estimé jusqu'au go-live** : ~13 heures réparties sur 5 sessions.

---

## 5. Gates de non-régression globaux

Chaque commit de JX/M2* → JX/M4 doit passer :

1. `cargo check --workspace` EXIT 0, 0 warning sur crates modifiées.
2. `cargo check -p solana-arb --features arb-executor/solana` EXIT 0.
3. `cargo test --workspace --lib --tests` : jamais en dessous de **509 PASS** (baseline actuelle).
4. `cargo test -p arb-executor --features solana --lib` : jamais en dessous de **97 PASS**.
5. Pas de secret hardcodé (`p14_no_api_keys_in_code`).
6. Pas de `Keypair::new()` hors tests dans `src/` (`test_no_keypair_new_anywhere`).
7. Chaque nouvelle fn publique documentée avec `///` + au moins 1 test.

Si un gate tombe → `git revert` ciblé et fix avant de toucher au milestone suivant.

---

## 6. État Frankfurt requis pour chaque session

### Cache warm (actuel)

- `target/` 9.3 GB → builds incrémentaux < 2 s.
- `~/.cargo/registry/` prérempli avec solana-sdk 2.2.2, yellowstone 4.x, tokio 1.38.

### Ce qu'il faut installer avant JX/M4

- `solana-cli` pour `solana-test-validator` : probablement déjà présent (à vérifier : `which solana`).
- Si absent : `sh -c "$(curl -sSfL https://release.solana.com/stable/install)"`.

### Ce qu'il faut configurer avant mainnet dry-run (post-AH8)

- AllenHark AH8 RPC endpoint (Discord pending).
- Keypair mainnet funded ≥0.1 SOL (pour les ALTs create + les fees, dry_run=false testing).

---

## 7. Références croisées

- `@c:/Workspace/solana-arb/ROADMAP.md` — plan de câblage global (sections J0/J1/J2 M vs E).
- `@c:/Workspace/solana-arb/STATUS.md` — journal chronologique inverse par session.
- `@c:/Workspace/solana-arb/docs/WIRING_PLAN_J0_J1_J2.md` — audit initial avant J2-M (maintenant ~70% obsolète mais garde la cartographie).
- `@c:/Workspace/solana-arb/docs/THEGRAPH_ECOSYSTEM_AUDIT.md` — audit écosystème analytics (orthogonal au critical path live).
- `@c:/Workspace/solana-arb/docs/p42_flash_loan_validation.md` — les 4 couches Kamino validées.
- `@c:/Workspace/solana-arb/docs/allenhark_ah8_request.md` — template Discord pour AH8.

---

## 8. Invariants à **jamais** violer

1. **Pas de dégradation du pipeline HFT live** : tout ajout est additif, testé, documenté.
2. **Pas de `Keypair::new()`** sous `src/` : toujours load depuis fichier ou env.
3. **Pas de submission on-chain** tant que dry_run n'est pas explicitement désactivé + validé.
4. **Pas de clé privée ou api_key dans le code** : scanner `p14_no_api_keys_in_code` bloque.
5. **Baseline tests jamais régressée** : chaque commit ajoute des tests, n'en supprime jamais.
6. **Commits atomiques** : 1 milestone = 1 commit revertable.

---

*Document vivant. Mise à jour recommandée à chaque franchissement de milestone.*
