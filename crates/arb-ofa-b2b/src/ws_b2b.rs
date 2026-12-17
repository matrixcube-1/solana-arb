//! Inbound B2B Pre-Block WebSocket Gateway (`< 2 ms` RAM Solver -> Signed V0 Reply).
//!
//! Hardened for Frankfurt colocation & official `kolibrio.xyz` Searcher Auction signals:
//! - **`TCP_NODELAY` (`disable_nagle = true`)** eliminating `+40 ms` Linux Nagle + delayed-ACK stalls.
//! - Exact JSON-RPC 2.0 `"id"` type preservation (`Number` vs `String`) across object `params`,
//!   single-element array `params: [{...}]`, and PubSub `params.result` signal notifications.
//! - Unsigned transaction signal decoding (`base64` or `base58`) + Kolibrio `delay_ms` (`30–100 ms`,
//!   default `50 ms`) pre/post-solve auction window guard and `rev_recv` settlement preservation.
//! - Explicit Stage-1 `dry_run: bool` shadow-mode guard ([`prepare_outbound_b2b_reply`],
//!   [`run_b2b_websocket_session_with_dry_run`], [`run_b2b_websocket_supervisor_with_dry_run`])
//!   that validates V0 `<= 1,232 B` bounds, serializes the exact JSON-RPC reply payload, and
//!   produces a deterministic `dry-run-kolibrio-...` [`SubmissionReceipt`] without transmitting
//!   any outbound transaction frame over the WebSocket.
//! - `15 s` outbound `Ping` heartbeat, `45 s` idle read timeout, `50 ms` write timeout, secret-redacted
//!   `Debug`/logs, and `100 ms -> 5 s` exponential-backoff reconnect supervisor.

use crate::ofa_dual::MAX_SOLANA_V0_WIRE_BYTES;
use crate::SubmissionReceipt;
use anyhow::{anyhow, bail, Context, Result};
use arb_b2b_engine::{B2bBidPolicy, OfaSubmissionConfig, SignedV0Payload};
use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use solana_sdk::pubkey::Pubkey;
use std::fmt;
use std::time::{Duration, Instant};
use tokio_tungstenite::tungstenite::Message;
use tracing::{debug, info, warn};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum B2bPartnerKind {
    KolibrioSealedWs,
    FlowraVisibleOoaWs,
    BilateralSenderWs,
}

impl B2bPartnerKind {
    pub const fn label(self) -> &'static str {
        match self {
            Self::KolibrioSealedWs => "b2b_kolibrio_ws",
            Self::FlowraVisibleOoaWs => "b2b_flowra_ooa_ws",
            Self::BilateralSenderWs => "b2b_bilateral_sender_ws",
        }
    }

    pub const fn dry_run_slug(self) -> &'static str {
        match self {
            Self::KolibrioSealedWs => "kolibrio",
            Self::FlowraVisibleOoaWs => "flowra",
            Self::BilateralSenderWs => "bilateral",
        }
    }

    pub fn from_config_str(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "kolibrio" | "kolibrio_ws" | "kolibrio_ofa" | "kolibrio_fra" => {
                Some(Self::KolibrioSealedWs)
            }
            "flowra" | "flowra_ooa" => Some(Self::FlowraVisibleOoaWs),
            "bilateral" | "sender" | "tg_bot" => Some(Self::BilateralSenderWs),
            _ => None,
        }
    }
}

#[derive(Clone)]
pub struct B2bWsSessionConfig {
    pub partner: B2bPartnerKind,
    pub ws_url: String,
    pub auth_bearer: Option<String>,
    pub default_revshare_recipient: Pubkey,
    pub calibrated_rebate_bps: [u16; 4],
    pub flowra_max_rebate_bps: u16,
    pub bilateral_partner_rebate_bps: u16,
}

