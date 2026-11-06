# Repository Tree — Solana Arbitrage Bot

> **⚠️ SUPERSEDED 2026-11-05** — Snapshot avril 2026 (ère AllenHark/Slipstream).
> Depuis : AllenHark excisé (9 fichiers), arb-network = eRPC+BlockRazor+Jito,
> `calibration/` ajouté, `src/bin/replay.rs` ajouté. Pour la structure
> actuelle : `git ls-files` ou `README.md §4`.
>
> Generated 2026-04-28 against commit `4d3ce3c` (Phase H closed: software
> pipeline 100 % validated, awaiting wallet funding). One annotation per
> significant file. Bytes counts come from the working tree at that commit;
> expect ±5 % drift across sessions.
>
> For the institutional narrative covering theoretical foundations,
> performance gates, and real expansion possibilities (The Graph, scaling,
> compliance), see [`WHITEPAPER_2026-04-28.md`](WHITEPAPER_2026-04-28.md).

---

## 1. Top-level layout

```
solana-arb/
├── .git/                                        # repository metadata
├── .gitignore                                   # 2 121 B  — excludes target/, keys/, large logs
├── 2026-03-19_11-04/                            # legacy snapshot (kept for archaeology)
├── Cargo.lock                                   # 202 KB   — pinned deps for reproducible RHEL-RT build
├── Cargo.toml                                   # 3.7 KB   — workspace root, 11 crates + bin
├── Frankfurt_Ubuntu_RT/                         # remote deploy assets (keys, scripts, state)
│   ├── keys/                                    #   pem keys (gitignored content)
│   ├── scripts/
│   │   ├── jx_m4_build3.sh                      #     last-good build wrapper
│   │   ├── jx_m5_devnet_launch.sh               # *  JX/M5 devnet launcher (added 2026-04-27)
│   │   └── jx_m5_mainnet_dryrun.sh              # *  JX/M5 mainnet dry-run launcher (added 2026-04-27)
│   ├── state/                                   #   runbook artefacts (build logs, dryrun reports)
│   └── README.md                                #   per-host operator notes
├── README.md                                    # 21.7 KB  — operator-facing entry point
├── ROADMAP.md                                   # 62 KB    — session-by-session ground truth
├── Relay Service.md                             # AllenHark Relay Service contract notes
├── STATUS.md                                    # 74 KB    — historical heartbeat (legacy, archived)
├── Solana-Arbitrage-Bot-master/                 # legacy reference repo (do not modify)
├── allenhark_documentation.md                   # 35 KB    — AllenHark dashboard notes (RTT, IP whitelisting)
├── config.toml                                  # 2.4 KB   — local / dev config
├── config_devnet.toml                           # 4.3 KB   — devnet validation harness
├── config_frankfurt.toml                        # 7.6 KB   — Frankfurt RT mainnet (primary)
├── config_frankfurt_rt.toml                     # 5.2 KB   — alt RT profile (kept for diff)
├── config_mainnet_canary.toml                   # 5.4 KB   — 1 SOL canary rollout
├── config_tokyo.toml                            # 2.7 KB   — Tokyo region (future)
├── crates/                                      # 11 sub-crates, see §2
├── docs/                                        # operator docs + audits, see §3
├── flashloan_solana_kamino/                     # Kamino IDL + reference decoders
├── frankfurt_build.log                          # last manual cargo build log
├── install.log                                  # initial RT install log
├── jito_docs_raw.json                           # 94 KB    — Jito docs scrape (referenced in src)
├── jito_documentation.md                        # 75 KB    — Jito Block Engine ref
├── jx_m2c_delta.tar.gz, jx_m3_*.tar.gz          # incremental WAR ROOM tarballs
├── kamino_docs_raw.json                         # 78 KB    — Kamino docs scrape
├── kamino_flashloan_documentation.md            # 53 KB    — Kamino program ref
├── kamino_flashloan_reference.js                # JS reference impl
├── scripts/                                     # local helpers (1 file)
├── solana-arb-jxm5.tar.gz                       # 1.2 MB   — full source tarball used to seed Frankfurt RT
├── src/main.rs                                  # the binary, see §2.0
├── subsrtreams/                                 # The Graph Substreams investigation
├── target/, target-check/                       # build artefacts (gitignored)
└── tests/                                       # workspace-level integration tests
```

> Files marked with `*` were added in this session (JX/M5 PROD 2026-04-27).
> The legacy `STATUS.md` is being phased out in favour of `ROADMAP.md`; do
> not write to it any more.

---

## 2. Crates

### 2.0  bin: `src/main.rs`

