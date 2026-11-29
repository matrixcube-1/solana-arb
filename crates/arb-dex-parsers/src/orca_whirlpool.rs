//! Orca Whirlpool parser (Concentrated Liquidity, 653 bytes).

use crate::helpers::*;
use crate::{ParsedPool, PoolType};

/// Anchor discriminator `sha256("account:Whirlpool")[0..8]` — verified
/// against the whirlpools program; rejects TickArray/Position/Config
/// accounts from the same owner filter.
const WHIRLPOOL_DISC: [u8; 8] = [0x3f, 0x95, 0xd1, 0x0c, 0xe1, 0x80, 0x63, 0x09];

pub fn parse(pubkey: &str, data: &[u8], slot: u64) -> Option<ParsedPool> {
    if data.len() < 245 || data[..8] != WHIRLPOOL_DISC { return None; }

    let fee_rate_raw = read_u16_le(data, 45)?;
    let fee_bps = fee_rate_raw / 100; // hundredths of a bip → bps

    let liquidity = read_u128_le(data, 49)?;
    let sqrt_price_x64 = read_u128_le(data, 65)?;

    // [AUDIT-FIX WHIRLPOOL] The real Whirlpool layout INTERLEAVES mints
    // and vaults — mint_a@101, vault_a@133, fee_growth_a@165,
    // mint_b@181, vault_b@213 (verified on-chain: SOL/USDC whirlpool
    // HJPjo… reads So111…@101, EPjFWdd…@181, SPL token accounts at
    // 133/213). The previous contiguous read (mint_b@133) emitted the
    // *vault* token account as token_b_mint — 165-byte SPL accounts
    // flooded the decimals queue and could never resolve, keeping
    // every whirlpool un-normalised.
    let mint_a = read_pubkey_bs58(data, 101)?;
    let vault_a = read_pubkey_bs58(data, 133)?;
    let mint_b = read_pubkey_bs58(data, 181)?;
    let vault_b = read_pubkey_bs58(data, 213)?;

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
        // [AUDIT-4 P1.1] `fee_rate` on-chain is already in 1e-6 units —
        // keep full precision so sub-1bps pools aren't truncated to 0.
        fee_ppm: u32::from(fee_rate_raw),
        amm_config: None,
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

    /// [AUDIT-FIX WHIRLPOOL] The interleaved layout must map fields to
    /// their real offsets: mint_a@101, vault_a@133, mint_b@181,
    /// vault_b@213 — verified against the on-chain SOL/USDC pool.
    #[test]
    fn test_parse_interleaved_offsets() {
        let mut d = vec![0u8; 653];
        d[..8].copy_from_slice(&WHIRLPOOL_DISC);
        d[41..43].copy_from_slice(&64u16.to_le_bytes());       // tick_spacing
        d[45..47].copy_from_slice(&500u16.to_le_bytes());      // fee_rate → 5 bps
        d[49..65].copy_from_slice(&1_000_000u128.to_le_bytes()); // liquidity
        d[65..81].copy_from_slice(&(1u128 << 64).to_le_bytes());  // sqrt_price
        d[101..133].copy_from_slice(&[3u8; 32]);               // token_mint_a
        d[133..165].copy_from_slice(&[4u8; 32]);               // token_vault_a
        d[181..213].copy_from_slice(&[5u8; 32]);               // token_mint_b
        d[213..245].copy_from_slice(&[6u8; 32]);               // token_vault_b

        let p = parse("wp", &d, 0).expect("must parse");
        assert_eq!(p.token_a_mint, bs58::encode([3u8; 32]).into_string());
        assert_eq!(p.token_b_mint, bs58::encode([5u8; 32]).into_string());
        assert_eq!(p.vault_a.as_deref(), Some(bs58::encode([4u8; 32]).into_string().as_str()));
        assert_eq!(p.vault_b.as_deref(), Some(bs58::encode([6u8; 32]).into_string().as_str()));
        assert_eq!(p.fee_rate_bps, 5);
        assert_eq!(p.fee_ppm, 500);
    }

    /// [AUDIT-4 P1.1] `fee_rate` raw=50 (0.5 bps) truncated to 0 bps by
    /// `fee_rate_raw / 100` — the graph then dropped the pool as
    /// zero-fee. `fee_ppm` keeps full precision: 50 → 5e-5 as f64.
    #[test]
    fn sub_bps_fee_survives_in_fee_ppm() {
        let mut d = vec![0u8; 653];
        d[..8].copy_from_slice(&WHIRLPOOL_DISC);
        d[41..43].copy_from_slice(&64u16.to_le_bytes());
        d[45..47].copy_from_slice(&50u16.to_le_bytes()); // 0.5 bps
        d[49..65].copy_from_slice(&1_000_000u128.to_le_bytes());
        d[65..81].copy_from_slice(&(1u128 << 64).to_le_bytes());
        d[101..133].copy_from_slice(&[3u8; 32]);
        d[133..165].copy_from_slice(&[4u8; 32]);
        d[181..213].copy_from_slice(&[5u8; 32]);
        d[213..245].copy_from_slice(&[6u8; 32]);
        let p = parse("wp", &d, 0).expect("must parse");
        assert_eq!(p.fee_rate_bps, 0, "legacy bps field still truncates");
        assert_eq!(p.fee_ppm, 50);
        assert!(p.fee_ppm as f64 / 1e6 > 0.0);
    }
}
