# Trading Flow — UML / Mermaid

> **⚠️ SUPERSEDED 2026-11-05 (submission leg)** — The diagrams that show
> **Slipstream cascade (QUIC→HTTPS→Jito)** and AllenHark endpoints describe
> the retired build. Current submission: `simulateTransaction` gate →
> **BlockRazor `sendTransaction`** (primary) → **Jito `sendTransaction`**
> signed fallback → `SubmissionTracker`. Ingestion is eRPC Geyser only.
> The oracle→MILP→gate→flash-loan→ALT internals remain accurate.
>
> Sequence and state diagrams for the Solana arbitrage bot. These describe
> the **runtime behaviour** of one production tick, not the source-tree
> layout (see `ARCHITECTURE.md` for that). All diagrams are Mermaid; render
> them with GitHub, VS Code Markdown Preview, or `npx @mermaid-js/mermaid-cli`.
>
> **For a richer institutional view (≈18 diagrams across components,
> sequences, state machines, data model, flowcharts, and tropical algebra
> primitives), see [`WHITEPAPER_2026-04-28.md` — Annexe B](./WHITEPAPER_2026-04-28.md#13-annexe-b--diagrammes).**
> This file remains the canonical "trading flow" reference; the whitepaper
> annex provides the wider visual context.

---

## 1. End-to-end sequence (one cycle)

```mermaid
sequenceDiagram
    autonumber
    participant Geyser as AllenHark gRPC<br/>(Yellowstone)
    participant Stream as YellowstoneClient<br/>(arb-network)
    participant Snap as SnapshotService<br/>(arb-graph)
    participant Trop as Tropical Scanner<br/>(arb-tropical)
    participant Pipe as candidates_to_solver_inputs<br/>(arb-graph::pipeline)
    participant MILP as HiGHS MILP<br/>(arb-solver)
    participant Gate as PreTradeChecker<br/>(arb-gate)
    participant Risk as RiskMgr
    participant Router as FlashloanRouter<br/>(arb-executor)
    participant Build as TxBuilder<br/>(arb-executor)
    participant Compile as tx_compiler<br/>(arb-executor)
    participant ALT as AltManager
    participant Slip as SlipstreamClient<br/>(arb-network)
    participant Jito as Jito Block Engine

    Geyser-->>Stream: AccountUpdate (pool delta)
    Stream->>Snap: parse_pool() + upsert
    Note over Stream,Snap: M4 watchdog stamps last_grpc_event_ms
    Snap-->>Snap: index by mint, recompute reserves

    loop every 200 ms (hot tick)
        Snap->>Trop: build matrix W (n×n log-rates)
        Trop->>Trop: DFS find_simple_cycles L=l_min..l_max_eff<br/>(direct edges only, CU-capped)
        Trop-->>Pipe: Vec<Candidate>
        Pipe->>Pipe: drop α>0.20, latency>5ms,<br/>depth<budget
        Pipe-->>MILP: solver_inputs
        MILP->>MILP: HiGHS solve (≤50 ms budget)
        alt MILP optimal & cycles_selected==1
            MILP-->>Gate: cycle (qty_sol, pnl, path)
            Gate->>Gate: 9 checks + AMM slippage<br/>(flashloan_mode=true)
            alt all checks PASS
                Gate-->>Risk: notional_usd, balance
                Risk->>Risk: balance ≥ min_hub_balance?<br/>consecutive_failures < N?
                alt risk OK
                    Risk-->>Router: amount_lamports
                    Router->>Router: pick provider (score: fee/success/latency)
                    Router-->>Build: provider="kamino" | "solend"
                    Build->>Build: assemble TxPlan<br/>(borrow + N swaps + repay + tip)
                    Build-->>Compile: TxPlan
                    Compile->>ALT: needs_alt?(unique_accs)
                    alt accs > 32
                        ALT->>ALT: lookup or extend
                        ALT-->>Compile: AddressLookupTableAccount[]
                    end
                    Compile->>Compile: serialize, check ≤ 1232 B
                    alt size ok
                        Compile-->>Slip: SignedTx
                        alt dry_run = true
                            Slip-->>Slip: log [DRY] line, no submit
                        else dry_run = false
                            Slip->>Slip: cascade QUIC → HTTPS → Jito
                            Slip->>Jito: submit_bundle(tx)
                            Jito-->>Slip: slot or err
                            Slip-->>Risk: record(success | revert | dropped)
                        end
                    else size > 1232
                        Compile-->>Risk: TC2 error → drop
                    end
                else risk reject
                    Risk-->>Risk: log NOGO, increment counter
                end
            else gate reject
                Gate-->>Gate: log [GATE] NOGO: <reason>
            end
        else MILP no cycle
            MILP-->>MILP: log "0 cycles" + continue
        end
    end
```

---

## 2. Control-plane state diagram (Slipstream cascade with circuit breaker)

```mermaid
stateDiagram-v2
    [*] --> Idle: boot

    Idle --> Submitting: hot loop calls submit(tx)

    state Submitting {
        [*] --> QUIC
        QUIC --> Done: 200 OK
        QUIC --> HTTPS: timeout / 5xx
        HTTPS --> Done: 200 OK
        HTTPS --> Jito: timeout / 5xx
        Jito --> Done: bundle accepted
        Jito --> AllFailed: all legs error
    }

    Submitting --> Idle: success
    Submitting --> BreakerOpen: AllFailed → arm last_all_failed_at_ms
    BreakerOpen --> BreakerOpen: submit() short-circuits (SS4 fix)
    BreakerOpen --> Idle: cooldown elapsed (default 5 s)
```

The **SS4 fix** registered `last_all_failed_at_ms`: once `AllFailed` happens
the breaker stays open for `breaker_cooldown_ms` and every incoming submit
returns `AllFailed` immediately without burning more legs.

---

## 3. gRPC stream watchdog (M4 fix)

```mermaid
stateDiagram-v2
    [*] --> Connecting

    Connecting --> Streaming: subscribe ok
    Connecting --> Backoff: transport error

    Streaming --> Streaming: PoolUpdate → stamp last_grpc_event_ms
    Streaming --> Stale: now − last_grpc_event_ms > 30 s
    Streaming --> Backoff: stream end / error

    Stale --> Backoff: log warning, drop subscription

    state Backoff {
        [*] --> Wait
        Wait --> Wait: sleep(min(2^n × 500ms, 30s))
        Wait --> Connecting: retry (n++)
    }
```

The watchdog never panics the process; it logs `[GRPC] Connecting…` and
`[GRPC] Stream error: … Reconnecting in Ns` and keeps the bot alive even on
multi-minute outages, which is exactly what was observed during the
2026-04-27 devnet boot test (placeholder endpoint + 60 s of clean retries).

---

## 4. Flashloan provider scoring (FlashloanRouter)

```mermaid
flowchart TD
    A[hot loop: pick&#40;amount_sol&#41;] --> B{amount > kamino.reserve?}
    B -- no --> C[score_kamino = w_fee*9 + w_succ*succ + w_lat*lat]
    B -- yes --> D[skip Kamino: amount > reserve]

    A --> E{amount > solend.reserve?}
    E -- no --> F[score_solend = w_fee*30 + w_succ*succ + w_lat*lat]
    E -- yes --> G[skip Solend]

    C --> H{best&#40;Kamino, Solend&#41;}
    F --> H
    D --> H
    G --> H

    H --> I[return chosen provider, fee_bps, ix builder]

    style D fill:#fbb,stroke:#a00,color:#000
    style G fill:#fbb,stroke:#a00,color:#000
    style I fill:#bfb,stroke:#080,color:#000
```

- `w_fee` is negative (cheaper is better), `w_succ` and `w_lat` are positive.
- `succ` and `lat` come from `ProviderStats` updated after each TX result.
- **FL4 fix**: default `reserve_available_lamports = 0` instead of `u64::MAX`,
  so the router refuses both providers until live stats are loaded — no
  more "first-run revert because reserves were never refreshed".

---

## 5. ALT lifecycle (AltManager)

```mermaid
stateDiagram-v2
    [*] --> Empty: boot

    Empty --> Active: first cycle requests ALT (>32 accs)
    Active --> Active: cycle hits cached fingerprint
    Active --> Extending: new accounts not in cache
    Extending --> Active: extend_lookup_table tx confirmed
    Extending --> Failed: extend tx err / size limit
    Failed --> Active: drop entry, log [ALT] full warn (AM2)

    Active --> Evicting: cache size > MAX
    Evicting --> Active: LRU drop oldest
```

**AM6 fix**: a single `get_latest_blockhash` is hoisted before the extend
batch, saving `N-1` RPC roundtrips when extending many ALTs in one tick
(blockhash valid for ~150 slots).

---

## 6. Kill-switch state machine

```mermaid
stateDiagram-v2
    [*] --> Live: boot

    Live --> Live: hot tick / submit
    Live --> Tripped: file /tmp/solana-arb.kill exists
    Live --> Tripped: revert_rate > max_revert_rate_pct
    Live --> Tripped: SIGUSR1 (future)

    Tripped --> Tripped: skip submission, keep snapshot warm
    Tripped --> Live: file deleted (manual reset)
```

While `Tripped`, the bot keeps consuming the gRPC stream, keeps the
SnapshotService warm, keeps Prometheus exporting — only the **submit step**
is suppressed. Operators can grep `[KILL]` in logs for the trip reason and
reset by `rm /tmp/solana-arb.kill`.

---

## 7. Build / signing pipeline (compile_and_sign_real)

```mermaid
sequenceDiagram
    autonumber
    participant Plan as TxPlan<br/>(borrow + swaps + repay + tip)
    participant Compile as plan_to_instructions
    participant Kamino as kamino_flash::real
    participant Solend as solend_flash::real
    participant Dex as dex_router_cpi::real
    participant Tip as system_program (tip)
    participant ALT as AltManager
    participant Sign as Versioned MessageV0 + Keypair

    Plan->>Compile: iter instructions
    loop each ix
        alt ComputeUnitLimit / Price
            Compile->>Compile: ComputeBudgetInstruction::set_*
        else FlashBorrow
            Compile->>Compile: capture actual idx → borrow_position_in_ixs<br/>(KF3 fix: u8 with overflow check)
            alt provider == kamino
                Compile->>Kamino: flash_borrow_ix(accounts, amount)
            else provider == solend
                Compile->>Solend: flash_borrow_ix(accounts, amount)
            else
                Compile-->>Compile: error "provider not wired"
            end
        else DexRouterSwap
            Compile->>Dex: swap_ix(leg, accs)
        else FlashRepay
            Compile->>Compile: read borrow_position_in_ixs<br/>(error if None: KF3)
            alt provider == kamino
                Compile->>Kamino: flash_repay_ix(accounts, idx, amount)
            else provider == solend
                Compile->>Solend: flash_repay_ix(accounts, idx, amount)
            end
        else JitoTip
            Compile->>Tip: system_instruction::transfer(payer→tip_acc, lamports)
        end
    end

    Compile-->>ALT: needs_alt?(unique_accs)
    alt accs > 32 (ST4 threshold)
        ALT-->>Compile: lookup_tables[]
    end

    Compile->>Sign: VersionedMessage::V0(MessageV0::compile(…))
    Sign-->>Sign: serialize, assert ≤ 1232 B (TC2: hard reject)
    Sign->>Sign: keypair.sign_message(msg_data)
    Sign-->>Plan: VersionedTransaction
```

The two `borrow_position_in_ixs` arrows (capture in `FlashBorrow`, read in
`FlashRepay`) are the **KF3 fix** that closed a P0 bug: the legacy code used
a hardcoded `KAMINO_BORROW_IX_INDEX = 2`, which silently went wrong as soon
as another pre-borrow ix (e.g. `set_loaded_accounts_data_size` or an ATA
create) was prepended.

---

## 8. Risk + kill rate-limit interaction

```mermaid
flowchart TB
    Submit[hot loop: submit attempt] --> RL{now − last_bundle_sent_ms<br/>≥ bundle_rate_limit_ms ?}
    RL -- no --> Skip[continue / no submit<br/>M2: configurable, default 200 ms]
    RL -- yes --> Bal{balance ≥ min_hub_balance_sol ?}
    Bal -- no --> Halt1[log RISK_LOW_BALANCE<br/>kill-switch arm]
    Bal -- yes --> Cons{consecutive_failures<br/>≥ max_consecutive_failures ?}
    Cons -- yes --> Halt2[cooldown for failure_cooldown_ms]
    Cons -- no --> Rate{revert_rate_pct<br/>≥ max_revert_rate_pct ?}
    Rate -- yes --> Halt3[KILL: log + flag-file + halt submit]
    Rate -- no --> Go[submit via Slipstream]

    Halt1 --> End[skip cycle, keep stream]
    Halt2 --> End
    Halt3 --> End
    Skip --> End
    Go --> End
```

The defaults in `config_frankfurt.toml`:

- `bundle_rate_limit_ms = 200` (HFT-grade ceiling: 5/sec, slot = 400 ms).
- `min_hub_balance_sol = 0.05` (covers gas + tip for ~25 reverts).
- `max_consecutive_failures = 5`.
- `failure_cooldown_ms = 10000`.
- `max_revert_rate_pct = 30.0` over a sliding window.

These values are tuned for **mainnet canary** (1 SOL budget) and stay
identical for full prod.

---

## 9. Observability touch-points

```mermaid
flowchart LR
    subgraph Bot
        HOT[hot loop]
    end

    subgraph Logs
        TRACING[tracing JSON to stdout]
    end

    subgraph Prometheus
        REG[Registry]
        SRV[/`:9091/metrics`/]
    end

    subgraph Operators
        TAIL[grep / tail / journalctl]
        GRAF[Grafana dashboard]
        KILL[rm /tmp/solana-arb.kill]
    end

    HOT --> TRACING
    HOT --> REG
    REG --> SRV
    SRV --> GRAF
    TRACING --> TAIL
    KILL -.-> HOT
```

Every code path that mutates risk state has both a **log line** (for
post-mortem) and a **counter increment** (for rate panels). The JX/M5 audit
explicitly forbade logs without a paired metric and vice-versa.

---

## 10. G1 synthetic-edge expansion (Phase H)

```mermaid
flowchart TD
    A[selected.path&#58; mints i₀ → i₁ → … → i_L] --> B{for each (i_k, i_k+1)}
    B --> C{edge_type == 2?}
    C -- yes --> D[splice synth_hub_idx between]
    C -- no --> E[keep direct edge]
    D --> F[new_path += hub]
    E --> F
    F --> G{path stable?}
    G -- no --> B
    G -- yes --> H[expanded_path -- every leg = direct pool]
    H --> I{still any et==2?}
    I -- yes --> J["[G1] skip cycle: synthetic residue — defensive guard"]
    I -- no --> K[snapshot.get_pool_reserves on each leg]

    style D fill:#dfd,stroke:#080,color:#000
    style J fill:#fbb,stroke:#a00,color:#000
    style K fill:#bfb,stroke:#080,color:#000
```

The expansion is iterative (`MAX_PASSES = 4`) so chained synthetics
unroll fully. Since the synth-guard fix the *builder* inserts a
synthetic edge **only where no direct edge exists** (`et[i,j] == 0`) —
it fills coverage gaps but can never overwrite a real direct route —
so the defensive `still_synth`
branch fires nearly never; the warn line lets ops detect any new
multi-hub topology corner case before it pollutes the on-chain compile
path. See `crates/arb-graph/src/lib.rs::expand_synthetic_path`.

---

## 11. H-5 pre-flight skip (transaction size cap)

```mermaid
flowchart TD
    A[tx_plan ready] --> B[ALT manager → alts_vec]
    B --> C{alts_vec empty?}
    C -- yes --> D["estimate_tx_size_no_alt(ix_accounts, ix_data_bytes)"]
    C -- no --> E["estimate_tx_size_with_alt(ix_accounts, alt_len, ix_data_bytes)"]
    D --> F{size > 1232 B?}
    E --> F
    F -- yes --> G["[H-5] skip cycle: tx_size estimated at NB > 1232B cap; either fund payer or wait for shorter cycles"]
    F -- no --> H[compile_and_sign_real]

    style G fill:#fff3cd,stroke:#aa7,color:#000
    style H fill:#bfb,stroke:#080,color:#000
```

Phase H-5 added a **deterministic pre-flight** size check before
`compile_and_sign_real` so unfunded-wallet ALT failures stop polluting
the `compile_failed` counter. Soak 30 min on 2026-04-27 14:34 → 15:05:
**0 compile_failed**, 291 `[H-5] skip` lines, 0 ERROR / 0 FATAL / 0 panic.
Once the wallet is funded and `ensure_alt_or_create` returns a non-empty
`alts_vec`, the predicted size drops from ~1 625-3 905 B (no-ALT) to
~600-700 B (with-ALT), comfortably under the 1 232 B cap; the skip
branch becomes inactive and `real TX compiled` starts incrementing.

---

## 12. Reading order for a new contributor

1. `docs/WHITEPAPER_2026-04-28.md` — institutional narrative (≈3 500 words),
   start here if you need the *why*.
2. `README.md` — operator-facing entry point, status snapshot, runbook.
3. `docs/ARCHITECTURE.md` — crate cartography + boot sequence + data structures.
4. `docs/TRADING_FLOW.md` — **this file** for runtime semantics.
5. `src/main.rs` — concrete glue, ~1500 LOC, reads top-down.
6. `crates/arb-graph/src/pipeline.rs` and `lib.rs::expand_synthetic_path`
   — the heart of the math.
7. `crates/arb-executor/src/tx_compiler.rs` — the heart of the chain side.
8. `ROADMAP.md` — what's left, in chronological order.
9. `PHASE_H_SESSION_RECAP_2026-04-27.md` — last bug catalogue, resume plan.
