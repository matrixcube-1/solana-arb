//! Meteora DLMM parser (Bin-based liquidity, ~904 bytes).

use crate::helpers::*;
use crate::{ParsedPool, PoolType};

/// Anchor discriminator `sha256("account:LbPair")[0..8]` — the DLMM
/// program also owns bin arrays, positions, presets… Without this gate
/// their bytes were parsed as pools, yielding sysvar-looking "mints".
const LBPAIR_DISC: [u8; 8] = [0x21, 0x0b, 0x31, 0x62, 0xb5, 0x65, 0xb1, 0x0d];

pub fn parse(pubkey: &str, data: &[u8], slot: u64) -> Option<ParsedPool> {
    if data.len() < 232 || data[..8] != LBPAIR_DISC { return None; }

    // [AUDIT-FIX DLMM] active_id is REQUIRED for bin pricing — it picks
    // the active bin whose price is (1 + bin_step/10_000)^active_id.
    // Previously read-and-discarded, which forced a constant-product
    // fallback on aggregate vault totals (wrong function shape AND a
    // wrong marginal price on asymmetric reserves).
    let active_id = read_i32_le(data, 76)?;
    let bin_step = read_u16_le(data, 80)?;
    let status = *data.get(82)?;
    // [FEE-AUDIT 2026-11-04 — D1 FIX] Meteora PairStatus: 0 = Enabled
    // ("0 as enabled for backward compatibility"), 1 = Disabled. The gate
    // was inverted: it rejected every enabled pool and only let disabled
    // (non-swappable) pools through.
    if status != 0 { return None; }

    // [AUDIT] LbPair real offsets (verified against dlmm program):
    // token_x_mint @ 88, token_y_mint @ 120, reserve_x @ 152,
    // reserve_y @ 184. The previous +16-shifted offsets (104/136/168/200)
    // read across field boundaries and produced garbage "111…" mints that
    // could never resolve decimals — every DLMM pool stayed raw.
    let mint_a = read_pubkey_bs58(data, 88)?;
    let mint_b = read_pubkey_bs58(data, 120)?;
    let vault_a = read_pubkey_bs58(data, 152)?;
    let vault_b = read_pubkey_bs58(data, 184)?;

    // [FEE-AUDIT 2026-11-04 — D2 FIX] Exact Meteora base fee:
    // base_fee_bps = base_factor * bin_step / 10_000. Verified on-chain
    // (LbPair BN7C…Gakf): base_factor@8=10000, bin_step@80=80 → 80 bps.
    // The old `bin_step` approximation coincides only when
    // base_factor==10000; a 20000-factor pool was undercharged 2×.
    // Variable fee (volatility-dependent) is NOT included — residual
    // undercharge on high-vol pools documented in FEE_AUDIT_MAPPING §5.
    let base_factor = read_u16_le(data, 8)?;
    let fee_bps = ((base_factor as u32 * bin_step as u32) / 10_000).clamp(1, 1000) as u16;

    Some(ParsedPool {
        pool_address: pubkey.to_string(),
        dex_name: "meteora_dlmm",
        token_a_mint: mint_a, token_b_mint: mint_b,
        reserve_a: 0, reserve_b: 0, // filled by vault tracker
        fee_rate_bps: fee_bps,
        pool_type: PoolType::BinLiquidity,
        vault_a: Some(vault_a), vault_b: Some(vault_b), slot,
        sqrt_price_x64: None, liquidity: None,
        clmm_tick_data: None,
        active_id: Some(active_id), bin_step: Some(bin_step),
        vault_deduct: (0, 0),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_disabled_pool() {
        let mut data = vec![1u8; 300];
        data[..8].copy_from_slice(&LBPAIR_DISC);
        data[82] = 1; // status disabled (Meteora PairStatus: 0=Enabled, 1=Disabled)
        assert!(parse("p", &data, 0).is_none());
    }

    #[test]
    fn test_parse_too_short() {
        assert!(parse("p", &[0u8; 50], 0).is_none());
    }
}
