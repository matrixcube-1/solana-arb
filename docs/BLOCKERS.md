# BLOCKERS — Where the real blockers actually are (2026-11-06)

> **Purpose.** `INCIDENT_REPORT.md` lists what *broke*; `VIABILITY.md` lists
> the *decision gates*; this document answers the sharper question: **if all
> the easy stuff were fixed tonight, what would still be in the way?** Each
> blocker is classified by whether it is physics (the market), model (our
> math), economics (the cost structure), or engineering (known debt) — and
> by whether it is fatal, fixable, or merely expensive.
>
> Verdict up front: **one model blocker is fatal-by-construction today**
> (the solver proposes ~100 % of pool depth, so nothing real can ever pass
> its own gate stack), **two physics blockers cannot be fixed, only priced
> into the design**, and the rest is debt. Order of lethality, not order of
> discovery.

---

## 0. Reading map

| Class | Meaning | Fixable? |
|---|---|---|
| **A — Physics** | Properties of a public-state atomic market. Not bugs. | Never — design around them |
| **B — Model** | Defects in our solver/oracle math. | Yes — redesign, measured effort |
| **C — Economics** | Cost/revenue structure. | Measurable, then fixable |
| **D — Engineering** | Known gaps and incidents. | Days of work |
| **¬B — Not blockers** | Things that look like blockers but are the system working. | — |

---

## A — Physics blockers (the market)

### A1. Adverse selection of visible edges — **fatal-if-true, unfixable**

Public state is the protocol's design, not an implementation detail: every
searcher sees the same pool reserves at the same slot. Any *real* edge is
consumed by the fastest bot within ~1 slot (~400 ms). What survives long
enough to be sampled by our pipeline is therefore **adversarially selected
to be non-executable** — the market literally filters our field of vision
toward phantoms.

Evidence this session: the persistent top candidate (+0.4–2.6 % apparent
margin, re-selected for minutes at a time) was a slippage phantom rejected
1,500+ times. Its *persistence* was the tell — a real edge cannot persist.

Implication: an oracle that ranks by **persistent margin** is ranking the
non-executable set. What matters is **capturable flux**: edges that appear
and die inside one slot, won on latency + correct sizing, not on margin
rank. No gate, threshold, or parameter fixes this; only a design that
prices the *probability an edge survives to execution*.

### A2. Spot price ≠ executable price — **structural, computable**

An AMM "price" is the marginal derivative at zero volume; execution pays
the integral over the whole size. Every snapshot-based oracle sees a margin
that exists for **no finite trade**. Compounding: the thinnest pools show
the largest spot margins precisely because nobody can arbitrage them —
the phantom signal is *loudest* where it is *least real*.

Not unfixable — the integral is closed-form math (constant-product, CLMM
tick-walking). It is physics only in that it can never be ignored; see B1
for where we ignored it.

### A3. Atomic execution vs non-atomic observation — **partially priced**

The transaction is atomic (all-or-nothing — good), but the *observation* is
a vector of accounts sampled over ~300 ms: `reserve_a` at slot N, the
vault at N+1, the counterparty DEX at N+2. Cross-DEX cycles priced on
mixed-vintage state **never coexisted** — a second phantom generator,
independent of A1.

Partial mitigation exists: `preblock_touched`, `confirmed_at`,
`price_updated_at`, `stale_ttl` track vintage per pool — but the *graph
builder still assembles edges across vintages*. A complete fix prices the
joint-freshness of the whole cycle, not each pool separately.

### A4. Competition saturation — **unmeasurable until canary**

Solana MEV is the most crowded retail-accessible arena: searchers run Jito
bundles, co-located infrastructure, and faster leader access. Our replay
models **no adversary** — every detected cycle is assumed won. Realized
win-rate is the binding constraint and it is unknowable from tape data.
This is not fixable by engineering; it is measured by the canary gate in
`VIABILITY.md` (≥50 TXs, landing ≥70 %, real-vs-modeled PnL ratio).

---

## B — Model blockers (our math — the fixable core)

