//! Modular Pool Discovery Sources (`trait PoolDiscoverySource`):
//! 1. `PinaxTokenApiSource` — Verified 2-Stage Hybrid Discovery:
//!    - **Stage 1**: Queries The Graph / Pinax `Token API SVM` (`GET /v1/svm/swaps?network=solana&...`)
//!      matching `pinax-network/token-api` strict Zod validators (`z.strictObject`), computing 1h volume,
//!      30m swap velocity, distinct signers, buy/sell anti-honeypot counts, OHLC dispersion, and
//!      **isolated single-leg `empirical_leg_cu_p99`** (`tx_swap_count == 1 && stack_height == 1`).
//!    - **Stage 2**: Batch-hydrates candidate pools, vaults, and Mint accounts via Solana JSON-RPC
//!      `getMultipleAccounts` (100 accounts/call, strictly off-hot-path!) to extract canonical on-chain
//!      `(token_a_mint, token_b_mint)`, `(vault_a, vault_b)`, `amm_config`, real USD TVL, `active_tick_or_bin`,
//!      `tick_or_bin_spacing`, and raw Mint bytes for `token2022_shield`.
//! 2. `StaticDiscoverySource` — Deterministic in-memory / JSON snapshot source.

use anyhow::{Context, Result};
use arb_b2b_engine::ExecutableDex;
use async_trait::async_trait;
use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use rustc_hash::{FxHashMap, FxHashSet};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{json, Value};
use solana_sdk::pubkey::Pubkey;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::RwLock;

const WSOL_MINT_STR: &str = "So11111111111111111111111111111111111111112";
const USDC_MINT_STR: &str = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";

/// Canonical Mainnet `WSOL/USDC` deep bridge pools always included in Stage-2 RPC hydration
/// so 3-hop `WSOL -> Mint -> USDC -> WSOL` cycles never starve for bridge liquidity.
pub const CANONICAL_WSOL_USDC_BRIDGE_POOLS: &[(&str, ExecutableDex)] = &[
    (
        "58oQChx4yWmvKdwLLZzBi4ChoCc2fqCUWBkwMihLYQo2",
        ExecutableDex::RaydiumV4,
    ),
    (
        "8sLbNZoA1cfnvMJLPfp98ZLAnFSYCFApfJKMbiXNLwxj",
        ExecutableDex::RaydiumClmm,
    ),
    (
        "Czfq3xZZDmsdGdUyrNLtRhGc47cXcZtLG4crryfu44zE",
        ExecutableDex::OrcaWhirlpool,
    ),
    (
        "5rCf1DM8LjKTw4YqhnoLcngyZYeNnQqztScTogYHAS6",
        ExecutableDex::MeteoraDlmm,
    ),
];

/// Raw candidate pool metrics assembled off-hot-path for `GraphCurator`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RawDiscoveredPool {
    pub pool_pk: Pubkey,
    pub dex: ExecutableDex,
    pub token_a_mint: Pubkey,
    pub token_b_mint: Pubkey,
    pub token_a_program: Pubkey,
    pub token_b_program: Pubkey,
    pub decimals_a: u8,
    pub decimals_b: u8,
    pub vault_a: Option<Pubkey>,
    pub vault_b: Option<Pubkey>,
    pub amm_config: Option<Pubkey>,
    pub tvl_usd: f64,
    pub quote_reserve_usd: f64,
    pub active_band_2pct_liquidity_usd: f64,
    pub volume_24h_usd: f64,
    pub volume_1h_usd: f64,
    pub swaps_30m: u32,
    pub distinct_signers_1h: u32,
    pub max_single_swap_usd_1h: f64,
    pub buy_count_1h: u32,
    pub sell_count_1h: u32,
    pub base_fee_ppm: u32,
    pub avg_total_fee_ppm_1h: u32,
    pub intra_slot_volatility_ohlc: f64,
    pub implied_token_price_usd: f64,
    pub active_tick_or_bin: Option<i32>,
    pub tick_or_bin_spacing: Option<u16>,
    pub empirical_leg_cu_p99: u32,
    pub non_hub_mint_raw_account: Option<(String, Vec<u8>)>,
    #[serde(default)]
    pub non_contiguous_array_indices: Vec<i64>,
}

#[async_trait]
pub trait PoolDiscoverySource: Send + Sync {
    fn source_name(&self) -> &'static str;
    async fn fetch_candidate_pools(&self) -> Result<Vec<RawDiscoveredPool>>;
}

pub const STREAMINGFAST_AUTH_ISSUE_URL: &str = "https://auth.streamingfast.io/v1/auth/issue";

fn rewrite_legacy_thegraph_host(raw: &str) -> String {
    const LEGACY_HOST: &str = "token-api.thegraph.com";
    const NEW_HOST: &str = "api.pinax.network";
    let lower = raw.to_ascii_lowercase();
    if let Some(pos) = lower.find(LEGACY_HOST) {
        let mut out = String::with_capacity(raw.len());
        out.push_str(&raw[..pos]);
        out.push_str(NEW_HOST);
        out.push_str(&raw[pos + LEGACY_HOST.len()..]);
        out
    } else {
        raw.to_string()
    }
}

/// Normalize any Pinax / The Graph base URL (`https://api.pinax.network` or legacy
/// `https://token-api.thegraph.com`) to `{origin}/v1/svm`.
pub fn normalize_pinax_v1_svm_base(raw: &str) -> String {
    let rewritten = rewrite_legacy_thegraph_host(raw.trim());
    let trimmed = rewritten.trim_end_matches('/');
    if trimmed.ends_with("/v1/svm") {
        trimmed.to_string()
    } else if let Some(stripped) = trimmed.strip_suffix("/v1") {
        format!("{stripped}/v1/svm")
    } else {
        format!("{trimmed}/v1/svm")
    }
}

fn de_null_string<'de, D>(deserializer: D) -> std::result::Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(Option::<String>::deserialize(deserializer)?.unwrap_or_default())
}

fn de_null_u64<'de, D>(deserializer: D) -> std::result::Result<u64, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(Option::<u64>::deserialize(deserializer)?.unwrap_or(0))
}

fn de_null_u32<'de, D>(deserializer: D) -> std::result::Result<u32, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(Option::<u32>::deserialize(deserializer)?.unwrap_or(0))
}

fn de_null_f64<'de, D>(deserializer: D) -> std::result::Result<f64, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(Option::<f64>::deserialize(deserializer)?.unwrap_or(0.0))
}

fn de_null_stack_height<'de, D>(deserializer: D) -> std::result::Result<u32, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(Option::<u32>::deserialize(deserializer)?.unwrap_or(1))
}

/// Exact row schema returned by `GET /v1/svm/swaps?network=solana` (`pinax-network/token-api`).
#[derive(Debug, Clone, Deserialize)]
pub struct PinaxSvmSwapRow {
    pub block_num: u64,
    #[serde(default, deserialize_with = "de_null_string")]
    pub datetime: String,
    #[serde(default, deserialize_with = "de_null_u64")]
    pub timestamp: u64,
    pub signature: String,
    #[serde(default, deserialize_with = "de_null_u32")]
    pub transaction_index: u32,
    #[serde(default, deserialize_with = "de_null_u32")]
    pub instruction_index: u32,
    #[serde(default = "default_stack_height", deserialize_with = "de_null_stack_height")]
    pub stack_height: u32,
    #[serde(default, deserialize_with = "de_null_string")]
    pub fee_payer: String,
    #[serde(default, deserialize_with = "de_null_string")]
    pub signer: String,
    #[serde(default, deserialize_with = "de_null_u64")]
    pub compute_units_consumed: u64,
    pub program_id: String,
    #[serde(default, deserialize_with = "de_null_string")]
    pub amm: String,
    pub amm_pool: String,
    #[serde(default, deserialize_with = "de_null_string")]
    pub user: String,
    pub input_mint: String,
    /// Raw `u64` base units serialized as decimal string by Pinax ClickHouse `toString(s.input_amount)`.
    pub input_amount: String,
    #[serde(default, deserialize_with = "de_null_f64")]
    pub input_value: f64,
    pub output_mint: String,
    /// Raw `u64` base units serialized as decimal string by Pinax ClickHouse `toString(s.output_amount)`.
    pub output_amount: String,
    #[serde(default, deserialize_with = "de_null_f64")]
    pub output_value: f64,
    #[serde(default, deserialize_with = "de_null_string")]
    pub protocol: String,
}

fn default_stack_height() -> u32 {
    1
}

#[derive(Debug, Deserialize)]
struct StreamingFastAuthIssueResponse {
    token: String,
    #[serde(default)]
    expires_at: u64,
}

/// Exchange a StreamingFast / Pinax `server_...` Market API key for a rolling 24h Bearer JWT
/// via `POST https://auth.streamingfast.io/v1/auth/issue`. Never logs key or token bytes.
pub async fn exchange_streamingfast_api_key_for_jwt(
    client: &reqwest::Client,
    api_key: &str,
) -> Result<(String, u64)> {
    let trimmed_key = api_key.trim();
    anyhow::ensure!(
        !trimmed_key.is_empty(),
        "StreamingFast/Pinax API key cannot be empty"
    );
    let resp = client
        .post(STREAMINGFAST_AUTH_ISSUE_URL)
        .header(reqwest::header::ACCEPT, "application/json")
        .json(&json!({ "api_key": trimmed_key }))
        .send()
        .await
        .context("StreamingFast /v1/auth/issue token exchange request failed")?
        .error_for_status()
        .context("StreamingFast /v1/auth/issue rejected API key")?;

    let body: StreamingFastAuthIssueResponse = resp
        .json()
        .await
        .context("invalid JSON returned by StreamingFast /v1/auth/issue")?;
    let token = body.token.trim().to_string();
    anyhow::ensure!(
        !token.is_empty(),
        "StreamingFast /v1/auth/issue returned an empty token"
    );
    let now_unix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let expires_at = if body.expires_at == 0 {
        now_unix.saturating_add(82_800)
    } else {
        body.expires_at
    };
    Ok((token, expires_at))
}

#[derive(Debug, Deserialize)]
struct PinaxSwapsEnvelope {
    #[serde(default)]
    data: Vec<PinaxSvmSwapRow>,
}

/// Live pool hint discovered off-hot-path from Yellowstone Geyser account updates
/// across the 6 enabled DEX programs (`Stage-1G`).
#[derive(Debug, Clone)]
pub struct GeyserDiscoveredPoolHint {
    pub pool_pk: Pubkey,
    pub dex: ExecutableDex,
    pub mint_a: String,
    pub mint_b: String,
    pub observed_updates: u32,
    pub last_seen_unix: u64,
}

/// Shared registry of Geyser-discovered pools refreshed continuously off-hot-path.
pub type SharedGeyserDiscoveredPools =
    std::sync::Arc<std::sync::RwLock<FxHashMap<Pubkey, GeyserDiscoveredPoolHint>>>;

/// Official The Graph / Pinax Token API SVM + RPC Hybrid Discovery Source.
pub struct PinaxTokenApiSource {
    pub v1_svm_base: String,
    pub bearer_jwt: String,
    pub rpc_url: Option<String>,
    pub fallback_rpc_url: Option<String>,
    pub enabled_dexes: Vec<ExecutableDex>,
    pub client: reqwest::Client,
    pub max_pages: usize,
    pub limit_per_page: usize,
    pub fallback_sol_usd: f64,
    pub expand_mints_max: usize,
    pub max_candidates: usize,
    pub geyser_live_pools: Option<SharedGeyserDiscoveredPools>,
    fast_boot_epoch_done: std::sync::atomic::AtomicBool,
    primary_rpc_backoff_until_unix: std::sync::atomic::AtomicU64,
    cached_jwt: RwLock<Option<(String, u64)>>,
    prefetched_accounts: std::sync::Mutex<Vec<(String, String, Vec<u8>, u64, u64)>>,
}

impl PinaxTokenApiSource {
    pub fn new(base_url: impl Into<String>, bearer_jwt: impl Into<String>) -> Result<Self> {
        let client = reqwest::Client::builder()
            .user_agent("solana-arb/0.1.0")
            .timeout(Duration::from_secs(10))
            .build()?;
        let base_str = base_url.into();
        Ok(Self {
            v1_svm_base: normalize_pinax_v1_svm_base(&base_str),
            bearer_jwt: bearer_jwt.into(),
            rpc_url: None,
            fallback_rpc_url: None,
            enabled_dexes: Vec::new(),
            client,
            max_pages: 10,
            limit_per_page: 10,
            fallback_sol_usd: 155.0,
            expand_mints_max: DEFAULT_STAGE1C_EXPAND_MINTS,
            max_candidates: 16_384,
            geyser_live_pools: None,
            fast_boot_epoch_done: std::sync::atomic::AtomicBool::new(false),
            primary_rpc_backoff_until_unix: std::sync::atomic::AtomicU64::new(0),
            cached_jwt: RwLock::new(None),
            prefetched_accounts: std::sync::Mutex::new(Vec::new()),
        })
    }

    pub fn with_max_candidates(mut self, max_candidates: usize) -> Self {
        self.max_candidates = max_candidates;
        self
    }

    /// Attach the live Geyser pool discovery cache so every curation epoch merges
    /// freshly active pools (especially PumpSwap, DLMM, CLMM, CPMM, V4, Orca) seen on-chain.
    pub fn with_geyser_live_pools(mut self, pools: SharedGeyserDiscoveredPools) -> Self {
        self.geyser_live_pools = Some(pools);
        self
    }

