//! Solana DEX Arbitrage — Main Orchestrator
//!
//! G8: Wires all 8 crates into a complete pipeline:
//!   Yellowstone → Snapshot → Graph → Tropical → Solver → Gate → Executor → Risk

use anyhow::Result;
use arb_config::AppConfig;
use arb_graph::snapshot::SnapshotService;
use arb_network::PoolUpdate;
use std::path::Path;
use tokio::sync::mpsc;
use tracing::{info, warn, error};

mod hot_loop;

#[tokio::main(flavor = "multi_thread", worker_threads = 3)] // M7 FIX: 3 workers for 3 isolated CPUs (2,3,4)
async fn main() -> Result<()> {
    // rustls 0.23: the dep tree carries both `ring` and `aws-lc-rs`
    // providers (tonic + quinn + reqwest), so rustls cannot auto-select
    // a CryptoProvider and panics on first TLS handshake. Install the
    // aws-lc-rs provider explicitly once, before any gRPC/HTTPS use.
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();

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
    // Both KaminoProvider (0.1 bp, always) and SolendProvider (30 bps, backup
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
    // `fee_bps`, which means Kamino (0.1) wins over Solend (30) and the hot
    // loop behaviour is bit-identical to pre-J2-E/M3.
    let mut flash_router = arb_executor::FlashloanRouter::new();
    flash_router.register(Box::new(arb_executor::KaminoProvider));
    flash_router.register(Box::new(arb_executor::SolendProvider));
    info!(
        "FlashLoan: router with {} provider(s) — Kamino (0.1 bp, primary) + Solend (30 bps, backup)",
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
    let (ys_tx, ys_rx) = mpsc::channel::<PoolUpdate>(config.yellowstone.buffer_capacity);
    let mut snapshot_svc = SnapshotService::new(config.scanner.max_tokens);
    // [AUDIT-FIX LIQ] Operator-set SOL→USD price expresses pool depth
    // in USD for the min_pool_liquidity_usd gate until the on-chain
    // Pyth reader lands. 0.0 → SOL-sided pools stay unmeasurable and
    // are excluded by a positive floor (fail-closed).
    snapshot_svc.set_sol_price(config.scanner.sol_usd_price);
    if config.scanner.sol_usd_price > 0.0 {
        info!("sol_usd_price = ${:.2} (operator-set)", config.scanner.sol_usd_price);
    } else {
        warn!(
            "sol_usd_price unset — SOL-sided pools are unmeasurable; \
             a positive min_pool_liquidity_usd will exclude them"
        );
    }

    // Risk state persistence: restore accumulated PnL, balance, failure
    // counters and any armed cooldown so a restart (deploy, crash, or
    // kill-switch fire drill) can't silently reset the risk gates.
    // Missing/corrupt file → fresh manager (fail-closed).
    let risk = if config.risk.state_path.is_empty() {
        arb_gate::RiskManager::new(
            config.brain.budget_sol,
            config.risk.min_hub_balance_sol,
            config.risk.max_consecutive_failures,
            config.risk.failure_cooldown_ms,
        )
    } else {
        match arb_gate::RiskManager::load_state(
            std::path::Path::new(&config.risk.state_path),
            config.risk.min_hub_balance_sol,
            config.risk.max_consecutive_failures,
            config.risk.failure_cooldown_ms,
        ) {
            Some(rm) => {
                info!(
                    "[RISK] State restored from {}: balance={:.4} SOL pnl={:+.4} SOL cycles={} win_rate={:.1}%",
                    config.risk.state_path, rm.balance(), rm.total_pnl(),
                    rm.cycles_executed(), rm.win_rate_pct(),
                );
                rm
            }
            None => arb_gate::RiskManager::new(
                config.brain.budget_sol,
                config.risk.min_hub_balance_sol,
                config.risk.max_consecutive_failures,
                config.risk.failure_cooldown_ms,
            ),
        }
    };

    // [AUDIT-FIX E] Seed the risk ledger from the wallet's REAL on-chain
    // hub balance (native lamports + wSOL ATAs) when the solana feature,
    // RPC and keypair are all live. Fallback keeps the configured budget
    // with an explicit warning — better stale than fabricated.
    #[cfg(feature = "solana")]
    let risk = {
        let mut risk = risk;
        match keypair_arc.as_ref() {
            Some(kp) => {
                use solana_sdk::signer::Signer;
                let payer = kp.pubkey();
                match arb_config::SOL_MINT.parse::<solana_sdk::pubkey::Pubkey>() {
                    Ok(wsol) => {
                        match arb_executor::confirmation::real::fetch_hub_balance_sol(
                            &rpc_client_arc, &payer, &wsol,
                        ).await {
                            Ok(onchain) => {
                                info!(
                                    "[RISK] on-chain hub balance: {:.6} SOL (was seeded with budget {:.4})",
                                    onchain, risk.balance()
                                );
                                risk.set_hub_balance(onchain);
                            }
                            Err(e) => warn!(
                                "[RISK] on-chain balance fetch failed ({}) — keeping configured {:.4} SOL",
                                e, risk.balance()
                            ),
                        }
                    }
                    Err(e) => warn!("[RISK] bad SOL_MINT constant: {}", e),
                }
            }
            None => warn!("[RISK] no keypair — balance stays at configured {:.4} SOL", risk.balance()),
        }
        risk
    };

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
        // [AUDIT 8.7] Was hardcoded 500.0 — the config key existed but was
        // never read. Now wired: operator controls the AMM slippage gate.
        max_slippage_bps: config.execution.max_slippage_bps as f64,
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

    // ── 3c. BlockRazor executor backend ──
    // When [blockrazor].enabled, the hot loop submits signed TX via
    // `POST {endpoint}/sendTransaction` and takes its tip accounts from
    // `POST {endpoint}/getTipAccounts` (with the configured Jito list as
    // fallback). A failed tip fetch never aborts boot — the fallback list
    // keeps behaviour identical to pre-BlockRazor builds.
    let blockrazor: Option<arb_network::BlockrazorClient> = if config.blockrazor.enabled {
        match arb_network::BlockrazorClient::new(&http_client, &config.blockrazor) {
            Ok(c) => {
                info!(
                    "[BLOCKRAZOR] enabled: endpoint={} mode={} safe_window={} revert_protection={}",
                    config.blockrazor.endpoint, config.blockrazor.mode,
                    config.blockrazor.safe_window, config.blockrazor.revert_protection
                );
                Some(c)
            }
            Err(e) => {
                error!("[BLOCKRAZOR] invalid config, submission disabled: {}", e);
                None
            }
        }
    } else {
        None
    };
    let blockrazor_tip_accounts: Vec<String> = match &blockrazor {
        Some(c) => match c.get_tip_accounts().await {
            Ok(accts) => {
                info!("[BLOCKRAZOR] {} tip accounts loaded", accts.len());
                accts
            }
            Err(e) => {
                warn!("[BLOCKRAZOR] getTipAccounts failed ({}), using Jito tip list", e);
                Vec::new()
            }
        },
        None => Vec::new(),
    };
    if let Some(br) = &blockrazor {
        let effective = config
            .execution
            .effective_bundle_rate_limit_ms(true);
        if effective != config.execution.bundle_rate_limit_ms {
            warn!(
                "[BLOCKRAZOR] bundle_rate_limit_ms={}ms exceeds the 3 TPS plan — clamped to {}ms",
                config.execution.bundle_rate_limit_ms, effective
            );
        }
        // BlockRazor recommends a ~30 s /health ping to keep the
        // connection warm for low-frequency clients.
        let br = br.clone();
        tokio::spawn(async move {
            let mut iv = tokio::time::interval(std::time::Duration::from_secs(30));
            iv.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                iv.tick().await;
                match br.health().await {
                    Ok(d) => info!("[BLOCKRAZOR] health ok ({}ms)", d.as_millis()),
                    Err(e) => warn!("[BLOCKRAZOR] health ping failed: {}", e),
                }
            }
        });
    }

    // ── 4. Spawn Yellowstone gRPC stream ──
    // AH7: honour the AllenHark gRPC endpoint if configured. We pre-resolve
    // at the brain to log the choice once, then clone a YellowstoneConfig
    // with the effective endpoint/token to pass to the stream.
    let (ep_active, ah_token) =
        arb_network::grpc_stream::resolve_endpoint(&config.yellowstone, &config.allenhark, &config.erpc);
    let mut ys_config = config.yellowstone.clone();
    ys_config.endpoint = ep_active;
    match ah_token {
        // Provider token (eRPC api_key) — must be carried into the stream
        // config, it was previously dropped on the floor.
        Some(t) => ys_config.x_token = t,
        None => {
            // IP-whitelisted providers (AllenHark, eRPC without key) must
            // not inherit a stale Yellowstone x-token.
            if (config.allenhark.enabled && !config.allenhark.grpc_endpoint.is_empty())
                || (config.erpc.enabled && !config.erpc.grpc_endpoint.is_empty())
            {
                ys_config.x_token = String::new();
            }
        }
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

    // [AUDIT 2026-11-03] Dynamic SPL-vault subscription: vault addresses
    // discovered by the snapshot are pushed into the running Geyser
    // subscription via Yellowstone's request sink — replaces the RPC
    // vault poller (~50k getMultipleAccounts/h → 0). `vault_rx` carries
    // raw SPL balances to `apply_vault_account`; `new_vaults_tx` carries
    // newly-seen vault addresses to the resubscribe path.
    let (vault_data_tx, vault_data_rx) =
        tokio::sync::mpsc::channel::<(String, Vec<u8>)>(4096);
    let (new_vaults_tx, new_vaults_rx) =
        tokio::sync::mpsc::channel::<Vec<String>>(64);
    let vault_feed = std::sync::Arc::new(tokio::sync::Mutex::new(
        arb_network::VaultFeed {
            watch: std::sync::Arc::new(std::sync::RwLock::new(
                std::collections::HashSet::new(),
            )),
            data_tx: vault_data_tx,
            new_vaults_rx,
        },
    ));
    tokio::spawn(async move {
        let mut backoff_ms: u64 = 500;
        const BACKOFF_MAX_MS: u64 = 30_000;
        loop {
            let tx_clone = ys_tx_for_watchdog.clone();
            let cfg_clone = ys_config.clone();
            let feed_clone = vault_feed.clone();
            // Stamp a "stream-live" sentinel so the watchdog observer in
            // the hot loop knows the watcher itself is at least running
            // (even if no events have arrived yet).
            let now_ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            last_grpc_event_ms_for_stream.store(now_ms, std::sync::atomic::Ordering::Relaxed);

            match arb_network::run_yellowstone_stream(
                &cfg_clone,
                tx_clone,
                Some(feed_clone),
            )
            .await
            {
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

    // eRPC Direct Shreds — Jito `ShredstreamProxy/SubscribeEntries`
    // gRPC feed. Pre-block observations (~500 ms before the same state
    // is confirmed over Geyser): each streamed `Entry` carries a bincode
    // `Vec<solana_entry::Entry>`; the consumer walks it for static
    // account keys and matches them against our DEX program IDs plus
    // the hot-loop-maintained set of tracked pool/vault accounts.
    // Purely additive — nothing runs unless the endpoint is configured.
    let mut shred_watch: Option<
        std::sync::Arc<std::sync::RwLock<arb_network::AccountFilter>>,
    > = None;
    let mut shred_touch_rx: Option<tokio::sync::mpsc::Receiver<Vec<String>>> =
        None;
    let mut slot_tip = None;
    if config.erpc.enabled && !config.erpc.shredstream_endpoint.is_empty() {
        let endpoint = config.erpc.shredstream_endpoint.clone();
        let key = config.erpc.resolve_api_key();
        let token = if key.is_empty() { None } else { Some(key) };
        let (batch_tx, mut batch_rx) =
            tokio::sync::mpsc::channel::<arb_network::ShredBatch>(8192);
        let watch: std::sync::Arc<
            std::sync::RwLock<arb_network::AccountFilter>,
        > = std::sync::Arc::new(std::sync::RwLock::new(
            arb_network::AccountFilter::new(),
        ));
        shred_watch = Some(watch.clone());
        // Pre-block touched accounts → snapshot staleness marking. Lossy
        // under pressure (try_send): touches expire in ms anyway, so a
        // dropped batch only narrows the staleness window momentarily.
        let (touch_tx, touch_rx) =
            tokio::sync::mpsc::channel::<Vec<String>>(64);
        shred_touch_rx = Some(touch_rx);
        // Shared chain tip: the newest slot seen on the Shredstream,
        // consumed by the hot loop's [SLOT-LAG] diagnostics.
        let tip = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
        slot_tip = Some(tip.clone());
        info!("[MAIN] eRPC Shredstream enabled → {}", endpoint);
        tokio::spawn(async move {
            arb_network::run_shredstream(endpoint, token, batch_tx).await;
        });
        tokio::spawn(async move {
            use std::time::{Duration, Instant};
            let dex = arb_network::dex_program_filter();
            let mut win_start = Instant::now();
            let (mut n_entries, mut n_txs, mut n_bad) = (0u64, 0u64, 0u64);
            let (mut n_dex, mut n_pool) = (0u64, 0u64);
            let mut max_slot = 0u64;
            let mut bad_dumped = 0u32;
            while let Some(batch) = batch_rx.recv().await {
                n_entries += 1;
                max_slot = max_slot.max(batch.slot);
                tip.store(max_slot, std::sync::atomic::Ordering::Relaxed);
                match arb_network::decode_tx_account_keys(&batch.entries) {
                    Some(tx_keys) => {
                        let mut touched: std::collections::HashSet<[u8; 32]> =
                            std::collections::HashSet::new();
                        if let Ok(pools) = watch.read() {
                            for keys in &tx_keys {
                                n_txs += 1;
                                if arb_network::tx_touches(keys, &dex) {
                                    n_dex += 1;
                                }
                                if arb_network::tx_touches(keys, &pools) {
                                    n_pool += 1;
                                    touched.extend(
                                        arb_network::tx_touched_accounts(
                                            keys, &pools,
                                        )
                                        .copied(),
                                    );
                                }
                            }
                        }
                        if !touched.is_empty() {
                            let addrs: Vec<String> = touched
                                .iter()
                                .map(|k| bs58::encode(k).into_string())
                                .collect();
                            let _ = touch_tx.try_send(addrs);
                        }
                    }
                    None => {
                        n_bad += 1;
                        if bad_dumped < 3 {
                            bad_dumped += 1;
                            let (off, stage) =
                                arb_network::decode_probe_offset(&batch.entries);
                            warn!(
                                "[SHRED-DBG] decode fail stage={} off={}/{} head={:02x?}",
                                stage,
                                off,
                                batch.entries.len(),
                                &batch.entries[..batch.entries.len().min(64)]
                            );
                        }
                    }
                }
                if win_start.elapsed() >= Duration::from_secs(5) {
                    info!(
                        "[SHRED-GRPC] slot={} entries={} txs={} dex_hits={} \
                         pool_hits={} bad={} watch={}",
                        max_slot,
                        n_entries,
                        n_txs,
                        n_dex,
                        n_pool,
                        n_bad,
                        watch.read().map(|g| g.len()).unwrap_or(0),
                    );
                    win_start = Instant::now();
                    n_entries = 0;
                    n_txs = 0;
                    n_bad = 0;
                    n_dex = 0;
                    n_pool = 0;
                }
            }
            warn!("[SHRED-GRPC] consumer exited (producer channel closed)");
        });
    }

    info!("[MAIN] Pipeline ready. Entering main loop...");

    // ── 5. Hot loop (#22: extracted to src/hot_loop.rs) ──
    let mut ctx = hot_loop::HotLoopCtx {
        config,
        kp_path,
        ys_rx,
        snapshot_svc,
        risk,
        amm_gate,
        http_client,
        slipstream,
        tip_floor,
        blockrazor,
        blockrazor_tip_accounts,
        last_grpc_event_ms,
        shred_watch,
        shred_touch_rx,
        new_vaults_tx: Some(new_vaults_tx),
        vault_data_rx: Some(vault_data_rx),
        flash_router,
        kamino_static,
        #[cfg(feature = "solana")]
        alt_manager,
        #[cfg(feature = "solana")]
        rpc_client_arc,
        #[cfg(feature = "solana")]
        keypair_arc,
        slot_tip,
    };
    hot_loop::run(&mut ctx).await
}
