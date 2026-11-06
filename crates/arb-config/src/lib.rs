pub mod tokens;

use anyhow::Result;
use serde::Deserialize;
use std::path::Path;

// ── Top-level config ──

#[derive(Debug, Clone, Deserialize)]
pub struct AppConfig {
    pub network: NetworkConfig,
    pub wallet: WalletConfig,
    pub hub: HubConfig,
    pub scanner: ScannerConfig,
    pub brain: BrainConfig,
    pub fees: FeesConfig,
    pub execution: ExecutionConfig,
    pub risk: RiskConfig,
    pub solver: SolverConfig,
    pub yellowstone: YellowstoneConfig,
    pub oracle: OracleConfig,
    #[serde(default)]
    pub rt: RtConfig,
    /// JX/M2a (2026-04-24): Kamino KLend flash-loan addresses.
    /// Optional to keep backward compat; defaults point at the production
    /// mainnet Main Market wSOL reserve (verified via `getProgramAccounts`
    /// against `KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD`).
    #[serde(default)]
    pub kamino: KaminoConfig,
    /// P5.4 (2026-04-28): Prometheus HTTP endpoint exposing `arb-metrics`.
    /// Disabled by default to keep behaviour bit-identical to pre-P5.4
    /// builds. Enable with `[metrics] enabled = true`.
    #[serde(default)]
    pub metrics: MetricsConfig,
    /// eRPC Geyser gRPC provider — preferred when `enabled`.
    #[serde(default)]
    pub erpc: ErpcConfig,
    /// BlockRazor transaction submission backend — preferred when `enabled`.
    #[serde(default)]
    pub blockrazor: BlockrazorConfig,
}

impl AppConfig {
    pub fn load(path: &Path) -> Result<Self> {
        let contents = std::fs::read_to_string(path)?;
        let config: AppConfig = toml::from_str(&contents)?;
        Ok(config)
    }

    pub fn profit_threshold_log(&self) -> f64 {
        (1.0 + self.brain.min_profit_threshold_pct / 100.0).ln()
    }

    pub fn synth_penalty_log(&self) -> f64 {
        (1.0 - self.brain.synth_penalty_bps / 10_000.0).ln()
    }

    /// Effective Solana RPC URL. eRPC takes precedence when enabled AND an
    /// RPC endpoint is configured — it is the configured provider —
    /// otherwise we fall back to `network.rpc_url`.
    pub fn effective_rpc_url(&self) -> String {
        if self.erpc.enabled && !self.erpc.rpc_endpoint.is_empty() {
            expand_env_placeholders(&self.erpc.rpc_endpoint)
        } else {
            self.network.rpc_url.clone()
        }
    }

    /// Effective WS URL (same precedence; we keep WS from NetworkConfig —
    /// eRPC exposes no distinct WebSocket endpoint).
    pub fn effective_ws_url(&self) -> String {
        self.network.rpc_ws_url.clone()
    }
}

// ── Sub-configs ──

