//! Snapshot Service — Transforms PoolUpdates into PoolReserves for the graph builder.
//!
//! G1: PoolUpdate (gRPC raw) → PoolReserves (graph-ready)
//! Manages token registry (mint → index, symbol) and non-blocking drain.

use crate::PoolReserves;
use arb_network::PoolUpdate;
use std::collections::HashMap;

/// Live market snapshot built from accumulated pool updates.
pub struct MarketSnapshot {
    pub tokens: Vec<String>,
    pub mints: Vec<String>,
    pub pools: HashMap<String, Vec<PoolReserves>>,
    pub sol_price_usd: f64,
    pub timestamp_ms: i64,
    pub slot: u64,
}

/// Service that accumulates PoolUpdates and produces MarketSnapshots.
pub struct SnapshotService {
    tokens: Vec<String>,
    mints: Vec<String>,
    mint_to_idx: HashMap<String, usize>,
    pools: HashMap<String, Vec<PoolReserves>>,
    /// [AUDIT #10] pool_address → (pair bucket key, index inside the
    /// bucket vec). `get_pool_reserves` was O(total pools) via
    /// `pools.values().flat_map(..).find(..)` — called once per candidate
    /// cycle in the hot loop (~800 pools × N cycles × 5 ticks/s). The
    /// index is maintained in `apply_update` so lookup is O(1).
    pool_index: HashMap<String, (String, usize)>,
    max_tokens: usize,
    sol_price_usd: f64,
    last_slot: u64,
}

impl SnapshotService {
    pub fn new(max_tokens: usize) -> Self {
        let mut s = Self {
            tokens: Vec::with_capacity(max_tokens),
            mints: Vec::with_capacity(max_tokens),
            mint_to_idx: HashMap::with_capacity(max_tokens),
            pools: HashMap::with_capacity(max_tokens * 2),
            pool_index: HashMap::with_capacity(max_tokens * 2),
            max_tokens,
            sol_price_usd: 0.0,
            last_slot: 0,
        };
        // Hub SOL always index 0
        s.get_or_create_index(arb_config::SOL_MINT, "SOL");
        // USDC always index 1
        s.get_or_create_index(arb_config::USDC_MINT, "USDC");
        s
    }

    pub fn set_sol_price(&mut self, price: f64) {
        self.sol_price_usd = price;
    }

    /// Get or create a token index. Returns None if max_tokens reached.
    pub fn get_or_create_index(&mut self, mint: &str, symbol: &str) -> Option<usize> {
        if let Some(&idx) = self.mint_to_idx.get(mint) {
            return Some(idx);
        }
        if self.tokens.len() >= self.max_tokens {
            return None;
        }
        let idx = self.tokens.len();
        self.tokens.push(symbol.to_string());
        self.mints.push(mint.to_string());
        self.mint_to_idx.insert(mint.to_string(), idx);
        Some(idx)
    }

    /// Drain all pending PoolUpdates from the receiver (non-blocking).
    pub fn drain_updates(&mut self, receiver: &tokio::sync::mpsc::Receiver<PoolUpdate>) {
        // Non-blocking drain via try_recv
        // Note: mpsc::Receiver requires &mut self, so caller must own it.
        // In practice, we use a pattern where main loop calls drain then build.
        // The actual drain happens in the main loop; here we accept pre-drained updates.
        let _ = receiver; // Placeholder — see apply_update below
    }

    /// Apply a single PoolUpdate to the internal state.
    pub fn apply_update(&mut self, update: &PoolUpdate) {
        if !update.is_valid() {
            return;
        }

        // Ensure both tokens are registered
        let sym_a = abbreviate_mint(&update.token_a_mint);
        let sym_b = abbreviate_mint(&update.token_b_mint);
        self.get_or_create_index(&update.token_a_mint, &sym_a);
        self.get_or_create_index(&update.token_b_mint, &sym_b);

        // Update slot tracking
        if update.slot > self.last_slot {
            self.last_slot = update.slot;
        }

        // Build pool key (sorted pair for dedup)
        let key = if update.token_a_mint < update.token_b_mint {
            format!("{}_{}", update.token_a_mint, update.token_b_mint)
        } else {
            format!("{}_{}", update.token_b_mint, update.token_a_mint)
        };

        let pool_math = match update.pool_type {
            1 => crate::PoolMathType::ConcentratedLiq,
            2 => crate::PoolMathType::BinLiquidity,
            _ => crate::PoolMathType::ConstantProduct,
        };
        let reserves = PoolReserves {
            pool_address: update.pool_address.clone(),
            dex: update.dex.clone(),
            token_a_mint: update.token_a_mint.clone(),
            token_b_mint: update.token_b_mint.clone(),
            reserve_a: update.reserve_a,
            reserve_b: update.reserve_b,
            fee_rate: update.fee_rate,
            liquidity_usd: 0.0,
            pool_math,
            sqrt_price_x64: update.sqrt_price_x64,
            liquidity: update.liquidity,
            // JX/M2c-hot-loop: persist program/vaults so callers can
            // build a `PoolInfo` later without re-parsing the account.
            pool_program: update.pool_program.clone(),
            vault_a: update.vault_a.clone(),
            vault_b: update.vault_b.clone(),
            clmm_tick_data: update.clmm_tick_data.clone(),
        };

        // Replace or insert pool (keep latest per pool_address within same pair)
        let pool_list = self.pools.entry(key.clone()).or_default();
        if let Some(pos) = pool_list.iter().position(|p| p.pool_address == reserves.pool_address) {
            pool_list[pos] = reserves;
            self.pool_index
                .insert(pool_list[pos].pool_address.clone(), (key, pos));
        } else {
            let pos = pool_list.len();
            self.pool_index
                .insert(reserves.pool_address.clone(), (key, pos));
            pool_list.push(reserves);
        }
    }

