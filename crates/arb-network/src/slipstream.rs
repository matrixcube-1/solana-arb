//! AH13 — Slipstream: multi-protocol submission cascade.
//!
//! The official `allenhark-slipstream` SDK (doc §5) is not yet publicly
//! available on crates.io, so we provide an **equivalent** in-house
//! implementation that satisfies the spec behaviour:
//!   * **Leader-proximity-aware** (delegated to AllenHark servers on our
//!     behalf — all endpoints route to the closest block leader).
//!   * **Fallback chain**: QUIC → HTTPS → Jito sendTransaction (P3.5-bis).
//!     The Node.js-only WebSocket leg is handled by SDK users; not
//!     required for our Rust HFT bot.
//!   * **Sender-agnostic**: Jito is opt-in via [`SlipstreamClient::with_jito`].
//!
//! The client is **sequential with short circuit on success** — first leg
//! that accepts wins. Legs are attempted in the order configured by the
//! caller and each one has its own timeout via the underlying client
//! config.
//!
//! # No-degradation guarantee
//!
//! - `SlipstreamClient` does NOT replace the existing `jito_submitter.rs`;
//!   it simply orchestrates leg attempts. Callers can still submit via
//!   Jito directly if they want to bypass AllenHark.
//! - When `api_key` is empty OR no legs are configured, the client yields
//!   `NoLegs` and does nothing — safe default.

use arb_config::AllenHarkConfig;
use std::time::{Duration, Instant};
use thiserror::Error;
use tracing::{debug, info, warn};

use crate::allenhark_https::{AllenHarkHttpsClient, AllenHarkHttpsError};
#[cfg(feature = "quic")]
use crate::allenhark_quic::{AllenHarkQuicClient, QuicRelayError};
use crate::jito_submitter::{send_transaction as jito_send, JitoSubmitError};

/// Identifies which leg of the cascade accepted / rejected a TX.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Leg {
    Quic,
    Https,
    /// P3.5-bis — Jito Block Engine `/api/v1/transactions` (single TX, not bundle).
    /// Used as last-resort fallback if AH QUIC and AH HTTPS both fail. Jito
    /// protects against sandwich attacks via `bundleOnly=true` (MEV-safe).
    Jito,
}

#[derive(Debug, Clone)]
pub struct SlipstreamResult {
    pub leg: Leg,
    pub request_id: String,
    pub elapsed: Duration,
}

#[derive(Error, Debug)]
pub enum SlipstreamError {
    #[error("QUIC leg failed: {0}")]
    Quic(String),
    #[error("HTTPS leg failed: {0}")]
    Https(String),
    #[error("Jito leg failed: {0}")]
    Jito(String),
    #[error("All legs exhausted")]
    AllFailed {
        quic: Option<String>,
        https: Option<String>,
        jito: Option<String>,
    },
    #[error("No legs configured — AllenHark disabled or api_key missing")]
    NoLegs,
}

/// P3.5-bis — Jito leg configuration. Held by [`SlipstreamClient`] when
/// opt-in via [`SlipstreamClient::with_jito`].
#[derive(Debug, Clone)]
pub struct JitoLegConfig {
    /// Base URL of the Jito Block Engine (e.g. `https://mainnet.block-engine.jito.wtf`).
    pub url: String,
    /// When `true`, use `?bundleOnly=true` (sandwich protection but slot-only).
    /// When `false`, Jito relays the TX to the regular validator queue after
    /// one attempt as a bundle. Default: `true`.
    pub bundle_only: bool,
    /// Shared reqwest client to reuse connection pool. Caller's responsibility.
    pub client: reqwest::Client,
}

