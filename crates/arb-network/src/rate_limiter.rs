//! AH6 — Client-side token-bucket rate limiter.
//!
//! AllenHark enforces 100 req/s by API key (doc §4). Exceeding the limit
//! yields `rate_limit_exceeded` and may lead to throttling. We mirror the
//! limit on our side to keep ultra-low latency while staying compliant.
//!
//! # Design
//!
//! - **Token bucket**: capacity = `rps`, replenishment = `rps` tokens/sec.
//! - **Atomic, lock-free hot path**: relies on `AtomicU64` tick counters.
//!   No async mutex, no blocking syscalls — safe to call from the brain
//!   thread without introducing jitter.
//! - **Non-blocking**: `try_acquire()` is O(1) with one CAS. Callers that
//!   want to block can poll `try_acquire_async()` which yields to the
//!   scheduler between retries.
//! - **Zero allocation** at steady state.
//!
//! # Why not `tokio::sync::Semaphore`?
//!
//! A Semaphore gives a max-concurrency limit but does NOT model a
//! refilling budget — 100 TX issued instantly then paused 1s would pass a
//! Semaphore but violate the spec. A token bucket models the real rate.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Token-bucket rate limiter for ~100 req/s (tunable).
pub struct TokenBucket {
    /// Maximum bucket size (burst capacity == sustained rps).
    capacity: u64,
    /// Tokens per second (replenishment rate).
    rps: u64,
    /// Tokens available ×1000 (scaled to avoid float arithmetic).
    tokens_milli: AtomicU64,
    /// Last refill instant expressed as nanos since `start`.
    last_refill_nanos: AtomicU64,
    /// Anchor for monotonic time — all offsets are against this.
    start: Instant,
}

impl TokenBucket {
    /// Create a bucket with `rps` requests per second and burst = `rps`.
    pub fn new(rps: u32) -> Self {
        let rps = rps.max(1) as u64;
        Self {
            capacity: rps,
            rps,
            tokens_milli: AtomicU64::new(rps * 1_000),
            last_refill_nanos: AtomicU64::new(0),
            start: Instant::now(),
        }
    }

    /// Attempt to consume one token. Returns `true` if granted.
    #[inline]
    pub fn try_acquire(&self) -> bool {
        self.refill();
        // Consume 1000 milli-tokens == 1 full token.
        let mut current = self.tokens_milli.load(Ordering::Acquire);
        loop {
            if current < 1_000 {
                return false;
            }
            match self.tokens_milli.compare_exchange_weak(
                current,
                current - 1_000,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => return true,
                Err(actual) => current = actual,
            }
        }
    }

    /// Async acquire that yields to the scheduler between retries (max ~2 ms).
    pub async fn acquire(&self) {
        for _ in 0..10_000 {
            if self.try_acquire() {
                return;
            }
            // Backoff strictly bounded — the bucket fills in 1/rps s at worst.
            tokio::time::sleep(Duration::from_micros(200)).await;
        }
        // Should never reach here in practice; grant to avoid deadlock.
    }

    /// Replenish tokens according to elapsed time.
    #[inline]
    fn refill(&self) {
        let now = self.start.elapsed().as_nanos() as u64;
        let last = self.last_refill_nanos.load(Ordering::Acquire);
        if now <= last {
            return;
        }
        let delta_ns = now - last;
        // rps tokens per 1e9 ns => milli-tokens = rps * delta_ns / 1_000_000
        let add_milli = (self.rps as u128 * delta_ns as u128) / 1_000_000;
        if add_milli == 0 {
            return;
        }
        // Try to commit the timestamp — only one winner refills this tick.
        if self
            .last_refill_nanos
            .compare_exchange(last, now, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        let cap_milli = self.capacity * 1_000;
        // Saturating add into the atomic, capped at capacity.
        let mut cur = self.tokens_milli.load(Ordering::Acquire);
        loop {
            let new = (cur.saturating_add(add_milli as u64)).min(cap_milli);
            match self.tokens_milli.compare_exchange_weak(
                cur,
                new,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => break,
                Err(actual) => cur = actual,
            }
        }
    }

    /// Approximate current token count (for diagnostics, not precise).
    pub fn available(&self) -> u64 {
        self.refill();
        self.tokens_milli.load(Ordering::Acquire) / 1_000
    }

    /// Configured max RPS.
    pub fn rps(&self) -> u64 {
        self.rps
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_initial_burst_equals_rps() {
        let tb = TokenBucket::new(100);
        assert_eq!(tb.rps(), 100);
        // 100 burst tokens available at start
        assert!(tb.available() >= 99);
    }

    #[test]
    fn test_try_acquire_succeeds_within_burst() {
        let tb = TokenBucket::new(10);
        for _ in 0..10 {
            assert!(tb.try_acquire());
        }
        // 11th call should fail immediately (no refill yet).
        // NB: we may have refilled a tiny amount, allow a small slack.
        let ok = tb.try_acquire();
        // If ok, it means just enough time elapsed to refill 1 token — fine.
        if ok {
            assert!(!tb.try_acquire()); // at least the next one must fail
        }
    }

    #[test]
    fn test_refill_after_sleep() {
        let tb = TokenBucket::new(1_000); // 1ms per token
        // Drain completely.
        for _ in 0..1_000 {
            tb.try_acquire();
        }
        std::thread::sleep(Duration::from_millis(5));
        // Should have refilled ~5 tokens
        assert!(tb.available() >= 3);
    }

    #[test]
    fn test_does_not_exceed_capacity() {
        let tb = TokenBucket::new(50);
        std::thread::sleep(Duration::from_millis(500));
        // Capacity capped at rps, so available <= 50
        assert!(tb.available() <= 50);
    }

    #[test]
    fn test_minimum_rps_clamped() {
        let tb = TokenBucket::new(0);
        assert_eq!(tb.rps(), 1, "rps=0 must be clamped to 1 to avoid /0");
    }
}
