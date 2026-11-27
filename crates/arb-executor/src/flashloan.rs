//! P3.8 — Multi-provider Flashloan abstraction (Kamino + Solend).
//!
//! # Purpose
//!
//! Kamino (`KLend2g3…`) is our primary flashloan source (0.1 bp fee, on-chain verified
//! via the P4.2 validation against `@kamino-finance/klend-sdk@3.2.18`).
//! Solend (`So1endDq2…`) is our backup for when a Kamino reserve is dry,
//! paused, or rate-limited. Both programs expose **borrow + repay** pairs
//! wrapped in a single atomic transaction.
//!
//! This module introduces a narrow trait every provider implements so the
//! main pipeline can swap providers without branching on concrete types.
//!
//! ```text
//! ┌──────────────────┐     ┌────────────────────────────┐
//! │ FlashloanRouter  │──▶  │ dyn FlashloanProvider      │
//! │ (P3.8b)          │     │   ├─ name()                │
//! └──────────────────┘     │   ├─ fee_bps()             │
//!                          │   ├─ program_id()          │
//!                          │   ├─ borrow_ix_data()      │
//!                          │   └─ repay_ix_data()       │
//!                          └────────────────────────────┘
//!                                  ▲            ▲
//!                                  │            │
//!                        ┌─────────┘            └──────────┐
//!                        │                                 │
//!                 ┌──────────────┐                 ┌──────────────┐
//!                 │ KaminoFlash  │                 │ SolendFlash  │
//!                 │ (0.1 bp)      │                 │ (≈ 30 bps)   │
//!                 └──────────────┘                 └──────────────┘
//! ```
//!
//! # No-degradation guarantee
//!
//! * Kamino logic in `kamino_flash.rs` is NOT altered; this module wraps
//!   the existing `flash_borrow_ix_data` / `flash_repay_ix_data` helpers
//!   inside the new trait. If `KaminoProvider` behaves differently than
//!   the bare `kamino_flash::stub::*` functions in tests, that's a bug.
//! * Solend has not been wired into the main pipeline yet. This module
//!   is dormant until [`FlashloanRouter`] (P3.8b) is consumed by
//!   `src/main.rs`. Until then the default is strictly Kamino.
//! * Discriminators for Solend are the Solend Program v2 canonical
//!   values documented at https://github.com/solendprotocol/solana-program-library.
//!   If those change we must update both the constants *and* the tests.

use thiserror::Error;

// ════════════════════════════════════════════════════════════
// Errors
// ════════════════════════════════════════════════════════════

#[derive(Error, Debug, PartialEq, Eq)]
pub enum FlashloanError {
    #[error("zero amount")]
    ZeroAmount,
    #[error("unsupported provider: {0}")]
    UnsupportedProvider(String),
    #[error("invalid fee_bps: {0} (must be <= 10_000)")]
    InvalidFeeBps(u16),
    #[error("no providers registered")]
    NoProviders,
}

// ════════════════════════════════════════════════════════════
// Trait
// ════════════════════════════════════════════════════════════

/// Every flashloan backend (Kamino, Solend, …) implements this trait.
///
/// The trait is intentionally narrow: it exposes **just enough** to let
/// the main pipeline build, sign and submit an atomic borrow/swap/repay
/// bundle. Account resolution (PDAs, vaults, ATAs) remains provider-
/// specific and lives outside this trait.
pub trait FlashloanProvider: Send + Sync + std::fmt::Debug {
    /// Stable short identifier used by metrics & logs (`"kamino"`, `"solend"`).
    fn name(&self) -> &'static str;

    /// Program ID in base-58. Used as the `program_id` of the built
    /// [`Instruction`] on the real path.
    fn program_id(&self) -> &'static str;

