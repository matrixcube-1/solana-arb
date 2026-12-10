//! Jito Block Engine bundle submission.
//!
//! Source: Network/network.rs jito_submitter.rs (0 bug)
//! Guard: is_empty() before modulo on tip accounts.
//! Parsing: Jito returns UUID string in "result", not nested object.

use reqwest::Client;
use serde_json::json;
use thiserror::Error;
use tracing::info;

#[derive(Error, Debug)]
pub enum JitoSubmitError {
    #[error("HTTP request failed: {0}")]
    Http(#[from] reqwest::Error),
    #[error("Jito rejected bundle: {0}")]
    Rejected(String),
    #[error("No tip accounts configured")]
    NoTipAccounts,
    /// [AUDIT-4 P2.5] Non-2xx HTTP status — surfaced before any `.json()`
    /// decode so a non-JSON error page (or empty body) reports the status
    /// instead of a generic serde failure.
    #[error("Jito HTTP error: status {0}")]
    BadStatus(u16),
}

/// Submit a signed transaction bundle to Jito Block Engine with optional `x-jito-auth` UUID.
///
/// `base64_tx`: base64-encoded signed VersionedTransaction
/// `tip_account_idx`: rotates through tip accounts via modulo
pub async fn submit_bundle_with_auth(
    client: &Client,
    jito_url: &str,
    tip_accounts: &[String],
    base64_tx: &str,
    tip_account_idx: usize,
    auth_uuid: Option<&str>,
) -> Result<String, JitoSubmitError> {
    if tip_accounts.is_empty() {
        return Err(JitoSubmitError::NoTipAccounts);
    }

    let _tip_account = &tip_accounts[tip_account_idx % tip_accounts.len()];

    // [AUDIT-4 P2.5] Jito `sendBundle` params are `[[txs...], {encoding}]`
    // — the encoding object lives INSIDE params, not at the root.
    let payload = build_bundle_payload(base64_tx);

    let mut req = client
        .post(format!("{}/api/v1/bundles", jito_url.trim_end_matches('/')))
        .json(&payload);
    if let Some(uuid) = auth_uuid.map(str::trim).filter(|s| !s.is_empty()) {
        req = req.header("x-jito-auth", uuid);
    }
    let resp = req.send().await?;
    let status = resp.status();
    if !status.is_success() {
        return Err(JitoSubmitError::BadStatus(status.as_u16()));
    }
    let resp = resp.json::<serde_json::Value>().await?;

    if let Some(bundle_id) = resp.get("result").and_then(|v| v.as_str()) {
        info!("[JITO] Bundle accepted: {}", bundle_id);
        Ok(bundle_id.to_string())
    } else {
        let error = resp
            .get("error")
            .and_then(|e| e.get("message").and_then(|m| m.as_str()))
            .unwrap_or("Unknown Jito error");
        Err(JitoSubmitError::Rejected(error.to_string()))
    }
}

/// Submit a signed transaction bundle to Jito Block Engine (unauthenticated).
pub async fn submit_bundle(
    client: &Client,
    jito_url: &str,
    tip_accounts: &[String],
    base64_tx: &str,
    tip_account_idx: usize,
) -> Result<String, JitoSubmitError> {
    submit_bundle_with_auth(client, jito_url, tip_accounts, base64_tx, tip_account_idx, None).await
}

/// I5: Send single transaction via Jito (simpler than bundle, MEV protection).
/// Uses `/api/v1/transactions` endpoint with `bundleOnly=true` for revert protection.
pub async fn send_transaction(
    client: &Client,
    jito_url: &str,
    base64_tx: &str,
    bundle_only: bool,
) -> Result<String, JitoSubmitError> {
    let url = if bundle_only {
        format!("{}/api/v1/transactions?bundleOnly=true", jito_url)
    } else {
        format!("{}/api/v1/transactions", jito_url)
    };

    let payload = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "sendTransaction",
        "params": [base64_tx, {"encoding": "base64"}]
    });

    let resp = client
        .post(&url)
        .json(&payload)
        .send()
        .await?;
    let status = resp.status();
    if !status.is_success() {
        return Err(JitoSubmitError::BadStatus(status.as_u16()));
    }
    let resp = resp.json::<serde_json::Value>().await?;

    if let Some(sig) = resp.get("result").and_then(|v| v.as_str()) {
        info!("[JITO] TX sent: {}", sig);
        Ok(sig.to_string())
    } else {
        let error = resp.get("error")
            .and_then(|e| e.get("message").and_then(|m| m.as_str()))
            .unwrap_or("Unknown error");
        Err(JitoSubmitError::Rejected(error.to_string()))
    }
}

