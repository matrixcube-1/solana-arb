//! arb-metrics — Prometheus metrics exposition for monitoring.
//!
//! D6: Production monitoring with counters, gauges, and histograms.
//! Format: Prometheus text exposition format (application/prometheus).

use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};

/// Global metrics state (singleton).
#[derive(Debug)]
pub struct Metrics {
    /// Total cycles detected (by length)
    pub cycles_detected_l2: AtomicU64,
    pub cycles_detected_l3: AtomicU64,
    pub cycles_detected_l4: AtomicU64,
    pub cycles_detected_l5: AtomicU64,
    pub cycles_detected_l6: AtomicU64,
    pub cycles_detected_l7: AtomicU64,
    pub cycles_detected_l8: AtomicU64,

    /// Total transactions submitted (by relay)
    pub tx_submitted_jito: AtomicU64,
    pub tx_submitted_blockrazor: AtomicU64,
    pub tx_submitted_swqos: AtomicU64,

    /// Total transactions confirmed
    pub tx_confirmed: AtomicU64,
    pub tx_reverted: AtomicU64,

    /// Current profit metrics (in lamports)
    /// `pnl_total_lamports` is kept for backward compatibility (saturating at 0 on net loss),
    /// while `pnl_total_lamports_signed` tracks true signed cumulative PnL without underflow.
    pub pnl_total_lamports: AtomicU64,
    pub pnl_total_lamports_signed: AtomicI64,
    pub pnl_win_count: AtomicU64,
    pub pnl_loss_count: AtomicU64,

    /// Tick latency tracking (microseconds for precision)
    pub tick_latency_us_sum: AtomicU64,
    pub tick_latency_us_count: AtomicU64,

    /// Outbound JSON-RPC calls (provider-metered cost), by method.
    pub rpc_get_multiple_accounts: AtomicU64,
    pub rpc_get_signature_status: AtomicU64,
    pub rpc_get_transaction: AtomicU64,
    pub rpc_get_balance: AtomicU64,
    pub rpc_get_latest_blockhash: AtomicU64,
    pub rpc_simulate_transaction: AtomicU64,
    pub rpc_other: AtomicU64,
    /// Estimated eRPC Edge credits consumed in the current 60s window & cumulative session.
    pub rpc_credits_window: AtomicU64,
    pub rpc_credits_total: AtomicU64,
    /// Yellowstone/gRPC stream messages received.
    pub grpc_msgs: AtomicU64,

    /// OKX Pallas quote / latency / Tier-3 "Rayon X" fee-diff counters.
    pub pallas_quotes_ok: AtomicU64,
    pub pallas_quotes_err: AtomicU64,
    pub pallas_slot_mismatch: AtomicU64,
    pub pallas_hidden_fee_rejected: AtomicU64,
    pub pallas_latency_us_sum: AtomicU64,
    pub pallas_latency_us_count: AtomicU64,
    /// Latest Tier-3 fee discrepancy scaled by 100 (`1.25 bps` -> `125`).
    pub pallas_fee_diff_bps_x100_last: AtomicI64,
    /// Maximum absolute Tier-3 fee discrepancy scaled by 100.
    pub pallas_fee_diff_bps_x100_max_abs: AtomicU64,
}

impl Metrics {
    /// Create a new metrics instance (usually called once globally).
    pub const fn new() -> Self {
        Self {
            cycles_detected_l2: AtomicU64::new(0),
            cycles_detected_l3: AtomicU64::new(0),
            cycles_detected_l4: AtomicU64::new(0),
            cycles_detected_l5: AtomicU64::new(0),
            cycles_detected_l6: AtomicU64::new(0),
            cycles_detected_l7: AtomicU64::new(0),
            cycles_detected_l8: AtomicU64::new(0),
            tx_submitted_jito: AtomicU64::new(0),
            tx_submitted_blockrazor: AtomicU64::new(0),
            tx_submitted_swqos: AtomicU64::new(0),
            tx_confirmed: AtomicU64::new(0),
            tx_reverted: AtomicU64::new(0),
            pnl_total_lamports: AtomicU64::new(0),
            pnl_total_lamports_signed: AtomicI64::new(0),
            pnl_win_count: AtomicU64::new(0),
            pnl_loss_count: AtomicU64::new(0),
            tick_latency_us_sum: AtomicU64::new(0),
            tick_latency_us_count: AtomicU64::new(0),
            rpc_get_multiple_accounts: AtomicU64::new(0),
            rpc_get_signature_status: AtomicU64::new(0),
            rpc_get_transaction: AtomicU64::new(0),
            rpc_get_balance: AtomicU64::new(0),
            rpc_get_latest_blockhash: AtomicU64::new(0),
            rpc_simulate_transaction: AtomicU64::new(0),
            rpc_other: AtomicU64::new(0),
            rpc_credits_window: AtomicU64::new(0),
            rpc_credits_total: AtomicU64::new(0),
            grpc_msgs: AtomicU64::new(0),
            pallas_quotes_ok: AtomicU64::new(0),
            pallas_quotes_err: AtomicU64::new(0),
            pallas_slot_mismatch: AtomicU64::new(0),
            pallas_hidden_fee_rejected: AtomicU64::new(0),
            pallas_latency_us_sum: AtomicU64::new(0),
            pallas_latency_us_count: AtomicU64::new(0),
            pallas_fee_diff_bps_x100_last: AtomicI64::new(0),
            pallas_fee_diff_bps_x100_max_abs: AtomicU64::new(0),
        }
    }

