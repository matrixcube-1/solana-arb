# VIABILITY — Project Assessment at Pause (2026-11-06)

> **Purpose.** The owner is deciding whether — and how — to resume this
> project. This document is the honest accounting: what is proven, what is
> only modeled, what is unknown, what it costs to keep the lights on, and
> the falsifiable gates that should decide the next move. It is written to
> be argued with, not to reassure.
>
> **One-line verdict:** the *pipeline* is real and verified end-to-end on
> live data; the *edge* is unproven — the headline 2,176 SOL is a modeled
> upper bound on a single regime tape, and the dominant live candidate was
> a slippage phantom the gates correctly refused. Whether a real,
> executable window exists underneath is **the** open question. The pause
> is justified; the project is neither validated nor dead.
>
> **Companion docs:** [`SURFPOOL_POC.md`](SURFPOOL_POC.md) (fork PoC
> evidence chain), [`2026-11-06_INCIDENT_REPORT.md`](2026-11-06_INCIDENT_REPORT.md) (credit-burn
> incident), `calibration/VERDICT.txt` + `calibration/OPTUNA_PLAYBOOK.md`
> (locked model + campaign protocol), [`INDEX.md`](INDEX.md) (doc map).

---

## 1. Executive verdict

The engineering thesis is confirmed: ingestion → oracle → MILP → gates →
compile → submit is a working machine — 98k vault balances streamed over
real eRPC Geyser, 5–64 candidates/tick, MILP in ~3 ms, gates fail-closed
through 1,500+ live rejections, a signed TX landed on the fork with
lamport-exact accounting (`SURFPOOL_POC.md` §5). The business thesis is
not: `arb_pareto` t#23's +2,176.18 SOL holdout is **modeled PnL on one
6–7 h tape**, and the only cycle the live market offered in the PoC
window was a phantom — MILP sized it at ~100 % of pool depth, where real
AMM slippage annihilates the modeled margin. Two explanations remain
open: **(A)** the detected edge is fake — stale or cross-DEX-lagged
prices make the oracle see arbs that never coexist as executable quotes;
or **(B)** the window is real but the solver's sizing is structurally
naive — its linear objective has no impact term, so the optimum is always
the depth boundary, exactly where slippage kills it. These are
disambiguable with a cheap replay experiment (§3.3) that must run **before
any further compute spend**. Until it does, 2,176 SOL is an upper bound
on a hypothesis, not a forecast.

---

## 2. Proven / claimed / unknown

| | **Proven** (evidence in hand) | **Claimed** (modeled, not realized) | **Unknown** (never measured) |
|---|---|---|---|
| **Detection** | Oracle emits 5–64 candidates/tick on live Geyser; DFS + filters run in latency budget | 7,770 cycles/h profitable on holdout tape; ~2.16 TPS fits BlockRazor 3 TPS tier | Whether live candidates contain *any* real edge — the PoC sample saw only phantoms |
| **Solving** | HiGHS MILP `status=optimal` in 0.3–3.6 ms on live data; deterministic | q·(α−β)−γ objective predicts net PnL well enough to size trades | Slippage-adjusted optimum q* — never computed; objective has no impact term |
| **Risk** | Gates fail-closed on real data: `AMM_SLIPPAGE_TOO_HIGH` ×1,500+, `INSUFFICIENT_BALANCE`, stale/synth drops; zero phantom leaked | Gate thresholds (calibrated on tape) are right for live microstructure | Live gate-pass rate over days — the PoC window was hours, one regime |
| **Execution tail** | `simulateTransaction` executes on fork (err:null); `sendTransaction` landed, sig `4j2x6peph…`, fee accounting exact to the lamport | Revert-atomic TX + tip-share economics as modeled | A compiled **arbitrage** TX — none has ever been simulated or landed, even on the fork |
| **Calibration** | TPE ≫ Random (2,213 vs 623) — optimization is not luck; t#24 worst-half beats all others' best; ~0 % train→holdout degradation | t#23's +2,176.18 SOL / 0.126 SOL/cycle generalizes | Second-regime behavior; live landing rate; real-vs-modeled PnL delta; competitor dedup |
| **Ops** | Boot→stream→detect runs unattended; stream-guard incident resolved; decimals persistence shipped (`bc08013`) | Cost center is bounded post-fix | Sustained credit burn/day; orphan-bot blast radius if secrets leak |

