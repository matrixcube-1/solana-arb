//! OKX Pallas (`github.com/okx/dex-solana-binary`) self-hosted aggregator HTTP client
//! and Tier-3 ("Rayon X") slot/fee auditor.
//!
//! Verified two-port architecture (`SYN-F10`):
//! 1. **Business API (`PORT`, default `http://127.0.0.1:8080`)**:
//!    - `POST /swap-instruction` — route quote (`data.routerResult`) + decomposed instructions
//!      (`data.instructionLists`) + `data.addressLookupTableAddresses` + `data.contextSlot`
//!    - `POST /swap` — route quote + unsigned base64 V0 TX (`data.swapTransactionData`)
//!    - `GET /program-id-to-label` — supported DEX program IDs → venue labels
//!    - `POST /evict-pools` — evict `1..=1000` poisoned pool addresses
//!    - **NO `/quote` endpoint exists** on local `dex-solana-binary`.
//! 2. **Ops & Metrics (`METRICS_PORT`, default `http://127.0.0.1:9100`)**:
//!    - `GET /health` (`200` liveness)
//!    - `GET /ready` (`200` synced / `503` warming up)
//!    - `GET /status` (slot & pool cache diagnostics)

use arb_config::{redact_url, PallasConfig};
use base64::Engine as _;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fmt;
use std::time::{Duration, Instant};
use thiserror::Error;

/// Closed legacy V1 OKX DEX Router program ID (`programdata` closed on mainnet).
pub const DEAD_OKX_V1_ROUTER_PROGRAM: &str = "6m2CDdhRgxpH4WjvdzxAYbGxwdGUz5MziiL5jek2kBma";

/// `u64::MAX` formatted as a decimal string for `"executionMode": "maxIn"`.
pub const MAX_IN_AMOUNT_STR: &str = "18446744073709551615";

/// `sha256("global:swap_tob_v3")[0..8]`.
pub const SWAP_TOB_V3_DISCRIMINATOR: [u8; 8] = [14, 191, 44, 246, 142, 225, 224, 157];

/// Maximum number of pool addresses accepted by `POST /evict-pools`.
pub const MAX_EVICT_POOLS_BATCH: usize = 1000;

#[derive(Error, Debug)]
pub enum PallasError {
    #[error("invalid Pallas config: {0}")]
    Config(String),
    #[error("invalid Pallas request: {0}")]
    InvalidRequest(String),
    #[error("Pallas HTTP error: {0}")]
    Http(String),
    #[error("Pallas unexpected HTTP status ({status}): {body}")]
    BadStatus { status: u16, body: String },
    #[error("Pallas not ready (HTTP {status}): {body}")]
    NotReady { status: u16, body: String },
    #[error("Pallas API error (code={code}): {msg}")]
    ApiError { code: String, msg: String },
    #[error("malformed Pallas response: {0}")]
    Malformed(String),
    #[error("dead OKX router program ID emitted by Pallas: '{0}'")]
    DeadRouterProgram(String),
    #[error("Pallas contextSlot mismatch: pallas_slot={pallas_slot}, local_slot={local_slot}, max_lag={max_lag}")]
    SlotMismatch {
        pallas_slot: u64,
        local_slot: u64,
        max_lag: u64,
    },
    #[error("Pallas instruction carries hidden fee/trim (commission_info={commission_info}, trim_rate={trim_rate}, platform_fee_rate={platform_fee_rate})")]
    HiddenFeeOrTrim {
        commission_info: u32,
        trim_rate: u8,
        platform_fee_rate: u16,
    },
}

/// Verified `executionMode` values supported by `okx/dex-solana-binary`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExecutionMode {
    #[serde(rename = "singleTx")]
    SingleTx,
    #[serde(rename = "maxIn")]
    MaxIn,
    #[serde(rename = "tokenLedger")]
    TokenLedger,
}

impl Default for ExecutionMode {
    fn default() -> Self {
        Self::SingleTx
    }
}

/// Convert basis points (`50` bps) into Pallas's required percentage string (`"0.5"`).
pub fn bps_to_slippage_percent(bps: u16) -> String {
    let whole = bps / 100;
    let frac = bps % 100;
    if frac == 0 {
        format!("{whole}")
    } else if frac % 10 == 0 {
        format!("{whole}.{}", frac / 10)
    } else {
        format!("{whole}.{frac:02}")
    }
}

/// Tier-3 "Rayon X" fee discrepancy in basis points comparing `arb-quote-exact`
/// ground-truth output (`exact_quote_out`) against Pallas `routerResult.toTokenAmount`
/// (`pallas_out`):
/// - `> 0.0` bps: Pallas quotes LESS than exact pool math (unannounced fee/trim skim).
/// - `== 0.0` bps: Exact 0-lamport parity.
/// - `< 0.0` bps: Pallas quotes MORE than exact pool math (stale/optimistic pool cache).
pub fn compute_fee_diff_bps(exact_quote_out: u64, pallas_out: u64) -> f64 {
    if exact_quote_out == 0 {
        return 0.0;
    }
    let diff = (exact_quote_out as f64 - pallas_out as f64) / (exact_quote_out as f64) * 10_000.0;
    arb_metrics::record_pallas_fee_diff_bps(diff);
    diff
}

/// Verify that Pallas's `contextSlot` is within `<= max_lag` slots (default `1`)
/// of the local Geyser stream watermark `local_slot`.
pub fn validate_slot_coherence(
    pallas_slot: u64,
    local_slot: u64,
    max_lag: u64,
) -> Result<(), PallasError> {
    if pallas_slot.abs_diff(local_slot) > max_lag {
        arb_metrics::record_pallas_slot_mismatch();
        return Err(PallasError::SlotMismatch {
            pallas_slot,
            local_slot,
            max_lag,
        });
    }
    Ok(())
}