    /// Fee expressed in basis points (1 bps = 0.01 %), fractional allowed.
    /// Kamino = 0.1 bp (`flashLoanFeeSf = 1e-5` read on-chain, slot
    /// 465 234 483/484), Solend ≈ 30 on mainnet. Callers add this to
    /// their PnL pre-checks — see `pipeline::candidates_to_solver_inputs`.
    fn fee_bps(&self) -> f64;

    /// Build the opaque instruction data (discriminator + args) for the
    /// borrow leg. The real-mode adaptor wraps this in an `Instruction`.
    fn borrow_ix_data(&self, amount_lamports: u64) -> Result<Vec<u8>, FlashloanError>;

    /// Build the opaque instruction data for the repay leg.
    ///
    /// `borrow_ix_index` is the position (in the outer TX) of the paired
    /// borrow instruction — Kamino / Solend verify this on-chain to
    /// ensure atomicity.
    fn repay_ix_data(
        &self,
        amount_lamports: u64,
        borrow_ix_index: u8,
    ) -> Result<Vec<u8>, FlashloanError>;

    /// Convenience: compute the fee due on a given principal.
    /// Exact `u128` ceiling `ceil(principal * fee_bps / 10_000)` — matches
    /// `tx_builder::compute_flash_fee_lamports` and `arb_solver::sizing::repay_ceil_u128`.
    fn compute_fee_lamports(&self, principal_lamports: u64) -> u64 {
        crate::tx_builder::compute_flash_fee_lamports(principal_lamports, self.fee_bps())
    }
}

// ════════════════════════════════════════════════════════════
// Kamino implementation — delegates to `kamino_flash` module
// ════════════════════════════════════════════════════════════

/// Kamino KLend v2 (0.1 bp flashloan, `flashLoanFeeSf = 1e-5` on-chain).
/// Program: `KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD`.
#[derive(Debug, Clone, Copy, Default)]
pub struct KaminoProvider;

impl FlashloanProvider for KaminoProvider {
    fn name(&self) -> &'static str {
        "kamino"
    }

    fn program_id(&self) -> &'static str {
        // Source of truth: crate::tx_builder::KAMINO_PROGRAM
        "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD"
    }

    fn fee_bps(&self) -> f64 {
        0.1
    }

    fn borrow_ix_data(&self, amount_lamports: u64) -> Result<Vec<u8>, FlashloanError> {
        if amount_lamports == 0 {
            return Err(FlashloanError::ZeroAmount);
        }
        // Discriminator for `flash_borrow_reserve_liquidity` (verified
        // against sha256("global:flash_borrow_reserve_liquidity")[..8]).
        let mut data = Vec::with_capacity(16);
        data.extend_from_slice(&[0x87, 0xe7, 0x34, 0xa7, 0x07, 0x34, 0xd4, 0xc1]);
        data.extend_from_slice(&amount_lamports.to_le_bytes());
        Ok(data)
    }

    fn repay_ix_data(
        &self,
        amount_lamports: u64,
        borrow_ix_index: u8,
    ) -> Result<Vec<u8>, FlashloanError> {
        if amount_lamports == 0 {
            return Err(FlashloanError::ZeroAmount);
        }
        let mut data = Vec::with_capacity(17);
        data.extend_from_slice(&[0xb9, 0x75, 0x00, 0xcb, 0x60, 0xf5, 0xb4, 0xba]);
        data.extend_from_slice(&amount_lamports.to_le_bytes());
        data.push(borrow_ix_index);
        Ok(data)
    }
}

// ════════════════════════════════════════════════════════════
// Solend implementation — Solana Program Library flashloan v2
// ════════════════════════════════════════════════════════════

/// Solend Production (Solana Program Library). Program:
/// `So1endDq2YkqhipRh3WViPa8hdiSpxWy6z3Z6tMCpAo`.
///
/// Solend instruction layout differs from Kamino: instructions are a
/// single-byte tag (not an 8-byte Anchor discriminator).
#[derive(Debug, Clone, Copy, Default)]
pub struct SolendProvider;

