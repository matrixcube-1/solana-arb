# 2026-11-06 — Incident Report: Surfpool PoC Session & Campaign Pause

> **Status: PROJECT PAUSED.** This file is the canonical failure ledger
> for the 2026-11-06 Surfpool mainnet-fork PoC session on host
> `82.24.88.202` and the wider campaign around it. Its purpose is to let
> the team resume without re-discovering any of these issues.
> Companion doc: [`SURFPOOL_POC.md`](SURFPOOL_POC.md) records what the PoC
> *proved*; this document records everything that *broke, misled, or
> remains open*. Every item below is real and was verified during the
> session — none are hypothesized.

## 1. Context

The session aimed to prove the full pipeline — real eRPC Geyser ingestion
→ detection → fail-closed gates → simulate/submit — against a local
Surfpool mainnet fork at zero capital risk. The plumbing was validated
(fail-closed gates held on 1,500+ real rejections; a signed TX landed on
the fork at slot 466033862), but the session surfaced **two critical
findings**: the eRPC edge quota was silently burned to empty twice, and
the oracle's dominant candidate is systematically a slippage phantom the
gate must reject — meaning the PoC exercised rejection, never a real
execution. Combined with an orphaned live process that briefly had an
armed submission path, the campaign is paused pending the fixes and
recalibration listed in §10.

## 2. Severity table

| # | Incident | Severity | Status |
|---|---|---|---|
| INC-1 | eRPC edge credit exhaustion (twice) | **Critical** | Fixed in code (`bc08013`); one-time backlog burn remains |
| INC-2 | Phantom arbitrage dominates MILP selection | **Critical** | **OPEN** — structural model mismatch |
| INC-3 | Surfpool synthetic blockhash / preflight rejection | Medium | Mitigated (shim `skipPreflight`) — fork-only workaround |
| INC-4 | Server binary built without `--features solana` | High | Fixed (rebuilt, ~86 s) — process lesson |
| INC-5 | Orphaned production bot with armed submission path | High | Mitigated (killed; hygiene rule added) |
| INC-6 | Unresolved mints block TX compilation | High | **Open** — fail-closed by design, starves PoC |
| INC-7 | No generic RPC submission path | Medium | **Open** — feature gap; shim workaround only |
| INC-8 | Optuna `arb_gp` study invalid | Medium | Mitigated (documented in playbook) |
| INC-9 | Operational instability (SSH drops, env ordering) | Medium | Mitigated (launcher + setsid) |
| INC-10 | Docs corrections already landed | Low | Fixed (4 commits) |
| INC-11 | eRPC account facts | Info | Reference (§9) |

---

## 3. INC-1 — eRPC edge credit exhaustion (twice) — Critical / fixed in code

**Symptom.** The edge key started returning **401 at ~07:55**. Initial
diagnosis was key rotation — wrong: the dashboard showed the **quota was
empty**, not the key revoked. The exhaustion happened **twice** during
the campaign window.

**Measured burn.** Per-method credit costs are visible on the eRPC
dashboard; `getMultipleAccounts` at **420 credits/call** is the priciest
call the bot makes:

| Method | Calls | Credits/call | Total |
|---|---|---|---|
| `getMultipleAccounts` | 68,836 | 420 | **28,911,120** |
| `getSlotLeaders` | 428 | 42 | 17,976 |
| `getSlot` | 47 | 42 | 1,974 |

≈29M credits burned in <24 h, overwhelmingly on decimals/account fetches.

**Root cause.** Mint decimals are **immutable on-chain** yet were
re-fetched (a) on every bot restart and (b) for every newly discovered
mint — pump.fun mints spawn thousands per day — and (c) each failed mint
was retried **×3 within a session** with no cross-session memory.
Contributing factors: an **orphaned live bot** (Nov05 PID, INC-5) ran all
night spending credits unmonitored, and the Surfpool datasource
lazy-fetches account state → one edge `getMultipleAccounts` per uncached
account.

