# OKX Pallas vs Native `dex_cpi` Execution Matrix & "Rayon X" Auditor Specification

- **Document Date**: `2026-11-26`
- **Verified Upstream Sources**:
  - `github.com/okx/dex-solana-binary` (OKX Pallas self-hosted aggregator binary & HTTP docs)
  - `github.com/okxlabs/Web3-DEX-Router-Solana-V1` & `carbon-okx-dex-decoder` v2.0.0 (`swap_tob_v3` Anchor IDL, discriminator, Borsh payload, 14-account layout)
  - `solana-arb` Native Execution & Quoting Stack (`crates/arb-executor/src/dex_cpi/*` + `crates/arb-quote-exact/*`)
- **Companion Reports**: [`docs/AUDIT_REPORT_2026-11-26.md`](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/docs/AUDIT_REPORT_2026-11-26.md), [`docs/CONTINUATION_PLAN_2026-11-26.md`](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/docs/CONTINUATION_PLAN_2026-11-26.md)

> [!CAUTION]
> **Do NOT use `ANNEXE_MIGRATION_PALLAS.pdf` as an implementation spec.** Audit verification (`SYN-F10`, `SYN-H18`) proved that `ANNEXE_MIGRATION_PALLAS.pdf` probes the wrong port (`:8080/health`), calls a non-existent endpoint (`POST /quote`), sends Jupiter-style JSON fields (`inputMint`, integer `amount`, `slippageBps`) that Pallas rejects with HTTP `400`, and parses non-existent response keys (`data.instructions`, `data.outAmount`). Use **only** the verified contracts in this document.

---

## 1. Three-Tier Hybrid Execution & Verification Architecture

To combine sub-millisecond deterministic execution on core venues with optional 60+ DEX long-tail coverage — without trusting an external binary blindly — the architecture reconciles three distinct tiers:

| Tier | Component | Role in Pipeline | Key Strength |
|---|---|---|---|
| **Tier 1 (Long-Tail / Cascade Aggregator)** | **OKX Pallas** (`okx/dex-solana-binary` on `127.0.0.1:8080` + `:9100`) | Optional localhost route & `swap_tob_v3` instruction generator for venues outside `dex_cpi` (e.g., `pumpswap`, `meteora_pools`, Lifinity, Phoenix, OpenBook, Sanctum) and dynamic `executionMode: "maxIn"` cascade legs | Broad 60+ DEX coverage + runtime balance-sweeping (`u64::MAX` `"maxIn"`) |
| **Tier 2 (Core Direct-CPI Engine)** | **`crates/arb-executor/src/dex_cpi/*`** (`raydium_v4`, `raydium_cpmm`, `raydium_clmm`, `orca_whirlpool`, `meteora_dlmm`) | Primary zero-hop in-process instruction builder for the 5 core Solana AMM/CLMM/DLMM venues wrapped inside Kamino (`0.1 bp`) atomic flashloans | **0 µs** HTTP overhead, **0** router CU overhead, **0 bps** router/platform/trim fees, immune to third-party router shutdowns |
| **Tier 3 ("Rayon X" Continuous Fee & Slippage Auditor)** | **`crates/arb-quote-exact/*`** (`cp.rs`, `raydium_clmm/`, `whirlpool.rs`, `dlmm.rs`) | Independent bit-exact integer ground-truth simulator (**63/63 `exact_in` mainnet fixtures at `0`-lamport error** + **8,520 Orca ticks at `0` mismatches**) | Continuously X-rays Pallas `routerResult` and `swap_tob_v3` Borsh bytes to detect hidden `trim_rate`, `platform_fee_rate`, `commission_info`, or stale `contextSlot` skew |

---

## 2. Verified OKX Pallas (`okx/dex-solana-binary`) Two-Port HTTP Specification

Pallas spawns **two separate HTTP listeners** controlled via environment variables (`PORT` and `METRICS_PORT`):

