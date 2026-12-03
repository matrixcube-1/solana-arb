# Systems & Crate Architecture Reference (`solana-arb`)

> **Canonical Reference — `2026-12-03` (`main @ 2687cb7` — Live Direct-CPI & Settlement Hardening + Zero-Alloc Direct HiGHS FFI & `0-1` Set-Packing Clique Portfolio + eRPC 1M-Credit Guard + 5-Axis Quant & Triple-ALT Audit).**
> High-level overview & quantitative proofs live in [`../README.md`](../README.md), [`QUANT_AUDIT_AND_ALT_SPEC_2026-12-03.md`](QUANT_AUDIT_AND_ALT_SPEC_2026-12-03.md), [`../CHANGELOG.md`](../CHANGELOG.md), and [`GO_PRODUCTION_VERDICT_2026-11-27.md`](GO_PRODUCTION_VERDICT_2026-11-27.md). This document provides the **crate-level software engineering & protocol internals reference** across all `13` Cargo workspace packages. All credentials use `{ENV_VAR}` placeholders and all prior Frankfurt server instances are decommissioned (`0` active remote hosts).

---

## 1. Workspace Package & Dependency Topology (`13` Packages)

The workspace forms a strictly acyclic directed graph (`resolver = "2"`) compiling under both default features (`814 / 0 / 1` tests across `38` targets, lightweight local check) and `--features solana` (`844 / 0 / 1` tests across `41` test targets including `9 / 9` `quant_live_readiness_audit`, `10 / 10` `highs_hft_audit`, and `12 / 12` `quant_math_alt_audit`, `0` `rustc` warnings, enabling `solana-sdk` V0 compilation, `solana-client` RPC, `AltManager`, direct 5-venue CPI, and real Kamino Lend execution).

```mermaid
flowchart BT
    subgraph T0["Tier 0 — Leaf Primitives (Zero Intra-Workspace Deps)"]
        CFG["arb-config"]
        MTH["arb-math"]
        DEX["arb-dex-parsers"]
        MET["arb-metrics"]
        RT["arb-rt"]
        SLV["arb-solver"]
    end

    subgraph T1["Tier 1 — Domain Engines"]
        QEX["arb-quote-exact"] --> DEX
        TRP["arb-tropical"] --> MTH
        GAT["arb-gate"] --> MTH
        GAT --> CFG
        NET["arb-network"] --> CFG
        NET --> DEX
        NET --> MET
    end

    subgraph T2["Tier 2 — Orchestration & Execution"]
        EXE["arb-executor"] --> CFG
        EXE --> NET
        EXE --> MTH
        EXE --> MET
        GRP["arb-graph"] --> MTH
        GRP --> DEX
        GRP --> NET
        GRP --> CFG
        GRP --> TRP
        GRP --> SLV
        GRP --> QEX
    end

    subgraph T3["Tier 3 — Binaries"]
        BIN["solana-arb / replay / poc_fork / poc_cpmm_swap"]
    end

    BIN --> CFG & MTH & DEX & NET & GRP & TRP & SLV & QEX & GAT & EXE & MET & RT
```

---

## 2. Crate-by-Crate Internals Matrix

