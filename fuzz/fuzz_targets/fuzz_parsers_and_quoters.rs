#![no_main]

use arbitrary::Arbitrary;
use arb_b2b_engine::client_tx_decoder::simulate_virtual_post_client_swap;
use arb_b2b_engine::types::PoolStateEnum;
use arb_dex_parsers::spl_token;
use arb_dex_parsers::tick_array;
use arb_dex_parsers::{parse_account, parse_amm_config_fee_ppm};
use arb_quote_exact::cp::{CpmmPool, V4Pool};
use arb_quote_exact::dlmm::DlmmPool;
use arb_quote_exact::pumpswap::{
    parse_fee_config_tiers, parse_protocol_fee_recipients, PumpSwapPool,
};
use arb_quote_exact::raydium_clmm::ClmmPool;
use arb_quote_exact::whirlpool::WhirlpoolPool;
use arb_quote_exact::{ExactPool, ExactQuote};
use libfuzzer_sys::fuzz_target;
use std::sync::Arc;

#[derive(Arbitrary, Debug)]
struct QuoterFuzzInput {
    selector: u8,
    a_to_b: bool,
    q1: u64,
    q2: u64,
    vault_a: u64,
    vault_b: u64,
    supply: u64,
    now_ts: i64,
    now_slot: u64,
    pool_bytes: Vec<u8>,
    cfg_bytes: Vec<u8>,
    arr0: Vec<u8>,
    arr1: Vec<u8>,
}

const OWNERS: [&str; 7] = [
    arb_dex_parsers::RAYDIUM_V4_PROGRAM,
    arb_dex_parsers::RAYDIUM_CPMM_PROGRAM,
    arb_dex_parsers::RAYDIUM_CLMM_PROGRAM,
    arb_dex_parsers::ORCA_WHIRLPOOL_PROGRAM,
    arb_dex_parsers::METEORA_DLMM_PROGRAM,
    arb_dex_parsers::PUMPSWAP_PROGRAM,
    "11111111111111111111111111111111",
];

fn assert_monotone_and_conserving<P: ExactQuote>(pool: &P, lo: u64, hi: u64, a_to_b: bool) {
    if let (Ok(r_lo), Ok(r_hi)) = (
        pool.quote_exact_in_bounded(lo, a_to_b, 3),
        pool.quote_exact_in_bounded(hi, a_to_b, 3),
    ) {
        assert!(
            r_hi.amount_out >= r_lo.amount_out,
            "Monotonicity violated: q_lo={lo}->{} > q_hi={hi}->{}",
            r_lo.amount_out,
            r_hi.amount_out
        );
    }
}

fuzz_target!(|input: QuoterFuzzInput| {
    if input.pool_bytes.len() > 16_384 || input.cfg_bytes.len() > 4_096 {
        return;
    }

    let owner = OWNERS[usize::from(input.selector) % OWNERS.len()];
    let _ = parse_account(owner, "11111111111111111111111111111112", &input.pool_bytes, input.now_slot);
    let _ = parse_amm_config_fee_ppm(owner, &input.cfg_bytes);
    let _ = spl_token::parse_balance(&input.pool_bytes);
    let _ = spl_token::parse_mint(&input.pool_bytes);
    let _ = spl_token::parse_owner(&input.pool_bytes);
    let _ = tick_array::parse_orca_tick_array(&input.arr0, Some(64));
    let _ = tick_array::parse_raydium_tick_array(&input.arr0);
    let _ = parse_fee_config_tiers(&input.cfg_bytes);
    let _ = parse_protocol_fee_recipients(&input.cfg_bytes);

    let lo = input.q1.min(input.q2).max(1);
    let hi = input.q1.max(input.q2).max(1);

    match input.selector % 6 {
        0 => {
            if let Ok(p) = V4Pool::from_accounts(&input.pool_bytes, input.vault_a, input.vault_b) {
                assert_monotone_and_conserving(&p, lo, hi, input.a_to_b);
                if let Ok(fwd) = p.quote_exact_in(lo, input.a_to_b) {
                    if let Some(PoolStateEnum::Core(post)) = simulate_virtual_post_client_swap(
                        &PoolStateEnum::Core(Arc::new(ExactPool::RaydiumV4(p))),
                        lo,
                        input.a_to_b,
                    ) {
                        if let Ok(back) = post.quote_exact_in(fwd.amount_out, !input.a_to_b) {
                            assert!(back.amount_out <= lo, "V4 round-trip conservation broken");
                        }
                    }
                }
            }
        }
        1 => {
            if let Ok(p) = CpmmPool::from_accounts(&input.pool_bytes, &input.cfg_bytes, input.vault_a, input.vault_b) {
                assert_monotone_and_conserving(&p, lo, hi, input.a_to_b);
                if let Ok(fwd) = p.quote_exact_in(lo, input.a_to_b) {
                    if let Some(PoolStateEnum::Core(post)) = simulate_virtual_post_client_swap(
                        &PoolStateEnum::Core(Arc::new(ExactPool::RaydiumCpmm(p))),
                        lo,
                        input.a_to_b,
                    ) {
                        if let Ok(back) = post.quote_exact_in(fwd.amount_out, !input.a_to_b) {
                            assert!(back.amount_out <= lo, "CPMM round-trip conservation broken");
                        }
                    }
                }
            }
        }
        2 => {
            if let Ok(p) = PumpSwapPool::from_accounts_with_fee_config(
                &input.pool_bytes,
                Some(&input.cfg_bytes),
                Some(&input.arr0),
                Some(input.supply),
                input.vault_a,
                input.vault_b,
            ) {
                assert_monotone_and_conserving(&p, lo, hi, input.a_to_b);
                if let Ok((post, fwd)) = p.apply_virtual_swap_exact_in(lo, input.a_to_b) {
                    if let Ok(back) = post.quote_exact_in(fwd.amount_out, !input.a_to_b) {
                        assert!(back.amount_out <= lo, "PumpSwap round-trip conservation broken");
                    }
                }
            }
        }
        3 => {
            let arr_refs: [&[u8]; 2] = [input.arr0.as_slice(), input.arr1.as_slice()];
            if let Ok(p) = WhirlpoolPool::from_accounts(&input.pool_bytes, &arr_refs, &[]) {
                assert_monotone_and_conserving(&p, lo, hi, input.a_to_b);
            }
        }
        4 => {
            let arr_refs: [&[u8]; 2] = [input.arr0.as_slice(), input.arr1.as_slice()];
            if let Ok(p) = ClmmPool::from_accounts(&input.pool_bytes, &input.cfg_bytes, &arr_refs) {
                assert_monotone_and_conserving(&p, lo, hi, input.a_to_b);
            }
        }
        _ => {
            let arr_refs: [&[u8]; 2] = [input.arr0.as_slice(), input.arr1.as_slice()];
            if let Ok(p) = DlmmPool::from_accounts(
                &input.pool_bytes,
                &arr_refs,
                false,
                input.now_ts,
                input.now_slot,
            ) {
                let _ = p.quote_exact_in_bounded(lo, input.a_to_b, 3);
                let _ = p.resolve_swap_bin_arrays(lo, input.a_to_b, 1);
            }
        }
    }
});
