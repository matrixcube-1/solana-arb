//! Outbound Dual-Mode OFA Transport (Kolibrio Frankfurt, Helius Backrun Rebates, bloXroute OFA).
//!
//! Verified against official `kolibrio.xyz` / `docs.kolibrio.xyz` Solana Orderflow Service spec:
//! - Official regional endpoints:
//!   - Frankfurt (EU colocation primary): `https://fra-sol-rpc.kolibr.io/`
//!   - Amsterdam (Global / Main default): `https://sol-rpc.kolibr.io/`
//!   - New York: `https://ny-sol-rpc.kolibr.io/`
//!   - Salt Lake City: `https://slc-sol-rpc.kolibr.io/`
//!   - Tokyo: `https://tokyo-sol-rpc.kolibr.io/`
//! - Standard Solana JSON-RPC 2.0 `sendTransaction` body (`base64` default, `base58` optional)
//!   with Kolibrio routing & monetization parameters passed via URL query string:
//!   - `rev_recv=<SOLANA_PUBKEY>` (mandatory SOL revenue-share recipient)
//!   - `tx_broadcast_mode=backrun_only | public | jito | subsidy | tips_rebate`
//!   - `frontrun_protection=true | false` (adaptive malicious-leader filtering)
//!   - `delay_ms=<MS>` (auction window hold budget, Kolibrio default `50` ms)
//! - Authentication: `Authorization: <KOLIBRIO_GUID>` (or `Bearer <TOKEN>`, `x-api-key: <KEY>`,
//!   or `?api_key=<KEY>` query parameter; mandatory for `subsidy` and `tips_rebate`).
//! - Explicit `dry_run: bool` Stage-1 shadow-mode guard: validates V0 `<= 1,232 B` bounds, builds
//!   and serializes the exact target URL + JSON-RPC wire payload, and returns a deterministic
//!   `dry-run-kolibrio-...` [`SubmissionReceipt`] with **zero** network socket / HTTP transmission.

use crate::{OfaAndB2bTransport, SubmissionReceipt};
use anyhow::{anyhow, bail, Context, Result};
use arb_b2b_engine::{OfaSubmissionConfig, SignedV0Payload};
use async_trait::async_trait;
use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use serde_json::{json, Value};
use std::fmt;
use std::time::{Duration, Instant};

/// Official Kolibrio Solana OFA regional endpoint in Frankfurt (`docs.kolibrio.xyz`).
pub const KOLIBRIO_SOL_RPC_FRA: &str = "https://fra-sol-rpc.kolibr.io/";
/// Official Kolibrio Solana OFA global/main endpoint in Amsterdam (`docs.kolibrio.xyz`).
pub const KOLIBRIO_SOL_RPC_GLOBAL: &str = "https://sol-rpc.kolibr.io/";
/// Official Kolibrio Solana OFA regional endpoint in New York (`docs.kolibrio.xyz`).
pub const KOLIBRIO_SOL_RPC_NY: &str = "https://ny-sol-rpc.kolibr.io/";
/// Official Kolibrio Solana OFA regional endpoint in Salt Lake City (`docs.kolibrio.xyz`).
pub const KOLIBRIO_SOL_RPC_SLC: &str = "https://slc-sol-rpc.kolibr.io/";
/// Official Kolibrio Solana OFA regional endpoint in Tokyo (`docs.kolibrio.xyz`).
pub const KOLIBRIO_SOL_RPC_TOKYO: &str = "https://tokyo-sol-rpc.kolibr.io/";

/// Hard Agave / Solana IPv6 MTU serialized VersionedTransaction (`V0`) wire ceiling.
pub const MAX_SOLANA_V0_WIRE_BYTES: usize = 1_232;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OfaProviderFlavor {
    KolibrioFrankfurt,
    HeliusBackrunRebate,
    BloxrouteOfa,
}

