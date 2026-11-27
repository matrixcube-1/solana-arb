# Comprehensive Ground-Truth Audit Report — `solana-arb` (`2026-11-26`)

- **Audit Date**: `2026-11-26`
- **Baseline Git Commit Audited**: `HEAD = 68e6222e56193fafc48ede39b30af83d389ebcf0` (`origin/main`, 191 commits — *"grpc_stream: exact pool_accounts allowlist — bypass owner filter to cap eRPC burn"*)
- **Repository Path**: `C:\Users\EVROSIS\OneDrive\Desktop\solana-arb\`
- **External Scope Cross-Verified**:
  - `C:\Users\EVROSIS\OneDrive\Desktop\REPRISE_PALLAS_SOLANA_ARB.md`
  - `github.com/okx/dex-solana-binary` (OKX Pallas self-hosted aggregator HTTP & Ops servers)
  - `github.com/okxlabs/Web3-DEX-Router-Solana-V1` & `carbon-okx-dex-decoder` v2.0.0 (`swap_tob_v3` instruction layout)
- **Audit Dimensions Synthesized & Peer-Verified**:
  - **Dimension A1** — Documentation Archaeology & 50-Claim Ledger
  - **Dimension A2** — Static Code & Wiring Audit + OKX Pallas / `swap_tob_v3` Specification Verification
  - **Dimension A3** — Mathematical Model, Solver, Exact Quoters, Joint Freshness & Substreams Tape Audit
  - **Dimension A4 & A5** — Security, Secrets, Git History, 9-Config Fleet Drift & Infrastructure Chronology
  - **Part 3 Baseline** — Windows Toolchain Forensics, Live Test Scoreboard & Local Data Inventory

---

## 0. Gatekeeper Verification Certificate & Zero-Secret Compliance

### 0.1 Strict Zero-Secret & Non-Interference Attestation (`PASS — 0 LEAKS`)
1. **Zero Raw Secrets Policy**: Zero raw API keys, bearer tokens, passphrases, private keypairs, or credentialed URLs appear anywhere in this report. Every credential location is cited strictly by environment/variable name, `file:line`, and `<REDACTED:len=N>` length metadata.
2. **Infrastructure Non-Interference**:
   - **`104.238.181.77` (Vultr — Live Hoolink Production Server)** was **NEVER** contacted, probed, or referenced as a target.
   - `Solana-Arbitrage-Bot-master/` and all user-dropped root PDFs were left strictly untouched.

### 0.2 Peer-Review Corrections Enforced Prior to Synthesis
Independent `file:line` verification rejected and corrected **6 imprecise claims** during audit review:
1. **`kill_switch_path` default**: `default_kill_switch_path()` at `crates/arb-config/src/lib.rs:350-352` returns `"/opt/solana-arb/stop.txt"` (overridden to `"kill.txt"` in 5 TOML files), not `"kill.txt"` in `arb-config`.
2. **`kamino_flash_fee_bps` schema**: `FeesConfig::kamino_flash_fee_bps` (`crates/arb-config/src/lib.rs:154`) is a required field with no `#[serde(default)]` (`0.1` in all 9 TOMLs); `crates/arb-config/src/lib.rs:678` is a stale `9 bps` doc-comment on `KaminoConfig::wsol_fee_vault`.
3. **Direct-CPI dispatch site**: `TxInstruction::DexRouterSwap` dispatches to `crate::dex_cpi::real::swap_ix` at `crates/arb-executor/src/tx_compiler.rs:304-320` (inside `plan_to_instructions` starting at `L234`).
4. **ALT error propagation**: `crates/arb-executor/src/alt_manager.rs:470` properly propagates `Result<AltRecord, AltError>` from `extend_alt_on_chain` (`L455` is `let _ = had_full_alt;`); the fatal defect is the `0 ms` / `0-slot` post-extend activation wait.
5. **Confirmation RPC client type**: `crates/arb-executor/src/confirmation.rs:65, 133-136` uses async `solana_client::nonblocking::rpc_client::RpcClient::get_transaction(...).await` (omitting `max_supported_transaction_version: Some(0)`), not blocking `spawn_blocking`.
6. **Hot-loop blocking RPC scope**: Synchronous blocking `RpcClient::new` calls in the hot path occur at `crates/arb-executor/src/tx_compiler.rs:197-203, 597-625` (`get_recent_blockhash`), whereas `ensure_alt_or_create` (`src/hot_loop.rs:1765-1797`) uses `NonblockingRpcClient`.

### 0.3 Consolidated Deduplicated Severity Scoreboard
| Severity Tier | Verified Count | Scope Summary |
|---|---:|---|
| **`FATAL`** | **10** | Live route/instruction corruption (`SYN-F01`..`SYN-F03`), exact-quote starvation & array overrun (`SYN-F04`, `SYN-F05`), same-slot ALT & V0 PnL blindness (`SYN-F06`, `SYN-F07`), active plaintext secret leak (`SYN-F08`), fabricated production mints (`SYN-F09`), fatal untracked Pallas/CLI specs (`SYN-F10`) |
| **`HIGH`** | **18** | Graph compression eclipse & masked `raydium_cpmm` (`SYN-H01`), Token-2022 (`SYN-H02`), Solend/blocking RPC/Geyser/ALT/sim/feature-flag (`SYN-H03`..`SYN-H08`), dead preblock & replay/Optuna/watchset defects (`SYN-H09`..`SYN-H13`), git/OneDrive secrets & config/PoC hazards (`SYN-H14`..`SYN-H16`), Windows build blockers & broken test (`SYN-H17`), Pallas PDF BlockRazor/path hallucinations (`SYN-H18`) |
| **`MEDIUM`** | **12** | `tick_spacing==0` abort, `arb-rt` worker pinning, broken `arb-metrics`, runner-up starvation, Windows rename, C1 decimals churn, `max_lag=0` inversion, integer plateau bias, detection-parser math, DLMM upstream license, kill-switch/SIGTERM, git/artifact drift (`SYN-M01`..`SYN-M12`) |
| **`HYGIENE`** | **5** | Keypair loader/PoC perms, dead legacy OKX/bundle code & warnings, Apache-2.0 §4(b) notices, stale engineering docs (`AGENTS.md`/`BLOCKERS.md`), `.gitignore` gaps (`SYN-Y01`..`SYN-Y05`) |
| **TOTAL** | **45** | **100% deduplicated & `file:line`-verified across all 5 audit dimensions** |

---

## 1. Master Ranked Findings Ledger (`FATAL` → `HIGH` → `MEDIUM` → `HYGIENE`)

### 1.1 `FATAL` Findings (10)

#### `SYN-F01` [`FATAL` | Code/Exec | `A2-F01`] — Scoped-Tick `RouteMapper` Mint Index Mismatch + Missing `output_mint` Validation
- **Exact `file:line` Proof**:
  - `src/hot_loop.rs:526, 530-586, 588` (`mints_view = &scoped_mints` whenever `tick_count % full_scan_every != 0`; default `full_scan_every = 150` at `crates/arb-config/src/lib.rs:246, 325-327`)
  - `src/hot_loop.rs:864` (`let route_mapper = arb_executor::RouteMapper::new(snapshot_svc.mints_ref().to_vec());`)
  - `src/hot_loop.rs:1296` (`let swap_pairs = match route_mapper.swap_pairs(&expanded_path)`)
  - `crates/arb-executor/src/account_resolver.rs:168-177` (checks `leg.input_mint` against `token_a_mint`/`token_b_mint`; **never validates `leg.output_mint`**)
  - `crates/arb-executor/src/dex_cpi/{raydium_v4.rs:77-80, raydium_cpmm.rs:96-99, orca_whirlpool.rs:141-145, raydium_clmm.rs:137,148-151, meteora_dlmm.rs:152-155}` (all 5 venue builders validate `input_mint` only)
- **Failure Mechanism**: On 149 out of every 150 ticks (99.3%), `expanded_path` emits `u32` node indices into `scoped_mints` (`0 = SOL`, `1 = USDC`, `2..K = dirty neighborhood`), whereas `route_mapper` translates those indices against the global `snapshot_svc.mints_ref()` vector. Every non-hub intermediate token (`idx >= 2`) maps to an unrelated mint, deriving wrong destination ATAs and corrupting swap legs without fail-closed rejection.
- **Remediation**: Construct `RouteMapper::new(mints_view.to_vec())` at `src/hot_loop.rs:864` and enforce `output_mint == expected_counter_mint` in `account_resolver::resolve_cycle_accounts` (`L168-177`) and all 5 `dex_cpi::real::*` builders.

#### `SYN-F02` [`FATAL` | Code/Exec | `A2-F02`] — Meteora DLMM `swap2` Inverts `token_x_mint`/`token_y_mint` on 100% of Y→X Swaps & Marks Executable `DLMM_PROGRAM` Writable
- **Exact `file:line` Proof**:
  - `crates/arb-executor/src/dex_cpi/meteora_dlmm.rs:5-8` (doc-comment specifies fixed `[..., user_token_in, user_token_out, token_x_mint, token_y_mint, ...]`)
  - `crates/arb-executor/src/dex_cpi/meteora_dlmm.rs:162` (`AccountMeta::new(bitmap_ext.unwrap_or(dlmm_pk), false)`)
  - `crates/arb-executor/src/dex_cpi/meteora_dlmm.rs:167-168` (`AccountMeta::new_readonly(*input_mint, false)`, `AccountMeta::new_readonly(*output_mint, false)`)
- **Failure Mechanism**:
  1. Accounts 6 & 7 in Meteora DLMM `swap2` must be fixed `(MINT_X @ 88, MINT_Y @ 120)` matching `(RESERVE_X, RESERVE_Y)` at accounts 2 & 3. Passing `(*input_mint, *output_mint)` inverts the mints on every Y→X swap (`swap_for_y == false`), triggering an Anchor `ConstraintTokenMint` revert on 100% of Y→X DLMM legs.
  2. When `bitmap_ext` is `None`, `AccountMeta::new(dlmm_pk, false)` marks the executable program `LBUZKhRxPF3XUpBCjp4YzTKgLccjZhTSDM9YuVaPwxo` writable in the V0 message header, causing immediate validator rejection (`TransactionError::InvalidWritableAccount`).
- **Remediation**: Pass fixed `pk_at(pool_data, off::MINT_X)?` and `pk_at(pool_data, off::MINT_Y)?` at accounts 6–7, align `token_x_program`/`token_y_program` to X/Y, and emit `AccountMeta::new_readonly(bitmap_ext.unwrap_or(dlmm_pk), false)` at account 1.

#### `SYN-F03` [`FATAL` | Math/Exec | `A3-F3`] — Meteora DLMM `BinArrayBitmapExtension` PDA Seed Mismatch (`b"bitmap"` vs `b"bin_array_bitmap_extension"`)
- **Exact `file:line` Proof**:
  - `crates/arb-quote-exact/src/pda.rs:69-72` (`find_program_address(&[b"bitmap", pair], &p)` — verified against mainnet Meteora `lb_clmm` in `crates/arb-quote-exact/tests/mainnet_swaps.rs:258`)
  - `crates/arb-executor/src/dex_cpi/meteora_dlmm.rs:108-115` (`Pubkey::find_program_address(&[b"bin_array_bitmap_extension", pool.as_ref()], &program)` — **wrong seed**)
  - `src/hot_loop.rs:1590-1604` (derives `ext` via `dex_cpi` and checks `exact_store`, which fetched `b"bitmap"` at `crates/arb-quote-exact/src/store.rs:250`)
- **Failure Mechanism**: `exists` at `src/hot_loop.rs:1594-1600` evaluates permanently `false`, forcing `pi.dlmm_bitmap_ext = None` even when a pool requires its bitmap extension outside default bins `[-35840, 35839]`, while direct callers (`src/bin/poc_fork.rs:62`) derive an invalid PDA.
- **Remediation**: Change the seed in `crates/arb-executor/src/dex_cpi/meteora_dlmm.rs:111` to `b"bitmap"` and lock parity across all 5 PDA families with a cross-crate test.

#### `SYN-F04` [`FATAL` | Math/Store | `A3-F1` + `A2-H03a`] — `AccountStore::build_at_slot` Conflates Last-Mutation Slot with Stream-Verified Slot, Killing Exact Quotes After 800 ms
- **Exact `file:line` Proof**:
  - `crates/arb-quote-exact/src/store.rs:176-186` (`get_at_slot` rejects `stored < requested.saturating_sub(max_lag)`)
  - `crates/arb-quote-exact/src/store.rs:259-275` (`wanted_keys` retains only `!self.accounts.contains_key(k)`, never re-fetching un-mutated accounts)
  - `crates/arb-quote-exact/src/store.rs:355-487` (`build_at_slot` checks `AmmConfig` at `L385, L402`, vaults at `L376-377, L393-394`, arrays at `L468-486`)
  - `src/hot_loop.rs:967-978` (`slot = st.max_slot()`, `max_lag = config.execution.exact_max_slot_lag` = `2` at `crates/arb-config/src/lib.rs:296, 309-311`)
- **Failure Mechanism**: Yellowstone Geyser and Substreams only emit accounts when they mutate on-chain. Static `AmmConfig` accounts (Raydium CLMM & CPMM) and quiet tick/bin arrays or vaults rarely mutate; 2 slots (~800 ms) after initial snapshot, `st.max_slot()` advances past `stored + 2`, causing `get_at_slot` to fail closed with `SlotMismatch` / `MissingArrays` on 100% of CLMM & CPMM pools and any quiet leg (`COLD_START_NO_EXACT_QUOTE`).
- **Remediation**: Track `(last_write_slot, provenance: GeyserStream { subscribed_slot } | RpcSnapshot { context_slot })` in `AccountStore` so accounts covered by an unbroken Geyser stream remain verified at stream watermark `S_wm`.

