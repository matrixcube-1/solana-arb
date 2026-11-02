//! Cycle Deduplication — H8: Prevent overlapping pool usage in concurrent cycles.
//!
//! Problem: If two cycles share a pool, the second will fail because reserves
//! are already impacted by the first. This wastes gas and misses opportunities.
//!
//! Solution: LRU cache of recently-used pools with TTL expiration.
//! A cycle is rejected if ANY of its pools is in the recent set.

use std::collections::{BTreeMap, HashMap};
use std::time::{Duration, Instant};

/// Tracks recently-used pools to prevent overlapping cycle submissions.
///
/// [AUDIT #15] Two index structures kept in lockstep:
/// - `pools`: address → expiry for O(1) `is_recent` lookups
/// - `by_expiry`: (expiry, address) ordered map, so expiry eviction and
///   LRU eviction are O(log n) per removed entry — replacing the old
///   `min_by_key` full scan that ran once per evicted entry inside a
///   `while` loop (O(n·k)).
pub struct RecentPoolTracker {
    /// Pool address → expiration time
    pools: HashMap<String, Instant>,
    /// Expiration-ordered index: front is always the true oldest entry.
    /// The address is part of the key only to disambiguate equal instants.
    by_expiry: BTreeMap<(Instant, String), ()>,
    /// TTL for pool entries
    ttl: Duration,
    /// Maximum number of tracked pools (LRU eviction)
    max_size: usize,
}

impl RecentPoolTracker {
    /// Create a new tracker with specified TTL and max size.
    pub fn new(ttl_secs: u64, max_size: usize) -> Self {
        Self {
            pools: HashMap::with_capacity(max_size),
            by_expiry: BTreeMap::new(),
            ttl: Duration::from_secs(ttl_secs),
            max_size,
        }
    }

    /// Check if a pool is recently used (and not yet expired).
    pub fn is_recent(&self, pool_address: &str) -> bool {
        if let Some(&expires_at) = self.pools.get(pool_address) {
            if Instant::now() < expires_at {
                return true;
            }
        }
        false
    }

    /// Check if ANY pool in the list is recently used.
    /// Returns the first conflicting pool address if found.
    pub fn any_recent(&self, pool_addresses: &[String]) -> Option<String> {
        for addr in pool_addresses {
            if self.is_recent(addr) {
                return Some(addr.clone());
            }
        }
        None
    }

    /// Mark a pool as recently used (extends expiration if already present).
    pub fn mark_used(&mut self, pool_address: String) {
        self.insert_with_expiry(pool_address, Instant::now() + self.ttl);
        self.evict_if_needed();
    }

    /// Mark multiple pools as recently used.
    pub fn mark_many_used(&mut self, pool_addresses: Vec<String>) {
        let expires_at = Instant::now() + self.ttl;
        for addr in pool_addresses {
            self.insert_with_expiry(addr, expires_at);
        }
        self.evict_if_needed();
    }

    fn insert_with_expiry(&mut self, pool_address: String, expires_at: Instant) {
        // Refresh: drop the stale ordered key so a re-marked pool moves to
        // the back of the LRU order instead of being evicted early.
        if let Some(old) = self.pools.insert(pool_address.clone(), expires_at) {
            self.by_expiry.remove(&(old, pool_address.clone()));
        }
        self.by_expiry.insert((expires_at, pool_address), ());
    }

    /// Remove expired entries and enforce max size.
    fn evict_if_needed(&mut self) {
        let now = Instant::now();

        // Pop expired entries from the front of the ordered index.
        while let Some((&(expires_at, _), _)) = self.by_expiry.iter().next() {
            if expires_at > now {
                break;
            }
            let (_, addr) = self.by_expiry.pop_first().unwrap().0;
            self.pools.remove(&addr);
        }

        // LRU eviction: front of the ordered index is the oldest entry.
        while self.pools.len() > self.max_size {
            if let Some((_, addr)) = self.by_expiry.pop_first().map(|(k, _)| k) {
                self.pools.remove(&addr);
            } else {
                break;
            }
        }
    }

    /// Get count of currently tracked pools.
    pub fn len(&self) -> usize {
        self.pools.len()
    }

    /// Check if tracker is empty.
    pub fn is_empty(&self) -> bool {
        self.pools.is_empty()
    }

    /// Clear all entries.
    pub fn clear(&mut self) {
        self.pools.clear();
        self.by_expiry.clear();
    }
}