/// Verified JSON request body for `POST /swap-instruction` and `POST /swap` on `:8080`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SwapInstructionRequest {
    #[serde(rename = "fromTokenAddress")]
    pub from_token_address: String,
    #[serde(rename = "toTokenAddress")]
    pub to_token_address: String,
    /// Base-unit integer formatted strictly as a **decimal string** (never a JSON number).
    pub amount: String,
    #[serde(rename = "userWalletAddress")]
    pub user_wallet_address: String,
    /// Slippage percentage string (e.g. `"0.5"` = 50 bps; `"0.01"` = 1 bp).
    #[serde(rename = "slippagePercent")]
    pub slippage_percent: String,
    #[serde(rename = "dexIds", skip_serializing_if = "Option::is_none")]
    pub dex_ids: Option<String>,
    #[serde(rename = "directRoute", skip_serializing_if = "Option::is_none")]
    pub direct_route: Option<bool>,
    #[serde(rename = "enableCyclicArbitrage")]
    pub enable_cyclic_arbitrage: bool,
    #[serde(rename = "executionMode")]
    pub execution_mode: ExecutionMode,
    #[serde(rename = "useOkxSa")]
    pub use_okx_sa: bool,
    #[serde(
        rename = "priceImpactProtectionPercentage",
        skip_serializing_if = "Option::is_none"
    )]
    pub price_impact_protection_percentage: Option<String>,
    #[serde(rename = "computeUnitPrice", skip_serializing_if = "Option::is_none")]
    pub compute_unit_price: Option<String>,
    #[serde(rename = "computeUnitLimit", skip_serializing_if = "Option::is_none")]
    pub compute_unit_limit: Option<String>,
}

impl SwapInstructionRequest {
    /// Build a `"singleTx"` request with decimal-string `amount`, automatically enabling
    /// `enableCyclicArbitrage` when `from_mint == to_mint`.
    pub fn new_single_tx(
        from_mint: impl Into<String>,
        to_mint: impl Into<String>,
        amount_raw: u64,
        user_wallet: impl Into<String>,
        slippage_percent: impl Into<String>,
        use_okx_sa: bool,
    ) -> Self {
        let from_token_address = from_mint.into();
        let to_token_address = to_mint.into();
        let enable_cyclic_arbitrage = from_token_address == to_token_address;
        Self {
            from_token_address,
            to_token_address,
            amount: amount_raw.to_string(),
            user_wallet_address: user_wallet.into(),
            slippage_percent: slippage_percent.into(),
            dex_ids: None,
            direct_route: None,
            enable_cyclic_arbitrage,
            execution_mode: ExecutionMode::SingleTx,
            use_okx_sa,
            price_impact_protection_percentage: None,
            compute_unit_price: None,
            compute_unit_limit: None,
        }
    }

    /// Build a `"maxIn"` dynamic balance-sweep cascade request (`amount = "18446744073709551615"`).
    pub fn new_max_in(
        from_mint: impl Into<String>,
        to_mint: impl Into<String>,
        user_wallet: impl Into<String>,
        slippage_percent: impl Into<String>,
        use_okx_sa: bool,
    ) -> Self {
        let from_token_address = from_mint.into();
        let to_token_address = to_mint.into();
        let enable_cyclic_arbitrage = from_token_address == to_token_address;
        Self {
            from_token_address,
            to_token_address,
            amount: MAX_IN_AMOUNT_STR.to_string(),
            user_wallet_address: user_wallet.into(),
            slippage_percent: slippage_percent.into(),
            dex_ids: None,
            direct_route: Some(true),
            enable_cyclic_arbitrage,
            execution_mode: ExecutionMode::MaxIn,
            use_okx_sa,
            price_impact_protection_percentage: None,
            compute_unit_price: None,
            compute_unit_limit: None,
        }
    }

    pub fn validate(&self) -> Result<(), PallasError> {
        if self.from_token_address.trim().is_empty() || self.to_token_address.trim().is_empty() {
            return Err(PallasError::InvalidRequest(
                "fromTokenAddress and toTokenAddress are required".into(),
            ));
        }
        if self.user_wallet_address.trim().is_empty() {
            return Err(PallasError::InvalidRequest(
                "userWalletAddress is required".into(),
            ));
        }
        if self.slippage_percent.trim().is_empty() {
            return Err(PallasError::InvalidRequest(
                "slippagePercent string is required".into(),
            ));
        }
        let parsed_amt = self.amount.parse::<u64>().map_err(|_| {
            PallasError::InvalidRequest(format!(
                "amount '{}' must be a valid u64 decimal string",
                self.amount
            ))
        })?;
        if parsed_amt == 0 {
            return Err(PallasError::InvalidRequest(
                "amount must be > 0 (use u64::MAX string for maxIn)".into(),
            ));
        }
        if self.from_token_address == self.to_token_address && !self.enable_cyclic_arbitrage {
            return Err(PallasError::InvalidRequest(
                "enableCyclicArbitrage must be true when fromTokenAddress == toTokenAddress".into(),
            ));
        }
        Ok(())
    }
}

/// Top-level OKX Pallas response envelope (`{ "code": "0", "msg": "", "data": ... }`).
#[derive(Debug, Clone, Deserialize)]
pub struct PallasEnvelope<T> {
    pub code: String,
    #[serde(default)]
    pub msg: String,
    pub data: Option<T>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RouterResult {
    #[serde(rename = "fromTokenAddress", default)]
    pub from_token_address: String,
    #[serde(rename = "toTokenAddress", default)]
    pub to_token_address: String,
    #[serde(rename = "fromTokenAmount")]
    pub from_token_amount: String,
    #[serde(rename = "toTokenAmount")]
    pub to_token_amount: String,
    #[serde(rename = "dexRouterList", default)]
    pub dex_router_list: Vec<serde_json::Value>,
}

impl RouterResult {
    pub fn from_token_amount_u64(&self) -> Result<u64, PallasError> {
        self.from_token_amount.parse::<u64>().map_err(|_| {
            PallasError::Malformed(format!(
                "invalid fromTokenAmount '{}'",
                self.from_token_amount
            ))
        })
    }