**Fix deployed.** Commit `bc08013` — persistent decimals store:
`decimals_store.tsv` (line format `R <mint> <dec>`), atomic tmp+rename
write, dirty-gated **30 s flush** plus a flush on kill-switch shutdown.
Failures are deliberately **not** persisted (a transport outage must
never become a permanent blacklist). Config: `execution.decimals_store_path`.
Code: `crates/arb-graph/src/snapshot.rs` (`attach_decimals_store`,
`flush_decimals_store`), wired in `src/main.rs` + `src/hot_loop.rs`.
**Caveat:** the post-fix backlog still burns ~**50 K credits/min** until
the unresolved-mint set is cached — a one-time cost, then steady-state
drops to near zero.

**Lesson.** Any immutable on-chain datum fetched from a metered upstream
needs a persistent cache; "re-fetch on boot" is a quota bug at scale.
Also: diagnose 401 as quota-first, not key-first.

## 4. INC-2 — Phantom arbitrage dominates selection — Critical / OPEN

**Symptom.** The persistent top candidate showed gross edge
~**+0.4–2.6 %** (best observed phantom: +13,710 %), yet the gate logged
`NOGO: AMM_SLIPPAGE_TOO_HIGH` **1,500+ times** (`max_slippage_bps=50`).

**Root cause.** The MILP sizes `qty ≈ 100 % of pool depth` (`q_max=depth`)
because the solver's slippage coefficients are tiny — `beta≈1e-5`,
`gamma≈3e-6` — i.e. **slippage is under-modeled in the oracle**. Real AMM
slippage at full-depth utilization evaporates the margin, which is
exactly what the gate computes downstream.

**Why selection starves.** The gate is **correct** — fail-closed works
and is the PoC's most valuable result. But the pipeline around it is
starved: the MILP emits only `cycles_selected=1` per tick
(`max_simultaneous_cycles=4` is a **cap, not a target**), and on NOGO the
loop does **not** retry the next oracle candidate — runner-ups never
reach the gates (verified: `src/hot_loop.rs`, gate `continue` iterates
only over `result.cycles`).

**Status: OPEN.** Implication: **the oracle systematically overestimates
margins on thin pools.** This is the single most important negative
finding of the PoC — until the slippage model is recalibrated (or the
gate iterates runner-ups), bot "edge" cannot be trusted and no execution
metric is meaningful.

**Lesson.** Two different economic models (solver β/γ vs. AMM gate math)
in one pipeline will disagree; the gate is ground truth, so calibration
must start from gate-verified executions, not solver PnL.

## 5. INC-3 — Surfpool synthetic blockhash quirk — Medium / mitigated

**Symptom.** `getLatestBlockhash` on the fork returns nonce-style
synthetic hashes (`SURFNETxSAFEHASH…`). The fork's own `sendTransaction`
preflight then rejects them — **and real mainnet blockhashes too** —
with `BlockhashNotFound`. `simulateTransaction` accepts the synthetic
hash fine; only preflight is broken. `surfnet_*` cheatcode RPCs are
**not** exposed on `:8899` (use Studio `:18488` / WS `:8900`).

**Workaround.** `skipPreflight: true`, injected by a Jito-shaped shim:
`/home/ubuntu/fork_shim.py` listens on `:8080`, forwards
`POST /api/v1/transactions*` verbatim to fork `http://127.0.0.1:8899/`,
and injects `params[1].skipPreflight=true` on `sendTransaction` only.

**Status: mitigated** (fork-only). **Never acceptable on mainnet** —
`skipPreflight` must never leak into the live config.

## 6. INC-4 — Binary built without `--features solana` — High / fixed

**Symptom.** At `08:05:49` a cycle **passed all gates** and reached
tx_plan: 32 unique accounts, no-ALT size **1397 B > 1232 B** cap →
needs an ALT → then `[TX] ... no real signed TX available`.

**Root cause.** The server binary had been built without
`--features solana`, so `compile_and_sign_real` had no signer/compiler
wired and returned the stub — the *one* gate-passing cycle of the
session died at the last stage.

