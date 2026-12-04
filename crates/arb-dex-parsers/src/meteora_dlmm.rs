//! Meteora DLMM parser (Bin-based liquidity, ~904 bytes).

use crate::helpers::*;
use crate::{ParsedPool, PoolType};

/// Anchor discriminator `sha256("account:LbPair")[0..8]` — the DLMM
/// program also owns bin arrays, positions, presets… Without this gate
/// their bytes were parsed as pools, yielding sysvar-looking "mints".
const LBPAIR_DISC: [u8; 8] = [0x21, 0x0b, 0x31, 0x62, 0xb5, 0x65, 0xb1, 0x0d];

pub fn parse(pubkey: &str, data: &[u8], slot: u64) -> Option<ParsedPool> {
    let now_ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .map(|d| d.as_secs() as i64);
    parse_at_timestamp(pubkey, data, slot, now_ts)
}

/// Parse `LbPair` with an explicit unix timestamp for Meteora DLMM time-dependent
/// `VariableParameters::update_references` fee decay (`Item 5`).
pub fn parse_at_timestamp(
    pubkey: &str,
    data: &[u8],
    slot: u64,
    now_ts: Option<i64>,
) -> Option<ParsedPool> {
    if data.len() < 232 || data[..8] != LBPAIR_DISC { return None; }

    // [AUDIT-FIX DLMM] active_id is REQUIRED for bin pricing — it picks
    // the active bin whose price is (1 + bin_step/10_000)^active_id.
    let active_id = read_i32_le(data, 76)?;
    let bin_step = read_u16_le(data, 80)?;
    let status = *data.get(82)?;
    // [FEE-AUDIT 2026-11-04 — D1 FIX] Meteora PairStatus: 0 = Enabled, 1 = Disabled.
    if status != 0 { return None; }

    // [AUDIT] LbPair real offsets (verified against dlmm program):
    // token_x_mint @ 88, token_y_mint @ 120, reserve_x @ 152, reserve_y @ 184.
    let mint_a = read_pubkey_bs58(data, 88)?;
    let mint_b = read_pubkey_bs58(data, 120)?;
    let vault_a = read_pubkey_bs58(data, 152)?;
    let vault_b = read_pubkey_bs58(data, 184)?;

    // [FEE-AUDIT 2026-11-04 + ITEM 5 TIME-DECAY FIX] Exact Meteora base + time-decayed
    // variable fee in `1e9` precision:
    //   base_fee_1e9 = base_factor(@8) * bin_step(@80) * 10 * 10^base_fee_power_factor(@34)
    //   update_references(now_ts): decays `volatility_reference` (@44) across
    //     `filter_period` (@10) and `decay_period` (@12) using `reduction_factor` (@14)
    //     when `last_update_timestamp` (@56) > 0, then computes active-bin `va`.
    //   var_fee_1e9  = ceil(variable_fee_control(@16) * (va * bin_step)^2 / 1e11)
    // Capped at MAX_FEE_RATE = 1e8 (10% = 100_000 ppm = 1_000 bps).
    let base_factor = read_u16_le(data, 8)?;
    let filter_period = read_u16_le(data, 10)?;
    let decay_period = read_u16_le(data, 12)?;
    let reduction_factor = read_u16_le(data, 14)?;
    let variable_fee_control = read_u32_le(data, 16)?;
    let max_volatility_accumulator = read_u32_le(data, 20)?;
    let power_factor = *data.get(34)?;
    let raw_va = read_u32_le(data, 40)?;
    let raw_vr = read_u32_le(data, 44)?;
    let raw_index_ref = read_i32_le(data, 48)?;
    let last_update_ts = read_u64_le(data, 56)? as i64;

    let effective_va = match now_ts.filter(|_| last_update_ts > 0) {
        Some(now) => {
            let elapsed = now.saturating_sub(last_update_ts).max(0);
            let (vr, index_ref) = if elapsed >= i64::from(filter_period) {
                let decayed_vr = if elapsed < i64::from(decay_period) {
                    ((u64::from(raw_va) * u64::from(reduction_factor)) / 10_000) as u32
                } else {
                    0
                };
                (decayed_vr, active_id)
            } else {
                (raw_vr, raw_index_ref)
            };
            let delta = (i64::from(index_ref) - i64::from(active_id)).unsigned_abs();
            let acc = u64::from(vr).saturating_add(delta.saturating_mul(10_000));
            if max_volatility_accumulator > 0 {
                acc.min(u64::from(max_volatility_accumulator)) as u32
            } else {
                acc as u32
            }
        }
        None => raw_va,
    };

    let mult = 10u128.checked_pow(u32::from(power_factor)).unwrap_or(u128::MAX);
    let base_fee_1e9 = (u128::from(base_factor) * u128::from(bin_step) * 10).saturating_mul(mult);
    let var_fee_1e9 = if variable_fee_control == 0 {
        0
    } else {
        let sq = (u128::from(effective_va) * u128::from(bin_step)).saturating_pow(2);
        u128::from(variable_fee_control)
            .saturating_mul(sq)
            .div_ceil(100_000_000_000)
    };
    let total_fee_1e9 = base_fee_1e9.saturating_add(var_fee_1e9).min(100_000_000);
    let fee_ppm = total_fee_1e9.div_ceil(1_000).clamp(1, 100_000) as u32;
    let fee_bps = fee_ppm.div_ceil(100).clamp(1, 1_000) as u16;

    Some(ParsedPool {
        pool_address: pubkey.to_string(),
        dex_name: "meteora_dlmm",
        token_a_mint: mint_a, token_b_mint: mint_b,
        reserve_a: 0, reserve_b: 0, // filled by vault tracker
        fee_rate_bps: fee_bps,
        fee_ppm,
        amm_config: None,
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

    #[test]
    fn test_parse_applies_base_fee_power_factor() {
        let mut data = vec![0u8; 300];
        data[..8].copy_from_slice(&LBPAIR_DISC);
        data[8..10].copy_from_slice(&10_000u16.to_le_bytes()); // base_factor = 10_000
        data[80..82].copy_from_slice(&10u16.to_le_bytes());    // bin_step = 10
        data[82] = 0;                                          // status = Enabled
        data[88..120].copy_from_slice(&[2u8; 32]);
        data[120..152].copy_from_slice(&[3u8; 32]);
        data[152..184].copy_from_slice(&[4u8; 32]);
        data[184..216].copy_from_slice(&[5u8; 32]);

        // power_factor = 0 -> 10_000 * 10 / 10_000 = 10 bps (0.1%)
        data[34] = 0;
        assert_eq!(parse("p", &data, 1).unwrap().fee_rate_bps, 10);

        // power_factor = 1 -> 10_000 * 10 * 10 / 10_000 = 100 bps (1.0%)
        data[34] = 1;
        assert_eq!(parse("p", &data, 1).unwrap().fee_rate_bps, 100);

        // power_factor = 2 -> 10_000 * 10 * 100 / 10_000 = 1_000 bps (10% cap)
        data[34] = 2;
        assert_eq!(parse("p", &data, 1).unwrap().fee_rate_bps, 1_000);
    }

    #[test]
    fn test_parse_decays_variable_fee_over_time() {
        let mut data = vec![0u8; 300];
        data[..8].copy_from_slice(&LBPAIR_DISC);
        data[8..10].copy_from_slice(&1_000u16.to_le_bytes());   // base_factor = 1_000 -> 2 bps with bin_step=20
        data[10..12].copy_from_slice(&30u16.to_le_bytes());     // filter_period = 30s
        data[12..14].copy_from_slice(&120u16.to_le_bytes());    // decay_period = 120s
        data[14..16].copy_from_slice(&5_000u16.to_le_bytes());  // reduction_factor = 50%
        data[16..20].copy_from_slice(&40_000u32.to_le_bytes()); // variable_fee_control = 40_000
        data[20..24].copy_from_slice(&350_000u32.to_le_bytes());// max_va = 350_000
        data[40..44].copy_from_slice(&200_000u32.to_le_bytes());// raw_va = 200_000
        data[44..48].copy_from_slice(&200_000u32.to_le_bytes());// raw_vr = 200_000
        data[48..52].copy_from_slice(&0i32.to_le_bytes());      // index_reference = 0
        data[56..64].copy_from_slice(&1_700_000_000u64.to_le_bytes()); // last_update_ts
        data[76..80].copy_from_slice(&0i32.to_le_bytes());      // active_id = 0
        data[80..82].copy_from_slice(&20u16.to_le_bytes());     // bin_step = 20
        data[82] = 0;
        data[88..120].copy_from_slice(&[2u8; 32]);
        data[120..152].copy_from_slice(&[3u8; 32]);
        data[152..184].copy_from_slice(&[4u8; 32]);
        data[184..216].copy_from_slice(&[5u8; 32]);

        let hot = parse_at_timestamp("p", &data, 1, Some(1_700_000_005)).unwrap();
        let mid = parse_at_timestamp("p", &data, 1, Some(1_700_000_060)).unwrap();
        let cool = parse_at_timestamp("p", &data, 1, Some(1_700_000_180)).unwrap();
        assert!(hot.fee_ppm > mid.fee_ppm && mid.fee_ppm > cool.fee_ppm);
        assert_eq!(cool.fee_ppm, 200); // pure 2 bps (200 ppm) base fee after decay_period
    }
}
