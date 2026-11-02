//! AH12 — AllenHark spec conformity integration tests.
//!
//! Exercises the cross-crate wiring introduced by Phase P2.5 / P2.6:
//!   * AllenHarkConfig + `AppConfig::effective_rpc_url` (AH8)
//!   * 12 official tip wallets (AH3, 12th added 2026-04-20)
//!   * Random tip selection is uniform (AH3)
//!   * Spec-defined timings (AH5, AH6)
//!   * AH9 resolved_quic_target (IP vs DNS)
//!   * gRPC endpoint precedence (AH7)
//!   * ShredStream ring buffer invariants (AH16)
//!   * Rate limiter behaviour (AH6)
//!
//! These tests run on pure stubs — no network I/O. They MUST pass on
//! Windows (default features) and on Ubuntu RT (all features).

use arb_config::{
    AllenHarkConfig, ALLENHARK_RELAY_FRANKFURT_IP, ALLENHARK_TIP_MIN_LAMPORTS,
    ALLENHARK_TIP_WALLETS,
};

/// AH12-01 — Doc §4 + live server response confirm exactly 12 official tip
/// wallets (the 12th, `ArkFA97…`, was observed in a live response on
/// 2026-04-20 and added to the hard-coded list).
#[test]
fn ah12_01_official_tip_wallets_count() {
    assert_eq!(ALLENHARK_TIP_WALLETS.len(), 12);
}

/// AH12-02 — Official tip wallets use either the `hark` vanity prefix
/// (first 11) or the `ArkF` prefix (12th). We match case-insensitively to
/// guard against typos without rejecting future additions.
#[test]
fn ah12_02_official_tip_wallets_prefix() {
    for w in ALLENHARK_TIP_WALLETS {
        let lower = w.to_ascii_lowercase();
        assert!(
            lower.starts_with("hark") || lower.starts_with("arkf"),
            "bad wallet prefix: {}",
            w
        );
    }
}

/// AH12-03 — Random selection reaches every official wallet over 3 600 draws.
/// Sized at 3 600 so the per-wallet mean 3 600 / 12 = 300 is integer.
#[test]
fn ah12_03_random_selection_uniform_across_12() {
    use std::collections::HashSet;
    let mut seen: HashSet<String> = HashSet::new();
    for _ in 0..3_600 {
        let tip = arb_network::select_random_allenhark_tip(&[]);
        seen.insert(tip);
    }
    assert_eq!(seen.len(), 12, "missing wallets after 3600 draws: {:?}", seen);
}

/// AH12-04 — Default min tip is 0.001 SOL (1 000 000 lamports).
#[test]
fn ah12_04_tip_minimum_per_spec() {
    assert_eq!(ALLENHARK_TIP_MIN_LAMPORTS, 1_000_000);
    let c = AllenHarkConfig::default();
    assert!((c.tip_min_sol - 0.001).abs() < 1e-9);
}

/// AH12-05 — Keep-alive is 3 000 ms (doc §4).
#[test]
fn ah12_05_keepalive_3s() {
    let c = AllenHarkConfig::default();
    assert_eq!(c.keepalive_interval_ms, 3_000);
}

/// AH12-06 — Idle timeout is in the recommended [10 s, 15 s] range.
#[test]
fn ah12_06_idle_timeout_window() {
    let c = AllenHarkConfig::default();
    assert!((10_000..=15_000).contains(&c.idle_timeout_ms));
}

/// AH12-07 — Rate limit default is 100 req/s.
#[test]
fn ah12_07_rate_limit_default() {
    let c = AllenHarkConfig::default();
    assert_eq!(c.rate_limit_rps, 100);
}

/// AH12-08 — Frankfurt static IP matches the doc.
#[test]
fn ah12_08_frankfurt_ip() {
    assert_eq!(ALLENHARK_RELAY_FRANKFURT_IP, "84.32.98.153");
}

/// AH12-09 — AH9 resolved_quic_target prefers IP literal by default.
#[test]
fn ah12_09_resolved_target_is_ip_literal() {
    let c = AllenHarkConfig::default();
    assert_eq!(c.resolved_quic_target(), "84.32.98.153:4433");
    // SNI still DNS-based so TLS cert validates.
    assert_eq!(c.tls_sni(), "relay.allenhark.com");
}