impl OfaProviderFlavor {
    pub const fn channel_label(self) -> &'static str {
        match self {
            Self::KolibrioFrankfurt => "ofa_kolibrio_fra",
            Self::HeliusBackrunRebate => "ofa_helius_fra_rebate",
            Self::BloxrouteOfa => "ofa_bloxroute",
        }
    }

    pub const fn dry_run_slug(self) -> &'static str {
        match self {
            Self::KolibrioFrankfurt => "kolibrio",
            Self::HeliusBackrunRebate => "helius",
            Self::BloxrouteOfa => "bloxroute",
        }
    }

    pub const fn supports_backrun_only_hold(self) -> bool {
        matches!(self, Self::KolibrioFrankfurt | Self::BloxrouteOfa)
    }

    pub fn from_config_str(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "kolibrio" | "kolibrio_fra" | "kolibrio_ofa" => Some(Self::KolibrioFrankfurt),
            "helius" | "helius_rebate" => Some(Self::HeliusBackrunRebate),
            "bloxroute" | "bloxroute_ofa" => Some(Self::BloxrouteOfa),
            _ => None,
        }
    }
}

/// Wire transaction encoding for standard Solana `sendTransaction` on Kolibrio OFA.
/// `Base64` is recommended (and required for full `1,232 B` V0 transactions).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum KolibrioTxEncoding {
    #[default]
    Base64,
    Base58,
}

impl KolibrioTxEncoding {
    pub const fn as_rpc_str(self) -> &'static str {
        match self {
            Self::Base64 => "base64",
            Self::Base58 => "base58",
        }
    }
}

/// Official `tx_broadcast_mode` URL query parameter values on Kolibrio Solana OFA (`docs.kolibrio.xyz`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KolibrioBroadcastMode {
    /// Holds target tx; only broadcasts inside a winning arbitrage bundle (`tx_broadcast_mode=backrun_only`).
    BackrunOnly,
    /// Broadcasts via public RPCs / SWQoS after the auction window (`tx_broadcast_mode=public`).
    Public,
    /// Forwards target tx to Jito (requires `Authorization` GUID / `api_key` to avoid public TPU fallback, plus a Jito tip instruction inside tx, `tx_broadcast_mode=jito`).
    Jito,
    /// Submits to Jito packaged with a Kolibrio subsidy tx (requires `Authorization` GUID, `tx_broadcast_mode=subsidy`).
    Subsidy,
    /// Dual-path Jito + SWQoS with partial tip rebate (requires `Authorization` GUID, `tx_broadcast_mode=tips_rebate`).
    TipsRebate,
}

impl KolibrioBroadcastMode {
    pub const fn as_query_str(self) -> &'static str {
        match self {
            Self::BackrunOnly => "backrun_only",
            Self::Public => "public",
            Self::Jito => "jito",
            Self::Subsidy => "subsidy",
            Self::TipsRebate => "tips_rebate",
        }
    }

    pub fn from_query_str(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "backrun_only" => Some(Self::BackrunOnly),
            "public" => Some(Self::Public),
            "jito" => Some(Self::Jito),
            "subsidy" => Some(Self::Subsidy),
            "tips_rebate" => Some(Self::TipsRebate),
            _ => None,
        }
    }

    /// Per Kolibrio behavior and live safety guarantees, `jito`, `subsidy`, and `tips_rebate`
    /// require explicit partner authentication (`Authorization` GUID or `api_key`) so unauthenticated
    /// requests never degrade silently onto public TPU propagation.
    pub const fn requires_auth(self) -> bool {
        matches!(self, Self::Jito | Self::Subsidy | Self::TipsRebate)
    }
}

/// Optional Kolibrio OFA query controls layered onto the endpoint URL.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct KolibrioQueryOptions {
    /// Explicit override for `tx_broadcast_mode` in `FullAtomicCapture` mode.
    /// (`BackrunOnlySignal` always enforces `tx_broadcast_mode=backrun_only`).
    pub atomic_broadcast_mode: Option<KolibrioBroadcastMode>,
    /// Maximum auction hold duration in ms (`delay_ms`, Kolibrio default `50`).
    pub delay_ms: Option<u64>,
    /// Adaptive malicious-leader filtering (`frontrun_protection=true|false`).
    pub frontrun_protection: Option<bool>,
}