impl fmt::Debug for B2bWsSessionConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let masked_bearer = match self.auth_bearer {
            Some(ref tok) if !tok.trim().is_empty() => Some("<REDACTED>"),
            Some(_) => Some(""),
            None => None,
        };
        f.debug_struct("B2bWsSessionConfig")
            .field("partner", &self.partner)
            .field("ws_url", &arb_config::redact_url(&self.ws_url))
            .field("auth_bearer", &masked_bearer)
            .field(
                "default_revshare_recipient",
                &self.default_revshare_recipient,
            )
            .field("calibrated_rebate_bps", &self.calibrated_rebate_bps)
            .field("flowra_max_rebate_bps", &self.flowra_max_rebate_bps)
            .field(
                "bilateral_partner_rebate_bps",
                &self.bilateral_partner_rebate_bps,
            )
            .finish()
    }
}

fn looks_like_kolibrio_guid(s: &str) -> bool {
    let parts: Vec<&str> = s.split('-').collect();
    if parts.len() != 5 {
        return false;
    }
    let expected_lens = [8usize, 4, 4, 4, 12];
    parts
        .iter()
        .zip(expected_lens.iter())
        .all(|(seg, &len)| seg.len() == len && seg.chars().all(|c| c.is_ascii_hexdigit()))
}

/// Format the HTTP `Authorization` header value for a B2B WebSocket handshake:
/// - Preserves explicit `"Bearer <tok>"` or `"Basic <cred>"` prefixes without double-prefixing.
/// - For [`B2bPartnerKind::KolibrioSealedWs`], sends raw `app.kolibrio.xyz` GUIDs (`8-4-4-4-12` UUID)
///   directly (`Authorization: <GUID>`, matching `docs.kolibrio.xyz`), and wraps opaque tokens in `Bearer <tok>`.
pub fn format_ws_authorization_header(partner: B2bPartnerKind, raw_token: &str) -> String {
    let trimmed = raw_token.trim();
    let trimmed_bytes = trimmed.as_bytes();
    if trimmed_bytes.len() > 7 && trimmed_bytes[..7].eq_ignore_ascii_case(b"bearer ") {
        return format!("Bearer {}", trimmed[7..].trim());
    }
    if trimmed_bytes.len() > 6 && trimmed_bytes[..6].eq_ignore_ascii_case(b"basic ") {
        return format!("Basic {}", trimmed[6..].trim());
    }
    if partner == B2bPartnerKind::KolibrioSealedWs && looks_like_kolibrio_guid(trimmed) {
        return trimmed.to_string();
    }
    format!("Bearer {trimmed}")
}

#[derive(Debug, Clone)]
pub struct ParsedB2bOrder {
    pub partner: B2bPartnerKind,
    pub auction_or_request_id: String,
    /// Exact original JSON `"id"` value (`Number` or `String`) for strict JSON-RPC 2.0 correlation.
    pub raw_json_id: Value,
    pub client_tx_bytes: Vec<u8>,
    pub policy: B2bBidPolicy,
    pub deadline_ms: Option<u64>,
}

impl ParsedB2bOrder {
    pub const fn revshare_recipient(&self) -> Pubkey {
        match self.policy {
            B2bBidPolicy::SealedCalibrated {
                revshare_recipient, ..
            }
            | B2bBidPolicy::VisibleOutbid {
                revshare_recipient, ..
            }
            | B2bBidPolicy::FixedBilateral {
                revshare_recipient, ..
            } => revshare_recipient,
            B2bBidPolicy::SelfOriginatingOfa(
                OfaSubmissionConfig::FullAtomicCapture {
                    rev_recv_address, ..
                }
                | OfaSubmissionConfig::BackrunOnlySignal { rev_recv_address },
            ) => rev_recv_address,
        }
    }
}

fn extract_ws_payload_root(v: &Value) -> &Value {
    let Some(params) = v.get("params") else {
        return v;
    };
    if let Some(res_obj) = params.get("result").filter(|r| r.is_object()) {
        return res_obj;
    }
    if let Some(first_obj) = params
        .as_array()
        .and_then(|arr| arr.first())
        .filter(|e| e.is_object())
    {
        return first_obj;
    }
    if params.is_object() {
        return params;
    }
    v
}

