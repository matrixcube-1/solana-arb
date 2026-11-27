//! Tip Oracle — Dynamic Jito tip fetching + tip account selection.
//!
//! I14: REST GET bundles.jito.wtf/api/v1/bundles/tip_floor
//! Returns percentile-based tip amounts for optimal bidding.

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
            p25_sol: entry
                .get("landed_tips_25th_percentile")
                .and_then(|v| v.as_f64())
                .unwrap_or(0.000006),
            p50_sol: entry
                .get("landed_tips_50th_percentile")
                .and_then(|v| v.as_f64())
                .unwrap_or(0.00001),
            p75_sol: entry
                .get("landed_tips_75th_percentile")
                .and_then(|v| v.as_f64())
                .unwrap_or(0.000036),
            p95_sol: entry
                .get("landed_tips_95th_percentile")
                .and_then(|v| v.as_f64())
                .unwrap_or(0.001448),
            p99_sol: entry
                .get("landed_tips_99th_percentile")
                .and_then(|v| v.as_f64())
                .unwrap_or(0.010008),
        };
        info!(
            "[TIP] Floor: p50={:.6} p75={:.6} p95={:.6}",
            floor.p50_sol, floor.p75_sol, floor.p95_sol
        );
        Ok(floor)
    } else {
        warn!("[TIP] Empty response, using defaults");
        Ok(TipFloor::default())
    }
}

/// Calculate optimal tip based on estimated **gross** PnL (`pnl_gross_sol`) and tip floor.
/// Strategy: bid `tip_profit_share_pct`% of gross PnL, floored at Jito p75 and `min_tip_lamports`.
pub fn calculate_dynamic_tip(
    estimated_pnl_sol: f64,
    tip_profit_share_pct: f64,
    floor: &TipFloor,
    min_tip_lamports: u64,
) -> u64 {
    let pnl = if estimated_pnl_sol.is_finite() {
        estimated_pnl_sol.max(0.0)
    } else {
        0.0
    };
    let share_pct = if tip_profit_share_pct.is_finite() {
        tip_profit_share_pct.clamp(0.0, 100.0)
    } else {
        0.0
    };
    let share_tip = pnl * share_pct / 100.0;
    let floor_tip = if floor.p75_sol.is_finite() {
        floor.p75_sol.max(0.0)
    } else {
        0.0
    };

    let tip_sol = share_tip.max(floor_tip);
    let tip_lamports = (tip_sol * 1_000_000_000.0).round() as u64;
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
        let floor = TipFloor {
            p75_sol: 0.0,
            ..Default::default()
        }; // zero floor
        let tip = calculate_dynamic_tip(0.1, 50.0, &floor, 0);
        // 50% of 0.1 SOL = 0.05 SOL = 50_000_000 lamports
        assert_eq!(tip, 50_000_000);
        // 58.03% of 0.1 SOL gross = 58_030_000 lamports (not double-deducted 24.35%)
        assert_eq!(calculate_dynamic_tip(0.1, 58.03, &floor, 0), 58_030_000);
        // Negative / NaN PnL clamps safely to floor / min_tip
        assert_eq!(calculate_dynamic_tip(-0.5, 58.03, &floor, 10_000), 10_000);
        assert_eq!(calculate_dynamic_tip(f64::NAN, 58.03, &floor, 10_000), 10_000);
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
    fn test_random_tip_selection_wallets() {
        // Verify selection works with real tip-wallet-shaped addresses
        // (44-char Solana base58 addresses).
        let tips = vec![
            "tipw1zxc5Rz3K8Kquz79WPWFEgNCFeJnsMJ16f22uNPr".to_string(),
            "tipwm2BTWxZuszoNpZnfe84jRbQTg6KGHaQBmWzDGQQ1".to_string(),
            "tipw4CwtTnN2y9FaxjcFBAJdJqQrpouu5pgEixfqdEz1".to_string(),
        ];

        let selected = select_random_tip_account_owned(&tips);
        assert!(selected.is_some());
        let s = selected.unwrap();
        assert!(tips.contains(&s));
        assert_eq!(s.len(), 44); // Valid Solana address length
    }
}