**Reading the table:** everything in column 1 is plumbing. Everything in
column 3 is where the money question lives. The project has spent its
budget proving column 1 — correctly, that had to come first — but column
3 is empty, and column 2 is only as good as the tape it was computed on.

---

## 3. The phantom problem — the central open question

### 3.1 What was observed

Live PoC (`SURFPOOL_POC.md` §5): the dominant detected cycle priced ~100 %
of pool depth → fictitious margin (+13,710 % at scan) → gate rejected
`AMM_SLIPPAGE_TOO_HIGH`, 1,500+ times. Mechanism, verified in code:

- **Solver side** (`crates/arb-solver/src/lib.rs`): `q_c ∈ [0, depth_c]`
  and the objective `Σ (α_c−β_c)·q_c − (γ_c+min_profit)·z_c` is **linear
  in q**. For any selected cycle (α>β), the optimum is always the
  boundary `q = min(depth, budget)`. There is *no* price-impact term in
  the objective — observed cost coefficients were β≈1e-5, γ≈3e-6 against
  an α that justified max sizing. Bang-bang sizing at depth is not a bug;
  it is what the LP was asked to do.
- **Gate side** (`crates/arb-gate/src/pre_trade.rs`): the *only* impact
  model lives downstream —
  `slip = impact_k · sqrt(Q/pool_depth) · 10_000 bps`. At Q≈depth the
  estimate is `impact_k·10⁴` bps ≫ `max_slippage_bps = 50` → NOGO.
- **Starvation** (`src/hot_loop.rs`): the per-tick loop iterates only
  `result.cycles` — the 1 (observed) cycle the MILP chose. On NOGO it
  `continue`s; the remaining ~63 `top_k` candidates are never re-examined
  that tick. The gate correctly rejects, but selection is starved: one
  phantom winner monopolizes every tick it appears in.

### 3.2 Two hypotheses — both still live

**Hypothesis A — fake edge.** The oracle's α is computed on pool states
that never coexist at execution time: intra-block coalescence in both
tape and stream, cross-DEX update latency, stale `sqrt_price`/vault
pairs. The +13,710 % signature — margin orders of magnitude beyond what a
competitive market tolerates — is consistent with prices that are simply
wrong, not with a window competitors missed. Under A, the slippage NOGO
is the *symptom*: the real defect is upstream in the log-rate matrix, and
no sizing fix rescues it. Live anti-phantom history supports A
(`STATUS.md` 3 Nov): unnormalized pools, `raw_alpha>0.20`, and stale-price
CLMMs all manufactured fake arbs until three separate fail-closed layers
were built — the 1,500+ rejections may be layer four of the same disease.

**Hypothesis B — real edge, naive sizing.** The mispricing is real but
small; the phantom appearance is an artifact of the LP maximizing a
linear objective into the depth wall. Under B, a slippage-aware optimum
`q* = argmax_q [α·q − fee·q − impact(q) − γ]` sits well below depth, the
gate accepts it, and the modeled PnL shrinks — possibly to something
still positive. Under B the fix is solver-side (concave cost or
post-solve resize), not detection-side.

**The asymmetry that makes this decisive:** B has a cheap, constructive
test — resize and re-gate — that doubles as a code improvement. A has an
equally cheap statistical signature — *phantoms persist*: a stale-price
edge shows the same α across consecutive ticks because nothing on-chain
is correcting it, while a real window dies within ~1 slot under
mainnet competition.

### 3.3 How to disambiguate (cheap, on existing assets)

1. **Persistence test (discriminates A vs B directly).** On the replay
   tape and on a live capture, for every detected candidate record
   `(cycle_id, α, tick)`. If high-α candidates recur unchanged across
   tens of ticks → stale-data artifact → **A**. If they evaporate in
   1–3 ticks → consistent with a real contested window → **B possible**.
2. **Gate-accept rate over the tape.** Re-run replay with the production
   gate applied post-solve at the *chosen* q. Report
   `gate_passed / ticks`. Near-zero on a second regime tape ⇒ the model
   was calibrated on unexecutable margin ⇒ **A** (or B with an
   unprofitable q*).
