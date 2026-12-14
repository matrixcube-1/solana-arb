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

impl BlockrazorError {
    /// Returns `true` only when the relay provably did NOT accept the
    /// transaction, making it safe to submit an alternate-signature fallback
    /// transaction without double-execution risk.
    ///
    /// Returns `false` on ambiguous outcomes (read timeouts, HTTP `408`,
    /// `502..=504`, or malformed `200` response body) where the primary TX
    /// may already be in flight on-chain.
    pub fn is_definitely_not_accepted(&self) -> bool {
        match self {
            Self::Config(_) | Self::NoTipAccounts => true,
            Self::BadResponse { status, .. } => !matches!(*status, 408 | 502 | 503 | 504),
            Self::Http(e) => e.is_connect(),
            Self::Malformed(_) => false,
        }
    }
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
        let expanded = arb_config::expand_env_placeholders(&cfg.endpoint);
        let endpoint = expanded.trim_end_matches('/').to_string();
        if endpoint.is_empty() {
            return Err(BlockrazorError::Config("empty endpoint".into()));
        }
        if endpoint.contains('{') && endpoint.contains('}') {
            return Err(BlockrazorError::Config(
                "unexpanded environment placeholder in endpoint".into(),
            ));
        }
        let api_key = cfg.resolve_api_key();
        if api_key.trim().is_empty() {
            return Err(BlockrazorError::Config(
                "empty BlockRazor api_key (set blockrazor.api_key or blockrazor.api_key_env)".into(),
            ));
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
        // safeWindow and revertProtection only apply to sandwichMitigation;
        // clamp safeWindow into [3, 13] and strip revertProtection in "fast" mode
        // so SWQoS "fast" requests never serialize unsupported bundle fields.
        let safe_window = if cfg.mode == "sandwichMitigation" {
            Some(cfg.safe_window.clamp(3, 13))
        } else {
            None
        };
        let revert_protection = cfg.mode == "sandwichMitigation" && cfg.revert_protection;
        Ok(Self {
            client: client.clone(),
            endpoint,
            api_key,
            mode: cfg.mode.clone(),
            safe_window,
            revert_protection,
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
            max_tps: 0,
        }
    }

    #[test]
    fn client_rejects_empty_endpoint() {
        let c = Client::new();
        let err = BlockrazorClient::new(&c, &cfg("", "fast")).unwrap_err();
        assert!(matches!(err, BlockrazorError::Config(_)));
    }

    #[test]
    fn client_rejects_empty_api_key() {
        let c = Client::new();
        let mut cc = cfg("https://x.example", "fast");
        cc.api_key.clear();
        let err = BlockrazorClient::new(&c, &cc).unwrap_err();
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

    // ── Mock-server integration ─────────────────────────────────────
    // Hand-rolled HTTP/1.1 mock over tokio TcpListener (same convention
    // as arb-metrics — no axum/hyper dev-dep). One request per
    // connection; routes canned by (method, path). Captures the request
    // line, `apikey` header and body so tests can assert on them.

    struct CapturedRequest {
        head: String,
        apikey: Option<String>,
        body: String,
    }

    struct MockServer {
        base: String,
        requests: std::sync::Arc<tokio::sync::Mutex<Vec<CapturedRequest>>>,
        task: tokio::task::JoinHandle<()>,
    }

    impl MockServer {
        async fn spawn(
            routes: std::collections::HashMap<(String, String), (u16, String)>,
        ) -> Self {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let listener =
                tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let requests =
                std::sync::Arc::new(tokio::sync::Mutex::new(Vec::new()));
            let reqs = requests.clone();
            let task = tokio::spawn(async move {
                while let Ok((mut s, _)) = listener.accept().await {
                    let routes = routes.clone();
                    let reqs = reqs.clone();
                    tokio::spawn(async move {
                        let mut buf = Vec::with_capacity(2048);
                        let mut chunk = [0u8; 4096];
                        let split = loop {
                            match s.read(&mut chunk).await {
                                Ok(0) | Err(_) => return,
                                Ok(n) => {
                                    buf.extend_from_slice(&chunk[..n]);
                                    if let Some(p) = buf
                                        .windows(4)
                                        .position(|w| w == b"\r\n\r\n")
                                    {
                                        break p;
                                    }
                                }
                            }
                            if buf.len() > 64 * 1024 {
                                return;
                            }
                        };
                        let head = String::from_utf8_lossy(&buf[..split])
                            .into_owned();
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
                                Ok(n) => {
                                    rest.extend_from_slice(&chunk[..n])
                                }
                            }
                        }
                        let body = String::from_utf8_lossy(
                            &rest[..content_len.min(rest.len())],
                        )
                        .into_owned();
                        let apikey = head.lines().find_map(|l| {
                            l.to_ascii_lowercase()
                                .strip_prefix("apikey:")
                                .map(|v| v.trim().to_string())
                        });
                        let mut parts = head.lines().next()
                            .unwrap_or("")
                            .split_whitespace();
                        let (method, path) = (
                            parts.next().unwrap_or("").to_string(),
                            parts.next().unwrap_or("").to_string(),
                        );
                        reqs.lock().await.push(CapturedRequest {
                            head: head.clone(),
                            apikey,
                            body: body.clone(),
                        });
                        let (status, rbody) = routes
                            .get(&(method, path.clone()))
                            .cloned()
                            .unwrap_or((404, "{\"error\":\"no route\"}".into()));
                        let reason = if status == 200 { "OK" } else { "ERR" };
                        let resp = format!(
                            "HTTP/1.1 {} {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            status, reason, rbody.len(), rbody
                        );
                        let _ = s.write_all(resp.as_bytes()).await;
                    });
                }
            });
            Self {
                base: format!("http://{}", addr),
                requests,
                task,
            }
        }

        async fn captured(&self) -> Vec<(String, Option<String>, String)> {
            self.requests
                .lock()
                .await
                .iter()
                .map(|r| {
                    (
                        r.head.lines().next().unwrap_or("").to_string(),
                        r.apikey.clone(),
                        r.body.clone(),
                    )
                })
                .collect()
        }
    }