### 2.1 Port Split & Complete Endpoint Map
| Listener | Env Var & Default Bind | HTTP Method & Path | Verified Purpose & Semantics |
|---|---|---|---|
| **Business API** | `PORT` (`127.0.0.1:8080`) | `POST /swap-instruction` | **Primary integration endpoint**: computes optimal route quote (`data.routerResult`), decomposed instructions (`data.instructionLists`), `data.addressLookupTableAddresses`, and `data.contextSlot` for custom flashloan V0 assembly. |
| **Business API** | `PORT` (`127.0.0.1:8080`) | `POST /swap` | Returns a complete base64-encoded unsigned VersionedTransaction (`data.swapTransactionData`) — not usable directly when wrapping inside Kamino flashloan borrow/repay instructions. |
| **Business API** | `PORT` (`127.0.0.1:8080`) | `GET /program-id-to-label` | Returns mapping of supported Solana DEX program IDs to Pallas human-readable venue labels (`dexIds`). |
| **Business API** | `PORT` (`127.0.0.1:8080`) | `POST /evict-pools` | Purges `1..=1000` bad/poisoned pool pubkeys from Pallas's in-memory routing cache and persists them to a runtime denylist. |
| **Business API** | `PORT` (`127.0.0.1:8080`) | ~~`GET/POST /quote`~~ | **DOES NOT EXIST (`404 Not Found`)** — `/api/v5/dex/aggregator/quote` is cloud-only. Always call `POST /swap-instruction`. |
| **Ops & Metrics** | `METRICS_PORT` (`127.0.0.1:9100`) | `GET /health` | Process liveness probe (`200 OK`). |
| **Ops & Metrics** | `METRICS_PORT` (`127.0.0.1:9100`) | `GET /ready` | Stream & pool-cache readiness (`200 OK` when synced; `503 Service Unavailable` during cold-start warmup). |
| **Ops & Metrics** | `METRICS_PORT` (`127.0.0.1:9100`) | `GET /status` | JSON diagnostics: current `contextSlot`, indexed pool counts, and Geyser stream lag. |
| **Ops & Metrics** | `METRICS_PORT` (`127.0.0.1:9100`) | `GET /metrics` | Pallas Prometheus metrics *(do NOT collide with `solana-arb`'s exporter on `127.0.0.1:9091`)*. |

### 2.2 Verified `POST /swap-instruction` Request & Response JSON Contract (`:8080`)

#### A. Single-Tx Cyclic Arbitrage Request (`SOL → … → SOL`)
```json
{
  "fromTokenAddress": "So11111111111111111111111111111111111111112",
  "toTokenAddress": "So11111111111111111111111111111111111111112",
  "amount": "200000000",
  "userWalletAddress": "<BASE58_PAYER_PUBKEY>",
  "slippagePercent": "0.01",
  "enableCyclicArbitrage": true,
  "executionMode": "singleTx",
  "useOkxSa": false
}
```

#### B. Multi-Leg Flashloan Cascade — Leg 2 Dynamic Balance Sweep (`executionMode: "maxIn"`)
When Leg 1 executes via `dex_cpi` (or Pallas Leg 1) from `WSOL -> Token_X`, positive slippage or dynamic fees on Leg 1 can change the exact realized `Token_X` output by $\pm k$ atomic units. On `dex_cpi`, static pre-quoted `leg_amounts_raw` reverts if Leg 1 outputs 1 unit less and strands token dust if Leg 1 outputs 1 unit more. Pallas solves this on Leg 2 (`Token_X -> WSOL`) via `"executionMode": "maxIn"` with `"amount": "18446744073709551615"` (`u64::MAX` as a **decimal string**):
```json
{
  "fromTokenAddress": "<INTERMEDIATE_TOKEN_X_MINT>",
  "toTokenAddress": "So11111111111111111111111111111111111111112",
  "amount": "18446744073709551615",
  "userWalletAddress": "<BASE58_PAYER_PUBKEY>",
  "slippagePercent": "0.05",
  "directRoute": true,
  "enableCyclicArbitrage": false,
  "executionMode": "maxIn",
  "useOkxSa": false
}
```
> [!IMPORTANT]
> - **`amount` MUST be a JSON string** (`"200000000"` or `"18446744073709551615"`), never a JSON number. Note that when passing `"18446744073709551615"` for instruction generation, first quote expected output with the anticipated integer string amount (or inspect `min_return` stamping) so `min_return` on the final `WSOL` leg strictly enforces $\text{min\_return} \ge \text{borrow\_lamports} + \text{kamino\_fee\_lamports} + \text{tip\_lamports}$.
> - **`slippagePercent` MUST be a percentage string** (`"0.5"` = 50 bps; `"0.01"` = 1 bp), never integer `slippageBps`.
> - **`enableCyclicArbitrage: true`** is mandatory whenever `fromTokenAddress == toTokenAddress`.
> - **`useOkxSa: false`** avoids Smart Account (`sa_authority` / `source_token_sa` / `destination_token_sa`) proxy hops when user ATAs for intermediate mints are pre-created or created idempotently (`CreateIdempotent`).

#### C. Verified Response Envelope (`:8080`)
```json
{
  "code": "0",
  "msg": "",
  "data": {
    "routerResult": {
      "fromTokenAddress": "So11111111111111111111111111111111111111112",
      "toTokenAddress": "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v",
      "fromTokenAmount": "200000000",
      "toTokenAmount": "30469134",
      "dexRouterList": []
    },
    "instructionLists": [
      {
        "programId": "<ACTIVE_OKX_ROUTER_PROGRAM_ID>",
        "accounts": [
          { "pubkey": "<ACCOUNT_PUBKEY>", "isSigner": true, "isWritable": true }
        ],
        "data": "<ENCODED_INSTRUCTION_BYTES>"
      }
    ],
    "addressLookupTableAddresses": [
      "<ALT_PUBKEY_1>"
    ],
    "contextSlot": 466115205
  }
}
```

---

## 3. Verified On-Chain `swap_tob_v3` Specification (`Web3-DEX-Router-Solana-V1`)

### 3.1 Discriminator & Borsh Payload Layout
- **Anchor Preimage**: `"global:swap_tob_v3"`
- **`sha256("global:swap_tob_v3")[0..8]`**:
  - Decimal `[u8; 8]`: **`[14, 191, 44, 246, 142, 225, 224, 157]`**
  - Hex: **`0x0ebf2cf68ee1e09d`**
  - *(Legacy dead `crates/arb-executor/src/dex_router_cpi.rs:35` used `global:swap` = `[248, 198, 158, 145, 225, 117, 135, 200]` / `0xf8c69e91e17587c8` and omitted the 7-byte fee/trim tail below.)*

```rust
pub struct SwapTobV3InstructionData {
    // Prefix: [14, 191, 44, 246, 142, 225, 224, 157] (8 bytes)
    pub args: SwapArgs,
    pub commission_info: u32,    // 4B LE: bit 31 = from/to direction, bits 0..29 = commission rate (MUST BE 0)
    pub trim_rate: u8,           // 1B: positive-slippage trim skim rate (MUST BE 0)
    pub platform_fee_rate: u16,  // 2B LE: platform fee in bps (MUST BE 0)
    pub order_id: u64,           // 8B LE: tracking ID
}

pub struct SwapArgs {
    pub amount_in: u64,          // 8B LE (18446744073709551615 = u64::MAX in "maxIn" dynamic balance mode)
    pub expect_amount_out: u64,  // 8B LE
    pub min_return: u64,         // 8B LE (hard on-chain slippage floor)
    pub amounts: Vec<u64>,       // 4B LE len + split amounts
    pub routes: Vec<Vec<Route>>, // 4B LE outer + hops + Route { dexes: Vec<Dex>, weights: Vec<u8> }
}
```
> **Trailer Inspection Offset for Tier-3 "Rayon X"**: Regardless of variable-length `amounts` and `routes` inside `SwapArgs`, the final **15 bytes** of every `swap_tob_v3` instruction `data` slice are fixed-width:
> - `data[len - 15 .. len - 11]` → `commission_info: u32` (LE)
> - `data[len - 11]` → `trim_rate: u8`
> - `data[len - 10 .. len - 8]` → `platform_fee_rate: u16` (LE)
> - `data[len - 8 .. len]` → `order_id: u64` (LE)
>
> This lets `solana-arb` inspect Pallas's emitted `instructionLists` in $O(1)$ time without maintaining OKX's 60+ variant `Dex` Borsh enum!

### 3.2 Exact 14-Account Fixed Prefix + `remaining_accounts`
| Index | Account Role | Mut | Signer | Notes (`useOkxSa: false` vs `true`) |
|---:|---|---:|---:|---|
| `0` | `payer` | Yes | **Yes** | Bot wallet signing TX & owning user ATAs |
| `1` | `source_token_account` | Yes | No | User input ATA |
| `2` | `destination_token_account` | Yes | No | User output ATA |
| `3` | `source_mint` | No | No | Input SPL / Token-2022 mint |
| `4` | `destination_mint` | No | No | Output SPL / Token-2022 mint |
| `5` | `commission_account` | Opt | No | Router Program ID placeholder when `commission_info == 0` |
| `6` | `platform_fee_account` | Opt | No | Router Program ID placeholder when `platform_fee_rate == 0 && trim_rate == 0` |
| `7` | `sa_authority` | Opt | No | OKX Smart Account PDA (`useOkxSa: true`) or Router Program ID placeholder (`false`) |
| `8` | `source_token_sa` | Opt | No | SA source token account (`true`) or Router Program ID placeholder (`false`) |
| `9` | `destination_token_sa` | Opt | No | SA dest token account (`true`) or Router Program ID placeholder (`false`) |
| `10` | `source_token_program` | No | No | `Tokenkeg...` or `TokenzQd...` |
| `11` | `destination_token_program` | No | No | `Tokenkeg...` or `TokenzQd...` |
| `12` | `associated_token_program` | No | No | `ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL` (or placeholder) |
| `13` | `system_program` | No | No | `11111111111111111111111111111111` (or placeholder) |
| `14..N` | `remaining_accounts` | Varies | No | Sequential per-hop DEX program, pool, vault, authority, oracle, and tick/bin array accounts |

---

## 4. Architectural Tradeoff Matrix: Native `dex_cpi` vs OKX Pallas + Tier-3 "Rayon X"

| Dimension | Tier 2: Native `dex_cpi` (`arb-executor`) | Tier 1: OKX Pallas (`okx/dex-solana-binary`) | Hybrid Synthesis + Tier-3 "Rayon X" (`arb-quote-exact`) |
|---|---|---|---|
| **DEX Venue Coverage** | **5 core venues** (`raydium_v4`, `raydium_cpmm`, `raydium_clmm`, `orca_whirlpool`, `meteora_dlmm` — post-Phase-B fixes) | **60+ Solana venues** (adds `pumpswap`, `meteora_pools`, Lifinity, Phoenix, OpenBook, Sanctum, etc.) | Use **`dex_cpi`** whenever all legs belong to the 5 core venues; route via **Pallas** only when a cycle requires a long-tail venue or `maxIn` sweep |
| **Quoting + IX Build Latency** | **~15–80 µs** in-process Rust (`size_on_int_curve` + `dex_cpi::real::swap_ix`) | **~1,000–5,000 µs** localhost HTTP JSON serialize → Pallas router → JSON + base64/bs58 deserialize | Zero hot-path latency penalty on 5-venue cycles; Pallas bounded by `2.5 ms` localhost timeout |
| **On-Chain Compute Units (CU)** | **Minimal** (direct CPI into AMM/CLMM/DLMM program only) | **+25,000 to +45,000 CU** per router invocation (`swap_tob_v3` dispatch + SA proxy hops if `useOkxSa: true`) | Saves CU & priority-fee cost on 5-venue trades; reserves 800k CU headroom for long-tail cycles |
| **V0 TX Size (`<= 1232 B`) & 64-Lock Cap** | **8–19 accounts/leg**, compressed via bot-managed `AltManager` | **+14 fixed router accounts** + `remaining_accounts`; requires merging Pallas `addressLookupTableAddresses` with Kamino ALT | Must merge Pallas ALTs + verify `serialized_tx.len() <= 1232` and unique locks `<= 64` pre-sim |
| **Multi-Hop Amount Chaining** | Static exact integer `leg_amounts_raw` (0-lamport exact on deterministic pools; sensitive to mid-slot drift) | Native **`executionMode: "maxIn"`** (`amount = "18446744073709551615"`) sweeps actual runtime ATA balance | Eliminates stranded dust on volatile/Token-2022 long-tail legs if Pallas passes Gate T1 |
| **Hidden Router / Trim Fees** | **Guaranteed `0 bps`** (direct venue pool fee only) | Carries `commission_info`, **`trim_rate`** (positive-slippage skim!), and `platform_fee_rate` fields in `swap_tob_v3` | **Tier-3 "Rayon X"** checks the 15-byte `swap_tob_v3` trailer AND cross-quotes 5-venue legs at 1-lamport precision |
| **Slot-Coherence Control** | Direct watermarked `AccountStore` (`S_wm`) + 4-predicate Joint-Freshness Gate | Separate internal Pallas Geyser cache (`data.contextSlot`) — can lag or lead `solana-arb` by 1–2 slots | Reject any Pallas response where `|data.contextSlot - S_wm| > 1` |
| **External Kill-Switch / Corpse Risk** | **Zero** — venue programs are immutable/protocol-owned | **HIGH historical precedent**: OKX closed `6m2CDdhRgxpH4WjvdzxAYbGxwdGUz5MziiL5jek2kBma` on mainnet (`B0`) | Consume `instructionLists[i].programId` dynamically; auto-fallback to `dex_cpi` if Pallas `:9100/ready != 200` or router fails sim |
| **Host RAM & Geyser Quota** | Single Geyser subscription + low RSS (~200–400 MB) | Second process indexing Solana pools in RAM (~8–12 GB) + second Geyser stream (unless local gRPC fan-out proxy is used) | Requires `16 GB+` RAM host and eRPC concurrent-stream quota verification |

---

## 5. Tier-3 "Rayon X" (`arb-quote-exact`) Continuous Fee & Integrity Auditor

Whenever Pallas is queried (in Gate T1 benchmarking, shadow mode, or live hybrid routing), `arb-quote-exact` executes **four deterministic X-Ray checks** before any Pallas instruction is allowed near a signer:

1. **Borsh Fee/Trim Trailer Audit (`O(1)` Zero-Trust Byte Check)**:
   For every instruction in `data.instructionLists` whose first 8 bytes equal `[14, 191, 44, 246, 142, 225, 224, 157]` (`swap_tob_v3`):
   - Assert `data.len() >= 47`.
   - Read `commission_info = u32::from_le_bytes(data[len-15..len-11])`, `trim_rate = data[len-11]`, `platform_fee_rate = u16::from_le_bytes(data[len-10..len-8])`.
   - **Fail-Closed Rule**: If `commission_info != 0 || trim_rate != 0 || platform_fee_rate != 0`, **REJECT (`PALLAS_HIDDEN_FEE_OR_TRIM`)** unless explicitly modeled and deducted from net PnL.
2. **Bit-Exact Quote Parity Audit on Shared 5-Venue Legs**:
   For any single-hop or multi-hop leg routed by Pallas across `raydium_v4`, `raydium_cpmm`, `raydium_clmm`, `orca_whirlpool`, or `meteora_dlmm` at `contextSlot == S_wm`:
   $$\Delta_{\text{RayonX}} = \text{out}_{\text{arb-quote-exact}}(q, S_{\text{wm}}) - \text{u64::from\_str}(\text{routerResult.toTokenAmount})$$
   - $\Delta_{\text{RayonX}} > 1\text{ atomic unit}$ indicates unannounced fee skimming in Pallas quoting.
   - $\Delta_{\text{RayonX}} < -1\text{ atomic unit}$ indicates Pallas is quoting on stale/optimistic pool state (`PALLAS_OPTIMISTIC_PHANTOM`) that will revert or under-deliver on-chain.
3. **Slot Coherence Gate**:
   Assert `S_wm.abs_diff(data.contextSlot) <= 1`. If Pallas's Geyser stream lags `solana-arb` (`data.contextSlot + 1 < S_wm`), reject with `PALLAS_CONTEXT_SLOT_STALE`.
4. **Final Repayment Invariant Stamp**:
   Even when `executionMode == "maxIn"` (`amount_in == u64::MAX`) is used on the closing `Token_X -> WSOL` leg, verify that `SwapArgs.min_return` (`u64::from_le_bytes(data[24..32])`) satisfies:
   $$\text{min\_return} \ge \text{borrow\_lamports} + \left\lceil \frac{\text{borrow\_lamports}}{100\,000} \right\rceil + \text{tip\_lamports} + \text{base\_and\_cu\_fee\_lamports}$$

---

## 6. Empirical Gate T1 GO / NO-GO Decision Tree

Execute Gate T1 **only after** Human Blockers **H1** (OKX whitelist credentials) and **H2** (fresh `8c/16GB` Ubuntu 24.04 Frankfurt host) are complete.

```mermaid
flowchart TD
    START["Gate T1 Start: Deploy okx/dex-solana-binary on 127.0.0.1:8080 & :9100"] --> T1_0{"T1.0: GET :9100/ready == 200 & :9100/status lag <= 1 slot & RAM <= 12 GB?"}
    T1_0 -->|"No (Auth fail / OOM / Geyser quota)"| OUT_A["NO-GO Pallas -> Outcome A: 100% Native dex_cpi + arb-quote-exact"]
    T1_0 -->|"Yes"| T1_1{"T1.1: POST :8080/swap-instruction -> Is instructionLists[i].programId executable & non-closed on Mainnet RPC?"}
    T1_1 -->|"No (Emits closed 6m2CDdhR... or dead programdata)"| OUT_A
    T1_1 -->|"Yes (e.g. active proVF4pMX... verified live)"| T1_2{"T1.2: Rayon X Audit over 50 Live Snapshots -> commission==0 & trim_rate==0 & platform_fee==0?"}
    T1_2 -->|"Hidden trim/fee > 0.5 bp"| T1_2B{"Does long-tail net PnL still clear min_profit after fee deduction?"}
    T1_2B -->|"No"| OUT_A
    T1_2B -->|"Yes (Long-tail only)"| T1_3
    T1_2 -->|"Yes (0 bps skim, |Delta_RayonX| <= 1 unit)"| T1_3{"T1.3: p99 /swap-instruction <= 5 ms & Kamino + Pallas V0 TX <= 1232 B & <= 64 locks & Surfpool sim err:null?"}
    T1_3 -->|"Fails latency (>5 ms) or V0 > 1232 B"| OUT_D["Outcome D: Pallas Shadow Benchmark Only (Off Hot Path); Live Signing = 100% dex_cpi"]
    T1_3 -->|"Passes all bounds"| T1_4{"T1.4: Compare p99 Latency & CU on 5 Core Venues vs Long-Tail / maxIn"}
    T1_4 -->|"Default Optimal Split"| OUT_B["GO -> Outcome B (HYBRID_SPLIT): 5 Core Venues via Zero-Overhead dex_cpi; Long-Tail Venues via Pallas + Continuous Rayon X Guard"]
    T1_4 -->|"Volatile/Multi-Hop Dust Sweep Needed & p99 <= 3 ms"| OUT_C["GO -> Outcome C (HYBRID + PALLAS_MAXIN): Core via dex_cpi + Closing Cascade Leg via Pallas maxIn (u64::MAX)"]
```

### Quantitative Gate T1 Pass / Fail Thresholds
| Check | Exact Probe Command / Method | Pass Threshold (`GO`) | Fail Action (`NO-GO`) |
|---|---|---|---|
| **T1.0 — Ops Readiness** | `curl -sf http://127.0.0.1:9100/ready` & `GET :9100/status` | HTTP `200`, `contextSlot` within $\le 1$ slot of tip, steady RSS $\le 12\text{ GB}$ | Abort Pallas (`DEX_CPI_ONLY`) |
| **T1.1 — Router Program Liveness** | Inspect `data.instructionLists[0].programId` on mainnet `getAccountInfo` | `executable == true` AND `programdata` account non-empty (`!= 6m2CDdhR...`) | Abort Pallas (`DEX_CPI_ONLY`) |
| **T1.2 — "Rayon X" Zero-Skim Proof** | Decode `data[len-15..len-8]` + diff vs `arb-quote-exact` on 50 live 5-venue quotes | `commission_info == 0`, `trim_rate == 0`, `platform_fee_rate == 0`, `max \|\Delta_{\text{RayonX}}\| \le 1` | Forbid Pallas on 5 core venues; deduct exact fee on long-tail or abort |
| **T1.3 — Latency & Envelope Fit** | 1,000 sequential/concurrent `POST :8080/swap-instruction` + Kamino V0 compile + Surfpool `simulateTransaction` | `p50 <= 1.5 ms`, `p99 <= 5.0 ms`, V0 bytes `<= 1232`, locks `<= 64`, CU `<= 800,000`, `err: null` on `enableCyclicArbitrage: true` & `executionMode: "maxIn"` (`"18446744073709551615"`) | Demote Pallas to `SHADOW_BENCHMARK_ONLY` (`Outcome D`) |
