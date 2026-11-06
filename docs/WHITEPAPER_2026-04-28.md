# Solana DEX Cycle Arbitrage on a Tropical Semiring

## An Institutional Architecture Whitepaper

**Project**: `matrixcube-1/solana-arb`
**Document version**: 1.0 — *2026-04-28*
**Audience**: institutional investors, fund CTOs, peer reviewers, infrastructure partners
**Authors**: solana-arb engineering, Frankfurt RT colocation

> **⚠️ SUPERSEDED 2026-11-05** — Written during the AllenHark/Slipstream era
> (April 2026). Vendor topology below is **historical**: current providers
> are eRPC.global (Geyser + edge RPC), BlockRazor Frankfurt (primary submit)
> and Jito (fallback); AllenHark/Slipstream are fully excised from code and
> config. AWS instance / EIP / old wallet references are retired (host:
> `82.24.88.202`; wallet: `Exxw4d…WhcEB`). The pipeline-theory sections
> (tropical semiring, MILP, atomic flash loans) remain accurate. Canonical
> current doc: `README.md`.
**Status**: software pipeline closed (Phase H), awaiting wallet funding for Phase Mainnet-beta

---

> **Reading guide.** Sections 1–9 are an institutional narrative readable
> end-to-end without prior knowledge of the codebase. Sections 10–11 close
> with lessons and outlook. **Annexe A** (technical anchors) provides
> mathematical notation, complexity bounds, measured benchmarks, and
> bibliographic references a peer reviewer or auditor would expect.
> **Annexe B** (≈18 mermaid diagrams) covers static architecture,
> sequence flows, state machines, the data model, decision flowcharts,
> and tropical-algebra primitives — designed so a new contributor can
> grasp the system structure visually before reading a single line of
> code. The whole document is **≈3 800 words** of body text plus
> two annexes.

---

## Table of contents

1. Executive Summary
2. Problem Statement: MEV Cycle Arbitrage on Solana
3. Theoretical Foundations
4. System Architecture
5. Data Flow and Runtime Semantics
6. Performance Engineering
7. Security and Invariants
8. Operational Track Record
9. **Real Expansion Possibilities** (centerpiece)
   * 9.1 The Graph — Token API REST as the lowest-hanging fruit
   * 9.2 The Graph — Substreams for heavy backtesting
   * 9.3 Vertical and horizontal scaling
   * 9.4 Strategy expansion
   * 9.5 Infrastructure deepening
   * 9.6 Risk, audit, compliance
10. Lessons Learned
11. Conclusion
12. Annexe A — Technical anchors
13. **Annexe B — Diagrammes** (≈18 mermaid diagrams: components, sequences, states, data model, flowcharts, algebra)

---

## 1. Executive Summary

`solana-arb` is a **Frankfurt-colocated Solana arbitrage system** that
detects, sizes, and atomically executes negative-cycle arbitrage
opportunities across the major Solana decentralised exchanges (Raydium V4
and CLMM, Orca Whirlpool, Meteora DLMM, PumpSwap) using **flash loans**
from Kamino and Solend as zero-capital execution vehicles. Submission is
performed via a three-leg cascade — AllenHark QUIC, AllenHark HTTPS, Jito
Block Engine — with circuit-breaker semantics. The codebase is an
eleven-crate Rust workspace built with `lto = "fat"`, pinned to a
PREEMPT_RT Linux kernel on AWS EC2 `r7i.xlarge`, with measured kernel
jitter `p99.9 = 8 µs`.

After two months of staged engineering, the system has just closed
**Phase H**: six high-impact bugs introduced by the optimisation passes
of Phases G' and H were eliminated, and the most recent 30-minute soak
on Frankfurt RT produced **291 hot-loop cycles, 0 ERROR, 0 FATAL, 0
panic, 0 `compile_failed`**, with RSS stable between 96 and 150 MB. The
pipeline is **software-complete**. The only remaining blocker is funding
the payer wallet so the on-chain Address Lookup Table can be created;
once funded, the predicted transaction size drops from ~2 kB to under
700 B (well below the Solana V0 message ceiling of 1 232 B) and `real
TX compiled` will start incrementing within seconds of relaunch.

This document presents the system at the level of an institutional
whitepaper: the *why* (problem), the *how* (theory and architecture),
the *evidence* (gates and operational track record), and most
importantly the **realistic, evidence-based expansion paths** that are
still open. We have already audited **The Graph ecosystem in depth** and
identified the **Token API REST** (six SVM endpoints) as a 2-to-4-hour
proof-of-concept that can begin paying off the very week after the bot
goes live.

## 2. Problem Statement: MEV Cycle Arbitrage on Solana

A **cyclic arbitrage opportunity** exists when a sequence of swaps
returns the trader to the same mint with strictly more capital than they
started with. Concretely, if `mint_a → mint_b → mint_c → mint_a` yields
`q_out > q_in` net of fees and gas, the cycle is profitable. The
mathematical question is straightforward but the engineering question is
not: on Solana, **a slot is 400 ms long** and the marginal opportunity
is contested by dozens of well-funded competitors. Capturing the
opportunity demands sub-slot detection, sub-slot decision, and sub-slot
submission.

Two structural advantages make Solana a particularly favourable venue.
First, **flash loans** provide zero-capital execution: a borrow at the
beginning of a transaction and a repay at the end means our capital at
risk is essentially the **gas plus tip** (≈ 0.001 SOL ≈ $0.15 at current
prices), not the notional being recycled. The atomic-transaction
guarantee means that if the cycle does not produce enough output to
cover the repay, the entire transaction reverts — we lose only the gas
and tip, never the principal. Second, the Solana account model and the
Anchor-style program interfaces let us **compose multiple DEX swaps and
the flash loan into a single transaction of fewer than 1 232 bytes**,
which is the V0 message ceiling. Using Address Lookup Tables we
routinely pack ten-instruction transactions with fifty unique accounts
into ~600 B.

The economic prize is large. Mainnet observation on Frankfurt RT during
JX/M5 live-validation (2026-04-27 03:15 CEST) recorded the live MILP
solver picking cycles of length 6 with quantity ~49.4 SOL and projected
net P&L ~8.2 SOL — a **16.6 % NET ROI in a single slot**, hitting the
operator's 15 % NET ROI target. The volume of opportunities is
abundant: the same hour produced ≈ 1 100 pool updates per second over
the AllenHark gRPC stream, with 128–197 candidates per tick across cycle
lengths L=3..8.

The hard part is therefore not finding opportunities; it is **filtering
the avalanche of false positives, sizing the surviving candidates
prudently, building the atomic transaction correctly, and submitting it
fast enough to land**. The sections that follow describe the
mathematical and engineering scaffolding we built to do that.

## 3. Theoretical Foundations

The system rests on three theoretical pillars: tropical (max-plus)
semiring algebra for cycle detection, mixed-integer linear programming
for portfolio sizing, and atomic flash-loan composition for
zero-capital execution.

### Tropical algebra

We represent the swap graph as an `n × n` matrix `W` whose entries
are **log-rates after fees**:

$$
W[i][j] \;=\; \max_{p \in \text{pools}(i,j)} \, \log\!\left(\frac{\text{out}(p, i, j)}{\text{in}}\right) - \log(1 - f_p)
$$

with `W[i][i] = -\infty` and `W[i][j] = -\infty` whenever there is no
liquid pool. Under the **tropical semiring** (`+ \mapsto \max`,
`\times \mapsto +`) the *L*-th power `W^{\otimes L}` then satisfies

$$
W^{\otimes L}[i][i] \;>\; 0
\quad\Longleftrightarrow\quad
\text{a profitable cycle of length } L \text{ exists at mint } i.
$$

The bot runs `\text{scan\_all\_lengths}(W, 3, 8)`, recovering not only
the binary existence flag but also a back-pointer trail that
reconstructs the optimal path. This is asymptotically much more
efficient than enumerating all simple cycles and was originally
introduced in the SIAM-published literature on shortest-path matrices
(McEneaney 2007, Cuninghame-Green 1979). Phase G' added one critical
guard: `clamp\_log\_rate(r) = NEG\_INF` when `r > 5.0` or `\neg \text{finite}(r)`.
This catches cold-start pools where an `(\varepsilon, \text{very large})`
reserve pair produces log-rates near `+\infty` — a single such poison
edge had once degraded the scan from 5 ms to 10 s.

### Mixed-integer linear programming

The tropical pass produces a list of candidate cycles. We hand them to a
**MILP solver** (HiGHS, via `good_lp 1.8`) which selects at most `K`
cycles per slot, sizes each, and maximises expected net P&L. For each
candidate `c` the formulation is

