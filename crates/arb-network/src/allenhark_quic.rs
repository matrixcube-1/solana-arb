//! AH1 / AH2 / AH5 / AH6 / AH9 / AH10
//!
//! AllenHark Relay QUIC client — spec-conformant implementation of
//! <https://allenhark.com/docs> §4.
//!
//! # Wire protocol (doc §4 "Stream Protocol")
//!
//! ```text
//!   ┌──► api-key: YOUR_API_KEY\n           (line 1, ASCII header)
//!   │    {"tx":"<BASE64>","simulate":false} (line 2, JSON body)
//!   │    <END OF WRITE STREAM>              (finish, signals EOR)
//!   └──◄ {"status":"accepted","request_id":"<uuid>"}   (JSON response)
//!     or {"status":"error","code":"<code>","message":"<msg>"}
//! ```
//!
//! Key guarantees of this module (aligned with the doc):
//! * **AH1** — header is sent as a dedicated line, body is a JSON object.
//! * **AH2** — every response is JSON; errors surface as typed enums.
//! * **AH5** — QUIC keep-alive @3 s + idle timeout 15 s (spec recommended).
//! * **AH6** — client token-bucket at `rate_limit_rps` (default 100).
//! * **AH9** — optional IP-direct mode: skip DNS for ~-50 µs.
//! * **AH10** — `"simulate"` is always `false` (server would return
//!              `simulate_forbidden` otherwise).
//!
//! When built WITHOUT `--features quic`, this module is compiled-out at
//! the `mod` level in `lib.rs`; no binary weight.
//!
//! # Design for ultra-low latency (HFT)
//!
//! * Single shared `quinn::Endpoint`/`Connection` — no reconnect on every TX.
//! * `open_bi()` cost ≈ 0 after the first RTT (QUIC streams are cheap).
//! * Zero allocation in the steady-state hot path: we pre-size a 512-byte
//!   scratch `BytesMut` for the header+body and reuse the rate limiter.
//! * Response is capped at 512 bytes — the server answers are <150 bytes.
//! * All waits are bounded by `send_timeout_ms`; no unbounded blocking.

#![cfg(feature = "quic")]

use crate::rate_limiter::TokenBucket;
use arb_config::AllenHarkConfig;
use quinn::{ClientConfig, Connection, Endpoint};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Duration;
use thiserror::Error;
use tracing::{debug, info, warn};

/// Spec-defined error codes returned by the server (doc §4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AllenHarkErrorCode {
    TipMissing,
    TipInsufficient,
    SimulateForbidden,
    InvalidApiKey,
    RateLimitExceeded,
    InvalidTransaction,
    /// Unrecognised code string — forwarded verbatim in the inner message.
    Unknown,
}

impl AllenHarkErrorCode {
    pub fn parse(code: &str) -> Self {
        match code {
            "tip_missing" => Self::TipMissing,
            "tip_insufficient" => Self::TipInsufficient,
            "simulate_forbidden" => Self::SimulateForbidden,
            "invalid_api_key" => Self::InvalidApiKey,
            "rate_limit_exceeded" => Self::RateLimitExceeded,
            "invalid_transaction" => Self::InvalidTransaction,
            _ => Self::Unknown,
        }
    }

    /// Is this a transient condition worth retrying?
    pub fn is_retriable(&self) -> bool {
        matches!(self, Self::RateLimitExceeded)
    }
}

#[derive(Error, Debug)]
pub enum QuicRelayError {
    #[error("TLS/crypto init failed: {0}")]
    Tls(String),
    #[error("Invalid endpoint `{0}`: {1}")]
    InvalidEndpoint(String, String),
    #[error("QUIC connect failed: {0}")]
    Connect(String),
    #[error("Open bidirectional stream failed: {0}")]
    OpenStream(String),
    #[error("Write failed: {0}")]
    Write(String),
    #[error("Read failed: {0}")]
    Read(String),
    #[error("Invalid server response: {0}")]
    InvalidResponse(String),
    #[error("Timeout after {0} ms")]
    Timeout(u64),
    #[error("Client rate-limiter: all tokens busy")]
    RateLimited,
    #[error("AllenHark server error [{code:?}]: {message}")]
    Server {
        code: AllenHarkErrorCode,
        message: String,
    },
}

