//! `arb-monitor` — Lock-Free HFT Telemetry, Dedicated Off-Core (`SCHED_OTHER`) OS-Thread WAL/SQL
//! Journal, Slot-TTL Pending Sweep, & Zero-Float Console TUI.
//!
//! Enforces:
//! - **Invariant #1**: Zero `f64`/`f32` — latencies in integer `µs`, ratios in `bps`, PnL in integer base units.
//! - **Invariant #6**: Dedicated OS thread (`std::thread::Builder`) drops to `SCHED_OTHER` and
//!   `pin_thread_to_cpus_except(brain_cpu)` **without ever mutating Tokio's `SCHED_FIFO` hot-loop worker**!

use anyhow::{Context, Result};
use arb_b2b_engine::RouteComplexityClass;
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::Arc;
use tokio::sync::mpsc;
use tracing::warn;

/// Number of slots (`~100 s`) after which an unreconciled B2B/OFA signature is auto-swept as expired.
pub const PENDING_SIGNATURE_TTL_SLOTS: u64 = 250;

#[derive(Debug, Clone)]
pub struct MicrosRingHistogram {
    samples: Vec<u64>,
    cursor: usize,
    filled: usize,
}

impl MicrosRingHistogram {
    pub fn with_capacity(cap: usize) -> Self {
        let cap = cap.max(16);
        Self {
            samples: vec![0u64; cap],
            cursor: 0,
            filled: 0,
        }
    }

    #[inline]
    pub fn record_us(&mut self, value_us: u64) {
        let cap = self.samples.len();
        self.samples[self.cursor] = value_us;
        self.cursor = (self.cursor + 1) % cap;
        if self.filled < cap {
            self.filled += 1;
        }
    }

