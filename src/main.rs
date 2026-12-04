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

mod capture_journal;
mod hot_loop;

fn main() -> Result<()> {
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

    // [`SYN-H08`] Fail-fast if live execution is requested on a build compiled
    // without `--features solana` (which otherwise degrades to a silent no-op).
    if !config.execution.dry_run && !cfg!(feature = "solana") {
        anyhow::bail!(
            "FATAL [SYN-H08]: execution.dry_run=false requires compiling with `--features solana` \
             (live V0 signing and confirmation are disabled in default-feature builds)"
        );
    }

    // [W1 FIX] Fail-closed live-readiness validation before RT init, runtime
    // creation, or any external network connection. In `dry_run = true`, surface
    // any remaining placeholders / live guards as a redacted startup warning.
    if !config.execution.dry_run {
        config.validate_live_ready()?;
    } else if let Err(e) = config.validate_live_ready() {
        warn!(
            "[CONFIG] dry_run=true live-readiness notice (would fail-closed in live mode): {}",
            arb_config::redact_url(&e.to_string())
        );
    }

    // [AUDIT-4 P1.2c] Declared-but-unwired config fields set to non-default
    // values — they parse but nothing reads them at runtime.
    for w in config.unwired_field_warnings() {
        warn!("[CONFIG] unwired field: {}", w);
    }

    // [`SYN-M11`] Pre-boot kill-switch check: do not spin up streams or RPC
    // tasks when the operator stop file is already armed on disk.
    if !config.execution.kill_switch_path.is_empty()
        && Path::new(&config.execution.kill_switch_path).exists()
    {
        warn!(
            "[KILL_SWITCH] {} already present at boot — exiting cleanly before startup",
            config.execution.kill_switch_path
        );
        return Ok(());
    }

    // ── 1b. Initialize RT BEFORE spawning Tokio workers (W2 FIX) ──
    arb_rt::init_rt(
        config.rt.enabled,
        config.rt.brain_cpu,
        config.rt.brain_priority,
        config.rt.mlockall,
    )?;
    arb_rt::print_diagnostics();

    // Explicit multi-thread Tokio runtime (3 workers mapped to [brain_cpu,
    // network_cpu, execution_cpu]) constructed AFTER `arb_rt::init_rt` so
    // `mlockall(MCL_CURRENT | MCL_FUTURE)` covers worker thread stacks and
    // each worker pins + pre-faults its stack in `on_thread_start`.
    let worker_cpus = [
        config.rt.brain_cpu,
        config.rt.network_cpu,
        config.rt.execution_cpu,
    ];
    let rt_enabled = config.rt.enabled;
    let rt_priority = config.rt.brain_priority;
    let prefault_bytes = config.rt.prefault_stack_bytes;
    let worker_idx = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let worker_idx_start = std::sync::Arc::clone(&worker_idx);

    let mut rt_builder = tokio::runtime::Builder::new_multi_thread();
    rt_builder
        .worker_threads(3)
        .thread_name("arb-worker")
        .enable_all();
    if rt_enabled && prefault_bytes > 0 {
        let clamped = prefault_bytes.min(arb_rt::MAX_PREFAULT_STACK_BYTES);
        rt_builder.thread_stack_size(clamped.saturating_add(arb_rt::STACK_HEADROOM_BYTES));
    }
    rt_builder.on_thread_start(move || {
        let idx = worker_idx_start.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if rt_enabled {
            // [AUDIT-4 P1.3] Tokio threads spawned from the RT main thread
            // inherit its brain-CPU affinity AND SCHED_FIFO. Workers 0..3
            // keep their pinned CPU (only worker 0 stays FIFO); the
            // blocking pool (idx >= 3) is moved to every CPU except the
            // brain CPU and reset to SCHED_OTHER so it cannot compete
            // with the hot loop on the isolated core.
            let policy = arb_rt::worker_rt_policy(idx, worker_cpus, worker_cpus[0]);
            match policy.affinity {
                arb_rt::CpuAffinity::Pin(cpu) => {
                    if let Err(e) = arb_rt::pin_thread_to_cpu(cpu) {
                        warn!("[RT] Failed to pin worker {} to CPU {}: {}", idx, cpu, e);
                    } else {
                        info!("[RT] Worker {} pinned to CPU {}", idx, cpu);
                    }
                    if prefault_bytes > 0 {
                        arb_rt::prefault_stack(prefault_bytes);
                    }
                }
                arb_rt::CpuAffinity::AllExcept(excluded) => {
                    if let Err(e) = arb_rt::pin_thread_to_cpus_except(excluded) {
                        warn!("[RT] Failed to unpin thread {} off CPU {}: {}", idx, excluded, e);
                    } else {
                        info!("[RT] Thread {} pinned to all CPUs except {}", idx, excluded);
                    }
                }
            }
            if policy.fifo {
                let _ = arb_rt::set_sched_fifo(rt_priority);
            } else {
                let _ = arb_rt::set_sched_other();
            }
        }
    });
    let runtime = rt_builder.build()?;
    runtime.block_on(run_engine(config_path, config))
}

