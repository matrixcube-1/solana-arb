#![no_main]

use arbitrary::Arbitrary;
use arb_b2b_engine::blackbox_v0::verify_onchain_mint_orientation;
use arb_b2b_engine::types::{CuratedPoolMeta, ExecutableDex};
use arb_graph_curator::sources::{decode_onchain_pool_topology, normalize_pinax_v1_svm_base};
use arb_graph_curator::token2022_shield::{
    inspect_mint_account_bytes, SPL_TOKEN_PROGRAM_STR, TOKEN_2022_PROGRAM_STR,
};
use libfuzzer_sys::fuzz_target;
use solana_sdk::pubkey::Pubkey;

#[derive(Arbitrary, Debug)]
struct TopologyTlvInput {
    owner_sel: u8,
    dex_sel: u8,
    reject_freeze: bool,
    data: Vec<u8>,
    url: String,
    mint_a: [u8; 32],
    mint_b: [u8; 32],
}

fuzz_target!(|input: TopologyTlvInput| {
    if input.data.len() > 8_192 || input.url.len() > 1_024 {
        return;
    }

    let owner = match input.owner_sel % 3 {
        0 => SPL_TOKEN_PROGRAM_STR,
        1 => TOKEN_2022_PROGRAM_STR,
        _ => "11111111111111111111111111111111",
    };
    let _ = inspect_mint_account_bytes(owner, &input.data, input.reject_freeze);

    let dex = match input.dex_sel % 8 {
        0 => ExecutableDex::RaydiumV4,
        1 => ExecutableDex::RaydiumCpmm,
        2 => ExecutableDex::RaydiumClmm,
        3 => ExecutableDex::OrcaWhirlpool,
        4 => ExecutableDex::MeteoraDlmm,
        5 => ExecutableDex::PumpSwap,
        6 => ExecutableDex::MeteoraDammV2,
        _ => ExecutableDex::MeteoraDynamic,
    };
    let _ = decode_onchain_pool_topology(dex, &input.data);

    let norm = normalize_pinax_v1_svm_base(&input.url);
    assert!(norm.ends_with("/v1/svm"));

    let meta = CuratedPoolMeta {
        pool_pk: Pubkey::new_from_array([1u8; 32]),
        pool_b58: "11111111111111111111111111111112".into(),
        dex,
        program_id: dex.program_id_str().parse().unwrap(),
        token_a_mint: Pubkey::new_from_array(input.mint_a),
        token_b_mint: Pubkey::new_from_array(input.mint_b),
        token_a_program: SPL_TOKEN_PROGRAM_STR.parse().unwrap(),
        token_b_program: SPL_TOKEN_PROGRAM_STR.parse().unwrap(),
        decimals_a: 9,
        decimals_b: 6,
        vault_a: None,
        vault_b: None,
        amm_config: None,
        prewarmed_arrays: vec![],
        base_fee_ppm: 2_500,
        empirical_leg_cu_p99: 60_000,
        mev_score_scaled: 900_000,
    };
    let _ = verify_onchain_mint_orientation(&meta, &input.data);
});
