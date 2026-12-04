# Changelog — `solana-arb` Engineering & Quantitative Release Ledger

Format modeled on *Keep a Changelog* with strict verification ledger discipline: every test count reported below was executed on the repository tree after final edits under both `--features solana` and default features (`0` `rustc` warnings).

| Milestone Commit | Date | Scope Summary | `--features solana` | Default Build |
|---|---|---|---:|---:|
| **`7255501`** (`4ec8c5a`..`7255501`) | `2026-12-04` | Frankfurt Green-Line Pre-Prod Certification (5/5 Test A + Bit-Exact Calibration, Surfpool 1.9.0 5/5 CPI & V0+ALT, Shadow Live `<= 242k/d` RPC Pacing & `47` Boot `AmmConfig`s) | **`844+` + `43/43` + `12/12` bin + `10/10` replay** | `43/43` `arb-config` |
| **`2687cb7`** | `2026-12-03` | Live-Execution Hardening (Strict CLMM/DLMM CPI, Splash Bounds, Geyser Eviction/Scoping, BlockRazor, Settlement & Risk) | **`844 / 0 / 1`** (`41` targets) | **`814 / 0 / 1`** (`38` targets) |
| **`74f68d8`** | `2026-12-03` | Zero-Alloc Direct HiGHS C-API (`HighsEngine`), Dantzig B&B & `0-1` Set-Packing Clique Portfolio Optimizer | `834 / 0 / 1` (`40` targets) | `805 / 0 / 1` (`37` targets) |
| **`ed333e0`** | `2026-12-03` | 5-Axis Quant Trading Audit & Triple-Verified Solana V0/ALT Math | `824 / 0 / 1` (`39` targets) | `795 / 0 / 1` (`36` targets) |
| **`62f5526`** | `2026-12-03` | eRPC `1,000,000`-Credit Protection (`[CREDIT-GUARD]` & `[RPC-METER]`) | `812 / 0 / 1` (`38` targets) | `785 / 0 / 1` (`35` targets) |
| **`577f060`** | `2026-12-03` | Green Light Linux gRPC Colocation, Test A/B/C Turnkey & E2E Atomic Audit | `811 / 0 / 1` (`38` targets) | `784 / 0 / 1` (`35` targets) |
| **`1d6c0bc`** / **`c0fe81c`** | `2026-11-29` | AUDIT-4 Surgical Fixes (P0–P2) & Default-Build Warning Cleanup | `808 / 0 / 1` (`38` targets) | `782 / 0 / 1` (`35` targets) |
| **`6f27921`** | `2026-11-28` | 3D Protocol Verification & Phase In-Simple Hardening | `780 / 0 / 1` (`38` targets) | `759 / 0 / 1` (`35` targets) |
| **`8262bc1`** | `2026-11-27` | Stream 1–4 Surgical Audit, E2E Mock Cluster (1k ticks), Monte Carlo (100k days) | `777 / 0 / 1` | `757 / 0 / 1` |
| **`aeae41f`** | `2026-11-26` | Phase A/B Remediations (45 findings + Waves B0–B3 + Pallas staging) | `760 / 0 / 1` | — |
| **`bda165c`** | `2026-11-06` | Direct-CPI 5-Venue Execution Replacing Legacy OKX V1 Router | — | — |

---

## `[2026-12-04]` — Commits `4ec8c5a`..`7255501`+: Frankfurt Pre-Production Green-Line Certification, V0+ALT On-Chain Proof, RPC Credit Pacing & Bit-Exact Calibration