/// Resolve the configured keypair path at startup. Live mode (`dry_run = false`)
/// always fails closed if the file is missing; `dry_run = true` tolerates a
/// missing keypair (`Ok(None)`) so dry-run observation boots without an on-disk
/// wallet (zero `Keypair::new()` in production orchestrator per `SYN-Y01`).
fn resolve_boot_keypair_path(config: &AppConfig) -> Result<Option<String>> {
    match arb_executor::load_keypair_path(&config.wallet.keypair_path) {
        Ok(p) => {
            if !Path::new(&p).exists() {
                if config.execution.dry_run {
                    warn!(
                        "[KEYPAIR] dry_run=true and resolved keypair '{}' not found on disk — continuing in observation dry-run without keypair",
                        p
                    );
                    return Ok(None);
                }
                anyhow::bail!("keypair file not found at '{}'", p);
            }
            info!("Keypair:   {}", p);
            Ok(Some(p))
        }
        Err(arb_executor::keypair::KeypairError::FileNotFound(missing))
            if config.execution.dry_run =>
        {
            warn!(
                "[KEYPAIR] dry_run=true and keypair '{}' not found — continuing in observation dry-run without keypair \
                 (run_engine.sh / run_poc.sh can generate a 0-SOL shadow keypair for TX compilation; live mode requires an existing wallet file)",
                missing
            );
            Ok(None)
        }
        Err(e) => Err(e.into()),
    }
}