**Fix.** Rebuild with `--features solana` (~86 s).
**Lesson.** A release binary that silently degrades to stubs is a trap:
the build (and ideally a boot-time assert) must always carry
`--features solana`. This is now step 6 of the PoC reproduction
procedure in `SURFPOOL_POC.md` §8.

## 7. INC-5 — Orphaned production bot risk — High / mitigated

**Symptom.** PID **120319** had been running
`solana-arb config_live5.toml` since **Nov05** — with its config file
subsequently deleted. It was discovered spending edge credits all night
(INC-1 contributor); worse, once `BLOCKRAZOR_API_KEY` landed in
`secrets.env`, a **live mainnet submission path existed unmonitored**.

**Fix.** Process killed. **Hygiene rule:** `pkill -f solana-arb/target`
before every session close (and audit `ps` before provisioning secrets —
secrets must be the *last* thing that lands on a host, never the first).

## 8. INC-6 — Unresolved mints block TX compilation — High / open

**Symptom.** Mints still unresolved after **3 RPC attempts** keep their
pools in raw base units; any cycle touching them **cannot compile**
(fail-closed by design).

**Scale.** During the dead-edge window (INC-1), **1,346+ mints** failed
permanently for the session. Because the fork datasource dies with the
edge quota, this state is persistent, not transient.

