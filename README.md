# solana-arb — Solana DEX arbitrage engine (HFT profile)

[![Tests](https://img.shields.io/badge/tests-760%20passed%20%2F%200%20failed%20(--features%20solana)-brightgreen)](#7-testing--verification)
[![Model](https://img.shields.io/badge/model-arb__pareto%20t%2323%20(single--tape%20upper%20bound)-blue)](#3-calibration--model)
[![Ingest](https://img.shields.io/badge/ingest-eRPC.global%20Geyser%20%2B%20Edge%20RPC-blue)](#1-architecture)
[![Execute](https://img.shields.io/badge/executor-5--venue%20Direct%20CPI%20%2B%20BlockRazor%20%2F%20Jito-blue)](#2-providers--infrastructure)
[![Status](https://img.shields.io/badge/status-PAUSED%20(Gates%201--5%20pending)-orange)](#8-operational-posture--viability-gates)
[![License](https://img.shields.io/badge/license-private-red)](#)

> **Status 2026-11-27: PAUSED** — Phase A/B remediation (`45/45` audit findings +
> `12/12` deep-review items) and Phase 1 zero-bug wiring audit (`W1`–`W4`) verified
> green (`760 passed / 0 failed` under `--features solana`, `745 passed / 0 failed`
> default, `0` `rustc` warnings). Awaiting fresh Frankfurt colocation host and
> sequential [`docs/VIABILITY.md`](docs/VIABILITY.md) Gates 1–5 before any live
> capital or compute spend.

> **Single-process Solana arbitrage pipeline for colocated deployment.** Account
> updates stream in from **eRPC.global** (Yellowstone Geyser) across 6 subscribed
> DEX programs, feed a routable log-rate graph and stream-watermarked exact-quote
> store, a bounded DFS oracle enumerates SOL-closed simple cycles, a **HiGHS MILP**
> + bit-exact integer concave sizer (`arb-quote-exact`, `MAX_TX_ARRAYS = 3`) sizes
> and walks runner-ups, layered fail-closed gates validate freshness and execution
> bounds, and an atomic **Kamino Lend (`0.1 bp`)** flashloan + 5-venue **`dex_cpi/`**
> V0 transaction is simulated and submitted through **BlockRazor Frankfurt**
> (anti-double-submit) with a signed **Jito** fallback.

> **Operational posture (2026-11-27 — PAUSED).** Base commit `main @ 68e6222` +
> audited Phase B & Phase 1 wiring-fix working tree. Prior Frankfurt hosts are
> retired/destroyed (`0` active processes). Credentials use `{ENV_VAR}` /
> `${ENV_VAR}` placeholders only — never committed, redacted in logs and `Debug`
> output, and validated fail-closed at live boot via `AppConfig::validate_live_ready()`.
> Reference wallet `Exxw4d…WhcEB`. **`dry_run = true` across all 10 config
> profiles** (`9` shipped `config*.toml` files + local gitignored `config_live5.toml`)
> — dry-run is read-only by construction (no ALT mutation, no on-chain writes).
> Optional OKX Pallas integration (`:8080`/`:9100`, `deploy/pallas/`) is staged
> off the hot loop pending empirical Gate T1.

---

## 1. Architecture

```mermaid
flowchart TB
    subgraph CHAIN["Solana Mainnet"]
        LDR["Leaders / Validators"]
        KAM["Kamino Lend (0.1 bp flash borrow / repay)"]
    end

    subgraph ERPC["eRPC.global — Frankfurt Edge"]
        GY["Yellowstone Geyser gRPC (pushed account updates, zero RPC polling)"]
        EDGE["Edge JSON-RPC (decimals, simulateTransaction, cached blockhash, V0 confirm)"]
    end

    subgraph BOT["solana-arb — Single Process (3-worker RT Tokio Runtime)"]
        subgraph INGEST["Market-Data Plane (arb-network, arb-dex-parsers)"]
            PARSE["6 Subscribed DEX Parsers (Raydium V4/CLMM/CPMM, Orca Whirlpool, Meteora DLMM, PumpSwap valuation-only)"]
            VAULT["VaultTracker (SPL vaults via Geyser, older-of-two timestamps)"]
            DECO["Decimals Oracle (Edge RPC + persistent decimals_store.tsv)"]
        end

        STATE["SnapshotService + AccountStore (stream watermark, slot stamps, tick/bin arrays)"]
        GRAPH["Routable Log-Rate Graph W (scanner.dexes intersect, normalized, TTL, liquidity, MLOFI)"]
        DFS["find_simple_cycles DFS Oracle (arb-tropical, SOL-closed, CU & max_candidates capped)"]
        MILP["HiGHS Binary MILP + Exact Concave Resize (arb-solver, arb-quote-exact MAX_TX_ARRAYS=3, runner-up walk)"]
        GATE["Fail-Closed Gates (arb-gate + hot_loop: joint-freshness, pre-block, Token-2022, 64-lock/1232B, revert cap)"]
        EXECB["5-Venue Direct CPI + Kamino V0 Builder (arb-executor: dex_cpi, ALT settle, async blockhash, V0 confirm)"]
        PALLAS["Optional OKX Pallas Staged Off-Loop (127.0.0.1:8080 API / :9100 Ops, Rayon X audited, Gate T1)"]
    end

    subgraph SUBMIT["Execution Plane"]
        BR["BlockRazor Frankfurt Primary (POST /sendTransaction, 3 TPS floor, anti-double-submit)"]
        JTO["Signed Jito Fallback (distinct Jito-tipped V0 TX, simulated before send)"]
    end

    CHAIN -->|"account updates"| GY
    GY -->|"pools, vaults, arrays"| PARSE
    GY -->|"SPL vault balances"| VAULT
    GY -->|"raw account bytes"| STATE
    PARSE --> STATE
    VAULT --> STATE
    EDGE -->|"unknown mints"| DECO
    DECO --> STATE
    STATE --> GRAPH --> DFS --> MILP --> GATE --> EXECB
    EXECB -->|"simulateTransaction (primary + fallback)"| EDGE
    EXECB -->|"V0 confirmation (maxSupportedTransactionVersion=0)"| EDGE
    EXECB -->|"primary submit"| BR --> CHAIN
    BR -.->|"only on is_definitely_not_accepted()"| JTO --> CHAIN
    KAM <-->|"atomic flash borrow / repay"| EXECB
    PALLAS -.->|"future long-tail / maxIn post Gate T1"| EXECB
```

### Market-Data & Quoting Plane

- **6 subscribed DEX programs (`arb-dex-parsers`)**: Raydium V4, Raydium CLMM (bit-4 swap-disabled guard), Raydium CPMM (unmasked and routable), Orca Whirlpool, Meteora DLMM (`10^base_fee_power_factor` scaling + `status != 0` guard), and **PumpSwap** (valuation-only, **non-eclipsing** — cannot shadow routable pools in `build_log_matrix_from_pools_routable`). `METEORA_POOLS_PROGRAM` is intentionally unsubscribed to avoid unparsed bandwidth burn.
- **Confirmed-state push only**: Vault balances stream over Yellowstone Geyser (`erpc.vault_rpc_poller = false` default), avoiding the legacy `getMultipleAccounts` RPC credit burn. Decimals persist across restarts in `decimals_store.tsv` (bootstrappable from tracked `decimals_store.seed.tsv`). eRPC Direct Shreds is deliberately unsubscribed (`shredstream_endpoint` is a reserved placeholder).
- **Stream-watermarked `AccountStore` & bit-exact quoting (`arb-quote-exact`)**: Separates per-account `write_slot` from the Geyser stream-verified watermark (reset on stream disconnect) so static `AmmConfig` and quiet tick/bin arrays stay valid while stale untracked accounts fail closed. All 5 routable venues quote with integer arithmetic matching on-chain rounding (`63/63` `exact_in` mainnet swap fixtures at **`0`-lamport error**, `8,520` Orca ticks at `0` mismatches), bounded to `MAX_TX_ARRAYS = 3` (`build_at_slot_bounded` / `quote_exact_in_bounded`) and slot lag `exact_max_slot_lag = 2`.

### Execution Plane

- **5-venue direct CPI (`dex_cpi/`)**: Replaces the closed legacy OKX V1 router (`6m2CDdhR...`, hard-rejected fail-closed) with direct on-chain CPI builders for Raydium V4 (`SwapBaseInV2`, 8 accounts), Raydium CPMM (`swap_base_input`, 13 accounts), Raydium CLMM (`swap`, 13 accounts + `U1024` bitmap traversal), Orca Whirlpool (`swap`, 11 accounts), and Meteora DLMM (`swap2`, 19 accounts, fixed `(token_x_mint, token_y_mint)`, readonly `dlmm_pk` placeholder, `b"bitmap"` PDA seed, `U1024` bitmap traversal).
- **Atomic V0 transaction**: Compute-budget ixs → Kamino Lend `0.1 bp` flash borrow (sole registered provider; unwired Solend deregistered) → explicit per-leg `leg_amounts_raw` direct-CPI swaps (final leg `min_return >= repay + expected_profit_lamports`) → Kamino flash repay → relay tip transfer. Compiled with `AltManager` (read-only in `dry_run`; post-extend slot settle `active_from_slot = extend_slot + 1` in live) and an async 2 s cached blockhash (zero `std::sync` locks held across `.await`).
- **Dual-simulated dispatch with anti-double-submit**: Both the BlockRazor primary TX and a distinct Jito-tipped fallback TX (`real_signed_fallback`) must pass `simulateTransaction` (`Processed`, `sig_verify: true`) before send. Fallback to Jito fires **only** when `BlockrazorError::is_definitely_not_accepted()` holds — ambiguous errors (`408`/`502`/`503`/`504`/timeout/malformed) suppress fallback to prevent double-execution.
- **V0 confirmation & accounting**: `confirmation.rs` queries `getTransaction` with `maxSupportedTransactionVersion: Some(0)` (`CommitmentConfig::confirmed`) and credits realized on-chain lamport balance delta only after `ConfirmedOk`. Rejected submissions are accounted zero-cost; dry-run cycles isolate via `risk.record_simulated`.
- **Optional staged OKX Pallas (`:8080`/`:9100`)**: Turnkey loopback deployment kit (`deploy/pallas/`), two-port HTTP client (`crates/arb-network/src/pallas.rs`: `:8080` `/swap-instruction`, `/swap`, `/program-id-to-label`, `/evict-pools`; `:9100` `/health`, `/ready`, `/status`, `/metrics`), and `swap_tob_v3` Borsh fee/trim trailer inspector (`crates/arb-executor/src/pallas_tob.rs`). Kept off the live hot loop until empirical **Gate T1** passes ([`docs/PALLAS_EXECUTION_MATRIX.md`](docs/PALLAS_EXECUTION_MATRIX.md)).

---

## 2. Providers & Infrastructure

| Role | Provider | Region / Bind | Verified Configuration & Facts |
|---|---|---|---|
| Market data + RPC | **eRPC.global** | Frankfurt (`grpc-far-point` / `grpc-fra1-1`, `edge.erpc.global`) | Yellowstone Geyser gRPC push (`ERPC_API_KEY` / IP allowlist) + Edge JSON-RPC (`{ERPC_EDGE_KEY}`); vault balances via Geyser (`vault_rpc_poller = false`); Direct Shreds unsubscribed |
| TX submission (primary) | **BlockRazor** | `https://frankfurt.solana.blockrazor.io` | `POST /sendTransaction`, `GET /getTipAccounts`, `POST /health`; `BLOCKRAZOR_API_KEY` header; `334 ms` (3 TPS) send floor enforced in code; anti-double-submit guard |
| TX submission (fallback) | **Jito** direct | Frankfurt block engine | Distinct signed V0 TX (`simulate_before_send` gated); fires only on `is_definitely_not_accepted()` primary failure |
| Flash liquidity | **Kamino Lend** | On-chain (`KLend2g3cP87f…`) | Main Market `7u3HeH…5PfF`, wSOL reserve `d4A2pr…Bc4Q`, **`0.1 bp`** borrow fee (integer ceiling `repay_ceil_u128`); atomic rollback is tip-free |
| Optional long-tail router | **OKX Pallas** *(staged)* | Loopback `127.0.0.1:8080` / `:9100` | Staged in `deploy/pallas/` & `config_pallas.toml`; gated behind Gate T1 & Tier-3 `arb-quote-exact` "Rayon X" fee/slot audit |
| Metrics | **Prometheus** | Loopback `127.0.0.1:9091` | Lock-free `arb-metrics` HTTP/1.1 exporter (`RelayType::Blockrazor`, signed `AtomicI64` PnL, Pallas counters); opt-in via `[metrics] enabled = true` |

---

## 3. Calibration & Model

Optuna 17-parameter campaign over the Substreams account tape (`[463000000, 463060000)`, Convention A temporal split: warmup `10 000` slots / train `30 000` slots at `eval_every = 2` / holdout `20 000` slots evaluated **once** at `eval_every = 1`). Full protocol, sampler ablation (TPE / Random / GP / Pareto), and PedAnova: [`calibration/README.md`](calibration/README.md), [`calibration/VERDICT.txt`](calibration/VERDICT.txt), [`calibration/WINNER_params.json`](calibration/WINNER_params.json).

| Candidate | Holdout `pnl_sum` (modeled) | Executed | Modeled `cyc/h` | `pnl/cycle` | Train→Holdout (`pnl/h`) |
|---|---:|---:|---:|---:|---:|
| `arb_tpe` t#24 | `1 220.80` | `10 137` | `~4 564` | `~0.120` | `-17%` *(halves: `1 329.89` / `1 251.87`)* |
| **`arb_pareto` t#23 (locked)** | **`2 176.18`** | **`17 288`** | **`~7 770`** | **`~0.126`** | **`~0%`** |

- **Locked parameters (`calibration/WINNER_params.json`)**: `l_min = 3`, `l_max = 4` (`l_span = 1`), `top_k_for_solver = 64`, `budget_sol = 28.48`, `reference_trade_sol = 0.121`, `min_profit_threshold_pct = 0.067`, `min_pool_liquidity_usd = 324.16`, `min_profit_threshold_solver = 0.0053`, `stale_pool_ttl_ms = 169 421`, `hot_window_ms = 1 524`, `hot_pool_cap = 398`, `full_scan_every = 133`, `mip_time_limit = 0.055 s`, `latency_budget_ms = 151.8 ms`, `max_simultaneous_cycles = 4`, `tip_profit_share_pct = 58.0%`, `mlofi_k = 0.0037`.
- **PedAnova importance (`arb_tpe`)**: `budget_sol` (`0.59`, mechanical), `mlofi_k` (`0.12`), `stale_pool_ttl_ms` (`0.075`), `min_pool_liquidity_usd` (`0.041`), `max_simultaneous_cycles` (`0.032`).
- **Submission channel headroom**: `~7 770` modeled cyc/h (`2.16 TPS`) sits inside the BlockRazor 3 TPS tier (`~72%` channel utilization).

> **Honest Viability Qualification ([`docs/VIABILITY.md`](docs/VIABILITY.md) & [`calibration/part3_offline_verdict.json`](calibration/part3_offline_verdict.json)).**
> `2 176.18 SOL` is strictly a **single-tape modeled upper bound** produced on pre-fix
> linear MILP vertex sizing without adversary competition or landing failures — **not**
> a live profit forecast. Offline forensics (`21` logs, `1,943,674` lines + `63/63`
> exact-in mainnet fixtures) confirmed both phantom mechanisms:
> 1. **Type-I (bang-bang slippage)**: exact concave sizing `q*` rescued `8/20` controlled
>    CPMM dislocation cases from `-3.82..-10.32 SOL` linear vertex losses to positive net `PnL_exact(q*)`.
> 2. **Type-II (mixed-vintage `|Δslot| > 2`)**: `0/22` coeval `SOL/USDC` pairs had arbitrage,
>    while asynchronous pairing across `>2` slots fabricated `24/1,746` apparent profitable
>    phantoms (`0` survived coeval revalidation).
>
> `src/bin/replay.rs` (`--exact`) and `calibration/optuna_arb.py` (`--exact` / `OPTUNA_EXACT=1`)
> now enforce Unix epoch timestamps, cross-block pool-mutation deduplication, `slot_persistence_histogram`,
> and contest discounting (`--survival-discount`, `--landing-rate`, `--revert-cost-lamports`).
> Re-tuning on larger compute is explicitly blocked until **Gates 1–2** pass on a disjoint second-regime tape.

---

## 4. Configuration Profiles (`config*.toml`)

All shipped profiles are parse- and safety-verified by `arb_config::tests::test_shipped_configs_parse` (`dry_run = true`, positive `scanner.sol_usd_price`, valid 32-byte base58 mints, zero raw secrets). `exact_max_slot_lag` defaults to `2` via serde when omitted; live mode (`dry_run = false`) rejects `exact_max_slot_lag == 0` and any unexpanded `{VAR}`/`${VAR}` placeholder fail-closed at boot.

| Profile | Purpose | `dry_run` | `exact_max_slot_lag` | `sol_usd_price` | `budget_sol` (`l_min..l_max`) | `[erpc]` / `[blockrazor]` / `[pallas]` | `[rt]` |
|---|---|---:|---:|---:|---:|---|---|
| `config.toml` | Default mainnet template | `true` | `2` | `150.0` | `10.0` (`3..8`) | `erpc=on` / `br=on` / `pallas=off` | `off` |
| `config_frankfurt.toml` | Frankfurt deep-pool prod (`$15k` min liq, `max_tokens=200`) | `true` | `2` *(default)* | `150.0` | `100.0` (`3..8`) | `erpc=on` / `br=on` / `pallas=off` | `on` (CPU `1`, `mlockall`) |
| `config_frankfurt_rt.toml` | Frankfurt multi-core Linux RT (`50 ms` tick, CPUs `5/6/7`) | `true` | `2` *(default)* | `150.0` | `10.0` (`3..8`) | `erpc=on` / `br=on` / `pallas=off` | `on` (CPUs `5/6/7`, `mlockall`) |
| `config_mainnet_canary.toml` | Staged mainnet canary (`10%` revert cap, `500 ms` pace) | `true` | `2` *(default)* | `150.0` | `1.0` (`3..6`) | `erpc=on` / `br=on` / `pallas=off` | `on` (CPU `1`, `mlockall`) |
| `config_live_minimal.toml` | 4-pool `pool_accounts` allowlist + `arb_pareto` t#23 params | `true` | `2` | `95.0` | `28.48` (`2..4`) | `erpc=on` (`fra1-1`) / `br=on` / `pallas=off` | `off` |
| `config_poc_fork.toml` | Surfpool local mainnet-fork PoC (`127.0.0.1:8899` + shim) | `true` | `2` | `95.0` | `28.48` (`3..4`) | `erpc=on` (local fork RPC) / `br=off` / `pallas=off` | `off` |
| `config_pallas.toml` | Staged OKX Pallas Gate T1 profile (`:8080`/`:9100`, `[cycles]`) | `true` | `2` | `150.0` | `5.0` (`3..6`) | `erpc=on` / `br=on` / `pallas=on` (`shadow_mode=true`)* | `off` |
| `config_tokyo.toml` | Tokyo regional template (Jito Tokyo primary) | `true` | `2` *(default)* | `150.0` | `10.0` (`3..8`) | `erpc=off` / `br=off` / `pallas=off` | `on` (CPUs `2/3/4`, `mlockall`) |
| `config_devnet.toml` | Solana devnet validation (3 DEXs, `500 ms` poll) | `true` | `2` *(default)* | `150.0` | `1.0` (`3..5`) | `erpc=off` / `br=off` / `pallas=off` | `off` |
| `config_live5.toml` *(gitignored)* | Local calibrated HFT profile (`arb_pareto` t#23 verbatim) | `true` | `2` | `95.0` | `28.48` (`3..4`) | `erpc=on` (`fra1-1`) / `br=on` / `pallas=off` | `off` |

*\*`[pallas]` client and `swap_tob_v3` inspector are staged off the live hot loop pending empirical Gate T1 (`deploy/pallas/t1_smoke_test.py`).*

---

## 5. Workspace Layout (`13` Packages, `4` Binaries, `2` Examples)

```text
solana-arb/
├── Cargo.toml                     Workspace manifest (12 crates + root solana-arb, feature `solana`)
├── src/
│   ├── main.rs                    Boot, validate_live_ready, pre-worker arb-rt + 3-worker pinned Tokio runtime
│   ├── hot_loop.rs                Per-tick HFT pipeline (scan -> DFS -> MILP -> exact resize -> gates -> CPI -> submit -> confirm)
│   └── bin/
│       ├── replay.rs              Offline Substreams tape replay & calibration driver (`--exact`, requires `solana`)
│       ├── poc_fork.rs            Surfpool fork full flash-cycle PoC (mainnet genesis guard, requires `solana`)
│       └── poc_cpmm_swap.rs       Surfpool single-leg direct-CPI swap PoC (mainnet genesis guard, requires `solana`)
├── crates/
│   ├── arb-config/                TOML schema, {VAR}/${VAR} expansion, validate_live_ready, redact_url, token registry
│   ├── arb-math/                  Closed-form CPMM / CLMM / DLMM math helpers
│   ├── arb-dex-parsers/           6 subscribed DEX binary parsers + SPL Token vaults + tick arrays (discriminator-gated)
│   ├── arb-network/               eRPC Geyser gRPC stream, VaultTracker, MintDecimals, BlockRazor, Jito, TipOracle, staged Pallas client
│   ├── arb-graph/                 SnapshotService, routable log-rate graph, check_cycle_joint_freshness, pipeline, exact sizing bridge
│   ├── arb-tropical/              Max-plus semiring & branch-and-bound DFS simple-cycle oracle
│   ├── arb-solver/                HiGHS binary MILP (mip_time_limit + mip_rel_gap, tropical fallback, example p37b_bench) + integer sizer
│   ├── arb-quote-exact/           Bit-exact integer quoters (5 venues), watermarked AccountStore, MAX_TX_ARRAYS=3, 63 exact-in mainnet fixtures
│   ├── arb-gate/                  PreTradeChecker (check_exact, fail-closed cold start) & persisted RiskManager
│   ├── arb-executor/              5-venue dex_cpi/, Kamino Lend 0.1 bp flashloan (example p42_flash_test), AltManager, V0 tx_compiler/confirm, staged pallas_tob
│   ├── arb-metrics/               Lock-free Prometheus counters (BlockRazor, signed AtomicI64 PnL, Pallas) & 127.0.0.1:9091 HTTP server
│   └── arb-rt/                    Linux RT helpers (CPU affinity, SCHED_FIFO, mlockall, bounded prefault_stack; no-op on Windows)
├── calibration/                   Optuna driver (`optuna_arb.py --exact`), playbook, VERDICT.txt, WINNER_params.json, part3_offline_verdict.json
├── deploy/
│   └── pallas/                    Turnkey Ubuntu loopback installer (`install_host.sh`), healthcheck.sh, t1_smoke_test.py, *.env.example, README.md
├── docs/                          Audit report, continuation plan, Pallas execution matrix, viability gates, PoC & architecture docs (`docs/INDEX.md`)
├── subsrtreams/
│   └── tape_kit/                  Substreams watchset builder (`build_watchset.py`), chunker, extraction & merge scripts, MANIFEST.md
├── tests/                         7 workspace integration & audit suites (flaw_verification, integration, phase_a_part3_verification, pre_deploy_audit, production_readiness, sizing_retry, trading_flow_audit)
├── tools/                         Offline forensics (`offline_forensics_and_phantom_eval.py`), Surfpool fork shim/launchers, quote_validation/
├── scripts/                       Remote verification helper (`remote_test_p33_p38.sh`)
├── config*.toml                   9 shipped profiles (+ local gitignored `config_live5.toml`)
├── decimals_store.seed.tsv        250-mint bootstrap seed avoiding cold-start Edge RPC re-fetch
├── STATUS.md / RUNBOOK.md         Reverse-chronological work log & operational pause/resume runbook
└── AGENTS.md                      Local Windows toolchain & contributor guardrails
```

---

## 6. Execution Path (One Cycle)

```text
boot: AppConfig::load (+ expand_env) -> live --features solana check -> validate_live_ready()
  -> pre-boot kill_switch_path check -> arb_rt::init_rt (mlockall) -> 3-worker Tokio runtime
     (workers 0..3 pinned to [brain_cpu, network_cpu, execution_cpu], SCHED_FIFO on 0, prefault_stack)
  -> single keypair load -> Kamino accounts & on-chain hub balance seed -> Geyser + BlockRazor + metrics

tick (poll_interval_ms):
  kill-switch / SIGINT / SIGTERM check (5 s pending_txs drain + risk/decimals flush on exit)
  -> hot-window scoping (hot_window_ms, hot_pool_cap, full_scan_every; seeds [sol_mint, usdc_mint])
  -> routable log-rate graph (scanner.dexes intersect, normalized, stale_pool_ttl_ms, min_pool_liquidity_usd, mlofi_k)
  -> find_simple_cycles DFS oracle (SOL-closed, l_min..=CU-capped l_max, max_candidates ceiling)
  -> alpha band (0, 0.20] -> HiGHS binary MILP (mip_time_limit, mip_rel_gap, latency_budget_ms; tropical fallback)
  -> arb-quote-exact concave integer resize (AccountStore watermark, exact_max_slot_lag=2, MAX_TX_ARRAYS=3, repay_ceil_u128)
     + B2 runner-up walk (up to 16 attempts / max_simultaneous_cycles)
  -> fail-closed gates:
       RiskManager + rolling 20-TX max_revert_rate_pct + live tip_floor + bundle_rate_limit (>=334 ms on BlockRazor)
       + PreTradeChecker::check_exact + expand_synthetic_path (reject still_synth)
       + RecentPoolTracker / intra-tick pool claims + preblock_skip_window_ms + check_cycle_joint_freshness
       + scoped RouteMapper + Token-2022 / transfer-fee reject
  -> 5-venue dex_cpi V0 compile (Kamino 0.1 bp flashloan, explicit leg_amounts_raw, min_return >= repay + profit)
     + account-lock cap (<=56 pre-flight / <=64 post-compile, max_accounts_per_tx non-ALT) + 1232 B cap
     + AltManager (read-only in dry_run; auto-provision + post-extend slot settle in live) + async 2 s cached blockhash
  -> simulateTransaction (Processed, sig_verify: true) on BOTH primary AND Jito fallback TXs
  -> BlockRazor POST /sendTransaction ──[only if is_definitely_not_accepted()]──► Signed Jito fallback
  -> V0 confirmation polling (maxSupportedTransactionVersion: 0) -> credit realized on-chain delta only on ConfirmedOk
```

---

## 7. Testing & Verification

### Linux (Production / Frankfurt Colocation Host)

```bash
# Release binary (--features solana is REQUIRED for live signing, ALT & V0 confirmation)
cargo build --release --features solana

# Full workspace static check across all 13 packages, 4 binaries & 2 examples (0 warnings)
cargo check --workspace --bins --examples --features solana

# Full workspace test suites (sole ignored test: live paid probe `erpc_probe_plain_vs_bidi_subscribe`)
cargo test --workspace --features solana --no-fail-fast   # 760 passed, 0 failed, 1 ignored
cargo test --workspace --no-fail-fast                     # 745 passed, 0 failed, 1 ignored

# Run engine (positional config path; defaults to config.toml; shipped configs default to dry_run = true)
./target/release/solana-arb config_frankfurt_rt.toml

# Offline Substreams tape replay (--exact bit-exact quoting + contest expectation model)
./target/release/replay \
  --tape tape_merged.jsonl.gz \
  --config config_live_minimal.toml \
  --decimals subsrtreams/tape_kit/decimals.json \
  --out replay_out.jsonl \
  --eval_every 1 \
  --exact
```

### Windows (Local Toolchain via `build_env.bat` + `CARGO_TARGET_DIR`)

When developing inside OneDrive on Windows, `CARGO_TARGET_DIR` must point outside OneDrive (e.g. `C:/arb-target`) so OneDrive folder attributes do not break `autocfg`. The gitignored `build_env.bat` exposes portable Strawberry Perl (`openssl-sys`), `libclang` (`highs-sys`), `cmake`, and `protoc` (see [`AGENTS.md`](AGENTS.md)), enabling full `--features solana` builds and tests locally (`arb-rt` RT syscalls degrade safely to logged no-ops on Windows):

```cmd
cmd /c "set CARGO_TARGET_DIR=C:/arb-target&& build_env.bat cargo check --workspace --bins --examples --features solana"
cmd /c "set CARGO_TARGET_DIR=C:/arb-target&& build_env.bat cargo test --workspace --features solana --no-fail-fast"
cmd /c "set CARGO_TARGET_DIR=C:/arb-target&& build_env.bat cargo test --workspace --no-fail-fast"
```

### Offline Smoke & Forensics Verification

```bash
python deploy/pallas/t1_smoke_test.py --self-test          # 12/12 Pallas Gate T1 harness checks passed offline
python tools/offline_forensics_and_phantom_eval.py         # 21 logs + 63/63 fixtures (0-lamport err), 0 secrets -> calibration/part3_offline_verdict.json
```

---

## 8. Operational Posture & Viability Gates

| Dimension | Verified State (`2026-11-27`) |
|---|---|
| **Codebase** | `main @ 68e6222` + audited Phase B (`45/45` findings + `12/12` deep-review fixes) + Phase 1 zero-bug wiring fixes (`W1`–`W4`) |
| **Test Scoreboard** | `760 passed / 0 failed / 1 ignored` (`--features solana`) · `745 passed / 0 failed / 1 ignored` (default) · `0` `rustc` warnings · `12/12` Pallas self-test · `63/63` exact swap fixtures (`0`-lamport error) |
| **Servers** | Prior Frankfurt hosts retired/destroyed — **`0` active processes**; fresh Ubuntu 24.04 (`8 vCPU / 16 GB`, Frankfurt) host pending provisioning |
| **Wallet & Configs** | Reference wallet `Exxw4d…WhcEB`; `dry_run = true` across all shipped profiles; `{ENV_VAR}` placeholders only (no secrets in git) |
| **Next Gates** | Sequential [`docs/VIABILITY.md`](docs/VIABILITY.md) **Gates 1 → 5** & [`docs/CONTINUATION_PLAN_2026-11-26.md`](docs/CONTINUATION_PLAN_2026-11-26.md): (1) second-regime exact replay persistence/accept check → (2) contest-discounted `PnL_exact(q*) > 0` → (3) Surfpool fork multi-venue V0 arb proof → (5) 24 h `<1M credits/day` trip-wire soak → (4) staged mainnet canary (plus optional Gate T1 for OKX Pallas) |

---

## 9. Design Invariants

1. **Zero secrets in git, logs, or `Debug`** — endpoints and keys use `{ENV_VAR}` / `${ENV_VAR}` placeholders only; `redact_url` / `redact_err_str` scrub credentials from boot/error logs and `Debug` impls; `AppConfig::validate_live_ready()` refuses to start live with unexpanded placeholders, empty credential query params, or a missing BlockRazor key.
2. **Confirmed-state & coeval freshness** — decisions run on Yellowstone Geyser-confirmed state; stream-watermarked `AccountStore` (`exact_max_slot_lag = 2`, live `0` rejected fail-closed), `check_cycle_joint_freshness`, and `stale_pool_ttl_ms` reject mixed-vintage phantoms; valuation-only venues (`pumpswap`) never eclipse routable pools.
3. **Bit-exact concave sizing & bounded execution** — `arb-quote-exact` (`MAX_TX_ARRAYS = 3`, integer `repay_ceil_u128`) replaces linear vertex sizing and walks runner-ups instead of starving on a single MILP pick.
4. **Fail-closed across every stage** — live boot without `--features solana`, pre-boot/per-tick kill-switch, unnormalized reserves, cold-start cycles, synthetic residue (`still_synth`), Token-2022 / transfer-fee mints, `>64` account locks / `>1232 B` V0 envelopes, rolling `max_revert_rate_pct`, and mandatory `simulateTransaction` (`Processed`, `sig_verify: true`) on both primary and fallback TXs all skip rather than gamble.
5. **Atomic execution & anti-double-submit** — Kamino `0.1 bp` flash borrow → 5-venue `dex_cpi` swaps → repay → tip execute inside one V0 TX (atomic tip-free rollback); Jito fallback fires **only** when `BlockrazorError::is_definitely_not_accepted()` rules out ambiguous in-flight acceptance; V0 confirmation (`maxSupportedTransactionVersion: 0`) settles realized on-chain deltas only after `ConfirmedOk`, rejected submits cost `0`, and `dry_run = true` isolates accounting via `risk.record_simulated` without touching ALTs.
6. **Deterministic fallbacks & pre-worker RT isolation** — HiGHS MILP (`mip_time_limit` + `mip_rel_gap`, `MAX_INFLIGHT_MILP = 1`) falls back deterministically to tropical top-1; on Linux (`[rt] enabled = true`), `arb_rt::init_rt` (`mlockall`) runs **before** constructing the explicit 3-worker Tokio runtime that pins workers `0..3` to `[brain_cpu, network_cpu, execution_cpu]`, elevates worker `0` to `SCHED_FIFO`, and prefaults stacks (`<= 8 MiB` + `2 MiB` headroom) while leaving blocking-pool threads unpinned.

---

*Audit & final state: [`docs/FINAL_STATE_2026-11-26.md`](docs/FINAL_STATE_2026-11-26.md) · continuation plan: [`docs/CONTINUATION_PLAN_2026-11-26.md`](docs/CONTINUATION_PLAN_2026-11-26.md) · Pallas matrix: [`docs/PALLAS_EXECUTION_MATRIX.md`](docs/PALLAS_EXECUTION_MATRIX.md) · viability gates: [`docs/VIABILITY.md`](docs/VIABILITY.md) · operations: [`RUNBOOK.md`](RUNBOOK.md) · work log: [`STATUS.md`](STATUS.md) · doc index: [`docs/INDEX.md`](docs/INDEX.md)*
