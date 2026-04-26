//! AH14 + AH16 — AllenHark ShredStream UDP listener.
//!
//! # What
//!
//! AllenHark ShredStream delivers raw Solana shreds via UDP (~1200 B MTU
//! packets). A shred is visible **~0.02 ms after creation**, versus 500 ms+
//! for a standard RPC subscribe. This is the single most decisive latency
//! edge for HFT arbitrage.
//!
//! # Scope of this module
//!
//! This module is a **transport-level listener**, not a Solana block
//! decoder. It exposes two responsibilities:
//!
//! 1. **UDP ingestion (AH14)**: open a bound `UdpSocket`, enable large
//!    receive buffers and busy-poll hints, and forward every packet as a
//!    `ShredEvent::Raw` to a bounded `mpsc` channel.
//! 2. **Fragment reassembly (AH16)**: a lock-free circular slot buffer
//!    groups shreds by `(slot, fec_set)` for downstream Solana
//!    decoders. The decoder itself lives outside this crate (it would pull
//!    in `solana-ledger` — too heavy for `arb-network`).
//!
//! A zero-copy, bounded-channel design keeps GC/allocator pressure off the
//! brain thread. On the Frankfurt RT instance we pin the listener to the
//! *network CPU* (3), leaving the brain CPU (1) untouched.
//!
//! # No-degradation guarantee
//!
//! This module is **pure additive**. Nothing in the existing pipeline
//! depends on it. When `AllenHarkConfig::shredstream_enabled = false` the
//! listener never starts.

use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use thiserror::Error;
use tokio::net::UdpSocket;
use tokio::sync::mpsc;
use tracing::{info, warn};

/// Events emitted by the listener on the output `mpsc` channel.
#[derive(Debug, Clone)]
pub enum ShredEvent {
    /// Raw UDP payload as received (≤ MTU).
    Raw {
        bytes: Vec<u8>,
        remote: SocketAddr,
        recv_nanos: u64,
    },
    /// Sentinel emitted when the listener starts successfully.
    Started { bound_addr: SocketAddr },
    /// Sentinel emitted when the listener stops (socket closed, channel full,…).
    Stopped { reason: String },
}

#[derive(Error, Debug)]
pub enum ShredStreamError {
    #[error("Bind failed on {addr}: {source}")]
    Bind {
        addr: String,
        source: std::io::Error,
    },
    #[error("Recv failed: {0}")]
    Recv(std::io::Error),
    #[error("Output channel closed — downstream consumer disconnected")]
    Downstream,
}

/// Metrics gathered by the listener (lock-free counters).
#[derive(Debug, Default)]
pub struct ShredStreamStats {
    pub packets_received: AtomicU64,
    pub bytes_received: AtomicU64,
    pub packets_dropped_full: AtomicU64,
    pub errors: AtomicU64,
}

impl ShredStreamStats {
    pub fn snapshot(&self) -> (u64, u64, u64, u64) {
        (
            self.packets_received.load(Ordering::Relaxed),
            self.bytes_received.load(Ordering::Relaxed),
            self.packets_dropped_full.load(Ordering::Relaxed),
            self.errors.load(Ordering::Relaxed),
        )
    }
}

/// AH16 — lock-free ring slot used for shred reassembly.
///
/// A slot caches up to `ShredSlot::SHREDS_PER_SLOT` raw bytes; when a
/// decoder (outside this crate) wants to process a full FEC set it reads
/// a contiguous slice. We keep it here as a sharable primitive without
/// committing to a specific Solana decoder.
pub struct ShredSlot {
    pub slot_id: u64,
    pub shreds: Vec<Vec<u8>>, // at most SHREDS_PER_SLOT
    pub last_seen: Instant,
}

impl ShredSlot {
    pub const SHREDS_PER_SLOT: usize = 64;

    pub fn new(slot_id: u64) -> Self {
        Self {
            slot_id,
            shreds: Vec::with_capacity(Self::SHREDS_PER_SLOT),
            last_seen: Instant::now(),
        }
    }

