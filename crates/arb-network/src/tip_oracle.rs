//! Tip Oracle — Dynamic Jito tip fetching + AH3 AllenHark tip selection.
//!
//! I14: REST GET bundles.jito.wtf/api/v1/bundles/tip_floor
//! Returns percentile-based tip amounts for optimal bidding.
//!
//! AH3: helper `select_random_allenhark_tip()` returns a wallet from the
//! 12 official AllenHark tip addresses (constants in `arb_config`).
//! The 12th (`ArkFA97iWgWxLGwwN77AsopyVWtpFYk4VnVFxwKWYsyz`) was added on
//! 2026-04-20 after being observed in a live server response; it uses the
//! `ArkF` prefix rather than the vanity `hark` prefix of the first 11.

use arb_config::ALLENHARK_TIP_WALLETS;
use reqwest::Client;
use std::sync::atomic::{AtomicUsize, Ordering};
use tracing::{info, warn};

/// [AUDIT #13] Round-robin cursor for tip-wallet selection.
///
/// Replaces per-call `thread_rng()` picks: for distributing tips across
/// wallets, an exact rotation is strictly better than RNG — perfectly
/// even spread with zero entropy, thread-safe, and deterministic (soak
/// runs stay reproducible). Tip wallets gain nothing from
/// unpredictability; they are public addresses baked into a public TX.
static TIP_CURSOR: AtomicUsize = AtomicUsize::new(0);

#[inline]
fn pick_by_cursor<'a, T>(items: &'a [T]) -> Option<&'a T> {
    if items.is_empty() {
        return None;
    }
    let idx = TIP_CURSOR.fetch_add(1, Ordering::Relaxed) % items.len();
    Some(&items[idx])
}

/// Select a tip account for fair distribution across the wallet set.
/// Round-robin (exact even spread); the name keeps the historical API.
pub fn select_random_tip_account(tip_accounts: &[String]) -> Option<&String> {
    pick_by_cursor(tip_accounts)
}

/// Select a random tip account and return owned String for convenience.
pub fn select_random_tip_account_owned(tip_accounts: &[String]) -> Option<String> {
    select_random_tip_account(tip_accounts).cloned()
}

/// AH3: Return an owned Vec<String> of the 12 official AllenHark tip wallets.
/// Useful for passing into functions that accept `&[String]`.
pub fn default_allenhark_tip_wallets() -> Vec<String> {
    ALLENHARK_TIP_WALLETS
        .iter()
        .map(|s| s.to_string())
        .collect()
}

/// AH3: Uniformly sample one AllenHark tip wallet.
///
/// The transaction must include a `SystemTransfer(payer, tip_wallet, lamports)`
/// instruction BEFORE it is submitted to the AllenHark Relay — otherwise the
/// server returns `tip_missing`.
pub fn select_random_allenhark_tip(overrides: &[String]) -> String {
    let source: &[String] = if overrides.is_empty() {
        // Static fallback: the 12 official wallets.
        return ALLENHARK_TIP_WALLETS
            .get(TIP_CURSOR.fetch_add(1, Ordering::Relaxed) % ALLENHARK_TIP_WALLETS.len())
            .map(|s| s.to_string())
            .expect("ALLENHARK_TIP_WALLETS is non-empty");
    } else {
        overrides
    };

    pick_by_cursor(source)
        .cloned()
        .unwrap_or_else(|| ALLENHARK_TIP_WALLETS[0].to_string())
}

#[derive(Debug, Clone)]
pub struct TipFloor {
    pub p25_sol: f64,
    pub p50_sol: f64,
    pub p75_sol: f64,
    pub p95_sol: f64,
    pub p99_sol: f64,
}

impl Default for TipFloor {
    fn default() -> Self {
        Self {
            p25_sol: 0.000006,
            p50_sol: 0.00001,
            p75_sol: 0.000036,
            p95_sol: 0.001448,
            p99_sol: 0.010008,
        }
    }
}

