# Engineer Briefing — Canonical Onboarding Reference

> **STATUS UPDATE `2026-12-03` (`main @ ed333e0` — SUPERSEDES NOVEMBER 2026 SPRINT SCOPE):**
> The weekend tasks below (**Task A** `AccountStore` raw bytes, **Task B** `arb-quote-exact` 5-venue integer quoters + `63/63` fixtures, and **Task C** `argmax_unimodal_int` concave resizing + E2E latency/Monte Carlo/Quant+ALT verification) are **100% COMPLETED AND CERTIFIED** (`824 passed / 0 failed` under `--features solana`, `795 / 0` default, `12/12` `quant_math_alt_audit`, `0` `rustc` warnings).
> For current architecture, mathematics, and zero-risk Test A/B/C qualification, start here:
> - Overview & invariants: [`../README.md`](../README.md)
> - Latest 5-Axis Quant & Triple-ALT Spec (`ed333e0` / `62f5526`): [`QUANT_AUDIT_AND_ALT_SPEC_2026-12-03.md`](QUANT_AUDIT_AND_ALT_SPEC_2026-12-03.md)
> - Release ledger: [`../CHANGELOG.md`](../CHANGELOG.md)
> - Linux Colocation Test A/B/C Playbook: [`REAL_WORLD_TEST_PLAYBOOK.md`](REAL_WORLD_TEST_PLAYBOOK.md)
>
> *Historical 2026-11-06 engineering brief preserved below for design provenance.*

> **HISTORICAL UPDATE 2026-11-06 (evening).** Since this doc was written: the OKX
> router is **dead on mainnet** → replaced by `crates/arb-executor/src/dex_cpi/`
> (direct per-venue CPI, **all 5 venues swap-proven on Surfpool fork**, full
> borrow→swap→swap→repay cycle landed `5ZMiTZtFJ…`). Task A is largely done
> (raw `pool_data` flows `AccountStore` → `PoolInfo` → `DexRouterSwapAccounts`).
> **Remaining deliverable unchanged**: Task C (exact-quote resize — the B1
> wall) and §5 disambiguation (replay `--exact` on holdout in progress —
> that IS experiment §5.2). Do NOT touch the dex_cpi layer — it is
> fork-verified; work above it.

**Audience:** engineers joining to work on the Solana atomic-arbitrage engine.
**Read first:** this file, then `BLOCKERS.md`, then `EXTERNAL_REPOS_AUDIT.md`.
**Repo:** `matrixcube-1/solana-arb` (private) · Rust workspace · HEAD `main`.
**Golden rule:** this is **NOT a refactor**. The architecture is proven stage-by-stage; the deliverable is surgical: **exact executable quotes + sane sizing + disambiguation evidence**. Do not rewrite what already works.

---

## 1. What the system is

Closed-path atomic arbitrage on Solana: detect SOL→…→SOL cycles across AMMs (Raydium V4/CLMM/CPMM, Orca Whirlpool, Meteora DLMM, PumpSwap), size them with a MILP solver (HiGHS), gate them fail-closed, compile a versioned TX (with ALT), submit via BlockRazor (primary) / Jito (fallback).

```
Geyser eRPC (raw account bytes, slot-locked)
   → arb-dex-parsers  (crates/arb-dex-parsers/src/{raydium_v4,raydium_clmm,raydium_cpmm,orca_whirlpool,meteora_dlmm,pumpswap,tick_array}.rs)
   → SnapshotService  (crates/arb-graph/src/snapshot.rs — normalized reserves, decimals store)
   → graph W-build    (crates/arb-graph/src/lib.rs:301-341 — f64 log_rate per edge)
   → HiGHS MILP       (crates/arb-solver/src/lib.rs)
   → gates + hot loop (src/hot_loop.rs — staleness, decimals, slippage, ALT planning, TX compile)
   → executors        (crates/arb-executor/*, src/blockrazor.rs, Jito shim)
```

## 2. Proven state (do not re-verify, do not refactor)

| Stage | Evidence |
|---|---|
| Geyser ingestion live | ~2 488 subscribed accounts, 98k vault balances applied |
| Detection | 5–64 MILP candidates/tick, ~3 ms solve |
| Gates | 1 500+ rejections — all *correct* (real slippage > 50 bps) |
| Fork simulate + landing | lamport-exact, Surfpool PoC (`docs/SURFPOOL_POC.md`) |
| Signed TX | works **only** with `cargo build --release --features solana` (stub otherwise) |
| Persistent decimals | `decimals_store.tsv` + tests (`bc08013`) — 420 credits/call avoided |

## 3. The three walls (the actual deliverable)

1. **B1 — solver sizes to `q = depth` by construction.** `arb-solver/src/lib.rs:81-99`: objective is linear `net_rate = α − β` with `bounds(0..=depth)` → optimum is *mathematically guaranteed* at max depth = max slippage = gate rejection. Fix = executable-quote-driven sizing (§4).
2. **Phantom vs real — unproven.** All gate rejections were correct; we never proved a single edge executable. Fix = the three ~0€ replay experiments (§5).
3. **Win-rate — unmeasurable at the keyboard.** Only a real canary (~50 TX) answers this. NOT a weekend item — gate it behind 1+2.