| Crate | Core Responsibility | Key Public Surfaces | Invariants & Safeguards |
|---|---|---|---|
| [`arb-config`](../crates/arb-config/src/lib.rs) | Strict TOML schema (`deny_unknown_fields`), `{VAR}`/`${VAR}` expansion, token registry, URL scrubbing | `AppConfig::load`, `validate_live_ready`, `redact_url`, `redact_rpc_str` | Live mode fails closed on `exact_max_slot_lag == 0`, unexpanded vars, or empty BlockRazor key; synthetic `z3z8` mints purged |
| [`arb-rt`](../crates/arb-rt/src/lib.rs) | Linux RT OS isolation | `init_rt`, `pin_current_thread`, `elevate_current_thread_fifo`, `prefault_stack` | Executed before Tokio build; `mlockall`; stack prefault capped at `<= 8 MiB` + `2 MiB` margin; safe Windows no-op |
| [`arb-dex-parsers`](../crates/arb-dex-parsers/src/lib.rs) | Zero-allocation binary decoders for `6` subscribed DEXs + SPL vaults + tick/bin arrays | `parse_account`, `all_program_ids`, `orca_tick_array_*` | CPMM `protocol + fund + creator` `vault_deduct`; CLMM V2 `168 B` stride priority & bit-4 guard; Orca `DynamicTickArray` sparse decoding; DLMM `1e9` volatility fee + `power_factor` |
| [`arb-math`](../crates/arb-math/src/lib.rs) | Fast analytical CP / CLMM / DLMM pricing helpers | `constant_product_out`, `ln_rate` helpers | Denormalized reserve / extreme exponent guards; finite outputs guaranteed |
| [`arb-network`](../crates/arb-network/src/lib.rs) | Yellowstone Geyser gRPC push, `[CREDIT-GUARD]`, `[RPC-METER]`, `VaultTracker`, coalesced `MintDecimals`, BlockRazor/Jito, Pallas | `run_yellowstone_stream`, `BlockrazorClient`, `calculate_dynamic_tip`, `PallasClient` | `1,000,000`/day hard `[CREDIT-GUARD]`; method-weighted `[RPC-METER]`; `poll_slot_leaders = false` default; zero idle `dry_run` burn; `334 ms` BlockRazor pacing; gross-PnL tip calculation |
| [`arb-quote-exact`](../crates/arb-quote-exact/src/lib.rs) | Protocol-exact integer swap quoting (`cp`, `clmm`, `whirlpool`, `dlmm`) & state store | `AccountStore`, `ExactPool`, `build_at_slot_bounded`, `MAX_TX_ARRAYS = 3` | **`63/63`** mainnet fixtures @ `0`-lamport error; **`8,520`** Orca ticks exact; CPMM `r0 == 0` / zero-fee guards; DLMM `base_fee_power_factor <= 18` + `saturating_pow`; `write_slot` vs Geyser watermark |
| [`arb-tropical`](../crates/arb-tropical/src/lib.rs) | Max-plus semiring & DFS simple-cycle oracle | `find_simple_cycles`, branch-and-bound bounds | Hub-closed simple vertex paths ($l \in [l_{\min}, l_{\max}^{\text{CU}}]$), `alpha <= 0.20`, bounded by `max_candidates` |
| [`arb-solver`](../crates/arb-solver/src/lib.rs) | Zero-alloc C-API `HighsEngine`, Dantzig B&B, `0-1` Set-Packing Clique portfolio & discrete concave optimizer | `solve_mip_with_timeout_and_gap`, `select_portfolio_01`, `PortfolioCandidate`, `Sized` (`q_raw`), `argmax_unimodal_int` | Persistent `thread_local!` `HighsEngine` (`0` OS thread spawns, `Highs_zeroAllClocks`, `kCallbackMipInterrupt`); `3–12 µs` `p50` MILP (`843x` speedup) & `3–19 µs` `p50` `0-1` Set-Packing (`200/200` exact vs $2^M$ oracle) |
| [`arb-graph`](../crates/arb-graph/src/lib.rs) | `SnapshotService`, routable log-rate matrix $W$, MILP tip bridge, joint freshness, portfolio sizing bridge | `build_log_matrix_from_pools_routable`, `candidates_to_solver_inputs`, `extract_cycle_pools`, `plan_attempts_exact_portfolio` | Exact gross-tip MILP linearization $\alpha_o = \beta + (1-s)(\alpha-\beta)$; `poolA\|poolB` synth clique split wired in production; optimal `0-1` portfolio placed ahead of B2 runner-ups |
| [`arb-gate`](../crates/arb-gate/src/lib.rs) | Pre-trade AMM sanity gate & post-trade persistent ledger | `PreTradeChecker::check_exact`, `RiskManager`, `RiskState` | Cold-start `ExactPnl = None` fail-closed; monotonic `Instant` `10 s` cooldown after `5` losses; atomic temp-rename `RiskState` persistence |
| [`arb-executor`](../crates/arb-executor/src/lib.rs) | 5-venue `dex_cpi/`, Kamino `0.1 bp` flashloan, exact `V0`/`ALT` wire & ATA-neutral settlement | `exact_v0_wire_size_formula`, `exact_v0_message_size`, `exact_ixs_account_locks`, `canonical_plan_dex_name`, `realized_delta_sol_with_ata_rent`, `maybe_unwrap_wsol_if_native_low`, `AltManager` | `104 B` / `138 B` / `-31 B/key` exact (`0 B` diff vs `bincode`); `K_static + W + R <= 64`; CLMM `MAX_SQRT_PRICE_X64` + `sqrt_price_limit_x64 = 0`; `2,039,280 L/ATA` rent neutrality; auto wSOL `CloseAccount` (`tag 9`) |
| [`arb-metrics`](../crates/arb-metrics/src/lib.rs) | Lock-free runtime telemetry & HTTP exporter | `RelayType::Blockrazor`, `AtomicI64` PnL, `:9091` exporter | Zero lock contention on hot loop; signed lamport PnL + Pallas / RPC method counters |

