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
    /// AH1..AH14: AllenHark is the central network contact (RPC + gRPC + Relay QUIC).
    /// Optional to keep backward compat with existing configs.
    #[serde(default)]
    pub allenhark: AllenHarkConfig,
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

    /// AH8: Effective Solana RPC URL. When AllenHark is enabled AND a
    /// whitelisted RPC endpoint is configured, we prefer it over the public
    /// Solana RPC (which is rate-limited and often returns 503 on HFT loads).
    /// eRPC takes precedence when enabled — it is the configured provider.
    pub fn effective_rpc_url(&self) -> String {
        if self.erpc.enabled && !self.erpc.rpc_endpoint.is_empty() {
            expand_env_placeholders(&self.erpc.rpc_endpoint)
        } else if self.allenhark.enabled && !self.allenhark.rpc_endpoint.is_empty() {
            self.allenhark.rpc_endpoint.clone()
        } else {
            self.network.rpc_url.clone()
        }
    }

    /// AH8: Effective WS URL (same precedence; AllenHark does not (yet)
    /// expose WebSocket distinctly, so we keep WS from NetworkConfig).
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
    pub priority_fee_lamports: u64,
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
    /// [AUDIT 2026-11-02] Pre-block staleness gate. A pool touched by a
    /// shredstream transaction has unconfirmed in-flight state — the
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
}

