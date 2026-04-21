//! AH13 — AllenHark HTTPS relay leg (doc §4 "Envoi via HTTPS").
//!
//! Simpler integration path than QUIC, but 15–25 ms worst case vs 0.1 ms
//! for QUIC. Used as:
//!   - Standalone fallback when QUIC is not available (e.g. network block).
//!   - Second leg of the Slipstream cascade (`QUIC → HTTPS`).
//!
//! Spec (doc §4):
//!   POST https://relay.allenhark.com/v1/sendTx
//!   Headers: Content-Type: application/json, x-api-key: <KEY>
//!   Body:    {"tx": "BASE64", "simulate": false}
//!   Resp:    {"status":"accepted","request_id":"<uuid>"} | error
//!
//! `simulate` is *always* `false` (AH10).

use crate::rate_limiter::TokenBucket;
use arb_config::AllenHarkConfig;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::time::Duration;
use thiserror::Error;
use tracing::{debug, warn};

/// Same error-code vocabulary as the QUIC leg (doc §4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AllenHarkHttpsErrorCode {
    TipMissing,
    TipInsufficient,
    SimulateForbidden,
    InvalidApiKey,
    RateLimitExceeded,
    InvalidTransaction,
    Unknown,
}

impl AllenHarkHttpsErrorCode {
    fn parse(code: &str) -> Self {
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

    pub fn is_retriable(&self) -> bool {
        matches!(self, Self::RateLimitExceeded)
    }
}

#[derive(Error, Debug)]
pub enum AllenHarkHttpsError {
    #[error("HTTP transport error: {0}")]
    Transport(#[from] reqwest::Error),
    #[error("Missing API key")]
    MissingApiKey,
    #[error("Timeout after {0} ms")]
    Timeout(u64),
    #[error("Client rate-limiter: tokens exhausted")]
    RateLimited,
    #[error("Invalid JSON response: {0}")]
    InvalidResponse(String),
    #[error("Relay error [{code:?}]: {message}")]
    Server {
        code: AllenHarkHttpsErrorCode,
        message: String,
    },
}

#[derive(Debug, Serialize)]
struct SendTxBody<'a> {
    tx: &'a str,
    simulate: bool, // ALWAYS false (AH10)
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum Response {
    Accepted {
        status: String, // "accepted"
        request_id: String,
    },
    Error {
        status: String, // "error"
        code: String,
        #[serde(default)]
        message: String,
    },
}

/// Reusable HTTPS relay client.
///
/// Keep-alive is handled by reqwest's connection pool; enabling keep-alive
/// saves one TLS handshake per TX — for HFT we also set `http2_prior_knowledge`
/// to avoid HTTP/1 negotiation latency.
pub struct AllenHarkHttpsClient {
    cfg: AllenHarkConfig,
    http: Client,
    rate_limiter: TokenBucket,
    endpoint: String,
}

impl AllenHarkHttpsClient {
    pub fn new(cfg: AllenHarkConfig) -> Result<Self, AllenHarkHttpsError> {
        if cfg.api_key.is_empty() {
            return Err(AllenHarkHttpsError::MissingApiKey);
        }
        let http = Client::builder()
            .pool_idle_timeout(Some(Duration::from_secs(90)))
            .pool_max_idle_per_host(8)
            .timeout(Duration::from_millis(cfg.send_timeout_ms.max(100)))
            .tcp_nodelay(true) // AH13 — disable Nagle for low latency
            .build()?;
        let rate_limiter = TokenBucket::new(cfg.rate_limit_rps);
        // Fixed spec endpoint — cannot be overridden per AllenHark doc §4.
        let endpoint = "https://relay.allenhark.com/v1/sendTx".to_string();
        Ok(Self {
            cfg,
            http,
            rate_limiter,
            endpoint,
        })
    }

    /// AH1/AH2/AH6/AH10 — submit a signed TX via HTTPS.
    pub async fn send_transaction(
        &self,
        base64_tx: &str,
    ) -> Result<String, AllenHarkHttpsError> {
        if !self.rate_limiter.try_acquire() {
            tokio::select! {
                _ = self.rate_limiter.acquire() => {},
                _ = tokio::time::sleep(Duration::from_millis(2)) => {
                    return Err(AllenHarkHttpsError::RateLimited);
                }
            }
        }

        let body = SendTxBody {
            tx: base64_tx,
            simulate: false, // AH10 hard-coded
        };

        let res = tokio::time::timeout(
            Duration::from_millis(self.cfg.send_timeout_ms),
            self.http
                .post(&self.endpoint)
                .header("x-api-key", &self.cfg.api_key)
                .json(&body)
                .send(),
        )
        .await
        .map_err(|_| AllenHarkHttpsError::Timeout(self.cfg.send_timeout_ms))?;

        let resp = res?;
        let text = resp.text().await?;

        match serde_json::from_str::<Response>(&text) {
            Ok(Response::Accepted { status, request_id }) if status == "accepted" => {
                debug!("[AH-HTTPS] accepted {}", request_id);
                Ok(request_id)
            }
            Ok(Response::Error {
                status,
                code,
                message,
            }) if status == "error" => {
                let c = AllenHarkHttpsErrorCode::parse(&code);
                warn!("[AH-HTTPS] server error {:?} {}", c, message);
                Err(AllenHarkHttpsError::Server { code: c, message })
            }
            _ => Err(AllenHarkHttpsError::InvalidResponse(text)),
        }
    }

    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_error_code_parsing() {
        assert_eq!(
            AllenHarkHttpsErrorCode::parse("tip_missing"),
            AllenHarkHttpsErrorCode::TipMissing
        );
        assert_eq!(
            AllenHarkHttpsErrorCode::parse("rate_limit_exceeded"),
            AllenHarkHttpsErrorCode::RateLimitExceeded
        );
        assert_eq!(
            AllenHarkHttpsErrorCode::parse("garbage"),
            AllenHarkHttpsErrorCode::Unknown
        );
    }

    #[test]
    fn test_rate_limit_is_retriable() {
        assert!(AllenHarkHttpsErrorCode::RateLimitExceeded.is_retriable());
        assert!(!AllenHarkHttpsErrorCode::TipMissing.is_retriable());
    }

    #[test]
    fn test_missing_api_key_rejected() {
        let cfg = AllenHarkConfig::default(); // api_key == ""
        let err = AllenHarkHttpsClient::new(cfg).err().unwrap();
        assert!(matches!(err, AllenHarkHttpsError::MissingApiKey));
    }

    #[test]
    fn test_body_simulates_false() {
        let body = SendTxBody {
            tx: "AQID",
            simulate: false,
        };
        let s = serde_json::to_string(&body).unwrap();
        assert!(s.contains(r#""simulate":false"#));
        assert!(!s.contains("true"));
    }

    #[test]
    fn test_response_accepted_parsing() {
        let raw = r#"{"status":"accepted","request_id":"abc-123"}"#;
        let parsed: Response = serde_json::from_str(raw).unwrap();
        match parsed {
            Response::Accepted { status, request_id } => {
                assert_eq!(status, "accepted");
                assert_eq!(request_id, "abc-123");
            }
            _ => panic!("expected accepted"),
        }
    }

    #[test]
    fn test_response_error_parsing() {
        let raw = r#"{"status":"error","code":"tip_missing","message":"x"}"#;
        let parsed: Response = serde_json::from_str(raw).unwrap();
        match parsed {
            Response::Error { code, message, .. } => {
                assert_eq!(code, "tip_missing");
                assert_eq!(message, "x");
            }
            _ => panic!("expected error"),
        }
    }
}