3. **Slippage-limited resize.** For each MILP-selected cycle, recompute
   PnL at `q* = argmax` under the gate's own impact model
   (`impact_k·sqrt(q/depth)`). If `PnL(q*) > 0` for a meaningful share of
   cycles ⇒ **B confirmed**, and the resize becomes the fix. If
   `PnL(q*) ≤ 0` everywhere ⇒ the edge never survived its own cost model.
4. **Runner-up probe.** Log the next 5 solver-input candidates after a
   NOGO with their gate verdicts at MILP-chosen q. If runner-ups pass at
   materially higher rates, starvation is costing real flow under B.

Items 1–3 run on `src/bin/replay.rs` against the existing tape plus one
new capture — hours of work, zero new infrastructure. This is the
**cheapest possible experiment that can kill the project** — which is
exactly why it goes first.

---

## 4. Cost model — the project spends before it earns

| Stage | Mechanism | Measured burn | Status |
|---|---|---|---|
| Market data | eRPC Geyser push stream (pools + vaults) | ~0 RPC credits — replaced the vault poller that burned 21.2 M credits in ~1 h | ✅ efficient |
| Decimals oracle | `getMultipleAccounts` per unknown mint | **68,836 calls × 420 credits ≈ 29 M credits < 24 h** | Fixed for repeats (`bc08013` persistent store); new-mint churn continues ~1–2 k calls/day ≈ 0.4–0.8 M credits/day |
| Fork execution | Surfpool lazy-fetch per uncached account | 420 credits/call; cold fork re-pulls mainnet without `--db` | Bounded only by fork uptime & quota |
| Simulate gate | `simulateTransaction` per gate-passed cycle (live mode) | unpriced — zero calls so far (nothing passed) | Scales with candidates once gates pass |
| Submission | BlockRazor tier + Jito tips | 3 TPS tier assumed; tips = 58 % of modeled profit | Real cost starts at canary |
| Servers | Frankfurt host `82.24.88.202`; proposed 32-core EPYC for 5 M-block campaign | hosting + optional compute | EPYC spend **blocked** pending §5 gates |
| Secrets | `ERPC_API_KEY` / `ERPC_EDGE_KEY` / `BLOCKRAZOR_API_KEY` | unprovisioned — no live key exists yet | Each leaked/orphaned process burns unpriced credits |

**Bottom line:** at current discovery rates the unpriced RPC surface is
already a real cost center (~1–2 k calls/day residual post-fix, and the
29 M-credit incident shows what one unbounded loop costs), incurred
*before a single trade exists*. Any resumed run needs a daily credit
budget with a hard trip-wire, not just logs.

---

## 5. Decision gates for resuming — falsifiable, in order

Resume **sequentially**; each gate must pass before the next spend. All
thresholds are operator-ratifiable — the values below are proposed, not
arbitrary:

1. **Second-tape gate-accept.** On a *new* regime capture (different
   6–7 h window than the 60 k-slot training tape), replay with the
   production gate at solver-chosen q. **Pass:** ≥ 5 % of evaluated ticks
   yield ≥ 1 gate-passing candidate. Fail ⇒ modeled economics don't
   survive the project's own risk model ⇒ hypothesis A, recalibrate or
   stop.
2. **Sizing fix with measured pass rate.** Either (a) put a concave
   impact term in the MILP objective so q* is interior, or (b) add
   runner-up retry (next ≤ 5 solver inputs per NOGO) and log pass rates.
   **Pass:** gate-passed cycles exist at all on the second tape, with
   median `PnL(q*) > 0`. This gate is also the disambiguator for §3.
3. **Fork execution proof.** Rebuild `--features solana` (the exact PoC
   blocker), rerun fork PoC: **≥ 1 bot-compiled arbitrage TX** must
   simulate `err:null` and land on the fork. Pass proves the compile→
   land tail on a real cycle shape, not a trivial transfer.
4. **Canary.** Fund ≥ 0.5 SOL, live-submit gate-passed cycles.
   **Pass:** ≥ 50 submitted TXs, measured landing rate ≥ 70 %, and
   realized PnL/TX within an order of magnitude of `PnL(q*)` modeled
   (ratio logged per trade — this is the real calibration the project
   has never had).
5. **Budget trip-wire.** Sustained RPC burn < 1 M credits/day across all
   consumers (decimals, fork, simulate, tracking), alarm at 50 %.
   Fail ⇒ fix the leak before more trading attempts — the 29 M incident
   cost more than a month of modeled edge at plausible live rates.