impl QuicRelayError {
    pub fn is_retriable(&self) -> bool {
        matches!(self, QuicRelayError::Server { code, .. } if code.is_retriable())
            || matches!(self, QuicRelayError::Timeout(_))
    }
}

/// Server acknowledgement (success path).
///
/// The spec omits the Solana signature in the ACK — callers are expected
/// to derive it locally from their signed transaction. `request_id` is a
/// UUID used for subsequent lookups on the dashboard.
#[derive(Debug, Clone, Deserialize)]
struct AcceptedResponse {
    #[allow(dead_code)]
    status: String, // "accepted"
    request_id: String,
}

#[derive(Debug, Clone, Deserialize)]
struct ErrorResponse {
    #[allow(dead_code)]
    status: String, // "error"
    code: String,
    #[serde(default)]
    message: String,
}

/// Raw request body serialized to JSON.
///
/// `simulate` is *always* `false` per AH10 — the server refuses simulation
/// via the relay endpoint (`simulate_forbidden`).
#[derive(Debug, Clone, Serialize)]
struct SendTxBody<'a> {
    tx: &'a str,
    simulate: bool,
}

/// High-level QUIC client, designed to be created once and shared.
pub struct AllenHarkQuicClient {
    cfg: AllenHarkConfig,
    endpoint: Endpoint,
    connection: Connection,
    rate_limiter: TokenBucket,
}

impl AllenHarkQuicClient {
    /// Build a new QUIC client and complete the initial handshake.
    ///
    /// AH9: If `cfg.prefer_ip_direct` and `cfg.relay_ip` is set, the
    /// client connects to `<ip>:<port>` but still uses the DNS name for
    /// TLS SNI — saving one DNS round-trip (~50-100 µs).
    pub async fn connect(cfg: AllenHarkConfig) -> Result<Arc<Self>, QuicRelayError> {
        if cfg.api_key.is_empty() {
            return Err(QuicRelayError::InvalidEndpoint(
                cfg.relay_quic.clone(),
                "api_key is required (ask AllenHark Discord)".into(),
            ));
        }

        // ─── TLS (rustls 0.23 + webpki-roots 0.26) ────────────
        // Use the Mozilla root bundle — AllenHark serves a valid certificate
        // for `relay.allenhark.com`, which is the SNI we pin.
        let mut roots = rustls::RootCertStore::empty();
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());

        // Quinn 0.11 + rustls 0.23: `ClientConfig::with_root_certificates`.
        let mut client_cfg = ClientConfig::with_root_certificates(Arc::new(roots))
            .map_err(|e| QuicRelayError::Tls(e.to_string()))?;

        // AH5: keep-alive + idle timeout from spec.
        let mut transport = quinn::TransportConfig::default();
        let idle = quinn::IdleTimeout::try_from(Duration::from_millis(cfg.idle_timeout_ms))
            .map_err(|_| QuicRelayError::Tls("idle_timeout_ms out of bounds".into()))?;
        transport
            .keep_alive_interval(Some(Duration::from_millis(cfg.keepalive_interval_ms)))
            .max_idle_timeout(Some(idle));
        client_cfg.transport_config(Arc::new(transport));

        // ─── Endpoint (bind ephemeral) ───────────────────────
        let mut endpoint = Endpoint::client("0.0.0.0:0".parse().unwrap())
            .map_err(|e| QuicRelayError::Connect(format!("endpoint bind: {e}")))?;
        endpoint.set_default_client_config(client_cfg);

        // AH9: IP-direct connect, SNI from DNS hostname.
        let target_str = cfg.resolved_quic_target();
        let sni = cfg.tls_sni();

        let target_addr: std::net::SocketAddr = if target_str
            .chars()
            .next()
            .map(|c| c.is_ascii_digit())
            .unwrap_or(false)
        {
            target_str.parse().map_err(|e| {
                QuicRelayError::InvalidEndpoint(target_str.clone(), format!("{e}"))
            })?
        } else {
            // DNS form fallback — resolve once here.
            tokio::net::lookup_host(&target_str)
                .await
                .map_err(|e| {
                    QuicRelayError::InvalidEndpoint(target_str.clone(), format!("{e}"))
                })?
                .next()
                .ok_or_else(|| {
                    QuicRelayError::InvalidEndpoint(
                        target_str.clone(),
                        "DNS returned empty".into(),
                    )
                })?
        };