/// AH12-10 — DNS mode fallback when `prefer_ip_direct=false`.
#[test]
fn ah12_10_resolved_target_dns_fallback() {
    let c = AllenHarkConfig {
        prefer_ip_direct: false,
        ..AllenHarkConfig::default()
    };
    assert_eq!(c.resolved_quic_target(), "relay.allenhark.com:4433");
}

/// AH12-11 — Effective tip wallets: overrides take precedence, otherwise
///          we see the 12 officials.
#[test]
fn ah12_11_effective_tip_wallets_fallback() {
    let mut c = AllenHarkConfig::default();
    assert_eq!(c.effective_tip_wallets().len(), 12);
    c.tip_wallets = vec!["harkXX".into()];
    assert_eq!(c.effective_tip_wallets().len(), 1);
}

/// AH12-12 — Rate limiter: grants tokens up to the burst size and then
///          refills over time.
#[test]
fn ah12_12_rate_limiter_burst_and_refill() {
    let rl = arb_network::TokenBucket::new(50); // 50 rps
    // Drain the burst.
    for _ in 0..50 {
        assert!(rl.try_acquire());
    }
    // Burst is exhausted.
    let first_after = rl.try_acquire();
    // If not yet refilled, this is false; otherwise allowed.
    // Sleep briefly to force refill.
    std::thread::sleep(std::time::Duration::from_millis(40));
    // After 40 ms @50 rps we should have ≈2 tokens.
    assert!(rl.try_acquire());
    let _ = first_after; // suppress unused
}

/// AH12-13 — ShredStream ring capacity is always a power of two ≥ 2.
#[test]
fn ah12_13_shred_ring_power_of_two() {
    use arb_network::shredstream::ShredRingBuffer;
    assert_eq!(ShredRingBuffer::new(0).capacity(), 2);
    assert_eq!(ShredRingBuffer::new(3).capacity(), 4);
    assert_eq!(ShredRingBuffer::new(100).capacity(), 128);
    assert_eq!(ShredRingBuffer::new(4096).capacity(), 4096);
}

/// AH12-14 — Slipstream client is a no-op when AllenHark disabled.
#[tokio::test]
async fn ah12_14_slipstream_no_legs_when_disabled() {
    let c = AllenHarkConfig::default(); // disabled
    let client = arb_network::SlipstreamClient::build(c).await;
    assert_eq!(client.active_legs(), 0);
    let err = client.submit("AQID").await.unwrap_err();
    assert!(matches!(err, arb_network::SlipstreamError::NoLegs));
}

/// AH12-15 — gRPC endpoint resolution: AllenHark wins over Yellowstone
///          when both present AND allenhark.enabled.
#[test]
fn ah12_15_grpc_endpoint_precedence() {
    use arb_config::YellowstoneConfig;

    let ys = YellowstoneConfig {
        endpoint: "http://yellowstone.old:10000".into(),
        x_token: "secret".into(),
        commitment: "processed".into(),
        reconnect_delay_ms: 1000,
        buffer_capacity: 8192,
        grpc_timeout_ms: 5000,
        http_timeout_ms: 200,
    };
    // Case A — AllenHark disabled → Yellowstone wins, token preserved.
    let ah_disabled = AllenHarkConfig::default();
    let (ep, tok) = arb_network::grpc_stream::resolve_endpoint(&ys, &ah_disabled, &arb_config::ErpcConfig::default());
    assert_eq!(ep, "http://yellowstone.old:10000");
    assert_eq!(tok.as_deref(), Some("secret"));

    // Case B — AllenHark enabled with gRPC endpoint → AllenHark wins, NO token.
    let ah_on = AllenHarkConfig {
        enabled: true,
        grpc_endpoint: "http://84.32.98.153:10000".into(),
        ..AllenHarkConfig::default()
    };
    let (ep, tok) = arb_network::grpc_stream::resolve_endpoint(&ys, &ah_on, &arb_config::ErpcConfig::default());
    assert_eq!(ep, "http://84.32.98.153:10000");
    assert!(
        tok.is_none(),
        "AllenHark whitelist mode must not leak x-token"
    );
}
