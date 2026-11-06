# docs/ — Index (2026-11-06 — ACTIVE, direct-CPI milestone)

> **▶ ACTIVE 2026-11-06 (evening)** — execution layer replaced + proven
> on fork; market-truth replay running on host `185.191.119.28`;
> resume via [`RUNBOOK.md`](../RUNBOOK.md), decision gates in
> [`VIABILITY.md`](VIABILITY.md), session recap in
> [`2026-11-06_MILESTONE_DIRECT_CPI.md`](2026-11-06_MILESTONE_DIRECT_CPI.md).

> **Current state** — eRPC.global (Geyser + edge RPC) + BlockRazor primary +
> Jito fallback. **AllenHark/Slipstream fully excised** (vendor docs archived
> under `archive/2026-11-05_allenhark/`). **OKX swap router dead on mainnet →
> `dex_cpi/` direct venue CPI: 5/5 venues swap-proven on fork, full
> borrow→swaps→repay cycle landed `5ZMiTZtFJ…`.** Optuna campaign locked
> model `arb_pareto` t#23 (`calibration/VERDICT.txt`), params
> `~/optuna/WINNER_params.json` on host. Wallet
> `Exxw4d1vMsWAd7wqBPVZkfP3PnWv68m23cqXysaWhcEB`, keypair `~/poc_kp.json`.
> Secrets **provisioned** on the host (`/home/ubuntu/secrets.env`, 600).
> Open question: executable-edge frequency → replay `--exact` on holdout.
> Canonical overview: `README.md`; engineering internals: `ARCHITECTURE.md`.
>
> *April-2026 entries below (`WHITEPAPER_2026-04-28`, soak reports, wiring
> plans) describe the pre-migration AllenHark/Slipstream build — kept for
> provenance; treat their vendor/infra sections as historical.*

## 2026-11-06 — Pause & PoC

| Doc | Purpose | When to read |
|---|---|---|
| [2026-11-06_MILESTONE_DIRECT_CPI.md](2026-11-06_MILESTONE_DIRECT_CPI.md) | **Session milestone — direct-CPI execution** — OKX router dead → 5 venues direct CPI proven on fork, full flash cycle landed, revert tests passed; consolidated numbers, what's NOT proven, resume actions | FIRST file on resume after a long pause; the complete account of this session |
| [`../RUNBOOK.md`](../RUNBOOK.md) | **Operations runbook** — state snapshot, secrets inventory, kill procedure (mandatory first/last step), credit rules, resume checklist, monitoring, pitfalls index | First file to open on resume; before and after every server session |
| [SURFPOOL_POC.md](SURFPOOL_POC.md) | **Fork PoC report** — surfpool mainnet-fork run: real Geyser ingestion → gates (1,500+ correct NOGOs) → fork simulate/submit, lamport-exact landing; honest limits (no arb TX landed, phantom dominance) + reproduction procedure | Before rerunning the fork PoC or judging execution readiness |
| [VIABILITY.md](VIABILITY.md) | **Viability decision gates** — the numbered gates that decide whether paid compute (EPYC 5M campaign, canary SOL, edge credits) is justified | BEFORE spending any compute on resume; before provisioning hardware |
| [BLOCKERS.md](BLOCKERS.md) | **The real blockers, by fatality** — physics (adverse selection, spot≠executable, non-atomic observation, competition) vs model (bang-bang sizing, no runner-up retry, no adversary in replay) vs economics (metered observability) vs engineering debt — plus what is NOT a blocker | The sharpest read on where the project actually stands; before any resume decision |
| [2026-11-06_INCIDENT_REPORT.md](2026-11-06_INCIDENT_REPORT.md) | **Credit incident post-mortem** — ~29M edge credits burned; synthetic blockhash→skipPreflight quirk; fork datasource death on quota; orphan-process risk; GP/torch; timeout-env ordering | Before any campaign touching the eRPC edge or forking |
| [EXTERNAL_REPOS_AUDIT.md](EXTERNAL_REPOS_AUDIT.md) | **External repos audit (9-agent source-level)** — which repos give protocol-exact executable quotes for the B1 sizing fix: solroute (vendor), solana-clmm-raydium v0.3 (cargo dep), orca_whirlpools_core =1.0.4 (license trap ≥1.0.5), Meteora commons port + litesvm diff-test pattern, CPMM program source, adversary fingerprints catalog, license map | Before writing any exact-quote code; the concrete B1 implementation recipe |
| [ENGINEER_BRIEFING.md](ENGINEER_BRIEFING.md) | **New-engineer handoff** — proven state, the 3 walls, surgical sprint scope (aux-store, arb-quote-exact, concave resize, litesvm fixtures, replay experiments), traps list, measurable success criteria, environment | First file given to any engineer touching the codebase — prevents scope creep into refactoring what already works |

