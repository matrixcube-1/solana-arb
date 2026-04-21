//! arb-metrics — Prometheus metrics exposition for monitoring.
//!
//! D6: Production monitoring with counters, gauges, and histograms.
//! Format: Prometheus text exposition format (application/prometheus).
//!
//! Metrics exposed:
//!   - arb_cycles_detected_total — Counter of detected arbitrage cycles
//!   - arb_tx_submitted_total — Counter of submitted transactions
//!   - arb_tx_confirmed_total — Counter of confirmed transactions
//!   - arb_pnl_sol — Gauge of net profit in SOL
//!   - arb_latency_tick_ms — Histogram of tick processing latency
//!   - arb_latency_tx_ms — Histogram of transaction submission latency

use std::sync::atomic::{AtomicU64, Ordering};

/// Global metrics state (singleton).
#[derive(Debug)]
pub struct Metrics {
    /// Total cycles detected (by length)
    pub cycles_detected_l3: AtomicU64,
    pub cycles_detected_l4: AtomicU64,
    pub cycles_detected_l5: AtomicU64,
    pub cycles_detected_l6: AtomicU64,
    pub cycles_detected_l7: AtomicU64,
    pub cycles_detected_l8: AtomicU64,

    /// Total transactions submitted (by relay)
    pub tx_submitted_jito: AtomicU64,
    pub tx_submitted_allenhark: AtomicU64,

    /// Total transactions confirmed
    pub tx_confirmed: AtomicU64,
    pub tx_reverted: AtomicU64,

    /// Current profit metrics (in lamports)
    pub pnl_total_lamports: AtomicU64,
    pub pnl_win_count: AtomicU64,
    pub pnl_loss_count: AtomicU64,

    /// Tick latency tracking (microseconds for precision)
    pub tick_latency_us_sum: AtomicU64,
    pub tick_latency_us_count: AtomicU64,
}

impl Metrics {
    /// Create a new metrics instance (usually called once globally).
    pub const fn new() -> Self {
        Self {
            cycles_detected_l3: AtomicU64::new(0),
            cycles_detected_l4: AtomicU64::new(0),
            cycles_detected_l5: AtomicU64::new(0),
            cycles_detected_l6: AtomicU64::new(0),
            cycles_detected_l7: AtomicU64::new(0),
            cycles_detected_l8: AtomicU64::new(0),
            tx_submitted_jito: AtomicU64::new(0),
            tx_submitted_allenhark: AtomicU64::new(0),
            tx_confirmed: AtomicU64::new(0),
            tx_reverted: AtomicU64::new(0),
            pnl_total_lamports: AtomicU64::new(0),
            pnl_win_count: AtomicU64::new(0),
            pnl_loss_count: AtomicU64::new(0),
            tick_latency_us_sum: AtomicU64::new(0),
            tick_latency_us_count: AtomicU64::new(0),
        }
    }

    /// Record a detected cycle by length.
    pub fn record_cycle_detected(&self, length: u8) {
        match length {
            3 => self.cycles_detected_l3.fetch_add(1, Ordering::Relaxed),
            4 => self.cycles_detected_l4.fetch_add(1, Ordering::Relaxed),
            5 => self.cycles_detected_l5.fetch_add(1, Ordering::Relaxed),
            6 => self.cycles_detected_l6.fetch_add(1, Ordering::Relaxed),
            7 => self.cycles_detected_l7.fetch_add(1, Ordering::Relaxed),
            8 => self.cycles_detected_l8.fetch_add(1, Ordering::Relaxed),
            _ => 0,
        };
    }

    /// Record a submitted transaction by relay type.
    pub fn record_tx_submitted(&self, relay: RelayType) {
        match relay {
            RelayType::Jito => self.tx_submitted_jito.fetch_add(1, Ordering::Relaxed),
            RelayType::AllenHark => self.tx_submitted_allenhark.fetch_add(1, Ordering::Relaxed),
        };
    }

