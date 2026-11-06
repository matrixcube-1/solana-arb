# Surfpool Mainnet-Fork PoC — Report

> **⚠️ SUPERSEDED 2026-11-06 (evening).** The "no arb TX ever landed" verdict
> below was true for the OKX-router build. The router turned out to be **dead
> on mainnet** (programdata closed, ~4 months inactive) — replaced by
> `dex_cpi/` direct venue CPI. Since then, on this fork: 5 venue swaps landed
> (CPMM `3YPQoSDW…`, V4 `53SZHFrH…`, Whirlpool `2tj9wb5cg…`, CLMM `45vJRE6t…`,
> DLMM `2w7t8Qmj…`) and a **full flash cycle landed** — borrow→2 real swaps→
> repay→tip, sig `5ZMiTZtFJ…` (+32.67M lamports, SYNTHETIC edge via vault
> skew). Honest-market runs revert at repay atomically. See STATUS.md.
> The text below remains accurate as the discovery record.

> **Status (PoC, honest verdict).** This document records a proof-of-concept
> run of `solana-arb` against a **local Surfpool mainnet fork** on host
> `82.24.88.202`: real eRPC Geyser ingestion → real detection → real
> fail-closed gates → `simulate`/`sendTransaction` landing on the fork.
>
> **What it proves:** the full plumbing — ingestion, oracle, MILP, gate
> stack, ALT sizing path, simulate-then-submit tail — works end-to-end
> against a fork at zero capital risk, and the risk gates are correctly
> fail-closed (they refused every phantom cycle they were shown).
>
> **What it does NOT prove:** profitable execution. No bot-compiled
> arbitrage transaction ever reached the fork — the dominant cycle was a
> slippage phantom correctly rejected by the AMM gate, and the only TX that
> landed was a trivial 1-lamport transfer used to validate the submission
> tail. No real on-chain execution, no real PnL. Treat this as a harness
> validation, not a strategy validation.

---

## 1. Goal and methodology

Prove **detection → execution end-to-end** on a local mainnet fork with zero
capital risk:

- **Ingestion is real** — the same eRPC Geyser stream
  (`grpc-fra1-1.erpc.global`) used by the live config feeds pool deltas and
  vault balances into `SnapshotService`.
- **Execution is forked** — `simulateTransaction` and `sendTransaction` go
  to Surfpool, a LiteSVM-based `solana-test-validator` replacement that
  lazy-fetches mainnet account state from an RPC datasource on demand.

```
                 ┌──────────────────────────────────────────────────────────┐
                 │                    SOLANA MAINNET                        │
                 │  ┌────────────────────┐      ┌────────────────────────┐  │
  Geyser deltas  │  │ eRPC far-point     │      │ eRPC edge RPC          │  │
 (Processed)   ◄─┼──┤ grpc-fra1-1        │      │ edge.erpc.global       │  │
                 │  └────────────────────┘      └───────────┬────────────┘  │
                 │                                          │ lazy-fetch    │
                 │   ┌──────────────────────────────────────▼────────────┐  │
                 │   │  Host 82.24.88.202                                │  │
                 │   │                                                   │  │
                 │   │  solana-arb ──► fork_shim.py :8080 ──► surfpool   │  │
                 │   │  (config_poc_fork)   /api/v1/          :8899 RPC  │  │
                 │   │                      transactions*     (LiteSVM)  │  │
                 │   └───────────────────────────────────────────────────┘  │
                 └──────────────────────────────────────────────────────────┘
```

Only the **submission tail** is redirected: detection runs on live mainnet
state exactly as in production, while `simulate`/`submit` hit the fork. This
means every NOGO decision was made on real pool data — the gates were not
bypassed or relaxed for the PoC.

---

## 2. Surfpool setup

- **Binary:** `surfpool` **1.7.0** at `/home/ubuntu/.local/bin/surfpool` on
  `82.24.88.202` (Frankfurt host, same machine as the bot — localhost RPC).
- **What it is:** LiteSVM-based `solana-test-validator` replacement; clones
  mainnet accounts lazily from the configured RPC datasource on first touch.

**Start command:**

```bash
surfpool start --no-tui \
  --rpc-url "https://edge.erpc.global?api-key=<KEY>" \
  --port 8899
```

**Ports:**