/// Fetch current tip floor from Jito API.
pub async fn fetch_tip_floor(client: &Client) -> Result<TipFloor, reqwest::Error> {
    let resp = client
        .get("https://bundles.jito.wtf/api/v1/bundles/tip_floor")
        .send()
        .await?
        .json::<Vec<serde_json::Value>>()
        .await?;

    if let Some(entry) = resp.first() {
        let floor = TipFloor {
            p25_sol: entry.get("landed_tips_25th_percentile")
                .and_then(|v| v.as_f64()).unwrap_or(0.000006),
            p50_sol: entry.get("landed_tips_50th_percentile")
                .and_then(|v| v.as_f64()).unwrap_or(0.00001),
            p75_sol: entry.get("landed_tips_75th_percentile")
                .and_then(|v| v.as_f64()).unwrap_or(0.000036),
            p95_sol: entry.get("landed_tips_95th_percentile")
                .and_then(|v| v.as_f64()).unwrap_or(0.001448),
            p99_sol: entry.get("landed_tips_99th_percentile")
                .and_then(|v| v.as_f64()).unwrap_or(0.010008),
        };
        info!("[TIP] Floor: p50={:.6} p75={:.6} p95={:.6}", floor.p50_sol, floor.p75_sol, floor.p95_sol);
        Ok(floor)
    } else {
        warn!("[TIP] Empty response, using defaults");
        Ok(TipFloor::default())
    }
}

