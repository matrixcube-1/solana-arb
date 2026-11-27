# Project Continuation Plan — `solana-arb` (`2026-11-26`)

> **Governing Discipline**: Every step in this continuation plan is strictly subordinated to the sequential, falsifiable decision gates defined in [`docs/VIABILITY.md`](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/docs/VIABILITY.md#L165-L199) (**Gates 1 → 5**), reconciled against the 45 verified findings in [`docs/AUDIT_REPORT_2026-11-26.md`](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/docs/AUDIT_REPORT_2026-11-26.md) and the OKX Pallas vs Direct-CPI architecture in [`docs/PALLAS_EXECUTION_MATRIX.md`](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/docs/PALLAS_EXECUTION_MATRIX.md).
>
> **Core Rule**: Gates 1–2 are **knowledge gates** (offline/low-cost empirical disambiguation of Hypothesis A vs Hypothesis B). Gates 3–5 are **staged execution & capital gates**. No compute-heavy Optuna campaign (32-core EPYC) and no live wallet funding may precede passing Gates 1–3.

---

## 1. Strict Separation of Responsibilities: Human-Owned External Blockers vs Agent-Completed Phase B Engineering

```mermaid
flowchart TD
    subgraph HUMAN["Human-Owned External Actions (Cannot Be Automated Locally)"]
        H1["H1: Submit OKX Typeform Whitelist (k0Axsial) -> OKX_API_KEY / SECRET / PASSPHRASE"]
        H2["H2: Provision Fresh Ubuntu 24.04 Host (8c / 16GB Frankfurt) — NEVER 104.238.181.77"]
        H3["H3: Rotate Leaked ERPC_EDGE_KEY & SUBSTREAMS_API_KEY + Move Secrets Off OneDrive"]
        H4["H4: Confirm eRPC Geyser Endpoint (grpc-fra1-1 vs grpc-far-point) & IP-Whitelist vs x-token"]
    end

    subgraph AGENT["Agent-Completed Phase B Engineering (In-Repo Waves B0-B3)"]
        B0["Wave B0: Restore Portable Perl + libclang, Redact URL/Error Logs, Fail-Closed ENV Expansion"]
        B1["Wave B1: Fix Scoped RouteMapper, DLMM swap2 + b'bitmap' PDA, V0 Confirmation, ALT + Async Blockhash"]
        B2["Wave B2: Watermarked AccountStore, 4-Predicate Joint-Freshness Gate, tx_array_budget=3, Unmask CPMM"]
        B3["Wave B3: Fix replay.rs Unix now_ts + exact_* JSON + Dedup, Optuna --exact, Harden 9 Configs + Guards"]
        B0 --> B1 --> B2 --> B3
    end

    H2 --> G1["VIABILITY Gate 1 & 2: Second-Tape Exact Replay & Hypothesis A/B Disambiguation"]
    H3 --> G1
    B3 --> G1
    G1 -->|"PASS (>=5% ticks, PnL(q*) > 0)"| G3["VIABILITY Gate 3: Surfpool Fork Multi-Venue Arbitrage TX Proof"]
    H1 --> GT1["Parallel Gate T1: Empirical Pallas (:8080/:9100) + Rayon X Benchmark"]
    H2 --> GT1
    H4 --> G3
    G3 -->|"PASS + Gate 5 Trip-Wire (<1M credits/day)"| G4["VIABILITY Gate 4: Mainnet Canary (0.5-1.0 SOL, >=50 TXs, >=70% Landing)"]
    GT1 -.->|"Optional Hybrid Long-Tail Routing"| G4
```

---

## 2. Human-Owned External Blockers (Operator Checklist)

These four workstreams require external provider portals, billing consoles, or credential rotation outside the local repository:

### H1 — OKX Pallas Whitelist Application *(Required Only for Optional Pallas Branch / Gate T1)*
- **Action**: Submit the OKX DEX Solana self-hosted binary whitelist request at `https://form.typeform.com/to/k0Axsial`.
- **Deliverables**: `OKX_API_KEY`, `OKX_SECRET_KEY`, and `OKX_PASSPHRASE` (currently the **only** credentials genuinely unprovisioned; see [`AUDIT_REPORT_2026-11-26.md` §6.2](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/docs/AUDIT_REPORT_2026-11-26.md)).
- **Non-Blocking Note**: `solana-arb`'s native 5-venue `dex_cpi` engine (`raydium_v4`, `raydium_cpmm`, `raydium_clmm`, `orca_whirlpool`, `meteora_dlmm`) + `arb-quote-exact` **does not depend on H1**. Gates 1, 2, and 3 can execute immediately once H2–H4 are complete.

### H2 — Provision a Fresh Dedicated Ubuntu 24.04 Host *(NEVER `104.238.181.77`)*
- **Current State**: Zero `solana-arb` servers exist (`82.24.88.202` and `185.191.119.28` destroyed `2026-11-06`; `185.191.119.29` killed `2026-11-14`).
- **NON-NEGOTIABLE GUARDRAIL**: **`104.238.181.77` (Vultr `root`) is the live Hoolink production server. NEVER SSH into, deploy binaries to, or run tests on `104.238.181.77`.**
- **Recommended Spec**: Fresh **Ubuntu 24.04 LTS**, **`8 vCPU / 16 GB RAM`** minimum (`16 GB` required if co-hosting `solana-arb` + Surfpool fork or Pallas in-memory pool cache), **Frankfurt (`eu-central`)** to minimize RTT to `frankfurt.solana.blockrazor.io`, Jito Frankfurt, and eRPC Frankfurt.
- **Host Hardening**: Create unprivileged `ubuntu` user, store runtime credentials in `/home/ubuntu/.secrets/secrets.env` (`chmod 0600`, outside git), and deploy under `/home/ubuntu/solana-arb` with standardized `kill_switch_path`.

### H3 — Rotate Leaked Credentials & Evacuate Plaintext Secrets from OneDrive
1. **Rotate `ERPC_EDGE_KEY`** (`build_env.bat:15`, `<REDACTED:len=36>`): Confirmed leaked in plaintext across 11 local `live5.log`..`live17.log` files synced to Microsoft OneDrive (`SYN-F08`). Generate a new Edge RPC key in the eRPC dashboard and revoke the old UUID.
2. **Rotate `SUBSTREAMS_API_KEY`** (`REPRISE_PALLAS_SOLANA_ARB.md:74` & `access_server_storage.txt:206`, `<REDACTED:len=39>`): Exposed in plaintext in an unencrypted Desktop Markdown file synced to OneDrive (`SYN-H14`). Issue a fresh StreamingFast token, redact line 74 of `REPRISE_PALLAS_SOLANA_ARB.md`, and standardize the variable name as `SUBSTREAMS_API_KEY` (`RUNBOOK.md:24` previously wrote `SUBSTREAMS_API_TOKEN`).
3. **Evacuate Local Master Secrets from OneDrive**: Move `access_server_storage.txt` (which holds `RESTIC_REPOSITORY` `<REDACTED:len=120>`, `RESTIC_PASSWORD` `<REDACTED:len=48>`, and the 32-char GPG passphrase for tracked `restic.env.gpg` at `:84`) and secret exports out of `C:\Users\EVROSIS\OneDrive\...` into a non-synced local path (`C:\Users\EVROSIS\.secrets\`).
4. **Verify Existing Local Keys**: Note that `ERPC_API_KEY` (`build_env.bat:11`, `<REDACTED:len=96>`) and `BLOCKRAZOR_API_KEY` (`build_env.bat:13`, `<REDACTED:len=96>`) **are already present locally** (contrary to `REPRISE_PALLAS_SOLANA_ARB.md:75,78`). Verify their active quota/validity before Gate 3/4.

### H4 — Confirm eRPC Geyser Endpoint & Authentication Mode
1. **Resolve Endpoint Discrepancy**: Repo configs split between `https://grpc-fra1-1.erpc.global` (`RUNBOOK.md:48`, `config_live5.toml:140`, `config_live_minimal.toml:150`, `config_poc_fork.toml:140`) and `https://grpc-far-point.erpc.global` (`config.toml:131`, `config_frankfurt_rt.toml:159`). Confirm in the eRPC dashboard which endpoint corresponds to the active Frankfurt Yellowstone plan.
2. **Confirm Auth Mode (`x-token` vs IP-Whitelist)**: `build_env.bat:10` documents workstation IPv4 whitelist `31.10.171.112`. When H2's new Ubuntu 24.04 Frankfurt server is provisioned, add its static public IPv4 to the eRPC IP allowlist (or confirm `x-token` via `ERPC_API_KEY` works without IP restriction).

---

## 3. Agent-Completed Phase B Engineering Scope (In-Repo Waves B0 → B3)

All code-level showstoppers identified in the Phase A audit are remediated directly inside the repository across four engineering waves:

| Wave | Findings Remediated | Concrete In-Repo Deliverables |
|---|---|---|
| **Wave B0 — Toolchain & Secret Hygiene** | `SYN-F08`, `SYN-H14`, `SYN-H15`, `SYN-H17`, `SYN-Y05` | Restore portable Strawberry Perl + LLVM `libclang.dll` under `C:\Users\EVROSIS\tools\` (`build_env.bat:3,8`); add `redact_url`/`redact_err_str` across `src/main.rs` & `src/hot_loop.rs`; scrub all 8 tracked AllenHark key lines; unify fail-closed `{VAR}`/`${VAR}` expansion across `AppConfig`; reject empty `BlockrazorClient` API key; add redacted `Debug` & `#[serde(deny_unknown_fields)]`; harden `.gitignore` (`*kp*.json`, `*.env`, `kill.txt`, `stop.txt`, `decimals_store.tsv`). |
| **Wave B1 — Live Execution & Accounting Core** | `SYN-F01`, `SYN-F02`, `SYN-F03`, `SYN-F06`, `SYN-F07`, `SYN-F09`, `SYN-H02`, `SYN-H03`, `SYN-H04`, `SYN-H06`, `SYN-H07`, `SYN-H08`, `SYN-M01`, `SYN-M03`, `SYN-Y01`, `SYN-Y02` | Fix scoped `RouteMapper::new(mints_view.to_vec())` + enforce `output_mint` checks across `account_resolver` & all 5 `dex_cpi` builders; fix Meteora DLMM `swap2` fixed `(MINT_X, MINT_Y)`, readonly `dlmm_pk` placeholder, & `b"bitmap"` PDA seed; pass `max_supported_transaction_version: Some(0)` in V0 `confirmation.rs` + `AtomicI64` PnL & `RelayType::Blockrazor` in `arb-metrics`; enforce `active_from_slot = extend_slot + 1` in `alt_manager.rs`, expand ALT account candidates & per-venue `solana_tx.rs` size estimator, add async blockhash cache + Jito fallback simulation; purge 8 fake `z3z8` mints in `tokens.rs`; gate Token-2022 transfer-fee/hook mints + derive ATAs with owning token program; deregister `SolendProvider`; guard `tick_spacing == 0`; fail-fast at startup if `!dry_run && !cfg!(feature = "solana")`. |
| **Wave B2 — Quoters, Graph & Joint-Freshness** | `SYN-F04`, `SYN-F05`, `SYN-H01`, `SYN-H05`, `SYN-H09`, `SYN-M04`, `SYN-M06`, `SYN-M07`, `SYN-M08`, `SYN-M09`, `SYN-Y03` | Separate `last_write_slot` from `GeyserStream` verified watermark in `AccountStore`; implement 4-predicate Cycle-Level Joint-Freshness Gate + live pre-block touch wiring; enforce `tx_array_budget = 3` in `ClmmPool`/`WhirlpoolPool`/`DlmmPool` and thread exact traversed array `Pubkey`s to `dex_cpi`; filter `is_routable` *inside* `build_graph_from_pools_fresh` & unmask `"raydium_cpmm"`; move `gate_passed_this_tick` & `pool_tracker` post-simulation; compute `u128` flashloan repay in `sizing.rs`; buffer early Orca tick arrays & deduct CPMM/DLMM fees in `arb-dex-parsers`; scope C1 decimals queue. |
| **Wave B3 — Replay, Optuna, Configs & Tests** | `SYN-F10`, `SYN-H10`, `SYN-H11`, `SYN-H12`, `SYN-H13`, `SYN-H16`, `SYN-H17`, `SYN-H18`, `SYN-M05`, `SYN-M11`, `SYN-M12`, `SYN-Y04` | Fix `replay.rs:1032` Unix `now_ts`, emit all 7 `exact_*` summary fields, add cross-block opportunity deduplication + contest/revert discounting; switch `optuna_arb.py` to `--exact` `exact_pnl_sum`; add `AmmConfig` + V4 + `DynamicTickArray` + bitmap extensions to `build_watchset.py`; fix `tests/trading_flow_audit.rs:138`; standardize 9 `config*.toml`s (`dry_run = true`, `exact_max_slot_lag = 2`, `[erpc]`/`[blockrazor]`, `sol_usd_price`, `kill_switch_path`, expanded `test_shipped_configs_parse`); add `SIGINT`/`SIGTERM` handler + `pending_txs` drain; add `getGenesisHash != MAINNET_GENESIS` guards to `poc_fork.rs` & `poc_cpmm_swap.rs`; update `AGENTS.md` & audit docs. |

---

## 4. Sequential Gate-Respecting Continuation Protocol (`docs/VIABILITY.md` Gates 1 → 5)

### Stage 0 — Tape Recovery & Fresh Second-Regime Extraction *(On Fresh H2 Host, ~15–45 min)*
1. **Restore Historical Tape (`c5d460ee`)**: Using `RESTIC_REPOSITORY` and `RESTIC_PASSWORD` from local `access_server_storage.txt` (zero chicken-and-egg), restore `~/substreams/tape_merged.jsonl.gz` onto the fresh Ubuntu 24.04 host (`8c/16GB`).
2. **Extract Complete Second-Regime Tape**: Run the patched `subsrtreams/tape_kit` (`build_watchset.py` + `make_chunks.py` + `substreams` v1.27.0 with rotated `SUBSTREAMS_API_KEY`) over a disjoint 6–7 hour mainnet window so **all 5 venues** — including Raydium CLMM/CPMM `AmmConfig`, Meteora DLMM `BinArray`s, and RPC-seeded Raydium V4 pools (`SYN-H13`) — are present on tape.

### Gate 1 — Second-Tape Exact Gate-Accept & Persistence Disambiguation *(Knowledge Gate — Mandatory)*
- **Reference**: [`docs/VIABILITY.md` §3.3 & §5 Gate 1](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/docs/VIABILITY.md#L117-L182).
- **Execution**: Run post-Phase-B `replay --exact --eval-every 1` across both the restored calibration tape and the fresh second-regime tape.
- **Measured Metrics**:
  1. **Cycle Persistence Half-Life ($\tau_{1/2}$)**: Streak length $S(K)$ of canonical `(pools, directions)` passing `check_exact`. Real contested windows decay in `1–2` slots (`400–800 ms`); streaks $> 5$ slots indicate unmodeled constraints (Hypothesis A).
  2. **Exact Gate-Accept Rate**: Fraction of evaluated post-warmup ticks yielding $\ge 1$ `PASSED` cycle under watermarked `AccountStore` (`exact_max_slot_lag = 2`), `tx_array_budget = 3`, and the 4-predicate Joint-Freshness Gate.
- **Pass / Fail Criterion**:
  - **PASS**: $\ge 5\%$ of evaluated ticks yield $\ge 1$ exact-gate-passing candidate with `trigger_age <= 2` slots and $\tau_{1/2} \le 2$ slots.
  - **FAIL**: Gate-accept $\approx 0\%$ or dominated by $>5$-slot standing phantoms $\implies$ **STOP capital/compute spend**; investigate upstream market selection or venue coverage before any further spend.

### Gate 2 — Concave Exact Sizing & Contest-Discounted Expectancy *(Knowledge Gate — Mandatory)*
- **Reference**: [`docs/VIABILITY.md` §5 Gate 2](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/docs/VIABILITY.md#L177-L182).
- **Execution**: Evaluate post-Phase-B `exact_pnl_sum` (with cross-block mutation deduplication `SYN-H12`, `tx_array_budget = 3` `SYN-F05`, and `raydium_cpmm` unmasked `SYN-H01`) under conservative landing/revert assumptions ($p_{\text{land}} \in [0.25, 0.70]$, $C_{\text{revert}} = \text{base\_fee} + \text{priority\_fee}$).
- **Pass / Fail Criterion**:
  - **PASS**: Median `PnL_exact(q*) > 0`, `array_overrun_rate == 0.0%`, runner-up walk (`B2`) contributes measurable incremental accepts, and contest-discounted $\mathbb{E}[\text{PnL}] > 0$ on the second-regime tape. *(Only AFTER Gate 2 passes may `calibration/optuna_arb.py --exact` be run to re-tune parameters on `exact_pnl_sum`.)*
  - **FAIL**: `PnL_exact(q*) <= 0` across feasible sizes $\implies$ **STOP** or pivot venue universe (e.g., evaluate long-tail venues via Gate T1 Pallas).

### Gate 3 — Surfpool Mainnet-Fork End-to-End Arbitrage Execution Proof *(Pre-Capital Gate — Mandatory)*
- **Reference**: [`docs/VIABILITY.md` §5 Gate 3](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/docs/VIABILITY.md#L182-L186).
- **Execution**: Launch Surfpool local fork (`127.0.0.1:8899`, verified non-mainnet `getGenesisHash`) backed by rotated `ERPC_EDGE_KEY`, compile `solana-arb` with `--release --features solana`, and execute real bot-compiled Kamino flashloan V0 arbitrage transactions across all 5 `dex_cpi` venues (explicitly including a **Y→X Meteora DLMM leg**, a **Raydium CPMM leg**, and an **ALT-compressed 3–4 leg cycle**).
- **Pass / Fail Criterion**:
  - **PASS**: $\ge 1$ bot-compiled multi-leg arbitrage V0 TX per venue family simulates `err: null`, lands on the fork within `<= 1232` bytes and `<= 64` account locks, and `confirmation.rs` (`maxSupportedTransactionVersion: 0`) records lamport-exact realized PnL into `RiskManager` and `/metrics` (`127.0.0.1:9091`).

### Parallel Gate T1 — Empirical OKX Pallas (`:8080`/`:9100`) vs `dex_cpi` Benchmark *(Conditional on H1)*
- Once H1 delivers `OKX_API_KEY` / `OKX_SECRET_KEY` / `OKX_PASSPHRASE`, execute the 4-step empirical protocol in [`docs/PALLAS_EXECUTION_MATRIX.md` §5](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/docs/PALLAS_EXECUTION_MATRIX.md) (on-chain `instructionLists[i].programId` liveness check, Tier-3 "Rayon X" `arb-quote-exact` hidden-fee audit, p99 latency / CU / 1232B V0 size check, and `maxIn` `"18446744073709551615"` fork simulation) to select `DEX_CPI_ONLY` vs `HYBRID_SPLIT`.

### Gate 5 — Continuous RPC & Geyser Credit Budget Trip-Wire *(Operational Prerequisite for Gate 4)*
- **Reference**: [`docs/VIABILITY.md` §5 Gate 5](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/docs/VIABILITY.md#L190-L195).
- **Execution**: Run a 24-hour `dry_run = true` soak on the fresh Frankfurt host (`config_frankfurt_rt.toml` or `config_mainnet_canary.toml` with `dry_run = true`) monitoring Prometheus per-method RPC counters (`127.0.0.1:9091/metrics`).
- **Pass / Fail Criterion**:
  - **PASS**: Sustained total RPC burn **`< 1,000,000 credits/day`** (hard alert at **`500,000 credits/day`**), zero orphan processes, zero credentialed URL strings in logs, and verified `SIGTERM` + `kill_switch_path` graceful shutdown.

### Gate 4 — Staged Mainnet Canary *(Capital Gate — Last Step Only)*
- **Reference**: [`docs/VIABILITY.md` §5 Gate 4](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/docs/VIABILITY.md#L186-L190).
- **Prerequisites**: Gates 1, 2, 3, and 5 **ALL GREEN**.
- **Execution**: Fund dedicated canary wallet (`0.5–1.0 SOL`, `budget_sol = 1.0`, `max_Losses` / drawdown circuit breakers armed, `simulate_before_send = true` on both BlockRazor primary and Jito fallback TXs).
- **Pass / Fail Criterion**:
  - **PASS**: $\ge 50$ live submitted TXs, measured on-chain landing rate $\ge 70\%$, zero blind V0 confirmations, and realized net PnL per TX tracking `PnL_exact(q*)` within modeled tip/fee tolerances.

---

## 5. Explicit Non-Goals & Anti-Regression Guardrails ("What NOT To Do")

1. **NEVER touch `104.238.181.77`** (live Hoolink production server on Vultr).
2. **NEVER copy CLI flags, TOML headers, Rust paths, or JSON schemas from `ANNEXE_MIGRATION_PALLAS.pdf` or `RUNBOOK_ARBITRAGE_BOT.pdf`** (`--config`, `--env-file`, `:8080/health`, `POST /quote`, `inputMint`, `JUP6Lkb...` mint, and `frankfurt.erpc.global` are all fatal errors).
3. **NEVER rent a 32-core EPYC server for 5M-block Optuna sweeps** before Gates 1 and 2 pass on `--exact` contest-discounted PnL.
4. **NEVER quote `+2,176.18 SOL` as expected live profit** — it was computed on un-resized linear MILP PnL (`SYN-H11`) with multi-counted resting pools (`SYN-H12`) on a single regime tape.
5. **NEVER relax `max_slippage_bps` or set `exact_max_slot_lag = 200000`** (`config_live_minimal.toml:70` hazard) to force candidate acceptance.
