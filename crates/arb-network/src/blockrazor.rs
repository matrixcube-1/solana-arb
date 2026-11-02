//! BlockRazor (blockrazor.io) transaction submission backend.
//!
//! HTTP API per the official docs:
//!   * `POST {endpoint}/sendTransaction` — header `apikey`, JSON body
//!     `{ "transaction": "<base64>", "mode": "fast" }` (+ optional
//!     `safeWindow`, `revertProtection`). Response `{ "signature": "…" }`.
//!   * `GET {endpoint}/getTipAccounts` — returns the tip wallets
//!     BlockRazor expects for priority inclusion (GET only — POST 405s).
//!   * `POST {endpoint}/health` — `{ "result": "…" }` keep-alive.
//!
//! Rate limit defaults to 3 TPS per the docs (raise via BlockRazor).

use arb_config::BlockrazorConfig;
use reqwest::Client;
use serde::Deserialize;
use std::time::Duration;
use thiserror::Error;

#[derive(Error, Debug)]
pub enum BlockrazorError {
    #[error("invalid config: {0}")]
    Config(String),
    #[error("HTTP error: {0}")]
    Http(#[from] reqwest::Error),
    #[error("unexpected response ({status}): {body}")]
    BadResponse { status: u16, body: String },
    #[error("malformed response body: {0}")]
    Malformed(String),
    #[error("no tip accounts returned")]
    NoTipAccounts,
}

#[derive(serde::Serialize)]
struct SendRequest<'a> {
    transaction: &'a str,
    mode: &'a str,
    #[serde(rename = "safeWindow", skip_serializing_if = "Option::is_none")]
    safe_window: Option<u32>,
    #[serde(rename = "revertProtection", skip_serializing_if = "std::ops::Not::not")]
    revert_protection: bool,
}

#[derive(Deserialize)]
struct SendResponse {
    signature: String,
}

#[derive(Deserialize)]
struct HealthResponse {
    #[allow(dead_code)]
    result: String,
}

/// BlockRazor submission client. Construct once at boot; cheap to clone
/// (`reqwest::Client` is an Arc internally). `Debug` is manual to keep
/// `api_key` out of logs.
#[derive(Clone)]
pub struct BlockrazorClient {
    client: Client,
    endpoint: String,
    api_key: String,
    mode: String,
    safe_window: Option<u32>,
    revert_protection: bool,
}

impl BlockrazorClient {
    /// Build a client from config. `endpoint` must be the regional base
    /// (e.g. `https://frankfurt.solana.blockrazor.io`); a trailing slash is
    /// tolerated. `mode` must be `fast` or `sandwichMitigation`.
    pub fn new(client: &Client, cfg: &BlockrazorConfig) -> Result<Self, BlockrazorError> {
        let endpoint = cfg.endpoint.trim_end_matches('/').to_string();
        if endpoint.is_empty() {
            return Err(BlockrazorError::Config("empty endpoint".into()));
        }
        match cfg.mode.as_str() {
            "fast" | "sandwichMitigation" => {}
            other => {
                return Err(BlockrazorError::Config(format!(
                    "invalid mode {:?} — expected \"fast\" or \"sandwichMitigation\"",
                    other
                )))
            }
        }
        // safeWindow only applies to sandwichMitigation; clamp into the
        // documented 3-13 range when the mode needs it.
        let safe_window = if cfg.mode == "sandwichMitigation" {
            Some(cfg.safe_window.clamp(3, 13))
        } else {
            None
        };
        Ok(Self {
            client: client.clone(),
            endpoint,
            api_key: cfg.resolve_api_key(),
            mode: cfg.mode.clone(),
            safe_window,
            revert_protection: cfg.revert_protection,
        })
    }

    fn url(&self, path: &str) -> String {
        format!("{}/{}", self.endpoint, path)
    }

    /// The configured submission mode ("fast"/"sandwichMitigation") —
    /// used by the hot loop for logging without exposing internals.
    pub fn mode(&self) -> &str {
        &self.mode
    }

    /// Submit a fully-signed base64 transaction. Returns the signature on
    /// success. Caller owns rate limiting (3 TPS default per docs).
    pub async fn send_transaction(&self, base64_tx: &str) -> Result<String, BlockrazorError> {
        let body = SendRequest {
            transaction: base64_tx,
            mode: &self.mode,
            safe_window: self.safe_window,
            revert_protection: self.revert_protection,
        };
        let res = self
            .client
            .post(self.url("sendTransaction"))
            .header("apikey", &self.api_key)
            .json(&body)
            .send()
            .await?;
        let status = res.status().as_u16();
        let text = res.text().await?;
        if status != 200 {
            return Err(BlockrazorError::BadResponse {
                status,
                body: text,
            });
        }
        serde_json::from_str::<SendResponse>(&text)
            .map(|r| r.signature)
            .map_err(|_| BlockrazorError::Malformed(text))
    }