async fn run_engine(config_path: String, config: AppConfig) -> Result<()> {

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
    let kp_path_opt = resolve_boot_keypair_path(&config)?;

    // ── 2b. FlashloanRouter (Kamino primary; Solend deregistered per SYN-H03) ──
    //
    // [`SYN-H03`] Solend is intentionally NOT registered until `SolendFlashAccounts`
    // (`solend_accounts: Some(...)` in `hot_loop.rs`) and dynamic 30 bps fee
    // propagation into the solver/sizing layer are wired end-to-end.
    let mut flash_router = arb_executor::FlashloanRouter::new();
    flash_router.register(Box::new(arb_executor::KaminoProvider));
    info!(
        "FlashLoan: router with {} provider(s) — Kamino (0.1 bp, primary; Solend deregistered)",
        flash_router.len()
    );

    {
        const FL5_KAMINO_RESERVE_LAMPORTS: u64 = 10_000 * 1_000_000_000; // 10 000 SOL
        flash_router.update_stats(
            "kamino",
            arb_executor::ProviderStats {
                reserve_available_lamports: FL5_KAMINO_RESERVE_LAMPORTS,
                recent_success_rate: 1.0,
                recent_latency_us: 0,
                disabled: false,
            },
        );
        info!(
            "[FL5] Seeded conservative reserves: kamino={} SOL (until ProviderReserveOracle is wired)",
            FL5_KAMINO_RESERVE_LAMPORTS / 1_000_000_000,
        );
    }

    // ── 2c. Shared Keypair + Kamino static accounts + AltManager + RpcClient ──
    //
    // [W3 FIX] Load the JSON keypair ONCE at boot (eliminates duplicate disk
    // read) and reuse the shared `Arc<Keypair>` for Kamino PDA resolution,
    // on-chain hub balance query, ALT provisioning, and hot-loop signing.
    #[cfg(feature = "solana")]
    let (keypair_arc, kamino_static): (
        Option<std::sync::Arc<solana_sdk::signer::keypair::Keypair>>,
        Option<std::sync::Arc<arb_executor::KaminoFlashAccounts>>,
    ) = match kp_path_opt.as_deref() {
        Some(kp_path) => {
            use solana_sdk::signer::Signer;
            let keypair = std::sync::Arc::new(
                arb_executor::tx_compiler::real::load_keypair(kp_path)
                    .map_err(|e| anyhow::anyhow!("keypair load at boot: {}", e))?,
            );
            let payer = keypair.pubkey();
            let kamino = match arb_executor::kamino_flash::real::build_accounts_for_payer(
                &payer,
                &config.kamino,
            ) {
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
            };
            (Some(keypair), kamino)
        }
        None => (None, None),
    };
    #[cfg(not(feature = "solana"))]
    #[allow(unused_variables)]
    let kamino_static: Option<std::sync::Arc<arb_executor::KaminoFlashAccounts>> = {
        let _ = &kp_path_opt;
        None
    };

    #[cfg(feature = "solana")]
    let alt_manager: std::sync::Arc<tokio::sync::RwLock<arb_executor::AltManager>> =
        std::sync::Arc::new(tokio::sync::RwLock::new(arb_executor::AltManager::new()));
    #[cfg(feature = "solana")]
    let rpc_client_arc: std::sync::Arc<solana_client::nonblocking::rpc_client::RpcClient> =
        std::sync::Arc::new(
            solana_client::nonblocking::rpc_client::RpcClient::new_with_timeout_and_commitment(
                config.effective_rpc_url(),
                std::time::Duration::from_millis(config.execution.timeout_ms.max(2_000)),
                solana_sdk::commitment_config::CommitmentConfig::confirmed(),
            ),
        );
    #[cfg(feature = "solana")]
    if !config.execution.dry_run {
        if let Some(kp) = keypair_arc.as_ref() {
            use solana_sdk::signer::Signer;
            let sidecar = alt_state_sidecar_path(&config.risk.state_path);
            let mut boot_alt_pks: Vec<String> = Vec::new();
            let mut push_alt_pk = |s: &str| {
                let t = s.trim();
                if !t.is_empty() && !boot_alt_pks.iter().any(|x| x == t) {
                    boot_alt_pks.push(t.to_string());
                }
            };
            for pk in &config.execution.alt_table_pubkeys {
                push_alt_pk(pk);
            }
            push_alt_pk(&config.execution.alt_table_pubkey);
            for pk in arb_executor::AltManager::load_table_pubkeys(&sidecar) {
                push_alt_pk(&pk);
            }
            let payer_b58 = kp.pubkey().to_string();
            for alt_pk in boot_alt_pks {
                match arb_executor::alt_manager::real::hydrate_any_alt_from_chain(
                    &rpc_client_arc,
                    &alt_pk,
                )
                .await
                {
                    Ok(rec) => {
                        let is_owned = rec.authority == payer_b58;
                        info!(
                            "[JX/M3] Hydrated existing on-chain ALT {} (len={}, authority={}, owned={})",
                            rec.table_pubkey,
                            rec.len,
                            if rec.authority.is_empty() { "<immutable>" } else { &rec.authority },
                            is_owned
                        );
                        let mut w = alt_manager.write().await;
                        if is_owned {
                            w.insert(rec);
                        } else {
                            w.insert_readonly(rec);
                        }
                    }
                    Err(e) => warn!(
                        "[JX/M3] Failed to hydrate configured/cached ALT {}: {} — skipping table",
                        alt_pk,
                        hot_loop::redact_rpc_str(&e.to_string())
                    ),
                }
            }
        }
    }
    #[cfg(feature = "solana")]
    {
        let mgr_r = alt_manager.read().await;
        info!(
            "[JX/M3] AltManager ready (total_tables={}, unique_addrs={}, active_writable={:?}), NonblockingRpcClient ready, keypair_loaded={} (RPC={})",
            mgr_r.total_table_count(),
            mgr_r.all_cached_addresses().len(),
            mgr_r.all_records().iter().map(|r| format!("{}:{}", &r.table_pubkey[..r.table_pubkey.len().min(8)], r.len)).collect::<Vec<_>>(),
            keypair_arc.is_some(),
            hot_loop::redact_rpc_str(&config.effective_rpc_url())
        );
    }

    // ── 3. Initialize components ──
    let (ys_tx, ys_rx) = mpsc::channel::<PoolUpdate>(config.yellowstone.buffer_capacity);
    let mut snapshot_svc = SnapshotService::new(config.scanner.max_tokens);
    let exclude_valuation_only = !config
        .scanner
        .dexes
        .iter()
        .any(|d| d == "pumpswap" || d == "meteora_pools");
    snapshot_svc.set_exclude_valuation_only_vaults(exclude_valuation_only);
    snapshot_svc.set_require_min_degree_two(true);
    if config.scanner.max_tokens >= 64 {
        let seeded = snapshot_svc.seed_curated_spl_tokens();
        info!(
            "[TOKENS] pre-seeded {} curated SPL mints (max_tokens={}, exclude_valuation_only={})",
            seeded, config.scanner.max_tokens, exclude_valuation_only
        );
    }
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
    snapshot_svc.set_decimals_min_liquidity_usd(config.scanner.min_pool_liquidity_usd);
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
    let mut risk = if config.risk.state_path.is_empty() {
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
    risk.set_max_daily_loss(config.risk.max_daily_loss_sol);
    risk.set_hard_circuit_breaker(config.risk.circuit_breaker_on_max_failures);

    // [AUDIT-FIX E] Seed the risk ledger from the wallet's REAL on-chain
    // hub balance (native lamports + wSOL ATAs) when the solana feature,
    // RPC and keypair are all live. Fallback keeps the configured budget
    // with an explicit warning — better stale than fabricated.
    #[cfg(feature = "solana")]
    let risk = {
        let mut risk = risk;
        if config.execution.dry_run {
            info!(
                "[RISK] dry_run=true — skipping boot on-chain balance RPC; keeping simulated {:.4} SOL",
                risk.balance()
            );
        } else {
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
                                    hot_loop::redact_rpc_str(&e.to_string()), risk.balance()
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
        }
        risk
    };

    // Separate HTTP timeout budgets: JSON-RPC batch fetches (`getMultipleAccounts`
    // up to 100 accounts) and Jito `tip_floor` need >= 1500ms, while BlockRazor
    // relay calls stay bounded by `execution.timeout_ms` clamped to [500ms, 2000ms].
    let rpc_http_timeout_ms = config
        .execution
        .timeout_ms
        .max(config.yellowstone.http_timeout_ms)
        .max(1_500);
    let http_client = arb_network::build_router_client(rpc_http_timeout_ms);
    let br_http_client =
        arb_network::build_router_client(config.execution.timeout_ms.clamp(500, 2_000));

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
            warn!(
                "[TIP] Failed to fetch tip floor: {}. Using defaults.",
                hot_loop::redact_rpc_str(&e.to_string())
            );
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
            match arb_network::BlockrazorClient::new(&br_http_client, &config.blockrazor) {
                Ok(c) => {
                    info!(
                        "[BLOCKRAZOR] enabled: endpoint={} mode={} safe_window={} revert_protection={}",
                        arb_config::redact_url(&config.blockrazor.endpoint),
                        config.blockrazor.mode,
                        config.blockrazor.safe_window,
                        config.blockrazor.mode == "sandwichMitigation"
                            && config.blockrazor.revert_protection
                    );
                    Some(c)
                }
                Err(e) => {
                    error!(
                        "[BLOCKRAZOR] invalid config, submission disabled: {}",
                        hot_loop::redact_rpc_str(&e.to_string())
                    );
                    None
                }
            }
        } else {
            None
        };
    let initial_br_tips: Vec<String> = match &blockrazor {
        Some(c) => match c.get_tip_accounts().await {
            Ok(accts) => {
                info!("[BLOCKRAZOR] {} tip accounts loaded", accts.len());
                accts
            }
            Err(e) => {
                warn!(
                    "[BLOCKRAZOR] getTipAccounts failed ({}), using Jito tip list until next refresh",
                    hot_loop::redact_rpc_str(&e.to_string())
                );
                Vec::new()
            }
        },
        None => Vec::new(),
    };
    let blockrazor_tip_accounts: std::sync::Arc<std::sync::RwLock<Vec<String>>> =
        std::sync::Arc::new(std::sync::RwLock::new(initial_br_tips));
    if let Some(br) = &blockrazor {
        let effective = config.execution.effective_bundle_rate_limit_ms(true);
        if effective != config.execution.bundle_rate_limit_ms {
            warn!(
                "[BLOCKRAZOR] bundle_rate_limit_ms={}ms exceeds the 3 TPS plan — clamped to {}ms",
                config.execution.bundle_rate_limit_ms, effective
            );
        }
        // BlockRazor recommends a ~30 s /health ping to keep the
        // connection warm for low-frequency clients; also retries
        // `getTipAccounts` if the initial boot fetch failed transiently.
        let br = br.clone();
        let br_tips_bg = std::sync::Arc::clone(&blockrazor_tip_accounts);
        tokio::spawn(async move {
            let mut iv = tokio::time::interval(std::time::Duration::from_secs(30));
            iv.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                iv.tick().await;
                match br.health().await {
                    Ok(d) => info!("[BLOCKRAZOR] health ok ({}ms)", d.as_millis()),
                    Err(e) => warn!(
                        "[BLOCKRAZOR] health ping failed: {}",
                        hot_loop::redact_rpc_str(&e.to_string())
                    ),
                }
                let need_tips = br_tips_bg.read().map(|g| g.is_empty()).unwrap_or(false);
                if need_tips {
                    if let Ok(accts) = br.get_tip_accounts().await {
                        if !accts.is_empty() {
                            info!(
                                "[BLOCKRAZOR] recovered {} tip accounts on background retry",
                                accts.len()
                            );
                            if let Ok(mut w) = br_tips_bg.write() {
                                *w = accts;
                            }
                        }
                    }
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
    ys_config.allowed_dexes = config.scanner.dexes.clone();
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
    const SYSVAR_CLOCK_B58: &str = "SysvarC1ock11111111111111111111111111111111";
    let exact_store = config.execution.exact_quotes.then(|| {
        let mut st = arb_quote_exact::store::AccountStore::with_max_slot_lag(
            config.execution.exact_max_slot_lag,
        );
        if let Some(clock_pk) = arb_quote_exact::pda::from_b58(SYSVAR_CLOCK_B58) {
            st.track(clock_pk);
        }
        std::sync::Arc::new(std::sync::RwLock::new(st))
    });
    let exact_tracked = exact_store
        .as_ref()
        .and_then(|st| st.read().ok().map(|g| g.shared_tracked_set()));
    let exact_drops = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let exact_drops_consumer = exact_drops.clone();
    let exact_tx = exact_store.as_ref().map(|store| {
        let (tx, mut rx) = tokio::sync::mpsc::channel::<(String, u64, Vec<u8>)>(32_768);
        let store = store.clone();
        tokio::spawn(async move {
            while let Some(first) = rx.recv().await {
                if let Ok(mut st) = store.write() {
                    let dropped = exact_drops_consumer
                        .swap(0, std::sync::atomic::Ordering::AcqRel);
                    if dropped > 0 {
                        tracing::warn!(
                            "[EXACT-STORE] {} Geyser exact_tx update(s) dropped under burst — resetting watermark to prevent stale array promotion",
                            dropped
                        );
                        st.reset_watermark();
                    }
                    let mut max_batch_slot = first.1;
                    st.upsert_pool_or_tracked(&first.0, first.1, &first.2, 4_096);
                    for _ in 0..511 {
                        let Ok((k, slot, data)) = rx.try_recv() else {
                            break;
                        };
                        max_batch_slot = max_batch_slot.max(slot);
                        st.upsert_pool_or_tracked(&k, slot, &data, 4_096);
                    }
                    if dropped == 0 {
                        st.advance_watermark(max_batch_slot);
                    }
                }
            }
        });
        tx
    });
    let initial_watch: std::collections::HashSet<String> =
        [SYSVAR_CLOCK_B58.to_string()].into_iter().collect();
    let vault_feed = std::sync::Arc::new(tokio::sync::Mutex::new(arb_network::VaultFeed {
        watch: std::sync::Arc::new(std::sync::RwLock::new(initial_watch)),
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
        exact_tracked,
        exact_drops,
    }));
    // [AUDIT-4 P0.2] `pool_accounts` allowlist mode drops the DEX owner
    // filter: only the listed pools + their auxiliary PDAs are subscribed
    // statically; everything else must join via the dynamic watch set.
    // Declaring that scope to the store prevents `advance_watermark` from
    // marking unsubscribed AmmConfig / tick / bin arrays as fresh.
    if !config.yellowstone.pool_accounts.is_empty() {
        if let Some(store) = exact_store.as_ref() {
            let static_keys: std::collections::HashSet<String> = config
                .yellowstone
                .pool_accounts
                .iter()
                .flat_map(|p| {
                    std::iter::once(p.clone())
                        .chain(arb_network::grpc_stream::derive_auxiliary_pool_pdas(p))
                })
                .collect();
            let dynamic = vault_feed.lock().await.watch.clone();
            if let Ok(mut st) = store.write() {
                st.set_stream_scope(Some(arb_quote_exact::store::StreamScope {
                    static_keys,
                    dynamic,
                }));
            }
        }
    }
    let exact_store_for_watchdog = exact_store.clone();
    tokio::spawn(async move {
        let mut backoff_ms: u64 = 500;
        const BACKOFF_MAX_MS: u64 = 30_000;
        loop {
            let tx_clone = ys_tx_for_watchdog.clone();
            let cfg_clone = ys_config.clone();
            let feed_clone = vault_feed.clone();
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
                        hot_loop::redact_rpc_str(&e.to_string()),
                        backoff_ms
                    );
                }
            }
            // Stream disconnected: reset watermark so accounts require fresh
            // stream verification after reconnect rather than trusting across a gap.
            if let Some(ref st_arc) = exact_store_for_watchdog {
                if let Ok(mut st) = st_arc.write() {
                    st.reset_watermark();
                }
            }
            tokio::time::sleep(std::time::Duration::from_millis(backoff_ms)).await;
            backoff_ms = (backoff_ms * 2).min(BACKOFF_MAX_MS);
        }
    });

    preload_amm_configs_if_present(&mut snapshot_svc, exact_store.as_ref());

    info!("[MAIN] Pipeline ready. Entering main loop...");

    // ── 5. Hot loop (#22: extracted to src/hot_loop.rs) ──
    let mut ctx = hot_loop::HotLoopCtx {
        config,
        kp_path: kp_path_opt.unwrap_or_default(),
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

#[cfg_attr(not(any(feature = "solana", test)), allow(dead_code))]
pub(crate) fn alt_state_sidecar_path(risk_state_path: &str) -> std::path::PathBuf {
    if risk_state_path.is_empty() {
        std::path::PathBuf::from("alt_table_pubkey.txt")
    } else {
        std::path::Path::new(risk_state_path).with_extension("alt")
    }
}

#[derive(serde::Deserialize)]
struct AmmConfigSeedEntry {
    owner: String,
    data_b64: String,
}

fn preload_amm_configs_if_present(
    snapshot_svc: &mut SnapshotService,
    exact_store: Option<&std::sync::Arc<std::sync::RwLock<arb_quote_exact::store::AccountStore>>>,
) {
    use base64::Engine;
    let candidates = ["subsrtreams/tape_kit/amm_configs.json", "amm_configs.json"];
    for rel in candidates {
        let path = std::path::Path::new(rel);
        let Ok(raw_json) = std::fs::read_to_string(path) else {
            continue;
        };
        let Ok(map) =
            serde_json::from_str::<std::collections::HashMap<String, AmmConfigSeedEntry>>(&raw_json)
        else {
            warn!("[BOOT] Failed to parse AmmConfigs seed {}", path.display());
            return;
        };
        let mut loaded = 0usize;
        for (addr, entry) in map {
            let Ok(raw) = base64::engine::general_purpose::STANDARD.decode(&entry.data_b64) else {
                continue;
            };
            if let Some(ppm) = arb_dex_parsers::parse_amm_config_fee_ppm(&entry.owner, &raw) {
                snapshot_svc.apply_amm_config_fee(&addr, ppm);
            }
            if let Some(store) = exact_store {
                if let Some(pk) = arb_quote_exact::pda::from_b58(&addr) {
                    if let Ok(mut st) = store.write() {
                        st.track(pk);
                        st.upsert(pk, 0, &raw);
                    }
                }
            }
            loaded += 1;
        }
        info!(
            "[BOOT] Preloaded {} static AmmConfigs from {} (0 RPC credits)",
            loaded,
            path.display()
        );
        return;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_boot_keypair_path_allows_ephemeral_only_in_dry_run() {
        let mut cfg: AppConfig =
            toml::from_str(include_str!("../config_shadow_frankfurt.toml")).unwrap();
        cfg.wallet.keypair_path = "/nonexistent/audit_missing_shadow_kp.json".into();
        cfg.execution.dry_run = true;
        assert!(
            resolve_boot_keypair_path(&cfg)
                .expect("dry_run=true must tolerate missing keypair file")
                .is_none()
        );

        cfg.execution.dry_run = false;
        assert!(
            resolve_boot_keypair_path(&cfg).is_err(),
            "dry_run=false must fail closed on missing keypair file"
        );

        // Also prove SOLANA_KEYPAIR env override validates disk existence:
        std::env::set_var("SOLANA_KEYPAIR", "/nonexistent/audit_env_override_kp.json");
        cfg.execution.dry_run = true;
        let dry_res = resolve_boot_keypair_path(&cfg);
        cfg.execution.dry_run = false;
        let live_res = resolve_boot_keypair_path(&cfg);
        std::env::remove_var("SOLANA_KEYPAIR");
        assert!(
            dry_res.expect("dry_run=true must tolerate missing SOLANA_KEYPAIR").is_none()
        );
        assert!(
            live_res.is_err(),
            "dry_run=false must fail closed when SOLANA_KEYPAIR points to missing file"
        );
    }

    #[test]
    fn alt_state_sidecar_path_derives_expected_paths() {
        assert_eq!(
            alt_state_sidecar_path(""),
            std::path::PathBuf::from("alt_table_pubkey.txt")
        );
        assert_eq!(
            alt_state_sidecar_path("risk_state_micro_canary.json"),
            std::path::PathBuf::from("risk_state_micro_canary.alt")
        );
    }
}