/// Normalize a Kolibrio Solana OFA endpoint URL:
/// - Defaults empty string to official Frankfurt `https://fra-sol-rpc.kolibr.io/`
/// - Upgrades legacy `fra-solana.kolibr.io` / `sol-rpc.kolibri.io` hostnames to `fra-sol-rpc.kolibr.io` / `sol-rpc.kolibr.io`
/// - Ensures a trailing `/` path separator on bare authorities before `?query` or end-of-URL.
pub fn normalize_kolibrio_endpoint_url(base_endpoint: &str) -> String {
    let trimmed = base_endpoint.trim();
    if trimmed.is_empty() {
        return KOLIBRIO_SOL_RPC_FRA.to_string();
    }
    let upgraded = trimmed
        .replacen("://fra-solana.kolibr.io", "://fra-sol-rpc.kolibr.io", 1)
        .replacen("://sol-rpc.kolibri.io", "://sol-rpc.kolibr.io", 1);

    if let Some(scheme_idx) = upgraded.find("://") {
        let after_scheme = &upgraded[scheme_idx + 3..];
        let delim_idx = after_scheme.find(['?', '#']);
        let authority_and_path = match delim_idx {
            Some(pos) => &after_scheme[..pos],
            None => after_scheme,
        };
        if !authority_and_path.contains('/') {
            return match delim_idx {
                Some(pos) => {
                    let abs_pos = scheme_idx + 3 + pos;
                    format!("{}/{}", &upgraded[..abs_pos], &upgraded[abs_pos..])
                }
                None => format!("{upgraded}/"),
            };
        }
    }
    upgraded
}

fn upsert_query_pair(pairs: &mut Vec<(String, String)>, key: &str, val: String, overwrite: bool) {
    if let Some(existing) = pairs
        .iter_mut()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
    {
        if overwrite || existing.1.is_empty() {
            existing.1 = val;
        }
    } else {
        pairs.push((key.to_string(), val));
    }
}

/// Build the verified `kolibr.io` OFA target URL with `rev_recv`, `tx_broadcast_mode`,
/// `frontrun_protection`, and optional `delay_ms` query parameters.
pub fn build_kolibrio_ofa_url(
    base_endpoint: &str,
    mode: &OfaSubmissionConfig,
    opts: &KolibrioQueryOptions,
) -> String {
    let normalized = normalize_kolibrio_endpoint_url(base_endpoint);
    let (without_frag, fragment_opt) = match normalized.find('#') {
        Some(idx) => (&normalized[..idx], Some(&normalized[idx..])),
        None => (normalized.as_str(), None),
    };
    let (base_path, raw_query_opt) = match without_frag.find('?') {
        Some(idx) => (&without_frag[..idx], Some(&without_frag[idx + 1..])),
        None => (without_frag, None),
    };

    let mut pairs: Vec<(String, String)> = Vec::new();
    if let Some(q) = raw_query_opt {
        for part in q.split('&') {
            if part.is_empty() {
                continue;
            }
            match part.find('=') {
                Some(eq) => pairs.push((part[..eq].to_string(), part[eq + 1..].to_string())),
                None => pairs.push((part.to_string(), String::new())),
            }
        }
    }

    let rev_recv = match mode {
        OfaSubmissionConfig::FullAtomicCapture {
            rev_recv_address, ..
        }
        | OfaSubmissionConfig::BackrunOnlySignal { rev_recv_address } => {
            rev_recv_address.to_string()
        }
    };
    upsert_query_pair(&mut pairs, "rev_recv", rev_recv, false);

    match mode {
        OfaSubmissionConfig::BackrunOnlySignal { .. } => {
            // Fail-safe invariant: BackrunOnlySignal MUST always enforce `tx_broadcast_mode=backrun_only`
            // so a misconfigured base URL can never leak a signal transaction standalone.
            upsert_query_pair(
                &mut pairs,
                "tx_broadcast_mode",
                KolibrioBroadcastMode::BackrunOnly.as_query_str().to_string(),
                true,
            );
            if let Some(fp) = opts.frontrun_protection {
                upsert_query_pair(&mut pairs, "frontrun_protection", fp.to_string(), true);
            }
        }
        OfaSubmissionConfig::FullAtomicCapture { .. } => {
            if let Some(bm) = opts.atomic_broadcast_mode {
                upsert_query_pair(
                    &mut pairs,
                    "tx_broadcast_mode",
                    bm.as_query_str().to_string(),
                    true,
                );
            } else {
                upsert_query_pair(
                    &mut pairs,
                    "tx_broadcast_mode",
                    KolibrioBroadcastMode::Public.as_query_str().to_string(),
                    false,
                );
            }
            match opts.frontrun_protection {
                Some(fp) => {
                    upsert_query_pair(&mut pairs, "frontrun_protection", fp.to_string(), true)
                }
                None => upsert_query_pair(&mut pairs, "frontrun_protection", "true".into(), false),
            }
        }
    }

    if let Some(delay_ms) = opts.delay_ms {
        upsert_query_pair(&mut pairs, "delay_ms", delay_ms.to_string(), true);
    }

    let mut out = String::with_capacity(normalized.len() + 96);
    out.push_str(base_path);
    if !pairs.is_empty() {
        out.push('?');
        for (i, (k, v)) in pairs.iter().enumerate() {
            if i > 0 {
                out.push('&');
            }
            out.push_str(k);
            out.push('=');
            out.push_str(v);
        }
    }
    if let Some(frag) = fragment_opt {
        out.push_str(frag);
    }
    out
}