**Status: OPEN.** Fail-closed is correct behavior — an under-normalized
pool must never compile — but it silently starves the PoC while quota
is down. Resumes only once edge credits return and the backlog resolves
(partially healed by INC-1's persistent store).

## 9. INC-7 — No generic RPC submission path — Medium / open

**Symptom.** The bot can submit only via **BlockRazor** or the **Jito**
endpoint (`/api/v1/transactions?bundleOnly=true`,
`crates/arb-network/src/jito_submitter.rs`). Pointing it at a plain
JSON-RPC fork/sim requires the external shim (INC-3).

**Status: OPEN.** A `submission.rpc` target would remove the adapter and
make fork/sim testing first-class. Until then `fork_shim.py` is a load-
bearing piece of test infrastructure living outside the repo.

## 10. INC-8 — Optuna `arb_gp` study invalid — Medium / mitigated

**Symptom.** `GPSampler` lazily imports `torch` at fit time; **10 trials
FAILED** with `ModuleNotFoundError` (trials die in *suggest* — FAIL with
no error attr). Earlier trials were effectively **random warmup**, so
the GP column measured nothing.

**Status: mitigated** — documented in `calibration/OPTUNA_PLAYBOOK.md`
(sampler map §3, pitfall P6). Rule: install the CPU `torch` wheel before
launching a GP study, or don't use `GPSampler`. The locked winner
(`arb_pareto` t#23) is unaffected — produced by multi-objective TPE.

## 11. INC-9 — Operational instability — Medium / mitigated

**Symptoms.** SSH exec drops mid-command (`exit 255`) repeatedly killed
detached launches. Ordering pitfall: `timeout 900 RUST_LOG=info` **fails**
(`timeout` can't see the env prefix) — export first, then `timeout`.

**Fix.** Launcher script `/home/ubuntu/run_poc.sh` + `setsid` for all
long-running work; env vars exported before `timeout`. Rule already used
elsewhere in the project: never rely on a bare SSH session for a process
that must outlive it.

## 12. INC-10 — Docs corrections already landed — Low / fixed

| Commit | Content |
|---|---|
| `19edded` | AllenHark purge; **committed API key removed** from `Relay Service.md` (vendor dead, but key hygiene) |
| `37f2677` | BlockRazor docs added as MCP server + usage rule |
| `a8cafe5` | `calibration/OPTUNA_PLAYBOOK.md` — samplers, pitfalls, 5M-block scaling |
| `bc08013` | Persistent decimals store (INC-1 fix) |

## 13. INC-11 — eRPC account facts (reference)

- Edge key: `01c9db96-…`, URL format `…?api-key=<KEY>`.
- Geyser/gRPC endpoint: `grpc-fra1-1.erpc.global`.
- The **Geyser stream persists through quota-empty until reconnect** —
  ingestion stayed alive while all edge RPC calls 401'd. Detection kept
  running; only lazy resolution died.
- The **dashboard shows per-method credit costs** — `getMultipleAccounts
  = 420` is the priciest call the bot makes; check it before every run.

---

## 14. Verified good (not incidents)

- **BlockRazor token valid**: `apikey` header, `POST /sendTransaction`
  `{transaction, mode}`; `/health` 1–25 ms; **15 tip accounts** on file.
- **Wallet** `Exxw4d1vMsWAd7wqBPVZkfP3PnWv68m23cqXysaWhcEB`: ~0.12 SOL
  real on-chain; 10,000 SOL on the fork (worthless by construction).
- **Tests green post-fix**: 104 `arb-graph` + 34 `arb-config` under
  `--features solana`.
- **TX landed on fork**: signature
  `4j2x6peph3M98tu1xdk1skC2EHZhbfNnh8Thn8sgdaKCgFwVQkFSp8bRoUs1hzoZ87JvqktmaTtB1eeNdUdvYR6X`
  at slot **466033862** — balance delta reconciled to the lamport.
- **Fail-closed gates**: 1,500+ correct rejections on real mainnet data;
  `INSUFFICIENT_BALANCE` also fired correctly on a dry run.

## 15. Systemic patterns (why these keep happening)

1. **No persistent caches.** Decimals re-fetched per restart; fork state
   re-pulled without `--db`; every restart re-spends a metered upstream.
   *Rule: immutable or slow-changing state fetched over a paid API is
   persisted, always.*
2. **Orphan processes.** Detached bots survive session ends *and* config
   deletion; secrets landing later can silently arm them. *Rule: kill
   audit at session close; secrets provisioned last.*
3. **Quota-blindness.** The bot has no credit accounting; the only meter
   is the vendor dashboard, and a 401 surfaced as an auth error, not
   exhaustion. *Rule: log/meter expensive calls; treat 401 as quota-
   first on metered keys.*
4. **Oracle-vs-gate model mismatch.** Solver slippage (β/γ) and the AMM
   gate implement different economics; the gate is right, so the oracle
   over-selects phantoms and starves itself — one selected cycle per
   tick with no runner-up retry. *Rule: selection models must be
   calibrated against gate-verified outcomes.*
5. **Feature-flag drift.** A release binary missing `--features solana`
   runs fine until the exact moment a real TX is needed. *Rule: the
   production build command is non-negotiable; assert it at boot.*

## 16. Resume checklist

Before the next session on `82.24.88.202`:

- [ ] Check **eRPC dashboard credit balance** before starting anything;
      keep it open during runs (`getMultipleAccounts` = 420 credits).
- [ ] Confirm `decimals_store.tsv` exists on the host and is preserved —
      it is the INC-1 fix's state; back it up, never delete it.
- [ ] `pkill -f solana-arb/target` **at session start and close**;
      `ps aux | grep solana-arb` clean before provisioning any secrets.
- [ ] Build **only** with `cargo build --release --features solana`;
      verify the boot log shows a real signer, not the stub.
- [ ] Restart Surfpool with `--db ./surfpool-db` so cloned state survives
      restarts without re-spending edge credits.
- [ ] Recreate/verify `fork_shim.py` on `:8080`; keep `skipPreflight`
      confined to the fork — never in a live config.
- [ ] **Before any profitability conclusion:** address INC-2 —
      recalibrate solver slippage coefficients (β/γ) against gate-verified
      executions, and/or let gate NOGOs fall through to oracle runner-ups.
- [ ] Resolve the unresolved-mint backlog (INC-6) once edge quota is
      restored; expect the one-time ~50 K credits/min burn (INC-1).
- [ ] Optuna campaigns: `pip install torch` (CPU) before `GPSampler`,
      or skip `arb_gp` entirely (INC-8).
- [ ] Long runs only via launcher + `setsid`; `export` env vars before
      `timeout` (INC-9).
- [ ] Consider adding a `submission.rpc` target (INC-7) to retire the
      external shim for forks/sims.
