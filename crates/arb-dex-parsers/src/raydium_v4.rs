//! Raydium AMM V4 parser (Constant Product, `AmmInfo`, 752 bytes).
//!
//! [V4-FIX 2026-11-06] Offsets verified against the official program
//! layout — `raydium-io/raydium-amm` `program/src/state.rs` (`AmmInfo`,
//! `Fees`, `StateData`, all `#[repr(C, packed)]`, little-endian):
//!
//! ```text
//!   0 status u64            48 state u64
//!  32 coin_decimals u64     40 pc_decimals u64
//! 128 Fees: min_separate_num/den @128/136, trade_fee_num/den @144/152,
//!           pnl_num/den @160/168, swap_fee_num/den @176/184
//! 192 StateData: need_take_pnl_coin @192, need_take_pnl_pc @200,
//!           total_pnl_pc @208, total_pnl_coin @216, pool_open_time @224,
//!           padding[2] @232/240, orderbook_to_init_time @248, …
//! 336 coin_vault  368 pc_vault  400 coin_vault_mint  432 pc_vault_mint
//! ```
//!
//! **Reserves are NOT in this account.** The previous parser read
//! `u128 @240` / `u128 @224` as "deposits" — those bytes are
//! `padding[1] | orderbook_to_init_time` and `pool_open_time | padding[0]`,
//! i.e. a timestamp and padding, with a fallback to `need_take_pnl_*`.
//! The program prices swaps on `vault.amount − need_take_pnl`
//! (`calc_total_without_take_pnl_no_orderbook`), so the parser now emits
//! reserves `0/0` + both vault addresses + `vault_deduct =
//! (need_take_pnl_coin, need_take_pnl_pc)`. The snapshot always routes such
//! pools through the vault tracker (subscribe both vaults, reprice on every
//! vault update, saturating-subtract the deduction).
//!
//! Fee = `swap_fee_numerator / swap_fee_denominator` (the fee charged by
//! `swap_base_in/out`), not `trade_fee` and not a constant. Corrupt fee
//! fields fail closed (`None`).

use crate::helpers::*;
use crate::{ParsedPool, PoolType};

/// `size_of::<AmmInfo>()` in the official program.
pub const AMM_INFO_LEN: usize = 752;

pub const OFF_STATUS: usize = 0;
pub const OFF_STATE: usize = 48;
pub const OFF_TRADE_FEE_NUM: usize = 144;
pub const OFF_TRADE_FEE_DEN: usize = 152;
pub const OFF_SWAP_FEE_NUM: usize = 176;
pub const OFF_SWAP_FEE_DEN: usize = 184;
pub const OFF_NEED_TAKE_PNL_COIN: usize = 192;
pub const OFF_NEED_TAKE_PNL_PC: usize = 200;
pub const OFF_POOL_OPEN_TIME: usize = 224;
pub const OFF_COIN_VAULT: usize = 336;
pub const OFF_PC_VAULT: usize = 368;
pub const OFF_COIN_MINT: usize = 400;
pub const OFF_PC_MINT: usize = 432;

/// Swap fee in basis points, rounded to nearest; `None` when the fraction
/// is invalid (`den == 0` or `num >= den`, the program's own
/// `validate_fraction` rule).
pub fn swap_fee_bps(num: u64, den: u64) -> Option<u16> {
    if den == 0 || num >= den {
        return None;
    }
    let bps = (num as u128 * 10_000 + den as u128 / 2) / den as u128;
    u16::try_from(bps).ok()
}