#### `SYN-F05` [`FATAL` | Math/Exec | `A3-F2`] — Missing `tx_array_budget`: Quoters Traverse 4–6 / Bitmap-Skipped Arrays While `dex_cpi` Packs Only 3 Contiguous Arrays
- **Exact `file:line` Proof**:
  - `src/hot_loop.rs:896` & `crates/arb-config/src/lib.rs:302-304` (`exact_array_radius = 3`)
  - `crates/arb-quote-exact/src/store.rs:238, 468-486` (`-radius..=radius` = 4 directional arrays); `crates/arb-quote-exact/src/whirlpool.rs:23, 195-212` (`MAX_ARRAYS = 6`); `crates/arb-quote-exact/src/raydium_clmm/mod.rs:170-186` & `crates/arb-quote-exact/src/dlmm.rs:347-388` (skip uninitialized arrays via pool bitmaps)
  - `crates/arb-executor/src/dex_cpi/{orca_whirlpool.rs:66-71,161-163, raydium_clmm.rs:65-71,181-188, meteora_dlmm.rs:61-65,179-181}` (hardcode 3 contiguous array offsets `[cur, cur + step, cur + 2*step]`)
- **Failure Mechanism**: Any cycle whose optimal $q^*$ traverses the 4th directional array OR jumps an uninitialized CLMM/DLMM bitmap gap passes `amm_gate.check_exact` with positive integer profit and deterministically reverts on-chain because `dex_cpi` omits the traversed initialized array(s).
- **Remediation**: Enforce `tx_array_budget = 3` inside `ClmmPool`, `WhirlpoolPool`, and `DlmmPool` (`Err(QuoteError::InsufficientLiquidity)` past 3 arrays) and thread the exact traversed initialized array `Pubkey`s from `arb-quote-exact` into `dex_cpi`.

#### `SYN-F06` [`FATAL` | Code/Exec | `A2-F03`] — Same-Slot ALT Extension Triggers Validator `InvalidAddressLookupTableIndex`
- **Exact `file:line` Proof**:
  - `crates/arb-executor/src/alt_manager.rs:436-438, 458-471, 523-611` (`ensure_alt_or_create` sleeps `ALT_POST_CREATE_SETTLE_MS = 450` ms *before* `extend_alt_on_chain`, then returns `Result<AltRecord, AltError>` immediately *after* `extend_alt_on_chain` with `0` post-extend slot wait)
  - `src/hot_loop.rs:1760-1814, 1957` (immediately compiles V0 TX indexing the newly appended ALT entries)
- **Failure Mechanism**: Solana's `AddressLookupTable` program activates newly extended addresses at `last_extended_slot + 1`. Compiling and broadcasting a V0 TX in the same slot $S$ that confirmed `ExtendLookupTable` fails pre-execution on validators with `TransactionError::InvalidAddressLookupTableIndex`.
- **Remediation**: Pre-warm ALTs off the hot path and track `active_from_slot = extend_slot + 1` on `AltRecord` so newly appended addresses remain inline until `current_slot >= active_from_slot`.

#### `SYN-F07` [`FATAL` | Code/Exec | `A2-F04`] — V0 Confirmation Omits `maxSupportedTransactionVersion: Some(0)`, Blinding 100% of Realized PnL & `RiskManager`
- **Exact `file:line` Proof**:
  - `crates/arb-executor/src/tx_compiler.rs:415, 445` (compiles every live TX as `VersionedMessage::V0`)
  - `crates/arb-executor/src/confirmation.rs:65, 133-136` (`solana_client::nonblocking::rpc_client::RpcClient::get_transaction(sig, UiTransactionEncoding::Json).await` without `RpcTransactionConfig`)
  - `src/hot_loop.rs:313-348` (skips `risk.record_cycle` / balance update when `fetch_realized_delta_sol` returns `Err`)
- **Failure Mechanism**: Solana JSON-RPC rejects `getTransaction` on V0 transactions unless `maxSupportedTransactionVersion: 0` is supplied (`RPC error -32015`). Thus 100% of landed V0 trades fail metadata lookup, leaving realized PnL unrecorded and `RiskManager` daily-loss/drawdown circuit breakers blind.
- **Remediation**: Use `rpc.get_transaction_with_config(sig, RpcTransactionConfig { encoding: Some(UiTransactionEncoding::Json), commitment: Some(CommitmentConfig::confirmed()), max_supported_transaction_version: Some(0) }).await` at `crates/arb-executor/src/confirmation.rs:133-136`.

#### `SYN-F08` [`FATAL` | Security | `SEC-01`] — Plaintext `ERPC_EDGE_KEY` Leaked at Boot `INFO` & RPC Error `WARN`s Across 11 Local Log Files
- **Exact `file:line` Proof**:
  - `src/main.rs:254-259` (`info!("[JX/M3] ... (RPC={})", ..., config.effective_rpc_url())` logs `?api-key=<REDACTED:len=36>` verbatim)
  - `src/main.rs:349-352` & `src/hot_loop.rs:1825, 2008, 2015, 2110-2117` (`reqwest::Error` / `ClientError` `Display` embeds the full URL including `?api-key=<REDACTED:len=36>`)
  - Confirmed in plaintext on disk (synced to OneDrive) across 11 log files: `live5.log:19` (96 lines), `live6.log:19` (75 lines), `live7.log:19` (41 lines), `live8..11.log:19`, `live14..17.log:19,21`
- **Remediation**: Add `redact_url(&str) -> String` + `redact_err_str(&str) -> String` in `arb-config`/`arb-network`, scrub all boot/error log sites in `src/main.rs` and `src/hot_loop.rs`, scrub/delete `live5..17.log`, and rotate `ERPC_EDGE_KEY` (human action).

#### `SYN-F09` [`FATAL` | Code/Config | `A2-F05` + `A3-Y2`] — 8 Fabricated Placeholder Base58 Mints in Production Token Registry
- **Exact `file:line` Proof**: `crates/arb-config/src/tokens.rs:165-172` (`TOKENS_EMERGING`: `SPX`, `PEPE`, `DOGE`, `VIRTUAL`, `LUNA`, `ZRO`, `KAITO`, `BERA` hardcode synthetic repeating `z3z8` strings exposed via `all_tokens()`, `decimals_for_mint()`, and `tier_for_mint()` at `L202-238`).
- **Remediation**: Purge all 8 synthetic entries from `crates/arb-config/src/tokens.rs:165-172` (or replace with verified mainnet SPL mint addresses and decimals) and add a unit test rejecting repeating filler patterns.

#### `SYN-F10` [`FATAL` | Docs/Pallas Spec | `A2-P01..P05` + `CL-23..28`] — Untracked Root PDFs Ship Fatal Pallas API & CLI Specs That Guarantee `400`/`404`/Boot Crash
- **Exact `pdf:page` & `file:line` Proof**:
  - `ANNEXE_MIGRATION_PALLAS.pdf` pp.6, 9, 12, 17–18: probes `/health`, `/ready`, `/status` on `:8080` instead of Ops port `:9100`; calls non-existent `POST /quote` on `:8080`; sends Jupiter-style JSON (`inputMint`/`input_mint`, integer `amount`, `slippageBps`, `data.instructions`, `data.outAmount`) instead of OKX Pallas schema; hardcodes Jupiter v6 Program ID `JUP6LkbZbjS1jKKwapdHNy74zcZ3tLUZoi5QNyVTaV4` as the `JUP` token mint and invalid base58 `'0'` in `MeteoraDLDDUv0...`.
  - `RUNBOOK_ARBITRAGE_BOT.pdf` pp.11–12, 15, 27–28 & `solana-arb-whitepaper.pdf` p.53: instruct launching `solana-arb --config ... --env-file ...`, which crashes `src/main.rs:33-35` (positional `<config_path>` only).
- **Remediation**: Never copy code/CLI snippets from the untracked root PDFs; see Section 7 Errata Tables and [`PALLAS_EXECUTION_MATRIX.md`](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/docs/PALLAS_EXECUTION_MATRIX.md) for the verified specification.

---

### 1.2 `HIGH` Findings (18)

1. **`SYN-H01` [`A1` C1b + `A3-H7` + `A2-M04`] — Non-Routable Pools (`pumpswap`, `raydium_cpmm`) Eclipse Executable Pools in `(u, v)` Single-Edge Compression & Stale `is_routable` Masks Out `raydium_cpmm`**:
   - **Proof**: `crates/arb-graph/src/lib.rs:350-365, 413-428` retains only 1 best edge per directed pair `(ia, ib)` *before* `is_routable`; `src/hot_loop.rs:615-630` & `src/bin/replay.rs:777-792` exclude `"raydium_cpmm"` under an obsolete OKX-router comment despite `crates/arb-executor/src/dex_cpi/raydium_cpmm.rs:80` and `crates/arb-quote-exact/src/cp.rs:112` being implemented.
   - **Remediation**: Filter by `is_routable` *inside* `build_graph_from_pools_fresh` so `pumpswap` never overwrites routable parallel pools, and add `"raydium_cpmm"` to `is_routable` alongside CPMM `AmmConfig` fee & Token-2022 gating (`SYN-H02`).

2. **`SYN-H02` [`A2-H04` + `A3-H2`] — Token-2022 Transfer-Fee, Hook, ATA Program-ID, & Missing Intermediate ATA Creation**:
   - **Proof**: `crates/arb-executor/src/account_resolver.rs:361-376` (`derive_ata_real` hardcodes classic `Tokenkeg...`), `crates/arb-executor/src/dex_cpi/{mod.rs:147-157, orca_whirlpool.rs:28,153-154, raydium_clmm.rs:161, raydium_cpmm.rs:100-114}`, `crates/arb-quote-exact/src/{lib.rs:10-11, cp.rs:124-125,215-268, whirlpool.rs:212}`, `crates/arb-config/src/tokens.rs:83, 130` (`PYUSD`, `PENGU` are Token-2022), `crates/arb-executor/src/solana_tx.rs:29-56` (`AtaCreatePlan` dead).
   - **Remediation**: Track mint owner program + Token-2022 TLV extensions in `mint_decimals.rs`/`SnapshotService`; fail-closed on `TransferFeeConfig > 0` or `TransferHook`; derive ATAs with owning token program; pre-create or prepend `CreateIdempotent` for intermediate ATAs.

3. **`SYN-H03` [`A2-H01`] — `SolendProvider` Seeded with 10,000 SOL in `main.rs`, Yet `solend_accounts: None` Hardcoded in `hot_loop.rs` & Solver Assumes 0.1 bp Fee**:
   - **Proof**: `src/main.rs:108, 150-158` vs `src/hot_loop.rs:770, 883, 1946, 1989` & `crates/arb-executor/src/tx_compiler.rs:286-291`.
   - **Remediation**: Deregister `SolendProvider` in `src/main.rs:108, 150-158` until `SolendFlashAccounts` and dynamic 30 bps fee routing are wired end-to-end.

4. **`SYN-H04` [`A2-H02`] — Cold Synchronous `RpcClient::new` + Blocking `get_latest_blockhash` on 3-Thread Async Tokio Runtime (1–2×/Cycle)**:
   - **Proof**: `src/main.rs:16` (`worker_threads = 3`), `src/hot_loop.rs:1957-1963, 1997-2003`, `crates/arb-executor/src/tx_compiler.rs:197-203, 597-625`.
   - **Remediation**: Maintain a background async blockhash cache refreshed every ~2s via `NonblockingRpcClient::get_latest_blockhash().await` and pass the cached `Hash` into `compile_sign_encode_with_alts` for both primary and fallback TXs.

5. **`SYN-H05` [`A2-H03`] — Commit `68e6222` `pool_accounts` Allowlist Starves Auxiliary Accounts; Owner-Filter Mode Has Unbounded `VaultFeed` Resubscribes & Blocking `mpsc(4096)`**:
   - **Proof**: `crates/arb-network/src/grpc_stream.rs:98-144, 327, 340-356, 413, 448-454, 474, 520`; `crates/arb-graph/src/snapshot.rs:204-207, 359-366`.
   - **Remediation**: Expand `pool_accounts` allowlist with derived `AmmConfig` + active tick/bin array PDAs + vaults; in owner mode, gate `register_vault_pool` *after* token/liquidity admission and cap `VaultFeed.watch`.

6. **`SYN-H06` [`A2-H05`] — Pre-Compile TX Size Estimator Undercounts `dex_cpi` Accounts (6 vs 8–19/leg) & ALT Omits Pool/Vault/Array Accounts**:
   - **Proof**: `crates/arb-executor/src/solana_tx.rs:387-402, 417-429`, `src/hot_loop.rs:1721-1735, 1902-1924`, `crates/arb-executor/src/tx_compiler.rs:459-461`.
   - **Remediation**: Populate ALT candidates with static pool states, vaults, `AmmConfig`, oracles, and common programs, and update `estimate_unique_accounts` / `estimate_ix_data` per `dex_cpi` venue.

7. **`SYN-H07` [`A2-H06`] — `simulate_before_send` Bypassed on Jito Fallback TX & Uses Default RPC Commitment**:
   - **Proof**: `src/hot_loop.rs:1968-2013, 2096-2120, 2139-2165`.
   - **Remediation**: Simulate with `RpcSimulateTransactionConfig { sig_verify: true, commitment: Some(CommitmentConfig::processed()), ..Default::default() }` on a shared blockhash, and simulate `real_signed_fallback` prior to Jito submission.

8. **`SYN-H08` [`A2-H08`] — Silent No-Op Build Trap When Compiled Without `--features solana`**:
   - **Proof**: `Cargo.toml:53-59`, `src/hot_loop.rs:1933, 2079-2085, 2224-2231`.
   - **Remediation**: Fail-fast at startup in `src/main.rs` (`anyhow::bail!`) whenever `!config.execution.dry_run && !cfg!(feature = "solana")`.

