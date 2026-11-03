//! Orca Whirlpool parser (Concentrated Liquidity, 653 bytes).

use crate::helpers::*;
use crate::{ParsedPool, PoolType};

/// Anchor discriminator `sha256("account:Whirlpool")[0..8]` — verified
/// against the whirlpools program; rejects TickArray/Position/Config
/// accounts from the same owner filter.
const WHIRLPOOL_DISC: [u8; 8] = [0x3f, 0x95, 0xd1, 0x0c, 0xe1, 0x80, 0x63, 0x09];

pub fn parse(pubkey: &str, data: &[u8], slot: u64) -> Option<ParsedPool> {
    if data.len() < 229 || data[..8] != WHIRLPOOL_DISC { return None; }

    let fee_rate_raw = read_u16_le(data, 45)?;
    let fee_bps = fee_rate_raw / 100; // hundredths of a bip → bps

    let liquidity = read_u128_le(data, 49)?;
    let sqrt_price_x64 = read_u128_le(data, 65)?;

    let mint_a = read_pubkey_bs58(data, 101)?;
    let mint_b = read_pubkey_bs58(data, 133)?;
    let vault_a = read_pubkey_bs58(data, 165)?;
    let vault_b = read_pubkey_bs58(data, 197)?;

    if liquidity == 0 || sqrt_price_x64 == 0 { return None; }

    // B1: Approximate reserves for depth estimation only
    let sqrt_price = sqrt_price_x64 as f64 / (1u128 << 64) as f64;
    let approx_reserve_a = if sqrt_price > 1e-18 { (liquidity as f64 / sqrt_price) as u64 } else { 0 };
    let approx_reserve_b = (liquidity as f64 * sqrt_price) as u64;

    Some(ParsedPool {
        pool_address: pubkey.to_string(),
        dex_name: "orca_whirlpool",
        token_a_mint: mint_a, token_b_mint: mint_b,
        reserve_a: approx_reserve_a, reserve_b: approx_reserve_b,
        fee_rate_bps: fee_bps,
        pool_type: PoolType::ConcentratedLiq,
        vault_a: Some(vault_a), vault_b: Some(vault_b), slot,
        sqrt_price_x64: Some(sqrt_price_x64), // B1: real CLMM data
        liquidity: Some(liquidity),
        // [AUDIT #2] Whirlpool tick_spacing is at offset 41; tick
        // *data* arrives later via streamed tick-array accounts and is
        // attached to this `ClmmTickData` by `set_clmm_ticks`.
        clmm_tick_data: read_u16_le(data, 41).map(|tick_spacing| {
            crate::ClmmTickData { tick_spacing, ticks: Vec::new(), array_start: None }
        }),
        active_id: None, bin_step: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_too_short() {
        assert!(parse("p", &[0u8; 100], 0).is_none());
    }
}