pub fn parse(pubkey: &str, data: &[u8], slot: u64) -> Option<ParsedPool> {
    if data.len() < AMM_INFO_LEN { return None; }

    let status = read_u64_le(data, OFF_STATUS)?;
    if status != 1 && status != 6 { return None; }

    let state = read_u64_le(data, OFF_STATE)?;
    if state == 0 { return None; }

    let fee_bps = swap_fee_bps(
        read_u64_le(data, OFF_SWAP_FEE_NUM)?,
        read_u64_le(data, OFF_SWAP_FEE_DEN)?,
    )?;

    let vault_a = read_pubkey_bs58(data, OFF_COIN_VAULT)?;
    let vault_b = read_pubkey_bs58(data, OFF_PC_VAULT)?;
    let mint_a = read_pubkey_bs58(data, OFF_COIN_MINT)?;
    let mint_b = read_pubkey_bs58(data, OFF_PC_MINT)?;

    let need_take_coin = read_u64_le(data, OFF_NEED_TAKE_PNL_COIN)?;
    let need_take_pc = read_u64_le(data, OFF_NEED_TAKE_PNL_PC)?;

    Some(ParsedPool {
        pool_address: pubkey.to_string(),
        dex_name: "raydium_v4",
        token_a_mint: mint_a,
        token_b_mint: mint_b,
        // Reserves live in the vault token accounts — see module doc.
        reserve_a: 0,
        reserve_b: 0,
        fee_rate_bps: fee_bps,
        fee_ppm: u32::from(fee_bps) * 100,
        amm_config: None,
        pool_type: PoolType::ConstantProduct,
        vault_a: Some(vault_a),
        vault_b: Some(vault_b),
        slot,
        sqrt_price_x64: None,
        clmm_tick_data: None,
        liquidity: None,
        active_id: None, bin_step: None,
        vault_deduct: (need_take_coin, need_take_pc),
    })
}

/// Swap reserves from raw vault balances: `vault − need_take_pnl`,
/// saturating at 0 (a 0 reserve keeps the pool invalid / pending).
#[inline]
pub fn reserves_from_vaults(vault_coin: u64, vault_pc: u64, deduct: (u64, u64)) -> (u64, u64) {
    (vault_coin.saturating_sub(deduct.0), vault_pc.saturating_sub(deduct.1))
}

#[cfg(test)]
mod tests {
    use super::*;

    const COIN_VAULT: [u8; 32] = [0x11; 32];
    const PC_VAULT: [u8; 32] = [0x22; 32];
    const COIN_MINT: [u8; 32] = [0x33; 32];
    const PC_MINT: [u8; 32] = [0x44; 32];

    /// Byte-exact synthetic `AmmInfo`, built field-by-field in declaration
    /// order like the official `test_amm_info_layout` (state.rs), with
    /// poison values in every field the parser must NOT read.
    fn amm_info_fixture() -> Vec<u8> {
        let mut d: Vec<u8> = Vec::with_capacity(AMM_INFO_LEN);
        let u = |d: &mut Vec<u8>, v: u64| d.extend_from_slice(&v.to_le_bytes());
        let u128_ = |d: &mut Vec<u8>, v: u128| d.extend_from_slice(&v.to_le_bytes());
        // 16 header u64: status, nonce, order_num, depth, coin_dec, pc_dec,
        // state, reset_flag, min_size, vol_max_cut, amount_wave,
        // coin_lot, pc_lot, min_px_mult, max_px_mult, sys_decimal_value
        for v in [6u64, 254, 7, 3, 9, 6, 2, 1, 0, 500, 5_000_000, 1, 1, 1, 1_000_000_000, 1_000_000_000] {
            u(&mut d, v);
        }
        assert_eq!(d.len(), 128);
        // Fees: min_sep 5/10000, trade 30/10000 (poison: NOT the swap fee),
        // pnl 12/100, swap 25/10000.
        for v in [5u64, 10_000, 30, 10_000, 12, 100, 25, 10_000] {
            u(&mut d, v);
        }
        assert_eq!(d.len(), 192);
        // StateData
        u(&mut d, 1_234_567); // need_take_pnl_coin @192
        u(&mut d, 89_000); // need_take_pnl_pc @200
        u(&mut d, 0xDEAD); // total_pnl_pc
        u(&mut d, 0xBEEF); // total_pnl_coin
        u(&mut d, 1_700_000_000); // pool_open_time @224 (old parser: "reserve_b")
        u(&mut d, 0x5151_5151); // padding[0]
        u(&mut d, 0x7777_7777); // padding[1] @240 (old parser: "reserve_a")
        u(&mut d, 0x9999); // orderbook_to_init_time @248
        u128_(&mut d, 1); // swap_coin_in_amount
        u128_(&mut d, 2); // swap_pc_out_amount
        u(&mut d, 3); // swap_acc_pc_fee
        u128_(&mut d, 4); // swap_pc_in_amount
        u128_(&mut d, 5); // swap_coin_out_amount
        u(&mut d, 6); // swap_acc_coin_fee
        assert_eq!(d.len(), 336);
        for k in [COIN_VAULT, PC_VAULT, COIN_MINT, PC_MINT] {
            d.extend_from_slice(&k);
        }
        // lp_mint, open_orders, market, market_program, target_orders
        for b in 0x55u8..0x5A {
            d.extend_from_slice(&[b; 32]);
        }
        for _ in 0..8 {
            u(&mut d, u64::MAX); // padding1
        }
        d.extend_from_slice(&[0x66; 32]); // amm_owner
        for v in [42u64, 7, 800, 0] {
            u(&mut d, v); // lp_amount, client_order_id, recent_epoch, padding2
        }
        assert_eq!(d.len(), AMM_INFO_LEN);
        d
    }