### B1. Linear objective ⇒ bang-bang sizing — **FATAL-BY-CONSTRUCTION, fixable**

`arb-solver` maximizes a *linear* objective `Σ(α−β)·q` subject to
`q ≤ depth`. A linear program constrained by a bound always chooses the
bound: **the MILP's optimum is mathematically guaranteed to be `q = depth`
— exactly the size where AMM slippage is maximal.** The gate then rejects
it (`AMM_SLIPPAGE_TOO_HIGH`), every time.

The slippage cost exists in the codebase — `arb-gate` models
`impact_k·√(Q/depth)` — but it lives **downstream of the solver**, as a
binary reject, never inside the objective. So the solver systematically
proposes the worst executable size on every cycle.

This is the single most important defect found in the entire campaign: it
is not that edges were absent, it is that **the optimizer was structurally
incapable of proposing an executable size**. Fixes, in order of rigor:

| Fix | Cost | Note |
|---|---|---|
| Post-solve resize `q* = argmax PnL_gate(q)` on the selected cycle | Small | Solver stays linear; gate model becomes the sizing oracle |
| Piecewise-linear slippage in the MILP (extra binary vars) | Medium | Keeps everything inside one solve; ~2-3 PWL segments per edge suffice |
| Two-pass: solve → gate-reject → exclude cycle → re-solve | Medium | Also fixes B2 as a side effect |

### B2. No runner-up retry — **starves the executable set**

`hot_loop.rs` iterates `for selected in &result.cycles` — but
`cycles_selected=1` in every observed tick (`max_simultaneous_cycles=4` is
a cap, not a target). A `NOGO` goes to the next *tick*, never to the next
*candidate*. With 5–64 oracle candidates per tick, the gate stack only
ever examines the single argmax — the same phantom, repeatedly.

Fix: walk the top-K oracle candidates through gates per tick (cheap —
gates are μs), or the two-pass re-solve above. Also the measurement fix:
**gate-accept rate is currently unmeasurable** because the sample is
biased toward the argmax.

### B3. Replay has no adversary and no physics — **inflates everything**

The Optuna holdout number (2,176 SOL) replays a tape where: every
gate-accepted cycle "executes" at modeled slippage, no competitor
consumes edges first, landing never fails, reverts cost nothing, and the
decimals/liquidity plumbing is perfect. It is an upper bound of an upper
bound — honest as a *ranking* of parameters, meaningless as a *forecast*.

Fix: adversary/landing discount model (survival probability per cycle ×
landing rate × net-of-revert margin). Cannot be calibrated without canary
data — chicken-and-egg with A4; resolve by paying for ~50 real TXs.

### B4. Single-regime calibration — **open**

60 k slots ≈ one 6–7 h session. Holdout was temporally adjacent (same
regime) *and* served to pick between two candidates (mild selection bias).
Second tape from a different day is a ~zero-compute test already scripted
— gate 1 in `VIABILITY.md`.

---

## C — Economic blockers

### C1. State observability is metered — **real cost center**

`getMultipleAccounts` = **420 credits/call**, the priciest method the
system uses. Mint discovery is a treadmill (thousands of new pump.fun
mints/day); before `bc08013` the decimals oracle re-fetched the universe
per restart → ~29 M credits < 24 h. The store fixes re-fetch; it does not
fix **new-mint churn** (~1–2 k calls/day ≈ 0.5–1 M credits/day) nor the
fork datasource's lazy fetch (every cloned account = 1 call).

Design fix already specified (not implemented): scope decimals fetches to
mints of *candidate* pools (raw-depth pre-filter) instead of the whole
discovered universe — ~10–50× reduction.

### C2. Per-attempt cost floor — **size-dependent**

Each submission costs base fee + Jito tip (+ priority fee) and risks a
revert (fee burned, ~5 000 lamports + tip). Tip share is calibrated at
58 % of *modeled* margin — if margins are phantom-inflated, real tips
overpay on real small margins. Unknown until B3 is calibrated; bounded by
`simulate_before_send` fail-closed (simulated reverts never send).