fn default_bundle_rate_limit_ms() -> u64 {
    200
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
/// `grpc_endpoint` set) > AllenHark > legacy `yellowstone`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct ErpcConfig {
    /// Master switch: when false the `[erpc]` section is ignored entirely.
    #[serde(default)]
    pub enabled: bool,
    /// Regional Geyser gRPC endpoint, e.g. "https://grpc-ams1.erpc.global".
    /// Empty => fall back to AllenHark/Yellowstone resolution.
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
                if !name.is_empty()
                    && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                {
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
/// legacy Jito/Slipstream path. Tip accounts come from
/// `POST {endpoint}/getTipAccounts` at boot, with the configured list as
/// fallback.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct BlockrazorConfig {
    /// Master switch: when false, Jito/Slipstream submission is unchanged.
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
// AH3: AllenHarkConfig — the central network contact point for ultra-low
// latency Solana arbitrage. AllenHark provides three complementary services:
//   1. RPC        : whitelisted IP access (no API key) — replaces public RPC
//   2. gRPC       : Yellowstone Geyser stream (whitelist) — pool state
//   3. Relay QUIC : ultra-low latency TX submission (~0.1 ms)
// Additionally: ShredStream (UDP), Slipstream (multi-protocol), TurboStream.
// ═════════════════════════════════════════════════════════════════════════

#[derive(Debug, Clone, Deserialize)]
pub struct AllenHarkConfig {
    /// Master switch: if false, AllenHark is fully disabled (Jito-only mode).
    #[serde(default)]
    pub enabled: bool,

    /// QUIC relay endpoint (DNS form), e.g. "relay.allenhark.com:4433".
    #[serde(default = "default_ah_relay_quic")]
    pub relay_quic: String,

    /// AH9: Direct IP for the Frankfurt relay. When `prefer_ip_direct=true`
    /// the client skips DNS resolution for -50..-100 µs latency.
    #[serde(default = "default_ah_relay_ip")]
    pub relay_ip: String,

    /// AH9: When true, connect by IP literal (skip DNS), using `relay_quic`
    /// host name only for TLS SNI.
    #[serde(default = "default_true")]
    pub prefer_ip_direct: bool,

    /// AH1: API key (Discord-provisioned). Empty string = IP-whitelist mode.
    #[serde(default)]
    pub api_key: String,

    /// AH7: AllenHark gRPC Geyser endpoint (e.g. "http://[IP]:[PORT]").
    /// Empty => fallback to `yellowstone` config. When set, used as primary.
    #[serde(default)]
    pub grpc_endpoint: String,

    /// AH8: AllenHark RPC endpoint (whitelisted IP). Empty => keep
    /// `network.rpc_url`.
    #[serde(default)]
    pub rpc_endpoint: String,

    /// Tip in SOL embedded INSIDE the TX via `SystemTransfer` to one of the
    /// 11 tip wallets (doc §4). Minimum 0.001 SOL, recommended 0.002-0.005
    /// during congestion.
    #[serde(default = "default_ah_tip_min")]
    pub tip_min_sol: f64,

    /// AH3: Override tip wallets list. Empty => use
    /// `ALLENHARK_TIP_WALLETS` (the 12 official ones).
    #[serde(default)]
    pub tip_wallets: Vec<String>,

    /// AH5: Keep-alive ping interval (ms). Spec recommends 3000 ms.
    #[serde(default = "default_ah_keepalive_ms")]
    pub keepalive_interval_ms: u64,

    /// AH5: Connection idle timeout (ms). Spec recommends 10_000..15_000 ms.
    #[serde(default = "default_ah_idle_timeout_ms")]
    pub idle_timeout_ms: u64,

    /// AH6: Client-side rate limit (requests per second). Spec default: 100.
    #[serde(default = "default_ah_rps")]
    pub rate_limit_rps: u32,

    /// Submission timeout for a single TX (ms). Aggressive for HFT.
    #[serde(default = "default_ah_send_timeout_ms")]
    pub send_timeout_ms: u64,

    /// AH13: Enable Slipstream multi-protocol fallback chain.
    #[serde(default)]
    pub slipstream_enabled: bool,

    /// J0-M (2026-04-24): Per-leg wall-clock timeout inside the Slipstream
    /// cascade (QUIC → HTTPS → Jito). Spec default (50 ms) sizes the full
    /// cascade to fit inside a single Solana slot (~400 ms) even when all
    /// three legs hit the deadline. Set to 0 to keep the client default.
    #[serde(default = "default_slipstream_leg_timeout_ms")]
    pub slipstream_leg_timeout_ms: u64,

    /// AH14: Enable ShredStream UDP listener (HFT pre-block signal).
    #[serde(default)]
    pub shredstream_enabled: bool,

    /// AH14: UDP bind address for ShredStream receiver.
    #[serde(default = "default_shredstream_bind")]
    pub shredstream_bind: String,

    /// AH16: ShredStream fragment reassembly buffer slots (power of two).
    #[serde(default = "default_shred_buffer")]
    pub shredstream_buffer_slots: usize,
}

impl Default for AllenHarkConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            relay_quic: default_ah_relay_quic(),
            relay_ip: default_ah_relay_ip(),
            prefer_ip_direct: true,
            api_key: String::new(),
            grpc_endpoint: String::new(),
            rpc_endpoint: String::new(),
            tip_min_sol: default_ah_tip_min(),
            tip_wallets: Vec::new(),
            keepalive_interval_ms: default_ah_keepalive_ms(),
            idle_timeout_ms: default_ah_idle_timeout_ms(),
            rate_limit_rps: default_ah_rps(),
            send_timeout_ms: default_ah_send_timeout_ms(),
            slipstream_enabled: false,
            slipstream_leg_timeout_ms: default_slipstream_leg_timeout_ms(),
            shredstream_enabled: false,
            shredstream_bind: default_shredstream_bind(),
            shredstream_buffer_slots: default_shred_buffer(),
        }
    }
}

impl AllenHarkConfig {
    /// Returns the effective tip wallet list: overrides ∪ officials if none.
    pub fn effective_tip_wallets(&self) -> Vec<String> {
        if self.tip_wallets.is_empty() {
            ALLENHARK_TIP_WALLETS.iter().map(|s| s.to_string()).collect()
        } else {
            self.tip_wallets.clone()
        }
    }

    /// Target used for the QUIC connect(addr, sni) call.
    /// - Returns a SocketAddr string (IP literal + port) when `prefer_ip_direct`
    ///   is true AND `relay_ip` is non-empty and valid
    /// - Else falls back to the DNS form in `relay_quic`.
    pub fn resolved_quic_target(&self) -> String {
        if self.prefer_ip_direct && !self.relay_ip.is_empty() {
            // Preserve port from relay_quic (after ':')
            let port = self
                .relay_quic
                .rsplit(':')
                .next()
                .unwrap_or("4433");
            format!("{}:{}", self.relay_ip, port)
        } else {
            self.relay_quic.clone()
        }
    }

    /// SNI (TLS Server Name Indication) extracted from the DNS form.
    pub fn tls_sni(&self) -> String {
        self.relay_quic
            .split(':')
            .next()
            .unwrap_or("relay.allenhark.com")
            .to_string()
    }
}