    /// Build a snapshot from current accumulated state.
    pub fn build_snapshot(&self) -> MarketSnapshot {
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default() // F17 FIX: no panic on clock issues
            .as_millis() as i64;

        MarketSnapshot {
            tokens: self.tokens.clone(),
            mints: self.mints.clone(),
            pools: self.pools.clone(),
            sol_price_usd: self.sol_price_usd,
            timestamp_ms: now_ms,
            slot: self.last_slot,
        }
    }

    pub fn token_count(&self) -> usize {
        self.tokens.len()
    }

    pub fn pool_count(&self) -> usize {
        self.pools.values().map(|v| v.len()).sum()
    }

    // M6 FIX: Direct reference accessors — avoids cloning pools every 200ms
    pub fn mints_ref(&self) -> &[String] {
        &self.mints
    }

    pub fn pools_ref(&self) -> &HashMap<String, Vec<PoolReserves>> {
        &self.pools
    }

    pub fn last_slot(&self) -> u64 {
        self.last_slot
    }

    /// JX/M2c-hot-loop: lookup a `PoolReserves` entry by `pool_address`.
    ///
    /// Returns the **first** match across all token-pair buckets, so the
    /// caller does not need to know which bucket key was used during
    /// `apply_update`. Returns `None` when the pool has not yet been
    /// observed, allowing the hot loop to gracefully fall back to the
    /// stub path for that candidate.
    ///
    /// Used by `src/main.rs` to convert a candidate cycle's pool
    /// addresses into the `PoolInfo` slice required by
    /// `account_resolver::resolve_cycle_accounts`.
    ///
    /// [AUDIT #10] O(1) via `pool_index` (was O(total pools) flat_map
    /// scan). Pools are never removed from a bucket, so the stored
    /// position stays valid for the service lifetime.
    pub fn get_pool_reserves(&self, pool_address: &str) -> Option<&PoolReserves> {
        let (key, pos) = self.pool_index.get(pool_address)?;
        self.pools.get(key)?.get(*pos)
    }
}