/// Validate `<= 1,232 B` V0 wire bounds and encode the signed transaction in `base64` or `base58`.
pub fn encode_kolibrio_wire_tx(
    payload: &SignedV0Payload,
    encoding: KolibrioTxEncoding,
) -> Result<String> {
    if payload.raw_tx_bytes.is_empty() {
        bail!("SignedV0Payload raw_tx_bytes is empty");
    }
    if payload.raw_tx_bytes.len() > MAX_SOLANA_V0_WIRE_BYTES {
        bail!(
            "SignedV0Payload exceeds Solana V0 1232-byte MTU limit ({} B > {} B)",
            payload.raw_tx_bytes.len(),
            MAX_SOLANA_V0_WIRE_BYTES
        );
    }
    match encoding {
        KolibrioTxEncoding::Base64 => {
            if !payload.base64_tx.trim().is_empty() {
                Ok(payload.base64_tx.trim().to_string())
            } else {
                Ok(B64.encode(&payload.raw_tx_bytes))
            }
        }
        KolibrioTxEncoding::Base58 => Ok(bs58::encode(&payload.raw_tx_bytes).into_string()),
    }
}

/// Build the standard Solana JSON-RPC 2.0 `sendTransaction` payload for Kolibrio OFA
/// with explicit `base64` or `base58` encoding.
pub fn build_kolibrio_jsonrpc_body_with_encoding(
    request_id: u64,
    encoded_tx: &str,
    encoding: KolibrioTxEncoding,
) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": request_id,
        "method": "sendTransaction",
        "params": [
            encoded_tx,
            {
                "encoding": encoding.as_rpc_str(),
                "skipPreflight": true,
                "maxRetries": 0
            }
        ]
    })
}

/// Build the standard Solana JSON-RPC 2.0 `sendTransaction` body (`base64` wire encoding)
/// for Kolibrio OFA. Note: per `docs.kolibrio.xyz`, `rev_recv` and `tx_broadcast_mode`
/// belong on the URL query string (see [`build_kolibrio_ofa_url_and_body`]), keeping
/// `params[1]` strictly conformant with Solana's `RpcSendTransactionConfig`.
pub fn build_kolibrio_jsonrpc_body(
    request_id: u64,
    base64_tx: &str,
    _mode: &OfaSubmissionConfig,
) -> Value {
    build_kolibrio_jsonrpc_body_with_encoding(request_id, base64_tx, KolibrioTxEncoding::Base64)
}

/// Build both the verified Kolibrio OFA URL (`?rev_recv=...&tx_broadcast_mode=...`) and
/// standard Solana `sendTransaction` JSON-RPC 2.0 body.
pub fn build_kolibrio_ofa_url_and_body(
    base_endpoint: &str,
    request_id: u64,
    encoded_tx: &str,
    encoding: KolibrioTxEncoding,
    mode: &OfaSubmissionConfig,
    opts: &KolibrioQueryOptions,
) -> (String, Value) {
    let url = build_kolibrio_ofa_url(base_endpoint, mode, opts);
    let body = build_kolibrio_jsonrpc_body_with_encoding(request_id, encoded_tx, encoding);
    (url, body)
}

