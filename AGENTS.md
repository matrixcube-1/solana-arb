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
  toujours passer **`CARGO_PROFILE_DEV_DEBUG=0`** et **`CARGO_INCREMENTAL=0`**
  sous Windows (évite la saturation PDB MSVC > 37 Go / erreur `LNK1318`) et
  utiliser **`call build_env.bat ...`** en cas de chaînage `cmd /c` :
  `cmd /c "set CARGO_TARGET_DIR=C:/arb-target&& set CARGO_PROFILE_DEV_DEBUG=0&& set CARGO_INCREMENTAL=0&& call build_env.bat cargo test --workspace --features solana --no-fail-fast"`
- Baseline certifiée (`main @ ed333e0`, `2026-12-03`) :
  - `cargo test --test quant_math_alt_audit --features solana` : **`12 / 12 PASS`**
  - `cargo test --workspace --features solana --no-fail-fast` : **`824 passed / 0 failed / 1 ignored`** (`39` cibles, `0` warning `rustc`)
  - `cargo test --workspace --no-fail-fast` : **`795 passed / 0 failed / 1 ignored`** (`36` cibles, `0` warning `rustc`)
- Note historique : `test_program_ids_count` (`arb-dex-parsers`, 6
  programmes souscrits, `METEORA_POOLS_PROGRAM` exclu volontairement) a
  été corrigé dans le commit `d133011` (`crates/arb-dex-parsers/src/lib.rs:243-245`)
  et doit passer.
- `cargo test --workspace` s'arrête au premier binaire en échec →
  utiliser `--no-fail-fast` pour le score complet.
- Le code `#[cfg(target_os = "linux")]` (ex. `crates/arb-rt`) n'est PAS
  compilé sous Windows : toute modif doit être relue contre les API réelles
  (nix 0.29, libc) et vérifiée par `cargo check` sur la cible Linux.
- `hot_loop::run` tourne dans `runtime.block_on` sur le thread main
  (`src/main.rs`) : l'épinglage `brain_cpu` + SCHED_FIFO du main via
  `arb_rt::init_rt` est ce qui rend la boucle chaude temps réel.
- `cargo test` ré-horodate `Cargo.lock` (retire source/checksum de
  autotools + protobuf-src) et `calibration/e2e_latency_emulation_report.json` :
  `git checkout -- Cargo.lock calibration/e2e_latency_emulation_report.json`
  avant commit si aucune dépendance n'a changé.