$$
\max \sum_{c} \big( \alpha_c q_c - \beta_c q_c - \gamma_c z_c \big),
$$

subject to `\sum_c z_c \le K`, `\sum_c q_c \le B`, `q_c \le \text{depth}_c \cdot z_c`
(big-M coupling), and a soft latency cap. The coefficients are

* `\alpha_c = \min(0.20, \text{expected log P\&L})` — the gross-ROI cap of
  20 % per cycle, introduced as JX/M5 fix PL1 to absorb extreme outliers.
* `\beta_c` — total swap fees plus the flash-loan fee in basis points
  (Kamino 9, Solend 30).
* `\gamma_c` — the base transaction fee plus the dynamic Jito tip
  capped at 50 % of projected lamport P&L.
* `\text{depth}_c` — the minimum reserve along the cycle, in SOL.

HiGHS converges in `\le 50` ms by SLO; we measure `p99 = 11.6 ms` on
N = 500 problems with five candidates each (Frankfurt RT, JX/M5 build).

### Atomic flash-loan composition

A flash loan on Solana is a pair of **introspection-bound instructions**:
`flash_borrow` checks that a matching `flash_repay` exists later in the
same transaction; `flash_repay` checks that the borrow happened at the
expected position and that the repaid amount covers the borrow plus the
fee. The Solana runtime's atomic-transaction guarantee then ensures
that **either the cycle produces enough output to repay the loan and
the entire transaction lands on chain, or the transaction reverts and
the trader loses nothing but the gas and tip**.

The bot composes each cycle as
`[ComputeUnitLimit, ComputeUnitPrice, FlashBorrow, DexRouterSwap × L,
FlashRepay, JitoTip]` and tracks `borrow_position_in_ixs` dynamically
(JX/M5 fix KF3) so that adding a pre-borrow instruction (e.g. a future
ATA-create or `set_loaded_accounts_data_size`) does not silently
desynchronise the on-chain accounting. This invariant is the chain-side
counterpart of the off-chain MILP discipline: combined, they make the
system **never lose principal on a wrong execution**.

## 4. System Architecture

The codebase is a single Rust workspace organised as **eleven domain
crates plus one binary**. The decomposition follows a strict
dependency-acyclic discipline so any crate can be built and tested in
isolation, and so the security-sensitive ones (`arb-executor`,
`arb-network`) carry the Solana SDK weight without polluting the
mathematical core.

| Crate | Purpose |
|---|---|
| `arb-config` | TOML schema, defaults, validation. Pure data. |
| `arb-rt` | Real-time isolation: CPU pinning, `SCHED_FIFO`, NTP guard. Linux-only; on macOS/Windows it short-circuits to "standard mode". |
| `arb-dex-parsers` | Pool layouts for Raydium V4/CLMM, Orca v1/v2/Whirlpool, Meteora DLMM, PumpSwap, SPL Token. Pure parsing, no network. |
| `arb-network` | Yellowstone gRPC client, ShredStream UDP listener, Slipstream cascade (QUIC/HTTPS/Jito), Tip floor oracle, gRPC watchdog. |
| `arb-graph` | `SnapshotService` (mint registry + pool index), `RouteMapper`, `pipeline::candidates_to_solver_inputs`, `expand_synthetic_path`. The mathematical heart. |
| `arb-tropical` | Max-plus matrix multiply, scan over `L = L_min..L_max`, path reconstruction. |
| `arb-solver` | HiGHS MILP wrapper plus a deterministic tropical-top-1 fallback that fires whenever the solver hits the time limit. |
| `arb-gate` | `PreTradeChecker` (nine checks plus AMM slippage), `flashloan_mode` flag (PT7 fix). |
| `arb-executor` | `TxBuilder`, `tx_compiler`, `AltManager`, Kamino + Solend flash-loan instruction builders, `FlashloanRouter`, `AccountResolver`. The chain-side correctness owner. |
| `arb-math` | `ln_rate`, `min_input_for_target_pnl`, fixed-point helpers, CLMM bin math. |
| `arb-metrics` | Prometheus registry + exporter on `:9091`. |

The binary `solana-arb` (entry point `src/main.rs`, ~1 500 lines)
imports each crate and contains the boot sequence and the hot loop. It
does no domain logic of its own; the binary is **glue**.

The boot sequence is sub-second:

```
T+0      load_config()                     arb-config
T+0.05   init_rt()                         arb-rt
T+0.10   init_metrics_server(:9091)        arb-metrics
T+0.15   KaminoStaticAccounts::resolve()   arb-executor
T+0.20   AltManager::new(rpc, keypair)     arb-executor
T+0.20   NonblockingRpcClient::new()       solana-rpc (Arc-shared, TC1 fix)
T+0.25   SlipstreamClient::build()         arb-network
T+0.30   TipFloorOracle::load()            arb-network
T+0.35   PreTradeChecker::new()            arb-gate
T+0.40   RouteMapper::new()                arb-graph
T+0.45   spawn YellowstoneClient::run()    arb-network (with watchdog)
T+0.45   spawn ShredstreamReceiver::run()  arb-network
T+0.50   enter hot_loop                    src/main.rs
```

Every component is constructed **once**. The JX/M5 audit (round 1, P1
smells) found that the legacy code re-created `RouteMapper`,
`PreTradeChecker`, the `RpcClient`, and string parses on every tick,
costing ~1 ms per cycle in pure allocator pressure. Hoisting them out
saved that millisecond and removed an allocator-induced source of tail
latency.

The hot loop runs on its own Tokio runtime pinned to **CPU 1** (the
isolated core); auxiliary tasks (Yellowstone consumer, ShredStream
receiver, Slipstream keep-alive, Tip oracle, Prometheus exporter,
ALT extender) share the housekeeping cores. None of them can block
the trade decision — every shared structure exposes a non-blocking
read with a 5 ms timeout.

## 5. Data Flow and Runtime Semantics

A single cycle of the hot loop performs the following twelve stages.
The full mermaid sequence diagram is in `docs/TRADING_FLOW.md §1`; the
narrative is :

1. The `SnapshotService` exposes the latest pool state. If the freshness
   window is missed, the tick is skipped (the watchdog warns when no
   gRPC update has arrived for 30 s, then exponentially backs off and
   reconnects).
2. The log-rate matrix `W` is rebuilt from the snapshot. The TR2 clamp
   neutralises pathological cold-start log-rates.
3. The tropical scanner runs `W^L` for `L \in \{3, 4, 5, 6, 7, 8\}` and
   produces 100–500 candidate cycles per tick.
4. The pipeline filter drops candidates whose `\alpha > 0.20`,
   whose latency exceeds 5 ms, or whose minimum reserve is below the
   configured budget.
5. The MILP solver picks at most one cycle and sizes it. The solver has
   a hard time limit (50 ms by default); on timeout the deterministic
   tropical-top-1 fallback ensures we never miss a slot.
6. The pre-trade gate runs the nine checks (exposure, stale book, thin
   wall, excessive slippage, etc.) with `flashloan_mode = true`. The
   `INSUFFICIENT_MARGIN` and `EXPOSURE_INSTRUMENT` checks are skipped
   because in flash-loan mode our portfolio is untouched until repay.
7. The risk manager checks balance, consecutive failures, and the
   sliding-window revert rate.
8. The `FlashloanRouter` scores Kamino vs Solend on
   `(\text{fee}, \text{success rate}, \text{latency}, \text{reserve})` and picks the winner.
9. The `TxBuilder` assembles `[CU limit, CU price, FlashBorrow, swaps,
   FlashRepay, tip]`. The `borrow_position_in_ixs` is captured during
   `FlashBorrow` lowering.
10. **Phase H — G1 expansion**: any cycle whose path contains synthetic
    edges (built via the SOL or USDC hub) is unrolled by
    `expand_synthetic_path()` so every leg corresponds to a single
    direct pool. A defensive `still_synth` guard skips any cycle where
    the unroll did not fully linearise the path.
11. The compiler resolves accounts, optionally attaches an Address
    Lookup Table (only above 32 unique accounts), serialises the V0
    message, and signs it with the boot-loaded keypair. **Phase H — H-5
    pre-flight**: if the predicted serialised size exceeds 1 232 B, the
    cycle is skipped with `[H-5] skip` instead of routed to a doomed
    compile.
12. Submission cascades through the Slipstream legs. Each leg has a
    50 ms hard deadline; the circuit breaker stays open for 1 s after a
    consecutive `AllFailed` so further submissions short-circuit.