    #[test]
    fn test_layout_fixture_offsets() {
        let d = amm_info_fixture();
        let p = parse("pool1", &d, 100).unwrap();
        assert_eq!(p.dex_name, "raydium_v4");
        assert_eq!(p.vault_a.as_deref(), Some(bs58::encode(COIN_VAULT).into_string().as_str()));
        assert_eq!(p.vault_b.as_deref(), Some(bs58::encode(PC_VAULT).into_string().as_str()));
        assert_eq!(p.token_a_mint, bs58::encode(COIN_MINT).into_string());
        assert_eq!(p.token_b_mint, bs58::encode(PC_MINT).into_string());
        assert_eq!(p.vault_deduct, (1_234_567, 89_000));
        assert_eq!(p.pool_type, PoolType::ConstantProduct);
    }

    #[test]
    fn test_no_fake_reserves_from_open_time_or_padding() {
        let p = parse("pool1", &amm_info_fixture(), 0).unwrap();
        // Old parser: reserve_a = padding[1] (0x7777_7777),
        // reserve_b = pool_open_time (1.7e9). Must be 0/0 now.
        assert_eq!((p.reserve_a, p.reserve_b), (0, 0));
    }

    #[test]
    fn test_fee_is_swap_fee_not_trade_fee() {
        let p = parse("pool1", &amm_info_fixture(), 0).unwrap();
        assert_eq!(p.fee_rate_bps, 25, "swap_fee 25/10000, not trade_fee 30/10000");
        let mut d = amm_info_fixture();
        d[OFF_SWAP_FEE_NUM..OFF_SWAP_FEE_NUM + 8].copy_from_slice(&22u64.to_le_bytes());
        assert_eq!(parse("p", &d, 0).unwrap().fee_rate_bps, 22);
    }

    #[test]
    fn test_corrupt_fee_fails_closed() {
        let mut d = amm_info_fixture();
        d[OFF_SWAP_FEE_DEN..OFF_SWAP_FEE_DEN + 8].copy_from_slice(&0u64.to_le_bytes());
        assert!(parse("p", &d, 0).is_none(), "den=0 → no constant fallback");
        let mut d = amm_info_fixture();
        d[OFF_SWAP_FEE_NUM..OFF_SWAP_FEE_NUM + 8].copy_from_slice(&10_000u64.to_le_bytes());
        assert!(parse("p", &d, 0).is_none(), "num>=den invalid per validate_fraction");
    }

    #[test]
    fn test_swap_fee_bps_rounding() {
        assert_eq!(swap_fee_bps(25, 10_000), Some(25));
        assert_eq!(swap_fee_bps(1, 400), Some(25));
        assert_eq!(swap_fee_bps(3, 1_000), Some(30));
        assert_eq!(swap_fee_bps(0, 10_000), Some(0));
    }

    #[test]
    fn test_reserves_from_vaults_saturating() {
        assert_eq!(reserves_from_vaults(1_000, 500, (100, 50)), (900, 450));
        assert_eq!(reserves_from_vaults(10, 500, (100, 0)), (0, 500));
    }

    #[test]
    fn test_parse_uninitialized() {
        let mut data = amm_info_fixture();
        data[48..56].copy_from_slice(&0u64.to_le_bytes()); // state = 0
        assert!(parse("pool1", &data, 0).is_none());
    }

    #[test]
    fn test_parse_too_short() {
        assert!(parse("pool1", &[0u8; 100], 0).is_none());
        assert!(parse("pool1", &[0u8; 751], 0).is_none());
    }

    // ── Real mainnet fixtures (getMultipleAccounts, same slot per pool;
    //    see tests/fixtures/raydium_v4/README.json) ──

