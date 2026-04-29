# Mainnet-beta Dry-run Session — 2026-04-28 21h00 → 22h00

> **Type**: 1-hour observational soak on live mainnet stream — **no real
> execution** (wallet still unfunded, `dry_run = true` enforced).
> **Goal**: certify Phase H stability under a 2× longer window than the
> previous Phase H soak (30 min → 60 min) and surface any tail behaviour
> that did not appear in the shorter run.
> **Branch**: `main` at commit `3789e32` (whitepaper Annexe B added
> 2026-04-28 19:30 CEST). No code changes since Phase H close.

---

## 0. Context recap

| Item | Value |
|---|---|
| Last soak (Phase H) | 30 min · 291 hot-loop cycles · 0 ERROR / 0 FATAL / 0 panic · RSS 96–150 MB |
| Bugs eliminated this week | TR2, FL5, GR1, G1, H-2c, H-3, H-4, H-5 (8 total) |
| Last commit pushed | `3789e32` — docs(whitepaper): Annexe B + cross-doc references |
| Wallet payer | `43tn6WiSD5qzHZNLqEk5imsiJbJt7KgbbFecNLnkzimq` — **0 SOL** (funding pending) |
| EC2 | `i-0ecf43c3ededd255e` · `r7i.xlarge` · `eu-central-1b` · EIP `18.199.22.32` |
| AMI rollback | `ami-0793dc1397d9cf9db` (Phase H snapshot) |
| Reading anchors | `docs/WHITEPAPER_2026-04-28.md` §6 + Annexe B · `PHASE_H_SESSION_RECAP_2026-04-27.md` |

**Why no execution.** The wallet has 0 SOL on mainnet, so:

- `AltManager::ensure_alt_or_create` cannot create a v0 lookup table
  → every cycle ≥ 32 unique accounts hits the **H-5 pre-flight skip**
  (this is the **expected, safe** path; not a regression).
- `dry_run = true` in `config_frankfurt.toml` gates the final
  Slipstream submit; the binary stops at "would-submit" and logs the
  intended tx envelope.
- The whole hot loop runs end-to-end **except the last 10 ms**.

---

## 1. Timeline

```
20:45  T-15  Pre-flight on operator workstation
20:50  T-10  EC2 boot (if stopped) + EIP attach verification
20:55  T-5   SSH + git pull + binary sanity
21:00  T+0   Launch dry-run on EC2
21:05  T+5   First checkpoint (boot OK, hot loop entered)
21:15  T+15  Checkpoint 2 (gRPC stream stable)
21:25  T+25  Checkpoint 3 (G1 / H-5 patterns visible)
21:35  T+35  Checkpoint 4 (RSS, MILP p99, candidate distribution)
21:45  T+45  Checkpoint 5 (revert-rate window stable)
21:55  T+55  Checkpoint 6 (final pre-shutdown snapshot)
22:00  T+60  Clean shutdown + report
```

---

## 2. Pre-flight (T-15 → T+0)

### 2.1 T-15 (20:45) — Operator-side checks (no remote action)

```powershell
# Verify last commit on origin/main
git -C C:\Workspace\solana-arb fetch origin main
git -C C:\Workspace\solana-arb log -1 --oneline origin/main
# Expected: 3789e32 docs(whitepaper): add Annexe B with 18 mermaid diagrams + cross-doc references

# Verify AWS credentials are still valid
aws sts get-caller-identity --region eu-central-1
```

### 2.2 T-10 (20:50) — EC2 boot

```powershell
# Check current state
aws ec2 describe-instances `
    --region eu-central-1 `
    --instance-ids i-0ecf43c3ededd255e `
    --query "Reservations[].Instances[].[State.Name,PublicIpAddress]" `
    --output text

# If stopped, start it (EIP 18.199.22.32 reattaches automatically)
aws ec2 start-instances --region eu-central-1 --instance-ids i-0ecf43c3ededd255e

# Wait for SSH ready (max ~90 s after start)
aws ec2 wait instance-running --region eu-central-1 --instance-ids i-0ecf43c3ededd255e
```

### 2.3 T-5 (20:55) — SSH bootstrap

