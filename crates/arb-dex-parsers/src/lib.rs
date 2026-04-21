//! arb-dex-parsers — Binary account parsers for 7+ Solana DEX protocols.
//!
//! Source: V3 Implémentation en Rust.rs L10035-13071 (audité, 0 bug)
//!
//! Each DEX stores pool data differently on-chain. These parsers decode
//! the raw account bytes into a unified ParsedPool struct.
//!
//! Supported: Raydium V4, Raydium CLMM, Raydium CPMM, Orca Whirlpool,
//!            Meteora DLMM, Meteora Pools, PumpSwap + SPL Token vaults

pub mod helpers;
pub mod raydium_v4;
pub mod raydium_clmm;
pub mod orca_whirlpool;
pub mod meteora_dlmm;
pub mod pumpswap;
pub mod spl_token;

pub use helpers::{read_pubkey_bs58, read_u64_le, read_u128_le, read_u16_le, read_i32_le};

// ── Program IDs ──

pub const RAYDIUM_V4_PROGRAM: &str = "675kPX9MHTjS2zt1qfr1NYHuzeLXfQM9H24wFSUt1Mp8";
pub const RAYDIUM_CLMM_PROGRAM: &str = "CAMMCzo5YL8w4VFF8KVHrK22GGUsp5VTaW7grrKgrWqK";
pub const RAYDIUM_CPMM_PROGRAM: &str = "CPMMoo8L3F4NbTegBCKVNunggL7H1ZpdTHKxQB5qKP1C";
pub const ORCA_WHIRLPOOL_PROGRAM: &str = "whirLbMiicVdio4qvUfM5KAg6Ct8VwpYzGff3uctyCc";
pub const METEORA_DLMM_PROGRAM: &str = "LBUZKhRxPF3XUpBCjp4YzTKgLccjZhTSDM9YuVaPwxo";
pub const METEORA_POOLS_PROGRAM: &str = "Eo7WjKq67rjJQSZxS6z3YkapzY3eMj6Xy8X5EQVn5UaB";
pub const PUMPSWAP_PROGRAM: &str = "pAMMBay6oceH9fJKBRHGP5D4bD4sWpmSwMn52FMfXEA";
pub const SPL_TOKEN_PROGRAM: &str = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA";

// ── Pool types ──

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PoolType {
    ConstantProduct,
    ConcentratedLiq,
    BinLiquidity,
}

// ── Parsed pool ──

#[derive(Debug, Clone)]
pub struct ParsedPool {
    pub pool_address: String,
    pub dex_name: &'static str,
    pub token_a_mint: String,
    pub token_b_mint: String,
    pub reserve_a: u64,
    pub reserve_b: u64,
    pub fee_rate_bps: u16,
    pub pool_type: PoolType,
    pub vault_a: Option<String>,
    pub vault_b: Option<String>,
    pub slot: u64,
    pub sqrt_price_x64: Option<u128>, // B1: CLMM pools only (Q64.64 fixed-point)
    pub liquidity: Option<u128>,      // B1: CLMM pools only (active liquidity)
}

/// Route account data to the correct parser based on owner program ID.
pub fn parse_account(owner: &str, pubkey: &str, data: &[u8], slot: u64) -> Option<ParsedPool> {
    match owner {
        RAYDIUM_V4_PROGRAM => raydium_v4::parse(pubkey, data, slot),
        RAYDIUM_CLMM_PROGRAM | RAYDIUM_CPMM_PROGRAM => raydium_clmm::parse(pubkey, data, slot),
        ORCA_WHIRLPOOL_PROGRAM => orca_whirlpool::parse(pubkey, data, slot),
        METEORA_DLMM_PROGRAM | METEORA_POOLS_PROGRAM => meteora_dlmm::parse(pubkey, data, slot),
        PUMPSWAP_PROGRAM => pumpswap::parse(pubkey, data, slot),
        _ => None,
    }
}

/// All program IDs we subscribe to via Yellowstone.
pub fn all_program_ids() -> Vec<&'static str> {
    vec![
        RAYDIUM_V4_PROGRAM,
        RAYDIUM_CLMM_PROGRAM,
        RAYDIUM_CPMM_PROGRAM,
        ORCA_WHIRLPOOL_PROGRAM,
        METEORA_DLMM_PROGRAM,
        METEORA_POOLS_PROGRAM,
        PUMPSWAP_PROGRAM,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_program_ids_count() {
        assert_eq!(all_program_ids().len(), 7); // Including PumpSwap
    }

    #[test]
    fn test_parse_unknown_owner_returns_none() {
        assert!(parse_account("unknown_program", "pool1", &[0u8; 100], 0).is_none());
    }

    #[test]
    fn test_parse_too_short_data_returns_none() {
        assert!(parse_account(RAYDIUM_V4_PROGRAM, "pool1", &[0u8; 10], 0).is_none());
    }
}
