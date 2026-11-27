# Instructions opérateur (permanentes)

- **Problème détecté → réparation directe.** Quand un problème est
  identifié et que la solution est connue, aller directement au fix.
  Pas d'explication préalable longue, pas d'attente de validation pour
  les réparations bornées. Rapporter le diagnostic et le fix ensemble,
  après coup.

## Build / test (Windows local)

- `CARGO_TARGET_DIR` hors OneDrive obligatoire (`C:/arb-target`) —
  l'attribut Read-only ré-appliqué par OneDrive casse `autocfg`.
- `build_env.bat` (gitignored) fournit Strawberry Perl + cmake +
  PROTOC + libclang sous `C:\Users\EVROSIS\tools\` (`strawberry\perl\bin`
  pour `openssl-sys` et `libclang\bin` pour `highs-sys` `bindgen`) :
  `cmd /c "set CARGO_TARGET_DIR=C:/arb-target&& build_env.bat cargo test --workspace"`
- Note historique : `test_program_ids_count` (`arb-dex-parsers`, 6
  programmes souscrits, `METEORA_POOLS_PROGRAM` exclu volontairement) a
  été corrigé dans le commit `d133011` (`crates/arb-dex-parsers/src/lib.rs:243-245`)
  et doit passer.
- `cargo test --workspace` s'arrête au premier binaire en échec →
  utiliser `--no-fail-fast` pour le score complet.