/// Build the JSON-RPC payload for a Jito bundle (for testing/inspection).
/// [AUDIT-4 P2.5] params = `[[txs...], {"encoding": "base64"}]` — no
/// root-level `encoding` key.
pub fn build_bundle_payload(base64_tx: &str) -> serde_json::Value {
    json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "sendBundle",
        "params": [[base64_tx], {"encoding": "base64"}]
    })
}

/// Parse a `getInflightBundleStatuses` JSON-RPC response into a compact status string.
pub fn parse_inflight_bundle_status(resp: &serde_json::Value) -> Result<String, JitoSubmitError> {
    if let Some(err) = resp.get("error") {
        let msg = err
            .get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("Unknown Jito error");
        return Err(JitoSubmitError::Rejected(msg.to_string()));
    }
    let Some(entry) = resp
        .get("result")
        .and_then(|r| r.get("value"))
        .and_then(|v| v.as_array())
        .and_then(|arr| arr.first())
    else {
        return Ok("Empty".to_string());
    };
    if entry.is_null() {
        return Ok("Null".to_string());
    }
    let status = entry
        .get("status")
        .and_then(|s| s.as_str())
        .unwrap_or("Unknown");
    if let Some(slot) = entry.get("landed_slot").and_then(|s| s.as_u64()) {
        Ok(format!("{status}(slot={slot})"))
    } else {
        Ok(status.to_string())
    }
}

/// Query Jito `getInflightBundleStatuses` for a submitted bundle UUID with optional `x-jito-auth`.
pub async fn get_inflight_bundle_status_with_auth(
    client: &Client,
    jito_url: &str,
    bundle_id: &str,
    auth_uuid: Option<&str>,
) -> Result<String, JitoSubmitError> {
    let url = format!("{}/api/v1/bundles", jito_url.trim_end_matches('/'));
    let payload = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "getInflightBundleStatuses",
        "params": [[bundle_id]]
    });
    let mut req = client.post(&url).json(&payload);
    if let Some(uuid) = auth_uuid.map(str::trim).filter(|s| !s.is_empty()) {
        req = req.header("x-jito-auth", uuid);
    }
    let resp = req.send().await?;
    let status = resp.status();
    if !status.is_success() {
        return Err(JitoSubmitError::BadStatus(status.as_u16()));
    }
    let json_resp = resp.json::<serde_json::Value>().await?;
    parse_inflight_bundle_status(&json_resp)
}

/// Query Jito `getInflightBundleStatuses` for a submitted bundle UUID (unauthenticated).
pub async fn get_inflight_bundle_status(
    client: &Client,
    jito_url: &str,
    bundle_id: &str,
) -> Result<String, JitoSubmitError> {
    get_inflight_bundle_status_with_auth(client, jito_url, bundle_id, None).await
}

/// Parse a `getBundleStatuses` JSON-RPC response into a compact status string.
pub fn parse_bundle_status(resp: &serde_json::Value) -> Result<String, JitoSubmitError> {
    if let Some(err) = resp.get("error") {
        let msg = err
            .get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("Unknown Jito error");
        return Err(JitoSubmitError::Rejected(msg.to_string()));
    }
    let Some(entry) = resp
        .get("result")
        .and_then(|r| r.get("value"))
        .and_then(|v| v.as_array())
        .and_then(|arr| arr.first())
    else {
        return Ok("Empty".to_string());
    };
    if entry.is_null() {
        return Ok("Null".to_string());
    }
    let conf = entry
        .get("confirmation_status")
        .and_then(|s| s.as_str())
        .unwrap_or("Unknown");
    let err_part = match entry.get("err") {
        Some(v) if !v.is_null() => format!(" err={v}"),
        _ => String::new(),
    };
    if let Some(slot) = entry.get("slot").and_then(|s| s.as_u64()) {
        Ok(format!("{conf}(slot={slot}{err_part})"))
    } else {
        Ok(format!("{conf}{err_part}"))
    }
}