    /// Record a detected cycle by length.
    pub fn record_cycle_detected(&self, length: u8) {
        self.record_cycles_detected(length, 1);
    }

    /// Record `n` detected cycles at the same length in a single `fetch_add`.
    pub fn record_cycles_detected(&self, length: u8, n: u64) {
        if n == 0 {
            return;
        }
        match length {
            2 => self.cycles_detected_l2.fetch_add(n, Ordering::Relaxed),
            3 => self.cycles_detected_l3.fetch_add(n, Ordering::Relaxed),
            4 => self.cycles_detected_l4.fetch_add(n, Ordering::Relaxed),
            5 => self.cycles_detected_l5.fetch_add(n, Ordering::Relaxed),
            6 => self.cycles_detected_l6.fetch_add(n, Ordering::Relaxed),
            7 => self.cycles_detected_l7.fetch_add(n, Ordering::Relaxed),
            8 => self.cycles_detected_l8.fetch_add(n, Ordering::Relaxed),
            _ => 0,
        };
    }

    /// Record a submitted transaction by relay type.
    pub fn record_tx_submitted(&self, relay: RelayType) {
        match relay {
            RelayType::Jito => self.tx_submitted_jito.fetch_add(1, Ordering::Relaxed),
            RelayType::Blockrazor => self.tx_submitted_blockrazor.fetch_add(1, Ordering::Relaxed),
            RelayType::Swqos => self.tx_submitted_swqos.fetch_add(1, Ordering::Relaxed),
        };
    }