The single binary — owns the boot sequence and the hot loop. It imports
every workspace crate it needs and contains all the **glue logic**: tracing
init, config validation, RT init, gRPC stream spawn, hot loop with kill
switch, dry-run paths, and graceful shutdown.

Key landmarks (line numbers approximate, see commit `a7a4268`):

- **L40-120** — config + tracing + metrics bootstrap.
- **L120-260** — RT init, FlashloanRouter, Kamino accounts, AltManager, RPC.
- **L260-350** — Yellowstone gRPC stream spawn (M4: watchdog loop with
  exponential backoff + `last_grpc_event_ms`).
- **L350-490** — TipFloorOracle, Slipstream, RouteMapper hoist (M3),
  PreTradeChecker hoist with `flashloan_mode=true` (M5/PT7).
- **L490-700** — hot loop body: snapshot → tropical → MILP → gate → flash
  pick → build → compile → submit → log.
- **L700-1100** — kill-switch monitoring, status logger, panic hooks.

### 2.1 `arb-config`

```
crates/arb-config/
├── Cargo.toml
└── src/
    ├── lib.rs                                   # struct Config, FeesConfig, ExecutionConfig, RtConfig…
    └── tokens.rs                                # mint registry helpers, USDC / SOL / well-known mints
```

The `Config::load` reader is **strict** (rejects unknown fields with serde
deny), but several legacy fields use `#[serde(default = "...")]` to keep old
TOML files compatible. The JX/M5 fixes M1 and M2 added
`tip_profit_share_pct` and `bundle_rate_limit_ms` here.

### 2.2 `arb-rt`

```
crates/arb-rt/
├── Cargo.toml
└── src/lib.rs                                   # init_rt, set_thread_affinity, set_rt_priority, ntp_check
```

Linux-only RT primitives. On non-Linux it short-circuits to "standard mode"
and logs `[RT] Disabled — running in standard mode` (validated in the
2026-04-27 boot test).

### 2.3 `arb-dex-parsers`

```
crates/arb-dex-parsers/
├── Cargo.toml
└── src/
    ├── lib.rs                                   # parse_pool() dispatch on program_id
    ├── helpers.rs                               # endian helpers, sqrt_price decoders
    ├── meteora_dlmm.rs                          # Meteora DLMM bin liquidity layout
    ├── orca_whirlpool.rs                        # Orca v1 + Whirlpool layouts
    ├── pumpswap.rs                              # Pump.fun pool decoder (read-only)
    ├── raydium_clmm.rs                          # Raydium concentrated liquidity
    ├── raydium_v4.rs                            # Raydium V4 constant-product
    └── spl_token.rs                             # SPL token account / mint decoder
```

Pure no-network parsing. Used by `SnapshotService` to turn raw
`AccountUpdate` bytes into a typed `PoolInfo`.

### 2.4 `arb-network`

```
crates/arb-network/
├── Cargo.toml
└── src/
    ├── lib.rs                                   # public re-exports
    ├── allenhark_https.rs                       # HTTPS submit leg (POST /relay/submit)
    ├── allenhark_quic.rs                        # QUIC submit leg with cert pinning
    ├── grpc_stream.rs                           # Yellowstone client + reconnect (M4)
    ├── http_client.rs                           # tuned reqwest client (TLS, keep-alive, h2)
    ├── jito_submitter.rs                        # Jito Block Engine bundle submit
    ├── pool_update.rs                           # PoolUpdate type, channel sink
    ├── rate_limiter.rs                          # token-bucket + per-leg ceilings
    ├── shred_decoder.rs                         # Solana shred bytewise parser
    ├── shredstream.rs                           # UDP listener (Linux setsockopt SO_RCVBUF, cfg(unix))
    ├── slipstream.rs                            # cascade QUIC→HTTPS→Jito + circuit breaker (SS4)
    ├── tip_oracle.rs                            # tip floor oracle (p50/p75/p95)
    └── vault_tracker.rs                         # vault balance subscriber
```

`slipstream.rs` is the central submission orchestrator; the SS4 fix added
`last_all_failed_at_ms` and `breaker_cooldown_ms` to short-circuit useless
probes on a dead network.

### 2.5 `arb-graph`

```
crates/arb-graph/
├── Cargo.toml
└── src/
    ├── lib.rs                                   # SnapshotService entry, RouteMapper
    ├── cycle_dedup.rs                           # path canonicalisation, dedup
    ├── pipeline.rs                              # candidates_to_solver_inputs (PL1+PL2 fixes)
    └── snapshot.rs                              # mint registry, pool index, fresh-data window
```

`pipeline.rs` is the **mathematical bottleneck** of the bot. JX/M5 PL1
clamps α at 0.20, PL2 replaces the arbitrary `latency_ms = n_txs × 0.4`
with a measured `80 + 10 × (extra_legs)` ms.