pub fn build_helius_rebate_url_and_body(
    base_endpoint: &str,
    request_id: u64,
    base64_tx: &str,
    mode: &OfaSubmissionConfig,
) -> (String, Value) {
    let rev_recv = match mode {
        OfaSubmissionConfig::FullAtomicCapture {
            rev_recv_address, ..
        }
        | OfaSubmissionConfig::BackrunOnlySignal { rev_recv_address } => {
            rev_recv_address.to_string()
        }
    };

    let sep = if base_endpoint.contains('?') { '&' } else { '?' };
    let url = if base_endpoint.contains("rebate-address=") {
        base_endpoint.to_string()
    } else {
        format!("{base_endpoint}{sep}rebate-address={rev_recv}")
    };

    let body = json!({
        "jsonrpc": "2.0",
        "id": request_id,
        "method": "sendTransaction",
        "params": [
            base64_tx,
            {
                "encoding": "base64",
                "skipPreflight": true,
                "maxRetries": 0
            }
        ]
    });
    (url, body)
}

pub fn build_bloxroute_submit_body(base64_tx: &str, mode: &OfaSubmissionConfig) -> Value {
    let (rev_recv, backrun_only) = match mode {
        OfaSubmissionConfig::FullAtomicCapture {
            rev_recv_address, ..
        } => (rev_recv_address.to_string(), false),
        OfaSubmissionConfig::BackrunOnlySignal { rev_recv_address } => {
            (rev_recv_address.to_string(), true)
        }
    };

    json!({
        "transaction": {
            "content": base64_tx
        },
        "frontRunningProtection": true,
        "useStakedRPCs": true,
        "skipPreFlight": true,
        "revenueAddress": rev_recv,
        "backrunOnly": backrun_only
    })
}

fn url_contains_api_key_query(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    for key in ["?api_key=", "&api_key=", "?api-key=", "&api-key=", "?apikey=", "&apikey="] {
        if let Some(idx) = lower.find(key) {
            let after = idx + key.len();
            if after < lower.len() && !matches!(lower.as_bytes()[after], b'&' | b'#') {
                return true;
            }
        }
    }
    false
}

fn extract_kolibrio_broadcast_mode_from_url(url: &str) -> Option<KolibrioBroadcastMode> {
    let q_start = url.find('?')? + 1;
    let query = match url[q_start..].find('#') {
        Some(end) => &url[q_start..q_start + end],
        None => &url[q_start..],
    };
    for part in query.split('&') {
        if let Some(eq) = part.find('=') {
            if part[..eq].eq_ignore_ascii_case("tx_broadcast_mode") {
                return KolibrioBroadcastMode::from_query_str(&part[eq + 1..]);
            }
        }
    }
    None
}

fn apply_ofa_auth_header(
    req: reqwest::RequestBuilder,
    auth_header: &Option<String>,
) -> reqwest::RequestBuilder {
    let Some(ref raw) = auth_header else {
        return req;
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return req;
    }
    if let Some(colon) = trimmed.find(':') {
        let maybe_name = trimmed[..colon].trim();
        if maybe_name.eq_ignore_ascii_case("x-api-key")
            || maybe_name.eq_ignore_ascii_case("apikey")
            || maybe_name.eq_ignore_ascii_case("authorization")
        {
            let val = trimmed[colon + 1..].trim();
            if !val.is_empty() {
                if maybe_name.eq_ignore_ascii_case("authorization") {
                    return req.header("Authorization", val);
                } else {
                    return req.header(maybe_name, val);
                }
            }
        }
    }
    req.header("Authorization", trimmed)
}

/// Outbound HTTP/2 keep-alive OFA Dual-Mode client (`TCP_NODELAY` + 20s HTTP/2 ping keep-alive)
/// with built-in Stage-1 `dry_run` zero-network-broadcast shadow guard.
pub struct OfaDualModeHttpTransport {
    flavor: OfaProviderFlavor,
    endpoint_url: String,
    auth_header: Option<String>,
    default_mode: OfaSubmissionConfig,
    dry_run: bool,
    kolibrio_encoding: KolibrioTxEncoding,
    kolibrio_options: KolibrioQueryOptions,
    client: reqwest::Client,
}

