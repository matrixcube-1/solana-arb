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
    /// Optional cumulative realized loss cap in SOL (`0.0` = disabled).
    /// When `> 0.0` and `total_pnl_sol <= -max_daily_loss_sol`, `can_trade()`
    /// trips hard `"MAX_DAILY_LOSS_REACHED"` without auto-resetting on cooldown.
    max_daily_loss_sol: f64,
    max_revert_rate_pct: f64,
    reverted_cycles: u64,
    total_submitted_cycles: u64,
    hard_circuit_breaker: bool,
    circuit_breaker_tripped: bool,
}

/// Serializable view of the live risk state.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct RiskState {
    pub hub_balance_sol: f64,
    pub total_pnl_sol: f64,
    pub cycles_executed: u64,
    pub cycles_won: u64,
    pub consecutive_failures: u32,
    pub cooldown_remaining_ms: u64,
    #[serde(default)]
    pub reverted_cycles: u64,
    #[serde(default)]
    pub total_submitted_cycles: u64,
    #[serde(default)]
    pub circuit_breaker_tripped: bool,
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
            max_daily_loss_sol: 0.0,
            max_revert_rate_pct: 100.0,
            reverted_cycles: 0,
            total_submitted_cycles: 0,
            hard_circuit_breaker: false,
            circuit_breaker_tripped: false,
        }
    }

    pub fn set_hard_circuit_breaker(&mut self, enabled: bool) {
        self.hard_circuit_breaker = enabled;
    }

    /// Configure an optional hard cumulative revert-rate breaker in `%` (`0.0..100.0`).
    /// Ignored below `10` submitted settled transactions so initial noise never false-trips.
    pub fn set_max_revert_rate_pct(&mut self, pct: f64) {
        self.max_revert_rate_pct = if pct.is_finite() && pct > 0.0 {
            pct.clamp(0.0, 100.0)
        } else {
            100.0
        };
    }

    /// Track settled on-chain revert rate; trips hard circuit breaker once `total_submitted_cycles >= 10`
    /// and empirical revert rate strictly exceeds `max_revert_rate_pct`.
    pub fn record_revert_outcome(&mut self, reverted: bool) {
        self.total_submitted_cycles = self.total_submitted_cycles.saturating_add(1);
        if reverted {
            self.reverted_cycles = self.reverted_cycles.saturating_add(1);
        }
        if self.max_revert_rate_pct < 100.0 && self.total_submitted_cycles >= 10 {
            let revert_pct =
                (self.reverted_cycles as f64 / self.total_submitted_cycles as f64) * 100.0;
            if revert_pct > self.max_revert_rate_pct {
                self.circuit_breaker_tripped = true;
            }
        }
    }

    pub fn is_circuit_breaker_tripped(&self) -> bool {
        self.circuit_breaker_tripped
    }

    /// Configure an optional hard cumulative loss cap in SOL (`<= 0.0` disables).
    pub fn set_max_daily_loss(&mut self, max_loss_sol: f64) {
        self.max_daily_loss_sol = if max_loss_sol.is_finite() && max_loss_sol > 0.0 {
            max_loss_sol
        } else {
            0.0
        };
    }

    /// Deduct real SOL fees burned by an exempted multi-rail sibling collision
    /// (`total_pnl_sol` and `hub_balance_sol`) without penalizing `consecutive_failures`
    /// or `reverted_cycles` / `total_submitted_cycles`.
    pub fn record_collateral_fee_loss(&mut self, loss_sol: f64, new_balance: f64) {
        if loss_sol.is_finite() {
            self.total_pnl_sol -= loss_sol.abs();
        }
        if new_balance.is_finite() {
            self.hub_balance_sol = new_balance;
        }
    }

    /// Check if we can trade right now.
    pub fn can_trade(&self) -> (bool, &'static str) {
        if self.circuit_breaker_tripped {
            return (false, "CIRCUIT_BREAKER_TRIPPED");
        }
        if self.max_daily_loss_sol > 0.0 && self.total_pnl_sol <= -self.max_daily_loss_sol {
            return (false, "MAX_DAILY_LOSS_REACHED");
        }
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
                if self.hard_circuit_breaker {
                    self.circuit_breaker_tripped = true;
                } else {
                    self.cooldown_until = Some(
                        std::time::Instant::now()
                            + std::time::Duration::from_millis(self.cooldown_duration_ms),
                    );
                    self.consecutive_failures = 0;
                }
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

    /// Sync the tracked hub balance to a value read on-chain. Used at
    /// boot (and optionally by a periodic resync) so the ledger reflects
    /// the wallet's real funds rather than the configured `budget_sol`.
    pub fn set_hub_balance(&mut self, balance_sol: f64) {
        self.hub_balance_sol = balance_sol;
    }

    pub fn cycles_executed(&self) -> u64 {
        self.cycles_executed
    }

    // ── State persistence ────────────────────────────────────────────
    // Without persistence a restart resets every risk gate: accumulated
    // losses, consecutive-failure counters and an armed cooldown all
    // vanish — the exact state a kill-switch-triggered restart must NOT
    // forget. Sim counters are deliberately excluded (session-local).

    pub fn snapshot(&self) -> RiskState {
        RiskState {
            hub_balance_sol: self.hub_balance_sol,
            total_pnl_sol: self.total_pnl_sol,
            cycles_executed: self.cycles_executed,
            cycles_won: self.cycles_won,
            consecutive_failures: self.consecutive_failures,
            cooldown_remaining_ms: self
                .cooldown_until
                .map(|u| {
                    u.saturating_duration_since(std::time::Instant::now())
                        .as_millis() as u64
                })
                .unwrap_or(0),
            reverted_cycles: self.reverted_cycles,
            total_submitted_cycles: self.total_submitted_cycles,
            circuit_breaker_tripped: self.circuit_breaker_tripped,
        }
    }

    /// Rebuild a manager from persisted state. `min_balance`,
    /// `max_failures` and `cooldown_ms` come from live config so a config
    /// change between runs still applies.
    pub fn restore(
        state: &RiskState,
        min_balance: f64,
        max_failures: u32,
        cooldown_ms: u64,
    ) -> Self {
        Self {
            hub_balance_sol: state.hub_balance_sol,
            min_balance_sol: min_balance,
            total_pnl_sol: state.total_pnl_sol,
            cycles_executed: state.cycles_executed,
            cycles_won: state.cycles_won,
            consecutive_failures: state.consecutive_failures,
            max_consecutive_failures: max_failures,
            cooldown_until: (state.cooldown_remaining_ms > 0).then(|| {
                std::time::Instant::now()
                    + std::time::Duration::from_millis(state.cooldown_remaining_ms)
            }),
            cooldown_duration_ms: cooldown_ms,
            sim_pnl_sol: 0.0,
            sim_cycles: 0,
            max_daily_loss_sol: 0.0,
            max_revert_rate_pct: 100.0,
            reverted_cycles: state.reverted_cycles,
            total_submitted_cycles: state.total_submitted_cycles,
            hard_circuit_breaker: false,
            circuit_breaker_tripped: state.circuit_breaker_tripped,
        }
    }

    /// Persist a [`RiskState`] snapshot atomically (tmp file + rename) without needing `&self`.
    pub fn save_snapshot(state: &RiskState, path: &std::path::Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        let tmp = path.with_extension("json.tmp");
        let body = serde_json::to_vec(state).map_err(std::io::Error::other)?;
        std::fs::write(&tmp, body)?;
        // Windows refuses rename over an existing target — remove first.
        if path.exists() {
            std::fs::remove_file(path)?;
        }
        std::fs::rename(&tmp, path)
    }

    /// Persist the current state atomically (tmp file + rename).
    pub fn save_state(&self, path: &std::path::Path) -> std::io::Result<()> {
        Self::save_snapshot(&self.snapshot(), path)
    }

    /// Load persisted state. `None` on missing/corrupt file — the caller
    /// falls back to a fresh manager (fail-closed, never panic).
    pub fn load_state(
        path: &std::path::Path,
        min_balance: f64,
        max_failures: u32,
        cooldown_ms: u64,
    ) -> Option<Self> {
        let body = std::fs::read(path).ok()?;
        let state: RiskState = serde_json::from_slice(&body).ok()?;
        Some(Self::restore(&state, min_balance, max_failures, cooldown_ms))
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

        // Hard circuit breaker latches permanently past cooldown duration:
        let mut rm_cb = RiskManager::new(10.0, 0.5, 2, 10);
        rm_cb.set_hard_circuit_breaker(true);
        rm_cb.record_cycle(-0.001, 9.999);
        assert!(rm_cb.can_trade().0);
        rm_cb.record_cycle(-0.001, 9.998);
        std::thread::sleep(std::time::Duration::from_millis(25));
        assert_eq!(rm_cb.can_trade(), (false, "CIRCUIT_BREAKER_TRIPPED"));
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
    fn test_set_hub_balance_resyncs_ledger() {
        // AUDIT-FIX E: boot must seed the ledger from the wallet's real
        // balance — starting from `budget_sol` let the min-balance gate
        // pass against funds the payer doesn't hold.
        let mut rm = RiskManager::new(10.0, 0.5, 5, 10_000);
        rm.set_hub_balance(0.03);
        assert!((rm.balance() - 0.03).abs() < 1e-9);
        let (ok, reason) = rm.can_trade();
        assert!(!ok && reason == "INSUFFICIENT_BALANCE");
    }

    #[test]
    fn test_pnl_tracking() {
        let mut rm = RiskManager::new(10.0, 0.5, 5, 10_000);
        rm.record_cycle(0.1, 10.1);
        rm.record_cycle(-0.03, 10.07);
        assert!((rm.total_pnl() - 0.07).abs() < 0.001);
        assert_eq!(rm.cycles_executed(), 2);
    }

    // ── State persistence ────────────────────────────────────────────

    #[test]
    fn test_snapshot_restore_roundtrip() {
        let mut rm = RiskManager::new(10.0, 0.5, 5, 10_000);
        rm.record_cycle(0.1, 10.1);
        rm.record_cycle(-0.02, 10.08);
        rm.record_cycle(-0.02, 10.06);
        let state = rm.snapshot();
        // restore with max_failures=3: the carried-over 2 consecutive
        // failures mean ONE more loss must trip the cooldown.
        let mut rm2 = RiskManager::restore(&state, 0.5, 3, 10_000);
        assert!((rm2.balance() - 10.06).abs() < 1e-9);
        assert!((rm2.total_pnl() - 0.06).abs() < 1e-9);
        assert_eq!(rm2.cycles_executed(), 3);
        assert!((rm2.win_rate_pct() - 100.0 / 3.0).abs() < 0.01);
        rm2.record_cycle(-0.01, 10.05); // 3rd consecutive → cooldown
        let (ok, reason) = rm2.can_trade();
        assert!(!ok && reason == "COOLDOWN_ACTIVE",
            "carried-over failure count must re-arm cooldown: {}", reason);
    }

    #[test]
    fn test_snapshot_preserves_active_cooldown() {
        let mut rm = RiskManager::new(10.0, 0.5, 1, 60_000);
        rm.record_cycle(-0.01, 9.99); // cooldown for 60 s
        let state = rm.snapshot();
        assert!(state.cooldown_remaining_ms > 0);
        let rm2 = RiskManager::restore(&state, 0.5, 1, 60_000);
        let (ok, reason) = rm2.can_trade();
        assert!(!ok && reason == "COOLDOWN_ACTIVE",
            "cooldown must survive a restart: {}", reason);
    }

    #[test]
    fn test_save_load_file_roundtrip() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = std::env::temp_dir()
            .join(format!("arb_risk_test_{}_{}", std::process::id(), nanos));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("risk_state.json");
        let mut rm = RiskManager::new(10.0, 0.5, 5, 10_000);
        rm.record_cycle(0.25, 10.25);
        rm.save_state(&path).unwrap();

        let loaded = RiskManager::load_state(&path, 0.5, 5, 10_000)
            .expect("saved state must load");
        assert!((loaded.balance() - 10.25).abs() < 1e-9);
        assert_eq!(loaded.cycles_executed(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_load_missing_or_corrupt_returns_none() {
        let dir = std::env::temp_dir().join(format!(
            "arb_risk_test_missing_{}",
            std::process::id()
        ));
        let missing = dir.join("nope.json");
        assert!(RiskManager::load_state(&missing, 0.5, 5, 10_000).is_none());

        std::fs::create_dir_all(&dir).unwrap();
        let corrupt = dir.join("corrupt.json");
        std::fs::write(&corrupt, "{not json").unwrap();
        assert!(RiskManager::load_state(&corrupt, 0.5, 5, 10_000).is_none(),
            "corrupt state must fail closed → fresh manager, not panic");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_sim_counters_not_persisted() {
        // Simulated (dry-run) accounting is session-local: persisting it
        // would leak soak results across restarts.
        let mut rm = RiskManager::new(10.0, 0.5, 5, 10_000);
        rm.record_simulated(0.5);
        let state = rm.snapshot();
        let rm2 = RiskManager::restore(&state, 0.5, 5, 10_000);
        assert_eq!(rm2.sim_cycles(), 0);
        assert_eq!(rm2.sim_pnl(), 0.0);
    }

    #[test]
    fn max_revert_rate_pct_trips_breaker_after_ten_settled_cycles() {
        let mut rm = RiskManager::new(1.0, 0.05, 10, 10_000);
        rm.set_max_revert_rate_pct(20.0);
        for _ in 0..8 {
            rm.record_revert_outcome(false);
        }
        for _ in 0..2 {
            rm.record_revert_outcome(true);
        }
        // 2/10 = 20.0% -> not strictly exceeded yet
        assert!(rm.can_trade().0);
        rm.record_revert_outcome(true);
        // 3/11 = 27.27% > 20.0% -> trips permanent circuit breaker
        assert_eq!(rm.can_trade(), (false, "CIRCUIT_BREAKER_TRIPPED"));
    }

    #[test]
    fn collateral_fee_loss_updates_total_pnl_and_trips_loss_cap_without_revert_streak() {
        let mut rm = RiskManager::new(0.25, 0.030, 5, 10_000);
        rm.set_max_daily_loss(0.025);
        rm.set_max_revert_rate_pct(20.0);

        for _ in 0..12 {
            rm.record_collateral_fee_loss(0.001, 0.24);
        }
        assert!(rm.can_trade().0);
        assert_eq!(rm.cycles_executed(), 0);
        assert_eq!(rm.snapshot().total_submitted_cycles, 0);

        rm.record_collateral_fee_loss(0.014, 0.22);
        assert_eq!(rm.can_trade(), (false, "MAX_DAILY_LOSS_REACHED"));
        assert!(!rm.is_circuit_breaker_tripped());
    }
}