fn extract_tx_encoded_str(payload_root: &Value) -> Option<&str> {
    for key in [
        "tx_base64",
        "signal",
        "unsigned_tx",
        "target_tx",
        "transaction",
        "message",
        "client_tx",
        "tx",
        "raw_tx",
    ] {
        let Some(field) = payload_root.get(key) else {
            continue;
        };
        if let Some(s) = field.as_str() {
            if !s.trim().is_empty() {
                return Some(s);
            }
        }
        if let Some(s) = field
            .as_array()
            .and_then(|a| a.first())
            .and_then(Value::as_str)
        {
            if !s.trim().is_empty() {
                return Some(s);
            }
        }
        if let Some(s) = field.get("content").and_then(Value::as_str) {
            if !s.trim().is_empty() {
                return Some(s);
            }
        }
    }
    None
}

pub fn parse_inbound_b2b_frame(
    cfg: &B2bWsSessionConfig,
    raw_frame: &[u8],
    is_binary: bool,
) -> Result<ParsedB2bOrder> {
    if is_binary {
        if raw_frame.len() < 72 {
            return Err(anyhow!(
                "binary B2B frame too short ({} B < 72 B)",
                raw_frame.len()
            ));
        }
        let req_id_u64 = u64::from_le_bytes(raw_frame[0..8].try_into().unwrap_or([0u8; 8]));
        let client_tx_bytes = raw_frame[8..].to_vec();
        let policy = match cfg.partner {
            B2bPartnerKind::KolibrioSealedWs => B2bBidPolicy::SealedCalibrated {
                rebate_bps_by_class: cfg.calibrated_rebate_bps,
                revshare_recipient: cfg.default_revshare_recipient,
            },
            B2bPartnerKind::FlowraVisibleOoaWs => B2bBidPolicy::VisibleOutbid {
                current_best_bid_lamports: 0,
                min_increment_lamports: 10_000,
                max_rebate_bps: cfg.flowra_max_rebate_bps,
                revshare_recipient: cfg.default_revshare_recipient,
            },
            B2bPartnerKind::BilateralSenderWs => B2bBidPolicy::FixedBilateral {
                partner_rebate_bps: cfg.bilateral_partner_rebate_bps,
                revshare_recipient: cfg.default_revshare_recipient,
            },
        };
        return Ok(ParsedB2bOrder {
            partner: cfg.partner,
            auction_or_request_id: req_id_u64.to_string(),
            raw_json_id: json!(req_id_u64),
            client_tx_bytes,
            policy,
            deadline_ms: None,
        });
    }

    let v: Value = serde_json::from_slice(raw_frame).context("invalid B2B JSON WS frame")?;
    let payload_root = extract_ws_payload_root(&v);

    let raw_json_id = v
        .get("id")
        .filter(|id| !id.is_null())
        .or_else(|| payload_root.get("auction_id").filter(|id| !id.is_null()))
        .or_else(|| payload_root.get("signal_id").filter(|id| !id.is_null()))
        .or_else(|| payload_root.get("bundle_id").filter(|id| !id.is_null()))
        .or_else(|| payload_root.get("request_id").filter(|id| !id.is_null()))
        .or_else(|| payload_root.get("order_id").filter(|id| !id.is_null()))
        .or_else(|| payload_root.get("id").filter(|id| !id.is_null()))
        .cloned()
        .unwrap_or_else(|| json!(0));

    let auction_id = match &raw_json_id {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        other => other.to_string(),
    };

    let tx_encoded = extract_tx_encoded_str(payload_root)
        .ok_or_else(|| anyhow!("missing client tx / signal field in B2B WS frame"))?;

    let client_tx_bytes = B64
        .decode(tx_encoded.trim())
        .or_else(|_| bs58::decode(tx_encoded.trim()).into_vec())
        .context("failed to decode client_tx (neither base64 nor base58)")?;

    let revshare_recipient = payload_root
        .get("rev_recv")
        .or_else(|| payload_root.get("revshare_address"))
        .or_else(|| payload_root.get("rebate_address"))
        .and_then(Value::as_str)
        .and_then(|s| s.parse::<Pubkey>().ok())
        .unwrap_or(cfg.default_revshare_recipient);

    let deadline_ms = payload_root
        .get("deadline_ms")
        .or_else(|| payload_root.get("delay_ms"))
        .or_else(|| payload_root.get("window_ms"))
        .or_else(|| payload_root.get("auction_window_ms"))
        .or_else(|| payload_root.get("cycle_remaining_ms"))
        .or_else(|| payload_root.get("timeout_ms"))
        .and_then(Value::as_u64);

    let policy = match cfg.partner {
        B2bPartnerKind::KolibrioSealedWs => B2bBidPolicy::SealedCalibrated {
            rebate_bps_by_class: cfg.calibrated_rebate_bps,
            revshare_recipient,
        },
        B2bPartnerKind::FlowraVisibleOoaWs => {
            let current_best_bid_lamports = payload_root
                .get("current_best_bid_lamports")
                .or_else(|| payload_root.get("best_bid_lamports"))
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let min_increment_lamports = payload_root
                .get("min_increment_lamports")
                .and_then(Value::as_u64)
                .unwrap_or(10_000);
            B2bBidPolicy::VisibleOutbid {
                current_best_bid_lamports,
                min_increment_lamports,
                max_rebate_bps: cfg.flowra_max_rebate_bps,
                revshare_recipient,
            }
        }
        B2bPartnerKind::BilateralSenderWs => {
            let partner_rebate_bps = payload_root
                .get("partner_rebate_bps")
                .and_then(Value::as_u64)
                .and_then(|x| u16::try_from(x).ok())
                .unwrap_or(cfg.bilateral_partner_rebate_bps)
                .min(9_800);
            B2bBidPolicy::FixedBilateral {
                partner_rebate_bps,
                revshare_recipient,
            }
        }
    };

    Ok(ParsedB2bOrder {
        partner: cfg.partner,
        auction_or_request_id: auction_id,
        raw_json_id,
        client_tx_bytes,
        policy,
        deadline_ms,
    })
}

