# WIRING AUDIT — État des intégrations pipeline (2026-04-21 23:50 UTC+2)

Ce document répertorie **chaque module** livré cette session et son état
réel de câblage dans `src/main.rs`. Objectif : aucune ambiguïté sur ce
qui tourne en prod et ce qui est *prêt mais dormant*.

## Matrice d'intégration

| Module | Crate | Tests | Wired ? | Comment activer | Défaut actuel |
|---|---|---:|---|---|---|
| `solve_mip_with_timeout` | `arb-solver` | 5 | ✅ **WIRED** | Consommé `@c:/Workspace/solana-arb/src/main.rs:359` via `config.solver.mip_time_limit` | Actif (50 ms deadline) |
| `tropical_top1_fallback` | `arb-solver` | 2 | ✅ **WIRED (via timeout)** | Fallback automatique sur timeout | Actif |
| `C1` buffer mpsc 32 768 | `arb-config` | — | ✅ **WIRED** | Tous les `config*.toml` updatés | Actif |
| Slipstream QUIC leg (P3.5) | `arb-network` | 3 | 🟡 **DORMANT** | `SlipstreamClient::new(...)` + `submit()` à invoquer depuis `main.rs` | `send_transaction` direct (comportement antérieur identique) |
| Slipstream Jito leg (P3.5-bis) | `arb-network` | 4 | 🟡 **DORMANT** | `SlipstreamClient::with_jito(...)` | idem |
| `AltManager` (P3.3) | `arb-executor` | 14 | 🟡 **DORMANT** | `AltManager::new()` + `should_use_alt()` avant `build_tx_plan` | TX plat, pas d'ALT |
| `FlashloanRouter` (P3.8b) | `arb-executor` | 7 | 🟡 **DORMANT** | `router.pick()` au lieu de `KaminoFlashAccounts` direct | 100 % Kamino |
| `SolendProvider` (P3.8) | `arb-executor` | 6 | 🟡 **DORMANT** | Passé par le router | Jamais utilisé |

## Pourquoi DORMANT ≠ DÉGRADATION

Tous les modules "dormants" sont **des additifs pur** :

- `main.rs` ne les importe **pas**. Le binaire release ne les code-signe pas
  dans un chemin critique. `LTO=fat` les supprime totalement du `.text`
  de prod via dead-code-elim (vérifiable avec `cargo asm` ou
  `llvm-nm --defined-only target/release/solana-arb | grep alt_manager`).
- Le comportement de `main.rs` est **strictement identique** à avant la
  session : Kamino 9 bps flashloan, `send_transaction` Jito direct, TX
  plat sans ALT. Zéro risque de régression.
- Les modules dormants sont **gated par leur `pub` API** : invisibles aux
  utilisateurs tant que `main.rs` ne les consomme pas.

## Commentaires documentaires dans le code

Les modules signalent eux-mêmes leur état de dormance :

- `@c:/Workspace/solana-arb/crates/arb-executor/src/flashloan.rs:39-41`
  `// * Solend has not been wired into the main pipeline yet. This module`
  `//   is dormant until FlashloanRouter (P3.8b) is consumed by src/main.rs.`
  `//   Until then the default is strictly Kamino.`
- `@c:/Workspace/solana-arb/crates/arb-network/src/slipstream.rs:18-22`
  `// # No-degradation guarantee`
  `// SlipstreamClient does NOT replace the existing jito_submitter.rs;`
  `// it simply orchestrates leg attempts.`

## Scan orphans réalisés (grep workspace)

| Pattern | Résultat |
|---|---|
| `todo!()` dans crates/**/src | **0** |
| `unimplemented!()` dans crates/**/src | **0** |
| `panic!("not yet…")` dans crates/**/src | **0** |
| `HACK` / `DEGRAD` / `RELAX` / `FIXME critical` | **0** (4 commentaires "degraded" = design docs, cf. `STATUS.md`) |
| Fonction `pub` non réexportée sur crate où elle est définie | **0** (fix ce soir: `FlashloanRouter`, `ProviderStats`, `ScoreWeights` ajoutés au `pub use`) |
| Warning `cargo check --workspace` | **0** |

## Plan de câblage demain (dans l'ordre)

1. **J0** : Slipstream comme pipeline de submission dans `main.rs` — remplace
   `send_transaction` direct par `SlipstreamClient::submit()`. Bénéfice
   immédiat : fallback QUIC → HTTPS → Jito au lieu d'une seule ligne de
   défense. Couverture : tous les tests slipstream passent déjà.
2. **J1** : `AltManager` dans `build_production_instructions` quand
   `estimate_tx_size_no_alt(...) > 1232`. Gate : `should_use_alt()` renvoie
   `true`. Initialement `stub` mode → `real` dès que `feature = "solana"`.
3. **J2** : `FlashloanRouter` dans `tx_builder` — remplace l'appel direct
   à `kamino_flash::build_accounts`. Registration des 2 providers au boot,
   `router.update_stats()` à chaque tx confirmée.

Chaque étape : *un* commit, tests verts obligatoires avant push.

## Commandes de vérification (reproductibles)

```bash
# Sur Frankfurt
source $HOME/.cargo/env
cd /opt/solana-arb

# 1. Compile sans warning
cargo check --workspace                 # CHECK_EXIT=0 attendu

# 2. Tests complets
cargo test --workspace --lib            # 338 PASS
cargo test --workspace --tests          # 154 PASS
# Total 492 PASS / 0 FAIL attendu

# 3. Vérifier que les modules dormants ne polluent pas le binaire
cargo build --release
ls -lh target/release/solana-arb
# attendu : < 40 MB (LTO strip)
```