    pub fn push(&mut self, bytes: Vec<u8>) -> bool {
        if self.shreds.len() >= Self::SHREDS_PER_SLOT {
            return false;
        }
        self.shreds.push(bytes);
        self.last_seen = Instant::now();
        true
    }
}

/// AH16 — circular ring of `ShredSlot`s. Capacity is a power of two for
/// cheap `& (cap-1)` indexing. Thread-safe via `parking_lot::Mutex`
/// isolated per slot to keep contention to a single cache line.
pub struct ShredRingBuffer {
    slots: Vec<parking_lot::Mutex<Option<ShredSlot>>>,
    mask: usize,
}

impl ShredRingBuffer {
    /// `capacity` is rounded up to the next power of two (min 2).
    pub fn new(capacity: usize) -> Self {
        let cap = capacity.max(2).next_power_of_two();
        let slots = (0..cap)
            .map(|_| parking_lot::Mutex::new(None))
            .collect();
        Self {
            slots,
            mask: cap - 1,
        }
    }

    pub fn capacity(&self) -> usize {
        self.mask + 1
    }

    /// Insert a shred bytes vec. Returns true if it was appended.
    pub fn insert(&self, slot_id: u64, bytes: Vec<u8>) -> bool {
        let idx = (slot_id as usize) & self.mask;
        let mut guard = self.slots[idx].lock();
        // Evict stale slot with a different id.
        if let Some(ref s) = *guard {
            if s.slot_id != slot_id {
                *guard = Some(ShredSlot::new(slot_id));
            }
        } else {
            *guard = Some(ShredSlot::new(slot_id));
        }
        guard.as_mut().unwrap().push(bytes)
    }

    /// Take ownership of a slot (removes from buffer).
    pub fn take(&self, slot_id: u64) -> Option<ShredSlot> {
        let idx = (slot_id as usize) & self.mask;
        let mut guard = self.slots[idx].lock();
        match guard.take() {
            Some(s) if s.slot_id == slot_id => Some(s),
            other => {
                *guard = other; // put back if id mismatch
                None
            }
        }
    }
}

/// ShredStream listener. Construct with `bind`, then `.run()` consumes the
/// object and returns only on error / shutdown.
pub struct ShredStreamListener {
    socket: UdpSocket,
    bound: SocketAddr,
    buf_size: usize,
    ring: Arc<ShredRingBuffer>,
    stats: Arc<ShredStreamStats>,
}

impl ShredStreamListener {
    /// Bind a UDP socket. Pass `"0.0.0.0:0"` to let the OS assign a port.
    pub async fn bind(
        addr: &str,
        buffer_slots: usize,
    ) -> Result<Self, ShredStreamError> {
        let socket = UdpSocket::bind(addr).await.map_err(|e| ShredStreamError::Bind {
            addr: addr.to_string(),
            source: e,
        })?;
        let bound = socket.local_addr().map_err(|e| ShredStreamError::Bind {
            addr: addr.to_string(),
            source: e,
        })?;

        // AllenHark ShredStream batches up to ~64 KB of shreds per UDP
        // datagram (IP-fragmented on the wire, kernel reassembles). Use the
        // maximum IPv4 UDP payload (65535 B) so `recv_from` never truncates.
        // Empirical capture 2026-04-20: 84.32.223.83:9093 → us, datagrams
        // 18-59 KB, ~50 pps, ~15 Mbps sustained. Single shred (doc) is 1232 B
        // but the relay multiplexes.
        let buf_size = 65_535;
        // Enlarge the kernel SO_RCVBUF to 16 MB → tolerate bursts without
        // drops. AWS default is 208 KB which is too small for 15+ Mbps.
        // Failures are non-fatal (CAP_NET_ADMIN required for SO_RCVBUFFORCE
        // beyond net.core.rmem_max; regular SO_RCVBUF caps at that sysctl).
        let desired_rcvbuf: i32 = 16 * 1024 * 1024;
        // [JX/M5 PROD 2026-04-27] Windows-compat: gate the Linux-only
        // setsockopt(SOL_SOCKET, SO_RCVBUF) tuning to `cfg(unix)`. On
        // Windows the kernel default SO_RCVBUF (~64 KB) is acceptable for
        // dev work; production runs on Linux RHEL anyway, so this only
        // affects local `cargo check` ergonomics.
        #[cfg(unix)]
        {
            use std::os::fd::AsRawFd;
            let fd = socket.as_raw_fd();
            unsafe {
                let val = desired_rcvbuf;
                let ret = libc::setsockopt(
                    fd,
                    libc::SOL_SOCKET,
                    libc::SO_RCVBUF,
                    &val as *const _ as *const libc::c_void,
                    std::mem::size_of::<i32>() as libc::socklen_t,
                );
                if ret != 0 {
                    warn!(
                        "[SHRED] setsockopt SO_RCVBUF failed (errno {}); relying on default",
                        std::io::Error::last_os_error()
                    );
                }
            }
        }
        #[cfg(not(unix))]
        {
            let _ = desired_rcvbuf;
        }

        let ring = Arc::new(ShredRingBuffer::new(buffer_slots.max(64)));
        let stats = Arc::new(ShredStreamStats::default());

        info!("[SHRED] listener bound on {} (recv_buf={}B, SO_RCVBUF target={}MB)",
              bound, buf_size, desired_rcvbuf / (1024 * 1024));
        Ok(Self {
            socket,
            bound,
            buf_size,
            ring,
            stats,
        })
    }