/// Abbreviate a mint address to a short symbol (first 4 + last 2 chars).
fn abbreviate_mint(mint: &str) -> String {
    if mint.len() <= 8 {
        mint.to_string()
    } else {
        format!("{}..{}", &mint[..4], &mint[mint.len()-2..])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_update(pool: &str, dex: &str, mint_a: &str, mint_b: &str, ra: u64, rb: u64) -> PoolUpdate {
        PoolUpdate {
            pool_address: pool.into(),
            dex: dex.into(),
            token_a_mint: mint_a.into(),
            token_b_mint: mint_b.into(),
            reserve_a: ra,
            reserve_b: rb,
            fee_rate: 0.003,
            slot: 100,
            timestamp_ms: 1000,
            sqrt_price_x64: None, liquidity: None, pool_type: 0,
            pool_program: String::new(), vault_a: None, vault_b: None, clmm_tick_data: None,
        }
    }

    fn make_update_full(
        pool: &str,
        dex: &str,
        mint_a: &str,
        mint_b: &str,
        program: &str,
        va: &str,
        vb: &str,
    ) -> PoolUpdate {
        PoolUpdate {
            pool_address: pool.into(),
            dex: dex.into(),
            token_a_mint: mint_a.into(),
            token_b_mint: mint_b.into(),
            reserve_a: 1000, reserve_b: 5000,
            fee_rate: 0.003,
            slot: 100, timestamp_ms: 1000,
            sqrt_price_x64: None, liquidity: None, pool_type: 0,
            pool_program: program.into(),
            vault_a: Some(va.into()),
            vault_b: Some(vb.into()),
            clmm_tick_data: None,
        }
    }

    #[test]
    fn test_snapshot_starts_with_hub_tokens() {
        let ss = SnapshotService::new(100);
        assert_eq!(ss.token_count(), 2); // SOL + USDC
        assert_eq!(&ss.mints[0], arb_config::SOL_MINT);
        assert_eq!(&ss.mints[1], arb_config::USDC_MINT);
    }

    #[test]
    fn test_apply_update_registers_tokens() {
        let mut ss = SnapshotService::new(100);
        ss.apply_update(&make_update("p1", "ray", "MINT_A", "MINT_B", 1000, 5000));
        assert_eq!(ss.token_count(), 4); // SOL, USDC, MINT_A, MINT_B
        assert_eq!(ss.pool_count(), 1);
    }

    #[test]
    fn test_apply_update_replaces_same_pool() {
        let mut ss = SnapshotService::new(100);
        ss.apply_update(&make_update("p1", "ray", "A", "B", 1000, 5000));
        ss.apply_update(&make_update("p1", "ray", "A", "B", 2000, 8000));
        assert_eq!(ss.pool_count(), 1); // Same pool_address → replaced
    }

    #[test]
    fn test_apply_update_keeps_different_pools() {
        let mut ss = SnapshotService::new(100);
        ss.apply_update(&make_update("p1", "ray", "A", "B", 1000, 5000));
        ss.apply_update(&make_update("p2", "orca", "A", "B", 2000, 8000));
        assert_eq!(ss.pool_count(), 2); // Different pool_address → both kept
    }

    #[test]
    fn test_max_tokens_enforced() {
        let mut ss = SnapshotService::new(4); // SOL + USDC + 2 more = full
        ss.apply_update(&make_update("p1", "ray", "T1", "T2", 1000, 5000));
        assert_eq!(ss.token_count(), 4); // SOL, USDC, T1, T2
        ss.apply_update(&make_update("p2", "ray", "T3", "T4", 1000, 5000));
        // T3 and T4 should be rejected (max 4 tokens)
        assert_eq!(ss.token_count(), 4);
    }

    #[test]
    fn test_invalid_update_ignored() {
        let mut ss = SnapshotService::new(100);
        let mut bad = make_update("p1", "ray", "A", "B", 0, 5000);
        bad.reserve_a = 0; // invalid
        ss.apply_update(&bad);
        assert_eq!(ss.pool_count(), 0);
    }

    #[test]
    fn test_build_snapshot_contains_all() {
        let mut ss = SnapshotService::new(100);
        ss.set_sol_price(150.0);
        ss.apply_update(&make_update("p1", "ray", "A", "B", 1000, 5000));
        let snap = ss.build_snapshot();
        assert_eq!(snap.tokens.len(), 4);
        assert_eq!(snap.mints.len(), 4);
        assert!(!snap.pools.is_empty());
        assert_eq!(snap.sol_price_usd, 150.0);
    }

    #[test]
    fn test_get_pool_reserves_returns_none_when_unknown() {
        let ss = SnapshotService::new(100);
        assert!(ss.get_pool_reserves("missing_pool_addr").is_none());
    }

    #[test]
    fn test_get_pool_reserves_returns_persisted_program_and_vaults() {
        let mut ss = SnapshotService::new(100);
        ss.apply_update(&make_update_full(
            "pool_addr_1", "raydium_v4", "MINT_A", "MINT_B",
            "675kPX9MHTjS2zt1qfr1NYHuzeLXfQM9H24wFSUt1Mp8",
            "vault_A_addr", "vault_B_addr",
        ));
        let pr = ss.get_pool_reserves("pool_addr_1").expect("persisted");
        assert_eq!(pr.pool_program, "675kPX9MHTjS2zt1qfr1NYHuzeLXfQM9H24wFSUt1Mp8");
        assert_eq!(pr.vault_a.as_deref(), Some("vault_A_addr"));
        assert_eq!(pr.vault_b.as_deref(), Some("vault_B_addr"));
    }

    #[test]
    fn test_get_pool_reserves_finds_across_buckets() {
        let mut ss = SnapshotService::new(100);
        ss.apply_update(&make_update_full(
            "pA", "raydium_v4", "M1", "M2", "prog1", "vA", "vB",
        ));
        ss.apply_update(&make_update_full(
            "pB", "orca_whirlpool", "M3", "M4", "prog2", "vC", "vD",
        ));
        // Pools live in two distinct buckets — getter must find both.
        assert_eq!(ss.get_pool_reserves("pA").map(|p| p.dex.as_str()), Some("raydium_v4"));
        assert_eq!(ss.get_pool_reserves("pB").map(|p| p.dex.as_str()), Some("orca_whirlpool"));
    }

    #[test]
    fn test_get_pool_reserves_returns_latest_after_replace() {
        // AUDIT #10: the O(1) index must point at the *updated* entry,
        // not a stale position.
        let mut ss = SnapshotService::new(100);
        ss.apply_update(&make_update("p1", "ray", "A", "B", 1000, 5000));
        ss.apply_update(&make_update("p1", "ray", "A", "B", 2000, 8000));
        let pr = ss.get_pool_reserves("p1").expect("indexed");
        assert_eq!(pr.reserve_a, 2000);
        assert_eq!(pr.reserve_b, 8000);
    }

    #[test]
    fn test_slot_tracking() {
        let mut ss = SnapshotService::new(100);
        let mut u1 = make_update("p1", "ray", "A", "B", 1000, 5000);
        u1.slot = 50;
        ss.apply_update(&u1);
        let mut u2 = make_update("p2", "ray", "C", "D", 2000, 8000);
        u2.slot = 100;
        ss.apply_update(&u2);
        assert_eq!(ss.build_snapshot().slot, 100);
    }
}