### Added
- **Bit-Exact Recalibrated Parameters** ([`calibration/EXACT_CALIBRATED_params.json`](calibration/EXACT_CALIBRATED_params.json), [`config_shadow_frankfurt.toml`](config_shadow_frankfurt.toml), [`config_mainnet_canary.toml`](config_mainnet_canary.toml)): recalibrated against `replay --exact` on a `10,000`-slot mainnet Substreams tape (`5/5` chunks, `626.5 MiB` uncompressed, `48,655` merged lines) under BlockRazor's `0.0001 SOL` tip floor (`l=3..4`, `min_profit_threshold_pct = 0.03`, `min_profit_threshold_solver = 0.0001`, `tip_profit_share_pct = 35.0`), lifting exact acceptance from `0` to `13` (`+0.008689 SOL` net) while rejecting `100%` of `160` Holdout `f64` phantoms.
- **Boot `AmmConfig` Preload & On-Chain Fork ALT Provisioning** ([`src/main.rs`](src/main.rs), [`src/bin/poc_fork.rs`](src/bin/poc_fork.rs)): added `preload_amm_configs_if_present` loading `47` static Raydium `AmmConfig`s at boot (`0` RPC credits), and `--with-alt` / automatic `1232 B` MTU fallback ALT creation/activation in `poc_fork.rs` (`1,268 B -> 651 B`, `9` inline accts, `1` ALT).
- **Micro-Canary Runbook (`0.10 SOL` Fee Deposit)** ([`docs/REAL_WORLD_TEST_PLAYBOOK.md`](docs/REAL_WORLD_TEST_PLAYBOOK.md)): added Étape D specifying exact ATA/ALT rent vs liquid fee reserve and operator overrides (`min_hub_balance_sol = 0.025`, `max_daily_loss_sol = 0.03`, `budget_sol = 1.0`).

### Fixed
- **Substreams Bounded Concurrency & Fail-Closed Validation** ([`subsrtreams/tape_kit/run_10k_realworld_test.sh`](subsrtreams/tape_kit/run_10k_realworld_test.sh), [`tools/preflight_linux_coloc.sh`](tools/preflight_linux_coloc.sh)): enforced `MAX_PARALLEL=2`, per-PID waits, valid chunk caching, and strict `Completed successfully` validation (`! grep -q "no data received"`); fixed `${#!v}` bash substitution in `preflight_linux_coloc.sh`.
- **Steady-State eRPC Edge Credit Leak (`31.4M/day -> 0.0/day` steady-state)** ([`src/hot_loop.rs`](src/hot_loop.rs)): replaced `1s`/`3s` unthrottled `getMultipleAccounts` callers (`[EXACT]`/`[DECIMALS]`) with `should_dispatch_paced_rpc` (`2–3` warmup bursts then `300s` steady intervals capped at `100` keys/call, hard ceiling `<= 241,920/day`).

---

## `[2026-12-03]` — Live-Execution Hardening: Direct-CPI Array Bounds, Geyser Eviction & Scoping, BlockRazor Wire Hygiene, Settlement & Risk Breakers

### Added
- **Proof-of-Fix Live-Readiness Regression Suite** ([`tests/quant_live_readiness_audit.rs`](tests/quant_live_readiness_audit.rs)): `9` integration proof tests (`+2` binary unit tests in `src/main.rs` & `src/hot_loop.rs`) formally proving every remediated P0/P1 live-execution, AMM, Geyser, BlockRazor, JSON-RPC, and risk-management failure mode with zero degradation across all `64` frozen mainnet swap fixtures.
- **Hard Cumulative Loss Breaker (`max_daily_loss_sol`) & `L=2` Prometheus Telemetry** ([`crates/arb-gate/src/risk_manager.rs`](crates/arb-gate/src/risk_manager.rs), [`crates/arb-config/src/lib.rs`](crates/arb-config/src/lib.rs), [`crates/arb-metrics/src/lib.rs`](crates/arb-metrics/src/lib.rs)): added `RiskManager::set_max_daily_loss` (`MAX_DAILY_LOSS_REACHED` circuit breaker halting live dispatch when `total_pnl_sol <= -max_daily_loss_sol` even if interspersed wins reset `consecutive_failures`) and `arb_cycles_detected_total{length="2"}` export.

### Fixed
- **Direct-CPI Initialized Array Enforcement & Orca Splash Pool Bounds** ([`raydium_clmm.rs`](crates/arb-executor/src/dex_cpi/raydium_clmm.rs), [`meteora_dlmm.rs`](crates/arb-executor/src/dex_cpi/meteora_dlmm.rs), [`orca_whirlpool.rs`](crates/arb-executor/src/dex_cpi/orca_whirlpool.rs), [`whirlpool.rs`](crates/arb-quote-exact/src/whirlpool.rs), [`store.rs`](crates/arb-quote-exact/src/store.rs)):
  - Added `resolve_initialized_array_starts_from_bitmap` + `swap_ix_bounded` (CLMM) and `resolve_initialized_bin_indexes_from_bitmap` + `swap2_ix_bounded` (DLMM), passing strictly initialized `TickArray`/`BinArray` PDAs and omitting `TickArrayBitmapExtension` when absent in `AccountStore` (eliminating Anchor `AccountNotInitialized` `0xbc4` reverts on sparse pools).
  - Bounded Orca Whirlpool array starts to `valid_array_start_bounds` (`MIN_TICK_INDEX..=MAX_TICK_INDEX`) in both `arb-quote-exact` and Direct-CPI `traversed_array_starts` so Splash Pools (`tick_spacing = 32_896`, `stride = 2_894_848`) never fail with `MissingArrays` or out-of-range PDAs; added `wanted_keys_with_bitmap_depth(..., MAX_TX_ARRAYS)` (`3` non-contiguous bitmap arrays per side in live mode while preserving `1`-per-side parity on offline fixtures).
