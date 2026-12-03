# Documentation Index (`solana-arb` — `2026-12-03`, `main @ 2687cb7`)

> **Current Posture (`2026-12-03`):** **`GO PRODUCTION VALIDÉ` (Code, Zero-Alloc HiGHS C-API `3–19 µs`, Live Direct-CPI Hardening, Triple-Verified V0/ALT Wire & eRPC 1M-Credit Guard) · `GO CANARY SÉQUENCÉ` (`0.50 SOL` Wallet / `2.00 SOL` Flash $\to$ `2.00 SOL` / `28.48 SOL` Flash).**
> Canonical GitHub showcase: [`../README.md`](../README.md) · **Latest Quant, HiGHS & Live-Hardening Spec (`2687cb7`)**: [`QUANT_AUDIT_AND_ALT_SPEC_2026-12-03.md`](QUANT_AUDIT_AND_ALT_SPEC_2026-12-03.md) · Crate/runtime internals: [`ARCHITECTURE.md`](ARCHITECTURE.md) · Release ledger: [`../CHANGELOG.md`](../CHANGELOG.md) · E2E certification & Monte Carlo sign-off: [`GO_PRODUCTION_VERDICT_2026-11-27.md`](GO_PRODUCTION_VERDICT_2026-11-27.md). Prior Frankfurt hosts are decommissioned (`0` active processes, `11/11` profiles enforce `dry_run = true`).

---

## 1. Authoritative Production & Certification Documents

| Document | Scope | Audience |
|---|---|---|
| [`../README.md`](../README.md) | Tier-1 institutional showcase: SVG blueprints (`hero`, `architecture`, `latency/MC`, `v0-alt-wire`), KaTeX math, Zero-Alloc HiGHS + `0-1` Clique (`3–19 µs`), V0/ALT formula, `[CREDIT-GUARD]`, DEX matrix, `844 / 814` suite & Canary governance | Institutional reviewers, quant & Rust engineers |
| [`QUANT_AUDIT_AND_ALT_SPEC_2026-12-03.md`](QUANT_AUDIT_AND_ALT_SPEC_2026-12-03.md) | **Canonical `2687cb7` + `74f68d8` + `ed333e0` Spec (FR)**: Live-Readiness Proof Suite (`9/9`), Zero-Alloc `HighsEngine` C-API + `0-1` Set-Packing Clique (`10/10`), 5-Axis Quant & Triple-Agent V0/ALT `0`-byte wire derivation (`12/12`), Agave `64` locks & eRPC `1M`-credit guard | Quant traders, Rust execution & protocol engineers |
| [`GO_PRODUCTION_VERDICT_2026-11-27.md`](GO_PRODUCTION_VERDICT_2026-11-27.md) | Foundational Stream 1–4 audit (`+ 2026-12-03 Addendum`): Bug Class A/B/C surgical fixes, `1,000`-tick E2E latency (`p99 = 50.05 ms`), `100,000`-day Monte Carlo & 7 Canary promotion gates | Release gatekeepers, capital allocators, operators |
| [`ARCHITECTURE.md`](ARCHITECTURE.md) | `13`-package workspace DAG, 12-crate internals, Linux `arb-rt` boot isolation, watermarked `AccountStore`, V0/ALT wire engine, eRPC `1M`-credit guard & Direct-CPI contracts | Core Rust contributors |
| [`../CHANGELOG.md`](../CHANGELOG.md) | Reverse-chronological release engineering ledger (`bda165c` $\to$ `2687cb7`) with verified test score progression (`623` $\to$ `844`) | Maintainers & release auditors |
| [`REAL_WORLD_TEST_PLAYBOOK.md`](REAL_WORLD_TEST_PLAYBOOK.md) | Turnkey **Phase In-Simple** Linux colocation playbook: Quant pre-check, Test A (`10k`-slot Substreams + `replay --exact`), Test B (`Surfpool` + `min_return` revert), Test C (`config_shadow_frankfurt.toml` + `[CREDIT-GUARD]`) | Operators running zero-risk real-world qualification |
| [`VIABILITY.md`](VIABILITY.md) | Economic viability methodology, phantom-mechanism taxonomy (Type-I bang-bang & Type-II mixed-vintage) & honest limits of single-tape Optuna bounds | Quant researchers & risk oversight |
| [`PALLAS_EXECUTION_MATRIX.md`](PALLAS_EXECUTION_MATRIX.md) | OKX Pallas `:8080`/`:9100` staging architecture, `swap_tob_v3` Borsh audit & empirical Gate T1 checklist | Execution & infra engineers |
| [`../RUNBOOK.md`](../RUNBOOK.md) | Modernized `2026-12-03` operational runbook: Linux colocation preflight, `{ENV_VAR}` provisioning, eRPC `1M`-credit rules, kill+verify procedure & restic recovery | On-call operators |
| [`../STATUS.md`](../STATUS.md) | Reverse-chronological engineering session ledger (historical entries preserved verbatim) | Audit trail & handoff |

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
