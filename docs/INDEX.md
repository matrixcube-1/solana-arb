# Documentation Index (`solana-arb` — `2026-11-27`)

> **Current Posture (`2026-11-27`):** **`GO PRODUCTION VALIDÉ` (Code, Formulas & Atomic Safety) · `GO CANARY SÉQUENCÉ` (`0.50 SOL` Wallet / `2.00 SOL` Flash $\to$ `2.00 SOL` / `28.48 SOL` Flash).**
> Canonical landing overview: [`../README.md`](../README.md) · Crate/runtime internals: [`ARCHITECTURE.md`](ARCHITECTURE.md) · Official verification & Monte Carlo sign-off: [`GO_PRODUCTION_VERDICT_2026-11-27.md`](GO_PRODUCTION_VERDICT_2026-11-27.md). Prior Frankfurt hosts are decommissioned (`0` active processes, `dry_run = true` across all profiles).

---

## 1. Authoritative Production & Certification Documents

| Document | Scope | Audience |
|---|---|---|
| [`../README.md`](../README.md) | MIT-grade master overview, SVG blueprints, KaTeX math, DEX matrix, build/test commands & invariants | Institutional reviewers, quant & Rust engineers |
| [`GO_PRODUCTION_VERDICT_2026-11-27.md`](GO_PRODUCTION_VERDICT_2026-11-27.md) | Complete Stream 1–4 audit: Bug Class A/B/C mathematical fixes, Cargo scoreboard, `1,000`-tick E2E latency proof (`p99 = 50.05 ms`), `100,000`-day Monte Carlo & Canary promotion gates | Release gatekeepers, capital allocators, operators |
| [`REAL_WORLD_TEST_PLAYBOOK.md`](REAL_WORLD_TEST_PLAYBOOK.md) | Turnkey **Phase In-Simple** validation guide: Test A (`10k`-slot Substreams + `replay --exact`), Test B (`Surfpool` mainnet-fork + `min_return` revert), Test C (Frankfurt `config_shadow_frankfurt.toml` soak) | Operators running zero-risk real-world qualification |
| [`ARCHITECTURE.md`](ARCHITECTURE.md) | `13`-package workspace DAG, crate APIs, Linux `arb-rt` boot isolation, watermarked `AccountStore`, direct-CPI layouts & concurrency locks | Core Rust contributors |
| [`VIABILITY.md`](VIABILITY.md) | Economic viability methodology, phantom-mechanism taxonomy (Type-I bang-bang & Type-II mixed-vintage) & honest limits of single-tape Optuna bounds | Quant researchers & risk oversight |
| [`PALLAS_EXECUTION_MATRIX.md`](PALLAS_EXECUTION_MATRIX.md) | OKX Pallas `:8080`/`:9100` staging architecture, `swap_tob_v3` Borsh audit & empirical Gate T1 checklist | Execution & infra engineers |
| [`../RUNBOOK.md`](../RUNBOOK.md) | Operational procedures: emergency kill-switch, secret env provisioning (`{ENV_VAR}`), RPC credit discipline & Canary checklists | On-call operators |
| [`../STATUS.md`](../STATUS.md) | Reverse-chronological engineering session ledger (do not rewrite historical entries) | Audit trail & handoff |

---

## 2. Verification, Forensics & Engineering Audit Trail

| Document | Historical & Technical Content |
|---|---|
| [`AUDIT_REPORT_2026-11-26.md`](AUDIT_REPORT_2026-11-26.md) | Deep Phase A/B source-level findings catalog (`45/45` findings + `12/12` adversarial review items) |
| [`FINAL_STATE_2026-11-26.md`](FINAL_STATE_2026-11-26.md) | Phase B remediation closure snapshot & verification ledger |
| [`CONTINUATION_PLAN_2026-11-26.md`](CONTINUATION_PLAN_2026-11-26.md) | Sequenced roadmap through live Canary & Pallas Gate T1 |
| [`2026-11-06_MILESTONE_DIRECT_CPI.md`](2026-11-06_MILESTONE_DIRECT_CPI.md) | OKX router deprecation discovery $\to$ 5-venue direct CPI + Surfpool atomic flash cycle landing |
| [`2026-11-06_INCIDENT_REPORT.md`](2026-11-06_INCIDENT_REPORT.md) | Post-mortem of the legacy ~29M eRPC credit incident & telemetry mitigations (`vault_rpc_poller = false`, persistent `decimals_store.tsv`) |
| [`SURFPOOL_POC.md`](SURFPOOL_POC.md) | Surfpool mainnet-fork PoC procedures (`src/bin/poc_fork.rs`, `src/bin/poc_cpmm_swap.rs`) |
| [`p37b_bench_results.md`](p37b_bench_results.md) | Frankfurt release compute benchmark (`~2.60 ms` median MILP + tropical scan) |
| [`p46_cyclictest_results.md`](p46_cyclictest_results.md) | Linux `SCHED_FIFO` RT kernel jitter `cyclictest` SLA verification |
| [`BLOCKERS.md`](BLOCKERS.md) | Taxonomy of structural HFT blockers (latency competition, slot skew, bankroll sizing) |
| [`EXTERNAL_REPOS_AUDIT.md`](EXTERNAL_REPOS_AUDIT.md) | Reference audit behind `arb-quote-exact` integer curve implementations & license checks |
| [`ENGINEER_BRIEFING.md`](ENGINEER_BRIEFING.md) | Contributor onboarding brief & `AGENTS.md` build constraints |
| [`THEGRAPH_ECOSYSTEM_AUDIT.md`](THEGRAPH_ECOSYSTEM_AUDIT.md) | Substreams historical tape evaluation & Graph ecosystem comparison |
| [`REPO_TREE.md`](REPO_TREE.md) / [`TRADING_FLOW.md`](TRADING_FLOW.md) / [`WHITEPAPER_2026-04-28.md`](WHITEPAPER_2026-04-28.md) | Historical detailed module trees & pre-migration whitepaper kept for provenance |

---

## 3. Historical Archives (Read-Only)

- [`archive/2026-11-05_allenhark/`](archive/2026-11-05_allenhark/) — Frozen pre-migration AllenHark / Slipstream vendor documentation.
- [`archive/2026-04-20/`](archive/2026-04-20/) — Early April 2026 bootstrap logs & design drafts.
- [`soak_artifacts/`](soak_artifacts/) — Captured soak run artifacts retained for regression inspection.