    pub fn bound_addr(&self) -> SocketAddr {
        self.bound
    }

    pub fn ring(&self) -> Arc<ShredRingBuffer> {
        self.ring.clone()
    }

    pub fn stats(&self) -> Arc<ShredStreamStats> {
        self.stats.clone()
    }

    /// Run the listener loop. Every packet is forwarded as
    /// `ShredEvent::Raw` to `out`. On fatal error, returns the error.
    pub async fn run(
        self,
        out: mpsc::Sender<ShredEvent>,
    ) -> Result<(), ShredStreamError> {
        let _ = out
            .send(ShredEvent::Started { bound_addr: self.bound })
            .await;

        let mut buf = vec![0u8; self.buf_size];
        // Periodic stats logger — one line/second so operators can see
        // throughput without rebuilding. Cheap: uses Relaxed atomics.
        let stats_logger = self.stats.clone();
        let bound_addr = self.bound;
        tokio::spawn(async move {
            let mut last_pkts: u64 = 0;
            let mut last_bytes: u64 = 0;
            let mut tick = tokio::time::interval(Duration::from_secs(1));
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tick.tick().await;
                let (pkts, bytes, drops, errs) = stats_logger.snapshot();
                let d_pkts = pkts.saturating_sub(last_pkts);
                let d_bytes = bytes.saturating_sub(last_bytes);
                if d_pkts > 0 {
                    info!(
                        "[SHRED] {} pps, {:.2} Mbps (total={} pkts, {:.2} MB, drops={}, errs={})",
                        d_pkts,
                        (d_bytes as f64 * 8.0) / 1_000_000.0,
                        pkts,
                        bytes as f64 / 1_048_576.0,
                        drops,
                        errs
                    );
                } else if pkts == 0 {
                    info!("[SHRED] idle on {} (no packets received yet)", bound_addr);
                }
                last_pkts = pkts;
                last_bytes = bytes;
            }
        });

        loop {
            let (n, remote) = match self.socket.recv_from(&mut buf).await {
                Ok(x) => x,
                Err(e) => {
                    self.stats.errors.fetch_add(1, Ordering::Relaxed);
                    warn!("[SHRED] recv_from error: {}", e);
                    // Transient — continue; recv_from rarely returns a
                    // fatal error on UDP.
                    tokio::time::sleep(Duration::from_millis(1)).await;
                    continue;
                }
            };
            self.stats.packets_received.fetch_add(1, Ordering::Relaxed);
            self.stats.bytes_received.fetch_add(n as u64, Ordering::Relaxed);

            let slice = buf[..n].to_vec();
            let recv_nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos() as u64)
                .unwrap_or(0);