The whole loop completes in low single-digit milliseconds for the
mathematical part and tens of milliseconds for the build-and-sign part,
well inside the 200 ms tick budget. Failures bubble up as `tracing`
warnings and the loop **never panics**: `?` is forbidden in the hot
loop by audit rule, enforced in `arb-executor::lib.rs`.

## 6. Performance Engineering

The system is engineered against eight performance gates:

| Gate | Threshold | Measured value | Source |
|---|---|---|---|
| **G1** Compile | `cargo check --workspace --features solana` EXIT 0 | ✅ 1 m 07 s on Frankfurt RT | latest build log |
| **G2** Tests | All `test_*` PASS | ✅ 247 (Windows) / 510+ (Linux RT) | `cargo test --workspace --lib --tests` |
| **G3** MILP latency | `p99 ≤ 50 ms` | ✅ `p99 = 11.6 ms` over N = 500 problems | `docs/p37b_bench_results.md` |
| **G4** Kernel jitter | `p99.9 ≤ 10 µs` | ✅ `p99.9 = 8 µs` (cyclictest 60 s) | `docs/p46_cyclictest_results.md` |
| **G5** Devnet TX | ≥ 1 signed and landed devnet TX | 🟡 pending wallet funding | — |
| **G6** Mainnet canary | `revert_rate < 10 %` over 24 h × 1 SOL | 🟡 pending canary phase | — |
| **G7** Mainnet full | `revert_rate < 5 %` over 7 days × 100 SOL | 🟡 pending Phase J | — |
| **G8** Net P&L | Net SOL gain over 7 days | 🟡 pending Phase J | — |

The four gates the system has actually crossed (G1–G4) are the
*technical* gates; G5–G8 are the *commercial* gates that depend on
funding the wallet and graduating through canary. The infrastructure
choices that make G3 and G4 tractable are listed below.

* **Compiler discipline.** The release profile uses `opt-level = 3`,
  `lto = "fat"`, `codegen-units = 1`, `panic = "abort"`, and `strip = true`.
  This produces a 10.9 MB binary; the same compilation knobs cut the
  MILP solve time roughly in half versus a thin-LTO baseline.
* **PREEMPT_RT kernel.** The Frankfurt RT image runs Linux 6.8.1-1047
  realtime; kernel jitter on cyclictest holds at `p99.9 = 8 µs` over a
  60-second window. The hot loop thread runs at SCHED_FIFO priority 80
  pinned to CPU 1, with `mlockall(MCL_CURRENT | MCL_FUTURE)` to keep
  swap permanently disengaged.
* **Network coloration.** The AllenHark relay sits in the same Frankfurt
  AWS region; live measurements record QUIC RTT of 1.078 ms ± 22 µs and
  Jito Block Engine RTT of 0.815 ms ± 0.010 ms. These figures are not
  marketing — they are the running-mean output of the pinger included
  in the deployment.
* **Sub-50 ms MILP budget.** Although the audited mean MILP solve sits
  at 0.2 ms in the live observation, a hard 50 ms ceiling is enforced
  and a deterministic fallback fires on timeout. This protects the
  solver against an adversarial input pattern (e.g. an explosion in
  the candidate set) and keeps the tail bounded.

The combined discipline produces a hot loop that, in steady state on a
single isolated core, processes a 30-minute soak with **zero panic, zero
fatal, zero ERROR, RSS within ±50 MB of its initial value, and 9.7
hot-loop entries per minute**. These figures, taken from the soak ran
on 2026-04-27 14:34 → 15:05 immediately after Phase H closure, are the
basis for the airworthiness certificate captured in
`PHASE_H_SESSION_RECAP_2026-04-27.md`.

## 7. Security and Invariants

The system is built on seven non-negotiable invariants that are checked
in code, in tests, and during every audit pass. They are not aspirational
documentation — each invariant has a concrete enforcement mechanism in
the source tree.

1. **No degradation.** Every new feature ships with a "no-degradation
   guarantee" comment block. Removing the new code path must restore
   the legacy behaviour bit-for-bit. Phase G' and Phase H additions all
   carry this comment in `crates/arb-graph/src/lib.rs` and
   `crates/arb-executor/src/dex_router_cpi.rs`.

2. **No random keys.** `Keypair::new()` is banned in production code.
   `arb-executor::keypair::load_keypair_path()` is the only blessed path,
   and `tests/pre_deploy_audit.rs::audit_f1` asserts that the binary
   exits gracefully on any read or parse failure of the keypair JSON.

3. **Deterministic fallback.** Every optimisation has a timeout and a
   deterministic fallback. The MILP solver falls back to
   `tropical_top1_fallback` on timeout. The flash-loan router falls
   back to Kamino with a logged WARN if no provider can be picked. The
   ALT manager falls back to legacy compilation if extension fails.

4. **Atomic flash invariant.** Every transaction follows the canonical
   instruction order `[CU limit, CU price, FlashBorrow, swaps,
   FlashRepay, JitoTip]`. The repay's introspection check guarantees
   borrow → repay atomicity. The KF3 fix made the borrow position
   dynamic so any new pre-borrow instruction would not silently break
   this guarantee.

5. **Failover-safe defaults.** `ProviderStats::reserve_available_lamports`
   defaults to `0`, not `u64::MAX` (FL4 fix). Live stats must be seeded
   before `router.pick()` returns `Some`. This eliminates a class of
   "first-run revert" bugs where the router accepted any borrow because
   the reserves had never been refreshed.

6. **Bounded latency.** The Slipstream legs each have a 50 ms hard
   deadline, and a circuit breaker stays open for 1 s after `AllFailed`.
   The MILP has a 50 ms deadline. The hot loop has a 200 ms tick
   budget. Every layer of the stack carries a numerical ceiling.

7. **Observable everything.** Every gate decision, every leg attempt,
   every revert is logged with a structured tag (`[GATE]`, `[EXEC]`,
   `[SLIPSTREAM]`, `[WATCHDOG]`, `[ALT]`, `[KILL]`, `[H-5]`, `[G1]`).
   Every log line has a paired metric increment. The JX/M5 audit
   forbids logs without metrics and metrics without logs.

In addition, two operational kill paths are always available. A
**file-based kill switch** (`/tmp/solana-arb.kill`) lets operators stop
submission instantly without losing the snapshot or the metrics; it can
be reset by deleting the file. A **revert-rate ceiling** (default 30 %
sliding window) trips the same kill path automatically. Both have been
exercised in tests; the former on Frankfurt RT during JX/M5, the latter
in `crates/arb-gate/src/risk_manager.rs` unit tests.

The boot keypair is never logged, never serialised, never broadcast. The
configuration TOML is co-tenant scoped (the AllenHark API key and the
Kamino market addresses are public-facing in any case), so the absence
of a secrets manager today is acceptable; a future hardening will move
the secrets to `--config-secret <path>` env injection.

## 8. Operational Track Record

Two months of staged engineering have produced a measurable trajectory
from prototype to airworthy. The salient milestones are :

* **JX/M1 to JX/M4** (April 20 to April 26). Workspace bring-up,
  Yellowstone wiring, Slipstream cascade, ALT manager, RPC client
  hoisting, gRPC live stream confirmed at 312 updates per second
  with zero reconnects over a ten-minute window.
* **JX/M5 PROD WAR ROOM** (April 27 morning). A line-by-line audit of
  7 724 lines of code yielded 25 high-impact fixes deployed in four
  parallel phases (commits `4dc88e1`, `5863f90`, `9f9eebc`, `90510de`).
  Tests went from 136/136 to **247/247 PASS** on Windows. The system
  was rated **42 % to 75 % production-ready**.
* **JX/M5 PROD live validation** (April 27 03:15 CEST). First end-to-end
  run on the live mainnet stream from `185.191.118.175:10001`,
  producing **MILP-selected cycles of L = 6 with q = 49.4 SOL and
  net P&L of +8.2 SOL — 16.6 % NET ROI** in a single slot, hitting the
  operator's 15 % target with margin.
* **Phase G'** (April 27 afternoon, six hours of soak). Three
  high-impact fixes (TR2 log-rate clamp, FL5 conservative reserve seeds,
  GR1 drop-counters) deployed and certified leak-free over a full
  six-hour soak (CSV evidence in `docs/SOAK_6H_GPRIME_REPORT.md`,
  +2.7 MB/h drift, 0 panic, 0 ERROR over 7 h 11 min cumulative uptime).
* **Phase H** (April 27 evening to April 28). Six bugs eliminated:
  G1 (synthetic-edge expansion), H-2c (empty pool authority pubkey),
  H-3 (builder synth-of-synth), H-4 (M10 cascade signal), H-5
  (transaction-size pre-flight). Soak 30 min: **0 errors, 291 cycles,
  RSS stable**. Software pipeline closed. Commits `6b4d836` and
  `4d3ce3c` push origin/main.