impl fmt::Debug for OfaDualModeHttpTransport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let masked_auth = match self.auth_header {
            Some(ref s) if !s.trim().is_empty() => Some("<REDACTED>"),
            Some(_) => Some(""),
            None => None,
        };
        f.debug_struct("OfaDualModeHttpTransport")
            .field("flavor", &self.flavor)
            .field("endpoint_url", &arb_config::redact_url(&self.endpoint_url))
            .field("auth_header", &masked_auth)
            .field("default_mode", &self.default_mode)
            .field("dry_run", &self.dry_run)
            .field("kolibrio_encoding", &self.kolibrio_encoding)
            .field("kolibrio_options", &self.kolibrio_options)
            .finish()
    }
}

impl OfaDualModeHttpTransport {
    pub fn new(
        flavor: OfaProviderFlavor,
        endpoint_url: impl Into<String>,
        auth_header: Option<String>,
        default_mode: OfaSubmissionConfig,
        timeout_ms: u64,
    ) -> Result<Self> {
        if matches!(default_mode, OfaSubmissionConfig::BackrunOnlySignal { .. })
            && !flavor.supports_backrun_only_hold()
        {
            bail!(
                "OFA provider {} does not support BackrunOnlySignal hold mode (would broadcast immediately)",
                flavor.channel_label()
            );
        }

        let raw_endpoint = endpoint_url.into();
        let normalized_endpoint = match flavor {
            OfaProviderFlavor::KolibrioFrankfurt => normalize_kolibrio_endpoint_url(&raw_endpoint),
            OfaProviderFlavor::HeliusBackrunRebate | OfaProviderFlavor::BloxrouteOfa => {
                raw_endpoint.trim().to_string()
            }
        };

        let client = reqwest::Client::builder()
            .tcp_nodelay(true)
            .pool_idle_timeout(Duration::from_secs(90))
            .http2_keep_alive_interval(Duration::from_secs(20))
            .http2_keep_alive_while_idle(true)
            .timeout(Duration::from_millis(timeout_ms.max(50)))
            .build()
            .context("failed to build HTTP/2 OFA Dual-Mode client")?;

        Ok(Self {
            flavor,
            endpoint_url: normalized_endpoint,
            auth_header,
            default_mode,
            dry_run: false,
            kolibrio_encoding: KolibrioTxEncoding::Base64,
            kolibrio_options: KolibrioQueryOptions::default(),
            client,
        })
    }

    /// Enable or disable Stage-1 shadow-mode `dry_run`.
    /// When `dry_run == true`, [`Self::submit_signed_v0_with_mode`] validates all wire bounds,
    /// formats and serializes the exact JSON-RPC payload + URL, and returns a deterministic
    /// `dry-run-kolibrio-...` receipt without opening any TCP connection or transmitting over HTTP.
    pub fn with_dry_run(mut self, dry_run: bool) -> Self {
        self.dry_run = dry_run;
        self
    }

    pub fn set_dry_run(&mut self, dry_run: bool) {
        self.dry_run = dry_run;
    }

    pub const fn is_dry_run(&self) -> bool {
        self.dry_run
    }

    pub fn with_kolibrio_encoding(mut self, encoding: KolibrioTxEncoding) -> Self {
        self.kolibrio_encoding = encoding;
        self
    }

    pub const fn kolibrio_encoding(&self) -> KolibrioTxEncoding {
        self.kolibrio_encoding
    }

    pub fn with_kolibrio_options(mut self, options: KolibrioQueryOptions) -> Self {
        self.kolibrio_options = options;
        self
    }

    pub const fn kolibrio_options(&self) -> KolibrioQueryOptions {
        self.kolibrio_options
    }

    pub fn endpoint_url(&self) -> &str {
        &self.endpoint_url
    }

    pub const fn mode(&self) -> OfaSubmissionConfig {
        self.default_mode
    }

