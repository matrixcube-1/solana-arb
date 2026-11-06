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
  PROTOC + libclang : `cmd /c "set CARGO_TARGET_DIR=C:/arb-target&& build_env.bat cargo test --workspace"`
- Échec pré-existant connu : `test_program_ids_count` (attend 7,
  `all_program_ids()` retourne 6) — ne pas l'attribuer aux nouveaux
  commits sans investigation propre.
- `cargo test --workspace` s'arrête au premier binaire en échec →
  utiliser `--no-fail-fast` pour le score complet.