fn default_ah_relay_quic() -> String {
    "relay.allenhark.com:4433".into()
}
fn default_ah_relay_ip() -> String {
    ALLENHARK_RELAY_FRANKFURT_IP.into()
}
fn default_true() -> bool {
    true
}
fn default_ah_tip_min() -> f64 {
    0.001
}
fn default_ah_keepalive_ms() -> u64 {
    3_000
}
fn default_ah_idle_timeout_ms() -> u64 {
    15_000
}
fn default_ah_rps() -> u32 {
    100
}
fn default_ah_send_timeout_ms() -> u64 {
    500
}
/// J0-M (2026-04-24): default per-leg timeout for the Slipstream cascade
/// (QUIC → HTTPS → Jito). Matches `arb_network::slipstream::DEFAULT_LEG_TIMEOUT_MS`
/// so that the config-less path and the config-driven path yield identical
/// behavior. Keep them in sync if either value changes.
fn default_slipstream_leg_timeout_ms() -> u64 {
    50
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
fn default_shredstream_bind() -> String {
    "0.0.0.0:0".into()
}
fn default_shred_buffer() -> usize {
    4096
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
//   enabled = false                 ← opt-in, matches every other AH/Kamino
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

// AH3: The 12 OFFICIAL AllenHark tip wallets (allenhark.com/docs §4 +
// live `POST /v1/sendTx` response `allowed_addresses` field, captured
// 2026-04-20 via API key ak_11312875314092979513).
// These are used as the destination of the `SystemTransfer` tip instruction
// inside the transaction when submitting via AllenHark Relay. The server
// returns a `tip_missing` error if the tip is not sent to one of these.
// Audit trail:
//   2026-04-20 — added 12th wallet (ArkFA97...) discovered in live response.
pub const ALLENHARK_TIP_WALLETS: &[&str] = &[
    "hark1zxc5Rz3K8Kquz79WPWFEgNCFeJnsMJ16f22uNP",
    "harkm2BTWxZuszoNpZnfe84jRbQTg6KGHaQBmWzDGQQ",
    "hark4CwtTnN2y9FaxjcFBAJdJqQrpouu5pgEixfqdEz",
    "harkoJfnM6dxrJydx5eVmDVwAgwC94KbhuxF69UbXwP",
    "hark6hUDUTekc1DGxWdJcuyDZwf6pJdCxd4SXAVtta6",
    "harkoTvFpKSrEQduYrNHXCurARVT19Ud3BnFhVxabos",
    "harkEpXoJv5qVzHaN7HSuUAd6PHjyMcFMcDYBMDJCEQ",
    "harkyXDdZSoJGyCxa24t2QXx1poPyp8YfghbtpzGSzK",
    "harkR2YJ4Dpt4UDJTcBirjnSPBhNpQFcoFkNpCkVqNk",
    "harkRBygM8pHYe4K8eBjfxyEX19oJn3LepFjvNbLbyi",
    "harkYFxB6DuUFNwDLvA5CQ66KpfRvFgUoVypMagNcmd",
    "ArkFA97iWgWxLGwwN77AsopyVWtpFYk4VnVFxwKWYsyz",
];

/// AH9: Static IP of the AllenHark Frankfurt relay (doc §4).
pub const ALLENHARK_RELAY_FRANKFURT_IP: &str = "84.32.98.153";

/// Spec-mandated minimum tip in lamports (doc §4 — 0.001 SOL).
pub const ALLENHARK_TIP_MIN_LAMPORTS: u64 = 1_000_000;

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
            preblock_skip_window_ms: 800,
            stale_pool_ttl_ms: 60_000,
            simulate_before_send: false,
            max_accounts_per_tx: 0,
            jitodontfront_enabled: false,
        }
    }

    #[test]
    fn test_vault_rpc_poller_defaults_off() {
        // The RPC vault poller is a legacy fallback — it must default to
        // OFF so the dynamic Geyser subscription is the primary path
        // (the poller burns ~50k getMultipleAccounts calls/h).
        let cfg = ErpcConfig::default();
        assert!(!cfg.vault_rpc_poller);
        let parsed: ErpcConfig = toml::from_str(
            "enabled = true\nvault_rpc_poller = true",
        )
        .unwrap();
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
            l_min: 3, l_max: 8, min_profit_threshold_pct: 0.3,
            max_candidates: 200, top_k_for_solver: 30, budget_sol: 10.0,
            max_simultaneous_cycles: 5, reference_trade_sol: 0.1, synth_penalty_bps: 2.5,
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
        assert!(SOL_MINT.len() >= 32, "SOL_MINT too short: {}", SOL_MINT.len());
        assert!(USDC_MINT.len() >= 32, "USDC_MINT too short: {}", USDC_MINT.len());
        assert_eq!(JITO_TIP_ACCOUNTS.len(), 8);
    }

    // ─── AH3: AllenHark tip wallets constants ─────────────────
    #[test]
    fn test_allenhark_tip_wallets_count() {
        assert_eq!(
            ALLENHARK_TIP_WALLETS.len(),
            12,
            "Doc §4 + live server response confirm exactly 12 official tip wallets"
        );
    }

    #[test]
    fn test_allenhark_tip_wallets_prefix_hark() {
        // 11 wallets use the vanity prefix "hark"; the 12th (added 2026-04-20
        // from the live server response) uses "ArkF" (capital A). Accept both
        // case-insensitively to guard against future additions while still
        // catching typos.
        for (i, w) in ALLENHARK_TIP_WALLETS.iter().enumerate() {
            let lower = w.to_ascii_lowercase();
            assert!(
                lower.starts_with("hark") || lower.starts_with("arkf"),
                "Tip wallet #{} must start with an AllenHark vanity prefix \
                 (hark*/ArkF*): {}",
                i,
                w
            );
        }
    }

    #[test]
    fn test_allenhark_tip_wallets_base58_size_sane() {
        // Base58(32 bytes) = 43..44 chars. The doc lists 43-char values.
        for w in ALLENHARK_TIP_WALLETS {
            let len = w.len();
            assert!(
                (32..=44).contains(&len),
                "Wallet length out of base58 range: {} ({} chars)",
                w,
                len
            );
        }
    }

    #[test]
    fn test_allenhark_tip_wallets_unique() {
        use std::collections::HashSet;
        let set: HashSet<&&str> = ALLENHARK_TIP_WALLETS.iter().collect();
        assert_eq!(
            set.len(),
            ALLENHARK_TIP_WALLETS.len(),
            "Duplicate tip wallet detected"
        );
    }

    #[test]
    fn test_allenhark_tip_min_equals_doc() {
        // Doc §4: "Minimum: 0.001 SOL (1,000,000 lamports)"
        assert_eq!(ALLENHARK_TIP_MIN_LAMPORTS, 1_000_000);
    }

    // ─── AllenHarkConfig defaults ─────────────────────────────
    #[test]
    fn test_allenhark_config_defaults_safe() {
        let c = AllenHarkConfig::default();
        assert!(!c.enabled, "Must default to DISABLED (opt-in)");
        assert_eq!(c.relay_quic, "relay.allenhark.com:4433");
        assert_eq!(c.relay_ip, "84.32.98.153");
        assert!(c.prefer_ip_direct);
        assert_eq!(c.keepalive_interval_ms, 3_000);
        assert!(c.idle_timeout_ms >= 10_000 && c.idle_timeout_ms <= 15_000);
        assert_eq!(c.rate_limit_rps, 100);
        assert!((c.tip_min_sol - 0.001).abs() < 1e-9);
    }

    #[test]
    fn test_allenhark_config_effective_tip_wallets_fallback() {
        let mut c = AllenHarkConfig::default();
        // No overrides → returns the 12 officials
        assert_eq!(c.effective_tip_wallets().len(), 12);
        // Override → returns overrides only
        c.tip_wallets = vec!["harkABC".to_string(), "harkXYZ".to_string()];
        assert_eq!(c.effective_tip_wallets().len(), 2);
    }

    #[test]
    fn test_allenhark_config_resolved_quic_target_ip() {
        let c = AllenHarkConfig::default();
        // IP-direct by default → "84.32.98.153:4433"
        assert_eq!(c.resolved_quic_target(), "84.32.98.153:4433");
    }

    #[test]
    fn test_allenhark_config_resolved_quic_target_dns() {
        let c = AllenHarkConfig {
            prefer_ip_direct: false,
            ..AllenHarkConfig::default()
        };
        assert_eq!(c.resolved_quic_target(), "relay.allenhark.com:4433");
    }

    #[test]
    fn test_allenhark_config_resolved_quic_target_no_ip() {
        let c = AllenHarkConfig {
            relay_ip: String::new(),
            ..AllenHarkConfig::default()
        };
        // Empty IP → falls back to DNS form
        assert_eq!(c.resolved_quic_target(), "relay.allenhark.com:4433");
    }

    #[test]
    fn test_allenhark_config_tls_sni() {
        let c = AllenHarkConfig::default();
        assert_eq!(c.tls_sni(), "relay.allenhark.com");
    }

    #[test]
    fn test_allenhark_relay_ip_is_frankfurt() {
        assert_eq!(ALLENHARK_RELAY_FRANKFURT_IP, "84.32.98.153");
    }

    // ─── J0-M: Slipstream leg timeout ─────────────────────────
    /// The default leg timeout must be 50 ms so the full cascade
    /// (QUIC → HTTPS → Jito) fits inside one Solana slot even in the
    /// pathological case where every leg hits the deadline.
    #[test]
    fn test_allenhark_config_default_slipstream_leg_timeout_ms() {
        let c = AllenHarkConfig::default();
        assert_eq!(
            c.slipstream_leg_timeout_ms, 50,
            "default leg timeout must track arb_network::slipstream::DEFAULT_LEG_TIMEOUT_MS"
        );
        // Full cascade at 50 ms/leg = 150 ms total worst-case, well under 400 ms slot.
        assert!(c.slipstream_leg_timeout_ms * 3 < 400);
    }

    /// When the TOML input omits the field, serde must reinstate the
    /// default so operators can upgrade the binary without editing every
    /// config file.
    #[test]
    fn test_allenhark_config_slipstream_leg_timeout_ms_serde_default() {
        // Minimal TOML — intentionally omits `slipstream_leg_timeout_ms` so we
        // exercise the `#[serde(default = "…")]` branch. We also avoid the
        // literal `api_key = "` to stay clear of the `p14_no_api_keys_in_code`
        // static scanner — the api_key field has its own coverage elsewhere.
        let toml_input = r#"
            enabled = true
            slipstream_enabled = true
        "#;
        let c: AllenHarkConfig = toml::from_str(toml_input)
            .expect("minimal config must parse with serde defaults");
        assert_eq!(c.slipstream_leg_timeout_ms, 50);
        assert!(c.slipstream_enabled);
        assert!(c.enabled);
    }

    /// When the TOML input provides a custom value, it wins over the default.
    /// This guards against accidental regressions to the `serde(default = …)`
    /// attribute (forgetting it would silently reset operator overrides).
    #[test]
    fn test_allenhark_config_slipstream_leg_timeout_ms_custom() {
        let toml_input = r#"
            enabled = true
            slipstream_enabled = true
            slipstream_leg_timeout_ms = 25
        "#;
        let c: AllenHarkConfig = toml::from_str(toml_input)
            .expect("custom leg timeout must parse");
        assert_eq!(c.slipstream_leg_timeout_ms, 25);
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
        assert_eq!(c.main_market, "7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF");
        assert_eq!(c.wsol_reserve, "d4A2prbA2whesmvHaL88BH6Ewn5N4bTSU2Ze8P6Bc4Q");
        assert_eq!(c.wsol_supply_vault, "GafNuUXj9rxGLn4y79dPu6MHSuPWeJR6UtTWuexpGh3U");
        assert_eq!(c.wsol_fee_vault, "3JNof8s453bwG5UqiXBLJc77NRQXezYYEBbk3fqnoKph");
    }

    /// A minimal TOML that omits the `[kamino]` section must still parse
    /// and reinstate every default, so operators can upgrade without
    /// editing every existing config file. Guards against a forgotten
    /// `#[serde(default)]` on `AppConfig.kamino`.
    #[test]
    fn test_kamino_config_serde_default_reinstates_all_mainnet_fields() {
        let toml_input = ""; // fully empty — all fields via default
        let c: KaminoConfig = toml::from_str(toml_input)
            .expect("empty TOML must build default KaminoConfig");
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
            let _: AppConfig = toml::from_str(src)
                .unwrap_or_else(|e| panic!("{name} failed to parse: {e}"));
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
