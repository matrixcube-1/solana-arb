# RUNBOOK — `solana-arb` Institutional Operations Guide (`2026-12-03`)

> **State (`2026-12-03`, `main @ ed333e0`):** **`GO PRODUCTION VALIDÉ`** (Code, Formulas, V0/ALT Wire & eRPC 1M-Credit Guard) · **`GO CANARY SÉQUENCÉ`** (`dry_run = true`, `0` active hosts).
> This runbook governs safe host bootstrap, credential hygiene, eRPC `1,000,000`-credit protection, zero-friction Test A/B/C qualification, and mandatory process shutdown verification.
>
> **Companion Docs:** [`README.md`](README.md) · [`docs/QUANT_AUDIT_AND_ALT_SPEC_2026-12-03.md`](docs/QUANT_AUDIT_AND_ALT_SPEC_2026-12-03.md) · [`docs/REAL_WORLD_TEST_PLAYBOOK.md`](docs/REAL_WORLD_TEST_PLAYBOOK.md) · [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) · [`STATUS.md`](STATUS.md) · [`docs/INDEX.md`](docs/INDEX.md).

---

## 1. Authoritative Code & Security Posture (`main @ ed333e0`)

| Component | Certified State | Guardrail / Invariant |
|---|---|---|
| **Git HEAD** | `main @ ed333e0` (GitHub authoritative) | `824 / 0 / 1` (`--features solana`), `795 / 0 / 1` (default), `12 / 12` [`quant_math_alt_audit`](tests/quant_math_alt_audit.rs), `0` `rustc` warnings |
| **Colocation Target** | Fresh Ubuntu 24.04 x86_64 Frankfurt host (`{COLOC_HOST}`) | **NON-NEGOTIABLE**: Prior sandbox servers are destroyed; **NEVER** connect to any unapproved / external production host |
| **Execution Posture** | Direct 5-Venue CPI + Kamino `0.1 bp` V0/ALT + BlockRazor/Jito | `11 / 11` `config*.toml` enforce `dry_run = true` & `simulate_before_send = true` (`0` real TX without explicit edit) |
| **RPC Budget Cap** | eRPC `[CREDIT-GUARD]` + method-weighted `[RPC-METER]` | Hard daily ceiling `1,000,000` credits (`< 270k/d` normal target), `0` idle `dry_run` burn, `poll_slot_leaders = false` |
| **RT Thread Topology** | `arb-rt` (`mlockall` + `SCHED_FIFO` pre-Tokio on Linux) | `config_mainnet_canary.toml` `[1, 0, 0]`; `config_shadow_frankfurt.toml` `[rt].enabled = false` (any vCPU count) |

---

## 2. Secrets Inventory (Names Only — Never Values, Never Commit)

All secrets live exclusively in `/home/ubuntu/.secrets/secrets.env` (`chmod 600`, outside git and cloud sync folders). Repository configs only hold `{ENV_VAR}` placeholders expanded fail-closed at startup via `AppConfig::load_and_expand`.

| Variable | Consumed by | Endpoint / Usage |
|---|---|---|
| `ERPC_API_KEY` | Yellowstone Geyser gRPC (market push frames) | `grpc-far-point.erpc.global` / regional Frankfurt |
| `ERPC_EDGE_KEY` | Edge JSON-RPC (`simulateTransaction`, decimals, V0 confirm) | `edge.erpc.global?api-key={ERPC_EDGE_KEY}` |
| `BLOCKRAZOR_API_KEY` | Primary MEV bundle / anti-sandwich submission (`3 TPS` floor) | `frankfurt.solana.blockrazor.io` |
| `SUBSTREAMS_API_KEY` | Historical tape extraction (`tools`/`subsrtreams/tape_kit/`) | `accounts.mainnet.sol.streamingfast.io:443` |
| `SOLANA_KEYPAIR` | Wallet signer **path** (outside repo, `chmod 600`) | Loaded once at boot (`0` `Keypair::new()` in orchestrator) |
| `RESTIC_REPOSITORY` / `RESTIC_PASSWORD` | Off-site eRPC restic backup (`restic.env` `chmod 600`) | Encrypted off-site snapshot vault |

---

## 3. Mandatory Kill & Verify Procedure — Run FIRST on Connect, LAST Before Leaving

> [!CAUTION]
> An orphaned process can drain eRPC Edge credits overnight. `pkill` alone is **not** sufficient — the `grep` verification count **must** equal `0`.

```bash
# Clean cooperative shutdown first if running
touch /home/ubuntu/solana-arb/kill.txt
sleep 3

# Terminate any leftover engine, shim, replay, surfpool, or optuna worker
pkill -f 'target/release/solana-arb' || true
pkill -f fork_shim || true
pkill -f 'bin/replay' || true
systemctl stop surfpool-fork 2>/dev/null || pkill -f surfpool || true
pkill -f 'optuna|replay_driver|chain_' || true

# MANDATORY VERIFY — count MUST be 0:
ps aux | grep -E 'solana-arb|surfpool|optuna|fork_shim|replay' | grep -v grep | wc -l
```

Remove stale `kill.txt` only after confirming count `== 0` and immediately before an intentional launch.

---

## 4. eRPC `1,000,000`-Credit Protection (`[CREDIT-GUARD]` & `[RPC-METER]`)

