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
    /// AUDIT #8: monotonic deadline. The previous wall-clock field
    /// (`cooldown_until_ms: i64` vs `SystemTime::now()`) had two failure
    /// modes: clock-before-epoch made `now_ms() == 0` so a triggered
    /// cooldown never expired ("cooldown infini"), and any NTP backward
    /// step silently extended it. `Instant` is immune to wall-clock
    /// adjustments by construction.
    cooldown_until: Option<std::time::Instant>,
    cooldown_duration_ms: u64,
    /// AUDIT #19: paper-trading counters kept strictly separate from the
    /// real accounting. Recording dry-run cycles through `record_cycle`
    /// used to compound a fictional balance (fake capital could then pass
    /// `min_balance` checks after switching to live), pollute win-rate,
    /// and — worst — simulated losses could arm a *real* cooldown.
    sim_pnl_sol: f64,
    sim_cycles: u64,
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
            cooldown_until: None,
            cooldown_duration_ms: cooldown_ms,
            sim_pnl_sol: 0.0,
            sim_cycles: 0,
        }
    }

    /// Check if we can trade right now.
    pub fn can_trade(&self) -> (bool, &'static str) {
        if self
            .cooldown_until
            .is_some_and(|until| std::time::Instant::now() < until)
        {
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
                self.cooldown_until = Some(
                    std::time::Instant::now()
                        + std::time::Duration::from_millis(self.cooldown_duration_ms),
                );
                self.consecutive_failures = 0;
            }
        }
    }

    /// Record a *simulated* (dry-run) cycle. Touches only the paper
    /// counters — balance, failures, cooldown and win-rate are untouched
    /// so a soak's fictional results can never leak into live gating.
    pub fn record_simulated(&mut self, pnl_sol: f64) {
        self.sim_cycles += 1;
        self.sim_pnl_sol += pnl_sol;
    }

    pub fn sim_pnl(&self) -> f64 {
        self.sim_pnl_sol
    }

    pub fn sim_cycles(&self) -> u64 {
        self.sim_cycles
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
    fn test_cooldown_expires_after_real_duration() {
        // AUDIT #8 regression: the cooldown is a wall-clock-independent
        // duration — it must expire after `cooldown_duration_ms` of real
        // time, never earlier (premature re-arm = risk hole) and never
        // "forever" (the SystemTime==0 infinite-cooldown bug).
        let mut rm = RiskManager::new(10.0, 0.5, 1, 30);
        rm.record_cycle(-0.01, 9.99); // 1 failure ≥ max_failures=1 → cooldown
        let (ok, reason) = rm.can_trade();
        assert!(!ok && reason == "COOLDOWN_ACTIVE");
        std::thread::sleep(std::time::Duration::from_millis(50));
        let (ok, _) = rm.can_trade();
        assert!(ok, "Cooldown must expire after 30ms real time");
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
    fn test_simulated_cycles_do_not_pollute_real_state() {
        // #19: simulated PnL must never touch balance, failures, cooldown
        // or win-rate — a dry-run soak must be invisible to live gating.
        let mut rm = RiskManager::new(10.0, 0.5, 2, 10_000);
        rm.record_simulated(0.5);  // big simulated win
        rm.record_simulated(0.5);  // would have inflated the balance before
        assert_eq!(rm.balance(), 10.0, "simulated wins must not compound balance");
        assert_eq!(rm.cycles_executed(), 0, "simulated cycles are not executions");
        assert_eq!(rm.win_rate_pct(), 0.0);
        // Simulated losses must NOT arm the cooldown either.
        rm.record_simulated(-1.0);
        rm.record_simulated(-1.0);
        rm.record_simulated(-1.0);
        let (ok, reason) = rm.can_trade();
        assert!(ok, "simulated losses must not trigger a real cooldown: {}", reason);
        assert_eq!(rm.sim_cycles(), 5);
        assert!((rm.sim_pnl() + 2.0).abs() < 1e-9); // 0.5+0.5-3×1.0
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