    /// Validate wire invariants and construct the exact `(target_url, json_body)` pair
    /// without performing any network I/O.
    pub fn prepare_wire_request(
        &self,
        payload: &SignedV0Payload,
        mode: &OfaSubmissionConfig,
    ) -> Result<(String, Value)> {
        if matches!(mode, OfaSubmissionConfig::BackrunOnlySignal { .. })
            && !self.flavor.supports_backrun_only_hold()
        {
            bail!(
                "OFA provider {} rejects BackrunOnlySignal (no server-side hold queue)",
                self.flavor.channel_label()
            );
        }
        if payload.raw_tx_bytes.is_empty() {
            bail!("OFA payload raw_tx_bytes cannot be empty");
        }
        if payload.raw_tx_bytes.len() > MAX_SOLANA_V0_WIRE_BYTES {
            bail!(
                "OFA payload exceeds 1232-byte Solana V0 MTU ({} B)",
                payload.raw_tx_bytes.len()
            );
        }
        if payload.signature_b58.trim().is_empty() {
            bail!("OFA payload signature_b58 cannot be empty");
        }

        let req_id = payload.opportunity.opportunity_id.max(1);
        let (target_url, body) = match self.flavor {
            OfaProviderFlavor::KolibrioFrankfurt => {
                let encoded_tx = encode_kolibrio_wire_tx(payload, self.kolibrio_encoding)?;
                let (mut url, rpc_body) = build_kolibrio_ofa_url_and_body(
                    &self.endpoint_url,
                    req_id,
                    &encoded_tx,
                    self.kolibrio_encoding,
                    mode,
                    &self.kolibrio_options,
                );
                if !(url.starts_with("https://") || url.starts_with("http://")) {
                    bail!(
                        "Kolibrio OFA endpoint must use http(s):// scheme (got {})",
                        arb_config::redact_url(&url)
                    );
                }
                if !url_contains_api_key_query(&url) {
                    if let Some(raw_auth) = self.auth_header.as_deref().map(str::trim) {
                        if !raw_auth.is_empty()
                            && !raw_auth.contains(':')
                            && !raw_auth.to_ascii_lowercase().starts_with("bearer ")
                        {
                            let sep = if url.contains('?') { '&' } else { '?' };
                            if let Some(frag_idx) = url.find('#') {
                                let suffix = url[frag_idx..].to_string();
                                url.truncate(frag_idx);
                                url.push(sep);
                                url.push_str("api_key=");
                                url.push_str(raw_auth);
                                url.push_str(&suffix);
                            } else {
                                url.push(sep);
                                url.push_str("api_key=");
                                url.push_str(raw_auth);
                            }
                        }
                    }
                }
                if let Some(bm) = extract_kolibrio_broadcast_mode_from_url(&url) {
                    if bm.requires_auth() && !self.dry_run {
                        let has_header_auth = self
                            .auth_header
                            .as_ref()
                            .map(|s| !s.trim().is_empty())
                            .unwrap_or(false);
                        if !has_header_auth && !url_contains_api_key_query(&url) {
                            bail!(
                                "Kolibrio tx_broadcast_mode={} requires an Authorization GUID header or api_key query parameter",
                                bm.as_query_str()
                            );
                        }
                    }
                }
                (url, rpc_body)
            }
            OfaProviderFlavor::HeliusBackrunRebate => {
                let encoded_tx = encode_kolibrio_wire_tx(payload, KolibrioTxEncoding::Base64)?;
                build_helius_rebate_url_and_body(&self.endpoint_url, req_id, &encoded_tx, mode)
            }
            OfaProviderFlavor::BloxrouteOfa => {
                let encoded_tx = encode_kolibrio_wire_tx(payload, KolibrioTxEncoding::Base64)?;
                (
                    self.endpoint_url.clone(),
                    build_bloxroute_submit_body(&encoded_tx, mode),
                )
            }
        };

        Ok((target_url, body))
    }

