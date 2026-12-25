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

#[cfg(target_os = "linux")]
fn icmp_checksum_rfc1071(data: &[u8]) -> u16 {
    let mut sum: u32 = 0;
    let mut i = 0;
    while i + 1 < data.len() {
        sum += u32::from(u16::from_be_bytes([data[i], data[i + 1]]));
        i += 2;
    }
    if i < data.len() {
        sum += u32::from(u16::from(data[i]) << 8);
    }
    while (sum >> 16) != 0 {
        sum = (sum & 0xFFFF) + (sum >> 16);
    }
    !(sum as u16)
}

#[cfg(target_os = "linux")]
async fn probe_icmp_rtt_us(ip: IpAddr, seq: u16) -> Option<u64> {
    use std::os::unix::io::{FromRawFd, OwnedFd};
    use std::sync::atomic::AtomicBool;
    use tokio::io::unix::AsyncFd;

    static WARNED_UNAVAILABLE: AtomicBool = AtomicBool::new(false);

    let (domain, proto, is_v6) = match ip {
        IpAddr::V4(_) => (libc::AF_INET, libc::IPPROTO_ICMP, false),
        IpAddr::V6(_) => (libc::AF_INET6, libc::IPPROTO_ICMPV6, true),
    };
    let raw_fd = unsafe {
        libc::socket(
            domain,
            libc::SOCK_DGRAM | libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC,
            proto,
        )
    };
    if raw_fd < 0 {
        let err = std::io::Error::last_os_error();
        if matches!(err.raw_os_error(), Some(libc::EACCES | libc::EPERM))
            && !WARNED_UNAVAILABLE.swap(true, Ordering::Relaxed)
        {
            tracing::warn!(
                error = %err,
                "[ERPC-SWQOS] Fork-free ICMP probe disabled (check net.ipv4.ping_group_range)"
            );
        }
        return None;
    }
    let fd = unsafe { OwnedFd::from_raw_fd(raw_fd) };
    let connect_rc = match ip {
        IpAddr::V4(v4) => {
            let sa = libc::sockaddr_in {
                sin_family: libc::AF_INET as libc::sa_family_t,
                sin_port: 0,
                sin_addr: libc::in_addr {
                    s_addr: u32::from_be_bytes(v4.octets()).to_be(),
                },
                sin_zero: [0; 8],
            };
            unsafe {
                libc::connect(
                    raw_fd,
                    (&sa as *const libc::sockaddr_in).cast(),
                    std::mem::size_of::<libc::sockaddr_in>() as libc::socklen_t,
                )
            }
        }
        IpAddr::V6(v6) => {
            let sa = libc::sockaddr_in6 {
                sin6_family: libc::AF_INET6 as libc::sa_family_t,
                sin6_port: 0,
                sin6_flowinfo: 0,
                sin6_addr: libc::in6_addr {
                    s6_addr: v6.octets(),
                },
                sin6_scope_id: 0,
            };
            unsafe {
                libc::connect(
                    raw_fd,
                    (&sa as *const libc::sockaddr_in6).cast(),
                    std::mem::size_of::<libc::sockaddr_in6>() as libc::socklen_t,
                )
            }
        }
    };
    if connect_rc < 0 {
        return None;
    }

    #[allow(deprecated)]
    let Ok(afd) = AsyncFd::new(fd) else {
        return None;
    };

    let nonce: [u8; 8] = (*b"SOLARB01");
    let seq_be = seq.to_be_bytes();
    let mut req = [0u8; 16];
    req[0] = if is_v6 { 128 } else { 8 }; // ICMPv6 / ICMPv4 Echo Request
    req[4..6].copy_from_slice(&0x5357u16.to_be_bytes());
    req[6..8].copy_from_slice(&seq_be);
    req[8..16].copy_from_slice(&nonce);
    if !is_v6 {
        let csum = icmp_checksum_rfc1071(&req);
        req[2..4].copy_from_slice(&csum.to_be_bytes());
    }

    let t0 = Instant::now();
    let sent = unsafe { libc::send(raw_fd, req.as_ptr().cast(), req.len(), 0) };
    if sent < 0 {
        return None;
    }

    let expected_type = if is_v6 { 129u8 } else { 0u8 };
    let deadline = tokio::time::Instant::now() + Duration::from_millis(1_500);
    let mut buf = [0u8; 128];
    loop {
        let Ok(Ok(mut guard)) = tokio::time::timeout_at(deadline, afd.readable()).await else {
            return None;
        };
        loop {
            let n = unsafe { libc::recv(raw_fd, buf.as_mut_ptr().cast(), buf.len(), 0) };
            if n < 0 {
                let err = std::io::Error::last_os_error();
                if err.kind() == std::io::ErrorKind::WouldBlock {
                    guard.clear_ready();
                    break;
                }
                return None;
            }
            let n = n as usize;
            // Match `seq_be + nonce` ignoring kernel-overwritten ICMP echo identifier.
            if n >= 16 && buf[0] == expected_type && buf[6..8] == seq_be && buf[8..16] == nonce {
                return Some((t0.elapsed().as_micros() as u64).max(1));
            }
        }
    }
}