    impl Drop for MockServer {
        fn drop(&mut self) {
            self.task.abort();
        }
    }

    #[tokio::test]
    async fn send_transaction_happy_path() {
        let mut routes = std::collections::HashMap::new();
        routes.insert(
            ("POST".into(), "/sendTransaction".into()),
            (200u16, "{\"signature\":\"5xSigMock\"}".into()),
        );
        let mock = MockServer::spawn(routes).await;
        let br = BlockrazorClient::new(&Client::new(), &cfg(&mock.base, "fast"))
            .unwrap();
        let sig = br.send_transaction("dHhmb28=").await.unwrap();
        assert_eq!(sig, "5xSigMock");
        let cap = mock.captured().await;
        assert_eq!(cap.len(), 1);
        assert_eq!(cap[0].0, "POST /sendTransaction HTTP/1.1");
        assert_eq!(cap[0].1.as_deref(), Some("test-key"));
        let sent: serde_json::Value =
            serde_json::from_str(&cap[0].2).unwrap();
        assert_eq!(sent["transaction"], "dHhmb28=");
        assert_eq!(sent["mode"], "fast");
    }

    #[tokio::test]
    async fn send_transaction_http_error_maps_badresponse() {
        let mut routes = std::collections::HashMap::new();
        routes.insert(
            ("POST".into(), "/sendTransaction".into()),
            (429u16, "{\"error\":\"rate limit\"}".into()),
        );
        let mock = MockServer::spawn(routes).await;
        let br = BlockrazorClient::new(&Client::new(), &cfg(&mock.base, "fast"))
            .unwrap();
        match br.send_transaction("eA==").await {
            Err(BlockrazorError::BadResponse { status, .. }) => {
                assert_eq!(status, 429)
            }
            other => panic!("expected BadResponse(429), got {:?}", other.map(|_| ())),
        }
    }

    #[tokio::test]
    async fn send_transaction_malformed_body() {
        let mut routes = std::collections::HashMap::new();
        routes.insert(
            ("POST".into(), "/sendTransaction".into()),
            (200u16, "not-json".into()),
        );
        let mock = MockServer::spawn(routes).await;
        let br = BlockrazorClient::new(&Client::new(), &cfg(&mock.base, "fast"))
            .unwrap();
        assert!(matches!(
            br.send_transaction("eA==").await,
            Err(BlockrazorError::Malformed(_))
        ));
    }

