# External Repositories Audit — Phantom-vs-Real Quote Math

**Status:** completed source-level audit (9 parallel agents, repos cloned and read at commit level, not README level).
**Date:** 2026-11-06.
**Purpose:** identify which external code can give the engine *exact executable quotes* `PnL_exact(q)` — the building block for blocker **B1** (bang-bang sizing) and **A2** (spot ≠ executable) in `BLOCKERS.md` — and which repos are documentation-only.

Read with `BLOCKERS.md`, `VIABILITY.md`, `RUNBOOK.md`.

---

## 1. Decision table — what to actually use

| Repo | What it is (verified) | Verdict |
|---|---|---|
| `ACNoonan/solana-clmm-raydium` v0.3.0 | crates.io crate, MIT/Apache — Raydium CLMM math extracted byte-for-byte, **litesvm differential test vs real program binary**, 17 mainnet replay fixtures | **CARGO DEP** (`= "0.3"`) for classic CLMM legs |
| `orca-so/whirlpools` → `orca_whirlpools_core` | Official Orca pure-math Rust core (zero solana deps) | **CARGO DEP `=1.0.4`** — last Apache-2.0 version. ≥1.0.5 = non-commercial license, see §6 |
| `anshuman008/solana-dex-aggregator` (solroute) | MIT Rust engine, exact ports for CLMM/DLMM/DBC + pump.fun/bonk curves | **VENDOR** the `quote::quote_exact_in` files into `crates/arb-quote-exact` — NOT a git dep |
| `MeteoraAg/dlmm-sdk` → `commons` | Official Rust quote mirror for the **closed-source** DLMM program + shipped `lb_clmm_prod.so` + fixtures + diff-test harness | **REFERENCE-TO-PORT** (Rust) — only exact DLMM source that exists; no LICENSE file (see §6) |
| `raydium-io/raydium-clmm` / `-cp-swap` / `-amm` program repos | Canonical on-chain math, **Apache-2.0** | **PORT SOURCE** for CPMM + current-CLMM features (fee_on, dynamic fee, limit orders) |
| `wp-solana-amm-math` | crates.io only (GitHub repo 404), MIT/Apache — primitives with **trader-favorable fee bugs** | **SKIP** — understates fees ~0.33% → manufactures phantom edges |
| `raydium-io/raydium-sdk-V2` | TypeScript quote SDK | **GPL-3.0 — cross-check only**, never port into proprietary engine |
| `ceilteach6/…drift-orderbook-watcher` | Python/driftpy GPLv3 L2 watcher, 5 heuristics @1Hz | **Doc-only** — CLOB class, not AMM; borrow the aggregator pattern if Drift legs ever added |
| `openbook-dex/openbook-v2` | Canonical Solana CLOB, **native L3** (per-order owner/id/timestamp + Fill/Out events) | **Doc-only now** — the venue to use if CLOB legs are ever added |
| `RachitSrivastava12/dec-clust` | Real wallet-cluster detection algo (~500 portable lines) on a costly full-block feed | **Borrow algorithm later** — after cheap static checks |
| `AtlasGhostAI/ghost` | Wallet PnL analytics + small `/api/coin` check (DexScreener+RPC) | **Copy the ~100-line recipe**, don't call the service |
| `Bulls-Dev/Solana-MM-Ghost-Engine` | TS market-manipulation toolkit (non-functional as published) | **Adversary reference only — never run/integrate**; fingerprints cataloged §7 |
| `godmodegalactus/openbook-v2-simulation` | Local-cluster OBv2 load sim, real fills + event queue | Conditional: foundation for a labeled CLOB-phantom replay harness |
| `belivenn/openbook-cli` | TS CLI, serum L2 reads | Skip |

---

## 2. solroute — full audit (the B1 building block)

Audited @ `7e058f5`. MIT license, Rust 2024 workspace (11 crates), solana-sdk **3.x**, 45★, single maintainer, last push 2026-07-30. Not published to crates.io.

### 2.1 Coverage matrix — verified from code