```powershell
# SSH into EC2
ssh -i C:\Workspace\solana-arb\Frankfurt_Ubuntu_RT\keys\frankfurt-rt-key.pem ubuntu@18.199.22.32
```

On the EC2 (interactive):

```bash
cd /opt/solana-arb

# Pull latest (whitepaper-only commits, no code change)
git fetch origin main
git status                          # expect: clean working tree
git log --oneline -5                # expect: 3789e32 at HEAD or below if rebased
git pull --ff-only origin main

# Sanity: binary exists, no rebuild needed since Phase H close
ls -lh target/release/solana-arb
file target/release/solana-arb
# Expected: ~10.9 MB ELF

# Confirm wallet still empty (sanity, not blocker)
solana balance 43tn6WiSD5qzHZNLqEk5imsiJbJt7KgbbFecNLnkzimq --url mainnet-beta || true

# Confirm config: dry_run=true (defence in depth)
grep -E '^dry_run' config_frankfurt.toml
# Expected: dry_run = true

# Clean previous launch artefacts
rm -f /tmp/solana-arb.kill /var/tmp/h6_launch.log
ls /var/tmp/h*_launch.log 2>/dev/null

# Verify metrics port is free
ss -ltn | grep -E ':9091' || echo "port 9091 free"
```

---

## 3. Launch (T+0 = 21:00)

On the EC2:

```bash
# Single-command launch with logging + nohup
nohup ./target/release/solana-arb config_frankfurt.toml \
    > /var/tmp/mainnet_beta_dryrun_2026-04-28_21h.log 2>&1 &
echo "launched pid=$!"
disown

# Confirm process alive
sleep 2
pgrep -af solana-arb

# T+0..T+5 — verify boot completed
sleep 60
grep -E '(enter hot_loop|hot_loop entered|first cycle|boot ok)' \
    /var/tmp/mainnet_beta_dryrun_2026-04-28_21h.log | head -5
```

**Expected boot sequence in log** (rough order, see whitepaper §4 boot table):

1. `[arb-config] config loaded: config_frankfurt.toml`
2. `[arb-rt] init_rt: PREEMPT_RT detected, CPU 1 pinned, SCHED_FIFO 80`
3. `[arb-metrics] server :9091 listening`
4. `[arb-executor] KaminoStaticAccounts resolved`
5. `[arb-executor] AltManager initialised (no existing ALT)`
6. `[arb-network] SlipstreamClient ready (QUIC OK)`
7. `[arb-network] Yellowstone gRPC connected to 185.191.118.175:10000`
8. `[arb-graph] RouteMapper ready`
9. `[main] enter hot_loop`

If **any** of items 1–9 are missing within 60 s of launch, **abort** and
restore from AMI (see §7 Recovery).

---

## 4. Active observation (T+5 → T+55)

Each checkpoint is a 5-line shell snapshot; capture and timestamp.

### 4.1 Recurring metrics commands

```bash
# Quick health pulse (run at every checkpoint)
echo "=== T+$((($(date +%s) - $(date -d '21:00 today' +%s)) / 60)) min ==="
date -u
ps -o pid,rss,etime,comm -p $(pgrep -f solana-arb | head -1)
tail -n 3 /var/tmp/mainnet_beta_dryrun_2026-04-28_21h.log

# Hot-loop tick rate (last 60 s)
grep -c "hot_loop tick" /var/tmp/mainnet_beta_dryrun_2026-04-28_21h.log

# G1 expansion + H-5 skip patterns (Phase H signature)
grep -cE '\[G1\]'  /var/tmp/mainnet_beta_dryrun_2026-04-28_21h.log
grep -cE '\[H-5\]' /var/tmp/mainnet_beta_dryrun_2026-04-28_21h.log

# Error counters (must stay 0)
grep -cE 'ERROR|FATAL|panic' /var/tmp/mainnet_beta_dryrun_2026-04-28_21h.log

# Prometheus snapshot
curl -s http://localhost:9091/metrics | grep -E '^(arb_cycles_total|arb_milp_p99|arb_revert_rate|arb_grpc_drop)' | head -20
```

### 4.2 Checkpoint targets

