//! ERPC SWQoS Premium rail: pre-signed transactions over one persistent staked QUIC connection.
//!
//! The identity keypair only authenticates the QUIC connection (it never signs a
//! transaction). One connection is opened at boot and reused for every send; the SDK
//! re-opens it on loss within the provider's reconnect budget.

use std::net::{IpAddr, SocketAddr};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc,
};
use std::time::{Duration, Instant};

use arb_config::ErpcSwqosConfig;
use erpc_sdk::swqos::{check_transaction, Swqos, SwqosRegion, TIP_RECIPIENTS};

/// Pick one ERPC SWQoS tip recipient (`erpc_sdk::swqos::TIP_RECIPIENTS`) by round-robin index.
pub fn erpc_tip_recipient_bytes(index: usize) -> [u8; 32] {
    TIP_RECIPIENTS[index % TIP_RECIPIENTS.len()].to_bytes()
}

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

/// Resolve optional `ip:port` endpoint override (TOML field takes priority over `ERPC_SWQOS_ENDPOINT`).
pub fn effective_swqos_endpoint_override(
    cfg: &ErpcSwqosConfig,
    env_override: Option<&str>,
) -> Option<String> {
    let toml_ep = cfg.endpoint.trim();
    if !toml_ep.is_empty() {
        return Some(toml_ep.to_string());
    }
    env_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
}

/// Parse `time=<num> ms` from Linux `ping -n -c 1` output into integer microseconds (`0` floats).
pub fn parse_ping_rtt_us(stdout: &str) -> Option<u64> {
    let idx = stdout.find("time=")?;
    let rest = &stdout[idx + 5..];
    let token: String = rest
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    if token.is_empty() {
        return None;
    }
    let mut parts = token.splitn(2, '.');
    let whole: u64 = parts.next()?.parse().ok()?;
    let frac_str = parts.next().unwrap_or("");
    let mut frac_us: u64 = 0;
    for i in 0..3 {
        let d = frac_str
            .as_bytes()
            .get(i)
            .and_then(|b| b.is_ascii_digit().then_some((*b - b'0') as u64))
            .unwrap_or(0);
        frac_us = frac_us * 10 + d;
    }
    whole.checked_mul(1_000)?.checked_add(frac_us)
}

async fn probe_icmp_rtt_us(ip: IpAddr) -> Option<u64> {
    let fut = tokio::process::Command::new("ping")
        .args(["-n", "-c", "1", "-W", "1", &ip.to_string()])
        .output();
    let out = tokio::time::timeout(Duration::from_millis(1500), fut)
        .await
        .ok()?
        .ok()?;
    if !out.status.success() {
        return None;
    }
    parse_ping_rtt_us(&String::from_utf8_lossy(&out.stdout))
}

#[inline]
fn monotonic_ms(boot: Instant) -> u64 {
    u64::try_from(boot.elapsed().as_millis()).unwrap_or(u64::MAX)
}

/// Persistent SWQoS QUIC connection to one ERPC region.
pub struct ErpcSwqosRail {
    client: Swqos,
    region: SwqosRegion,
    boot: Instant,
    live_rtt_us: Arc<AtomicU64>,
    live_rtt_updated_ms: Arc<AtomicU64>,
}

impl ErpcSwqosRail {
    /// Default hard ceiling on ERPC SWQoS QUIC tunnel RTT (`#H5`): 5 ms in Frankfurt colocation.
    pub const DEFAULT_MAX_SWQOS_RTT_MS: u64 = 5;

    /// Current active SWQoS endpoint RTT in milliseconds (`None` if no connection is active).
    /// Prefers fresh periodic ICMP probes (avoiding stale boot-handshake QUIC snapshots from
    /// `erpc-sdk::ConnectionInfo::rtt`), falling back to the SDK snapshot if stale (> 30s).
    pub fn current_rtt_ms(&self) -> Option<u64> {
        let us = self.live_rtt_us.load(Ordering::Relaxed);
        if us != u64::MAX {
            let updated_ms = self.live_rtt_updated_ms.load(Ordering::Relaxed);
            if monotonic_ms(self.boot).saturating_sub(updated_ms) <= 30_000 {
                return Some(us.saturating_add(999) / 1_000);
            }
        }
        self.client
            .connections()
            .into_iter()
            .map(|c| u64::try_from(c.rtt.as_millis()).unwrap_or(u64::MAX))
            .min()
    }