### 2.6 `arb-tropical`

```
crates/arb-tropical/
├── Cargo.toml
└── src/lib.rs                                   # tropical_multiply, Candidate, reconstruct_path (+ oracle.rs: find_simple_cycles — production DFS; scan_all_lengths — test-only)
```

Hot-path module: every cycle re-runs `W^L`. Accepts pre-allocated buffers
to avoid per-tick reallocations (P1 audit smell flagged for next session).

### 2.7 `arb-solver`

```
crates/arb-solver/
├── Cargo.toml
└── src/
    ├── lib.rs                                   # solve_mip + solve_mip_with_timeout + tropical_top1 fallback
    └── examples/p37b_bench.rs                   # latency benchmark (`cargo run --example p37b_bench`)
```

HiGHS through the `highs` crate. Time-limit defaults to 50 ms; on timeout
the fallback picks the single best tropical cycle and skips MILP.

### 2.8 `arb-gate`

```
crates/arb-gate/
├── Cargo.toml
└── src/
    ├── lib.rs                                   # public API
    ├── pre_trade.rs                             # PreTradeChecker (9 checks + AMM slippage), PT7 flashloan_mode
    └── risk_manager.rs                          # RiskMgr: balance, consecutive failures, revert rate
```

`pre_trade.rs` exposes `PreTradeChecker::check(...) -> CheckResult` with
typed reject codes (`EXPOSURE_INSTRUMENT`, `STALE_BOOK`, `THIN_WALL`,
`EXCESSIVE_SLIPPAGE`, `INSUFFICIENT_MARGIN`, …). The PT7 fix skips
`INSUFFICIENT_MARGIN` when `flashloan_mode=true`.

### 2.9 `arb-executor`

```
crates/arb-executor/
├── Cargo.toml
└── src/
    ├── lib.rs                                   # public re-exports + crate-level invariants
    ├── account_resolver.rs                      # Kamino + DEX pool + Jito tip account resolution
    ├── alt_manager.rs                           # AltManager: cache, extend (AM6), evict-warn (AM2)
    ├── dex_cpi/                                 # direct per-venue CPI (OKX router dead on mainnet):
    │   ├── mod.rs                               #   DexVenue dispatch, fail-closed on missing pool_data
    │   ├── raydium_cpmm.rs                      #   swap_base_input (Anchor disc)
    │   ├── raydium_v4.rs                        #   SwapBaseInV2 tag 0x10, 8 accounts (post-OpenBook)
    │   ├── orca_whirlpool.rs                    #   swap + 3 tick arrays + oracle PDA
    │   ├── raydium_clmm.rs                      #   swap 9 fixed + tick-array/bitmap-ext remaining
    │   └── meteora_dlmm.rs                      #   swap2 16 fixed + bin arrays, host_fee_in=program id
    ├── dex_router_cpi.rs                        # LEGACY generic router CPI — OKX 6m2CDdhR dead on mainnet (kept for accounts/types)
    ├── flashloan.rs                             # FlashloanRouter, ProviderStats (FL4 default reserve=0)
    ├── kamino_flash.rs                          # Kamino flash_borrow / flash_repay ix builders + PDA derivations
    ├── keypair.rs                               # secure load + zeroize-on-drop
    ├── route_mapper.rs                          # RouteMapper: cycle indices → SwapLegs (M3 hoist target)
    ├── solana_tx.rs                             # ProductionTxPlan, ALT threshold (ST4 = 32)
    ├── solend_flash.rs                          # Solend flash_borrow / flash_repay equivalents
    ├── tx_builder.rs                            # atomic plan assembly (TB1 + TB2 fixes)
    └── tx_compiler.rs                           # plan_to_instructions, compile_and_sign[_real], TC1/TC2/KF3
└── examples/p42_flash_test.rs                   # Kamino + Solend wiring proof (`--example p42_flash_test`)
```

Largest crate by LOC and the most tested. Owns the chain-side correctness:
the JX/M5 fixes here (KF3, TC1, TC2, ST4, AM2, AM6, FL4, AR3, AR6, KF8,
TB1, TB2) cover ~60 % of the WAR ROOM tableau.

### 2.10 `arb-math`

```
crates/arb-math/
├── Cargo.toml
└── src/
    ├── lib.rs                                   # ln_rate, min_input_for_target_pnl
    └── clmm_math.rs                             # Concentrated liquidity bin math (Orca/Raydium)
```

### 2.11 `arb-metrics`

```
crates/arb-metrics/
├── Cargo.toml
└── src/lib.rs                                   # Prometheus registry, gauges, histograms, server on :9091
```

---