9. **`SYN-H09` [`A3-H1`] — `mark_preblock_touched` Is Dead Code in Production (`preblock_stale` Is a 100% Live No-Op) & No Cycle-Level Joint-Freshness Gate Exists**:
   - **Proof**: `crates/arb-graph/src/snapshot.rs:218-220, 257-283, 317-349, 556-607`, `crates/arb-config/src/lib.rs:402`, `src/hot_loop.rs:508-513, 1272-1291`.
   - **Remediation**: Enforce the 4-predicate Cycle-Level Joint-Freshness Gate (`AccountStore` watermark coherence $\Delta S_{\text{ver}} \le 1$, trigger freshness $\min_\ell (S_{\text{wm}} - \text{last\_write\_slot}(\ell)) \le 2$, intra-pool split-write guard, and live ShredStream/Geyser pre-block touch wiring).

10. **`SYN-H10` [`A3-H3`] — `replay.rs` Passes Virtual Milliseconds Since Slot 0 as Unix Seconds `now_ts`, Erasing 100% of Meteora DLMM Dynamic Surge Fees**:
    - **Proof**: `src/bin/replay.rs:1032` (`now_ts = (block as i64) * SLOT_MS as i64 + CONFIRM_MS as i64` $\approx 1.864 \times 10^{11}$) vs `crates/arb-quote-exact/src/dlmm.rs:401-419` (`elapsed >= decay_period` → `vr = 0`).
    - **Remediation**: Anchor `replay.rs` `now_ts` to Unix epoch seconds (`t0_unix_sec + ((block - b0) * 400 / 1000)`).

11. **`SYN-H11` [`A3-H4`] — `replay.rs` Drops All 7 `exact_*` Counters From Summary JSON & `calibration/optuna_arb.py` Optimizes Un-Resized Bang-Bang MILP PnL**:
    - **Proof**: `src/bin/replay.rs:96-103, 580-595`; `calibration/optuna_arb.py:45-51, 73-82, 149`.
    - **Remediation**: Serialize all 7 `exact_*` fields in `src/bin/replay.rs:580-595` and update `calibration/optuna_arb.py` to invoke `--exact` optimizing `exact_pnl_sum`.

12. **`SYN-H12` [`A3-H5`] — `replay.rs` Lacks Cross-Block `RecentPoolTracker` / Pool-Mutation Dedup & Contest/Revert Discounting, Multi-Counting Resting Pools**:
    - **Proof**: `src/bin/replay.rs:882-929, 970-1016, 1074-1149` vs `src/hot_loop.rs:151, 1242, 1487`.
    - **Remediation**: Suppress repeated execution of identical `(pools, directions)` across consecutive eval slots until a constituent pool mutates on the tape, add optional `RecentPoolTracker` parity, and apply survival/revert expectation discounting.

13. **`SYN-H13` [`A3-H6` + `Part 3` §4.5] — Substreams `build_watchset.py` Omits `AmmConfig`, PumpSwap, `DynamicTickArray`, & V4 Pools; Watchset Manifests Drift (`9,308` vs `8,039` vs `4,798`); Zero `.jsonl`/`.gz` Tapes Exist Locally**:
    - **Proof**: `subsrtreams/tape_kit/{build_watchset.py:13-20, MANIFEST.md:4,17-18,28-29, watchset.json, substreams.yaml, chunks/chunk_0..4.yaml}`.
    - **Remediation**: Add CLMM/CPMM `AmmConfig`, `DynamicTickArray`, bitmap extensions, and RPC-seeded V4 pools to `build_watchset.py`; reconcile `substreams.yaml`/`MANIFEST.md`; restore `tape_merged.jsonl.gz` from Restic `c5d460ee` or re-extract via `chunks/chunk_0..4.yaml`.

14. **`SYN-H14` [`SEC-02` + `SEC-04`] — Hardcoded AllenHark Key Live at `HEAD` in 4 Tracked Files, Plaintext `SUBSTREAMS_API_KEY` in `REPRISE:74`, OneDrive Master-Secret Sync, & 57.8 MB Git History Bloat**:
    - **Proof**: `ROADMAP.md:673,730,1130`, `docs/archive/2026-11-05_allenhark/allenhark_ah8_request.md:11,29`, `Frankfurt_Ubuntu_RT/scripts/{probe_both_services.sh:20,24, test_relay_auth.sh:3}` (`<REDACTED:len=23>`); `REPRISE_PALLAS_SOLANA_ARB.md:74` (`<REDACTED:len=39>`); `access_server_storage.txt:47-51,84,101-102,206`; commits `cca8fa2`, `5416e07`, `bda165c`.
    - **Remediation**: Scrub all 8 tracked AllenHark key lines in repo, redact `REPRISE:74` and rotate `SUBSTREAMS_API_KEY`, move `access_server_storage.txt` & `build_env.bat` secrets out of OneDrive (`~/.secrets/`), and rotate/re-encrypt `restic.env.gpg` asymmetrically if kept tracked.

15. **`SYN-H15` [`SEC-03`] — Partial & Fail-Open `{ENV_VAR}` Expansion, Empty-Key `BlockrazorClient`, Unredacted `#[derive(Debug)]`, & Missing `deny_unknown_fields`**:
    - **Proof**: `crates/arb-config/src/lib.rs:9, 61-73, 78, 372, 415-451, 461, 500-508, 548`; `crates/arb-network/src/blockrazor.rs:71-100`; `config_frankfurt_rt.toml:23-24`.
    - **Remediation**: Expand `{VAR}`/`${VAR}` fail-closed across all URL/token fields at `AppConfig::load`, reject empty `api_key` in `BlockrazorClient::new`, implement redacted `Debug` on config structs, and add `#[serde(deny_unknown_fields)]`.

16. **`SYN-H16` [`OPS-01` + `OPS-02` + `A1` §1.3] — Dangerous 9-Config Fleet Drift & Un-Guarded Mainnet TX Capability in PoC Binaries/Scripts**:
    - **Proof**: `config_devnet.toml:71`, `config_mainnet_canary.toml:82,105`, `config_poc_fork.toml:70`, `config_frankfurt.toml:120`, `config_live_minimal.toml:70,158`; `src/bin/poc_fork.rs:110-136,165,276`; `src/bin/poc_cpmm_swap.rs:65-89,71,194`; `tools/fork_landing_test.py:11-27`; `crates/arb-config/src/lib.rs:1123-1150`; `tests/production_readiness.rs:478-488`.
    - **Remediation**: Default `dry_run = true` across shipped configs, fix `exact_max_slot_lag = 2` in `config_live_minimal.toml:70`, add `[erpc]`/`[blockrazor]` to `config_frankfurt.toml` & `config_mainnet_canary.toml`, set `sol_usd_price` across configs, expand `test_shipped_configs_parse` to all tracked configs, and enforce `getGenesisHash != MAINNET_GENESIS` guards in `poc_fork.rs` & `poc_cpmm_swap.rs`.

17. **`SYN-H17` [`BLD-WIN-01` + `BLD-WIN-02` + `A2-H07`/`TST-01`] — Windows Workspace Build Blocked (`openssl-sys` Missing Perl + `highs-sys` Missing `libclang.dll`) & Broken Root Test `tests/trading_flow_audit.rs:138`**:
    - **Proof**: `build_env.bat:3` (`C:\Users\EVROSIS\tools\strawberry\perl\bin` missing; `C:\Program Files\OpenSSL-Win64` is incompatible OpenSSL `4.1.0`), `build_env.bat:8` (`C:\Users\EVROSIS\tools\libclang\bin` missing); `tests/trading_flow_audit.rs:138` vs `crates/arb-executor/src/tx_builder.rs:307-311` (`1adc8de`).
    - **Remediation**: Restore portable Strawberry Perl + LLVM `libclang.dll` under `C:\Users\EVROSIS\tools\` and update `tests/trading_flow_audit.rs:137-140` for `dex_cpi` empty carrier `program_id`.

18. **`SYN-H18` [`A2-P06` + `A2-P07` + `A1` §2] — `ANNEXE_MIGRATION_PALLAS.pdf` BlockRazor Path Doubling, Wrong HTTP Methods, 2000× Flash-Fee Rounding Bug, & ~25 Hallucinated Repo Filenames**:
    - **Proof**: `ANNEXE_MIGRATION_PALLAS.pdf` pp.2–7, 10, 13, 18 vs `crates/arb-network/src/blockrazor.rs:68-104, 148, 185` and `crates/arb-config/src/lib.rs:10-41`.
    - **Remediation**: Use regional base URL `https://frankfurt.solana.blockrazor.io` (without `/sendTransaction` suffix), `GET /getTipAccounts`, `POST /health`, integer lamport ceiling `(borrow_lamports + 99_999) / 100_000`, and verified repo paths (Section 7.2).

---

### 1.3 `MEDIUM` Findings (12)

1. **`SYN-M01` [`A2-M01`] — `div_euclid(0)` Process Abort on Malformed `tick_spacing == 0`**:
   - **Proof**: `crates/arb-executor/src/dex_cpi/{raydium_clmm.rs:60-62,158, orca_whirlpool.rs:59-61,147}` + `Cargo.toml:179` (`panic = "abort"`). Guard `tick_spacing == 0` with `Err(DexCpiError::InvalidPoolData(...))`.
2. **`SYN-M02` [`A2-M02`] — `arb-rt` Pins Main Thread *After* `#[tokio::main]` Spawns Workers; Config Fields Unused**:
   - **Proof**: `src/main.rs:16, 39-44`, `crates/arb-rt/src/lib.rs:53`, `crates/arb-config/src/lib.rs:615-624` (`network_cpu`, `execution_cpu`, `prefault_stack_bytes` unused).
3. **`SYN-M03` [`A2-M03`] — `arb-metrics` TX/PnL Counters Unwired in Production + `AtomicU64` Negative PnL Underflow**:
   - **Proof**: `crates/arb-metrics/src/lib.rs:168-171, 270-275, 300, 308` (`record_tx` & `record_profit` have zero production callers; `RelayType` lacks `Blockrazor`; `pnl_total_lamports: AtomicU64` wraps to `~1.844e19` on negative PnL).
4. **`SYN-M04` [`A2-M05` + `A3-M2`] — Premature `gate_passed_this_tick` & 30s `RecentPoolTracker` Claim Starve Runner-Ups**:
   - **Proof**: `src/hot_loop.rs:1143, 1484-1487` fire *before* account resolution, TX-size check, compile, `dry_run`, and `simulate_before_send`, halting runner-up walk and blacklisting hub pools for 30s on unsubmitted TXs.
5. **`SYN-M05` [`A2-M06`] — Non-Atomic Silent `decimals_store.tsv` Overwrite Failure on Windows**:
   - **Proof**: `crates/arb-graph/src/snapshot.rs:712-714` (`let _ = std::fs::rename(&tmp, path);` swallows Windows existing-target rename errors; contrast `crates/arb-gate/src/risk_manager.rs:200-204`).
6. **`SYN-M06` [`A3-M1`] — C1 Unscoped Decimals Queue Fetches Full Discovered Mint Universe**:
   - **Proof**: `crates/arb-graph/src/snapshot.rs:243-247`, `src/hot_loop.rs:173-189, 359-366` enqueue every non-zero pool mint for `getMultipleAccounts` (420 credits/batch) prior to USD liquidity or degree-2 cycle candidacy.
7. **`SYN-M07` [`A3-M3`] — `exact_max_slot_lag = 0` Documentation vs Implementation Inversion**:
   - **Proof**: Comments at `crates/arb-config/src/lib.rs:284`, `src/hot_loop.rs:973`, and `src/bin/replay.rs:1034` state `0 = disabled`, whereas `AccountStore::build_at_slot` (`crates/arb-quote-exact/src/store.rs:350-358, 176-186`) enforces strict `stored == requested`.
8. **`SYN-M08` [`A3-M4`] — `argmax_unimodal_int` Left-Bias on Wide Integer Plateaus & 1-Lamport `f64` Ceil Overcharge**:
   - **Proof**: `crates/arb-solver/src/sizing.rs:260-313, 330` shrinks left on flat quantization plateaus wider than `SCAN = 8` and evaluates `(q as f64 * (1.0 + linear_cost_rate)).ceil() as i128` (`1_000_010_001` vs exact `1_000_010_000` at 1 SOL).
9. **`SYN-M09` [`A3-M5`] — Detection-Stage Parser & Tick-Cache Divergences**:
   - **Proof**: CPMM hardcoded 25 bps & `vault_deduct: (0,0)` (`crates/arb-dex-parsers/src/raydium_cpmm.rs:46,52`); DLMM missing `10^base_fee_power_factor` & surge fee (`crates/arb-dex-parsers/src/meteora_dlmm.rs:45-46`); Whirlpool integer bps truncation (`crates/arb-dex-parsers/src/orca_whirlpool.rs:15`); CLMM missing bit-4 swap-disabled check (`crates/arb-dex-parsers/src/raydium_clmm.rs:12,31-33`); virtual $L/\sqrt{P}$ USD depth inflation (`crates/arb-graph/src/snapshot.rs:863-881`); permanent `tick_spacing = 1` cache corruption when Orca `FixedTickArray` streams before parent `Whirlpool` (`crates/arb-network/src/grpc_stream.rs:448-466`, `crates/arb-dex-parsers/src/tick_array.rs:79,89`, `crates/arb-graph/src/snapshot.rs:317-349`).
10. **`SYN-M10` [`A3-M6`] — Unlicensed Upstream Reference in `arb-quote-exact` Meteora DLMM Quoter**:
    - **Proof**: `crates/arb-quote-exact/src/{lib.rs:25-27, dlmm.rs:1-14}` cites `MeteoraAg/dlmm-sdk @ 1532e54`, whose upstream repo lacks an open-source license file.
