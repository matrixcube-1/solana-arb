//! PoolUpdate — Raw data received from Yellowstone gRPC stream.

#[derive(Debug, Clone)]
pub struct PoolUpdate {
    pub pool_address: String,
    pub dex: String,
    pub token_a_mint: String,
    pub token_b_mint: String,
    pub reserve_a: u64,
    pub reserve_b: u64,
    pub fee_rate: f64,
    pub slot: u64,
    pub timestamp_ms: i64,
    pub sqrt_price_x64: Option<u128>, // B1: CLMM only
    pub liquidity: Option<u128>,      // B1: CLMM only
    pub pool_type: u8,                // B1: 0=CPMM, 1=CLMM, 2=DLMM
    /// JX/M2c-hot-loop: owner program of the pool account (e.g.
    /// RAYDIUM_V4_PROGRAM, ORCA_WHIRLPOOL_PROGRAM). Empty string when
    /// unknown (e.g. legacy test fixtures or stub paths).
    pub pool_program: String,
    /// JX/M2c-hot-loop: pool source vault for token_a, propagated from
    /// `ParsedPool::vault_a`. `None` when the parser has not surfaced it
    /// (e.g. CLMM/DLMM where vaults are derived elsewhere).
    pub vault_a: Option<String>,
    /// JX/M2c-hot-loop: pool destination vault for token_b. Same
    /// semantics as `vault_a`.
    pub vault_b: Option<String>,
    /// [AUDIT #2] Initialized ticks for CLMM multi-range swap math.
    /// `None` or empty `ticks` → single-range fallback.
    pub clmm_tick_data: Option<arb_dex_parsers::ClmmTickData>,
    /// [AUDIT-FIX DLMM] Active bin id + step from the LbPair account —
    /// required for bin-price DLMM edge math. `None` for non-DLMM pools.
    pub active_id: Option<i32>,
    pub bin_step: Option<u16>,
    /// [V4-FIX] Subtract from raw vault balances to get swap reserves
    /// (Raydium V4: `need_take_pnl_coin/pc`). `(0, 0)` elsewhere.
    pub vault_deduct: (u64, u64),
    /// [AUDIT-4 P1.1b] `amm_config` key of a CPMM/CLMM pool, propagated
    /// from `ParsedPool::amm_config`. `None` elsewhere.
    pub amm_config: Option<String>,
    /// [AUDIT-4 P1.1b] `Some(ppm)` turns this update into an
    /// **AmmConfig-fee envelope**: `pool_address` then carries the
    /// *config* account key and the snapshot routes it to
    /// `apply_amm_config_fee` instead of the pool path — the same
    /// envelope trick as `clmm_tick_data.array_start` tick arrays.
    pub amm_config_fee_ppm: Option<u32>,
}

impl PoolUpdate {
    pub fn is_valid(&self) -> bool {
        let has_reserves = self.reserve_a > 0 && self.reserve_b > 0;
        let has_clmm_data = self.liquidity.map_or(false, |l| l > 0);
        (has_reserves || has_clmm_data) && self.fee_rate >= 0.0 && self.fee_rate < 1.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_pool_update_valid() {
        let pu = PoolUpdate {
            pool_address: "abc".into(),
            dex: "raydium".into(),
            token_a_mint: "SOL".into(),
            token_b_mint: "USDC".into(),
            reserve_a: 1000,
            reserve_b: 50000,
            fee_rate: 0.003,
            slot: 100,
            timestamp_ms: 1000,
            sqrt_price_x64: None, liquidity: None, pool_type: 0,
            pool_program: String::new(), vault_a: None, vault_b: None, clmm_tick_data: None,
            active_id: None, bin_step: None,
            vault_deduct: (0, 0),
            amm_config: None,
            amm_config_fee_ppm: None,
        };
        assert!(pu.is_valid());
    }

    #[test]
    fn test_pool_update_zero_reserves_invalid() {
        let pu = PoolUpdate {
            pool_address: "abc".into(),
            dex: "orca".into(),
            token_a_mint: "A".into(),
            token_b_mint: "B".into(),
            reserve_a: 0,
            reserve_b: 50000,
            fee_rate: 0.003,
            slot: 100,
            timestamp_ms: 1000,
            sqrt_price_x64: None, liquidity: None, pool_type: 0,
            pool_program: String::new(), vault_a: None, vault_b: None, clmm_tick_data: None,
            active_id: None, bin_step: None,
            vault_deduct: (0, 0),
            amm_config: None,
            amm_config_fee_ppm: None,
        };
        assert!(!pu.is_valid());
    }
}