pub fn build_outbound_b2b_reply(order: &ParsedB2bOrder, signed: &SignedV0Payload) -> Value {
    match order.partner {
        B2bPartnerKind::KolibrioSealedWs => json!({
            "jsonrpc": "2.0",
            "id": order.raw_json_id,
            "method": "jito_backrun",
            "params": {
                "auction_id": order.auction_or_request_id,
                "backrun_tx": signed.base64_tx,
                "encoding": "base64",
                "signature": signed.signature_b58,
                "bid_lamports": signed.opportunity.partner_rebate_lamports,
                "rev_recv": order.revshare_recipient().to_string()
            }
        }),
        B2bPartnerKind::FlowraVisibleOoaWs => json!({
            "type": "submit_bid",
            "auction_id": order.raw_json_id,
            "bid_lamports": signed.opportunity.partner_rebate_lamports,
            "signed_v0_base64": signed.base64_tx,
            "signature": signed.signature_b58
        }),
        B2bPartnerKind::BilateralSenderWs => json!({
            "request_id": order.raw_json_id,
            "client_rebate_lamports": signed.opportunity.partner_rebate_lamports,
            "net_solver_profit_raw": signed.opportunity.net_profit_raw,
            "backrun_v0_base64": signed.base64_tx,
            "backrun_signature": signed.signature_b58
        }),
    }
}

/// Validate `<= 1,232 B` V0 wire bounds, serialize the exact outbound B2B WebSocket reply JSON,
/// and enforce Stage-1 `dry_run` shadow mode:
/// - When `dry_run == true`: returns `(None, SubmissionReceipt { provider_id: Some("dry-run-kolibrio-..."), .. })`
///   so callers verify full wire payload formatting while transmitting **zero** frames over the network.
/// - When `dry_run == false`: returns `(Some(serialized_json_frame), SubmissionReceipt { .. })`.
pub fn prepare_outbound_b2b_reply(
    order: &ParsedB2bOrder,
    signed: &SignedV0Payload,
    dry_run: bool,
) -> Result<(Option<String>, SubmissionReceipt)> {
    let t0 = Instant::now();
    if signed.raw_tx_bytes.is_empty() {
        bail!("B2B WS reply raw_tx_bytes cannot be empty");
    }
    if signed.raw_tx_bytes.len() > MAX_SOLANA_V0_WIRE_BYTES {
        bail!(
            "B2B WS reply exceeds 1232-byte Solana V0 MTU ({} B)",
            signed.raw_tx_bytes.len()
        );
    }
    if signed.base64_tx.trim().is_empty() {
        bail!("B2B WS reply base64_tx cannot be empty");
    }
    if signed.signature_b58.trim().is_empty() {
        bail!("B2B WS reply signature_b58 cannot be empty");
    }

    let reply_val = build_outbound_b2b_reply(order, signed);
    let wire_json =
        serde_json::to_string(&reply_val).context("failed to serialize B2B WS reply JSON")?;
    let elapsed_us = u64::try_from(t0.elapsed().as_micros()).unwrap_or(u64::MAX);

    if dry_run {
        let dry_id = format!(
            "dry-run-{}-{}-{}",
            order.partner.dry_run_slug(),
            order.auction_or_request_id,
            signed.signature_b58
        );
        return Ok((
            None,
            SubmissionReceipt {
                channel: order.partner.label().to_string(),
                signature_b58: signed.signature_b58.clone(),
                provider_id: Some(dry_id),
                accepted: !wire_json.is_empty(),
                elapsed_us,
            },
        ));
    }

    Ok((
        Some(wire_json),
        SubmissionReceipt {
            channel: order.partner.label().to_string(),
            signature_b58: signed.signature_b58.clone(),
            provider_id: Some(order.auction_or_request_id.clone()),
            accepted: true,
            elapsed_us,
        },
    ))
}