/// Solend `flash_borrow_reserve_liquidity` instruction tag.
/// Reference: `solend-program-library/token-lending/program/src/instruction.rs`
pub const SOLEND_FLASH_BORROW_TAG: u8 = 19;
/// Solend `flash_repay_reserve_liquidity` instruction tag.
pub const SOLEND_FLASH_REPAY_TAG: u8 = 20;

impl SolendProvider {
    /// Public mainnet fee for Solend flashloans (as of 2026-04). This is
    /// a protocol-level fee per reserve; the on-chain account is the
    /// ultimate source of truth. 30 bps is the current upper bound.
    pub const FEE_BPS: u16 = 30;
}

impl FlashloanProvider for SolendProvider {
    fn name(&self) -> &'static str {
        "solend"
    }

    fn program_id(&self) -> &'static str {
        "So1endDq2YkqhipRh3WViPa8hdiSpxWy6z3Z6tMCpAo"
    }

    fn fee_bps(&self) -> f64 {
        Self::FEE_BPS as f64
    }

    fn borrow_ix_data(&self, amount_lamports: u64) -> Result<Vec<u8>, FlashloanError> {
        if amount_lamports == 0 {
            return Err(FlashloanError::ZeroAmount);
        }
        let mut data = Vec::with_capacity(1 + 8);
        data.push(SOLEND_FLASH_BORROW_TAG);
        data.extend_from_slice(&amount_lamports.to_le_bytes());
        Ok(data)
    }

    fn repay_ix_data(
        &self,
        amount_lamports: u64,
        borrow_ix_index: u8,
    ) -> Result<Vec<u8>, FlashloanError> {
        if amount_lamports == 0 {
            return Err(FlashloanError::ZeroAmount);
        }
        let mut data = Vec::with_capacity(1 + 8 + 1);
        data.push(SOLEND_FLASH_REPAY_TAG);
        data.extend_from_slice(&amount_lamports.to_le_bytes());
        data.push(borrow_ix_index);
        Ok(data)
    }
}

// ════════════════════════════════════════════════════════════
// P3.8b — FlashloanRouter: smart provider selection
// ════════════════════════════════════════════════════════════

/// Per-provider runtime metrics the router consults when picking a
/// backend. All fields are ingested from external sources:
///
/// * `reserve_available_lamports` from a gRPC Reserve account subscription
/// * `recent_success_rate` from our own `arb-metrics` exporter
/// * `recent_latency_us` from submit histograms
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProviderStats {
    /// Liquidity currently available on the reserve for `amount_lamports`
    /// sized loans. The router rejects providers whose reserve is below
    /// the requested principal.
    pub reserve_available_lamports: u64,
    /// Rolling success rate in the [0.0, 1.0] range.
    pub recent_success_rate: f64,
    /// Average submit latency in microseconds (lower is better).
    pub recent_latency_us: u64,
    /// If `true`, the router will never choose this provider regardless
    /// of stats. Used by ops for maintenance / emergency halts.
    pub disabled: bool,
}

impl Default for ProviderStats {
    fn default() -> Self {
        // [JX/M5 PROD 2026-04-27] FL4 fix: failover-safe defaults.
        // Previous default `reserve_available_lamports = u64::MAX` made
        // the router accept ANY borrow size before live stats arrived,
        // causing on-chain reverts when the actual reserve was empty.
        // Default 0 forces explicit `update_stats(...)` from the caller
        // before the provider can be picked, preventing first-run reverts.
        // `recent_success_rate = 1.0` stays optimistic so a freshly
        // updated provider isn't unfairly penalized.
        Self {
            reserve_available_lamports: 0,
            recent_success_rate: 1.0,
            recent_latency_us: 0,
            disabled: false,
        }
    }
}

