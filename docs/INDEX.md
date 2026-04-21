# docs/ — Index (2026-04-21)

## Active (read me first)

| Doc | Purpose | When to read |
|---|---|---|
| [WIRING_AUDIT.md](WIRING_AUDIT.md) | État de câblage de chaque nouveau module dans `main.rs` | Avant de wire un module dormant |
| [p42_flash_loan_validation.md](p42_flash_loan_validation.md) | Les 4 couches Kamino validées + blocage AH8 | Reprise P4.2 |
| [allenhark_ah8_request.md](allenhark_ah8_request.md) | Template Discord pour demander le RPC AH8 | Lancer la demande AH8 |
| [p37b_bench_results.md](p37b_bench_results.md) | MILP vs tropical — chiffres Frankfurt | Avant de toucher aux budgets latence |
| [p46_cyclictest_results.md](p46_cyclictest_results.md) | Kernel RT jitter 60 s cyclictest | Debug kernel / SLO G4 |
| [ALLENHARK_COLOCATION_FRANKFURT.md](ALLENHARK_COLOCATION_FRANKFURT.md) | Doc colocation Frankfurt (reprise 20 avril) | Si changement d'infra |

## Archived

[archive/2026-04-20/](archive/2026-04-20/) — 24 fichiers historiques issus
de la session du 19-20 avril 2026 (audit, architecture, build progress).
Conservés pour traçabilité, **ne pas lire** pour la reprise ; tout ce qui
est actuel est dans la racine `docs/` + `STATUS.md` + `ROADMAP.md`.

## Convention de nommage

- `STATUS.md` (racine) → journal chronologique inverse. Chaque entrée =
  une session de travail. Ne jamais éditer une ancienne entrée.
- `ROADMAP.md` (racine) → source de vérité des gates, SLO, critical path.
- `docs/<short>.md` → docs *actives* (vivantes). Peuvent être éditées.
- `docs/archive/<date>/<FILE>.md` → docs *figées* (snapshots). Read-only.

## Pour reprendre la session du 22 avril 2026

1. Lire la **première** entrée de `STATUS.md` (la plus récente).
2. Lire la section `# Next 24 h` de `ROADMAP.md`.
3. Consulter `WIRING_AUDIT.md` pour savoir quels modules sont prêts-mais-dormants.
4. Vérifier l'état AllenHark AH8 (Discord + email) :
   - Si répondu → lancer P4.2 mainnet sim.
   - Sinon → attaquer J0 wire Slipstream (voir roadmap).