/// Run a single connected B2B WebSocket session with `TCP_NODELAY`, ping heartbeat, and deadline guards
/// (`dry_run = false` live reply behavior; use [`run_b2b_websocket_session_with_dry_run`] for shadow mode).
pub async fn run_b2b_websocket_session<F>(
    cfg: B2bWsSessionConfig,
    shutdown_rx: tokio::sync::watch::Receiver<bool>,
    solve_fn: F,
) -> Result<u64>
where
    F: Fn(&ParsedB2bOrder) -> Option<SignedV0Payload> + Send + Sync,
{
    run_b2b_websocket_session_with_dry_run(cfg, false, shutdown_rx, solve_fn).await
}

/// Run a single connected B2B WebSocket session with explicit Stage-1 `dry_run` shadow-mode control.
/// When `dry_run == true`, every solved V0 reply is validated and JSON-RPC-formatted via
/// [`prepare_outbound_b2b_reply`], producing a `dry-run-kolibrio-...` receipt while transmitting
/// **zero** outbound transaction frames over the WebSocket sink.
pub async fn run_b2b_websocket_session_with_dry_run<F>(
    cfg: B2bWsSessionConfig,
    dry_run: bool,
    shutdown_rx: tokio::sync::watch::Receiver<bool>,
    solve_fn: F,
) -> Result<u64>
where
    F: Fn(&ParsedB2bOrder) -> Option<SignedV0Payload> + Send + Sync,
{
    run_b2b_websocket_session_with_hooks(cfg, dry_run, shutdown_rx, solve_fn, |_, _| {}).await
}