    /// Fetch the tip accounts BlockRazor expects. This endpoint is
    /// **GET-only** (verified live: POST returns `405 {"error":"GET only"}`).
    /// Response shape is parsed defensively: `{"tipAccounts": [...]}`,
    /// `{"tip_accounts": [...]}` or a bare `[...]` are all accepted.
    pub async fn get_tip_accounts(&self) -> Result<Vec<String>, BlockrazorError> {
        let res = self
            .client
            .get(self.url("getTipAccounts"))
            .header("apikey", &self.api_key)
            .send()
            .await?;
        let status = res.status().as_u16();
        let text = res.text().await?;
        if status != 200 {
            return Err(BlockrazorError::BadResponse {
                status,
                body: text,
            });
        }
        let v: serde_json::Value =
            serde_json::from_str(&text).map_err(|_| BlockrazorError::Malformed(text.clone()))?;
        let accounts = v
            .get("tipAccounts")
            .or_else(|| v.get("tip_accounts"))
            .or(if v.is_array() { Some(&v) } else { None })
            .and_then(|a| a.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|x| x.as_str().map(String::from))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        if accounts.is_empty() {
            return Err(BlockrazorError::NoTipAccounts);
        }
        Ok(accounts)
    }

    /// `POST /health` keep-alive. BlockRazor recommends a ping every ~30 s
    /// for low-frequency clients to keep the connection warm.
    pub async fn health(&self) -> Result<Duration, BlockrazorError> {
        let t0 = std::time::Instant::now();
        let res = self
            .client
            .post(self.url("health"))
            .header("apikey", &self.api_key)
            .json(&serde_json::json!({}))
            .send()
            .await?;
        let status = res.status().as_u16();
        let text = res.text().await?;
        if status != 200 {
            return Err(BlockrazorError::BadResponse {
                status,
                body: text,
            });
        }
        serde_json::from_str::<HealthResponse>(&text)
            .map_err(|_| BlockrazorError::Malformed(text))?;
        Ok(t0.elapsed())
    }
}

impl std::fmt::Debug for BlockrazorClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BlockrazorClient")
            .field("endpoint", &self.endpoint)
            .field("mode", &self.mode)
            .field("safe_window", &self.safe_window)
            .field("revert_protection", &self.revert_protection)
            .field("api_key", &"<redacted>")
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(endpoint: &str, mode: &str) -> BlockrazorConfig {
        BlockrazorConfig {
            enabled: true,
            endpoint: endpoint.into(),
            api_key: "test-key".into(),
            api_key_env: String::new(),
            mode: mode.into(),
            safe_window: 3,
            revert_protection: false,
        }
    }

    #[test]
    fn client_rejects_empty_endpoint() {
        let c = Client::new();
        let err = BlockrazorClient::new(&c, &cfg("", "fast")).unwrap_err();
        assert!(matches!(err, BlockrazorError::Config(_)));
    }

    #[test]
    fn client_rejects_bad_mode() {
        let c = Client::new();
        let err = BlockrazorClient::new(&c, &cfg("https://x.example", "turbo")).unwrap_err();
        assert!(matches!(err, BlockrazorError::Config(_)));
    }

    #[test]
    fn fast_mode_omits_safe_window() {
        let c = Client::new();
        let br = BlockrazorClient::new(&c, &cfg("https://x.example", "fast")).unwrap();
        assert!(br.safe_window.is_none());
    }

    #[test]
    fn sandwich_mode_keeps_safe_window_in_range() {
        let c = Client::new();
        let mut cc = cfg("https://x.example", "sandwichMitigation");
        cc.safe_window = 99;
        let br = BlockrazorClient::new(&c, &cc).unwrap();
        assert_eq!(br.safe_window, Some(13));
    }

    #[test]
    fn trailing_slash_is_normalized() {
        let c = Client::new();
        let br = BlockrazorClient::new(&c, &cfg("https://x.example/", "fast")).unwrap();
        assert_eq!(br.url("sendTransaction"), "https://x.example/sendTransaction");
    }

    #[test]
    fn send_request_serializes_blockrazor_fields() {
        let body = SendRequest {
            transaction: "b64tx",
            mode: "sandwichMitigation",
            safe_window: Some(5),
            revert_protection: true,
        };
        let j = serde_json::to_value(&body).unwrap();
        assert_eq!(j["transaction"], "b64tx");
        assert_eq!(j["mode"], "sandwichMitigation");
        assert_eq!(j["safeWindow"], 5);
        assert_eq!(j["revertProtection"], true);
        // fast mode: optional fields must be absent, not null.
        let body2 = SendRequest {
            transaction: "b64tx",
            mode: "fast",
            safe_window: None,
            revert_protection: false,
        };
        let j2 = serde_json::to_value(&body2).unwrap();
        assert!(j2.get("safeWindow").is_none());
        assert!(j2.get("revertProtection").is_none());
    }
}
