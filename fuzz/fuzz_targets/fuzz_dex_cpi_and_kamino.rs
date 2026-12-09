#![no_main]

use arbitrary::Arbitrary;
use arb_executor::dex_cpi::{
    meteora_dlmm, orca_whirlpool, pumpswap, raydium_clmm, raydium_cpmm, raydium_v4,
};
use arb_executor::kamino_flash::{self, KaminoFlashAccounts};
use arb_executor::solend_flash::{self, SolendFlashAccounts};
use libfuzzer_sys::fuzz_target;
use solana_sdk::pubkey::Pubkey;
use std::str::FromStr;

#[derive(Arbitrary, Debug)]
struct DexCpiFuzzInput {
    selector: u8,
    amount_in: u64,
    min_out: u64,
    borrow_idx: u8,
    has_ext: bool,
    strict_init: bool,
    pool_bytes: Vec<u8>,
    ext_bytes: Vec<u8>,
    pool_pk: [u8; 32],
    payer_pk: [u8; 32],
    mint_a: [u8; 32],
    mint_b: [u8; 32],
    ata_a: [u8; 32],
    ata_b: [u8; 32],
    bins: Vec<i32>,
}

fuzz_target!(|input: DexCpiFuzzInput| {
    if input.pool_bytes.len() > 8_192 || input.ext_bytes.len() > 4_096 {
        return;
    }
    let pool = Pubkey::new_from_array(input.pool_pk);
    let payer = Pubkey::new_from_array(input.payer_pk);
    let in_mint = Pubkey::new_from_array(input.mint_a);
    let out_mint = Pubkey::new_from_array(input.mint_b);
    let in_ata = Pubkey::new_from_array(input.ata_a);
    let out_ata = Pubkey::new_from_array(input.ata_b);
    let spl = Pubkey::from_str("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA").unwrap();
    let t22 = Pubkey::from_str("TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb").unwrap();
    let ext_pk = input.has_ext.then(|| Pubkey::new_from_array([0xAAu8; 32]));
    let ext_slice = input.has_ext.then_some(input.ext_bytes.as_slice());

    match input.selector % 8 {
        0 => {
            let _ = raydium_v4::real::swap_base_in_v2_ix(
                &pool, &input.pool_bytes, &payer, &in_mint, &out_mint, &in_ata, &out_ata, input.amount_in, input.min_out,
            );
        }
        1 => {
            let _ = raydium_cpmm::real::swap_base_input_ix(
                &pool, &input.pool_bytes, &payer, &in_mint, &out_mint, &in_ata, &out_ata, input.amount_in, input.min_out,
            );
        }
        2 => {
            let _ = raydium_clmm::real::swap_ix_with_ext_data(
                &pool, &input.pool_bytes, &payer, &in_mint, &out_mint, &in_ata, &out_ata, input.amount_in, input.min_out, ext_pk, ext_slice,
            );
            let _ = raydium_clmm::real::swap_v2_ix_with_ext_data(
                &pool, &input.pool_bytes, &payer, &in_mint, &out_mint, &in_ata, &out_ata, input.amount_in, input.min_out, ext_pk, ext_slice,
            );
        }
        3 => {
            let _ = orca_whirlpool::real::swap_ix(
                &pool, &input.pool_bytes, &payer, &in_mint, &out_mint, &in_ata, &out_ata, input.amount_in, input.min_out,
            );
            let _ = orca_whirlpool::real::swap_v2_ix(
                &pool, &input.pool_bytes, &payer, &in_mint, &out_mint, &in_ata, &out_ata, input.amount_in, input.min_out, &spl, &t22,
            );
        }
        4 => {
            let _ = meteora_dlmm::real::swap2_ix_bounded(
                &pool, &input.pool_bytes, &payer, &in_mint, &out_mint, &in_ata, &out_ata, input.amount_in, input.min_out, ext_pk, &spl, &t22, input.strict_init,
            );
            let bins: Vec<i32> = input.bins.iter().take(6).copied().collect();
            let _ = meteora_dlmm::real::swap2_ix_with_bin_arrays(
                &pool, &input.pool_bytes, &payer, &in_mint, &out_mint, &in_ata, &out_ata, input.amount_in, input.min_out, ext_pk, &spl, &t22, &bins,
            );
        }
        5 => {
            let _ = pumpswap::real::swap_exact_in_ix(
                &pool, &input.pool_bytes, &payer, &in_mint, &out_mint, &in_ata, &out_ata, input.amount_in, input.min_out, Some(&spl), Some(&t22), ext_pk.as_ref(),
            );
        }
        6 => {
            let ka = KaminoFlashAccounts {
                user_authority: payer.to_string(),
                lending_market_authority: pool.to_string(),
                lending_market: in_mint.to_string(),
                reserve: out_mint.to_string(),
                reserve_liquidity_mint: spl.to_string(),
                reserve_source_liquidity: in_ata.to_string(),
                user_destination_liquidity: out_ata.to_string(),
                reserve_liquidity_fee_receiver: t22.to_string(),
            };
            let _ = kamino_flash::real::flash_borrow_ix(&ka, input.amount_in);
            let _ = kamino_flash::real::flash_repay_ix(&ka, input.amount_in, input.borrow_idx);
        }
        _ => {
            let sa = SolendFlashAccounts {
                user_authority: payer.to_string(),
                lending_market: pool.to_string(),
                lending_market_authority: in_mint.to_string(),
                reserve: out_mint.to_string(),
                reserve_source_liquidity: in_ata.to_string(),
                user_destination_liquidity: out_ata.to_string(),
                reserve_liquidity_fee_receiver: spl.to_string(),
                host_fee_receiver: t22.to_string(),
            };
            let _ = solend_flash::real::flash_borrow_ix(&sa, input.amount_in);
            let _ = solend_flash::real::flash_repay_ix(&sa, input.amount_in, input.borrow_idx);
        }
    }
});
