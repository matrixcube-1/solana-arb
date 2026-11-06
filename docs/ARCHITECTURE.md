# Architecture — Solana DEX Arbitrage Bot

> **Update 2026-11-05 (commit `1b2932b`).** Architecture **current**:
> eRPC.global (Geyser + edge RPC only — Direct Shreds not subscribed),
> BlockRazor Frankfurt primary submit, Jito signed fallback. **AllenHark and
> Slipstream are fully excised** — no config key, no module, no code path
> remains. The calibrating Optuna run locked model `arb_pareto` t#23
> (holdout-verified); its parameters live in `config_live5.toml`. Host is
> now `82.24.88.202` (Frankfurt); the AWS instance `i-0ecf43c3ededd255e` /
> EIP `18.199.22.32` documented below is **retired**. Wallet funded 0.12 SOL
> (`Exxw4d…WhcEB`); remaining blocker = provider credentials, not code.
> `README.md` is the canonical current-state doc; this file is the
> engineering internals map — sections below that mention
> Slipstream/Shredstream-UDP/AllenHark describe the **pre-migration**
> mechanics kept for provenance (submission cascade → replaced by
> BlockRazor+Jito; Shredstream UDP → replaced by eRPC Geyser; AllenHark →
> removed).
>
> **Source of truth** for pipeline internals (parser → snapshot → graph →
> oracle → MILP → gates → TX compile → submit). The submission tail
> (steps 8–12 of the hot loop below) now reads: `simulateTransaction` gate
> → `BlockRazorSubmitter::send_transaction` → on failure → `JitoSubmitter::
> send_transaction` (signed, revert-protected) → `SubmissionTracker` on the
> real signature — see `src/hot_loop.rs` and `README.md §5`.
>
> For the high-level institutional narrative (executive summary, theoretical
> foundations, operational track record, real expansion possibilities), see
> [WHITEPAPER_2026-04-28.md](WHITEPAPER_2026-04-28.md). This document is the
> low-level engineering map.
>
> **Diagrams.** A consolidated set of ≈18 mermaid diagrams (component map,
> deployment topology, boot sequence, hot-loop sequence, atomic flash loan,
> G1 expansion, H-5 pre-flight, state machines, class diagram, decision
> flowcharts, tropical-algebra primitives) lives in
> [`WHITEPAPER_2026-04-28.md` — Annexe B](./WHITEPAPER_2026-04-28.md#13-annexe-b--diagrammes).
> Read that annex first if you are onboarding; this file then provides the
> per-component textual depth.

---

## 1. Bird's-eye view

```
                 ┌────────────────────────────────────────────────────────────┐
                 │                  SOLANA MAINNET                            │
                 │                                                            │
   gRPC Geyser   │   ┌──────────────────────┐      ┌───────────────────────┐  │
  (PoolUpdate) ◄─┼───┤ eRPC.global far-point│      │ BlockRazor Frankfurt  │  │
   edge JSON-RPC │   │ Geyser + edge RPC    │      │ (primary submit)      │  │
        (calls) ◄─┼───┤                      │      └──────────┬────────────┘  │
                 │   └──────────────────────┘                 │               │
                 │                                            │ tx / fallback │
                 │   ┌─────────────────────────────────────┐  │  Jito signed  │
                 │   │   Frankfurt host 82.24.88.202       │◄─┴───────────────│
                 │   │   solana-arb (this repo)            │                  │
                 │   └─────────────────────────────────────┘                  │
                 └────────────────────────────────────────────────────────────┘
```

The bot is a **single-process pipeline** that:

1. ingests pool deltas from a gRPC Yellowstone-compatible stream;
2. updates a max-plus log-rate matrix `W` for tropical scanning;
3. runs a tropical (max-plus) cycle search over `L=3..8` to enumerate top-k
   arbitrage candidates;
4. lifts the candidates into a small MILP (HiGHS) that picks at most one cycle
   per slot, sized against a budget and depth constraint;
5. validates the chosen cycle against a 9-check pre-trade gate;
6. asks a `FlashloanRouter` (Kamino primary, Solend backup) to size and price
   a flash borrow that funds the cycle atomically;
7. compiles a versioned Solana TX, attaches an Address Lookup Table when
   needed (>32 unique accounts), and signs it with the boot keypair;
8. submits the signed TX via **BlockRazor** `sendTransaction` (primary);
   on primary failure, a **Jito**-signed `sendTransaction` acts as fallback
   with revert protection;
9. stamps every cycle with logs structured for grep-driven post-mortem.

---

## 2. Workspace layout

```
solana-arb/
├── Cargo.toml                  # workspace root, 11 crates + 1 binary
├── src/main.rs                 # the binary — boot + hot loop
├── crates/
│   ├── arb-config/             # TOML schema (network/wallet/scanner/…/rt)
│   ├── arb-rt/                 # CPU pinning, NTP check, kernel tuning
│   ├── arb-dex-parsers/        # Raydium/Orca/Meteora/Whirlpool layouts
│   ├── arb-network/            # Yellowstone gRPC + Slipstream + Shredstream
│   ├── arb-graph/              # SnapshotService, RouteMapper, pipeline
│   ├── arb-tropical/           # max-plus algebra, cycle reconstruction
│   ├── arb-solver/             # HiGHS MILP wrapper + tropical fallback
│   ├── arb-gate/               # PreTradeChecker (9 risk checks)
│   ├── arb-executor/           # tx builder/compiler, ALT mgr, flash routes
│   ├── arb-math/               # ln-rate utilities, fixed-point helpers
│   └── arb-metrics/            # Prometheus exporter + counters
├── config_frankfurt.toml       # mainnet RT primary
├── config_devnet.toml          # devnet validation harness
├── config_mainnet_canary.toml  # 1 SOL canary rollout
├── config.toml                 # legacy / local
├── docs/                       # ARCHITECTURE.md, TRADING_FLOW.md, …
├── ROADMAP.md                  # session-by-session log + next steps
├── README.md                   # operator-facing entry point
└── Frankfurt_Ubuntu_RT/        # remote deploy scripts + keys + state
```

The 11 crates form a directed graph with a **single root binary**. There are
no circular deps. Lower-level crates (`arb-math`, `arb-metrics`, `arb-config`)
are published as zero-runtime-dep utilities, while the heavy ones
(`arb-network`, `arb-executor`, `arb-graph`) carry the Solana SDK weight.

---

## 3. Crate-by-crate cartography

| Crate | Owns | Public API surface | Touches Solana SDK? |
|---|---|---|---|
| `arb-config` | TOML schema, defaults, validation | `Config::load(path) -> Result<Config>` | No |
| `arb-rt` | Real-time isolation: CPU affinity, `SCHED_FIFO`, NTP guard | `init_rt(&RtConfig) -> Result<RtHandle>` | No |
| `arb-dex-parsers` | Pool account layouts (Raydium V4, Orca v1/v2, Meteora, Whirlpool, Phoenix) | `parse_pool(program_id, data) -> Option<PoolInfo>` | Yes (read-only) |
| `arb-network` | eRPC Geyser client, edge JSON-RPC, BlockRazor submitter (+ health), Jito fallback, tip oracle | `BlockRazorSubmitter`, `JitoSubmitter`, `SubmissionTracker`, `TipFloorOracle` | Yes |
| `arb-graph` | `SnapshotService` (mint registry + pool index), `RouteMapper` (cycle → leg list), `pipeline::candidates_to_solver_inputs` | mostly types | Yes (Pubkey only) |
| `arb-tropical` | Max-plus matrix mul, **production: DFS simple-cycle oracle** (`find_simple_cycles`), legacy dense scan kept for tests | `oracle::find_simple_cycles`, `tropical_multiply`, `scan_all_lengths` (test-only), `Candidate` | No |
| `arb-solver` | HiGHS MILP wrapper, tropical top-1 fallback, time-limit guard | `solve_mip(inputs, budget, …)`, `solve_mip_with_timeout` | No |
| `arb-gate` | `PreTradeChecker` 9 checks + AMM slippage, `flashloan_mode` flag | `PreTradeChecker::check(…) -> CheckResult` | No |
| `arb-executor` | `TxBuilder`, `tx_compiler::compile_and_sign[_real]`, `AltManager`, `KaminoFlashAccounts`, `SolendFlashAccounts`, `FlashloanRouter`, `AccountResolver`, `RouteMapper` (re-export) | many | Yes |
| `arb-math` | `ln_rate`, `min_input_for_target_pnl`, fixed-point helpers | small util | No |
| `arb-metrics` | Prometheus registry, gauges, histograms | `metrics::register_…`, server on `:9091` | No |

The **bin** crate (`solana-arb`) imports almost every workspace crate and
glues them in `src/main.rs:hot_loop`.

---

## 4. Boot sequence (≤ 1 s)

```
T+0     load_config(path)                         arb-config
T+0.05  init_rt(rt_cfg)                           arb-rt        # CPU 1 pin, RT_PRIO=80
T+0.10  init_metrics_server(:9091)                arb-metrics
T+0.15  KaminoStaticAccounts::resolve(payer)      arb-executor  # market + reserve PDAs
T+0.20  AltManager::new(rpc, keypair)             arb-executor  # ALT cache empty
T+0.20  NonblockingRpcClient::new(rpc_url)        solana-rpc    # ⚠ Arc-shared, see TC1
T+0.25  BlockRazorSubmitter::new(blockrazor_cfg)  arb-network   # + JitoSubmitter fallback
T+0.30  TipFloorOracle::load(history_path)        arb-network
T+0.35  PreTradeChecker::new(flashloan_mode=true) arb-gate      # M5/PT7 hoist
T+0.40  RouteMapper::new(mints_ref())             arb-graph     # M3 hoist
T+0.45  spawn YellowstoneClient::run(tx, rx)      arb-network   # M4 watchdog loop
T+0.45  spawn ShredstreamReceiver::run(tx)        arb-network   # opt-in
T+0.50  enter hot_loop ────────────────────────►  src/main.rs
```

Every component above is built **once** and reused across cycles. This is
critical: the JX/M5 audit (ROUND 1, P1 smells) found that the legacy code was
re-creating `RouteMapper`, `PreTradeChecker`, `RpcClient` and string parses on
every tick, costing ~1 ms per cycle in pure allocator pressure.

---

## 5. Hot loop (one cycle = ~200 ms ticker)

```
                       ┌─────────────────────────┐
                       │   main.rs hot loop      │
                       │   tick = 200 ms         │
                       └────────────┬────────────┘
                                    │
        ┌───────────────────────────┼─────────────────────────────┐
        │                           ▼                             │
        │    ┌──────────────────────────────────────┐             │
        │    │ 1. SnapshotService.has_fresh_data()  │             │
        │    │    if not → continue                 │             │
        │    └────────────────┬─────────────────────┘             │
        │                     │                                   │
        │                     ▼                                   │
        │    ┌──────────────────────────────────────┐             │
        │    │ 2. oracle::find_simple_cycles(W,     │  arb-tropical
        │    │    l_min..=l_max_eff) DFS over direct │             │
        │    │    edges (edge_type==1) → top-k      │             │
        │    └────────────────┬─────────────────────┘             │
        │                     │                                   │
        │                     ▼                                   │
        │    ┌──────────────────────────────────────┐             │
        │    │ 3. pipeline::candidates_to_solver_   │  arb-graph  │
        │    │    inputs() → drop α>0.20, latency  │             │
        │    │    >5ms, depth<budget, …             │             │
        │    └────────────────┬─────────────────────┘             │
        │                     │                                   │
        │                     ▼                                   │
        │    ┌──────────────────────────────────────┐             │
        │    │ 4. solver::solve_mip_with_timeout()  │  arb-solver │
        │    │    → 0..1 cycle in 0.2 ms            │             │
        │    └────────────────┬─────────────────────┘             │
        │                     │ (0 cycle → continue)              │
        │                     ▼                                   │
        │    ┌──────────────────────────────────────┐             │
        │    │ 5. AmmGate.check(notional, slippage, │  arb-gate   │
        │    │    flashloan_mode=true)              │             │
        │    └────────────────┬─────────────────────┘             │
        │                     │ (NOGO → log + continue)           │
        │                     ▼                                   │
        │    ┌──────────────────────────────────────┐             │
        │    │ 6. RiskMgr.check_balance_and_         │             │
        │    │    consecutive_failures()            │             │
        │    └────────────────┬─────────────────────┘             │
        │                     │                                   │
        │                     ▼                                   │
        │    ┌──────────────────────────────────────┐             │
        │    │ 7. FlashloanRouter.pick(amount)      │  arb-executor
        │    │    → Kamino or Solend                │             │
        │    └────────────────┬─────────────────────┘             │
        │                     │                                   │
        │                     ▼                                   │
        │    ┌──────────────────────────────────────┐             │
        │    │ 8. TxBuilder::build_atomic_plan()    │  arb-executor
        │    │    → TxPlan { ix list, payer, … }    │             │
        │    └────────────────┬─────────────────────┘             │
        │                     │                                   │
        │                     ▼                                   │
        │    ┌──────────────────────────────────────┐             │
        │    │ 9. RouteMapper.resolve_legs(cycle)   │  arb-graph  │
        │    │    → SwapLegs[]                      │             │
        │    └────────────────┬─────────────────────┘             │
        │                     │                                   │
        │                     ▼                                   │
        │    ┌──────────────────────────────────────┐             │
        │    │10. tx_compiler::compile_and_sign_    │  arb-executor
        │    │    real_with_keypair_and_rpc(…)      │             │
        │    │    → SignedTx, may attach ALT        │             │
        │    └────────────────┬─────────────────────┘             │
        │                     │                                   │
        │                     ├── dry_run=true ─► [DRY] log       │
        │                     ▼                                   │
        │    ┌──────────────────────────────────────┐             │
        │    │11. BlockRazor::send_transaction(tx)   │  arb-network│
        │    │    fail → Jito::send_transaction     │  (fallback) │
        │    └────────────────┬─────────────────────┘             │
        │                     ▼                                   │
        │    ┌──────────────────────────────────────┐             │
        │    │12. RiskMgr.record(success | revert)  │             │
        │    │    + KillSwitch checks               │             │
        │    └────────────────┬─────────────────────┘             │
        └─────────────────────┴───────────────────────────────────┘
                              ▼
                          loop forever
```

Each step is a hard boundary: failures bubble up as `tracing::warn!` or
`error!` and the loop **never panics**. `?` is forbidden in the hot loop
(audit rule, see `crates/arb-executor/src/lib.rs:11` for the doc-comment).

---

## 6. Concurrent tasks

The binary spawns the following Tokio tasks alongside the hot loop:

| Task | Owner | Cadence | Failure mode |
|---|---|---|---|
| **eRPC Geyser stream** | `arb-network::grpc_stream` | continuous, push | M4 watchdog: exp-backoff 500 ms → 30 s, stamp `last_grpc_event_ms` |
| **BlockRazor health keep-alive** | `arb-network::blockrazor` | 30 s | logged only; 3 TPS floor guard |
| **Tip floor oracle** | `arb-network::tip_oracle` | 30 s pull | falls back to last known |
| **Prometheus exporter** | `arb-metrics::server` | on demand `:9091` | unaffected by hot loop |
| **Pool snapshot writer** | `arb-graph::snapshot` | on every gRPC msg | bounded chan, drops oldest |
| **ALT extender** | `arb-executor::alt_manager` | async on overflow | logs + skip cycle |

The hot loop runs on its own Tokio runtime pinned to **CPU 1** (the only
isolated core on `c5n.xlarge`); auxiliary tasks share the housekeeping cores.

---

## 7. Data structures and invariants

### `SnapshotService`

- Index: `HashMap<Pubkey, PoolInfo>` keyed by **pool address**.
- Mints: `Vec<Pubkey>` indexed 0..N (N≤1000 in production), used by
  `RouteMapper` to translate matrix indices back to mint pubkeys.
- Updated only by the gRPC consumer task. The hot loop reads via
  `Arc<RwLock<…>>` with a 5 ms timeout (gives up if writer is busy — never
  blocks the trade decision).

### `tropical::W`

- `W: Vec<Vec<f64>>` — `n×n` matrix of log-rates (NEG_INFINITY = no edge).
- `W[i][j] = max log_rate(swap mint_i → mint_j)` after fees.
- Re-derived from `SnapshotService` on every tick (fast: O(P) where P = pool
  count, P ≤ 5000 in prod).
- `oracle::find_simple_cycles(W, edge_pool, n, hub, l_min, l_max, top_k, τ)`
  runs the production detector: a bounded DFS over **direct edges only**
  (`edge_type == 1`) enumerating simple cycles hub→…→hub, pruned by
  max-plus bounds and capped by `l_max_eff = min(l_max, cu_max_swaps(CU_limit))`
  — lengths that could never fit the compute budget are not enumerated.
  The legacy dense `scan_all_lengths(W, 3, 8)` (`W^L` diagonal read) remains
  for tests only.
- **TR2 guard (Phase G')**: `clamp_log_rate(r) = NEG_INF if r > 5.0 || !r.is_finite()`.
  Filters cold-start pools where `(reserve_a, reserve_b) = (ε, very_large)`
  produced log-rates near +∞; without it, the scan latency degraded from
  5 ms to 10 s under live mainnet load (Frankfurt soak 2026-04-27).

### `EdgeInfo` (G1 expansion contract)

```rust
pub struct EdgeInfo {
    pub log_rate: f64,
    pub dex: String,
    pub pool_ref: String,
    pub edge_type: u8,                   // 1 = direct pool, 2 = synthetic via hub
    pub fee_rate: f64,
    pub reserve_in: f64,
    /// Phase H — G1 fix: when edge_type == 2, holds the mint index of
    /// the SOL/USDC hub that connects the two underlying direct legs.
    /// Used by `expand_synthetic_path()` to splice the hub back into
    /// the cycle path before pool resolution.
    pub synth_hub_idx: Option<usize>,
}
```

`expand_synthetic_path(path, edge_info)` walks each consecutive pair of the
cycle and, if `edge_info[(i,j)].edge_type == 2`, splices `synth_hub_idx`
between `i` and `j`. The expansion runs iteratively up to `MAX_PASSES = 4`
so chained synthetics (synth-of-synth) are also unrolled. Since the
synth-guard fix, a synthetic edge is inserted **only where no direct edge
exists** (`et[i,j] == 0`) — synthetics fill coverage gaps but can never
displace a real direct route from the DFS edge pool
(`et[i*n+h] == 1`), making the chained case extremely rare in practice;
when it still happens, `main.rs` skips the cycle with a `[G1] skip` log
to keep the on-chain compile path clean.

### MILP inputs

For each candidate cycle `c`:

- `α_c = min(0.20, expected_log_pnl(c))` — gross ROI cap (PL1 fix).
- `β_c = total_swap_fee_bps + flash_fee_bps` (Kamino 9, Solend 30).
- `γ_c = base_tx_fee + min(estimated_tip, 50% × pnl_lamports)` (M11 cap).
- `depth_c = min reserve along the cycle, in SOL`.
- `latency_c = 80 + 10 × (path_len-3) ms` — observed wall-time floor.

Variables: `z_c ∈ {0,1}` (pick this cycle), `q_c ∈ [0, depth_c]` (size).

Objective: `Σ (α_c × q_c − β_c × q_c − γ_c × z_c)`.

Constraints: `Σ z_c ≤ K` (max simultaneous, default 1), `Σ q_c ≤ B`
(budget), big-M coupling `q_c ≤ depth_c × z_c`, soft latency cap.

### `TxPlan`

```rust
pub struct TxPlan {
    pub instructions: Vec<TxInstruction>, // Compute, FlashBorrow, Swap×N, FlashRepay, JitoTip
    pub payer: Pubkey,
    pub recent_blockhash: Option<Hash>,
}
```

The `FlashRepay` reads `borrow_position_in_ixs` (KF3 fix, captured during
`FlashBorrow` lowering) so an extra pre-borrow ix never desynchronises the
program-side accounting.

### `AltManager`

- LRU cache of `Vec<AddressLookupTableAccount>` per "account fingerprint".
- Only triggers compression when `unique_accounts > 32` (ST4 fix).
- On full ALT (256 entries), logs `[ALT] cache entry full` and the caller
  evicts (AM2 fix). Extension is async and reuses one recent blockhash for
  the whole batch (AM6 fix).
- **H-5 pre-flight (Phase H)**: before invoking `compile_and_sign_real`,
  the hot loop computes `estimate_tx_size_*` against the resolved ALT
  set; if the predicted size exceeds 1 232 B (Solana V0 message ceiling)
  it logs `[H-5] skip cycle <id>: tx_size estimated at <N>B > 1232B cap`
  and `continue`s. This separates "cycle structurally too large to fit
  legally on-chain" from "compile bug" and prevents the
  `compile_failed` counter from being polluted by a known-impossible
  cycle (e.g. when the payer wallet is unfunded and `ensure_alt_or_create`
  has returned an empty `alts_vec`).

---

## 8. Configuration matrix

| Profile | File | `dry_run` | Yellowstone | Budget | Use |
|---|---|---|---|---|---|
| **Frankfurt RT prod** | `config_frankfurt.toml` | currently `true` (validation phase) | AllenHark `185.191.118.175:10001` | 100 SOL | Live mainnet stream, dry-run validation, then canary |
| **Mainnet canary** | `config_mainnet_canary.toml` | `false` | AllenHark | 1 SOL | First real submissions, kill-switch armed |
| **Devnet harness** | `config_devnet.toml` | `false` | placeholder (empty stream) | 1 SOL | Boot-test only — confirms init pipeline + watchdog |
| **Local / dev** | `config.toml`, `config_tokyo.toml` | `true` | various | 1 SOL | Compilation sanity, unit-test fixtures |

The `[rt]` section is enabled only on RHEL-RT or Ubuntu-realtime hosts (e.g.
the Frankfurt EC2). On Windows/macOS it auto-degrades to `enabled=false`
("standard mode") so developers can `cargo run` without sudo.

---

## 9. Observability

Three layers of evidence per cycle:

1. **Structured logs** with grep-friendly tags:
   - `[GRPC]`, `[BRAIN]`, `[GATE]`, `[JX/M2c]`, `[JX/M2c-DRY]`, `[DRY]`,
     `[EXEC]`, `[SLIPSTREAM]`, `[ALT]`, `[KILL]`.
2. **Prometheus** scrape on `:9091`:
   - `arb_cycles_scanned_total`, `arb_cycles_selected_total`,
     `arb_dryrun_pnl_sol`, `arb_tx_size_bytes_bucket`,
     `arb_grpc_lag_seconds`, `arb_milp_solve_seconds`.
3. **Kill-switch flag-file** at `/tmp/solana-arb.kill` — touched by an
   operator or the watchdog stops the hot loop without restarting the
   process; metrics keep flowing for post-mortem.

A representative live line (from JX/M5 dry-run, 2026-04-27):

```
[DRY] L=6 | q=49.4444 SOL | pnl=+8.208667 SOL | ixs=11 | accounts=50
      | flash_fee=44500000 lamports | tip=4104333611 lamports
      | tx_size: no_alt=2081B with_alt=597B max=1232B
      | fits_no_alt=false fits_with_alt=true
```

---

## 10. Security boundaries

- The boot keypair lives **only on disk**, at the path declared in
  `[wallet] keypair_path`. It is never logged, never serialised. The bot
  exits on any read/parse failure (validated 2026-04-27).
- AllenHark API key is in `[allenhark] api_key` (TOML). The repo's
  `.gitignore` excludes `*.json` keypairs and any file matching
  `**/keys/**`, but **TOML configs with secrets are committed** today — this
  is acceptable because the secrets are co-tenant scoped. A future
  hardening (P3 in ROADMAP) will move them to `--config-secret <path>` env.
- Kill-switch is file-based to keep it readable from any TTY; future
  hardening: SIGUSR1 + JSON-RPC kill endpoint.
- No outbound network besides RPC, gRPC, QUIC/HTTPS to whitelisted hosts.

---

## 11. References

- [`docs/WHITEPAPER_2026-04-28.md`](WHITEPAPER_2026-04-28.md) — institutional
  architecture document (≈3 500 words): exec summary, theoretical foundations,
  performance gates, operational track record, **real expansion possibilities**.
- [`PHASE_H_SESSION_RECAP_2026-04-27.md`](../PHASE_H_SESSION_RECAP_2026-04-27.md)
  — Phase H closing report, fixes catalogue G1/H-2c/H-3/H-4/H-5, soak metrics,
  resume plan for tomorrow.
- `README.md` — operator runbook + JX/M5 + Phase G'/H fix tableaux.
- `ROADMAP.md` — full session history + next-session checklist.
- `docs/TRADING_FLOW.md` — sequence + state diagrams (UML mermaid),
  including G1 expansion and H-5 pre-flight.
- `docs/REPO_TREE.md` — full file tree with annotations.
- `docs/SOAK_6H_GPRIME_REPORT.md` — Phase G' airworthiness certificate.
- `docs/SOAK_24H_T1H40_FINDINGS.md` — pre-G' deep analysis (origin of TR2/G1/GR1).
- `docs/THEGRAPH_ECOSYSTEM_AUDIT.md` — 71 KB audit of The Graph's 7 products,
  Token API REST = lowest-hanging fruit, Substreams for backtest only.
- `docs/dryrun_M4_2026-04-26.md` — last localnet dry-run report.
- `docs/p42_flash_loan_validation.md` — Kamino/Solend wiring proof.
- `docs/ALLENHARK_COLOCATION_FRANKFURT.md` — colo + IP whitelisting.