/// Composite score: higher is better. Combines fee, success rate and
/// latency. Callers can tune the weights; defaults are tuned for HFT
/// where fee dominates and latency is a tiebreaker.
#[derive(Debug, Clone, Copy)]
pub struct ScoreWeights {
    /// Weight on `-fee_bps` (default 1.0). Higher = prefer cheap providers.
    pub fee: f64,
    /// Weight on `success_rate` (default 50.0 — strongly prefer providers
    /// that reliably land).
    pub success: f64,
    /// Weight on `-latency_us` (default 0.001 — weak tiebreaker).
    pub latency: f64,
}

impl Default for ScoreWeights {
    fn default() -> Self {
        Self {
            fee: 1.0,
            success: 50.0,
            latency: 0.001,
        }
    }
}

/// A registered provider paired with its live stats. Held by
/// [`FlashloanRouter`].
struct Entry {
    provider: Box<dyn FlashloanProvider>,
    stats: ProviderStats,
}

/// Smart selector that picks the best provider for a given loan size.
///
/// ```text
/// let mut router = FlashloanRouter::new();
/// router.register(Box::new(KaminoProvider));
/// router.register(Box::new(SolendProvider));
///
/// // Update stats from gRPC/metrics
/// router.update_stats("kamino", stats_k);
/// router.update_stats("solend", stats_s);
///
/// // Pick for a 1 SOL loan
/// let p = router.pick(1_000_000_000).expect("no providers");
/// assert_eq!(p.name(), "kamino"); // cheaper by 21 bps
/// ```
pub struct FlashloanRouter {
    entries: Vec<Entry>,
    weights: ScoreWeights,
}

impl FlashloanRouter {
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
            weights: ScoreWeights::default(),
        }
    }

    /// Use custom weights instead of the defaults.
    pub fn with_weights(mut self, w: ScoreWeights) -> Self {
        self.weights = w;
        self
    }

    /// Register a new provider. If a provider with the same `name()` is
    /// already registered it is replaced (idempotent).
    pub fn register(&mut self, provider: Box<dyn FlashloanProvider>) {
        let name = provider.name();
        if let Some(slot) = self
            .entries
            .iter_mut()
            .find(|e| e.provider.name() == name)
        {
            slot.provider = provider;
            return;
        }
        self.entries.push(Entry {
            provider,
            stats: ProviderStats::default(),
        });
    }

    /// Number of registered providers.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// `true` iff no provider has been registered yet.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Update live stats for a provider (by `name`). No-op on unknown name.
    pub fn update_stats(&mut self, name: &str, stats: ProviderStats) {
        if let Some(e) = self
            .entries
            .iter_mut()
            .find(|e| e.provider.name() == name)
        {
            e.stats = stats;
        }
    }

    /// Current stats for `name`, if registered.
    pub fn stats(&self, name: &str) -> Option<&ProviderStats> {
        self.entries
            .iter()
            .find(|e| e.provider.name() == name)
            .map(|e| &e.stats)
    }

    /// Core selection: return the highest-scoring provider that can serve
    /// `amount_lamports`. Returns `None` if no candidate satisfies the
    /// constraints (insufficient liquidity / all disabled / empty router).
    pub fn pick(&self, amount_lamports: u64) -> Option<&dyn FlashloanProvider> {
        self.entries
            .iter()
            .filter(|e| !e.stats.disabled)
            .filter(|e| e.stats.reserve_available_lamports >= amount_lamports)
            .max_by(|a, b| {
                // `a.provider` is `Box<dyn FlashloanProvider>`; deref to
                // `&dyn FlashloanProvider` to match `score()`'s signature.
                let sa = self.score(a.provider.as_ref(), &a.stats);
                let sb = self.score(b.provider.as_ref(), &b.stats);
                sa.partial_cmp(&sb).unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|e| e.provider.as_ref())
    }

    /// Same as [`pick`](Self::pick) but returns the rejection reason when
    /// no provider qualifies. Useful for metrics + debugging.
    pub fn pick_with_reason(
        &self,
        amount_lamports: u64,
    ) -> Result<&dyn FlashloanProvider, FlashloanError> {
        if self.entries.is_empty() {
            return Err(FlashloanError::NoProviders);
        }
        self.pick(amount_lamports)
            .ok_or(FlashloanError::NoProviders)
    }

    /// Linear combination of the three signals. Kept private so the
    /// exact formula can evolve without breaking callers.
    fn score(&self, provider: &dyn FlashloanProvider, s: &ProviderStats) -> f64 {
        let w = self.weights;
        w.fee * (-(provider.fee_bps() as f64))
            + w.success * s.recent_success_rate
            + w.latency * (-(s.recent_latency_us as f64))
    }
}