11. **`SYN-M11` [`OPS-03`] — Kill-Switch Path Split-Brain, Missing `SIGTERM`/`SIGINT` Handler, & Unsettled `pending_txs`**:
    - **Proof**: `"/opt/solana-arb/stop.txt"` vs `"kill.txt"` across configs; zero `tokio::signal` handler despite `RUNBOOK.md:135` `pkill -f`; `break` at `src/hot_loop.rs:249` skips `pending_txs` settlement (`L270-343`); no pre-boot kill-switch check (`src/main.rs:339-567`).
12. **`SYN-M12` [`OPS-04` + `Part 3` §4] — Git Sync & Local Artifact Drift**:
    - **Proof**: Stale `RUNBOOK.md:21,267` (`9972469`/`bc08013` vs `68e6222`), orphan `refs/remotes/server/main` (`143e728`), uncommitted `subsrtreams/tape_kit/{MANIFEST.md, make_chunks.py, chunks/, spkg/}`, `tools/run_engine.sh:6` referencing gitignored `config_live5.toml`, empty `dataSlice={0,0}` `cpmm.json` (`55.3 MB`), and UTF-16LE-corrupted `docs/soak_artifacts/soak_6h_gprime.log.gz` (`b'\xff\xfe\x1f\x00'`).

---

### 1.4 `HYGIENE` Findings (5)

1. **`SYN-Y01` [`A2-Y01` + `SEC-05`] — Keypair Loader Edge Cases & PoC Binary Hygiene**:
   - **Proof**: `crates/arb-executor/src/keypair.rs:29-58` skips `~`/`.exists()` on `SOLANA_KEYPAIR`; `crates/arb-executor/src/tx_compiler.rs:170-177` omits Windows `USERPROFILE`; `src/bin/poc_fork.rs:131,171-188` & `src/bin/poc_cpmm_swap.rs:84-88` write `0644` keypairs and pass `"SOL"` vs `WSOL` + `9.0` bps; `tests/pre_deploy_audit.rs:261` scans only `"crates"`, missing `"src"`.
2. **`SYN-Y02` [`A2-Y02` + `Part 3` §3.1] — Dead Legacy Router/Bundle Code & 7 Compiler Warnings**:
   - **Proof**: Dead functions in `crates/arb-executor/src/dex_router_cpi.rs:144-283`, `crates/arb-executor/src/tx_compiler.rs:152`, `crates/arb-executor/src/solana_tx.rs:29-56,178-235,290-370`, `crates/arb-network/src/http_client.rs:42-95`, `crates/arb-network/src/jito_submitter.rs:147-210`, plus 7 unused-import/constant warnings in `crates/arb-executor/src/dex_cpi/*.rs` under default features.
3. **`SYN-Y03` [`A3-Y1`] — Missing Per-File Apache-2.0 §4(b) Modification Notices in Vendored CLMM Math**:
   - **Proof**: `crates/arb-quote-exact/src/raydium_clmm/vendor/*.rs` (summarized in `vendor/mod.rs:1-8` + `LICENSE-raydium-clmm`, missing individual per-file change headers).
4. **`SYN-Y04` [`A1` + `A2-Y03` + `TST-02`] — Stale Engineering Docs & `9 bps` Comments**:
   - **Proof**: `AGENTS.md:15-17` (`test_program_ids_count` already fixed in `d133011`); `docs/{BLOCKERS,VIABILITY,ENGINEER_BRIEFING,2026-11-06_MILESTONE_DIRECT_CPI,2026-11-06_INCIDENT_REPORT}.md` claiming B1/B2 are unbuilt; stale `9 bps` comments in `crates/arb-config/src/lib.rs:678` & `crates/arb-graph/src/sizing.rs:272,465`.
5. **`SYN-Y05` [`A4` §1.3] — `.gitignore` Gaps for Env, Keypair, Kill-Switch, & Decimals Files**:
   - **Proof**: `.gitignore:1-99` omits `*kp*.json` (`poc_kp.json`), `*.env` (`secrets.env`, `restic.env`), `kill.txt`, `stop.txt`, and `decimals_store.tsv`.

---

## 2. 50-Entry Docs-vs-Reality Claim Ledger (`CL-01`..`CL-50`)

### 2.1 External Resumption Brief (`REPRISE_PALLAS_SOLANA_ARB.md`)
| ID | Source (`file:line`) | Documented Claim | Verdict | Ground-Truth Evidence (`file:line` / Commit) |
|---|---|---|---|---|
| `CL-01` | `REPRISE_PALLAS_SOLANA_ARB.md:29-32` | Hosts `185.191.119.28` (destroyed `2026-11-06`) and `185.191.119.29` (killed `2026-11-14`) are dead; `0` active servers remain | **VERIFIED** (infra) / **UNVERIFIABLE** (cloud console offline) | Consistent with `RUNBOOK.md:21` and local repo stopping at `68e6222`; `104.238.181.77` is Hoolink prod (off-limits) |
| `CL-02` | `REPRISE_PALLAS_SOLANA_ARB.md:40-44` | `solana-arb` has 5 direct-CPI builders (`raydium_cpmm`, `raydium_v4`, `orca_whirlpool`, `raydium_clmm`, `meteora_dlmm`) and `arb-quote-exact` | **VERIFIED** (builders) / **STALE** (routing) | Builders exist in `crates/arb-executor/src/dex_cpi/*.rs`, **but** `src/hot_loop.rs:615-620` & `src/bin/replay.rs:777-782` exclude `"raydium_cpmm"` (`SYN-H01`) |
| `CL-03` | `REPRISE_PALLAS_SOLANA_ARB.md:64,75-78` | `ERPC_API_KEY`, `ERPC_EDGE_KEY`, and `BLOCKRAZOR_API_KEY` are **"Manquante"** | **FALSE** | All 3 exist locally in `build_env.bat:11` (`<REDACTED:len=96>`), `build_env.bat:13` (`<REDACTED:len=96>`), and `build_env.bat:15` (`<REDACTED:len=36>`) |
| `CL-04` | `REPRISE_PALLAS_SOLANA_ARB.md:74` | `SUBSTREAMS_API_KEY` status table entry | **VERIFIED** (leak alert) | Embeds live plaintext token (`<REDACTED:len=39>`) in OneDrive-synced Desktop Markdown (`SYN-H14`) |
| `CL-05` | `REPRISE_PALLAS_SOLANA_ARB.md:67,90` | Pallas listens on `:8080` (business API) and `:9100` (`/health`, `/ready`, `/metrics`) | **VERIFIED** | Matches `okx/dex-solana-binary` & `pallas-architecture-blockrazor.pdf` p.1; disproves `ANNEXE_MIGRATION_PALLAS.pdf` p.17 (`:8080/health`) |

### 2.2 Root Markdown Files
| ID | Source (`file:line`) | Documented Claim | Verdict | Ground-Truth Evidence (`file:line` / Commit) |
|---|---|---|---|---|
| `CL-06` | `README.md:9,18-24` | Project `PAUSED` at `bc08013` on host `82.24.88.202`, 672 passing tests | **STALE** | `HEAD` is `68e6222` (20+ commits ahead); `82.24.88.202` destroyed `2026-11-06`; workspace has `718` static `#[test]`s |
| `CL-07` | `README.md:21-22,40,95` | eRPC Geyser endpoint is `https://grpc-far-point.erpc.global` | **STALE** (split) | Matches `config.toml:131` & `config_frankfurt_rt.toml:159`; contradicts `config_live5.toml:140`, `config_live_minimal.toml:150`, `config_poc_fork.toml:140`, and `RUNBOOK.md:48` (`grpc-fra1-1.erpc.global`) |
| `CL-08` | `README.md:98` | Kamino flashloan fee = `0.1 bp` (`flashLoanFeeSf = 1e-5`) | **VERIFIED** | `crates/arb-executor/src/flashloan.rs:130-132` (`0.1`) & required `FeesConfig::kamino_flash_fee_bps` (`crates/arb-config/src/lib.rs:154`) = `0.1` in all 9 TOMLs (stale `9 bps` doc-comment at `lib.rs:678`) |
| `CL-09` | `README.md:107-115` | Execution routes swaps via OKX DEX Router (`6m2CDdhRgxpH4WjvdzxAYbGxwdGUz5MziiL5jek2kBma`) | **FALSE / STALE** | `6m2CDdhR...` closed on mainnet; replaced by direct `dex_cpi` in `bda165c` (`crates/arb-executor/src/tx_compiler.rs:304-320`) |
| `CL-10` | `STATUS.md:6-27` | 5-venue direct CPI wired into `tx_compiler` at `bda165c` and proven on Surfpool fork | **VERIFIED** (executor) / **FALSE** (live graph) | `tx_compiler.rs:304-320` & `dex_cpi/mod.rs:25-31` wire all 5, **but** `hot_loop.rs:615-620` & `replay.rs:777-782` block `"raydium_cpmm"`, and `meteora_dlmm.rs` has `SYN-F02`/`SYN-F03` |
| `CL-11` | `STATUS.md:20` | Kamino flashloan PoC repays `1.0009` SOL (`9 bps`) | **STALE** | `docs/p42_flash_loan_validation.md` & `flashloan.rs:115-132` confirm on-chain fee is `0.1 bp` (`1.00001` SOL), and `tx_builder.rs` passes principal to `FlashRepay` |
| `CL-12` | `STATUS.md:105-112` | `arb-quote-exact` expanded from 12 to 64 mainnet swap fixtures | **VERIFIED** | `crates/arb-quote-exact/tests/fixtures/mainnet/*.json` contains **64** fixtures (13 V4, 15 CPMM, 12 CLMM, 12 Whirlpool, 12 DLMM) |
| `CL-13` | `STATUS.md:150-155` | `erpc.vault_rpc_poller` defaulted to `false` on `2026-11-03` | **VERIFIED** | `crates/arb-config/src/lib.rs:408-409` (`#[serde(default)] pub vault_rpc_poller: bool` = `false`); `false` in every `[erpc]` config |
| `CL-14` | `RUNBOOK.md:3,20-27` | System `ACTIVE` on `ubuntu@185.191.119.28` at commit `9972469` | **STALE** | Repo is at `68e6222` (10 commits ahead); host `185.191.119.28` destroyed `2026-11-06` (`REPRISE:29`) |
| `CL-15` | `RUNBOOK.md:48` | eRPC Geyser endpoint is `grpc-fra1-1.erpc.global` | **STALE** (split) | True in 3 configs (`live5`, `live_minimal`, `poc_fork`); false in 2 (`config.toml`, `frankfurt_rt`); missing `[erpc]` in 4 configs |
| `CL-16` | `RUNBOOK.md:83` | Graceful stop via `touch /opt/solana-arb/stop.txt` | **STALE / HAZARDOUS** | Default at `crates/arb-config/src/lib.rs:350-352` + 4 configs use `/opt/solana-arb/stop.txt`, while 5 configs override to `"kill.txt"` (`SYN-M11`) |
| `CL-17` | `RUNBOOK.md:124-128,179,183` | `restic.env.gpg`, `decimals_store.seed.tsv`, and `tools/fork_shim.py` exist in repo | **VERIFIED** | All 3 exist on disk at `HEAD = 68e6222` |
| `CL-18` | `AGENTS.md:15-17` | `test_program_ids_count` is a known failure expecting `7` vs `6` | **STALE / FALSE** | Fixed in `d133011` (`crates/arb-dex-parsers/src/lib.rs:243-245` asserts `6`; passes `49/49`) |
| `CL-19` | `ROADMAP.md:1-60,450-517` | Phases 1–4 roadmap tracking AllenHark colocation, OKX router CPI, ShredStream | **STALE** | AllenHark purged in code (`d3c5ca5`, though 8 key lines remain at `HEAD` in `SYN-H14`), OKX router replaced by `dex_cpi`, ShredStream unwired |
| `CL-20` | `ARCHITECTURE_ASCII.md:345,353,843` | BlockRazor `https://solana-frankfurt.blockrazor.io/sendTransaction`, `GET /tipAccounts`, Jito `mainnet.blockrazor-quic.com` | **FALSE** | Untracked file (`??`): real URL is `https://frankfurt.solana.blockrazor.io`, `GET /getTipAccounts` (`blockrazor.rs:148`), Jito `*.mainnet.block-engine.jito.wtf` |
| `CL-21` | `BINARY_ARBITRAGE_MECANIQUE.md:390,419,480-540` | Kamino fee = `9 bps`, execution via OKX `swap_tob_v3`, dense $W^L$ cycle reconstruction | **STALE** | Kamino fee is `0.1 bp`; direct `dex_cpi` (`bda165c`); cycle search uses `arb_tropical::oracle::find_simple_cycles` (`hot_loop.rs:795`) |
| `CL-22` | `PHASE_H_SESSION_RECAP_2026-04-27.md` & `MAINNET_BETA_DRYRUN_SESSION_2026-04-28_21H.md` | April 27–28, 2026 soak logs (`MAX_LOG_RATE = 5.0`, H-series fixes, AllenHark VM) | **STALE** (historical) | Code guards (`MAX_LOG_RATE = 5.0`, H8, H-5) remain **VERIFIED**, while AllenHark & OKX assumptions are superseded |