/// Hooked B2B WebSocket session: invokes `on_sent` strictly after `sink.send(...)` succeeds
/// (`Ok(Ok(()))`) so `inflight_txs` and `reconcile_tx` never increment on dropped/timed-out writes.
pub async fn run_b2b_websocket_session_with_hooks<F, S>(
    cfg: B2bWsSessionConfig,
    dry_run: bool,
    mut shutdown_rx: tokio::sync::watch::Receiver<bool>,
    solve_fn: F,
    on_sent: S,
) -> Result<u64>
where
    F: Fn(&ParsedB2bOrder) -> Option<SignedV0Payload> + Send + Sync,
    S: Fn(&ParsedB2bOrder, &SignedV0Payload) + Send + Sync,
{
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;

    let mut request = cfg
        .ws_url
        .as_str()
        .into_client_request()
        .with_context(|| {
            format!(
                "invalid B2B WebSocket URL {}",
                arb_config::redact_url(&cfg.ws_url)
            )
        })?;
    if let Some(ref token) = cfg.auth_bearer {
        if !token.trim().is_empty() {
            let header_val = format_ws_authorization_header(cfg.partner, token)
                .parse()
                .context("invalid Authorization token header")?;
            request.headers_mut().insert("Authorization", header_val);
        }
    }

    // `disable_nagle = true` sets `TCP_NODELAY` on the underlying TCP socket!
    let (ws_stream, _) = tokio::time::timeout(
        Duration::from_secs(10),
        tokio_tungstenite::connect_async_with_config(request, None, true),
    )
    .await
    .with_context(|| {
        format!(
            "B2B WS connect timeout {}",
            arb_config::redact_url(&cfg.ws_url)
        )
    })?
    .map_err(|e| {
        anyhow!(
            "failed to connect B2B WS {}: {}",
            arb_config::redact_url(&cfg.ws_url),
            arb_config::redact_err_str(&e.to_string())
        )
    })?;

    let (mut sink, mut stream) = ws_stream.split();
    let mut replies_sent: u64 = 0;
    let mut last_rx = Instant::now();
    let mut ping_ticker = tokio::time::interval(Duration::from_secs(15));
    ping_ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let _ = ping_ticker.tick().await;

    loop {
        tokio::select! {
            biased;
            changed = shutdown_rx.changed() => {
                if changed.is_err() || *shutdown_rx.borrow() {
                    let _ = tokio::time::timeout(Duration::from_millis(100), sink.send(Message::Close(None))).await;
                    break;
                }
            }
            _ = ping_ticker.tick() => {
                if last_rx.elapsed() >= Duration::from_secs(45) {
                    return Err(anyhow!("{} WS idle read timeout (45s)", cfg.partner.label()));
                }
                if tokio::time::timeout(Duration::from_millis(100), sink.send(Message::Ping(Vec::new())))
                    .await
                    .map_err(|_| anyhow!("WS ping send timeout"))
                    .and_then(|r| r.map_err(Into::into))
                    .is_err()
                {
                    return Err(anyhow!("{} WS ping failed", cfg.partner.label()));
                }
            }
            maybe_msg = stream.next() => {
                let Some(msg_res) = maybe_msg else {
                    break;
                };
                let frame_t0 = Instant::now();
                let msg = msg_res.map_err(|e| {
                    anyhow!(
                        "B2B WebSocket read error: {}",
                        arb_config::redact_err_str(&e.to_string())
                    )
                })?;
                last_rx = Instant::now();
                let (raw_bytes, is_binary) = match msg {
                    Message::Text(txt) => (txt.into_bytes(), false),
                    Message::Binary(bin) => (bin, true),
                    Message::Ping(payload) => {
                        let _ = tokio::time::timeout(Duration::from_millis(50), sink.send(Message::Pong(payload))).await;
                        continue;
                    }
                    Message::Pong(_) => continue,
                    Message::Close(_) => break,
                    Message::Frame(_) => continue,
                };

                let parsed = match parse_inbound_b2b_frame(&cfg, &raw_bytes, is_binary) {
                    Ok(p) => p,
                    Err(e) => {
                        debug!(
                            partner = cfg.partner.label(),
                            error = %arb_config::redact_err_str(&e.to_string()),
                            "skipping non-order WS frame"
                        );
                        continue;
                    }
                };

                if parsed.deadline_ms == Some(0) {
                    continue;
                }

                if let Some(signed_v0) = solve_fn(&parsed) {
                    if let Some(dl_ms) = parsed.deadline_ms {
                        if frame_t0.elapsed() >= Duration::from_millis(dl_ms) {
                            debug!(
                                partner = cfg.partner.label(),
                                id = %parsed.auction_or_request_id,
                                "dropping bid past deadline_ms"
                            );
                            continue;
                        }
                    }

                    let (wire_frame_opt, receipt) =
                        match prepare_outbound_b2b_reply(&parsed, &signed_v0, dry_run) {
                            Ok(pair) => pair,
                            Err(e) => {
                                warn!(
                                    partner = cfg.partner.label(),
                                    error = %arb_config::redact_err_str(&e.to_string()),
                                    "dropping invalid B2B WS reply payload"
                                );
                                continue;
                            }
                        };

                    let Some(wire_frame) = wire_frame_opt else {
                        debug!(
                            partner = cfg.partner.label(),
                            dry_run_id = ?receipt.provider_id,
                            sig = %receipt.signature_b58,
                            "dry-run B2B WS reply validated & formatted (zero network broadcast)"
                        );
                        continue;
                    };

                    match tokio::time::timeout(
                        Duration::from_millis(50),
                        sink.send(Message::Text(wire_frame)),
                    )
                    .await
                    {
                        Ok(Ok(())) => {
                            replies_sent = replies_sent.saturating_add(1);
                            on_sent(&parsed, &signed_v0);
                        }
                        Ok(Err(e)) => {
                            let clean_err = arb_config::redact_err_str(&e.to_string());
                            warn!(
                                partner = cfg.partner.label(),
                                error = %clean_err,
                                "B2B WS reply send error"
                            );
                            return Err(anyhow!("B2B WS reply send error: {clean_err}"));
                        }
                        Err(_) => {
                            warn!(partner = cfg.partner.label(), "B2B WS reply write timeout (>50ms)");
                            return Err(anyhow!("B2B WS write timeout"));
                        }
                    }
                }
            }
        }
    }

    Ok(replies_sent)
}