Gates 1–2 are **knowledge** (cheap, decisive). Gates 3–5 are **capital**
(small, staged). No gate may be skipped: passing 3 without 1–2 proves a
transaction can land, not that it should.

---

## 6. What NOT to do

- **Do NOT deploy the 32-core EPYC box for the 5 M-block Optuna
  campaign** before gates 1–2 pass. That campaign optimizes parameters of
  a model whose objective currently selects phantoms — it would tune the
  wrong function at real compute cost, and the Optuna playbook
  (`calibration/OPTUNA_PLAYBOOK.md`) makes it easy to scale a wrong
  answer by 80×.
- **Do NOT quote 2,176 SOL as a forecast** — internally or externally.
  It is a single-tape modeled upper bound with a declared holdout
  selection bias (2 candidates compared on it), no competition, no
  landing failures, and a dominant-cycle profile now known to include
  phantom-prone sizing.
- **Do NOT resume the sampler ablation** (TPE/Random/GP/Pareto). It
  concluded: TPE ≫ Random, Pareto found the HFT basin, GP needs torch.
  Nothing to learn there before gates 1–2.
- **Do NOT relax gate thresholds** to make cycles pass. The PoC's value
  is precisely that the gates held; loosening `max_slippage_bps` or
  `min_hub_balance_sol` converts a detection problem into a capital-loss
  mechanism.
- **Do NOT leave the orphan prod bot question open** — a previously
  launched instance without `--features solana`, or a fork datasource
  silently dead on empty quota, produces logs that look alive while the
  pipeline is inert. Process inventory is part of resuming.
- **Do NOT provision live secrets** until gate 4 is next in line — the
  keyring is the last lever, not the first.

---

## 7. Suggested minimal next session (if resumed)

One session, ~half a day, no new infrastructure:

1. **Capture a second tape** — 6–7 h of the existing recorder on a day
   disjoint from the training tape's regime.
2. **Run §3.3 items 1–3** — persistence test, gate-accept rate,
   slippage-limited resize — on the *old* tape first (calibrated verdict)
   and the *new* tape (generalization verdict).
3. **Write the verdict into `STATUS.md`:** hypothesis A or B,
   gate-accept %, `PnL(q*)` distribution. That entry is the input to the
   owner's continue/stop decision — the experiment exists to be allowed
   to kill the project.

Expected outcomes and what they mean:

| Result | Interpretation | Next spend |
|---|---|---|
| α persists ≥ tens of ticks + gate-accept ≈ 0 | **A — fake edge.** Recalibration won't help; detection inputs need staleness semantics first | None until detection fixed |
| α evaporates fast + `PnL(q*) > 0` on a real share | **B — real but mis-sized.** Solver fix is the move | Gate 2 code change |
| α evaporates + `PnL(q*) ≤ 0` everywhere | Edge absent at any feasible size on these pools | Reconsider instrument universe or stop |

---

## 8. Complexity note for the owner

The system is now ~30 moving parts: 12 workspace members (11 crates +
binary), feature-gated build paths (`solana` on/off changes real
behavior — the PoC's stage-4 blocker), 7 shipped config profiles +
server-side `config_poc_fork.toml`, 4 external providers (eRPC, BlockRazor,
Jito, Kamino), a fork shim, Optuna study infra, and the replay harness.
Every part was added for a reason, but the inventory is now large enough
that **pause has a real carrying cost**: provider APIs drift, tapes age,
server state diverges from git (`git bundle` sync), and the operational
context lives in `STATUS.md` entries, not in any head.

The counterweight is that the clarity debt is finally *paid, not
pending*: the incident is written down (`2026-11-06_INCIDENT_REPORT.md`), the PoC
limits are written down (`SURFPOOL_POC.md`), the campaign protocol is
written down (`OPTUNA_PLAYBOOK.md`), and this file names the one question
that decides the project's future. Resuming later is cheaper than it has
ever been — *provided* nobody treats the modeled numbers as banked value
in the meantime.

**Honest closing:** the project has proven it can build the machine. It
has not yet proven the machine has something to trade. Gate 1 costs
hours and answers most of that. That is a good bet; spending anything
larger before taking it is not.