/// Calculate optimal tip based on estimated PnL and tip floor.
/// Strategy: use p75 as base, scale up to p95 for competitive opportunities.
pub fn calculate_dynamic_tip(
    estimated_pnl_sol: f64,
    tip_profit_share_pct: f64,
    floor: &TipFloor,
    min_tip_lamports: u64,
) -> u64 {
    let share_tip = estimated_pnl_sol * tip_profit_share_pct / 100.0;
    let floor_tip = floor.p75_sol; // 75th percentile as baseline

    let tip_sol = share_tip.max(floor_tip);
    let tip_lamports = (tip_sol * 1_000_000_000.0) as u64;
    tip_lamports.max(min_tip_lamports)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_default_tip_floor_reasonable() {
        let f = TipFloor::default();
        assert!(f.p50_sol > 0.0 && f.p50_sol < 0.001);
        assert!(f.p75_sol > f.p50_sol);
        assert!(f.p95_sol > f.p75_sol);
    }

    #[test]
    fn test_dynamic_tip_respects_minimum() {
        let floor = TipFloor::default();
        let tip = calculate_dynamic_tip(0.0001, 50.0, &floor, 1000);
        assert!(tip >= 1000, "Must respect minimum: got {}", tip);
    }

    #[test]
    fn test_dynamic_tip_scales_with_pnl() {
        let floor = TipFloor::default();
        let tip_small = calculate_dynamic_tip(0.001, 50.0, &floor, 1000);
        let tip_large = calculate_dynamic_tip(0.1, 50.0, &floor, 1000);
        assert!(tip_large > tip_small, "Higher PnL should mean higher tip");
    }

    #[test]
    fn test_dynamic_tip_50pct_of_profit() {
        let floor = TipFloor { p75_sol: 0.0, ..Default::default() }; // zero floor
        let tip = calculate_dynamic_tip(0.1, 50.0, &floor, 0);
        // 50% of 0.1 SOL = 0.05 SOL = 50_000_000 lamports
        assert_eq!(tip, 50_000_000);
    }

    // ═══════════════════════════════════════════════════════
    // Random Tip Selection Tests (P1.1)
    // ═══════════════════════════════════════════════════════

    #[test]
    fn test_random_tip_selection_empty_list() {
        let empty: Vec<String> = vec![];
        assert!(select_random_tip_account(&empty).is_none());
        assert!(select_random_tip_account_owned(&empty).is_none());
    }

    #[test]
    fn test_random_tip_selection_single_account() {
        let accounts = vec!["tip1".to_string()];
        let selected = select_random_tip_account(&accounts);
        assert_eq!(selected, Some(&"tip1".to_string()));
    }

    #[test]
    fn test_random_tip_selection_owned_returns_cloned() {
        let accounts = vec!["hark1xyz".to_string(), "hark2abc".to_string()];
        let selected = select_random_tip_account_owned(&accounts);
        assert!(selected.is_some());
        let s = selected.unwrap();
        assert!(accounts.contains(&s));
    }

    #[test]
    fn test_random_tip_distribution_uniform() {
        // Statistical test: with 3 accounts and 3000 selections,
        // each should appear ~1000 times (±10% tolerance)
        let accounts = vec![
            "tip_a".to_string(),
            "tip_b".to_string(),
            "tip_c".to_string(),
        ];
        let mut counts = std::collections::HashMap::new();
        let iterations = 3000;

        for _ in 0..iterations {
            let selected = select_random_tip_account(&accounts).unwrap();
            *counts.entry(selected.clone()).or_insert(0) += 1;
        }

        let expected = iterations / accounts.len();
        let tolerance = (expected as f64 * 0.10) as i32; // ±10%

        for account in &accounts {
            let count = counts.get(account).copied().unwrap_or(0);
            assert!(
                (count - expected as i32).abs() <= tolerance,
                "Account {} has {} occurrences, expected {} ± {}",
                account,
                count,
                expected,
                tolerance
            );
        }
    }

    #[test]
    fn test_random_tip_selection_allenhark_wallets() {
        // Verify selection works with real AllenHark tip wallets from config
        // Note: Using actual 44-char Solana addresses from config_frankfurt.toml
        let allenhark_tips = vec![
            "hark1zxc5Rz3K8Kquz79WPWFEgNCFeJnsMJ16f22uNPr".to_string(),
            "harkm2BTWxZuszoNpZnfe84jRbQTg6KGHaQBmWzDGQQ1".to_string(),
            "hark4CwtTnN2y9FaxjcFBAJdJqQrpouu5pgEixfqdEz1".to_string(),
        ];

        let selected = select_random_tip_account_owned(&allenhark_tips);
        assert!(selected.is_some());
        let s = selected.unwrap();
        assert!(allenhark_tips.contains(&s));
        assert!(s.starts_with("hark"));
        assert_eq!(s.len(), 44); // Valid Solana address length
    }

    // ─── AH3: Native AllenHark tip selection tests ────────────────
    #[test]
    fn test_default_allenhark_tip_wallets_has_12() {
        // 11 "hark*" vanity wallets + 1 "ArkFA97…" wallet added 2026-04-20
        // after observation in a live AH server response. See audit trail
        // in `arb_config::ALLENHARK_TIP_WALLETS`.
        let wallets = default_allenhark_tip_wallets();
        assert_eq!(wallets.len(), 12, "Must expose all 12 official wallets");
        for w in &wallets {
            let lower = w.to_ascii_lowercase();
            assert!(
                lower.starts_with("hark") || lower.starts_with("arkf"),
                "unknown prefix: {w}"
            );
        }
    }

    #[test]
    fn test_select_random_allenhark_tip_empty_overrides_uses_officials() {
        // Can return either a "hark*" or the "ArkFA97…" wallet, so we
        // only assert membership in the official set.
        let tip = select_random_allenhark_tip(&[]);
        let officials = default_allenhark_tip_wallets();
        assert!(officials.contains(&tip), "unexpected tip: {tip}");
    }

    #[test]
    fn test_select_random_allenhark_tip_respects_overrides() {
        let overrides = vec!["harkCUSTOM_1".to_string(), "harkCUSTOM_2".to_string()];
        for _ in 0..50 {
            let tip = select_random_allenhark_tip(&overrides);
            assert!(overrides.contains(&tip), "override list not respected: {}", tip);
        }
    }

    #[test]
    fn test_allenhark_tip_distribution_uniform() {
        // Statistical test: 3600 draws across 12 officials should give each
        // close to 3600/12 = 300 ± 30%. Pick N = 3600 so `expected` is an
        // integer (no rounding bias).
        let mut counts: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
        for _ in 0..3_600 {
            let tip = select_random_allenhark_tip(&[]);
            *counts.entry(tip).or_insert(0) += 1;
        }
        assert_eq!(counts.len(), 12, "all 12 wallets should be drawn at least once");
        let expected = 300;
        let tolerance = (expected as f64 * 0.30) as i32; // generous ±30%
        for (w, c) in &counts {
            assert!(
                ((*c as i32) - expected).abs() <= tolerance,
                "wallet {} count {} out of expected {} ± {}",
                w,
                c,
                expected,
                tolerance
            );
        }
    }
}