impl Default for RecentPoolTracker {
    fn default() -> Self {
        // Default: 30 second TTL, max 100 pools
        Self::new(30, 100)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;

    #[test]
    fn test_new_tracker_is_empty() {
        let tracker = RecentPoolTracker::new(30, 100);
        assert!(tracker.is_empty());
        assert_eq!(tracker.len(), 0);
    }

    #[test]
    fn test_mark_and_check_recent() {
        let mut tracker = RecentPoolTracker::new(30, 100);
        let pool = "pool123".to_string();

        assert!(!tracker.is_recent(&pool));
        tracker.mark_used(pool.clone());
        assert!(tracker.is_recent(&pool));
        assert_eq!(tracker.len(), 1);
    }

    #[test]
    fn test_any_recent_finds_conflict() {
        let mut tracker = RecentPoolTracker::new(30, 100);
        let pools = vec!["p1".to_string(), "p2".to_string(), "p3".to_string()];

        // Mark p2 as recent
        tracker.mark_used("p2".to_string());

        // Should find p2 as conflict
        let conflict = tracker.any_recent(&pools);
        assert_eq!(conflict, Some("p2".to_string()));
    }

    #[test]
    fn test_any_recent_no_conflict() {
        let tracker = RecentPoolTracker::new(30, 100);
        let pools = vec!["p1".to_string(), "p2".to_string()];

        let conflict = tracker.any_recent(&pools);
        assert_eq!(conflict, None);
    }

    #[test]
    fn test_expiration() {
        let mut tracker = RecentPoolTracker::new(1, 100); // 1 second TTL
        let pool = "pool123".to_string();

        tracker.mark_used(pool.clone());
        assert!(tracker.is_recent(&pool));

        // Wait for expiration
        thread::sleep(Duration::from_secs(2));
        assert!(!tracker.is_recent(&pool));
    }

    #[test]
    fn test_mark_many_used() {
        let mut tracker = RecentPoolTracker::new(30, 100);
        let pools = vec!["p1".to_string(), "p2".to_string(), "p3".to_string()];

        tracker.mark_many_used(pools);
        assert_eq!(tracker.len(), 3);
        assert!(tracker.is_recent("p1"));
        assert!(tracker.is_recent("p2"));
        assert!(tracker.is_recent("p3"));
    }

    #[test]
    fn test_max_size_eviction() {
        let mut tracker = RecentPoolTracker::new(30, 3); // Max 3 pools

        tracker.mark_used("p1".to_string());
        tracker.mark_used("p2".to_string());
        tracker.mark_used("p3".to_string());
        assert_eq!(tracker.len(), 3);

        // Adding p4 should evict the oldest
        tracker.mark_used("p4".to_string());
        assert_eq!(tracker.len(), 3);
    }

    #[test]
    fn test_lru_evicts_oldest_not_refreshed() {
        // #15: re-marking a pool must move it to the back of the LRU
        // order — the evicted entry is the true oldest expiry, not an
        // arbitrary/stale key.
        let mut tracker = RecentPoolTracker::new(30, 3);
        tracker.mark_used("p1".to_string());
        tracker.mark_used("p2".to_string());
        // Refresh p1 → p2 is now the oldest entry.
        tracker.mark_used("p1".to_string());
        tracker.mark_used("p3".to_string());
        assert_eq!(tracker.len(), 3);

        // p4 overflows capacity → evicts p2 (oldest), keeps refreshed p1.
        tracker.mark_used("p4".to_string());
        assert!(tracker.is_recent("p1"), "refreshed pool must survive eviction");
        assert!(!tracker.is_recent("p2"), "oldest pool must be evicted");
        assert!(tracker.is_recent("p3"));
        assert!(tracker.is_recent("p4"));
    }

    #[test]
    fn test_clear() {
        let mut tracker = RecentPoolTracker::new(30, 100);
        tracker.mark_used("p1".to_string());
        tracker.mark_used("p2".to_string());

        tracker.clear();
        assert!(tracker.is_empty());
        assert!(!tracker.is_recent("p1"));
        assert!(!tracker.is_recent("p2"));
    }

    #[test]
    fn test_default_constructor() {
        let tracker: RecentPoolTracker = Default::default();
        assert_eq!(tracker.max_size, 100);
        // TTL is 30 seconds by default
    }
}