- **SPL Frozen-Vault Rejection, Live Pool Deactivation Eviction & PumpSwap Scoping** ([`spl_token.rs`](crates/arb-dex-parsers/src/spl_token.rs), [`arb-dex-parsers/src/lib.rs`](crates/arb-dex-parsers/src/lib.rs), [`arb-quote-exact/src/lib.rs`](crates/arb-quote-exact/src/lib.rs), [`grpc_stream.rs`](crates/arb-network/src/grpc_stream.rs), [`snapshot.rs`](crates/arb-graph/src/snapshot.rs)):
  - Enforced `state == 1` (`AccountState::Initialized`) in both `spl_token::parse_balance` and `arb_quote_exact::spl_token_amount`, failing closed on frozen (`state == 2`) or uninitialized (`state == 0`) vaults.
  - Added `is_deactivated_or_zero_liquidity_pool` across all 5 Direct-CPI programs + `"pool-evict"` Geyser tombstones (`SnapshotService::evict_pool`), `program_ids_for_dexes` (`scanner.dexes` Geyser owner-filter scoping), `set_exclude_valuation_only_vaults`, `seed_curated_spl_tokens`, and `parse_cpmm_effective_fee_ppm`.
- **BlockRazor Fast-Mode Payload, Settlement Metadata Requeue, RPC Timeouts & Hot-Loop Hygiene** ([`blockrazor.rs`](crates/arb-network/src/blockrazor.rs), [`mint_decimals.rs`](crates/arb-network/src/mint_decimals.rs), [`src/main.rs`](src/main.rs), [`src/hot_loop.rs`](src/hot_loop.rs)):
  - Stripped unsupported `"revertProtection"` from BlockRazor `"fast"` SWQoS JSON payloads, enforced `BLOCKRAZOR_MIN_TIP_SOL = 0.0001` (`100_000` lamports), retried `getTipAccounts` in background `/health` loop, rotated tip wallets per-cycle (`tip_rotation_cursor`), and enabled Jito fallback reuse when `tip_account_owned.is_none()`.
  - Added `classify_settlement_attempt` (`SettlementAction::RequeueForMeta`) so `ConfirmedOk` TXs caught at `Processed` before `getTransaction(confirmed)` indexing requeue cleanly without losing PnL or wSOL unwrap; decoupled RPC batch (`>= 1500 ms`) vs BlockRazor (`500..2000 ms`) HTTP timeouts and `NonblockingRpcClient` confirmed commitment; pre-classified classic 82B SPL vs Token-2022 mints off the hot path (`try_fetch_mint_info`); deferred live TX submission by 1 tick after on-chain ALT creation/extension; failed closed on `FlashloanRouter::pick == None`; shortened `RecentPoolTracker` to `2 s` (wire-only).

---

## `[2026-12-03]` — Commit `74f68d8`: Zero-Alloc Direct HiGHS C-API (`HighsEngine`), Dantzig B&B & Post-Sizing `0-1` Set-Packing Clique Portfolio Optimizer