impl Default for FlashloanRouter {
    fn default() -> Self {
        Self::new()
    }
}

// ════════════════════════════════════════════════════════════
// Tests — run on all platforms (no solana feature needed)
// ════════════════════════════════════════════════════════════

#[cfg(test)]
mod tests {
    use super::*;

    // ─── Kamino provider ─────────────────────────────────────────────

    #[test]
    fn test_kamino_name_and_fee() {
        let p = KaminoProvider;
        assert_eq!(p.name(), "kamino");
        assert_eq!(p.fee_bps(), 0.1);
        assert_eq!(p.program_id(), "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD");
    }

    #[test]
    fn test_kamino_borrow_ix_data_shape() {
        let p = KaminoProvider;
        let data = p.borrow_ix_data(1_000_000_000).unwrap();
        // 8 B discriminator + 8 B amount = 16 B
        assert_eq!(data.len(), 16);
        // Amount is LE-encoded in the tail.
        let amt = u64::from_le_bytes(data[8..16].try_into().unwrap());
        assert_eq!(amt, 1_000_000_000);
    }

    #[test]
    fn test_kamino_repay_ix_data_includes_borrow_index() {
        let p = KaminoProvider;
        let data = p.repay_ix_data(1_000_000_000, 2).unwrap();
        // 8 + 8 + 1 = 17
        assert_eq!(data.len(), 17);
        assert_eq!(data[16], 2);
    }

    #[test]
    fn test_kamino_zero_amount_rejected() {
        let p = KaminoProvider;
        assert_eq!(p.borrow_ix_data(0), Err(FlashloanError::ZeroAmount));
        assert_eq!(p.repay_ix_data(0, 2), Err(FlashloanError::ZeroAmount));
    }

    #[test]
    fn test_kamino_discriminator_matches_kamino_flash_module() {
        // Must be byte-identical with crate::kamino_flash::FLASH_BORROW_DISCRIMINATOR.
        let data = KaminoProvider.borrow_ix_data(1).unwrap();
        assert_eq!(
            &data[0..8],
            &crate::kamino_flash::FLASH_BORROW_DISCRIMINATOR
        );
    }

    #[test]
    fn test_kamino_compute_fee_0_1bp() {
        let p = KaminoProvider;
        // 1 SOL * 0.001 % = 10_000 lamports (flashLoanFeeSf = 1e-5 on-chain)
        assert_eq!(p.compute_fee_lamports(1_000_000_000), 10_000);
    }

    // ─── Solend provider ─────────────────────────────────────────────

    #[test]
    fn test_solend_name_and_program_id() {
        let p = SolendProvider;
        assert_eq!(p.name(), "solend");
        assert_eq!(p.program_id(), "So1endDq2YkqhipRh3WViPa8hdiSpxWy6z3Z6tMCpAo");
    }

    #[test]
    fn test_solend_fee_constant_matches_trait() {
        assert_eq!(SolendProvider::FEE_BPS, 30);
        assert_eq!(SolendProvider.fee_bps(), 30.0);
    }

