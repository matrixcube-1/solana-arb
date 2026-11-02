# solana-arb — Institutional-grade Solana DEX arbitrage engine

[![Tests](https://img.shields.io/badge/tests-29%20binaries%20green-brightgreen)](#testing)
[![Pipeline](https://img.shields.io/badge/pipeline-live%20validated-brightgreen)](#live-validation)
[![Ingest](https://img.shields.io/badge/ingest-eRPC%20Geyser%20%2B%20Shredstream-blue)](#market-data-plane)
[![Execute](https://img.shields.io/badge/executor-BlockRazor%20Frankfurt-blue)](#execution-plane)
[![License](https://img.shields.io/badge/license-private-red)](#)

> **Solana DEX arbitrage engine designed for colocated deployment.** A single-process
> pipeline that ingests **pre-block shreds and confirmed account updates from eRPC**,
> detects negative-rate cycles on a max-plus (tropical) graph, sizes them with a
> bounded **HiGHS MILP** solver, gates them through layered risk checks, and executes
> atomically via **BlockRazor** with Jito-compatible tip bidding.

> **Operational posture.** Dry-run validated end-to-end on live mainnet data from a
> development workstation. Target deployment: **bare-metal Frankfurt, colocated with
> the eRPC edge** (`far-point` region) — Geyser, Shredstream, edge RPC and BlockRazor
> in the same metro for single-digit-millisecond market-data and submission paths.

---

## 1. Architecture

```mermaid
flowchart TB
    subgraph CHAIN["Solana mainnet"]
        LDR[Leader / validators]
    end

    subgraph ERPC["eRPC edge — far-point (Frankfurt)"]
        SH["Shredstream gRPC<br/><i>pre-block entries<br/>SubscribeEntries</i>"]
        GY["Geyser gRPC<br/><i>confirmed account updates<br/>Yellowstone</i>"]
        EDGE["Edge JSON-RPC<br/><i>getMultipleAccounts</i>"]
    end

    subgraph BOT["solana-arb — single process"]
        subgraph INGEST["Market-data plane (arb-network)"]
            DEC["shred_entries decoder<br/><i>wincode v1 + bincode v0/legacy<br/>SIMD-0385</i>"]
            PARSE["DEX account parsers<br/><i>Anchor discriminator gates<br/>Raydium V4/CLMM/CPMM · Orca · Meteora · PumpSwap</i>"]
            VAULT["VaultTracker + vault poller<br/><i>SPL vault → pool reserves</i>"]
            DECO["Decimals oracle<br/><i>getMultipleAccounts batching</i>"]
        end

        SNAP["SnapshotService (arb-graph)<br/>pools · vaults · tick-arrays · decimals"]
        GRAPH["Log-rate graph W<br/><i>max-plus semiring</i>"]
        TROP["Tropical scan W²…W⁸<br/><i>cycle candidates</i>"]
        MILP["HiGHS MILP<br/><i>binary decision vars, bounded workers,<br/>latency budget</i>"]
        GATE["Pre-trade gate (arb-gate)<br/><i>depth, slippage, cooldown,<br/>kill-switch, risk accounting</i>"]
        EXECB["TX builder + ALT (arb-executor)<br/><i>versioned tx, flash-loan legs,<br/>deterministic tip</i>"]
    end

    subgraph SUBMIT["Execution plane"]
        BR["BlockRazor Frankfurt<br/><i>sendTransaction + tip accounts<br/>+ health keep-alive</i>"]
    end

    LDR --> SH
    CHAIN --> GY
    CHAIN --> EDGE

    SH -->|Entry{slot, entries}| DEC
    DEC -->|pool/vault/program hits<br/>pre-block signal| SNAP
    GY -->|account updates| PARSE
    PARSE --> SNAP
    EDGE -->|vault balances| VAULT --> SNAP
    EDGE -->|mint decimals| DECO --> SNAP

    SNAP --> GRAPH --> TROP --> MILP --> GATE --> EXECB --> BR --> CHAIN
```

**Two-layer market data.** Confirmed state flows through eRPC Geyser (authoritative
snapshot updates); **pre-block** transaction signals flow through eRPC Shredstream —
the same entries a validator sees before block finalization. The shred decoder
extracts each transaction's static account keys and matches them against the static
DEX-program filter and the live watch-set of tracked pool/vault addresses, giving a
~300–500 ms early signal on which pools are being touched.

---

## 2. Data plane

| Layer | Component | Role |
|---|---|---|
| Pre-block feed | `shredstream_grpc.rs` + `shred_entries.rs` | Jito-compatible `ShredstreamProxy/SubscribeEntries` client (TLS, x-token, bounded channel, exp-backoff ≤30 s). Custom decoder walks `Vec<Entry>` without solana-ledger deps — **legacy, v0 and v1 (wincode, SIMD-0385) transactions** |
| Confirmed feed | `grpc_stream.rs` | Yellowstone Geyser `Subscribe` on DEX owner programs + vault watch; auto-reconnect, drop-category counters |
| RPC plane | `mint_decimals.rs`, vault poller | eRPC edge `getMultipleAccounts` batching — mint decimals + SPL vault balances; `{ENV_VAR}` placeholder expansion keeps keys out of TOML |
| Account parsers | `arb-dex-parsers` | Real on-chain layouts verified against account dumps: Raydium V4/CLMM/CPMM, Orca Whirlpool, Meteora DLMM/Pools, PumpSwap — all gated by Anchor discriminators or exact-size checks. Tick-array accounts route CLMM tick data to the owning pool |
| Graph | `arb-graph` | `SnapshotService`: pool/vault/tick/decimals store; pending-materialization for vault-reserved pools (DLMM, PumpSwap); `tracked_addresses()` feeds the shred watch-set |
| Cycle search | `arb-tropical` | Max-plus `W²…W⁸` negative-cycle enumeration with `NEG_INF` dead-edge sentinel, LRU `BTreeMap` eviction |
| Sizing | `arb-solver` | HiGHS MILP with **binary decision variables** (true MILP, not LP-relaxation), bounded in-flight workers, monotonic latency budget, deterministic tropical fallback |
| Risk | `arb-gate` | Pre-trade checks: measured pool depth (MLOFI), slippage, monotonic cooldowns, exposure caps, kill-switch file, persisted risk accounting (paper vs. live counters separated) |
| Execution | `arb-executor` | Versioned TX build, ALT auto-extend, deterministic round-robin tip selection, fee validation (rejects corrupt values instead of clamping) |
| Submission | `blockrazor.rs` | BlockRazor `sendTransaction`, tip-account fetch, 30 s health keep-alive, plan-floor TPS guard |

---

## 3. Correctness program (audit-driven)

Three independent audits were consolidated into one remediation plan and implemented
with test-first discipline (Red → Green → Refactor). Headline items:

| Domain | Fixes |
|---|---|
| **Solver** | True MILP via binary vars; C8 latency-budget bug that silently zeroed every cycle selection; bounded solver workers; latency measured monotonically |
| **AMM math** | CLMM tick traversal end-to-end; MLOFI depth penalties; measured pool depth in the gate; defensive VWAP sorting |
| **Wire formats** | Anchor discriminator gates (stops configs/positions/arrays being parsed as pools — eliminated the "mints = 111…" class of false pools); **real** PumpSwap + Meteora `LbPair` layouts (previous offsets were guesses); Shredstream wincode v1 decode — **0% bad batches** after fix |
| **Reserves** | `VaultTracker` bridge: DLMM/PumpSwap reserves live in separate SPL vault accounts — updates stash + index vault→pool and materialize on balance arrival; single normalization path |
| **Risk** | Monotonic cooldown timing; persisted risk state across restarts; dry-run cycles no longer mutate production counters; corrupt fees rejected |
| **Structural** | ~950-line hot loop extracted from `main.rs`; `route_mapper` shadowing removed; configurable kill-switch; direct pool-address indexing |

---

## 4. Crates

```
solana-arb/
├── src/main.rs            Orchestrator: boot, stream wiring, shred consumer, hot_loop spawn
├── src/hot_loop.rs        The per-tick pipeline (was inlined in main.rs)
├── crates/
│   ├── arb-config         TOML + env-placeholder expansion, per-region configs, token registry
│   ├── arb-network        eRPC Geyser + Shredstream + edge RPC, BlockRazor, AllenHark/Slipstream legacy
│   ├── arb-dex-parsers    7 DEX layouts + tick-arrays, discriminator-gated
│   ├── arb-graph          SnapshotService, VaultTracker, decimals store, log-matrix builder
│   ├── arb-tropical       Max-plus cycle enumeration
│   ├── arb-solver         HiGHS MILP + fallback
│   ├── arb-gate           Pre-trade risk checks, risk manager
│   ├── arb-executor       TX builder, flash loans (Kamino/Solend), ALT, keypair, BlockRazor submit path
│   ├── arb-metrics        Prometheus exposition
│   ├── arb-math           CLMM/CPMM closed-form math
│   └── arb-rt             Linux RT helpers (CPU isolation, mlockall) — dev-stub on Windows
├── docs/                  Architecture, whitepaper, audits, soak reports (see docs/INDEX.md)
└── config*.toml           Per-region configs (Frankfurt RT, canary, devnet, Tokyo)
```

---

## 5. Configuration & secrets

`config.toml` is eRPC+BlockRazor wired. Secrets are **never** committed — the loader
expands `{ENV_VAR}` placeholders at boot:

```toml
[erpc]
grpc_endpoint       = "https://grpc-far-point.erpc.global"        # Geyser
shredstream_endpoint = "https://shreds-far-point-2.erpc.global"   # Shredstream (additive; empty = off)
api_key_env         = "ERPC_API_KEY"                              # x-token metadata
rpc_endpoint        = "https://edge.erpc.global?api-key={ERPC_EDGE_KEY}"

[blockrazor]
endpoint   = "https://frankfurt.solana.blockrazor.io"
api_key_env = "BLOCKRAZOR_API_KEY"
```

Environment (`build_env.bat`, gitignored): `ERPC_API_KEY`, `ERPC_EDGE_KEY`,
`BLOCKRAZOR_API_KEY`, `SOLANA_KEYPAIR`.

---

## 6. Live validation

Dry-run on live mainnet (Windows dev workstation, eRPC far-point):

| Signal | Evidence |
|---|---|
| Shredstream | Connected + subscribed; **decode `bad=0`** on every 5 s window; ~6 000–9 000 txs/5 s; ~1 400 dex_hits / ~1 200–2 500 pool_hits |
| Geyser | ~39 k account updates parsed; vaults registering live |
| Solver | `cycles_selected = 1–3` per tick at 5–14 ms (was 0 — latency-budget bug) |
| Depth/PnL | `depth = 0.117 SOL` realistic (was 4e12 pre-normalization); +0.014–0.018 SOL/cycle dry-run margin |
| Execution (dry) | TX built with ALTs ≤ 1232 B, ~24 bundles/min, tip ≈ 50% PnL floor |

Before the v1 decoder fix, ~85–90 % of shred batches failed — transactions v1
(SIMD-0385, active since epoch 1035, ~60 % of observed txs) have no bincode
representation.

---

## 7. Testing

```bash
cargo test --workspace            # 29 test binaries, 0 failures
cargo test -p arb-network         # 108 tests (grpc feature)
cargo test -p arb-graph           # 73
cargo test -p arb-dex-parsers     # 34
```

Windows builds run through `build_env.bat` (MSVC toolchain, vendored protoc,
Strawberry Perl for openssl-sys, libclang for HiGHS bindgen).

---

## 8. Deployment path

| Stage | State |
|---|---|
| Local dev (Windows) | Current — full pipeline dry-run on live data |
| Frankfurt colocation | Target — eRPC colo: Geyser/Shredstream/edge/BlockRazor same metro; `config_frankfurt_rt.toml` rebasing on eRPC; `arb-rt` real-time path activates on the RT kernel; UDP raw-shred listener (`shredstream.rs`) ready if microseconds matter |
| Wallet funding | ~0.5 SOL for on-chain ALT creation, then canary (1 SOL) → 24 h soak → production |

---

## 9. Design invariants

1. **Additive streams** — Shredstream never replaces confirmed Geyser state; it annotates pre-block signals.
2. **Deterministic fallbacks** — every fast path has a bounded timeout and a deterministic fallback (MILP → tropical).
3. **Atomic execution** — flash-loan borrow/repay inside one versioned transaction; revert is on-chain atomic.
4. **Fail-closed risk** — kill-switch file, persisted exposure accounting, paper/live counters separated.
5. **No secrets in git** — env placeholders only; endpoint auth via `x-token`/query keys resolved at boot.

---

*Institutional documentation: `docs/WHITEPAPER_2026-04-28.md` (peer-review narrative
+ 18 mermaid diagrams) · engineering map: `docs/ARCHITECTURE.md` · work log:
`STATUS.md`*