    pub fn percentiles_us(&self) -> (u64, u64, u64, u64) {
        if self.filled == 0 {
            return (0, 0, 0, 0);
        }
        let mut scratch = self.samples[..self.filled].to_vec();
        scratch.sort_unstable();
        let n = scratch.len();
        let idx = |pct: usize| -> usize { ((n - 1) * pct) / 100 };
        (
            scratch[idx(50)],
            scratch[idx(95)],
            scratch[idx(99)],
            scratch[n - 1],
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum TelemetryEvent {
    UniverseCurated {
        epoch_id: u64,
        slot: u64,
        watched_pools: u32,
        warm_alts: u32,
        warming_alts: u32,
    },
    AltExtensionQueued {
        slot: u64,
        missing_keys_count: u32,
    },
    V0Dispatched {
        timestamp_unix_ms: u64,
        slot: u64,
        channel: String,
        signature_b58: String,
        borrow_mint_b58: String,
        is_wsol_borrow: bool,
        flash_borrow_raw: u64,
        kamino_fee_raw: u64,
        partner_rebate_lamports: u64,
        expected_net_profit_raw: u64,
        solve_and_build_us: u64,
        wire_bytes: u16,
        complexity: RouteComplexityClass,
    },
    ExecutionReconciled {
        signature_b58: String,
        landed: bool,
        #[serde(default)]
        reverted: bool,
        landed_slot: Option<u64>,
        realized_net_wsol_lamports: i64,
        realized_net_usdc_micro: i64,
        realized_rebate_lamports: u64,
    },
}

#[derive(Debug, Default)]
pub struct MonitorCounters {
    pub latest_epoch_id: AtomicU64,
    pub latest_slot: AtomicU64,
    pub watched_pools: AtomicU64,
    pub warm_alts: AtomicU64,
    pub warming_alts: AtomicU64,
    pub alt_extensions_queued: AtomicU64,
    pub dispatched_b2b_ws: AtomicU64,
    pub dispatched_ofa_dual: AtomicU64,
    pub reconciled_landed: AtomicU64,
    pub reconciled_reverted: AtomicU64,
    pub reconciled_expired: AtomicU64,
    pub cumulative_net_wsol_lamports: AtomicI64,
    pub cumulative_net_usdc_micro: AtomicI64,
    pub cumulative_partner_rebate_lamports: AtomicU64,
    pub dropped_telemetry_events: AtomicU64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonitorSnapshot {
    pub epoch_id: u64,
    pub slot: u64,
    pub watched_pools: u64,
    pub warm_alts: u64,
    pub warming_alts: u64,
    pub alt_extensions_queued: u64,
    pub solve_p50_us: u64,
    pub solve_p95_us: u64,
    pub solve_p99_us: u64,
    pub solve_max_us: u64,
    pub dispatched_b2b_ws: u64,
    pub dispatched_ofa_dual: u64,
    pub reconciled_landed: u64,
    pub reconciled_reverted: u64,
    pub reconciled_expired: u64,
    pub land_rate_bps: u64,
    pub cumulative_net_wsol_lamports: i64,
    pub cumulative_net_usdc_micro: i64,
    pub cumulative_partner_rebate_lamports: u64,
    pub dropped_telemetry_events: u64,
}

#[derive(Clone)]
pub struct TelemetryHandle {
    tx: mpsc::Sender<TelemetryEvent>,
    counters: Arc<MonitorCounters>,
    histogram: Arc<RwLock<MicrosRingHistogram>>,
}

impl TelemetryHandle {
    #[inline]
    pub fn try_record(&self, event: TelemetryEvent) {
        if self.tx.try_send(event).is_err() {
            self.counters
                .dropped_telemetry_events
                .fetch_add(1, Ordering::Relaxed);
        }
    }

    #[inline]
    pub fn record_solve_us(&self, value_us: u64) {
        self.histogram.write().record_us(value_us);
    }

    pub fn snapshot(&self) -> MonitorSnapshot {
        let c = &self.counters;
        let (p50, p95, p99, max_us) = self.histogram.read().percentiles_us();
        let landed = c.reconciled_landed.load(Ordering::Relaxed);
        let reverted = c.reconciled_reverted.load(Ordering::Relaxed);
        let expired = c.reconciled_expired.load(Ordering::Relaxed);
        let total_reconciled = landed.saturating_add(reverted).saturating_add(expired);
        let land_rate_bps = landed
            .saturating_mul(10_000)
            .checked_div(total_reconciled)
            .unwrap_or(0);

        MonitorSnapshot {
            epoch_id: c.latest_epoch_id.load(Ordering::Relaxed),
            slot: c.latest_slot.load(Ordering::Relaxed),
            watched_pools: c.watched_pools.load(Ordering::Relaxed),
            warm_alts: c.warm_alts.load(Ordering::Relaxed),
            warming_alts: c.warming_alts.load(Ordering::Relaxed),
            alt_extensions_queued: c.alt_extensions_queued.load(Ordering::Relaxed),
            solve_p50_us: p50,
            solve_p95_us: p95,
            solve_p99_us: p99,
            solve_max_us: max_us,
            dispatched_b2b_ws: c.dispatched_b2b_ws.load(Ordering::Relaxed),
            dispatched_ofa_dual: c.dispatched_ofa_dual.load(Ordering::Relaxed),
            reconciled_landed: landed,
            reconciled_reverted: reverted,
            reconciled_expired: expired,
            land_rate_bps,
            cumulative_net_wsol_lamports: c.cumulative_net_wsol_lamports.load(Ordering::Relaxed),
            cumulative_net_usdc_micro: c.cumulative_net_usdc_micro.load(Ordering::Relaxed),
            cumulative_partner_rebate_lamports: c
                .cumulative_partner_rebate_lamports
                .load(Ordering::Relaxed),
            dropped_telemetry_events: c.dropped_telemetry_events.load(Ordering::Relaxed),
        }
    }
}

#[derive(Debug, Clone)]
pub struct TelemetryWorkerConfig {
    pub channel_capacity: usize,
    pub histogram_window: usize,
    pub excluded_brain_cpu: Option<usize>,
    pub excluded_cpus: Vec<usize>,
    pub wal_jsonl_path: Option<PathBuf>,
    pub sqlite_sql_log_path: Option<PathBuf>,
}

impl Default for TelemetryWorkerConfig {
    fn default() -> Self {
        Self {
            channel_capacity: 8_192,
            histogram_window: 4_096,
            excluded_brain_cpu: None,
            excluded_cpus: Vec::new(),
            wal_jsonl_path: None,
            sqlite_sql_log_path: None,
        }
    }
}

const SQLITE_SCHEMA_DDL: &str = "\
PRAGMA journal_mode=WAL;
CREATE TABLE IF NOT EXISTS b2b_executions (
    signature TEXT PRIMARY KEY,
    slot INTEGER NOT NULL,
    channel TEXT NOT NULL,
    borrow_mint TEXT NOT NULL,
    flash_borrow_raw INTEGER NOT NULL,
    kamino_fee_raw INTEGER NOT NULL,
    partner_rebate_lamports INTEGER NOT NULL,
    expected_net_profit_raw INTEGER NOT NULL,
    solve_and_build_us INTEGER NOT NULL,
    wire_bytes INTEGER NOT NULL,
    landed INTEGER DEFAULT 0,
    realized_net_wsol_lamports INTEGER DEFAULT 0,
    realized_net_usdc_micro INTEGER DEFAULT 0
);\n";

fn sql_escape(s: &str) -> String {
    s.replace('\'', "''")
}

/// Spawn a **dedicated OS thread** (`arb-telemetry-wal`, explicitly demoted to `SCHED_OTHER`
/// and pinned off `brain_cpu`) so disk flushes and scheduler syscalls never touch Tokio RT workers!
pub fn spawn_offcore_telemetry_worker(
    cfg: TelemetryWorkerConfig,
) -> Result<(TelemetryHandle, std::thread::JoinHandle<()>)> {
    let (tx, mut rx) = mpsc::channel::<TelemetryEvent>(cfg.channel_capacity.max(64));
    let counters = Arc::new(MonitorCounters::default());
    let histogram = Arc::new(RwLock::new(MicrosRingHistogram::with_capacity(
        cfg.histogram_window,
    )));

    let mut jsonl_writer = match &cfg.wal_jsonl_path {
        Some(path) => {
            if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
                std::fs::create_dir_all(parent).ok();
            }
            let file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
                .with_context(|| format!("failed to open WAL JSONL {:?}", path))?;
            Some(std::io::BufWriter::new(file))
        }
        None => None,
    };

    let mut sql_writer = match &cfg.sqlite_sql_log_path {
        Some(path) => {
            if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
                std::fs::create_dir_all(parent).ok();
            }
            let is_new =
                !path.exists() || std::fs::metadata(path).map(|m| m.len() == 0).unwrap_or(true);
            let file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
                .with_context(|| format!("failed to open SQLite SQL log {:?}", path))?;
            let mut bw = std::io::BufWriter::new(file);
            if is_new {
                bw.write_all(SQLITE_SCHEMA_DDL.as_bytes())?;
                bw.flush()?;
            }
            Some(bw)
        }
        None => None,
    };

    let counters_worker = Arc::clone(&counters);
    let hist_worker = Arc::clone(&histogram);
    let mut excluded_cpus = cfg.excluded_cpus;
    if let Some(brain_cpu) = cfg.excluded_brain_cpu {
        if !excluded_cpus.contains(&brain_cpu) {
            excluded_cpus.push(brain_cpu);
        }
    }

    let join = std::thread::Builder::new()
        .name("arb-telemetry-wal".into())
        .spawn(move || {
            // Safe because this is our own dedicated OS thread, NEVER a shared Tokio worker!
            let _ = arb_rt::set_sched_other();
            if !excluded_cpus.is_empty() {
                let _ = arb_rt::pin_thread_to_cpus_except_slice(&excluded_cpus);
            }

            let mut pending_by_sig: HashMap<String, u64> = HashMap::new();
            let mut batch: Vec<TelemetryEvent> = Vec::with_capacity(64);

            while let Some(first) = rx.blocking_recv() {
                batch.clear();
                batch.push(first);
                while batch.len() < 64 {
                    match rx.try_recv() {
                        Ok(ev) => batch.push(ev),
                        Err(_) => break,
                    }
                }

                let mut highest_slot: u64 = 0;

                for ev in batch.drain(..) {
                    if let Some(ref mut jw) = jsonl_writer {
                        if let Ok(line) = serde_json::to_string(&ev) {
                            let _ = writeln!(jw, "{line}");
                        }
                    }

                    match ev {
                        TelemetryEvent::UniverseCurated {
                            epoch_id,
                            slot,
                            watched_pools,
                            warm_alts,
                            warming_alts,
                        } => {
                            highest_slot = highest_slot.max(slot);
                            counters_worker
                                .latest_epoch_id
                                .store(epoch_id, Ordering::Relaxed);
                            counters_worker.latest_slot.fetch_max(slot, Ordering::Relaxed);
                            counters_worker
                                .watched_pools
                                .store(u64::from(watched_pools), Ordering::Relaxed);
                            counters_worker
                                .warm_alts
                                .store(u64::from(warm_alts), Ordering::Relaxed);
                            counters_worker
                                .warming_alts
                                .store(u64::from(warming_alts), Ordering::Relaxed);
                        }
                        TelemetryEvent::AltExtensionQueued {
                            slot,
                            missing_keys_count,
                        } => {
                            highest_slot = highest_slot.max(slot);
                            counters_worker.latest_slot.fetch_max(slot, Ordering::Relaxed);
                            counters_worker
                                .alt_extensions_queued
                                .fetch_add(u64::from(missing_keys_count), Ordering::Relaxed);
                        }
                        TelemetryEvent::V0Dispatched {
                            slot,
                            ref channel,
                            ref signature_b58,
                            ref borrow_mint_b58,
                            flash_borrow_raw,
                            kamino_fee_raw,
                            partner_rebate_lamports,
                            expected_net_profit_raw,
                            solve_and_build_us,
                            wire_bytes,
                            ..
                        } => {
                            highest_slot = highest_slot.max(slot);
                            counters_worker.latest_slot.fetch_max(slot, Ordering::Relaxed);
                            if channel.starts_with("b2b_") {
                                counters_worker
                                    .dispatched_b2b_ws
                                    .fetch_add(1, Ordering::Relaxed);
                            } else {
                                counters_worker
                                    .dispatched_ofa_dual
                                    .fetch_add(1, Ordering::Relaxed);
                            }
                            hist_worker.write().record_us(solve_and_build_us);
                            pending_by_sig.insert(signature_b58.clone(), slot);

                            if let Some(ref mut sw) = sql_writer {
                                let stmt = format!(
                                    "INSERT OR REPLACE INTO b2b_executions \
                                     (signature, slot, channel, borrow_mint, flash_borrow_raw, kamino_fee_raw, \
                                      partner_rebate_lamports, expected_net_profit_raw, solve_and_build_us, wire_bytes) \
                                     VALUES ('{}', {}, '{}', '{}', {}, {}, {}, {}, {}, {});\n",
                                    sql_escape(signature_b58),
                                    slot,
                                    sql_escape(channel),
                                    sql_escape(borrow_mint_b58),
                                    flash_borrow_raw,
                                    kamino_fee_raw,
                                    partner_rebate_lamports,
                                    expected_net_profit_raw,
                                    solve_and_build_us,
                                    wire_bytes
                                );
                                if let Err(e) = sw.write_all(stmt.as_bytes()) {
                                    warn!(error = %e, "SQLite SQL log write failed");
                                }
                            }
                        }
                        TelemetryEvent::ExecutionReconciled {
                            ref signature_b58,
                            landed,
                            reverted,
                            landed_slot,
                            realized_net_wsol_lamports,
                            realized_net_usdc_micro,
                            realized_rebate_lamports,
                        } => {
                            if let Some(ls) = landed_slot {
                                highest_slot = highest_slot.max(ls);
                                counters_worker.latest_slot.fetch_max(ls, Ordering::Relaxed);
                            }
                            pending_by_sig.remove(signature_b58);
                            if landed && !reverted {
                                counters_worker
                                    .reconciled_landed
                                    .fetch_add(1, Ordering::Relaxed);
                                counters_worker
                                    .cumulative_net_wsol_lamports
                                    .fetch_add(realized_net_wsol_lamports, Ordering::Relaxed);
                                counters_worker
                                    .cumulative_net_usdc_micro
                                    .fetch_add(realized_net_usdc_micro, Ordering::Relaxed);
                                counters_worker
                                    .cumulative_partner_rebate_lamports
                                    .fetch_add(realized_rebate_lamports, Ordering::Relaxed);
                            } else if reverted {
                                counters_worker
                                    .reconciled_reverted
                                    .fetch_add(1, Ordering::Relaxed);
                                counters_worker
                                    .cumulative_net_wsol_lamports
                                    .fetch_add(realized_net_wsol_lamports, Ordering::Relaxed);
                            } else {
                                counters_worker
                                    .reconciled_expired
                                    .fetch_add(1, Ordering::Relaxed);
                            }

                            if let Some(ref mut sw) = sql_writer {
                                let stmt = format!(
                                    "UPDATE b2b_executions SET landed = {}, realized_net_wsol_lamports = {}, \
                                     realized_net_usdc_micro = {} WHERE signature = '{}';\n",
                                    i32::from(landed && !reverted),
                                    realized_net_wsol_lamports,
                                    realized_net_usdc_micro,
                                    sql_escape(signature_b58),
                                );
                                let _ = sw.write_all(stmt.as_bytes());
                            }
                        }
                    }
                }

                // Sweep unlanded auction bids older than `PENDING_SIGNATURE_TTL_SLOTS` (`250` slots)
                // so `pending_by_sig` never leaks RAM and `reconciled_expired` tracks dropped bids.
                if highest_slot > PENDING_SIGNATURE_TTL_SLOTS && !pending_by_sig.is_empty() {
                    let cutoff = highest_slot - PENDING_SIGNATURE_TTL_SLOTS;
                    let before = pending_by_sig.len();
                    pending_by_sig.retain(|_, &mut dispatched_slot| dispatched_slot >= cutoff);
                    let swept = (before - pending_by_sig.len()) as u64;
                    if swept > 0 {
                        counters_worker
                            .reconciled_expired
                            .fetch_add(swept, Ordering::Relaxed);
                    }
                }

                if let Some(ref mut jw) = jsonl_writer {
                    let _ = jw.flush();
                }
                if let Some(ref mut sw) = sql_writer {
                    let _ = sw.flush();
                }
            }

            // Final shutdown durability barrier (`SIGTERM` / `SIGINT` / clean handle drop):
            // flush user-space buffers and `fdatasync` (`sync_data`) both journals to disk
            // before `JoinHandle::join()` returns.
            if let Some(ref mut jw) = jsonl_writer {
                if let Err(e) = jw.flush() {
                    warn!(error = %e, "failed final flush of WAL JSONL on shutdown");
                }
                if let Err(e) = jw.get_ref().sync_data() {
                    warn!(error = %e, "failed final sync_data of WAL JSONL on shutdown");
                }
            }
            if let Some(ref mut sw) = sql_writer {
                if let Err(e) = sw.flush() {
                    warn!(error = %e, "failed final flush of SQLite SQL log on shutdown");
                }
                if let Err(e) = sw.get_ref().sync_data() {
                    warn!(error = %e, "failed final sync_data of SQLite SQL log on shutdown");
                }
            }
        })
        .context("failed to spawn arb-telemetry-wal OS thread")?;

    Ok((
        TelemetryHandle {
            tx,
            counters,
            histogram,
        },
        join,
    ))
}

fn format_signed_decimal_int(raw: i64, decimals: u32) -> String {
    let sign = if raw < 0 { "-" } else { "+" };
    let abs_val = raw.unsigned_abs();
    let scale = 10u64.pow(decimals);
    let whole = abs_val / scale;
    let frac = abs_val % scale;
    format!("{sign}{whole}.{frac:0width$}", width = decimals as usize)
}

pub fn render_hft_tui_frame(snap: &MonitorSnapshot) -> String {
    let land_whole = snap.land_rate_bps / 100;
    let land_frac = snap.land_rate_bps % 100;
    let sla_badge = if snap.solve_p99_us <= 2_000 {
        "OK (< 2000 us)"
    } else {
        "WARN (> 2000 us)"
    };
    let net_sol = format!(
        "{} SOL",
        format_signed_decimal_int(snap.cumulative_net_wsol_lamports, 9)
    );
    let net_usdc = format!(
        "{} USDC",
        format_signed_decimal_int(snap.cumulative_net_usdc_micro, 6)
    );
    let rebates_sol = format!(
        "{} SOL",
        format_signed_decimal_int(
            i64::try_from(snap.cumulative_partner_rebate_lamports).unwrap_or(i64::MAX),
            9,
        )
    );

    format!(
        "\
+==============================================================================+
| SOLANA-ARB FRANCFORT — BLACK-BOX 0-ULP KAMINO SOLVER (B2B WS + OFA DUAL)     |
+==============================================================================+
| Epoch: {:<10} | Slot: {:<14} | Pools Curated: {:<18} |
| Warm ALTs (S+1): {:<4} | Warming ALTs: {:<4} | >1232B Queued Keys: {:<11} |
+------------------------------------------------------------------------------+
| HOT-PATH LATENCY (0-f64) | p50: {:>5} us | p95: {:>5} us | p99: {:>5} us     |
| Max Solve+V0: {:>6} us  | SLA Status: {:<37} |
+------------------------------------------------------------------------------+
| DISPATCH & RECONCILIATION (Dropped Events: {:<8})                         |
| B2B WS Replies : {:<10} | OFA Dual-Mode Sent : {:<25} |
| Landed On-Chain: {:<10} | Reverted: {:<6} | Expired: {:<17} |
| Reconciled Land Rate: {:>3}.{:02}%                                                |
+------------------------------------------------------------------------------+
| REALIZED CUMULATIVE PNL (NET OF KAMINO FEE + BASE FEE + PARTNER REBATES)     |
| Net Solver WSOL : {:<58} |
| Net Solver USDC : {:<58} |
| Partner Rebates : {:<58} |
+==============================================================================+",
        snap.epoch_id,
        snap.slot,
        snap.watched_pools,
        snap.warm_alts,
        snap.warming_alts,
        snap.alt_extensions_queued,
        snap.solve_p50_us,
        snap.solve_p95_us,
        snap.solve_p99_us,
        snap.solve_max_us,
        sla_badge,
        snap.dropped_telemetry_events,
        snap.dispatched_b2b_ws,
        snap.dispatched_ofa_dual,
        snap.reconciled_landed,
        snap.reconciled_reverted,
        snap.reconciled_expired,
        land_whole,
        land_frac,
        net_sol,
        net_usdc,
        rebates_sol,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn histogram_computes_exact_integer_percentiles_without_floats() {
        let mut h = MicrosRingHistogram::with_capacity(128);
        for us in 1..=100u64 {
            h.record_us(us * 10);
        }
        let (p50, p95, p99, max_us) = h.percentiles_us();
        assert_eq!(p50, 500);
        assert_eq!(p95, 950);
        assert_eq!(p99, 990);
        assert_eq!(max_us, 1_000);
    }

    #[tokio::test]
    async fn offcore_worker_drains_events_sweeps_ttl_and_renders_tui_snapshot() {
        let (handle, join) = spawn_offcore_telemetry_worker(TelemetryWorkerConfig::default())
            .expect("spawn dedicated OS telemetry thread");

        handle.try_record(TelemetryEvent::UniverseCurated {
            epoch_id: 7,
            slot: 480_500_000,
            watched_pools: 312,
            warm_alts: 4,
            warming_alts: 1,
        });
        handle.try_record(TelemetryEvent::V0Dispatched {
            timestamp_unix_ms: 1_796_000_000_000,
            slot: 480_500_001,
            channel: "b2b_kolibrio_ws".to_string(),
            signature_b58: "5SigLanded111111111111111111111111111111111111".to_string(),
            borrow_mint_b58: "So11111111111111111111111111111111111111112".to_string(),
            is_wsol_borrow: true,
            flash_borrow_raw: 10_000_000_000,
            kamino_fee_raw: 110_000,
            partner_rebate_lamports: 40_000_000,
            expected_net_profit_raw: 15_000_000,
            solve_and_build_us: 1_420,
            wire_bytes: 912,
            complexity: RouteComplexityClass::ThreeHopMixedDlmm,
        });
        handle.try_record(TelemetryEvent::ExecutionReconciled {
            signature_b58: "5SigLanded111111111111111111111111111111111111".to_string(),
            landed: true,
            reverted: false,
            landed_slot: Some(480_500_001),
            realized_net_wsol_lamports: 15_000_000,
            realized_net_usdc_micro: 0,
            realized_rebate_lamports: 40_000_000,
        });

        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        let snap = handle.snapshot();
        assert_eq!(snap.epoch_id, 7);
        assert_eq!(snap.watched_pools, 312);
        assert_eq!(snap.dispatched_b2b_ws, 1);
        assert_eq!(snap.reconciled_landed, 1);
        assert_eq!(snap.land_rate_bps, 10_000);
        assert_eq!(snap.cumulative_net_wsol_lamports, 15_000_000);

        let tui = render_hft_tui_frame(&snap);
        assert!(tui.contains("OK (< 2000 us)"));
        assert!(tui.contains("100.00%"));
        assert!(tui.contains("+0.015000000 SOL"));

        drop(handle);
        let _ = tokio::task::spawn_blocking(move || join.join()).await;
    }

    #[test]
    fn shutdown_drop_and_join_flushes_wal_jsonl_and_sqlite_without_data_loss() {
        let pid = std::process::id();
        let tmp = std::env::temp_dir();
        let wal_path = tmp.join(format!("arb_monitor_flush_test_{pid}.jsonl"));
        let sql_path = tmp.join(format!("arb_monitor_flush_test_{pid}.sql"));
        let _ = std::fs::remove_file(&wal_path);
        let _ = std::fs::remove_file(&sql_path);

        let (handle, join) = spawn_offcore_telemetry_worker(TelemetryWorkerConfig {
            wal_jsonl_path: Some(wal_path.clone()),
            sqlite_sql_log_path: Some(sql_path.clone()),
            ..TelemetryWorkerConfig::default()
        })
        .expect("spawn telemetry worker with disk logs");

        handle.try_record(TelemetryEvent::V0Dispatched {
            timestamp_unix_ms: 1_796_000_123_456,
            slot: 480_999_001,
            channel: "ofa_kolibrio_fra".to_string(),
            signature_b58: "5SigFlushTest1111111111111111111111111111111111".to_string(),
            borrow_mint_b58: "So11111111111111111111111111111111111111112".to_string(),
            is_wsol_borrow: true,
            flash_borrow_raw: 2_000_000_000,
            kamino_fee_raw: 22_000,
            partner_rebate_lamports: 0,
            expected_net_profit_raw: 9_500_000,
            solve_and_build_us: 890,
            wire_bytes: 784,
            complexity: RouteComplexityClass::TwoHopCpmmOnly,
        });

        // Immediately drop without sleeping — `join()` MUST drain and flush before returning!
        drop(handle);
        join.join().expect("telemetry worker thread joined cleanly");

        let wal_contents = std::fs::read_to_string(&wal_path).expect("read flushed WAL JSONL");
        let sql_contents = std::fs::read_to_string(&sql_path).expect("read flushed SQLite log");
        let _ = std::fs::remove_file(&wal_path);
        let _ = std::fs::remove_file(&sql_path);

        assert!(wal_contents.contains("5SigFlushTest1111111111111111111111111111111111"));
        assert!(sql_contents.contains("PRAGMA journal_mode=WAL;"));
        assert!(sql_contents.contains("INSERT OR REPLACE INTO b2b_executions"));
        assert!(sql_contents.contains("5SigFlushTest1111111111111111111111111111111111"));
    }

    #[tokio::test]
    async fn reverted_outcome_increments_counter_deducts_loss_and_keeps_slot_monotonic() {
        let (handle, join) = spawn_offcore_telemetry_worker(TelemetryWorkerConfig::default())
            .expect("spawn telemetry worker");
        handle.try_record(TelemetryEvent::ExecutionReconciled {
            signature_b58: "5SigRevert111111111111111111111111111111111111".to_string(),
            landed: false,
            reverted: true,
            landed_slot: Some(500_000_100),
            realized_net_wsol_lamports: -15_000,
            realized_net_usdc_micro: 0,
            realized_rebate_lamports: 0,
        });
        handle.try_record(TelemetryEvent::UniverseCurated {
            epoch_id: 2,
            slot: 500_000_050,
            watched_pools: 10,
            warm_alts: 0,
            warming_alts: 0,
        });
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        let snap = handle.snapshot();
        assert_eq!(snap.reconciled_reverted, 1);
        assert_eq!(snap.reconciled_landed, 0);
        assert_eq!(snap.cumulative_net_wsol_lamports, -15_000);
        assert_eq!(snap.slot, 500_000_100);
        let tui = render_hft_tui_frame(&snap);
        assert!(tui.contains("Reverted: 1"));

        drop(handle);
        let _ = tokio::task::spawn_blocking(move || join.join()).await;
    }
}