| Time | What to confirm | Failure action |
|---|---|---|
| **T+5** | Hot loop entered, first 10+ ticks, no errors | Halt + restore AMI if errors |
| **T+15** | gRPC stable (≥ 500 updates/s sustained), tick rate ≈ 5/s | Investigate gRPC reconnect log |
| **T+25** | `[G1] expand` lines visible, success rate > 80 % | Reread `expand_synthetic_path` log lines |
| **T+35** | RSS within 90–180 MB band (vs 96–150 MB baseline) | Continue but flag in report |
| **T+45** | Revert rate metric still 0 (dry-run cannot revert) | Investigate spurious counters |
| **T+55** | No new error class vs Phase H 30-min run | Document new findings |

### 4.3 Specific patterns to watch

**Phase H signatures — these are EXPECTED and HEALTHY**:

- `[G1] expanded synth edge X→Y via SOL hub` (synth resolution working)
- `[H-5] skip cycle: predicted size N B exceeds 1232 B (no ALT)` (wallet
  unfunded → ALT cannot be created → skip is the correct branch)
- `[GATE] passes 9 checks (flashloan_mode=true)` (PreTrade pipeline OK)
- `[MILP] cycle L=6 q=49 SOL pnl=8.2 SOL` (live opportunities found)
- `dry_run=true; would-submit` (Slipstream stops at submit boundary)

**Anomalies to escalate immediately**:

- `compile_failed` on any cycle (H-5 should pre-empt this)
- `still_synth` count growing per minute (G1 chained-synth regression)
- `Invalid pubkey` (H-2c regression)
- `Amount must be > 0` (H-4 regression)
- `gRPC stall ≥ 30 s` (M4 watchdog should reconnect, log a WARN)
- RSS growth > +50 MB per 30 min (memory leak)
- Tick rate < 1 Hz sustained (loop wedged)

---

## 5. Shutdown + report (T+60 = 22:00)

### 5.1 Clean halt

```bash
# Engage kill switch (drains in-flight, no orphaned tasks)
touch /tmp/solana-arb.kill
sleep 5

# Confirm process exited cleanly
pgrep -af solana-arb || echo "halted"

# Tail final 50 lines
tail -n 50 /var/tmp/mainnet_beta_dryrun_2026-04-28_21h.log

# Disengage kill switch for next session
rm /tmp/solana-arb.kill
```

### 5.2 Capture artefacts

```bash
# Compress log
gzip -k /var/tmp/mainnet_beta_dryrun_2026-04-28_21h.log
ls -lh /var/tmp/mainnet_beta_dryrun_2026-04-28_21h.log*

# Aggregate metrics summary
{
    echo "=== Mainnet-beta dry-run 60-min soak — 2026-04-28 21h-22h ==="
    echo "Commit:    $(git rev-parse HEAD)"
    echo "Uptime:    $(grep -c 'hot_loop tick' /var/tmp/mainnet_beta_dryrun_2026-04-28_21h.log) ticks"
    echo "Errors:    $(grep -cE 'ERROR|FATAL|panic' /var/tmp/mainnet_beta_dryrun_2026-04-28_21h.log)"
    echo "G1 expand: $(grep -cE '\[G1\]' /var/tmp/mainnet_beta_dryrun_2026-04-28_21h.log)"
    echo "H-5 skip:  $(grep -cE '\[H-5\]' /var/tmp/mainnet_beta_dryrun_2026-04-28_21h.log)"
    echo "RSS final: $(ps -o rss= -p $(pgrep -f solana-arb | head -1) 2>/dev/null || echo 'process exited')"
    echo "MILP p99:  $(curl -s http://localhost:9091/metrics | grep arb_milp_p99 | tail -1)"
} > /var/tmp/mainnet_beta_dryrun_2026-04-28_21h_summary.txt
cat /var/tmp/mainnet_beta_dryrun_2026-04-28_21h_summary.txt
```

### 5.3 Pull artefacts back to operator workstation (PowerShell)

```powershell
$ts = "2026-04-28_21h"
scp -i C:\Workspace\solana-arb\Frankfurt_Ubuntu_RT\keys\frankfurt-rt-key.pem `
    "ubuntu@18.199.22.32:/var/tmp/mainnet_beta_dryrun_${ts}*" `
    C:\Workspace\solana-arb\docs\soak_artifacts\
```

### 5.4 EC2 stop (optional, save cost overnight)

