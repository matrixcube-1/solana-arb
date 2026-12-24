#![no_main]

use arbitrary::Arbitrary;
use arb_b2b_engine::client_tx_decoder::{
    decode_client_swap_bytes_with_alts, decode_client_swaps_option_b_with_alts_and_store,
};
use arb_quote_exact::store::AccountStore;
use arb_b2b_engine::types::{
    CuratedPoolMeta, ExecutableDex, PoolUniverse, DEFAULT_CALIBRATED_REBATE_BPS,
};
use arb_executor::alt_manager::{parse_onchain_alt_account, parse_onchain_alt_account_readonly};
use arb_executor::pallas_tob::{
    assert_zero_hidden_fees, decode_swap_tob_v3, encode_swap_tob_v3, inspect_swap_tob_v3_trailer,
};
use arb_network::shred_dirty::{extract_tx_writable_static_keys, read_compact_u16, ShredDirtySet};
use arb_network::shred_entries::for_each_shred_tx;
use arb_network::shreds_udp::{
    parse_merkle_shred, ShredUdpAssembler, ShredUdpRecoveryMode, ShredUdpStats,
};
use libfuzzer_sys::fuzz_target;
use solana_sdk::address_lookup_table::AddressLookupTableAccount;
use solana_sdk::pubkey::Pubkey;

#[derive(Arbitrary, Debug)]
struct WireDecoderFuzzInput {
    wire_bytes: Vec<u8>,
    alt_bytes: Vec<u8>,
    pallas_bytes: Vec<u8>,
    alt_addrs: Vec<[u8; 32]>,
    slot: u64,
}

fuzz_target!(|input: WireDecoderFuzzInput| {
    if input.wire_bytes.len() > 8_192 || input.alt_bytes.len() > 8_500 || input.pallas_bytes.len() > 8_192 {
        return;
    }

    let wsol = Pubkey::new_from_array([1u8; 32]);
    let usdc = Pubkey::new_from_array([2u8; 32]);
    let meme = Pubkey::new_from_array([3u8; 32]);
    let spl_prog = Pubkey::new_from_array([4u8; 32]);
    let pool_pk = Pubkey::new_from_array([5u8; 32]);

    let meta = CuratedPoolMeta {
        pool_pk,
        pool_b58: pool_pk.to_string(),
        dex: ExecutableDex::RaydiumCpmm,
        program_id: ExecutableDex::RaydiumCpmm.program_id_str().parse().unwrap(),
        token_a_mint: wsol,
        token_b_mint: meme,
        token_a_program: spl_prog,
        token_b_program: spl_prog,
        decimals_a: 9,
        decimals_b: 6,
        vault_a: Some(Pubkey::new_from_array([6u8; 32])),
        vault_b: Some(Pubkey::new_from_array([7u8; 32])),
        amm_config: Some(Pubkey::new_from_array([8u8; 32])),
        prewarmed_arrays: vec![],
        base_fee_ppm: 2_500,
        empirical_leg_cu_p99: 60_000,
        mev_score_scaled: 900_000,
    };
    let universe = PoolUniverse::from_curated_pools(
        1,
        input.slot,
        vec![meta],
        wsol,
        usdc,
        DEFAULT_CALIBRATED_REBATE_BPS,
    );

    let addresses: Vec<Pubkey> = input
        .alt_addrs
        .iter()
        .take(256)
        .copied()
        .map(Pubkey::new_from_array)
        .collect();
    let alts = [AddressLookupTableAccount {
        key: Pubkey::new_from_array([9u8; 32]),
        addresses,
    }];

    let store = AccountStore::new();
    let _ = decode_client_swap_bytes_with_alts(&input.wire_bytes, &universe, &wsol, &usdc, &alts);
    let _ = decode_client_swaps_option_b_with_alts_and_store(
        &input.wire_bytes,
        &universe,
        &wsol,
        &usdc,
        &alts,
        Some(&store),
    );
    let _ = for_each_shred_tx(&input.wire_bytes, |_| {});
    let _ = parse_merkle_shred(&input.wire_bytes);
    let mut asm = ShredUdpAssembler::new(ShredUdpRecoveryMode::DataOnly, false, true);
    let stats = ShredUdpStats::default();
    let _ = asm.ingest_packet(&input.wire_bytes, None, &stats);

    let mut cur = 0usize;
    let _ = read_compact_u16(&input.wire_bytes, &mut cur);
    let _ = extract_tx_writable_static_keys(&input.wire_bytes);
    let dirty = ShredDirtySet::new();
    let _ = dirty.ingest_inflight_tx_bytes(&input.wire_bytes, input.slot.max(1));

    let _ = parse_onchain_alt_account("11111111111111111111111111111111", &input.alt_bytes, None);
    let _ = parse_onchain_alt_account_readonly("11111111111111111111111111111111", &input.alt_bytes);

    let _ = inspect_swap_tob_v3_trailer(&input.pallas_bytes);
    let _ = assert_zero_hidden_fees(&input.pallas_bytes);
    if let Ok(decoded) = decode_swap_tob_v3(&input.pallas_bytes) {
        let reencoded = encode_swap_tob_v3(&decoded).expect("decoded swap_tob_v3 must re-encode cleanly");
        assert_eq!(reencoded, input.pallas_bytes);
    }
});