## 3. `docs/`

```
docs/
├── INDEX.md                                     # *  refreshed 2026-04-28 (Phase H closed)
├── WHITEPAPER_2026-04-28.md                     # ** institutional whitepaper, ≈3 800 words + Annexe A (technical) + Annexe B (≈18 mermaid diagrams)
├── ARCHITECTURE.md                              # *  refreshed 2026-04-28 (G1/H-5 invariants)
├── TRADING_FLOW.md                              # *  refreshed 2026-04-28 (+G1 + H-5 mermaid)
├── REPO_TREE.md                                 # *  refreshed 2026-04-28 (this file)
├── SOAK_6H_GPRIME_REPORT.md                     # Phase G' airworthiness certificate
├── SOAK_24H_T1H40_FINDINGS.md                   # pre-G' deep analysis (origin of TR2/G1/GR1)
├── DRYRUN_ROADMAP.md                            # 19 KB — dry-run plan + acceptance criteria
├── ALLENHARK_COLOCATION_FRANKFURT.md            # network co-lo + IP whitelist evidence
├── allenhark_ah8_request.md                     # the AH8 RPC service request thread
├── dryrun_M4_2026-04-26.md                      # last localnet dryrun report
├── p37b_bench_results.md                        # solver latency bench
├── p42_flash_loan_validation.md                 # Kamino + Solend wiring proof
├── p46_cyclictest_results.md                    # RT kernel cyclictest evidence (sub-µs jitter)
├── SUBSTREAMS_AUDIT.md                          # The Graph Substreams investigation summary
├── THEGRAPH_ECOSYSTEM_AUDIT.md                  # 71 KB — full ecosystem deep dive (v4)
├── WIRING_AUDIT.md                              # crate-to-crate boundary check
└── archive/                                     # frozen historical reports (25 files)
```

The Phase H closing report `PHASE_H_SESSION_RECAP_2026-04-27.md` lives at
the **repo root** (not in `docs/`) so it stays visible at a glance when
opening the repo on GitHub.

> `*` = updated this session. `**` = newly authored this session.

---

## 4. Configuration files reference

| File | Purpose | Live? | Owner section that may need editing |
|---|---|---|---|
| `config_frankfurt.toml` | Mainnet RT primary on `i-0ecf43c3ededd255e` | yes (dry_run) | `[network] rpc_url`, `[allenhark] grpc_endpoint`, `[fees] tip_profit_share_pct`, `[execution] dry_run` |
| `config_mainnet_canary.toml` | 1 SOL canary rollout | not yet | same as frankfurt + `[execution] dry_run = false` + lower `[risk] budget_sol` |
| `config_devnet.toml` | Devnet boot validation | yes | `[wallet] keypair_path`, `[scanner] max_tokens` |
| `config_frankfurt_rt.toml` | Variant RT profile (kept for `diff` reference) | no | — |
| `config_tokyo.toml` | Tokyo region template | no | future expansion |
| `config.toml` | Generic local / dev | no | — |

---

## 5. Frankfurt RT remote layout

The Frankfurt host (`18.199.22.32`, `i-0ecf43c3ededd255e`, RHEL-RT
equivalent) mirrors the repo at `/opt/solana-arb/`:

```
/opt/solana-arb/
├── target/release/solana-arb                    # 10.9 MB binary, last built 2026-04-27 00:39 UTC
├── config_frankfurt.toml                        # synced from this repo
├── config_devnet.toml                           # synced from this repo
├── config_mainnet_canary.toml                   # synced from this repo
├── keypair.json                                 # boot keypair, pubkey 43tn6WiSD5qzHZNLqEk5imsiJbJt7KgbbFecNLnkzimq
├── crates/, src/, Cargo.{toml,lock}             # full source tree (rebuildable)
├── _scp_staging/                                # scratch (auto-cleaned)
└── Frankfurt_Ubuntu_RT/scripts/                 # mirrored launch scripts
```

`/tmp/devnet_run.log` and `/tmp/mainnet_dryrun.log` collect runtime stdout
+ stderr; rotate manually after each session.

---

## 6. How to keep this file fresh

1. After any new top-level file or crate addition: append a row + 1-line
   description here, then rebuild the byte counts via:

   ```powershell
   Get-ChildItem -Recurse -File | Where-Object { $_.FullName -notlike "*target*" } | ForEach-Object { "{0,8} {1}" -f $_.Length, $_.FullName.Replace((Get-Location).Path + "\", "") }
   ```

2. After any rename / removal: edit the relevant row **and** flag it in
   `ROADMAP.md` so future sessions don't grep the old name.
3. Diagrams (mermaid) live in `TRADING_FLOW.md`, not here.
