# 📦 Archive documentaire — Solana DEX Arbitrage Bot

Les fichiers `.md` rangés ici ont été **retirés de la racine** du workspace le **2026-04-21** pour réduire la confusion. Ils restent consultables mais **ne sont plus des sources actives**.

## Sources actives (à la racine)

| Fichier | Rôle |
|---|---|
| `../ROADMAP.md` | **Source de vérité unique** (phases, compteurs, backlog) |
| `../STATUS.md` | Journal chronologique des sessions |
| `../Relay Service.md` | Credentials AllenHark Relay actifs |
| `../allenhark_documentation.md` | Doc vendor AllenHark (copie officielle) |
| `../jito_documentation.md` | Doc vendor Jito (copie officielle) |

## Archive 2026-04-20/

Toutes les notes de travail jusqu'à la session du 2026-04-20 incluse. Les faits techniques ont été absorbés dans `ROADMAP.md` et `STATUS.md`.

### Pré-restructuration (13–14 avril 2026)

| Fichier | Sujet |
|---|---|
| `ARCHITECTURE_MODULES.md` | Décomposition crates initiale |
| `ARCHITECTURE_UML.md` | Diagrammes UML (tests 282/282 à l'époque) |
| `PROCESS_ASSEMBLAGE.md` | Notes assemblage pipeline |
| `STRATEGIC_INTEL.md` | Renseignements intégration DEX Router / Kamino |
| `AUDIT_PART1.md` / `AUDIT_PART2.md` / `AUDIT_PART3.md` | Audit ligne-par-ligne en 3 volets |
| `AUDIT_REAL_WORLD.md` | Verdict pré-production initial |
| `ROADMAP_FIXES.md` | Pre-draft de la roadmap |

### Session pré-Frankfurt (19 avril 2026, baseline 364 tests)

| Fichier | Sujet |
|---|---|
| `ETAT_COMPLET.md` | Snapshot architecture + TODO B1-B5/H1-H8 |
| `NO_DEGRADATION_REPORT.md` | Check additivité session |
| `TASK_BOARD.md` | 44 tâches trackées |
| `FRANKFURT_DEPLOY_GUIDE.md` | Guide RHEL (remplacé par Ubuntu RT) |
| `PROGRESS_SUMMARY.md` | Bilan Phase 1 & 2 |
| `AUDIT_FINAL_100_POINTS.md` | Checklist clôture |
| `AUDIT_EXECUTION_19AVRIL.md` | Rapport d'exécution audit |

### Sprint build Frankfurt (20 avril 2026)

| Fichier | Sujet |
|---|---|
| `PRE_BUILD_VERIFICATION_REPORT.md` | Vérification pré-`cargo build` |
| `CODE_ANALYSIS_COMPLETE_20AVRIL.md` | Analyse no-dégradation |
| `PLAN_TRAVAIL_DEMAIN.md` | Plan 20 avril (exécuté à ~80 %) |
| `SESSION_HANDOFF.md` | Handoff de session (364 tests, dépassé) |
| `CORRECTION_REPORT_20AVRIL.md` | Corrections doc commande build |
| `BUILD_STATUS_20AVRIL.md` | Statut build 16h10 |
| `BUILD_PROGRESS_16H20.md` | Progression build 16h20 |
| `ACCESS_VERIFICATION_20AVRIL.md` | Vérification accès SSH (ex-`Frankfurt_Ubuntu_RT/`) |

## Comment supprimer définitivement

Si tout ce contenu est inutile, un simple :

```powershell
Remove-Item -Recurse -Force C:\Workspace\solana-arb\docs\archive
```

efface l'intégralité de l'archive.

## Références internes dans le code

Trois docstrings Rust pointaient historiquement vers `ARCHITECTURE_MODULES.md` et `STRATEGIC_INTEL.md`. Elles ont été mises à jour le 2026-04-21 pour pointer vers ce dossier d'archive (voir `crates/arb-math/src/lib.rs`, `crates/arb-executor/src/tx_builder.rs`, `crates/arb-executor/src/dex_router_cpi.rs`).
