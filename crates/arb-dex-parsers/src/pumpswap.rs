//! PumpSwap DEX Parser (Constant Product AMM for Pump.fun migration).
//!
//! Pump.fun tokens migrate to PumpSwap for permanent trading.
//! Program ID: pAMMBay6oceH9fJKBRHGP5D4bD4sWpmSwMn52FMfXEA
//!
//! [AUDIT] Real `Pool` layout (verified against the AMM program; the
//! previous "AV1080p-analysis" offsets read the discriminator as a u64
//! `status` and pulled mints from offsets 224/256 — mid-struct garbage
//! that surfaced as unresolvable "111…" mints live):
//!   0   8   discriminator        107 32  lp_mint
//!   8   1   pool_bump            139 32  pool_base_token_account (vault A)
//!   9   2   index                171 32  pool_quote_token_account (vault B)
//!   11  32  creator              203 8   lp_supply
//!   43  32  base_mint (token)    211 32  coin_creator (newer; tail varies 244-643B)
//!   75  32  quote_mint (WSOL)
//!
//! Reserves are NOT in the pool account — they live in the vault token
//! accounts. Emitted as 0/0 + vault addresses: the VaultTracker bridge
//! materialises the pool once both vault balances stream in.

use crate::helpers::*;
use crate::{ParsedPool, PoolType};

/// Smallest observed layout covers lp_supply; larger variants share the
/// same head fields.
pub const MIN_LEN: usize = 211;
const PUMPSWAP_PROGRAM: &str = "pAMMBay6oceH9fJKBRHGP5D4bD4sWpmSwMn52FMfXEA";
/// Pump.fun AMM taker fee: 0.25%.
const FEE_BPS: u16 = 25;
/// Anchor discriminator `sha256("account:Pool")[0..8]` — the AMM program
/// also owns config/fee accounts; without this gate their fields were
/// read as mints (live "111…" sysvar-looking mints).
pub const POOL_DISC: [u8; 8] = [0xf1, 0x9a, 0x6d, 0x04, 0x11, 0xb1, 0x6d, 0xbc];

/// Parse a PumpSwap `Pool` account.
pub fn parse(pubkey: &str, data: &[u8], slot: u64) -> Option<ParsedPool> {
    if data.len() < MIN_LEN || data[..8] != POOL_DISC {
        return None;
    }

    let mint_a = read_pubkey_bs58(data, 43)?;
    let mint_b = read_pubkey_bs58(data, 75)?;
    let vault_a = read_pubkey_bs58(data, 139)?;
    let vault_b = read_pubkey_bs58(data, 171)?;
    let lp_supply = read_u64_le(data, 203)?;

    // An unfunded/dead pool has lp_supply == 0 — nothing to arbitrate.
    if lp_supply == 0 {
        return None;
    }

    Some(ParsedPool {
        pool_address: pubkey.to_string(),
        dex_name: "pumpswap",
        token_a_mint: mint_a,
        token_b_mint: mint_b,
        reserve_a: 0,
        reserve_b: 0, // filled by vault tracker
        fee_rate_bps: FEE_BPS,
        fee_ppm: u32::from(FEE_BPS) * 100,
        amm_config: None,
        pool_type: PoolType::ConstantProduct,
        vault_a: Some(vault_a),
        vault_b: Some(vault_b),
        slot,
        sqrt_price_x64: None,
        liquidity: None,
        clmm_tick_data: None,
        active_id: None, bin_step: None,
        vault_deduct: (0, 0),
    })
}

/// Get PumpSwap program ID for gRPC subscription filtering.
pub fn program_id() -> &'static str {
    PUMPSWAP_PROGRAM
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Real-layout fixture: fields written at their on-chain offsets.
    fn make_pumpswap_data() -> Vec<u8> {
        let mut data = vec![0u8; 300];
        data[0..8].copy_from_slice(&POOL_DISC); // real anchor discriminator
        data[8] = 255; // pool_bump
        data[9..11].copy_from_slice(&7u16.to_le_bytes()); // index
        for i in 11..43 {
            data[i] = 9; // creator
        }
        for i in 43..75 {
            data[i] = 3; // base_mint
        }
        for i in 75..107 {
            data[i] = 4; // quote_mint
        }
        for i in 139..171 {
            data[i] = 5; // vault A
        }
        for i in 171..203 {
            data[i] = 6; // vault B
        }
        data[203..211].copy_from_slice(&1_000_000u64.to_le_bytes()); // lp_supply
        data
    }

    #[test]
    fn test_parse_real_layout() {
        let data = make_pumpswap_data();
        let pool = parse("pool1", &data, 100).unwrap();
        assert_eq!(pool.dex_name, "pumpswap");
        assert_eq!(pool.fee_rate_bps, 25);
        assert_eq!(pool.pool_type, PoolType::ConstantProduct);
        // Mints come from the real offsets — base58 of the fixture bytes.
        assert_eq!(pool.token_a_mint, bs58::encode([3u8; 32]).into_string());
        assert_eq!(pool.token_b_mint, bs58::encode([4u8; 32]).into_string());
        // Reserves are vault-tracked: emitted 0/0 with vault addresses.
        assert_eq!((pool.reserve_a, pool.reserve_b), (0, 0));
        assert_eq!(
            pool.vault_a.as_deref(),
            Some(bs58::encode([5u8; 32]).into_string().as_str())
        );
    }

    #[test]
    fn test_parse_dead_pool_rejected() {
        let mut data = make_pumpswap_data();
        data[203..211].copy_from_slice(&0u64.to_le_bytes()); // lp_supply = 0
        assert!(parse("pool1", &data, 0).is_none());
    }

    #[test]
    fn test_parse_too_short() {
        assert!(parse("pool1", &[0u8; 100], 0).is_none());
    }

    #[test]
    fn test_program_id_constant() {
        assert_eq!(program_id(), "pAMMBay6oceH9fJKBRHGP5D4bD4sWpmSwMn52FMfXEA");
        assert_eq!(program_id().len(), 43);
    }
}