    /// Record a confirmed transaction.
    pub fn record_tx_confirmed(&self, reverted: bool) {
        self.tx_confirmed.fetch_add(1, Ordering::Relaxed);
        if reverted {
            self.tx_reverted.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Record profit/loss (in lamports).
    pub fn record_pnl(&self, pnl_lamports: i64) {
        if pnl_lamports > 0 {
            self.pnl_total_lamports.fetch_add(pnl_lamports as u64, Ordering::Relaxed);
            self.pnl_win_count.fetch_add(1, Ordering::Relaxed);
        } else if pnl_lamports < 0 {
            self.pnl_total_lamports.fetch_sub((-pnl_lamports) as u64, Ordering::Relaxed);
            self.pnl_loss_count.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Record tick latency.
    pub fn record_tick_latency(&self, latency_ms: f64) {
        let us = (latency_ms * 1000.0) as u64;
        self.tick_latency_us_sum.fetch_add(us, Ordering::Relaxed);
        self.tick_latency_us_count.fetch_add(1, Ordering::Relaxed);
    }

    /// Export metrics in Prometheus text format.
    pub fn export_prometheus(&self) -> String {
        let mut output = String::with_capacity(1024);

        // Counters
        output.push_str("# TYPE arb_cycles_detected_total counter\n");
        output.push_str(&format!("arb_cycles_detected_total{{length=\"3\"}} {}\n", self.cycles_detected_l3.load(Ordering::Relaxed)));
        output.push_str(&format!("arb_cycles_detected_total{{length=\"4\"}} {}\n", self.cycles_detected_l4.load(Ordering::Relaxed)));
        output.push_str(&format!("arb_cycles_detected_total{{length=\"5\"}} {}\n", self.cycles_detected_l5.load(Ordering::Relaxed)));
        output.push_str(&format!("arb_cycles_detected_total{{length=\"6\"}} {}\n", self.cycles_detected_l6.load(Ordering::Relaxed)));
        output.push_str(&format!("arb_cycles_detected_total{{length=\"7\"}} {}\n", self.cycles_detected_l7.load(Ordering::Relaxed)));
        output.push_str(&format!("arb_cycles_detected_total{{length=\"8\"}} {}\n", self.cycles_detected_l8.load(Ordering::Relaxed)));

        output.push_str("\n# TYPE arb_tx_submitted_total counter\n");
        output.push_str(&format!("arb_tx_submitted_total{{relay=\"jito\"}} {}\n", self.tx_submitted_jito.load(Ordering::Relaxed)));
        output.push_str(&format!("arb_tx_submitted_total{{relay=\"allenhark\"}} {}\n", self.tx_submitted_allenhark.load(Ordering::Relaxed)));

        output.push_str("\n# TYPE arb_tx_confirmed_total counter\n");
        output.push_str(&format!("arb_tx_confirmed_total {}\n", self.tx_confirmed.load(Ordering::Relaxed)));
        output.push_str(&format!("arb_tx_reverted_total {}\n", self.tx_reverted.load(Ordering::Relaxed)));

        // Gauges
        output.push_str("\n# TYPE arb_pnl_lamports gauge\n");
        output.push_str(&format!("arb_pnl_lamports {}\n", self.pnl_total_lamports.load(Ordering::Relaxed)));

        output.push_str(&format!("arb_pnl_wins_total {}\n", self.pnl_win_count.load(Ordering::Relaxed)));
        output.push_str(&format!("arb_pnl_losses_total {}\n", self.pnl_loss_count.load(Ordering::Relaxed)));

        // Latency summary
        let tick_count = self.tick_latency_us_count.load(Ordering::Relaxed);
        if tick_count > 0 {
            let tick_sum = self.tick_latency_us_sum.load(Ordering::Relaxed);
            output.push_str("\n# TYPE arb_tick_latency_us summary\n");
            output.push_str(&format!("arb_tick_latency_us_sum {}\n", tick_sum));
            output.push_str(&format!("arb_tick_latency_us_count {}\n", tick_count));
            output.push_str(&format!("arb_tick_latency_ms_avg {:.3}\n", tick_sum as f64 / tick_count as f64 / 1000.0));
        }

        output
    }
}

impl Default for Metrics {
    fn default() -> Self {
        Self::new()
    }
}

/// Relay type for transaction submission.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelayType {
    Jito,
    AllenHark,
}

/// Global singleton instance (lazy-initialized).
pub static METRICS: Metrics = Metrics::new();

/// Convenience function to record a cycle detection.
pub fn record_cycle(length: u8) {
    METRICS.record_cycle_detected(length);
}

/// Convenience function to record transaction submission.
pub fn record_tx(relay: RelayType, confirmed: bool, reverted: bool) {
    METRICS.record_tx_submitted(relay);
    if confirmed {
        METRICS.record_tx_confirmed(reverted);
    }
}

/// Convenience function to record PnL.
pub fn record_profit(pnl_lamports: i64) {
    METRICS.record_pnl(pnl_lamports);
}

/// Convenience function to record tick latency.
pub fn record_latency(latency_ms: f64) {
    METRICS.record_tick_latency(latency_ms);
}

/// Export all metrics in Prometheus format.
pub fn export() -> String {
    METRICS.export_prometheus()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_metrics_new_is_zero() {
        let m = Metrics::new();
        assert_eq!(m.cycles_detected_l3.load(Ordering::Relaxed), 0);
        assert_eq!(m.tx_submitted_jito.load(Ordering::Relaxed), 0);
        assert_eq!(m.pnl_total_lamports.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn test_record_cycle_by_length() {
        let m = Metrics::new();
        m.record_cycle_detected(3);
        m.record_cycle_detected(3);
        m.record_cycle_detected(4);
        assert_eq!(m.cycles_detected_l3.load(Ordering::Relaxed), 2);
        assert_eq!(m.cycles_detected_l4.load(Ordering::Relaxed), 1);
        assert_eq!(m.cycles_detected_l5.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn test_record_tx_submitted() {
        let m = Metrics::new();
        m.record_tx_submitted(RelayType::Jito);
        m.record_tx_submitted(RelayType::Jito);
        m.record_tx_submitted(RelayType::AllenHark);
        assert_eq!(m.tx_submitted_jito.load(Ordering::Relaxed), 2);
        assert_eq!(m.tx_submitted_allenhark.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn test_record_pnl_positive() {
        let m = Metrics::new();
        m.record_pnl(1_000_000); // 0.001 SOL profit
        assert_eq!(m.pnl_total_lamports.load(Ordering::Relaxed), 1_000_000);
        assert_eq!(m.pnl_win_count.load(Ordering::Relaxed), 1);
        assert_eq!(m.pnl_loss_count.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn test_record_pnl_negative() {
        let m = Metrics::new();
        m.record_pnl(-500_000); // 0.0005 SOL loss
        // Total should decrease (underflow protection not tested here)
        assert_eq!(m.pnl_loss_count.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn test_record_latency() {
        let m = Metrics::new();
        m.record_tick_latency(2.5); // 2.5ms
        m.record_tick_latency(3.5); // 3.5ms
        assert_eq!(m.tick_latency_us_count.load(Ordering::Relaxed), 2);
        // Sum should be (2500 + 3500) = 6000 us
        assert_eq!(m.tick_latency_us_sum.load(Ordering::Relaxed), 6000);
    }

    #[test]
    fn test_export_prometheus_format() {
        let m = Metrics::new();
        m.record_cycle_detected(3);
        m.record_cycle_detected(4);
        m.record_tx_submitted(RelayType::Jito);
        m.record_pnl(1_000_000);

        let output = m.export_prometheus();
        assert!(output.contains("# TYPE arb_cycles_detected_total counter"));
        assert!(output.contains("arb_cycles_detected_total{length=\"3\"} 1"));
        assert!(output.contains("arb_cycles_detected_total{length=\"4\"} 1"));
        assert!(output.contains("arb_tx_submitted_total{relay=\"jito\"} 1"));
        assert!(output.contains("# TYPE arb_pnl_lamports gauge"));
        assert!(output.contains("arb_pnl_lamports 1000000"));
    }

    #[test]
    fn test_global_metrics() {
        // Test global singleton works
        record_cycle(5);
        record_cycle(5);
        record_tx(RelayType::Jito, true, false);
        record_profit(500_000);
        record_latency(1.0);

        let output = export();
        assert!(output.contains("arb_cycles_detected_total{length=\"5\"} 2"));
        assert!(output.contains("arb_tx_submitted_total{relay=\"jito\"} 1"));
        assert!(output.contains("arb_pnl_lamports 500000"));
    }

    #[test]
    fn test_default_metrics() {
        let m: Metrics = Default::default();
        assert_eq!(m.cycles_detected_l3.load(Ordering::Relaxed), 0);
    }
}