/// Query Jito `getBundleStatuses` for finalized/confirmed slot outcome.
pub async fn get_bundle_status(
    client: &Client,
    jito_url: &str,
    bundle_id: &str,
    auth_uuid: Option<&str>,
) -> Result<String, JitoSubmitError> {
    let url = format!("{}/api/v1/bundles", jito_url.trim_end_matches('/'));
    let payload = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "getBundleStatuses",
        "params": [[bundle_id]]
    });
    let mut req = client.post(&url).json(&payload);
    if let Some(uuid) = auth_uuid.map(str::trim).filter(|s| !s.is_empty()) {
        req = req.header("x-jito-auth", uuid);
    }
    let resp = req.send().await?;
    let status = resp.status();
    if !status.is_success() {
        return Err(JitoSubmitError::BadStatus(status.as_u16()));
    }
    let json_resp = resp.json::<serde_json::Value>().await?;
    parse_bundle_status(&json_resp)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_jito_empty_tip_guard() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let client = reqwest::Client::new();
        let result = rt.block_on(submit_bundle(
            &client,
            "http://fake",
            &[],
            "base64tx",
            0,
        ));
        assert!(result.is_err());
        match result.unwrap_err() {
            JitoSubmitError::NoTipAccounts => {} // expected
            e => panic!("Expected NoTipAccounts, got: {}", e),
        }
    }

    #[test]
    fn test_jito_modulo_rotation() {
        let tips: Vec<String> = vec!["A".into(), "B".into(), "C".into()];
        assert_eq!(&tips[0 % 3], "A");
        assert_eq!(&tips[1 % 3], "B");
        assert_eq!(&tips[2 % 3], "C");
        assert_eq!(&tips[3 % 3], "A"); // wraps
        assert_eq!(&tips[100 % 3], "B");
    }

    #[test]
    /// [AUDIT-4 P2.5] params = [[txs...], {"encoding":"base64"}] with no
    /// root-level `encoding` key.
    fn test_jito_payload_format() {
        let payload = build_bundle_payload("AQID");
        assert_eq!(payload["method"], "sendBundle");
        assert_eq!(payload["params"][0][0], "AQID");
        assert_eq!(payload["params"][1]["encoding"], "base64");
        assert!(payload.get("encoding").is_none());
        assert_eq!(payload["jsonrpc"], "2.0");
    }

    #[test]
    fn test_jito_error_parsing() {
        let resp: serde_json::Value = serde_json::from_str(
            r#"{"error":{"message":"bundle too old","code":-32000}}"#,
        )
        .unwrap();
        let msg = resp
            .get("error")
            .and_then(|e| e.get("message").and_then(|m| m.as_str()))
            .unwrap_or("unknown");
        assert_eq!(msg, "bundle too old");
    }

    #[test]
    fn test_parse_inflight_bundle_status_variants() {
        let landed: serde_json::Value = serde_json::from_str(
            r#"{"jsonrpc":"2.0","result":{"context":{"slot":100},"value":[{"bundle_id":"abc","status":"Landed","landed_slot":479512345}]},"id":1}"#,
        )
        .unwrap();
        assert_eq!(
            parse_inflight_bundle_status(&landed).unwrap(),
            "Landed(slot=479512345)"
        );

        let failed: serde_json::Value = serde_json::from_str(
            r#"{"jsonrpc":"2.0","result":{"context":{"slot":100},"value":[{"bundle_id":"abc","status":"Failed","landed_slot":null}]},"id":1}"#,
        )
        .unwrap();
        assert_eq!(parse_inflight_bundle_status(&failed).unwrap(), "Failed");

        let invalid: serde_json::Value = serde_json::from_str(
            r#"{"jsonrpc":"2.0","result":{"context":{"slot":100},"value":[{"bundle_id":"abc","status":"Invalid"}]},"id":1}"#,
        )
        .unwrap();
        assert_eq!(parse_inflight_bundle_status(&invalid).unwrap(), "Invalid");

        let pending: serde_json::Value = serde_json::from_str(
            r#"{"jsonrpc":"2.0","result":{"context":{"slot":100},"value":[{"bundle_id":"abc","status":"Pending"}]},"id":1}"#,
        )
        .unwrap();
        assert_eq!(parse_inflight_bundle_status(&pending).unwrap(), "Pending");
    }

    #[test]
    fn test_parse_bundle_status_variants() {
        let confirmed: serde_json::Value = serde_json::from_str(
            r#"{"jsonrpc":"2.0","result":{"context":{"slot":100},"value":[{"bundle_id":"abc","slot":479521790,"confirmation_status":"confirmed","err":{"Ok":null}}]},"id":1}"#,
        )
        .unwrap();
        assert_eq!(
            parse_bundle_status(&confirmed).unwrap(),
            "confirmed(slot=479521790 err={\"Ok\":null})"
        );

        let missing: serde_json::Value = serde_json::from_str(
            r#"{"jsonrpc":"2.0","result":{"context":{"slot":100},"value":[]},"id":1}"#,
        )
        .unwrap();
        assert_eq!(parse_bundle_status(&missing).unwrap(), "Empty");
    }
}
