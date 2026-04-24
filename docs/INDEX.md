# docs/ — Index (2026-04-24)

## Active (read me first)

| Doc | Purpose | When to read |
|---|---|---|
| [WIRING_PLAN_J0_J1_J2.md](WIRING_PLAN_J0_J1_J2.md) | **Plan de wire-up détaillé avec diffs ligne-à-ligne** (J0 Slipstream, J1 ALT, J2 FlashloanRouter), scope M vs E, risques, tests à ajouter | **Avant toute modif de `main.rs` / `tx_builder.rs` / `tx_compiler.rs`** |
| [THEGRAPH_ECOSYSTEM_AUDIT.md](THEGRAPH_ECOSYSTEM_AUDIT.md) | **Audit ultra profond The Graph ecosystem complet (v2)** : 7 produits distincts (Subgraphs, Substreams, Token API, Graph Node, Firehose, Hypergraph, AI Suite MCP), latences réelles vs Yellowstone, **Token API REST = fruit bas 2 h POC**, phase P7 restructurée | Avant toute évaluation The Graph / décision infra analytics |
| [SUBSTREAMS_AUDIT.md](SUBSTREAMS_AUDIT.md) | Pointeur redirection vers `THEGRAPH_ECOSYSTEM_AUDIT.md` | Référencé par anciens docs |
| [WIRING_AUDIT.md](WIRING_AUDIT.md) | État de câblage de chaque nouveau module dans `main.rs` (snapshot 21 avril) | Pour lecture rapide quels modules sont dormants |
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

## Pour reprendre la session après 24 avril 2026

1. Lire la **première** entrée de `STATUS.md` (la plus récente — 24 avril 12:50 UTC+2).
2. Lire la section `## Next 24 h` de `ROADMAP.md` (priorité J2-M).
3. Lire **`WIRING_PLAN_J0_J1_J2.md`** pour comprendre les diffs exacts prévus avant toute modif de code.
4. Si intérêt The Graph/analytics → lire `THEGRAPH_ECOSYSTEM_AUDIT.md` (v2, 7 produits, verdict : Token API REST = fruit bas 2 h POC ; Substreams uniquement si Token API limitant ; phase P7 offline, jamais dans le chemin critique live).
5. Vérifier l'état AllenHark AH8 (Discord + email) :
   - Si répondu → payer $49, whitelist IP, lancer P4.2 mainnet-sim 10 loops.
   - Sinon → attaquer **J2-M FlashloanRouter** (priorité utilisateur 24 avril) — voir section `Plan de câblage (révisé 24/04)` de `ROADMAP.md`.

## Règles de discipline (rappel permanent)

- **Robustesse > vitesse**. Zéro dégradation du pipeline HFT live.
- **Aucune modif code** dans `crates/**/src/**.rs` ou `src/main.rs` sans :
  1. Lecture préalable du plan WIRING dans la doc correspondante.
  2. Validation explicite de l'utilisateur.
  3. `cargo check --workspace` EXIT 0 + `cargo test --workspace` tous verts avant commit.
- **Phase P7 Substreams** : toujours en silo parallèle `backtest/` hors workspace prod. Jamais dans `[workspace]` Rust principal.