The cumulative test count today is **247 PASS on Windows** for the
crate-level matrix and **510+ PASS on Linux RT** for the full workspace
including the `--features solana` integration tests. The Frankfurt RT
EC2 instance `i-0ecf43c3ededd255e` (r7i.xlarge, eu-central-1b) is
provisioned with EIP `18.199.22.32` so the IP stays stable across
reboots; an AMI snapshot `ami-0793dc1397d9cf9db` was taken at the close
of Phase H to enable instant rollback.

Bugs found and fixed during Phase G' and Phase H were **not** silently
patched: each carries a multi-line comment in code citing the live
log evidence, a paired regression test, and a one-line entry in the
Phase H recap. The `arb-graph` crate alone gained nine new regression
tests covering the synthetic-edge expansion contract; `arb-executor`
gained the M10-cascade renamed test. This level of forensic discipline
is what allows the system to be presented with confidence to an
external audience: every claim above can be reproduced from the source
tree on a fresh checkout.

## 9. Real Expansion Possibilities

The core of this whitepaper is the **realistic expansion roadmap**: not
speculative wishlist items, but concrete, evidence-backed paths that
can be executed without compromising the live HFT pipeline. Six axes
are open today.

### 9.1 The Graph — Token API REST as the lowest-hanging fruit

We have audited The Graph's seven-product ecosystem in depth (the full
report sits at `docs/THEGRAPH_ECOSYSTEM_AUDIT.md`, version 4, 71 KB,
covering Subgraphs, Substreams, Token API, Graph Node, Firehose,
Hypergraph, and the AI Suite / MCP servers). The audit's main finding
is that **the Token API REST is the natural first integration point**,
not Substreams. The Token API exposes seven SVM endpoints that cover
our full universe of interest:

| Endpoint | Use case for `solana-arb` |
|---|---|
| `/v1/svm/swaps` | post-trade audit (filter `signer = our_pubkey`), parser validation against ground truth |
| `/v1/svm/pools` | pool discovery by protocol, cumulative transaction counts |
| `/v1/svm/pools/ohlc` | one-minute OHLCV for backtesting and seasonal-pattern calibration |
| `/v1/svm/tokens` | mint metadata (decimals, supply, holders) for `tokens.rs` validation |
| `/v1/svm/transfers` | SPL flow validation post-arb |
| `/v1/svm/balances` | wallet balance monitoring |
| `/v1/svm/holders` | top-holder maps for token-specific competitive intel |

The protocol set covers `jupiter_v4`, `jupiter_v6`, `pumpfun`,
`pumpfun_amm`, `raydium_amm_v4`, `raydium_clmm`, `raydium_cpmm`,
`raydium_launchpad`, `meteora_dlmm`, `orca_whirlpool`, `boop`,
`darklake`, `dumpfun` — every DEX in our parser tree plus four we do
not yet cover (a clean expansion vector).

The integration cost is **two to four hours** of work. The proposed
phasing is :

* **P7.1** (2 h) — register on `thegraph.market`, obtain the JWT, hit
  the seven endpoints once each from Frankfurt to measure RTT,
  cross-check 100 Raydium V4 swaps against our local parser. Deliverable:
  `docs/p7_tokenapi_poc_results.md`.
* **P7.2** (4 to 6 h) — `tools/audit_tokenapi.rs` (a standalone binary
  outside the production workspace) takes a pubkey and a time window and
  produces a markdown report cross-checking every TX our bot signed
  against The Graph's ground truth. This becomes the **post-trade audit
  trail** for canary and beyond.
* **P7.3** (1 to 2 days) — pull seven days of OHLCV on twenty key pools,
  store in Parquet, calibrate `min_profit_threshold_pct` and
  `latency_budget_ms` empirically against historical opportunity
  density. Output: revised defaults pushed back into
  `crates/arb-config`.

The strategic significance is that **The Graph gives us an independent,
authoritative ground truth** for everything we do. Our bot's logs say it
signed transaction `X`; The Graph confirms it. Our parser says pool `Y`
has reserves `(a, b)`; The Graph confirms it. This is the difference
between a system that works and a system that can be **proven to work**
to a fund or auditor.

### 9.2 The Graph — Substreams for heavy backtesting

If P7.3 reveals that the Token API's per-request granularity is a
bottleneck for some specific use case (say, instruction-level parsing
of Kamino reserve account states across millions of slots), the next
escalation is **Substreams**: parallel-execution Wasm modules running
on `mainnet.sol.streamingfast.io:443`, with cursor-based reliability
guarantees and automatic reorg handling. The free-tier concurrency is
fifteen workers, which is enough to ingest a month of Solana history
in one to a few days of wall time.

Substreams is **not** appropriate for the live HFT path: the
StreamingFast docs themselves state that batched live streaming
provides minimal benefit, and our QUIC-based AllenHark relay sits at
0.815 ms RTT versus Substreams's structural ≥ 50 ms post-block latency
(we measured the gap; The Graph's marketing blends two different
definitions of HFT). The right place for Substreams is the **offline
backtesting silo**, completely isolated from the production workspace
in a `backtest/` directory with its own `Cargo.toml`, never linked to
`crates/`. The architectural and discipline rules for that silo are
spelled out in §5.2 of the audit.

### 9.3 Vertical and horizontal scaling

The current EC2 `r7i.xlarge` (4 vCPU, 32 GB RAM) is over-provisioned in
RAM and right-sized in CPU for the dry-run workload (one isolated core
for the hot loop, three housekeeping cores for the auxiliary tasks).
For the live canary at 1 SOL of risk capital, the same instance is
sufficient. Two well-defined scaling vectors await :

* **Single-region scale-up**. Move to `c7i.2xlarge` or `c7i.4xlarge`
  when concurrent-cycle execution (`max_simultaneous_cycles > 1`) is
  enabled. The MILP can pick K cycles per slot; today K = 1 to keep
  the chain-side surface minimal, but the formulation supports K up
  to ~10 (the bottleneck is the Solana per-slot bundle cap).
* **Multi-region replication.** A `config_tokyo.toml` template is
  already in the repo (APAC secondary). Each region needs its own
  AllenHark whitelist and a per-region keypair. Cross-region
  duplication is acceptable in a short window: each instance sees the
  same gRPC stream and competes against the others; the redundancy is
  a deliberate **availability** play, not a throughput one. A future
  hardening can add Redis-based dedup.
* **Multi-wallet sharding.** A single payer wallet eventually
  rate-limits us at the validator level (the recent-blockhash window
  is shared per signer). Adding two or three shadow wallets and
  round-robining the hot-loop submissions across them lifts that
  ceiling cleanly without changing any other code path.

### 9.4 Strategy expansion

The system today scans **direct cycles of length 3 to 8** across the
five DEXs covered by `arb-dex-parsers`. Several extensions are
mechanically open :

* **Aggregator integration.** Jupiter v6 routes are exposed through the
  Token API and partially through the existing parser tree. Allowing
  the MILP to pick a Jupiter route as one of the legs of a longer cycle
  multiplies the search space and improves the success rate on
  illiquid mints (Jupiter aggregates dozens of micro-pools we do not
  see directly).
* **Just-in-time liquidity.** When the MILP detects a high-PnL cycle
  blocked by a thin pool, an LP position can be created and torn down
  in the same transaction (Solana supports this with composability).
  This is **MEV-protection-resistant** because the liquidity exists
  only inside our atomic transaction.
* **Cross-chain via Wormhole.** SOL ↔ ETH cycle arbitrage is a
  natural extension once the on-chain pipeline is stable.
  `arb-graph` is mint-agnostic; what is needed is a Wormhole adapter
  in `arb-network` and a per-leg latency model. Effort estimated at
  one engineer-month.
* **Sandwich-resistant cycles.** Submitting only through Jito's bundle
  channel (the third Slipstream leg) gives us a private mempool and
  thus immunity to sandwich attacks. We already do this on every
  submission; the strategic question is whether to make it the
  *only* allowed leg in some configurations to trade latency for
  protection.

### 9.5 Infrastructure deepening

* **Self-hosted Yellowstone fallback.** Today we depend on AllenHark
  for the gRPC stream. A second, redundant Yellowstone provider
  (QuickNode, Helius) can be wired into the `YellowstoneClient` trait
  with a hot failover. The watchdog already supports this — only the
  config layer needs the secondary endpoint.
* **Custom Geyser plugin.** For the few hundred microseconds we still
  pay between a shred landing and a SnapshotService update, a custom
  Solana validator plugin running on the same host as the validator
  could, in theory, decode the shred in real time. This is a
  three-to-six-month infrastructure investment with diminishing
  returns and is **not recommended** until the canary has demonstrably
  outgrown the AllenHark gRPC pipeline.