### C3. Edge-cost asymmetry — **the quiet one**

Ingestion (Geyser stream) is ~free per byte; *execution-state* reads
(decimals, vault fetches, simulate calls) are metered per call. The system
spends its budget in proportion to how much of the universe it *watches*,
not how much it *trades* — C1 scaled by ambition. Every scope widening
(more DEXs, more pools) multiplies the cost center before adding one
centime of edge.

---

## D — Engineering debt (fixable — listed for completeness)

| Item | Status |
|---|---|
| Binary without `--features solana` → no signed TX possible | Fixed (rebuild; now in RUNBOOK checklist §5) |
| Decimals no persistence → re-fetch storm | Fixed `bc08013` |
| No generic `submission.rpc` path → fork needs a shim | Open — small adapter |
| Surfpool synthetic blockhash / `skipPreflight` | Worked around (shim); irrelevant to Jito prod path |
| Orphan prod bot armed by late secrets | Mitigated — RUNBOOK §3 kill+verify is now mandatory |
| `arb_gp` invalid without torch | Documented — install before use or drop |
| Decimals scoping to candidates | Open — the real credit fix (see C1) |
| Joint-freshness cycle gate (A3) | Open — design |

---

## ¬B — NOT blockers (do not waste effort here)

- **1,500+ gate rejections** — the safety system working as designed. A
  blocker would be phantom cycles *passing*. Fail-closed held on 100 % of
  real traffic.
- **Fork quirks** (synthetic blockhash, no `surfnet_*`, fork leaders) —
  PoC scaffolding quirks, none on the production path.
- **Edge 401** — quota management, not a design flaw (post-`bc08013`).
- **The 2,176 SOL being "too high"** — it is a modeled bound doing its job
  as a ranking metric; the error would be treating it as a forecast.

---

## The hierarchy — what actually decides the project

Ordered by fatality (what kills the project even if everything else is
perfect):

| # | Blocker | Class | Why it ranks here | Resolution |
|---|---|---|---|---|
| 1 | **A1+A4** — adversarial selection + competition win-rate | Physics | If real win-rate ≈ 0 for our latency class, nothing below matters | Canary only (~50 real TXs) — gate 4 |
| 2 | **B1** — solver sizes at depth | Model | Made the PoC unable to *test* execution at all; also corrupts the replay (modeled PnL assumes the same naive size) | Post-solve resize or PWL slippage — days, then re-replay |
| 3 | **B3** — replay has no adversary/physics | Model | Decides whether 2,176 means anything vs. counts phantom executions | Discount model + canary calibration |
| 4 | **B2** — no runner-up retry | Model | Cheap; also unlocks the gate-accept-rate measurement that disambiguates A-vs-B | Top-K gate walk — hours |
| 5 | **C1** — metered state observability | Economics | Burns money before any trade; scales with ambition, not profit | Decimals scoping — days |
| 6 | **B4** — single regime | Model | Second tape is ~free and already scripted | Gate 1 |

Everything in D is days; B is weeks of design; A is physics — price it,
don't fight it.

## What changes the answer — cheap before expensive

Three replay experiments (all offline, ~zero cost, `src/bin/replay.rs`)
separate hypothesis A (edges fake — market is clean, oracle is noise)
from hypothesis B (edges real — sizing naive):

1. **Persistence test**: do rejected candidates persist across ticks?
   Phantoms persist (nobody can take them); real edges die in ~1 slot.
2. **Gate-accept rate on a second-regime tape**: ≥ ~5 % of ticks with a
   gate-passing cycle → executable windows exist.
3. **Slippage-limited resize**: recompute PnL at `q* = argmax gate-PnL(q)`
  instead of `q=depth` — if resized PnL stays positive on a meaningful
  fraction of candidates, B is true and B1 is the whole game.

Then, and only then, the gates in `VIABILITY.md` sequence spending:
fixed solver → fork-landed arb TX → 50-TX canary → hardware.

---

## Appendix — External tooling for phantom-vs-real liquidity