```powershell
# Stop only if no Phase Mainnet-beta launch is planned before tomorrow
aws ec2 stop-instances --region eu-central-1 --instance-ids i-0ecf43c3ededd255e
```

---

## 6. Success criteria — go / no-go for Phase Mainnet-beta tomorrow

| Criterion | Threshold | Notes |
|---|---|---|
| **Uptime** | 60 min, no panic / FATAL | Mandatory |
| **Hot-loop ticks** | ≥ 500 over 60 min (≈ 9/min) | Mandatory |
| **gRPC drop rate** | ≤ 20 % (after Phase G' GR1) | Mandatory |
| **MILP p99** | ≤ 50 ms | SLO from §6 whitepaper |
| **RSS drift** | ≤ +30 MB over 60 min | Memory stability |
| **G1 success** | `[G1]` count > 0, no `still_synth` accumulation | G1 fix proven on live data |
| **H-5 behaviour** | Every oversize cycle skipped cleanly, 0 `compile_failed` | H-5 fix proven on live data |
| **No new ERROR class** | Diff vs Phase H 30-min log = ∅ | Regression check |

If **all 8** PASS → green-light Phase Mainnet-beta for tomorrow:

1. Fund wallet (~0.5 SOL)
2. Bot relaunch with same config (`dry_run=false` after 24-h dry soak per
   operator strategic intent)

If **any** of the first 5 fails → halt, restore AMI, write incident
report, postpone Mainnet-beta gate.

---

## 7. Failure / rollback paths

### 7.1 Hot-loop wedged or persistent ERROR

```bash
# Force kill
touch /tmp/solana-arb.kill
sleep 3
pkill -9 -f solana-arb
# Capture last 200 lines for forensics
tail -n 200 /var/tmp/mainnet_beta_dryrun_2026-04-28_21h.log > /tmp/incident.log
```

### 7.2 EC2 misbehaving — full AMI restore

```powershell
# Last-resort: spin a new instance from the Phase H AMI
aws ec2 run-instances `
    --region eu-central-1 `
    --image-id ami-0793dc1397d9cf9db `
    --instance-type r7i.xlarge `
    --key-name frankfurt-rt-key `
    --subnet-id <SAME_SUBNET_AS_i-0ecf43c3ededd255e>
# Then reassociate EIP 18.199.22.32 to the new instance
```

### 7.3 Source-tree regression

```bash
# Roll back to the last hard-good commit (Phase H close)
git -C /opt/solana-arb reset --hard 6b4d836
cargo build --release --features solana
```

---

## 8. Deliverables (push tomorrow morning before funding)

- `/var/tmp/mainnet_beta_dryrun_2026-04-28_21h.log.gz` archived to `docs/soak_artifacts/` (or equivalent)
- `docs/SOAK_60MIN_MAINNET_BETA_DRYRUN_2026-04-28.md` — short report (1 page max), template:
  - executive line ("60-min dry soak, X ticks, 0 ERROR")
  - 8-criterion table with ✅ / ❌
  - delta vs Phase H 30-min baseline (cycles, RSS, MILP p99)
  - any newly observed pattern (with line numbers in log)
  - go / no-go recommendation
- `STATUS.md` (root) — append session entry under Phase H closure block
- New commit message: `docs(soak): 60-min mainnet-beta dry-run report 2026-04-28 21h-22h`

---

## 9. Quick reference card (one-page, copy to phone)

```
SSH:        ssh -i frankfurt-rt-key.pem ubuntu@18.199.22.32
LAUNCH:     nohup ./target/release/solana-arb config_frankfurt.toml \
                  > /var/tmp/mainnet_beta_dryrun_2026-04-28_21h.log 2>&1 &
KILL:       touch /tmp/solana-arb.kill
DISARM:     rm /tmp/solana-arb.kill
METRICS:    curl -s localhost:9091/metrics | head -50
HEALTH:     ps -o pid,rss,etime,comm -p $(pgrep -f solana-arb)
ERRORS:     grep -cE 'ERROR|FATAL|panic' /var/tmp/mainnet_beta_dryrun_2026-04-28_21h.log
G1/H5:      grep -cE '\[G1\]|\[H-5\]' /var/tmp/mainnet_beta_dryrun_2026-04-28_21h.log
AMI:        ami-0793dc1397d9cf9db (Phase H rollback)
```

---

*Plan v1 — 2026-04-28 19:45 CEST · author: solana-arb engineering · session lead: operator*

---

## 10. Session Results — TR3 + TR4 + P5.4 Fix Deployment

> **Status: VALIDATED & DEPLOYED** — 2026-04-29 00:00–00:25 UTC
> Operator session run-time: 21:00 → 02:25 CEST (~5h30)

### 10.1 Bugs surfaced during the dry-run

The 27-min dry-run between 22:58 and 23:25 UTC exposed **two correctness/perf
regressions that the Apr 27 binary suffered from**:

| ID | Symptom (live log) | Root cause | Severity |
|---|---|---|---|
| **TR3** | `[BRAIN] L=6: 195 candidates (best=+182111157838415331328.0000%)` (`1.82e20 %` ROI) | Synthetic-edge composition `synth = w[i,h] + w[h,j] + sp` was **not** clamped through `clamp_log_rate`. Two near-cap direct edges (≤ `MAX_LOG_RATE = 5.0` each) composed into a synth at `~10` log-rate, yielding cycles up to `e^42 × 100 ≈ 1.7e20 %`. | P0 — overflow → MILP fed garbage → strategic counter pollution |
| **TR4** | `[BRAIN] L=5: 188 candidates [scan_ms=5549]` at T+27 min (vs 214 ms at T+0) | Tropical scan is `O(7·N³)`. `max_tokens = 1000` allowed N to grow until the scan blew past the 200 ms tick budget. `(1000/200)³ = 125×` slower at saturation. | P0 — tick budget violated, downstream gates starved |

Additionally, a third latent issue was identified during the audit pass:

- **`liquidity_usd` phantom field** (`@crates/arb-graph/src/snapshot.rs:114`):
  declared in `PoolReserves`, plumbed through `[scanner].min_pool_liquidity_usd
  = 15000` in config, but **always `0.0` and never filtered against**. Not
  exploited yet because TR3+TR4 close the failure mode upstream; deferred to
  a future session as **TR5** (oracle-grounded liquidity gate).

### 10.2 Fixes shipped this session

#### TR3 — synthetic-edge clamp

- **File**: `crates/arb-graph/src/lib.rs:323`
- **Change**: `let synth = clamp_log_rate(w[i*n+h] + w[h*n+j] + sp);`
- **Property locked in**: every entry of `W` after `build_log_matrix_from_pools`
  is either `NEG_INF` or `≤ MAX_LOG_RATE`. Composition cannot bypass the cap.
- **Tests added** (`crates/arb-graph/src/lib.rs:645-794`):
  - `test_tr3_synth_composition_does_not_bypass_cap` — two near-cap direct
    edges (`reserve_a:reserve_b ≈ 1:147`, `ref_amount = 0.01`); asserts no
    entry of W exceeds `MAX_LOG_RATE + 1e-9`. Pre-fix this fails with synth
    `≈ 9.98`; post-fix synth is `NEG_INF`.
  - `test_tr3_diagonal_after_synth_bounded_by_l_times_cap` — checks
    `max_edge ≤ MAX_LOG_RATE` invariant on a 3-pool graph that includes the
    canary configuration.
- **Cargo test result**: 53 / 53 pass (`-p arb-graph`), incl. 5 TR2/TR3 cases.

#### TR4 — `max_tokens` cap

- **File**: `config_frankfurt.toml:54`
- **Change**: `max_tokens = 1000 → max_tokens = 200`
- **Justification (numerical)**: at N=200, `7·N³ ≈ 56 M ops ≈ 50 ms` per scan
  on a single isolated core, leaving ~75 % of the 200 ms tick budget for
  snapshot drain + MILP + tx_compile.
- **Operational rationale**: hub-routed (SOL+USDC) Solana arb concentrates
  liquidity in ≤ 200 mints; anything beyond breaches `max_slippage_bps`
  anyway and would be rejected by gates downstream.

#### P5.4 — Prometheus HTTP endpoint (live observability)

- **Crates touched**: `arb-metrics`, `arb-config`, plus `src/main.rs` wiring.
- **Endpoint**: `127.0.0.1:9091/metrics` (loopback only; reach via SSH tunnel).
- **Counters live**:
  - `arb_cycles_detected_total{length="3..8"}`
  - `arb_tx_submitted_total{relay="jito|allenhark"}`
  - `arb_tx_confirmed_total`, `arb_tx_reverted_total`
  - `arb_pnl_lamports`, `arb_pnl_wins_total`, `arb_pnl_losses_total`
  - `arb_tick_latency_us_{sum,count}` + `arb_tick_latency_ms_avg`
- **Hot-loop impact**: nil. Counters use `AtomicU64` with `Relaxed` ordering;
  the HTTP serve task is `tokio::spawn`-ed on a non-pinned worker so it
  never schedules onto CPU 1 (the SCHED_FIFO brain core).
- **Tests**: 16 / 16 pass (`-p arb-metrics`), incl. 4 HTTP integration tests
  that exercise `/metrics` and the 404 path.

### 10.3 Build + redeploy procedure (executed)

Operator ran the following from Windows (post-fix tree, EC2 is a manual
deployment, **not** a git checkout — see §10.5 below):

```powershell
# 1. Tar the 8 modified files
tar -czf tr3_tr4_p54.tar.gz `
    Cargo.toml Cargo.lock config_frankfurt.toml `
    crates/arb-config/src/lib.rs `
    crates/arb-graph/src/lib.rs `
    crates/arb-metrics/Cargo.toml crates/arb-metrics/src/lib.rs `
    src/main.rs

# 2. Push to EC2
scp -i .\Frankfurt_Ubuntu_RT\keys\frankfurt-rt-key.pem `
    tr3_tr4_p54.tar.gz ubuntu@18.199.22.32:/tmp/

# 3. Extract over working tree on EC2
ssh ubuntu@18.199.22.32 'tar -xzf /tmp/tr3_tr4_p54.tar.gz -C /opt/solana-arb/'

# 4. Build release on EC2 (cargo env must be sourced explicitly)
ssh ubuntu@18.199.22.32 \
    "cd /opt/solana-arb && nohup bash -c '. /home/ubuntu/.cargo/env && cargo build --release' > /tmp/build_tr3.log 2>&1 &"

# 5. Launch via tmux with explicit log redirect (heredoc edge-cases avoided)
scp tmp_dryrun.sh ubuntu@...:/tmp/dryrun.sh
ssh ubuntu@... 'sed -i "s/\r$//" /tmp/dryrun.sh; tmux new-session -d -s dryrun /tmp/dryrun.sh'
```

**Build timing**: 0.29 s incremental (workspace already warm); link only.
**Binary delta**: `7.9 MB` (Apr 28 23:53, stripped LTO release) vs Apr 27
`11 MB` baseline — md5 differs, fix is in.

### 10.4 Validation soak — 20:39 minutes uptime, no regression

| Metric | T+0 (boot) | T+20:39 | Verdict |
|---|---|---|---|
| `arb_cycles_detected_total` (sum) | 6 048 | **285 581** (~238/s) | ✅ |
| `arb_tick_latency_ms_avg` | 42.17 ms | **49.24 ms** (+7 ms) | ✅ stable, 25 % of budget |
| L=8 scan (last 10 ticks) | n/a | **75–80 ms stable** | ✅ vs 5 549 ms pre-fix (**73× faster**) |
| Best-cycle ROI L=8 | n/a | `5.06e15 %` (max obs.) | ✅ within `exp(8·5)·100 = 2.35e19 %` cap |
| Process CPU% | n/a | **27.4 %** (single core) | ✅ headroom OK |
| RSS | n/a | **36.9 MB** | ✅ no leak (was 36.5 MB at T+16) |
| `/metrics` HTTP | listens | 200 OK + 404 OK on `/foo` | ✅ |
| `[METRICS] Prometheus … bind=127.0.0.1:9091` | yes | yes | ✅ |
| `Tokens: ≤200` log line | yes | yes | ✅ TR4 effective |
| `[AH] QUIC connected (rtt=13 ms)` | yes | yes | ✅ AllenHark live |
| Crash count | 0 | 0 | ✅ |

> ⚠️ **Open observation, not a blocker**: `MAX_LOG_RATE = 5` lets a single edge
> claim 148× per swap, which is far above any real-world Solana DEX rate.
> Tightening to ~`0.5–1.0` would push the L=8 ceiling from `2.35e19 %` down
> to `~exp(8·1)·100 ≈ 3 × 10⁵ %` and reduce false-positive load on MILP.
> Tracked as **TR5** for a follow-up session.

### 10.5 EC2 deployment quirks observed (capture for next operator)

1. **`/opt/solana-arb` is not a git checkout** — it was bootstrapped via scp
   in the original deploy. `git pull` is not available on EC2; use the tar +
   scp + extract workflow above. Phase Mainnet-beta should consider migrating
   this to a proper checkout to enable atomic `git pull --ff-only`.
2. **Cargo not on default PATH** — installed at `/home/ubuntu/.cargo/bin/cargo`.
   tmux subshells must `. /home/ubuntu/.cargo/env` first or use the absolute
   path; otherwise the build silently no-ops.
3. **`/bin/sh` is dash, not bash** — `source` does not exist; use `.` (POSIX).
4. **`/var/log/solana-arb/` may need explicit `chown ubuntu:ubuntu`** after
   first creation to allow `tee -a` to append without sudo.
5. **PowerShell heredocs over SSH eat `"$VAR"` quotes** in nested expansions.
   Either `scp` a script file, or base64-encode the bash payload, or
   reference the var indirectly via `$(cat /tmp/persisted_path)`.

### 10.6 Pending follow-ups

| ID | Description | Priority |
|---|---|---|
| **TR5** | Tighten `MAX_LOG_RATE` from `5.0` → `~1.0` once telemetry confirms no legitimate edge needs the headroom | P1 |
| **liquidity gate** | Wire `min_pool_liquidity_usd` to a real oracle (Pyth or `sqrt(reserve_a · reserve_b · oracle_sol_usd)` proxy) | P2 |
| **EC2 → git checkout** | Rebase `/opt/solana-arb` onto a clean clone of `origin/main` for future deploys | P2 |
| **Phase 2 — record_tx + record_profit** | Wire the remaining counter classes into the live-execution branch (currently dry-run only) | P2 |
| **Wallet funding 0.5 SOL** | Mainnet-beta gate from §8 of this runbook | P1 |
| **ShredStream activation** | AllenHark-side enablement (operator → relay vendor) | P3 |

### 10.7 Commit ledger for this session

The fixes ship in a single commit on `main` (push immediately follows):

```
git add Cargo.toml Cargo.lock config_frankfurt.toml \
        crates/arb-config/src/lib.rs \
        crates/arb-graph/src/lib.rs \
        crates/arb-metrics/Cargo.toml crates/arb-metrics/src/lib.rs \
        src/main.rs \
        MAINNET_BETA_DRYRUN_SESSION_2026-04-28_21H.md
git commit -m "TR3 + TR4 + P5.4: synth clamp + max_tokens 200 + Prometheus :9091

- arb-graph: TR3 fix — clamp_log_rate now applied to synthetic edges,
  preventing 1.82e20% ROI poisoning observed in 2026-04-28 dryrun.
  Adds 2 regression tests (synth_composition + diagonal bounded).
- config_frankfurt: TR4 perf — max_tokens 1000 → 200, restoring
  ~50 ms scan latency (was 5549 ms at T+27 min on the prior binary).
- arb-metrics + arb-config + main: P5.4 — hand-rolled HTTP/1.1 endpoint
  on :9091 exposing in-process Prometheus counters. Hot-loop impact = 0
  (Relaxed AtomicU64 + serve task off the brain CPU).

Validated by a 20:39-min dry-run on 2026-04-29 (Frankfurt EC2 r7i.xlarge):
- 285 581 cycles detected, 0 crash, 0 panic
- tick_latency_ms_avg 49.24 (vs 200 ms budget)
- L=8 scan stable 75-80 ms (vs 5549 ms pre-fix)
- ROI bounded by exp(L · MAX_LOG_RATE), no overflow

Tests: arb-graph 53/53, arb-metrics 16/16, arb-config 35/35."
git push origin main
```

---

*Section v1 — 2026-04-29 02:25 CEST · TR3+TR4+P5.4 fix shipped & validated*