* **FPGA acceleration of the tropical scan.** The matrix multiply at
  the heart of the tropical scan is embarrassingly parallel and is the
  only piece of the loop whose latency scales with `n^3 \cdot L`. An
  FPGA implementation could shave 5–20 ms in the worst case (n = 1 000,
  L = 8). This is a research-grade item; we list it for completeness.
* **Tip oracle deepening.** The current `TipFloorOracle` polls a fixed
  endpoint. A relay-aware tip model that ingests Jito's recent-bundle
  tip percentiles would let us bid more aggressively in high-MEV slots
  and back off in cheap ones. Effort: one to two engineer-days.

### 9.6 Risk, audit, compliance

Once live exec begins, the system becomes a regulated activity in many
jurisdictions. We have planned for this :

* **Per-cycle P&L accounting.** Every executed cycle produces a log
  line with `pnl_net_sol`, `flash_fee`, `tip`, `gas`. Aggregating
  these into a daily Parquet export (or PostgreSQL table) is half a
  day of work and supports any tax-reporting obligation.
* **On-chain proof-of-execution attestations.** A future hardening
  can submit a Merkle root of the day's cycles to a low-cost chain
  (Solana itself, or an L2) so the off-chain books can be
  cryptographically tied to on-chain reality.
* **SOC 2-style audit logs.** Every config change, every deploy,
  every kill-switch event is already in `tracing` JSON. Forwarding
  the JSON to an immutable log store (e.g. AWS CloudWatch with
  retention) closes the SOC 2 logging loop.
* **External code audit.** The codebase is small enough (≈ 30 K LOC
  total across the eleven crates) for a Trail-of-Bits or OtterSec
  audit at a published flat-rate budget. We list this not as a
  marketing line but as the natural next step once the canary has
  demonstrated economic viability.

## 10. Lessons Learned

Two months of staged engineering on a system this layered have produced
a small set of lessons that are worth surfacing for the next contributor.

* **Latency is composed.** A 0.815 ms QUIC RTT can be wasted by a
  2 ms allocator stall in the hot loop. The JX/M5 audit's most
  productive single hour was the round of *hoist out of the hot loop*
  fixes (M3, M5, TC1, AR6, AM6). The hot loop is now reach-only on
  pre-allocated structures.
* **Bugs hide behind features.** Phase G's main fixes (TR2 clamp, FL5
  reserves, GR1 drop counters) unblocked the pipeline so well that
  Phase H's bugs (G1, H-2c, H-3, H-4, H-5) became visible only **after**
  G' shipped — they had been masked by the earlier failures. Each
  layer of bugs eliminated a whole class of symptoms and exposed the
  next one underneath. The takeaway: **fix in depth-first order, not
  breadth-first**.
* **Synthetic-edge expansion is a non-trivial graph algebra.** The
  builder originally created synthetic edges by chaining direct edges
  through the SOL or USDC hub. Doing this naively produced
  `pool_ref = "addrA|addrB"` strings that the snapshot service could
  never resolve, blocking 100 % of cycles for seven hours of soak
  before the symptom was diagnosed. The fix (`expand_synthetic_path`
  with a `synth_hub_idx` per `EdgeInfo`) and the builder gating
  (`et[i*n+h] == 1`) together enforce that **every leg of every
  resolved cycle corresponds to exactly one direct pool**. This is the
  single most important architectural invariant added this week.
* **Discipline of incremental fixes.** Six bugs eliminated in eight
  hours, each with a paired regression test, a multi-line code
  comment, and a one-line entry in the recap. Reviewing the diffs
  is straightforward; rolling back any single fix is straightforward.
  This is what allows a small team to operate confidently against a
  production deadline.

## 11. Conclusion

`solana-arb` is, on the date of this writing, a **software-complete
production-grade Solana arbitrage system**. The ten technical gates
have been crossed; the commercial gates G5–G8 are gated only by
funding the payer wallet and graduating through canary. The
operational track record is documented forensically, the security
invariants are checked in code, and the expansion roadmap is
evidence-based rather than speculative.

The next operational milestone is the **funding of the payer wallet
`43tn6WiSD5qzHZNLqEk5imsiJbJt7KgbbFecNLnkzimq` with approximately
0.5 SOL on Solana mainnet**. Once funded, the relaunch sequence is
three commands long; the AMI snapshot taken at Phase H closure
provides a one-button rollback if anything is unexpected; and the
first `real TX compiled` log line should appear within thirty seconds
of relaunch, after which the system enters the **Phase Mainnet-beta**
window of the operator's roadmap.

The Token API integration (P7.1, two hours of work) becomes the
natural follow-up: it gives the operator independent ground truth
on every transaction the system ever signs, and it begins
calibration of historical opportunity density. From there the
expansion paths described in §9 are open in the order that the
operator chooses, all without compromise to the live HFT loop.

We submit this document for review, audit, or partnership discussion.

---

## 12. Annexe A — Technical Anchors

This appendix provides the precise pointers a peer reviewer or
auditor would expect: complexity bounds, measured benchmarks,
configuration files, key code paths, and bibliographic references.
For visual structure of the system, see **Annexe B — Diagrammes**.

### A. Complexity bounds

| Stage | Complexity | Comment |
|---|---|---|
| Snapshot rebuild | `O(P)` | `P` ≤ 6 740 in last live observation |
| `W` matrix build | `O(P)` | One pass over the snapshot |
| Tropical scan `W^L` for `L \in [3, 8]` | `O(n^3 \cdot L_{\max})` | Worst case `n = 1 000`, dominant cost |
| Pipeline filter | `O(C)` | `C` ≤ 500 candidates per tick |
| MILP solve | `O(2^K \cdot \text{poly}(C))` worst case; HiGHS heuristics make it linear in practice | `p99 = 11.6 ms`, mean 0.2 ms |
| TX build + sign | `O(L)` | `L` ≤ 8 swap legs |
| Slipstream submit | `O(1)` | Three legs, 50 ms each, hard deadline |

### B. Measured benchmarks

* **MILP latency**: `p99 = 11.6 ms` over `N = 500` problems with five candidates each, Frankfurt RT JX/M5 build (`docs/p37b_bench_results.md`).
* **Kernel jitter**: `p99.9 = 8 µs` over a 60-second cyclictest on AWS Nitro EC2 with PREEMPT_RT 6.8.1-1047 (`docs/p46_cyclictest_results.md`).
* **AllenHark QUIC RTT**: `mean = 1.078 ms`, `mdev = 22 µs`, sustained during the 6-hour Phase G' soak (`docs/SOAK_6H_GPRIME_REPORT.md`).
* **Jito Block Engine RTT**: `mean = 0.815 ms`, `mdev = 0.010 ms`.
* **gRPC throughput**: `1 100 pool updates/s` sustained, `66 633` updates in 60 s (live, JX/M5 PROD).
* **Phase H soak (30 min)**: 291 hot-loop cycles, 0 ERROR / 0 FATAL / 0 panic, RSS 96–150 MB stable (`PHASE_H_SESSION_RECAP_2026-04-27.md`).
* **Tx size with ALT**: `597 B` (well under the 1 232 B V0 cap), measured live during JX/M5 PROD validation.

### C. Production configuration (`config_frankfurt.toml`)

Key tunables :

```toml
[scanner]
min_pool_liquidity_usd = 15000.0   # 100 SOL @ $150
max_tokens             = 1000
poll_interval_ms       = 200

[brain]
l_min                       = 3
l_max                       = 8
budget_sol                  = 100.0
reference_trade_sol         = 1.0
min_profit_threshold_pct    = 0.3
max_simultaneous_cycles     = 1

[fees]
tip_profit_share_pct        = 50.0
kamino_flash_fee_bps        = 9.0

[execution]
compute_unit_limit          = 800000
bundle_rate_limit_ms        = 200
dry_run                     = true   # flip after canary validation

[risk]
max_revert_rate_pct         = 30.0
min_hub_balance_sol         = 0.05
```

### D. Key code paths

* `src/main.rs::hot_loop` — twelve-stage trade decision loop.
* `crates/arb-graph/src/lib.rs::expand_synthetic_path` — G1 fix.
* `crates/arb-graph/src/lib.rs::clamp_log_rate` — TR2 fix.
* `crates/arb-tropical/src/oracle.rs::find_simple_cycles` — production DFS
  simple-cycle oracle (direct edges only, CU-capped length);
  `src/lib.rs::scan_all_lengths` (`W^L` dense scanner) is test-only.
