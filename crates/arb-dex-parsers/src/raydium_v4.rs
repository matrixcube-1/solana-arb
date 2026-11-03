//! Raydium V4 AMM parser (Constant Product, 752 bytes).
//! Layout: see V3 L10322-10460

use crate::helpers::*;
use crate::{ParsedPool, PoolType};

const MIN_LEN: usize = 680;

pub fn parse(pubkey: &str, data: &[u8], slot: u64) -> Option<ParsedPool> {
    if data.len() < MIN_LEN { return None; }

    let status = read_u64_le(data, 0)?;
    if status != 1 && status != 6 { return None; }

    let state = read_u64_le(data, 48)?;
    if state == 0 { return None; }

    let fee_num = read_u64_le(data, 144)? as f64;
    let fee_den = read_u64_le(data, 152)? as f64;
    let fee_bps = if fee_den > 0.0 { ((fee_num / fee_den) * 10_000.0) as u16 } else { 25 };

    let vault_a = read_pubkey_bs58(data, 336)?;
    let vault_b = read_pubkey_bs58(data, 368)?;
    let mint_a = read_pubkey_bs58(data, 400)?;
    let mint_b = read_pubkey_bs58(data, 432)?;

    let deposit_coin = read_u128_le(data, 240)? as u64;
    let deposit_pc = read_u128_le(data, 224)? as u64;
    let need_take_coin = read_u64_le(data, 192)?;
    let need_take_pc = read_u64_le(data, 200)?;

    let reserve_a = if deposit_coin > 0 { deposit_coin } else { need_take_coin };
    let reserve_b = if deposit_pc > 0 { deposit_pc } else { need_take_pc };

    Some(ParsedPool {
        pool_address: pubkey.to_string(),
        dex_name: "raydium_v4",
        token_a_mint: mint_a,
        token_b_mint: mint_b,
        reserve_a,
        reserve_b,
        fee_rate_bps: fee_bps,
        pool_type: PoolType::ConstantProduct,
        vault_a: Some(vault_a),
        vault_b: Some(vault_b),
        slot,
        sqrt_price_x64: None,
        clmm_tick_data: None,
        liquidity: None,
        active_id: None, bin_step: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_raydium_data() -> Vec<u8> {
        let mut data = vec![0u8; 752];
        data[0..8].copy_from_slice(&1u64.to_le_bytes()); // status = 1
        data[48..56].copy_from_slice(&1u64.to_le_bytes()); // state = 1
        data[144..152].copy_from_slice(&25u64.to_le_bytes()); // fee_num
        data[152..160].copy_from_slice(&10000u64.to_le_bytes()); // fee_den
        data[192..200].copy_from_slice(&1000u64.to_le_bytes()); // need_take_coin
        data[200..208].copy_from_slice(&50000u64.to_le_bytes()); // need_take_pc
        // Fill mint/vault areas with non-zero data
        for i in 336..464 { data[i] = ((i % 32) + 1) as u8; }
        data
    }

    #[test]
    fn test_parse_valid() {
        let data = make_raydium_data();
        let pool = parse("pool1", &data, 100).unwrap();
        assert_eq!(pool.dex_name, "raydium_v4");
        assert_eq!(pool.fee_rate_bps, 25);
        assert_eq!(pool.reserve_a, 1000);
        assert_eq!(pool.reserve_b, 50000);
        assert_eq!(pool.pool_type, PoolType::ConstantProduct);
        assert!(pool.vault_a.is_some());
    }

    #[test]
    fn test_parse_uninitialized() {
        let mut data = make_raydium_data();
        data[48..56].copy_from_slice(&0u64.to_le_bytes()); // state = 0
        assert!(parse("pool1", &data, 0).is_none());
    }

    #[test]
    fn test_parse_too_short() {
        assert!(parse("pool1", &[0u8; 100], 0).is_none());
    }
}