| Port | Service |
|---|---|
| `8899` | JSON-RPC (the fork's `rpc_endpoint`) |
| `8900` | WebSocket |
| `18488` | Surfpool Studio UI |

**Boot evidence:** datasource connected at **epoch 1078**, fork head
~slot `466032097` (the fork then advances its own slot progression — see
quirks, §7).

**Wallet funding:** genesis airdrop on the fork credited the production
wallet `Exxw4d1vMsWAd7wqBPVZkfP3PnWv68m23cqXysaWhcEB` with **10,000 SOL**
(fork lamports — worthless by construction). Alternative: `surfnet_setAccount`
cheatcode via the Studio/WS interface.

---

## 3. Bot configuration

Server file: `/home/ubuntu/solana-arb/config_poc_fork.toml`, derived from a
live config. Only the deltas that matter are listed:

```toml
# Ingestion — REAL mainnet Geyser (unchanged from live)
grpc_endpoint        = "https://grpc-fra1-1.erpc.global"

# Execution — redirected to the fork via the shim
rpc_endpoint         = "http://127.0.0.1:8899"   # surfpool
jito_block_engine_url = "http://127.0.0.1:8080"  # fork_shim.py (see §4)

dry_run               = false   # real send path, not [DRY] logs
simulate_before_send  = true    # simulateTransaction gate active

[blockrazor]
enabled = false                 # PoC exercises the Jito-URL path only

# Risk gates — production values, deliberately NOT relaxed
min_hub_balance_sol    = 0.5
max_slippage_bps       = 50
jito_tip_sol           = 0.00004
tip_profit_share_pct   = 58     # ≈58%
max_simultaneous_cycles = 4
```

Key points:

- `dry_run = false` + `simulate_before_send = true` → the full
  simulate→submit tail is exercised exactly as live.
- `[blockrazor] enabled = false` → the Jito submitter path is the one under
  test; its URL is pointed at the shim, which forwards to the fork.
- Gate thresholds (`min_hub_balance_sol`, `max_slippage_bps`) kept at
  production values on purpose: a PoC that loosens its own gates proves
  nothing about the gates.

---

## 4. The shim (`/home/ubuntu/fork_shim.py`)

A minimal HTTP shim translating the bot's Jito-shaped submits into plain
JSON-RPC against the fork:

- **Listens** on `127.0.0.1:8080`, matches `POST /api/v1/transactions*`.
- **Forwards** the JSON-RPC payload verbatim to `http://127.0.0.1:8899/`.
- **On `sendTransaction` only:** injects `params[1].skipPreflight = true`.

**Why the injection is REQUIRED.** `getLatestBlockhash` on the fork returns
a synthetic blockhash (`SURFNETxSAFEHASH…`). The fork's own preflight then
rejects transactions carrying it with `BlockhashNotFound` — and *real*
mainnet blockhashes are rejected too (they are not in the fork's blockhash
history). `simulateTransaction` accepts the synthetic hash fine; only the
preflight check is broken. `skipPreflight = true` is therefore the only
viable submit path — acceptable on a fork, **never acceptable on mainnet**.

---

## 5. Evidence chain — what was proven, stage by stage

### Stage 1 — Geyser live ingestion ✅

```
Connected to grpc-fra1-1.erpc.global
6 DEX programs subscribed (commitment = Processed)
[VAULT] Geyser vault feed — up to 98,062 balances applied
account coverage up to 2,488 accounts
```

The production ingestion path ran unmodified against the live stream. No
fixture, no replay — the detection inputs were real pool deltas.

### Stage 2 — Detection pipeline ✅

```
[BRAIN] oracle: 5–64 candidates/tick   (best observed: +13,710% phantom)
solver_inputs: filtered per production rules
MILP: status=optimal, cycles_selected=1 in 0.3–3.6 ms
scan: 1.9–16 ms per tick
```

The oracle, solver-input filter, and HiGHS MILP all produced selections in
production latency budgets. The +13,710 % candidate is flagged *phantom*
deliberately: it priced a cycle at ~100 % of pool depth, which is exactly
what the AMM slippage gate exists to catch.

### Stage 3 — Risk gates (fail-closed) ✅

```
NOGO: AMM_SLIPPAGE_TOO_HIGH   — 1,500+ occurrences
  dominant cycle qty_sol ≈ 100 % of pool depth → real slippage ≫ 50 bps
```

Earlier, on a real-mainnet dry run of the same build:

```
NOGO: INSUFFICIENT_BALANCE — wallet 0.12 SOL < min_hub_balance_sol 0.5
```

Both gates fired correctly and blocked submission. This is the most
valuable result of the PoC: on thousands of live ticks the gate stack
never let a phantom through. Fail-closed behavior is proven on real data.

### Stage 4 — Gate-passed → compile path (partial) ⚠

At `08:05:49` a cycle passed all gates and reached the ALT sizing stage:

```
[ALT] tx_plan: 32 unique accounts, no-ALT size 1397 B > 1232 B max
→ "no real signed TX available"
```

The build lacked `--features solana`, so `compile_and_sign_real` had no
real signer wired and returned the stub. **This is the precise frontier of
the PoC:** everything up to signed-TX compilation is exercised; the
arbitrage TX itself was never produced.

### Stage 5 — `simulateTransaction` on the fork ✅

A trivial 1-lamport transfer was compiled, signed, and simulated:

```
err: null
unitsConsumed: 150 CU
log: "Program 11111111111111111111111111111111 success"
```

Fork-side simulation accepts the synthetic blockhash and executes the TX
in LiteSVM. Plumbing proven.

### Stage 6 — `sendTransaction` landing on the fork ✅

The same trivial transfer submitted through the shim
(`skipPreflight` injected):

```
signature: 4j2x6peph3M98tu1xdk1skC2EHZhbfNnh8Thn8sgdaKCgFwVQkFSp8bRoUs1hzoZ87JvqktmaTtB1eeNdUdvYR6X
confirmed slot: 466033862
err: null (Ok)
wallet balance: 10,000 → 9,999.999995 SOL
                 = exactly 1 lamport transfer + 5,000 lamport fee
```

The balance delta reconciles **to the lamport** — no hidden fees, no
drift. A real transaction was submitted, executed, and confirmed on the
fork.

### Stage 7 — Persistence ✅

Repeated `getSignatureStatuses` against the fork showed `confirmations`
growing and `confirmationStatus: confirmed`. The fork keeps its own ledger
and confirmation progression; a landed TX stays landed.

---

## 6. What was NOT proven — limitations

State plainly, so nobody over-reads this report:

1. **No bot-compiled ARBITRAGE transaction was ever simulated or landed.**
   The only gate-passed cycle died at compile (`--features solana` missing,
   stage 4). The trivial transfer proves plumbing only.
2. **The dominant cycle was a phantom.** ~100 %-of-depth sizing produced a
   fictitious +13,710 %; the gate correctly refused it, but this means the
   PoC exercised *rejection*, never an economically real execution.
3. **No real on-chain execution, no real PnL.** Fork lamports are
   worthless; nothing here measures landing rate, tip competitiveness, or
   realized profit.
4. **Fork fidelity limits:**
   - **No Jito bundles** — the bundle path cannot be tested on a fork;
     only single-TX `sendTransaction` semantics apply.
   - **No priority-fee market** — CU pricing/tip competition is absent;
     fee-sensitive results do not transfer to mainnet.
   - **No realistic congestion** — LiteSVM executes in isolation; slot
     contention, account locks, and leader behavior are synthetic.
   - **Synthetic blockhash quirk** — `skipPreflight` must be forced
     (§4); this path would be dangerous on mainnet and must never leak
     into the live config.
   - **Datasource dies when the edge quota empties** — lazy-fetch pulls
     mainnet state through eRPC edge; when credits run out, the fork
     stops resolving new accounts.

---

## 7. Known quirks table

| Quirk | Symptom | Handling |
|---|---|---|
| **Synthetic blockhash** | `getLatestBlockhash` → `SURFNETxSAFEHASH…`; preflight rejects it **and** real mainnet hashes with `BlockhashNotFound` | Shim injects `params[1].skipPreflight=true` on `sendTransaction` (§4). `simulateTransaction` unaffected. |
| **No `surfnet_*` cheatcodes on `:8899`** | Admin/cheatcode RPCs are not exposed on the JSON-RPC port | Use Studio (`:18488`) / WS (`:8900`) for `surfnet_setAccount` etc. |
| **Lazy-fetch burns edge credits** | Each uncached account costs a `getMultipleAccounts` call — **420 credits/call** on eRPC edge | Pass `--db` to `surfpool start` to persist cloned state across restarts; otherwise every cold fork re-pulls mainnet. |
| **Fork emits own leaders & slot progression** | Leader schedule shows `SUrFPooLSUrF…`; slots advance on fork time, not mainnet time | Cosmetic for this PoC; do not correlate fork slots with mainnet slots except at clone start (~466032097 → landing at 466033862). |

---

## 8. Reproduction procedure

1. **Install Surfpool** on the host:

   ```bash
   curl -sL https://run.surfpool.run | bash   # official installer
   export PATH="$HOME/.local/bin:$PATH"
   surfpool --version   # expect 1.7.0
   ```

2. **Start the fork** with the eRPC datasource:

   ```bash
   surfpool start --no-tui \
     --rpc-url "https://edge.erpc.global?api-key=<KEY>" \
     --port 8899 --db ./surfpool-db
   ```

   Confirm datasource connected (epoch/slot banner). Keep `--db` so cloned
   state survives restarts without re-spending edge credits.

3. **Fund the wallet** — genesis airdrop already credits the boot keypair
   (here `Exxw4d…WhcEB` → 10,000 SOL), or use `surfnet_setAccount` via
   Studio `:18488`.

4. **Write the shim** — a ~40-line HTTP proxy on `127.0.0.1:8080`:
   `POST /api/v1/transactions*` → forward body to `127.0.0.1:8899`,
   forcing `params[1].skipPreflight=true` when `method ==
   "sendTransaction"` (§4 — mandatory).

5. **Point the config at the fork** — copy the live config, set
   `rpc_endpoint = "http://127.0.0.1:8899"`,
   `jito_block_engine_url = "http://127.0.0.1:8080"`,
   `[blockrazor] enabled = false`, `dry_run = false`,
   `simulate_before_send = true`. Keep `grpc_endpoint` on real eRPC
   Geyser. **Do not relax gate thresholds.**

6. **Build the binary with the real signer:**

   ```bash
   /home/ubuntu/.cargo/bin/cargo build --release --features solana
   ```

   The `--features solana` flag is what turns `compile_and_sign_real`
   from a stub into a real signer — omitting it is exactly what blocked
   stage 4.

7. **Run:**

   ```bash
   ./target/release/solana-arb config_poc_fork.toml
   ```

8. **Monitor** the structured logs:

   ```
   grep -E '\[GATE\]|\[TX\]|\[ALT\]|\[BRAIN\]|NOGO' live.log
   ```

   Expect: `[BRAIN]` candidates → MILP selection → `[GATE]` verdict → on
   pass, `[ALT]` tx_plan → `[TX]` simulate → submit through shim.

9. **Verify landing on the fork:**

   ```bash
   curl -s http://127.0.0.1:8899 -X POST \
     -H 'content-type: application/json' \
     -d '{"jsonrpc":"2.0","id":1,"method":"getSignatureStatuses",
          "params":[["<SIG>"],{"searchTransactionHistory":true}]}'
   ```

   Expect `confirmationStatus: "confirmed"`, `err: null`; then check the
   wallet balance delta reconciles to the lamport.

---

## 9. Verdict and next step

**Proven:** ingestion (real), detection (real), fail-closed gates (real,
1,500+ correct rejections), fork simulate/submit tail (real, lamport-exact
landing). **Not proven:** a signed arbitrage TX executing on the fork —
blocked only by the missing `--features solana` build flag.

**Next step:** rebuild with `--features solana`, rerun the PoC, and wait
for a cycle that (a) passes all gates and (b) sizes well under pool depth
— that TX will compile, simulate, and land on the fork, completing the
end-to-end proof with real signed arbitrage transactions at zero capital
risk. Only then does it make sense to compare simulated PnL against the
MILP objective.

---

## Appendix — Official Surfpool resources

Surfpool is the standard local mainnet-fork tool (drop-in replacement for
`solana-test-validator`, LiteSVM-based, lazy state fetch):

| Resource | URL |
|---|---|
| Official site | https://surfpool.run/ |
| Documentation | https://docs.surfpool.run/ |
| Solana toolchain docs | https://solana.com/docs/tools/surfpool |
| Source (Solana Foundation) | https://github.com/solana-foundation/surfpool |
| Installer | `curl -sL https://run.surfpool.run \| bash` → `~/.local/bin/surfpool` |

Version used for this PoC: **1.7.0** on `82.24.88.202`.