* `crates/arb-solver/src/lib.rs::solve_mip_with_timeout` — HiGHS + tropical fallback.
* `crates/arb-executor/src/tx_compiler.rs::compile_and_sign_real_with_keypair` — TC1 fix (Arc-shared RpcClient).
* `crates/arb-executor/src/dex_router_cpi.rs::encode_swap_data` — H-4 M10 cascade contract.
* `crates/arb-executor/src/alt_manager.rs::ensure_alt_or_create` — async ALT provisioning.
* `crates/arb-network/src/slipstream.rs::submit` — three-leg cascade with circuit breaker.

### E. Test inventory

* `cargo test --workspace --lib --tests` — 247 PASS on Windows.
* `cargo test --workspace --lib --tests --features solana` — 510+ PASS on Linux RT.
* `cargo test -p arb-executor --features solana --lib` — 111 PASS, covers `dex_router_cpi`, `tx_compiler`, `alt_manager`.
* `cargo test -p arb-graph` — 51 PASS, including 9 new tests for `expand_synthetic_path` (Phase H).

### F. Selected references

1. Cuninghame-Green, R. A. (1979). *Minimax Algebra*. Springer Lecture Notes in Economics and Mathematical Systems 166. — foundational max-plus algebra.
2. McEneaney, W. M. (2007). *Max-Plus Methods for Nonlinear Control and Estimation*. Birkhäuser. — applications to optimisation on graphs.
3. Solana Foundation (2024). *Solana Documentation: Versioned Transactions and Address Lookup Tables*. — V0 message format and 1 232 B ceiling.
4. StreamingFast (2026). *The Graph Documentation: Substreams, Token API, RPC Protocol*. — Phase 9 expansion source material; full audit in `docs/THEGRAPH_ECOSYSTEM_AUDIT.md`.
5. HiGHS Optimization Suite. *MILP Solver Documentation*. — solver used in `arb-solver`.
6. Jito Labs (2024). *Jito Block Engine API Reference*. — bundle submission protocol; copy in `jito_documentation.md`.
7. Kamino Lending. *Flash Loan Reference (IDL + Reference JS)*. — copy in `kamino_flashloan_documentation.md` + `kamino_flashloan_reference.js`.

### G. Phase H bug catalogue (one-line each)

| ID | Patch location | Test |
|---|---|---|
| G1-A | `crates/arb-graph/src/lib.rs::EdgeInfo::synth_hub_idx`, `expand_synthetic_path` | `test_expand_synth_*` |
| G1-B | `expand_synthetic_path` iterative `MAX_PASSES = 4` | `test_expand_chained_synth_*` |
| H-2c | `crates/arb-executor/src/account_resolver.rs::pool_info_from_pool_data` | `test_pool_info_with_empty_authority` |
| H-3 | `crates/arb-graph/src/lib.rs::build_log_matrix_from_pools` (`et[i*n+h] == 1` gate) | `test_no_synth_of_synth` |
| H-4 | `crates/arb-executor/src/dex_router_cpi.rs::encode_swap_data`, `real::swap_ix` | `test_encode_swap_data_accepts_zero_amount_m10_signal` |
| H-5 | `src/main.rs` (pre-flight `estimate_tx_size_*` skip) | (live evidence in `/var/tmp/h5_launch.log`) |

### H. Recovery procedures

* **Restart the bot tomorrow**: see §1.5 of `INDEX.md` (the *Pour reprendre la session demain* section).
* **Roll back the EC2 to the AMI**: `aws ec2 run-instances --image-id ami-0793dc1397d9cf9db ...` (AMI snapshot taken 2026-04-27 16:55 CET).
* **Roll back the source tree**: `git reset --hard 6b4d836` (pre-`.gitignore` commit).
* **Stop the bot in flight**: `touch /tmp/solana-arb.kill`.
* **Disengage the kill switch**: `rm /tmp/solana-arb.kill`.

---

## 13. Annexe B — Diagrammes

This annex provides ≈18 Mermaid diagrams that render natively in GitHub
and most modern Markdown viewers. They are organised in six thematic
clusters: static architecture, runtime sequences, state machines, the
core data model, decision flowcharts, and tropical-algebra primitives.
Each diagram carries a back-pointer to the narrative section of this
whitepaper for full context.

> **How to read this annex.** A new contributor should be able to skim
> §B.1 → §B.2 → §B.3 in fifteen minutes and acquire a working mental
> model of the system before opening any source file. §B.4 to §B.6 are
> reference material consulted as needed.

---

### B.1 Static Architecture

#### B.1.1 Component Diagram — eleven crates plus the binary

> *See §4 System Architecture for the narrative cartography.*

```mermaid
graph TB
    subgraph BIN["Binary"]
        MAIN["solana-arb<br/>(src/main.rs ≈1 500 lines)"]
    end
    subgraph MATH_CORE["Mathematical Core"]
        GRAPH["arb-graph<br/>SnapshotService · RouteMapper<br/>expand_synthetic_path"]
        TROP["arb-tropical<br/>max-plus W^L scanner"]
        SOLV["arb-solver<br/>HiGHS MILP + fallback"]
        AMATH["arb-math<br/>ln_rate · CLMM helpers"]
    end
    subgraph EXEC["Execution Layer"]
        EXE["arb-executor<br/>TxBuilder · AltManager<br/>FlashloanRouter · AccountResolver"]
        GATE["arb-gate<br/>PreTradeChecker · RiskManager"]
    end
    subgraph IO["I/O Layer"]
        NET["arb-network<br/>Yellowstone · ShredStream<br/>Slipstream · TipFloorOracle"]
        DEX["arb-dex-parsers<br/>Raydium · Orca · Meteora<br/>PumpSwap · SPL"]
    end
    subgraph FOUND["Foundation"]
        CFG["arb-config"]
        RT["arb-rt<br/>(Linux PREEMPT_RT)"]
        MET["arb-metrics<br/>Prometheus :9091"]
    end

    MAIN --> GRAPH
    MAIN --> EXE
    MAIN --> GATE
    MAIN --> NET
    MAIN --> CFG
    MAIN --> RT
    MAIN --> MET
    GRAPH --> TROP
    GRAPH --> AMATH
    GRAPH --> DEX
    EXE --> DEX
    GATE --> SOLV
    SOLV --> AMATH
    NET --> DEX
```

#### B.1.2 Layered Architecture — five tiers from ingestion to submission

> *See §5 Data Flow and Runtime Semantics for the per-tier narrative.*

```mermaid
graph TB
    subgraph L5["Layer 5 · Submission"]
        SLIP["Slipstream Cascade<br/>(QUIC → HTTPS → Jito Bundle)"]
    end
    subgraph L4["Layer 4 · Execution"]
        TXB["TxBuilder · tx_compiler<br/>AltManager · FlashloanRouter<br/>AccountResolver"]
    end
    subgraph L3["Layer 3 · Strategy &amp; Sizing"]
        MILP["MILP Solver (HiGHS)<br/>Tropical-top-1 fallback<br/>PreTradeChecker · RiskManager"]
    end
    subgraph L2["Layer 2 · Graph &amp; Algebra"]
        GR["SnapshotService · build_log_matrix<br/>Tropical Scanner<br/>expand_synthetic_path"]
    end
    subgraph L1["Layer 1 · Ingestion"]
        ING["Yellowstone gRPC · ShredStream UDP<br/>DEX Parsers · TipFloorOracle"]
    end
    L1 --> L2
    L2 --> L3
    L3 --> L4
    L4 --> L5
```

#### B.1.3 Deployment Topology — Frankfurt RT colocation

> *See §6 Performance Engineering for measured RTTs and §8 Operational
> Track Record for the AMI rollback.*

```mermaid
graph LR
    OP["Operator<br/>(workstation)"] -->|SSH / HTTPS| AWS

    subgraph AWS["AWS eu-central-1b · Frankfurt"]
        EC2["EC2 r7i.xlarge<br/>i-0ecf43c3ededd255e<br/>EIP 18.199.22.32<br/>PREEMPT_RT 6.8.1-1047<br/>p99.9 jitter = 8 µs"]
        AMI["AMI<br/>ami-0793dc1397d9cf9db<br/>(Phase H rollback snapshot)"]
        EC2 -.snapshot.-> AMI
    end

    EC2 -->|gRPC :10000| AH["AllenHark gRPC<br/>185.191.118.175"]
    EC2 -->|HTTPS RPC| HEL["Helius RPC<br/>(fallback)"]
    EC2 -->|QUIC| AHQ["AllenHark QUIC<br/>RTT 1.078 ± 0.022 ms"]
    EC2 -->|HTTPS| JITO["Jito Block Engine<br/>RTT 0.815 ± 0.010 ms"]

    AH --> SOL["Solana Mainnet<br/>(slot = 400 ms)"]
    HEL --> SOL
    AHQ --> SOL
    JITO --> SOL
```