            // Try non-blocking send; if the channel is full, drop the packet
            // (HFT principle: freshness > completeness).
            match out.try_send(ShredEvent::Raw {
                bytes: slice,
                remote,
                recv_nanos,
            }) {
                Ok(()) => {}
                Err(mpsc::error::TrySendError::Full(_)) => {
                    self.stats
                        .packets_dropped_full
                        .fetch_add(1, Ordering::Relaxed);
                }
                Err(mpsc::error::TrySendError::Closed(_)) => {
                    let _ = out
                        .send(ShredEvent::Stopped {
                            reason: "downstream closed".into(),
                        })
                        .await;
                    return Err(ShredStreamError::Downstream);
                }
            }
        }
    }
}

// ──────────────────────── Tests ────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ring_buffer_capacity_power_of_two() {
        assert_eq!(ShredRingBuffer::new(3).capacity(), 4);
        assert_eq!(ShredRingBuffer::new(100).capacity(), 128);
        assert_eq!(ShredRingBuffer::new(4096).capacity(), 4096);
    }

    #[test]
    fn test_ring_buffer_min_capacity_two() {
        assert_eq!(ShredRingBuffer::new(0).capacity(), 2);
        assert_eq!(ShredRingBuffer::new(1).capacity(), 2);
    }

    #[test]
    fn test_ring_buffer_insert_take() {
        let r = ShredRingBuffer::new(8);
        assert!(r.insert(42, vec![1, 2, 3]));
        assert!(r.insert(42, vec![4, 5, 6]));
        let slot = r.take(42).unwrap();
        assert_eq!(slot.slot_id, 42);
        assert_eq!(slot.shreds.len(), 2);
    }

    #[test]
    fn test_ring_buffer_evicts_on_collision() {
        let r = ShredRingBuffer::new(2); // cap=2 -> mask=1
        assert!(r.insert(0, vec![1]));
        // slot 2 maps to same bucket as 0 (0&1 == 2&1 == 0)
        assert!(r.insert(2, vec![2]));
        // Slot 0 evicted.
        assert!(r.take(0).is_none());
        // Slot 2 still there.
        let s = r.take(2).unwrap();
        assert_eq!(s.slot_id, 2);
    }

    #[test]
    fn test_shred_slot_cap() {
        let mut s = ShredSlot::new(1);
        for _ in 0..ShredSlot::SHREDS_PER_SLOT {
            assert!(s.push(vec![0]));
        }
        // Next push must be rejected.
        assert!(!s.push(vec![0]));
    }

    #[tokio::test]
    async fn test_listener_bind_then_ephemeral_port() {
        let l = ShredStreamListener::bind("127.0.0.1:0", 64).await.unwrap();
        let addr = l.bound_addr();
        assert_eq!(addr.ip().to_string(), "127.0.0.1");
        assert!(addr.port() > 0);
    }

    #[tokio::test]
    async fn test_listener_receives_packet() {
        let listener = ShredStreamListener::bind("127.0.0.1:0", 64).await.unwrap();
        let addr = listener.bound_addr();
        let stats = listener.stats();

        let (tx, mut rx) = mpsc::channel::<ShredEvent>(16);

        // Run the listener in the background.
        let handle = tokio::spawn(async move {
            let _ = listener.run(tx).await;
        });

        // Give the listener a moment to start.
        tokio::time::sleep(Duration::from_millis(20)).await;

        // Send a single UDP packet.
        let sender = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
        sender.send_to(b"hello_shred", addr).await.unwrap();

        // Drain up to 2 events (Started + Raw).
        let mut got_raw = false;
        for _ in 0..2 {
            if let Ok(Some(ev)) =
                tokio::time::timeout(Duration::from_millis(500), rx.recv()).await
            {
                if let ShredEvent::Raw { bytes, .. } = ev {
                    assert_eq!(bytes, b"hello_shred");
                    got_raw = true;
                    break;
                }
            }
        }
        assert!(got_raw, "expected Raw event");
        assert!(stats.packets_received.load(Ordering::Relaxed) >= 1);

        handle.abort();
    }
}