pub struct SlipstreamClient {
    #[cfg(feature = "quic")]
    quic: Option<std::sync::Arc<AllenHarkQuicClient>>,
    https: Option<AllenHarkHttpsClient>,
    /// P3.5-bis — opt-in Jito sendTransaction fallback.
    jito: Option<JitoLegConfig>,
    /// Legs to attempt, in order. If empty => NoLegs error.
    order: Vec<Leg>,
    /// P3.5 — hard per-leg wall-clock deadline. If a leg doesn't reply in
    /// this many milliseconds we drop the in-flight attempt and fall
    /// through to the next leg. Default: 50 ms (one Solana slot is 400 ms,
    /// so spending >50 ms per relay means we've already lost the slot).
    leg_timeout_ms: u64,
    /// [JX/M5 PROD 2026-04-27] SS4 fix: simple circuit breaker.
    /// When ALL legs failed, store the wall-clock millisecond timestamp.
    /// The next `submit()` call checks if `now - last_all_failed_at_ms <
    /// breaker_cooldown_ms` and short-circuits with `AllFailed` so we
    /// don't burn 150 ms RTT/cycle into known-down endpoints. Reset to 0
    /// after a successful submit. `0` means "no recent failure".
    last_all_failed_at_ms: std::sync::atomic::AtomicI64,
    /// [JX/M5 PROD 2026-04-27] SS4 fix: cooldown duration in ms.
    /// 0 disables the circuit breaker (legacy behaviour). Default 1000 ms
    /// matches the average Solana confirmation time and gives endpoints
    /// time to recover before the next probe.
    breaker_cooldown_ms: u64,
}

/// P3.5 default per-leg timeout. Chosen so the full cascade (QUIC → HTTPS
/// → hypothetical Jito) fits comfortably inside one Solana slot (400 ms)
/// even in the worst case where all legs hit the full deadline.
pub const DEFAULT_LEG_TIMEOUT_MS: u64 = 50;

/// [JX/M5 PROD 2026-04-27] SS4 fix: default circuit breaker cooldown.
/// When all legs fail simultaneously we suppress further probes for this
/// many milliseconds. 1000 ms = ~2.5 Solana slots — long enough for
/// transient endpoint failures to clear, short enough that recovery is
/// near-instant once endpoints come back.
pub const DEFAULT_BREAKER_COOLDOWN_MS: u64 = 1000;

impl SlipstreamClient {
    /// Build a client from a single AllenHark configuration.
    ///
    /// - When feature `quic` is enabled AND `cfg.enabled`, the QUIC client
    ///   is connected eagerly. If the handshake fails, QUIC is disabled and
    ///   HTTPS becomes the only leg.
    /// - HTTPS is initialised lazily on first send; any instantiation error
    ///   disables that leg.
    pub async fn build(cfg: AllenHarkConfig) -> Self {
        let mut order = Vec::new();

        #[cfg(feature = "quic")]
        let quic = if cfg.enabled && !cfg.api_key.is_empty() {
            match AllenHarkQuicClient::connect(cfg.clone()).await {
                Ok(c) => {
                    order.push(Leg::Quic);
                    info!("[SLIPSTREAM] QUIC leg ready (rtt={:?})", c.rtt());
                    Some(c)
                }
                Err(e) => {
                    warn!("[SLIPSTREAM] QUIC leg disabled: {}", e);
                    None
                }
            }
        } else {
            None
        };

        let https = if cfg.enabled && !cfg.api_key.is_empty() {
            match AllenHarkHttpsClient::new(cfg.clone()) {
                Ok(c) => {
                    order.push(Leg::Https);
                    info!("[SLIPSTREAM] HTTPS leg ready ({})", c.endpoint());
                    Some(c)
                }
                Err(e) => {
                    warn!("[SLIPSTREAM] HTTPS leg disabled: {}", e);
                    None
                }
            }
        } else {
            None
        };

        Self {
            #[cfg(feature = "quic")]
            quic,
            https,
            jito: None,
            order,
            leg_timeout_ms: DEFAULT_LEG_TIMEOUT_MS,
            last_all_failed_at_ms: std::sync::atomic::AtomicI64::new(0),
            breaker_cooldown_ms: DEFAULT_BREAKER_COOLDOWN_MS,
        }
    }

    /// [JX/M5 PROD 2026-04-27] SS4 fix: override the circuit breaker
    /// cooldown. Set to 0 to disable. Returns `self` so the call can be
    /// chained after `build`.
    pub fn with_breaker_cooldown_ms(mut self, ms: u64) -> Self {
        self.breaker_cooldown_ms = ms;
        self
    }

    /// [JX/M5 PROD 2026-04-27] SS4: current breaker cooldown in ms.
    pub fn breaker_cooldown_ms(&self) -> u64 {
        self.breaker_cooldown_ms
    }