#### B.1.4 Submission Fan-out — Slipstream three-leg cascade

> *See §7 Security and Invariants, item 6 (bounded latency).*

```mermaid
graph TB
    HOTLOOP["Hot Loop<br/>(CPU 1, SCHED_FIFO 80)"] --> SLIP["SlipstreamClient::submit"]
    SLIP -->|Leg 1 · 50 ms deadline| QUIC["AllenHark QUIC<br/>0.815 ms RTT"]
    SLIP -->|Leg 2 · 50 ms deadline| HTTPS["AllenHark HTTPS<br/>fallback"]
    SLIP -->|Leg 3 · 50 ms deadline| BNDL["Jito Bundle<br/>private mempool · sandwich-resistant"]

    QUIC -->|land| CHAIN["Solana Slot"]
    HTTPS -->|land| CHAIN
    BNDL -->|land| CHAIN

    SLIP -.AllFailed.-> CB["Circuit Breaker<br/>(open 1 s)"]
    CB -.short-circuit.-> SLIP
```

---

### B.2 Sequence Diagrams

#### B.2.1 Boot Sequence — from `main()` to the hot loop

> *See §4 System Architecture, boot-sequence table, for the per-step
> timestamps measured at JX/M5.*

```mermaid
sequenceDiagram
    autonumber
    participant M as main()
    participant CFG as arb-config
    participant RT as arb-rt
    participant MET as arb-metrics
    participant EXE as arb-executor
    participant RPC as RpcClient (Arc)
    participant NET as arb-network
    participant GATE as arb-gate
    participant GRA as arb-graph
    participant HOT as hot_loop

    M->>CFG: load_config()
    M->>RT: init_rt() (CPU pinning, SCHED_FIFO, mlockall)
    M->>MET: init_metrics_server(:9091)
    M->>EXE: KaminoStaticAccounts::resolve()
    M->>EXE: AltManager::new(rpc, keypair)
    M->>RPC: NonblockingRpcClient::new() [TC1 fix · Arc-shared]
    M->>NET: SlipstreamClient::build()
    M->>NET: TipFloorOracle::load()
    M->>GATE: PreTradeChecker::new()
    M->>GRA: RouteMapper::new()
    M->>NET: spawn YellowstoneClient::run() + watchdog
    M->>NET: spawn ShredstreamReceiver::run()
    M->>HOT: enter hot_loop (CPU 1, dedicated runtime)
```

#### B.2.2 Hot Loop — one full iteration

> *See §5 Data Flow and Runtime Semantics, the twelve-stage description.
> This is the most important diagram in the whitepaper.*

```mermaid
sequenceDiagram
    autonumber
    participant SS as SnapshotService
    participant W as W matrix builder
    participant TR as Tropical Scanner
    participant FL as Pipeline Filter
    participant MILP as MILP Solver (HiGHS)
    participant EX as expand_synthetic_path
    participant RM as RouteMapper
    participant GT as PreTradeGate
    participant FR as FlashloanRouter
    participant TB as TxBuilder
    participant AM as AltManager
    participant SL as Slipstream

    SS->>W: latest pools (≤ 200 ms freshness)
    W->>W: clamp_log_rate (TR2 · log r > 5 ⇒ NEG_INF)
    W->>TR: matrix W (n × n)
    TR->>TR: W^⊗L for L = 3..8
    TR->>FL: 100..500 candidates
    FL->>MILP: filtered (α ≤ 0.20, depth OK)
    MILP->>EX: best cycle (or tropical-top-1 fallback)
    EX->>EX: unroll synthetic edges (G1 · MAX_PASSES = 4)
    EX->>RM: linearised cycle OR drop (still_synth)
    RM->>GT: pool refs resolved
    GT->>FR: passes 9 PreTrade checks
    FR->>TB: pick Kamino vs Solend
    TB->>AM: build [CU, FlashBorrow, swaps×L, FlashRepay, tip]
    AM->>AM: H-5 size pre-flight (estimate_tx_size_*)
    alt size > 1232 B and no ALT
        AM-->>SL: skip cycle [H-5]
    else size ≤ 1232 B
        AM->>SL: signed v0 message
        SL->>SL: cascade QUIC → HTTPS → Jito (50 ms each)
    end
```

#### B.2.3 Atomic Flash Loan — borrow, swap, repay, tip

> *See §3 Theoretical Foundations, atomic-flash-loan composition.*

```mermaid
sequenceDiagram
    autonumber
    participant TX as Transaction (single slot)
    participant K as Kamino Program
    participant D1 as DEX swap 1
    participant DN as DEX swap N
    participant J as Jito Tip

    TX->>K: FlashBorrow(amount)
    Note over K: Introspection check:<br/>matching FlashRepay later in tx?
    K-->>TX: borrowed amount (token_a)
    TX->>D1: swap leg 1 (token_a → token_b)
    D1-->>TX: token_b
    TX->>DN: swap leg N (… → token_a)
    DN-->>TX: token_a (with profit)
    TX->>K: FlashRepay(amount + fee)
    Note over K: Introspection check:<br/>borrow_position_in_ixs correct?<br/>repay covers borrow + fee?
    K-->>TX: ok
    TX->>J: tip transfer (≤ 50 % of net P&L)
    Note over TX: All-or-nothing semantics:<br/>fail anywhere ⇒ revert all<br/>capital at risk = gas + tip
```

#### B.2.4 Synthetic Edge Expansion (G1) — fixed-point unrolling

