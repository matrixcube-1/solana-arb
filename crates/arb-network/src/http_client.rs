//! HTTP client — pooled HTTP2 + rustls for OKX/Jupiter router quotes.
//!
//! Source: Network/network.rs http_client.rs (0 bug)

use reqwest::Client;
use std::time::Duration;

/// Build a reusable HTTP client with HFT-optimized settings.
pub fn build_router_client(timeout_ms: u64) -> Client {
    Client::builder()
        .timeout(Duration::from_millis(timeout_ms))
        .tcp_nodelay(true)
        .pool_idle_timeout(Some(Duration::from_secs(90)))
        .pool_max_idle_per_host(8)
        .http2_keep_alive_interval(Some(Duration::from_secs(15)))
        .http2_keep_alive_while_idle(true)
        .http2_adaptive_window(true)
        .use_rustls_tls()
        .build()
        .expect("Failed to build HTTP client")
}

/// Fetch a swap quote from the DEX router.
pub async fn fetch_router_quote(
    client: &Client,
    router_url: &str,
    input_mint: &str,
    output_mint: &str,
    amount_lamports: u64,
) -> Result<serde_json::Value, reqwest::Error> {
    client
        .get(format!("{}/v1/quote", router_url))
        .query(&[
            ("inputMint", input_mint),
            ("outputMint", output_mint),
            ("amount", &amount_lamports.to_string()),
        ])
        .send()
        .await?
        .json()
        .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_http_client_builds() {
        let client = build_router_client(200);
        // Just verify it doesn't panic
        let _ = client;
    }
}