#[cfg(not(target_os = "linux"))]
async fn probe_icmp_rtt_us(_ip: IpAddr, _seq: u16) -> Option<u64> {
    use std::sync::atomic::AtomicBool;
    static WARNED_NON_LINUX: AtomicBool = AtomicBool::new(false);
    if !WARNED_NON_LINUX.swap(true, Ordering::Relaxed) {
        tracing::warn!("[ERPC-SWQOS] Fork-free ICMP probe unavailable on non-Linux; using SDK RTT snapshot");
    }
    None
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
        Self::connect_with_probe_handle(cfg, None).await
    }

    /// Open the persistent SWQoS QUIC connection, optionally offloading the periodic
    /// 5 s fork-free ICMP RTT probe onto `probe_handle` so it never runs on `fra-exec-rt`.
    pub async fn connect_with_probe_handle(
        cfg: &ErpcSwqosConfig,
        probe_handle: Option<tokio::runtime::Handle>,
    ) -> Result<Self, String> {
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
            let rtt_w = Arc::downgrade(&live_rtt_us);
            let ts_w = Arc::downgrade(&live_rtt_updated_ms);
            let probe_task = async move {
                let mut seq: u16 = 1;
                if let (Some(rtt_a), Some(ts_a)) = (rtt_w.upgrade(), ts_w.upgrade()) {
                    if let Some(us) = probe_icmp_rtt_us(ip, seq).await {
                        rtt_a.store(us, Ordering::Relaxed);
                        ts_a.store(monotonic_ms(boot), Ordering::Relaxed);
                    }
                    seq = seq.wrapping_add(1).max(1);
                }
                loop {
                    tokio::time::sleep(Duration::from_secs(5)).await;
                    let (Some(rtt_a), Some(ts_a)) = (rtt_w.upgrade(), ts_w.upgrade()) else {
                        break;
                    };
                    if let Some(us) = probe_icmp_rtt_us(ip, seq).await {
                        rtt_a.store(us, Ordering::Relaxed);
                        ts_a.store(monotonic_ms(boot), Ordering::Relaxed);
                    }
                    seq = seq.wrapping_add(1).max(1);
                }
            };
            if let Some(h) = probe_handle {
                h.spawn(probe_task);
            } else {
                tokio::spawn(probe_task);
            }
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
    /// `erpc_sdk::swqos::Swqos::send` performs wire validation internally.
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

    #[test]
    fn precheck_signed_tx_accepts_simd0385_v1_and_rejects_zero_sig_or_bad_mask() {
        let build_v1 = |mask: u32, n_ixs: u8, n_addr: u8, sig_byte: u8| -> Vec<u8> {
            let mut b = Vec::new();
            b.push(0x81);
            b.push(1); // num_required_signatures
            b.push(0); // num_readonly_signed
            b.push(1); // num_readonly_unsigned
            b.extend_from_slice(&mask.to_le_bytes());
            b.extend_from_slice(&[0x55; 32]); // recent_blockhash
            b.push(n_ixs);
            b.push(n_addr);
            for i in 0..n_addr {
                b.extend_from_slice(&[i + 1; 32]);
            }
            // config values for mask = 0x0F: priority_fee(u64) + cu_limit(u32) + loaded_data(u32)
            b.extend_from_slice(&123_456u64.to_le_bytes());
            b.extend_from_slice(&150_000u32.to_le_bytes());
            b.extend_from_slice(&655_360u32.to_le_bytes());
            for i in 0..n_ixs {
                b.push(n_addr - 1); // prog_idx
                b.push(1); // 1 account
                b.extend_from_slice(&2u16.to_le_bytes()); // 2 bytes data
                let _ = i;
            }
            for _ in 0..n_ixs {
                b.push(0); // account index 0
                b.extend_from_slice(&[0xAA, 0xBB]);
            }
            b.extend_from_slice(&[sig_byte; 64]);
            b
        };
        assert!(precheck_signed_tx(&build_v1(0x0F, 1, 2, 0x11)).is_ok());
        assert!(precheck_signed_tx(&build_v1(0x0F, 2, 3, 0x22)).is_ok());
        assert!(precheck_signed_tx(&build_v1(0x0F, 1, 2, 0x00)).is_err());
        assert!(precheck_signed_tx(&build_v1(0x01, 1, 2, 0x11)).is_err());
    }
}