/// Resilient supervisor loop that automatically reconnects B2B WebSocket streams with exponential
/// backoff (`100 ms -> 5,000 ms`) until `shutdown_rx` signals `true`.
pub async fn run_b2b_websocket_supervisor<F>(
    cfg: B2bWsSessionConfig,
    shutdown_rx: tokio::sync::watch::Receiver<bool>,
    solve_fn: F,
) -> u64
where
    F: Fn(&ParsedB2bOrder) -> Option<SignedV0Payload> + Send + Sync,
{
    run_b2b_websocket_supervisor_with_dry_run(cfg, false, shutdown_rx, solve_fn).await
}

/// Resilient supervisor loop with explicit Stage-1 `dry_run` shadow-mode control.
pub async fn run_b2b_websocket_supervisor_with_dry_run<F>(
    cfg: B2bWsSessionConfig,
    dry_run: bool,
    shutdown_rx: tokio::sync::watch::Receiver<bool>,
    solve_fn: F,
) -> u64
where
    F: Fn(&ParsedB2bOrder) -> Option<SignedV0Payload> + Send + Sync,
{
    run_b2b_websocket_supervisor_with_hooks(cfg, dry_run, shutdown_rx, solve_fn, |_, _| {}).await
}

/// Resilient supervisor loop with post-send `on_sent` hook (`Ok(Ok(()))` only).
pub async fn run_b2b_websocket_supervisor_with_hooks<F, S>(
    cfg: B2bWsSessionConfig,
    dry_run: bool,
    mut shutdown_rx: tokio::sync::watch::Receiver<bool>,
    solve_fn: F,
    on_sent: S,
) -> u64
where
    F: Fn(&ParsedB2bOrder) -> Option<SignedV0Payload> + Send + Sync,
    S: Fn(&ParsedB2bOrder, &SignedV0Payload) + Send + Sync,
{
    let mut total_replies: u64 = 0;
    let mut backoff_ms: u64 = 100;

    while !*shutdown_rx.borrow() {
        info!(
            partner = cfg.partner.label(),
            dry_run,
            url = %arb_config::redact_url(&cfg.ws_url),
            "connecting B2B pre-block WebSocket (TCP_NODELAY)"
        );
        match run_b2b_websocket_session_with_hooks(
            cfg.clone(),
            dry_run,
            shutdown_rx.clone(),
            &solve_fn,
            &on_sent,
        )
        .await
        {
            Ok(sent) => {
                total_replies = total_replies.saturating_add(sent);
                backoff_ms = 100;
                if *shutdown_rx.borrow() {
                    break;
                }
                warn!(
                    partner = cfg.partner.label(),
                    "B2B WS closed cleanly by peer; reconnecting"
                );
            }
            Err(e) => {
                warn!(
                    partner = cfg.partner.label(),
                    backoff_ms,
                    error = %arb_config::redact_url(&e.to_string()),
                    "B2B WS session disconnected; scheduling reconnect"
                );
            }
        }

        tokio::select! {
            _ = shutdown_rx.changed() => {
                if *shutdown_rx.borrow() {
                    break;
                }
            }
            _ = tokio::time::sleep(Duration::from_millis(backoff_ms)) => {}
        }
        backoff_ms = (backoff_ms.saturating_mul(2)).min(5_000);
    }

    total_replies
}