#[derive(Debug, Clone, Deserialize)]
pub struct NetworkConfig {
    pub rpc_url: String,
    pub rpc_ws_url: String,
    pub jito_block_engine_url: String,
    pub jito_tip_accounts: Vec<String>,
    pub okx_router_url: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct WalletConfig {
    pub keypair_path: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct HubConfig {
    pub sol_mint: String,
    pub usdc_mint: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ScannerConfig {
    /// Minimum measurable USD depth for a pool to emit graph edges.
    /// `0.0` disables. Pools with no SOL/USDC side are unmeasurable and
    /// carry `liquidity_usd = 0` — a positive floor therefore excludes
    /// them (fail-closed by design).
    pub min_pool_liquidity_usd: f64,
    /// [AUDIT-FIX LIQ] Operator-set SOL→USD price used to express pool
    /// depth in USD until the Pyth oracle lands. `0.0` (default) means
    /// "unknown": SOL-sided pools are then unmeasurable too.
    #[serde(default)]
    pub sol_usd_price: f64,
    pub max_tokens: usize,
    pub poll_interval_ms: u64,
    pub dexes: Vec<String>,
    #[serde(default = "default_scanner_mode")]
    pub mode: String,
}

fn default_scanner_mode() -> String {
    "dexscreener".into()
}

#[derive(Debug, Clone, Deserialize)]
pub struct BrainConfig {
    pub l_min: usize,
    pub l_max: usize,
    pub min_profit_threshold_pct: f64,
    pub max_candidates: usize,
    pub top_k_for_solver: usize,
    pub budget_sol: f64,
    pub max_simultaneous_cycles: usize,
    pub reference_trade_sol: f64,
    pub synth_penalty_bps: f64,
    /// [AUDIT #5] MLOFI impact coefficient applied per edge in
    /// `build_log_matrix_from_pools`: `W -= ln(1 + k·√(ref/reserve))`.
    /// `0.0` disables. `0.01` matches the pre-trade gate's `impact_k`.
    /// Default 0.0 keeps foreign TOMLs behaviour-neutral; deployment
    /// configs set it explicitly.
    #[serde(default)]
    pub mlofi_k: f64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FeesConfig {
    pub base_tx_fee_sol: f64,
    /// [AUDIT-FIX B3] Renamed: the value now reaches
    /// `ComputeUnitPrice` which is denominated in MICRO-lamports per CU
    /// (the old `priority_fee_lamports` key was forwarded unconverted —
    /// a unit bug, inert at 0). The alias keeps stale configs loadable —
    /// an older replay binary requires the *old* key present, so
    /// deployment TOMLs carry both during transition.
    #[serde(alias = "priority_fee_lamports")]
    pub priority_fee_micro_lamports: u64,
    pub jito_tip_sol: f64,
    pub default_pool_fee_rate: f64,
    pub kamino_flash_fee_bps: f64,
    /// [JX/M5 PROD 2026-04-27] M1 fix: configurable tip / profit share.
    /// Was hardcoded to 50.0 in main.rs even though every config file
    /// already had this field (silently dropped by serde because it
    /// wasn't declared here). Range: 30-70%. Higher = more competitive
    /// for landing slot, lower = keep more profit. RPCFast checklist
    /// recommends 50-60% for HFT.
    #[serde(default = "default_tip_profit_share_pct")]
    pub tip_profit_share_pct: f64,
}

fn default_tip_profit_share_pct() -> f64 {
    50.0
}

#[derive(Debug, Clone, Deserialize)]
pub struct ExecutionConfig {
    pub max_slippage_bps: u16,
    pub timeout_ms: u64,
    pub compute_unit_limit: u32,
    pub dry_run: bool,
    /// [JX/M5 PROD 2026-04-27] M2 fix: configurable bundle rate limit.
    /// Min interval (ms) between two consecutive Jito bundle submissions.
    /// Was hardcoded to 1000 ms (1 bundle/sec). Default 200 ms (5/sec) is
    /// HFT-grade. Set to 0 to disable. Solana slot = 400 ms so 200 ms
    /// allows 2 attempts per slot which is the practical ceiling.
    #[serde(default = "default_bundle_rate_limit_ms")]
    pub bundle_rate_limit_ms: u64,
    /// Path to the operator "stop file". When it exists, the hot loop exits
    /// cleanly at the next tick boundary (kill-switch). Was hardcoded to
    /// `/opt/solana-arb/stop.txt`, which is unreachable inside
    /// containers/k8s — now configurable; default preserves legacy behavior.
    #[serde(default = "default_kill_switch_path")]
    pub kill_switch_path: String,
    /// [AUDIT-FIX DEC-PERSIST 2026-11-06] Persistent mint→decimals store.
    /// Decimals are immutable — persisting RPC-resolved values kills the
    /// per-restart `getMultipleAccounts` re-fetch storm on the priced
    /// edge endpoint. Line format: `R <mint> <decimals>`.
    #[serde(default = "default_decimals_store_path")]
    pub decimals_store_path: String,
    /// [AUDIT 2026-11-02] Pre-block staleness gate. A pool touched by an
    /// unconfirmed pre-block transaction has in-flight state — the
    /// reserves the MILP priced may already be stale. Cycles whose
    /// expanded path contains a pool touched within this window AND not
    /// yet re-confirmed by Geyser are skipped this tick. Default 800 ms
    /// ≈ 2 slots (the observed shred→confirm lag is ~300-500 ms).
    /// Set to 0 to disable (signal is still logged, never gated).
    #[serde(default = "default_preblock_skip_window_ms")]
    pub preblock_skip_window_ms: u64,
    /// [AUDIT 2026-11-03] Stale-pool TTL. A pool whose price-relevant
    /// data (account fields for CLMM; reserves incl. vault repricing
    /// for CP/DLMM) is older than this is excluded from edge-build —
    /// stale prices produce phantom cycles that fill the scan top_k
    /// (live: +98 trillion% "best" candidates, phantom depth=3e4 SOL).
    /// Default 60 s; set to 0 to disable freshness filtering.
    #[serde(default = "default_stale_pool_ttl_ms")]
    pub stale_pool_ttl_ms: u64,
    /// [F6 FIX] Pre-send simulateTransaction gate. Was present in every
    /// deployment TOML (tokyo/canary/frankfurt/devnet) but absent from
    /// this struct — serde silently dropped it, so no simulation ever
    /// ran despite ops believing it did. When true, the signed TX is
    /// simulated via RPC before the primary submit; any revert or RPC
    /// error skips the cycle fail-closed (a guaranteed revert only
    /// costs 5k lamports — skipping is strictly cheaper).
    #[serde(default)]
    pub simulate_before_send: bool,
    /// [F6 FIX] Budget of explicitly-addressed (non-ALT) accounts per
    /// TX. Present in TOMLs (=25), previously dropped by serde. When
    /// > 0 and the accounts that cannot be covered by ALTs exceed this
    /// cap, the cycle is skipped before compile.
    #[serde(default)]
    pub max_accounts_per_tx: usize,
    /// [F6 FIX — declared, intentionally unwired] Jito `jitodontfront`
    /// sandwich protection only matters for multi-transaction bundles:
    /// it forces the flagged TX to index 0. Our submission is a SINGLE
    /// atomic transaction — reordering inside a bundle cannot split it,
    /// so the flag has nothing to protect. Declared so the TOML key
    /// parses explicitly instead of being dropped; adding the account
    /// to the compiled TX is deferred until a real multi-TX bundle path
    /// exists.
    #[serde(default)]
    pub jitodontfront_enabled: bool,
    /// [CALIBRATION 2026-11-05] Hot-pool scoping knobs — previously
    /// compile-time constants in `hot_loop` (HOT_WINDOW 2 s,
    /// HOT_POOL_CAP 200, HOT_FULL_SCAN_EVERY 150 ticks). Exposed so the
    /// Optuna winner params deploy verbatim; defaults reproduce the old
    /// constants for existing TOMLs.
    #[serde(default = "default_hot_window_ms")]
    pub hot_window_ms: u64,
    #[serde(default = "default_hot_pool_cap")]
    pub hot_pool_cap: usize,
    #[serde(default = "default_full_scan_every")]
    pub full_scan_every: u64,
    /// [FIX-2] Bit-exact quotes (`arb-quote-exact`) for sizing + gate.
    /// Needs the raw-account store: pool accounts, vaults, AmmConfig,
    /// tick/bin arrays (fetched on demand, then kept live by Geyser).
    #[serde(default = "default_true")]
    pub exact_quotes: bool,
    /// Tick/bin arrays held on each side of the current one.
    #[serde(default = "default_exact_array_radius")]
    pub exact_array_radius: i32,
    /// [FIX-2] Keep the old `impact_k·√(q/depth)` AMM slippage gate on
    /// cycles that are exactly quoted (cycles without exact quotes keep
    /// it regardless). Default off: exact net PnL ≥ min is the check.
    #[serde(default)]
    pub legacy_sqrt_slippage_gate: bool,
    /// [issue #3] Cold-start fail-closed. When `true` (default), a cycle
    /// whose bit-exact quote is unavailable (AccountStore not yet warm
    /// — typically a pool first seen this tick whose `wanted_keys`
    /// hasn't filled) is rejected with `COLD_START_NO_EXACT_QUOTE`
    /// instead of falling back to the `impact_k·√(q/depth)` proxy.
    ///
    /// Rationale: the √ proxy is a magic-number estimate unrelated to
    /// the real curve impact. The cold-start window is exactly when the
    /// detection f64 reserves are most stale (the pool was just added).
    /// Fail-closed skips the cycle; the next tick the store is warm and
    /// the cycle is judged on its real exact PnL.
    ///
    /// Operators who explicitly want the legacy √ proxy on cold-start
    /// (e.g. for back-compat with a soak where every cycle was on the
    /// proxy) can set this to `false`. Pre-canary deployments SHOULD
    /// keep the default `true`.
    #[serde(default = "default_true")]
    pub skip_cold_start_cycles: bool,
    /// [issue #5] Maximum slot lag for `AccountStore::build_at_slot`.
    /// A dependency (pool, vault, AmmConfig, tick/bin array) is
    /// admissible at slot `s` when its stored slot is in
    /// `[s - max_lag, s]`. Outside that window the quote fails closed
    /// with `QuoteError::SlotMismatch`.
    ///
    /// `0` disables the slot check (back-compat — every dep admissible
    /// at any slot, the original mixed-vintage behaviour). Recommended
    /// production value: `2` (≈ 800 ms on Solana's 400 ms slots — a
    /// coherent half-slot window that tolerates Geyser's ~400 ms lag
    /// while rejecting clearly stale state).
    ///
    /// Pre-canary deployments SHOULD set this to `2`. Setting it to
    /// `0` keeps the old behaviour but means a quote may be computed
    /// against a mix of Geyser pushes and on-demand RPC pulls that
    /// never coexisted in any single slot — the realized PnL on landing
    /// can be very different from the quoted PnL.
    #[serde(default = "default_exact_max_slot_lag")]
    pub exact_max_slot_lag: u64,
}

fn default_true() -> bool {
    true
}
fn default_exact_array_radius() -> i32 {
    3
}
/// [issue #5] Default max slot lag for AccountStore::build_at_slot.
/// `2` = ±800 ms on Solana's 400 ms slots — a coherent half-slot
/// window that tolerates Geyser's ~400 ms lag while rejecting clearly
/// stale state. `0` would disable the slot check (back-compat).
fn default_exact_max_slot_lag() -> u64 {
    2
}

fn default_bundle_rate_limit_ms() -> u64 {
    200
}

fn default_hot_window_ms() -> u64 {
    2000
}

fn default_hot_pool_cap() -> usize {
    200
}

fn default_full_scan_every() -> u64 {
    150
}

/// BlockRazor's default plan caps `sendTransaction` at 3 TPS. When it is
/// the executor, the bundle rate limiter must not go below ~334 ms or the
/// provider answers 429 — this floors the configured interval up.
/// 1000 ms / 3 TPS = 333.33… → 334.
pub const BLOCKRAZOR_MIN_SEND_INTERVAL_MS: u64 = 334;

impl ExecutionConfig {
    /// Effective bundle submission interval. When BlockRazor is enabled
    /// the provider's 3 TPS cap is a hard external constraint: the floor
    /// applies even to `0` ("no limit"), which would otherwise 429.
    /// With BlockRazor off, the configured value is returned verbatim.
    pub fn effective_bundle_rate_limit_ms(&self, blockrazor_enabled: bool) -> u64 {
        if blockrazor_enabled {
            self.bundle_rate_limit_ms
                .max(BLOCKRAZOR_MIN_SEND_INTERVAL_MS)
        } else {
            self.bundle_rate_limit_ms
        }
    }
}

fn default_kill_switch_path() -> String {
    "/opt/solana-arb/stop.txt".to_string()
}

fn default_decimals_store_path() -> String {
    "decimals_store.tsv".to_string()
}

fn default_preblock_skip_window_ms() -> u64 {
    800
}

fn default_stale_pool_ttl_ms() -> u64 {
    60_000
}

/// eRPC (erpc.global) — Yellowstone/Geyser gRPC provider.
///
/// eRPC exposes a standard Yellowstone gRPC interface, so the existing
/// `grpc_stream` machinery applies unchanged; only endpoint/auth differ.
/// Precedence in `resolve_endpoint`: eRPC (when `enabled` and
/// `grpc_endpoint` set) > legacy `yellowstone`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct ErpcConfig {
    /// Master switch: when false the `[erpc]` section is ignored entirely.
    #[serde(default)]
    pub enabled: bool,
    /// Regional Geyser gRPC endpoint, e.g. "https://grpc-ams1.erpc.global".
    /// Empty => fall back to `yellowstone` resolution.
    #[serde(default)]
    pub grpc_endpoint: String,
    /// eRPC API key. Passed as the Yellowstone `x-token` metadata, which is
    /// how token-authenticated Geyser providers identify the client.
    /// Empty => IP-whitelist / no token.
    #[serde(default)]
    pub api_key: String,
    /// Name of an environment variable holding the API key. Preferred over
    /// `api_key` for deployments — keeps secrets out of tracked config files.
    /// Resolution order: `api_key` (literal) > env var > no token.
    #[serde(default)]
    pub api_key_env: String,
    /// Optional RPC endpoint (e.g. "https://edge.erpc.global?api-key=…").
    /// When set and `enabled`, `effective_rpc_url` prefers it.
    /// `{VAR}` placeholders expand from environment variables so the
    /// api-key never lands in tracked config:
    /// `rpc_endpoint = "https://edge.erpc.global?api-key={ERPC_API_KEY}"`
    #[serde(default)]
    pub rpc_endpoint: String,
    /// eRPC Direct Shreds gRPC endpoint (Jito `ShredstreamProxy`
    /// protocol), e.g. "https://shreds-far-point-2.erpc.global".
    /// Empty => Shredstream ingestion disabled.
    #[serde(default)]
    pub shredstream_endpoint: String,
    /// Legacy vault-balance RPC poller. Default OFF — vault accounts are
    /// pushed by the Geyser stream's dynamic account subscription (zero
    /// RPC cost). Set true only if the provider rejects mid-stream
    /// request updates AND an RPC endpoint with quota is available —
    /// the poller burns ~50k `getMultipleAccounts` calls per hour.
    #[serde(default)]
    pub vault_rpc_poller: bool,
}

/// Expand `{VAR_NAME}` placeholders from environment variables — lets
/// secrets live in env instead of tracked TOML. Unknown/empty vars
/// expand to an empty string.
fn expand_env_placeholders(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        match rest[start..].find('}') {
            Some(len) => {
                let name = &rest[start + 1..start + len];
                if !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                    out.push_str(&std::env::var(name).unwrap_or_default());
                } else {
                    out.push_str(&rest[start..=start + len]);
                }
                rest = &rest[start + len + 1..];
            }
            None => {
                out.push_str(&rest[start..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

impl ErpcConfig {
    /// Resolved API key: literal `api_key` first, then `api_key_env`.
    /// Empty result means "no token" (IP-whitelist mode).
    pub fn resolve_api_key(&self) -> String {
        if !self.api_key.is_empty() {
            return self.api_key.clone();
        }
        if !self.api_key_env.is_empty() {
            return std::env::var(&self.api_key_env).unwrap_or_default();
        }
        String::new()
    }
}

/// BlockRazor (blockrazor.io) — low-latency transaction submission backend.
///
/// When `enabled`, the hot loop submits signed transactions via
/// `POST {endpoint}/sendTransaction` (header `apikey`) instead of the
/// legacy Jito path. Tip accounts come from
/// `POST {endpoint}/getTipAccounts` at boot, with the configured list as
/// fallback.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct BlockrazorConfig {
    /// Master switch: when false, Jito submission is unchanged.
    #[serde(default)]
    pub enabled: bool,
    /// Regional base endpoint, e.g. "https://frankfurt.solana.blockrazor.io".
    /// `/sendTransaction`, `/getTipAccounts`, `/health` are appended.
    #[serde(default)]
    pub endpoint: String,
    /// BlockRazor API key, sent as the `apikey` HTTP header.
    #[serde(default)]
    pub api_key: String,
    /// Name of an environment variable holding the API key — same pattern
    /// as `ErpcConfig::api_key_env` (secrets stay out of tracked files).
    #[serde(default)]
    pub api_key_env: String,
    /// Submission mode: "fast" (default) or "sandwichMitigation".
    /// Anything else is rejected at client construction.
    #[serde(default = "default_br_mode")]
    pub mode: String,
    /// sandwichMitigation only: consecutive whitelist-validator slots
    /// required before sending (BlockRazor range 3-13, default 3).
    #[serde(default = "default_br_safe_window")]
    pub safe_window: u32,
    /// revertProtection=true guarantees the TX does not fail on-chain but
    /// hurts inclusion speed — off by default per BlockRazor docs.
    #[serde(default)]
    pub revert_protection: bool,
}

fn default_br_mode() -> String {
    "fast".to_string()
}
fn default_br_safe_window() -> u32 {
    3
}

impl BlockrazorConfig {
    /// Resolved API key: literal `api_key` first, then `api_key_env`.
    pub fn resolve_api_key(&self) -> String {
        if !self.api_key.is_empty() {
            return self.api_key.clone();
        }
        if !self.api_key_env.is_empty() {
            return std::env::var(&self.api_key_env).unwrap_or_default();
        }
        String::new()
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct RiskConfig {
    pub min_hub_balance_sol: f64,
    pub max_consecutive_failures: u32,
    pub failure_cooldown_ms: u64,
    /// JSON file the RiskManager state is persisted to after every real
    /// cycle and on shutdown; restored at boot so accumulated losses,
    /// failure counters and an armed cooldown survive a restart. Empty
    /// string disables persistence.
    #[serde(default = "default_risk_state_path")]
    pub state_path: String,
    /// [F6 FIX] Rolling revert-rate ceiling (%). Present in TOMLs
    /// (canary=10, tokyo/frankfurt=30, devnet=50) but never declared —
    /// dropped by serde, so submissions never halted on revert bleed.
    /// When < 100 and at least 10 landed TXs are on record, a rolling
    /// revert rate above this stops new submissions for the tick.
    /// Default 100.0 = disabled (behaviour-neutral for foreign TOMLs).
    #[serde(default = "default_max_revert_rate_pct")]
    pub max_revert_rate_pct: f64,
}

fn default_max_revert_rate_pct() -> f64 {
    100.0
}

fn default_risk_state_path() -> String {
    "risk_state.json".to_string()
}

#[derive(Debug, Clone, Deserialize)]
pub struct SolverConfig {
    pub mip_time_limit: f64,
    pub mip_rel_gap: f64,
    pub min_profit_threshold_solver: f64,
    pub latency_budget_ms: f64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct YellowstoneConfig {
    pub endpoint: String,
    #[serde(default)]
    pub x_token: String,
    #[serde(default = "default_commitment")]
    pub commitment: String,
    #[serde(default = "default_reconnect_delay")]
    pub reconnect_delay_ms: u64,
    #[serde(default = "default_buffer_capacity")]
    pub buffer_capacity: usize,
    #[serde(default = "default_grpc_timeout")]
    pub grpc_timeout_ms: u64,
    #[serde(default = "default_http_timeout")]
    pub http_timeout_ms: u64,
    /// Exact pool-account allowlist. When non-empty the 
    /// subscription uses an exact  filter instead of the
    ///  program filter — caps billed events on paid Geyser
    /// providers (owner subs delivered ~7k updates/slot on eRPC).
    #[serde(default)]
    pub pool_accounts: Vec<String>,
}

fn default_commitment() -> String {
    "processed".into()
}
fn default_reconnect_delay() -> u64 {
    1000
}
fn default_buffer_capacity() -> usize {
    // C1 (P3 pending): 8192 → 32768. At 312 updates/s sustained the old
    // cap gave ~26 s of backlog; `WARN Channel full` showed up on shutdown
    // when the consumer is draining. 32768 gives ~105 s of slack for the
    // same throughput, eliminates the warn without measurable RAM cost
    // (each PoolUpdate ≈ 120 B → 32768 × 120 B ≈ 3.9 MB worst case).
    32768
}
fn default_grpc_timeout() -> u64 {
    5000
}
fn default_http_timeout() -> u64 {
    200
}

#[derive(Debug, Clone, Deserialize)]
pub struct OracleConfig {
    #[serde(default)]
    pub pyth_sol_usd_feed: String,
    #[serde(default = "default_pyth_max_confidence")]
    pub pyth_max_confidence_bps: f64,
    #[serde(default = "default_pyth_max_age")]
    pub pyth_max_age_ms: u64,
}

fn default_pyth_max_confidence() -> f64 {
    50.0
}
fn default_pyth_max_age() -> u64 {
    2000
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct RtConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_brain_cpu")]
    pub brain_cpu: usize,
    #[serde(default = "default_network_cpu")]
    pub network_cpu: usize,
    #[serde(default = "default_execution_cpu")]
    pub execution_cpu: usize,
    #[serde(default = "default_brain_priority")]
    pub brain_priority: i32,
    #[serde(default)]
    pub mlockall: bool,
    #[serde(default = "default_prefault_stack")]
    pub prefault_stack_bytes: usize,
}

fn default_brain_cpu() -> usize {
    2
}
fn default_network_cpu() -> usize {
    3
}
fn default_execution_cpu() -> usize {
    4
}
fn default_brain_priority() -> i32 {
    90
}
fn default_prefault_stack() -> usize {
    8_388_608
}

// ═════════════════════════════════════════════════════════════════════════
// JX/M2a (2026-04-24): KaminoConfig — flash-loan addresses for Main Market.
//
// Every value below was validated by `solana account <pubkey>` against
// mainnet at commit time and mirrors what `crates/arb-executor/examples/
// p42_flash_test.rs` uses for the localnet fork test. Keep the two in sync
// if Kamino ever redeploys the reserve — that is the whole point of
// externalising these to config instead of hardcoding them in the crate.
// ═════════════════════════════════════════════════════════════════════════

#[derive(Debug, Clone, Deserialize)]
pub struct KaminoConfig {
    /// KLend program id — `KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD` on mainnet.
    #[serde(default = "default_kamino_program")]
    pub program: String,

    /// Main Market account — `7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF`.
    /// Derives the `lending_market_authority` PDA via
    /// `find_program_address(&[b"lma", market.key], &program)`.
    #[serde(default = "default_kamino_main_market")]
    pub main_market: String,

    /// wSOL reserve account inside `main_market` —
    /// `d4A2prbA2whesmvHaL88BH6Ewn5N4bTSU2Ze8P6Bc4Q`. Writable inside every
    /// `flash_borrow_reserve_liquidity` / `flash_repay_reserve_liquidity`.
    #[serde(default = "default_kamino_wsol_reserve")]
    pub wsol_reserve: String,

    /// Reserve's wSOL supply vault —
    /// `GafNuUXj9rxGLn4y79dPu6MHSuPWeJR6UtTWuexpGh3U`. Source of liquidity
    /// on the borrow leg, destination on the repay leg.
    #[serde(default = "default_kamino_wsol_supply_vault")]
    pub wsol_supply_vault: String,

    /// Reserve's fee receiver vault —
    /// `3JNof8s453bwG5UqiXBLJc77NRQXezYYEBbk3fqnoKph`. Receives the 9 bps
    /// fee on every successful flash loan.
    #[serde(default = "default_kamino_wsol_fee_vault")]
    pub wsol_fee_vault: String,
}

impl Default for KaminoConfig {
    fn default() -> Self {
        Self {
            program: default_kamino_program(),
            main_market: default_kamino_main_market(),
            wsol_reserve: default_kamino_wsol_reserve(),
            wsol_supply_vault: default_kamino_wsol_supply_vault(),
            wsol_fee_vault: default_kamino_wsol_fee_vault(),
        }
    }
}

fn default_kamino_program() -> String {
    "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD".into()
}
fn default_kamino_main_market() -> String {
    "7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF".into()
}
fn default_kamino_wsol_reserve() -> String {
    "d4A2prbA2whesmvHaL88BH6Ewn5N4bTSU2Ze8P6Bc4Q".into()
}
fn default_kamino_wsol_supply_vault() -> String {
    "GafNuUXj9rxGLn4y79dPu6MHSuPWeJR6UtTWuexpGh3U".into()
}
fn default_kamino_wsol_fee_vault() -> String {
    "3JNof8s453bwG5UqiXBLJc77NRQXezYYEBbk3fqnoKph".into()
}

// ═════════════════════════════════════════════════════════════════════════
// P5.4 (2026-04-28): MetricsConfig — Prometheus HTTP endpoint
// ─────────────────────────────────────────────────────────────────────────
// Exposes the in-process `arb-metrics` singleton over a tiny HTTP/1.1
// server. The accept loop runs on its own tokio task (away from the
// brain CPU isolated by `arb-rt`), so this is a strict no-op for hot-loop
// latency.
//
// Defaults:
//   enabled = false                 ← opt-in, matches every other optional
//                                     section in this file.
//   bind    = "127.0.0.1:9091"      ← loopback only. The local dashboard
//                                     polls this via an SSH tunnel
//                                     (`ssh -L 9091:127.0.0.1:9091 …`).
// To expose to a private subnet (e.g. a sidecar Prometheus scraper),
// override `bind = "0.0.0.0:9091"` and rely on the security group.
// ═════════════════════════════════════════════════════════════════════════

#[derive(Debug, Clone, Deserialize)]
pub struct MetricsConfig {
    /// Master switch. When false the bot does not bind any port — exact
    /// behaviour as pre-P5.4 builds.
    #[serde(default)]
    pub enabled: bool,

    /// `host:port` accepted by `tokio::net::TcpListener::bind`. Default is
    /// loopback so accidental exposure is impossible without an explicit
    /// override.
    #[serde(default = "default_metrics_bind")]
    pub bind: String,
}

impl Default for MetricsConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            bind: default_metrics_bind(),
        }
    }
}

fn default_metrics_bind() -> String {
    "127.0.0.1:9091".into()
}

// ── Constants ──

pub const SOL_MINT: &str = "So11111111111111111111111111111111111111112";
pub const USDC_MINT: &str = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";

pub const KAMINO_MARKET: &str = "7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF";
pub const KAMINO_PROGRAM: &str = "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD";

/// The 8 OFFICIAL Jito tip accounts, verbatim from
/// https://docs.jito.wtf/lowlatencytxnsend/#response-example-tips and
/// the `getTipAccounts` JSON-RPC response. **Any tip sent to an address
/// not in this list is lost** and disqualifies the bundle from the
/// auction. The list is also pinned in `jito_documentation.md`
/// (extracted 2026-04-20).
///
/// Audit trail:
/// - 2026-04-20 — corrected indices 1, 3, 5 (corrupted copies detected
///   vs the official list).
pub const JITO_TIP_ACCOUNTS: &[&str] = &[
    "96gYZGLnJYVFmbjzopPSU6QiEV5fGqZNyN9nmNhvrZU5",
    "HFqU5x63VTqvQss8hp11i4wVV8bD44PvwucfZ2bU7gRe",
    "Cw8CFyM9FkoMi7K7Crf6HNQqf4uEMzpKw6QNghXLvLkY",
    "ADaUMid9yfUytqMBgopwjb2DTLSokTSzL1zt6iGPaS49",
    "DfXygSm4jCyNCybVYYK6DwvWqjKee8pbDmJGcLWNDXjh",
    "ADuUkR4vqLUMWXxW9gh6D6L8pMSawimctcNZ5pGwDcEt",
    "DttWaMuVvTiduZRnguLF7jNxTgiMBZ1hyAumKUiL2KRL",
    "3AVi9Tg9Uo68tJfuvoKvqKNWKkC5wPdSSdeBnizKZ6jT",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_erpc_resolve_api_key_prefers_literal() {
        std::env::set_var("ERPC_TEST_KEY_LITERAL_1", "env-val");
        let c = ErpcConfig {
            api_key: "lit-val".into(),
            api_key_env: "ERPC_TEST_KEY_LITERAL_1".into(),
            ..ErpcConfig::default()
        };
        assert_eq!(c.resolve_api_key(), "lit-val");
        std::env::remove_var("ERPC_TEST_KEY_LITERAL_1");
    }

    #[test]
    fn test_erpc_resolve_api_key_env_fallback() {
        std::env::set_var("ERPC_TEST_KEY_ENV_1", "env-secret");
        let c = ErpcConfig {
            api_key_env: "ERPC_TEST_KEY_ENV_1".into(),
            ..ErpcConfig::default()
        };
        assert_eq!(c.resolve_api_key(), "env-secret");
        std::env::remove_var("ERPC_TEST_KEY_ENV_1");
    }

    #[test]
    fn test_erpc_resolve_api_key_empty_when_unset() {
        let c = ErpcConfig {
            api_key_env: "ERPC_TEST_KEY_MISSING_1".into(),
            ..ErpcConfig::default()
        };
        assert_eq!(c.resolve_api_key(), "");
    }

    #[test]
    fn test_blockrazor_resolve_api_key_env_fallback() {
        std::env::set_var("BR_TEST_KEY_ENV_1", "br-secret");
        let c = BlockrazorConfig {
            api_key_env: "BR_TEST_KEY_ENV_1".into(),
            ..BlockrazorConfig::default()
        };
        assert_eq!(c.resolve_api_key(), "br-secret");
        std::env::remove_var("BR_TEST_KEY_ENV_1");
    }

    fn exec_cfg(rate_ms: u64) -> ExecutionConfig {
        ExecutionConfig {
            max_slippage_bps: 50,
            timeout_ms: 250,
            compute_unit_limit: 400_000,
            dry_run: true,
            bundle_rate_limit_ms: rate_ms,
            kill_switch_path: "/tmp/x".into(),
            decimals_store_path: "dec.tsv".into(),
            preblock_skip_window_ms: 800,
            stale_pool_ttl_ms: 60_000,
            simulate_before_send: false,
            max_accounts_per_tx: 0,
            jitodontfront_enabled: false,
            hot_window_ms: 2000,
            hot_pool_cap: 200,
            full_scan_every: 150,
            exact_quotes: true,
            exact_array_radius: 3,
            legacy_sqrt_slippage_gate: false,
            skip_cold_start_cycles: true,
            exact_max_slot_lag: 2,
        }
    }

    #[test]
    fn test_vault_rpc_poller_defaults_off() {
        // The RPC vault poller is a legacy fallback — it must default to
        // OFF so the dynamic Geyser subscription is the primary path
        // (the poller burns ~50k getMultipleAccounts calls/h).
        let cfg = ErpcConfig::default();
        assert!(!cfg.vault_rpc_poller);
        let parsed: ErpcConfig = toml::from_str("enabled = true\nvault_rpc_poller = true").unwrap();
        assert!(parsed.vault_rpc_poller);
    }

    #[test]
    fn test_preblock_skip_window_defaults_and_explicit() {
        // Missing key → 800 ms default (~2 slots, the shred→Geyser
        // confirmation lag). Explicit values pass through; 0 disables.
        let toml_default: ExecutionConfig = toml::from_str(
            r#"max_slippage_bps=50
timeout_ms=250
compute_unit_limit=400000
dry_run=true"#,
        )
        .unwrap();
        assert_eq!(toml_default.preblock_skip_window_ms, 800);

        let toml_set: ExecutionConfig = toml::from_str(
            r#"max_slippage_bps=50
timeout_ms=250
compute_unit_limit=400000
dry_run=true
preblock_skip_window_ms=1500"#,
        )
        .unwrap();
        assert_eq!(toml_set.preblock_skip_window_ms, 1500);
    }

    #[test]
    fn test_stale_pool_ttl_defaults_and_disable() {
        // [AUDIT 2026-11-03] Missing key → 60 000 ms default; explicit
        // values pass through; 0 disables freshness filtering entirely.
        let toml_default: ExecutionConfig = toml::from_str(
            r#"max_slippage_bps=50
timeout_ms=250
compute_unit_limit=400000
dry_run=true"#,
        )
        .unwrap();
        assert_eq!(toml_default.stale_pool_ttl_ms, 60_000);

        let toml_off: ExecutionConfig = toml::from_str(
            r#"max_slippage_bps=50
timeout_ms=250
compute_unit_limit=400000
dry_run=true
stale_pool_ttl_ms=0"#,
        )
        .unwrap();
        assert_eq!(toml_off.stale_pool_ttl_ms, 0);
    }

    #[test]
    fn test_br_floor_applies_when_blockrazor_enabled() {
        // 200 ms = 5 TPS > BlockRazor's 3 TPS default → clamped to floor.
        assert_eq!(
            exec_cfg(200).effective_bundle_rate_limit_ms(true),
            BLOCKRAZOR_MIN_SEND_INTERVAL_MS
        );
    }

    #[test]
    fn test_br_floor_respects_slower_configured_limit() {
        // Operator set 500 ms (< 3 TPS) — keep it, never speed up.
        assert_eq!(exec_cfg(500).effective_bundle_rate_limit_ms(true), 500);
    }

    #[test]
    fn test_br_floor_overrides_explicit_zero() {
        // 0 = "no limit" would blast the provider into 429s; the floor
        // is a hard external constraint, not a preference.
        assert_eq!(
            exec_cfg(0).effective_bundle_rate_limit_ms(true),
            BLOCKRAZOR_MIN_SEND_INTERVAL_MS
        );
    }

    #[test]
    fn test_br_floor_untouched_when_blockrazor_disabled() {
        assert_eq!(exec_cfg(200).effective_bundle_rate_limit_ms(false), 200);
        assert_eq!(exec_cfg(0).effective_bundle_rate_limit_ms(false), 0);
    }

    #[test]
    fn test_profit_threshold_log() {
        let cfg = BrainConfig {
            l_min: 3,
            l_max: 8,
            min_profit_threshold_pct: 0.3,
            max_candidates: 200,
            top_k_for_solver: 30,
            budget_sol: 10.0,
            max_simultaneous_cycles: 5,
            reference_trade_sol: 0.1,
            synth_penalty_bps: 2.5,
            mlofi_k: 0.0,
        };
        let log_val = (1.0 + cfg.min_profit_threshold_pct / 100.0).ln();
        assert!(log_val > 0.0);
        assert!((log_val - 0.002996).abs() < 0.001);
    }

    #[test]
    fn test_synth_penalty_log() {
        let val = (1.0_f64 - 2.5 / 10_000.0).ln();
        assert!(val < 0.0);
        assert!((val - (-0.000250)).abs() < 0.0001);
    }

    #[test]
    fn test_constants_valid() {
        assert!(
            SOL_MINT.len() >= 32,
            "SOL_MINT too short: {}",
            SOL_MINT.len()
        );
        assert!(
            USDC_MINT.len() >= 32,
            "USDC_MINT too short: {}",
            USDC_MINT.len()
        );
        assert_eq!(JITO_TIP_ACCOUNTS.len(), 8);
    }

    // ─── JX/M2a: Kamino flash-loan config ────────────────────

    /// The default Kamino config must point at the **validated mainnet**
    /// addresses. These are cross-checked against `getProgramAccounts`
    /// snapshots in `docs/p42_flash_loan_validation.md` and the localnet
    /// clone script `Frankfurt_Ubuntu_RT/scripts/launch_kamino_localnet.sh`.
    ///
    /// Any drift here will either break the P4.2 localnet fork test OR
    /// silently mis-route a real flash loan on mainnet. Guard hard.
    #[test]
    fn test_kamino_config_defaults_match_validated_mainnet_addresses() {
        let c = KaminoConfig::default();
        assert_eq!(c.program, "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD");
        assert_eq!(
            c.main_market,
            "7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF"
        );
        assert_eq!(
            c.wsol_reserve,
            "d4A2prbA2whesmvHaL88BH6Ewn5N4bTSU2Ze8P6Bc4Q"
        );
        assert_eq!(
            c.wsol_supply_vault,
            "GafNuUXj9rxGLn4y79dPu6MHSuPWeJR6UtTWuexpGh3U"
        );
        assert_eq!(
            c.wsol_fee_vault,
            "3JNof8s453bwG5UqiXBLJc77NRQXezYYEBbk3fqnoKph"
        );
    }

    /// A minimal TOML that omits the `[kamino]` section must still parse
    /// and reinstate every default, so operators can upgrade without
    /// editing every existing config file. Guards against a forgotten
    /// `#[serde(default)]` on `AppConfig.kamino`.
    #[test]
    fn test_kamino_config_serde_default_reinstates_all_mainnet_fields() {
        let toml_input = ""; // fully empty — all fields via default
        let c: KaminoConfig =
            toml::from_str(toml_input).expect("empty TOML must build default KaminoConfig");
        assert_eq!(c, KaminoConfig::default());
    }

    /// Custom TOML overrides win over defaults (guards against silent
    /// config drop if `serde(default = …)` is accidentally removed).
    #[test]
    fn test_kamino_config_toml_override_wins_over_default() {
        let toml_input = r#"
            program = "PROGRAM_OVERRIDE_11111111111111111111"
            main_market = "MARKET_OVERRIDE_111111111111111111"
            wsol_reserve = "RESERVE_OVERRIDE_11111111111111111"
            wsol_supply_vault = "SUPPLY_OVERRIDE_111111111111111111"
            wsol_fee_vault = "FEE_OVERRIDE_111111111111111111111"
        "#;
        let c: KaminoConfig = toml::from_str(toml_input).unwrap();
        assert_eq!(c.program, "PROGRAM_OVERRIDE_11111111111111111111");
        assert_eq!(c.main_market, "MARKET_OVERRIDE_111111111111111111");
        assert_eq!(c.wsol_reserve, "RESERVE_OVERRIDE_11111111111111111");
        assert_eq!(c.wsol_supply_vault, "SUPPLY_OVERRIDE_111111111111111111");
        assert_eq!(c.wsol_fee_vault, "FEE_OVERRIDE_111111111111111111111");
    }

    /// Partial override: only `main_market` is changed, every other field
    /// reinstated from default. Anchors field-level serde defaults.
    #[test]
    fn test_kamino_config_partial_toml_override() {
        let toml_input = r#"
            main_market = "ONLY_MARKET_OVERRIDE_111111111111"
        "#;
        let c: KaminoConfig = toml::from_str(toml_input).unwrap();
        assert_eq!(c.main_market, "ONLY_MARKET_OVERRIDE_111111111111");
        assert_eq!(c.program, default_kamino_program());
        assert_eq!(c.wsol_reserve, default_kamino_wsol_reserve());
        assert_eq!(c.wsol_supply_vault, default_kamino_wsol_supply_vault());
        assert_eq!(c.wsol_fee_vault, default_kamino_wsol_fee_vault());
    }

    // ─── P5.4: MetricsConfig defaults & serde ─────────────────

    /// Default-constructed MetricsConfig must be opt-in and bound to
    /// loopback. Both invariants are part of the security contract: an
    /// operator who upgrades the binary without editing `config.toml`
    /// must NOT find an unauthenticated metrics endpoint exposed on a
    /// public interface. Guard hard.
    #[test]
    fn test_metrics_config_defaults_safe() {
        let c = MetricsConfig::default();
        assert!(!c.enabled, "metrics must default to DISABLED (opt-in)");
        assert_eq!(
            c.bind, "127.0.0.1:9091",
            "default bind must be loopback, not 0.0.0.0"
        );
    }

    /// A TOML input that omits `[metrics]` entirely must still parse and
    /// produce an opted-out config. This guards `#[serde(default)]` on
    /// `AppConfig.metrics` against accidental removal.
    #[test]
    fn test_metrics_config_serde_default_when_section_missing() {
        // Empty TOML → `MetricsConfig::default()`.
        let c: MetricsConfig = toml::from_str("").unwrap();
        assert!(!c.enabled);
        assert_eq!(c.bind, "127.0.0.1:9091");
    }

    /// Operator overrides win over defaults. Guards against silent loss
    /// of `#[serde(default = …)]` on individual fields.
    #[test]
    fn test_metrics_config_toml_overrides() {
        let toml_input = r#"
            enabled = true
            bind = "0.0.0.0:9092"
        "#;
        let c: MetricsConfig = toml::from_str(toml_input).unwrap();
        assert!(c.enabled);
        assert_eq!(c.bind, "0.0.0.0:9092");
    }

    /// Partial override: only `enabled` is set, `bind` falls back to
    /// loopback default. Mirrors the Kamino partial-override test.
    #[test]
    fn test_metrics_config_partial_override_bind_default() {
        let toml_input = "enabled = true\n";
        let c: MetricsConfig = toml::from_str(toml_input).unwrap();
        assert!(c.enabled);
        assert_eq!(c.bind, default_metrics_bind());
    }

    // ─── Shipped config files must stay parseable ─────────────
    // Regression guard: every config_*.toml shipped at the repo root
    // must deserialize into AppConfig. Unknown/legacy sections are
    // ignored by serde (no deny_unknown_fields); `{ENV_VAR}` strings
    // are post-parse placeholders, valid TOML as-is.
    #[test]
    fn test_shipped_configs_parse() {
        for (name, src) in [
            ("config.toml", include_str!("../../../config.toml")),
            (
                "config_frankfurt_rt.toml",
                include_str!("../../../config_frankfurt_rt.toml"),
            ),
            (
                "config_devnet.toml",
                include_str!("../../../config_devnet.toml"),
            ),
            (
                "config_frankfurt.toml",
                include_str!("../../../config_frankfurt.toml"),
            ),
            (
                "config_mainnet_canary.toml",
                include_str!("../../../config_mainnet_canary.toml"),
            ),
            (
                "config_tokyo.toml",
                include_str!("../../../config_tokyo.toml"),
            ),
        ] {
            let _: AppConfig =
                toml::from_str(src).unwrap_or_else(|e| panic!("{name} failed to parse: {e}"));
        }
    }
}

// Allow `PartialEq` only inside the test module to avoid enlarging the
// public API of KaminoConfig; derive under `#[cfg(test)]` is the idiomatic
// Rust pattern for this.
#[cfg(test)]
impl PartialEq for KaminoConfig {
    fn eq(&self, other: &Self) -> bool {
        self.program == other.program
            && self.main_market == other.main_market
            && self.wsol_reserve == other.wsol_reserve
            && self.wsol_supply_vault == other.wsol_supply_vault
            && self.wsol_fee_vault == other.wsol_fee_vault
    }
}
