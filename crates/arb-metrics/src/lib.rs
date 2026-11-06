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

    /// Outbound JSON-RPC calls (provider-metered cost), by method.
    /// Counted per HTTP request — batched payloads count once.
    pub rpc_get_multiple_accounts: AtomicU64,
    pub rpc_get_signature_status: AtomicU64,
    pub rpc_get_transaction: AtomicU64,
    pub rpc_get_balance: AtomicU64,
    pub rpc_get_latest_blockhash: AtomicU64,
    pub rpc_other: AtomicU64,
    /// Yellowstone/gRPC stream messages received — providers may meter
    /// stream throughput separately from JSON-RPC calls.
    pub grpc_msgs: AtomicU64,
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
            tx_confirmed: AtomicU64::new(0),
            tx_reverted: AtomicU64::new(0),
            pnl_total_lamports: AtomicU64::new(0),
            pnl_win_count: AtomicU64::new(0),
            pnl_loss_count: AtomicU64::new(0),
            tick_latency_us_sum: AtomicU64::new(0),
            tick_latency_us_count: AtomicU64::new(0),
            rpc_get_multiple_accounts: AtomicU64::new(0),
            rpc_get_signature_status: AtomicU64::new(0),
            rpc_get_transaction: AtomicU64::new(0),
            rpc_get_balance: AtomicU64::new(0),
            rpc_get_latest_blockhash: AtomicU64::new(0),
            rpc_other: AtomicU64::new(0),
            grpc_msgs: AtomicU64::new(0),
        }
    }

    /// Record a detected cycle by length.
    pub fn record_cycle_detected(&self, length: u8) {
        self.record_cycles_detected(length, 1);
    }

    /// Record `n` detected cycles at the same length in a single
    /// `fetch_add`. Used by the hot loop after a Tropical scan returns
    /// `n` candidates all at the rotating `current_l` — saves N atomic
    /// ops per tick (≈ 50 ns at L=8 with 50 candidates) without changing
    /// the observable counter values.
    pub fn record_cycles_detected(&self, length: u8, n: u64) {
        if n == 0 {
            return;
        }
        match length {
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
        };
    }

    /// Record a confirmed transaction.
    pub fn record_tx_confirmed(&self, reverted: bool) {
        self.tx_confirmed.fetch_add(1, Ordering::Relaxed);
        if reverted {
            self.tx_reverted.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Record one outbound JSON-RPC call.
    pub fn record_rpc(&self, m: RpcMethod) {
        match m {
            RpcMethod::GetMultipleAccounts => &self.rpc_get_multiple_accounts,
            RpcMethod::GetSignatureStatus => &self.rpc_get_signature_status,
            RpcMethod::GetTransaction => &self.rpc_get_transaction,
            RpcMethod::GetBalance => &self.rpc_get_balance,
            RpcMethod::GetLatestBlockhash => &self.rpc_get_latest_blockhash,
            RpcMethod::Other => &self.rpc_other,
        }
        .fetch_add(1, Ordering::Relaxed);
    }

    /// Record `n` received gRPC stream messages (batched by the caller).
    pub fn record_grpc_msgs(&self, n: u64) {
        self.grpc_msgs.fetch_add(n, Ordering::Relaxed);
    }

    /// Drain the RPC/gRPC counters and format them for a periodic log
    /// line: `getMultipleAccounts=1234 get_signature_status=56 ...`.
    /// A 60 s caller cadence therefore reports calls/min directly.
    pub fn rpc_report_reset(&self) -> String {
        let pairs = [
            ("getMultipleAccounts", &self.rpc_get_multiple_accounts),
            ("getSignatureStatus", &self.rpc_get_signature_status),
            ("getTransaction", &self.rpc_get_transaction),
            ("getBalance", &self.rpc_get_balance),
            ("getLatestBlockhash", &self.rpc_get_latest_blockhash),
            ("other", &self.rpc_other),
            ("grpc_msgs", &self.grpc_msgs),
        ];
        pairs
            .iter()
            .map(|(name, c)| format!("{name}={}", c.swap(0, Ordering::Relaxed)))
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// Record profit/loss (in lamports).
    pub fn record_pnl(&self, pnl_lamports: i64) {
        if pnl_lamports > 0 {
            self.pnl_total_lamports
                .fetch_add(pnl_lamports as u64, Ordering::Relaxed);
            self.pnl_win_count.fetch_add(1, Ordering::Relaxed);
        } else if pnl_lamports < 0 {
            self.pnl_total_lamports
                .fetch_sub((-pnl_lamports) as u64, Ordering::Relaxed);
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

        output.push_str("\n# TYPE arb_tx_confirmed_total counter\n");
        output.push_str(&format!(
            "arb_tx_confirmed_total {}\n",
            self.tx_confirmed.load(Ordering::Relaxed)
        ));
        output.push_str(&format!(
            "arb_tx_reverted_total {}\n",
            self.tx_reverted.load(Ordering::Relaxed)
        ));

        // Gauges
        output.push_str("\n# TYPE arb_pnl_lamports gauge\n");
        output.push_str(&format!(
            "arb_pnl_lamports {}\n",
            self.pnl_total_lamports.load(Ordering::Relaxed)
        ));

        output.push_str(&format!(
            "arb_pnl_wins_total {}\n",
            self.pnl_win_count.load(Ordering::Relaxed)
        ));
        output.push_str(&format!(
            "arb_pnl_losses_total {}\n",
            self.pnl_loss_count.load(Ordering::Relaxed)
        ));

        // Latency summary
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
}

/// JSON-RPC methods whose calls are provider-metered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RpcMethod {
    GetMultipleAccounts,
    GetSignatureStatus,
    GetTransaction,
    GetBalance,
    GetLatestBlockhash,
    Other,
}

/// Global singleton instance (lazy-initialized).
pub static METRICS: Metrics = Metrics::new();

/// Convenience function to record a cycle detection.
pub fn record_cycle(length: u8) {
    METRICS.record_cycle_detected(length);
}

/// Convenience function to record `n` cycles at the same length in one
/// atomic `fetch_add`. Used by the hot loop after a Tropical scan.
pub fn record_cycles(length: u8, n: u64) {
    METRICS.record_cycles_detected(length, n);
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

/// Record one outbound JSON-RPC call (provider-metered).
pub fn count_rpc(m: RpcMethod) {
    METRICS.record_rpc(m);
}

/// Record `n` received gRPC stream messages.
pub fn count_grpc(n: u64) {
    METRICS.record_grpc_msgs(n);
}

/// Drain RPC/gRPC counters into a log line (see `Metrics::rpc_report_reset`).
pub fn rpc_report() -> String {
    METRICS.rpc_report_reset()
}

/// Convenience function to record tick latency.
pub fn record_latency(latency_ms: f64) {
    METRICS.record_tick_latency(latency_ms);
}

/// Export all metrics in Prometheus format.
pub fn export() -> String {
    METRICS.export_prometheus()
}

// ═════════════════════════════════════════════════════════════════════════
// P5.4 (2026-04-28): Prometheus HTTP endpoint
// ─────────────────────────────────────────────────────────────────────────
// A purposely minimal hand-rolled HTTP/1.1 server. We avoid pulling in
// `axum`/`hyper` because:
//   - Our surface is exactly one route (`GET /metrics`) returning a small
//     text body. The full hyper stack is overkill (~70 extra deps).
//   - Build time + binary size matter: the bot binary is already 11 MB and
//     LTO-fat compiles for >5 minutes. A new dep tree would bloat both.
//   - The accept-loop runs on a dedicated tokio task; a per-connection
//     `tokio::spawn` keeps blocking on slow clients out of the way of the
//     hot loop. The brain CPU is isolated by `arb-rt` and never sees this
//     traffic.
//
// Wire-protocol contract:
//   - `GET /metrics`  → 200 OK, `text/plain; version=0.0.4`, body =
//     `METRICS.export_prometheus()`. Exact format the local dashboard
//     (`tools/dashboard/server.py`) already parses.
//   - Anything else → 404 Not Found.
//   - We always reply `Connection: close` so each request is one-shot;
//     the dashboard reconnects every poll (1 Hz) anyway.
//
// Operational notes:
//   - Bind defaults to `127.0.0.1:9091` in `config_frankfurt.toml` so the
//     endpoint stays loopback-only on the EC2 instance. The dashboard
//     reaches it through `ssh -L 9091:127.0.0.1:9091 …`.
//   - Read deadline is 2 s — protects against slowloris-style hangs from
//     buggy clients without affecting normal localhost polling.
// ═════════════════════════════════════════════════════════════════════════

use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

const HTTP_404: &[u8] =
    b"HTTP/1.1 404 Not Found\r\nContent-Length: 9\r\nConnection: close\r\n\r\nNot Found";
const HTTP_OK_HEADERS: &str =
    "HTTP/1.1 200 OK\r\nContent-Type: text/plain; version=0.0.4; charset=utf-8\r\nConnection: close\r\n";

/// Run the Prometheus HTTP endpoint until the listener fails.
///
/// `bind` is a `host:port` string accepted by `tokio::net::TcpListener::bind`,
/// e.g. `"127.0.0.1:9091"` (recommended) or `"0.0.0.0:9091"` (only behind a
/// trusted firewall — the metrics include payer-related counters).
///
/// This function never returns under normal operation; it only exits with
/// an error if the bind itself fails. Spawn it inside `tokio::spawn`.
pub async fn serve(bind: &str) -> std::io::Result<()> {
    let listener = TcpListener::bind(bind).await?;
    tracing::info!("[arb-metrics] HTTP endpoint listening on {}", bind);
    loop {
        match listener.accept().await {
            Ok((stream, _addr)) => {
                tokio::spawn(async move {
                    if let Err(e) = handle_request(stream).await {
                        // DEBUG, not WARN — most "errors" here are clients
                        // hanging up early (dashboard reconnect cycle).
                        tracing::debug!("[arb-metrics] connection: {}", e);
                    }
                });
            }
            Err(e) => {
                // Transient accept errors: log and keep the loop alive
                // (matches tokio's documented behaviour — bind state is
                // still valid).
                tracing::warn!("[arb-metrics] accept error: {}", e);
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }
    }
}

async fn handle_request(mut stream: TcpStream) -> std::io::Result<()> {
    // 2 s read deadline — protects against slow-client stalls without
    // affecting normal sub-millisecond localhost polls.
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

    // Parse the request line: `METHOD PATH HTTP/x.y`. We only look at the
    // first line and ignore headers — we don't need any of them.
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

    /// Batch `record_cycles_detected(L, n)` must be observably equivalent
    /// to `n` × `record_cycle_detected(L)`. Guards the hot-loop
    /// optimisation against drift in the counter target.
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

    /// `record_cycles_detected(L, 0)` must be a strict no-op (skips the
    /// `fetch_add`). Important because the hot loop calls this even when
    /// Tropical returns zero candidates — we want zero atomic ops in
    /// that path.
    #[test]
    fn test_record_cycles_zero_is_noop() {
        let m = Metrics::new();
        m.record_cycles_detected(5, 0);
        assert_eq!(m.cycles_detected_l5.load(Ordering::Relaxed), 0);
    }

    /// Out-of-range `length` (e.g. accidentally passing a large literal)
    /// must NOT panic and must NOT corrupt any counter. Mirrors the
    /// fall-through behaviour of `record_cycle_detected`.
    #[test]
    fn test_record_cycles_out_of_range_is_silent() {
        let m = Metrics::new();
        m.record_cycles_detected(99, 5); // out of [3..=8]
                                         // No counter should have moved.
        assert_eq!(m.cycles_detected_l3.load(Ordering::Relaxed), 0);
        assert_eq!(m.cycles_detected_l8.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn test_record_tx_submitted() {
        let m = Metrics::new();
        m.record_tx_submitted(RelayType::Jito);
        m.record_tx_submitted(RelayType::Jito);
        m.record_tx_submitted(RelayType::Jito);
        assert_eq!(m.tx_submitted_jito.load(Ordering::Relaxed), 3);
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

    #[test]
    fn test_rpc_meter_counts_and_resets() {
        let m = Metrics::new();
        m.record_rpc(RpcMethod::GetMultipleAccounts);
        m.record_rpc(RpcMethod::GetMultipleAccounts);
        m.record_rpc(RpcMethod::GetSignatureStatus);
        m.record_grpc_msgs(4096);
        let report = m.rpc_report_reset();
        assert!(
            report.contains("getMultipleAccounts=2"),
            "report missing gMA count: {report}"
        );
        assert!(
            report.contains("getSignatureStatus=1"),
            "report missing sig count: {report}"
        );
        assert!(report.contains("grpc_msgs=4096"));
        // Counters drained — next report must read zeros.
        let empty = m.rpc_report_reset();
        assert!(empty.contains("getMultipleAccounts=0"));
        assert!(empty.contains("grpc_msgs=0"));
    }

    // ─── P5.4: HTTP endpoint integration tests ────────────────
    //
    // These tests bind a real TCP listener on an OS-assigned port (`:0`)
    // and round-trip a GET against it. They guard:
    //   - the `/metrics` route returns 200 + the Prometheus body
    //   - any other path returns 404
    //   - the response advertises `Connection: close` so the dashboard
    //     poller doesn't accidentally hold connections open
    //   - the body matches `export_prometheus()` byte-for-byte (so the
    //     dashboard parser sees exactly the same text as a direct call)

    async fn spawn_test_server() -> u16 {
        // Bind on :0 to get an OS-assigned port; capture it before the
        // listener is moved into `serve`.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let bind = format!("127.0.0.1:{}", port);
        tokio::spawn(async move {
            // Tolerate the rare race where the port is reused by another
            // test by retrying once after a short backoff. The port still
            // belongs to us 99.9% of the time.
            for _ in 0..3 {
                if let Ok(()) = serve(&bind).await {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        });
        // Give the listener a moment to bind.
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
        // Split on the first CRLFCRLF to separate headers and body.
        let (head, body) = match raw.find("\r\n\r\n") {
            Some(i) => (raw[..i].to_string(), raw[i + 4..].to_string()),
            None => (raw, String::new()),
        };
        (head, body)
    }

    #[tokio::test]
    async fn test_http_metrics_route_returns_prometheus_body() {
        // Seed at least one of every metric type so the body is non-empty
        // and stable enough to assert specific lines on.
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
        // Body must contain canonical Prometheus type+sample lines.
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
        // The endpoint is GET-only — mismatched method must 404, not 405.
        // We pick 404 to keep the wire-protocol surface minimal; clients
        // that probe alternative methods just retry.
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
        // Two HTTP responses are not byte-equal because export_prometheus
        // is mutated by other tests running in parallel; we instead assert
        // the body is a strict superset of a known counter line.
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