## Active (read me first)

| Doc | Purpose | When to read |
|---|---|---|
| [WHITEPAPER_2026-04-28.md](WHITEPAPER_2026-04-28.md) | **🏛️ Institutional architecture whitepaper (≈3 800 words + 2 annexes)**: executive summary, theoretical foundations (max-plus algebra, MILP, atomic flash loans), system topology, performance gates, operational track record, **real expansion possibilities (The Graph Token API + Substreams, scaling, strategy, compliance)**. **Annexe A** = technical anchors (complexity, benchmarks, config, code paths, tests, references, bug catalogue, recovery). **Annexe B** = ≈18 mermaid diagrams (components, deployment, sequences, state machines, class diagram, decision flowcharts, tropical algebra). MIT-grade narrative + visual + technical appendix. | Sharing with investors, CTOs, peer reviewers, new institutional partners, **or onboarding any new contributor**. |
| [PHASE_H_SESSION_RECAP_2026-04-27.md](../PHASE_H_SESSION_RECAP_2026-04-27.md) | **�️ Phase H closing report**: G1 / H-2c / H-3 / H-4 / H-5 fixes catalogue, soak 30 min metrics (0 errors, 291 cycles), files modified, resume plan for tomorrow (`aws ec2 start-instances` + `nohup ./target/release/solana-arb …`). Wallet funding instruction. | Before relaunching the bot or auditing the Phase H delta. |
| [SOAK_6H_GPRIME_REPORT.md](SOAK_6H_GPRIME_REPORT.md) | **🛡️ Phase G' airworthiness certificate**: 6h soak on Frankfurt RT post-TR2/FL5/GR1 — leak-free (+2.7 MB/h), 0 panic, 0 ERROR, FL5 proven (0 fallback vs 1017 pre-G'). Identified the 4 P0 that became Phase H. | After the whitepaper, before reopening the Phase H delta. |
| [SOAK_24H_T1H40_FINDINGS.md](SOAK_24H_T1H40_FINDINGS.md) | **Deep analysis du soak 24h T+1h40min (pré-G')** : 5 blockers initiaux identifiés (TR2 overflow log-rate 1.18e122%, TR3 tropical scan 5ms→10s, G1 PoolInfo 0%, GR1 gRPC drop 80%, FL5 router never picks). Statut G' fixes : TR2 ✅, FL5 ✅, GR1 ✅ (drain à câbler), G1 + TR3 défer Phase H. | Contexte historique des findings pré-G'. |
| [ARCHITECTURE.md](ARCHITECTURE.md) | **Cartographie système complète** : workspace 11 crates, dataflow boot+hot loop, structures clés, configs, observabilité, sécurité. Source de vérité topologie. | Avant toute modification cross-crate ou audit. |
| [TRADING_FLOW.md](TRADING_FLOW.md) | **UML / Mermaid** : 7 diagrammes runtime focalisés (sequence E2E, state Slipstream+breaker, gRPC watchdog, FlashloanRouter scoring, ALT lifecycle, kill-switch, build/sign pipeline, risk + rate-limit, observability) + 2 nouveaux diagrammes Phase H (G1 expansion, H-5 pre-flight). **Pour la vue institutionnelle complète (≈18 diagrammes), voir `WHITEPAPER_2026-04-28.md` Annexe B.** | Pour comprendre la sémantique runtime d'un cycle ; le whitepaper Annexe B donne en plus la cartographie statique, les state machines, le modèle de données et l'algèbre tropicale. |
| [REPO_TREE.md](REPO_TREE.md) | **Arborescence annotée** : top-level layout, crate-by-crate breakdown avec rôle de chaque fichier, configs, layout Frankfurt RT remote. | Onboarding nouveau contributeur ou audit fichier-par-fichier. |
| [DRYRUN_ROADMAP.md](DRYRUN_ROADMAP.md) | Feuille de route JX/M1 → dry-run E2E. Pipeline cible, 5 sous-milestones, matrice de risques, gates. | Reprise dry-run / debug pipeline. |
| [WIRING_PLAN_J0_J1_J2.md](WIRING_PLAN_J0_J1_J2.md) | Plan initial (session 24/04 matin). **~70% obsolète** depuis les livraisons session : garde la cartographie mais les diffs sont dépassés par les commits J2-M/J0-M/J1-M/J0-M/J1-E/M1+M2/J2-E/JX/M1. Référence historique. | Contexte de départ. |
| [THEGRAPH_ECOSYSTEM_AUDIT.md](THEGRAPH_ECOSYSTEM_AUDIT.md) | **Audit ultra profond The Graph ecosystem complet (v2)** : 7 produits distincts (Subgraphs, Substreams, Token API, Graph Node, Firehose, Hypergraph, AI Suite MCP), latences réelles vs Yellowstone, **Token API REST = fruit bas 2 h POC**, phase P7 restructurée | Avant toute évaluation The Graph / décision infra analytics |
| [SUBSTREAMS_AUDIT.md](SUBSTREAMS_AUDIT.md) | Pointeur redirection vers `THEGRAPH_ECOSYSTEM_AUDIT.md` | Référencé par anciens docs |
| [WIRING_AUDIT.md](WIRING_AUDIT.md) | État de câblage de chaque nouveau module dans `main.rs` (snapshot 21 avril) | Pour lecture rapide quels modules sont dormants |
| [p42_flash_loan_validation.md](p42_flash_loan_validation.md) | Les 4 couches Kamino validées (blocage AH8 — obsolète, vendor mort) | Reprise P4.2 |
| [p37b_bench_results.md](p37b_bench_results.md) | MILP vs tropical — chiffres Frankfurt | Avant de toucher aux budgets latence |
| [p46_cyclictest_results.md](p46_cyclictest_results.md) | Kernel RT jitter 60 s cyclictest | Debug kernel / SLO G4 |
| [archive/2026-11-05_allenhark/](archive/2026-11-05_allenhark/) | Docs vendor AllenHark gelés (colocation, ticket gRPC, request AH8, doc officielle) | Référence historique uniquement |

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

## Pour reprendre la session (post-2026-11-05)

> **Superseded by [`../RUNBOOK.md`](../RUNBOOK.md) (2026-11-06)** — secrets
> are now provisioned; the authoritative resume checklist, kill procedure
> and viability gates live there. Kept below for provenance.

1. ~~**Provisioner les secrets**~~ — fait le 2026-11-06 :
   `/home/ubuntu/secrets.env` (600) contient `ERPC_API_KEY`,
   `ERPC_EDGE_KEY`, `BLOCKRAZOR_API_KEY` ; payer `/etc/solana-arb/keypair.json`.
2. SSH : `ssh -i ~/.ssh/fra_server ubuntu@82.24.88.202` — repo `/home/ubuntu/solana-arb`
   (sync via git bundle ; fetch HTTPS sans credentials sur le serveur).
3. Binaire : `/home/ubuntu/solana-arb/target/release/solana-arb config_live5.toml`
   (build : `/home/ubuntu/.cargo/bin/cargo build --release --features solana`).
4. Après secrets → boot dry-run → grep `Geyser stream`/`cycles_selected` → canary
   1 TX contrôlée → landing rate mesuré avant tout scale.
5. Modèle verrouillé : `calibration/VERDICT.txt` + `WINNER_params.json` —
   ne pas recalibrer sans refaire un holdout propre.

### Pour reprendre une vieille session (≤ 24 avril 2026)

L'ancien plan reste consigné dans `WIRING_PLAN_J0_J1_J2.md` et l'archive `docs/archive/2026-04-20/`,
mais ne plus s'y référer pour la reprise courante — toute la matière vivante est centralisée
dans le whitepaper et le `PHASE_H_SESSION_RECAP_2026-04-27.md`.

## Règles de discipline (rappel permanent)

- **Robustesse > vitesse**. Zéro dégradation du pipeline HFT live.
- **Aucune modif code** dans `crates/**/src/**.rs` ou `src/main.rs` sans :
  1. Lecture préalable du plan WIRING dans la doc correspondante.
  2. Validation explicite de l'utilisateur.
  3. `cargo check --workspace` EXIT 0 + `cargo test --workspace --lib --tests` baseline maintenue avant commit.
  4. `cargo check -p solana-arb --features arb-executor/solana` EXIT 0 (depuis FX `8bf0f62`).
- **1 commit atomique par J** (pas plus, pas moins) → revert granulaire garanti.
- **Phase P7 Substreams** : toujours en silo parallèle `backtest/` hors workspace prod. Jamais dans `[workspace]` Rust principal.