    const SOL_USDC_AMM: &[u8] = include_bytes!("../tests/fixtures/raydium_v4/sol_usdc_amm.bin");
    const SOL_USDC_COIN_V: &[u8] = include_bytes!("../tests/fixtures/raydium_v4/sol_usdc_coin_vault.bin");
    const SOL_USDC_PC_V: &[u8] = include_bytes!("../tests/fixtures/raydium_v4/sol_usdc_pc_vault.bin");
    const RAY_SOL_AMM: &[u8] = include_bytes!("../tests/fixtures/raydium_v4/ray_sol_amm.bin");
    const RAY_SOL_COIN_V: &[u8] = include_bytes!("../tests/fixtures/raydium_v4/ray_sol_coin_vault.bin");
    const RAY_SOL_PC_V: &[u8] = include_bytes!("../tests/fixtures/raydium_v4/ray_sol_pc_vault.bin");

    const SOL: &str = "So11111111111111111111111111111111111111112";
    const USDC: &str = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";
    const RAY: &str = "4k3Dyjzvzp8eMZWUXbBCjEvwSkkk59S5iCNLY3QrkX6R";

    #[test]
    fn test_mainnet_sol_usdc_fixture() {
        assert_eq!(SOL_USDC_AMM.len(), AMM_INFO_LEN);
        let p = parse("58oQChx4yWmvKdwLLZzBi4ChoCc2fqCUWBkwMihLYQo2", SOL_USDC_AMM, 466_104_368).unwrap();
        assert_eq!(p.token_a_mint, SOL);
        assert_eq!(p.token_b_mint, USDC);
        assert_eq!(p.vault_a.as_deref(), Some("DQyrAcCrDXQ7NeoqGgDCZwBvWDcYmFCjSb9JtteuvPpz"));
        assert_eq!(p.vault_b.as_deref(), Some("HLmqeL62xR1QoZ1HKKbXRrdN1p3phKpxRMb2VVopvBBz"));
        assert_eq!(p.fee_rate_bps, 25);
        assert_eq!((p.reserve_a, p.reserve_b), (0, 0));
        // Vault token accounts: mint must match the pool's side.
        assert_eq!(crate::spl_token::parse_mint(SOL_USDC_COIN_V).as_deref(), Some(SOL));
        assert_eq!(crate::spl_token::parse_mint(SOL_USDC_PC_V).as_deref(), Some(USDC));
        let vc = crate::spl_token::parse_balance(SOL_USDC_COIN_V).unwrap();
        let vp = crate::spl_token::parse_balance(SOL_USDC_PC_V).unwrap();
        let (rc, rp) = reserves_from_vaults(vc, vp, p.vault_deduct);
        // Sanity: deep pool, SOL price in a plausible USD band.
        let sol = rc as f64 / 1e9;
        let usdc = rp as f64 / 1e6;
        assert!(sol > 1_000.0, "SOL reserve {sol}");
        let px = usdc / sol;
        assert!((10.0..2_000.0).contains(&px), "implied SOL/USDC {px}");
    }

    #[test]
    fn test_mainnet_ray_sol_fixture() {
        let p = parse("AVs9TA4nWDzfPJE9gGVNJMVhcQy3V9PGazuz33BfG2RA", RAY_SOL_AMM, 466_104_369).unwrap();
        assert_eq!(p.token_a_mint, RAY);
        assert_eq!(p.token_b_mint, SOL);
        assert_eq!(p.fee_rate_bps, 25);
        assert_eq!(crate::spl_token::parse_mint(RAY_SOL_COIN_V).as_deref(), Some(RAY));
        assert_eq!(crate::spl_token::parse_mint(RAY_SOL_PC_V).as_deref(), Some(SOL));
        let vc = crate::spl_token::parse_balance(RAY_SOL_COIN_V).unwrap();
        let vp = crate::spl_token::parse_balance(RAY_SOL_PC_V).unwrap();
        let (rc, rp) = reserves_from_vaults(vc, vp, p.vault_deduct);
        let px_sol = (rp as f64 / 1e9) / (rc as f64 / 1e6); // SOL per RAY
        assert!((0.0005..0.5).contains(&px_sol), "implied RAY/SOL {px_sol}");
    }
}
