# solana-arb — MEV cycle arbitrage on Solana

[![Tests](https://img.shields.io/badge/tests-247%2F247-brightgreen)](#testing)
[![Prod-ready](https://img.shields.io/badge/prod--ready-75%25-yellow)](#path-to-prod)
[![Region](https://img.shields.io/badge/region-Frankfurt%20RT-blue)](#deployment)
[![License](https://img.shields.io/badge/license-private-red)](#)

> **Frankfurt-Ubuntu-RT-hosted Solana arbitrage bot.** Ingests pool updates via Yellowstone gRPC + ShredStream UDP, detects negative-cycle arbitrage opportunities on a tropical-semiring graph (W² → W⁸), sizes them through a MILP portfolio solver, executes them via Kamino/Solend flash loans, and submits via the AllenHark Relay QUIC → HTTPS → Jito cascade.

---

## 🚦 Status snapshot (2026-04-27)

| Area | State | Reference |
|---|---|---|
| **JX/M5 PROD WAR ROOM** | ✅ **25 fixes appliqués (P0+P1)** | `ROADMAP.md` |
| Workspace build (`--features solana`) | ✅ EXIT 0 (Frankfurt RT 6.8.1-1047) | — |
| Tests (default) | ✅ **247 PASS / 0 FAIL** Windows | `cargo test -p arb-*` |
| Tests Linux RT (full) | ✅ **510+ PASS / 0 FAIL** | `STATUS.md` |
| Boot pipeline | ✅ 0 panic, full hot-loop wired | `JX/M4` (2026-04-26) |
| **Live mainnet** | 🟡 PHASE F devnet pending | `config_devnet.toml` |
| **Mainnet canary** | 🟡 PHASE G after F | `config_mainnet_canary.toml` |
| Gate G3 (latency MILP) | ✅ p99 = 11.6 ms / N=500 | `docs/p37b_bench_results.md` |
| Gate G4 (kernel RT) | ✅ p99.9 = 8 µs / Nitro | `docs/p46_cyclictest_results.md` |

**Strategic intent** (from operator, 2026-04-27 01:00 CEST) :
> *"100% prod, MEV arbitrage flashloan, scan 1000 most-traded tokens, ROI 15% NET cycle target, 100 SOL min pool depth, devnet → mainnet canary → full prod."*

---

## 🏗️ Architecture

```
                                 ╭─────────────────────────────────────────╮
                                 │  YELLOWSTONE gRPC + SHREDSTREAM UDP      │
                                 │  (AllenHark relay.allenhark.com:4433)    │
                                 ╰────────────────┬─────────────────────────╯
                                                  │  PoolUpdate stream (5 ticks/s)
                                                  ▼
   ╭──────────────╮       ╭──────────────────────────────────────╮
   │ SnapshotSvc  │ ◄─────│ M4 watchdog: auto-reconnect          │
   │ (mints, 1k)  │       │  exp backoff 500ms→30s + stale warn  │
   ╰──────┬───────╯       ╰──────────────────────────────────────╯
          │
          │ build_log_matrix_from_pools (W matrix, hub=SOL+USDC)
          ▼
   ╭──────────────╮      ╭──────────────────╮     ╭──────────────────╮
   │ Tropical scan│ ───► │ Pipeline αβγ     │───► │ MILP solver      │
   │ W²..W⁸       │      │ alpha cap 0.20   │     │ HiGHS, p99 11ms  │
   │ 199-487 cands│      │ (15% NET ROI)    │     │ portfolio sizing │
   ╰──────────────╯      ╰──────────────────╯     ╰────────┬─────────╯
                                                            │
                                                            ▼ selected cycles
                                              ╭──────────────────────────╮
                                              │ PreTradeChecker (10 chk) │
                                              │ flashloan_mode=true      │
                                              │ → ATA gate, slippage,    │
                                              │   exposure, drift, etc.  │
                                              ╰────────────┬─────────────╯
                                                           │ pass
                                                           ▼
                                          ╭──────────────────────────────╮
                                          │ FlashloanRouter              │
                                          │ Kamino (9 bps) ↔ Solend (30) │
                                          │ score = -fee + success +    │
                                          │   weights × latency          │
                                          ╰────────────┬─────────────────╯
                                                       │
                                                       ▼
        ╭──────────────────────────────────────────────────────────╮
        │ TX builder (atomic flash cycle)                          │
        │  ix[0]: ComputeUnit limit (800k CU)                      │
        │  ix[1]: ComputeUnit price (0 — Jito tip is the bid)      │
        │  ix[2]: FlashBorrow ← borrow_idx tracked DYNAMICALLY     │
        │  ix[3..N-1]: DexRouterSwap × L (3-8 cycle legs)          │
        │  ix[N-1]: FlashRepay (atomic invariant)                  │
        │  ix[N]:   Jito tip transfer (% of MILP-projected PnL)    │
        ╰────────────┬─────────────────────────────────────────────╯
                     │ compile_and_sign_real_with_keypair_and_rpc
                     │ (Arc<RpcClient> shared, saves 50-200ms TLS)
                     ▼
              ╭─────────────────────────────╮
              │ ALT manager (auto-extend)   │
              │ ensure_alt_or_create        │
              │ post-create settle 450ms    │
              ╰────────┬────────────────────╯
                       │
                       ▼
   ╭───────────────────────────────────────────────────────────╮
   │ SLIPSTREAM CASCADE (3 legs, 50ms each, circuit breaker)   │
   │   1. AllenHark QUIC (84.32.223.83:4433, 1.17ms RTT)       │
   │   2. AllenHark HTTPS (relay.allenhark.com)                │
   │   3. Jito Frankfurt block engine                          │
   │   Circuit breaker: 1s cooldown after AllFailed            │
   ╰───────────────────────────────────────────────────────────╯
                       │
                       ▼
                   On-chain
                   atomic
                   revert
                   on fail
```

---

## 📁 Workspace layout

```
solana-arb/
├── src/main.rs                  Pipeline orchestrator (boot, ticks, hot loop)
├── crates/
│   ├── arb-config               Per-region TOML + serde defaults (M1, FL4 fixes)
│   ├── arb-math                 CLMM/CPMM closed-form (Raydium, Orca, Meteora)
│   ├── arb-graph                Pool→node graph, snapshot, dedup, pipeline (PL1+PL2)
│   ├── arb-tropical             Tropical W²..W⁸ cycle detection
│   ├── arb-solver               MILP (good_lp/HiGHS) + tropical fallback
│   ├── arb-gate                 PreTradeChecker (10 checks, PT7 flashloan_mode)
│   ├── arb-executor             TX builder, Kamino/Solend flash, ALT, router
│   ├── arb-network              gRPC, ShredStream, QUIC, HTTPS, Slipstream
│   ├── arb-metrics              Prometheus text exposition
│   ├── arb-dex-parsers          Raydium V4/CLMM, Whirlpool, DLMM, PumpSwap, SPL
│   └── arb-rt                   Real-time helpers (CPU pin, mlockall, prio)
├── docs/                        Living docs (see docs/INDEX.md)
├── config_frankfurt.toml        Mainnet PROD config (1000 tokens, 100 SOL pool)
├── config_devnet.toml           Devnet validation config (NEW JX/M5)
├── config_mainnet_canary.toml   Mainnet canary 1 SOL budget (NEW JX/M5)
├── config_tokyo.toml            APAC secondary
├── Frankfurt_Ubuntu_RT/         Deploy scripts, systemd units, key vault
├── ROADMAP.md                   Gates, SLOs, JX/M5 WAR ROOM, prod path
└── STATUS.md                    Chronological work log
```

---

## ⚔️ JX/M5 PROD WAR ROOM — 25 fixes (2026-04-27)

| Phase | Commit | Fixes | Tests | Description |
|---|---|---|---|---|
| **A** quick wins | `4dc88e1` | **14** | 136/136 | PL1 alpha cap 0.20 (15% NET ROI), PL2 latency_ms réaliste, TC2 reject TX>1232B, ST4 ALT seuil 32, KF8 unify SPL/ATA/wSOL const, AR3 cfg-gate stub PDA, AM6 hoist blockhash, M3+M5 hoist gate construction, M11 tip zero-clone, M2 bundle_rate_limit_ms 200ms config, M8 clippy fix, +Windows shredstream cfg(unix) |
| **B** moyens | `5863f90` | **7** | 136/136 | M1 tip_profit_share_pct from config (was hardcoded 50%), FL4 ProviderStats default reserve=0 (failover-safe), AM2 cache eviction warn, TC1 RpcClient Arc share (-50-200ms/cycle), AR6 ATA OnceLock cache, SS4 circuit breaker slipstream 1s cooldown, PT7 flashloan_mode in PreTradeChecker |
| **C** lourds | `9f9eebc` | **4** | 247/247 | KF3 borrow_ix_index DYNAMIQUE (track actual position, was hardcoded =2), TB1+TB2 min_return semantics fix (dim wrong → conservative=1, real slippage at MILP+atomic revert), M4 gRPC watchdog auto-reconnect exp backoff 500ms→30s + stale-stream warning |
| **E** configs | `90510de` | **3** | — | `config_frankfurt.toml` prod-tuned (1000 tokens, 100 SOL pool, budget 100 SOL, 800k CU, 200ms rate limit), `config_devnet.toml` NEW (real-execution validation), `config_mainnet_canary.toml` NEW (1 SOL canary, 10% revert ceiling) |

**Coverage** : 17/20 P0 fixed + 8/23 P1 fixed = **58% of audited issues closed**, **42% → 75% prod-ready**.

### Key regressions prevented

- **KF3** : if any new pre-borrow ix is added (e.g. ALT lookup, ATA create), the hardcoded `borrow_ix_index=2` would silently break Kamino's introspection check on-chain. Now tracked dynamically in `plan_to_instructions`.
- **PT7** : `INSUFFICIENT_MARGIN` check (`notional/portfolio > 0.5`) is meaningless in flashloan mode (portfolio untouched until repay). Skipped via `flashloan_mode=true` flag.
- **FL4** : Default `ProviderStats::reserve_available_lamports = u64::MAX` accepted any borrow even with no live RPC stats. Changed to `0` (failover-safe) — caller must explicitly seed before pick().
- **TC1** : `compile_and_sign_real_with_keypair_and_rpc()` accepts `Arc<RpcClient>` — saves the 50-200ms TLS handshake / cycle. The hot loop now reuses the boot-time client.
- **M4** : Yellowstone gRPC watchdog wraps the spawn in `loop { run; sleep_with_backoff; }` so transient gRPC failures (network blip, AH endpoint restart) auto-recover instead of leaving the bot on stale snapshot data forever.

See `ROADMAP.md §JX/M5 PROD WAR ROOM` for the full breakdown and reasoning.

---

## ⚙️ Configurations

| File | Purpose | Budget | Pool min | dry_run |
|---|---|---|---|---|
| `config_frankfurt.toml` | **Mainnet PROD** | 100 SOL | 100 SOL ($15k) | true → flip to false after canary |
| `config_devnet.toml` | **Devnet validation** | 1 SOL | $100 | false (real submission) |
| `config_mainnet_canary.toml` | **Mainnet canary** | 1 SOL | 100 SOL | false (real submission) |
| `config_tokyo.toml` | APAC secondary | 10 SOL | $1k | true |

### Key tunables (`config_frankfurt.toml`)

```toml
[scanner]
min_pool_liquidity_usd = 15000.0   # 100 SOL @ $150
max_tokens = 1000                  # most-traded mints
poll_interval_ms = 200

[brain]
l_min = 3                          # cycle length min
l_max = 8                          # cycle length max
budget_sol = 100.0                 # max flashloan principal
reference_trade_sol = 1.0
min_profit_threshold_pct = 0.3     # 30 bps gross floor

[fees]
tip_profit_share_pct = 50.0        # M1 fix: from config (was hardcoded)
kamino_flash_fee_bps = 9.0

[execution]
compute_unit_limit = 800000        # supports L=8 cycles
bundle_rate_limit_ms = 200         # M2 fix: 5 bundles/sec HFT
dry_run = true                     # flip after devnet validation

[risk]
max_revert_rate_pct = 30.0         # auto-stop ceiling
min_hub_balance_sol = 0.05         # gas reserve
```

---

## 🚀 Build & Run

### Workspace tests

```bash
# All unit + integration tests (Windows OK)
cargo test --workspace --lib --tests
# Expected: 247+ PASS / 0 FAIL

# arb-* crates only (no Solana SDK link)
cargo test -p arb-config -p arb-graph -p arb-tropical -p arb-gate \
           -p arb-math -p arb-solver -p arb-executor

# Integration tests (Solana SDK linked)
cargo test -p arb-executor --features solana --lib
```

### Production build (Frankfurt RT)

```bash
ssh ubuntu@18.199.22.32
cd /opt/solana-arb
git pull origin main
bash Frankfurt_Ubuntu_RT/scripts/jx_m4_build3.sh
# Output: target/release/solana-arb (~40 MB, LTO=fat)
```

### Run

```bash
# Devnet validation (PHASE F)
nohup ./target/release/solana-arb config_devnet.toml > devnet.log 2>&1 &
tail -f devnet.log | grep -E '\[(EXEC|RISK|GATE|WATCHDOG|SLIPSTREAM)\]'

# Mainnet canary (PHASE G, 1 SOL budget)
nohup ./target/release/solana-arb config_mainnet_canary.toml > canary.log 2>&1 &

# Full mainnet (after 24h stable canary)
nohup ./target/release/solana-arb config_frankfurt.toml > prod.log 2>&1 &
```

### Kill switch

```bash
# Graceful shutdown (config_*.toml has kill_switch_path = "kill.txt")
touch /opt/solana-arb/kill.txt
# Bot exits cleanly at next tick.
```

---

## 🛣️ Path to prod

### ✅ DONE — JX/M1 → JX/M5 (2026-04-20 → 2026-04-27)

- **JX/M1-M4** : full hot-loop wiring with Kamino flashloan, ALT manager, RpcClient pre-load, gRPC live, AllenHark QUIC RTT 1.7ms.
- **JX/M5 WAR ROOM** : 25 fixes in 4 phases, 247/247 tests, configs prod ready.

### 🟡 NEXT — PHASE F + G + H

| Phase | Effort | Goal |
|---|---|---|
| **F Devnet** | 1 day | Build Frankfurt RHEL `--features solana`, deploy `config_devnet.toml`, validate ≥1 signed TX submitted on-chain devnet, observe 24h, 0 panics, watchdog activates on stalled stream |
| **G Canary** | 2-3 days | `config_mainnet_canary.toml` 1 SOL budget, observe `revert_rate < 10%`, scale to 100 SOL after stable |
| **H Hardening** | 1-2 weeks | systemd unit, Prometheus metrics, alerting (PagerDuty), runbook ops, AM1 ALT-au-boot async, simulateTransaction systematic |

### Gates

| Gate | Threshold | Status |
|---|---|---|
| **G1** Compile | `cargo check --workspace --features solana` EXIT 0 | ✅ |
| **G2** Tests | All test_* PASS | ✅ 247/247 |
| **G3** MILP latency | p99 ≤ 50 ms | ✅ p99 = 11.6 ms |
| **G4** Kernel RT | p99.9 ≤ 10 µs | ✅ 8 µs / Nitro |
| **G5** Devnet TX | ≥1 signed + landed devnet | 🟡 PHASE F |
| **G6** Mainnet canary | `revert_rate < 10%` × 24h × 1 SOL | 🟡 PHASE G |
| **G7** Mainnet full | `revert_rate < 5%` × 7 days × 100 SOL | 🟡 PHASE H |
| **G8** PnL net positive | Net SOL gain over 7 days | 🟡 PHASE H |

---

## 🔒 Core design invariants

1. **No degradation** — every new feature ships with a "No-degradation guarantee" comment. Removing the new code path restores legacy behaviour bit-identically.
2. **No random keys** — `Keypair::new()` banned in production. `arb-executor/src/keypair.rs` enforces load-from-file or env. Enforced by `tests/pre_deploy_audit.rs::audit_f1`.
3. **Deterministic fallback** — every optimisation has a timeout + a deterministic fallback (`solve_mip_with_timeout` → `tropical_top1_fallback`).
4. **Atomic flash invariant** — every TX is `[compute_limit, compute_price, flash_borrow, swap*, flash_repay, tip]`. The repay's introspection check guarantees borrow → repay atomicity. KF3 fix made the borrow position dynamic so additional pre-borrow ixs don't break this.
5. **Failover-safe defaults** — `ProviderStats::reserve_available_lamports = 0` by default (FL4 fix). Live stats must be seeded before `router.pick()` returns Some.
6. **Bounded latency** — Slipstream legs hard-deadline 50 ms each. Circuit breaker 1s cooldown after AllFailed to avoid burning RTT into dead endpoints (SS4 fix).
7. **Observable everything** — every gate decision, every leg attempt, every revert is logged with a structured tag (`[GATE]`, `[EXEC]`, `[SLIPSTREAM]`, `[WATCHDOG]`).

---

## 📡 Network endpoints

| Service | Endpoint | Latency | Notes |
|---|---|---|---|
| AllenHark Relay QUIC | `84.32.223.83:4433` | 1.17 ms | IP whitelist, no API key (mainnet) |
| AllenHark HTTPS | `relay.allenhark.com` | ~5 ms | Backup leg |
| AllenHark gRPC (Geyser) | `185.191.118.175:10001` | 17 ms | Live PoolUpdate stream |
| Jito Block Engine FRA | `frankfurt.mainnet.block-engine.jito.wtf` | ~3 ms | Fallback leg + bundle submission |
| Solana RPC (mainnet) | `api.mainnet-beta.solana.com` | ~50 ms | Snapshot only, not hot path |
| Solana RPC (devnet) | `api.devnet.solana.com` | ~80 ms | Devnet validation |

---

## 🧪 Testing

```bash
# 247/247 quick test loop (15s, Windows-friendly)
cargo test -p arb-config -p arb-graph -p arb-tropical \
           -p arb-gate -p arb-math -p arb-solver -p arb-executor

# Full Linux RT validation (510+ tests, ~3 min)
ssh ubuntu@18.199.22.32 "cd /opt/solana-arb && cargo test --workspace --features solana --release"

# Specific safety nets
cargo test -p arb-executor --lib flashloan::tests   # FL4 router pick gates
cargo test -p arb-executor --lib tx_compiler        # KF3 borrow_idx dynamic
cargo test -p arb-graph     --lib pipeline          # PL1 alpha cap 0.20
cargo test -p arb-gate      --lib pre_trade         # PT7 flashloan_mode
```

---

## 🔧 Operator runbook

### Daily checks (canary phase)

```bash
# Revert rate
grep '\[RISK\] Revert rate' canary.log | tail -10
# Should be < 10%. If >10% for 30min, kill switch.

# Stream health
grep '\[WATCHDOG\]' canary.log
# Empty = healthy. If "no PoolUpdate for X s", investigate gRPC.

# PnL
grep '\[EXEC\] landed' canary.log | awk '{sum+=$NF} END {print sum}'
# Cumulative SOL gained.
```

### Tuning levers (no rebuild needed)

| Symptom | Lever | File |
|---|---|---|
| Too few candidates | ↓ `min_pool_liquidity_usd` | `config_*.toml [scanner]` |
| MILP latency creep | ↓ `top_k_for_solver` | `config_*.toml [brain]` |
| TX too large | ↓ `l_max` (cycle length cap) | `config_*.toml [brain]` |
| Tip floor too aggressive | ↓ `tip_profit_share_pct` | `config_*.toml [fees]` |
| Frequent reverts | ↑ `simulate_before_send` | `config_*.toml [execution]` |
| Stalled stream | Kill + restart, watchdog logs in main.log | systemd |

---

## 📚 Documentation

| Doc | Purpose |
|---|---|
| `ROADMAP.md` | Single source of truth — gates, SLOs, JX/M5 WAR ROOM, path to prod |
| `STATUS.md` | Chronological session log (newest first) |
| `docs/INDEX.md` | Index of all living docs |
| `docs/DRYRUN_ROADMAP.md` | JX/M2c → JX/M4 → mainnet sequencing |
| `docs/p42_flash_loan_validation.md` | Kamino flash-loan localnet validation |
| `docs/p46_cyclictest_results.md` | Kernel RT jitter measurements |
| `docs/allenhark_ah8_request.md` | RPC whitelist request template |
| `Frankfurt_Ubuntu_RT/README.md` | Deploy scripts, systemd, key vault |

---

## 🌐 Git

**Remote** : `https://github.com/matrixcube-1/solana-arb.git` (branch `main`)

**Recent commits (newest first)** :

```
0569f53  JX/M5 PROD: ROADMAP update WAR ROOM section
90510de  JX/M5 PROD PHASE E: configs prod (frankfurt + devnet + canary)
9f9eebc  JX/M5 PROD PHASE C: 4 fixes lourds (KF3 + TB1+TB2 + M4)
5863f90  JX/M5 PROD PHASE B: 7 fixes moyens (M1+FL4+AM2+TC1+AR6+SS4+PT7)
4dc88e1  JX/M5 PROD PHASE A: 14 quick wins parallèles
417e14d  JX/M3 cleanup: compile_and_sign_real_with_keypair pre-load
3bfb9ca  J1-E/M3 = JX/M3: AltRecord.addresses tracking
462a200  JX/M2c-hot-loop: PoolInfo + resolve_cycle_accounts wiring
3f7b5f1  JX/M2c scaffold: kamino_static at boot
```

---

## 📞 Contacts

- **Operator** : owner of `arb-wallet.json` keypair (mainnet) + AllenHark API key + Phantom devnet wallet
- **Frankfurt SSH** : `ubuntu@18.199.22.32` (AWS EC2 i-0ecf43c3ededd255e, RT kernel)
- **Repo owner** : `github.com/matrixcube-1`
- **AllenHark Discord** : whitelisted channel for AH8 RPC requests

---

## 🏁 TL;DR for new session

1. **State** : 75% prod-ready, 247/247 tests, 25 fixes committed.
2. **Next** : PHASE F = devnet validation on Frankfurt with `config_devnet.toml`.
3. **Cmd** : `ssh ubuntu@18.199.22.32 "cd /opt/solana-arb && git pull && bash Frankfurt_Ubuntu_RT/scripts/jx_m4_build3.sh && nohup ./target/release/solana-arb config_devnet.toml > devnet.log 2>&1 &"`
4. **Funding** : devnet wallet needs ~5 SOL (operator can airdrop or send 0.8 SOL from Phantom devnet wallet).
5. **Success** : ≥1 signed TX submitted to devnet RPC + 0 panic over 24h + watchdog logs clean.