### 2.3 Root PDFs (Tracked & Untracked)
| ID | Source (`pdf:page`) | Documented Claim | Verdict | Ground-Truth Evidence (`file:line` / Commit) |
|---|---|---|---|---|
| `CL-23` | `ANNEXE_MIGRATION_PALLAS.pdf` pp.1–4,6–7,10–11 | 11 crates + 2 bins and ~25 module names (`alt.rs`, `compiler.rs`, `decimals.rs`, `vault.rs`, `risk_mgr.rs`, etc.) | **FALSE** | Untracked PDF (`??`): 12 sub-crates + root + 4 bins; ~25 module filenames are hallucinated (Section 7.2) |
| `CL-24` | `ANNEXE_MIGRATION_PALLAS.pdf` p.5 | `AppConfig` parses `[dex_parsers]`, `[quote_exact]`, `[graph]`, `[tropical]`, `[mlofi]`, `[synth_edges]` | **FALSE** | Zero of those 6 sections exist in `crates/arb-config/src/lib.rs:10-41` |
| `CL-25` | `ANNEXE_MIGRATION_PALLAS.pdf` p.6 & `solana-arb-whitepaper.pdf` pp.5,38 | `grpc_stream` uses 12 parallel gRPC sub-streams (`GEYSER_STREAMING_CHUNK_COUNT=12`) & full RPC backfill on reconnect | **FALSE** | Zero matches in `crates/arb-network/src/grpc_stream.rs:1-600`; single gRPC stream, no RPC backfill |
| `CL-26` | `ANNEXE_MIGRATION_PALLAS.pdf` p.11, `RUNBOOK_ARBITRAGE_BOT.pdf` p.22, `solana-arb-whitepaper.pdf` pp.54–56 | Nov 6 29M eRPC credit exhaustion was caused by `erpc.vault_rpc_poller = true` in `config_poc_fork.toml` | **FALSE** | `config_poc_fork.toml:153` has `vault_rpc_poller = false` (off since Nov 3). Real causes (`docs/2026-11-06_INCIDENT_REPORT.md:46-81`): unpersisted decimals + pump.fun churn + orphan PID `120319` + Surfpool lazy-fetch |
| `CL-27` | `ANNEXE_MIGRATION_PALLAS.pdf` p.17 | Pallas `/health` and `/ready` live on `http://127.0.0.1:8080` | **FALSE** | Pallas `:8080` is business API (`404` on `/health`); `/health`, `/ready`, `/status`, `/metrics` live on `127.0.0.1:9100` |
| `CL-28` | `RUNBOOK_ARBITRAGE_BOT.pdf` pp.6,11–12,15,17,27–28 | Launch via `solana-arb --config ... --env-file ...`; eRPC `frankfurt.erpc.global`; Prometheus `:9100/metrics` | **FALSE** | `src/main.rs:33-35` takes bare positional `<config_path>` only; `frankfurt.erpc.global` is fabricated; `solana-arb` Prometheus is `127.0.0.1:9091` (`arb-config/src/lib.rs:754`) |
| `CL-29` | `pallas-architecture-blockrazor.pdf` p.1 | External OKX Pallas diagram (`dex-solana-api` `:8080`/`:9100` -> BlockRazor Frankfurt + `proVF4pMX...`) | **VERIFIED** (external ref) | Accurately depicts external Pallas deployment, **not** `solana-arb` internals |
| `CL-30` | `solana_chemins_ouverts.pdf` & `SOLANA_ARB_chemins_ouverts_v2.1.pdf` | Open-path math, Kamino `0.1 bp` proof, 64-account lock limit, Nov 4 4-venue `is_routable` recommendation | **VERIFIED** (math) / **STALE** (OKX router) | Explicitly disclaims repo access (`v2.1` p.61,66); open paths are not implemented; explains why `hot_loop.rs:615-620` still masks `raydium_cpmm` |
| `CL-31` | `solana-arb-whitepaper.pdf` pp.1,3,13,24,43–44,53 | 11 crates + 1 bin, 7 TOMLs, 12 fixtures, `config_live_minimal.toml` `dry_run=false`, `P14` tests all configs, `--env-file` | **FALSE** | 12 sub-crates + root + 4 bins; 9 TOMLs; **64** fixtures; `config_live_minimal.toml:74` has `dry_run=true`; `P14` checks 3/9 configs (`tests/production_readiness.rs:479`); no `--env-file` |
| `CL-32` | `solana-arb-whitepaper.pdf` pp.4,6–22,45–47 | 12-step `hot_loop.rs` pipeline, `arb-tropical` DFS, HiGHS MILP + `CpChain`/golden-section, `leg_amounts_raw`, 5-venue `dex_cpi` | **VERIFIED** (with caveats) | Matches pipeline structure, omitting the `raydium_cpmm` `is_routable` mask (`SYN-H01`) and runtime bugs (`SYN-F01`..`SYN-F07`) |

### 2.4 `docs/*.md`, `calibration/*`, & `subsrtreams/*`
| ID | Source (`file:line`) | Documented Claim | Verdict | Ground-Truth Evidence (`file:line` / Commit) |
|---|---|---|---|---|
| `CL-33` | `docs/INDEX.md:3-4,15-45` | State `ACTIVE` (`2026-11-06`, `9bd8d0b`), points to `BLOCKERS.md`/`VIABILITY.md` | **STALE** | Host `.28` destroyed; `HEAD` is `68e6222`; `BLOCKERS.md` B1/B2 claims are stale |
| `CL-34` | `docs/BLOCKERS.md:9-13,89-123` | B1 (no `arb-quote-exact` / `sizing.rs`) and B2 (no runner-up retry) are unbuilt fatal blockers | **FALSE / STALE** | Implemented in `arb-quote-exact`, `arb-solver/src/sizing.rs`, `arb-graph/src/sizing.rs`, `hot_loop.rs:866-1143`, `tests/sizing_retry.rs` (`ac42bbe`, `a13b35c`) |
| `CL-35` | `docs/BLOCKERS.md:30-65` | B0: OKX DEX router (`6m2CDdhR...`) closed on mainnet blocks all swaps | **STALE** (resolved) | Replaced in `bda165c` by 5-venue `dex_cpi` (`tx_compiler.rs:304-320`), subject to `SYN-F02`/`SYN-F03`/`SYN-H01` fixes |
| `CL-36` | `docs/VIABILITY.md:36-40,71-87,177-181` | MILP bang-bang sizing, single-candidate drop, and `replay --exact` are unbuilt | **FALSE / STALE** | Code is wired (`5ad04b2`), though empirical Gate 1–2 validation on a clean `--exact` tape remains open (blocked by `SYN-F04`, `SYN-H10`..`SYN-H13`) |
| `CL-37` | `docs/ENGINEER_BRIEFING.md:8-11,47-119` | *"Task C — Concave sizing"* and *"Raydium V4 vs CPMM disambiguation"* remain unbuilt | **FALSE / STALE** | Concave sizing is wired (`hot_loop.rs:866-1015`) and `dex_cpi/mod.rs:107-125` disambiguates via `accts.pool_program`; only `is_routable` (`SYN-H01`) was missed |
| `CL-38` | `docs/2026-11-06_MILESTONE_DIRECT_CPI.md:47-115` | Direct CPI proven on fork; MILP still sizes at `q = depth` ("Task C"); `0.09%` Kamino fee at `L73` | **PARTIAL / STALE** | Fork proofs **VERIFIED**; "Task C unbuilt" is **FALSE**; Kamino fee is `0.1 bp` (`0.001%`), not `0.09%` |
| `CL-39` | `docs/2026-11-06_INCIDENT_REPORT.md:1-87` | INC-1: 28.91M eRPC credits burned via unpersisted decimals + pump.fun churn + orphan PID `120319` + Surfpool | **VERIFIED** | Matches `mint_decimals.rs`, `arb-metrics` (`bc76607`), `decimals_store.seed.tsv`, and `68e6222` |
| `CL-40` | `docs/2026-11-06_INCIDENT_REPORT.md:88-112` | INC-2 (`OPEN`): Bang-bang `q = depth` sizing causes 100% gate rejections | **STALE / FALSE** | Concave integer resize (`plan_attempts_exact`) already landed in `a13b35c` |
| `CL-41` | `docs/ARCHITECTURE.md:48,385-386` | `config_frankfurt.toml` and `config_mainnet_canary.toml` connect to eRPC Geyser and BlockRazor | **FALSE** | Both files omit `[erpc]` and `[blockrazor]`, falling back to `http://your-frankfurt-yellowstone:10000` (`SYN-H16`) |
| `CL-42` | `docs/ARCHITECTURE.md:210-310` | Execution uses `dex_router_cpi` (OKX DEX Router) | **STALE** | `crates/arb-executor/src/tx_compiler.rs:304-320` dispatches `DexRouterSwap` to `dex_cpi::real::swap_ix`; `dex_router_cpi.rs` execution functions are dead |
| `CL-43` | `docs/SURFPOOL_POC.md:1-403` | Surfpool fork setup + discovery that `6m2CDdhR` is dead + `9972469` superseding banner | **VERIFIED** | Top banner accurately marks OKX verdict superseded by `dex_cpi`; `tools/fork_shim.py` exists |
| `CL-44` | `docs/WIRING_AUDIT.md:1-92` | Pre-direct-CPI module wiring gap audit | **STALE** | Historical gaps wired in J0–J2 / M-series; `dex_router_cpi.rs` is now dead legacy code |
| `CL-45` | `docs/{TRADING_FLOW,REPO_TREE,DRYRUN_ROADMAP}.md` | Pre-`arb-quote-exact` / pre-`dex_cpi` flow & tree docs (11 crates, OKX router, f64 gate) | **STALE** | Omit `arb-quote-exact`, `dex_cpi/*`, `poc_fork`, `poc_cpmm_swap`, and `plan_attempts_exact` |
| `CL-46` | `docs/{SUBSTREAMS_AUDIT,THEGRAPH_ECOSYSTEM_AUDIT,EXTERNAL_REPOS_AUDIT}.md` | Substreams, The Graph, and external Solana DEX SDK reference audits | **VERIFIED** | Accurately document `solana-accounts-foundational`, `orca_whirlpools_core = "=1.0.4"`, and `raydium-clmm` vendor sources |
| `CL-47` | `docs/{WHITEPAPER_2026-04-28,SOAK_*,dryrun_M4_*,p37b_*,p42_*,p46_*}.md` | Dated April 2026 benchmark/soak/flashloan/RT validation records | **VERIFIED** (dated records) / **STALE** (`WHITEPAPER_2026-04-28`) | Bench/PoC records match `p37b_bench.rs` & `p42_flash_test.rs`; note `soak_6h_gprime.log.gz` is UTF-16LE-corrupted (`SYN-M12`) |
| `CL-48` | `calibration/{VERDICT.txt,WINNER_params.json}` | `arb_pareto` trial `#23` locked (`2,176.18 SOL` over `17,288` cycles on f64 holdout) | **VERIFIED** (f64 run) / **STALE** (not exact-validated) | Calibrated without `--exact`, optimizing un-resized MILP PnL (`SYN-H11`) with multi-counted resting pools (`SYN-H12`) |
| `CL-49` | `calibration/{README,OPTUNA_PLAYBOOK}.md` | 60,000-slot Substreams tape split (`10k` warmup / `30k` train / `20k` holdout) | **VERIFIED** (method) / **UNVERIFIABLE** (tape offline) | Raw `.jsonl.gz` tape is absent locally (`Part 3` §4.5); stored in off-site Restic snapshot `c5d460ee` |
| `CL-50` | `subsrtreams/{README.md,tape_kit/MANIFEST.md}` | Extraction kit watchset (`8,039` in prose vs `9,308` in `watchset.json`/`chunks` vs `4,798` in `substreams.yaml`) | **PARTIAL / DRIFTED** | Local `chunks/chunk_0..4.yaml` + `spkg/*.spkg` exist (`9,308` addrs), but `build_watchset.py` omits `AmmConfig` & V4 (`SYN-H13`) |

---

## 3. Reconciled Ground-Truth State Map (`HEAD = 68e6222`)

### 3.1 Workspace, Crates, Binaries & Working-Tree State
- **Cargo Workspace Members (13 total)**: Root `solana-arb` + 12 library crates under `crates/`:
  `arb-config`, `arb-dex-parsers`, `arb-executor`, `arb-gate`, `arb-graph`, `arb-math`, `arb-metrics`, `arb-network`, `arb-quote-exact`, `arb-rt`, `arb-solver`, `arb-tropical`.
- **Compiled Binaries (4 total)**:
  1. `solana-arb` (`src/main.rs:33-35`) — Positional `<config_path>` CLI only (defaults to `"config.toml"`). Requires `--features solana` for real V0 transaction compilation/signing.
  2. `replay` (`src/bin/replay.rs`, `required-features = ["solana"]`) — Offline Substreams `.jsonl`/`.jsonl.gz` tape evaluator (`--exact` supported).
  3. `poc_fork` (`src/bin/poc_fork.rs`, `required-features = ["solana"]`) — Surfpool fork multi-venue direct-CPI harness.
  4. `poc_cpmm_swap` (`src/bin/poc_cpmm_swap.rs`, `required-features = ["solana"]`) — Standalone CPMM swap & `--min-out` revert proof tool.
- **Pre-Fix Git Working Tree**: `HEAD == origin/main == 68e6222`; dirty `M Cargo.lock`, `M subsrtreams/tape_kit/MANIFEST.md`, `D rapport_mc.pdf`, plus 10 untracked items (`ANNEXE_MIGRATION_PALLAS.pdf`, `ARCHITECTURE_ASCII.md`, `RUNBOOK_ARBITRAGE_BOT.pdf`, `pallas-architecture-blockrazor.pdf`, `solana-arb-whitepaper.pdf`, `_ul`, `subsrtreams/tape_kit/{chunks/, make_chunks.py, spkg/}`).