    #[test]
    fn test_solend_borrow_ix_data_has_correct_tag_and_amount() {
        let p = SolendProvider;
        let data = p.borrow_ix_data(500_000_000).unwrap();
        // 1 B tag + 8 B amount = 9 B
        assert_eq!(data.len(), 9);
        assert_eq!(data[0], SOLEND_FLASH_BORROW_TAG);
        assert_eq!(data[0], 19);
        let amt = u64::from_le_bytes(data[1..9].try_into().unwrap());
        assert_eq!(amt, 500_000_000);
    }

    #[test]
    fn test_solend_repay_ix_data_embeds_borrow_index() {
        let p = SolendProvider;
        let data = p.repay_ix_data(500_000_000, 2).unwrap();
        // 1 + 8 + 1 = 10
        assert_eq!(data.len(), 10);
        assert_eq!(data[0], SOLEND_FLASH_REPAY_TAG);
        assert_eq!(data[9], 2);
    }

    #[test]
    fn test_solend_zero_amount_rejected() {
        let p = SolendProvider;
        assert_eq!(p.borrow_ix_data(0), Err(FlashloanError::ZeroAmount));
        assert_eq!(p.repay_ix_data(0, 2), Err(FlashloanError::ZeroAmount));
    }

    #[test]
    fn test_solend_compute_fee_30bps() {
        let p = SolendProvider;
        // 1 SOL * 0.30 % = 3_000_000 lamports
        assert_eq!(p.compute_fee_lamports(1_000_000_000), 3_000_000);
    }

    // ─── Cross-provider invariants ───────────────────────────────────

    #[test]
    fn test_providers_have_distinct_program_ids() {
        assert_ne!(KaminoProvider.program_id(), SolendProvider.program_id());
    }

    #[test]
    fn test_kamino_cheaper_than_solend() {
        assert!(KaminoProvider.fee_bps() < SolendProvider.fee_bps());
    }

    #[test]
    fn test_compute_fee_saturates_on_overflow() {
        // u64::MAX * 30 / 10_000 would overflow u64 but not u128; result
        // must still fit in u64 after saturating_div (just check no panic).
        let _ = SolendProvider.compute_fee_lamports(u64::MAX);
        // no assert — we only care that it doesn't panic.
    }

    // ─── P3.8b FlashloanRouter ───────────────────────────────────────

    #[test]
    fn test_router_empty_pick_is_none() {
        let router = FlashloanRouter::new();
        assert!(router.is_empty());
        assert!(router.pick(1_000_000_000).is_none());
        // `Result<&dyn Trait, E>` isn't `PartialEq` (trait objects don't
        // implement `Eq`), so pattern-match on the error variant instead.
        assert!(matches!(
            router.pick_with_reason(1_000_000_000),
            Err(FlashloanError::NoProviders)
        ));
    }

    #[test]
    fn test_router_register_is_idempotent() {
        let mut router = FlashloanRouter::new();
        router.register(Box::new(KaminoProvider));
        router.register(Box::new(KaminoProvider));
        assert_eq!(router.len(), 1);
    }

    #[test]
    fn test_router_picks_cheaper_provider_when_stats_equal() {
        // [JX/M5 PROD 2026-04-27] FL4 update: default reserve is now 0
        // (failover-safe), so we must explicitly update both providers
        // with sufficient reserve before they can be picked. With equal
        // reserves, Kamino still wins because 0.1 bp < 30 bps.
        let mut router = FlashloanRouter::new();
        router.register(Box::new(KaminoProvider));
        router.register(Box::new(SolendProvider));
        let plenty = ProviderStats {
            reserve_available_lamports: 100_000_000_000, // 100 SOL
            ..ProviderStats::default()
        };
        router.update_stats("kamino", plenty.clone());
        router.update_stats("solend", plenty);
        let p = router.pick(1_000_000_000).unwrap();
        assert_eq!(p.name(), "kamino");
    }