    pub fn with_fallback_rpc_url(mut self, fallback: Option<String>) -> Self {
        let cleaned = fallback
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty() && self.rpc_url.as_deref() != Some(s.as_str()));
        self.fallback_rpc_url = cleaned;
        self
    }

    /// Drain raw `(pubkey_b58, owner_b58, bytes, slot, lamports)` accounts fetched during Stage-2
    /// discovery so the caller can hydrate `AccountStore` without a duplicate RPC pass.
    pub fn drain_prefetched_accounts(&self) -> Vec<(String, String, Vec<u8>, u64, u64)> {
        self.prefetched_accounts
            .lock()
            .map(|mut g| std::mem::take(&mut *g))
            .unwrap_or_default()
    }

    pub fn with_enabled_dexes(mut self, dexes: Vec<ExecutableDex>) -> Self {
        self.enabled_dexes = dexes;
        self
    }

    /// Resolve a Bearer JWT: passes through direct `eyJ...` JWTs, or exchanges and caches
    /// StreamingFast/Pinax `server_...` API keys with proactive 300s pre-expiry refresh.
    pub async fn resolve_bearer_token(&self, now_unix: u64) -> Result<String> {
        let raw = self.bearer_jwt.trim();
        if raw.is_empty() {
            return Ok(String::new());
        }
        if !raw.starts_with("server_") {
            return Ok(raw.to_string());
        }
        {
            let guard = self.cached_jwt.read().await;
            if let Some((ref tok, exp)) = *guard {
                if now_unix.saturating_add(300) < exp {
                    return Ok(tok.clone());
                }
            }
        }
        let (tok, exp) = exchange_streamingfast_api_key_for_jwt(&self.client, raw).await?;
        tracing::info!(
            "[CURATOR] Exchanged StreamingFast/Pinax API key for rolling JWT (expires_at={})",
            exp
        );
        {
            let mut guard = self.cached_jwt.write().await;
            if let Some((ref existing, existing_exp)) = *guard {
                if now_unix.saturating_add(300) < existing_exp {
                    return Ok(existing.clone());
                }
            }
            *guard = Some((tok.clone(), exp));
        }
        Ok(tok)
    }

    pub fn with_rpc_url(mut self, rpc_url: impl Into<String>) -> Self {
        let u = rpc_url.into();
        if !u.trim().is_empty() {
            self.rpc_url = Some(u);
        }
        self
    }

    async fn fetch_recent_swaps_window(&self, now_unix: u64) -> Result<Vec<PinaxSvmSwapRow>> {
        let start_1h = now_unix.saturating_sub(3_600);
        // Pinax Token API caps `limit <= 10` on starter keys; allow explicit override via
        // `PINAX_LIMIT_PER_PAGE` (up to `50`) for paid/dedicated keys.
        let env_limit = std::env::var("PINAX_LIMIT_PER_PAGE")
            .ok()
            .and_then(|v| v.trim().parse::<usize>().ok());
        let limit = env_limit.unwrap_or(self.limit_per_page).clamp(1, 50);
        let bearer = match self.resolve_bearer_token(now_unix).await {
            Ok(b) => b,
            Err(e) => {
                tracing::warn!(
                    "[CURATOR] StreamingFast/Pinax JWT exchange failed (falling back to native DEX feeds): {}",
                    e
                );
                return Ok(Vec::new());
            }
        };
        if bearer.is_empty() {
            return Ok(Vec::new());
        }

        const PINAX_EXEC_PROGRAMS: [&str; 6] = [
            arb_quote_exact::pumpswap::PUMPSWAP_PROGRAM_STR,
            arb_quote_exact::pda::METEORA_DLMM,
            arb_quote_exact::pda::RAYDIUM_CLMM,
            arb_quote_exact::pda::WHIRLPOOL,
            arb_quote_exact::pda::RAYDIUM_CPMM,
            arb_quote_exact::pda::RAYDIUM_V4,
        ];

        let pages = self.max_pages.clamp(1, 10);
        let mut all = Vec::with_capacity(PINAX_EXEC_PROGRAMS.len() * limit * pages);
        for wave_start in (1..=pages).step_by(2) {
            let wave_end = (wave_start + 1).min(pages);
            let mut join_set = tokio::task::JoinSet::new();
            for prog_id in PINAX_EXEC_PROGRAMS {
                if !self.enabled_dexes.is_empty()
                    && ExecutableDex::from_program_id_str(prog_id)
                        .is_some_and(|d| !self.enabled_dexes.contains(&d))
                {
                    continue;
                }
                for page in wave_start..=wave_end {
                    let url = format!(
                        "{}/swaps?network=solana&program_id={}&start_time={}&limit={}&page={}",
                        self.v1_svm_base, prog_id, start_1h, limit, page
                    );
                    let client = self.client.clone();
                    let tok = bearer.clone();
                    join_set.spawn(async move {
                        let resp = client
                            .get(&url)
                            .header(reqwest::header::ACCEPT, "application/json")
                            .bearer_auth(&tok)
                            .send()
                            .await?;
                        if !resp.status().is_success() {
                            anyhow::bail!("HTTP {}", resp.status());
                        }
                        let env: PinaxSwapsEnvelope = resp.json().await?;
                        Ok::<Vec<PinaxSvmSwapRow>, anyhow::Error>(env.data)
                    });
                }
            }
            while let Some(joined) = join_set.join_next().await {
                match joined {
                    Ok(Ok(rows)) => all.extend(rows),
                    Ok(Err(e)) => {
                        tracing::warn!("[CURATOR] Pinax /v1/svm/swaps slice skipped: {}", e);
                    }
                    Err(e) => {
                        tracing::warn!("[CURATOR] Pinax fetch task panicked: {}", e);
                    }
                }
            }
        }
        Ok(all)
    }

    async fn rpc_chunk_get_multiple_accounts(
        &self,
        endpoint: &str,
        body: &Value,
        fast_fail_on_connect: bool,
    ) -> Result<Value> {
        let mut last_err: Option<anyhow::Error> = None;
        for attempt in 0..3u32 {
            if attempt > 0 {
                tokio::time::sleep(Duration::from_millis(1_500 * u64::from(attempt))).await;
            }
            match self.client.post(endpoint).json(body).send().await {
                Ok(r) if r.status() == reqwest::StatusCode::TOO_MANY_REQUESTS => {
                    last_err = Some(anyhow::anyhow!("HTTP 429 Too Many Requests"));
                    continue;
                }
                Ok(r) => match r.error_for_status() {
                    Ok(ok_r) => match ok_r.json::<Value>().await {
                        Ok(v) => return Ok(v),
                        Err(e) => last_err = Some(e.into()),
                    },
                    Err(e) => {
                        last_err = Some(e.into());
                        break;
                    }
                },
                Err(e) => {
                    let is_conn = e.is_connect() || e.is_timeout();
                    last_err = Some(e.into());
                    if fast_fail_on_connect && is_conn {
                        break;
                    }
                }
            }
        }
        Err(last_err.unwrap_or_else(|| anyhow::anyhow!("RPC batch failed")))
    }

    /// Off-hot-path batched `getMultipleAccounts` helper returning `Pubkey -> (owner_b58, raw_bytes)`.
    /// Caches raw `(pubkey, owner, bytes, slot)` into `prefetched_accounts` and automatically fails over
    /// to `fallback_rpc_url` on `HTTP 402/403/429` or primary transport errors (with 60 s sticky
    /// primary backoff so Stage-2 pool+aux calls never repeatedly stall on an unreachable primary).
    async fn rpc_get_multiple_accounts(
        &self,
        rpc_url: &str,
        keys: &[Pubkey],
    ) -> Result<FxHashMap<Pubkey, (String, Vec<u8>)>> {
        let mut map = FxHashMap::default();
        let now_unix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let backoff_until = self
            .primary_rpc_backoff_until_unix
            .load(std::sync::atomic::Ordering::Acquire);
        let mut active_endpoint = match self.fallback_rpc_url.as_deref() {
            Some(fb) if now_unix < backoff_until && fb != rpc_url => fb,
            _ => rpc_url,
        };
        let mut fallback_logged = active_endpoint != rpc_url;
        for (idx, chunk) in keys.chunks(100).enumerate() {
            if idx > 0 {
                let pace_ms = if active_endpoint == rpc_url { 5 } else { 250 };
                tokio::time::sleep(Duration::from_millis(pace_ms)).await;
            }
            let str_keys: Vec<String> = chunk.iter().map(ToString::to_string).collect();
            let body = json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "getMultipleAccounts",
                "params": [
                    str_keys,
                    { "encoding": "base64", "commitment": "confirmed" }
                ]
            });

            let has_distinct_fb = self
                .fallback_rpc_url
                .as_deref()
                .is_some_and(|fb| fb != active_endpoint);
            let resp = match self
                .rpc_chunk_get_multiple_accounts(active_endpoint, &body, has_distinct_fb)
                .await
            {
                Ok(v) => v,
                Err(primary_err) => {
                    if let Some(ref fb) = self.fallback_rpc_url {
                        if active_endpoint != fb.as_str() {
                            if !fallback_logged {
                                tracing::warn!(
                                    "[CURATOR] Stage-2 primary RPC failed ({}) — falling back to secondary RPC (60s sticky)",
                                    arb_config::redact_url(&primary_err.to_string())
                                );
                                fallback_logged = true;
                            }
                            let fail_now = SystemTime::now()
                                .duration_since(UNIX_EPOCH)
                                .unwrap_or_default()
                                .as_secs();
                            self.primary_rpc_backoff_until_unix.store(
                                fail_now.saturating_add(60),
                                std::sync::atomic::Ordering::Release,
                            );
                            active_endpoint = fb.as_str();
                            tokio::time::sleep(Duration::from_millis(250)).await;
                            self.rpc_chunk_get_multiple_accounts(active_endpoint, &body, false)
                                .await?
                        } else {
                            return Err(primary_err);
                        }
                    } else {
                        return Err(primary_err);
                    }
                }
            };

            let rpc_slot = resp
                .get("result")
                .and_then(|r| r.get("context"))
                .and_then(|c| c.get("slot"))
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let Some(arr) = resp
                .get("result")
                .and_then(|r| r.get("value"))
                .and_then(Value::as_array)
            else {
                continue;
            };
            let mut prefetched_batch: Vec<(String, String, Vec<u8>, u64, u64)> =
                Vec::with_capacity(chunk.len());
            for (pk, entry) in chunk.iter().zip(arr.iter()) {
                if entry.is_null() {
                    continue;
                }
                let owner = entry
                    .get("owner")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let lamports = entry
                    .get("lamports")
                    .and_then(Value::as_u64)
                    .unwrap_or(2_039_280);
                let b64_str = entry
                    .get("data")
                    .and_then(Value::as_array)
                    .and_then(|a| a.first())
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if let Ok(raw) = B64.decode(b64_str) {
                    prefetched_batch.push((
                        pk.to_string(),
                        owner.clone(),
                        raw.clone(),
                        rpc_slot,
                        lamports,
                    ));
                    map.insert(*pk, (owner, raw));
                }
            }
            if !prefetched_batch.is_empty() {
                if let Ok(mut cache) = self.prefetched_accounts.lock() {
                    const MAX_PREFETCH_CACHE: usize = 98_304;
                    let room = MAX_PREFETCH_CACHE.saturating_sub(cache.len());
                    if room > 0 {
                        cache.extend(prefetched_batch.into_iter().take(room));
                    }
                }
            }
        }
        Ok(map)
    }
}

#[derive(Default)]
struct RollingPoolStats {
    dex: Option<ExecutableDex>,
    non_hub_mint: Option<String>,
    vol_1h_usd: f64,
    vol_24h_usd: f64,
    swaps_30m: u32,
    signers: FxHashSet<String>,
    estimated_signers_1h: u32,
    max_swap_usd: f64,
    buys: u32,
    sells: u32,
    low_px: f64,
    high_px: f64,
    last_px: f64,
    avg_fee_ppm_override: u32,
    single_leg_cus: Vec<u32>,
    native_tvl_usd: f64,
    from_native_feed: bool,
    from_geyser_live: bool,
    matched_pumpswap_mint: bool,
    geyser_updates: u32,
    has_dexscreener_txns: bool,
}

#[derive(Clone)]
struct NativePoolHint {
    pool_pk: Pubkey,
    dex_hint: Option<ExecutableDex>,
    mint_a: String,
    mint_b: String,
    tvl_usd: f64,
    price: f64,
    vol_1h_usd: f64,
    vol_24h_usd: f64,
    swaps_30m: u32,
    avg_fee_ppm: u32,
    low_px: f64,
    high_px: f64,
}

fn json_as_f64(v: &Value) -> f64 {
    match v {
        Value::Number(n) => n.as_f64().unwrap_or(0.0),
        Value::String(s) => s.trim().parse::<f64>().unwrap_or(0.0),
        _ => 0.0,
    }
}

fn json_as_u32(v: &Value) -> u32 {
    match v {
        Value::Number(n) => n.as_u64().and_then(|x| u32::try_from(x).ok()).unwrap_or(0),
        Value::String(s) => s.trim().parse::<u32>().unwrap_or(0),
        _ => 0,
    }
}

async fn get_json_resilient(client: &reqwest::Client, url: &str) -> Option<Value> {
    for attempt in 0..2u8 {
        let resp = client
            .get(url)
            .header(reqwest::header::ACCEPT, "application/json")
            .send()
            .await
            .ok()?;
        if resp.status() == reqwest::StatusCode::TOO_MANY_REQUESTS && attempt == 0 {
            tokio::time::sleep(Duration::from_millis(1_200)).await;
            continue;
        }
        if !resp.status().is_success() {
            return None;
        }
        return resp.json::<Value>().await.ok();
    }
    None
}

fn merge_native_hint(map: &mut FxHashMap<Pubkey, NativePoolHint>, hint: NativePoolHint) {
    match map.get_mut(&hint.pool_pk) {
        Some(prev) => {
            if hint.tvl_usd > prev.tvl_usd {
                prev.tvl_usd = hint.tvl_usd;
            }
            if hint.vol_24h_usd > prev.vol_24h_usd {
                prev.vol_24h_usd = hint.vol_24h_usd;
                prev.vol_1h_usd = prev.vol_1h_usd.max(hint.vol_1h_usd);
            }
            if prev.price <= 0.0 && hint.price > 0.0 {
                prev.price = hint.price;
            }
            if prev.low_px <= 0.0 && hint.low_px > 0.0 {
                prev.low_px = hint.low_px;
            }
            if hint.high_px > prev.high_px {
                prev.high_px = hint.high_px;
            }
            prev.avg_fee_ppm = prev.avg_fee_ppm.max(hint.avg_fee_ppm);
        }
        None => {
            map.insert(hint.pool_pk, hint);
        }
    }
}