    /// P3.5-bis — attach a Jito `sendTransaction` fallback as the 3rd leg.
    /// The Jito leg is appended **after** existing legs so QUIC and HTTPS
    /// always win when they succeed. Idempotent: calling twice replaces
    /// the previous Jito config.
    pub fn with_jito(mut self, cfg: JitoLegConfig) -> Self {
        if self.jito.is_none() {
            self.order.push(Leg::Jito);
            info!("[SLIPSTREAM] Jito leg ready ({})", cfg.url);
        } else {
            debug!("[SLIPSTREAM] Jito leg reconfigured ({})", cfg.url);
        }
        self.jito = Some(cfg);
        self
    }

    /// Number of legs currently active (0..=2).
    pub fn active_legs(&self) -> usize {
        self.order.len()
    }

    /// Leg order used for fallbacks.
    pub fn order(&self) -> &[Leg] {
        &self.order
    }

    /// P3.5 — override the default per-leg timeout (50 ms).
    /// Returns `self` so the call can be chained after `build`.
    pub fn with_leg_timeout_ms(mut self, ms: u64) -> Self {
        self.leg_timeout_ms = ms.max(1);
        self
    }

    /// P3.5 — current per-leg timeout in milliseconds.
    pub fn leg_timeout_ms(&self) -> u64 {
        self.leg_timeout_ms
    }