1. **`[CREDIT-GUARD]` Hard Self-Limiting Breaker** (`62f5526`): Monitors hourly and daily weighted credit burn across `Edge` RPC methods and trips safely before hitting account quota limits (avoiding unexpected HTTP `401`).
2. **`[RPC-METER]` Method-Weighted Telemetry**: Accurately weights `getMultipleAccounts` (`420` credits/call), coalesces cold-start `decimals` queries under `processed` commitment, enforces exponential backoff on scoped `exact_fetch`, and keeps `poll_slot_leaders = false` by default.
3. **`decimals_store.tsv` Seed**: `tools/run_engine.sh` copies committed `decimals_store.seed.tsv` (`250` mints) to `decimals_store.tsv` if absent, avoiding cold-start Edge `getMultipleAccounts` storms. Back up `decimals_store.tsv` and `risk_state*.json` before wiping working directories.
4. **Zero Idle `dry_run` Burn**: Idle hot-loop cycles emit zero periodic `getLatestBlockhash` or redundant boot balance queries.

---

## 5. Turnkey Linux Colocation Qualification Checklist (`Test A -> B -> C -> Canary`)

Run sequentially using [`tools/preflight_linux_coloc.sh`](tools/preflight_linux_coloc.sh) and [`docs/REAL_WORLD_TEST_PLAYBOOK.md`](docs/REAL_WORLD_TEST_PLAYBOOK.md):

1. **Preflight (`0` spend, validates `arb-rt` on native Linux)**:
   ```bash
   source /home/ubuntu/.secrets/secrets.env   # never echo variables
   cd /home/ubuntu/solana-arb && git pull --ff-only
   ./tools/preflight_linux_coloc.sh
   cargo build --release --features solana   # REQUIRED: without --features solana, compile_and_sign is a stub
   ```
2. **Test A — Offline Market Truth (`0 SOL`)**: Run `./subsrtreams/tape_kit/run_10k_realworld_test.sh 463000000 10000 1` (`5` `.spkg` + `47` `amm_configs.json` preloaded) to verify empirical `lambda_true_est` and `slot_persistence_histogram`.
3. **Test B — Surfpool Mainnet-Fork Execution (`0 SOL`)**: Verify `poc_cpmm_swap` revert proof (`SlippageExceeded`), `poc_fork` Kamino `0.1 bp` flash cycle + `min_return_last_leg` protection, and deterministic V0/ALT wire packing.
4. **Test C — Shadow Live Colocation (`dry_run = true`, `0` SOL)**:
   ```bash
   ./tools/run_engine.sh config_shadow_frankfurt.toml
   ```
   Observe `[ALT]` deterministic in-memory V0 sizing (`K_static <= 25`, `bytes <= 1232`), `[RPC-METER]` + `[CREDIT-GUARD]`, `arb_tx_submitted_total == 0`, and clean `touch kill.txt` shutdown.
5. **Canary (`0.50 SOL` Wallet / `2.00 SOL` Flash) $\to$ Prod (`2.00 SOL` / `28.48 SOL` Flash)**: Governed strictly by the `7` quantitative promotion gates in [`README.md` §9](README.md#9-sequenced-canary-rollout-governance-canary---prod).

---

## 6. Structured Hot-Loop Monitoring & Diagnostic Tags

```bash
curl -s http://127.0.0.1:9091/metrics | grep -E "arb_cycles_detected|arb_tick_latency|arb_tx_submitted"
tail -F logs/soak_*.log | grep -E "\[(VAULT|BRAIN|SIZE|ANCHOR|GATE|TIP|ALT|DRY-SIM|DRY|CREDIT-GUARD|RPC-METER|UNWRAP|WATCHDOG|RISK|SHUTDOWN)\]"
```

| Tag | Plane / Stage | Expected Healthy Behavior |
|---|---|---|
| `[VAULT]` / `[DECIMALS]` | Ingestion & Store | Geyser updates flowing (`grpc_msgs > 0`), `unresolved` decimals converging to `0` |
| `[BRAIN]` / `[SIZE]` | Tropical + MILP + `q*` | Unbiased $\alpha_o = \beta + (1-s)(\alpha-\beta)$, `q_raw` integer concave optimum |
| `[ANCHOR]` / `[GATE]` | Fail-Closed Guards | Non-WSOL endpoints blocked; `[REVERT-GATE]` & `|Δslot| <= 2` active |
| `[ALT]` | V0 + ALT Compiler | Exact wire (`104 B`/`138 B`/`-31 B`), `locks <= 64`, static tip/`sysvar::instructions` pin, `dry_run` in-memory ALT bytes logged |
| `[CREDIT-GUARD]` / `[RPC-METER]` | eRPC Quota Protection | Weighted credits safely below `1,000,000/day` (`< 270k` normal) |
| `[UNWRAP]` / `[RISK]` | Dual-Ledger Settlement | `ATA`-rent-neutral `i128` deltas; automatic SPL `CloseAccount` (`tag 9`) if native gas drops `< 0.05 SOL` |

---

## 7. Off-Site Restic Recovery (Encrypted Snapshot Discipline)

```bash
# Restore restic credentials ONLY from operator-protected offline copy or encrypted restic.env.gpg (never plaintext in git)
source /home/ubuntu/.secrets/restic.env
~/bin/restic snapshots
~/bin/restic backup /home/ubuntu/substreams /home/ubuntu/optuna \
  /home/ubuntu/logs /home/ubuntu/.secrets /home/ubuntu/solana-arb \
  --exclude=target
~/bin/restic check
```

Keep off-site storage pruned cleanly via `restic forget --keep-last 5 --prune`. Never commit plaintext `restic.env`, `secrets.env`, or keypairs into git.