    /// Runtime `#H5` watchdog: returns `true` when active QUIC tunnel RTT exceeds `max_rtt_ms`.
    pub fn rtt_exceeds_ms(&self, max_rtt_ms: u64) -> bool {
        if max_rtt_ms == 0 {
            return false;
        }
        self.current_rtt_ms().is_some_and(|rtt| rtt > max_rtt_ms)
    }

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
        let env_ep = std::env::var("ERPC_SWQOS_ENDPOINT").ok();
        if let Some(ep_str) = effective_swqos_endpoint_override(cfg, env_ep.as_deref()) {
            let addr: SocketAddr = ep_str
                .parse()
                .map_err(|_| "erpc_swqos.endpoint / ERPC_SWQOS_ENDPOINT must be ip:port".to_string())?;
            builder = builder.endpoint(region, addr);
        }
        let client = builder
            .connect()
            .await
            .map_err(|e| format!("erpc_swqos connect: {e}"))?;
        let boot = Instant::now();
        let live_rtt_us = Arc::new(AtomicU64::new(u64::MAX));
        let live_rtt_updated_ms = Arc::new(AtomicU64::new(0));
        if let Some(ip) = client.connections().into_iter().next().map(|c| c.address.ip()) {
            if let Some(us) = probe_icmp_rtt_us(ip).await {
                live_rtt_us.store(us, Ordering::Relaxed);
                live_rtt_updated_ms.store(monotonic_ms(boot), Ordering::Relaxed);
            }
            let rtt_w = Arc::downgrade(&live_rtt_us);
            let ts_w = Arc::downgrade(&live_rtt_updated_ms);
            tokio::spawn(async move {
                loop {
                    tokio::time::sleep(Duration::from_secs(5)).await;
                    let (Some(rtt_a), Some(ts_a)) = (rtt_w.upgrade(), ts_w.upgrade()) else {
                        break;
                    };
                    if let Some(us) = probe_icmp_rtt_us(ip).await {
                        rtt_a.store(us, Ordering::Relaxed);
                        ts_a.store(monotonic_ms(boot), Ordering::Relaxed);
                    }
                }
            });
        }
        Ok(Self {
            client,
            region,
            boot,
            live_rtt_us,
            live_rtt_updated_ms,
        })
    }

    /// Public key of the QUIC identity (the one registered in the ERPC dashboard).
    pub fn identity_pubkey(&self) -> String {
        self.client.identity()
    }

    pub fn region(&self) -> SwqosRegion {
        self.region
    }

    /// Snapshot active QUIC connection metadata `(region, address, handshake_dur, rtt_dur)`.
    pub fn connection_summaries(
        &self,
    ) -> Vec<(String, SocketAddr, std::time::Duration, std::time::Duration)> {
        self.client
            .connections()
            .into_iter()
            .map(|c| (c.region.as_str().to_string(), c.address, c.handshake, c.rtt))
            .collect()
    }

    /// Gracefully close the persistent SWQoS QUIC connection.
    pub async fn close(&self) {
        self.client.close().await;
    }

    /// Reject empty/malformed/oversized wire bytes before touching QUIC.
    pub fn validate_wire_for_send(raw_tx_bytes: &[u8]) -> Result<(), String> {
        precheck_signed_tx(raw_tx_bytes)
    }

    /// Hand already-signed bytes to QUIC. Never retried: a late arbitrage is worthless.
    pub async fn send(&self, raw_tx_bytes: Vec<u8>) -> Result<(), String> {
        Self::validate_wire_for_send(&raw_tx_bytes)?;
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
    fn erpc_swqos_tip_recipients_and_min_tip_match_sdk() {
        assert_eq!(
            erpc_sdk::swqos::MIN_TIP_LAMPORTS,
            arb_config::ERPC_SWQOS_MIN_TIP_LAMPORTS
        );
        assert!(!TIP_RECIPIENTS.is_empty());
        let first = erpc_tip_recipient_bytes(0);
        let wrapped = erpc_tip_recipient_bytes(TIP_RECIPIENTS.len());
        assert_eq!(first, wrapped);
        if TIP_RECIPIENTS.len() > 1 {
            assert_ne!(erpc_tip_recipient_bytes(0), erpc_tip_recipient_bytes(1));
        }
    }

    #[test]
    fn v37_swqos_precheck_rejects_malformed_or_oversized_bytes() {
        assert!(precheck_signed_tx(&[]).is_err());
        assert!(precheck_signed_tx(&[1u8; 40]).is_err());
        assert!(precheck_signed_tx(&vec![1u8; 4_096]).is_err());
    }

    #[test]
    fn lot4_red_swqos_validate_wire_for_send_rejects_malformed() {
        assert!(ErpcSwqosRail::validate_wire_for_send(&[]).is_err());
        assert!(ErpcSwqosRail::validate_wire_for_send(&[1u8; 40]).is_err());
    }

    #[test]
    fn swqos_endpoint_env_override_prefers_toml_then_env() {
        let mut cfg = ErpcSwqosConfig::default();
        assert_eq!(effective_swqos_endpoint_override(&cfg, None), None);
        assert_eq!(effective_swqos_endpoint_override(&cfg, Some("   ")), None);
        assert_eq!(
            effective_swqos_endpoint_override(&cfg, Some(" 127.0.0.1:10000 ")),
            Some("127.0.0.1:10000".to_string())
        );
        cfg.endpoint = "10.0.0.2:9001".to_string();
        assert_eq!(
            effective_swqos_endpoint_override(&cfg, Some("127.0.0.1:10000")),
            Some("10.0.0.2:9001".to_string())
        );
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

    #[test]
    fn parse_ping_rtt_us_extracts_subms_and_ms_without_floats() {
        assert_eq!(
            parse_ping_rtt_us("64 bytes from 64.130.57.62: icmp_seq=1 ttl=59 time=0.128 ms\n"),
            Some(128)
        );
        assert_eq!(
            parse_ping_rtt_us("64 bytes from 64.130.57.62: icmp_seq=1 ttl=59 time=1.95 ms"),
            Some(1950)
        );
        assert_eq!(
            parse_ping_rtt_us("64 bytes from 64.130.57.62: icmp_seq=1 ttl=59 time=12 ms"),
            Some(12_000)
        );
        assert_eq!(parse_ping_rtt_us("100% packet loss"), None);
    }
}