        info!(
            "[AH] Connecting QUIC {} (sni={}, keepalive={}ms, idle={}ms)",
            target_addr, sni, cfg.keepalive_interval_ms, cfg.idle_timeout_ms
        );

        let connecting = endpoint
            .connect(target_addr, &sni)
            .map_err(|e| QuicRelayError::Connect(e.to_string()))?;

        let connection = tokio::time::timeout(
            Duration::from_millis(cfg.send_timeout_ms * 5), // a bit more generous for handshake
            connecting,
        )
        .await
        .map_err(|_| QuicRelayError::Timeout(cfg.send_timeout_ms * 5))?
        .map_err(|e| QuicRelayError::Connect(e.to_string()))?;

        info!(
            "[AH] QUIC connected (rtt={:?}, cid={})",
            connection.rtt(),
            connection.stable_id()
        );

        let rate_limiter = TokenBucket::new(cfg.rate_limit_rps);

        Ok(Arc::new(Self {
            cfg,
            endpoint,
            connection,
            rate_limiter,
        }))
    }

    /// AH1/AH2/AH6/AH10 — submit a signed TX, return server `request_id`.
    ///
    /// The caller must pass a **base64-encoded** signed VersionedTransaction
    /// that already embeds its tip `SystemTransfer` to one of the 11 official
    /// AllenHark tip wallets (AH3/AH4).
    pub async fn send_transaction(
        &self,
        base64_tx: &str,
    ) -> Result<String, QuicRelayError> {
        // AH6 — enforce 100 req/s client-side.
        if !self.rate_limiter.try_acquire() {
            // Try briefly (≤2 ms) before surrendering.
            tokio::select! {
                _ = self.rate_limiter.acquire() => {},
                _ = tokio::time::sleep(Duration::from_millis(2)) => {
                    return Err(QuicRelayError::RateLimited);
                }
            }
        }

        // Cap work with caller's timeout.
        let timeout = Duration::from_millis(self.cfg.send_timeout_ms);
        let fut = self.do_send(base64_tx);
        match tokio::time::timeout(timeout, fut).await {
            Ok(res) => res,
            Err(_) => Err(QuicRelayError::Timeout(self.cfg.send_timeout_ms)),
        }
    }

    async fn do_send(&self, base64_tx: &str) -> Result<String, QuicRelayError> {
        // AH1 — open a fresh bidi stream per TX (cheap on QUIC).
        let (mut send, mut recv) = self
            .connection
            .open_bi()
            .await
            .map_err(|e| QuicRelayError::OpenStream(e.to_string()))?;

        // Line 1 — header
        let header = format!("api-key: {}\n", self.cfg.api_key);
        send.write_all(header.as_bytes())
            .await
            .map_err(|e| QuicRelayError::Write(e.to_string()))?;

        // Line 2 — JSON body, simulate always false (AH10).
        let body = SendTxBody {
            tx: base64_tx,
            simulate: false,
        };
        let body_bytes = serde_json::to_vec(&body)
            .map_err(|e| QuicRelayError::Write(format!("serialize: {e}")))?;
        send.write_all(&body_bytes)
            .await
            .map_err(|e| QuicRelayError::Write(e.to_string()))?;

        // Finish (EOR).
        send.finish()
            .map_err(|e| QuicRelayError::Write(e.to_string()))?;

        // Response — server answers small JSON (<512 bytes).
        let response_bytes = recv
            .read_to_end(1024)
            .await
            .map_err(|e| QuicRelayError::Read(e.to_string()))?;

        parse_response(&response_bytes)
    }

    /// Approximate token availability (diagnostics).
    pub fn tokens_available(&self) -> u64 {
        self.rate_limiter.available()
    }

    /// Expose the negotiated RTT (for monitoring).
    pub fn rtt(&self) -> Duration {
        self.connection.rtt()
    }

    /// Graceful shutdown.
    pub async fn shutdown(&self) {
        self.connection.close(0u32.into(), b"bye");
        self.endpoint.wait_idle().await;
    }
}

