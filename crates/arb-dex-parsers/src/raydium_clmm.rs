//! Raydium CLMM parser (Concentrated Liquidity, ~1544 bytes).

use crate::helpers::*;
use crate::{ParsedPool, PoolType};

/// Anchor discriminator `sha256("account:PoolState")[0..8]` — the CLMM
/// program also owns TickArrayState (7244B+), AmmConfig, positions…
/// without this gate a tick array could be parsed as a pool.
const POOL_STATE_DISC: [u8; 8] = [0xf7, 0xed, 0xe3, 0xf5, 0xd7, 0xc3, 0xde, 0x46];

/// `PoolState.status` (@389): bit 4 (`PoolStatusBitIndex::Swap`) = 1 means swaps disabled.
const STATUS_SWAP_DISABLED_BIT: u8 = 1 << 4;

pub fn parse(pubkey: &str, data: &[u8], slot: u64) -> Option<ParsedPool> {
    if data.len() < 390 || data[..8] != POOL_STATE_DISC { return None; }
    if data[389] & STATUS_SWAP_DISABLED_BIT != 0 { return None; }

    let mint_a = read_pubkey_bs58(data, 73)?;
    let mint_b = read_pubkey_bs58(data, 105)?;
    let vault_a = read_pubkey_bs58(data, 137)?;
    let vault_b = read_pubkey_bs58(data, 169)?;

    let tick_spacing = read_u16_le(data, 235)?;
    let liquidity = read_u128_le(data, 237)?;
    let sqrt_price_x64 = read_u128_le(data, 253)?;

    if liquidity == 0 || sqrt_price_x64 == 0 { return None; }

    // B1: Approximate reserves for depth estimation only.
    // Real swap output uses clmm_math with sqrt_price + liquidity.
    let sqrt_price = sqrt_price_x64 as f64 / (1u128 << 64) as f64;
    let approx_reserve_a = if sqrt_price > 1e-18 { (liquidity as f64 / sqrt_price) as u64 } else { 0 };
    let approx_reserve_b = (liquidity as f64 * sqrt_price) as u64;

    let fee_bps = match tick_spacing {
        1 => 1, 10 => 5, 60 => 25, 120 => 100, _ => 25,
    };

    Some(ParsedPool {
        pool_address: pubkey.to_string(),
        dex_name: "raydium_clmm",
        token_a_mint: mint_a, token_b_mint: mint_b,
        reserve_a: approx_reserve_a, reserve_b: approx_reserve_b,
        fee_rate_bps: fee_bps,
        // [AUDIT-4 P1.1] heuristic tick_spacing→bps table kept for
        // `fee_rate_bps` compat; ppm carries the same heuristic until
        // the real AmmConfig `trade_fee_rate` lands.
        fee_ppm: u32::from(fee_bps) * 100,
        // [AUDIT-4 P1.1b] amm_config @9 (CLMM PoolState: disc 8 + bump 1).
        amm_config: read_pubkey_bs58(data, 9),
        pool_type: PoolType::ConcentratedLiq,
        vault_a: Some(vault_a), vault_b: Some(vault_b), slot,
        sqrt_price_x64: Some(sqrt_price_x64), // B1: real CLMM data
        liquidity: Some(liquidity),
        // [AUDIT #2] tick_spacing is real; `ticks` stays empty until
        // tick-array accounts are subscribed (Sprint 7). Empty ticks =
        // single-range fallback in clmm_math.
        clmm_tick_data: Some(crate::ClmmTickData {
            tick_spacing,
            ticks: Vec::new(),
            array_start: None,
        }),
        active_id: None, bin_step: None,
        vault_deduct: (0, 0),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_too_short() {
        assert!(parse("p", &[0u8; 100], 0).is_none());
    }

    #[test]
    fn test_parse_zero_liquidity() {
        let mut data = vec![1u8; 400];
        data[..8].copy_from_slice(&POOL_STATE_DISC);
        data[237..253].copy_from_slice(&0u128.to_le_bytes()); // liquidity = 0
        assert!(parse("p", &data, 0).is_none());
    }

    #[test]
    fn test_rejects_swap_disabled_status_bit() {
        let mut data = vec![0u8; 400];
        data[..8].copy_from_slice(&POOL_STATE_DISC);
        data[73..105].copy_from_slice(&[2u8; 32]);
        data[105..137].copy_from_slice(&[3u8; 32]);
        data[137..169].copy_from_slice(&[4u8; 32]);
        data[169..201].copy_from_slice(&[5u8; 32]);
        data[235..237].copy_from_slice(&60u16.to_le_bytes());
        data[237..253].copy_from_slice(&1_000_000u128.to_le_bytes());
        data[253..269].copy_from_slice(&(1u128 << 64).to_le_bytes());
        // Bit 0..3 set (position ops disabled) but Swap bit 4 == 0 -> still swappable!
        data[389] = 0b0000_1111;
        assert!(parse("p", &data, 1).is_some());
        // Bit 4 set -> swaps disabled -> rejected!
        data[389] = 1 << 4;
        assert!(parse("p", &data, 1).is_none());
    }
}