    fn build_dry_run_provider_id(
        &self,
        req_id: u64,
        signature_b58: &str,
        mode: &OfaSubmissionConfig,
    ) -> String {
        let mode_slug = match mode {
            OfaSubmissionConfig::FullAtomicCapture { .. } => "atomic",
            OfaSubmissionConfig::BackrunOnlySignal { .. } => "backrun-only",
        };
        format!(
            "dry-run-{}-{mode_slug}-{req_id}-{signature_b58}",
            self.flavor.dry_run_slug()
        )
    }

    /// Submit a signed V0 payload overriding `OfaSubmissionConfig` per opportunity over the same warm HTTP/2 pool.
    /// In Stage-1 `dry_run` mode, validates & serializes the exact wire JSON-RPC request and returns
    /// a deterministic `dry-run-kolibrio-...` receipt without performing any network broadcast.
    pub async fn submit_signed_v0_with_mode(
        &self,
        payload: &SignedV0Payload,
        mode: &OfaSubmissionConfig,
    ) -> Result<SubmissionReceipt> {
        let t0 = Instant::now();
        let req_id = payload.opportunity.opportunity_id.max(1);
        let (target_url, body) = self.prepare_wire_request(payload, mode)?;
        let wire_bytes =
            serde_json::to_vec(&body).context("failed to serialize OFA JSON-RPC wire payload")?;

        if self.dry_run {
            let elapsed_us = u64::try_from(t0.elapsed().as_micros()).unwrap_or(u64::MAX);
            let dry_id = self.build_dry_run_provider_id(req_id, &payload.signature_b58, mode);
            return Ok(SubmissionReceipt {
                channel: self.channel_name().to_string(),
                signature_b58: payload.signature_b58.clone(),
                provider_id: Some(dry_id),
                accepted: !wire_bytes.is_empty(),
                elapsed_us,
            });
        }

        let req = self
            .client
            .post(&target_url)
            .header("Content-Type", "application/json")
            .body(wire_bytes);
        let req = apply_ofa_auth_header(req, &self.auth_header);

        let resp = req.send().await.map_err(|e| {
            anyhow!(
                "OFA HTTP send failed on {}: {}",
                self.channel_name(),
                arb_config::redact_err_str(&e.to_string())
            )
        })?;
        let status = resp.status();
        let json_resp: Value = resp
            .json()
            .await
            .unwrap_or_else(|_| json!({ "http_status": status.as_u16() }));

        if !status.is_success() {
            return Err(anyhow!(
                "{} HTTP {}: {}",
                self.channel_name(),
                status,
                arb_config::redact_err_str(&json_resp.to_string())
            ));
        }
        if let Some(err_obj) = json_resp.get("error") {
            return Err(anyhow!(
                "{} JSON-RPC error: {}",
                self.channel_name(),
                arb_config::redact_err_str(&err_obj.to_string())
            ));
        }

        let result_val = json_resp.get("result").filter(|v| !v.is_null()).ok_or_else(|| {
            anyhow!(
                "{} missing/null JSON-RPC result field: {}",
                self.channel_name(),
                arb_config::redact_err_str(&json_resp.to_string())
            )
        })?;
        let provider_id = result_val
            .as_str()
            .or_else(|| result_val.get("signature").and_then(Value::as_str))
            .or_else(|| result_val.get("bundle_id").and_then(Value::as_str))
            .or_else(|| result_val.get("bundleId").and_then(Value::as_str))
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .ok_or_else(|| {
                anyhow!(
                    "{} JSON-RPC result lacked non-empty signature/bundle_id: {}",
                    self.channel_name(),
                    arb_config::redact_err_str(&result_val.to_string())
                )
            })?;

        let elapsed_us = u64::try_from(t0.elapsed().as_micros()).unwrap_or(u64::MAX);
        Ok(SubmissionReceipt {
            channel: self.channel_name().to_string(),
            signature_b58: payload.signature_b58.clone(),
            provider_id: Some(provider_id),
            accepted: true,
            elapsed_us,
        })
    }
}

#[async_trait]
impl OfaAndB2bTransport for OfaDualModeHttpTransport {
    fn channel_name(&self) -> &'static str {
        self.flavor.channel_label()
    }

    async fn submit_signed_v0(&self, payload: &SignedV0Payload) -> Result<SubmissionReceipt> {
        self.submit_signed_v0_with_mode(payload, &self.default_mode)
            .await
    }
}