### 3.2 Documented Defect Stack vs Actual `HEAD = 68e6222` Code Reality
| Defect ID | What Tracked Docs Claim (`BLOCKERS.md` / `VIABILITY.md` / `ENGINEER_BRIEFING.md`) | Verified Ground Truth at `68e6222` |
|---|---|---|
| **B0 — Closed OKX Router** | Open blocker (`6m2CDdhR...` dead) or solved across all 5 venues (`MILESTONE_DIRECT_CPI.md`) | **PARTIAL**: 5-venue `dex_cpi` landed (`tx_compiler.rs:304-320`) and `dex_router_cpi` execution is dead, **but** `raydium_cpmm` is masked out in `hot_loop.rs:615-620` & `replay.rs:777-782` (`SYN-H01`), and `dex_cpi/meteora_dlmm.rs` has fatal Y→X, writable-program, and PDA-seed bugs (`SYN-F02`, `SYN-F03`). |
| **B1 — Concave Exact Sizing** | Claimed **UNBUILT** ("Task C", MILP sizes every cycle at `q = depth`) | **DOCS STALE — BUILT & WIRED, WITH RUNTIME BUGS**: MILP (`arb-solver/src/lib.rs:88-125`) remains linear while post-solve integer concave resize (`arb-quote-exact`, `arb-solver/src/sizing.rs`, `arb-graph/src/sizing.rs`) is wired in `hot_loop.rs:984-993` & `replay.rs:1049-1064`, **but** breaks after 800 ms via `build_at_slot` (`SYN-F04`), lacks `tx_array_budget = 3` (`SYN-F05`), and is unwired in `optuna_arb.py` (`SYN-H11`). |
| **B2 — Runner-Up Walk** | Claimed **UNBUILT** (NOGO drops tick after 1 cycle) | **DOCS STALE — BUILT & WIRED**: Walks up to `16` ranked resized candidates (`hot_loop.rs:1014-1142`, `tests/sizing_retry.rs`), degraded by premature `gate_passed_this_tick` and `pool_tracker` claims (`SYN-M04`). |
| **A3 — Joint Cycle Freshness** | Cross-DEX vintage skew creates phantom cycles | **STILL OPEN / WORSE**: `mark_preblock_touched` is never called in live code (`SYN-H09`), `PoolReserves` drops `slot`, `stale_pool_ttl_ms` reaches `169.4s`, and `build_at_slot` conflates mutation slot with verified slot (`SYN-F04`). |
| **B3 — Replay Contest Model** | Replay assumes 100% uncontested execution | **STILL OPEN / WORSE**: Assumes 100% fill + `$0` revert cost AND lacks cross-block `RecentPoolTracker`/pool-mutation dedup, harvesting resting pools repeatedly across slots (`SYN-H12`). |
| **C1 — Decimals RPC Scope** | Fetches full mint universe | **MITIGATED BY `decimals_store.tsv`, STILL UNSCOPED**: Cold-start storm fixed, but owner-mode Geyser still enqueues every live memecoin mint prior to USD/degree filtering (`SYN-M06`). |

### 3.3 Live Heartbeats, Watchdogs, Flashloan Fee & Metrics Ground Truth
- **Geyser silence watchdog** (`src/hot_loop.rs:285-305`): Logs warning after `30s` of Geyser silence (throttled every 150 ticks); stream reconnects with `500ms -> 30s` exponential backoff live in `crates/arb-network/src/grpc_stream.rs:290-335`.
- **BlockRazor keepalive** (`src/main.rs:433-451`): Pings `POST https://frankfurt.solana.blockrazor.io/health` every `30s` when enabled.
- **Jito tip floor** (`src/hot_loop.rs:94-118`): Polls `https://bundles.jito.wtf/api/v1/bundles/tip_floor` every `60s`.
- **Kamino flashloan fee** (`crates/arb-executor/src/flashloan.rs:130-132`): Verified `0.1 bp` (`1e-5`, integer ceiling repay fee).
- **Prometheus exporter** (`crates/arb-config/src/lib.rs:754`): Defaults to `127.0.0.1:9091` (distinct from Pallas `:9100`).

---

## 4. End-to-End 7-Venue DEX Coverage Matrix (`HEAD = 68e6222`)

| Venue | Program ID | Geyser (`all_program_ids`) | Parser (`arb-dex-parsers`) | Graph `is_routable` | Exact Quoter (`arb-quote-exact`) | Direct CPI (`dex_cpi`) | Baseline Status at `68e6222` |
|---|---|---|---|---|---|---|---|
| `raydium_v4` | `675kPX9MHTjS2zt1qfr1NYHuzeLXfQM9H24wFSUt1Mp8` | YES | YES (`raydium_v4.rs`) | YES | YES (`13` fixtures, `0` err) | YES (`[0x10]`, 8 accts, 17B) | **LIVE** (subject to `SYN-F01`, `SYN-F04`) |
| `raydium_cpmm` | `CPMMoo8L3F4NbTegBCKVNunggL7H1ZpdTHKxQB5qKP1C` | YES | YES (`25bp` hardcoded: `SYN-M09`) | **NO — MASKED OUT** | YES (`15` fixtures, `0` err) | YES (`8fbe5adac41e33de`, 13 accts, 24B) | **BLOCKED BY `hot_loop.rs:615-620` (`SYN-H01`)** |
| `raydium_clmm` | `CAMMCzo5YL8w4VFF8KVHrK22GGUsp5VTaW7grrKgrWqK` | YES | YES (`raydium_clmm.rs`) | YES | YES (`12` fixtures, `0` err) | YES (`f8c69e91e17587c8`, 13 accts, 41B) | **BROKEN >800ms (`SYN-F04`) & >3 arrays/gaps (`SYN-F05`)** |
| `orca_whirlpool` | `whirLbMiicVdio4qvUfM5KAg6Ct8VwpYzGff3uctyCc` | YES | YES (`orca_whirlpool.rs`) | YES | YES (`12` fixtures, `0` err; `orca_whirlpools_core =1.0.4`) | YES (`f8c69e91e17587c8`, 11 accts, 42B, v1 SPL) | **BROKEN >3 arrays (`SYN-F05`) & Token-2022 (`SYN-H02`)** |
| `meteora_dlmm` | `LBUZKhRxPF3XUpBCjp4YzTKgLccjZhTSDM9YuVaPwxo` | YES | YES (missing power factor: `SYN-M09`) | YES | YES (`12` fixtures, `0` err) | **BROKEN** (`414b3f4ceb5b5b88`, 19 accts, 28B) | **FATAL ON Y→X, `bitmap_ext=None`, & PDA SEED (`SYN-F02`, `SYN-F03`)** |
| `pumpswap` | `pAMMBay6oceH9fJKBRHGP5D4bD4sWpmSwMn52FMfXEA` | YES | YES (`pumpswap.rs`) | NO (eclipses routable: `SYN-H01`) | NO (`0` fixtures) | NO | **VALUATION ONLY** (eclipsing bug in `arb-graph`) |
| `meteora_pools` | `Eo7WjKq67rjJQSZxS6z3YkapzY3eMj6Xy8X5EQVn5UaB` | NO (`d133011`) | NO | NO | NO | NO | **INTENTIONALLY UNSUBSCRIBED** (`all_program_ids().len() == 6`) |

---

## 5. Complete 9-File `config*.toml` Drift Matrix (`HEAD = 68e6222`)

*(Note: `<DEF: val>` indicates the key is absent from the TOML file and falls back to `crates/arb-config/src/lib.rs` `#[serde(default)]`.)*

| Parameter | `config.toml` | `config_devnet.toml` | `config_frankfurt.toml` | `config_frankfurt_rt.toml` | `config_live5.toml` *(gitignored)* | `config_live_minimal.toml` | `config_mainnet_canary.toml` | `config_poc_fork.toml` | `config_tokyo.toml` |
|---|---|---|---|---|---|---|---|---|---|
| `execution.dry_run` | `true` (`:62`) | **`false`** (`:71`) | `true` (`:100`) | `true` (`:84`) | `true` (`:70`) | `true` (`:74`) | **`false`** (`:82`) | **`false`** (`:70`) | `true` (`:59`) |
| `execution.simulate_before_send` | `true` (`:73`) | `true` (`:72`) | `true` (`:101`) | `true` (`:95`) | `true` (`:74`) | `true` (`:78`) | `true` (`:83`) | `true` (`:74`) | `true` (`:60`) |
| `execution.kill_switch_path` | `"kill.txt"` (`:63`) | `"kill.txt"` (`:74`) | `"/opt/solana-arb/stop.txt"` (`:105`) | `"/opt/solana-arb/stop.txt"` (`:85`) | `"kill.txt"` (`:71`) | `"kill.txt"` (`:75`) | `"/opt/solana-arb/stop.txt"` (`:85`) | `"kill.txt"` (`:71`) | `"/opt/solana-arb/stop.txt"` (`:63`) |
| `execution.exact_max_slot_lag` | `2` (`:83`) | `<DEF:2>` | `<DEF:2>` | `<DEF:2>` | `<DEF:2>` | **`200000`** (`:70`) | `<DEF:2>` | `<DEF:2>` | `<DEF:2>` |
| `execution.stale_pool_ttl_ms` | `60000` | `<DEF:60000>` | `<DEF:60000>` | `60000` | `169421` | `169421` | `<DEF:60000>` | `169421` | `<DEF:60000>` |
| `execution.compute_unit_limit` | `800000` | `800000` | `800000` | `800000` | `800000` | `800000` | `800000` | `800000` | **`400000`** (`:58`) |
| `wallet.keypair_path` | `~/.config/solana/id.json` | `/opt/solana-arb/keypair.json` | `/opt/solana-arb/keypair.json` | `/etc/solana-arb/keypair.json` | `~/.config/solana/id.json` | `~/.config/solana/id.json` | `~/.config/solana/arb-wallet.json` | `~/.config/solana/id.json` | `~/.config/solana/arb-wallet.json` |
| `network.rpc_url` / `rpc_ws_url` | public `mainnet-beta` | public `devnet` | public `mainnet-beta` | **unexpanded `{ERPC_EDGE_KEY}` (`:23-24`)** | public `mainnet-beta` | public `mainnet-beta` | public `mainnet-beta` | public `mainnet-beta` | public `mainnet-beta` |
| `erpc.enabled` / `grpc_endpoint` | `true` / `grpc-far-point.erpc.global` | **MISSING** (`your-devnet-yellowstone:10000`) | **MISSING** (`your-frankfurt-yellowstone:10000`) | `true` / `grpc-far-point.erpc.global` | `true` / `grpc-fra1-1.erpc.global` | `true` / `grpc-fra1-1.erpc.global` | **MISSING** (`your-frankfurt-yellowstone:10000`) | `true` / `grpc-fra1-1.erpc.global` | **MISSING** (`your-tokyo-yellowstone:10000`) |
| `erpc.rpc_endpoint` | `edge.erpc.global?api-key={ERPC_EDGE_KEY}` | MISSING | MISSING | `edge.erpc.global?api-key={ERPC_EDGE_KEY}` | `edge.erpc.global?api-key={ERPC_EDGE_KEY}` | **`""`** (`:158`, public fallback!) | MISSING | `http://127.0.0.1:8899` | MISSING |
| `erpc.vault_rpc_poller` | `false` (`:141`) | `<DEF:false>` | `<DEF:false>` | `false` (`:165`) | `false` (`:153`) | `false` (`:163`) | `<DEF:false>` | **`false`** (`:153`) | `<DEF:false>` |
| `blockrazor.enabled` / `endpoint` | `true` / `frankfurt.solana.blockrazor.io` | **MISSING** | **MISSING** | `true` / `frankfurt.solana.blockrazor.io` | `true` / `frankfurt.solana.blockrazor.io` | `true` / `frankfurt.solana.blockrazor.io` | **MISSING** | `false` (`:162`) | **MISSING** |
| `yellowstone.pool_accounts` | `[]` | `[]` | `[]` | `[]` | `[]` | **4 pools** (`:118-123`) | `[]` | `[]` | `[]` |
| `scanner.sol_usd_price` | **`<DEF:0.0>`** | **`<DEF:0.0>`** | **`<DEF:0.0>`** | **`<DEF:0.0>`** | `95.0` (`:33`) | `95.0` (`:33`) | **`<DEF:0.0>`** | `95.0` (`:33`) | **`<DEF:0.0>`** |
| `brain.l_min..l_max` / `budget_sol` | `3..8` / `10.0` | `3..5` / `1.0` | `3..8` / `100.0` | `3..8` / `10.0` | `3..4` / `28.477` | **`2..4`** / `28.477` | `3..6` / `1.0` | `3..4` / `28.477` | `3..8` / `10.0` |
| `fees.kamino_flash_fee_bps` | `0.1` | `0.1` | `0.1` | `0.1` | `0.1` | `0.1` | `0.1` | `0.1` | `0.1` |
| `rt.enabled` / `metrics.enabled` | `false` / `false` | `false` / `false` | `true` / `true` | `true` / `true` | `false` / `false` | `false` / `false` | `true` / `false` | `false` / `false` | `true` / `false` |
| Tested in `test_shipped_configs_parse`? | YES | YES | YES | YES | **NO** | **NO** | YES | **NO** | YES |

---

## 6. Server Chronology & Redacted Secrets / Restic Backup Inventory

### 6.1 Complete Server Chronology
| Era / Dates | Host IP / Identifier | Spec & Provider | Historical Role | Verified Status (`2026-11-26`) |
|---|---|---|---|---|
| **Era 1** (`2026-04-19`..`11-05`) | `18.199.22.32` (`i-0ecf43c3ededd255e`) | AWS EC2 `r7i.xlarge` (`eu-central-1b`), Ubuntu 24.04 PREEMPT_RT | Initial Frankfurt RT host + legacy AllenHark relay | **RETIRED** (`Frankfurt_Ubuntu_RT/ACCESS.md:3-6`) |
| **Era 2** (`2026-11-05`..`11-06`) | `82.24.88.202` | Frankfurt Ubuntu VPS (`/home/ubuntu/solana-arb`) | eRPC + BlockRazor migration, 28.91M eRPC credit incident, source of Restic snapshots `c5d460ee`, `892401f8`, `71d25937` | **DESTROYED `2026-11-06`** (`README.md` / `STATUS.md` stale) |
| **Era 3** (`2026-11-06` evening) | `185.191.119.28` | Reprovisioned Frankfurt Ubuntu VPS | Surfpool fork PoC + holdout replay | **DESTROYED `2026-11-06`** (`RUNBOOK.md` falsely says `ACTIVE`) |
| **Out-of-Scope Prod** | **`104.238.181.77`** | **Vultr (`root`)** | **Live Hoolink production server** | **LIVE PRODUCTION — NEVER TOUCH UNDER ANY CIRCUMSTANCES** |
| **Era 4** (`2026-11-14`) | `185.191.119.29` | Ephemeral Ubuntu (`4c / 15 GB`) | Substreams `.spkg` smoke validation at block `463000000` + Pallas check | **KILLED `2026-11-14`** (**`0` active `solana-arb` hosts exist today**) |