### Added
- **Zero-Allocation Persistent `HighsEngine` C-API Wrapper** ([`crates/arb-solver/src/highs_ffi.rs`](crates/arb-solver/src/highs_ffi.rs)): direct FFI over `highs-sys` (`thread_local!`, `threads = 1`, `parallel = "off"`, `mip_heuristic_run_feasibility_jump = false`, `mip_detect_symmetry = false`, `mip_heuristic_run_rins/rens = false`, `mip_abs_gap = 1e-11`, `Highs_clearModel` + `Highs_zeroAllClocks` + `Highs_passMip` + `Highs_setSolution` + panic-free `kCallbackMipInterrupt` raw-pointer `DeadlineCtx`), eliminating per-tick OS thread storms (`0` worker spawns) and `good_lp` `HashMap`/`String` middleware churn.
- **Exact Dantzig Continuous-Knapsack Branch-and-Bound + Post-Sizing `0-1` Set-Packing Clique Portfolio Optimizer** ([`crates/arb-solver/src/lib.rs`](crates/arb-solver/src/lib.rs), [`crates/arb-graph/src/sizing.rs`](crates/arb-graph/src/sizing.rs)):
  - `solve_mip*`: tightened Big-$M$ ($d_{\text{eff}} = \min(\text{depth}, B)$) + exact Dantzig continuous-knapsack B&B (`try_dantzig_bnb_mip`) reducing `--release` `solve_mip_with_timeout(50ms)` from `2.53 ms p50 / 9.52 ms p99` to **`0.003 ms p50 / 0.004 ms p99` (`N=10`, `843x` speedup)** and **`0.012 ms p50 / 0.035 ms p99` (`N=100`)**, escalating seamlessly to `HighsEngine` CSC MILP on `N > 128` or `max_simul > 6`.
  - `select_portfolio_01` & `plan_attempts_exact_portfolio`: 3-tier exact post-concave-sizing `0-1` Set-Packing Clique optimizer (`O(M)` prefix dominance `< 6 µs` -> `u128` bitmask clique B&B `11–19 µs p50` for `M = 16..64` -> `HighsEngine` CSC Clique MIP for `M > 64`), placing globally optimal pool-disjoint portfolios ahead of B2 failover runner-ups.
- **7-Axis Institutional HiGHS HFT Audit Suite & Extended Benchmark** ([`tests/highs_hft_audit.rs`](tests/highs_hft_audit.rs), [`crates/arb-solver/examples/p37b_bench.rs`](crates/arb-solver/examples/p37b_bench.rs)): `10 / 10 PASS` covering greedy-trap alpha recovery (`+28.6%`), synthetic `poolA|poolB` pipe splitting (`W-1`), `200 / 200` exhaustive $2^M$ oracle parity, `W-3` `80 ms` shared base + marginal latency decomposition, `200`-tick `Highs_zeroAllClocks` persistence, `0` OS thread spawns on Win32/Linux, `1 µs` cooperative interrupt, and full E2E B2 failover.

### Fixed
- **Live Intra-Tick Rate-Limit vs Multi-Cycle Cardinality Alignment** ([`src/hot_loop.rs`](src/hot_loop.rs)): aligned `tick_max_simul` with `effective_bundle_rate_limit_ms(blockrazor.enabled)` (`1` when rate-limited, `max_simultaneous_cycles` when unthrottled) so rate-limited ticks never trade down from a single high-PnL hub cycle to one leg of a blocked multi-cycle pair; wired `extract_cycle_pools` into production `plan_attempts_exact_portfolio` (`W-1`); unified `sol_usd` config pricing across `f64_gate` and `exact_gate` in [`src/bin/replay.rs`](src/bin/replay.rs) (`W-4`); mirrored `active_indices` + `.binary()` in `minilp` fallback (`35 / 35 PASS`).

---

## `[2026-12-03]` — Commit `ed333e0`: 5-Axis Quant Audit & Triple-Verified Solana V0/ALT Math

