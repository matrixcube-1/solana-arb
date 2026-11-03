//! B5: VaultTracker — Track SPL Token vault balances for pools that don't embed reserves.
//!
//! Meteora DLMM (and some other DEXes) store reserves in separate SPL Token accounts.
//! The VaultTracker maintains a map of vault_address → balance, updated via gRPC
//! account subscriptions or periodic RPC polling.
//!
//! Used by SnapshotService to fill in reserve_a/reserve_b for DLMM pools.

use std::collections::HashMap;
use std::sync::{Arc, RwLock};
use tracing::info;

/// Thread-safe vault balance cache.
#[derive(Debug, Clone)]
pub struct VaultTracker {
    balances: Arc<RwLock<HashMap<String, u64>>>,
}

impl VaultTracker {
    pub fn new() -> Self {
        Self {
            balances: Arc::new(RwLock::new(HashMap::with_capacity(1024))),
        }
    }

    /// Update a vault balance (called from gRPC account subscription or RPC poll).
    pub fn update_balance(&self, vault_address: &str, balance: u64) {
        if let Ok(mut map) = self.balances.write() {
            map.insert(vault_address.to_string(), balance);
        }
    }

    /// Get a vault balance. Returns None if not tracked.
    pub fn get_balance(&self, vault_address: &str) -> Option<u64> {
        self.balances.read().ok()?.get(vault_address).copied()
    }

    /// Get reserve pair for a pool given its vault_a and vault_b addresses.
    pub fn get_reserves(&self, vault_a: &str, vault_b: &str) -> Option<(u64, u64)> {
        let ra = self.get_balance(vault_a)?;
        let rb = self.get_balance(vault_b)?;
        if ra > 0 && rb > 0 {
            Some((ra, rb))
        } else {
            None
        }
    }

    /// Number of tracked vaults.
    pub fn vault_count(&self) -> usize {
        self.balances.read().map(|m| m.len()).unwrap_or(0)
    }

    /// Register vault addresses to track (collected from parsed DLMM pools).
    /// Returns the list of unique vault addresses for gRPC subscription.
    pub fn register_vaults(&self, vaults: &[(String, String)]) -> Vec<String> {
        let mut all = Vec::with_capacity(vaults.len() * 2);
        if let Ok(mut map) = self.balances.write() {
            for (va, vb) in vaults {
                if !map.contains_key(va.as_str()) {
                    map.insert(va.clone(), 0);
                    all.push(va.clone());
                }
                if !map.contains_key(vb.as_str()) {
                    map.insert(vb.clone(), 0);
                    all.push(vb.clone());
                }
            }
        }
        if !all.is_empty() {
            info!("[VAULT] Registered {} new vaults ({} total)", all.len(), self.vault_count());
        }
        all
    }

    /// Process a raw SPL Token account update (from gRPC).
    /// Parses the balance from the account data and updates the cache.
    pub fn process_account_update(&self, pubkey: &str, data: &[u8]) {
        if let Some(balance) = arb_dex_parsers::spl_token::parse_balance(data) {
            self.update_balance(pubkey, balance);
        }
    }
}

impl Default for VaultTracker {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_vault_tracker_basic() {
        let vt = VaultTracker::new();
        vt.update_balance("vault_a", 1_000_000);
        vt.update_balance("vault_b", 5_000_000);
        assert_eq!(vt.get_balance("vault_a"), Some(1_000_000));
        assert_eq!(vt.get_balance("vault_b"), Some(5_000_000));
        assert_eq!(vt.get_balance("unknown"), None);
    }

    #[test]
    fn test_vault_reserves_pair() {
        let vt = VaultTracker::new();
        vt.update_balance("va", 100);
        vt.update_balance("vb", 200);
        let (ra, rb) = vt.get_reserves("va", "vb").unwrap();
        assert_eq!(ra, 100);
        assert_eq!(rb, 200);
    }

    #[test]
    fn test_vault_reserves_incomplete() {
        let vt = VaultTracker::new();
        vt.update_balance("va", 100);
        // vb not tracked
        assert!(vt.get_reserves("va", "vb").is_none());
    }

    #[test]
    fn test_register_vaults() {
        let vt = VaultTracker::new();
        let vaults = vec![
            ("v1".into(), "v2".into()),
            ("v3".into(), "v4".into()),
            ("v1".into(), "v5".into()), // v1 duplicate
        ];
        let new = vt.register_vaults(&vaults);
        assert_eq!(new.len(), 5); // v1,v2,v3,v4,v5 (v1 not duplicated)
        assert_eq!(vt.vault_count(), 5);
    }

    #[test]
    fn test_process_spl_token_account() {
        let vt = VaultTracker::new();
        // Build a valid SPL Token account with balance = 42
        let mut data = vec![0u8; 165];
        data[64..72].copy_from_slice(&42u64.to_le_bytes());
        data[108] = 1; // initialized
        vt.process_account_update("vault_x", &data);
        assert_eq!(vt.get_balance("vault_x"), Some(42));
    }

    #[test]
    fn test_thread_safety() {
        let vt = VaultTracker::new();
        let vt2 = vt.clone();
        let handle = std::thread::spawn(move || {
            vt2.update_balance("from_thread", 999);
        });
        handle.join().unwrap();
        assert_eq!(vt.get_balance("from_thread"), Some(999));
    }
}
