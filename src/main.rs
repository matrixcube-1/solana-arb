//! Solana DEX Arbitrage — Main Orchestrator
//!
//! G8: Wires all 8 crates into a complete pipeline:
//!   Yellowstone → Snapshot → Graph → Tropical → Solver → Gate → Executor → Risk

use anyhow::Result;
use arb_config::AppConfig;
use arb_graph::pipeline;
use arb_graph::snapshot::SnapshotService;
use arb_network::PoolUpdate;
use std::path::Path;
use std::time::Instant;
use tokio::sync::mpsc;
use tracing::{info, warn, error};

#[tokio::main(flavor = "multi_thread", worker_threads = 3)] // M7 FIX: 3 workers for 3 isolated CPUs (2,3,4)
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .with_target(false)
        .init();

    // ── 1. Load config ──
    let config_path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "config.toml".into());
    let config = AppConfig::load(Path::new(&config_path))?;

    // ── 1b. Initialize RT (F7 FIX: was never called) ──
    arb_rt::init_rt(
        config.rt.enabled,
        config.rt.brain_cpu,
        config.rt.brain_priority,
        config.rt.mlockall,
    )?;
    arb_rt::print_diagnostics();

    // ── 1c. Prometheus HTTP endpoint (P5.4, 2026-04-28) ──
    //
    // Spawn the `arb-metrics` HTTP server on a dedicated tokio task. The
    // accept loop runs off the brain CPU isolated by `arb-rt`, so this
    // has zero impact on hot-loop latency: it adds neither a syscall nor
    // a lock to the per-tick code path. The `record_*()` calls inside
    // the hot loop are atomic increments (~1 ns each) on `Relaxed`
    // ordering — bit-identical performance to a no-op when the endpoint
    // is disabled.
    //
    // Disabled by default (see `MetricsConfig`) so a binary upgrade
    // without a config edit is bit-identical to pre-P5.4 behaviour.
    if config.metrics.enabled {
        let bind = config.metrics.bind.clone();
        info!("[METRICS] Prometheus HTTP endpoint enabled: bind={}", bind);
        tokio::spawn(async move {
            if let Err(e) = arb_metrics::serve(&bind).await {
                error!("[METRICS] HTTP server failed: {}", e);
            }
        });
    } else {
        info!("[METRICS] Prometheus HTTP endpoint disabled (set [metrics] enabled=true to expose)");
    }

    info!("╔════════════════════════════════════════════════════╗");
    info!("║  SOLANA DEX ARBITRAGE — v0.1.0                    ║");
    info!("║  Tropical + MILP + Kamino Flash + Jito Atomic     ║");
    info!("╚════════════════════════════════════════════════════╝");
    info!("Config:    {}", config_path);
    info!("Tokens:    ≤{}", config.scanner.max_tokens);
    info!("L range:   {}..{}", config.brain.l_min, config.brain.l_max);
    info!("Budget:    {} SOL", config.brain.budget_sol);
    info!("Interval:  {}ms", config.scanner.poll_interval_ms);
    info!("Dry run:   {}", config.execution.dry_run);

    // ── 2. Keypair ──
    let kp_path = arb_executor::load_keypair_path(&config.wallet.keypair_path)?;
    info!("Keypair:   {}", kp_path);

    // ── 2b. FlashloanRouter (J2-M: Kamino primary. J2-E/M3: Solend added) ──
    //
    // Both KaminoProvider (9 bps, always) and SolendProvider (30 bps, backup
    // when a Kamino reserve is dry or paused) are registered. The router's
    // `pick()` method scores them on live stats (reserve_available_lamports,
    // recent fail rate, fee_bps) and returns the highest-scoring provider
    // whose reserve has enough liquidity for the requested loan size.
    //
    // Solend was previously gated out of the router because the real-mode
    // dispatch in `tx_compiler::real::plan_to_instructions` returned a hard
    // error for `provider = "solend"`. Since J2-E/M1 + M2 (commits
    // `77fbe82` + `d2b6862`) that branch is wired against
    // `solend_flash::real::flash_borrow_ix` / `flash_repay_ix`, so it is
    // now safe to let the router pick Solend whenever its score beats
    // Kamino — the on-chain dispatch succeeds either way.
    //
    // Invariant preserved: when no live stats are present (current state,
    // AH8 provisioning pending), the router's scoring favours the lower
    // `fee_bps`, which means Kamino (9) wins over Solend (30) and the hot
    // loop behaviour is bit-identical to pre-J2-E/M3.
    let mut flash_router = arb_executor::FlashloanRouter::new();
    flash_router.register(Box::new(arb_executor::KaminoProvider));
    flash_router.register(Box::new(arb_executor::SolendProvider));
    info!(
        "FlashLoan: router with {} provider(s) — Kamino (9 bps, primary) + Solend (30 bps, backup)",
        flash_router.len()
    );

    // [JX/M5 PROD 2026-04-27 PHASE G' — FL5 fix] Seed conservative
    // reserve estimates so the router can actually pick a provider
    // before a live `ProviderReserveOracle` is wired up.
    //
    // Background: the FL4 fix (earlier this same day) set the default
    // `reserve_available_lamports = 0` to avoid the unsafe `u64::MAX`
    // default. The intent was that a poller would push live reserve
    // numbers in. Frankfurt soak T+1h55 confirmed the poller was never
    // implemented — every cycle hit `Router returned no provider`
    // and fell through to the Kamino default branch. Solend was
    // effectively dead code.
    //
    // The numbers below are **conservative public estimates** for
    // mainnet at 2026-04-27. They cover any borrow up to ~10 000 SOL,
    // i.e. 100× the canary `budget_sol = 100`. They are intentionally
    // pessimistic vs the real on-chain reserves so we never pick a
    // provider whose actual liquidity has dried up. A future
    // `ProviderReserveOracle` task will overwrite these every 30 s.
    //
    // Source: Kamino public reserves dashboard (~150 k SOL on the SOL
    // reserve, mid-April 2026); Solend public reserves dashboard
    // (~30 k SOL on the SOL reserve). We seed 10 k each — enough for
    // the canary + a safety margin, and small enough that an
    // unexpected real-world drop won't make us over-borrow.
    {
        const FL5_KAMINO_RESERVE_LAMPORTS: u64 = 10_000 * 1_000_000_000; // 10 000 SOL
        const FL5_SOLEND_RESERVE_LAMPORTS: u64 = 10_000 * 1_000_000_000; // 10 000 SOL
        flash_router.update_stats(
            "kamino",
            arb_executor::ProviderStats {
                reserve_available_lamports: FL5_KAMINO_RESERVE_LAMPORTS,
                recent_success_rate: 1.0,
                recent_latency_us: 0,
                disabled: false,
            },
        );
        flash_router.update_stats(
            "solend",
            arb_executor::ProviderStats {
                reserve_available_lamports: FL5_SOLEND_RESERVE_LAMPORTS,
                recent_success_rate: 1.0,
                recent_latency_us: 0,
                disabled: false,
            },
        );
        info!(
            "[FL5] Seeded conservative reserves: kamino={} SOL, solend={} SOL \
             (until ProviderReserveOracle is wired)",
            FL5_KAMINO_RESERVE_LAMPORTS / 1_000_000_000,
            FL5_SOLEND_RESERVE_LAMPORTS / 1_000_000_000,
        );
    }

    // ── 2c-static. Kamino static accounts (JX/M2c scaffold, 2026-04-24) ──
    //
    // Under `--features solana` we pre-resolve every Kamino account once at
    // boot by deriving the PDA + user wSOL ATA from the payer pubkey. This
    // Arc is ready to feed into a future `SignContext.kamino_accounts` when
    // the hot loop is fully wired (pending resolution of the snapshot_svc →
    // PoolInfo path, tracked as JX/M2c-hot-loop).
    //
    // Without `--features solana` we skip this step — the stub path does
    // not need resolved accounts (it produces a fake TX for pipeline tests).
    #[cfg(feature = "solana")]
    let kamino_static: Option<std::sync::Arc<arb_executor::KaminoFlashAccounts>> = {
        let keypair = arb_executor::tx_compiler::real::load_keypair(&kp_path)
            .map_err(|e| anyhow::anyhow!("keypair load at boot: {}", e))?;
        use solana_sdk::signer::Signer;
        let payer = keypair.pubkey();
        match arb_executor::kamino_flash::real::build_accounts_for_payer(&payer, &config.kamino) {
            Ok(accts) => {
                info!(
                    "[JX/M2c] Kamino static accounts resolved for payer={} market={} reserve={}",
                    payer, accts.lending_market, accts.reserve,
                );
                Some(std::sync::Arc::new(accts))
            }
            Err(e) => {
                warn!(
                    "[JX/M2c] Failed to resolve Kamino static accounts: {}. \
                     Hot loop will fall back to the stub tx_compiler path.",
                    e
                );
                None
            }
        }
    };
    // [JX/M5 PROD 2026-04-27] M8 fix: replace `let _ = &kamino_static` clippy
    // hack with a `#[cfg(not(feature = "solana"))]` binding that's never
    // referenced (no-op under default features, hot-loop is feature-gated
    // anyway). The previous `let _ = &x` was a code smell flagged P1.
    #[cfg(not(feature = "solana"))]
    #[allow(unused_variables)]
    let kamino_static: Option<std::sync::Arc<arb_executor::KaminoFlashAccounts>> = None;

    // ── 2c-bis. AltManager + NonblockingRpcClient + shared Keypair ────
    //
    // JX/M3 + cleanup (2026-04-26) — all three bindings are built once at
    // boot so the hot loop only pays:
    //   · one `RwLock::read` (+ optional `write` when we mutate the cache)
    //   · zero extra disk reads of the keypair JSON per cycle
    //   · zero re-construction of the RPC client
    //
    // The cleanup is motivated by the fact that **two** call sites now
    // want `&Keypair` per cycle: `ensure_alt_or_create` (for ALT provision)
    // and `compile_and_sign_real_with_keypair` (for final TX sign). Before
    // this commit each of those reloaded the JSON independently — a 2x
    // disk hit we could not afford on the hot path.
    //
    // Default features: bindings are guarded with `cfg(feature = "solana")`
    // and never materialized. The hot-loop block that consumes them is
    // also feature-gated, so the no-feature binary is bit-identical to
    // pre-JX/M3.
    #[cfg(feature = "solana")]
    let alt_manager: std::sync::Arc<tokio::sync::RwLock<arb_executor::AltManager>> =
        std::sync::Arc::new(tokio::sync::RwLock::new(arb_executor::AltManager::new()));
    #[cfg(feature = "solana")]
    let rpc_client_arc: std::sync::Arc<solana_client::nonblocking::rpc_client::RpcClient> =
        std::sync::Arc::new(solana_client::nonblocking::rpc_client::RpcClient::new(
            config.effective_rpc_url(),
        ));
    // Shared signer — `None` if the JSON keypair can't be loaded at boot
    // (path missing, malformed, etc.). The hot loop interprets `None` as
    // "degrade to the stub path" and logs a one-shot warning; it never
    // panics the Tokio runtime.
    #[cfg(feature = "solana")]
    let keypair_arc: Option<std::sync::Arc<solana_sdk::signer::keypair::Keypair>> = {
        match arb_executor::tx_compiler::real::load_keypair(&kp_path) {
            Ok(kp) => Some(std::sync::Arc::new(kp)),
            Err(e) => {
                warn!(
                    "[JX/M3] Failed to pre-load keypair at boot: {}. \
                     Hot loop ALT + real-sign path will be skipped per-cycle.",
                    e
                );
                None
            }
        }
    };
    #[cfg(feature = "solana")]
    info!(
        "[JX/M3] AltManager empty, NonblockingRpcClient ready, keypair_loaded={} \
         (RPC={})",
        keypair_arc.is_some(),
        config.effective_rpc_url()
    );

    // ── 3. Initialize components ──
    let (ys_tx, mut ys_rx) = mpsc::channel::<PoolUpdate>(config.yellowstone.buffer_capacity);
    let mut snapshot_svc = SnapshotService::new(config.scanner.max_tokens);

    let mut risk = arb_gate::RiskManager::new(
        config.brain.budget_sol,
        config.risk.min_hub_balance_sol,
        config.risk.max_consecutive_failures,
        config.risk.failure_cooldown_ms,
    );

    let _gate = arb_gate::PreTradeChecker::default();
    let http_client = arb_network::build_router_client(config.yellowstone.http_timeout_ms);

    // [JX/M5 PROD 2026-04-27] M5 fix: hoist AMM gate construction OUT of the
    // hot loop. PreTradeChecker is a stateless config struct — building it
    // per cycle (5 ticks/sec × N cycles) was a P1 perf smell.
    // [JX/M5 PROD 2026-04-27] PT7 fix: flashloan_mode = true so the gate
    // skips the INSUFFICIENT_MARGIN check (which compared notional /
    // portfolio with a 0.5 threshold — meaningless in flashloan context
    // because portfolio is untouched until repay).
    let amm_gate: arb_gate::PreTradeChecker = arb_gate::PreTradeChecker {
        min_levels: 0,
        min_wall_usd: 0.0, // AMM pools: no orderbook wall
        max_slippage_bps: 500.0, // wider for AMM (CPMM slippage handled separately)
        flashloan_mode: true, // PT7: skip margin check in flashloan mode
        ..arb_gate::PreTradeChecker::default()
    };

    // ── 2c. Slipstream cascade (J0-M, 2026-04-24: QUIC → HTTPS → Jito) ──
    //
    // Built **once** at boot so the QUIC handshake and HTTPS client init are
    // paid outside the hot loop. When AllenHark is disabled (or slipstream
    // is opted out), `slipstream` stays `None` and the hot loop falls back
    // to the legacy direct `jito_submitter::send_transaction` call — exact
    // same behaviour as before J0-M.
    //
    // When AllenHark is enabled but its `api_key` is still pending (current
    // state while AH8 RPC whitelist is being provisioned), the Slipstream
    // builder reports zero AH legs and we simply append Jito as the last
    // leg. That yields a `slipstream → Jito` path which is functionally
    // equivalent to the legacy direct-Jito call plus a hard `leg_timeout_ms`
    // wall-clock bound — a small robustness upgrade we get for free.
    let slipstream = if config.allenhark.enabled && config.allenhark.slipstream_enabled {
        let base_client =
            arb_network::SlipstreamClient::build(config.allenhark.clone()).await;
        let leg_timeout = if config.allenhark.slipstream_leg_timeout_ms > 0 {
            config.allenhark.slipstream_leg_timeout_ms
        } else {
            arb_network::slipstream::DEFAULT_LEG_TIMEOUT_MS
        };
        let client = base_client
            .with_leg_timeout_ms(leg_timeout)
            .with_jito(arb_network::slipstream::JitoLegConfig {
                url: config.network.jito_block_engine_url.clone(),
                bundle_only: true,
                client: http_client.clone(),
            });
        info!(
            "[SLIPSTREAM] Cascade ready: {} legs {:?}, leg_timeout={} ms",
            client.active_legs(),
            client.order(),
            client.leg_timeout_ms(),
        );
        Some(std::sync::Arc::new(client))
    } else {
        info!(
            "[SLIPSTREAM] Disabled (allenhark.enabled={}, slipstream_enabled={}) — \
             using direct Jito submission",
            config.allenhark.enabled,
            config.allenhark.slipstream_enabled,
        );
        None
    };

    // W8 FIX: Fetch initial tip floor (use defaults on failure)
    let tip_floor = match arb_network::fetch_tip_floor(&http_client).await {
        Ok(floor) => {
            info!("[TIP] Floor loaded: p50={:.6} p75={:.6} p95={:.6}", floor.p50_sol, floor.p75_sol, floor.p95_sol);
            floor
        }
        Err(e) => {
            warn!("[TIP] Failed to fetch tip floor: {}. Using defaults.", e);
            arb_network::TipFloor::default()
        }
    };

    // ── 4. Spawn Yellowstone gRPC stream ──
    // AH7: honour the AllenHark gRPC endpoint if configured. We pre-resolve
    // at the brain to log the choice once, then clone a YellowstoneConfig
    // with the effective endpoint/token to pass to the stream.
    let (ep_active, ah_token) =
        arb_network::grpc_stream::resolve_endpoint(&config.yellowstone, &config.allenhark);
    let mut ys_config = config.yellowstone.clone();
    ys_config.endpoint = ep_active;
    if ah_token.is_none() && config.allenhark.enabled && !config.allenhark.grpc_endpoint.is_empty()
    {
        // AllenHark IP whitelist: no x-token.
        ys_config.x_token = String::new();
    }
    // [JX/M5 PROD 2026-04-27] M4 fix: gRPC watchdog with auto-reconnect.
    // The previous spawn would log + die silently if the stream crashed,
    // leaving the bot to operate on stale snapshot data forever (we
    // observed exactly this 2026-04-26 19:24 with `cycles_selected=0`
    // for 30 minutes). Now we wrap in `loop { run; sleep_with_backoff; }`
    // so transient gRPC failures (network blip, AH endpoint restart,
    // etc.) are recovered automatically.
    let last_grpc_event_ms: std::sync::Arc<std::sync::atomic::AtomicI64> =
        std::sync::Arc::new(std::sync::atomic::AtomicI64::new(0));
    let last_grpc_event_ms_for_stream = last_grpc_event_ms.clone();
    let ys_tx_for_watchdog = ys_tx.clone();
    drop(ys_tx); // we keep only the watchdog clone — drop the local handle.
    tokio::spawn(async move {
        let mut backoff_ms: u64 = 500;
        const BACKOFF_MAX_MS: u64 = 30_000;
        loop {
            let tx_clone = ys_tx_for_watchdog.clone();
            let cfg_clone = ys_config.clone();
            // Stamp a "stream-live" sentinel so the watchdog observer in
            // the hot loop knows the watcher itself is at least running
            // (even if no events have arrived yet).
            let now_ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            last_grpc_event_ms_for_stream.store(now_ms, std::sync::atomic::Ordering::Relaxed);

            match arb_network::run_yellowstone_stream(&cfg_clone, tx_clone).await {
                Ok(()) => {
                    error!(
                        "[MAIN] Yellowstone stream returned cleanly — restarting in {} ms",
                        backoff_ms
                    );
                }
                Err(e) => {
                    error!(
                        "[MAIN] Yellowstone stream failed: {} — restarting in {} ms",
                        e, backoff_ms
                    );
                }
            }
            tokio::time::sleep(std::time::Duration::from_millis(backoff_ms)).await;
            // Exponential backoff with cap.
            backoff_ms = (backoff_ms * 2).min(BACKOFF_MAX_MS);
        }
    });

    // AH14: Optional ShredStream UDP listener. Forwards raw packets on a
    // dedicated channel for HFT pre-block analytics. Disabled by default;
    // enable via `allenhark.shredstream_enabled = true`.
    //
    // AH14b: Each raw datagram is passed through `arb_network::decode_datagram`
    // to split concatenated shreds and extract `(slot, index, variant)`. We
    // log a 1-second rollup so operators can verify the stream is producing
    // sane Solana slots without flooding stdout.
    if config.allenhark.shredstream_enabled {
        let bind = config.allenhark.shredstream_bind.clone();
        let slots = config.allenhark.shredstream_buffer_slots;
        tokio::spawn(async move {
            match arb_network::ShredStreamListener::bind(&bind, slots).await {
                Ok(listener) => {
                    let (tx, mut rx) = tokio::sync::mpsc::channel(4096);
                    tokio::spawn(async move {
                        // AH14b: aggregate stats over 1 s windows.
                        use std::time::{Duration, Instant};
                        let mut window_start = Instant::now();
                        let mut win_datagrams: u64 = 0;
                        let mut win_shreds: u64 = 0;
                        let mut win_data: u64 = 0;
                        let mut win_code: u64 = 0;
                        let mut win_merkle: u64 = 0;
                        let mut win_legacy: u64 = 0;
                        let mut win_undec: u64 = 0;
                        let mut win_slot_min: u64 = u64::MAX;
                        let mut win_slot_max: u64 = 0;
                        let mut win_first_seen: bool = false;

                        // AH14b: parse AllenHark framing header on each
                        // datagram and aggregate its `count` + `seq_or_slot`
                        // fields to surface stream health to operators.
                        let mut win_ah_valid: u64 = 0;
                        let mut win_ah_count_sum: u64 = 0;
                        let mut win_ah_seq_min: u64 = u64::MAX;
                        let mut win_ah_seq_max: u64 = 0;
                        // AH14c: attempt to bincode-deserialize the payload
                        // after the 64-byte AH header as a Solana Transaction
                        // (hypothesis confirmed once `tx_ok` > 0).
                        let mut win_tx_ok: u64 = 0;
                        let mut win_tx_err: u64 = 0;
                        let mut tx_probe_logged: u32 = 0;
                        while let Some(ev) = rx.recv().await {
                            if let arb_network::ShredEvent::Raw { bytes, .. } = ev {
                                win_datagrams += 1;
                                // Try AH framing first (the confirmed wire
                                // format from 2026-04-20 live capture).
                                if let Some(fr) =
                                    arb_network::AhFramingHeader::parse(&bytes)
                                {
                                    win_ah_valid += 1;
                                    win_ah_count_sum =
                                        win_ah_count_sum.saturating_add(fr.count);
                                    win_ah_seq_min = win_ah_seq_min.min(fr.seq_or_slot);
                                    win_ah_seq_max = win_ah_seq_max.max(fr.seq_or_slot);
                                    // AH14c: try to deserialize the payload.
                                    if bytes.len() > 64 {
                                        let payload = &bytes[64..];
                                        match bincode::deserialize::<
                                            solana_sdk::transaction::Transaction,
                                        >(payload)
                                        {
                                            Ok(tx) => {
                                                win_tx_ok += 1;
                                                if tx_probe_logged < 3 {
                                                    tx_probe_logged += 1;
                                                    info!(
                                                        "[TX-PROBE] OK sigs={} accounts={} \
                                                         ixs={} blockhash={}",
                                                        tx.signatures.len(),
                                                        tx.message.account_keys.len(),
                                                        tx.message.instructions.len(),
                                                        tx.message.recent_blockhash
                                                    );
                                                }
                                            }
                                            Err(e) => {
                                                win_tx_err += 1;
                                                if tx_probe_logged < 3 {
                                                    tx_probe_logged += 1;
                                                    info!(
                                                        "[TX-PROBE] ERR payload_len={} \
                                                         first8={:02x?} err={}",
                                                        payload.len(),
                                                        &payload[..payload.len().min(8)],
                                                        e
                                                    );
                                                }
                                            }
                                        }
                                    }
                                }
                                // Legacy raw-shred decode (kept for Jito
                                // ShredStream compatibility if we ever plug
                                // it in).
                                let decoded = arb_network::decode_datagram(&bytes, |_h| {});
                                if decoded.shreds_parsed == 0 {
                                    win_undec += 1;
                                } else {
                                    win_shreds += decoded.shreds_parsed as u64;
                                    win_data += decoded.data_shreds as u64;
                                    win_code += decoded.coding_shreds as u64;
                                    win_merkle += decoded.merkle_shreds as u64;
                                    win_legacy += decoded.legacy_shreds as u64;
                                    if let (Some(f), Some(l)) =
                                        (decoded.first_slot, decoded.last_slot)
                                    {
                                        if !win_first_seen {
                                            win_slot_min = f;
                                            win_first_seen = true;
                                        } else {
                                            win_slot_min = win_slot_min.min(f);
                                        }
                                        win_slot_max = win_slot_max.max(l);
                                    }
                                }
                            }
                            // Flush stats once per second.
                            if window_start.elapsed() >= Duration::from_secs(1) {
                                let slot_range = if win_first_seen {
                                    format!("{}..{}", win_slot_min, win_slot_max)
                                } else {
                                    "none".to_string()
                                };
                                let ah_seq_range = if win_ah_valid > 0 {
                                    format!("{}..{}", win_ah_seq_min, win_ah_seq_max)
                                } else {
                                    "none".to_string()
                                };
                                info!(
                                    "[SHRED-DEC] dgrams={} ah_valid={} ah_entries={} \
                                     ah_seq={} tx_ok={} tx_err={} raw_shreds={} \
                                     (data={} code={}) undec_raw={}",
                                    win_datagrams,
                                    win_ah_valid,
                                    win_ah_count_sum,
                                    ah_seq_range,
                                    win_tx_ok,
                                    win_tx_err,
                                    win_shreds,
                                    win_data,
                                    win_code,
                                    win_undec
                                );
                                // Silence unused-var warnings for fields we
                                // still compute but don't log in the short
                                // summary line above.
                                let _ = (win_merkle, win_legacy, slot_range);
                                window_start = Instant::now();
                                win_datagrams = 0;
                                win_shreds = 0;
                                win_data = 0;
                                win_code = 0;
                                win_merkle = 0;
                                win_legacy = 0;
                                win_undec = 0;
                                win_slot_min = u64::MAX;
                                win_slot_max = 0;
                                win_first_seen = false;
                                win_ah_valid = 0;
                                win_ah_count_sum = 0;
                                win_ah_seq_min = u64::MAX;
                                win_ah_seq_max = 0;
                                win_tx_ok = 0;
                                win_tx_err = 0;
                            }
                        }
                    });
                    if let Err(e) = listener.run(tx).await {
                        error!("[SHRED] listener stopped: {}", e);
                    }
                }
                Err(e) => error!("[SHRED] bind failed: {}", e),
            }
        });
    }

    info!("[MAIN] Pipeline ready. Entering main loop...");

    // ── 5. Main loop ──
    let interval = std::time::Duration::from_millis(config.scanner.poll_interval_ms);
    let mut current_l = config.brain.l_min;
    let mut tick_count = 0u64;
    let mut total_candidates = 0u64;
    let mut total_executed = 0u64;
    let mut last_bundle_sent_ms: i64 = 0; // F5 FIX: rate limit tracking

    // [JX/M4 KILL_SWITCH 2026-04-26] Operator-controlled graceful shutdown.
    // Touch `/opt/solana-arb/stop.txt` (or whatever path is configured) to
    // stop the main loop at the next tick boundary. The bot exits cleanly:
    // it stops emitting new TX, lets in-flight cycles complete, drops Jito
    // bundles, releases the QUIC sockets, and leaves CPU 1 free. Designed
    // for production fire drills (PnL goes negative, oracle stale, etc.).
    let kill_switch_path =
        std::path::PathBuf::from(&config.execution.kill_switch_path);

    loop {
        let t0 = Instant::now();
        tick_count += 1;

        // [JX/M4 KILL_SWITCH] Check operator stop flag at every tick boundary.
        // Cheap (one stat()) — runs only every poll_interval_ms (200 ms by
        // default) so it costs ~5 stat()/s on the housekeeping core.
        if kill_switch_path.exists() {
            info!(
                "[KILL_SWITCH] {} detected — graceful shutdown after tick {}",
                kill_switch_path.display(),
                tick_count
            );
            break;
        }

        // 5a. Drain Yellowstone updates (non-blocking)
        // [JX/M5 PROD 2026-04-27] M4 fix: stamp last_grpc_event_ms on every
        // PoolUpdate consumed so the watchdog observer can detect a stalled
        // (but still-spawned) stream.
        let mut updates_this_tick = 0u32;
        while let Ok(update) = ys_rx.try_recv() {
            snapshot_svc.apply_update(&update);
            updates_this_tick += 1;
        }
        if updates_this_tick > 0 {
            let now_ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            last_grpc_event_ms.store(now_ms, std::sync::atomic::Ordering::Relaxed);
        } else {
            // [JX/M5 PROD 2026-04-27] M4 fix: stale-stream warning. If
            // we've gone >30 s without a single PoolUpdate AND the watcher
            // has reported the stream is up (last_grpc_event_ms > 0), the
            // stream is stalled. Log a warning every ~30 s tick so the
            // operator notices.
            let now_ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            let last_ms = last_grpc_event_ms.load(std::sync::atomic::Ordering::Relaxed);
            if last_ms > 0
                && now_ms - last_ms > 30_000
                && tick_count % 150 == 0  // ~30 s @ 200 ms tick = log every 150 ticks
            {
                warn!(
                    "[WATCHDOG] No PoolUpdate received for {} s — stream may be stalled",
                    (now_ms - last_ms) / 1000
                );
            }
        }

        // 5b. Check snapshot size (M6 FIX: use ref accessors, no clone)
        if snapshot_svc.mints_ref().len() < config.brain.l_min + 1 {
            sleep_remaining(t0, interval).await;
            continue;
        }

        // 5c. Build W matrix (M6 FIX: direct ref, no snapshot clone)
        let hub_indices = vec![0, 1]; // W4 FIX: SOL=0 + USDC=1 as hubs (more synthetic routes)
        let graph = arb_graph::build_log_matrix_from_pools(
            snapshot_svc.mints_ref(),
            snapshot_svc.pools_ref(),
            config.brain.reference_trade_sol,
            &hub_indices,
            config.synth_penalty_log(),
            config.brain.mlofi_k,
        );

        // 5d. Tropical scan (single L, rotating)
        let candidates = arb_tropical::scan_all_lengths(
            &graph.w,
            graph.n,
            current_l,
            current_l, // single L per tick
            config.profit_threshold_log(),
        );
        let scan_ms = t0.elapsed().as_secs_f64() * 1000.0;
        total_candidates += candidates.len() as u64;

        // 5e. Advance L rotation
        let this_l = current_l;
        current_l = pipeline::advance_l(current_l, config.brain.l_min, config.brain.l_max);

        // P5.4 (2026-04-28): single-fetch_add per tick — records every
        // candidate Tropical produced at this length. Zero ops when
        // `candidates` is empty (guarded inside `record_cycles_detected`).
        arb_metrics::record_cycles(this_l as u8, candidates.len() as u64);

        if candidates.is_empty() {
            // P5.4: still capture tick latency for empty-result ticks so
            // the dashboard's `arb_tick_latency_ms_avg` reflects every
            // active scan, not only the (slower) ticks that go all the
            // way through the solver. Bias-free latency tracking.
            arb_metrics::record_latency(t0.elapsed().as_secs_f64() * 1000.0);
            sleep_remaining(t0, interval).await;
            continue;
        }

        info!(
            "[BRAIN] L={}: {} candidates (best={:+.4}%) [{:.1}ms]",
            this_l,
            candidates.len(),
            candidates[0].roi_pct,
            scan_ms
        );

        // 5f. Convert to solver inputs
        let solver_inputs = pipeline::candidates_to_solver_inputs(
            &candidates,
            &graph.edge_info,
            &graph.edge_types,
            graph.n,
            config.fees.default_pool_fee_rate,
            config.fees.base_tx_fee_sol,
            config.fees.jito_tip_sol,
            config.brain.top_k_for_solver,
            config.fees.kamino_flash_fee_bps / 10_000.0, // W1 FIX: from config
        );

        // [JX/M4-DBG] Trace cycle drops between tropical scan and MILP solver.
        // candidates_to_solver_inputs filters out cycles with alpha<=0 or
        // missing edge.reserve_in (F18). If `solver_inputs.len() == 0` while
        // `candidates.len() > 0`, the snapshot service hasn't hydrated reserves
        // yet (cold-start) — see crates/arb-graph/src/pipeline.rs:119-122.
        info!(
            "[BRAIN] solver_inputs={} (filtered from {} candidates)",
            solver_inputs.len(),
            candidates.len()
        );

        if solver_inputs.is_empty() {
            sleep_remaining(t0, interval).await;
            continue;
        }

        // [JX/M4-DBG] Dump first candidate's MILP inputs for root-cause analysis.
        // Expected after hotfix: alpha ≤ 1.0, gamma ≤ 0.004, depth > 0.
        // If depth < 1e-6 → solver post-filter `q_optimal < 1e-6` will drop it
        // even if MILP picks z=1 (see crates/arb-solver/src/lib.rs:138).
        if let Some(c0) = solver_inputs.first() {
            let net_rate = c0.alpha - c0.beta;
            let q_max = c0.depth.min(config.brain.budget_sol);
            let expected_pnl = net_rate * q_max - c0.gamma;
            info!(
                "[BRAIN] DBG cycle[0] alpha={:.6} beta={:.6} gamma={:.6} depth={:.6e} q_max={:.6e} expected_pnl={:+.6}",
                c0.alpha, c0.beta, c0.gamma, c0.depth, q_max, expected_pnl
            );
        }

        // 5g. MILP solve — P3.7-bis wired: enforce absolute deadline from config.
        // `config.solver.mip_time_limit` is in seconds (HiGHS native); convert to ms
        // for `solve_mip_with_timeout`. On timeout → tropical top-1 fallback so we
        // never miss a slot. See ROADMAP §P3.7 and crates/arb-solver/src/lib.rs:171.
        let result = arb_solver::solve_mip_with_timeout(
            &solver_inputs,
            config.brain.budget_sol,
            config.brain.max_simultaneous_cycles,
            config.solver.min_profit_threshold_solver,
            config.solver.latency_budget_ms,
            config.solver.mip_time_limit * 1000.0,
        );

        // [JX/M4-DBG] Trace MILP outcome. status="optimal" means HiGHS converged,
        // "timeout_fallback" means tropical top-1 was used, "infeasible" means
        // no candidate passes constraints (budget/min_profit/max_simul).
        info!(
            "[BRAIN] MILP status={} cycles_selected={} time={:.1}ms",
            result.status,
            result.cycles.len(),
            result.time_ms
        );

        // [JX/M5 PROD 2026-04-27] M3 fix: hoist RouteMapper construction
        // OUT of the per-cycle loop. The mint set is stable for all cycles
        // selected within a single tick (snapshot doesn't mutate during
        // brain processing). Building one mapper per tick instead of one
        // per cycle saves 320 kB/cycle alloc churn on 200 mints.
        let route_mapper = arb_executor::RouteMapper::new(snapshot_svc.mints_ref().to_vec());

        // 5h. For each selected cycle: gate → execute
        for selected in &result.cycles {
            info!(
                "[JX/M2c] HOT_LOOP_ENTER cycle_id={} qty_sol={:.6} pnl_sol={:.6} path_len={}",
                selected.id,
                selected.quantity_sol,
                selected.pnl_net_sol,
                selected.path.len()
            );
            // Risk check
            let (can_trade, reason) = risk.can_trade();
            if !can_trade {
                warn!("[RISK] Blocked: {}", reason);
                break;
            }

            // F16 FIX: Pre-trade gate — subset of checks (no book data in this pipeline)
            // [JX/M5 PROD 2026-04-27] M5 fix: amm_gate is now hoisted outside
            // the hot loop (see boot section). Per-cycle construction was a
            // P1 perf smell flagged by audit ROUND 1.
            // [JX/M4 FIX 2026-04-26] FlashloanRouter mode: our capital risk is
            // gas+tip (≈ 0.001 SOL ≈ $0.15), NOT the borrowed quantity. The
            // default INSUFFICIENT_MARGIN check (notional/portfolio > 0.5) was
            // rejecting every flashloan candidate because
            // `borrowed_qty (10 SOL) / our_balance (10 SOL) = 100%` → reject.
            // In flashloan mode, our portfolio remains untouched until repay;
            // the only risk is the gas + tip we lose on revert. Pass actual
            // risk capital to the gate. Observed live 2026-04-26 21:42 on
            // Frankfurt localnet: 276 cycles HOT_LOOP_ENTER → 276 NOGO before
            // this fix, expected ≈ 100% pass after.
            let flash_risk_sol = config.fees.jito_tip_sol
                + config.fees.base_tx_fee_sol * 10.0;
            // [AUDIT #6] Real measured depth for the AMM slippage gate:
            // the binding leg's input-side reserve, in the same units as
            // `selected.quantity_sol` (both derive from `reserve_in`, so
            // the ratio quantity/depth is a true utilisation fraction).
            // `CycleInput.id` is the pre-filter enumerate index, so we
            // must `find`, not index. Missing entry → 0.0 → the gate
            // fails safe with UNKNOWN_POOL_DEPTH.
            let cycle_depth = solver_inputs
                .iter()
                .find(|c| c.id == selected.id)
                .map(|c| c.depth)
                .unwrap_or(0.0);
            let gate_result = amm_gate.check(
                selected.quantity_sol,
                flash_risk_sol * 150.0,    // notional_usd = risk capital, not borrowed
                0.0,
                risk.balance() * 150.0,
                1.0, // best_price (AMM: mid price)
                1.0, // exec_price (AMM: same, slippage is in math layer)
                Some(&[]), // empty book = skip book checks with min_levels=0
                0,
                cycle_depth,
            );
            if !gate_result.passed {
                warn!("[GATE] NOGO: {}", gate_result.reject_code);
                continue;
            }

            // F5 FIX: Rate limit — max 1 bundle/sec for Jito
            let now_ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as i64;
            // [JX/M5 PROD 2026-04-27] M2 fix: configurable rate limit.
            // Was hardcoded to 1000 ms (1 bundle/sec). Default 200 ms (5/sec)
            // for HFT, but `config.execution.bundle_rate_limit_ms = 0`
            // disables the gate entirely.
            let rate_limit_ms = config.execution.bundle_rate_limit_ms as i64;
            if rate_limit_ms > 0 && now_ms - last_bundle_sent_ms < rate_limit_ms {
                // Skip this cycle — too soon after last send
                continue;
            }

            // F6 FIX: Verify wallet has enough for gas + tip
            let min_balance_for_tx = config.fees.jito_tip_sol + config.fees.base_tx_fee_sol * 10.0;
            if risk.balance() < min_balance_for_tx {
                warn!("[BALANCE] Insufficient for gas+tip: {:.6} < {:.6}", risk.balance(), min_balance_for_tx);
                break;
            }

            // [JX/M5 PROD 2026-04-27 PHASE H — G1 fix] Expand synthetic edges
            // (`edge_type == 2`, built via SOL/USDC hub) into their two direct
            // hops *before* route mapping and pool resolution. Without this,
            // the synthetic edge's `pool_ref == "addrA|addrB"` triggers
            // `partial PoolInfo (0/N legs)` for every cycle that goes through a
            // hub — and on the G' soak that was 100 % of cycles, so
            // `real TX compiled` stayed at 0 for 7h11. After expansion every
            // consecutive pair (i, j) in the path corresponds to a direct
            // pool that `SnapshotService::get_pool_reserves` can resolve.
            let expanded_path = arb_graph::expand_synthetic_path(
                &selected.path,
                &graph.edge_info,
            );
            if expanded_path.len() != selected.path.len() {
                // [JX/M5 PROD 2026-04-27 PHASE H — H-3] Promoted to info so
                // the operator can verify in the live log that the expansion
                // is firing (and how aggressively). Drop to debug once the
                // expansion has been steady-state for a full session.
                info!(
                    "[G1] expanded path: {} → {} hops (cycle_id={})",
                    selected.path.len(),
                    expanded_path.len(),
                    selected.id,
                );
            }

            // [JX/M5 PROD 2026-04-27 PHASE H — G1 fix, defensive]
            // The graph builder has a known incoherence: when a synthetic
            // edge `(i, j)` is upgraded a second time (e.g. via USDC after
            // already being created via SOL), the new path is sometimes
            // longer than `MAX_PASSES` levels of expansion can unroll —
            // we have observed pool_refs with 3 hops glued by `|`, which
            // breaks the snapshot lookup. Until the builder is rewritten
            // (Phase H follow-up), skip any cycle whose expanded path
            // still contains an `edge_type == 2` edge so the downstream
            // compile only ever sees direct-pool legs.
            let still_synth = (0..expanded_path.len().saturating_sub(1)).any(|i| {
                let from = expanded_path[i] as usize;
                let to = expanded_path[i + 1] as usize;
                graph
                    .edge_info
                    .get(&(from, to))
                    .map(|ei| ei.edge_type == 2)
                    .unwrap_or(false)
            });
            if still_synth {
                // [JX/M5 PROD 2026-04-27 PHASE H — H-3] Once the H-3 builder
                // fix lands, this branch should fire ~never. Promote to warn
                // so any residual case is visible without RUST_LOG changes;
                // the count tells us if the builder still has a corner case
                // (e.g. multi-hub topology) worth investigating.
                warn!(
                    "[G1] skip cycle {}: synthetic residue after expansion ({} → {} hops)",
                    selected.id,
                    selected.path.len(),
                    expanded_path.len(),
                );
                continue;
            }

            // Route mapping — reuse the per-tick mapper hoisted at line 776
            // (audit #3: the inner re-declaration shadowed it, recreating a
            // ~320 kB mint-map for every candidate cycle).
            let swap_pairs = match route_mapper.swap_pairs(&expanded_path) {
                Ok(p) => p,
                Err(e) => {
                    warn!("[ROUTE] Failed: {}", e);
                    continue;
                }
            };

            // TX plan — use dynamic tip (W8 FIX)
            // AH4: When AllenHark is the primary relay, the tip SystemTransfer
            // destination MUST be one of the 11 official AllenHark tip wallets
            // (random selection enforces uniform load balancing per doc §4).
            // Otherwise we keep the existing Jito tip-accounts rotation.
            let borrow_lamports = (selected.quantity_sol * 1_000_000_000.0) as u64;
            // [JX/M5 PROD 2026-04-27] M11 fix: minimize String allocations.
            // For the AllenHark path the random pick must remain owned (the
            // selection is per-cycle to enforce load balancing). For the
            // Jito path we borrow directly from the config Vec — zero clone.
            let tip_account_owned: Option<String> = if config.allenhark.enabled {
                Some(arb_network::select_random_allenhark_tip(
                    &config.allenhark.effective_tip_wallets(),
                ))
            } else {
                None
            };
            let tip_account: &str = match &tip_account_owned {
                Some(s) => s.as_str(),
                None => &config.network.jito_tip_accounts
                    [tick_count as usize % config.network.jito_tip_accounts.len()],
            };
            // AH4: When AllenHark is enabled, enforce the spec-mandated
            // minimum of 0.001 SOL (1_000_000 lamports) as the floor.
            let min_tip_lamports = if config.allenhark.enabled {
                arb_config::ALLENHARK_TIP_MIN_LAMPORTS
                    .max((config.allenhark.tip_min_sol * 1_000_000_000.0) as u64)
            } else {
                (config.fees.jito_tip_sol * 1_000_000_000.0) as u64
            };
            // [JX/M5 PROD 2026-04-27] M1 fix: configurable tip share.
            // Was hardcoded to 50.0; now flows from `config.fees.tip_profit_share_pct`
            // (default 50%). Operator can dial up to 60-70% during periods
            // of fierce MEV competition or down to 30-40% when slots are
            // cheap.
            let dynamic_tip = arb_network::calculate_dynamic_tip(
                selected.pnl_net_sol,
                config.fees.tip_profit_share_pct,
                &tip_floor,
                min_tip_lamports,
            );

            // J2-M: let the FlashloanRouter pick the provider for this loan.
            // Today only Kamino is registered, so `pick` can only return Kamino
            // when reserves allow. If the router can't find a candidate (empty
            // or all disabled) we fall back to Kamino defaults with a WARN so
            // operations are visible, and we NEVER default to an unwired backend.
            let (flash_provider_name, flash_fee_bps) = match flash_router.pick(borrow_lamports) {
                Some(p) => (p.name().to_string(), p.fee_bps()),
                None => {
                    warn!(
                        "[FLASH] Router returned no provider for {} lamports; defaulting to Kamino {} bps",
                        borrow_lamports, arb_executor::KAMINO_FEE_BPS
                    );
                    (
                        arb_executor::KAMINO_PROVIDER_NAME.to_string(),
                        arb_executor::KAMINO_FEE_BPS,
                    )
                }
            };

            let tx_plan = match arb_executor::build_tx_plan_for_provider(
                &swap_pairs,
                borrow_lamports,
                dynamic_tip,
                tip_account,
                config.execution.compute_unit_limit,
                config.fees.priority_fee_lamports,
                &flash_provider_name,
                flash_fee_bps,
            ) {
                Ok(plan) => plan,
                Err(e) => {
                    warn!("[TX] Build failed: {}", e);
                    continue;
                }
            };

            // J1-M (2026-04-24): ALT pre-flight observability. Once the plan
            // crosses the `ALT_USEFUL_THRESHOLD` (32 accounts) or its plain
            // serialized size would exceed `MAX_TX_SIZE` (1232 B), we log a
            // single warn line per cycle so operations can track how often
            // we're bumping into the limit *before* J1-E wires real ALTs.
            // Pure observability — no behavior change.
            let ix_accounts = arb_executor::estimate_unique_accounts(&tx_plan);
            let ix_data_bytes = arb_executor::estimate_ix_data(&tx_plan);
            if arb_executor::should_use_alt(ix_accounts, ix_data_bytes) {
                let est_size = arb_executor::estimate_tx_size_no_alt(ix_accounts, ix_data_bytes);
                warn!(
                    "[ALT] tx_plan would benefit from an ALT: {} unique accounts, \
                     {} ix data bytes, estimated no-ALT size = {} B (MAX = {} B, \
                     threshold = {} accounts). Switch to ALT pending J1-E.",
                    ix_accounts,
                    ix_data_bytes,
                    est_size,
                    arb_executor::MAX_TX_SIZE,
                    arb_executor::alt_manager::ALT_USEFUL_THRESHOLD,
                );
            }

            // ── JX/M2c-hot-loop (2026-04-26) ─────────────────────────
            // Under `--features solana`, attempt the real on-chain TX
            // compilation pipeline:
            //
            //   selected.path + edge_info → pool addresses
            //   pool addresses + snapshot → PoolInfo[]
            //   resolve_cycle_accounts(...) → ResolvedAccounts
            //   extract_swap_bundles_from_plan(plan, &resolved)
            //         → (Vec<SwapLeg>, Vec<DexRouterSwapAccounts>)
            //   SignContext { kamino_static, swap_legs, swap_accts, .. }
            //   compile_and_sign_real(plan, kp, rpc, &ctx) → SignedTxResult
            //
            // Runs in **observation mode** (logs only, no `continue`/
            // `break`) so the existing dry_run / submit branches below
            // remain bit-identical to pre-JX/M2c-hot-loop. A `None`
            // anywhere in the resolution chain falls back to the stub
            // path silently — the hot loop is therefore safe to enable
            // by default under `--features solana`.
            //
            // Default features: this whole block is compiled out;
            // behaviour is unchanged.
            #[cfg(feature = "solana")]
            if let Some(ref kamino_arc) = kamino_static {
                let mut pool_infos: Vec<arb_executor::PoolInfo> =
                    Vec::with_capacity(swap_pairs.len());
                let mut all_resolved = true;
                // [JX/M5 PROD 2026-04-27 PHASE H — G1 fix] Walk the **expanded**
                // path so each consecutive pair is a direct edge. The legacy
                // `selected.path` walk would hit synthetic edges with concat
                // pool_refs and always fall back to the stub (see comment block
                // at the call site of `expand_synthetic_path`).
                for i in 0..expanded_path.len().saturating_sub(1) {
                    let from = expanded_path[i] as usize;
                    let to = expanded_path[i + 1] as usize;
                    // [JX/M5 PROD 2026-04-27 PHASE H — G1-DIAG] Keep edge_type
                    // alongside pool_ref so the snapshot-miss log can tell the
                    // operator whether the lookup was on a direct edge (bug is
                    // on the snapshot side, e.g. eviction) or on a surviving
                    // synthetic edge (bug is in expand_synthetic_path).
                    let (pool_ref, edge_type) = match graph.edge_info.get(&(from, to)) {
                        Some(ei) => (ei.pool_ref.clone(), ei.edge_type),
                        None => {
                            warn!(
                                "[G1-DIAG] edge_info miss: cycle_id={} leg_idx={}/{} from={} to={} expanded_len={}",
                                selected.id,
                                i,
                                expanded_path.len().saturating_sub(1),
                                from,
                                to,
                                expanded_path.len(),
                            );
                            all_resolved = false;
                            break;
                        }
                    };
                    match snapshot_svc.get_pool_reserves(&pool_ref) {
                        Some(pr) => {
                            // [JX/M5 PROD 2026-04-27 PHASE H — H-2b fix]
                            // Some PoolReserves have `vault_a` or `vault_b`
                            // == None (DEX parser hasn't surfaced the vaults
                            // yet, or pool is a stub). `pool_info_from_pool_data`
                            // turns these into empty strings, which the
                            // downstream `Pubkey::from_str("")` interprets as
                            // `Invalid pubkey:` and crashes the message
                            // compile. Skip such cycles defensively until the
                            // snapshot layer always provides both vaults.
                            if pr.vault_a.is_none() || pr.vault_b.is_none() {
                                warn!(
                                    "[G1-DIAG] empty vaults: cycle_id={} leg_idx={}/{} pool_ref='{}' vault_a_present={} vault_b_present={}",
                                    selected.id,
                                    i,
                                    expanded_path.len().saturating_sub(1),
                                    pool_ref,
                                    pr.vault_a.is_some(),
                                    pr.vault_b.is_some(),
                                );
                                all_resolved = false;
                                break;
                            }
                            pool_infos.push(arb_executor::pool_info_from_pool_data(
                                &pr.pool_address,
                                &pr.pool_program,
                                pr.vault_a.as_deref(),
                                pr.vault_b.as_deref(),
                            ));
                        }
                        None => {
                            warn!(
                                "[G1-DIAG] snapshot miss: cycle_id={} leg_idx={}/{} from={} to={} edge_type={} pool_ref='{}'",
                                selected.id,
                                i,
                                expanded_path.len().saturating_sub(1),
                                from,
                                to,
                                edge_type,
                                pool_ref,
                            );
                            all_resolved = false;
                            break;
                        }
                    }
                }

                if all_resolved && pool_infos.len() == swap_pairs.len() {
                    // Re-derive PoolInfo bundle into ResolvedAccounts.
                    // We pass the kamino_static fields directly so the
                    // resolver does not re-derive PDAs.
                    let resolved = arb_executor::resolve_cycle_accounts(
                        &kamino_arc.user_authority,
                        &kamino_arc.reserve_liquidity_mint,
                        &kamino_arc.reserve,
                        &kamino_arc.reserve_source_liquidity,
                        &kamino_arc.reserve_liquidity_fee_receiver,
                        &swap_pairs,
                        &pool_infos,
                        tip_account,
                    );

                    match resolved.and_then(|r| {
                        arb_executor::extract_swap_bundles_from_plan(&tx_plan, &r)
                            .map(|(legs, accts)| (r, legs, accts))
                    }) {
                        Ok((resolved, swap_legs, swap_accts)) => {
                            // ── JX/M3 (2026-04-26) — ALT provisioning ──
                            //
                            // When `should_use_alt(...)` flags this plan,
                            // collect read-only candidate pubkeys from
                            // the resolved cycle, diff against the
                            // cached AltRecord, then call
                            // `ensure_alt_or_create` to create/extend the
                            // on-chain ALT before V0 message compile.
                            //
                            // Pure observation mode: any failure (RPC,
                            // pubkey parse, keypair) falls back to an
                            // empty `alts_vec` → SignContext.alts: &[]
                            // → bit-identical to JX/M2c-hot-loop.
                            // JX/M3 observability (2026-04-26): emit a summary
                            // line per cycle indicating whether we entered the
                            // ALT path and, if not, why. The hot loop is
                            // expected to be very chatty here during the
                            // localnet dry-run; downstream tooling parses
                            // these lines to compute cache-hit ratios and
                            // bytes-saved histograms.
                            let alts_vec: Vec<solana_sdk::address_lookup_table::AddressLookupTableAccount> =
                                if arb_executor::should_use_alt(ix_accounts, ix_data_bytes) {
                                    use solana_sdk::pubkey::Pubkey;
                                    use std::collections::HashSet;

                                    // 1. Read-only candidates: pool_program,
                                    //    pool_authority of each leg + Kamino LMA
                                    //    + lending_market + liquidity_mint.
                                    let mut seen = HashSet::new();
                                    let mut candidates: Vec<Pubkey> = Vec::new();
                                    let push = |s: &str,
                                                seen: &mut HashSet<Pubkey>,
                                                out: &mut Vec<Pubkey>| {
                                        if let Ok(pk) = s.parse::<Pubkey>() {
                                            if seen.insert(pk) {
                                                out.push(pk);
                                            }
                                        }
                                    };
                                    for a in resolved.swap_legs.iter() {
                                        push(&a.pool_program, &mut seen, &mut candidates);
                                        push(&a.pool_authority, &mut seen, &mut candidates);
                                    }
                                    push(&resolved.kamino.lending_market_authority, &mut seen, &mut candidates);
                                    push(&resolved.kamino.lending_market, &mut seen, &mut candidates);
                                    push(&resolved.kamino.reserve_liquidity_mint, &mut seen, &mut candidates);

                                    // 2. Diff against cached ALT addresses
                                    //    (per-payer key) so we only extend
                                    //    on-chain with brand-new pubkeys.
                                    let payer_str = &kamino_arc.user_authority;
                                    let to_extend: Vec<Pubkey> = {
                                        let mgr = alt_manager.read().await;
                                        let cached: HashSet<String> = mgr
                                            .get(payer_str)
                                            .map(|r| r.addresses.iter().cloned().collect())
                                            .unwrap_or_default();
                                        candidates
                                            .iter()
                                            .filter(|pk| !cached.contains(&pk.to_string()))
                                            .copied()
                                            .collect()
                                    };

                                    // 3. Reuse the boot-loaded shared keypair
                                    //    (no per-cycle disk read).
                                    match keypair_arc.as_ref() {
                                        Some(kp_arc) => {
                                            let mgr_read = alt_manager.read().await;
                                            let provision = arb_executor::alt_manager::real::ensure_alt_or_create(
                                                &rpc_client_arc, &*mgr_read, kp_arc.as_ref(), &to_extend,
                                            ).await;
                                            drop(mgr_read);
                                            match provision {
                                                Ok(updated) => {
                                                    {
                                                        let mut w = alt_manager.write().await;
                                                        w.insert(updated.clone());
                                                    }
                                                    match updated.to_lookup_account() {
                                                        Ok(acct) => {
                                                            // JX/M3 observability:
                                                            // estimate the bytes
                                                            // we save vs the
                                                            // no-ALT layout.
                                                            // `accounts_via_alt`
                                                            // is clamped to the
                                                            // total unique
                                                            // accounts inside
                                                            // estimate_tx_size_with_alt,
                                                            // so passing the
                                                            // full ALT len is
                                                            // safe.
                                                            let bytes_no_alt = arb_executor::estimate_tx_size_no_alt(
                                                                ix_accounts, ix_data_bytes,
                                                            );
                                                            let bytes_with_alt = arb_executor::estimate_tx_size_with_alt(
                                                                ix_accounts, updated.len, ix_data_bytes,
                                                            );
                                                            let bytes_saved = bytes_no_alt
                                                                .saturating_sub(bytes_with_alt);
                                                            let cache_hit = to_extend.is_empty();
                                                            info!(
                                                                "[JX/M3] ALT ready: table={} len={} candidates={} extended_by={} cache_hit={} bytes_no_alt={} bytes_with_alt={} bytes_saved={}",
                                                                updated.table_pubkey,
                                                                updated.len,
                                                                candidates.len(),
                                                                to_extend.len(),
                                                                cache_hit,
                                                                bytes_no_alt,
                                                                bytes_with_alt,
                                                                bytes_saved,
                                                            );
                                                            vec![acct]
                                                        }
                                                        Err(e) => {
                                                            warn!("[JX/M3] to_lookup_account failed: {}", e);
                                                            Vec::new()
                                                        }
                                                    }
                                                }
                                                Err(e) => {
                                                    warn!("[JX/M3] ensure_alt_or_create failed: {}", e);
                                                    Vec::new()
                                                }
                                            }
                                        }
                                        None => {
                                            // Boot-time keypair load failed —
                                            // warning was already emitted.
                                            Vec::new()
                                        }
                                    }
                                } else {
                                    // JX/M3 observability: log the no-ALT
                                    // path so the dry-run analysis can
                                    // confirm the heuristic threshold is
                                    // calibrated correctly. Demoted to
                                    // `debug!` so production runs stay
                                    // quiet at INFO level.
                                    tracing::debug!(
                                        "[JX/M3] no-alt path: ix_accounts={} ix_data_bytes={} (should_use_alt=false)",
                                        ix_accounts,
                                        ix_data_bytes,
                                    );
                                    Vec::new()
                                };

                            // [JX/M5 PROD 2026-04-27 PHASE H — H-5 fallback]
                            // When `ensure_alt_or_create` fails (e.g. unfunded
                            // payer wallet, RPC -32002 "no record of a prior
                            // credit"), `alts_vec` is empty. Compiling a long
                            // cycle (≥ 5 ixs) without an ALT inevitably busts
                            // the 1232 B legacy-tx ceiling and surfaces as a
                            // `tx_size N exceeds Solana 1232 B cap` warn that
                            // pollutes the compile_failed counter without
                            // adding signal — the cycle was *known* to be too
                            // big. Pre-flight the estimated size; if we cannot
                            // make it fit (with or without ALT), skip with a
                            // dedicated `[H-5]` warn so ops can distinguish
                            // "we can't build a legal TX" from "we tried and
                            // the SDK rejected". Short cycles (path_len = 3-4)
                            // still compile fine without an ALT — that's the
                            // whole point of this fallback.
                            let alt_addr_count = alts_vec
                                .first()
                                .map(|a| a.addresses.len())
                                .unwrap_or(0);
                            let estimated_size = if alt_addr_count > 0 {
                                arb_executor::estimate_tx_size_with_alt(
                                    ix_accounts, alt_addr_count, ix_data_bytes,
                                )
                            } else {
                                arb_executor::estimate_tx_size_no_alt(
                                    ix_accounts, ix_data_bytes,
                                )
                            };
                            if estimated_size > 1232 {
                                warn!(
                                    "[H-5] skip cycle {}: tx_size estimated at {}B > 1232B cap \
                                     (ix_accounts={}, ix_data_bytes={}, alt_len={}). \
                                     Either fund the payer wallet so an ALT can be created, \
                                     or wait for shorter cycles.",
                                    selected.id,
                                    estimated_size,
                                    ix_accounts,
                                    ix_data_bytes,
                                    alt_addr_count,
                                );
                                continue;
                            }

                            let ctx = arb_executor::tx_compiler::real::SignContext {
                                kamino_accounts: &resolved.kamino,
                                solend_accounts: None,
                                swap_legs: &swap_legs,
                                swap_accts: &swap_accts,
                                jito_tip_account: tip_account,
                                alts: &alts_vec,
                            };
                            let rpc_url = config.effective_rpc_url();
                            // JX/M3 cleanup: use the keypair-aware variant so
                            // we avoid a second disk read of the JSON file.
                            let compile_result = match keypair_arc.as_ref() {
                                Some(kp_arc) => {
                                    arb_executor::tx_compiler::real::compile_and_sign_real_with_keypair(
                                        &tx_plan, kp_arc.as_ref(), &rpc_url, &ctx,
                                    )
                                }
                                None => arb_executor::tx_compiler::real::compile_and_sign_real(
                                    &tx_plan, &kp_path, &rpc_url, &ctx,
                                ),
                            };
                            match compile_result {
                                Ok(r) => info!(
                                    "[JX/M2c-DRY] real TX compiled: \
                                     {} bytes, {} ixs, sig={} (alts={})",
                                    r.tx_size_bytes,
                                    r.num_instructions,
                                    &r.signature[..r.signature.len().min(16)],
                                    alts_vec.len(),
                                ),
                                Err(e) => warn!(
                                    "[JX/M2c-DRY] compile_and_sign_real failed: {}", e
                                ),
                            }
                        }
                        Err(e) => warn!(
                            "[JX/M2c-DRY] resolve/extract failed: {}", e
                        ),
                    }
                } else {
                    warn!(
                        "[JX/M2c-DRY] partial PoolInfo resolution ({}/{} legs); \
                         skipping real compile, falling back to stub façade",
                        pool_infos.len(),
                        swap_pairs.len(),
                    );
                }
            }

            if config.execution.dry_run {
                // [JX/M4 2026-04-26] Enriched DRY log with tx_size predictions.
                // Pre-fix the log only carried `ixs` count, which masked the
                // critical fact that L≥3 cycles already overflow the 1232-byte
                // Solana TX limit (observed live: L=3 → 1397 B, L=6 → 2081 B).
                // We now report:
                //   • accounts        : unique writable+readonly accounts
                //   • tx_size_no_alt  : estimated bytes if compiled without ALT
                //   • tx_size_with_alt: estimated bytes if compiled with an ALT
                //                        covering all but ~4 must-be-explicit
                //                        signers/writables
                //   • fits_no_alt / fits_with_alt: bool gates against MAX_TX_SIZE
                // This lets ops verify ALT is necessary BEFORE we wire the
                // real-compile path (which is gated on PoolInfo resolution).
                let dry_no_alt = arb_executor::estimate_tx_size_no_alt(
                    ix_accounts, ix_data_bytes,
                );
                let alt_coverable = ix_accounts.saturating_sub(4);
                let dry_with_alt = arb_executor::estimate_tx_size_with_alt(
                    ix_accounts, alt_coverable, ix_data_bytes,
                );
                info!(
                    "[DRY] L={} | q={:.4} SOL | pnl={:+.6} SOL | ixs={} | accounts={} | \
                     flash_fee={} lamports | tip={} lamports | \
                     tx_size: no_alt={}B with_alt={}B max={}B fits_no_alt={} fits_with_alt={}",
                    this_l, selected.quantity_sol, selected.pnl_net_sol,
                    tx_plan.instructions.len(),
                    ix_accounts,
                    tx_plan.flash_repay_amount - tx_plan.flash_borrow_amount,
                    dynamic_tip,
                    dry_no_alt,
                    dry_with_alt,
                    arb_executor::MAX_TX_SIZE,
                    dry_no_alt <= arb_executor::MAX_TX_SIZE,
                    dry_with_alt <= arb_executor::MAX_TX_SIZE,
                );
                // [AUDIT #19] Dry-run cycles go to the paper ledger — a
                // real `record_cycle` here used to compound a fictional
                // balance (bypassing min_hub_balance once live), pollute
                // win-rate, and arm a real cooldown on simulated losses.
                risk.record_simulated(selected.pnl_net_sol);
                last_bundle_sent_ms = now_ms;
            } else {
                // F6 FIX: Real execution path (stub on Windows, real on RHEL with feature "solana")
                // AH8: use the effective RPC URL (AllenHark whitelist when enabled).
                // FX-MAIN-BIN-SOLANA-DISPATCH (2026-04-24): route through the
                // feature-dispatched facade so the binary compiles under any
                // feature combination. Under --features solana the facade
                // returns an explicit "pending J2-E" error that is logged via
                // the existing `Err(e) => warn!(...)` branch below.
                let rpc_url = config.effective_rpc_url();
                let signed = arb_executor::tx_compiler::compile_and_sign(
                    &tx_plan, &kp_path, &rpc_url,
                );
                match signed {
                    Ok(result) => {
                        info!("[TX] Compiled: {} bytes, {} ixs, sig={}", result.tx_size_bytes, result.num_instructions, &result.signature[..16]);
                        // J0-M (2026-04-24): Submit via Slipstream cascade when
                        // configured; fall back to the legacy direct `send_transaction`
                        // otherwise. The behaviour is identical to pre-J0-M when
                        // `slipstream = None`, so this wire-up is pure add-on.
                        let submit_outcome: Result<
                            (String, Option<arb_network::Leg>, std::time::Duration),
                            String,
                        > = if let Some(ss) = &slipstream {
                            match ss.submit(&result.base64_tx).await {
                                Ok(r) => Ok((r.request_id, Some(r.leg), r.elapsed)),
                                Err(arb_network::SlipstreamError::NoLegs) => {
                                    // Defense-in-depth: at boot we always append
                                    // Jito, so `NoLegs` should be unreachable. If
                                    // it ever triggers, fall back to the legacy
                                    // direct Jito path instead of dropping the TX.
                                    warn!("[SLIPSTREAM] NoLegs unexpected — falling back to direct Jito");
                                    arb_network::send_transaction(
                                        &http_client,
                                        &config.network.jito_block_engine_url,
                                        &result.base64_tx,
                                        true,
                                    )
                                    .await
                                    .map(|s| (s, None, std::time::Duration::ZERO))
                                    .map_err(|e| e.to_string())
                                }
                                Err(e) => Err(e.to_string()),
                            }
                        } else {
                            // Legacy direct Jito path (pre-J0-M behaviour).
                            arb_network::send_transaction(
                                &http_client,
                                &config.network.jito_block_engine_url,
                                &result.base64_tx,
                                true, // bundleOnly for revert protection
                            )
                            .await
                            .map(|s| (s, None, std::time::Duration::ZERO))
                            .map_err(|e| e.to_string())
                        };

                        match submit_outcome {
                            Ok((sig, leg, elapsed)) => {
                                let via = match leg {
                                    Some(l) => format!("slipstream/{:?} in {:?}", l, elapsed),
                                    None => "direct-jito".to_string(),
                                };
                                info!("[EXEC] ✓ TX sent via {}: {} | pnl={:+.6} SOL", via, sig, selected.pnl_net_sol);
                                risk.record_cycle(selected.pnl_net_sol, risk.balance() + selected.pnl_net_sol);
                                last_bundle_sent_ms = now_ms;
                            }
                            Err(e) => {
                                warn!("[EXEC] ✗ TX rejected: {}", e);
                                risk.record_cycle(-config.fees.base_tx_fee_sol, risk.balance() - config.fees.base_tx_fee_sol);
                            }
                        }
                    }
                    Err(e) => {
                        warn!("[TX] Compile failed: {}", e);
                    }
                }
            }

            total_executed += 1;
        }

        // 5i. Status log
        if tick_count % 100 == 0 {
            info!(
                "\n[STATUS] ── tick {} ──\n  Tokens:     {}\n  Pools:      {}\n  Candidates: {}\n  Executed:   {}\n  PnL:        {:+.6} SOL\n  Sim PnL:    {:+.6} SOL ({} cycles)\n  Balance:    {:.4} SOL\n  Win rate:   {:.1}%",
                tick_count,
                snapshot_svc.token_count(),
                snapshot_svc.pool_count(),
                total_candidates,
                total_executed,
                risk.total_pnl(),
                risk.sim_pnl(),
                risk.sim_cycles(),
                risk.balance(),
                risk.win_rate_pct(),
            );
        }

        // P5.4 (2026-04-28): record full-tick processing latency (excludes
        // sleep). Pairs with the `arb_metrics::record_latency` call inside
        // the empty-candidate early return so the dashboard sees every
        // active tick, regardless of whether it reached the solver.
        arb_metrics::record_latency(t0.elapsed().as_secs_f64() * 1000.0);
        sleep_remaining(t0, interval).await;
    }

    // [JX/M4 KILL_SWITCH 2026-04-26] `break` above turned the `loop` from
    // type `!` (diverging) into type `()`, so we need an explicit success
    // return to satisfy `main() -> Result<(), anyhow::Error>`.
    Ok(())
}

async fn sleep_remaining(t0: Instant, interval: std::time::Duration) {
    let elapsed = t0.elapsed();
    if elapsed < interval {
        tokio::time::sleep(interval - elapsed).await;
    }
}