## 4. Sprint scope — Task by task

### Task A — aux-account store + raw bytes (half day)

Exact quotes need aux accounts (AmmConfig, tick arrays, bin arrays) that **already stream over Geyser and are dropped** as `ParserFailed` — owner-filtered subscription, no memcmp filter (`src/grpc_stream.rs:117-124`); raw pool bytes are parsed then discarded (`grpc_stream.rs:455`).

- Retain raw pool bytes: add `Option<Arc<Vec<u8>>>` to `PoolUpdate` (`crates/arb-network/src/pool_update.rs`) or a side channel (pattern: `vault_feed.data_tx`, `grpc_stream.rs:367-393`).
- New `AuxStore` (~150 LOC): `HashMap<Pubkey,(Vec<u8>,u64)>`, slot-guarded upsert. Capture every streamed account that fails pool parsing. Zero new subscriptions.
- Reference impl to mirror: `solroute/crates/engine/src/account_store.rs:33-54`.

### Task B — `crates/arb-quote-exact` (1–2 days)

Cargo deps (compatible with our `solana-sdk 2.2.2` tree — solroute uses 3.x, **never git-dep it**):

```toml
solana-pubkey       = "2.4"      # already in our lock
borsh               = "1.6"
serde               = { workspace = true }
uint                = "0.10"
solana-clmm-raydium = "=0.3"     # MIT/Apache, litesvm-verified vs real program binary
orca_whirlpools_core = "=1.0.4"  # LAST Apache-2.0 release — ≥1.0.5 is non-commercial, DO NOT float
```

Vendor (MIT, keep attribution headers, upstream commit `7e058f5`) from `anshuman008/solana-dex-aggregator` — **only the exact paths**:

```rust
// crates/raydium-clmm/src/quote.rs  (~700 L) + tick_arrays.rs + pool structs
quote_exact_in(&RaydiumCLMMPool, fee_rate: u32, amount_in: u64,
    zero_for_one: bool, get_tick_array: &mut FnMut(i32) -> Option<ClmmTickArray>) -> Option<u64>

// crates/meteora-dlmm/src/quote.rs  (~800 L) + param structs from lib.rs
quote_exact_in(&MeteoraDLMMPool, amount_in, swap_for_y: bool,
    get_bin_array: &mut FnMut(i32) -> Option<BinArray>) -> Option<u64>
```

Orca: vendored `WhirlpoolPool`/`TickArray` borsh structs + `pool_to_facade` glue (~200 L from `orca-whirlpool/src/lib.rs:51-211`), call `swap_quote_by_input_token` directly.

| Venue | Source of exact math | Notes |
|---|---|---|
| Raydium CLMM | solroute `quote.rs` **or** `solana-clmm-raydium` crate | crate = strongest verification; **lacks** fee_on/dynamic-fee/limit-orders → detect pool flags, skip those pools |
| Meteora DLMM | solroute `quote.rs` (dlmm-sdk port) | license: Meteora `commons` has NO LICENSE — solroute file carries MIT port attribution; flag for review |
| Orca Whirlpool | `orca_whirlpools_core =1.0.4` | pass real TransferFee args; no oracle → adaptive pools reject (fail-closed, fine) |
| Raydium V4 | vendored `constant_product_swap` **+ patch**: reserves = `vault − need_take_pnl`, use `swap_fee_*` not `trade_fee_*`, integer fee path | their impl overquotes; our `PoolReserves` fields exist |
| Raydium CPMM | **port from `raydium-io/raydium-cp-swap` program source (Apache-2.0)** — `curve/calculator.rs` | ABSENT from solroute; subtract `protocol_fees_*`/`fund_fees_*`/`creator_fees_*` from vaults; fee in AmmConfig |
| PumpSwap | **keep ours** (vault-CP @25 bps + real `FeeConfig` via `pfeeUxB6jke…`) | solroute's path is **dead code** — `bonding_curve` never populated |

Expose one trait: `fn quote_exact_in(&self, amount_in: u64, dir: SwapDirection, aux: &dyn AuxProvider) -> Option<u64>` with `steps`/`arrays_consumed` metadata.

### Task C — post-selection resize (the B1 fix, half day)

After `solve_mip_with_timeout` returns cycles in `src/hot_loop.rs`:

```rust
for cycle in selected_cycles {          // MILP still picks with cheap f64 model
    let pnl = |q: u64| -> Option<i64> {  // exact chain: out_i → in_{i+1}
        legs.iter().fold(Some(q), |amt, leg| amt.and_then(|a| leg.quote_exact(a)))
            .map(|out| out as i64 - q as i64 - cycle.fixed_costs())
    };
    // PnL(q) is concave → golden-section search, ~15 evals, <0.2 ms/cycle
    let q_star = argmax_concave(pnl, 0, min(vault_cap, tx_array_budget, alt_budget));
    if pnl(q_star)? <= min_net { runner_up(cycle); continue; }
    submit(cycle.resize(q_star));
}
```

