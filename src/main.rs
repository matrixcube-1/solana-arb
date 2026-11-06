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
use tracing::{error, info, warn};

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
    // [AUDIT-FIX DEC-PERSIST] Reload persisted mint decimals before the
    // first update — resolved values never hit the priced RPC again.
    snapshot_svc.attach_decimals_store(std::path::Path::new(
        &config.execution.decimals_store_path,
    ));
    info!(
        "[DECIMALS] persistent store {} → {} mint(s) preloaded",
        config.execution.decimals_store_path,
        snapshot_svc.decimals_cache_len()
    );
    // [AUDIT-FIX LIQ] Operator-set SOL→USD price expresses pool depth
    // in USD for the min_pool_liquidity_usd gate until the on-chain
    // Pyth reader lands. 0.0 → SOL-sided pools stay unmeasurable and
    // are excluded by a positive floor (fail-closed).
    snapshot_svc.set_sol_price(config.scanner.sol_usd_price);
    if config.scanner.sol_usd_price > 0.0 {
        info!(
            "sol_usd_price = ${:.2} (operator-set)",
            config.scanner.sol_usd_price
        );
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
            None => warn!(
                "[RISK] no keypair — balance stays at configured {:.4} SOL",
                risk.balance()
            ),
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
        // [FIX-2] √ proxy only for non-exact cycles unless forced
        legacy_sqrt_slippage_gate: config.execution.legacy_sqrt_slippage_gate,
        // [issue #3] Cold-start fail-closed: reject cycles whose exact
        // quote is unavailable (AccountStore not yet warm) instead of
        // falling back to the imprecise √ proxy. Default true
        // (config.execution.skip_cold_start_cycles defaults to true in
        // arb-config). Operators who explicitly want the legacy fallback
        // can set `skip_cold_start_cycles = false` in the TOML.
        skip_cold_start_cycles: config.execution.skip_cold_start_cycles,
        ..arb_gate::PreTradeChecker::default()
    };

    // W8 FIX: Fetch initial tip floor (use defaults on failure)
    let tip_floor = match arb_network::fetch_tip_floor(&http_client).await {
        Ok(floor) => {
            info!(
                "[TIP] Floor loaded: p50={:.6} p75={:.6} p95={:.6}",
                floor.p50_sol, floor.p75_sol, floor.p95_sol
            );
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
    let blockrazor: Option<arb_network::BlockrazorClient> =
        if config.blockrazor.enabled {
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
                warn!(
                    "[BLOCKRAZOR] getTipAccounts failed ({}), using Jito tip list",
                    e
                );
                Vec::new()
            }
        },
        None => Vec::new(),
    };
    if let Some(br) = &blockrazor {
        let effective = config.execution.effective_bundle_rate_limit_ms(true);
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
    // Honour the eRPC gRPC endpoint if configured. We pre-resolve
    // at the brain to log the choice once, then clone a YellowstoneConfig
    // with the effective endpoint/token to pass to the stream.
    let (ep_active, provider_token) =
        arb_network::grpc_stream::resolve_endpoint(&config.yellowstone, &config.erpc);
    let mut ys_config = config.yellowstone.clone();
    ys_config.endpoint = ep_active;
    match provider_token {
        // Provider token (eRPC api_key) — must be carried into the stream
        // config, it was previously dropped on the floor.
        Some(t) => ys_config.x_token = t,
        None => {
            // IP-whitelisted providers (eRPC without key) must
            // not inherit a stale Yellowstone x-token.
            if config.erpc.enabled && !config.erpc.grpc_endpoint.is_empty() {
                ys_config.x_token = String::new();
            }
        }
    }
    // [JX/M5 PROD 2026-04-27] M4 fix: gRPC watchdog with auto-reconnect.
    // The previous spawn would log + die silently if the stream crashed,
    // leaving the bot to operate on stale snapshot data forever (we
    // observed exactly this 2026-04-26 19:24 with `cycles_selected=0`
    // for 30 minutes). Now we wrap in `loop { run; sleep_with_backoff; }`
    // so transient gRPC failures (network blip, provider endpoint restart,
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
    let (vault_data_tx, vault_data_rx) = tokio::sync::mpsc::channel::<(String, Vec<u8>)>(4096);
    let (new_vaults_tx, new_vaults_rx) = tokio::sync::mpsc::channel::<Vec<String>>(64);
    // [FIX-2] Raw-account store for bit-exact quotes: the Geyser stream
    // forwards vault updates and every account owned by the five quoted
    // programs (pools, AmmConfigs, tick/bin arrays — already in the owner
    // filter); this task keeps only keys the hot loop tracks.
    let exact_store = config.execution.exact_quotes.then(|| {
        std::sync::Arc::new(std::sync::RwLock::new(arb_quote_exact::store::AccountStore::new()))
    });
    let exact_tx = exact_store.as_ref().map(|store| {
        let (tx, mut rx) = tokio::sync::mpsc::channel::<(String, u64, Vec<u8>)>(8192);
        let store = store.clone();
        tokio::spawn(async move {
            while let Some((k, slot, data)) = rx.recv().await {
                if let Ok(mut st) = store.write() {
                    st.upsert_if_tracked(&k, slot, &data);
                }
            }
        });
        tx
    });
    let vault_feed = std::sync::Arc::new(tokio::sync::Mutex::new(arb_network::VaultFeed {
        watch: std::sync::Arc::new(std::sync::RwLock::new(std::collections::HashSet::new())),
        data_tx: vault_data_tx,
        new_vaults_rx,
        exact_tx,
        exact_owners: [
            arb_quote_exact::pda::RAYDIUM_V4,
            arb_quote_exact::pda::RAYDIUM_CPMM,
            arb_quote_exact::pda::RAYDIUM_CLMM,
            arb_quote_exact::pda::WHIRLPOOL,
            arb_quote_exact::pda::METEORA_DLMM,
        ]
        .iter()
        .map(|s| s.to_string())
        .collect(),
    }));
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

            match arb_network::run_yellowstone_stream(&cfg_clone, tx_clone, Some(feed_clone)).await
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
        tip_floor,
        blockrazor,
        blockrazor_tip_accounts,
        last_grpc_event_ms,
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
        exact_store,
    };
    hot_loop::run(&mut ctx).await
}
