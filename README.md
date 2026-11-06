# solana-arb — Solana DEX arbitrage engine (HFT profile)

[![Tests](https://img.shields.io/badge/tests-623%20green%20(--features%20solana)-brightgreen)](#testing)
[![Model](https://img.shields.io/badge/model-locked%20(holdout%20verified)-brightgreen)](#calibration)
[![Ingest](https://img.shields.io/badge/ingest-eRPC.global%20Geyser-blue)](#market-data-plane)
[![Execute](https://img.shields.io/badge/executor-BlockRazor%20Frankfurt%20%2B%20Jito-blue)](#execution-plane)
[![License](https://img.shields.io/badge/license-private-red)](#)

> **Status 2026-11-06: PAUSED** — PoC fork done (see docs/SURFPOOL_POC.md), viability review in docs/VIABILITY.md, resume via RUNBOOK.md.

> **Single-process Solana arbitrage pipeline for colocated deployment.** Confirmed
> account updates stream in from **eRPC.global** (Yellowstone Geyser), DEX pool
> states feed a log-rate graph, a bounded DFS oracle enumerates SOL-closed cycles,
> a **HiGHS MILP** sizes and selects them, layered risk gates fail closed, and the
> atomic flash-loan transaction is submitted through **BlockRazor Frankfurt** with
> a signed **Jito** fallback.

> **Operational posture (2026-11-06 — PAUSED).** Model **locked** — Optuna
> winner `arb_pareto` t#23, holdout-verified on unseen tape
> (`calibration/VERDICT.txt`). Binary `release --features solana` deployed
> on the Frankfurt host (`82.24.88.202`, same metro as the eRPC far-point
> edge and BlockRazor endpoints). Provider credentials
> (`ERPC_API_KEY`, `ERPC_EDGE_KEY`, `BLOCKRAZOR_API_KEY`) provisioned in
> `/home/ubuntu/secrets.env` (600). Surfpool fork PoC done — plumbing
> proven, no arb TX landed (`docs/SURFPOOL_POC.md`); project paused pending
> `docs/VIABILITY.md` gates. Wallet `Exxw4d…WhcEB` funded 0.12 SOL,
> verified on-chain. Dry-run is safe by construction — no on-chain write
> path can fire.

---

## 1. Architecture

```mermaid
flowchart TB
    subgraph CHAIN["Solana mainnet"]
        LDR[Leader / validators]
        KAM["Kamino Lend<br/><i>flash borrow / repay</i>"]
    end

    subgraph ERPC["eRPC.global — far-point edge (Frankfurt)"]
        GY["Geyser gRPC (Yellowstone)<br/><i>confirmed account updates — pushed, no polling</i>"]
        EDGE["Edge JSON-RPC<br/><i>getMultipleAccounts · simulateTransaction<br/>getLatestBlockhash · getSignatureStatuses</i>"]
    end

    subgraph BOT["solana-arb — single process"]
        subgraph INGEST["Market-data plane (arb-network, arb-dex-parsers)"]
            PARSE["DEX account parsers<br/><i>Anchor discriminator gates<br/>Raydium V4/CLMM/CPMM · Orca Whirlpool<br/>Meteora DLMM · PumpSwap</i>"]
            VAULT["VaultTracker<br/><i>SPL vault → pool reserves<br/>via Geyser (zero RPC credits)</i>"]
            DECO["Decimals oracle<br/><i>edge batching, cached</i>"]
        end

        SNAP["SnapshotService (arb-graph)<br/>pools · vaults · tick-arrays · decimals"]
        GRAPH["Log-rate graph W<br/><i>max-plus semiring</i>"]
        DFS["find_simple_cycles DFS oracle (arb-tropical)<br/><i>direct edges only, SOL→…→SOL</i>"]
        MILP["HiGHS MILP (arb-solver)<br/><i>binary vars, latency budget 152 ms</i>"]
        GATE["Risk gates (arb-gate + hot_loop)<br/><i>stale/synth fail-closed · depth ·<br/>simulate_before_send · account-lock<br/>ALT size · revert-rate ceiling</i>"]
        EXECB["TX builder (arb-executor)<br/><i>CU limit+price → flash borrow →<br/>swaps → repay → Jito tip</i>"]
    end

    subgraph SUBMIT["Execution plane"]
        BR["BlockRazor Frankfurt (primary)<br/><i>sendTransaction + getTipAccounts<br/>3 TPS floor · health keep-alive</i>"]
        JTO["Jito sendTransaction (fallback)<br/><i>signed variant, revert protection</i>"]
    end

    CHAIN -->|account updates| GY --> PARSE --> SNAP
    EDGE -->|vault balances & decimals| VAULT
    EDGE --> DECO --> SNAP
    SNAP --> GRAPH --> DFS --> MILP --> GATE --> EXECB
    EXECB -->|"simulate gate (edge RPC)"| EDGE
    EXECB --> BR --> CHAIN
    BR -.->|primary failure| JTO --> CHAIN
    KAM <--> EXECB
```

**Single confirmed-state plane.** Market data flows through eRPC Geyser
account updates only — deterministic, authoritative. The optional eRPC
**Direct Shreds** pre-block feed was evaluated and **deliberately not
subscribed**: Monte-Carlo on the account tape put its residual value at
~$0.15–4/month (the `simulate_before_send` gate already covers the revert
surface it would have trimmed). The `shredstream_endpoint` TOML key is kept
as an inert, documented placeholder.

**Atomic transaction.** Every cycle compiles to one versioned transaction:
compute-budget ixs → Kamino flash borrow → router swap legs → flash repay →
Jito tip transfer. Revert is on-chain atomic and costs ~5 k lamports — the
tip inside the TX is never paid on failure.

---

## 2. Partners / infrastructure

| Role | Provider | Region | Facts (verified 2026-11-05) |
|---|---|---|---|
| Market data + RPC | **eRPC.global** (ELSOUL LABO B.V.) | `far-point` edge, Frankfurt | Yellowstone Geyser gRPC (push, no polling), edge JSON-RPC, Direct Shreds (not subscribed — see above), SWQoS staked lane, VPS/baremetal colo |
| TX submission (primary) | **BlockRazor** | Frankfurt (10 endpoints) | Leader-optimized routing via Jito + Harmonic + high-staked bandwidth; #1 Frankfurt DurableNonce benchmark (vs Temporal, Helius, Astralane); partners incl. Wintermute, Flow Traders |
| TX submission (fallback) | **Jito** direct | — | Signed `sendTransaction` with revert protection; fires only on primary failure |
| Flash liquidity | **Kamino Lend** | on-chain | `KLend2g3cP87f…` market `7u3HeH…5PfF`, 0.1 bp borrow fee |
| Chain | **Solana mainnet-beta** | — | Atomic SOL→…→SOL cycles only; every route closes on SOL |

Secrets live in env vars only (`{ENV_VAR}` TOML placeholders expanded at
boot) — never committed, never logged.

---

## 3. Calibration (model locked 2026-11-05)

Optuna campaign over the Substreams account tape — warmup `10 000` slots /
train `30 000` / holdout `20 000`, holdout evaluated **once** at full slot
resolution (`eval_every=1`):

| Candidate | holdout `pnl_sum` | executed | cyc/h | train→holdout |
|---|---|---|---|---|
| `arb_tpe` t#24 | 1 220,80 | 10 137 | ~4 564 | −17 % pnl/h |
| **`arb_pareto` t#23 — locked** | **2 176,18** | **17 288** | **~7 770** | **~0 %** |

Winner params wired into `config_live5.toml` (`[brain]`, `[scanner]`,
`[solver]`, `[execution]`, `[fees]`) and versioned in
`calibration/WINNER_params.json`. The three hot-scan knobs
(`hot_window_ms`, `hot_pool_cap`, `full_scan_every`) were promoted from
`hot_loop` constants to `ExecutionConfig` fields so the calibrated profile
deploys verbatim; serde defaults reproduce the old constants for every
other TOML.

Full protocol + sampler ablation (TPE / Random / GP / Pareto) + PedAnova:
`calibration/README.md`, `calibration/VERDICT.txt`.

**Production headroom**: 7 770 modeled cyc/h ≈ 2.2 TPS — inside the
BlockRazor 3 TPS tier (~72 % of the submission channel).

---

## 4. Crates

```
solana-arb/
├── src/main.rs            Boot, stream wiring, hot_loop spawn
├── src/hot_loop.rs        Per-tick pipeline (scan → oracle → MILP → gates → TX → submit)
├── src/bin/replay.rs      Tape replay binary (calibration driver)
├── crates/
│   ├── arb-config         TOML + env placeholders, per-region schemas
│   ├── arb-network        eRPC Geyser + edge RPC, BlockRazor, Jito submit, tip oracle
│   ├── arb-dex-parsers    6 DEX layouts + tick-arrays, discriminator-gated, fail-closed
│   ├── arb-graph          SnapshotService, VaultTracker, log-matrix, pipeline filters
│   ├── arb-tropical       Max-plus algebra, DFS simple-cycle oracle
│   ├── arb-solver         HiGHS MILP + deterministic tropical fallback
│   ├── arb-gate           Pre-trade risk checks, persisted risk accounting
│   ├── arb-executor       TX plan/builder/compiler, Kamino flash, ALT, keypair
│   ├── arb-metrics        Prometheus exposition
│   ├── arb-math           CLMM/CPMM closed-form math
│   └── arb-rt             Linux RT helpers (CPU isolation, mlockall)
├── calibration/           Optuna suite + verdict + winner params
├── docs/                  Architecture, audits, soak reports (see docs/INDEX.md)
└── config*.toml           Per-region configs (Frankfurt live, canary, devnet)
```

---

## 5. Execution path (one cycle)

```
tick (200 ms) → fresh snapshot? → hot-pool scoping (window 1.5 s, cap 398)
  → DFS simple-cycle oracle (direct edges, SOL-closed, l_min..l_max)
  → stale/synth gates (fail closed) → MILP select+size (≤152 ms budget)
  → account-lock gate (≤25 explicit non-ALT accounts)
  → ALT coverage (intersection of TX accounts ∩ table, not table size)
  → compile+sign (real keypair) → simulateTransaction gate
  → BlockRazor sendTransaction ──fail──► Jito sendTransaction (signed fallback)
  → confirmation tracking on the real signature
```

Rejected submissions are accounted zero-cost (never realized losses); dry-run
cycles go through `risk.record_simulated`, not the live counters.

---

## 6. Testing

```bash
cargo test --workspace --features solana   # 623 passed / 0 failed (Linux, authoritative)
cargo test --workspace                   # default features (Windows-capable subset)
cargo check --features solana            # EXIT=0 on the Frankfurt host
```

Note: `--features solana` requires the Linux toolchain (HiGHS cmake +
openssl-sys); Windows builds cover the default-feature crates only.

---

## 7. Deployment state

| Stage | State |
|---|---|
| Code | `main` @ `bc08013` — GitHub authoritative |
| Frankfurt host | `82.24.88.202` (ubuntu) — repo synced, **all processes stopped** |
| Wallet | `Exxw4d1vMsWAd7wqBPVZkfP3PnWv68m23cqXysaWhcEB` — 0.12 SOL on-chain |
| Model | locked (§3) — params live in `config_live5.toml` |
| Secrets | provisioned — `/home/ubuntu/secrets.env` (600), `keypair.json` installed |
| Live canary | paused — resume via `RUNBOOK.md`; gates in `docs/VIABILITY.md` |

---

## 8. Design invariants

1. **Confirmed-state only** — decisions are made on Geyser-confirmed
   accounts; no pre-block feed feeds the pricing path.
2. **Deterministic fallbacks** — every fast path has a bounded timeout and a
   deterministic fallback (MILP → tropical; BlockRazor → Jito).
3. **Atomic execution** — flash borrow/repay inside one versioned TX;
   revert is on-chain atomic and tip-free.
4. **Fail-closed** — stale pools, synthetic displacement, simulation
   reverts, account-lock overflow, revert-rate ceiling: all skip, never
   gamble.
5. **No secrets in git** — env placeholders only.

---

*Work log: `STATUS.md` · calibration: `calibration/` · engineering map:
`docs/ARCHITECTURE.md` (internals) · doc index: `docs/INDEX.md`*