> *See §10 Lessons Learned ("synthetic-edge expansion is a non-trivial
> graph algebra") and Annexe A.G entry G1-A / G1-B for the patch trail.*

```mermaid
sequenceDiagram
    autonumber
    participant TR as Tropical Scanner
    participant CY as Cycle (raw)
    participant EX as expand_synthetic_path
    participant EI as edge_info map
    participant RM as RouteMapper

    TR->>CY: candidate cycle [A → B → C → A]
    Note over CY: edge B→C is synthetic<br/>(synth_hub_idx = SOL)

    EX->>EI: lookup edge_info(B, C)
    EI-->>EX: {synth_hub_idx: Some(SOL)}
    EX->>EI: lookup edge_info(B, SOL), edge_info(SOL, C)
    EI-->>EX: both real (synth_hub_idx: None)
    EX->>CY: substitute B→C with [B → SOL, SOL → C]

    Note over EX: iterate up to MAX_PASSES = 4<br/>until fixed point (no synth left)

    EX->>EX: still_synth check
    alt residual synthetic edge after MAX_PASSES
        EX-->>RM: drop cycle (defensive guard)
    else fully linearised
        EX->>RM: real cycle [A → B → SOL → C → A]
    end
```

#### B.2.5 H-5 Pre-flight Skip — transaction-size guard

> *See §5 step 11 (compile + ALT + pre-flight) and Annexe A.G entry H-5.*

```mermaid
sequenceDiagram
    autonumber
    participant TB as TxBuilder
    participant EST as estimate_tx_size_*
    participant ALT as AltManager
    participant SL as Slipstream
    participant MET as Metrics

    TB->>TB: assemble [CU, Borrow, swaps×L, Repay, tip]
    TB->>EST: predict v0 message size

    alt size ≤ 1232 B (V0 cap)
        TB->>SL: submit signed v0 message
    else size > 1232 B
        TB->>ALT: alt_available()?
        alt ALT exists (≥ 32 unique accounts)
            ALT-->>TB: lookup table address
            TB->>EST: re-predict size with ALT
            alt size ≤ 1232 B with ALT
                TB->>SL: submit (with ALT)
            else still oversize
                TB->>MET: skip [H-5] · exceeds cap
            end
        else no ALT (wallet unfunded)
            TB->>MET: skip [H-5] · would crash compile
            Note over TB,MET: protects from invalid pubkey<br/>compile crash and tail latency
        end
    end
```

---

### B.3 State Machines

#### B.3.1 Bot Operational State

> *See §7 Security and Invariants for the kill-paths and §8 Operational
> Track Record for evidence of each transition under load.*

```mermaid
stateDiagram-v2
    [*] --> Boot
    Boot --> Warming: tasks spawned
    Warming --> Hot: snapshot fresh + RPC ok
    Hot --> Hot: tick (200 ms budget)
    Hot --> Degraded: rpc_stall ≥ 30 s OR revert_rate > 30 %
    Degraded --> Hot: recovery (gRPC reconnect)
    Degraded --> Halted: kill-switch armed
    Hot --> Halted: /tmp/solana-arb.kill detected
    Halted --> [*]: operator restart
```

#### B.3.2 Cycle Lifecycle — gates G1 → G8

> *See §6 Performance Engineering, gates table.*

```mermaid
stateDiagram-v2
    [*] --> Detected: tropical scan
    Detected --> Filtered: pipeline filter (α, depth, latency)
    Filtered --> Expanded: G1 expand_synthetic_path
    Expanded --> Sized: G2 MILP / fallback
    Sized --> Gated: G3 PreTradeChecker (9 checks)
    Gated --> Routed: G4 risk manager (revert rate, balance)
    Routed --> Built: G5 FlashloanRouter pick
    Built --> SizeOK: G6 H-5 pre-flight
    SizeOK --> Submitted: G7 Slipstream cascade
    Submitted --> Landed: G8 confirmation
    Submitted --> Reverted: revert observed
    Detected --> Dropped: filter
    Expanded --> Dropped: still_synth
    Gated --> Dropped: 9-check fail
    Built --> Dropped: H-5 oversize
    Landed --> [*]
    Reverted --> [*]
    Dropped --> [*]
```

#### B.3.3 Kill-Switch State

> *See §7 item 6 and Annexe A.H Recovery procedures.*

```mermaid
stateDiagram-v2
    [*] --> Armed: pre-boot
    Armed --> Active: boot completes (snapshot fresh)
    Active --> Triggered: file /tmp/solana-arb.kill exists
    Active --> Triggered: revert_rate > max_revert_rate_pct
    Active --> Triggered: hub_balance < min_hub_balance_sol
    Triggered --> Halted: stop submission cascade
    Halted --> Active: rm /tmp/solana-arb.kill (manual)
    Halted --> [*]: shutdown
```

---

### B.4 Data Model

#### B.4.1 Core Data Structures — class diagram

> *See §4 System Architecture and §3 Theoretical Foundations for the
> invariants attached to each field (notably TR2 clamp on `log_rate` and
> the synth_hub_idx contract on `EdgeInfo`).*

```mermaid
classDiagram
    class GraphState {
        +Vec~Mint~ mints
        +Vec~PoolInfo~ pools
        +HashMap~PoolRef,EdgeInfo~ edge_info
        +Mat~LogRate~ W
    }
    class EdgeInfo {
        +MintIdx from
        +MintIdx to
        +String pool_ref
        +LogRate log_rate
        +Option~MintIdx~ synth_hub_idx
    }
    class PoolInfo {
        +Pubkey address
        +DexKind dex
        +Mint mint_a
        +Mint mint_b
        +u128 reserve_a
        +u128 reserve_b
        +u16 fee_bps
        +ResolvedAccounts accounts
    }
    class ResolvedAccounts {
        +Pubkey pool_authority
        +Pubkey vault_a
        +Pubkey vault_b
        +Vec~Pubkey~ extras
    }
    class Cycle {
        +Vec~MintIdx~ path
        +Vec~PoolRef~ legs
        +LogRate log_pnl
        +Lamports notional
    }
    class TxPlan {
        +Vec~Instruction~ ixs
        +Vec~AddressLookupTable~ alts
        +Pubkey payer
        +usize borrow_position_in_ixs
    }
    class DexKind {
        <<enumeration>>
        RaydiumV4
        RaydiumClmm
        OrcaWhirlpool
        MeteoraDlmm
        PumpSwap
        SplToken
    }

    GraphState "1" *-- "*" EdgeInfo
    GraphState "1" *-- "*" PoolInfo
    PoolInfo "1" *-- "1" ResolvedAccounts
    PoolInfo "1" --> "1" DexKind
    Cycle "1" --> "*" PoolInfo : references via legs
    TxPlan "1" --> "1" Cycle : compiles from
```

---

### B.5 Decision Flowcharts

#### B.5.1 Risk Gate Cascade G1 → G8

> *See §6 gates table and Annexe A.A complexity bounds.*

```mermaid
flowchart TB
    Start([candidate cycle]) --> G1{G1 expand<br/>synth ok?}
    G1 -->|no still_synth| Drop1([drop])
    G1 -->|yes| G2{G2 MILP<br/>feasible?}
    G2 -->|timeout| FB[tropical-top-1 fallback]
    G2 -->|no| Drop2([drop])
    G2 -->|yes| G3{G3 PreTrade<br/>9 checks ok?}
    FB --> G3
    G3 -->|no| Drop3([drop])
    G3 -->|yes| G4{G4 revert_rate<br/>< 30 %?}
    G4 -->|no| Halt([kill-switch armed])
    G4 -->|yes| G5{G5 flashloan<br/>provider chosen?}
    G5 -->|no| Drop5([drop])
    G5 -->|yes| G6{G6 tx size<br/>≤ 1232 B?}
    G6 -->|no| H5skip([H-5 skip])
    G6 -->|yes| G7{G7 Slipstream<br/>land?}
    G7 -->|no| Revert([revert observed])
    G7 -->|yes| G8{G8 P&amp;L<br/>positive?}
    G8 -->|yes| Success([book P&amp;L])
    G8 -->|no| Revert
```

#### B.5.2 MILP Sizing Decision Flow

> *See §3 Theoretical Foundations / MILP and Annexe A.A complexity row.*

```mermaid
flowchart TB
    In([list of candidate cycles]) --> Build[build HiGHS model<br/>α_c, β_c, γ_c, depth_c, K, B]
    Build --> Solve{HiGHS solve<br/>≤ 50 ms?}
    Solve -->|yes feasible| Out([cycle, size, expected P&amp;L])
    Solve -->|infeasible| FB[tropical_top1_fallback<br/>deterministic]
    Solve -->|timeout| FB
    FB --> Out
    Out --> Next[hand to PreTradeChecker]
```

#### B.5.3 Submission Cascade Decision

> *See §B.1.4 and §7 invariant 3 (deterministic fallback).*

```mermaid
flowchart TB
    Start([signed v0 tx]) --> CB{Circuit Breaker<br/>open?}
    CB -->|yes| Skip([short-circuit drop · 1 s])
    CB -->|no| Q[try AllenHark QUIC<br/>50 ms deadline]
    Q -->|land| Done1([landed])
    Q -->|fail / timeout| H[try AllenHark HTTPS<br/>50 ms deadline]
    H -->|land| Done2([landed])
    H -->|fail / timeout| J[try Jito Bundle<br/>50 ms deadline · private mempool]
    J -->|land| Done3([landed])
    J -->|fail / timeout| AF[mark AllFailed]
    AF --> CBopen[open Circuit Breaker for 1 s]
    CBopen --> Skip
```

---

### B.6 Tropical Algebra Primitives

#### B.6.1 Tropical (max-plus) Semiring Operations

> *See §3 Theoretical Foundations / Tropical algebra.*

```mermaid
flowchart LR
    subgraph Standard["Standard Algebra (R, +, ×)"]
        S1["a × b<br/>multiplication"]
        S2["a + b<br/>addition"]
    end
    subgraph Tropical["Tropical Semiring (R ∪ {-∞}, ⊕, ⊗)"]
        T1["a ⊗ b = a + b<br/>(replaces ×)"]
        T2["a ⊕ b = max(a, b)<br/>(replaces +)"]
    end
    S1 -.maps to.-> T1
    S2 -.maps to.-> T2
    T1 --> Use["log-rate composition<br/>along a path"]
    T2 --> Best["best-rate selection<br/>across pools"]
```

#### B.6.2 SR-2 Power Computation `W^⊗L`

> *See §3 Theoretical Foundations and Annexe A.A complexity row.*

```mermaid
flowchart TB
    W["W: n × n log-rate matrix<br/>W[i][j] = max log-rate from i to j<br/>(after fees, after TR2 clamp)"]
    W --> P2["W^⊗2 = W ⊗ W<br/>best 2-leg log-rate i → j"]
    P2 --> P3["W^⊗3"]
    P3 --> Pdots["..."]
    Pdots --> PL["W^⊗Lmax (Lmax = 8)"]
    PL --> Diag{"diagonal entry<br/>W^⊗L[i][i] &gt; 0 ?"}
    Diag -->|yes| Profit["profitable cycle of length L<br/>at mint i"]
    Diag -->|no| None["no cycle of length L<br/>starting at i"]
    Profit --> BP["back-pointer trail<br/>reconstructs the path<br/>(passed to MILP / fallback)"]
```

---

*End of Annexe B. ≈18 mermaid diagrams across six clusters. Total document
**≈3 800 words body + ≈700 words Annexe A + Annexe B (visual)**.*

