# solana-arb — MEV cycle arbitrage on Solana

**Frankfurt-Ubuntu-RT-hosted Solana arbitrage bot.** Ingests pool updates
via Yellowstone gRPC + ShredStream, detects negative-cycle arbitrage
opportunities on a tropical-semiring graph, sizes them through a MILP
portfolio solver, executes them via Kamino flash loans, and submits via
the AllenHark Relay QUIC / HTTPS / Jito cascade.

## Status snapshot

| Area | State | Reference |
|---|---|---|
| Workspace build | ✅ `cargo check --workspace` EXIT 0 | `STATUS.md` |
| Tests (default features) | ✅ **517 PASS / 0 FAIL** (Frankfurt Ubuntu RT `6.8.1-1047-realtime`) | `STATUS.md` |
| Tests (`-p arb-executor --features solana --lib`) | ✅ **101 PASS / 0 FAIL** (since JX/M2a `b7c409b`) | `STATUS.md` |
| Binary with `--features solana` | ✅ `cargo check -p solana-arb --features solana` EXIT 0 (simplified in JX/M2c `3f7b5f1`) | `STATUS.md` |
| Flash-loan providers wired | ✅ Kamino (9 bps, J2-M `5b155c8`) + Solend (30 bps, J2-E `4317696`) dual-provider in router | `STATUS.md` |
| Dry-run pipeline progress | 🟡 ~60% — boot scaffold ready (JX/M2c `3f7b5f1`), hot-loop wire pending (JX/M2c-hot-loop) | `docs/DRYRUN_ROADMAP.md` |
| P4.2 Kamino flash-loan localnet | ✅ 4 / 4 Kamino validation layers passed | `docs/p42_flash_loan_validation.md` |
| P4.2 Kamino flash-loan mainnet sim | ⏳ **BLOCKED on AllenHark AH8 RPC** | `docs/allenhark_ah8_request.md` |
| Gate G3 (latency) | ✅ MILP p99 = 11.6 ms on N = 500 candidates | `docs/p37b_bench_results.md` |
| Gate G4 (kernel RT) | ✅ p99.9 = 8 µs / 6 outliers per minute on Nitro | `docs/p46_cyclictest_results.md` |
| Wiring state | 🟡 Dormant modules documented | `docs/WIRING_AUDIT.md` |

## Workspace layout

```
solana-arb/
├── src/main.rs                Pipeline orchestrator (ticks, consume, solve, submit)
├── crates/
│   ├── arb-config             Per-region TOML config + AllenHark constants
│   ├── arb-math               CLMM / CPMM closed-form formulas
│   ├── arb-graph              Pool→node graph, snapshot service, dedup, pipeline
│   ├── arb-tropical           Tropical W²..W⁸ cycle detection
│   ├── arb-solver             MILP (good_lp / HiGHS) + `tropical_top1_fallback`
│   ├── arb-gate               Pre-trade risk + cycle dedup + balance tracking
│   ├── arb-executor           TX builder, Kamino flash, DEX Router CPI, ALT mgr, flashloan router
│   ├── arb-network            gRPC / ShredStream / QUIC / HTTPS / Slipstream / Jito
│   ├── arb-metrics            Prometheus text exposition
│   ├── arb-dex-parsers        Raydium V4/CLMM, Whirlpool, Meteora DLMM, PumpSwap, SPL
│   └── arb-rt                 Real-time helpers (CPU pin, mlockall, prio)
├── docs/                      Living documentation (see docs/INDEX.md)
├── config.toml                Default config
├── config_frankfurt.toml      AWS Frankfurt (RT kernel) config
├── config_frankfurt_rt.toml   Frankfurt with RT tuning overlay
├── config_tokyo.toml          AWS Tokyo (secondary) config
├── Frankfurt_Ubuntu_RT/       Deploy scripts, backups, keys
├── STATUS.md                  Chronological work log (newest first)
└── ROADMAP.md                 Gates, SLOs, risks, critical path
```

## Quick reference

### Run the workspace tests
```bash
cargo test --workspace --lib          # 338 unit tests
cargo test --workspace --tests        # 154 integration tests
```

### MILP vs tropical bench
```bash
cargo run --release -p arb-solver --example p37b_bench
# Expected on Frankfurt: MILP N=500 p50 ≈ 8.5 ms, fallback N=1000 p50 ≈ 2 µs
```

### Kernel jitter
```bash
ssh ubuntu@18.199.22.32
sudo cyclictest -a 1 -t 1 -p 95 -i 1000 -D 60 -m -q -h 400 --mainaffinity=0
# Expected: avg 5 µs, p99.9 ≤ 10 µs, < 10 overflows per minute
```

### Build for production
```bash
cargo build --release --workspace
# Binary: target/release/solana-arb (< 40 MB after LTO=fat)
```

## Deployment targets