    #[test]
    fn test_router_falls_back_when_kamino_reserve_dry() {
        // Kamino has only 0.5 SOL liquidity, Solend has plenty. Router
        // must choose Solend even though the fee is higher.
        // [JX/M5 PROD 2026-04-27] FL4 update: must explicitly seed Solend
        // reserve since default is now 0 (failover-safe).
        let mut router = FlashloanRouter::new();
        router.register(Box::new(KaminoProvider));
        router.register(Box::new(SolendProvider));
        router.update_stats(
            "kamino",
            ProviderStats {
                reserve_available_lamports: 500_000_000, // 0.5 SOL — too small
                ..ProviderStats::default()
            },
        );
        router.update_stats(
            "solend",
            ProviderStats {
                reserve_available_lamports: 100_000_000_000, // 100 SOL — plenty
                ..ProviderStats::default()
            },
        );
        let p = router.pick(1_000_000_000).unwrap();
        assert_eq!(p.name(), "solend");
    }

    #[test]
    fn test_router_skips_disabled_provider() {
        // [JX/M5 PROD 2026-04-27] FL4 update: must seed Solend reserve
        // since default is now 0 (failover-safe). Kamino is disabled.
        let mut router = FlashloanRouter::new();
        router.register(Box::new(KaminoProvider));
        router.register(Box::new(SolendProvider));
        router.update_stats(
            "kamino",
            ProviderStats {
                disabled: true,
                reserve_available_lamports: 100_000_000_000,
                ..ProviderStats::default()
            },
        );
        router.update_stats(
            "solend",
            ProviderStats {
                reserve_available_lamports: 100_000_000_000,
                ..ProviderStats::default()
            },
        );
        let p = router.pick(1_000_000_000).unwrap();
        assert_eq!(p.name(), "solend");
    }

    #[test]
    fn test_router_none_when_all_disabled() {
        let mut router = FlashloanRouter::new();
        router.register(Box::new(KaminoProvider));
        router.register(Box::new(SolendProvider));
        let disabled = ProviderStats {
            disabled: true,
            ..ProviderStats::default()
        };
        router.update_stats("kamino", disabled);
        router.update_stats("solend", disabled);
        assert!(router.pick(1_000_000_000).is_none());
    }

    #[test]
    fn test_router_weights_can_flip_choice() {
        // If we weight latency heavily, Solend's lower latency wins over
        // Kamino's cheaper fee.
        // [JX/M5 PROD 2026-04-27] FL4 update: must seed reserves since
        // default is now 0 (failover-safe).
        let weights = ScoreWeights {
            fee: 1.0,
            success: 0.0,
            latency: 10.0, // dominate
        };
        let mut router = FlashloanRouter::new().with_weights(weights);
        router.register(Box::new(KaminoProvider));
        router.register(Box::new(SolendProvider));
        router.update_stats(
            "kamino",
            ProviderStats {
                reserve_available_lamports: 100_000_000_000,
                recent_latency_us: 5_000,
                ..ProviderStats::default()
            },
        );
        router.update_stats(
            "solend",
            ProviderStats {
                reserve_available_lamports: 100_000_000_000,
                recent_latency_us: 10, // way faster
                ..ProviderStats::default()
            },
        );
        // Scores:
        //  kamino: -9 + 0 + 10 * -5_000    = -50_009
        //  solend: -30 + 0 + 10 * -10      = -130
        // Solend wins.
        let p = router.pick(1_000_000_000).unwrap();
        assert_eq!(p.name(), "solend");
    }

    #[test]
    fn test_router_stats_lookup_by_name() {
        let mut router = FlashloanRouter::new();
        router.register(Box::new(KaminoProvider));
        let custom = ProviderStats {
            reserve_available_lamports: 42,
            ..ProviderStats::default()
        };
        router.update_stats("kamino", custom);
        assert_eq!(
            router.stats("kamino").unwrap().reserve_available_lamports,
            42
        );
        assert!(router.stats("unknown").is_none());
    }
}