*(Note: `31.10.171.112` recorded at `build_env.bat:10` is the operator's whitelisted workstation IPv4 on the eRPC dashboard.)*

### 6.2 Reconciled Redacted Secrets & Restic Backup Inventory (Zero Raw Values)
| Secret / Asset | Local Workstation Location (`file:line`) | Redacted Metadata | Restic Snapshot Presence | Doc Claim vs Reality & Required Action |
|---|---|---|---|---|
| `ERPC_API_KEY` (Geyser `x-token`) | `build_env.bat:11` | `<REDACTED:len=96>` | Snapshot `c5d460ee` (`secrets.env`) | `REPRISE:75` "Manquante" is **FALSE** — **AVAILABLE LOCALLY** |
| `ERPC_EDGE_KEY` (Edge RPC `?api-key=`) | `build_env.bat:15` + leaked in `live5..17.log` | `<REDACTED:len=36>` | Snapshot `c5d460ee` (`secrets.env`) | `REPRISE:76` "Manquante" is **FALSE** — **MUST ROTATE** (`SYN-F08` log/OneDrive leak) |
| `BLOCKRAZOR_API_KEY` (`apikey` header) | `build_env.bat:13` | `<REDACTED:len=96>` | Snapshot `c5d460ee` (`secrets.env`) | `REPRISE:78` "Manquante" is **FALSE** — **AVAILABLE LOCALLY** |
| `SUBSTREAMS_API_KEY` | `REPRISE_PALLAS_SOLANA_ARB.md:74` & `access_server_storage.txt:206` | `<REDACTED:len=39>` | Snapshot `c5d460ee` (`secrets.env`) | Misnamed `SUBSTREAMS_API_TOKEN` in `RUNBOOK.md:24` — **REDACT & ROTATE** (`SYN-H14`) |
| `RESTIC_REPOSITORY` | `access_server_storage.txt:47-50, 101` (`rest:https://<REDACTED>@user-api.erpc.global/v3/storage/restic/`) | `<REDACTED:len=120>` | Encrypted in tracked `restic.env.gpg` | `REPRISE:75` "chicken-and-egg" is **FALSE** — **AVAILABLE LOCALLY** |
| `RESTIC_PASSWORD` | `access_server_storage.txt:51, 102` | `<REDACTED:len=48>` | Encrypted in tracked `restic.env.gpg` | **AVAILABLE LOCALLY** (move out of OneDrive) |
| GPG Passphrase (`restic.env.gpg`) | `access_server_storage.txt:84` | `<REDACTED:len=32>` | Unlocks AES-256 `restic.env.gpg` (`cca8fa2`/`5416e07`) | Stored in plaintext alongside repo on OneDrive (`SYN-H14`) |
| Solana Hot Wallet (`Exxw4d1vMsWAd7wqBPVZkfP3PnWv68m23cqXysaWhcEB`) | Referenced at `access_server_storage.txt:132-141` (`0 SOL`) | 64-byte JSON keypair | Snapshot **`892401f8`** (`keypair.json`) | Recoverable via Restic `892401f8` |
| Legacy AllenHark Key | `ROADMAP.md:673,730,1130`, `docs/archive/.../allenhark_ah8_request.md:11,29`, `Frankfurt_Ubuntu_RT/scripts/{probe_both_services.sh:20,24, test_relay_auth.sh:3}` | `<REDACTED:len=23>` | Git history `0d96100` / `90510de` | Scrub all 8 live lines at `HEAD` (`SYN-H14`) |
| `OKX_API_KEY` / `OKX_SECRET_KEY` / `OKX_PASSPHRASE` | Absent everywhere | Not provisioned | Absent | **GENUINELY PENDING** OKX Typeform whitelist (`https://form.typeform.com/to/k0Axsial`) |

*(Historical Git Bundle Scan: All 5 bundles committed in `bda165c` and untracked in `4c61ae5` — `server_main.bundle`, `sync2.bundle`, `sync_audit.bundle`, `sync_playbook.bundle`, `sync_to_server.bundle` — plus `server_main.bundle`'s unmerged `refs/stash` `f8a7f31082` were scanned in isolation and contain **0 raw secrets**.)*

---

## 7. Untracked Root PDF Errata Tables (`ANNEXE_MIGRATION_PALLAS.pdf` & `RUNBOOK_ARBITRAGE_BOT.pdf`)

### 7.1 Ranked API, CLI, & Post-Mortem Errata
| Errata ID | Severity | Untracked PDF & Page | Erroneous PDF Specification | Verified Ground Truth (`okx/dex-solana-binary` & `solana-arb`) |
|---|---:|---|---|---|
| `A2-P01` | **FATAL** | `ANNEXE_MIGRATION_PALLAS.pdf` pp.6, 12, 17 | Probes `/health`, `/ready`, `/status` on `http://127.0.0.1:8080` | Port `:8080` is Business API (`404`); `/health`, `/ready`, `/status`, `/metrics` run on Ops `METRICS_PORT` **`:9100`** |
| `A2-P02` | **FATAL** | `ANNEXE_MIGRATION_PALLAS.pdf` pp.9, 12 | Calls `POST {base_url}/quote` for candidate screening | **No `/quote` endpoint exists** on `okx/dex-solana-binary` (`404`); `POST /swap-instruction` on `:8080` returns both `routerResult` and `instructionLists` |
| `A2-P03` | **FATAL** | `ANNEXE_MIGRATION_PALLAS.pdf` pp.12, 18 | Sends `input_mint`/`inputMint`, integer `amount`, `slippageBps`, `allowed_pools`; omits `userWalletAddress` | Returns `400`: Pallas requires `fromTokenAddress`, `toTokenAddress`, **decimal-string** `amount`, **required** `userWalletAddress`, percentage-string `slippagePercent`, `enableCyclicArbitrage`, `executionMode`, `useOkxSa` |
| `A2-P04` | **FATAL** | `ANNEXE_MIGRATION_PALLAS.pdf` pp.12, 18 | Parses top-level `data["instructions"]` and `data["outAmount"]` | Real envelope: `{ "code": "0", "msg": "", "data": { "routerResult": { "toTokenAmount": "..." }, "instructionLists": [...], "addressLookupTableAddresses": [...], "contextSlot": ... } }` |
| `A2-P05` | **FATAL** | `ANNEXE_MIGRATION_PALLAS.pdf` p.6 | Lists `JUP6LkbZbjS1jKKwapdHNy74zcZ3tLUZoi5QNyVTaV4` as `JUP` mint & `MeteoraDLDDUv0...` as `MET` | `JUP6Lkb...` is the **Jupiter v6 Program ID** (real JUP mint: `JUPyiwrYJFskUPiHa7hkeR8VUtAeFoSYbKedZNsDvCN`, `tokens.rs:109`); `'0'` in `MeteoraDLDDUv0...` is **invalid base58** |
| `CLI-P01` | **FATAL** | `RUNBOOK_ARBITRAGE_BOT.pdf` pp.6, 11–12, 15, 27–28; `whitepaper.pdf` p.53 | Runs `solana-arb --config <file> --env-file /home/ubuntu/secrets.env`; uses `frankfurt.erpc.global` & `:9100/metrics` | `src/main.rs:33-35` reads positional `args().nth(1)` only (`--config` crashes trying to open `./--config`); `frankfurt.erpc.global` does not exist; `solana-arb` metrics bind `127.0.0.1:9091` |
| `A2-P06` | **HIGH** | `ANNEXE_MIGRATION_PALLAS.pdf` pp.6, 10, 13, 18 | Sets BlockRazor `endpoint = ".../sendTransaction"`, `GET /tipAccounts`, `GET /health`, and `(in_sol * 1e-5).ceil() / 1e9` | `BlockrazorClient` appends `/sendTransaction` to `https://frankfurt.solana.blockrazor.io`, uses `GET /getTipAccounts` & `POST /health` (`blockrazor.rs:148,185`); `.ceil()` on SOL instead of lamports overcharges flash fee by `2000×` |
| `A2-P07` | **HIGH** | `ANNEXE_MIGRATION_PALLAS.pdf` pp.2–7, 11; `RUNBOOK_ARBITRAGE_BOT.pdf` p.22 | Invents ~25 filenames, 6 TOML sections (`[dex_parsers]`, `[quote_exact]`, etc.), 12 gRPC sub-streams, and blames `vault_rpc_poller = true` for the 29M eRPC burn | Zero of the 6 TOML sections exist (`arb-config/src/lib.rs:10-41`); single gRPC stream (`grpc_stream.rs`); `vault_rpc_poller` has been `false` since `2026-11-03` (`config_poc_fork.toml:153`) |

### 7.2 `ANNEXE_MIGRATION_PALLAS.pdf` Hallucinated Module Path → Real Repository Path Key
| Hallucinated Path in `ANNEXE_MIGRATION_PALLAS.pdf` | Real Ground-Truth Path in `solana-arb` |
|---|---|
| *"11 crates + 2 binaires"* (pp.1–2) | **12 sub-crates + root = 13 packages; 4 binaries** (`Cargo.toml:3-41`) |
| `arb-gate/src/risk_mgr.rs` (p.3) | `crates/arb-gate/src/risk_manager.rs` |
| `arb-gate/src/revert.rs` (p.3) | Inline `revert_window: VecDeque<bool>` in `src/hot_loop.rs:140-141, 660-685` |
| `arb-gate/src/util.rs` (`sane_fee`, p.3) | `crates/arb-math/src/lib.rs:24-27` |
| `arb-gate/src/cold_start.rs` (p.3) | `crates/arb-gate/src/pre_trade.rs` (`COLD_START_NO_EXACT_QUOTE`) |
| `arb-math/src/{cp,clmm,dlmm,slippage,vwap}.rs` (p.3) | `crates/arb-math/src/{lib.rs, clmm_math.rs}` |
| `arb-executor/src/flashloan/{router,kamino,solend}.rs` (p.3) | `crates/arb-executor/src/{flashloan.rs, kamino_flash.rs, solend_flash.rs}` |
| `arb-executor/src/{alt,confirm,compiler,builder,resolve,keys}.rs` (pp.3,7,10) | `crates/arb-executor/src/{alt_manager,confirmation,tx_compiler,tx_builder,account_resolver,keypair}.rs` |
| `arb-executor/src/dex_cpi/pda.rs` (p.10) | `crates/arb-quote-exact/src/pda.rs` + per-venue `crates/arb-executor/src/dex_cpi/*.rs` |
| `arb-graph/src/route.rs` (`RouteMapper`, p.7) | `crates/arb-executor/src/route_mapper.rs` |
| `arb-graph/src/{graph,candidates}.rs` (pp.7,11) | `crates/arb-graph/src/{lib,pipeline,sizing,snapshot,cycle_dedup}.rs` |
| `arb-network/src/{grpc,vault,decimals,jito,tip}.rs` (pp.4,6,10–11) | `crates/arb-network/src/{grpc_stream,vault_tracker,mint_decimals,jito_submitter,tip_oracle}.rs` |
| `arb-metrics/src/prom.rs` & `arb-rt/src/rt.rs` (p.4) | `crates/arb-metrics/src/lib.rs` & `crates/arb-rt/src/lib.rs` |

---

## 8. Workspace Build & Test Scoreboard + Local Data Inventory

### 8.1 Pre-Phase-B Baseline (`HEAD = 68e6222`, `CARGO_TARGET_DIR=C:/arb-target`)
- **Verbatim `--workspace` invocation before toolchain restoration**: Exited `101` on Windows due to two missing user-space directories referenced in `build_env.bat:3,8` (`SYN-H17`):
  1. `C:\Users\EVROSIS\tools\strawberry\perl\bin` missing → `openssl-sys v0.9.113` failed (`Command 'perl' not found`, while `C:\Program Files\OpenSSL-Win64` is incompatible OpenSSL `4.1.0` and Git MSYS2 Perl lacks `Locale::Maketext::Simple`).
  2. `C:\Users\EVROSIS\tools\libclang\bin` missing → `highs-sys v1.14.2` `bindgen` panicked at `bindgen-0.72.1\lib.rs:616:27` after MSVC `19.44.35229` built `highs.lib`.
- **Live-Executed Baseline Scoreboard Across All 10 Buildable Crates (`EXIT_CODE = 0`)**:

| Package / Target | Feature Gate | Baseline Status | Executed Pass | Executed Fail | Static `#[test]` (`#[ignore]`) | Key Proof / Notes |
|---|---|---|---:|---:|---:|---|
| `arb-config` | default | **PASS** | 34 | 0 | 34 (0) | 0 warnings |
| `arb-math` | default | **PASS** | 45 | 0 | 45 (0) | 0 warnings |
| `arb-dex-parsers` | default | **PASS** | 49 | 0 | 49 (0) | `test_program_ids_count` **PASSES** (`lib.rs:243-245`, expects `6`) |
| `arb-network` | default / `grpc` | **PASS** / blocked | 49 | 0 | 49 + 4 (1) | `erpc_probe_plain_vs_bidi_subscribe` `#[ignore]` at `grpc_stream.rs:706` |
| `arb-tropical` | default | **PASS** | 18 | 0 | 18 (0) | 0 warnings |
| `arb-gate` | default | **PASS** | 34 | 0 | 34 (0) | 0 warnings |
| `arb-executor` | default / `solana` | **PASS** / blocked | 137 | 0 | 137 + 20 (0) | 7 unused warnings under `not(feature = "solana")` |
| `arb-rt` | default | **PASS** | 4 | 0 | 4 (0) | Windows no-op guards verified |
| `arb-metrics` | default | **PASS** | 17 | 0 | 17 (0) | Loopback `/metrics` tests pass |
| `arb-quote-exact` | default + 2 int suites | **PASS** | 17 | 0 | 17 (0) | **63/63 `exact_in` mainnet swap fixtures at `0`-lamport error** + **108 Orca arrays / 8,520 ticks at `0` mismatches** |
| `arb-solver` | `default = ["highs"]` | Blocked (`highs-sys`) | — | — | 32 (0) | `lib.rs` (17) + `sizing.rs` (15) |
| `arb-graph` | default | Blocked (`highs-sys`) | — | — | 113 (0) | `lib` (32), `pipeline` (19), `sizing` (7), `snapshot` (45), `cycle_dedup` (10) |
| `solana-arb` (`replay` + 6 `tests/*.rs`) | root / `solana` | Blocked + **1 latent FAIL** | — | — | 145 (0) | `replay` (6) + `flaw_verification` (19) + `integration` (23) + `pre_deploy_audit` (35) + `production_readiness` (34) + `sizing_retry` (2) + `trading_flow_audit` (**26, 1 FAIL at `L138`**) |
| **PRE-WAVE-B0 BASELINE TOTAL** | — | **10/13 packages live** | **404** | **0** *(+1 latent)* | **718 (1)** | Toolchain paths `C:\Users\EVROSIS\tools\*` + `trading_flow_audit.rs:138` |

- **Wave B0 Toolchain-Restored 13-Package Pre-Fix Live Scoreboard (`HEAD = 68e6222`, Portable Strawberry Perl `v5.40.0` + `libclang.dll` `23.1.5` restored under `C:\Users\EVROSIS\tools\`)**:
  1. `cargo test --workspace --no-fail-fast` → Exit `101`: **`689 passed / 1 failed / 1 ignored`** across 32 targets (`21` unit/integration binaries + `11` doctest suites).
  2. `cargo test --workspace --features solana --no-fail-fast` → Exit `101`: **`696 passed / 1 failed / 1 ignored`** across 35 targets (`arb-executor` `138/138`, `arb-solver` `32/32`, `arb-graph` `113/113`, `arb-network` `52/0/1`, `replay` `6/6`, root `flaw_verification` `19/19`, `integration` `23/23`, `pre_deploy_audit` `34/34`, `production_readiness` `34/34`, `sizing_retry` `2/2`, `trading_flow_audit` **`25/26 — 1 FAIL`**).
  3. `cargo check --workspace --bins --examples --features solana` → Exit **`0`**: **`0 errors, 6 warnings`** across all 13 packages, 4 binaries, and 2 examples.
  - **Single Confirmed Pre-Fix Failure (`TST-01`)**: `tests/trading_flow_audit.rs:138:21` (`t2_flash_loan_repay_always_exceeds_borrow`: `left: "" != right: "6m2CDdhRgxpH4WjvdzxAYbGxwdGUz5MziiL5jek2kBma"`).
  - **Single Ignored Live Probe**: `crates/arb-network/src/grpc_stream.rs:706` (`erpc_probe_plain_vs_bidi_subscribe`).

### 8.2 Local Fixture, Log & Tape Readiness Summary
- **Valid Local Assets**: 64 real mainnet swap fixtures (`crates/arb-quote-exact/tests/fixtures/mainnet/*.json`, slots `466109772..466115205`), 2 Raydium V4 `.bin` fixtures, `cpmm2.json` (2 full CPMM pools), `pools.json` (1 Whirlpool + 1 CLMM), `probe2..4.json` (SPL & Token-2022 mints/ATAs), `decimals_store.seed.tsv` (250 mints), `subsrtreams/tape_kit/decimals.json` (1,184 mints), `soak_6h_gprime_metrics.csv`, Python `3.13.15` (`optuna 5.1.0`, `highspy 1.15.1`, `pytest 9.1.1`).
- **Unusable / Missing Local Assets**: **Zero** `.jsonl`/`.jsonl.gz` Substreams tapes on local disk (stored in Restic `c5d460ee`); `cpmm.json` (`55.3 MB`, 241,480 entries) has empty `dataSlice={0,0}` data; `docs/soak_artifacts/soak_6h_gprime.log.gz` is UTF-16LE-corrupted (`FF FE 1F 00`).

### 8.3 Post-Phase-B Final Verified Scoreboard (`CERTIFIED GREEN — 0 FAILURES`)

Independent gatekeeper execution (`@audit-verifier`, `CARGO_TARGET_DIR=C:/arb-target` via `build_env.bat`) and fresh-eyes line-by-line adversarial re-read (`@deep-code-reviewer`, `scratch/phase_b_deep_reread.md`) verified **100% pass across all 5 canonical gates**:

#### A. Canonical 5-Gate Summary
| Gate | Verbatim Command | Exit Code | Verified Result |
|---:|---|---:|---|
| **Gate 1** | `cargo test --workspace --no-fail-fast` | **`0`** | **34 targets** (`23` unit/integration binaries + `11` doctest suites) — **`742 passed; 0 failed; 1 ignored`** *(up from pre-fix `689 / 1 / 1`, `+53` net passing, `0` failures)* |
| **Gate 2** | `cargo test --workspace --features solana --no-fail-fast` | **`0`** | **37 targets** (`26` unit/integration/bin binaries + `11` doctest suites) — **`756 passed; 0 failed; 1 ignored`** *(up from pre-fix `696 / 1 / 1`, `+60` net passing, `0` failures)* |
| **Gate 3** | `cargo check --workspace --bins --examples --features solana` | **`0`** | **`0` `rustc` warnings, `0` errors** across all 13 packages, 4 binaries (`solana-arb`, `replay`, `poc_fork`, `poc_cpmm_swap`), and 2 examples (`p37b_bench`, `p42_flash_test`) |
| **Gate 4** | `python deploy/pallas/t1_smoke_test.py --self-test` | **`0`** | **`12/12` checks passed offline** (`redact`, 2-port `:8080`/`:9100` split, `SOL->USDC`, cyclic `maxIn` `u64::MAX`, `code != "0"`, `503` warming, dead-router `6m2CDdhR` reject, schema & `JUP` mint assertions) |
| **Gate 5** | `python tools/offline_forensics_and_phantom_eval.py` | **`0`** | `21` logs (`1,943,674` lines) + `63/63` `exact_in` mainnet swap fixtures (`0`-lamport error) evaluated; `mixed_vintage_phantoms = 24/1,746`, `dislocation_rescued = 8/20`, `zero_secrets = PASS` → [`calibration/part3_offline_verdict.json`](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/calibration/part3_offline_verdict.json) |

#### B. Exact Per-Target Post-Phase-B Scoreboard (`All 13 Packages`)
| Package / Target | Pre-Fix (`Default` \| `solana`) | Post-Phase-B `Default` (`Pass/Fail/Ign`) | Post-Phase-B `--features solana` (`Pass/Fail/Ign`) | Verification Highlights |
|---|---|---|---|---|
| `arb-config` (`src/lib.rs`) | `34/0/0` \| `34/0/0` | **`39 / 0 / 0`** | **`39 / 0 / 0`** | `{VAR}`/`${VAR}` expansion, `redact_url`, 10 `config*.toml` parse, fake-mint purge |
| `arb-dex-parsers` (`src/lib.rs`) | `49/0/0` \| `49/0/0` | **`51 / 0 / 0`** | **`51 / 0 / 0`** | `test_program_ids_count` (`6`), CLMM bit-4 swap guard, DLMM `10^power_factor` |
| `arb-executor` (`src/lib.rs`) | `137/0/0` \| `138/0/0` | **`147 / 0 / 0`** | **`150 / 0 / 0`** | 5-venue `dex_cpi`, `pallas_tob`, V0 confirmation, post-extend ALT settle, `~` keypair |
| `arb-gate` (`src/lib.rs`) | `34/0/0` \| `34/0/0` | **`34 / 0 / 0`** | **`34 / 0 / 0`** | Pre-trade exact & risk gates |
| `arb-graph` (`src/lib.rs`) | `113/0/0` \| `113/0/0` | **`117 / 0 / 0`** | **`117 / 0 / 0`** | Non-eclipsing routable compression, `raydium_cpmm` unmasked, joint-freshness, C1 scope |
| `arb-math` (`src/lib.rs`) | `45/0/0` \| `45/0/0` | **`45 / 0 / 0`** | **`45 / 0 / 0`** | CP / CLMM / DLMM / VWAP math |
| `arb-metrics` (`src/lib.rs`) | `17/0/0` \| `17/0/0` | **`18 / 0 / 0`** | **`18 / 0 / 0`** | `RelayType::Blockrazor`, `AtomicI64` signed PnL, Pallas metrics |
| `arb-network` (`src/lib.rs`) | `52/0/1` \| `52/0/1` | **`60 / 0 / 1`** | **`60 / 0 / 1`** | `PallasClient`, `is_definitely_not_accepted`, bounded `VaultFeed`, allowlist PDAs |
| `arb-quote-exact` (`src/lib.rs`) | `14/0/0` \| `14/0/0` | **`16 / 0 / 0`** | **`16 / 0 / 0`** | Stream watermark `AccountStore`, `MAX_TX_ARRAYS = 3` |
| `arb-quote-exact` (`tests/mainnet_swaps.rs`) | `2/0/0` \| `2/0/0` | **`2 / 0 / 0`** | **`2 / 0 / 0`** | `63/63` `exact_in` mainnet swap fixtures at `0`-lamport error |
| `arb-quote-exact` (`tests/orca_detection_crossval.rs`) | `1/0/0` \| `1/0/0` | **`1 / 0 / 0`** | **`1 / 0 / 0`** | `108` Orca tick arrays / `8,520` ticks at `0` mismatches |
| `arb-quote-exact` (`tests/property_and_diff_audit.rs`) | *(new)* | **`9 / 0 / 0`** | **`9 / 0 / 0`** | `1,000+` SplitMix64 property, concavity, rounding, PDA & watermark cases |
| `arb-rt` (`src/lib.rs`) | `4/0/0` \| `4/0/0` | **`4 / 0 / 0`** | **`4 / 0 / 0`** | Worker-pool `on_thread_start` stack prefaulting & pinning |
| `arb-solver` (`src/lib.rs`) | `32/0/0` \| `32/0/0` | **`33 / 0 / 0`** | **`33 / 0 / 0`** | HiGHS MILP + exact `repay_ceil_u128` concave integer sizing |
| `arb-tropical` (`src/lib.rs`) | `18/0/0` \| `18/0/0` | **`18 / 0 / 0`** | **`18 / 0 / 0`** | Sparse hub-anchored cycle DFS |
| `solana-arb` (`src/main.rs`) | `0/0/0` \| `0/0/0` | **`3 / 0 / 0`** | **`3 / 0 / 0`** | RPC redaction, BlockRazor definite-vs-ambiguous fallback guard |
| `solana-arb` (`src/bin/replay.rs`) | *(gated)* \| `6/0/0` | *(gated)* | **`7 / 0 / 0`** | Unix `now_ts`, `exact_*` summary JSON, pool-mutation dedup, contest discount |
| `solana-arb` (`src/bin/{poc_fork,poc_cpmm_swap}.rs`) | *(gated)* \| `0/0/0` | *(gated)* | **`0 / 0 / 0`** | Mainnet `getGenesisHash` fail-closed guards compiled clean |
| `tests/flaw_verification.rs` | `19/0/0` \| `19/0/0` | **`19 / 0 / 0`** | **`19 / 0 / 0`** | Historical flaw regression suite |
| `tests/integration.rs` | `23/0/0` \| `23/0/0` | **`23 / 0 / 0`** | **`23 / 0 / 0`** | End-to-end graph/tropical/solver/gate integration |
| `tests/phase_a_part3_verification.rs` | *(new)* | **`7 / 0 / 0`** | **`11 / 0 / 0`** | All 5 `dex_cpi::real::*` builders, `swap_tob_v3`, `SYN-F01..F09` & phantom disambiguation |
| `tests/pre_deploy_audit.rs` | `34/0/0` \| `34/0/0` | **`34 / 0 / 0`** | **`34 / 0 / 0`** | Extended `Keypair::new()` scan to `src/main.rs` & `src/hot_loop.rs` |
| `tests/production_readiness.rs` | `34/0/0` \| `34/0/0` | **`34 / 0 / 0`** | **`34 / 0 / 0`** | Production readiness invariants |
| `tests/sizing_retry.rs` | `2/0/0` \| `2/0/0` | **`2 / 0 / 0`** | **`2 / 0 / 0`** | B1 concave resize + B2 runner-up retry |
| `tests/trading_flow_audit.rs` | `25/1/0` \| `25/1/0` | **`26 / 0 / 0`** | **`26 / 0 / 0`** | **FIXED** (`TST-01` Direct-CPI carrier `program_id.is_empty()`, never dead `6m2CDdhR...`) |
| Doc-tests (`11` library crates) | `0/0/0` \| `0/0/0` | **`0 / 0 / 0`** | **`0 / 0 / 0`** | Clean across all 11 doctest-enabled library crates |
| **POST-PHASE-B CERTIFIED TOTAL** | `689/1/1` \| `696/1/1` | **`742 / 0 / 1`** *(34 targets)* | **`756 / 0 / 1`** *(37 targets)* | **`0` failures, `0` `rustc` warnings, `45/45` findings + `12/12` deep-review items verified** |

See [`docs/FINAL_STATE_2026-11-26.md`](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/docs/FINAL_STATE_2026-11-26.md) for the complete post-remediation state map and finding-to-fix resolution ledger.