### Added
- **Triple-Verified Solana V0 & ALT Wire Engine** ([`crates/arb-executor/src/alt_manager.rs`](crates/arb-executor/src/alt_manager.rs)): exported `V0_BASE_OVERHEAD_BYTES` (`104 B`), `V0_ALT_TABLE_OVERHEAD_BYTES` (`34 B`), `short_u16_len`, `exact_v0_wire_size_formula`, `exact_v0_message_size`, and `exact_ixs_account_locks` (agreeing with `bincode::serialize` to `0` bytes and matching Agave's `64` account lock cap).
- **Dedicated Internal Quant & ALT Audit Suite** ([`tests/quant_math_alt_audit.rs`](tests/quant_math_alt_audit.rs)): `12 / 12` deterministic proofs covering V0 binary framing, Agave `64` locks across 2/3/4-hop CPIs, static tip/sysvar pinning, Raydium CPMM vault deductions & canonical plan naming, DLMM volatility fees & power-factor bounds, Orca `DynamicTickArray`, Raydium CLMM `MAX_SQRT_PRICE_X64` & zero price limit, MILP gross-tip linearization, synthetic pool dedup, `q_raw` precision, and ATA rent neutrality + wSOL unwrap.
- **Deterministic `dry_run` In-Memory ALT Synthesis & Auto wSOL Unwrap** ([`src/hot_loop.rs`](src/hot_loop.rs), [`crates/arb-executor/src/confirmation.rs`](crates/arb-executor/src/confirmation.rs)): dry-run compiles real V0+ALT bundles in memory to surface true byte sizes and static account counts without spending SOL; `maybe_unwrap_wsol_if_native_low` emits SPL `CloseAccount` (`tag = 9`) when native gas balance drops below `0.05 SOL`.
- **Canonical Plan Mapping & ATA Rent Neutrality** ([`crates/arb-executor/src/dex_router_cpi.rs`](crates/arb-executor/src/dex_router_cpi.rs), [`crates/arb-executor/src/confirmation.rs`](crates/arb-executor/src/confirmation.rs)): added `canonical_plan_dex_name` (`"raydium_cpmm"` -> `"RaydiumCPMM"`, `10` accts / `24 B`) and `realized_delta_sol_with_ata_rent` (neutralizing `2,039,280` lamports/ATA in `RiskManager` PnL tracking).

### Fixed
- **V0/ALT Hot-Loop Accounting (`src/hot_loop.rs`)**: replaced broken partial `alt_addr_count` check (which rejected ~85% of valid cycles *after* paying SOL for ALT extension), lifted false `ix_accounts + 8 > 64` rejection blocking 3- and 4-hop DLMM/CLMM cycles (`43–56 <= 64` true locks), excluded Jito/BlockRazor tip accounts & `sysvar::instructions` from `alt_candidates_from_ixs`, passed full `&candidates` on `> 256` ALT rollover, and enforced the `[ANCHOR]` WSOL cycle guard.
- **AMM Curves & Direct-CPI Safety**: deducted `protocol_fees + fund_fees + creator_fees` (`@341..@413`) in [`raydium_cpmm.rs`](crates/arb-dex-parsers/src/raydium_cpmm.rs) (eliminating up to `+34.8%` phantom reserve inflation); hardened [`cp.rs`](crates/arb-quote-exact/src/cp.rs) (`rin == 0`, `swapped >= rout`, zero-fee pools); added dynamic volatility fee parsing (`@16`, `@40`) in [`meteora_dlmm.rs`](crates/arb-dex-parsers/src/meteora_dlmm.rs) and `base_fee_power_factor <= 18` in [`dlmm.rs`](crates/arb-quote-exact/src/dlmm.rs); added Orca `DynamicTickArray` decoding in [`tick_array.rs`](crates/arb-dex-parsers/src/tick_array.rs); corrected `MAX_SQRT_PRICE_X64` (`79_226_673_521_066_979_257_578_248_090`), forced `sqrt_price_limit_x64 = 0` (anti-partial-fill), and marked `bitmap_extension` read-only in [`raydium_clmm.rs`](crates/arb-executor/src/dex_cpi/raydium_clmm.rs).
- **MILP Objective Linearization & Integer Precision** ([`pipeline.rs`](crates/arb-graph/src/pipeline.rs), [`arb-solver/src/sizing.rs`](crates/arb-solver/src/sizing.rs), [`arb-graph/src/sizing.rs`](crates/arb-graph/src/sizing.rs)): replaced biased `1 / (1 + s)` scaling (`+50.85%` overstatement at Optuna $s = 0.580308$) with exact $\alpha_o = \beta + (1 - s)(\alpha - \beta)$, split `poolA|poolB` in `extract_cycle_pools`, and added `Sized.q_raw: Option<u64>`.

---

## `[2026-12-03]` — Commit `62f5526`: eRPC `1,000,000`-Credit Guard (`[CREDIT-GUARD]`)

- Added hourly and daily self-limiting credit breakers (`[CREDIT-GUARD]`) and method-weighted cost accounting (`[RPC-METER]`, notably `getMultipleAccounts = 420` credits).
- Eliminated idle `dry_run` RPC burn (suppressed periodic `get_latest_blockhash` / boot balance polls), set `poll_slot_leaders = false` by default, coalesced `decimals` lookups under `processed` commitment, and bounded `exact_fetch` backoff.
- **Verified**: `812 / 0 / 1` (`--features solana`), `785 / 0 / 1` (default).

---

## `[2026-12-03]` — Commit `577f060`: Green Light Linux Colocation & Tests A / B / C Turnkey

- **Atomicity & State Fixes**: Prioritized Raydium CLMM V2 stride (`168 B`) ahead of V1 (`120 B`) in `parse_raydium_tick_array`; preserved `vault_deductions` across empty-vault eviction and rematerialization in `SnapshotService`; excluded all TX signers from ALT candidates.
- **Turnkey Linux Phase In-Simple**: Committed `5` `.spkg` Substreams bundles and `47` mainnet `amm_configs.json` for zero-friction Test A (`replay --exact`); aligned `WatchRoute::ExactOnly` in `grpc_stream.rs` for `tick_array` & `AmmConfig` updates; added `tools/preflight_linux_coloc.sh`, secure `tmux` env injection in `tools/run_engine.sh` & `tools/run_poc.sh`, and `[1, 0, 0]` RT pinning in `config_mainnet_canary.toml`.
- **Verified**: `811 / 0 / 1` (`--features solana`), `784 / 0 / 1` (default).

---

## `[2026-11-29]` — Commits `c0fe81c` & `1d6c0bc`: AUDIT-4 Surgical Fixes (Lots P0–P2)

- Emitted `CreateIdempotent` ATAs prior to `FlashBorrow` with dynamic borrow index symmetry; enforced `StreamScope` & dynamic `AmmConfig`/tick/bin subscription in `pool_accounts` mode; moved post-dispatch accounting cleanly past known TX outcomes.
- Preserved sub-bps Whirlpool `fee_ppm`; enabled `#[serde(deny_unknown_fields)]` across config profiles; restored `SCHED_OTHER` on non-brain Tokio workers; silenced all default-build `unused_mut` warnings.
- **Verified**: `808 / 0 / 1` (`--features solana`), `782 / 0 / 1` (default).

---

## `[2026-11-27 .. 2026-11-28]` — Commits `8262bc1` & `6f27921`: Stream 1–4 Mathematical Certification & Phase In-Simple

- **Bug Class A (A1–A4)**: Propagated `pnl_gross_sol` into `SelectedCycle`, corrected dynamic tip bidding from net (`24.35%`) to gross (`58.03%`), wired Agave `div_ceil` priority fees, fixed inverted `[TIP]` net profit gate, and raised final swap `min_return = repay + tx_fee + dynamic_tip + ceil(min_profit * 1e9)` — eliminating all negative `ConfirmedOk` transactions (`14.7x` uplift in Monte Carlo `R3 Prod`: `+0.15767 SOL/day`, `0` loss TXs across `1,000,000` regime-days).
- **Bug Class B & C**: Unified `u128` ceiling Kamino `0.1 bp` fee math (`compute_flash_fee_lamports` == `repay_ceil_u128`); fixed `old_f1` & 3-region `O(log Q)` domain bracketing in `argmax_unimodal_int`; prioritized `i128` delta in V0 `confirmation.rs`; replaced synchronous hot-loop `get_slot_leaders` RPC with non-blocking async `leader_cache` (`6f27921`).
- **Institutional Telemetry & Docs**: Built `tests/ultra_e2e_latency_emulation.rs` (`1,000` ticks, `p50 = 30.13 ms`, `p99 = 50.05 ms < 151.8 ms`), `tools/monte_carlo_production_sim.py` (`100,000` days/regime), SVG blueprints, and `docs/GO_PRODUCTION_VERDICT_2026-11-27.md`.

---

## `[2026-11-06 .. 2026-11-26]` — Commits `bda165c` through `aeae41f`: Direct CPI & Phase A/B Consolidation

- Discovered OKX V1 router mainnet shutdown (`bda165c`); engineered and Surfpool-fork-proved native Direct CPI across all 5 routable DEX venues (`raydium_v4`, `raydium_cpmm`, `raydium_clmm`, `orca_whirlpool`, `meteora_dlmm`) + atomic Kamino `0.1 bp` borrow→swap→repay cycle (`5ZMiTZtFJ…`).
- Remediated all `45` Phase A/B audit findings (`aeae41f`), added `AccountStore` stream watermarking (`69.54%` mixed-vintage phantom elimination), `VaultTracker`, persistent `decimals_store.tsv`, and staged OKX Pallas loopback contract validation (`12/12`).