| Site | Purpose | Endpoint | Kernel |
|---|---|---|---|
| **Frankfurt** (AWS `i-0ecf43c3ededd255e`) | Primary EU colo for AllenHark Relay | `18.199.22.32` | `6.8.1-1047-realtime` |
| Tokyo (secondary) | APAC pool coverage | _planned_ | tbd |

## Blockers for mainnet paper-trade

1. **AllenHark AH8 RPC endpoint** — blocking P4.2 mainnet simulation.
   Discord request template ready at `docs/allenhark_ah8_request.md`.
   Whitelist `18.199.22.32`, cost ≈ $49, IP-whitelisted (no API key).
2. ~~Slipstream wiring in `main.rs`~~ ✅ **LIVRÉ 24/04** (commit `b5b6cb5`) — `SlipstreamClient` cascade QUIC → HTTPS → Jito wiré au boot, `slipstream_leg_timeout_ms` config, fallback gracieux direct-Jito.

Next: **J0-E** (live validation sous charge), **J2-E** (Solend flash module), **J1-E** (vrai ALT), **P7.1** (Token API POC).
See `ROADMAP.md §Next 24 h` for detailed next steps.

## Core design invariants

1. **No degradation** — every new feature ships with a doc comment
   "No-degradation guarantee" explaining how the legacy path stays intact.
2. **No random keys** — `Keypair::new()` banned in production (`arb-executor/src/keypair.rs` enforces load-from-file or env). Enforced by
   `tests/pre_deploy_audit.rs::audit_f1`.
3. **Deterministic fallback** — every optimisation has a timeout + a
   deterministic fallback (`solve_mip_with_timeout` → `tropical_top1_fallback`).
4. **Additive new crates** — `alt_manager`, `flashloan`, `slipstream` are
   all pure additions; removing them restores the previous behaviour.

## Git

Remote : `https://github.com/matrixcube-1/solana-arb.git` (branche `main`, push 2026-04-24).

Recent commits (most recent first) :

```
3f7b5f1 (HEAD -> main, origin/main) [JX/M2c] scaffold: kamino_static at boot + root feature forwarding
3f711f4                              [JX/M2b] account_resolver adapter helpers: TxPlan -> SignContext bundles
b7c409b                              [JX/M2a] KaminoConfig + build_accounts_for_payer helper
67ad794                              [docs]   Complete dryrun roadmap JX/M1 -> first end-to-end dry-run
31095e3                              [JX/M1]  SignContext bundle + compile_and_sign_real orchestrator
c927bcc                              [docs]   J2-E end-to-end delivered. Baseline 509/95
4317696                              [J2-E/M3] register SolendProvider in main.rs FlashloanRouter
d2b6862                              [J2-E/M2] activate solend branch in tx_compiler::real::plan_to_instructions
77fbe82                              [J2-E/M1] solend_flash module
1e53735                              [docs]   J1-E/M1+M2 delivered
eacacdb                              [J1-E/M1] AltManager::real::ensure_alt_or_create async
cd3fd3a                              [J1-E/M2] compile_sign_encode_with_alts
474b06c                              [docs]   session 24-04 recap
b5b6cb5                              [J0-M]   Slipstream cascade wired
db03660                              [J1-M]   ALT warning observability
8bf0f62                              [FX]     main.rs compiles --features solana + p42 gated
7330af7                              [J2-M]   Frankfurt validation 496/496 PASS
5b155c8                              [J2-M]   wire FlashloanRouter with Kamino forced
7fcb204                              [audit]  The Graph ecosystem v4
02dbd1a                              [session-close] 21/04 baseline
5069608                              [Track 3] P3.7b bench + P4.6 cyclictest
0d96100                              [Track 2] 492 tests baseline
```

> **Dry-run pipeline is ~60% wired** as of `3f7b5f1`. All primitive helpers exist and are tested: `SignContext`, `compile_and_sign_real`, `KaminoConfig` + `build_accounts_for_payer`, `parse_dex_type`, `extract_swap_bundles_from_plan`, `AltManager::ensure_alt_or_create`, `SolendFlashAccounts`. The boot section of `src/main.rs` already resolves a static `Arc<KaminoFlashAccounts>` under `--features solana`.
>
> **Remaining work** (tracked in `docs/DRYRUN_ROADMAP.md`) :
> - **JX/M2c-hot-loop** (~3-4 h) — expose `PoolInfo` from `snapshot_svc` + call `resolve_cycle_accounts` + build `SignContext` per cycle + dispatch `compile_and_sign_real`.
> - **JX/M3** (~1 h) — wire `AltManager::ensure_alt_or_create` in the hot loop.
> - **JX/M4** (~2 h) — `solana-test-validator` on Frankfurt + 10-min localnet dry-run.
> - **Post-AH8** — mainnet dry-run once AllenHark whitelist RPC is provisioned.