| Venue | solroute quote path | Fidelity | Our parser |
|---|---|---|---|
| Raydium AMM V4 | `constant_product_swap` on **live vault balances** | near-exact — misses `need_take_pnl` subtraction, uses `trade_fee_*` not `swap_fee_*`, f64 fee truncation | `raydium_v4` |
| Raydium CLMM | `quote::quote_exact_in` — U256/U512 tick traversal, AmmConfig fee @offset 47, bitmap walk | **exact-class port** (≤10 arrays, no bitmap-ext) | `raydium_clmm` |
| Raydium CPMM | — | **absent** | `raydium_cpmm` (we cover, they don't) |
| Orca Whirlpool | delegates to official `orca_whirlpools_core::swap_quote_by_input_token` 2.1.0 | **exact** (no transfer-fee args, no oracle → adaptive pools reject) | `orca_whirlpool` |
| Meteora DLMM | `quote::quote_exact_in` — bin traversal, base+variable fee, limit orders, bitmap | **exact-class port** of dlmm-sdk (≤8 arrays, no Clock decay) | `meteora_dlmm` |
| Meteora DAMM V1 | vault-share reserves + real stableswap Newton | near-exact (needs **8 aux accounts**) | not covered by us |
| Meteora DAMM V2 | linear `sqrt_price²` quote | **approximate stub** | not covered by us |
| **PumpSwap AMM** | `calculate_output` → requires `bonding_curve` field that is **never populated** (`#[borsh(skip)]`, loader never sets it) | **DEAD CODE — always errors** despite `check_swappable = true` | `pumpswap` — **ours stays the only working math** (vault-CP + real FeeConfig) |
| pump.fun BC | virtual-reserve CP, 95+30bps, ceil fee | near-exact | (our curve work) |
| bonk.fun LaunchLab | virtual+real CP, tiered fee, `status==Fund` | near-exact | not covered |
| Meteora DBC | 20-segment sqrt curve + linear/exp fee scheduler + dynamic fee | near-exact port | not covered |

### 2.2 Structural traps found in solroute (do NOT copy blindly)

1. **Quote-exec array mismatch**: quotes traverse up to 10 (CLMM) / 8 (DLMM) arrays but the built swap ix carries only 3 → a large swap is quoted on liquidity the TX cannot reach. **Our resize must bound `q` to what the TX can actually pass.**
2. **Missing aux array → partial output, not error** (CLMM `quote.rs:536`, DLMM `quote.rs:553`): traversal ends early, returns lower bound. Silent under-quote — acceptable for sizing, must be detected (flag `steps`/`arrays_consumed`).
3. **`calculate_output` / `calculate_output_live` (non-`_ex`) fallbacks are single-price approximations** for CLMM/DLMM/Whirlpool/DAMM (incl. a hardcoded 25 bps fee). Only the `calculate_output_live_ex` internals are exact — **vendor only the exact paths.**
4. **Stale-state gating exists only for DLMM** (array-vs-pool slot check). CLMM/Orca quote on arbitrarily old tick arrays — our existing freshness gates must wrap every exact call.
5. Raydium V4: ignores `need_take_pnl` (on-chain reserves = `vault − need_take_pnl`), wrong fee field, f64 fee truncation — **patch if vendored**.
6. Whirlpool: Token-2022 transfer fees ignored (`swap_quote_by_input_token(.., None, None)`); adaptive-fee pools unquotable without oracle.
7. No committed quote-vs-onchain-fill replay dataset — the "Jupiter ±0.0 bps" claims are README-level; verify ourselves via the diff-test approach (§5).

### 2.3 Public API shape (what we lift)

```rust
// Free functions — exactly the PnL_exact(q) primitive the solver needs:
raydium_clmm::quote::quote_exact_in(&RaydiumCLMMPool, fee_rate: u32,
    amount_in: u64, zero_for_one: bool,
    get_tick_array: &mut FnMut(i32)->Option<ClmmTickArray>) -> Option<u64>
meteora_dlmm::quote::quote_exact_in(&MeteoraDLMMPool, amount_in,
    swap_for_y: bool, get_bin_array: &mut FnMut(i32)->Option<BinArray>) -> Option<u64>
// Orca: swap_quote_by_input_token(WhirlpoolFacade, TickArrays, timestamp,
//                                 transfer_fee_a/b, slippage) — official crate
```

Pattern worth copying: `AccountDataProvider` trait (`pool_account_data(&Pubkey) -> Option<Vec<u8>>`) + `calculate_output_live_ex` — quote consumes **raw account bytes pulled by derived PDA**. Identical to our requirement.

### 2.4 Integration verdict — VENDOR, don't git-dep

- **git dep rejected**: drags a second Solana **3.x** tree (~150 crates incl. `solana-pubkey` 3.x — incompatible type vs our 2.x), unpublished, moving HEAD.
- **Vendor into `crates/arb-quote-exact`** (~4–6 days): the quote crates depend only on `solana-pubkey` + `borsh` + `serde` + `uint` (+`orca_whirlpools_core`). Everything they call exists in `solana-pubkey` **2.4**, already in our tree via `solana-sdk` 2.2.2. MIT→MIT, keep attribution headers + upstream commit ref.
- **Zero new subscriptions required**: our Geyser subscription is owner-filtered with no memcmp — AmmConfig / tick arrays / bin arrays / bitmap exts **already stream in and are dropped as `ParserFailed`**. Capture them into an aux-account store (~150 LOC, slot-guarded `HashMap<Pubkey,(Vec<u8>,u64)>`); retain raw pool bytes in `PoolUpdate` (dropped today at `grpc_stream.rs:455`).
- **Hot-loop budget**: re-quoting a 3–4 leg cycle at candidate `q` costs <0.2 ms (bounded ≤10 array walks). Keep the f64 approx for the 800-pool W-build; exact math on **selected candidates** only — this is also what fixes B1 (see §4).

### 2.5 Files to vendor

- `crates/raydium-clmm/src/quote.rs` + `tick_arrays.rs` + `RaydiumCLMMPool`/`RewardInfo` structs (~1,100 L)
- `crates/meteora-dlmm/src/quote.rs` + param structs from `lib.rs` (~800 L)
- Orca glue: `WhirlpoolPool`/`TickArray` structs + `pool_to_facade`/`derive_tick_array_pda` (~200 L) — call `orca_whirlpools_core` directly
- Skip: `Market` trait plumbing, `calculate_output*` fallbacks, pumpfun-amm AMM path (dead), DAMM (not in our universe), executor crates.

---

## 3. ACNoonan/solana-clmm-raydium — the CLMM ground truth

crates.io `solana-clmm-raydium = "0.3"` (pin exactly — `= "0.1"` lacks `compute_swap_full`). MIT OR Apache-2.0. Dep: `uint` only, `no_std`-clean integer math, zero allocs — trivially fits the 3 ms hot loop.

- **Verification strength (best in class)**: 17 mainnet swap fixtures (real `pool_b64` + `tick_arrays` bytes + observed in/out) replayed byte-exact, **plus a litesvm test running the actual deployed `raydium_clmm.so` binary asserting extracted math ≡ on-chain execution ≡ captured fills**. External audit doc present, findings closed in 0.2/0.3.
- **API**: `compute_swap_full(&SwapPool{sqrt_price_x64, liquidity, tick_current, tick_spacing, fee_rate_pips}, &[InitializedTick{tick, liquidity_net}] sorted, amount, limit, is_base_input, zero_for_one)` — needs a **flat sorted tick slice**, not accounts. Working `PoolState`/`TickArrayState` decoders in `tests/support/decode.rs` (vendorable, ~200 L).
- **Gaps we own**: tick-array data plane (fetch/decode/keep current); `fee_rate_pips` lives in **AmmConfig** (separate account — we already stream it); missing tick coverage = silently treated as empty space (on-chain would error) → bound `sqrt_price_limit` to fetched window or ensure bitmap-complete coverage; input validation skipped by lib (panics on degenerate inputs).
- **Coverage caveats**: all 17 fixtures = one pool, one fee tier, exact-in only; **no `fee_on`/dynamic-fee/limit-order branches** of the current Raydium program (post-upgrade features — new-feature pools will misquote; detect via pool flags and route to the solroute/ported path or skip).
- Young project (3 releases in 2 days) — pin `= "0.3"`, no float.

---

## 4. How exact quotes fix B1 (the sizing bug)

Today: `net_rate = α − β` linear, `q ∈ [0, depth]` → optimum guaranteed at `q = depth` (`arb-solver/src/lib.rs:81-99`), i.e. the size where slippage is maximal → 100% correct gate rejections.

With exact quotes:

```
for each MILP-selected cycle:
    legs' out(q) chained via protocol-exact math (out_i → in_{i+1})
    PnL_exact(q) is CONCAVE in q (CP/CLMM/DLMM all have decreasing marginal rate)
    q* = argmax_q PnL_exact(q)   ← golden-section / bisection on a concave fn, ~15 evals
    bound q ≤ min(vault-executable, TX-array-budget, ALT size)
    gate then VERIFIES rather than discovers failure
```

Two-stage design (matches agent consensus): **cheap f64 model for the 800-edge W-build / MILP input → exact protocol math for post-selection sizing and the final gate**. This converts the phantom problem from "solver proposes ghosts, gate rejects them" to "solver proposes, exact math sizes and kills ghosts before submission".

---

## 5. Verification harness — the litesvm diff-test pattern

Meteora `commons` ships the model: `artifacts/lb_clmm_prod.so` (real program binary) + mainnet account fixtures + `test_swap.rs` asserting `quote_exact_in` output **== actual swap vault deltas** under litesvm. solana-clmm-raydium does the same for Raydium CLMM.

For every vendored/ported quote path we should replicate:
1. Load real program `.so` into litesvm (or Surfpool fork).
2. Fixture = pool bytes + aux accounts + a real historical swap → assert our `quote_exact_in` == on-chain `amount_out`.
3. N fixtures per venue (≥2 fee tiers, both directions, exact-in AND exact-out — the gaps found in every existing repo).

This is strictly stronger than anything we have today and directly kills the "approximation silently wrong" class.

---

## 6. License map (legal review required before shipping)

| Component | License | Can we use in a proprietary commercial arb engine? |
|---|---|---|
| solroute code | MIT | Yes — keep attribution headers + commit ref |
| `solana-clmm-raydium` | MIT/Apache-2.0 | Yes |
| `orca_whirlpools_core =1.0.4` | **Apache-2.0** (last free version, 2025-02-21) | Yes — **classic whirlpools only** (no AdaptiveFeeInfo/OracleFacade) |
| `orca_whirlpools_core ≥1.0.5` (incl. solroute's 2.1.0 dep) | **Orca License — non-commercial**, clause names "cryptocurrency trading" | **NO without written consent** (ip@orca.so). → solroute's Orca layer must be replaced by =1.0.4 in our vendoring |
| Raydium SDK V2 (TS) | **GPL-3.0** | No code reuse. Cross-check/legibility only. Port from Apache-2.0 program repos instead |
| Raydium program repos (`raydium-clmm`, `cp-swap`, `amm`) | Apache-2.0 | Yes — canonical source for CPMM + new CLMM features |
| Meteora `commons` (dlmm-sdk) | **no LICENSE file** (all rights reserved de jure; docs officially direct integrators to it) | Get explicit Meteora confirmation before shipping; solroute's ported DLMM file carries an MIT attribution header (ported-from claim) — treat as encumbered until confirmed |
| drift-watcher | GPLv3 | No code. Concepts only |
| openbook-v2 | MIT except `programs/openbook-v2/src/instructions/**` (GPLv3, behind `enable-gpl` feature) | MIT-clean under `client`/`cpi` features — but do NOT use crates.io `openbook-v2` 0.1.0 (unofficial GPL artifact); git-dep on `openbook-v2-client` if ever needed |
| dec-clust | (repo: no license file observed) | Algorithm ideas only, reimplement |
| ghost (AtlasGhostAI) | site product, rate-limited | Copy the heuristic recipe, not the service |
| MM-Ghost-Engine | none stated | Adversary reference only |

---

## 7. Phantom-manufacture fingerprints (adversary-side catalog)

Source: Ghost-Engine code audit (non-functional as published, but representative of the volume-bot class) + dec-clust algorithm + ghost `/api/coin` recipe. Signals ranked by expected detection yield for our pool prefilter:

1. **Funding star topology** — many of a pool's traders first funded by one wallet in a short window (narrow SOL band, seconds apart); symmetric drain-back on teardown.
2. **Volume-per-unique-signer + new-wallet ratio** — manufactured volume = few fresh wallets doing outsized volume.
3. **Trade-size distribution** — truncated-uniform bands (e.g. 0.05–0.20 SOL), independent of price/balance; sells as fixed % of own position.
4. **Direction-ratio stationarity + cadence regularity** — ~60/40 buy ratio constant over windows, uniform inter-trade delays (10–30 s / 1–5 min), insensitive to volatility.
5. **ATA-at-first-trade rate** — fraction of traders whose first-ever tx creates the mint ATA + buys.
6. **Holder/authority statics** — mint+freeze authority retained; top-10 ex-pool concentration ≥50% (red) / ≥25% (warn); operator target ~70% supply.
7. **vol24/liquidity ≥ 100** (ghost's only wash heuristic), liq/mcap <5%, pool age <1 h.
8. **Uniform infra fingerprints** — identical CU price across "independent" traders, same tip account, deploy+first-buys in one bundle/slot.
9. CLOB analog (openbook-v2 EventHeap): fills where maker+taker map to a tiny OpenOrders-owner set; fixed-cadence cancel/replace symmetric around stale oracle.

**Recommended order** (from agent consensus):
- **Now**: ghost-style *static* checks per newly discovered mint — `getTokenLargestAccounts` + `getAccountInfo` (mint/freeze authority) + DexScreener (liq, vol24, age). ~1 day, near-zero infra, catches farmed-supply phantoms at pool-discovery time. Rate-limit cost trivial.
- **Later**: dec-clust-style dynamic cluster scoring (funding graph + synced buys) ported to Rust — only if static checks leave residual false positives; needs a tx stream we don't currently consume (~$300+/mo infra) — do NOT adopt their implementation (full-block parsing, slot-skip under load, 30-min memory TTL, thresholds tuned above real bundle sizes, leaked API keys in repo).

---

## 8. CLOB-side repos — relevance boundary

Our phantom taxonomy is AMM-native (non-executable depth, stale state, adverse selection, JIT liquidity). CLOB phantoms (spoofing, layering, flicker, wash fills) are a **different branch** — these repos matter only if CLOB legs are added:

- **openbook-v2**: the canonical venue. Native L3 data (per-order `owner`, `client_order_id`, `timestamp`, `time_in_force`; `EventHeap` ring of 600 Fill/Out events with maker/taker pubkeys) makes *true* spoof/wash detection feasible — unlike L2 aggregates. Zero-copy `#[account(zero_copy)]` layouts fit a Rust hot loop. `openbook-v2-client` crate (repo-local, unpublished) provides WS streaming + a `jupiter_amm_interface::Amm` impl — same quote-interface family as our AMMs. Anchor 0.29/solana 1.17 pins → toolchain clash risk.
- **drift-watcher**: heuristic-grade L2 detection at ~1 Hz (can't see sub-second flicker or cancel-vs-fill), uncalibrated thresholds, GPLv3. Worth borrowing: `RiskAggregator` pattern (noisy-OR over detectors → EMA → hysteresis alert/clear) for our own detector layer.
- **openbook-v2-simulation**: real OBv2 markets + quote traffic + crank on local cluster — foundation for a *labeled* phantom-replay harness; needs a rewrite of `market_maker.rs` quote generation + dep upgrades (solana 1.14, bit-rot).
- **openbook-cli**: owner-check → serum-SDK L2 snapshot pattern only; no OBv2 support.

---

## 9. State inputs — what exact quotes need vs what we have

| Input | Status today | Cost |
|---|---|---|
| Raw pool account bytes | received, **dropped** at `grpc_stream.rs:455` | ~50 L — retain in `PoolUpdate` or side channel |
| CLMM `AmmConfig` (fee @47) | **already streams** (owner-filtered), dropped as ParserFailed | aux store only |
| CLMM tick arrays | streamed + parsed to `(tick, liquidity_net)` | zero — or store raw for `ClmmTickArray` |
| DLMM bin arrays | **streamed today, dropped** (discriminator fails) | aux store; PDA `["bin_array", pool, idx:i64le]` |
| DLMM `v_parameters`, `collect_fee_mode`, `activation_point` | in raw pool bytes; our parser extracts only active_id/bin_step | zero once raw stored |
| Orca tick arrays (raw 9,988 B, need `liquidity_gross`+`fee_growth`) | streamed; we parse to `(tick,liqnet)` only | store raw bytes |
| Orca oracle (adaptive fee) | not fetched | optional — without it adaptive pools fail-closed (safe) |
| Meteora `BinArrayBitmapExtension` (12,488 B) | streamed, dropped | optional (±512 array bound, same as upstream) |
| Vault balances | `VaultTracker` wired | none |
| `Clock` (slot/timestamp for DLMM activation+decay) | slot tracked | expose timestamp |
| Token-2022 mint transfer-fee config | not decoded | small — needed for Orca/DLMM transfer-fee-aware quotes |
| PumpSwap real math | our vault-CP @25bps works; real `FeeConfig` via `pfeeUxB6jke…` program | write ours (solroute has nothing usable) |

**Bottom line: zero new subscriptions, zero new RPC calls** — the aux data already flows on our owner-filtered Geyser stream; it is currently counted as `ParserFailed` drops.

---

## 10. The concrete build order (when resuming)

1. `crates/arb-quote-exact`: dep `solana-clmm-raydium = "0.3"` + `orca_whirlpools_core = "=1.0.4"`; vendor solroute CLMM/DLMM `quote_exact_in` files (MIT headers, commit `7e058f5`); port CPMM math from `raydium-cp-swap` program source (Apache-2.0); keep our PumpSwap CP + wire real FeeConfig.
2. Aux-account store + raw-bytes retention in `grpc_stream.rs` (capture, don't resubscribe).
3. Post-selection resize: `q* = argmax PnL_exact(q)` concave search on MILP-selected cycles, bounded by TX array budget — **fixes B1**.
4. Runner-up retry loop after gate rejection (B2 in BLOCKERS.md).
5. litesvm diff-test fixtures per venue (the Meteora/solana-clmm-raydium pattern) — verification before any live sizing.
6. Static token prefilter (ghost recipe) at pool discovery.
7. Only then: re-run replay → gate-accept measurement → fork → canary (VIABILITY.md gates).

**Do NOT do**: git-dep solroute (SDK 3.x fork), use `orca_whirlpools_core ≥1.0.5` (non-commercial), trust solroute's `calculate_output*` fallbacks, assume quotes with missing arrays are complete, let quote array-budget exceed TX array budget, or port anything from the GPL TS SDK.

## Cross-references

- `BLOCKERS.md` — B1 (sizing), A2 (phantom taxonomy), appendix
- `VIABILITY.md` — gate 2 (sizing fix), gate 3 (fork landing)
- `2026-11-06_INCIDENT_REPORT.md` — INC-2 phantom dominance
- Audit clones: `C:\Users\EVROSIS\AppData\Local\Temp\repo-audit\` (local machine; re-clone on resume — commits pinned above)