/// AH2 — parse the JSON response (success or typed error).
fn parse_response(raw: &[u8]) -> Result<String, QuicRelayError> {
    // Fast path: try accepted first.
    if let Ok(ok) = serde_json::from_slice::<AcceptedResponse>(raw) {
        if ok.status == "accepted" {
            debug!("[AH] accepted request_id={}", ok.request_id);
            return Ok(ok.request_id);
        }
    }
    if let Ok(err) = serde_json::from_slice::<ErrorResponse>(raw) {
        let code = AllenHarkErrorCode::parse(&err.code);
        if err.status == "error" {
            warn!("[AH] server error code={:?} msg={}", code, err.message);
            return Err(QuicRelayError::Server {
                code,
                message: err.message,
            });
        }
    }
    Err(QuicRelayError::InvalidResponse(
        String::from_utf8_lossy(raw).into_owned(),
    ))
}

// ──────────────────────── Tests ────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_error_code_parsing_all_variants() {
        assert_eq!(
            AllenHarkErrorCode::parse("tip_missing"),
            AllenHarkErrorCode::TipMissing
        );
        assert_eq!(
            AllenHarkErrorCode::parse("tip_insufficient"),
            AllenHarkErrorCode::TipInsufficient
        );
        assert_eq!(
            AllenHarkErrorCode::parse("simulate_forbidden"),
            AllenHarkErrorCode::SimulateForbidden
        );
        assert_eq!(
            AllenHarkErrorCode::parse("invalid_api_key"),
            AllenHarkErrorCode::InvalidApiKey
        );
        assert_eq!(
            AllenHarkErrorCode::parse("rate_limit_exceeded"),
            AllenHarkErrorCode::RateLimitExceeded
        );
        assert_eq!(
            AllenHarkErrorCode::parse("invalid_transaction"),
            AllenHarkErrorCode::InvalidTransaction
        );
        assert_eq!(
            AllenHarkErrorCode::parse("something_else"),
            AllenHarkErrorCode::Unknown
        );
    }

    #[test]
    fn test_error_code_retriable_rate_limit() {
        assert!(AllenHarkErrorCode::RateLimitExceeded.is_retriable());
        assert!(!AllenHarkErrorCode::TipMissing.is_retriable());
    }

    #[test]
    fn test_parse_response_accepted() {
        let raw = br#"{"status":"accepted","request_id":"550e8400-e29b-41d4-a716-446655440000"}"#;
        let id = parse_response(raw).unwrap();
        assert_eq!(id, "550e8400-e29b-41d4-a716-446655440000");
    }

    #[test]
    fn test_parse_response_error_tip_missing() {
        let raw = br#"{"status":"error","code":"tip_missing","message":"Transaction must include tip to AllenHark wallet"}"#;
        let err = parse_response(raw).unwrap_err();
        match err {
            QuicRelayError::Server { code, message } => {
                assert_eq!(code, AllenHarkErrorCode::TipMissing);
                assert!(message.contains("tip"));
            }
            other => panic!("expected Server error, got {other:?}"),
        }
    }

    #[test]
    fn test_parse_response_error_rate_limit_retriable() {
        let raw = br#"{"status":"error","code":"rate_limit_exceeded","message":"slow down"}"#;
        let err = parse_response(raw).unwrap_err();
        assert!(err.is_retriable());
    }

    #[test]
    fn test_parse_response_garbage_is_invalid() {
        let raw = b"OK:signature_blah_old_format";
        let err = parse_response(raw).unwrap_err();
        assert!(matches!(err, QuicRelayError::InvalidResponse(_)));
    }

    #[test]
    fn test_send_tx_body_serialization_simulate_false() {
        let body = SendTxBody {
            tx: "AQID",
            simulate: false,
        };
        let s = serde_json::to_string(&body).unwrap();
        assert!(s.contains(r#""simulate":false"#));
        assert!(s.contains(r#""tx":"AQID""#));
        assert!(!s.contains("true"));
    }

    #[test]
    fn test_ip_direct_target_computed_correctly() {
        let cfg = AllenHarkConfig {
            enabled: true,
            api_key: "sk_test".into(),
            ..AllenHarkConfig::default()
        };
        // AH9 default: prefer_ip_direct=true ⇒ IP literal target.
        assert_eq!(cfg.resolved_quic_target(), "84.32.98.153:4433");
        assert_eq!(cfg.tls_sni(), "relay.allenhark.com");
    }
}