---

## 3. Boot Timeline & Concurrency Design (`src/main.rs`)

```text
T+0.00s  AppConfig::load_and_expand(path)          -> Expand {VAR}/${VAR} placeholders
T+0.01s  --features solana & validate_live_ready() -> Fail closed in live mode on lag=0 or unset keys
T+0.02s  pre-boot kill_switch_path check           -> Abort immediately if kill sentinel exists
T+0.03s  arb_rt::init_rt(config.rt)                -> Linux mlockall BEFORE spawning any async thread
T+0.05s  tokio::runtime::Builder::new_multi_thread -> 3 pinned workers (CPU affinity + SCHED_FIFO W0 + prefault <= 8 MiB)
T+0.08s  Single load_keypair() + fetch_hub_balance -> Seed RiskManager from real native + wSOL ATA balances
T+0.15s  Load decimals_store.tsv (+ .seed.tsv)     -> Eliminates cold-start Edge RPC decimals burst
T+0.20s  Spawn Geyser gRPC + async 2s blockhash + Prometheus :9091 -> Enter hot_loop
```

- **Strict Lock Discipline**: `exact_store` (`std::sync::RwLock`) is acquired **strictly inside synchronous blocks** (never held across `.await`); `alt_manager` uses `tokio::sync::RwLock` for async ALT extensions; `PendingTx` draining waits up to `5 s` on `SIGINT`/`SIGTERM` before atomically flushing `RiskState` and `decimals_store.tsv`.

---

## 4. AccountStore Watermarking & Mixed-Vintage Defense

Prior live logs (`1,943,674` lines across `21` files) revealed that **mixed-vintage spreads** (`|Δslot| > 2`) fabricated artificial cross-DEX arbitrage while `AccountStore` naively bumped global `max_slot` on slow/static `AmmConfig` reads. The remediated store separates:
- **Per-account `write_slot`**: Timestamp recorded from Geyser `slot` or RPC lookup context.
- **Stream-verified `stream_watermark`**: Monotonically tracks confirmed live Yellowstone Geyser slot progress and **resets cleanly on gRPC reconnect**.

During cycle construction, `AccountStore::build_at_slot_bounded(venue, key, radius, now_ts, watermark, max_lag, MAX_TX_ARRAYS = 3)` and `arb_graph::check_cycle_joint_freshness` jointly enforce `|Δslot| <= exact_max_slot_lag` (`2` slots = `800 ms`). As confirmed in `test_2` of [`tests/ultra_e2e_latency_emulation.rs`](../tests/ultra_e2e_latency_emulation.rs) and `calibration/part3_offline_verdict.json`, this eliminates **`69.54%`** (`1,363/day`) of spurious historical candidates with zero RPC submissions.

---

## 5. Wire-Level Direct-CPI & Settlement Invariants

1. **Direct-CPI Builders ([`crates/arb-executor/src/dex_cpi/`](../crates/arb-executor/src/dex_cpi/mod.rs))**:
   - `RouteMapper::new(mints_view)` maps **scoped** cycle vertex IDs (fixing `SYN-F01` where `149/150` hot-window ticks diverged from global mint indices) and verifies bidirectional `(input_mint, output_mint)` containment on every pool.
   - Explicit per-leg `leg_amounts_raw` feed every CPI swap (no zero-cascade OKX router assumptions).
   - **Token-2022 Guard**: Pools carrying Token-2022 transfer-fee mints/programs (`@232`/`@264` on CPMM) are rejected fail-closed pre-compile.