async fn fetch_raydium_v3_hints(client: &reqwest::Client) -> Vec<NativePoolHint> {
    let mut join_set = tokio::task::JoinSet::new();
    for (sort_field, max_pages) in [("volume24h", 8usize), ("liquidity", 12usize)] {
        for page in 1..=max_pages {
            let url = format!(
                "https://api-v3.raydium.io/pools/info/list?poolType=all&poolSortField={sort_field}&sortType=desc&pageSize=1000&page={page}"
            );
            let cl = client.clone();
            join_set.spawn(async move { get_json_resilient(&cl, &url).await });
        }
    }
    let mut by_pk: FxHashMap<Pubkey, NativePoolHint> = FxHashMap::default();
    while let Some(res) = join_set.join_next().await {
        let Ok(Some(v)) = res else {
            continue;
        };
        let Some(arr) = v
            .get("data")
            .and_then(|d| d.get("data"))
            .and_then(Value::as_array)
        else {
            continue;
        };
        for item in arr {
            let Ok(pool_pk) = item
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .parse::<Pubkey>()
            else {
                continue;
            };
            let dex_hint = item
                .get("programId")
                .and_then(Value::as_str)
                .and_then(ExecutableDex::from_program_id_str);
            let mint_a = item
                .get("mintA")
                .and_then(|m| m.get("address"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            let mint_b = item
                .get("mintB")
                .and_then(|m| m.get("address"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            let tvl_usd = item.get("tvl").map(json_as_f64).unwrap_or(0.0);
            let price = item.get("price").map(json_as_f64).unwrap_or(0.0);
            let day = item.get("day");
            let vol_24h_usd = day
                .and_then(|d| d.get("volume"))
                .map(json_as_f64)
                .unwrap_or(0.0);
            let low_px = day
                .and_then(|d| d.get("priceMin"))
                .map(json_as_f64)
                .unwrap_or(0.0);
            let high_px = day
                .and_then(|d| d.get("priceMax"))
                .map(json_as_f64)
                .unwrap_or(0.0);
            merge_native_hint(
                &mut by_pk,
                NativePoolHint {
                    pool_pk,
                    dex_hint,
                    mint_a,
                    mint_b,
                    tvl_usd,
                    price,
                    vol_1h_usd: vol_24h_usd / 24.0,
                    vol_24h_usd,
                    swaps_30m: 0,
                    avg_fee_ppm: 0,
                    low_px,
                    high_px,
                },
            );
        }
    }
    by_pk.into_values().collect()
}

fn parse_orca_v2_items(arr: &[Value], out: &mut Vec<NativePoolHint>) {
    for item in arr {
        let Ok(pool_pk) = item
            .get("address")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .parse::<Pubkey>()
        else {
            continue;
        };
        let mint_a = item
            .get("tokenMintA")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let mint_b = item
            .get("tokenMintB")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let tvl_usd = item.get("tvlUsdc").map(json_as_f64).unwrap_or(0.0);
        let price = item.get("price").map(json_as_f64).unwrap_or(0.0);
        let vol_24h_usd = item
            .get("stats")
            .and_then(|s| s.get("24h"))
            .and_then(|d| d.get("volume"))
            .map(json_as_f64)
            .unwrap_or(0.0);
        out.push(NativePoolHint {
            pool_pk,
            dex_hint: Some(ExecutableDex::OrcaWhirlpool),
            mint_a,
            mint_b,
            tvl_usd,
            price,
            vol_1h_usd: vol_24h_usd / 24.0,
            vol_24h_usd,
            swaps_30m: 0,
            avg_fee_ppm: 0,
            low_px: 0.0,
            high_px: 0.0,
        });
    }
}

async fn fetch_orca_v2_hints(client: &reqwest::Client) -> Vec<NativePoolHint> {
    let mut raw = Vec::new();
    for (sort_by, max_pages) in [("volume", 8usize), ("tvl", 12usize)] {
        let mut cursor: Option<String> = None;
        for _ in 0..max_pages {
            let url = match &cursor {
                Some(c) => format!(
                    "https://api.orca.so/v2/solana/pools?sortBy={sort_by}&sortDirection=desc&size=500&after={c}"
                ),
                None => format!(
                    "https://api.orca.so/v2/solana/pools?sortBy={sort_by}&sortDirection=desc&size=500"
                ),
            };
            let Some(v) = get_json_resilient(client, &url).await else {
                break;
            };
            if let Some(arr) = v.get("data").and_then(Value::as_array) {
                parse_orca_v2_items(arr, &mut raw);
            }
            cursor = v
                .get("meta")
                .and_then(|m| m.get("cursor"))
                .and_then(|c| c.get("next"))
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string);
            if cursor.is_none() {
                break;
            }
        }
    }
    let mut by_pk: FxHashMap<Pubkey, NativePoolHint> = FxHashMap::default();
    for h in raw {
        merge_native_hint(&mut by_pk, h);
    }
    by_pk.into_values().collect()
}

async fn fetch_meteora_dlmm_hints(client: &reqwest::Client) -> Vec<NativePoolHint> {
    let mut by_pk: FxHashMap<Pubkey, NativePoolHint> = FxHashMap::default();
    for sort_by in ["volume_24h:desc", "tvl:desc"] {
        for batch_start in [1usize, 6, 11, 16, 21, 26, 31, 36, 41] {
            let mut join_set = tokio::task::JoinSet::new();
            for page in batch_start..(batch_start + 5) {
                let url = format!(
                    "https://dlmm.datapi.meteora.ag/pools?page={page}&page_size=100&sort_by={sort_by}"
                );
                let cl = client.clone();
                join_set.spawn(async move { get_json_resilient(&cl, &url).await });
            }
            while let Some(res) = join_set.join_next().await {
                let Ok(Some(v)) = res else {
                    continue;
                };
                let Some(arr) = v.get("data").and_then(Value::as_array) else {
                    continue;
                };
                for item in arr {
                    let Ok(pool_pk) = item
                        .get("address")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .parse::<Pubkey>()
                    else {
                        continue;
                    };
                    let mint_a = item
                        .get("token_x")
                        .and_then(|m| m.get("address"))
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();
                    let mint_b = item
                        .get("token_y")
                        .and_then(|m| m.get("address"))
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();
                    let tvl_usd = item.get("tvl").map(json_as_f64).unwrap_or(0.0);
                    let price = item.get("current_price").map(json_as_f64).unwrap_or(0.0);
                    let vol = item.get("volume");
                    let vol_1h_usd = vol
                        .and_then(|d| d.get("1h"))
                        .map(json_as_f64)
                        .unwrap_or(0.0);
                    let vol_24h_usd = vol
                        .and_then(|d| d.get("24h"))
                        .map(json_as_f64)
                        .unwrap_or(0.0);
                    let dyn_fee_pct = item.get("dynamic_fee_pct").map(json_as_f64).unwrap_or(0.0);
                    let avg_fee_ppm = if dyn_fee_pct.is_finite() && dyn_fee_pct > 0.0 {
                        (dyn_fee_pct * 10_000.0).round() as u32
                    } else {
                        0
                    };
                    merge_native_hint(
                        &mut by_pk,
                        NativePoolHint {
                            pool_pk,
                            dex_hint: Some(ExecutableDex::MeteoraDlmm),
                            mint_a,
                            mint_b,
                            tvl_usd,
                            price,
                            vol_1h_usd,
                            vol_24h_usd,
                            swaps_30m: 0,
                            avg_fee_ppm,
                            low_px: 0.0,
                            high_px: 0.0,
                        },
                    );
                }
            }
        }
    }
    by_pk.into_values().collect()
}

async fn fetch_dexscreener_trending_solana_mints(client: &reqwest::Client) -> Vec<String> {
    let (boosts, profiles) = tokio::join!(
        get_json_resilient(client, "https://api.dexscreener.com/token-boosts/top/v1"),
        get_json_resilient(client, "https://api.dexscreener.com/token-profiles/latest/v1"),
    );
    let mut seen: FxHashSet<String> = FxHashSet::default();
    let mut out: Vec<String> = Vec::new();
    for payload in [boosts, profiles].into_iter().flatten() {
        let items = match payload {
            Value::Array(arr) => arr,
            Value::Object(mut obj) => obj
                .remove("data")
                .and_then(|v| v.as_array().cloned())
                .unwrap_or_default(),
            _ => Vec::new(),
        };
        for item in items {
            if item.get("chainId").and_then(Value::as_str) != Some("solana") {
                continue;
            }
            let Some(mint) = item.get("tokenAddress").and_then(Value::as_str) else {
                continue;
            };
            if mint.is_empty() || mint == WSOL_MINT_STR || mint == USDC_MINT_STR {
                continue;
            }
            if mint.parse::<Pubkey>().is_err() {
                continue;
            }
            if seen.insert(mint.to_string()) {
                out.push(mint.to_string());
                if out.len() >= 80 {
                    return out;
                }
            }
        }
    }
    out
}

async fn fetch_pumpswap_dexscreener_hints(
    client: &reqwest::Client,
) -> Vec<(NativePoolHint, u32, u32, u32)> {
    const QUERIES: [&str; 6] = [
        "https://api.dexscreener.com/latest/dex/search?q=pumpswap",
        "https://api.dexscreener.com/latest/dex/search?q=SOL%20pumpswap",
        "https://api.dexscreener.com/latest/dex/search?q=USDC%20pumpswap",
        "https://api.dexscreener.com/latest/dex/search?q=pump%20pumpswap",
        "https://api.dexscreener.com/latest/dex/search?q=pumpswap%20solana",
        "https://api.dexscreener.com/latest/dex/search?q=pump%20sol",
    ];
    let mut join_set = tokio::task::JoinSet::new();
    for url in QUERIES {
        let cl = client.clone();
        join_set.spawn(async move { get_json_resilient(&cl, url).await });
    }
    let mut by_pk: FxHashMap<Pubkey, (NativePoolHint, u32, u32, u32)> = FxHashMap::default();
    while let Some(res) = join_set.join_next().await {
        let Ok(Some(v)) = res else {
            continue;
        };
        let Some(pairs) = v.get("pairs").and_then(Value::as_array) else {
            continue;
        };
        for p in pairs {
            if p.get("chainId").and_then(Value::as_str) != Some("solana")
                || p.get("dexId").and_then(Value::as_str) != Some("pumpswap")
            {
                continue;
            }
            let base = p
                .get("baseToken")
                .and_then(|t| t.get("address"))
                .and_then(Value::as_str)
                .unwrap_or_default();
            let quote = p
                .get("quoteToken")
                .and_then(|t| t.get("address"))
                .and_then(Value::as_str)
                .unwrap_or_default();
            let base_hub = base == WSOL_MINT_STR || base == USDC_MINT_STR;
            let quote_hub = quote == WSOL_MINT_STR || quote == USDC_MINT_STR;
            if base_hub == quote_hub {
                continue;
            }
            let Ok(pool_pk) = p
                .get("pairAddress")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .parse::<Pubkey>()
            else {
                continue;
            };
            let tvl_usd = p
                .get("liquidity")
                .and_then(|l| l.get("usd"))
                .map(json_as_f64)
                .unwrap_or(0.0);
            let price = p.get("priceUsd").map(json_as_f64).unwrap_or(0.0);
            let vol = p.get("volume");
            let vol_1h_usd = vol.and_then(|d| d.get("h1")).map(json_as_f64).unwrap_or(0.0);
            let vol_24h_usd = vol.and_then(|d| d.get("h24")).map(json_as_f64).unwrap_or(0.0);
            let tx_h1 = p.get("txns").and_then(|t| t.get("h1"));
            let buys_h1 = tx_h1.and_then(|h| h.get("buys")).map(json_as_u32).unwrap_or(0);
            let sells_h1 = tx_h1.and_then(|h| h.get("sells")).map(json_as_u32).unwrap_or(0);
            let tx_m5 = p.get("txns").and_then(|t| t.get("m5"));
            let swaps_m5 = tx_m5
                .and_then(|h| h.get("buys"))
                .map(json_as_u32)
                .unwrap_or(0)
                .saturating_add(
                    tx_m5
                        .and_then(|h| h.get("sells"))
                        .map(json_as_u32)
                        .unwrap_or(0),
                );
            let hint = NativePoolHint {
                pool_pk,
                dex_hint: Some(ExecutableDex::PumpSwap),
                mint_a: base.to_string(),
                mint_b: quote.to_string(),
                tvl_usd,
                price,
                vol_1h_usd,
                vol_24h_usd,
                swaps_30m: ((buys_h1.saturating_add(sells_h1)) / 2).max(swaps_m5),
                avg_fee_ppm: 3_000,
                low_px: 0.0,
                high_px: 0.0,
            };
            by_pk
                .entry(pool_pk)
                .and_modify(|e| {
                    if vol_24h_usd > e.0.vol_24h_usd {
                        *e = (hint.clone(), buys_h1, sells_h1, swaps_m5);
                    }
                })
                .or_insert((hint, buys_h1, sells_h1, swaps_m5));
        }
    }
    // Supplement with GeckoTerminal top active PumpSwap pools (pages 1..=5 => up to 100 hot pools)
    // since DexScreener `/search` caps around ~30 overlapping pairs per query while PumpSwap carries
    // ~65%+ of Solana AMM swap flow.
    let mut gt_join = tokio::task::JoinSet::new();
    for page in 1u8..=5u8 {
        let cl = client.clone();
        let url = format!(
            "https://api.geckoterminal.com/api/v2/networks/solana/dexes/pumpswap/pools?page={page}"
        );
        gt_join.spawn(async move { get_json_resilient(&cl, &url).await });
    }
    while let Some(res) = gt_join.join_next().await {
        let Ok(Some(v)) = res else {
            continue;
        };
        let Some(items) = v.get("data").and_then(Value::as_array) else {
            continue;
        };
        for item in items {
            let Some(attrs) = item.get("attributes") else {
                continue;
            };
            let Ok(pool_pk) = attrs
                .get("address")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .parse::<Pubkey>()
            else {
                continue;
            };
            let rel = item.get("relationships");
            let base = rel
                .and_then(|r| r.get("base_token"))
                .and_then(|t| t.get("data"))
                .and_then(|d| d.get("id"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .strip_prefix("solana_")
                .unwrap_or_default();
            let quote = rel
                .and_then(|r| r.get("quote_token"))
                .and_then(|t| t.get("data"))
                .and_then(|d| d.get("id"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .strip_prefix("solana_")
                .unwrap_or_default();
            let base_hub = base == WSOL_MINT_STR || base == USDC_MINT_STR;
            let quote_hub = quote == WSOL_MINT_STR || quote == USDC_MINT_STR;
            if base.is_empty() || quote.is_empty() || base_hub == quote_hub {
                continue;
            }
            let tvl_usd = attrs
                .get("reserve_in_usd")
                .map(json_as_f64)
                .unwrap_or(0.0);
            let price = attrs
                .get("base_token_price_usd")
                .map(json_as_f64)
                .unwrap_or(0.0);
            let vol = attrs.get("volume_usd");
            let vol_1h_usd = vol.and_then(|d| d.get("h1")).map(json_as_f64).unwrap_or(0.0);
            let vol_24h_usd = vol
                .and_then(|d| d.get("h24"))
                .map(json_as_f64)
                .unwrap_or(0.0);
            let tx_h1 = attrs.get("transactions").and_then(|t| t.get("h1"));
            let buys_h1 = tx_h1
                .and_then(|h| h.get("buys"))
                .map(json_as_u32)
                .unwrap_or(0);
            let sells_h1 = tx_h1
                .and_then(|h| h.get("sells"))
                .map(json_as_u32)
                .unwrap_or(0);
            let tx_m5 = attrs.get("transactions").and_then(|t| t.get("m5"));
            let swaps_m5 = tx_m5
                .and_then(|h| h.get("buys"))
                .map(json_as_u32)
                .unwrap_or(0)
                .saturating_add(
                    tx_m5
                        .and_then(|h| h.get("sells"))
                        .map(json_as_u32)
                        .unwrap_or(0),
                );
            let hint = NativePoolHint {
                pool_pk,
                dex_hint: Some(ExecutableDex::PumpSwap),
                mint_a: base.to_string(),
                mint_b: quote.to_string(),
                tvl_usd,
                price,
                vol_1h_usd,
                vol_24h_usd,
                swaps_30m: ((buys_h1.saturating_add(sells_h1)) / 2).max(swaps_m5),
                avg_fee_ppm: 3_000,
                low_px: 0.0,
                high_px: 0.0,
            };
            by_pk
                .entry(pool_pk)
                .and_modify(|e| {
                    if vol_24h_usd > e.0.vol_24h_usd {
                        *e = (hint.clone(), buys_h1, sells_h1, swaps_m5);
                    }
                })
                .or_insert((hint, buys_h1, sells_h1, swaps_m5));
        }
    }
    by_pk.into_values().collect()
}

/// Stage 1C long-tail expansion width (mints queried on DexScreener `/token-pairs`).
/// Paced at 4 requests / 850 ms by `expand_dexscreener_token_pairs`.
pub const DEFAULT_STAGE1C_EXPAND_MINTS: usize = 600;
/// Fast-Boot Epoch-1 Stage-1C width (`4` batches of `4` = `2.55 s` max sleep instead of `126.65 s`)
/// so Epoch 1 publishes `> 1,100` pools in `< 12 s`, followed asynchronously by full `600`-mint Epoch 2.
pub const FAST_BOOT_STAGE1C_EXPAND_MINTS: usize = 16;

fn rank_expand_mints(
    mut ranked_mints: Vec<(String, u32, f64)>,
    pumpswap_priority_mints: &FxHashSet<String>,
    max: usize,
) -> Vec<String> {
    ranked_mints.sort_by(|a, b| {
        let a_ps = pumpswap_priority_mints.contains(&a.0);
        let b_ps = pumpswap_priority_mints.contains(&b.0);
        let a_need = (1..=3).contains(&a.1) && a.2 >= 1_000.0;
        let b_need = (1..=3).contains(&b.1) && b.2 >= 1_000.0;
        b_ps.cmp(&a_ps)
            .then_with(|| b_need.cmp(&a_need))
            .then_with(|| b.2.total_cmp(&a.2))
            .then_with(|| b.1.cmp(&a.1))
    });
    ranked_mints.into_iter().take(max).map(|x| x.0).collect()
}

async fn expand_dexscreener_token_pairs(
    client: &reqwest::Client,
    mints: &[String],
    dlmm_enabled: bool,
    stats_by_pool: &mut FxHashMap<Pubkey, RollingPoolStats>,
    pumpswap_priority_mints: &mut FxHashSet<String>,
) {
    for (idx, chunk) in mints.chunks(4).enumerate() {
        if idx > 0 {
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        let mut join_set = tokio::task::JoinSet::new();
        for m in chunk {
            let url = format!("https://api.dexscreener.com/token-pairs/v1/solana/{m}");
            let cl = client.clone();
            join_set.spawn(async move { get_json_resilient(&cl, &url).await });
        }
        while let Some(res) = join_set.join_next().await {
            let Ok(Some(Value::Array(pairs))) = res else {
                continue;
            };
            for p in pairs {
                let dex_id = p.get("dexId").and_then(Value::as_str).unwrap_or_default();
                let dex_fallback = match dex_id {
                    "pumpswap" => Some(ExecutableDex::PumpSwap),
                    "orca" => Some(ExecutableDex::OrcaWhirlpool),
                    "meteora" if !dlmm_enabled => continue,
                    "meteora" | "raydium" => None, // Resolved authoritatively from Stage-2 on-chain owner
                    _ => continue,
                };
                let base = p
                    .get("baseToken")
                    .and_then(|t| t.get("address"))
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let quote = p
                    .get("quoteToken")
                    .and_then(|t| t.get("address"))
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if base != WSOL_MINT_STR
                    && base != USDC_MINT_STR
                    && quote != WSOL_MINT_STR
                    && quote != USDC_MINT_STR
                {
                    continue;
                }
                let Ok(pool_pk) = p
                    .get("pairAddress")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .parse::<Pubkey>()
                else {
                    continue;
                };

                let h1_vol = p
                    .get("volume")
                    .and_then(|v| v.get("h1"))
                    .map(json_as_f64)
                    .unwrap_or(0.0);
                let h24_vol = p
                    .get("volume")
                    .and_then(|v| v.get("h24"))
                    .map(json_as_f64)
                    .unwrap_or(0.0);
                let tx_h1 = p.get("txns").and_then(|t| t.get("h1"));
                let buys_h1 = tx_h1.and_then(|h| h.get("buys")).map(json_as_u32).unwrap_or(0);
                let sells_h1 = tx_h1.and_then(|h| h.get("sells")).map(json_as_u32).unwrap_or(0);
                let tx_m5 = p.get("txns").and_then(|t| t.get("m5"));
                let buys_m5 = tx_m5.and_then(|h| h.get("buys")).map(json_as_u32).unwrap_or(0);
                let sells_m5 = tx_m5.and_then(|h| h.get("sells")).map(json_as_u32).unwrap_or(0);
                let px_usd = p.get("priceUsd").map(json_as_f64).unwrap_or(0.0);
                let liq_usd = p
                    .get("liquidity")
                    .and_then(|l| l.get("usd"))
                    .map(json_as_f64)
                    .unwrap_or(0.0);
                let pct_h1 = p
                    .get("priceChange")
                    .and_then(|c| c.get("h1"))
                    .map(json_as_f64)
                    .unwrap_or(0.0)
                    .abs()
                    / 100.0;

                let st = stats_by_pool.entry(pool_pk).or_default();
                st.has_dexscreener_txns = true;
                if liq_usd.is_finite() && liq_usd > 0.0 {
                    st.native_tvl_usd = st.native_tvl_usd.max(liq_usd);
                    if liq_usd >= 400.0 {
                        st.from_native_feed = true;
                    }
                }
                if st.dex.is_none() {
                    st.dex = dex_fallback;
                }
                if st.non_hub_mint.is_none() {
                    let base_is_hub = base == WSOL_MINT_STR || base == USDC_MINT_STR;
                    let quote_is_hub = quote == WSOL_MINT_STR || quote == USDC_MINT_STR;
                    if base_is_hub && !quote_is_hub && !quote.is_empty() {
                        st.non_hub_mint = Some(quote.to_string());
                    } else if quote_is_hub && !base_is_hub && !base.is_empty() {
                        st.non_hub_mint = Some(base.to_string());
                    }
                }
                if dex_fallback == Some(ExecutableDex::PumpSwap) {
                    if let Some(ref nh) = st.non_hub_mint {
                        pumpswap_priority_mints.insert(nh.clone());
                    }
                }
                st.vol_1h_usd = st.vol_1h_usd.max(h1_vol);
                st.vol_24h_usd = st.vol_24h_usd.max(h24_vol);
                st.buys = st.buys.max(buys_h1);
                st.sells = st.sells.max(sells_h1);
                let swaps_est = ((buys_h1.saturating_add(sells_h1)) / 2)
                    .max(buys_m5.saturating_add(sells_m5));
                st.swaps_30m = st.swaps_30m.max(swaps_est);
                if buys_h1 >= 1 && sells_h1 >= 1 {
                    let signers_est = buys_h1
                        .min(sells_h1)
                        .max(buys_h1.saturating_add(sells_h1) / 3);
                    st.estimated_signers_1h = st.estimated_signers_1h.max(signers_est);
                }
                let total_tx_h1 = buys_h1.saturating_add(sells_h1);
                if total_tx_h1 > 0 && h1_vol > 0.0 {
                    let est_max = (h1_vol / f64::from(total_tx_h1)) * 2.5;
                    if est_max.is_finite() {
                        st.max_swap_usd = st.max_swap_usd.max(est_max);
                    }
                }
                if px_usd.is_finite() && px_usd > 0.0 {
                    st.last_px = px_usd;
                    if st.low_px == 0.0 && pct_h1.is_finite() && pct_h1 > 0.0 {
                        let swing = (pct_h1 * 0.35).clamp(0.0005, 1.5);
                        st.low_px = px_usd;
                        st.high_px = px_usd * (1.0 + swing);
                    }
                }
            }
        }
    }
}

/// Extract canonical on-chain `(mint_a, mint_b, vault_a, vault_b, amm_config, active_tick_or_bin, spacing, base_fee_ppm)`
/// directly from raw pool account bytes so `CuratedPoolMeta` orientation matches `arb-quote-exact` 1:1!
pub fn decode_onchain_pool_topology(
    dex: ExecutableDex,
    d: &[u8],
) -> Option<(
    Pubkey,
    Pubkey,
    Pubkey,
    Pubkey,
    Option<Pubkey>,
    Option<i32>,
    Option<u16>,
    u32,
)> {
    let pk_at = |off: usize| -> Option<Pubkey> {
        let s = d.get(off..off + 32)?;
        let mut b = [0u8; 32];
        b.copy_from_slice(s);
        Some(Pubkey::from(b))
    };
    match dex {
        ExecutableDex::RaydiumV4 => {
            if d.len() < 752 {
                return None;
            }
            let num = u64::from_le_bytes(d[176..184].try_into().ok()?);
            let den = u64::from_le_bytes(d[184..192].try_into().ok()?).max(1);
            let fee_ppm = ((num as u128 * 1_000_000) / den as u128) as u32;
            Some((
                pk_at(400)?,
                pk_at(432)?,
                pk_at(336)?,
                pk_at(368)?,
                None,
                None,
                None,
                fee_ppm,
            ))
        }
        ExecutableDex::RaydiumCpmm => {
            if d.len() < 637 {
                return None;
            }
            Some((
                pk_at(168)?,
                pk_at(200)?,
                pk_at(72)?,
                pk_at(104)?,
                Some(pk_at(8)?),
                None,
                None,
                2_500,
            ))
        }
        ExecutableDex::RaydiumClmm => {
            if d.len() < 1544 {
                return None;
            }
            let spacing = u16::from_le_bytes(d[235..237].try_into().ok()?);
            let tick = i32::from_le_bytes(d[269..273].try_into().ok()?);
            Some((
                pk_at(73)?,
                pk_at(105)?,
                pk_at(137)?,
                pk_at(169)?,
                Some(pk_at(9)?),
                Some(tick),
                Some(spacing),
                2_500,
            ))
        }
        ExecutableDex::OrcaWhirlpool => {
            if d.len() < 653 {
                return None;
            }
            let spacing = u16::from_le_bytes(d[41..43].try_into().ok()?);
            let fee_ppm = u32::from(u16::from_le_bytes(d[45..47].try_into().ok()?));
            let tick = i32::from_le_bytes(d[81..85].try_into().ok()?);
            Some((
                pk_at(101)?,
                pk_at(181)?,
                pk_at(133)?,
                pk_at(213)?,
                None,
                Some(tick),
                Some(spacing),
                fee_ppm,
            ))
        }
        ExecutableDex::MeteoraDlmm => {
            if d.len() < 904 {
                return None;
            }
            let base_factor = u32::from(u16::from_le_bytes(d[8..10].try_into().ok()?));
            let active_id = i32::from_le_bytes(d[76..80].try_into().ok()?);
            let bin_step = u16::from_le_bytes(d[80..82].try_into().ok()?);
            // Meteora DLMM base fee in ppm: `base_factor * bin_step / 100`
            let fee_ppm = (base_factor.saturating_mul(u32::from(bin_step))) / 100;
            Some((
                pk_at(88)?,
                pk_at(120)?,
                pk_at(152)?,
                pk_at(184)?,
                None,
                Some(active_id),
                Some(bin_step),
                fee_ppm.max(100),
            ))
        }
        ExecutableDex::PumpSwap => {
            if d.len() < 211 || d[..8] != [0xf1, 0x9a, 0x6d, 0x04, 0x11, 0xb1, 0x6d, 0xbc] {
                return None;
            }
            Some((
                pk_at(43)?,
                pk_at(75)?,
                pk_at(139)?,
                pk_at(171)?,
                None,
                None,
                None,
                3_000,
            ))
        }
        _ => None,
    }
}

fn extract_non_hub_mint<'a>(mint_a: &'a str, mint_b: &'a str) -> Option<&'a str> {
    let a_hub = mint_a == WSOL_MINT_STR || mint_a == USDC_MINT_STR;
    let b_hub = mint_b == WSOL_MINT_STR || mint_b == USDC_MINT_STR;
    if a_hub && !b_hub && !mint_b.is_empty() {
        Some(mint_b)
    } else if b_hub && !a_hub && !mint_a.is_empty() {
        Some(mint_a)
    } else {
        None
    }
}

fn ingest_geyser_live_hints(
    geyser_live_pools: Option<&SharedGeyserDiscoveredPools>,
    enabled_dexes: &[ExecutableDex],
    now_unix: u64,
    stats_by_pool: &mut FxHashMap<Pubkey, RollingPoolStats>,
    mut candidate_mint_stats: Option<&mut FxHashMap<String, (u32, f64)>>,
    mut pumpswap_priority_mints: Option<&mut FxHashSet<String>>,
) {
    let Some(shared) = geyser_live_pools else {
        return;
    };
    let snapshot: Vec<GeyserDiscoveredPoolHint> = {
        let Ok(guard) = shared.read() else {
            return;
        };
        guard
            .values()
            .filter(|h| now_unix.saturating_sub(h.last_seen_unix) <= 1_800)
            .cloned()
            .collect()
    };
    for h in snapshot {
        if !enabled_dexes.is_empty() && !enabled_dexes.contains(&h.dex) {
            continue;
        }
        let Some(non_hub) = extract_non_hub_mint(&h.mint_a, &h.mint_b) else {
            continue;
        };
        if let Some(ref mut cms) = candidate_mint_stats {
            let e = cms.entry(non_hub.to_string()).or_insert((0, 0.0));
            e.0 = e.0.saturating_add(1);
            let proxy_vol = f64::from(h.observed_updates) * 150.0;
            if proxy_vol > e.1 {
                e.1 = proxy_vol;
            }
        }
        if h.dex == ExecutableDex::PumpSwap {
            if let Some(ref mut psm) = pumpswap_priority_mints {
                psm.insert(non_hub.to_string());
            }
        }
        let st = stats_by_pool.entry(h.pool_pk).or_default();
        st.from_native_feed = true;
        st.from_geyser_live = true;
        st.geyser_updates = st.geyser_updates.max(h.observed_updates);
        st.dex.get_or_insert(h.dex);
        if st.non_hub_mint.is_none() {
            st.non_hub_mint = Some(non_hub.to_string());
        }
    }
}

/// Cross-match already-fetched native Raydium v3 / Orca v2 pools against active PumpSwap mints
/// (zero extra HTTP calls) so stale low-TVL API hints for newly migrated PumpSwap tokens still
/// enter Stage-2 on-chain RPC vault verification as counterparties (confirmed one-way honeypots stay blocked).
fn promote_pumpswap_matched_native_pools(
    pumpswap_priority_mints: &FxHashSet<String>,
    enabled_dexes: &[ExecutableDex],
    stats_by_pool: &mut FxHashMap<Pubkey, RollingPoolStats>,
) -> usize {
    if pumpswap_priority_mints.is_empty() {
        return 0;
    }
    let mut promoted = 0usize;
    for st in stats_by_pool.values_mut() {
        if !st.from_native_feed || st.from_geyser_live || st.matched_pumpswap_mint {
            continue;
        }
        let dex_ok = enabled_dexes.is_empty() || st.dex.is_none_or(|d| enabled_dexes.contains(&d));
        if !dex_ok || st.dex == Some(ExecutableDex::PumpSwap) {
            continue;
        }
        let confirmed_one_way = st.has_dexscreener_txns
            && ((st.buys >= 5 && st.sells == 0) || (st.sells >= 5 && st.buys == 0));
        if confirmed_one_way {
            continue;
        }
        if let Some(ref nh) = st.non_hub_mint {
            if pumpswap_priority_mints.contains(nh) {
                st.matched_pumpswap_mint = true;
                promoted += 1;
            }
        }
    }
    promoted
}

fn is_rolling_pool_solvency_eligible(
    st: &RollingPoolStats,
    enabled_dexes: &[ExecutableDex],
) -> bool {
    let dex_ok = enabled_dexes.is_empty() || st.dex.is_none_or(|d| enabled_dexes.contains(&d));
    if !dex_ok {
        return false;
    }
    let confirmed_one_way = st.has_dexscreener_txns
        && ((st.buys >= 5 && st.sells == 0) || (st.sells >= 5 && st.buys == 0));
    if confirmed_one_way {
        return false;
    }
    (st.buys > 0 && st.sells > 0)
        || (st.from_native_feed && st.native_tvl_usd >= 400.0)
        || st.from_geyser_live
        || st.matched_pumpswap_mint
}

fn rolling_pool_score(st: &RollingPoolStats) -> f64 {
    let vol = if st.vol_24h_usd.is_finite() {
        st.vol_24h_usd
    } else {
        0.0
    };
    let tvl = if st.native_tvl_usd.is_finite() {
        st.native_tvl_usd
    } else {
        0.0
    };
    let ps_match_boost = if st.matched_pumpswap_mint { 250.0 } else { 0.0 };
    vol + tvl + f64::from(st.geyser_updates) * 50.0 + ps_match_boost
}

fn compute_native_fallback_activity(st: &RollingPoolStats, quote_usd: f64) -> (u32, u32, u32, f64, u32, u32) {
    let use_native_lower_bound = !st.has_dexscreener_txns
        && st.buys == 0
        && st.sells == 0
        && ((st.from_native_feed && (st.native_tvl_usd >= 400.0 || st.vol_24h_usd >= 50.0))
            || ((st.from_geyser_live || st.matched_pumpswap_mint) && quote_usd >= 200.0));
    let vol_1h = st.vol_1h_usd;
    let est_swaps_1h = if use_native_lower_bound {
        if (st.from_geyser_live || st.matched_pumpswap_mint) && vol_1h <= 0.0 {
            st.geyser_updates.clamp(6, 200)
        } else {
            ((vol_1h / 150.0).round() as u32).clamp(6, 200)
        }
    } else {
        0
    };
    let swaps_30m = if use_native_lower_bound {
        st.swaps_30m.max(est_swaps_1h / 2)
    } else {
        st.swaps_30m
    };
    let distinct_signers_1h = if use_native_lower_bound {
        (est_swaps_1h / 2).max(10)
    } else {
        (st.signers.len() as u32).max(st.estimated_signers_1h)
    };
    let max_single_swap_usd_1h = if use_native_lower_bound {
        st.max_swap_usd.max((vol_1h * 0.15).max(120.0))
    } else {
        st.max_swap_usd
    };
    let buy_count_1h = if use_native_lower_bound {
        est_swaps_1h / 2
    } else {
        st.buys
    };
    let sell_count_1h = if use_native_lower_bound {
        est_swaps_1h / 2
    } else {
        st.sells
    };
    (
        est_swaps_1h,
        swaps_30m,
        distinct_signers_1h,
        max_single_swap_usd_1h,
        buy_count_1h,
        sell_count_1h,
    )
}

#[async_trait]
impl PoolDiscoverySource for PinaxTokenApiSource {
    fn source_name(&self) -> &'static str {
        "thegraph_pinax_token_api_svm_hybrid"
    }

    async fn fetch_candidate_pools(&self) -> Result<Vec<RawDiscoveredPool>> {
        if let Ok(mut cache) = self.prefetched_accounts.lock() {
            cache.clear();
        }
        let now_unix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let cutoff_30m = now_unix.saturating_sub(1_800);

        let ray_enabled = self.enabled_dexes.is_empty()
            || self.enabled_dexes.iter().any(|d| {
                matches!(
                    d,
                    ExecutableDex::RaydiumV4
                        | ExecutableDex::RaydiumCpmm
                        | ExecutableDex::RaydiumClmm
                )
            });
        let orca_enabled = self.enabled_dexes.is_empty()
            || self.enabled_dexes.contains(&ExecutableDex::OrcaWhirlpool);
        let dlmm_enabled = self.enabled_dexes.is_empty()
            || self.enabled_dexes.contains(&ExecutableDex::MeteoraDlmm);
        let ps_enabled = self.enabled_dexes.is_empty()
            || self.enabled_dexes.contains(&ExecutableDex::PumpSwap);

        let (swaps, ray_hints, orca_hints, met_hints, ps_hints, trending_mints) = tokio::join!(
            self.fetch_recent_swaps_window(now_unix),
            async {
                if ray_enabled {
                    fetch_raydium_v3_hints(&self.client).await
                } else {
                    Vec::new()
                }
            },
            async {
                if orca_enabled {
                    fetch_orca_v2_hints(&self.client).await
                } else {
                    Vec::new()
                }
            },
            async {
                if dlmm_enabled {
                    fetch_meteora_dlmm_hints(&self.client).await
                } else {
                    Vec::new()
                }
            },
            async {
                if ps_enabled {
                    fetch_pumpswap_dexscreener_hints(&self.client).await
                } else {
                    Vec::new()
                }
            },
            fetch_dexscreener_trending_solana_mints(&self.client),
        );
        let swaps = swaps.unwrap_or_default();

        // Count swaps per signature so `empirical_leg_cu_p99` uses ONLY isolated single-swap txs
        // (`tx_swap_count == 1 && stack_height == 1`), preventing 8x multi-hop aggregator inflation!
        let mut tx_swap_counts: FxHashMap<&str, u16> = FxHashMap::default();
        for s in &swaps {
            *tx_swap_counts.entry(s.signature.as_str()).or_insert(0) += 1;
        }

        // Estimate live SOL/USD from canonical WSOL/USDC pools first, then Pinax WSOL<->USDC swaps.
        let mut sol_usd = self.fallback_sol_usd;
        for h in ray_hints
            .iter()
            .chain(orca_hints.iter())
            .chain(met_hints.iter())
        {
            if h.mint_a == WSOL_MINT_STR
                && h.mint_b == USDC_MINT_STR
                && h.tvl_usd >= 100_000.0
                && (20.0..=2_000.0).contains(&h.price)
            {
                sol_usd = h.price;
                break;
            }
        }
        for s in &swaps {
            if s.input_mint == WSOL_MINT_STR
                && s.output_mint == USDC_MINT_STR
                && s.input_value > 0.01
                && s.output_value > 0.5
            {
                let px = s.output_value / s.input_value;
                if (20.0..=2_000.0).contains(&px) {
                    sol_usd = px;
                    break;
                }
            }
        }

        let mut stats_by_pool: FxHashMap<Pubkey, RollingPoolStats> = FxHashMap::default();
        let mut candidate_mint_stats: FxHashMap<String, (u32, f64)> = FxHashMap::default();
        let mut pumpswap_priority_mints: FxHashSet<String> = FxHashSet::default();
        let mut record_mint_hint = |mint: &str, vol_24h: f64| {
            if mint.is_empty() || mint == WSOL_MINT_STR || mint == USDC_MINT_STR {
                return;
            }
            let e = candidate_mint_stats.entry(mint.to_string()).or_insert((0, 0.0));
            e.0 = e.0.saturating_add(1);
            if vol_24h.is_finite() && vol_24h > e.1 {
                e.1 = vol_24h;
            }
        };

        for s in &swaps {
            let Some(dex) = ExecutableDex::from_program_id_str(&s.program_id) else {
                continue;
            };
            if !dex.is_quoter_and_cpi_ready() {
                continue;
            }
            if !self.enabled_dexes.is_empty() && !self.enabled_dexes.contains(&dex) {
                continue;
            }
            let Ok(pool_pk) = s.amm_pool.parse::<Pubkey>() else {
                continue;
            };

            let in_is_wsol = s.input_mint == WSOL_MINT_STR;
            let in_is_usdc = s.input_mint == USDC_MINT_STR;
            let out_is_wsol = s.output_mint == WSOL_MINT_STR;
            let out_is_usdc = s.output_mint == USDC_MINT_STR;

            let (notional_usd, is_buy, tok_px_usd, non_hub) = if in_is_wsol || in_is_usdc {
                let in_raw = s.input_amount.parse::<u64>().unwrap_or(0);
                let usd = if in_is_wsol {
                    (in_raw as f64 / 1e9) * sol_usd
                } else {
                    in_raw as f64 / 1e6
                };
                let px = if s.output_value > 0.0 {
                    usd / s.output_value
                } else {
                    0.0
                };
                (usd, true, px, s.output_mint.as_str())
            } else if out_is_wsol || out_is_usdc {
                let out_raw = s.output_amount.parse::<u64>().unwrap_or(0);
                let usd = if out_is_wsol {
                    (out_raw as f64 / 1e9) * sol_usd
                } else {
                    out_raw as f64 / 1e6
                };
                let px = if s.input_value > 0.0 {
                    usd / s.input_value
                } else {
                    0.0
                };
                (usd, false, px, s.input_mint.as_str())
            } else {
                continue;
            };

            if !notional_usd.is_finite() || notional_usd <= 0.0 {
                continue;
            }
            record_mint_hint(non_hub, notional_usd * 24.0);
            if dex == ExecutableDex::PumpSwap
                && !non_hub.is_empty()
                && non_hub != WSOL_MINT_STR
                && non_hub != USDC_MINT_STR
            {
                pumpswap_priority_mints.insert(non_hub.to_string());
            }

            let st = stats_by_pool.entry(pool_pk).or_default();
            st.dex = Some(dex);
            if st.non_hub_mint.is_none()
                && !non_hub.is_empty()
                && non_hub != WSOL_MINT_STR
                && non_hub != USDC_MINT_STR
            {
                st.non_hub_mint = Some(non_hub.to_string());
            }
            st.vol_1h_usd += notional_usd;
            st.vol_24h_usd = st.vol_24h_usd.max(st.vol_1h_usd * 24.0);
            if s.timestamp >= cutoff_30m {
                st.swaps_30m = st.swaps_30m.saturating_add(1);
            }
            let actor = if !s.signer.is_empty() {
                &s.signer
            } else {
                &s.fee_payer
            };
            if !actor.is_empty() {
                st.signers.insert(actor.clone());
            }
            if notional_usd > st.max_swap_usd {
                st.max_swap_usd = notional_usd;
            }
            if is_buy {
                st.buys = st.buys.saturating_add(1);
            } else {
                st.sells = st.sells.saturating_add(1);
            }
            if tok_px_usd.is_finite() && tok_px_usd > 0.0 {
                if st.low_px == 0.0 || tok_px_usd < st.low_px {
                    st.low_px = tok_px_usd;
                }
                if tok_px_usd > st.high_px {
                    st.high_px = tok_px_usd;
                }
                st.last_px = tok_px_usd;
            }
            if tx_swap_counts.get(s.signature.as_str()).copied() == Some(1)
                && s.stack_height == 1
                && s.compute_units_consumed > 5_000
                && s.compute_units_consumed <= 350_000
            {
                st.single_leg_cus.push(s.compute_units_consumed as u32);
            }
        }

        // Merge Stage-1B native DEX pools (`Raydium v3`, `Orca v2`, `Meteora DLMM`).
        for h in ray_hints
            .into_iter()
            .chain(orca_hints.into_iter())
            .chain(met_hints.into_iter())
        {
            if !self.enabled_dexes.is_empty()
                && h.dex_hint.is_some_and(|d| !self.enabled_dexes.contains(&d))
            {
                continue;
            }
            let a_hub = h.mint_a == WSOL_MINT_STR || h.mint_a == USDC_MINT_STR;
            let b_hub = h.mint_b == WSOL_MINT_STR || h.mint_b == USDC_MINT_STR;
            if a_hub && !b_hub {
                if (400.0..=500_000_000.0).contains(&h.tvl_usd) || h.vol_24h_usd >= 300.0 {
                    record_mint_hint(&h.mint_b, h.vol_24h_usd);
                }
            } else if b_hub && !a_hub {
                if (400.0..=500_000_000.0).contains(&h.tvl_usd) || h.vol_24h_usd >= 300.0 {
                    record_mint_hint(&h.mint_a, h.vol_24h_usd);
                }
            }
            let st = stats_by_pool.entry(h.pool_pk).or_default();
            st.from_native_feed = true;
            if h.tvl_usd.is_finite() {
                st.native_tvl_usd = st.native_tvl_usd.max(h.tvl_usd);
            }
            if st.dex.is_none() {
                st.dex = h.dex_hint;
            }
            if st.non_hub_mint.is_none() {
                if a_hub && !b_hub && !h.mint_b.is_empty() {
                    st.non_hub_mint = Some(h.mint_b.clone());
                } else if b_hub && !a_hub && !h.mint_a.is_empty() {
                    st.non_hub_mint = Some(h.mint_a.clone());
                }
            }
            st.vol_1h_usd = st.vol_1h_usd.max(h.vol_1h_usd);
            st.vol_24h_usd = st.vol_24h_usd.max(h.vol_24h_usd);
            st.swaps_30m = st.swaps_30m.max(h.swaps_30m);
            st.avg_fee_ppm_override = st.avg_fee_ppm_override.max(h.avg_fee_ppm);
            if h.low_px > 0.0 && st.low_px == 0.0 {
                st.low_px = h.low_px;
            }
            if h.high_px > st.high_px {
                st.high_px = h.high_px;
            }
            if h.price > 0.0 && st.last_px == 0.0 {
                st.last_px = h.price;
            }
        }

        // Merge Stage-1B2 dedicated PumpSwap AMM hints (`dexId == "pumpswap"`).
        for (h, buys_h1, sells_h1, swaps_m5) in ps_hints {
            let a_hub = h.mint_a == WSOL_MINT_STR || h.mint_a == USDC_MINT_STR;
            let b_hub = h.mint_b == WSOL_MINT_STR || h.mint_b == USDC_MINT_STR;
            let non_hub = if a_hub && !b_hub && !h.mint_b.is_empty() {
                Some(h.mint_b.as_str())
            } else if b_hub && !a_hub && !h.mint_a.is_empty() {
                Some(h.mint_a.as_str())
            } else {
                None
            };
            if let Some(nh) = non_hub {
                if (400.0..=500_000_000.0).contains(&h.tvl_usd) || h.vol_24h_usd >= 300.0 {
                    record_mint_hint(nh, h.vol_24h_usd);
                    pumpswap_priority_mints.insert(nh.to_string());
                }
            }
            let st = stats_by_pool.entry(h.pool_pk).or_default();
            st.from_native_feed = true;
            st.has_dexscreener_txns = true;
            st.dex = Some(ExecutableDex::PumpSwap);
            if st.non_hub_mint.is_none() {
                st.non_hub_mint = non_hub.map(ToString::to_string);
            }
            if h.tvl_usd.is_finite() {
                st.native_tvl_usd = st.native_tvl_usd.max(h.tvl_usd);
            }
            st.vol_1h_usd = st.vol_1h_usd.max(h.vol_1h_usd);
            st.vol_24h_usd = st.vol_24h_usd.max(h.vol_24h_usd);
            st.buys = st.buys.max(buys_h1);
            st.sells = st.sells.max(sells_h1);
            st.swaps_30m = st.swaps_30m.max(h.swaps_30m).max(swaps_m5);
            if buys_h1 >= 1 && sells_h1 >= 1 {
                let signers_est = buys_h1
                    .min(sells_h1)
                    .max(buys_h1.saturating_add(sells_h1) / 3);
                st.estimated_signers_1h = st.estimated_signers_1h.max(signers_est);
            }
            let total_tx_h1 = buys_h1.saturating_add(sells_h1);
            if total_tx_h1 > 0 && h.vol_1h_usd > 0.0 {
                let est_max = (h.vol_1h_usd / f64::from(total_tx_h1)) * 2.5;
                if est_max.is_finite() {
                    st.max_swap_usd = st.max_swap_usd.max(est_max);
                }
            }
            if h.price > 0.0 && st.last_px == 0.0 {
                st.last_px = h.price;
            }
        }

        for m in trending_mints {
            record_mint_hint(&m, 5_000.0);
        }

        ingest_geyser_live_hints(
            self.geyser_live_pools.as_ref(),
            &self.enabled_dexes,
            now_unix,
            &mut stats_by_pool,
            Some(&mut candidate_mint_stats),
            Some(&mut pumpswap_priority_mints),
        );
        let ps_cross_matched_pre = promote_pumpswap_matched_native_pools(
            &pumpswap_priority_mints,
            &self.enabled_dexes,
            &mut stats_by_pool,
        );

        // Stage 1C: Expand top candidate Long-Tail mints via DexScreener `/token-pairs/v1/solana/{mint}`
        // so single/dual-pool mints across enabled DEXes get counterparties & 1h txns.
        let ranked_mints: Vec<(String, u32, f64)> = candidate_mint_stats
            .into_iter()
            .map(|(m, (cnt, vol))| (m, cnt, vol))
            .collect();
        let is_first_boot_epoch = !self
            .fast_boot_epoch_done
            .swap(true, std::sync::atomic::Ordering::AcqRel);
        let eff_expand_max = if is_first_boot_epoch {
            self.expand_mints_max.min(FAST_BOOT_STAGE1C_EXPAND_MINTS)
        } else {
            self.expand_mints_max
        };
        let expand_mints =
            rank_expand_mints(ranked_mints, &pumpswap_priority_mints, eff_expand_max);
        expand_dexscreener_token_pairs(
            &self.client,
            &expand_mints,
            dlmm_enabled,
            &mut stats_by_pool,
            &mut pumpswap_priority_mints,
        )
        .await;

        let now_after_expand = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        ingest_geyser_live_hints(
            self.geyser_live_pools.as_ref(),
            &self.enabled_dexes,
            now_after_expand,
            &mut stats_by_pool,
            None,
            Some(&mut pumpswap_priority_mints),
        );
        let ps_cross_matched_post = promote_pumpswap_matched_native_pools(
            &pumpswap_priority_mints,
            &self.enabled_dexes,
            &mut stats_by_pool,
        );
        if ps_cross_matched_pre + ps_cross_matched_post > 0 {
            tracing::debug!(
                ps_mints = pumpswap_priority_mints.len(),
                promoted = ps_cross_matched_pre + ps_cross_matched_post,
                dlmm_enabled,
                "[CURATOR] Cross-matched PumpSwap mints against native Raydium/Orca hints"
            );
        }

        // Always include canonical Mainnet WSOL/USDC bridge pools so 3-hop cycles resolve!
        for &(pk_str, dex) in CANONICAL_WSOL_USDC_BRIDGE_POOLS {
            if let Ok(pk) = pk_str.parse::<Pubkey>() {
                let st = stats_by_pool.entry(pk).or_default();
                st.dex.get_or_insert(dex);
            }
        }

        let Some(ref rpc_url) = self.rpc_url else {
            return Ok(Vec::new());
        };

        // Stage 2: Mint-level activity + counterparty Stage-2 eligibility.
        // A mint is eligible if >= 2 solvent pools exist (at least one showing active volume /
        // two-way trades) and zero-sell / zero-buy confirmed one-way honeypots are excluded.
        let bridge_set: FxHashSet<Pubkey> = CANONICAL_WSOL_USDC_BRIDGE_POOLS
            .iter()
            .filter_map(|&(s, _)| s.parse::<Pubkey>().ok())
            .collect();
        let is_solvency_eligible =
            |st: &RollingPoolStats| -> bool { is_rolling_pool_solvency_eligible(st, &self.enabled_dexes) };
        #[derive(Default)]
        struct MintActivitySummary {
            pool_count: usize,
            max_vol_24h: f64,
        }
        let mut mint_summaries: FxHashMap<&str, MintActivitySummary> = FxHashMap::default();
        for st in stats_by_pool.values() {
            if !is_solvency_eligible(st) {
                continue;
            }
            let Some(ref nh) = st.non_hub_mint else {
                continue;
            };
            let entry = mint_summaries.entry(nh.as_str()).or_default();
            entry.pool_count += 1;
            let eff_vol = st.vol_24h_usd.max(f64::from(st.geyser_updates) * 50.0);
            if eff_vol.is_finite() && eff_vol > entry.max_vol_24h {
                entry.max_vol_24h = eff_vol;
            }
        }
        let mut per_mint_pools: FxHashMap<String, Vec<(f64, Pubkey)>> = FxHashMap::default();
        let mut bridge_or_unkeyed: Vec<(bool, f64, Pubkey)> = Vec::new();
        for (&pk, st) in &stats_by_pool {
            let dex_ok = self.enabled_dexes.is_empty()
                || st.dex.is_none_or(|d| self.enabled_dexes.contains(&d));
            if !dex_ok {
                continue;
            }
            if bridge_set.contains(&pk) {
                bridge_or_unkeyed.push((true, f64::MAX, pk));
                continue;
            }
            if !is_solvency_eligible(st) {
                continue;
            }
            let score = rolling_pool_score(st);
            match st.non_hub_mint.as_deref() {
                Some(m) => {
                    let ok = mint_summaries.get(m).is_some_and(|s| s.pool_count >= 2);
                    if ok {
                        per_mint_pools.entry(m.to_string()).or_default().push((score, pk));
                    }
                }
                None => {
                    if st.buys > 0 && st.sells > 0 {
                        bridge_or_unkeyed.push((false, score, pk));
                    }
                }
            }
        }
        let mut ranked_groups: Vec<(f64, Vec<Pubkey>)> = Vec::with_capacity(per_mint_pools.len());
        for (mint_str, mut plist) in per_mint_pools {
            plist.sort_by(|a, b| b.0.total_cmp(&a.0));
            let m_vol = mint_summaries
                .get(mint_str.as_str())
                .map_or(0.0, |s| s.max_vol_24h);
            let pks: Vec<Pubkey> = plist.into_iter().take(16).map(|(_, pk)| pk).collect();
            ranked_groups.push((m_vol, pks));
        }
        ranked_groups.sort_by(|a, b| b.0.total_cmp(&a.0));
        bridge_or_unkeyed.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.total_cmp(&a.1)));

        let max_candidates = self.max_candidates.saturating_mul(3).max(24_576).min(32_768);
        let mut pool_pks: Vec<Pubkey> = Vec::with_capacity(max_candidates);
        for (_, _, pk) in bridge_or_unkeyed {
            if pool_pks.len() >= max_candidates {
                break;
            }
            pool_pks.push(pk);
        }
        for (_, pks) in ranked_groups {
            if pool_pks.len() >= max_candidates {
                break;
            }
            for pk in pks {
                if pool_pks.len() >= max_candidates {
                    break;
                }
                pool_pks.push(pk);
            }
        }
        let pool_accts = self.rpc_get_multiple_accounts(rpc_url, &pool_pks).await?;

        let wsol_pk: Pubkey = WSOL_MINT_STR.parse()?;
        let usdc_pk: Pubkey = USDC_MINT_STR.parse()?;

        let mut aux_keys: Vec<Pubkey> = Vec::with_capacity(pool_accts.len() * 4);
        let mut decoded_topos = FxHashMap::default();
        for (&pool_pk, (owner, raw)) in &pool_accts {
            let Some(dex) = ExecutableDex::from_program_id_str(owner)
                .filter(|d| d.is_quoter_and_cpi_ready())
                .or_else(|| stats_by_pool.get(&pool_pk).and_then(|s| s.dex))
            else {
                continue;
            };
            if let Some(topo) = decode_onchain_pool_topology(dex, raw) {
                aux_keys.extend(collect_stage2_aux_keys_for_pool(&topo, wsol_pk, usdc_pk));
                let ext_pk = match dex {
                    ExecutableDex::RaydiumClmm => {
                        arb_quote_exact::pda::clmm_bitmap_extension(&pool_pk.to_bytes())
                            .map(Pubkey::from)
                    }
                    ExecutableDex::MeteoraDlmm => {
                        arb_quote_exact::pda::dlmm_bitmap_extension(&pool_pk.to_bytes())
                            .map(Pubkey::from)
                    }
                    _ => None,
                };
                if let Some(epk) = ext_pk {
                    aux_keys.push(epk);
                }
                decoded_topos.insert(pool_pk, (dex, topo, ext_pk));
            }
        }
        aux_keys.sort_unstable();
        aux_keys.dedup();
        let aux_accts = self.rpc_get_multiple_accounts(rpc_url, &aux_keys).await?;

        let spl_prog: Pubkey = crate::token2022_shield::SPL_TOKEN_PROGRAM_STR.parse()?;
        // Build a mint-level verified USD price map from Stage-1 swap/API prices and
        // verified constant-product vault ratios (`quote_usd >= 200.0 && base_amount_ui > 0.0`)
        // so asymmetric CLMM/Whirlpool pools with verified base reserves are valued accurately.
        let mut verified_price_by_mint: FxHashMap<Pubkey, f64> = FxHashMap::default();
        for (
            pool_pk,
            (dex, (ma, mb, va, vb, _amm_cfg, _active_tb, _spacing, _base_fee_fallback), _ext_pk),
        ) in &decoded_topos
        {
            let va_amt = aux_accts
                .get(va)
                .and_then(|(_, b)| b.get(64..72))
                .and_then(|s| s.try_into().ok())
                .map(u64::from_le_bytes)
                .unwrap_or(0);
            let vb_amt = aux_accts
                .get(vb)
                .and_then(|(_, b)| b.get(64..72))
                .and_then(|s| s.try_into().ok())
                .map(u64::from_le_bytes)
                .unwrap_or(0);
            let dec_of = |m: Pubkey| -> Option<u8> {
                if m == wsol_pk {
                    return Some(9);
                }
                if m == usdc_pk {
                    return Some(6);
                }
                let (_, raw) = aux_accts.get(&m)?;
                (raw.len() >= 82).then(|| raw[44])
            };
            let (non_hub_mint, quote_usd, base_raw, base_dec_opt) = if *ma == wsol_pk {
                (*mb, (va_amt as f64 / 1e9) * sol_usd, vb_amt, dec_of(*mb))
            } else if *ma == usdc_pk {
                (*mb, va_amt as f64 / 1e6, vb_amt, dec_of(*mb))
            } else if *mb == wsol_pk {
                (*ma, (vb_amt as f64 / 1e9) * sol_usd, va_amt, dec_of(*ma))
            } else if *mb == usdc_pk {
                (*ma, vb_amt as f64 / 1e6, va_amt, dec_of(*ma))
            } else {
                continue;
            };
            if non_hub_mint == wsol_pk || non_hub_mint == usdc_pk {
                continue;
            }
            if let Some(st) = stats_by_pool.get(pool_pk) {
                if st.last_px.is_finite() && st.last_px > 0.0 {
                    verified_price_by_mint.entry(non_hub_mint).or_insert(st.last_px);
                    continue;
                }
            }
            if dex.is_constant_product() && quote_usd >= 200.0 && base_raw > 0 {
                if let Some(dec) = base_dec_opt {
                    let base_ui = base_raw as f64 / 10f64.powi(i32::from(dec));
                    if base_ui.is_finite() && base_ui > 0.0 {
                        let px = quote_usd / base_ui;
                        if px.is_finite() && px > 0.0 {
                            verified_price_by_mint.entry(non_hub_mint).or_insert(px);
                        }
                    }
                }
            }
        }

        let mut out = Vec::with_capacity(decoded_topos.len());

        for (pool_pk, (dex, (ma, mb, va, vb, amm_cfg, active_tb, spacing, base_fee_fallback), ext_pk)) in
            decoded_topos
        {
            let ext_bytes_opt = ext_pk
                .and_then(|k| aux_accts.get(&k))
                .map(|(_, b)| b.as_slice());
            let non_contig = extract_non_contiguous_bitmap_array_indices_with_ext(
                dex,
                pool_accts
                    .get(&pool_pk)
                    .map(|(_, b)| b.as_slice())
                    .unwrap_or(&[]),
                ext_bytes_opt,
                active_tb,
                spacing,
                6,
            );
            let fee_ppm = amm_cfg
                .and_then(|ck| aux_accts.get(&ck))
                .and_then(|(_, b)| extract_amm_config_fee_ppm(dex, b))
                .unwrap_or(base_fee_fallback);
            let Some(st) = stats_by_pool.get(&pool_pk) else {
                continue;
            };
            let va_amt = aux_accts
                .get(&va)
                .and_then(|(_, b)| b.get(64..72))
                .and_then(|s| s.try_into().ok())
                .map(u64::from_le_bytes)
                .unwrap_or(0);
            let vb_amt = aux_accts
                .get(&vb)
                .and_then(|(_, b)| b.get(64..72))
                .and_then(|s| s.try_into().ok())
                .map(u64::from_le_bytes)
                .unwrap_or(0);

            let mint_meta = |m: Pubkey| -> Option<(Pubkey, u8, Option<(String, Vec<u8>)>)> {
                if m == wsol_pk {
                    return Some((spl_prog, 9, None));
                }
                if m == usdc_pk {
                    return Some((spl_prog, 6, None));
                }
                let (owner_str, raw) = aux_accts.get(&m)?;
                if raw.len() < 82 {
                    return None;
                }
                let prog_pk = owner_str.parse::<Pubkey>().ok()?;
                Some((prog_pk, raw[44], Some((owner_str.clone(), raw.clone()))))
            };

            let (Some((pa, dec_a, raw_a)), Some((pb, dec_b, raw_b))) =
                (mint_meta(ma), mint_meta(mb))
            else {
                continue;
            };

            let (quote_usd, base_amount_ui, non_hub_pk) = if ma == wsol_pk {
                (
                    (va_amt as f64 / 1e9) * sol_usd,
                    vb_amt as f64 / 10f64.powi(i32::from(dec_b)),
                    mb,
                )
            } else if ma == usdc_pk {
                (
                    va_amt as f64 / 1e6,
                    vb_amt as f64 / 10f64.powi(i32::from(dec_b)),
                    mb,
                )
            } else if mb == wsol_pk {
                (
                    (vb_amt as f64 / 1e9) * sol_usd,
                    va_amt as f64 / 10f64.powi(i32::from(dec_a)),
                    ma,
                )
            } else if mb == usdc_pk {
                (
                    vb_amt as f64 / 1e6,
                    va_amt as f64 / 10f64.powi(i32::from(dec_a)),
                    ma,
                )
            } else {
                continue;
            };

            let verified_px = if st.last_px.is_finite() && st.last_px > 0.0 {
                Some(st.last_px)
            } else {
                verified_price_by_mint.get(&non_hub_pk).copied()
            };
            let tvl_usd = compute_stage2_pool_tvl_usd(
                quote_usd,
                base_amount_ui,
                verified_px,
                st.native_tvl_usd,
            );
            let active_band = if dex.is_constant_product() {
                tvl_usd
            } else {
                (quote_usd * 0.65).max(st.native_tvl_usd * 0.25)
            };
            let vol_ohlc = if st.low_px > 0.0 && st.high_px >= st.low_px {
                ((st.high_px - st.low_px) / st.low_px).clamp(0.0005, 2.0)
            } else {
                0.005
            };

            let mut cus = st.single_leg_cus.clone();
            cus.sort_unstable();
            let cu_p99 = if cus.is_empty() {
                dex.default_leg_cu_p99()
            } else {
                cus[((cus.len() - 1) * 99) / 100]
            };

            let (
                _est_swaps_1h,
                swaps_30m,
                distinct_signers_1h,
                max_single_swap_usd_1h,
                buy_count_1h,
                sell_count_1h,
            ) = compute_native_fallback_activity(st, quote_usd);

            out.push(RawDiscoveredPool {
                pool_pk,
                dex,
                token_a_mint: ma,
                token_b_mint: mb,
                token_a_program: pa,
                token_b_program: pb,
                decimals_a: dec_a,
                decimals_b: dec_b,
                vault_a: Some(va),
                vault_b: Some(vb),
                amm_config: amm_cfg,
                tvl_usd,
                quote_reserve_usd: quote_usd,
                active_band_2pct_liquidity_usd: active_band,
                volume_24h_usd: st.vol_24h_usd.max(st.vol_1h_usd * 24.0),
                volume_1h_usd: st.vol_1h_usd,
                swaps_30m,
                distinct_signers_1h,
                max_single_swap_usd_1h,
                buy_count_1h,
                sell_count_1h,
                base_fee_ppm: fee_ppm,
                avg_total_fee_ppm_1h: fee_ppm.max(st.avg_fee_ppm_override),
                intra_slot_volatility_ohlc: vol_ohlc,
                implied_token_price_usd: st.last_px,
                active_tick_or_bin: active_tb,
                tick_or_bin_spacing: spacing,
                empirical_leg_cu_p99: cu_p99,
                non_hub_mint_raw_account: raw_a.or(raw_b),
                non_contiguous_array_indices: non_contig,
            });
        }

        Ok(out)
    }
}

/// Deterministic in-memory discovery source for unit tests & cold-start snapshot loading.
pub struct StaticDiscoverySource {
    pub pools: Vec<RawDiscoveredPool>,
}

#[async_trait]
impl PoolDiscoverySource for StaticDiscoverySource {
    fn source_name(&self) -> &'static str {
        "static_memory_source"
    }

    async fn fetch_candidate_pools(&self) -> Result<Vec<RawDiscoveredPool>> {
        Ok(self.pools.clone())
    }
}

#[cfg(test)]
mod v37_expand_tests {
    use super::*;

    #[test]
    fn v37_rank_expand_mints_caps_at_max_and_puts_pumpswap_priority_first() {
        let mut stats: Vec<(String, u32, f64)> =
            (0..700).map(|i| (format!("mint{i:04}"), 2, 1_000.0 + f64::from(i))).collect();
        stats.push(("ps_priority".to_string(), 9, 1.0));
        let mut prio: FxHashSet<String> = FxHashSet::default();
        prio.insert("ps_priority".to_string());

        let out = rank_expand_mints(stats.clone(), &prio, DEFAULT_STAGE1C_EXPAND_MINTS);
        assert_eq!(DEFAULT_STAGE1C_EXPAND_MINTS, 600);
        assert_eq!(out.len(), 600);
        assert_eq!(out[0], "ps_priority");
        // Highest-volume "needy" mint (1..=3 pools, vol >= 1000) follows.
        assert_eq!(out[1], "mint0699");

        assert_eq!(rank_expand_mints(stats, &prio, 160).len(), 160);
    }

    #[test]
    fn lot4_red_amm_config_fee_and_aux_keys() {
        let wsol = Pubkey::new_unique();
        let usdc = Pubkey::new_unique();
        let ma = Pubkey::new_unique();
        let va = Pubkey::new_unique();
        let vb = Pubkey::new_unique();
        let cfg_pk = Pubkey::new_unique();

        let keys = collect_stage2_aux_keys_for_pool(
            &(ma, usdc, va, vb, Some(cfg_pk), None, None, 2_500),
            wsol,
            usdc,
        );
        assert!(
            keys.contains(&cfg_pk),
            "Stage-2 aux_keys must fetch AmmConfig pubkey when present"
        );

        let mut cpmm_cfg = vec![0u8; 236];
        cpmm_cfg[12..20].copy_from_slice(&1_000u64.to_le_bytes());
        assert_eq!(
            extract_amm_config_fee_ppm(ExecutableDex::RaydiumCpmm, &cpmm_cfg),
            Some(1_000)
        );

        let mut clmm_cfg = vec![0u8; 116];
        clmm_cfg[arb_quote_exact::raydium_clmm::off::CFG_TRADE_FEE_RATE
            ..arb_quote_exact::raydium_clmm::off::CFG_TRADE_FEE_RATE + 4]
            .copy_from_slice(&100u32.to_le_bytes());
        assert_eq!(
            extract_amm_config_fee_ppm(ExecutableDex::RaydiumClmm, &clmm_cfg),
            Some(100)
        );

        // Non-contiguous bitmap extraction beyond ±1 contiguous arrays on CLMM & DLMM
        let mut clmm_pool = vec![0u8; 1544];
        clmm_pool[235..237].copy_from_slice(&10u16.to_le_bytes());
        clmm_pool[269..273].copy_from_slice(&0i32.to_le_bytes());
        // slot idx = 300 -> start tick = 300 * 600 = 180_000; bit pos = 300 + 512 = 812 -> word 12, bit 44
        let bit_pos = 300usize + 512;
        clmm_pool[arb_quote_exact::raydium_clmm::off::TICK_ARRAY_BITMAP + 8 * (bit_pos / 64)
            ..arb_quote_exact::raydium_clmm::off::TICK_ARRAY_BITMAP + 8 * (bit_pos / 64) + 8]
            .copy_from_slice(&(1u64 << (bit_pos % 64)).to_le_bytes());
        let clmm_non_contig = extract_non_contiguous_bitmap_array_indices(
            ExecutableDex::RaydiumClmm,
            &clmm_pool,
            Some(0),
            Some(10),
            3,
        );
        assert!(
            clmm_non_contig.contains(&180_000),
            "CLMM bitmap extraction must surface start tick 180_000, got {clmm_non_contig:?}"
        );
    }
}

/// Compute Stage-2 pool TVL in USD:
/// - Rejects dust quote reserves (`quote_usd < 200.0`) conservatively (`quote_usd * 2.0 < 400.0`).
/// - When `quote_usd >= 200.0` and a finite positive `verified_base_price_usd` is known, computes
///   `base_amount_ui * verified_px + quote_usd` (avoiding false drops of valid asymmetric CLMM pools),
///   bounded below by any finite `native_tvl_usd`.
/// - Falls back to `(quote_usd * 2.0).max(native_tvl_usd)` when base price is unverified/non-finite.
pub fn compute_stage2_pool_tvl_usd(
    quote_usd: f64,
    base_amount_ui: f64,
    verified_base_price_usd: Option<f64>,
    native_tvl_usd: f64,
) -> f64 {
    if !quote_usd.is_finite() || quote_usd < 0.0 {
        return 0.0;
    }
    if quote_usd < 200.0 {
        return quote_usd * 2.0;
    }
    let clean_native = if native_tvl_usd.is_finite() && native_tvl_usd > 0.0 {
        native_tvl_usd
    } else {
        0.0
    };
    if let Some(px) = verified_base_price_usd {
        if px.is_finite() && px > 0.0 && base_amount_ui.is_finite() && base_amount_ui >= 0.0 {
            let base_usd = base_amount_ui * px;
            if base_usd.is_finite() {
                return (base_usd + quote_usd).max(clean_native);
            }
        }
    }
    (quote_usd * 2.0).max(clean_native)
}

pub fn extract_amm_config_fee_ppm(dex: ExecutableDex, cfg_bytes: &[u8]) -> Option<u32> {
    match dex {
        ExecutableDex::RaydiumCpmm => {
            let b: [u8; 8] = cfg_bytes.get(12..20)?.try_into().ok()?;
            let rate = u64::from_le_bytes(b);
            (rate > 0).then(|| u32::try_from(rate).unwrap_or(u32::MAX))
        }
        ExecutableDex::RaydiumClmm => {
            let off = arb_quote_exact::raydium_clmm::off::CFG_TRADE_FEE_RATE;
            let b: [u8; 4] = cfg_bytes.get(off..off + 4)?.try_into().ok()?;
            let rate = u32::from_le_bytes(b);
            (rate > 0).then_some(rate)
        }
        _ => None,
    }
}

pub fn collect_stage2_aux_keys_for_pool(
    topo: &(Pubkey, Pubkey, Pubkey, Pubkey, Option<Pubkey>, Option<i32>, Option<u16>, u32),
    wsol_pk: Pubkey,
    usdc_pk: Pubkey,
) -> Vec<Pubkey> {
    let mut keys = Vec::with_capacity(5);
    keys.push(topo.2);
    keys.push(topo.3);
    if let Some(cfg_pk) = topo.4 {
        keys.push(cfg_pk);
    }
    if topo.0 != wsol_pk && topo.0 != usdc_pk {
        keys.push(topo.0);
    }
    if topo.1 != wsol_pk && topo.1 != usdc_pk {
        keys.push(topo.1);
    }
    keys
}

pub fn extract_non_contiguous_bitmap_array_indices(
    dex: ExecutableDex,
    pool_bytes: &[u8],
    active_tick_or_bin: Option<i32>,
    spacing: Option<u16>,
    max_per_side: usize,
) -> Vec<i64> {
    extract_non_contiguous_bitmap_array_indices_with_ext(
        dex,
        pool_bytes,
        None,
        active_tick_or_bin,
        spacing,
        max_per_side,
    )
}

pub fn extract_non_contiguous_bitmap_array_indices_with_ext(
    dex: ExecutableDex,
    pool_bytes: &[u8],
    ext_bytes: Option<&[u8]>,
    active_tick_or_bin: Option<i32>,
    spacing: Option<u16>,
    max_per_side: usize,
) -> Vec<i64> {
    let Some(active) = active_tick_or_bin else {
        return Vec::new();
    };
    if max_per_side == 0 {
        return Vec::new();
    }
    let bitmap_off = match dex {
        ExecutableDex::RaydiumClmm => arb_quote_exact::raydium_clmm::off::TICK_ARRAY_BITMAP,
        ExecutableDex::MeteoraDlmm => arb_quote_exact::dlmm::off::BIN_ARRAY_BITMAP,
        _ => return Vec::new(),
    };
    if pool_bytes.len() < bitmap_off + 128 {
        return Vec::new();
    }
    let cur_slot = match dex {
        ExecutableDex::RaydiumClmm => {
            let Some(sp) = spacing.filter(|&s| s > 0) else {
                return Vec::new();
            };
            i64::from(active).div_euclid(60 * i64::from(sp))
        }
        ExecutableDex::MeteoraDlmm => i64::from(active).div_euclid(70),
        _ => return Vec::new(),
    };

    let clmm_ext = if dex == ExecutableDex::RaydiumClmm {
        ext_bytes.and_then(|b| arb_quote_exact::raydium_clmm::parse_bitmap_extension(b).ok())
    } else {
        None
    };
    let dlmm_ext = if dex == ExecutableDex::MeteoraDlmm {
        ext_bytes.and_then(|b| arb_quote_exact::dlmm::parse_bitmap_extension(b).ok())
    } else {
        None
    };

    let is_slot_set = |slot_idx: i64| -> bool {
        if (-512..512).contains(&slot_idx) {
            let bit_pos = (slot_idx + 512) as usize;
            let word = u64::from_le_bytes(
                pool_bytes[bitmap_off + (bit_pos / 64) * 8..bitmap_off + (bit_pos / 64 + 1) * 8]
                    .try_into()
                    .unwrap_or([0u8; 8]),
            );
            ((word >> (bit_pos % 64)) & 1) != 0
        } else if let Some(ref c_ext) = clmm_ext {
            i32::try_from(slot_idx)
                .ok()
                .is_some_and(|s| c_ext.is_slot_set(s))
        } else if let Some(ref d_ext) = dlmm_ext {
            i32::try_from(slot_idx).ok().is_some_and(|s| d_ext.bit(s))
        } else {
            false
        }
    };

    let (min_slot, max_slot) = match (&clmm_ext, &dlmm_ext) {
        (Some(_), _) => (-7680i64, 7679i64),
        (_, Some(_)) => (
            i64::from(arb_quote_exact::dlmm::BinArrayBitmapExtension::MIN_EXT_INDEX),
            i64::from(arb_quote_exact::dlmm::BinArrayBitmapExtension::MAX_EXT_INDEX),
        ),
        (None, None) => (-512i64, 511i64),
    };

    let mut below: Vec<i64> = Vec::with_capacity(max_per_side);
    let mut s = cur_slot.saturating_sub(1).min(max_slot);
    while s >= min_slot && below.len() < max_per_side {
        if is_slot_set(s) {
            below.push(s);
        }
        s -= 1;
    }

    let mut above: Vec<i64> = Vec::with_capacity(max_per_side);
    let mut s_up = cur_slot.saturating_add(1).max(min_slot);
    while s_up <= max_slot && above.len() < max_per_side {
        if is_slot_set(s_up) {
            above.push(s_up);
        }
        s_up += 1;
    }

    let slots = below.into_iter().chain(above);
    match dex {
        ExecutableDex::RaydiumClmm => {
            let sp = i64::from(spacing.unwrap_or(1).max(1));
            let step = 60 * sp;
            let min_start = (-443_636i64).div_euclid(step) * step;
            let max_start = (443_636i64).div_euclid(step) * step;
            slots
                .map(|s| s * step)
                .filter(|start| (min_start..=max_start).contains(start))
                .collect()
        }
        ExecutableDex::MeteoraDlmm => slots.collect(),
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod geyser_discovery_tests {
    use super::*;

    #[test]
    fn geyser_live_hints_fuse_and_preserve_anti_honeypot_filter() {
        let now_unix = 1_800_000_000u64;
        let mint_x = Pubkey::new_unique().to_string();
        let ps_pool = Pubkey::new_unique();
        let dlmm_pool = Pubkey::new_unique();
        let stale_pool = Pubkey::new_unique();
        let honeypot_pool = Pubkey::new_unique();

        let shared: SharedGeyserDiscoveredPools =
            std::sync::Arc::new(std::sync::RwLock::new(FxHashMap::default()));
        {
            let mut g = shared.write().unwrap();
            g.insert(
                ps_pool,
                GeyserDiscoveredPoolHint {
                    pool_pk: ps_pool,
                    dex: ExecutableDex::PumpSwap,
                    mint_a: mint_x.clone(),
                    mint_b: WSOL_MINT_STR.to_string(),
                    observed_updates: 12,
                    last_seen_unix: now_unix - 10,
                },
            );
            g.insert(
                dlmm_pool,
                GeyserDiscoveredPoolHint {
                    pool_pk: dlmm_pool,
                    dex: ExecutableDex::MeteoraDlmm,
                    mint_a: WSOL_MINT_STR.to_string(),
                    mint_b: mint_x.clone(),
                    observed_updates: 8,
                    last_seen_unix: now_unix - 5,
                },
            );
            g.insert(
                stale_pool,
                GeyserDiscoveredPoolHint {
                    pool_pk: stale_pool,
                    dex: ExecutableDex::RaydiumClmm,
                    mint_a: mint_x.clone(),
                    mint_b: USDC_MINT_STR.to_string(),
                    observed_updates: 20,
                    last_seen_unix: now_unix - 2_000,
                },
            );
            g.insert(
                honeypot_pool,
                GeyserDiscoveredPoolHint {
                    pool_pk: honeypot_pool,
                    dex: ExecutableDex::PumpSwap,
                    mint_a: mint_x.clone(),
                    mint_b: WSOL_MINT_STR.to_string(),
                    observed_updates: 15,
                    last_seen_unix: now_unix - 2,
                },
            );
        }

        let mut stats = FxHashMap::default();
        stats.insert(
            honeypot_pool,
            RollingPoolStats {
                has_dexscreener_txns: true,
                buys: 9,
                sells: 0,
                ..Default::default()
            },
        );
        let mut cms = FxHashMap::default();
        let mut ps_prio = FxHashSet::default();
        let enabled = vec![ExecutableDex::PumpSwap, ExecutableDex::MeteoraDlmm];

        ingest_geyser_live_hints(
            Some(&shared),
            &enabled,
            now_unix,
            &mut stats,
            Some(&mut cms),
            Some(&mut ps_prio),
        );

        assert!(ps_prio.contains(&mint_x));
        assert_eq!(cms.get(&mint_x).map(|v| v.0), Some(3));
        assert!(!stats.contains_key(&stale_pool));

        let ps_st = stats.get(&ps_pool).expect("ps_pool merged");
        let dlmm_st = stats.get(&dlmm_pool).expect("dlmm_pool merged");
        assert!(is_rolling_pool_solvency_eligible(ps_st, &enabled));
        assert!(is_rolling_pool_solvency_eligible(dlmm_st, &enabled));
        assert!(rolling_pool_score(ps_st) > rolling_pool_score(dlmm_st));

        // Confirmed one-way honeypot from DexScreener stays rejected even if Geyser saw updates.
        let hp_st = stats.get(&honeypot_pool).expect("honeypot_pool present");
        assert!(!is_rolling_pool_solvency_eligible(hp_st, &enabled));

        // Quote >= $200 unlocks estimated two-way counts; < $200 stays zero and is filtered downstream.
        let (est_ok, _, signers_ok, _, buys_ok, sells_ok) =
            compute_native_fallback_activity(ps_st, 250.0);
        assert_eq!(est_ok, 12);
        assert!(buys_ok >= 6 && sells_ok >= 6 && signers_ok >= 10);

        let (est_dust, _, _, _, buys_dust, sells_dust) =
            compute_native_fallback_activity(ps_st, 150.0);
        assert_eq!((est_dust, buys_dust, sells_dust), (0, 0, 0));
    }

    #[test]
    fn decode_onchain_pool_topology_decodes_pumpswap_and_dlmm() {
        let ma = Pubkey::new_unique();
        let mb = Pubkey::new_unique();
        let va = Pubkey::new_unique();
        let vb = Pubkey::new_unique();

        let mut ps = vec![0u8; 211];
        ps[..8].copy_from_slice(&[0xf1, 0x9a, 0x6d, 0x04, 0x11, 0xb1, 0x6d, 0xbc]);
        ps[43..75].copy_from_slice(ma.as_ref());
        ps[75..107].copy_from_slice(mb.as_ref());
        ps[139..171].copy_from_slice(va.as_ref());
        ps[171..203].copy_from_slice(vb.as_ref());
        let decoded_ps = decode_onchain_pool_topology(ExecutableDex::PumpSwap, &ps)
            .expect("valid PumpSwap account must decode");
        assert_eq!((decoded_ps.0, decoded_ps.1, decoded_ps.2, decoded_ps.3), (ma, mb, va, vb));

        let mut dlmm = vec![0u8; 904];
        dlmm[8..10].copy_from_slice(&2_000u16.to_le_bytes());
        dlmm[76..80].copy_from_slice(&(-12i32).to_le_bytes());
        dlmm[80..82].copy_from_slice(&10u16.to_le_bytes());
        dlmm[88..120].copy_from_slice(ma.as_ref());
        dlmm[120..152].copy_from_slice(mb.as_ref());
        dlmm[152..184].copy_from_slice(va.as_ref());
        dlmm[184..216].copy_from_slice(vb.as_ref());
        let decoded_dlmm = decode_onchain_pool_topology(ExecutableDex::MeteoraDlmm, &dlmm)
            .expect("valid DLMM account must decode");
        assert_eq!(
            (
                decoded_dlmm.0,
                decoded_dlmm.1,
                decoded_dlmm.2,
                decoded_dlmm.3,
                decoded_dlmm.5,
                decoded_dlmm.6,
                decoded_dlmm.7
            ),
            (ma, mb, va, vb, Some(-12), Some(10), 200)
        );
    }

    #[test]
    fn asymmetric_clmm_pool_tvl_uses_base_plus_quote_when_price_known() {
        // Asymmetric CLMM pool: $400 quote reserve + $1,200 verified base reserve = $1,600 >= $1,000
        let asym_tvl = compute_stage2_pool_tvl_usd(400.0, 1_000.0, Some(1.20), 0.0);
        assert!(
            asym_tvl >= 1_000.0 && (asym_tvl - 1_600.0).abs() < 1e-6,
            "expected asymmetric CLMM TVL = 1600.0 (>= 1000.0), got {asym_tvl}"
        );

        // Dust quote reserve (< $200) must still be rejected even with high base value
        let dust_tvl = compute_stage2_pool_tvl_usd(100.0, 1_000.0, Some(1.20), 5_000.0);
        assert!(
            dust_tvl < 400.0,
            "dust pool with quote_usd < 200 must stay < 400, got {dust_tvl}"
        );

        // Unverified price (None) must NOT inflate TVL beyond conservative quote*2 when native_tvl=0
        let unverified_tvl = compute_stage2_pool_tvl_usd(400.0, 1_000.0, None, 0.0);
        assert!(
            unverified_tvl < 1_000.0,
            "unverified price pool must not exceed quote*2=800, got {unverified_tvl}"
        );

        // Non-finite price/quote must fail closed
        assert_eq!(compute_stage2_pool_tvl_usd(f64::NAN, 1_000.0, Some(1.20), 0.0), 0.0);
        let nan_px_tvl = compute_stage2_pool_tvl_usd(400.0, 1_000.0, Some(f64::NAN), 0.0);
        assert!(nan_px_tvl < 1_000.0, "NaN price must not inflate TVL, got {nan_px_tvl}");
    }

    #[test]
    fn pumpswap_dexscreener_native_tvl_solvency_preserves_honeypot_block() {
        let enabled = vec![ExecutableDex::PumpSwap, ExecutableDex::RaydiumClmm];
        // Solvent PumpSwap pool with DexScreener liquidity >= $400 and quiet 1h trades (0 buys, 0 sells)
        let quiet_ps = RollingPoolStats {
            dex: Some(ExecutableDex::PumpSwap),
            has_dexscreener_txns: true,
            from_native_feed: true,
            native_tvl_usd: 15_000.0,
            buys: 0,
            sells: 0,
            ..Default::default()
        };
        assert!(
            is_rolling_pool_solvency_eligible(&quiet_ps, &enabled),
            "solvent PumpSwap pool from DexScreener native feed must survive Stage-2 prefilter"
        );

        // Confirmed one-way honeypot (buys >= 5, sells == 0) MUST remain blocked even with high native TVL
        let one_way_ps = RollingPoolStats {
            dex: Some(ExecutableDex::PumpSwap),
            has_dexscreener_txns: true,
            from_native_feed: true,
            native_tvl_usd: 80_000.0,
            buys: 12,
            sells: 0,
            ..Default::default()
        };
        assert!(
            !is_rolling_pool_solvency_eligible(&one_way_ps, &enabled),
            "confirmed_one_way PumpSwap honeypot must remain strictly blocked"
        );
    }

    #[test]
    fn promote_pumpswap_matched_native_pools_unlocks_low_api_tvl_raydium_and_orca_counterparties() {
        let mint_hit = Pubkey::new_unique().to_string();
        let mint_other = Pubkey::new_unique().to_string();
        let enabled = vec![
            ExecutableDex::RaydiumClmm,
            ExecutableDex::OrcaWhirlpool,
            ExecutableDex::PumpSwap,
        ];
        let mut ps_mints = FxHashSet::default();
        ps_mints.insert(mint_hit.clone());

        let ray_pk = Pubkey::new_unique();
        let orca_hp_pk = Pubkey::new_unique();
        let dlmm_pk = Pubkey::new_unique();
        let other_pk = Pubkey::new_unique();

        let mut stats = FxHashMap::default();
        // Low stale API TVL ($150 < $400) Raydium CLMM pool sharing mint_hit with Geyser PumpSwap pool.
        stats.insert(
            ray_pk,
            RollingPoolStats {
                dex: Some(ExecutableDex::RaydiumClmm),
                non_hub_mint: Some(mint_hit.clone()),
                from_native_feed: true,
                native_tvl_usd: 150.0,
                ..Default::default()
            },
        );
        // Confirmed one-way honeypot Orca pool on mint_hit MUST NOT be promoted.
        stats.insert(
            orca_hp_pk,
            RollingPoolStats {
                dex: Some(ExecutableDex::OrcaWhirlpool),
                non_hub_mint: Some(mint_hit.clone()),
                from_native_feed: true,
                has_dexscreener_txns: true,
                buys: 8,
                sells: 0,
                ..Default::default()
            },
        );
        // Disabled Meteora DLMM pool on mint_hit MUST NOT be promoted.
        stats.insert(
            dlmm_pk,
            RollingPoolStats {
                dex: Some(ExecutableDex::MeteoraDlmm),
                non_hub_mint: Some(mint_hit.clone()),
                from_native_feed: true,
                native_tvl_usd: 150.0,
                ..Default::default()
            },
        );
        // Unrelated low-TVL Raydium pool MUST stay ineligible.
        stats.insert(
            other_pk,
            RollingPoolStats {
                dex: Some(ExecutableDex::RaydiumClmm),
                non_hub_mint: Some(mint_other),
                from_native_feed: true,
                native_tvl_usd: 150.0,
                ..Default::default()
            },
        );

        let promoted = promote_pumpswap_matched_native_pools(&ps_mints, &enabled, &mut stats);
        assert_eq!(promoted, 1);
        assert!(is_rolling_pool_solvency_eligible(&stats[&ray_pk], &enabled));
        assert!(!is_rolling_pool_solvency_eligible(&stats[&orca_hp_pk], &enabled));
        assert!(!is_rolling_pool_solvency_eligible(&stats[&dlmm_pk], &enabled));
        assert!(!is_rolling_pool_solvency_eligible(&stats[&other_pk], &enabled));
        // Native fallback activity unlocks when on-chain quote_usd >= $200, and score receives boost.
        assert!(rolling_pool_score(&stats[&ray_pk]) > rolling_pool_score(&stats[&other_pk]));
        let (est_swaps, _, _, _, buys, sells) = compute_native_fallback_activity(&stats[&ray_pk], 300.0);
        assert!(est_swaps >= 6 && buys >= 3 && sells >= 3);
    }
}
