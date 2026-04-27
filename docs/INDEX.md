# docs/ — Index (2026-04-27 — Phase G' closed, Phase H open)

## Active (read me first)

| Doc | Purpose | When to read |
|---|---|---|
| [SOAK_6H_GPRIME_REPORT.md](SOAK_6H_GPRIME_REPORT.md) | **🛡️ Certificat de navigabilité Phase G'** : soak 6h validé sur Frankfurt RT post-fixes TR2/FL5/GR1 — leak-free (+2.7 MB/h), 0 panic, 0 ERROR, FL5 prouvé (0 fallback vs 1017 pré-G'). 4 nouveaux blockers P0 identifiés (G1, TR3, TIP, ALT) → Phase H. | **Premier document à lire après un pull**, avant tout fix Phase H. |
| [SOAK_24H_T1H40_FINDINGS.md](SOAK_24H_T1H40_FINDINGS.md) | **Deep analysis du soak 24h T+1h40min (pré-G')** : 5 blockers initiaux identifiés (TR2 overflow log-rate 1.18e122%, TR3 tropical scan 5ms→10s, G1 PoolInfo 0%, GR1 gRPC drop 80%, FL5 router never picks). Statut G' fixes : TR2 ✅, FL5 ✅, GR1 ✅ (drain à câbler), G1 + TR3 défer Phase H. | Contexte historique des findings pré-G'. |
| [ARCHITECTURE.md](ARCHITECTURE.md) | **Cartographie système complète** : workspace 11 crates, dataflow boot+hot loop, structures clés, configs, observabilité, sécurité. Source de vérité topologie. | Avant toute modification cross-crate ou audit. |
| [TRADING_FLOW.md](TRADING_FLOW.md) | **UML / Mermaid** : 7 diagrammes (sequence E2E, state Slipstream+breaker, gRPC watchdog, FlashloanRouter scoring, ALT lifecycle, kill-switch, build/sign pipeline, risk + rate-limit, observability). | Pour comprendre la sémantique runtime d'un cycle. |
| [REPO_TREE.md](REPO_TREE.md) | **Arborescence annotée** : top-level layout, crate-by-crate breakdown avec rôle de chaque fichier, configs, layout Frankfurt RT remote. | Onboarding nouveau contributeur ou audit fichier-par-fichier. |
| [DRYRUN_ROADMAP.md](DRYRUN_ROADMAP.md) | Feuille de route JX/M1 → dry-run E2E. Pipeline cible, 5 sous-milestones, matrice de risques, gates. | Reprise dry-run / debug pipeline. |
| [WIRING_PLAN_J0_J1_J2.md](WIRING_PLAN_J0_J1_J2.md) | Plan initial (session 24/04 matin). **~70% obsolète** depuis les livraisons session : garde la cartographie mais les diffs sont dépassés par les commits J2-M/J0-M/J1-M/J0-M/J1-E/M1+M2/J2-E/JX/M1. Référence historique. | Contexte de départ. |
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

## Pour reprendre la session après 24 avril 2026 — 15:50 UTC+2

1. Lire la **première** entrée de `STATUS.md` (la plus récente — 24 avril 15:50 UTC+2 : **J2-M + FX + J1-M + J0-M livrés, 501 PASS**).
2. Lire la section `## Next 24 h` de `ROADMAP.md` (état post-session, priorités : **J0-E**, J2-E, J1-E, P7.1).
3. Si besoin de comprendre la stratégie initiale → `WIRING_PLAN_J0_J1_J2.md` (scope M déjà livré, scope E à venir).
4. Si intérêt The Graph/analytics → `THEGRAPH_ECOSYSTEM_AUDIT.md` (v4, 7 produits, verdict : Token API REST = fruit bas 3-4 h POC ; Substreams uniquement si Token API limitant).
5. Vérifier l'état AllenHark AH8 (Discord + email) :
   - Si répondu → payer $49, whitelist IP, lancer P4.2 mainnet-sim 10 loops, puis **J0-E** (validation live cascade Slipstream sous charge).
   - Sinon → attaquer **J2-E** (Solend flash loan module, ~6 h) ou **J1-E** (vrai ALT, ~6-8 h) ou **P7.1** (Token API POC, ~3-4 h).

## Règles de discipline (rappel permanent)

- **Robustesse > vitesse**. Zéro dégradation du pipeline HFT live.
- **Aucune modif code** dans `crates/**/src/**.rs` ou `src/main.rs` sans :
  1. Lecture préalable du plan WIRING dans la doc correspondante.
  2. Validation explicite de l'utilisateur.
  3. `cargo check --workspace` EXIT 0 + `cargo test --workspace --lib --tests` baseline maintenue avant commit.
  4. `cargo check -p solana-arb --features arb-executor/solana` EXIT 0 (depuis FX `8bf0f62`).
- **1 commit atomique par J** (pas plus, pas moins) → revert granulaire garanti.
- **Phase P7 Substreams** : toujours en silo parallèle `backtest/` hors workspace prod. Jamais dans `[workspace]` Rust principal.