2. **Atomic Loss-Proof Floor (`tx_builder.rs`, `hot_loop.rs`)**:
   - Kamino `flash_repay_reserve_liquidity` instruction carries `borrow_lamports` (matching KLend borrow-repay sysvar symmetry while Kamino computes its `0.1 bp` fee natively).
   - Final wSOL swap sets `min_return = repay_amount + tx_fee_lamports + dynamic_tip + ceil(min_profit * 1e9)`, preventing native-SOL vs wSOL-ATA accounting bleed under intra-slot slippage (`0` negative `ConfirmedOk` TXs in `1,000,000` simulated days).
3. **Relay & Confirmation State Machine**:
   - Distinct V0 TXs are signed and independently verified with `simulateTransaction` (`Processed`, `sig_verify: true`) for both BlockRazor (primary) and Jito (fallback).
   - `BlockrazorClient` checks `BlockrazorError::is_definitely_not_accepted()`; ambiguous failures (`408`/`502`/`503`/`504`/network timeout) suppress Jito fallback to guarantee single execution.
   - `confirmation.rs` polls `getTransaction(maxSupportedTransactionVersion: Some(0))` and computes `token_balance_delta_ui` via raw `i128` subtraction prior to `ui_amount` fallback, crediting `RiskManager` and `arb-metrics` strictly on `ConfirmedOk`.

---

## 6. Solana `V0` + `ALT` Wire Geometry & Deterministic `dry_run` Synthesis

Exact transaction sizing and Agave lock accounting live in [`crates/arb-executor/src/alt_manager.rs`](../crates/arb-executor/src/alt_manager.rs) and [`src/hot_loop.rs`](../src/hot_loop.rs), verified at `0`-byte difference against `bincode::serialize` in [`tests/quant_math_alt_audit.rs`](../tests/quant_math_alt_audit.rs):
- **Single-compile unified pipeline**: `hot_loop` constructs `ixs = plan_to_instructions(...)` once up front, gates strictly on `exact_ixs_account_locks(&payer, &ixs) <= 64` (counting unique pubkeys; the ALT table address adds `0` locks), compiles V0 using **`104 B` base / `138 B` 1-ALT / `-31 B/key`** framing, and checks `num_accounts <= max_accounts_per_tx` directly on compiled static keys.
- **Exclusion & Rollover Rules**: `alt_candidates_from_ixs` keeps all signers, top-level program IDs, `sysvar::instructions`, and Jito/BlockRazor tip accounts strictly static in `account_keys`; table rollover beyond `256` entries passes full `&candidates` to `ensure_alt_or_create`.
- **Deterministic `dry_run = true` In-Memory ALT**: When `dry_run = true`, `hot_loop` builds an ephemeral `AddressLookupTableAccount` in RAM (zero on-chain writes), proving real V0 size (`~680–990 B <= 1,232 B`) and static account count before committing capital.

---

## 7. eRPC `1,000,000`-Credit Budget Discipline (`[CREDIT-GUARD]` & `[RPC-METER]`)

To ensure long-running qualification campaigns remain far inside `1,000,000` daily credits:
- `[CREDIT-GUARD]` enforces hard hourly/daily weighted caps in `arb-network`.
- `[RPC-METER]` tracks method-weighted costs (counting `getMultipleAccounts = 420` credits).
- Idle `dry_run` loops omit periodic `getLatestBlockhash` and redundant boot balance RPCs; `poll_slot_leaders` defaults to `false`; `decimals` lookups coalesce under `processed` commitment; and `exact_fetch` uses bounded exponential backoff.

---

## 8. Staged OKX Pallas Sidecar Boundary

Pallas integration ([`crates/arb-network/src/pallas.rs`](../crates/arb-network/src/pallas.rs), [`crates/arb-executor/src/pallas_tob.rs`](../crates/arb-executor/src/pallas_tob.rs), [`deploy/pallas/`](../deploy/pallas/README.md)) operates strictly on **loopback (`127.0.0.1:8080` API / `127.0.0.1:9100` Ops)** off the live hot loop until empirical **Gate T1** completes ([`PALLAS_EXECUTION_MATRIX.md`](PALLAS_EXECUTION_MATRIX.md)). Its `swap_tob_v3` Borsh parser verifies zero platform commission and rejects fee trimming, non-zero trim rates, or dead router addresses before any instruction enters V0 compilation.