> **Fully audited 2026-11-06 — see [`EXTERNAL_REPOS_AUDIT.md`](EXTERNAL_REPOS_AUDIT.md)**
> for the complete source-level audit (9-agent parallel review, repos read at
> commit level). Key findings: solroute's exact-quote layer is vendorable (MIT)
> but its PumpSwap path is dead code and its Orca dep is non-commercial-licensed;
> `solana-clmm-raydium = "0.3"` is deployable today with litesvm-verified math;
> `wp-solana-amm-math` has trader-favorable fee bugs — skip. The table below is
> the summary; the audit doc is authoritative.

Owner-curated GitHub leads (unvetted — evaluate before trusting). Read in
conjunction with §A (physics): **the phantom taxonomy splits by venue
type**, and most of these tools target the *order-book* branch:

| Phantom class | Venue | Examples | Relevance to us |
|---|---|---|---|
| Spoofing / layering / order flicker | **CLOBs** — OpenBook, Phoenix, Drift | Orders placed to fake depth, cancelled pre-fill | Low for our covered DEXs (all AMMs); relevant only if a CLOB leg is ever added |
| Wash volume / coordinated wallets | Any | dec-clust, AtlasGhostAI/ghost | Medium — flags *tokens* whose depth is synthetic (pump.fun rugs feeding phantom pools) |
| **Depth non-exécutable** | **AMMs** — Raydium, Orca, Meteora, PumpSwap | Spot margin that no finite size can capture | **Our dominant phantom** — addressed by B1 fix, not by these tools |
| Stale / mixed-vintage state | Cross-DEX | — | Our second phantom — addressed by staleness gates (A3) |

| Repo | Verified on repo | Fit |
|---|---|---|
| **anshuman008/solana-dex-aggregator (solroute)** | **Rust, MIT — exact executable-quote engine across 7 DEXs + 3 bonding curves, computed from raw account bytes, benchmarked vs Jupiter to the unit (median +0.0 bps)** | **The B1 building block** — lift its quote layer for `PnL_exact(q)` in post-solve resize + gate |
| **ACNoonan/solana-clmm-raydium** | crates.io crate, MIT/Apache — Raydium CLMM swap math extracted byte-for-byte from the program; 17 mainnet swaps replayed byte-exact, proptest invariants | Deployable today (`cargo add`); ground-truth for the CLMM leg |
| RachitSrivastava12/dec-clust | Real-time coordinated-wallet clusters (fan-out funding, synced buys), Node+Helius | Concept useful as token prefilter; needs Helius infra — heavy |
| ceilteach6/Solana-drift-orderbook-watcher | Python/driftpy, GPLv3 — Drift perps DLOB watcher (layering, flicker) | CLOB-perp only; only if a Drift leg is ever added |
| belivenn/openbook-cli | TS CLI fetching OpenBook/Serum books | Manual inspection tool |
| godmodegalactus/openbook-v2-simulation | Local-cluster MM simulation harness | Test scaffolding only |
| AtlasGhostAI/ghost | Wallet *trade-history* analytics site (Helius + Jupiter prices) | **Not** the liquidity/wash checker assumed — low fit |
| Bulls-Dev/Solana-MM-Ghost-Engine | **Market-manipulation toolkit** — fake organic volume, stealth accumulation, tracker evasion | Adversary reference for understanding how fake liquidity is manufactured — **never run or integrate** |
| openbook-dex/openbook-v2 | Canonical CLOB program | Only for a future CLOB leg |
| wp-solana-amm-math | crates.io only (GitHub repo 404) — primitives OK but **trader-favorable fee deviations** (understates ~0.33%) | **Skip** — would manufacture phantom edges |

Usage note: combine on-chain book reading (OpenBook / Phoenix / Drift)
with Surfpool simulation to test what is *actually* executable — the same
pattern as our own disambiguation plan (§"What changes the answer"), but
at the order-book layer. For the AMM universe we cover, the decisive
tools remain the integral-price computation (B1) and the persistence test
— no external repo replaces those.