    pub fn to_token_amount_u64(&self) -> Result<u64, PallasError> {
        self.to_token_amount.parse::<u64>().map_err(|_| {
            PallasError::Malformed(format!("invalid toTokenAmount '{}'", self.to_token_amount))
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PallasAccountMetaJson {
    pub pubkey: String,
    #[serde(rename = "isSigner")]
    pub is_signer: bool,
    #[serde(rename = "isWritable")]
    pub is_writable: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PallasInstructionJson {
    #[serde(rename = "programId")]
    pub program_id: String,
    pub accounts: Vec<PallasAccountMetaJson>,
    pub data: String,
}

impl PallasInstructionJson {
    /// Decode instruction payload bytes from standard base64 (primary) or base58 fallback.
    pub fn decode_data_bytes(&self) -> Result<Vec<u8>, PallasError> {
        if self.data.is_empty() {
            return Ok(Vec::new());
        }
        base64::engine::general_purpose::STANDARD
            .decode(&self.data)
            .or_else(|_| bs58::decode(&self.data).into_vec())
            .map_err(|_| PallasError::Malformed("instruction data is neither valid base64 nor base58".into()))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SwapInstructionData {
    #[serde(rename = "routerResult")]
    pub router_result: RouterResult,
    #[serde(rename = "instructionLists", default)]
    pub instruction_lists: Vec<PallasInstructionJson>,
    #[serde(rename = "addressLookupTableAddresses", default)]
    pub address_lookup_table_addresses: Vec<String>,
    #[serde(rename = "contextSlot", default)]
    pub context_slot: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SwapTxData {
    #[serde(rename = "routerResult")]
    pub router_result: RouterResult,
    #[serde(rename = "swapTransactionData")]
    pub swap_transaction_data: String,
    #[serde(rename = "contextSlot", default)]
    pub context_slot: u64,
}

#[derive(Debug, Clone)]
pub struct PallasStatus {
    pub context_slot: Option<u64>,
    pub raw: serde_json::Value,
}

#[derive(Serialize)]
struct EvictPoolsRequest<'a> {
    #[serde(rename = "poolAddresses")]
    pool_addresses: &'a [String],
}

/// Async HTTP client for self-hosted OKX Pallas (`okx/dex-solana-binary`).
#[derive(Clone)]
pub struct PallasClient {
    client: Client,
    base_url: String,
    ops_url: String,
    api_key: String,
    max_slot_lag: u64,
}

impl fmt::Debug for PallasClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PallasClient")
            .field("base_url", &redact_url(&self.base_url))
            .field("ops_url", &redact_url(&self.ops_url))
            .field("max_slot_lag", &self.max_slot_lag)
            .field(
                "api_key",
                &if self.api_key.is_empty() {
                    ""
                } else {
                    "<REDACTED>"
                },
            )
            .finish()
    }
}

impl PallasClient {
    pub fn new(cfg: &PallasConfig) -> Result<Self, PallasError> {
        let timeout_ms = cfg.timeout_ms.max(10);
        let client = Client::builder()
            .timeout(Duration::from_millis(timeout_ms))
            .pool_idle_timeout(Duration::from_secs(60))
            .tcp_nodelay(true)
            .build()
            .map_err(|e| PallasError::Config(redact_url(&e.to_string())))?;
        Self::with_http_client(client, cfg)
    }

    pub fn with_http_client(client: Client, cfg: &PallasConfig) -> Result<Self, PallasError> {
        let base_url = arb_config::expand_env_placeholders(&cfg.base_url)
            .trim_end_matches('/')
            .to_string();
        let ops_url = arb_config::expand_env_placeholders(&cfg.ops_url)
            .trim_end_matches('/')
            .to_string();
        if base_url.is_empty() {
            return Err(PallasError::Config("empty pallas.base_url".into()));
        }
        if ops_url.is_empty() {
            return Err(PallasError::Config("empty pallas.ops_url".into()));
        }
        if (base_url.contains('{') && base_url.contains('}'))
            || (ops_url.contains('{') && ops_url.contains('}'))
        {
            return Err(PallasError::Config(
                "unexpanded environment placeholder in Pallas URL".into(),
            ));
        }
        Ok(Self {
            client,
            base_url,
            ops_url,
            api_key: cfg.resolve_api_key(),
            max_slot_lag: cfg.max_slot_lag,
        })
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    pub fn ops_url(&self) -> &str {
        &self.ops_url
    }

    fn business_endpoint(&self, path: &str) -> String {
        format!("{}/{}", self.base_url, path.trim_start_matches('/'))
    }

    fn ops_endpoint(&self, path: &str) -> String {
        format!("{}/{}", self.ops_url, path.trim_start_matches('/'))
    }

    fn map_reqwest_err(e: reqwest::Error) -> PallasError {
        PallasError::Http(redact_url(&e.to_string()))
    }

    /// [AUDIT-4 P1.2a] Shared program-id check: empty ids and the dead
    /// OKX v1 router are rejected wherever a program id appears —
    /// decomposed `swap-instruction` payloads AND decoded `swap`
    /// VersionedTransaction program ids.
    fn audit_program_id(program_id: &str) -> Result<(), PallasError> {
        if program_id.is_empty() || program_id == DEAD_OKX_V1_ROUTER_PROGRAM {
            return Err(PallasError::DeadRouterProgram(program_id.to_string()));
        }
        Ok(())
    }

    /// [AUDIT-4 P1.2a] Decode `data.swapTransactionData` (base64 →
    /// `VersionedTransaction` wire format) and audit every instruction's
    /// program id, resolved through static account keys (invoked programs
    /// are always static keys, never ALT-loaded). Fail closed: undecodable
    /// bytes are `Malformed`. Legacy and v0 (0x80-prefixed) messages both
    /// parse; v0 ALT tables trail the instructions and are not needed.
    fn audit_swap_tx_b64(tx_b64: &str) -> Result<(), PallasError> {
        fn read_shortvec<'a>(cur: &mut &'a [u8]) -> Result<usize, PallasError> {
            let mut len = 0usize;
            let mut shift = 0u32;
            loop {
                let b = *cur.first().ok_or_else(|| {
                    PallasError::Malformed("swap tx: shortvec overruns".into())
                })?;
                *cur = &cur[1..];
                len |= ((b & 0x7f) as usize) << shift;
                if b & 0x80 == 0 {
                    return Ok(len);
                }
                shift += 7;
                if shift > 28 {
                    return Err(PallasError::Malformed("swap tx: shortvec too long".into()));
                }
            }
        }
        fn take<'a>(cur: &mut &'a [u8], n: usize) -> Result<&'a [u8], PallasError> {
            if cur.len() < n {
                return Err(PallasError::Malformed("swap tx: truncated".into()));
            }
            let (h, t) = cur.split_at(n);
            *cur = t;
            Ok(h)
        }
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(tx_b64)
            .map_err(|e| PallasError::Malformed(format!("swap tx not base64: {e}")))?;
        let mut cur = &bytes[..];
        let n_sigs = read_shortvec(&mut cur)?;
        take(&mut cur, n_sigs.saturating_mul(64))?;
        // Optional v0 version byte (bit7 set). Legacy messages start with
        // the header byte whose bit7 is never set.
        if cur.first().is_some_and(|b| b & 0x80 != 0) {
            take(&mut cur, 1)?;
        }
        take(&mut cur, 3)?; // header
        let n_keys = read_shortvec(&mut cur)?;
        let key_bytes = take(&mut cur, n_keys.saturating_mul(32))?;
        take(&mut cur, 32)?; // recent blockhash
        let n_ixs = read_shortvec(&mut cur)?;
        for _ in 0..n_ixs {
            let pid_idx = *take(&mut cur, 1)?.first().unwrap() as usize;
            let n_accts = read_shortvec(&mut cur)?;
            take(&mut cur, n_accts)?;
            let data_len = read_shortvec(&mut cur)?;
            take(&mut cur, data_len)?;
            let key = key_bytes
                .get(pid_idx.saturating_mul(32)..pid_idx.saturating_mul(32) + 32)
                .ok_or_else(|| {
                    PallasError::Malformed("swap tx: program_id_index out of range".into())
                })?;
            Self::audit_program_id(&bs58::encode(key).into_string())?;
        }
        Ok(())
    }

    fn audit_instructions(ixs: &[PallasInstructionJson]) -> Result<(), PallasError> {
        for ix in ixs {
            Self::audit_program_id(&ix.program_id)?;
            let bytes = ix.decode_data_bytes()?;
            if bytes.len() >= 8 && bytes[..8] == SWAP_TOB_V3_DISCRIMINATOR {
                if bytes.len() < 47 {
                    return Err(PallasError::Malformed(format!(
                        "swap_tob_v3 instruction too short: {} bytes",
                        bytes.len()
                    )));
                }
                let n = bytes.len();
                let comm_bytes = <[u8; 4]>::try_from(&bytes[n - 15..n - 11])
                    .map_err(|_| PallasError::Malformed("commission_info slice".into()))?;
                let pfee_bytes = <[u8; 2]>::try_from(&bytes[n - 10..n - 8])
                    .map_err(|_| PallasError::Malformed("platform_fee_rate slice".into()))?;
                let commission_info = u32::from_le_bytes(comm_bytes);
                let trim_rate = bytes[n - 11];
                let platform_fee_rate = u16::from_le_bytes(pfee_bytes);
                if commission_info != 0 || trim_rate != 0 || platform_fee_rate != 0 {
                    arb_metrics::record_pallas_hidden_fee_rejected();
                    return Err(PallasError::HiddenFeeOrTrim {
                        commission_info,
                        trim_rate,
                        platform_fee_rate,
                    });
                }
            }
        }
        Ok(())
    }

    // ── Business API (`:8080`) ──

    /// `POST :8080/swap-instruction` — primary route quote + decomposed instructions endpoint.
    /// Enforces envelope `code == "0"`, rejects dead `6m2CDdhR` router IDs, audits `swap_tob_v3`
    /// 15-byte fee/trim trailers, and optionally enforces `|contextSlot - local_slot| <= max_slot_lag`.
    pub async fn swap_instruction(
        &self,
        req: &SwapInstructionRequest,
        expected_local_slot: Option<u64>,
    ) -> Result<SwapInstructionData, PallasError> {
        req.validate()?;
        let t0 = Instant::now();
        let mut builder = self
            .client
            .post(self.business_endpoint("swap-instruction"))
            .json(req);
        if !self.api_key.is_empty() {
            builder = builder.header("OK-ACCESS-KEY", &self.api_key);
        }

        let res = match builder.send().await {
            Ok(r) => r,
            Err(e) => {
                arb_metrics::record_pallas_quote(false, t0.elapsed().as_micros() as u64);
                return Err(Self::map_reqwest_err(e));
            }
        };
        let status = res.status().as_u16();
        let text = res.text().await.map_err(Self::map_reqwest_err)?;
        let elapsed_us = t0.elapsed().as_micros() as u64;

        if status != 200 {
            arb_metrics::record_pallas_quote(false, elapsed_us);
            return Err(PallasError::BadStatus { status, body: text });
        }

        let env: PallasEnvelope<SwapInstructionData> =
            serde_json::from_str(&text).map_err(|e| {
                arb_metrics::record_pallas_quote(false, elapsed_us);
                PallasError::Malformed(format!("{e}: {text}"))
            })?;

        if env.code != "0" {
            arb_metrics::record_pallas_quote(false, elapsed_us);
            return Err(PallasError::ApiError {
                code: env.code,
                msg: env.msg,
            });
        }

        let data = env.data.ok_or_else(|| {
            arb_metrics::record_pallas_quote(false, elapsed_us);
            PallasError::Malformed("code==0 but data is null".into())
        })?;

        if let Err(e) = Self::audit_instructions(&data.instruction_lists) {
            arb_metrics::record_pallas_quote(false, elapsed_us);
            return Err(e);
        }

        if let Some(local_slot) = expected_local_slot {
            if let Err(e) = validate_slot_coherence(data.context_slot, local_slot, self.max_slot_lag)
            {
                arb_metrics::record_pallas_quote(false, elapsed_us);
                return Err(e);
            }
        }

        arb_metrics::record_pallas_quote(true, elapsed_us);
        Ok(data)
    }

    /// `POST :8080/swap` — route quote + unsigned base64 VersionedTransaction.
    pub async fn swap(
        &self,
        req: &SwapInstructionRequest,
        expected_local_slot: Option<u64>,
    ) -> Result<SwapTxData, PallasError> {
        req.validate()?;
        let t0 = Instant::now();
        let mut builder = self.client.post(self.business_endpoint("swap")).json(req);
        if !self.api_key.is_empty() {
            builder = builder.header("OK-ACCESS-KEY", &self.api_key);
        }

        let res = match builder.send().await {
            Ok(r) => r,
            Err(e) => {
                arb_metrics::record_pallas_quote(false, t0.elapsed().as_micros() as u64);
                return Err(Self::map_reqwest_err(e));
            }
        };
        let status = res.status().as_u16();
        let text = res.text().await.map_err(Self::map_reqwest_err)?;
        let elapsed_us = t0.elapsed().as_micros() as u64;

        if status != 200 {
            arb_metrics::record_pallas_quote(false, elapsed_us);
            return Err(PallasError::BadStatus { status, body: text });
        }

        let env: PallasEnvelope<SwapTxData> = serde_json::from_str(&text).map_err(|e| {
            arb_metrics::record_pallas_quote(false, elapsed_us);
            PallasError::Malformed(format!("{e}: {text}"))
        })?;

        if env.code != "0" {
            arb_metrics::record_pallas_quote(false, elapsed_us);
            return Err(PallasError::ApiError {
                code: env.code,
                msg: env.msg,
            });
        }

        let data = env.data.ok_or_else(|| {
            arb_metrics::record_pallas_quote(false, elapsed_us);
            PallasError::Malformed("code==0 but data is null".into())
        })?;

        if let Err(e) = Self::audit_swap_tx_b64(&data.swap_transaction_data) {
            arb_metrics::record_pallas_quote(false, elapsed_us);
            return Err(e);
        }

        if let Some(local_slot) = expected_local_slot {
            if let Err(e) = validate_slot_coherence(data.context_slot, local_slot, self.max_slot_lag)
            {
                arb_metrics::record_pallas_quote(false, elapsed_us);
                return Err(e);
            }
        }

        arb_metrics::record_pallas_quote(true, elapsed_us);
        Ok(data)
    }

    /// `GET :8080/program-id-to-label` — map supported DEX program IDs to venue labels.
    pub async fn program_id_to_label(&self) -> Result<HashMap<String, String>, PallasError> {
        let mut req = self
            .client
            .get(self.business_endpoint("program-id-to-label"));
        if !self.api_key.is_empty() {
            req = req.header("OK-ACCESS-KEY", &self.api_key);
        }
        let res = req.send().await.map_err(Self::map_reqwest_err)?;
        let status = res.status().as_u16();
        let text = res.text().await.map_err(Self::map_reqwest_err)?;
        if status != 200 {
            return Err(PallasError::BadStatus { status, body: text });
        }
        // Accept either `{ "code": "0", "data": { ... } }` or a flat JSON map.
        if let Ok(env) = serde_json::from_str::<PallasEnvelope<HashMap<String, String>>>(&text) {
            if env.code != "0" {
                return Err(PallasError::ApiError {
                    code: env.code,
                    msg: env.msg,
                });
            }
            if let Some(map) = env.data {
                return Ok(map);
            }
        }
        serde_json::from_str::<HashMap<String, String>>(&text)
            .map_err(|e| PallasError::Malformed(format!("{e}: {text}")))
    }

    /// `POST :8080/evict-pools` — evict `1..=1000` pool pubkeys from Pallas's runtime cache.
    pub async fn evict_pools(&self, pool_addresses: &[String]) -> Result<serde_json::Value, PallasError> {
        if pool_addresses.is_empty() || pool_addresses.len() > MAX_EVICT_POOLS_BATCH {
            return Err(PallasError::InvalidRequest(format!(
                "evict_pools requires 1..={} pool addresses, got {}",
                MAX_EVICT_POOLS_BATCH,
                pool_addresses.len()
            )));
        }
        let mut req = self
            .client
            .post(self.business_endpoint("evict-pools"))
            .json(&EvictPoolsRequest { pool_addresses });
        if !self.api_key.is_empty() {
            req = req.header("OK-ACCESS-KEY", &self.api_key);
        }
        let res = req.send().await.map_err(Self::map_reqwest_err)?;
        let status = res.status().as_u16();
        let text = res.text().await.map_err(Self::map_reqwest_err)?;
        if status != 200 {
            return Err(PallasError::BadStatus { status, body: text });
        }
        let val: serde_json::Value = serde_json::from_str(&text)
            .map_err(|e| PallasError::Malformed(format!("{e}: {text}")))?;
        if let Some(code) = val.get("code").and_then(|c| c.as_str()) {
            if code != "0" {
                let msg = val
                    .get("msg")
                    .and_then(|m| m.as_str())
                    .unwrap_or("")
                    .to_string();
                return Err(PallasError::ApiError {
                    code: code.to_string(),
                    msg,
                });
            }
        }
        Ok(val)
    }

    // ── Ops & Metrics Server (`:9100`) ──

    /// `GET :9100/health` — process liveness check (`200 OK`).
    pub async fn health(&self) -> Result<Duration, PallasError> {
        let t0 = Instant::now();
        let res = self
            .client
            .get(self.ops_endpoint("health"))
            .send()
            .await
            .map_err(Self::map_reqwest_err)?;
        let status = res.status().as_u16();
        let text = res.text().await.map_err(Self::map_reqwest_err)?;
        if status != 200 {
            return Err(PallasError::BadStatus { status, body: text });
        }
        Ok(t0.elapsed())
    }

    /// `GET :9100/ready` — pool-cache & stream sync readiness (`200 OK` vs `503` warming).
    pub async fn ready(&self) -> Result<Duration, PallasError> {
        let t0 = Instant::now();
        let res = self
            .client
            .get(self.ops_endpoint("ready"))
            .send()
            .await
            .map_err(Self::map_reqwest_err)?;
        let status = res.status().as_u16();
        let text = res.text().await.map_err(Self::map_reqwest_err)?;
        if status == 503 {
            return Err(PallasError::NotReady { status, body: text });
        }
        if status != 200 {
            return Err(PallasError::BadStatus { status, body: text });
        }
        Ok(t0.elapsed())
    }

    /// `GET :9100/status` — pool cache and Geyser stream slot diagnostics.
    pub async fn status(&self) -> Result<PallasStatus, PallasError> {
        let res = self
            .client
            .get(self.ops_endpoint("status"))
            .send()
            .await
            .map_err(Self::map_reqwest_err)?;
        let status = res.status().as_u16();
        let text = res.text().await.map_err(Self::map_reqwest_err)?;
        if status != 200 {
            return Err(PallasError::BadStatus { status, body: text });
        }
        let raw: serde_json::Value = serde_json::from_str(&text)
            .map_err(|e| PallasError::Malformed(format!("{e}: {text}")))?;
        let context_slot = raw
            .get("contextSlot")
            .and_then(|v| v.as_u64())
            .or_else(|| raw.get("data").and_then(|d| d.get("contextSlot")).and_then(|v| v.as_u64()));
        Ok(PallasStatus { context_slot, raw })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WSOL: &str = "So11111111111111111111111111111111111111112";
    const USDC: &str = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";
    const WALLET: &str = "96gYZGLnJYVFmbjzopPSU6QiEV5fGqZNyN9nmNhvrZU5";
    const ACTIVE_ROUTER: &str = "proVF4pMXVaYqmy4NjniPh4pqKNfMmsihgd4wdkCX3u";

    fn build_valid_swap_tob_v3_b64(trim_rate: u8) -> String {
        let mut buf = Vec::new();
        buf.extend_from_slice(&SWAP_TOB_V3_DISCRIMINATOR);
        buf.extend_from_slice(&200_000_000u64.to_le_bytes()); // amount_in
        buf.extend_from_slice(&30_000_000u64.to_le_bytes()); // expect_out
        buf.extend_from_slice(&29_850_000u64.to_le_bytes()); // min_return
        buf.extend_from_slice(&1u32.to_le_bytes()); // amounts len
        buf.extend_from_slice(&200_000_000u64.to_le_bytes());
        buf.extend_from_slice(&1u32.to_le_bytes()); // routes outer len
        buf.extend_from_slice(&1u32.to_le_bytes()); // routes inner len
        buf.extend_from_slice(&1u32.to_le_bytes()); // dexes len
        buf.push(4);
        buf.extend_from_slice(&1u32.to_le_bytes()); // weights len
        buf.push(100);
        // 15-byte trailer
        buf.extend_from_slice(&0u32.to_le_bytes()); // commission_info
        buf.push(trim_rate);
        buf.extend_from_slice(&0u16.to_le_bytes()); // platform_fee_rate
        buf.extend_from_slice(&77u64.to_le_bytes()); // order_id
        base64::engine::general_purpose::STANDARD.encode(&buf)
    }

    /// [AUDIT-4 P1.2a] Build an unsigned legacy VersionedTransaction
    /// whose sole instruction invokes `program` (base58), base64-encoded
    /// as returned by `POST /swap` (`data.swapTransactionData`).
    fn build_swap_tx_b64(program: &str) -> String {
        let program_id = bs58::decode(program).into_vec().unwrap();
        assert_eq!(program_id.len(), 32);
        let payer = [7u8; 32];
        let mut buf = vec![1u8]; // sig count
        buf.extend_from_slice(&[0u8; 64]); // placeholder sig
        buf.extend_from_slice(&[1, 0, 1]); // header: 1 signer, 1 ro unsigned
        buf.push(2); // account keys: payer, program
        buf.extend_from_slice(&payer);
        buf.extend_from_slice(&program_id);
        buf.extend_from_slice(&[0u8; 32]); // recent blockhash
        buf.push(1); // 1 instruction
        buf.push(1); // program_id_index
        buf.extend_from_slice(&[1, 0]); // accounts: [0]
        buf.extend_from_slice(&[3, 1, 2, 3]); // data
        base64::engine::general_purpose::STANDARD.encode(&buf)
    }

    #[test]
    fn audit_swap_tx_rejects_dead_router_program() {
        let tx_b64 = build_swap_tx_b64(DEAD_OKX_V1_ROUTER_PROGRAM);
        assert!(matches!(
            PallasClient::audit_swap_tx_b64(&tx_b64),
            Err(PallasError::DeadRouterProgram(ref p)) if p == DEAD_OKX_V1_ROUTER_PROGRAM
        ));
    }

    #[test]
    fn audit_swap_tx_accepts_allowlisted_program() {
        let tx_b64 = build_swap_tx_b64(ACTIVE_ROUTER);
        assert!(PallasClient::audit_swap_tx_b64(&tx_b64).is_ok());
    }

    #[test]
    fn audit_swap_tx_fails_closed_on_garbage() {
        let res = PallasClient::audit_swap_tx_b64("not-base64-!!!");
        assert!(res.is_err());
    }

    struct MockHttpServer {
        base: String,
        captured: std::sync::Arc<tokio::sync::Mutex<Vec<(String, String)>>>,
        task: tokio::task::JoinHandle<()>,
    }

    impl MockHttpServer {
        async fn spawn(routes: HashMap<(String, String), (u16, String)>) -> Self {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let captured = std::sync::Arc::new(tokio::sync::Mutex::new(Vec::new()));
            let cap_clone = captured.clone();
            let task = tokio::spawn(async move {
                while let Ok((mut s, _)) = listener.accept().await {
                    let routes = routes.clone();
                    let cap = cap_clone.clone();
                    tokio::spawn(async move {
                        let mut buf = Vec::with_capacity(4096);
                        let mut chunk = [0u8; 4096];
                        let split = loop {
                            match s.read(&mut chunk).await {
                                Ok(0) | Err(_) => return,
                                Ok(n) => {
                                    buf.extend_from_slice(&chunk[..n]);
                                    if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                                        break p;
                                    }
                                }
                            }
                        };
                        let head = String::from_utf8_lossy(&buf[..split]).into_owned();
                        let mut rest = buf.split_off(split + 4);
                        let content_len = head
                            .lines()
                            .find_map(|l| {
                                l.to_ascii_lowercase()
                                    .strip_prefix("content-length:")
                                    .and_then(|v| v.trim().parse::<usize>().ok())
                            })
                            .unwrap_or(0);
                        while rest.len() < content_len {
                            match s.read(&mut chunk).await {
                                Ok(0) | Err(_) => return,
                                Ok(n) => rest.extend_from_slice(&chunk[..n]),
                            }
                        }
                        let body = String::from_utf8_lossy(&rest[..content_len.min(rest.len())])
                            .into_owned();
                        let req_line = head.lines().next().unwrap_or("").to_string();
                        let mut parts = req_line.split_whitespace();
                        let method = parts.next().unwrap_or("").to_string();
                        let path = parts.next().unwrap_or("").to_string();
                        cap.lock().await.push((format!("{method} {path}"), body));

                        let (status, rbody) = routes
                            .get(&(method, path))
                            .cloned()
                            .unwrap_or((404, "{\"error\":\"not found\"}".into()));
                        let reason = if status == 200 { "OK" } else { "ERR" };
                        let resp = format!(
                            "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{rbody}",
                            rbody.len()
                        );
                        let _ = s.write_all(resp.as_bytes()).await;
                    });
                }
            });
            Self {
                base: format!("http://{addr}"),
                captured,
                task,
            }
        }
    }

    impl Drop for MockHttpServer {
        fn drop(&mut self) {
            self.task.abort();
        }
    }

    #[test]
    fn test_request_schema_decimal_strings_and_cyclic_guard() {
        let req = SwapInstructionRequest::new_single_tx(
            WSOL,
            USDC,
            200_000_000,
            WALLET,
            bps_to_slippage_percent(50),
            false,
        );
        let j = serde_json::to_value(&req).unwrap();
        // `amount` and `slippagePercent` MUST be JSON strings, never numbers.
        assert!(j["amount"].is_string());
        assert_eq!(j["amount"], "200000000");
        assert_eq!(j["slippagePercent"], "0.5");
        assert_eq!(j["executionMode"], "singleTx");
        assert_eq!(j["enableCyclicArbitrage"], false);
        assert_eq!(j["useOkxSa"], false);

        // MaxIn sweep uses u64::MAX decimal string
        let max_in = SwapInstructionRequest::new_max_in(USDC, WSOL, WALLET, "0.05", false);
        let j_max = serde_json::to_value(&max_in).unwrap();
        assert_eq!(j_max["amount"], "18446744073709551615");
        assert_eq!(j_max["executionMode"], "maxIn");

        // Same mint with enableCyclicArbitrage=false must fail validation
        let mut bad_cyclic = SwapInstructionRequest::new_single_tx(WSOL, WSOL, 1000, WALLET, "0.1", false);
        assert!(bad_cyclic.enable_cyclic_arbitrage);
        bad_cyclic.enable_cyclic_arbitrage = false;
        assert!(matches!(
            bad_cyclic.validate(),
            Err(PallasError::InvalidRequest(_))
        ));
    }

    #[test]
    fn test_compute_fee_diff_bps_and_slot_coherence() {
        // Exact parity
        assert!((compute_fee_diff_bps(100_000, 100_000)).abs() < 1e-9);
        // 10 bps skim (Pallas returns 99_900 instead of 100_000)
        assert!((compute_fee_diff_bps(100_000, 99_900) - 10.0).abs() < 1e-6);
        // Optimistic / stale Pallas quote (-5 bps)
        assert!((compute_fee_diff_bps(100_000, 100_050) + 5.0).abs() < 1e-6);

        // Slot coherence <= 1 passes, >= 2 fails
        assert!(validate_slot_coherence(100, 100, 1).is_ok());
        assert!(validate_slot_coherence(100, 101, 1).is_ok());
        assert!(matches!(
            validate_slot_coherence(98, 100, 1),
            Err(PallasError::SlotMismatch { .. })
        ));
    }

    #[tokio::test]
    async fn test_two_port_ops_and_business_endpoints() {
        let mut biz_routes = HashMap::new();
        let ix_b64 = build_valid_swap_tob_v3_b64(0);
        biz_routes.insert(
            ("POST".into(), "/swap-instruction".into()),
            (
                200,
                serde_json::json!({
                    "code": "0",
                    "msg": "",
                    "data": {
                        "routerResult": {
                            "fromTokenAddress": WSOL,
                            "toTokenAddress": USDC,
                            "fromTokenAmount": "200000000",
                            "toTokenAmount": "30469134",
                            "dexRouterList": []
                        },
                        "instructionLists": [{
                            "programId": ACTIVE_ROUTER,
                            "accounts": [{ "pubkey": WALLET, "isSigner": true, "isWritable": true }],
                            "data": ix_b64
                        }],
                        "addressLookupTableAddresses": [WALLET],
                        "contextSlot": 466115205u64
                    }
                })
                .to_string(),
            ),
        );
        biz_routes.insert(
            ("GET".into(), "/program-id-to-label".into()),
            (
                200,
                serde_json::json!({
                    "code": "0",
                    "msg": "",
                    "data": { "whirLbMiicVdio4qvUfM5KAg6Ct8VwpYzGff3uctyCc": "Orca_Whirlpool" }
                })
                .to_string(),
            ),
        );
        biz_routes.insert(
            ("POST".into(), "/evict-pools".into()),
            (200, "{\"code\":\"0\",\"msg\":\"\"}".into()),
        );

        let mut ops_routes = HashMap::new();
        ops_routes.insert(("GET".into(), "/health".into()), (200, "{\"status\":\"ok\"}".into()));
        ops_routes.insert(("GET".into(), "/ready".into()), (200, "{\"ready\":true}".into()));
        ops_routes.insert(
            ("GET".into(), "/status".into()),
            (200, "{\"contextSlot\":466115205}".into()),
        );

        let biz = MockHttpServer::spawn(biz_routes).await;
        let ops = MockHttpServer::spawn(ops_routes).await;

        let cfg = PallasConfig {
            enabled: true,
            base_url: biz.base.clone(),
            ops_url: ops.base.clone(),
            max_slot_lag: 1,
            ..PallasConfig::default()
        };
        let client = PallasClient::new(&cfg).unwrap();

        assert!(client.health().await.is_ok());
        assert!(client.ready().await.is_ok());
        let st = client.status().await.unwrap();
        assert_eq!(st.context_slot, Some(466115205));

        let req = SwapInstructionRequest::new_single_tx(WSOL, USDC, 200_000_000, WALLET, "0.5", false);
        let resp = client.swap_instruction(&req, Some(466115206)).await.unwrap();
        assert_eq!(resp.router_result.to_token_amount_u64().unwrap(), 30_469_134);
        assert_eq!(resp.instruction_lists.len(), 1);

        // Stale slot (> 1 lag) fails closed with SlotMismatch
        let stale = client.swap_instruction(&req, Some(466115210)).await;
        assert!(matches!(stale, Err(PallasError::SlotMismatch { .. })));

        let labels = client.program_id_to_label().await.unwrap();
        assert_eq!(
            labels.get("whirLbMiicVdio4qvUfM5KAg6Ct8VwpYzGff3uctyCc").map(String::as_str),
            Some("Orca_Whirlpool")
        );

        assert!(client.evict_pools(&[WALLET.to_string()]).await.is_ok());
        assert!(!biz.captured.lock().await.is_empty());
        assert!(matches!(
            client.evict_pools(&[]).await,
            Err(PallasError::InvalidRequest(_))
        ));
    }

    #[tokio::test]
    async fn test_rejects_dead_router_and_hidden_trim_and_503_warming() {
        let mut biz_routes = HashMap::new();
        biz_routes.insert(
            ("POST".into(), "/swap-instruction".into()),
            (
                200,
                serde_json::json!({
                    "code": "0",
                    "msg": "",
                    "data": {
                        "routerResult": {
                            "fromTokenAmount": "100",
                            "toTokenAmount": "100"
                        },
                        "instructionLists": [{
                            "programId": DEAD_OKX_V1_ROUTER_PROGRAM,
                            "accounts": [],
                            "data": ""
                        }],
                        "contextSlot": 100
                    }
                })
                .to_string(),
            ),
        );
        let mut ops_routes = HashMap::new();
        ops_routes.insert(("GET".into(), "/ready".into()), (503, "warming".into()));

        let biz = MockHttpServer::spawn(biz_routes).await;
        let ops = MockHttpServer::spawn(ops_routes).await;
        let client = PallasClient::new(&PallasConfig {
            enabled: true,
            base_url: biz.base.clone(),
            ops_url: ops.base.clone(),
            ..PallasConfig::default()
        })
        .unwrap();

        assert!(matches!(
            client.ready().await,
            Err(PallasError::NotReady { status: 503, .. })
        ));

        let req = SwapInstructionRequest::new_single_tx(WSOL, USDC, 100, WALLET, "0.5", false);
        assert!(matches!(
            client.swap_instruction(&req, None).await,
            Err(PallasError::DeadRouterProgram(_))
        ));

        // Now test hidden trim_rate rejection
        let mut trim_routes = HashMap::new();
        trim_routes.insert(
            ("POST".into(), "/swap-instruction".into()),
            (
                200,
                serde_json::json!({
                    "code": "0",
                    "msg": "",
                    "data": {
                        "routerResult": {
                            "fromTokenAmount": "200000000",
                            "toTokenAmount": "30000000"
                        },
                        "instructionLists": [{
                            "programId": ACTIVE_ROUTER,
                            "accounts": [{ "pubkey": WALLET, "isSigner": true, "isWritable": true }],
                            "data": build_valid_swap_tob_v3_b64(3)
                        }],
                        "contextSlot": 100
                    }
                })
                .to_string(),
            ),
        );
        let biz2 = MockHttpServer::spawn(trim_routes).await;
        let client2 = PallasClient::new(&PallasConfig {
            enabled: true,
            base_url: biz2.base.clone(),
            ops_url: ops.base.clone(),
            ..PallasConfig::default()
        })
        .unwrap();
        assert!(matches!(
            client2.swap_instruction(&req, None).await,
            Err(PallasError::HiddenFeeOrTrim { trim_rate: 3, .. })
        ));
    }
}
