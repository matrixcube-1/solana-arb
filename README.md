<div align="center">

<picture>
  <img src="assets/hero-banner.svg" alt="SOLANA-ARB — Sub-Slot Atomic Multi-Venue DEX Arbitrage Engine" width="100%"/>
</picture>

<br/>

[![Tests](https://img.shields.io/badge/tests-780%20passed%20%2F%200%20failed%20(--features%20solana)-10B981?style=flat-square)](#8-reproducible-build-replay--verification)
[![Default Build](https://img.shields.io/badge/default%20build-759%20passed%20%2F%200%20warnings-38BDF8?style=flat-square)](#8-reproducible-build-replay--verification)
[![Quoting](https://img.shields.io/badge/arb--quote--exact-63%2F63%20mainnet%20%40%200--lamport%20err-8B5CF6?style=flat-square)](#33-exact-integer-concave-sizing-over-piecewise-liquidity-manifolds)
[![Latency](https://img.shields.io/badge/e2e%20latency-p50%2030.13ms%20%7C%20p99%2050.05ms-22D3EE?style=flat-square)](#5-empirical-latency-benchmark-calibration--monte-carlo)
[![Monte Carlo](https://img.shields.io/badge/monte%20carlo-100k%20days%20%C3%97%205%20regimes-F59E0B?style=flat-square)](#5-empirical-latency-benchmark-calibration--monte-carlo)
[![Verdict](https://img.shields.io/badge/verdict-GO%20PRODUCTION%20(Code)%20%7C%20CANARY%20(Live)-14F195?style=flat-square)](docs/GO_PRODUCTION_VERDICT_2026-11-27.md)

<p>
  <a href="#1-abstract--system-overview"><strong>Abstract</strong></a> ·
  <a href="#2-multi-plane-systems-architecture"><strong>Architecture</strong></a> ·
  <a href="#3-formal-mathematical-foundations"><strong>Mathematics</strong></a> ·
  <a href="#4-protocol-exact-dex-matrix--atomic-v0-anatomy"><strong>Direct CPI &amp; V0</strong></a> ·
  <a href="#5-empirical-latency-benchmark-calibration--monte-carlo"><strong>Benchmarks &amp; MC</strong></a> ·
  <a href="#8-reproducible-build-replay--verification"><strong>Verification</strong></a> ·
  <a href="docs/ARCHITECTURE.md"><strong>Internals (EN)</strong></a> ·
  <a href="docs/GO_PRODUCTION_VERDICT_2026-11-27.md"><strong>Verdict Officiel (FR)</strong></a>
</p>

</div>

> [!IMPORTANT]
> **Operational & Certification Posture (`2026-11-28`, base `8262bc1` + Phase In-Simple hardening).**
> - **Software, Mathematical Formulations & Atomic Safety: `GO PRODUCTION VALIDÉ`** — `780 / 780` tests passing under `--features solana` (`759 / 759` default, `0` `rustc` warnings), `1,000 / 1,000` ticks inside the `151.8 ms` latency ceiling (`p50 = 30.13 ms`, `p99 = 50.05 ms`), and **`0` negative `ConfirmedOk` transactions** across `1,000,000` simulated regime-days.
> - **Live Capital Rollout: `GO CANARY SÉQUENCÉ`** (`0.50 SOL` wallet / `2.00 SOL` Flash $\to$ `2.00 SOL` / `28.48 SOL` Flash) — all `11` shipped/local `config*.toml` profiles enforce `dry_run = true`, `simulate_before_send = true`, and `{ENV_VAR}` placeholders (`0` secrets, `0` active hosts). Ready for zero-risk real-world qualification via [`docs/REAL_WORLD_TEST_PLAYBOOK.md`](docs/REAL_WORLD_TEST_PLAYBOOK.md) · Audit sign-off: [`docs/GO_PRODUCTION_VERDICT_2026-11-27.md`](docs/GO_PRODUCTION_VERDICT_2026-11-27.md).

---

## 1. Abstract & System Overview

Sub-slot decentralized exchange (DEX) arbitrage on Solana faces four coupled systems and quantitative constraints:
1. **Non-atomic multi-venue state observation**: asynchronous Geyser streams deliver cross-DEX account updates at slightly different slots; naive mixing creates spurious *mixed-vintage phantom spreads* (`69.54%` of naive historical candidates).
2. **Piecewise non-linear liquidity manifolds**: constant-product vaults ($xy = k$), concentrated-liquidity ticks ($Q64.64$ `sqrt_price`), and discretized liquidity bins execute through distinct integer rounding rules and hard transaction tick/bin array caps (`MAX_TX_ARRAYS = 3`). Linear vertex optimization suffers systematic *bang-bang over-sizing*.
3. **Strict transaction geometry & atomic accounting**: Solana versioned (`V0`) transactions are capped at `1,232` serialized bytes and `64` account locks, while **Kamino Lend** (`0.1 bp`) flashloans settle in the payer's **wSOL ATA** whereas network base/priority fees and validator tips debit **native SOL lamports**.
4. **Adversarial latency races**: any transaction whose final swap floor covers only post-tip modeled net PnL rather than `repay + tx_fee + tip + min_profit` risks landing *successfully* on-chain with a negative net wealth delta when pools slip intra-slot.

**`solana-arb`** resolves all four constraints inside a **single-process deterministic Rust workspace (`13` packages, `12` library crates, `4` binaries)** built around stream-watermarked `AccountStore` state reconstruction, max-plus tropical DFS enumeration, **HiGHS** binary MILP portfolio selection, `O(log Q)` piecewise integer concave resizing, direct 5-venue CPI instruction synthesis, dual pre-send simulation, anti-double-submit relay dispatch (**BlockRazor** primary / **Jito** fallback), and integer-first `i128` V0 settlement.

### Executive Verification Scorecard

| Verification Axis | Artifact / Harness | Certified Result |
|---|---|---|
| **Workspace Static Integrity** | `cargo check --workspace --bins --tests --examples --features solana` | **`EXIT 0` · `0` errors · `0` `rustc` warnings** (`13` packages, `27` test targets) |
| **Full Automated Test Suite** | `cargo test --workspace --features solana --no-fail-fast` | **`780 passed, 0 failed, 1 ignored`** (`759 / 0 / 1` default features) |
| **Bit-Exact Mainnet Swap Parity** | `crates/arb-quote-exact` (`63` mainnet swap fixtures + `8,520` Orca ticks) | **`63 / 63` exact-in @ `0`-lamport error** · **`8,520 / 8,520` ticks exact** |
| **E2E Mock Cluster & Fault Injection** | [`tests/ultra_e2e_latency_emulation.rs`](tests/ultra_e2e_latency_emulation.rs) (`127.0.0.1:0` loopback) | **`8 / 8 PASS`** (V0 `1,116 B`, skew block, loss-zone block, `502` hold vs `400` Jito, `[REVERT-GATE]`, Pallas `swap_tob_v3`) |
| **1,000-Tick E2E Latency Budget** | [`calibration/e2e_latency_emulation_report.json`](calibration/e2e_latency_emulation_report.json) | **`p50 = 30.13 ms` · `p95 = 41.66 ms` · `p99 = 50.05 ms`** (`100.0% < 151.8 ms`, `--release` compute `~2.60 ms`) |
| **100,000-Day Production Monte Carlo** | [`tools/monte_carlo_production_sim.py`](tools/monte_carlo_production_sim.py) (`seed = 20261127`) | **`6/6` `--self-test` PASS** · **`0` negative `ConfirmedOk` TXs** in `1M` regime-days · `+0.1577 SOL/d` (`R3` Prod) |
| **Staged OKX Pallas Gate T1** | [`deploy/pallas/t1_smoke_test.py`](deploy/pallas/t1_smoke_test.py) (`:8080` / `:9100`) | **`12 / 12 PASS`** offline contract & zero-commission verification |
| **Credentials & Safety Hygiene** | `git diff` + `config*.toml` static scan | **`0` leaked secrets / IPs** · **`dry_run = true`** & **`simulate_before_send = true`** on `11 / 11` configs |

---

## 2. Multi-Plane Systems Architecture

<div align="center">
  <img src="assets/architecture-blueprint.svg" alt="SOLANA-ARB 4-Plane Systems Architecture Blueprint" width="100%"/>
</div>

### 2.1 Four-Plane Runtime Dataflow

```mermaid
flowchart TB
    subgraph CHAIN["Solana Mainnet Cluster"]
        LDR["Slot Leaders / Validators"]
        KAM["Kamino Lend KLend2g... (0.1 bp u128 flash borrow/repay)"]
    end

    subgraph ERPC["eRPC.global — Frankfurt Edge"]
        GY["Yellowstone Geyser gRPC Push (Pools, SPL Vaults, Tick/Bin Arrays)"]
        EDGE["Edge JSON-RPC (decimals, simulateTransaction, 2s blockhash, V0 confirm)"]
    end

    subgraph ENGINE["solana-arb — Single-Process 3-Worker RT Engine"]
        PARSE["6 Subscribed DEX Parsers + VaultTracker (arb-dex-parsers)"]
        STATE["Watermarked AccountStore & SnapshotService (|d_slot| <= 2, MAX_TX_ARRAYS=3)"]
        GRAPH["Routable Log-Rate Graph W_ij (scanner.dexes, TTL, MLOFI_k)"]
        TROP["Max-Plus DFS Oracle find_simple_cycles (l in [3..4], CU & max_candidates)"]
        MILP["HiGHS Binary MILP + O(log Q) Integer Concave Sizer (pnl_gross_sol)"]
        GATE["Fail-Closed Risk Gates (Gross Tip, Agave div_ceil Fee, RevertGate, Token-2022)"]
        CPI["5-Venue Direct-CPI + Kamino V0 Builder + AltManager (s > s_0)"]
        PALLAS["Staged OKX Pallas 127.0.0.1:8080/:9100 (Gate T1 pending)"]
    end

    subgraph RELAY["Execution & Settlement"]
        BR["BlockRazor Frankfurt Primary (3 TPS floor, anti-double-submit)"]
        JTO["Signed Jito Fallback (distinct TX, simulate_before_send gated)"]
    end

    CHAIN -->|"account mutations"| GY
    GY -->|"push frames"| PARSE --> STATE
    EDGE -->|"unknown mints"| STATE
    STATE --> GRAPH --> TROP --> MILP --> GATE --> CPI
    CPI -->|"simulateTransaction (primary + fallback)"| EDGE
    CPI -->|"V0 confirm (i128 token delta)"| EDGE
    CPI -->|"primary submit"| BR --> CHAIN
    BR -.->|"only on is_definitely_not_accepted()"| JTO --> CHAIN
    KAM <-->|"atomic wSOL flashloan"| CPI
    PALLAS -.->|"post-Gate T1 long-tail"| CPI
```

### 2.2 Sub-Slot Execution & Anti-Double-Submit Protocol

```mermaid
sequenceDiagram
    autonumber
    participant G as "eRPC Geyser (W1)"
    participant B as "Brain + HiGHS + Sizer (W0)"
    participant E as "Edge RPC Sim & Ledger (W2)"
    participant R as "BlockRazor Frankfurt"
    participant J as "Jito Block Engine"

    G->>B: Push pool/vault/array bytes + stream watermark
    B->>B: Coeval build_at_slot_bounded(|Δslot| <= 2, MAX_TX_ARRAYS=3)
    B->>B: DFS -> HiGHS MILP -> O(log Q) q* -> pnl_gross_sol + leg_amounts_raw
    B->>B: Gate: tip(gross) + tx_fee(Agave div_ceil) + min_return_last_leg floor
    par Pre-Send Simulation (Fail-Closed)
        B->>E: simulateTransaction(primary_tx, Processed, sig_verify=true)
        B->>E: simulateTransaction(jito_fallback_tx, Processed, sig_verify=true)
    end
    alt Both simulations return err = null
        B->>R: POST /sendTransaction (enforces >= 334 ms pacing)
        alt Primary accepted
            E-->>B: getTransaction(maxVersion=0) -> ConfirmedOk -> i128 delta ledger
        else Network 502 / 504 / timeout (ambiguous)
            Note over B,J: HOLD — BlockRazorError::is_definitely_not_accepted() == false (zero double-submit)
        else Explicit 400 / parseable reject (definitely not accepted)
            R-->>B: Definite non-acceptance
            B->>J: Dispatch distinct Jito-tipped fallback_tx
            E-->>B: getTransaction(maxVersion=0) -> ConfirmedOk / ConfirmedErr (-base_fee)
        end
    else Intra-slot slip breaches min_return_last_leg
        E-->>B: SlippageExceeded -> Drop silently (0 TX sent, 0 SOL lost)
    end
```

### 2.3 Deterministic Linux Real-Time Thread Topology (`arb-rt`)

Configured via `[rt]` in `config*.toml` and initialized **before** Tokio construction in [`src/main.rs`](src/main.rs) + [`crates/arb-rt/src/lib.rs`](crates/arb-rt/src/lib.rs) (safe logged no-ops on non-Linux hosts):

| Thread / Pool | Core Affinity | Scheduling Policy | Stack & Memory Protection | Ownership |
|---|---|---|---|---|
| **Boot Initialization** | Process-wide | Pre-worker | `mlockall(MCL_CURRENT \| MCL_FUTURE)` | Config validation (`validate_live_ready`), keypair load, kill-switch check |
| **Tokio Worker `0`** | `[rt].brain_cpu` | `SCHED_FIFO` (`rt_priority`) | Bounded `prefault_stack` (`<= 8 MiB` + `2 MiB` headroom) | Graph updates, tropical DFS, `argmax_unimodal_int`, risk/execution gates |
| **Tokio Worker `1`** | `[rt].network_cpu` | Normal pinned | Bounded `prefault_stack` | Yellowstone Geyser stream ingestion, blockhash refresh (`2 s` TTL), Prometheus `:9091` |
| **Tokio Worker `2`** | `[rt].execution_cpu` | Normal pinned | Bounded `prefault_stack` | `simulateTransaction`, BlockRazor/Jito dispatch, `PendingTx` V0 confirmation |
| **Tokio Blocking Pool** | **Unpinned** (`idx >= 3`) | `SCHED_OTHER` | Standard | HiGHS C++ MILP solver FFI (`MAX_INFLIGHT_MILP = 1`), disk I/O |

Zero `std::sync::{Mutex, RwLock}` guards are held across `.await` points (`alt_manager` uses `tokio::sync::RwLock`).

---

## 3. Formal Mathematical Foundations

### 3.1 Max-Plus Tropical Arbitrage Graph & Branch-and-Bound Enumeration

Let $\mathcal{M}$ be the scoped vertex set of SPL token mints (`mints_view`, anchored on `SOL` and `USDC` hubs across `[hot_window_ms = 1,524 ms, hot_pool_cap = 398]`, with full graph sweeps every `full_scan_every = 133` ticks). For every routable directional pool edge $e = (u \to v)$, define the spot marginal log-exchange-rate penalized by log-liquidity impact factor `mlofi_k`:

$$W_{u \to v} = \ln\!\big(r_{u \to v}^{\text{eff}}\big) - \text{mlofi}_k \cdot \phi(\text{reserve}_u)$$

Evaluating path gains in the **max-plus tropical semiring** $(\mathbb{R} \cup \{-\infty\}, \oplus = \max, \otimes = +)$, `arb-tropical::find_simple_cycles` executes a bounded depth-first search over simple cycles $\mathcal{C} = (v_0 \to v_1 \to \dots \to v_l)$ with $v_0 = v_l = \text{wSOL}$, path length $l \in [l_{\min}, l_{\max}^{\text{CU}}]$ (`3..4`), and linear log-return bounded strictly to the physical sanity band $\alpha_{\mathcal{C}} \in (0, 0.20]$:

$$\alpha_{\mathcal{C}} = \exp\!\left(\sum_{j=0}^{l-1} W_{v_j \to v_{j+1}}\right) - 1, \qquad 0 < \alpha_{\mathcal{C}} \le 0.20$$

### 3.2 Binary Mixed-Integer Portfolio Optimization (`arb-solver`)

Given up to `top_k_for_solver = 64` DFS candidates indexed by $c \in \{1,\dots,K\}$, the solver submits a compact mixed-integer program to **HiGHS** (`mip_time_limit = 55 ms`, `mip_rel_gap` wired):

$$\max_{q_c \ge 0,\; z_c \in \{0,1\}} \sum_{c=1}^{K} \Big[(\alpha_c - \beta_c)\, q_c - (\gamma_c + \varepsilon_{\text{solve}})\, z_c\Big]$$

subject to:

$$\sum_{c=1}^{K} q_c \le B \quad (\text{C1: Budget}), \qquad 0 \le q_c \le d_c\, z_c \quad (\text{C2: Depth Big-}M)$$

$$\sum_{c=1}^{K} z_c \le K_{\max} \quad (\text{C3: } K_{\max}=4), \qquad \sum_{c=1}^{K} \ell_c\, z_c \le L_{\text{budget}} \quad (\text{C8: } 151.8\text{ ms})$$

If HiGHS exceeds `55 ms` under burst load, `solve_mip_with_timeout_and_gap` falls back deterministically to `tropical_top1_fallback`. Crucially, because the MILP objective is linear in $q_c$, every raw MILP pick allocates boundary mass $q_c = \min(d_c, B)$ (*bang-bang over-sizing*), which is immediately discarded and replaced by Stage 3.3 exact non-linear concave sizing.

### 3.3 Exact Integer Concave Sizing Over Piecewise Liquidity Manifolds

For each latency-feasible candidate cycle $\mathcal{C} = (L_1, \dots, L_m)$ built over `AccountStore::build_at_slot_bounded` (`|Δslot| <= 2`, `MAX_TX_ARRAYS = 3`), the chained exact integer quote mapping in **integer lamports** is:

$$y_0(q) = q \in \mathbb{N}^*, \qquad y_j(q) = \text{quote\_exact\_in}_j\big(y_{j-1}(q)\big) \in \mathbb{N} \cup \{\text{TooSmall}, \text{TooLarge}\}$$

where `TooSmall` (`ZeroAmount`) captures cross-decimal underflow ($6$-decimal output truncating to $0$) and `TooLarge` (`InsufficientLiquidity`) captures pools exhausting reserves or crossing more than `MAX_TX_ARRAYS = 3` tick/bin arrays. **`arb-solver::sizing::argmax_unimodal_int`** executes:
1. **$O(\log Q)$ 3-region domain bracketing**: Exponential probing + binary search identifies the contiguous finite interval $[q_{\text{lo}}, q_{\text{hi}}] \subseteq [1, \min(B, d_{\mathcal{C}})]$.
2. **Exact `u128` Kamino flash-repayment ceiling** (`compute_flash_fee_lamports` $\equiv$ `repay_ceil_u128`):
   $$F_{\text{flash}}(q, f_{\text{bps}}) = \left\lceil \frac{q \times \text{round}(f_{\text{bps}} \cdot 10^8)}{10^{12}} \right\rceil, \qquad R(q) = q + F_{\text{flash}}(q, f_{\text{bps}})$$
   Eliminates IEEE-754 mantissa truncation beyond $2^{53}$ and binary representation drift at $f_{\text{bps}} = 0.1\text{ bp}$ ($10^{-5}$ exact in `u128`).
3. **Plateau-safe integer golden section + terminal exhaustive scan (`SCAN = 24`)**: Maximizes true integer gross surplus $G_{\text{lamports}}(q) = y_m(q) - R(q)$ without `old_f1` memo overwrite corruption, propagating `(quantity_sol, pnl_gross_sol, pnl_net_sol, leg_amounts_raw)` for `attempt_plan` runner-up execution.

### 3.4 Theorem — Loss-Proof Atomic Settlement Invariant

Let $s = \text{clamp}(\text{tip\_profit\_share\_pct} / 100,\, 0,\, 0.95) = 0.580308$.

**Exact Non-Flash Cost Identity:**
$$F_{\text{prio}} = \left\lceil \frac{\text{CU}_{\text{limit}} \times P_{\mu\text{lamports}}}{1\,000\,000} \right\rceil \quad (\text{Agave } \texttt{div\_ceil}), \qquad F_{\text{tx}} = \text{round}(F_{\text{base,SOL}} \cdot 10^9) + F_{\text{prio}}$$

$$T(G_{\text{SOL}}) = \max\!\Big(\text{round}\big(s \cdot \max(G_{\text{SOL}}, 0) \cdot 10^9\big),\; T_{\text{p75}},\; T_{\min}\Big), \qquad \Pi_{\text{net,SOL}} = G_{\text{SOL}} - \frac{T + F_{\text{tx}}}{10^9}$$

**On-Chain Dual-Ledger Conservation Law:** Because Kamino borrows/repays wSOL in the payer's **wSOL ATA** while $F_{\text{tx}}$ and $T$ debit **native SOL lamports**:

$$\Delta_{\text{wealth}} = \underbrace{\big(y_m^{\text{real}} - R(q^*)\big)}_{\Delta_{\text{wSOL ATA}}} + \underbrace{\big(-(F_{\text{tx}} + T)\big)}_{\Delta_{\text{SOL native}}} = y_m^{\text{real}} - \big(R(q^*) + F_{\text{tx}} + T\big)$$

Setting the final swap instruction's `min_return` floor via `compute_min_last_leg_surplus_lamports`:

$$\text{min\_return}_{\text{last}} = R(q^*) + F_{\text{tx}} + T + \left\lceil \Pi_{\min,\text{SOL}} \cdot 10^9 \right\rceil$$

guarantees that **every non-reverting transaction (`ConfirmedOk`)** satisfies $\Delta_{\text{wealth}} \ge \lceil \Pi_{\min,\text{SOL}} \cdot 10^9 \rceil \ge 0$, while any adverse intra-slot slippage failing $\text{min\_return}_{\text{last}}$ reverts the final CPI swap and atomically unwinds both the Kamino flashloan and the validator tip. *(Proven empirically by Stream 1 Bug Class A surgical fixes, `test_3` in [`tests/ultra_e2e_latency_emulation.rs`](tests/ultra_e2e_latency_emulation.rs), and `0` negative `ConfirmedOk` TXs across `1,000,000` Monte Carlo regime-days.)*

---

## 4. Protocol-Exact DEX Matrix & Atomic V0 Anatomy

### 4.1 Supported Venues (`6` Subscribed, `5` Direct-CPI Routable)

| Venue | Mainnet Program ID | Curve / Precision | Direct CPI Instruction & Layout | Safety & Parsing Guards |
|---|---|---|---|---|
| **Raydium V4** | `675kPX9MHTjS2zt1qfr1NYHuzeLXfQM9H24wFSUt1Mp8` | Constant Product (`cp`, integer fee) | `SwapBaseInV2` (`tag 0x10`, `17 B`, `8` accounts post-OpenBook) | Open time, `need_take_pnl`, vault sync |
| **Raydium CPMM** | `CPMMoo8L3F4NbTegBCKVNunggL7H1ZpdTHKxQB5qKP1C` | Constant Product (`cp`, Anchor) | `swap_base_input` (`13` accounts, Anchor discriminator) | Token-2022 reject (`@232`/`@264`), `status@329` |
| **Raydium CLMM** | `CAMMCzo5YL8w4VFF8KVHrK22GGUsp5VTaW7grrKgrWqK` | Concentrated Liquidity (`Q64.64`) | `swap` (`9` fixed + `bitmap_ext` + `<= 3` tick arrays) | Bit-4 swap-disabled guard, `U1024` bitmap |
| **Orca Whirlpool** | `whirLbMiicVdio4qvUfM5KAg6Ct8VwpYzGff3uctyCc` | Concentrated Liquidity (`Q64.64`) | `swap` (`11` accounts + tick arrays + oracle PDA) | Interleaved mint/vault offsets, `8,520` ticks `0` err |
| **Meteora DLMM** | `LBUZKhRxPF3XUpBCjp4YzTKgLccjZhTSDM9YuVaPwxo` | Discretized Bins (`Q64.64`, $2^{\pm\Delta}$) | `swap2` (`19` accounts, fixed `mint_x/y`, `b"bitmap"` PDA, `<= 3` bins) | `10^base_fee_power_factor`, `status != 0`, readonly `dlmm_pk` |
| **PumpSwap** | `pAMMBay6oceH9fJKBRHGP5D4bD4sWpmSwMn52FMfXEA` | Constant Product *(Valuation Only)* | *Excluded from Direct CPI* | **Non-eclipsing** (`SYN-H01`): never shadows routable edges |

> Legacy `METEORA_POOLS_PROGRAM` (`Eo7WjKq67rjJQSZxS6z3YkapzY3eMj6Xy8X5EQVn5UaB`) is deliberately unsubscribed; legacy OKX V1 router (`6m2CDdhR...`) is hard-rejected fail-closed.

### 4.2 Atomic V0 Instruction Pipeline (`<= 1,232 B`, `<= 64` Locks)

```mermaid
flowchart LR
    I0["0. ComputeUnitLimit"] --> I1["1. ComputeUnitPrice (Agave div_ceil)"]
    I1 --> I2["2. Kamino::flash_borrow (borrowIxIndex=2)"]
    I2 --> I3["3..N-2. dex_cpi Swaps (leg_amounts_raw, last min_return >= repay+fee+tip+min)"]
    I3 --> I4["N-1. Kamino::flash_repay (symmetry = borrow_lamports)"]
    I4 --> I5["N. Validator Tip (BlockRazor / Jito gross_pnl share)"]
```

- **Address Lookup Table (`AltManager`)**: Compresses transactions automatically above `ALT_USEFUL_THRESHOLD = 32` unique keys (`1,116 B <= 1,232 B` verified on 6-venue E2E cycles); enforces pre-flight `<= 56` / post-compile `<= 64` key caps (`ACCOUNT_LOCK_HEADROOM`), stays strictly **read-only in `dry_run`**, and enforces `active_from_slot = extend_slot + 1` in live execution.

### 4.3 Fail-Closed Freshness, Risk & Circuit-Breaker State Machine

```mermaid
stateDiagram-v2
    [*] --> ColdStart
    ColdStart --> Ready: AccountStore watermarked (|Δslot|<=2) & decimals loaded
    ColdStart --> ColdStart: Missing arrays/vaults -> COLD_START_NO_EXACT_QUOTE (0 TX)
    Ready --> Cooldown: 5 consecutive net losses (10 s monotonic Instant)
    Cooldown --> Ready: Instant >= cooldown_until
    Ready --> HardHalt: Rolling 20-TX revert rate > 40% (n >= 10) OR hub < min_hub_balance
    Ready --> Ready: ConfirmedOk i128 delta credited (0 loss TXs under A4 invariant)
```

---

## 5. Empirical Latency Benchmark, Calibration & Monte Carlo

<div align="center">
  <img src="assets/latency-monte-carlo-telemetry.svg" alt="E2E Latency Emulation and 100k-Day Monte Carlo Telemetry" width="100%"/>
</div>

### 5.1 1,000-Tick E2E Stage Latency Emulation (`calibration/e2e_latency_emulation_report.json`)

Measured end-to-end across `1,000` measured ticks (`20` warmup, deterministic seed `0x20261127B34C1000`, local `127.0.0.1:0` RPC/BlockRazor/Jito mock servers) using an **unoptimized `debug` build** as a strict upper bound (compared to `~2.60 ms` `--release` Frankfurt compute in [`docs/p37b_bench_results.md`](docs/p37b_bench_results.md)):

| Pipeline Stage | `p50` (ms) | `p95` (ms) | `p99` (ms) | `max` (ms) | Notes |
|---|---:|---:|---:|---:|---|
| `parse` + `snapshot` + `graph_matrix` + `tropical_dfs` | `0.987` | `1.557` | `1.752` | `7.411` | Real 6-venue parsing + matrix + DFS |
| `highs_milp` | `2.529` | `4.350` | `9.517` | `43.746` | HiGHS binary MILP (`mip_time_limit = 55 ms`) |
| `exact_resize` | `3.562` | `6.534` | `7.783` | `17.409` | Bit-exact `Q64.64`/`cp` 3-array `O(log Q)` sizer |
| `gate_tx_compile` | `4.031` | `6.824` | `7.830` | `26.981` | Risk gates + V0 compile/sign (`1,116 B`) |
| **Compute Subtotal (`debug` upper bound)** | **`10.977`** | **`19.684`** | **`29.734`** | **`57.891`** | **Frankfurt `--release` median: `~2.60 ms`** |
| Emulated Frankfurt Wire (`L_geyser` + `L_sim` + `L_relay`) | `18.157` | `~29.36` | `~34.76` | `~46.97` | `L_geyser 2.37` / `L_sim 14.39` / `L_relay 1.40 ms` |
| **End-to-End Total (`tick -> relay_submit`)** | **`30.131`** | **`41.664`** | **`50.045`** | **`77.198`** | **`1,000 / 1,000` (`100.0%`) inside `151.8 ms` budget** |

### 5.2 100,000-Day Production Monte Carlo (`calibration/monte_carlo_verdict.json`)

Seeded vectorized simulation (`N = 100,000` trading days/regime $\times$ `5` competition/stress regimes $\times$ `2` capital tiers + `4,000` 30-day AR(1) equity paths/regime + `72`-cell 2D CRN break-even grid, calibrated at $\lambda_{\text{true}} = 80/\text{day}$ after eliminating `1,363/day` mixed-vintage phantoms):

| Regime ($\lambda_{\text{true}} = 80/\text{d}$) | Canary `E[PnL/d]` | Prod `E[PnL/d]` | Prod `E[PnL 30d]` | `P(+1d)` / `P(+30d)` | `DD99` 30d | `P(halt)` | Landed Win Rate | `ConfirmedOk < 0` |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| **`R1` Hostile** ($\tau_{\text{comp}} = 25\text{ ms}$, floor `75k`) | `+0.00426 SOL` | `+0.01392 SOL` | `+0.4159 SOL` | `87.69%` / `100%` | `0.000090 SOL` | `27.71%` | `36.25%` | **`0`** |
| **`R2` Conservative Frankfurt** ($\tau = 50\text{ ms}$, `50k`) | `+0.02095 SOL` | `+0.06789 SOL` | `+2.0434 SOL` | `99.71%` / `100%` | `0.000035 SOL` | `20.71%` | `72.67%` | **`0`** |
| **`R3` Base Calibrated RT** ($\tau = 85\text{ ms}$, `36k`) | **`+0.04866 SOL`** | **`+0.15767 SOL`** | **`+4.7523 SOL`** | **`99.98%` / `100%`** | **`0.000020 SOL`** | **`0.65%`** | **`89.24%`** | **`0`** |
| **`R4` Colocated + Pallas** ($\tau = 120\text{ ms}$, `36k`) | **`+0.07472 SOL`** | **`+0.24219 SOL`** | **`+7.2768 SOL`** | **`99.996%` / `100%`** | **`0.000015 SOL`** | **`0.001%`** | **`96.92%`** | **`0`** |
| **`R5` Unprotected Revert Stress** (`100%` `5k` burn, `150k`) | `+0.00472 SOL` | `+0.01547 SOL` | `+0.4644 SOL` | `94.83%` / `100%` | `0.000130 SOL` | `92.62%` | `26.66%` | **`0`** |

- **Bug Class A Surgical Uplift (Ablation)**: Fixing tip basis (`pnl_gross_sol`), inverted tip gate, and `min_return_last_leg` boosts expected daily PnL in `R3 Prod` by **`14.7x`** (`+0.01071` $\to$ **`+0.15767 SOL/d`**, recovering **`+4.409 SOL / 30 days`**) and eliminates `100%` of losing landed transactions (`1.80/d` $\to$ **`0/d`**).
- **2D Break-Even Frontier & Infrastructure Burn**: Net expected on-chain PnL stays positive down to $\tau_{\text{comp}} = 15\text{ ms}$, while clearing commercial infrastructure overhead (`>= 0.05 SOL/d` & `P(halt) < 25%`) requires $\tau_{\text{comp}} \ge 45\text{–}50\text{ ms}$ at `80/day` (`Prod`). Mean eRPC usage stays within **`255.7k–268.0k` credits/day** (`< 27%` of the `1,000,000/day` hard trip-wire).

> [!WARNING]
> **Single-Tape Calibration Qualification ([`docs/VIABILITY.md`](docs/VIABILITY.md) & [`calibration/part3_offline_verdict.json`](calibration/part3_offline_verdict.json)).**
> Historical Optuna run `arb_pareto` t#23 (`budget_sol = 28.48`, `l_min = 3`, `l_max = 4`, `top_k_for_solver = 64`, `hot_window_ms = 1,524`, `hot_pool_cap = 398`, `full_scan_every = 133`, `mip_time_limit = 55 ms`, `latency_budget_ms = 151.8 ms`, `max_simultaneous_cycles = 4`, `tip_profit_share_pct = 58.03%`, `mlofi_k = 0.0037`) yielded a single-tape linear-MILP modeled holdout upper bound of `2,176.18 SOL` **without competition survival or tip-auction latency discounting**. Do **not** treat that historical tape upper bound as a live profitability guarantee; govern capital allocation strictly through the empirical Canary gates in Section 9.

<details>
<summary><strong>Click to expand: Locked Optuna Parameters (<code>calibration/WINNER_params.json</code>) &amp; Offline Forensics Summary</strong></summary>

| Parameter | Locked Value (`t#23`) | Source / Runtime Target |
|---|---|---|
| `l_min` / `l_max` | `3` / `4` | `arb-tropical` DFS bounds |
| `top_k_for_solver` / `max_candidates` | `64` | `arb-tropical` -> `arb-solver` |
| `budget_sol` | `28.4772` (`28.48`) | `brain.budget_sol` (Kamino flash cap) |
| `min_profit_threshold_solver` / `min_profit_threshold_pct` | `0.0053 SOL` / `0.067%` | `solver` + `gate` net floor |
| `hot_window_ms` / `hot_pool_cap` / `full_scan_every` | `1,524 ms` / `398` / `133` | Hot-loop dynamic scoping |
| `stale_pool_ttl_ms` / `min_pool_liquidity_usd` | `169,421 ms` / `$324.16` | Routable graph edge filters |
| `mip_time_limit` / `latency_budget_ms` | `0.055 s` / `151.8 ms` | HiGHS timeout & latency constraint C8 |
| `max_simultaneous_cycles` / `tip_profit_share_pct` / `mlofi_k` | `4` / `58.03%` / `0.0037` | Portfolio cap, gross tip share, impact k |

</details>

---

## 6. Workspace Cartography (`13` Packages, `4` Binaries, `8` E2E Suites)

<details>
<summary><strong>Workspace Directory Tree (<code>crates/</code>, <code>src/</code>, <code>tests/</code>, <code>tools/</code>, <code>deploy/</code>, <code>calibration/</code>)</strong></summary>

```text
solana-arb/
├── Cargo.toml                         Workspace manifest (12 library crates + root solana-arb)
├── assets/                            Institutional vector schematics (hero, architecture, telemetry)
├── src/
│   ├── main.rs                        Pre-worker arb-rt isolation, 3-worker pinned Tokio runtime, validate_live_ready
│   ├── hot_loop.rs                    HFT tick loop (Geyser -> graph -> DFS -> MILP -> q* -> gates -> V0 CPI -> V0 confirm)
│   └── bin/
│       ├── replay.rs                  Offline Substreams tape replay & calibration CLI (--exact, requires solana)
│       ├── poc_fork.rs                Surfpool mainnet-fork flash-cycle PoC (genesis guard, requires solana)
│       └── poc_cpmm_swap.rs           Surfpool single-leg direct-CPI swap PoC (genesis guard, requires solana)
├── crates/
│   ├── arb-config/                    TOML strict schema, {VAR}/${VAR} expansion, validate_live_ready, redact_url, tokens
│   ├── arb-dex-parsers/               6 subscribed DEX binary parsers + SPL vaults + tick/bin arrays (OnceLock safe)
│   ├── arb-math/                      Fast analytical CPMM / CLMM / DLMM pricing helpers
│   ├── arb-network/                   eRPC Geyser gRPC (redacted), VaultTracker, MintDecimals, BlockRazor, Jito, TipOracle, Pallas
│   ├── arb-quote-exact/               Bit-exact integer quoters (5 venues, MAX_TX_ARRAYS=3), watermarked AccountStore, 63 fixtures
│   ├── arb-graph/                     SnapshotService, routable log-rate matrix, check_cycle_joint_freshness, sizing bridge
│   ├── arb-tropical/                  Max-plus semiring & branch-and-bound DFS simple-cycle oracle
│   ├── arb-solver/                    HiGHS binary MILP (pnl_gross_sol, mip_rel_gap, fallback) & O(log Q) integer concave sizer
│   ├── arb-gate/                      PreTradeChecker (check_exact, fail-closed cold start) & atomic RiskManager
│   ├── arb-executor/                  5-venue dex_cpi/, Kamino 0.1 bp u128 flash, Agave prio fee, min_return floor, AltManager, V0 confirm
│   ├── arb-metrics/                   Lock-free AtomicU64/AtomicI64 Prometheus metrics & 127.0.0.1:9091 HTTP exporter
│   └── arb-rt/                        Linux RT syscalls (CPU affinity, SCHED_FIFO, mlockall, <=8 MiB prefault_stack; Windows no-op)
├── tests/                             8 integration & E2E suites (incl. ultra_e2e_latency_emulation.rs)
├── calibration/                       Optuna driver, VERDICT.txt, WINNER_params.json, part3_offline_verdict, e2e & Monte Carlo JSONs
├── deploy/pallas/                     Turnkey Ubuntu loopback installer, healthcheck.sh, t1_smoke_test.py (12/12), *.env.example
├── docs/                              ARCHITECTURE.md, GO_PRODUCTION_VERDICT_2026-11-27.md, REAL_WORLD_TEST_PLAYBOOK.md, AUDIT_REPORT_2026-11-26.md, VIABILITY.md, INDEX.md
├── tools/                             monte_carlo_production_sim.py (6/6), offline_forensics_and_phantom_eval.py, fork & quote tools
├── config*.toml                       10 shipped profiles (+ local gitignored config_live5.toml); all 11 dry_run=true
└── decimals_store.seed.tsv            250-mint cold-start decimals seed
```

</details>

---

## 7. Configuration Profiles (`config*.toml`)

Verified by `arb_config::tests::test_shipped_configs_parse`: every profile enforces `dry_run = true`, `simulate_before_send = true`, valid mints, and `{ENV_VAR}` placeholders (`0` secrets). Live mode (`dry_run = false`) fails closed on `exact_max_slot_lag == 0` or unexpanded placeholders.

| Profile | Purpose | `dry_run` | `exact_max_slot_lag` | `sol_usd_price` | `budget_sol` (`l_min..l_max`) | `[erpc]` / `[blockrazor]` / `[pallas]` | `[rt]` |
|---|---|---:|---:|---:|---:|---|---|
| `config.toml` | Default mainnet template | `true` | `2` | `150.0` | `10.0` (`3..8`) | `erpc=on` / `br=on` / `pallas=off` | `off` |
| `config_frankfurt.toml` | Frankfurt deep-pool prod | `true` | `2` | `150.0` | `100.0` (`3..8`) | `erpc=on` / `br=on` / `pallas=off` | `on` (`CPU 1`, `mlockall`) |
| `config_frankfurt_rt.toml` | Frankfurt 3-core Linux RT | `true` | `2` | `150.0` | `10.0` (`3..8`) | `erpc=on` / `br=on` / `pallas=off` | `on` (`CPUs 5/6/7`) |
| `config_shadow_frankfurt.toml` | Frankfurt Phase In-Simple shadow soak (`t#23` locked) | `true` | `2` | `150.0` | `2.0` (`3..4`) | `erpc=on` / `br=off` / `pallas=off` | `off` *(CPU-safe)* |
| `config_mainnet_canary.toml` | Staged mainnet canary | `true` | `2` | `150.0` | `1.0` (`3..6`) | `erpc=on` / `br=on` / `pallas=off` | `on` (`CPU 1`, `mlockall`) |
| `config_live_minimal.toml` | 4-pool allowlist (`t#23` params) | `true` | `2` | `95.0` | `28.48` (`2..4`) | `erpc=on` / `br=on` / `pallas=off` | `off` |
| `config_poc_fork.toml` | Surfpool mainnet-fork PoC | `true` | `2` | `95.0` | `28.48` (`3..4`) | `erpc=on (fork)` / `br=off` / `pallas=off` | `off` |
| `config_pallas.toml` | Staged OKX Pallas Gate T1 | `true` | `2` | `150.0` | `5.0` (`3..6`) | `erpc=on` / `br=on` / `pallas=shadow` | `off` |
| `config_tokyo.toml` | Tokyo regional template | `true` | `2` | `150.0` | `10.0` (`3..8`) | `erpc=off` / `br=off` / `pallas=off` | `on` (`CPUs 2/3/4`) |
| `config_devnet.toml` | Solana devnet smoke config | `true` | `2` | `150.0` | `1.0` (`3..5`) | `erpc=off` / `br=off` / `pallas=off` | `off` |
| `config_live5.toml` *(gitignored)* | Calibrated `arb_pareto` t#23 | `true` | `2` | `95.0` | `28.48` (`3..4`) | `erpc=on` / `br=on` / `pallas=off` | `off` |

---

## 8. Reproducible Build, Replay & Verification

### Linux (Frankfurt Colocated Host)

```bash
# Release binary (--features solana REQUIRED for live V0 signing, ALT & confirmation)
cargo build --release --features solana

# Static check across all 13 packages, 4 binaries, 27 test targets & 2 examples (0 warnings)
cargo check --workspace --bins --tests --examples --features solana

# Full workspace verification (sole ignored test: paid live probe `erpc_probe_plain_vs_bidi_subscribe`)
cargo test --workspace --features solana --no-fail-fast   # 780 passed, 0 failed, 1 ignored
cargo test --workspace --no-fail-fast                     # 759 passed, 0 failed, 1 ignored

# Dedicated E2E mock-cluster & 1,000-tick latency emulation suite
cargo test --workspace --test ultra_e2e_latency_emulation --features solana -- --nocapture

# Quantitative Monte Carlo, offline forensics & Pallas Gate T1 self-tests
python deploy/pallas/t1_smoke_test.py --self-test          # 12/12 PASS
python tools/offline_forensics_and_phantom_eval.py         # 21 logs + 63/63 fixtures
python tools/monte_carlo_production_sim.py --self-test     # 6/6 mathematical invariants PASS
python tools/monte_carlo_production_sim.py                 # 100,000 days/regime -> calibration/monte_carlo_verdict.json
```

### Windows Local Toolchain (via `build_env.bat` + `CARGO_TARGET_DIR`)

When developing inside OneDrive on Windows, set `CARGO_TARGET_DIR` outside OneDrive (e.g. `C:/arb-target`) and invoke Cargo through [`AGENTS.md`](AGENTS.md) toolchain setup (`build_env.bat` exposing portable Strawberry Perl + `libclang`):

```cmd
cmd /c "set CARGO_TARGET_DIR=C:/arb-target&& build_env.bat cargo check --workspace --bins --tests --examples --features solana"
cmd /c "set CARGO_TARGET_DIR=C:/arb-target&& build_env.bat cargo test --workspace --features solana --no-fail-fast"
cmd /c "set CARGO_TARGET_DIR=C:/arb-target&& build_env.bat cargo test --workspace --no-fail-fast"
```

---

## 9. Sequenced Canary Rollout Governance (`Canary -> Prod`)

Promotion from **Tier 1 (`0.50 SOL` Wallet / `2.00 SOL` Flash)** to **Tier 2 (`2.00 SOL` Wallet / `28.48 SOL` Flash)** requires clearing all `7` empirical criteria simultaneously ([`docs/GO_PRODUCTION_VERDICT_2026-11-27.md`](docs/GO_PRODUCTION_VERDICT_2026-11-27.md)):

| # | Promotion Gate | Quantitative Threshold | Auto-Kill Trigger |
|---|---|---|---|
| **1** | Observation Horizon & Sample Size | `>= 48 h` continuous uptime **and** `>= 50` submitted TXs | Any crash / unhandled watchdog stall |
| **2** | Landed Win Rate | `WinRate_landed >= 70.0%` (`R2` ref `72.7%`, `R3` ref `89.2%`) | Sustained `< 50%` over full 48h window |
| **3** | Post-Simulation Revert Rate | `RevertRate_landed <= 15.0%` | Hard `[REVERT-GATE]` halt `> 40%` on 20-TX window |
| **4** | Atomic Settlement Integrity | **`0` `ConfirmedOk` TXs with `(native_SOL + wSOL) < 0`** | Immediate `kill.txt` halt on any violation |
| **5** | Modeled vs Realized Fidelity | Cumulated realized PnL `>= +0.025 SOL` and ratio `>= 0.50` | Systematic negative model slippage divergence |
| **6** | Risk Machine Stability | `0` critical `RiskManager` balance halts (`>= 0.25 SOL`) | `hub_balance_sol < min_hub_balance_sol` |
| **7** | Infrastructure RPC Budget | `< 500,000` eRPC credits/day (Monte Carlo `< 270k`) | Hard trip-wire at `1,000,000` credits/day |

---

## 10. Six Core Design Invariants

1. **Zero secrets in git, logs, or `Debug`**: `{ENV_VAR}` placeholders only; `redact_url` / `redact_rpc_str` scrub Geyser, RPC, BlockRazor, and confirmation logs; `AppConfig::validate_live_ready()` refuses live startup on missing or unexpanded credentials.
2. **Coeval confirmed state only**: Stream-watermarked `AccountStore` (`exact_max_slot_lag = 2`, live `0` prohibited), `check_cycle_joint_freshness`, and non-eclipsing PumpSwap valuation eliminate mixed-vintage phantoms (`69.54%`).
3. **Bit-exact concave integer sizing**: Piecewise `Q64.64`/`cp` quoters bounded to `MAX_TX_ARRAYS = 3` (`0`-lamport error across `63/63` mainnet fixtures) paired with `O(log Q)` `argmax_unimodal_int` eliminate MILP linear bang-bang over-sizing.
4. **Loss-proof atomic `min_return`**: Gross-PnL tip bidding, Agave `div_ceil` priority fees, `u128` flash-fee parity, and `min_return_last_leg = repay + tx_fee + tip + min_profit` prevent native-SOL loss on every non-reverting transaction.
5. **Dual-simulated dispatch & anti-double-submit**: Both primary BlockRazor and fallback Jito V0 transactions pass `simulateTransaction`; ambiguous transport failures (`502`/`timeout`) suppress fallback; `i128`-first V0 settlement credits PnL strictly after `ConfirmedOk`.
6. **Pre-worker RT determinism**: `arb_rt::init_rt` (`mlockall`) precedes the 3-worker pinned Tokio runtime (`SCHED_FIFO` on `brain_cpu`, bounded stack prefaulting) with zero `std::sync` locks held across `.await`.

---

*Official Go-Production Verdict: [`docs/GO_PRODUCTION_VERDICT_2026-11-27.md`](docs/GO_PRODUCTION_VERDICT_2026-11-27.md) · Phase In-Simple Test Playbook: [`docs/REAL_WORLD_TEST_PLAYBOOK.md`](docs/REAL_WORLD_TEST_PLAYBOOK.md) · Crate & Protocol Internals: [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) · Audit Report: [`docs/AUDIT_REPORT_2026-11-26.md`](docs/AUDIT_REPORT_2026-11-26.md) · Viability Gates: [`docs/VIABILITY.md`](docs/VIABILITY.md) · Pallas Staging: [`docs/PALLAS_EXECUTION_MATRIX.md`](docs/PALLAS_EXECUTION_MATRIX.md) · Operations: [`RUNBOOK.md`](RUNBOOK.md) · Log: [`STATUS.md`](STATUS.md) · Index: [`docs/INDEX.md`](docs/INDEX.md)*