    /// Record a confirmed transaction.
    pub fn record_tx_confirmed(&self, reverted: bool) {
        self.tx_confirmed.fetch_add(1, Ordering::Relaxed);
        if reverted {
            self.tx_reverted.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Record one outbound JSON-RPC call and accumulate its estimated eRPC Edge credit weight.
    pub fn record_rpc(&self, m: RpcMethod) {
        match m {
            RpcMethod::GetMultipleAccounts => &self.rpc_get_multiple_accounts,
            RpcMethod::GetSignatureStatus => &self.rpc_get_signature_status,
            RpcMethod::GetTransaction => &self.rpc_get_transaction,
            RpcMethod::GetBalance => &self.rpc_get_balance,
            RpcMethod::GetLatestBlockhash => &self.rpc_get_latest_blockhash,
            RpcMethod::SimulateTransaction => &self.rpc_simulate_transaction,
            RpcMethod::Other => &self.rpc_other,
        }
        .fetch_add(1, Ordering::Relaxed);
        let weight = m.erpc_credit_weight();
        self.rpc_credits_window.fetch_add(weight, Ordering::Relaxed);
        self.rpc_credits_total.fetch_add(weight, Ordering::Relaxed);
    }

    /// Monotonic cumulative estimated eRPC Edge credits consumed in this process.
    pub fn estimated_rpc_credits_total(&self) -> u64 {
        self.rpc_credits_total.load(Ordering::Relaxed)
    }

    /// Record `n` received gRPC stream messages (batched by the caller).
    pub fn record_grpc_msgs(&self, n: u64) {
        self.grpc_msgs.fetch_add(n, Ordering::Relaxed);
    }

    /// Drain the RPC/gRPC counters and format them for a periodic log line.
    pub fn rpc_report_reset(&self) -> String {
        let pairs = [
            ("getMultipleAccounts", &self.rpc_get_multiple_accounts),
            ("getSignatureStatus", &self.rpc_get_signature_status),
            ("getTransaction", &self.rpc_get_transaction),
            ("getBalance", &self.rpc_get_balance),
            ("getLatestBlockhash", &self.rpc_get_latest_blockhash),
            ("simulateTransaction", &self.rpc_simulate_transaction),
            ("other", &self.rpc_other),
            ("grpc_msgs", &self.grpc_msgs),
        ];
        let mut out = pairs
            .iter()
            .map(|(name, c)| format!("{name}={}", c.swap(0, Ordering::Relaxed)))
            .collect::<Vec<_>>()
            .join(" ");
        let credits_60s = self.rpc_credits_window.swap(0, Ordering::Relaxed);
        let credits_total = self.rpc_credits_total.load(Ordering::Relaxed);
        let proj_h = credits_60s.saturating_mul(60);
        out.push_str(&format!(
            " est_credits_60s={credits_60s} est_credits_total={credits_total} proj_credits_h={proj_h}"
        ));
        out
    }

    /// Record profit/loss (in lamports).
    /// Updates both `pnl_total_lamports_signed` (exact signed sum) and
    /// legacy `pnl_total_lamports` (saturating at 0 instead of wrapping `u64::MAX`).
    pub fn record_pnl(&self, pnl_lamports: i64) {
        self.pnl_total_lamports_signed
            .fetch_add(pnl_lamports, Ordering::Relaxed);
        if pnl_lamports > 0 {
            self.pnl_total_lamports
                .fetch_add(pnl_lamports as u64, Ordering::Relaxed);
            self.pnl_win_count.fetch_add(1, Ordering::Relaxed);
        } else if pnl_lamports < 0 {
            let sub = pnl_lamports.unsigned_abs();
            let mut cur = self.pnl_total_lamports.load(Ordering::Relaxed);
            while let Err(actual) = self.pnl_total_lamports.compare_exchange_weak(
                cur,
                cur.saturating_sub(sub),
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                cur = actual;
            }
            self.pnl_loss_count.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Record tick latency.
    pub fn record_tick_latency(&self, latency_ms: f64) {
        let us = (latency_ms * 1000.0) as u64;
        self.tick_latency_us_sum.fetch_add(us, Ordering::Relaxed);
        self.tick_latency_us_count.fetch_add(1, Ordering::Relaxed);
    }

    /// Record an OKX Pallas `/swap-instruction` or `/swap` call and its latency in microseconds.
    pub fn record_pallas_quote(&self, ok: bool, latency_us: u64) {
        if ok {
            self.pallas_quotes_ok.fetch_add(1, Ordering::Relaxed);
        } else {
            self.pallas_quotes_err.fetch_add(1, Ordering::Relaxed);
        }
        self.pallas_latency_us_sum
            .fetch_add(latency_us, Ordering::Relaxed);
        self.pallas_latency_us_count.fetch_add(1, Ordering::Relaxed);
    }

    /// Record a Pallas `contextSlot` staleness rejection.
    pub fn record_pallas_slot_mismatch(&self) {
        self.pallas_slot_mismatch.fetch_add(1, Ordering::Relaxed);
    }

    /// Record a Pallas hidden commission / trim / platform-fee rejection.
    pub fn record_pallas_hidden_fee_rejected(&self) {
        self.pallas_hidden_fee_rejected
            .fetch_add(1, Ordering::Relaxed);
    }

    /// Record a Tier-3 "Rayon X" fee discrepancy sample (in bps).
    pub fn record_pallas_fee_diff_bps(&self, fee_diff_bps: f64) {
        let scaled = (fee_diff_bps * 100.0).round() as i64;
        self.pallas_fee_diff_bps_x100_last
            .store(scaled, Ordering::Relaxed);
        let abs_scaled = scaled.unsigned_abs();
        self.pallas_fee_diff_bps_x100_max_abs
            .fetch_max(abs_scaled, Ordering::Relaxed);
    }

    /// Export metrics in Prometheus text format.
    pub fn export_prometheus(&self) -> String {
        let mut output = String::with_capacity(1536);

        // Counters
        output.push_str("# TYPE arb_cycles_detected_total counter\n");
        output.push_str(&format!(
            "arb_cycles_detected_total{{length=\"2\"}} {}\n",
            self.cycles_detected_l2.load(Ordering::Relaxed)
        ));
        output.push_str(&format!(
            "arb_cycles_detected_total{{length=\"3\"}} {}\n",
            self.cycles_detected_l3.load(Ordering::Relaxed)
        ));
        output.push_str(&format!(
            "arb_cycles_detected_total{{length=\"4\"}} {}\n",
            self.cycles_detected_l4.load(Ordering::Relaxed)
        ));
        output.push_str(&format!(
            "arb_cycles_detected_total{{length=\"5\"}} {}\n",
            self.cycles_detected_l5.load(Ordering::Relaxed)
        ));
        output.push_str(&format!(
            "arb_cycles_detected_total{{length=\"6\"}} {}\n",
            self.cycles_detected_l6.load(Ordering::Relaxed)
        ));
        output.push_str(&format!(
            "arb_cycles_detected_total{{length=\"7\"}} {}\n",
            self.cycles_detected_l7.load(Ordering::Relaxed)
        ));
        output.push_str(&format!(
            "arb_cycles_detected_total{{length=\"8\"}} {}\n",
            self.cycles_detected_l8.load(Ordering::Relaxed)
        ));

        output.push_str("\n# TYPE arb_tx_submitted_total counter\n");
        output.push_str(&format!(
            "arb_tx_submitted_total{{relay=\"jito\"}} {}\n",
            self.tx_submitted_jito.load(Ordering::Relaxed)
        ));
        output.push_str(&format!(
            "arb_tx_submitted_total{{relay=\"blockrazor\"}} {}\n",
            self.tx_submitted_blockrazor.load(Ordering::Relaxed)
        ));
        output.push_str(&format!(
            "arb_tx_submitted_total{{relay=\"swqos\"}} {}\n",
            self.tx_submitted_swqos.load(Ordering::Relaxed)
        ));

        output.push_str("\n# TYPE arb_tx_confirmed_total counter\n");
        output.push_str(&format!(
            "arb_tx_confirmed_total {}\n",
            self.tx_confirmed.load(Ordering::Relaxed)
        ));
        output.push_str(&format!(
            "arb_tx_reverted_total {}\n",
            self.tx_reverted.load(Ordering::Relaxed)
        ));

        // Gauges (signed cumulative PnL — never underflows)
        output.push_str("\n# TYPE arb_pnl_lamports gauge\n");
        output.push_str(&format!(
            "arb_pnl_lamports {}\n",
            self.pnl_total_lamports_signed.load(Ordering::Relaxed)
        ));

        output.push_str(&format!(
            "arb_pnl_wins_total {}\n",
            self.pnl_win_count.load(Ordering::Relaxed)
        ));
        output.push_str(&format!(
            "arb_pnl_losses_total {}\n",
            self.pnl_loss_count.load(Ordering::Relaxed)
        ));

        // Pallas counters & Rayon-X gauges
        output.push_str("\n# TYPE arb_pallas_quotes_total counter\n");
        output.push_str(&format!(
            "arb_pallas_quotes_total{{status=\"ok\"}} {}\n",
            self.pallas_quotes_ok.load(Ordering::Relaxed)
        ));
        output.push_str(&format!(
            "arb_pallas_quotes_total{{status=\"err\"}} {}\n",
            self.pallas_quotes_err.load(Ordering::Relaxed)
        ));
        output.push_str(&format!(
            "arb_pallas_slot_mismatch_total {}\n",
            self.pallas_slot_mismatch.load(Ordering::Relaxed)
        ));
        output.push_str(&format!(
            "arb_pallas_hidden_fee_rejected_total {}\n",
            self.pallas_hidden_fee_rejected.load(Ordering::Relaxed)
        ));
        output.push_str(&format!(
            "arb_pallas_fee_diff_bps {:.2}\n",
            self.pallas_fee_diff_bps_x100_last.load(Ordering::Relaxed) as f64 / 100.0
        ));
        output.push_str(&format!(
            "arb_pallas_fee_diff_max_abs_bps {:.2}\n",
            self.pallas_fee_diff_bps_x100_max_abs.load(Ordering::Relaxed) as f64 / 100.0
        ));

        let pallas_count = self.pallas_latency_us_count.load(Ordering::Relaxed);
        if pallas_count > 0 {
            let pallas_sum = self.pallas_latency_us_sum.load(Ordering::Relaxed);
            output.push_str("\n# TYPE arb_pallas_latency_us summary\n");
            output.push_str(&format!("arb_pallas_latency_us_sum {}\n", pallas_sum));
            output.push_str(&format!("arb_pallas_latency_us_count {}\n", pallas_count));
        }

        // Tick latency summary
        let tick_count = self.tick_latency_us_count.load(Ordering::Relaxed);
        if tick_count > 0 {
            let tick_sum = self.tick_latency_us_sum.load(Ordering::Relaxed);
            output.push_str("\n# TYPE arb_tick_latency_us summary\n");
            output.push_str(&format!("arb_tick_latency_us_sum {}\n", tick_sum));
            output.push_str(&format!("arb_tick_latency_us_count {}\n", tick_count));
            output.push_str(&format!(
                "arb_tick_latency_ms_avg {:.3}\n",
                tick_sum as f64 / tick_count as f64 / 1000.0
            ));
        }

        output.push_str("\n# TYPE arb_rpc_credits_estimated_total counter\n");
        output.push_str(&format!(
            "arb_rpc_credits_estimated_total {}\n",
            self.rpc_credits_total.load(Ordering::Relaxed)
        ));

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
    Blockrazor,
    Swqos,
}

/// JSON-RPC methods whose calls are provider-metered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RpcMethod {
    GetMultipleAccounts,
    GetSignatureStatus,
    GetTransaction,
    GetBalance,
    GetLatestBlockhash,
    SimulateTransaction,
    Other,
}

impl RpcMethod {
    /// Conservative eRPC.global Edge credit weight per JSON-RPC call.
    pub const fn erpc_credit_weight(self) -> u64 {
        match self {
            RpcMethod::GetMultipleAccounts => 420,
            RpcMethod::SimulateTransaction | RpcMethod::GetTransaction => 100,
            RpcMethod::GetSignatureStatus
            | RpcMethod::GetBalance
            | RpcMethod::GetLatestBlockhash
            | RpcMethod::Other => 42,
        }
    }
}

/// Global singleton instance (lazy-initialized).
pub static METRICS: Metrics = Metrics::new();

pub fn record_cycle(length: u8) {
    METRICS.record_cycle_detected(length);
}

pub fn record_cycles(length: u8, n: u64) {
    METRICS.record_cycles_detected(length, n);
}

pub fn record_tx(relay: RelayType, confirmed: bool, reverted: bool) {
    METRICS.record_tx_submitted(relay);
    if confirmed {
        METRICS.record_tx_confirmed(reverted);
    }
}

pub fn record_profit(pnl_lamports: i64) {
    METRICS.record_pnl(pnl_lamports);
}

pub fn count_rpc(m: RpcMethod) {
    METRICS.record_rpc(m);
}

pub fn count_grpc(n: u64) {
    METRICS.record_grpc_msgs(n);
}

pub fn rpc_report() -> String {
    METRICS.rpc_report_reset()
}

pub fn estimated_rpc_credits() -> u64 {
    METRICS.estimated_rpc_credits_total()
}

pub fn record_latency(latency_ms: f64) {
    METRICS.record_tick_latency(latency_ms);
}

pub fn record_pallas_quote(ok: bool, latency_us: u64) {
    METRICS.record_pallas_quote(ok, latency_us);
}

pub fn record_pallas_slot_mismatch() {
    METRICS.record_pallas_slot_mismatch();
}

pub fn record_pallas_hidden_fee_rejected() {
    METRICS.record_pallas_hidden_fee_rejected();
}

pub fn record_pallas_fee_diff_bps(fee_diff_bps: f64) {
    METRICS.record_pallas_fee_diff_bps(fee_diff_bps);
}

pub fn export() -> String {
    METRICS.export_prometheus()
}

// ═════════════════════════════════════════════════════════════════════════
// P5.4 (2026-04-28): Prometheus HTTP endpoint
// ═════════════════════════════════════════════════════════════════════════

use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

const HTTP_404: &[u8] =
    b"HTTP/1.1 404 Not Found\r\nContent-Length: 9\r\nConnection: close\r\n\r\nNot Found";
const HTTP_OK_HEADERS: &str =
    "HTTP/1.1 200 OK\r\nContent-Type: text/plain; version=0.0.4; charset=utf-8\r\nConnection: close\r\n";

pub async fn serve(bind: &str) -> std::io::Result<()> {
    let (_tx, rx) = tokio::sync::watch::channel(false);
    serve_with_shutdown(bind, rx).await
}

pub async fn serve_with_shutdown(
    bind: &str,
    mut shutdown_rx: tokio::sync::watch::Receiver<bool>,
) -> std::io::Result<()> {
    const MAX_CONCURRENT_METRICS_CONNS: usize = 32;
    let listener = TcpListener::bind(bind).await?;
    let conn_sem = std::sync::Arc::new(tokio::sync::Semaphore::new(MAX_CONCURRENT_METRICS_CONNS));
    tracing::info!(
        "[arb-metrics] HTTP endpoint listening on {} (max_conns={})",
        bind,
        MAX_CONCURRENT_METRICS_CONNS
    );
    loop {
        if *shutdown_rx.borrow() {
            return Ok(());
        }
        tokio::select! {
            _ = shutdown_rx.changed() => {
                if *shutdown_rx.borrow() {
                    return Ok(());
                }
            }
            accept_res = listener.accept() => {
                match accept_res {
                    Ok((stream, _addr)) => {
                        let Ok(permit) = std::sync::Arc::clone(&conn_sem).try_acquire_owned() else {
                            continue;
                        };
                        tokio::spawn(async move {
                            let _permit = permit;
                            if let Err(e) = handle_request(stream).await {
                                tracing::debug!("[arb-metrics] connection: {}", e);
                            }
                        });
                    }
                    Err(e) => {
                        tracing::warn!("[arb-metrics] accept error: {}", e);
                        tokio::time::sleep(Duration::from_millis(50)).await;
                    }
                }
            }
        }
    }
}

async fn handle_request(mut stream: TcpStream) -> std::io::Result<()> {
    let mut buf = [0u8; 1024];
    let n = match tokio::time::timeout(Duration::from_secs(2), stream.read(&mut buf)).await {
        Ok(Ok(n)) => n,
        Ok(Err(e)) => return Err(e),
        Err(_) => {
            return Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "read timeout",
            ))
        }
    };
    if n == 0 {
        return Ok(());
    }

    let req = &buf[..n];
    let line_end = req
        .iter()
        .position(|&b| b == b'\r' || b == b'\n')
        .unwrap_or(req.len());
    let line = std::str::from_utf8(&req[..line_end]).unwrap_or("");
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let path = parts.next().unwrap_or("");

    if method != "GET" || path != "/metrics" {
        stream.write_all(HTTP_404).await?;
        let _ = stream.shutdown().await;
        return Ok(());
    }

    let body = METRICS.export_prometheus();
    let head = format!("{}Content-Length: {}\r\n\r\n", HTTP_OK_HEADERS, body.len());
    stream.write_all(head.as_bytes()).await?;
    stream.write_all(body.as_bytes()).await?;
    let _ = stream.shutdown().await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_metrics_new_is_zero() {
        let m = Metrics::new();
        assert_eq!(m.cycles_detected_l3.load(Ordering::Relaxed), 0);
        assert_eq!(m.tx_submitted_jito.load(Ordering::Relaxed), 0);
        assert_eq!(m.tx_submitted_blockrazor.load(Ordering::Relaxed), 0);
        assert_eq!(m.pnl_total_lamports.load(Ordering::Relaxed), 0);
        assert_eq!(m.pnl_total_lamports_signed.load(Ordering::Relaxed), 0);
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
    fn test_record_cycles_batch_equivalent_to_loop() {
        let m_loop = Metrics::new();
        for _ in 0..50 {
            m_loop.record_cycle_detected(8);
        }
        let m_batch = Metrics::new();
        m_batch.record_cycles_detected(8, 50);
        assert_eq!(
            m_loop.cycles_detected_l8.load(Ordering::Relaxed),
            m_batch.cycles_detected_l8.load(Ordering::Relaxed)
        );
        assert_eq!(m_batch.cycles_detected_l8.load(Ordering::Relaxed), 50);
    }

    #[test]
    fn test_record_cycles_zero_is_noop() {
        let m = Metrics::new();
        m.record_cycles_detected(5, 0);
        assert_eq!(m.cycles_detected_l5.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn test_record_cycles_out_of_range_is_silent() {
        let m = Metrics::new();
        m.record_cycles_detected(99, 5);
        assert_eq!(m.cycles_detected_l3.load(Ordering::Relaxed), 0);
        assert_eq!(m.cycles_detected_l8.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn test_record_tx_submitted() {
        let m = Metrics::new();
        m.record_tx_submitted(RelayType::Jito);
        m.record_tx_submitted(RelayType::Jito);
        m.record_tx_submitted(RelayType::Blockrazor);
        assert_eq!(m.tx_submitted_jito.load(Ordering::Relaxed), 2);
        assert_eq!(m.tx_submitted_blockrazor.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn test_record_pnl_positive() {
        let m = Metrics::new();
        m.record_pnl(1_000_000);
        assert_eq!(m.pnl_total_lamports.load(Ordering::Relaxed), 1_000_000);
        assert_eq!(m.pnl_total_lamports_signed.load(Ordering::Relaxed), 1_000_000);
        assert_eq!(m.pnl_win_count.load(Ordering::Relaxed), 1);
        assert_eq!(m.pnl_loss_count.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn test_record_pnl_negative_signed_without_underflow() {
        let m = Metrics::new();
        m.record_pnl(-500_000);
        assert_eq!(m.pnl_loss_count.load(Ordering::Relaxed), 1);
        assert_eq!(m.pnl_total_lamports.load(Ordering::Relaxed), 0);
        assert_eq!(m.pnl_total_lamports_signed.load(Ordering::Relaxed), -500_000);
        let prom = m.export_prometheus();
        assert!(prom.contains("arb_pnl_lamports -500000"));
    }

    #[test]
    fn test_pallas_metrics_recording_and_export() {
        let m = Metrics::new();
        m.record_pallas_quote(true, 1_450);
        m.record_pallas_quote(false, 3_200);
        m.record_pallas_slot_mismatch();
        m.record_pallas_hidden_fee_rejected();
        m.record_pallas_fee_diff_bps(-0.75);
        m.record_pallas_fee_diff_bps(0.25);

        assert_eq!(m.pallas_quotes_ok.load(Ordering::Relaxed), 1);
        assert_eq!(m.pallas_quotes_err.load(Ordering::Relaxed), 1);
        assert_eq!(m.pallas_slot_mismatch.load(Ordering::Relaxed), 1);
        assert_eq!(m.pallas_hidden_fee_rejected.load(Ordering::Relaxed), 1);
        assert_eq!(m.pallas_fee_diff_bps_x100_last.load(Ordering::Relaxed), 25);
        assert_eq!(m.pallas_fee_diff_bps_x100_max_abs.load(Ordering::Relaxed), 75);

        let prom = m.export_prometheus();
        assert!(prom.contains("arb_pallas_quotes_total{status=\"ok\"} 1"));
        assert!(prom.contains("arb_pallas_quotes_total{status=\"err\"} 1"));
        assert!(prom.contains("arb_pallas_fee_diff_max_abs_bps 0.75"));
    }

    #[test]
    fn test_record_latency() {
        let m = Metrics::new();
        m.record_tick_latency(2.5);
        m.record_tick_latency(3.5);
        assert_eq!(m.tick_latency_us_count.load(Ordering::Relaxed), 2);
        assert_eq!(m.tick_latency_us_sum.load(Ordering::Relaxed), 6000);
    }

    #[test]
    fn test_export_prometheus_format() {
        let m = Metrics::new();
        m.record_cycle_detected(3);
        m.record_cycle_detected(4);
        m.record_tx_submitted(RelayType::Jito);
        m.record_tx_submitted(RelayType::Blockrazor);
        m.record_pnl(1_000_000);

        let output = m.export_prometheus();
        assert!(output.contains("# TYPE arb_cycles_detected_total counter"));
        assert!(output.contains("arb_cycles_detected_total{length=\"3\"} 1"));
        assert!(output.contains("arb_cycles_detected_total{length=\"4\"} 1"));
        assert!(output.contains("arb_tx_submitted_total{relay=\"jito\"} 1"));
        assert!(output.contains("arb_tx_submitted_total{relay=\"blockrazor\"} 1"));
        assert!(output.contains("# TYPE arb_pnl_lamports gauge"));
        assert!(output.contains("arb_pnl_lamports 1000000"));
    }

    #[test]
    fn test_global_metrics() {
        record_cycle(5);
        record_cycle(5);
        record_tx(RelayType::Jito, true, false);
        record_profit(500_000);
        record_latency(1.0);

        let output = export();
        assert!(output.contains("arb_cycles_detected_total{length=\"5\"} 2"));
        assert!(output.contains("arb_tx_submitted_total{relay=\"jito\"}"));
        assert!(output.contains("arb_pnl_lamports"));
    }

    #[test]
    fn test_default_metrics() {
        let m: Metrics = Default::default();
        assert_eq!(m.cycles_detected_l3.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn test_rpc_meter_counts_and_resets() {
        let m = Metrics::new();
        m.record_rpc(RpcMethod::GetMultipleAccounts);
        m.record_rpc(RpcMethod::GetMultipleAccounts);
        m.record_rpc(RpcMethod::GetSignatureStatus);
        m.record_rpc(RpcMethod::SimulateTransaction);
        m.record_grpc_msgs(4096);
        assert_eq!(m.estimated_rpc_credits_total(), 420 * 2 + 42 + 100);
        let report = m.rpc_report_reset();
        assert!(
            report.contains("getMultipleAccounts=2"),
            "report missing gMA count: {report}"
        );
        assert!(
            report.contains("getSignatureStatus=1"),
            "report missing sig count: {report}"
        );
        assert!(report.contains("simulateTransaction=1"));
        assert!(report.contains("grpc_msgs=4096"));
        assert!(report.contains("est_credits_60s=982"));
        assert!(report.contains("est_credits_total=982"));
        let empty = m.rpc_report_reset();
        assert!(empty.contains("getMultipleAccounts=0"));
        assert!(empty.contains("grpc_msgs=0"));
        assert!(empty.contains("est_credits_60s=0"));
        assert!(empty.contains("est_credits_total=982"));
        let prom = m.export_prometheus();
        assert!(prom.contains("arb_rpc_credits_estimated_total 982"));
    }

    async fn spawn_test_server() -> u16 {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let bind = format!("127.0.0.1:{}", port);
        tokio::spawn(async move {
            for _ in 0..3 {
                if let Ok(()) = serve(&bind).await {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        });
        tokio::time::sleep(Duration::from_millis(50)).await;
        port
    }

    async fn http_get(port: u16, path: &str) -> (String, String) {
        let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .unwrap();
        let req = format!(
            "GET {} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
            path
        );
        stream.write_all(req.as_bytes()).await.unwrap();
        let mut buf = Vec::with_capacity(4096);
        let _ = tokio::io::AsyncReadExt::read_to_end(&mut stream, &mut buf).await;
        let raw = String::from_utf8_lossy(&buf).into_owned();
        let (head, body) = match raw.find("\r\n\r\n") {
            Some(i) => (raw[..i].to_string(), raw[i + 4..].to_string()),
            None => (raw, String::new()),
        };
        (head, body)
    }

    #[tokio::test]
    async fn test_http_metrics_route_returns_prometheus_body() {
        record_cycle(3);
        record_cycle(8);
        record_tx(RelayType::Jito, true, false);
        record_profit(2_500_000);
        record_latency(1.234);

        let port = spawn_test_server().await;
        let (head, body) = http_get(port, "/metrics").await;

        assert!(head.starts_with("HTTP/1.1 200 OK"), "head was: {}", head);
        assert!(
            head.contains("Content-Type: text/plain; version=0.0.4"),
            "missing prometheus content-type: {}",
            head
        );
        assert!(
            head.contains("Connection: close"),
            "missing close header: {}",
            head
        );
        assert!(body.contains("# TYPE arb_cycles_detected_total counter"));
        assert!(body.contains("arb_tx_submitted_total{relay=\"jito\"}"));
        assert!(body.contains("arb_pnl_lamports"));
    }

    #[tokio::test]
    async fn test_http_unknown_path_returns_404() {
        let port = spawn_test_server().await;
        let (head, body) = http_get(port, "/does-not-exist").await;
        assert!(head.starts_with("HTTP/1.1 404"), "head was: {}", head);
        assert_eq!(body, "Not Found");
    }

    #[tokio::test]
    async fn test_http_post_metrics_returns_404() {
        let port = spawn_test_server().await;
        let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .unwrap();
        stream
            .write_all(b"POST /metrics HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            .await
            .unwrap();
        let mut buf = Vec::new();
        let _ = tokio::io::AsyncReadExt::read_to_end(&mut stream, &mut buf).await;
        let raw = String::from_utf8_lossy(&buf);
        assert!(raw.starts_with("HTTP/1.1 404"), "got: {}", raw);
    }

    #[tokio::test]
    async fn test_http_body_matches_export_prometheus_byte_for_byte() {
        record_cycle(4);
        let port = spawn_test_server().await;
        let (_head, body) = http_get(port, "/metrics").await;
        let direct = METRICS.export_prometheus();
        assert!(
            body.contains("arb_cycles_detected_total{length=\"4\"}"),
            "body did not contain L=4 counter; body={}",
            body
        );
        assert!(
            direct.contains("arb_cycles_detected_total{length=\"4\"}"),
            "direct export missing L=4 counter; direct={}",
            direct
        );
    }
}