    /// Submit a signed, base64 TX via the cascade. Stops at first success.
    pub async fn submit(
        &self,
        base64_tx: &str,
    ) -> Result<SlipstreamResult, SlipstreamError> {
        if self.order.is_empty() {
            return Err(SlipstreamError::NoLegs);
        }

        // [JX/M5 PROD 2026-04-27] SS4 fix: circuit breaker probe. When all
        // legs failed recently, short-circuit to avoid burning 150 ms RTT
        // into known-down endpoints on every cycle.
        if self.breaker_cooldown_ms > 0 {
            let now_ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            let last_fail_ms = self
                .last_all_failed_at_ms
                .load(std::sync::atomic::Ordering::Relaxed);
            if last_fail_ms > 0 && now_ms - last_fail_ms < self.breaker_cooldown_ms as i64 {
                debug!(
                    "[SLIPSTREAM] circuit breaker open ({} ms remaining); skipping probe",
                    self.breaker_cooldown_ms as i64 - (now_ms - last_fail_ms)
                );
                return Err(SlipstreamError::AllFailed {
                    quic: Some("breaker_open".into()),
                    https: Some("breaker_open".into()),
                    jito: Some("breaker_open".into()),
                });
            }
        }

        // Without the `quic` feature the variable is never mutated.
        #[allow(unused_assignments, unused_mut)]
        let mut err_quic: Option<String> = None;
        let mut err_https: Option<String> = None;
        let mut err_jito: Option<String> = None;
        let t0 = Instant::now();

        let leg_deadline = Duration::from_millis(self.leg_timeout_ms);

        for leg in &self.order {
            let leg_start = Instant::now();
            match leg {
                Leg::Quic => {
                    #[cfg(feature = "quic")]
                    if let Some(c) = &self.quic {
                        // P3.5: hard per-leg timeout. On elapsed we drop the
                        // in-flight request and fall through to the next leg.
                        match tokio::time::timeout(
                            leg_deadline,
                            c.send_transaction(base64_tx),
                        )
                        .await
                        {
                            Ok(Ok(req_id)) => {
                                return Ok(SlipstreamResult {
                                    leg: Leg::Quic,
                                    request_id: req_id,
                                    elapsed: t0.elapsed(),
                                });
                            }
                            Ok(Err(QuicRelayError::Server { code, message }))
                                if !code.is_retriable() =>
                            {
                                // Non-retriable server error — report and try next leg.
                                let msg = format!("QUIC [{:?}] {}", code, message);
                                debug!("[SLIPSTREAM] {}", msg);
                                err_quic = Some(msg);
                            }
                            Ok(Err(e)) => {
                                debug!("[SLIPSTREAM] QUIC retriable: {}", e);
                                err_quic = Some(e.to_string());
                            }
                            Err(_elapsed) => {
                                let msg = format!(
                                    "QUIC timeout after {} ms",
                                    self.leg_timeout_ms
                                );
                                debug!("[SLIPSTREAM] {}", msg);
                                err_quic = Some(msg);
                            }
                        }
                    }
                }
                Leg::Https => {
                    if let Some(c) = &self.https {
                        match tokio::time::timeout(
                            leg_deadline,
                            c.send_transaction(base64_tx),
                        )
                        .await
                        {
                            Ok(Ok(req_id)) => {
                                return Ok(SlipstreamResult {
                                    leg: Leg::Https,
                                    request_id: req_id,
                                    elapsed: t0.elapsed(),
                                });
                            }
                            Ok(Err(AllenHarkHttpsError::Server { code, message }))
                                if !code.is_retriable() =>
                            {
                                let msg = format!("HTTPS [{:?}] {}", code, message);
                                debug!("[SLIPSTREAM] {}", msg);
                                err_https = Some(msg);
                            }
                            Ok(Err(e)) => {
                                debug!("[SLIPSTREAM] HTTPS retriable: {}", e);
                                err_https = Some(e.to_string());
                            }
                            Err(_elapsed) => {
                                let msg = format!(
                                    "HTTPS timeout after {} ms",
                                    self.leg_timeout_ms
                                );
                                debug!("[SLIPSTREAM] {}", msg);
                                err_https = Some(msg);
                            }
                        }
                    }
                }
                Leg::Jito => {
                    // P3.5-bis — Jito sendTransaction as last-resort fallback.
                    // MEV protection via bundle_only; errors carry Jito's raw text.
                    if let Some(cfg) = &self.jito {
                        match tokio::time::timeout(
                            leg_deadline,
                            jito_send(&cfg.client, &cfg.url, base64_tx, cfg.bundle_only),
                        )
                        .await
                        {
                            Ok(Ok(sig)) => {
                                return Ok(SlipstreamResult {
                                    leg: Leg::Jito,
                                    request_id: sig,
                                    elapsed: t0.elapsed(),
                                });
                            }
                            Ok(Err(JitoSubmitError::Rejected(msg))) => {
                                let msg = format!("Jito rejected: {}", msg);
                                debug!("[SLIPSTREAM] {}", msg);
                                err_jito = Some(msg);
                            }
                            Ok(Err(e)) => {
                                debug!("[SLIPSTREAM] Jito error: {}", e);
                                err_jito = Some(e.to_string());
                            }
                            Err(_elapsed) => {
                                let msg = format!(
                                    "Jito timeout after {} ms",
                                    self.leg_timeout_ms
                                );
                                debug!("[SLIPSTREAM] {}", msg);
                                err_jito = Some(msg);
                            }
                        }
                    }
                }
            }
            debug!(
                "[SLIPSTREAM] leg {:?} exhausted after {:?}",
                leg,
                leg_start.elapsed()
            );
        }

        // [JX/M5 PROD 2026-04-27] SS4 fix: arm the circuit breaker on
        // total failure. The next `submit()` within `breaker_cooldown_ms`
        // will short-circuit immediately.
        if self.breaker_cooldown_ms > 0 {
            let now_ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            self.last_all_failed_at_ms
                .store(now_ms, std::sync::atomic::Ordering::Relaxed);
            warn!(
                "[SLIPSTREAM] all {} legs failed; circuit breaker open for {} ms",
                self.order.len(),
                self.breaker_cooldown_ms
            );
        }

        Err(SlipstreamError::AllFailed {
            quic: err_quic,
            https: err_https,
            jito: err_jito,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_slipstream_disabled_no_legs() {
        let cfg = AllenHarkConfig::default(); // disabled, no key
        let client = SlipstreamClient::build(cfg).await;
        assert_eq!(client.active_legs(), 0);
        let err = client.submit("AQID").await.unwrap_err();
        assert!(matches!(err, SlipstreamError::NoLegs));
    }

    #[tokio::test]
    async fn test_slipstream_enabled_without_key_still_nolegs() {
        // Enabled but api_key missing — legs still cannot be built.
        let cfg = AllenHarkConfig {
            enabled: true,
            api_key: String::new(),
            ..AllenHarkConfig::default()
        };
        let client = SlipstreamClient::build(cfg).await;
        assert_eq!(client.active_legs(), 0);
    }

    #[tokio::test]
    async fn test_slipstream_https_only_when_quic_feature_off() {
        // Without `quic` feature, only HTTPS can be present.
        let cfg = AllenHarkConfig {
            enabled: true,
            api_key: "test_key".into(),
            ..AllenHarkConfig::default()
        };
        let client = SlipstreamClient::build(cfg).await;
        #[cfg(not(feature = "quic"))]
        {
            assert_eq!(client.active_legs(), 1);
            assert_eq!(client.order(), &[Leg::Https]);
        }
        // With quic feature the connect will likely fail in CI (no DNS /
        // whitelist), so we allow 0 or 1 or 2 legs — no strict assertion.
        #[cfg(feature = "quic")]
        {
            assert!(client.active_legs() <= 2);
        }
    }

    #[test]
    fn test_leg_equality() {
        assert_eq!(Leg::Quic, Leg::Quic);
        assert_ne!(Leg::Quic, Leg::Https);
    }

    // ─── P3.5: per-leg timeout ───────────────────────────────────────

    #[tokio::test]
    async fn test_p35_default_leg_timeout_is_50ms() {
        let cfg = AllenHarkConfig::default();
        let client = SlipstreamClient::build(cfg).await;
        assert_eq!(client.leg_timeout_ms(), DEFAULT_LEG_TIMEOUT_MS);
        assert_eq!(DEFAULT_LEG_TIMEOUT_MS, 50);
    }

    #[tokio::test]
    async fn test_p35_with_leg_timeout_ms_overrides_default() {
        let cfg = AllenHarkConfig::default();
        let client = SlipstreamClient::build(cfg).await.with_leg_timeout_ms(25);
        assert_eq!(client.leg_timeout_ms(), 25);
    }

    #[tokio::test]
    async fn test_p35_with_leg_timeout_ms_clamps_to_min_1() {
        // Zero is unsafe (tokio::time::timeout(0) fires immediately), so
        // we clamp to 1 ms instead of propagating the 0.
        let cfg = AllenHarkConfig::default();
        let client = SlipstreamClient::build(cfg).await.with_leg_timeout_ms(0);
        assert_eq!(client.leg_timeout_ms(), 1);
    }

    // ─── P3.5-bis: Jito 3rd leg ──────────────────────────────────────

    fn jito_cfg() -> JitoLegConfig {
        JitoLegConfig {
            url: "https://mainnet.block-engine.jito.wtf".into(),
            bundle_only: true,
            client: reqwest::Client::new(),
        }
    }

    #[tokio::test]
    async fn test_p35bis_with_jito_appends_leg_and_is_last() {
        // AH disabled means 0 legs initially; after with_jito we have Jito only.
        let cfg = AllenHarkConfig::default();
        let client = SlipstreamClient::build(cfg).await.with_jito(jito_cfg());
        assert_eq!(client.active_legs(), 1);
        assert_eq!(client.order().last(), Some(&Leg::Jito));
    }

    #[tokio::test]
    async fn test_p35bis_with_jito_is_idempotent_on_reconfig() {
        // Calling with_jito twice must NOT duplicate the leg in `order`.
        let cfg = AllenHarkConfig::default();
        let mut client = SlipstreamClient::build(cfg)
            .await
            .with_jito(jito_cfg());
        let legs_before = client.active_legs();
        let mut new_cfg = jito_cfg();
        new_cfg.bundle_only = false;
        client = client.with_jito(new_cfg);
        assert_eq!(
            client.active_legs(),
            legs_before,
            "with_jito must not duplicate Leg::Jito in `order`"
        );
    }

    #[tokio::test]
    async fn test_p35bis_jito_is_appended_after_ah_legs() {
        // If AH legs exist, Jito must be strictly after them in the cascade.
        let cfg = AllenHarkConfig {
            enabled: true,
            api_key: "test_key".into(),
            ..AllenHarkConfig::default()
        };
        let client = SlipstreamClient::build(cfg).await.with_jito(jito_cfg());
        let order = client.order();
        // Jito is always the last position when present.
        assert_eq!(order.last(), Some(&Leg::Jito));
        // AH legs (if any) are strictly before Jito.
        let jito_pos = order.iter().position(|l| *l == Leg::Jito).unwrap();
        for (i, leg) in order.iter().enumerate() {
            if i < jito_pos {
                assert_ne!(*leg, Leg::Jito, "Jito must not appear before position {}", jito_pos);
            }
        }
    }

    #[test]
    fn test_p35bis_leg_enum_includes_jito() {
        // Sanity: Jito is distinct from QUIC and HTTPS.
        assert_ne!(Leg::Jito, Leg::Quic);
        assert_ne!(Leg::Jito, Leg::Https);
    }
}