- `tx_array_budget`: cap `q` so traversal needs ≤ the N arrays the TX actually carries (solroute quotes up to 10/8 but ships only 3 — **do not copy that bug**).
- **Runner-up retry** (was B4): on gate reject, iterate next MILP candidates — trivial loop, big coverage gain.
- Keep f64 math for the 800-edge W-build; exact math only on selected candidates (~3 ms budget holds).

### Task D — verification harness (parallel, half–1 day)

Replicate the Meteora `commons` / solana-clmm-raydium pattern **before trusting any vendored path**: litesvm (or Surfpool) + real program `.so` + N mainnet fixtures per venue (≥2 fee tiers, both directions, exact-in AND exact-out) → `assert quote == on-chain delta`. Golden vectors via official SDK runs where needed (GPL TS = test-only, never ported code).

## 5. Disambiguation experiments (~0 €, run on replay, deliver the answer)

1. **Persistence test** — for every detected cycle, log how many slots it survives. Real edges die in ~1 slot (competition); phantoms persist. Histogram decides oracle-vs-selection.
2. **Gate-accept rate on a second tape** — pull a new Substreams day; if exact-quote sizing lifts acceptance from ~0 % toward ≥5 %, hypothesis B (real edge, naive sizing) wins.
3. **Resize sweep** — for the dominant rejected cycles, compute `q*`; report how many cycles have ANY profitable size vs none.

Deliver: a one-page verdict appended to `docs/VIABILITY.md`.

## 6. Traps — do NOT do these

- ❌ `git dep` solroute — drags incompatible `solana-*` 3.x tree (`Pubkey` 3.x ≠ our 2.x)
- ❌ `orca_whirlpools_core ≥ 1.0.5` — Orca non-commercial license, names "crypto trading" (solroute's own 2.1.0 dep is unusable for us)
- ❌ Port anything from `raydium-sdk-V2` (TS) — **GPL-3.0**; use Apache-2.0 program sources
- ❌ Trust solroute `calculate_output`/`calculate_output_live` (non-`_ex`) — approximations, incl. hardcoded 25 bps; only `quote_exact_in` internals are exact
- ❌ Treat missing tick/bin arrays as zero liquidity — solroute returns *partial* output; track `steps` and fail-closed if coverage is incomplete
- ❌ Let quote array-budget exceed TX array-budget (their quote traverses 10/8, TX carries 3)
- ❌ Re-fetch aux accounts over RPC — they already stream; capture, don't resubscribe (420 credits/`getMultipleAccounts`)
- ❌ Build without `--features solana` — silent stub, no signed TX
- ❌ Skip TDD — house rule: Red → Green → Refactor; tests already exist as templates
- ❌ Skip `sqrt_price_limit`/degenerate-input validation — vendored libs `assert!`/`panic` (upstream parity)

## 7. Success criteria (measurable, end of weekend)

- [ ] `arb-quote-exact` compiles in workspace, `cargo test` green — incl. ≥1 litesvm/replay fixture per exact venue
- [ ] For a logged rejected candidate set, `q* = argmax PnL_exact(q)` produces a positive-PnL size on ≥1 cycle OR proves none exists (both are answers)
- [ ] Runner-up retry wired: rejected argmax → next candidates evaluated
- [ ] Persistence + gate-accept reports committed under `calibration/` output
- [ ] Zero regression: `cargo test -p arb-graph -p arb-config` still green (104+34 baseline)
- [ ] `docs/VIABILITY.md` verdict appended — go/no-go for canary decided on evidence

## 8. Environment

- Host: provision fresh Ubuntu 24.04 (old server destroyed) — bootstrap: `RUNBOOK.md` §4b "Cold-host bootstrap" (restic restore of data + secrets, then clone + `cargo build --release --features solana`, ~90 s build).
- Secrets: names only in RUNBOOK §2; values in `/home/ubuntu/secrets.env` (restored from snapshot) — **never commit**.
- Edge credits: eRPC `getMultipleAccounts` = 420 credits/call — the decimals store exists precisely to avoid this sink; do not bypass it.
- Kill-first habit on ANY server session: RUNBOOK §3 (orphaned process once burned 29 M credits).

## 9. Doc map

`RUNBOOK.md` ops + bootstrap · `BLOCKERS.md` the three walls ranked by fatality · `EXTERNAL_REPOS_AUDIT.md` full source-level repo audit (this briefing's evidence base) · `VIABILITY.md` spend/no-spend gates · `SURFPOOL_POC.md` fork reproduction · `2026-11-06_INCIDENT_REPORT.md` what already broke · `calibration/OPTUNA_PLAYBOOK.md` replay/calibration infra.
