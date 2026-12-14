//! ERPC SWQoS Premium rail: pre-signed transactions over one persistent staked QUIC connection.
//!
//! The identity keypair only authenticates the QUIC connection (it never signs a
//! transaction). One connection is opened at boot and reused for every send; the SDK
//! re-opens it on loss within the provider's reconnect budget.

use std::net::SocketAddr;

use arb_config::ErpcSwqosConfig;
use erpc_sdk::swqos::{check_transaction, Swqos, SwqosRegion};

/// Map a config region name onto the SDK region (`None` = not an ERPC SWQoS region).
pub fn swqos_region_from_str(region: &str) -> Option<SwqosRegion> {
    match region.trim().to_ascii_lowercase().as_str() {
        "frankfurt" => Some(SwqosRegion::Frankfurt),
        "amsterdam" => Some(SwqosRegion::Amsterdam),
        "london" => Some(SwqosRegion::London),
        "ny" => Some(SwqosRegion::Ny),
        "tokyo" => Some(SwqosRegion::Tokyo),
        "singapore" => Some(SwqosRegion::Singapore),
        _ => None,
    }
}

/// Offline wire check of signed transaction bytes (format, size, signature count).
pub fn precheck_signed_tx(raw_tx_bytes: &[u8]) -> Result<(), String> {
    check_transaction(raw_tx_bytes)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Persistent SWQoS QUIC connection to one ERPC region.
pub struct ErpcSwqosRail {
    client: Swqos,
    region: SwqosRegion,
}

impl ErpcSwqosRail {
    /// Open the single persistent connection. Any configuration or handshake failure is
    /// returned to the caller, which keeps running on its other rails.
    pub async fn connect(cfg: &ErpcSwqosConfig) -> Result<Self, String> {
        cfg.validate().map_err(|e| e.to_string())?;
        if !cfg.enabled {
            return Err("erpc_swqos is disabled".to_string());
        }
        let region = swqos_region_from_str(&cfg.region)
            .ok_or_else(|| format!("unknown erpc_swqos.region '{}'", cfg.region))?;
        let builder = Swqos::builder();
        let builder = if cfg.identity_path.trim().is_empty() {
            builder.identity_from_env(cfg.identity_env.trim())
        } else {
            builder.identity_from_file(cfg.identity_path.trim())
        }
        .map_err(|e| format!("erpc_swqos identity: {e}"))?;
        let mut builder = builder.regions([region]);
        if !cfg.endpoint.trim().is_empty() {
            let addr: SocketAddr = cfg
                .endpoint
                .trim()
                .parse()
                .map_err(|_| "erpc_swqos.endpoint must be ip:port".to_string())?;
            builder = builder.endpoint(region, addr);
        }
        let client = builder
            .connect()
            .await
            .map_err(|e| format!("erpc_swqos connect: {e}"))?;
        Ok(Self { client, region })
    }

    /// Public key of the QUIC identity (the one registered in the ERPC dashboard).
    pub fn identity_pubkey(&self) -> String {
        self.client.identity()
    }

    pub fn region(&self) -> SwqosRegion {
        self.region
    }

    /// Hand already-signed bytes to QUIC. Never retried: a late arbitrage is worthless.
    pub async fn send(&self, raw_tx_bytes: Vec<u8>) -> Result<(), String> {
        self.client
            .send(raw_tx_bytes)
            .await
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn v37_swqos_region_mapping_matches_config_region_list() {
        for region in arb_config::ERPC_SWQOS_REGIONS {
            assert!(swqos_region_from_str(region).is_some(), "{region}");
        }
        assert_eq!(swqos_region_from_str(" Frankfurt "), Some(SwqosRegion::Frankfurt));
        assert_eq!(swqos_region_from_str("mars"), None);
    }

    #[test]
    fn v37_swqos_precheck_rejects_malformed_or_oversized_bytes() {
        assert!(precheck_signed_tx(&[]).is_err());
        assert!(precheck_signed_tx(&[1u8; 40]).is_err());
        assert!(precheck_signed_tx(&vec![1u8; 4_096]).is_err());
    }

    #[tokio::test]
    async fn v37_swqos_connect_fails_closed_without_usable_identity() {
        let disabled = ErpcSwqosConfig::default();
        assert!(ErpcSwqosRail::connect(&disabled).await.is_err());

        let missing_file = ErpcSwqosConfig {
            enabled: true,
            identity_path: "/nonexistent/erpc-swqos-identity.json".into(),
            ..ErpcSwqosConfig::default()
        };
        let err = ErpcSwqosRail::connect(&missing_file).await.err().unwrap();
        assert!(err.contains("identity"), "{err}");

        let bad_region = ErpcSwqosConfig {
            region: "mars".into(),
            ..missing_file
        };
        assert!(ErpcSwqosRail::connect(&bad_region).await.is_err());
    }
}
