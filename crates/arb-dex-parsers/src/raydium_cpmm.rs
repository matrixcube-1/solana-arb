//! Raydium CPMM parser (standard constant-product, exactly 637 bytes).
//!
//! [AUDIT-FIX CPMM] The CPMM account is also an Anchor `PoolState` —
//! byte-identical discriminator with CLMM — so `lib.rs` used to route
//! it through `raydium_clmm::parse`, whose offsets land inside the
//! CPMM vault fields and emit shifted garbage "mints" that could never
//! resolve decimals. Real layout verified on-chain (dataSize=637,
//! mint_0@168=So111…, token_0_program@232=Tokenkeg…):
//!
//! ```text
//!   8   amm_config         136 lp_mint          264 token_1_program
//!  40   pool_creator       168 token_0_mint     296 observation_key
//!  72   token_0_vault      200 token_1_mint     328 auth_bump
//! 104   token_1_vault      232 token_0_program  329 status (disable bits)
//! ```

use crate::helpers::*;
use crate::{ParsedPool, PoolType};

/// Same `sha256("account:PoolState")[0..8]` as CLMM — routing must be
/// by *program owner*, not discriminator.
const POOL_STATE_DISC: [u8; 8] = [0xf7, 0xed, 0xe3, 0xf5, 0xd7, 0xc3, 0xde, 0x46];

/// `status` is a bitmask of DISABLED features (Deposit/Withdraw/Swap =
/// bits 0/1/2); 0 = everything enabled — verified: active pools carry 0.
const STATUS_SWAP_DISABLED: u8 = 0b0000_0100;

pub fn parse(pubkey: &str, data: &[u8], slot: u64) -> Option<ParsedPool> {
    if data.len() < 637 || data[..8] != POOL_STATE_DISC { return None; }
    if data[329] & STATUS_SWAP_DISABLED != 0 { return None; }

    let vault_a = read_pubkey_bs58(data, 72)?;
    let vault_b = read_pubkey_bs58(data, 104)?;
    let mint_a = read_pubkey_bs58(data, 168)?;
    let mint_b = read_pubkey_bs58(data, 200)?;

    let proto_0 = read_u64_le(data, 341).unwrap_or(0);
    let proto_1 = read_u64_le(data, 349).unwrap_or(0);
    let fund_0 = read_u64_le(data, 357).unwrap_or(0);
    let fund_1 = read_u64_le(data, 365).unwrap_or(0);
    let creator_0 = read_u64_le(data, 397).unwrap_or(0);
    let creator_1 = read_u64_le(data, 405).unwrap_or(0);
    let deduct_0 = proto_0.saturating_add(fund_0).saturating_add(creator_0);
    let deduct_1 = proto_1.saturating_add(fund_1).saturating_add(creator_1);

    Some(ParsedPool {
        pool_address: pubkey.to_string(),
        dex_name: "raydium_cpmm",
        token_a_mint: mint_a, token_b_mint: mint_b,
        // Reserves live in the vault SPL accounts — filled by the vault
        // tracker once balance updates land.
        reserve_a: 0, reserve_b: 0,
        // Trade fee lives in the AmmConfig account, not the pool —
        // 0.25% is the overwhelmingly common CPMM tier (overridden by
        // the real `trade_fee_rate` once the config account lands).
        fee_rate_bps: 25,
        fee_ppm: 2500,
        // [AUDIT-4 P1.1b] amm_config @8 (CPMM PoolState layout).
        amm_config: read_pubkey_bs58(data, 8),
        pool_type: PoolType::ConstantProduct,
        vault_a: Some(vault_a), vault_b: Some(vault_b), slot,
        sqrt_price_x64: None, liquidity: None,
        clmm_tick_data: None,
        active_id: None, bin_step: None,
        vault_deduct: (deduct_0, deduct_1),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Vec<u8> {
        let mut d = vec![0u8; 637];
        d[..8].copy_from_slice(&POOL_STATE_DISC);
        d[72..104].copy_from_slice(&[3u8; 32]);   // token_0_vault
        d[104..136].copy_from_slice(&[4u8; 32]);  // token_1_vault
        d[168..200].copy_from_slice(&[5u8; 32]);  // token_0_mint
        d[200..232].copy_from_slice(&[6u8; 32]);  // token_1_mint
        d
    }

    #[test]
    fn test_parse_real_offsets() {
        let p = parse("cp", &fixture(), 0).expect("must parse");
        assert_eq!(p.token_a_mint, bs58::encode([5u8; 32]).into_string());
        assert_eq!(p.token_b_mint, bs58::encode([6u8; 32]).into_string());
        assert_eq!(p.vault_a.as_deref().unwrap(), bs58::encode([3u8; 32]).into_string());
        assert_eq!(p.vault_b.as_deref().unwrap(), bs58::encode([4u8; 32]).into_string());
        assert_eq!(p.dex_name, "raydium_cpmm");
    }

    #[test]
    fn test_rejects_swap_disabled() {
        let mut d = fixture();
        d[329] = 0b0000_0100; // swap bit set → disabled
        assert!(parse("cp", &d, 0).is_none());
    }

    #[test]
    fn test_rejects_short() {
        assert!(parse("cp", &fixture()[..636], 0).is_none());
    }
}
