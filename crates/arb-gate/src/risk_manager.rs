//! RiskManager — Post-trade risk tracking: PnL, balance, cooldown, win rate.
//!
//! Source: V3/risk_manager.rs + quantum_risk patterns

/// Post-trade risk state.
pub struct RiskManager {
    hub_balance_sol: f64,
    min_balance_sol: f64,
    total_pnl_sol: f64,
    cycles_executed: u64,
    cycles_won: u64,
    consecutive_failures: u32,
    max_consecutive_failures: u32,
    cooldown_until_ms: i64,
    cooldown_duration_ms: u64,
}

impl RiskManager {
    pub fn new(
        initial_balance: f64,
        min_balance: f64,
        max_failures: u32,
        cooldown_ms: u64,
    ) -> Self {
        Self {
            hub_balance_sol: initial_balance,
            min_balance_sol: min_balance,
            total_pnl_sol: 0.0,
            cycles_executed: 0,
            cycles_won: 0,
            consecutive_failures: 0,
            max_consecutive_failures: max_failures,
            cooldown_until_ms: 0,
            cooldown_duration_ms: cooldown_ms,
        }
    }

    /// Check if we can trade right now.
    pub fn can_trade(&self) -> (bool, &'static str) {
        let now = now_ms();
        if now < self.cooldown_until_ms {
            return (false, "COOLDOWN_ACTIVE");
        }
        if self.hub_balance_sol < self.min_balance_sol {
            return (false, "INSUFFICIENT_BALANCE");
        }
        (true, "OK")
    }

    /// Record a cycle execution result.
    pub fn record_cycle(&mut self, pnl_sol: f64, new_balance: f64) {
        self.cycles_executed += 1;
        self.total_pnl_sol += pnl_sol;
        self.hub_balance_sol = new_balance;

        if pnl_sol >= 0.0 { // F4 FIX: breakeven (0.0) is NOT a failure
            self.cycles_won += 1;
            self.consecutive_failures = 0;
        } else {
            self.consecutive_failures += 1;
            if self.consecutive_failures >= self.max_consecutive_failures {
                self.cooldown_until_ms = now_ms() + self.cooldown_duration_ms as i64;
                self.consecutive_failures = 0;
            }
        }
    }

    pub fn win_rate_pct(&self) -> f64 {
        if self.cycles_executed == 0 {
            return 0.0;
        }
        (self.cycles_won as f64 / self.cycles_executed as f64) * 100.0
    }

    pub fn total_pnl(&self) -> f64 {
        self.total_pnl_sol
    }

    pub fn balance(&self) -> f64 {
        self.hub_balance_sol
    }

    pub fn cycles_executed(&self) -> u64 {
        self.cycles_executed
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default() // F7 FIX: no panic if clock is wrong
        .as_millis() as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_initial_can_trade() {
        let rm = RiskManager::new(10.0, 0.5, 5, 10_000);
        let (ok, reason) = rm.can_trade();
        assert!(ok, "Should be able to trade initially: {}", reason);
    }

    #[test]
    fn test_insufficient_balance_blocks() {
        let rm = RiskManager::new(0.1, 0.5, 5, 10_000);
        let (ok, reason) = rm.can_trade();
        assert!(!ok);
        assert_eq!(reason, "INSUFFICIENT_BALANCE");
    }

    #[test]
    fn test_cooldown_after_failures() {
        let mut rm = RiskManager::new(10.0, 0.5, 3, 10_000);
        rm.record_cycle(-0.01, 9.99);
        rm.record_cycle(-0.01, 9.98);
        rm.record_cycle(-0.01, 9.97); // 3rd failure → cooldown
        let (ok, reason) = rm.can_trade();
        assert!(!ok);
        assert_eq!(reason, "COOLDOWN_ACTIVE");
    }

    #[test]
    fn test_win_resets_failures() {
        let mut rm = RiskManager::new(10.0, 0.5, 3, 10_000);
        rm.record_cycle(-0.01, 9.99);
        rm.record_cycle(-0.01, 9.98);
        rm.record_cycle(0.05, 10.03); // Win → reset consecutive failures
        rm.record_cycle(-0.01, 10.02);
        let (ok, _) = rm.can_trade();
        assert!(ok, "Should still trade — only 1 failure after reset");
    }

    #[test]
    fn test_win_rate() {
        let mut rm = RiskManager::new(10.0, 0.5, 5, 10_000);
        rm.record_cycle(0.1, 10.1);
        rm.record_cycle(0.1, 10.2);
        rm.record_cycle(0.1, 10.3);
        rm.record_cycle(-0.05, 10.25);
        assert!((rm.win_rate_pct() - 75.0).abs() < 0.01);
    }

    #[test]
    fn test_pnl_tracking() {
        let mut rm = RiskManager::new(10.0, 0.5, 5, 10_000);
        rm.record_cycle(0.1, 10.1);
        rm.record_cycle(-0.03, 10.07);
        assert!((rm.total_pnl() - 0.07).abs() < 0.001);
        assert_eq!(rm.cycles_executed(), 2);
    }
}