    #[tokio::test]
    async fn get_tip_accounts_uses_get_and_parses() {
        // Regression: the live endpoint returns 405 {"error":"GET only"}
        // on POST — the mock only has a GET route, so a POST regression
        // surfaces as 404 instead of silently passing.
        let mut routes = std::collections::HashMap::new();
        routes.insert(
            ("GET".into(), "/getTipAccounts".into()),
            (
                200u16,
                "{\"tipAccounts\":[\"TipA111\",\"TipB222\"]}".into(),
            ),
        );
        let mock = MockServer::spawn(routes).await;
        let br = BlockrazorClient::new(&Client::new(), &cfg(&mock.base, "fast"))
            .unwrap();
        let tips = br.get_tip_accounts().await.unwrap();
        assert_eq!(tips, vec!["TipA111".to_string(), "TipB222".to_string()]);
        let cap = mock.captured().await;
        assert!(cap[0].0.starts_with("GET "),
            "getTipAccounts must be GET (405 on POST live): {}", cap[0].0);
    }

    #[tokio::test]
    async fn get_tip_accounts_accepts_snake_case_and_bare_array() {
        for body in [
            "{\"tip_accounts\":[\"X1\"]}",
            "[\"X2\",\"X3\"]",
        ] {
            let mut routes = std::collections::HashMap::new();
            routes.insert(
                ("GET".into(), "/getTipAccounts".into()),
                (200u16, body.to_string()),
            );
            let mock = MockServer::spawn(routes).await;
            let br =
                BlockrazorClient::new(&Client::new(), &cfg(&mock.base, "fast"))
                    .unwrap();
            assert!(!br.get_tip_accounts().await.unwrap().is_empty());
        }
    }

    #[tokio::test]
    async fn health_returns_latency() {
        let mut routes = std::collections::HashMap::new();
        routes.insert(
            ("POST".into(), "/health".into()),
            (200u16, "{\"result\":\"ok\"}".into()),
        );
        let mock = MockServer::spawn(routes).await;
        let br = BlockrazorClient::new(&Client::new(), &cfg(&mock.base, "fast"))
            .unwrap();
        assert!(br.health().await.is_ok());
    }

    #[tokio::test]
    async fn is_definitely_not_accepted_classifies_ambiguous_vs_definite() {
        assert!(BlockrazorError::Config("bad".into()).is_definitely_not_accepted());
        assert!(BlockrazorError::NoTipAccounts.is_definitely_not_accepted());
        assert!(!BlockrazorError::Malformed("bad json".into()).is_definitely_not_accepted());

        for definite_status in [400u16, 401, 403, 404, 405, 422, 429, 500] {
            let err = BlockrazorError::BadResponse {
                status: definite_status,
                body: String::new(),
            };
            assert!(
                err.is_definitely_not_accepted(),
                "status {definite_status} should be definitely not accepted"
            );
        }
        for ambiguous_status in [408u16, 502, 503, 504] {
            let err = BlockrazorError::BadResponse {
                status: ambiguous_status,
                body: String::new(),
            };
            assert!(
                !err.is_definitely_not_accepted(),
                "status {ambiguous_status} must be treated as ambiguous"
            );
        }

        // Definite transport failure: closed local port (TCP connect refused).
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let closed_addr = listener.local_addr().unwrap();
        drop(listener);
        let closed_cfg = cfg(&format!("http://{closed_addr}"), "fast");
        let br_closed = BlockrazorClient::new(&Client::new(), &closed_cfg).unwrap();
        let conn_err = br_closed.send_transaction("eA==").await.unwrap_err();
        assert!(conn_err.is_definitely_not_accepted());

        // Ambiguous transport failure: accepted socket that stalls past read timeout.
        let stall_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let stall_addr = stall_listener.local_addr().unwrap();
        let _stall_task = tokio::spawn(async move {
            if let Ok((_sock, _)) = stall_listener.accept().await {
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
        });
        let timeout_client = Client::builder()
            .timeout(Duration::from_millis(40))
            .build()
            .unwrap();
        let stall_cfg = cfg(&format!("http://{stall_addr}"), "fast");
        let br_stall = BlockrazorClient::new(&timeout_client, &stall_cfg).unwrap();
        let timeout_err = br_stall.send_transaction("eA==").await.unwrap_err();
        assert!(!timeout_err.is_definitely_not_accepted());
    }
}
