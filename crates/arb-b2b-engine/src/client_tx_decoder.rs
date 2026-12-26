//! Zero-copy Pre-Block Client Swap Decoder & Stack-Local Virtual Post-Swap State Simulator.
//!
//! Parses Legacy & V0 pre-block client transactions (including V0 `address_table_lookups`),
//! enforces strict fail-closed direction proofs (zero guessing!), skips `WSOL/USDC` bridge
//! hops on multi-leg client routes, and computes stack-local post-swap state with zero floats.

use crate::blackbox_v0::hydrate_pool_state_ro;
use crate::types::{CuratedPoolMeta, ExecutableDex, PoolStateEnum, PoolUniverse};
use arb_executor::dex_cpi::{
    meteora_dlmm, orca_whirlpool, pumpswap as ps_cpi, raydium_clmm, raydium_cpmm,
};
use arb_network::read_compact_u16;
use arb_quote_exact::cp::CPMM_FEE_DENOMINATOR;
use arb_quote_exact::store::AccountStore;
use arb_quote_exact::{ExactPool, ExactQuote};
use smallvec::SmallVec;
use solana_sdk::message::AddressLookupTableAccount;
use solana_sdk::pubkey::Pubkey;
use std::sync::Arc;

/// Sentinel address filled into temporary unknown V0 ALTs so non-blocking multi-ALT swaps decode.
pub const COLD_CLIENT_ALT_SENTINEL: Pubkey = Pubkey::new_from_array([0xFE; 32]);

const ATA_PROGRAM_BYTES: [u8; 32] = [
    140, 151, 37, 143, 78, 36, 137, 241, 187, 61, 16, 41, 20, 142, 13, 131, 11, 90, 19, 153, 218,
    255, 16, 132, 4, 142, 123, 216, 219, 233, 248, 89,
];
const ORCA_SWAP_V2_DISC: [u8; 8] = [0x2b, 0x04, 0xed, 0x0b, 0x1a, 0xc9, 0x1e, 0x62];
const ANCHOR_SWAP_V1_DISC: [u8; 8] = [0xf8, 0xc6, 0x9e, 0x91, 0xe1, 0x75, 0x87, 0xc8];
const PUMPSWAP_MULTI_HOP_SWAP_DISC: [u8; 8] = [0x2b, 0x64, 0x49, 0x13, 0xe9, 0xf6, 0x6f, 0x94];
const PUMPSWAP_BUY_DISC: [u8; 8] = [0x66, 0x06, 0x3d, 0x12, 0x01, 0xda, 0xeb, 0xea];
const PUMPSWAP_BUY_V2_DISC: [u8; 8] = [0xb8, 0x17, 0xee, 0x61, 0x67, 0xc5, 0xd3, 0x3d];

const JUPITER_V6_PROGRAM: Pubkey =
    solana_sdk::pubkey!("JUP6LkbZbjS1jKKwapdHNy74zcZ3tLUZoi5QNyVTaV4");
const PUMP_APP_PROGRAM: Pubkey =
    solana_sdk::pubkey!("6Vo3245eszAb5wuqEMw8mGdbfRUdKbHhDHP5LcaGuTAB");
const DFLOW_V4_PROGRAM: Pubkey =
    solana_sdk::pubkey!("DF1ow4tspfHX9JwWJsAb9epbkA8hmpSEAtxXy1V27QBH");
const OKX_DEX_PROGRAM: Pubkey =
    solana_sdk::pubkey!("proVF4pMXVaYqmy4NjniPh4pqKNfMmsihgd4wdkCX3u");
const TITAN_PROGRAM: Pubkey =
    solana_sdk::pubkey!("T1TANpTeScyeqVzzgNViGDNrkQ6qHz9KrSBS4aNXvGT");
const USDT_MINT: Pubkey =
    solana_sdk::pubkey!("Es9vMFrzaCERmJfrF4H2FYD4KCoNkY11McCe8BenwNYB");

const JUP6_ROUTE_V2_DISC: [u8; 8] = [0xbb, 0x64, 0xfa, 0xcc, 0x31, 0xc4, 0xaf, 0x14];
const JUP6_SHARED_ROUTE_V2_DISC: [u8; 8] = [0xd1, 0x98, 0x53, 0x93, 0x7c, 0xfe, 0xd8, 0xe9];
const JUP6_ROUTE_V2_ATT_DISC: [u8; 8] = [0xa0, 0x75, 0x2c, 0x34, 0xdc, 0x4d, 0x51, 0x40];
const JUP6_SHARED_ROUTE_V2_ATT_DISC: [u8; 8] = [0x25, 0x2e, 0xf9, 0x7e, 0xc9, 0xa2, 0x38, 0xca];
const JUP6_ROUTE_V1_DISC: [u8; 8] = [0xe5, 0x17, 0xcb, 0x97, 0x7a, 0xe3, 0xad, 0x2a];
const JUP6_SHARED_ROUTE_V1_DISC: [u8; 8] = [0xc1, 0x20, 0x9b, 0x33, 0x41, 0xd6, 0x9c, 0x81];
const JUP6_EXACT_OUT_V1_DISC: [u8; 8] = [0xd0, 0x33, 0xef, 0x97, 0x7b, 0x2b, 0xed, 0x5c];
const JUP6_SHARED_EXACT_OUT_V1_DISC: [u8; 8] = [0xb0, 0xd1, 0x69, 0xa8, 0x9a, 0x7d, 0x45, 0x3e];
const JUP6_EXACT_OUT_V2_DISC: [u8; 8] = [0x9d, 0x8a, 0xb8, 0x52, 0x15, 0xf4, 0xf3, 0x24];
const JUP6_SHARED_EXACT_OUT_V2_DISC: [u8; 8] = [0x35, 0x60, 0xe5, 0xca, 0xd8, 0xbb, 0xfa, 0x18];

const PUMP_APP_EMB_JUP_A_DISC: [u8; 8] = [0xe0, 0x34, 0x82, 0x8d, 0x49, 0x0a, 0x71, 0xc5];
const PUMP_APP_EMB_JUP_B_DISC: [u8; 8] = [0x3c, 0x5e, 0x47, 0x4a, 0x23, 0x9d, 0xa7, 0x49];
const PUMP_APP_EMB_JUP_C_DISC: [u8; 8] = [0x34, 0x21, 0x3c, 0x1e, 0x2f, 0x64, 0x28, 0x16];
const PUMP_APP_DIRECT_BUY_DISC: [u8; 8] = [0xcf, 0xa2, 0xf6, 0x12, 0xaa, 0x6d, 0xbf, 0x37];
const PUMP_APP_DIRECT_SELL_DISC: [u8; 8] = [0xaf, 0x05, 0x19, 0x81, 0xa0, 0xd8, 0x38, 0x9d];

const OKX_SWAP_A_DISC: [u8; 8] = [0x0e, 0xbf, 0x2c, 0xf6, 0x8e, 0xe1, 0xe0, 0x9d];
const OKX_SWAP_B_DISC: [u8; 8] = [0xaa, 0x29, 0x55, 0xb1, 0x84, 0x50, 0x1f, 0x35];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ClientSwapSource {
    Direct6Dex = 0,
    JupiterV6 = 1,
    PumpApp = 2,
    DFlow = 3,
    Okx = 4,
    Titan = 5,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedClientSwapBatch {
    pub legs: SmallVec<[DecodedClientSwap; 4]>,
    pub source: ClientSwapSource,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecodedClientSwap {
    pub pool_id: u16,
    pub non_hub_mint: Pubkey,
    pub amount_in_raw: u64,
    pub min_out_raw: u64,
    pub sqrt_price_limit_x64: u128,
    pub client_a_to_b: bool,
}

#[inline]
fn is_benign_aux_program(pk: &Pubkey) -> bool {
    const SYSTEM_PROGRAM: Pubkey = solana_sdk::pubkey!("11111111111111111111111111111111");
    const COMPUTE_BUDGET: Pubkey =
        solana_sdk::pubkey!("ComputeBudget111111111111111111111111111111");
    const SPL_TOKEN: Pubkey = solana_sdk::pubkey!("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
    const TOKEN_2022: Pubkey = solana_sdk::pubkey!("TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb");
    const ATA_PROGRAM: Pubkey =
        solana_sdk::pubkey!("ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL");
    const MEMO_V2: Pubkey = solana_sdk::pubkey!("MemoSq4gqABAXKb96qnH8TysNcWxMyWCqXgDLGmfcHr");
    const MEMO_V1: Pubkey = solana_sdk::pubkey!("Memo1UhkJRfHyvLMcVucJwxXeuD728EqVDDwQDxFMNo");
    const LIGHTHOUSE_PROGRAM: Pubkey =
        solana_sdk::pubkey!("L2TExMFKdjpN9kozasaurPirfHy9P8sbXoAN1qA3S95");
    const ALT_PROGRAM: Pubkey =
        solana_sdk::pubkey!("AddressLookupTab1e1111111111111111111111111");
    const PHANTOM_FEES_PROGRAM: Pubkey =
        solana_sdk::pubkey!("PFeeUxB6jkeY1Hxd7CsFCAjcbHA9rWtchMGdZ6VojVZ");
    const ED25519_PROGRAM: Pubkey =
        solana_sdk::pubkey!("Ed25519SigVerify111111111111111111111111111");
    const SECP256K1_PROGRAM: Pubkey =
        solana_sdk::pubkey!("KeccakSecp256k11111111111111111111111111111");

    *pk == SYSTEM_PROGRAM
        || *pk == COMPUTE_BUDGET
        || *pk == SPL_TOKEN
        || *pk == TOKEN_2022
        || *pk == ATA_PROGRAM
        || *pk == MEMO_V2
        || *pk == MEMO_V1
        || *pk == LIGHTHOUSE_PROGRAM
        || *pk == ALT_PROGRAM
        || *pk == PHANTOM_FEES_PROGRAM
        || *pk == ED25519_PROGRAM
        || *pk == SECP256K1_PROGRAM
}

/// Decode a pre-block client transaction (full signed `VersionedTransaction` OR unsigned
/// `VersionedMessage` bytes) against `universe` without extra lookup tables.
pub fn decode_client_swap_bytes(
    raw_bytes: &[u8],
    universe: &PoolUniverse,
    wsol_mint: &Pubkey,
    usdc_mint: &Pubkey,
) -> Option<DecodedClientSwap> {
    decode_client_swap_bytes_with_alts(raw_bytes, universe, wsol_mint, usdc_mint, &[])
}

/// Decode a pre-block client transaction resolving both static keys and V0 `address_table_lookups`
/// against `known_alts`.
pub fn decode_client_swap_bytes_with_alts(
    raw_bytes: &[u8],
    universe: &PoolUniverse,
    wsol_mint: &Pubkey,
    usdc_mint: &Pubkey,
    known_alts: &[AddressLookupTableAccount],
) -> Option<DecodedClientSwap> {
    decode_client_swap_bytes_with_alts_and_store(
        raw_bytes,
        universe,
        wsol_mint,
        usdc_mint,
        known_alts,
        None,
    )
}

/// Decode a pre-block client transaction resolving static keys, V0 `address_table_lookups`,
/// and optional cached SPL token account states in `AccountStore` (Tier A pre-block decode).
pub fn decode_client_swap_bytes_with_alts_and_store(
    raw_bytes: &[u8],
    universe: &PoolUniverse,
    wsol_mint: &Pubkey,
    usdc_mint: &Pubkey,
    known_alts: &[AddressLookupTableAccount],
    store_opt: Option<&AccountStore>,
) -> Option<DecodedClientSwap> {
    decode_client_swaps_internal(
        raw_bytes,
        universe,
        wsol_mint,
        usdc_mint,
        known_alts,
        store_opt,
        false,
    )
    .and_then(|b| (b.legs.len() == 1).then(|| b.legs[0]))
}

/// Option B zero-alloc pre-block ShredStream decoder supporting:
/// - All 6 DEXes directly (including `PumpSwap` `buy`, `buy_v2`, `multi_hop_swap`)
/// - Bucket A writable-pool isolation (tolerating auxiliary/guard/out-of-universe instructions)
/// - Multi-leg top-level swaps inside `PoolUniverse` (applied sequentially)
/// - Zero-alloc calldata decoders for the 5 retail CPI routers (`Jupiter V6`, `Pump App`,
///   `DFlow`, `OKX DEX`, `Titan`) across SIMD-0385 `v1`, `V0` (+ ALTs), and `Legacy`.
pub fn decode_client_swaps_option_b_with_alts_and_store(
    raw_bytes: &[u8],
    universe: &PoolUniverse,
    wsol_mint: &Pubkey,
    usdc_mint: &Pubkey,
    known_alts: &[AddressLookupTableAccount],
    store_opt: Option<&AccountStore>,
) -> Option<DecodedClientSwapBatch> {
    decode_client_swaps_internal(
        raw_bytes,
        universe,
        wsol_mint,
        usdc_mint,
        known_alts,
        store_opt,
        true,
    )
}

/// Zero-copy `Arc<AddressLookupTableAccount>` wrapper around Option B pre-block decoding.
pub fn decode_client_swaps_option_b_with_arc_alts_and_store(
    raw_bytes: &[u8],
    universe: &PoolUniverse,
    wsol_mint: &Pubkey,
    usdc_mint: &Pubkey,
    known_alts: &[std::sync::Arc<AddressLookupTableAccount>],
    store_opt: Option<&AccountStore>,
) -> Option<DecodedClientSwapBatch> {
    decode_client_swaps_internal(
        raw_bytes,
        universe,
        wsol_mint,
        usdc_mint,
        known_alts,
        store_opt,
        true,
    )
}

fn decode_client_swaps_internal<T: std::borrow::Borrow<AddressLookupTableAccount>>(
    raw_bytes: &[u8],
    universe: &PoolUniverse,
    wsol_mint: &Pubkey,
    usdc_mint: &Pubkey,
    known_alts: &[T],
    store_opt: Option<&AccountStore>,
    option_b: bool,
) -> Option<DecodedClientSwapBatch> {
    if raw_bytes.first() == Some(&0x81) {
        return decode_tx_v1_simd0385(
            raw_bytes,
            universe,
            wsol_mint,
            usdc_mint,
            store_opt,
            option_b,
        );
    }
    decode_as_message(
        raw_bytes,
        universe,
        wsol_mint,
        usdc_mint,
        known_alts,
        store_opt,
        option_b,
    )
    .or_else(|| {
        let mut c = 0usize;
        let num_sigs = read_compact_u16(raw_bytes, &mut c)?;
        if num_sigs == 0 || num_sigs > 16 {
            return None;
        }
        let msg_start = c.checked_add(num_sigs.checked_mul(64)?)?;
        let msg_slice = raw_bytes.get(msg_start..)?;
        decode_as_message(
            msg_slice,
            universe,
            wsol_mint,
            usdc_mint,
            known_alts,
            store_opt,
            option_b,
        )
    })
}

fn decode_tx_v1_simd0385(
    raw_bytes: &[u8],
    universe: &PoolUniverse,
    wsol_mint: &Pubkey,
    usdc_mint: &Pubkey,
    store_opt: Option<&AccountStore>,
    option_b: bool,
) -> Option<DecodedClientSwapBatch> {
    if raw_bytes.first() != Some(&0x81) {
        return None;
    }
    let num_req = usize::from(*raw_bytes.get(1)?);
    let num_ro_sig = usize::from(*raw_bytes.get(2)?);
    let num_ro_nonsig = usize::from(*raw_bytes.get(3)?);
    if num_req == 0 || num_req > 64 || num_ro_sig > num_req {
        return None;
    }
    let mask = u32::from_le_bytes(raw_bytes.get(4..8)?.try_into().ok()?);
    if (mask & !0x1F) != 0 || ((mask & 0b11) != 0 && (mask & 0b11) != 0b11) {
        return None;
    }
    let n_ixs = usize::from(*raw_bytes.get(40)?);
    let n_addr = usize::from(*raw_bytes.get(41)?);
    if n_addr == 0
        || n_addr > 64
        || num_req > n_addr
        || n_ixs > 64
        || num_req.saturating_add(num_ro_nonsig) > n_addr
    {
        return None;
    }
    let addrs_start = 42usize;
    let addrs_end = addrs_start.checked_add(n_addr.checked_mul(32)?)?;
    let addrs_slice = raw_bytes.get(addrs_start..addrs_end)?;
    let cfg_end = addrs_end.checked_add((mask.count_ones() as usize).checked_mul(4)?)?;
    let hdrs_end = cfg_end.checked_add(n_ixs.checked_mul(4)?)?;
    let hdrs = raw_bytes.get(cfg_end..hdrs_end)?;

    let mut payload_cur = hdrs_end;
    let mut wire_ixs: SmallVec<[WireIx<'_>; 12]> = SmallVec::with_capacity(n_ixs.min(12));
    for i in 0..n_ixs {
        let h = &hdrs[i * 4..i * 4 + 4];
        let prog_idx = usize::from(h[0]);
        let acct_len = usize::from(h[1]);
        let data_len = usize::from(u16::from_le_bytes([h[2], h[3]]));
        let acct_end = payload_cur.checked_add(acct_len)?;
        let acct_indices = raw_bytes.get(payload_cur..acct_end)?;
        let data_end = acct_end.checked_add(data_len)?;
        let ix_data = raw_bytes.get(acct_end..data_end)?;
        payload_cur = data_end;
        if prog_idx >= n_addr || acct_indices.iter().any(|&a| usize::from(a) >= n_addr) {
            return None;
        }
        wire_ixs.push(WireIx {
            prog_idx,
            acct_indices,
            ix_data,
        });
    }
    if payload_cur.checked_add(num_req.checked_mul(64)?)? != raw_bytes.len() {
        return None;
    }

    let resolve_key_at = |idx: usize| -> Option<Pubkey> {
        let off = idx.checked_mul(32)?;
        let mut b = [0u8; 32];
        b.copy_from_slice(addrs_slice.get(off..off + 32)?);
        Some(Pubkey::from(b))
    };
    let num_writable_sig = num_req.saturating_sub(num_ro_sig);
    let nonsig_writable_end = n_addr.saturating_sub(num_ro_nonsig);
    let is_writable_at = |idx: usize| -> bool {
        idx < num_writable_sig || (idx >= num_req && idx < nonsig_writable_end)
    };

    scan_wire_ixs_for_client_swap(
        &wire_ixs,
        &resolve_key_at,
        &is_writable_at,
        universe,
        wsol_mint,
        usdc_mint,
        store_opt,
        option_b,
    )
}

fn collect_ephemeral_token_account_mints<F>(
    wire_ixs: &[WireIx<'_>],
    resolve_key_at: &F,
    wsol_mint: &Pubkey,
) -> SmallVec<[(Pubkey, Pubkey); 4]>
where
    F: Fn(usize) -> Option<Pubkey>,
{
    const SYSTEM_PROGRAM: Pubkey = solana_sdk::pubkey!("11111111111111111111111111111111");
    const SPL_TOKEN: Pubkey = solana_sdk::pubkey!("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
    const TOKEN_2022: Pubkey = solana_sdk::pubkey!("TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb");
    const ATA_PROGRAM: Pubkey =
        solana_sdk::pubkey!("ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL");

    let mut out: SmallVec<[(Pubkey, Pubkey); 4]> = SmallVec::new();
    let mut sys_transfer_dests: SmallVec<[Pubkey; 4]> = SmallVec::new();
    let mut spl_closed_accts: SmallVec<[Pubkey; 4]> = SmallVec::new();
    let mut record = |acct: Pubkey, mint: Pubkey| {
        if acct == COLD_CLIENT_ALT_SENTINEL || mint == COLD_CLIENT_ALT_SENTINEL {
            return;
        }
        if let Some((_, existing_mint)) = out.iter_mut().find(|(a, _)| *a == acct) {
            if *existing_mint != mint {
                // Contradictory mint binding in same TX -> invalidate to fail closed.
                *existing_mint = Pubkey::default();
            }
        } else if out.len() < 8 {
            out.push((acct, mint));
        }
    };

    for wix in wire_ixs {
        let Some(prog_pk) = resolve_key_at(wix.prog_idx) else {
            continue;
        };
        if prog_pk == SYSTEM_PROGRAM
            && wix.ix_data.len() >= 12
            && wix.ix_data[..4] == 2u32.to_le_bytes()
            && wix.acct_indices.len() >= 2
        {
            if let Some(dest) = resolve_key_at(usize::from(wix.acct_indices[1])) {
                if dest != COLD_CLIENT_ALT_SENTINEL
                    && !sys_transfer_dests.contains(&dest)
                    && sys_transfer_dests.len() < 8
                {
                    sys_transfer_dests.push(dest);
                }
            }
        } else if prog_pk == SPL_TOKEN || prog_pk == TOKEN_2022 {
            match wix.ix_data.first().copied() {
                // InitializeAccount (1), InitializeAccount2 (16), InitializeAccount3 (18): acct[0]=account, acct[1]=mint
                Some(1) | Some(16) | Some(18) if wix.acct_indices.len() >= 2 => {
                    if let (Some(acct), Some(mint)) = (
                        resolve_key_at(usize::from(wix.acct_indices[0])),
                        resolve_key_at(usize::from(wix.acct_indices[1])),
                    ) {
                        record(acct, mint);
                    }
                }
                // TransferChecked (12): acct[0]=src, acct[1]=mint, acct[2]=dst
                Some(12) if wix.acct_indices.len() >= 3 => {
                    if let Some(mint) = resolve_key_at(usize::from(wix.acct_indices[1])) {
                        if let Some(src) = resolve_key_at(usize::from(wix.acct_indices[0])) {
                            record(src, mint);
                        }
                        if let Some(dst) = resolve_key_at(usize::from(wix.acct_indices[2])) {
                            record(dst, mint);
                        }
                    }
                }
                // SyncNative (17): only valid on native WSOL SPL Token accounts!
                Some(17) if prog_pk == SPL_TOKEN && !wix.acct_indices.is_empty() => {
                    if let Some(acct) = resolve_key_at(usize::from(wix.acct_indices[0])) {
                        record(acct, *wsol_mint);
                    }
                }
                // CloseAccount (9) on SPL_TOKEN when paired with SystemTransfer -> temporary WSOL account
                Some(9) if prog_pk == SPL_TOKEN && !wix.acct_indices.is_empty() => {
                    if let Some(acct) = resolve_key_at(usize::from(wix.acct_indices[0])) {
                        if acct != COLD_CLIENT_ALT_SENTINEL
                            && !spl_closed_accts.contains(&acct)
                            && spl_closed_accts.len() < 8
                        {
                            spl_closed_accts.push(acct);
                        }
                    }
                }
                _ => {}
            }
        } else if prog_pk == ATA_PROGRAM
            && (wix.ix_data.is_empty() || wix.ix_data == [0] || wix.ix_data == [1])
            && wix.acct_indices.len() >= 4
        {
            if let (Some(ata), Some(mint)) = (
                resolve_key_at(usize::from(wix.acct_indices[1])),
                resolve_key_at(usize::from(wix.acct_indices[3])),
            ) {
                record(ata, mint);
            }
        }
    }
    for acct in spl_closed_accts {
        if sys_transfer_dests.contains(&acct) {
            record(acct, *wsol_mint);
        }
    }
    out.retain(|(_, m)| *m != Pubkey::default());
    out
}

#[inline]
fn ceil_div_u128(num: u128, den: u128) -> Option<u128> {
    if den == 0 {
        return None;
    }
    num.checked_add(den)?.checked_sub(1)?.checked_div(den)
}

#[inline]
fn abs_diff_u64(a: u64, b: u64) -> u64 {
    a.abs_diff(b)
}

fn hydrate_pool_for_decoder(meta: &CuratedPoolMeta, store_opt: Option<&AccountStore>) -> Option<PoolStateEnum> {
    let st = store_opt?;
    let slot = st.max_slot();
    let ts_opt = crate::blackbox_v0::read_passive_sysvar_clock_ts(st);
    match hydrate_pool_state_ro(meta, st, ts_opt, slot, 64, 4) {
        PoolStateEnum::Unready => None,
        other => Some(other),
    }
}

fn invert_pool_input_for_output(
    state: &PoolStateEnum,
    target_out: u64,
    a_to_b: bool,
) -> Option<u64> {
    if target_out == 0 {
        return None;
    }
    match state {
        PoolStateEnum::PumpSwap(ps) => {
            let eff_q = u128::try_from(ps.effective_quote_reserve().ok()?).ok()?;
            let b_res = u128::from(ps.base_reserve);
            let total_bps = u128::from(
                ps.lp_fee_bps
                    .saturating_add(ps.protocol_fee_bps)
                    .saturating_add(if ps.coin_creator != [0u8; 32] {
                        ps.creator_fee_bps
                    } else {
                        0
                    }),
            );
            let out = u128::from(target_out);
            if !a_to_b {
                // quote -> base (`buy_exact_quote_in`): `out = floor(b_res * eff / (eff_q + eff))`
                if out >= b_res {
                    return None;
                }
                let eff_in = ceil_div_u128(eff_q.checked_mul(out)?, b_res.checked_sub(out)?)?;
                let effective_quote = eff_in.saturating_add(1);
                let spendable =
                    ceil_div_u128(effective_quote.checked_mul(10_000u128.checked_add(total_bps)?)?, 10_000)?;
                u64::try_from(spendable).ok()
            } else {
                // base -> quote (`sell`)
                if out >= eff_q {
                    return None;
                }
                let gross_quote = ceil_div_u128(out.checked_mul(10_000)?, 10_000u128.checked_sub(total_bps)?)?;
                if gross_quote >= eff_q {
                    return None;
                }
                let base_in = ceil_div_u128(b_res.checked_mul(gross_quote)?, eff_q.checked_sub(gross_quote)?)?;
                u64::try_from(base_in).ok()
            }
        }
        PoolStateEnum::Core(ep) => match ep.as_ref() {
            ExactPool::RaydiumV4(v4) => {
                let coin = u128::from(v4.coin_vault_amount.checked_sub(v4.need_take_pnl_coin)?);
                let pc = u128::from(v4.pc_vault_amount.checked_sub(v4.need_take_pnl_pc)?);
                let (rin, rout) = if a_to_b { (coin, pc) } else { (pc, coin) };
                let out = u128::from(target_out);
                if out >= rout || v4.swap_fee_denominator == 0 {
                    return None;
                }
                let in_after = ceil_div_u128(rin.checked_mul(out)?, rout.checked_sub(out)?)?;
                let num = u128::from(v4.swap_fee_numerator);
                let den = u128::from(v4.swap_fee_denominator);
                let raw_in = ceil_div_u128(in_after.checked_mul(den)?, den.checked_sub(num)?)?;
                u64::try_from(raw_in).ok()
            }
            ExactPool::RaydiumCpmm(cp) => {
                let (r0, r1) = cp.swap_reserves().ok()?;
                let (rin, rout) = if a_to_b {
                    (u128::from(r0), u128::from(r1))
                } else {
                    (u128::from(r1), u128::from(r0))
                };
                let out = u128::from(target_out);
                if out >= rout {
                    return None;
                }
                let rate = u128::from(cp.trade_fee_rate).saturating_add(if cp.enable_creator_fee {
                    u128::from(cp.creator_fee_rate)
                } else {
                    0
                });
                let d = u128::from(CPMM_FEE_DENOMINATOR);
                let in_after = ceil_div_u128(rin.checked_mul(out)?, rout.checked_sub(out)?)?;
                let raw_in = ceil_div_u128(in_after.checked_mul(d)?, d.checked_sub(rate)?)?;
                u64::try_from(raw_in).ok()
            }
            _ => None,
        },
        PoolStateEnum::Unready => None,
    }
}

/// Zero-alloc `USDC`/`USDT` -> `WSOL` spot estimation using ready `WSOL/USDC` bridge pools in RAM.
fn estimate_wsol_from_usd_spot(
    universe: &PoolUniverse,
    store_opt: Option<&AccountStore>,
    usd_raw: u64,
    wsol_mint: &Pubkey,
    usdc_mint: &Pubkey,
) -> Option<u64> {
    if usd_raw == 0 {
        return None;
    }
    let st = store_opt?;
    let slot = st.max_slot();
    let ts_opt = crate::blackbox_v0::read_passive_sysvar_clock_ts(st);
    const UNIT_USD_RAW: u64 = 1_000_000;
    for &pid in &universe.bridge_pool_ids {
        let Some(meta) = universe.pools.get(usize::from(pid)) else {
            continue;
        };
        let state = hydrate_pool_state_ro(meta, st, ts_opt, slot, 64, 4);
        if matches!(state, PoolStateEnum::Unready) {
            continue;
        }
        let a_is_usdc = meta.token_a_mint == *usdc_mint && meta.token_b_mint == *wsol_mint;
        let b_is_usdc = meta.token_b_mint == *usdc_mint && meta.token_a_mint == *wsol_mint;
        if !a_is_usdc && !b_is_usdc {
            continue;
        }
        if let Ok(q) = crate::exact_int_solver::quote_pool_state_exact(&state, UNIT_USD_RAW, a_is_usdc) {
            if q.amount_out > 0 {
                let est = u128::from(usd_raw)
                    .checked_mul(u128::from(q.amount_out))?
                    .checked_div(u128::from(UNIT_USD_RAW))?;
                return u64::try_from(est).ok().filter(|&v| v > 0);
            }
        }
    }
    None
}

#[inline]
fn read_u16_le(data: &[u8], off: usize) -> Option<u16> {
    let b: [u8; 2] = data.get(off..off.checked_add(2)?)?.try_into().ok()?;
    Some(u16::from_le_bytes(b))
}

#[inline]
fn read_u64_le(data: &[u8], off: usize) -> Option<u64> {
    let b: [u8; 8] = data.get(off..off.checked_add(8)?)?.try_into().ok()?;
    Some(u64::from_le_bytes(b))
}

#[inline]
fn is_retail_router(pk: &Pubkey) -> bool {
    *pk == JUPITER_V6_PROGRAM
        || *pk == PUMP_APP_PROGRAM
        || *pk == DFLOW_V4_PROGRAM
        || *pk == OKX_DEX_PROGRAM
        || *pk == TITAN_PROGRAM
}

#[inline]
fn is_hub_mint(m: &Pubkey, wsol_mint: &Pubkey, usdc_mint: &Pubkey) -> bool {
    m == wsol_mint || m == usdc_mint || *m == USDT_MINT
}

/// Exact Borsh fixed payload sizes for Jupiter V6 `Swap` enum variants (230 variants,
/// verified against on-chain Anchor IDL `C88XWfp26heEmDkmfSzeXP7Fd7GQJ2j9dDTUsyiZbUTa`).
/// `255` marks variable-length variants handled explicitly in `parse_jup6_route_plan`.
const JUP6_SWAP_FIXED_LEN: [u8; 230] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 1, 1, 1, 1, 0, 0, 1, 0, 1, 1, 0, 0, 1, 1, 16,
    0, 0, 0, 4, 0, 0, 0, 0, 0, 1, 0, 4, 3, 10, 5, 5, 0, 255, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1,
    0, 1, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0, 255, 0, 0, 0, 0, 0, 8, 8, 0, 0, 1, 2, 9,
    0, 1, 0, 0, 0, 0, 1, 1, 0, 0, 0, 0, 0, 0, 0, 255, 1, 0, 1, 1, 0, 0, 1, 255, 0, 0, 0, 0, 1,
    1, 9, 1, 255, 1, 16, 48, 0, 1, 17, 1, 0, 1, 0, 0, 1, 0, 0, 10, 1, 0, 0, 0, 0, 1, 0, 0, 0,
    1, 255, 0, 0, 0, 0, 1, 1, 1, 0, 2, 0, 9, 0, 8, 1, 5, 1, 0, 1, 1, 1, 2, 1, 0, 1, 1, 1, 0, 1,
    0, 0, 1, 1, 0, 0, 1, 1, 255, 1, 57, 65, 2, 0, 1, 81, 2, 1, 1, 1, 0, 1, 1, 0, 1, 0, 0, 0, 1,
    1, 1, 1, 16, 1, 1, 255, 0, 0, 1, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 60, 0, 1,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Jup6DirHint {
    PumpBuyQuoteToBase,
    PumpSellBaseToQuote,
    WhirlpoolAToB(bool),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Jup6RouteStep {
    variant: u8,
    dex: Option<ExecutableDex>,
    dir_hint: Option<Jup6DirHint>,
    bps: u16,
    input_index: u8,
    output_index: u8,
}

#[inline]
fn jup6_variant_to_dex(variant: u8) -> Option<ExecutableDex> {
    match variant {
        7 | 105 => Some(ExecutableDex::RaydiumV4),
        26 | 40 => Some(ExecutableDex::RaydiumClmm),
        46 => Some(ExecutableDex::RaydiumCpmm),
        17 | 47 => Some(ExecutableDex::OrcaWhirlpool),
        // Exclude `PumpWrapped*` bonding-curve variants.
        72 | 73 | 92 | 93 | 99 | 100 | 147 | 148 | 193 | 194 => Some(ExecutableDex::PumpSwap),
        _ => None,
    }
}

#[inline]
fn skip_jup6_remaining_accounts_info(bytes: &[u8], pos: &mut usize) -> Option<()> {
    let len_b: [u8; 4] = bytes.get(*pos..pos.checked_add(4)?)?.try_into().ok()?;
    let slice_cnt = usize::try_from(u32::from_le_bytes(len_b)).ok()?;
    if slice_cnt > 32 {
        return None;
    }
    let next = pos.checked_add(4)?.checked_add(slice_cnt.checked_mul(2)?)?;
    if next > bytes.len() {
        return None;
    }
    *pos = next;
    Some(())
}

/// Zero-alloc Borsh parser for Jupiter V6 `Vec<RoutePlanStep>` / `Vec<RoutePlanStepV2>`.
/// Fails closed on `DynamicV1` (111), `DynamicV2` (146), unknown variants (`>= 230`),
/// malformed variable payloads, or trailing unconsumed bytes.
fn parse_jup6_route_plan(plan_bytes: &[u8], is_v2: bool) -> Option<SmallVec<[Jup6RouteStep; 8]>> {
    if plan_bytes.len() < 4 {
        return None;
    }
    let vec_len_b: [u8; 4] = plan_bytes[0..4].try_into().ok()?;
    let vec_len = usize::try_from(u32::from_le_bytes(vec_len_b)).ok()?;
    if vec_len == 0 || vec_len > 16 {
        return None;
    }
    let mut pos = 4usize;
    let mut steps: SmallVec<[Jup6RouteStep; 8]> = SmallVec::new();
    for _ in 0..vec_len {
        let variant = *plan_bytes.get(pos)?;
        pos = pos.checked_add(1)?;
        if usize::from(variant) >= JUP6_SWAP_FIXED_LEN.len() || variant == 111 || variant == 146 {
            return None;
        }
        let mut dir_hint: Option<Jup6DirHint> = match variant {
            72 | 92 | 99 | 147 | 193 => Some(Jup6DirHint::PumpBuyQuoteToBase),
            73 | 93 | 100 | 148 | 194 => Some(Jup6DirHint::PumpSellBaseToQuote),
            _ => None,
        };
        let fixed = JUP6_SWAP_FIXED_LEN[usize::from(variant)];
        if fixed != 255 {
            if variant == 17 {
                let ab = *plan_bytes.get(pos)?;
                if ab > 1 {
                    return None;
                }
                dir_hint = Some(Jup6DirHint::WhirlpoolAToB(ab == 1));
            }
            pos = pos.checked_add(usize::from(fixed))?;
            if pos > plan_bytes.len() {
                return None;
            }
        } else {
            match variant {
                47 | 103 => {
                    // WhirlpoolSwapV2 / DefiTuna: bool + Option<RemainingAccountsInfo>
                    let ab = *plan_bytes.get(pos)?;
                    if ab > 1 {
                        return None;
                    }
                    if variant == 47 {
                        dir_hint = Some(Jup6DirHint::WhirlpoolAToB(ab == 1));
                    }
                    let tag = *plan_bytes.get(pos.checked_add(1)?)?;
                    pos = pos.checked_add(2)?;
                    match tag {
                        0 => {}
                        1 => skip_jup6_remaining_accounts_info(plan_bytes, &mut pos)?,
                        _ => return None,
                    }
                }
                75 | 210 => {
                    // MeteoraDlmmSwapV2 / MeteoraDlmmPro: RemainingAccountsInfo
                    skip_jup6_remaining_accounts_info(plan_bytes, &mut pos)?;
                }
                120 => {
                    // JupiterRfqV2: Side(u8) + bytes(u32 len + payload)
                    pos = pos.checked_add(1)?;
                    let len_b: [u8; 4] = plan_bytes.get(pos..pos.checked_add(4)?)?.try_into().ok()?;
                    let blen = usize::try_from(u32::from_le_bytes(len_b)).ok()?;
                    pos = pos.checked_add(4)?.checked_add(blen)?;
                    if pos > plan_bytes.len() {
                        return None;
                    }
                }
                183 => {
                    // PerenaStarV2TrancheWithdrawFromExternal: kind(u8) + Option<u8>
                    let tag = *plan_bytes.get(pos.checked_add(1)?)?;
                    pos = pos.checked_add(2)?;
                    match tag {
                        0 => {}
                        1 => {
                            pos = pos.checked_add(1)?;
                            if pos > plan_bytes.len() {
                                return None;
                            }
                        }
                        _ => return None,
                    }
                }
                _ => return None,
            }
        }
        let bps = if is_v2 {
            let b = read_u16_le(plan_bytes, pos)?;
            pos = pos.checked_add(2)?;
            b
        } else {
            let pct = *plan_bytes.get(pos)?;
            pos = pos.checked_add(1)?;
            u16::from(pct.min(100)) * 100
        };
        let input_index = *plan_bytes.get(pos)?;
        let output_index = *plan_bytes.get(pos.checked_add(1)?)?;
        pos = pos.checked_add(2)?;
        steps.push(Jup6RouteStep {
            variant,
            dex: jup6_variant_to_dex(variant),
            dir_hint,
            bps,
            input_index,
            output_index,
        });
    }
    if pos != plan_bytes.len() {
        return None;
    }
    Some(steps)
}

/// Propagate effective input share (in bps of total tx `in_amount`, max `10_000`) through
/// Jupiter V6's topological `RoutePlan` DAG using zero heap allocations (`<= 16` steps).
/// Fixes split+multi-hop amplification where a 2nd-hop step has local `bps = 10_000` (100% of
/// an intermediate token `input_index > 0` that only received e.g. `4999` bps from `input_index = 0`).
#[inline]
fn compute_jup6_effective_bps(steps: &[Jup6RouteStep]) -> Option<([u16; 16], [u32; 16])> {
    if steps.is_empty() || steps.len() > 16 {
        return None;
    }
    let mut flow_bps = [0u32; 16];
    let mut step_eff = [0u16; 16];
    flow_bps[0] = 10_000;
    for (idx, s) in steps.iter().enumerate() {
        let in_i = usize::from(s.input_index);
        let out_i = usize::from(s.output_index);
        if in_i >= 16 || out_i >= 16 || in_i == out_i {
            return None;
        }
        let avail = flow_bps[in_i];
        let eff = ((u64::from(avail) * u64::from(s.bps.min(10_000))) / 10_000) as u32;
        step_eff[idx] = eff.min(10_000) as u16;
        flow_bps[out_i] = flow_bps[out_i].saturating_add(eff).min(10_000);
    }
    Some((step_eff, flow_bps))
}

#[inline]
fn resolve_last_hop_wsol_input(
    meta: &CuratedPoolMeta,
    universe: &PoolUniverse,
    store_opt: Option<&AccountStore>,
    usd_in_scaled: u64,
    quoted_out_leg: u64,
    is_exclusive_full_dst: bool,
    client_a_to_b: bool,
    wsol_mint: &Pubkey,
    usdc_mint: &Pubkey,
) -> Option<u64> {
    let spot_est = estimate_wsol_from_usd_spot(universe, store_opt, usd_in_scaled, wsol_mint, usdc_mint);
    let inv_est = if quoted_out_leg > 0 {
        hydrate_pool_for_decoder(meta, store_opt)
            .and_then(|st| invert_pool_input_for_output(&st, quoted_out_leg, client_a_to_b))
    } else {
        None
    };
    let max_div_bps: u128 = if is_exclusive_full_dst { 500 } else { 800 };
    match (spot_est, inv_est) {
        (Some(spot), Some(inv)) => {
            let max_v = spot.max(inv);
            if max_v == 0 {
                return None;
            }
            // Cross-check spot vs curve inversion (`> 5%` full / `> 8%` split = abort to protect All-Pay).
            let div_bps = u128::from(abs_diff_u64(spot, inv)) * 10_000 / u128::from(max_v);
            if div_bps > max_div_bps {
                return None;
            }
            Some(spot.min(inv))
        }
        (Some(spot), None) => Some(spot),
        (None, Some(inv)) if is_exclusive_full_dst => Some(inv),
        _ => None,
    }
}

/// Fail-closed unique non-hub pool lookup for retail router instructions.
/// - Excludes hub-hub pools (`WSOL`/`USDC`/`USDT` pairs such as `7Xawhb` and `7TbGqz`).
/// - When `required_dex` is `Some(d)`, strictly rejects pools of any other DEX (zero fallback).
/// - Fails closed (`None`) if more than 1 distinct matching pool appears in `acct_indices`.
fn find_unique_non_hub_pool_in_ix<F>(
    acct_indices: &[u8],
    key_at: &F,
    universe: &PoolUniverse,
    wsol_mint: &Pubkey,
    usdc_mint: &Pubkey,
    required_dex: Option<ExecutableDex>,
) -> Option<u16>
where
    F: Fn(usize) -> Option<Pubkey>,
{
    let mut matched: Option<u16> = None;
    for &a_idx in acct_indices {
        let Some(pk) = key_at(usize::from(a_idx)) else {
            continue;
        };
        let Some(&pid) = universe.pool_index_by_pk.get(&pk) else {
            continue;
        };
        let Some(meta) = universe.pools.get(usize::from(pid)) else {
            continue;
        };
        if is_hub_mint(&meta.token_a_mint, wsol_mint, usdc_mint)
            && is_hub_mint(&meta.token_b_mint, wsol_mint, usdc_mint)
        {
            continue;
        }
        if required_dex.is_some_and(|d| meta.dex != d) {
            continue;
        }
        match matched {
            None => matched = Some(pid),
            Some(prev) if prev == pid => {}
            Some(_) => return None, // Ambiguous multi-pool router instruction -> fail closed.
        }
    }
    matched
}

fn ix_contains_key<F>(acct_indices: &[u8], key_at: &F, target: &Pubkey) -> bool
where
    F: Fn(usize) -> Option<Pubkey>,
{
    acct_indices
        .iter()
        .any(|&i| key_at(usize::from(i)).as_ref() == Some(target))
}

#[allow(clippy::too_many_arguments)]
fn build_decoded_for_pool(
    pool_id: u16,
    meta: &CuratedPoolMeta,
    amount_in_raw: u64,
    min_out_raw: u64,
    client_a_to_b: bool,
    wsol_mint: &Pubkey,
    usdc_mint: &Pubkey,
) -> Option<DecodedClientSwap> {
    if amount_in_raw == 0 {
        return None;
    }
    let a_hub = &meta.token_a_mint == wsol_mint || &meta.token_a_mint == usdc_mint;
    let non_hub_mint = if !a_hub {
        meta.token_a_mint
    } else {
        meta.token_b_mint
    };
    Some(DecodedClientSwap {
        pool_id,
        non_hub_mint,
        amount_in_raw,
        min_out_raw,
        sqrt_price_limit_x64: 0,
        client_a_to_b,
    })
}

#[inline]
fn lookup_token_account_mint(
    acct: &Pubkey,
    ephemeral_mints: &[(Pubkey, Pubkey)],
    store_opt: Option<&AccountStore>,
) -> Option<Pubkey> {
    if let Some((_, m)) = ephemeral_mints.iter().find(|(a, _)| a == acct) {
        return Some(*m);
    }
    let raw = store_opt?.get(&acct.to_bytes())?;
    if raw.len() >= 64 {
        let arr: [u8; 32] = raw[0..32].try_into().ok()?;
        return Some(Pubkey::new_from_array(arr));
    }
    None
}

#[allow(clippy::too_many_arguments)]
fn decode_jupiter_v6_ix<F>(
    acct_indices: &[u8],
    data: &[u8],
    key_at: &F,
    universe: &PoolUniverse,
    wsol_mint: &Pubkey,
    usdc_mint: &Pubkey,
    ephemeral_mints: &[(Pubkey, Pubkey)],
    store_opt: Option<&AccountStore>,
) -> Option<DecodedClientSwap>
where
    F: Fn(usize) -> Option<Pubkey>,
{
    if data.len() < 24 {
        return None;
    }
    let disc: [u8; 8] = data[..8].try_into().ok()?;
    let (in_amount, quoted_out, slippage_bps, plan_bytes, is_v2, src_mint_opt, dst_mint_opt, exact_out_mode) =
        if disc == JUP6_ROUTE_V2_DISC || disc == JUP6_ROUTE_V2_ATT_DISC {
            let att_tail = if disc == JUP6_ROUTE_V2_ATT_DISC { 74 } else { 0 };
            if data.len() < 34 + att_tail || acct_indices.len() < 10 {
                return None;
            }
            (
                read_u64_le(data, 8)?,
                read_u64_le(data, 16)?,
                read_u16_le(data, 24)?,
                data.get(30..data.len().checked_sub(att_tail)?)?,
                true,
                key_at(usize::from(acct_indices[3])),
                key_at(usize::from(acct_indices[4])),
                false,
            )
        } else if disc == JUP6_SHARED_ROUTE_V2_DISC || disc == JUP6_SHARED_ROUTE_V2_ATT_DISC {
            let att_tail = if disc == JUP6_SHARED_ROUTE_V2_ATT_DISC { 74 } else { 0 };
            if data.len() < 35 + att_tail || acct_indices.len() < 12 {
                return None;
            }
            (
                read_u64_le(data, 9)?,
                read_u64_le(data, 17)?,
                read_u16_le(data, 25)?,
                data.get(31..data.len().checked_sub(att_tail)?)?,
                true,
                key_at(usize::from(acct_indices[6])),
                key_at(usize::from(acct_indices[7])),
                false,
            )
        } else if disc == JUP6_ROUTE_V1_DISC {
            if data.len() < 31 || acct_indices.len() < 9 {
                return None;
            }
            let len = data.len();
            let src_m = key_at(usize::from(acct_indices[2])).and_then(|ata| {
                lookup_token_account_mint(&ata, ephemeral_mints, store_opt)
            });
            (
                read_u64_le(data, len - 19)?,
                read_u64_le(data, len - 11)?,
                read_u16_le(data, len - 3)?,
                data.get(8..len.checked_sub(19)?)?,
                false,
                src_m,
                key_at(usize::from(acct_indices[5])),
                false,
            )
        } else if disc == JUP6_SHARED_ROUTE_V1_DISC {
            if data.len() < 32 || acct_indices.len() < 13 {
                return None;
            }
            let len = data.len();
            (
                read_u64_le(data, len - 19)?,
                read_u64_le(data, len - 11)?,
                read_u16_le(data, len - 3)?,
                data.get(9..len.checked_sub(19)?)?,
                false,
                key_at(usize::from(acct_indices[7])),
                key_at(usize::from(acct_indices[8])),
                false,
            )
        } else if disc == JUP6_EXACT_OUT_V2_DISC && data.len() >= 34 && acct_indices.len() >= 10 {
            (
                read_u64_le(data, 16)?,
                read_u64_le(data, 8)?,
                read_u16_le(data, 24)?,
                data.get(30..)?,
                true,
                key_at(usize::from(acct_indices[3])),
                key_at(usize::from(acct_indices[4])),
                true,
            )
        } else if disc == JUP6_SHARED_EXACT_OUT_V2_DISC && data.len() >= 35 && acct_indices.len() >= 12 {
            (
                read_u64_le(data, 17)?,
                read_u64_le(data, 9)?,
                read_u16_le(data, 25)?,
                data.get(31..)?,
                true,
                key_at(usize::from(acct_indices[6])),
                key_at(usize::from(acct_indices[7])),
                true,
            )
        } else if disc == JUP6_EXACT_OUT_V1_DISC && data.len() >= 31 && acct_indices.len() >= 11 {
            let len = data.len();
            (
                read_u64_le(data, len - 11)?,
                read_u64_le(data, len - 19)?,
                read_u16_le(data, len - 3)?,
                data.get(8..len.checked_sub(19)?)?,
                false,
                key_at(usize::from(acct_indices[5])),
                key_at(usize::from(acct_indices[6])),
                true,
            )
        } else if disc == JUP6_SHARED_EXACT_OUT_V1_DISC && data.len() >= 32 && acct_indices.len() >= 13 {
            let len = data.len();
            (
                read_u64_le(data, len - 11)?,
                read_u64_le(data, len - 19)?,
                read_u16_le(data, len - 3)?,
                data.get(9..len.checked_sub(19)?)?,
                false,
                key_at(usize::from(acct_indices[7])),
                key_at(usize::from(acct_indices[8])),
                true,
            )
        } else {
            return None;
        };

    // Parse full Borsh `route_plan` and fail closed on `DynamicV1`/`DynamicV2` or unused pools.
    let steps = parse_jup6_route_plan(plan_bytes, is_v2)?;
    let (step_eff_bps, flow_bps) = compute_jup6_effective_bps(&steps)?;
    let pid = find_unique_non_hub_pool_in_ix(acct_indices, key_at, universe, wsol_mint, usdc_mint, None)?;
    let meta = universe.pools.get(usize::from(pid))?;

    let mut same_dex_steps: smallvec::SmallVec<[(usize, Jup6RouteStep); 4]> =
        smallvec::SmallVec::new();
    let mut has_zero_bps_same_dex = false;
    for (idx, step) in steps.iter().enumerate() {
        if step.dex == Some(meta.dex) {
            if step.bps > 0 {
                same_dex_steps.push((idx, *step));
            } else {
                has_zero_bps_same_dex = true;
            }
        }
    }
    let is_final_step = |idx: usize, out_idx: u8| -> bool {
        !steps
            .iter()
            .enumerate()
            .any(|(i, s)| i > idx && s.input_index == out_idx)
    };
    let (matched_idx, step) = match same_dex_steps.as_slice() {
        [] => return None,
        &[(idx, s)] => (idx, s),
        &[(idx_a, sa), (idx_b, sb)] => {
            // Safe fail-closed widening: allow 2 active steps on `meta.dex` ONLY when:
            // 1) there is NO 0-bps step on `meta.dex` (which could inject `meta` unused into `acct_indices`),
            // 2) `acct_indices` contains a UNIQUE curated `WSOL/USDC` hub-bridge pool on `meta.dex`,
            // 3) the two steps directly chain `(MEME -> hub_a -> hub_b)` or `(hub_b -> hub_a -> MEME)`
            //    with `meta_step.output_index == bridge_step.input_index` (or reverse), and
            // 4) any `WhirlpoolAToB` direction hint on the bridge step agrees with `bridge_meta`.
            if has_zero_bps_same_dex {
                return None;
            }
            let mut bridge_pid_opt: Option<u16> = None;
            for &a_idx in acct_indices {
                if let Some(p) = key_at(usize::from(a_idx))
                    .and_then(|pk| universe.pool_index_by_pk.get(&pk).copied())
                {
                    if let Some(m) = universe.pools.get(usize::from(p)) {
                        if m.dex == meta.dex
                            && is_hub_mint(&m.token_a_mint, wsol_mint, usdc_mint)
                            && is_hub_mint(&m.token_b_mint, wsol_mint, usdc_mint)
                        {
                            match bridge_pid_opt {
                                None => bridge_pid_opt = Some(p),
                                Some(prev) if prev == p => {}
                                Some(_) => return None, // Ambiguous: >1 curated hub-bridge pool on same DEX.
                            }
                        }
                    }
                }
            }
            let bridge_meta = universe.pools.get(usize::from(bridge_pid_opt?))?;
            let (Some(sm), Some(dm)) = (src_mint_opt, dst_mint_opt) else {
                return None;
            };
            let (meta_hub, meta_non_hub) = if is_hub_mint(&meta.token_a_mint, wsol_mint, usdc_mint)
                && !is_hub_mint(&meta.token_b_mint, wsol_mint, usdc_mint)
            {
                (meta.token_a_mint, meta.token_b_mint)
            } else if is_hub_mint(&meta.token_b_mint, wsol_mint, usdc_mint)
                && !is_hub_mint(&meta.token_a_mint, wsol_mint, usdc_mint)
            {
                (meta.token_b_mint, meta.token_a_mint)
            } else {
                return None;
            };
            let bridge_dir_ok = |bridge_step: Jup6RouteStep, in_hub: Pubkey, out_hub: Pubkey| -> bool {
                let expected_a_to_b = if bridge_meta.token_a_mint == in_hub
                    && bridge_meta.token_b_mint == out_hub
                {
                    true
                } else if bridge_meta.token_b_mint == in_hub
                    && bridge_meta.token_a_mint == out_hub
                {
                    false
                } else {
                    return false;
                };
                match bridge_step.dir_hint {
                    Some(Jup6DirHint::WhirlpoolAToB(h)) => h == expected_a_to_b,
                    _ => true,
                }
            };
            let a_starts = sa.input_index == 0;
            let b_starts = sb.input_index == 0;
            let a_final = is_final_step(idx_a, sa.output_index);
            let b_final = is_final_step(idx_b, sb.output_index);
            if sm == meta_non_hub
                && is_hub_mint(&dm, wsol_mint, usdc_mint)
                && dm != meta.token_a_mint
                && dm != meta.token_b_mint
            {
                // `MEME -> hub_a (meta) -> hub_b (bridge)`: must directly chain `meta.out == bridge.in`.
                if a_starts
                    && !a_final
                    && !b_starts
                    && b_final
                    && idx_a < idx_b
                    && sa.output_index == sb.input_index
                    && bridge_dir_ok(sb, meta_hub, dm)
                {
                    (idx_a, sa)
                } else if b_starts
                    && !b_final
                    && !a_starts
                    && a_final
                    && idx_b < idx_a
                    && sb.output_index == sa.input_index
                    && bridge_dir_ok(sa, meta_hub, dm)
                {
                    (idx_b, sb)
                } else {
                    return None;
                }
            } else if dm == meta_non_hub
                && is_hub_mint(&sm, wsol_mint, usdc_mint)
                && sm != meta.token_a_mint
                && sm != meta.token_b_mint
            {
                // `hub_b (bridge) -> hub_a -> MEME (meta)`: must directly chain `bridge.out == meta.in`.
                if a_final
                    && !a_starts
                    && b_starts
                    && !b_final
                    && idx_b < idx_a
                    && sb.output_index == sa.input_index
                    && bridge_dir_ok(sb, sm, meta_hub)
                {
                    (idx_a, sa)
                } else if b_final
                    && !b_starts
                    && a_starts
                    && !a_final
                    && idx_a < idx_b
                    && sa.output_index == sb.input_index
                    && bridge_dir_ok(sa, sm, meta_hub)
                {
                    (idx_b, sb)
                } else {
                    return None;
                }
            } else {
                return None;
            }
        }
        _ => return None, // >=3 active steps on same DEX -> fail closed.
    };
    let split = step_eff_bps[matched_idx];
    if split == 0 {
        return None;
    }
    let dst_idx = usize::from(step.output_index);
    let parallel_dst_writers = steps
        .iter()
        .filter(|s| usize::from(s.output_index) == dst_idx && s.bps > 0)
        .count();
    let is_exclusive_full_dst = split == 10_000 && parallel_dst_writers == 1;

    let dir_hint_ok = |a_to_b: bool| -> bool {
        match step.dir_hint {
            None => true,
            Some(Jup6DirHint::WhirlpoolAToB(h)) => h == a_to_b,
            Some(Jup6DirHint::PumpBuyQuoteToBase) => {
                // Quote (WSOL/USDC/USDT) -> Base token
                if is_hub_mint(&meta.token_b_mint, wsol_mint, usdc_mint) {
                    !a_to_b
                } else if is_hub_mint(&meta.token_a_mint, wsol_mint, usdc_mint) {
                    a_to_b
                } else {
                    true
                }
            }
            Some(Jup6DirHint::PumpSellBaseToQuote) => {
                if is_hub_mint(&meta.token_b_mint, wsol_mint, usdc_mint) {
                    a_to_b
                } else if is_hub_mint(&meta.token_a_mint, wsol_mint, usdc_mint) {
                    !a_to_b
                } else {
                    true
                }
            }
        }
    };

    let min_out_slip = |q: u64| -> u64 {
        if exact_out_mode {
            q
        } else {
            let keep = 10_000u128.saturating_sub(u128::from(slippage_bps.min(5_000)));
            (u128::from(q) * keep / 10_000) as u64
        }
    };

    // Case 1: Mono-hop or 1st hop starting from `input_index == 0` and matching `src_mint`.
    if step.input_index == 0 {
        if let Some(sm) = src_mint_opt {
            if sm == meta.token_a_mint || sm == meta.token_b_mint {
                let a_to_b = sm == meta.token_a_mint;
                if !dir_hint_ok(a_to_b) {
                    return None;
                }
                let amt = u64::try_from(u128::from(in_amount) * u128::from(split) / 10_000).ok()?;
                let other = if a_to_b { meta.token_b_mint } else { meta.token_a_mint };
                let min_o =
                    if steps.len() == 1 && dst_mint_opt == Some(other) && is_exclusive_full_dst {
                        min_out_slip(quoted_out)
                    } else {
                        0
                    };
                return build_decoded_for_pool(pid, meta, amt, min_o, a_to_b, wsol_mint, usdc_mint);
            }
        }
    }

    // Case 2: Final hop into `dst_mint` (no subsequent step consumes `step.output_index`).
    let is_final_hop = !steps
        .iter()
        .enumerate()
        .any(|(i, s)| i > matched_idx && s.input_index == step.output_index);
    if is_final_hop {
        if let Some(dm) = dst_mint_opt {
            if dm == meta.token_a_mint || dm == meta.token_b_mint {
                let a_to_b = dm == meta.token_b_mint;
                if !dir_hint_ok(a_to_b) {
                    return None;
                }
                let in_mint = if a_to_b { meta.token_a_mint } else { meta.token_b_mint };
                let dst_total_bps = flow_bps[dst_idx].max(u32::from(split)).max(1);
                let quoted_out_leg = u64::try_from(
                    u128::from(quoted_out) * u128::from(split) / u128::from(dst_total_bps),
                )
                .unwrap_or(0);
                if in_mint == *wsol_mint
                    && matches!(src_mint_opt, Some(m) if m == *usdc_mint || m == USDT_MINT)
                {
                    let usd_scaled =
                        u64::try_from(u128::from(in_amount) * u128::from(split) / 10_000).ok()?;
                    let est_in = resolve_last_hop_wsol_input(
                        meta,
                        universe,
                        store_opt,
                        usd_scaled,
                        quoted_out_leg,
                        is_exclusive_full_dst,
                        a_to_b,
                        wsol_mint,
                        usdc_mint,
                    )?;
                    let min_o = if is_exclusive_full_dst {
                        min_out_slip(quoted_out)
                    } else {
                        0
                    };
                    return build_decoded_for_pool(
                        pid,
                        meta,
                        est_in,
                        min_o,
                        a_to_b,
                        wsol_mint,
                        usdc_mint,
                    );
                } else if is_exclusive_full_dst && quoted_out > 0 {
                    if let Some(st) = hydrate_pool_for_decoder(meta, store_opt) {
                        if let Some(inv) = invert_pool_input_for_output(&st, quoted_out, a_to_b) {
                            return build_decoded_for_pool(
                                pid,
                                meta,
                                inv,
                                min_out_slip(quoted_out),
                                a_to_b,
                                wsol_mint,
                                usdc_mint,
                            );
                        }
                    }
                }
            }
        }
    }
    None
}

#[allow(clippy::too_many_arguments)]
fn decode_pump_app_ix<F>(
    acct_indices: &[u8],
    data: &[u8],
    key_at: &F,
    universe: &PoolUniverse,
    wsol_mint: &Pubkey,
    usdc_mint: &Pubkey,
    ephemeral_mints: &[(Pubkey, Pubkey)],
    fee_payer_opt: Option<Pubkey>,
    store_opt: Option<&AccountStore>,
) -> Option<DecodedClientSwap>
where
    F: Fn(usize) -> Option<Pubkey>,
{
    if data.len() < 24 {
        return None;
    }
    let disc: [u8; 8] = data[..8].try_into().ok()?;
    let pid = find_unique_non_hub_pool_in_ix(
        acct_indices,
        key_at,
        universe,
        wsol_mint,
        usdc_mint,
        Some(ExecutableDex::PumpSwap),
    )?;
    let meta = universe.pools.get(usize::from(pid))?;
    if meta.dex != ExecutableDex::PumpSwap {
        return None;
    }

    if disc == PUMP_APP_DIRECT_BUY_DISC || disc == PUMP_APP_DIRECT_SELL_DISC {
        let amt = read_u64_le(data, 8)?;
        let min_out = read_u64_le(data, 16)?;
        let wsol_is_b = meta.token_b_mint == *wsol_mint;
        let wsol_is_a = meta.token_a_mint == *wsol_mint;
        let a_to_b = if disc == PUMP_APP_DIRECT_BUY_DISC {
            // Buying token with WSOL quote -> base (`!base_is_a`)
            if wsol_is_b {
                false
            } else if wsol_is_a {
                true
            } else {
                return None;
            }
        } else {
            // Selling token base -> WSOL quote (`base_is_a`)
            if wsol_is_b {
                true
            } else if wsol_is_a {
                false
            } else {
                return None;
            }
        };
        let _ = (ephemeral_mints, fee_payer_opt);
        return build_decoded_for_pool(pid, meta, amt, min_out, a_to_b, wsol_mint, usdc_mint);
    }

    if disc == PUMP_APP_EMB_JUP_A_DISC
        || disc == PUMP_APP_EMB_JUP_B_DISC
        || disc == PUMP_APP_EMB_JUP_C_DISC
    {
        // Embedded JUP6 route_v2 / shared_accounts_route_v2 payload inside Pump App args.
        let mut emb: Option<(usize, bool)> = None;
        if let Some(pos) = data[16..]
            .windows(8)
            .position(|w| w == JUP6_ROUTE_V2_DISC || w == JUP6_SHARED_ROUTE_V2_DISC)
        {
            let off = 16 + pos;
            let shared = data[off..off + 8] == JUP6_SHARED_ROUTE_V2_DISC;
            emb = Some((off, shared));
        }
        let (off, shared) = emb?;
        let base_off = off + if shared { 9 } else { 8 };
        let jup_in = read_u64_le(data, base_off)?;
        let jup_qout = read_u64_le(data, base_off + 8)?;
        let outer_in = read_u64_le(data, 8)?;
        let outer_min_out = read_u64_le(data, 16)?;
        let wsol_is_b = meta.token_b_mint == *wsol_mint;
        let wsol_is_a = meta.token_a_mint == *wsol_mint;
        if !wsol_is_a && !wsol_is_b {
            return None;
        }
        if outer_in == jup_in {
            // Pattern `e034828d` (Cas #4) / `3c5e474a`: USDC -> JUP6 -> WSOL -> PumpSwap(Token).
            let a_to_b = wsol_is_a; // WSOL -> non-hub token
            let est_in = if ix_contains_key(acct_indices, key_at, usdc_mint) {
                if let Some(spot) =
                    estimate_wsol_from_usd_spot(universe, store_opt, outer_in, wsol_mint, usdc_mint)
                {
                    let max_v = spot.max(jup_qout).max(1);
                    let div_bps = u128::from(abs_diff_u64(spot, jup_qout)) * 10_000 / u128::from(max_v);
                    if div_bps > 500 {
                        return None;
                    }
                    spot.min(jup_qout)
                } else {
                    jup_qout
                }
            } else {
                jup_qout
            };
            let _ = outer_min_out;
            return build_decoded_for_pool(pid, meta, est_in, 0, a_to_b, wsol_mint, usdc_mint);
        } else {
            // Pattern `34213c1e`: Token -> PumpSwap(Token -> WSOL) -> JUP6(WSOL -> USDC).
            let a_to_b = wsol_is_b; // non-hub token -> WSOL
            return build_decoded_for_pool(pid, meta, jup_in, 0, a_to_b, wsol_mint, usdc_mint);
        }
    }
    None
}

fn decode_dflow_v4_ix<F>(
    acct_indices: &[u8],
    data: &[u8],
    key_at: &F,
    universe: &PoolUniverse,
    wsol_mint: &Pubkey,
    usdc_mint: &Pubkey,
    store_opt: Option<&AccountStore>,
) -> Option<DecodedClientSwap>
where
    F: Fn(usize) -> Option<Pubkey>,
{
    if data.len() < 34 || data[..8] != ANCHOR_SWAP_V1_DISC {
        return None;
    }
    let len = data.len();
    let op = data[len - 22];
    // Strict fail-closed: only proven PumpSwap tail actions (`0x52` buy / `0x53` sell).
    if op != 0x52 && op != 0x53 {
        return None;
    }
    let pid = find_unique_non_hub_pool_in_ix(
        acct_indices,
        key_at,
        universe,
        wsol_mint,
        usdc_mint,
        Some(ExecutableDex::PumpSwap),
    )?;
    let meta = universe.pools.get(usize::from(pid))?;
    let amt = read_u64_le(data, len - 21)?;
    let quoted_out = read_u64_le(data, len - 12)?;
    let wsol_is_b = meta.token_b_mint == *wsol_mint;
    let wsol_is_a = meta.token_a_mint == *wsol_mint;
    if !wsol_is_a && !wsol_is_b {
        return None;
    }
    let a_to_b = if op == 0x52 {
        // `0x52`: quote -> base (`WSOL -> Token` on Cas #5)
        wsol_is_a
    } else {
        wsol_is_b
    };
    // Sanity cross-check against hydrated PumpSwap curve when available (reject wildly wrong output unit).
    if quoted_out > 0 {
        if let Some(st) = hydrate_pool_for_decoder(meta, store_opt) {
            if let Ok(q) = crate::exact_int_solver::quote_pool_state_exact(&st, amt, a_to_b) {
                if q.amount_out == 0 {
                    return None;
                }
                let max_v = q.amount_out.max(quoted_out);
                let div_bps = u128::from(abs_diff_u64(q.amount_out, quoted_out)) * 10_000 / u128::from(max_v);
                if div_bps > 5_000 {
                    return None;
                }
            }
        }
    }
    build_decoded_for_pool(pid, meta, amt, 0, a_to_b, wsol_mint, usdc_mint)
}

fn decode_okx_or_titan_ix<F>(
    prog_pk: &Pubkey,
    acct_indices: &[u8],
    data: &[u8],
    key_at: &F,
    universe: &PoolUniverse,
    wsol_mint: &Pubkey,
    usdc_mint: &Pubkey,
    ephemeral_mints: &[(Pubkey, Pubkey)],
    store_opt: Option<&AccountStore>,
) -> Option<(DecodedClientSwap, ClientSwapSource)>
where
    F: Fn(usize) -> Option<Pubkey>,
{
    let (source, in_amount, quoted_or_min_out, src_mint_opt, dst_mint_opt) =
        if *prog_pk == OKX_DEX_PROGRAM {
            if data.len() < 32 {
                return None;
            }
            let disc: [u8; 8] = data[..8].try_into().ok()?;
            if disc != OKX_SWAP_A_DISC && disc != OKX_SWAP_B_DISC {
                return None;
            }
            let src_ata = acct_indices.get(1).and_then(|&i| key_at(usize::from(i)));
            let dst_ata = acct_indices.get(2).and_then(|&i| key_at(usize::from(i)));
            let src_m = src_ata.and_then(|a| lookup_token_account_mint(&a, ephemeral_mints, store_opt));
            let dst_m = dst_ata.and_then(|a| lookup_token_account_mint(&a, ephemeral_mints, store_opt));
            (
                ClientSwapSource::Okx,
                read_u64_le(data, 16)?,
                read_u64_le(data, 24)?,
                src_m,
                dst_m,
            )
        } else if *prog_pk == TITAN_PROGRAM {
            if data.len() < 18 || data.first() != Some(&0x2a) {
                return None;
            }
            let src_ata = acct_indices.get(1).and_then(|&i| key_at(usize::from(i)));
            let dst_ata = acct_indices.get(2).and_then(|&i| key_at(usize::from(i)));
            let src_m = src_ata.and_then(|a| lookup_token_account_mint(&a, ephemeral_mints, store_opt));
            let dst_m = dst_ata.and_then(|a| lookup_token_account_mint(&a, ephemeral_mints, store_opt));
            (
                ClientSwapSource::Titan,
                read_u64_le(data, 2)?,
                read_u64_le(data, 10)?,
                src_m,
                dst_m,
            )
        } else {
            return None;
        };

    if src_mint_opt.is_none() && dst_mint_opt.is_none() {
        return None;
    }
    if src_mint_opt.is_some() && src_mint_opt == dst_mint_opt {
        return None;
    }
    let pid = find_unique_non_hub_pool_in_ix(acct_indices, key_at, universe, wsol_mint, usdc_mint, None)?;
    let meta = universe.pools.get(usize::from(pid))?;
    if let Some(sm) = src_mint_opt {
        if sm == meta.token_a_mint || sm == meta.token_b_mint {
            let a_to_b = sm == meta.token_a_mint;
            let sw = build_decoded_for_pool(pid, meta, in_amount, quoted_or_min_out, a_to_b, wsol_mint, usdc_mint)?;
            return Some((sw, source));
        }
    }
    if let Some(dm) = dst_mint_opt {
        if dm == meta.token_a_mint || dm == meta.token_b_mint {
            let a_to_b = dm == meta.token_b_mint;
            let in_mint = if a_to_b { meta.token_a_mint } else { meta.token_b_mint };
            if in_mint == *wsol_mint
                && matches!(src_mint_opt, Some(m) if m == *usdc_mint || m == USDT_MINT)
            {
                let est = resolve_last_hop_wsol_input(
                    meta,
                    universe,
                    store_opt,
                    in_amount,
                    quoted_or_min_out,
                    true,
                    a_to_b,
                    wsol_mint,
                    usdc_mint,
                )?;
                let sw = build_decoded_for_pool(pid, meta, est, 0, a_to_b, wsol_mint, usdc_mint)?;
                return Some((sw, source));
            }
        }
    }
    None
}

#[inline]
fn ix_writes_followed_pool_state<F, W>(
    acct_indices: &[u8],
    key_at: &F,
    is_writable_at: &W,
    universe: &PoolUniverse,
) -> bool
where
    F: Fn(usize) -> Option<Pubkey>,
    W: Fn(usize) -> bool,
{
    acct_indices.iter().any(|&a_idx| {
        let idx = usize::from(a_idx);
        is_writable_at(idx)
            && key_at(idx).is_some_and(|pk| {
                universe.pool_index_by_pk.contains_key(&pk)
                    || universe.account_to_mints.contains_key(&pk)
            })
    })
}

fn scan_wire_ixs_for_client_swap<F, W>(
    wire_ixs: &[WireIx<'_>],
    resolve_key_at: &F,
    is_writable_at: &W,
    universe: &PoolUniverse,
    wsol_mint: &Pubkey,
    usdc_mint: &Pubkey,
    store_opt: Option<&AccountStore>,
    option_b: bool,
) -> Option<DecodedClientSwapBatch>
where
    F: Fn(usize) -> Option<Pubkey>,
    W: Fn(usize) -> bool,
{
    let fee_payer_opt = resolve_key_at(0).filter(|pk| *pk != COLD_CLIENT_ALT_SENTINEL);
    let ephemeral_mints =
        collect_ephemeral_token_account_mints(wire_ixs, resolve_key_at, wsol_mint);
    let mut legs: SmallVec<[DecodedClientSwap; 4]> = SmallVec::new();
    let mut hub_matched: Option<DecodedClientSwap> = None;
    let mut hub_count: usize = 0;
    let mut source = ClientSwapSource::Direct6Dex;

    for wix in wire_ixs {
        let prog_pk = resolve_key_at(wix.prog_idx)?;

        if option_b && is_retail_router(&prog_pk) {
            let router_decoded: Option<(DecodedClientSwap, ClientSwapSource)> =
                if prog_pk == JUPITER_V6_PROGRAM {
                    decode_jupiter_v6_ix(
                        wix.acct_indices,
                        wix.ix_data,
                        resolve_key_at,
                        universe,
                        wsol_mint,
                        usdc_mint,
                        &ephemeral_mints,
                        store_opt,
                    )
                    .map(|s| (s, ClientSwapSource::JupiterV6))
                } else if prog_pk == PUMP_APP_PROGRAM {
                    decode_pump_app_ix(
                        wix.acct_indices,
                        wix.ix_data,
                        resolve_key_at,
                        universe,
                        wsol_mint,
                        usdc_mint,
                        &ephemeral_mints,
                        fee_payer_opt,
                        store_opt,
                    )
                    .map(|s| (s, ClientSwapSource::PumpApp))
                } else if prog_pk == DFLOW_V4_PROGRAM {
                    decode_dflow_v4_ix(
                        wix.acct_indices,
                        wix.ix_data,
                        resolve_key_at,
                        universe,
                        wsol_mint,
                        usdc_mint,
                        store_opt,
                    )
                    .map(|s| (s, ClientSwapSource::DFlow))
                } else {
                    decode_okx_or_titan_ix(
                        &prog_pk,
                        wix.acct_indices,
                        wix.ix_data,
                        resolve_key_at,
                        universe,
                        wsol_mint,
                        usdc_mint,
                        &ephemeral_mints,
                        store_opt,
                    )
                };
            if let Some((sw, r_src)) = router_decoded {
                if legs.is_empty() {
                    source = r_src;
                }
                if legs.len() < 4 {
                    legs.push(sw);
                }
                continue;
            }
            if ix_writes_followed_pool_state(wix.acct_indices, resolve_key_at, is_writable_at, universe) {
                return None;
            }
            continue;
        }

        let mut matched_pool_id: Option<u16> = None;
        for &a_idx in wix.acct_indices {
            if let Some(pk) = resolve_key_at(usize::from(a_idx)) {
                if let Some(&pid) = universe.pool_index_by_pk.get(&pk) {
                    matched_pool_id = Some(pid);
                    break;
                }
            }
        }
        let Some(pool_id) = matched_pool_id else {
            if !is_benign_aux_program(&prog_pk) {
                if !option_b
                    || ix_writes_followed_pool_state(
                        wix.acct_indices,
                        resolve_key_at,
                        is_writable_at,
                        universe,
                    )
                {
                    return None;
                }
            }
            continue;
        };
        let meta = universe.pools.get(usize::from(pool_id))?;
        let a_is_hub = &meta.token_a_mint == wsol_mint || &meta.token_a_mint == usdc_mint;
        let b_is_hub = &meta.token_b_mint == wsol_mint || &meta.token_b_mint == usdc_mint;

        if option_b
            && meta.dex == ExecutableDex::PumpSwap
            && prog_pk == meta.program_id
            && wix.ix_data.len() >= 24
            && wix.ix_data[..8] == PUMPSWAP_MULTI_HOP_SWAP_DISC
        {
            let hop_legs = decode_pumpswap_multihop_legs(
                wix.acct_indices,
                wix.ix_data,
                resolve_key_at,
                universe,
                wsol_mint,
                usdc_mint,
                store_opt,
            )?;
            for hl in hop_legs {
                if legs.len() < 4 {
                    legs.push(hl);
                }
            }
            continue;
        }

        let Some((amount_in_raw, min_out_raw, sqrt_price_limit_x64, client_a_to_b)) =
            decode_dex_ix_payload(
                meta.dex,
                &prog_pk,
                wix.acct_indices,
                resolve_key_at,
                meta,
                wix.ix_data,
                &ephemeral_mints,
                fee_payer_opt,
                store_opt,
            )
        else {
            if !is_benign_aux_program(&prog_pk) {
                if !option_b
                    || ix_writes_followed_pool_state(
                        wix.acct_indices,
                        resolve_key_at,
                        is_writable_at,
                        universe,
                    )
                {
                    return None;
                }
            }
            continue;
        };
        if amount_in_raw == 0 {
            continue;
        }
        if a_is_hub && b_is_hub {
            hub_count += 1;
            if hub_count == 1 {
                hub_matched = Some(DecodedClientSwap {
                    pool_id,
                    non_hub_mint: *wsol_mint,
                    amount_in_raw,
                    min_out_raw,
                    sqrt_price_limit_x64,
                    client_a_to_b,
                });
            } else {
                hub_matched = None;
            }
            continue;
        }
        if !option_b && !legs.is_empty() {
            // Multi-leg / competitor atomic arb TX: fail closed in strict legacy mode!
            return None;
        }
        let non_hub_mint = if !a_is_hub {
            meta.token_a_mint
        } else {
            meta.token_b_mint
        };
        if legs.len() < 4 {
            legs.push(DecodedClientSwap {
                pool_id,
                non_hub_mint,
                amount_in_raw,
                min_out_raw,
                sqrt_price_limit_x64,
                client_a_to_b,
            });
        }
    }
    if !option_b && !legs.is_empty() && hub_count > 0 {
        return None;
    }
    if legs.is_empty() {
        if hub_count == 1 {
            if let Some(h) = hub_matched {
                legs.push(h);
            }
        }
    }
    if legs.is_empty() {
        return None;
    }
    Some(DecodedClientSwapBatch { legs, source })
}

fn decode_pumpswap_multihop_legs<F>(
    acct_indices: &[u8],
    data: &[u8],
    key_at: &F,
    universe: &PoolUniverse,
    wsol_mint: &Pubkey,
    usdc_mint: &Pubkey,
    store_opt: Option<&AccountStore>,
) -> Option<SmallVec<[DecodedClientSwap; 4]>>
where
    F: Fn(usize) -> Option<Pubkey>,
{
    if data.len() < 24 || acct_indices.len() < 21 {
        return None;
    }
    let hop0_in_amt = read_u64_le(data, 8)?;
    let min_out = read_u64_le(data, 16)?;
    let mut out_legs: SmallVec<[DecodedClientSwap; 4]> = SmallVec::new();
    let mut cur_amt_opt: Option<u64> = Some(hop0_in_amt);

    // PumpSwap multi_hop_swap tuple stride = 5 starting at account index 16: [in_mint, out_mint, pool, pool_in_vault, pool_out_vault].
    let mut base = 16usize;
    let total_hops = (acct_indices.len() - 16) / 5;
    for hop_idx in 0..total_hops {
        let in_mint = key_at(usize::from(*acct_indices.get(base)?));
        let out_mint = key_at(usize::from(*acct_indices.get(base + 1)?));
        let pool_pk = key_at(usize::from(*acct_indices.get(base + 2)?));
        base += 5;

        let Some(ppk) = pool_pk else {
            cur_amt_opt = None;
            continue;
        };
        let Some(&pid) = universe.pool_index_by_pk.get(&ppk) else {
            cur_amt_opt = None;
            continue;
        };
        let Some(meta) = universe.pools.get(usize::from(pid)) else {
            cur_amt_opt = None;
            continue;
        };
        let a_to_b = match (in_mint, out_mint) {
            (Some(im), _) if im == meta.token_a_mint => true,
            (Some(im), _) if im == meta.token_b_mint => false,
            (_, Some(om)) if om == meta.token_b_mint => true,
            (_, Some(om)) if om == meta.token_a_mint => false,
            _ => {
                cur_amt_opt = None;
                continue;
            }
        };

        let amt_in = if let Some(a) = cur_amt_opt {
            a
        } else if hop_idx + 1 == total_hops && min_out > 0 {
            let Some(st) = hydrate_pool_for_decoder(meta, store_opt) else {
                continue;
            };
            let Some(inv) = invert_pool_input_for_output(&st, min_out, a_to_b) else {
                continue;
            };
            inv
        } else {
            continue;
        };

        if let Some(st) = hydrate_pool_for_decoder(meta, store_opt) {
            if let Ok(q) = crate::exact_int_solver::quote_pool_state_exact(&st, amt_in, a_to_b) {
                cur_amt_opt = (q.amount_out > 0).then_some(q.amount_out);
            } else {
                cur_amt_opt = None;
            }
        } else {
            cur_amt_opt = None;
        }

        let a_hub = &meta.token_a_mint == wsol_mint || &meta.token_a_mint == usdc_mint;
        let b_hub = &meta.token_b_mint == wsol_mint || &meta.token_b_mint == usdc_mint;
        if a_hub && b_hub {
            continue;
        }
        let non_hub = if !a_hub {
            meta.token_a_mint
        } else {
            meta.token_b_mint
        };
        out_legs.push(DecodedClientSwap {
            pool_id: pid,
            non_hub_mint: non_hub,
            amount_in_raw: amt_in,
            min_out_raw: if hop_idx + 1 == total_hops { min_out } else { 0 },
            sqrt_price_limit_x64: 0,
            client_a_to_b: a_to_b,
        });
    }
    (!out_legs.is_empty()).then_some(out_legs)
}

struct WireIx<'a> {
    prog_idx: usize,
    acct_indices: &'a [u8],
    ix_data: &'a [u8],
}

fn decode_as_message<T: std::borrow::Borrow<AddressLookupTableAccount>>(
    msg: &[u8],
    universe: &PoolUniverse,
    wsol_mint: &Pubkey,
    usdc_mint: &Pubkey,
    known_alts: &[T],
    store_opt: Option<&AccountStore>,
    option_b: bool,
) -> Option<DecodedClientSwapBatch> {
    let mut c = 0usize;
    let first = *msg.get(c)?;
    let is_v0 = if (first & 0x80) != 0 {
        if first != 0x80 {
            return None;
        }
        c += 1;
        true
    } else {
        false
    };
    let num_req = usize::from(*msg.get(c)?);
    let ro_s = usize::from(*msg.get(c + 1)?);
    let ro_u = usize::from(*msg.get(c + 2)?);
    if ro_s > num_req {
        return None;
    }
    c += 3;

    let num_static_keys = read_compact_u16(msg, &mut c)?;
    if num_static_keys == 0 || num_static_keys > 128 || num_req > num_static_keys || num_req + ro_u > num_static_keys {
        return None;
    }
    let keys_end = c.checked_add(num_static_keys * 32)?;
    if keys_end.checked_add(32)? > msg.len() {
        return None;
    }
    let keys_slice = &msg[c..keys_end];
    c = keys_end + 32; // skip 32-byte recent_blockhash

    let num_ixs = read_compact_u16(msg, &mut c)?;
    if num_ixs > 64 {
        return None;
    }

    let mut wire_ixs: SmallVec<[WireIx<'_>; 12]> = SmallVec::with_capacity(num_ixs.min(12));
    for _ in 0..num_ixs {
        let prog_idx = usize::from(*msg.get(c)?);
        c += 1;
        let acct_len = read_compact_u16(msg, &mut c)?;
        let acct_end = c.checked_add(acct_len)?;
        let acct_indices = msg.get(c..acct_end)?;
        c = acct_end;
        let data_len = read_compact_u16(msg, &mut c)?;
        let data_end = c.checked_add(data_len)?;
        let ix_data = msg.get(c..data_end)?;
        c = data_end;
        wire_ixs.push(WireIx {
            prog_idx,
            acct_indices,
            ix_data,
        });
    }

    // Parse trailing V0 `address_table_lookups` (`writable` keys loaded before `readonly` keys per Agave V0 spec).
    // Fail closed (`None`) on any missing, truncated, or out-of-bounds lookup count/entry so `alt_writable.len()`
    // can never partially populate and shift `alt_readonly` indices.
    let mut alt_writable: SmallVec<[Option<Pubkey>; 32]> = SmallVec::new();
    let mut alt_readonly: SmallVec<[Option<Pubkey>; 32]> = SmallVec::new();
    if is_v0 {
        let num_lookups = read_compact_u16(msg, &mut c)?;
        if num_lookups > 16 {
            return None;
        }
        for _ in 0..num_lookups {
            let tbl_end = c.checked_add(32)?;
            let tbl_bytes = msg.get(c..tbl_end)?;
            c = tbl_end;
            let mut tbl_arr = [0u8; 32];
            tbl_arr.copy_from_slice(tbl_bytes);
            let tbl_pk = Pubkey::from(tbl_arr);
            let matched_alt = known_alts
                .iter()
                .map(|a| a.borrow())
                .find(|a| a.key == tbl_pk);

            let w_len = read_compact_u16(msg, &mut c)?;
            let w_end = c.checked_add(w_len)?;
            let w_idxs = msg.get(c..w_end)?;
            c = w_end;
            for &wi in w_idxs {
                let resolved = match matched_alt {
                    Some(a) => Some(*a.addresses.get(usize::from(wi))?),
                    None => None,
                };
                alt_writable.push(resolved);
            }

            let r_len = read_compact_u16(msg, &mut c)?;
            let r_end = c.checked_add(r_len)?;
            let r_idxs = msg.get(c..r_end)?;
            c = r_end;
            for &ri in r_idxs {
                let resolved = match matched_alt {
                    Some(a) => Some(*a.addresses.get(usize::from(ri))?),
                    None => None,
                };
                alt_readonly.push(resolved);
            }
        }
    }
    if c != msg.len() {
        return None;
    }
    let total_accounts = num_static_keys
        .checked_add(alt_writable.len())?
        .checked_add(alt_readonly.len())?;
    if total_accounts > 256 {
        return None;
    }
    for wix in &wire_ixs {
        if wix.prog_idx >= total_accounts
            || wix
                .acct_indices
                .iter()
                .any(|&idx| usize::from(idx) >= total_accounts)
        {
            return None;
        }
    }

    let resolve_key_at = |idx: usize| -> Option<Pubkey> {
        if idx < num_static_keys {
            let off = idx * 32;
            let mut b = [0u8; 32];
            b.copy_from_slice(&keys_slice[off..off + 32]);
            return Some(Pubkey::from(b));
        }
        let rel = idx - num_static_keys;
        if rel < alt_writable.len() {
            return alt_writable[rel];
        }
        let ro_rel = rel - alt_writable.len();
        alt_readonly.get(ro_rel).copied().flatten()
    };

    let num_writable_sig = num_req.saturating_sub(ro_s);
    let nonsig_writable_end = num_static_keys.saturating_sub(ro_u);
    let is_writable_at = |idx: usize| -> bool {
        if idx < num_static_keys {
            idx < num_writable_sig || (idx >= num_req && idx < nonsig_writable_end)
        } else {
            let rel = idx - num_static_keys;
            rel < alt_writable.len()
        }
    };

    scan_wire_ixs_for_client_swap(
        &wire_ixs,
        &resolve_key_at,
        &is_writable_at,
        universe,
        wsol_mint,
        usdc_mint,
        store_opt,
        option_b,
    )
}

#[inline]
fn derive_ata(owner: &Pubkey, tok_prog: &Pubkey, mint: &Pubkey) -> Pubkey {
    use parking_lot::RwLock;
    use rustc_hash::FxHashMap;
    use std::sync::OnceLock;

    static CACHE: OnceLock<RwLock<FxHashMap<(Pubkey, Pubkey, Pubkey), Pubkey>>> = OnceLock::new();
    let lock = CACHE.get_or_init(|| RwLock::new(FxHashMap::default()));
    let key = (*owner, *tok_prog, *mint);
    if let Some(&pk) = lock.read().get(&key) {
        return pk;
    }
    let ata_prog = Pubkey::from(ATA_PROGRAM_BYTES);
    let derived =
        Pubkey::find_program_address(&[owner.as_ref(), tok_prog.as_ref(), mint.as_ref()], &ata_prog)
            .0;
    let mut w = lock.write();
    if w.len() >= 16_384 {
        w.clear();
    }
    w.insert(key, derived);
    derived
}

/// Infer direction from user source/destination token accounts vs canonical ATAs for `user_owner`
/// (or `fee_payer` when a PDA delegate signs), intra-transaction ephemeral mints (`InitializeAccount*` /
/// `TransferChecked` / `SyncNative` / `SystemTransfer+Close`), or cached SPL token account bytes in `AccountStore`.
fn infer_direction_from_user_atas<F>(
    acct_indices: &[u8],
    src_pos: usize,
    dst_pos: usize,
    owner_pos: usize,
    key_at: &F,
    meta: &CuratedPoolMeta,
    ephemeral_mints: &[(Pubkey, Pubkey)],
    fee_payer_opt: Option<Pubkey>,
    store_opt: Option<&AccountStore>,
) -> Option<bool>
where
    F: Fn(usize) -> Option<Pubkey>,
{
    if meta.token_a_mint == meta.token_b_mint {
        return None;
    }
    let user_owner = key_at(usize::from(*acct_indices.get(owner_pos)?))
        .filter(|pk| *pk != COLD_CLIENT_ALT_SENTINEL);
    let user_src = acct_indices
        .get(src_pos)
        .and_then(|&i| key_at(usize::from(i)))
        .filter(|pk| *pk != COLD_CLIENT_ALT_SENTINEL);
    let user_dst = acct_indices
        .get(dst_pos)
        .and_then(|&i| key_at(usize::from(i)))
        .filter(|pk| *pk != COLD_CLIENT_ALT_SENTINEL);

    let owner_atas = user_owner.map(|uo| {
        (
            derive_ata(&uo, &meta.token_a_program, &meta.token_a_mint),
            derive_ata(&uo, &meta.token_b_program, &meta.token_b_mint),
        )
    });
    let payer_atas = fee_payer_opt
        .filter(|fp| Some(*fp) != user_owner)
        .map(|fp| {
            (
                derive_ata(&fp, &meta.token_a_program, &meta.token_a_mint),
                derive_ata(&fp, &meta.token_b_program, &meta.token_b_mint),
            )
        });

    let lookup_mint = |acct_opt: Option<Pubkey>| -> Option<Pubkey> {
        let acct = acct_opt?;
        if let Some((ata_a, ata_b)) = owner_atas {
            if acct == ata_a {
                return Some(meta.token_a_mint);
            }
            if acct == ata_b {
                return Some(meta.token_b_mint);
            }
        }
        if let Some((p_ata_a, p_ata_b)) = payer_atas {
            if acct == p_ata_a {
                return Some(meta.token_a_mint);
            }
            if acct == p_ata_b {
                return Some(meta.token_b_mint);
            }
        }
        if let Some((_, m)) = ephemeral_mints.iter().find(|(a, _)| *a == acct) {
            return Some(*m);
        }
        if let Some(st) = store_opt {
            if let Some(raw) = st.get(&acct.to_bytes()) {
                if raw.len() >= 64 {
                    if let Ok(arr) = <[u8; 32]>::try_from(&raw[0..32]) {
                        let m = Pubkey::new_from_array(arr);
                        if m == meta.token_a_mint || m == meta.token_b_mint {
                            return Some(m);
                        }
                    }
                }
            }
        }
        None
    };

    let src_mint = lookup_mint(user_src);
    let dst_mint = lookup_mint(user_dst);
    let mut dir: Option<bool> = None;
    if let Some(sm) = src_mint {
        if sm == meta.token_a_mint {
            dir = Some(true);
        } else if sm == meta.token_b_mint {
            dir = Some(false);
        } else {
            return None;
        }
    }
    if let Some(dm) = dst_mint {
        let d_dir = if dm == meta.token_b_mint {
            true
        } else if dm == meta.token_a_mint {
            false
        } else {
            return None;
        };
        if let Some(prev) = dir {
            if prev != d_dir {
                return None;
            }
        } else {
            dir = Some(d_dir);
        }
    }
    dir
}

/// Infer direction strictly when the DEX IDL orders `(input_vault, output_vault)` by swap direction
/// (`RaydiumCpmm`: `6, 7`; `RaydiumClmm`: `5, 6`). Never guesses on missing accounts!
fn infer_direction_from_directional_vaults<F>(
    acct_indices: &[u8],
    in_vault_pos: usize,
    out_vault_pos: usize,
    key_at: &F,
    meta: &CuratedPoolMeta,
) -> Option<bool>
where
    F: Fn(usize) -> Option<Pubkey>,
{
    let va = meta.vault_a?;
    let vb = meta.vault_b?;
    let in_v = acct_indices
        .get(in_vault_pos)
        .and_then(|&i| key_at(usize::from(i)));
    let out_v = acct_indices
        .get(out_vault_pos)
        .and_then(|&i| key_at(usize::from(i)));

    if in_v == Some(va) || out_v == Some(vb) {
        Some(true)
    } else if in_v == Some(vb) || out_v == Some(va) {
        Some(false)
    } else {
        None
    }
}

/// Prove `base_mint == meta.token_a_mint` (`Some(true)`) vs `base_mint == meta.token_b_mint`
/// (`Some(false)`) across PumpSwap's fixed IDL slots (`pool @ 0`, `base_mint @ 3`,
/// `quote_mint @ 4`, `pool_base_token_account @ 7`, `pool_quote_token_account @ 8`).
/// Fails closed (`None`) if any resolved account is foreign/contradictory or none resolves.
fn infer_pumpswap_base_is_a<F>(
    acct_indices: &[u8],
    key_at: &F,
    meta: &CuratedPoolMeta,
) -> Option<bool>
where
    F: Fn(usize) -> Option<Pubkey>,
{
    if meta.token_a_mint == meta.token_b_mint {
        return None;
    }
    if let Some(pool_pk) = acct_indices.first().and_then(|&i| key_at(usize::from(i))) {
        if pool_pk != meta.pool_pk {
            return None;
        }
    }

    let mut proven: Option<bool> = None;
    let mut record_proof = |candidate: bool| -> Option<()> {
        if let Some(prev) = proven {
            if prev != candidate {
                return None;
            }
        } else {
            proven = Some(candidate);
        }
        Some(())
    };

    if let Some(bm) = acct_indices.get(3).and_then(|&i| key_at(usize::from(i))) {
        let dir = if bm == meta.token_a_mint {
            true
        } else if bm == meta.token_b_mint {
            false
        } else {
            return None;
        };
        record_proof(dir)?;
    }

    if let Some(qm) = acct_indices.get(4).and_then(|&i| key_at(usize::from(i))) {
        let dir = if qm == meta.token_b_mint {
            true
        } else if qm == meta.token_a_mint {
            false
        } else {
            return None;
        };
        record_proof(dir)?;
    }

    if let (Some(va), Some(vb)) = (meta.vault_a, meta.vault_b) {
        if va == vb {
            return None;
        }
        if let Some(bv) = acct_indices.get(7).and_then(|&i| key_at(usize::from(i))) {
            let dir = if bv == va {
                true
            } else if bv == vb {
                false
            } else {
                return None;
            };
            record_proof(dir)?;
        }
        if let Some(qv) = acct_indices.get(8).and_then(|&i| key_at(usize::from(i))) {
            let dir = if qv == vb {
                true
            } else if qv == va {
                false
            } else {
                return None;
            };
            record_proof(dir)?;
        }
    }

    proven
}

fn decode_dex_ix_payload<F>(
    dex: ExecutableDex,
    prog_pk: &Pubkey,
    acct_indices: &[u8],
    key_at: &F,
    meta: &CuratedPoolMeta,
    data: &[u8],
    ephemeral_mints: &[(Pubkey, Pubkey)],
    fee_payer_opt: Option<Pubkey>,
    store_opt: Option<&AccountStore>,
) -> Option<(u64, u64, u128, bool)>
where
    F: Fn(usize) -> Option<Pubkey>,
{
    // Strict program ownership verification: never misparse an aggregator wrapper payload!
    if prog_pk != &meta.program_id {
        return None;
    }

    match dex {
        ExecutableDex::RaydiumV4 => {
            // `swapBaseIn` (tag 9: 17 or 18 accounts) or `swapBaseInV2` (tag 16: 8 accounts).
            // Vault positions are FIXED (`coin_vault` before `pc_vault`), so direction MUST be
            // proven from `(user_source, user_dest, user_owner)`!
            if data.len() >= 17 && (data[0] == 9 || data[0] == 16) {
                let amt = u64::from_le_bytes(data[1..9].try_into().ok()?);
                let min_out = u64::from_le_bytes(data[9..17].try_into().ok()?);
                let a_to_b = match (data[0], acct_indices.len()) {
                    (16, n) if n >= 8 => infer_direction_from_user_atas(
                        acct_indices,
                        5,
                        6,
                        7,
                        key_at,
                        meta,
                        ephemeral_mints,
                        fee_payer_opt,
                        store_opt,
                    )?,
                    (9, 17) => infer_direction_from_user_atas(
                        acct_indices,
                        14,
                        15,
                        16,
                        key_at,
                        meta,
                        ephemeral_mints,
                        fee_payer_opt,
                        store_opt,
                    )?,
                    (9, n) if n >= 18 => infer_direction_from_user_atas(
                        acct_indices,
                        15,
                        16,
                        17,
                        key_at,
                        meta,
                        ephemeral_mints,
                        fee_payer_opt,
                        store_opt,
                    )?,
                    _ => return None,
                };
                return Some((amt, min_out, 0, a_to_b));
            }
            None
        }
        ExecutableDex::RaydiumCpmm => {
            // `swap_base_input`: `acct[10] = input_token_mint`, `acct[6] = input_vault`, `acct[7] = output_vault`.
            if data.len() >= 24 && data[..8] == raydium_cpmm::SWAP_BASE_INPUT_DISC {
                let amt = u64::from_le_bytes(data[8..16].try_into().ok()?);
                let min_out = u64::from_le_bytes(data[16..24].try_into().ok()?);
                let by_mint = acct_indices
                    .get(10)
                    .and_then(|&i| key_at(usize::from(i)))
                    .and_then(|m| {
                        if m == meta.token_a_mint {
                            Some(true)
                        } else if m == meta.token_b_mint {
                            Some(false)
                        } else {
                            None
                        }
                    });
                let a_to_b = by_mint.or_else(|| {
                    infer_direction_from_directional_vaults(acct_indices, 6, 7, key_at, meta)
                })?;
                return Some((amt, min_out, 0, a_to_b));
            }
            None
        }
        ExecutableDex::PumpSwap => {
            // V1 & V2 share `acct[3] = base_mint`, `acct[4] = quote_mint`,
            // `acct[7] = pool_base_vault`, `acct[8] = pool_quote_vault`.
            if data.len() >= 24
                && (data[..8] == ps_cpi::BUY_EXACT_QUOTE_IN_DISC
                    || data[..8] == ps_cpi::BUY_EXACT_QUOTE_IN_V2_DISC)
            {
                let amt = u64::from_le_bytes(data[8..16].try_into().ok()?);
                let min_out = u64::from_le_bytes(data[16..24].try_into().ok()?);
                let base_is_a = infer_pumpswap_base_is_a(acct_indices, key_at, meta)?;
                return Some((amt, min_out, 0, !base_is_a)); // quote -> base
            }
            if data.len() >= 24
                && (data[..8] == ps_cpi::SELL_DISC || data[..8] == ps_cpi::SELL_V2_DISC)
            {
                let amt = u64::from_le_bytes(data[8..16].try_into().ok()?);
                let min_out = u64::from_le_bytes(data[16..24].try_into().ok()?);
                let base_is_a = infer_pumpswap_base_is_a(acct_indices, key_at, meta)?;
                return Some((amt, min_out, 0, base_is_a)); // base -> quote
            }
            if data.len() >= 24
                && (data[..8] == PUMPSWAP_BUY_DISC || data[..8] == PUMPSWAP_BUY_V2_DISC)
            {
                let base_out = u64::from_le_bytes(data[8..16].try_into().ok()?);
                let max_quote_in = u64::from_le_bytes(data[16..24].try_into().ok()?);
                let base_is_a = infer_pumpswap_base_is_a(acct_indices, key_at, meta)?;
                let st = hydrate_pool_for_decoder(meta, store_opt)?;
                let quote_in = invert_pool_input_for_output(&st, base_out, !base_is_a)?;
                if max_quote_in > 0 && quote_in > max_quote_in {
                    return None;
                }
                return Some((quote_in, base_out, 0, !base_is_a));
            }
            None
        }
        ExecutableDex::OrcaWhirlpool => {
            // Whirlpool `swap` (42 B) & `swap_v2` (43 B): `sqrt_price_limit @ 24..40`,
            // `amount_specified_is_input @ 40`, `a_to_b @ 41`.
            let is_v1 = data.len() >= 42 && data[..8] == orca_whirlpool::SWAP_DISC;
            let is_v2 = data.len() >= 43 && data[..8] == ORCA_SWAP_V2_DISC;
            if is_v1 || is_v2 {
                let amt = u64::from_le_bytes(data[8..16].try_into().ok()?);
                let min_out = u64::from_le_bytes(data[16..24].try_into().ok()?);
                let sqrt_price_limit = u128::from_le_bytes(data[24..40].try_into().ok()?);
                let is_exact_in = data[40] != 0;
                let a_to_b = data[41] != 0;
                if is_exact_in {
                    return Some((amt, min_out, sqrt_price_limit, a_to_b));
                }
            }
            None
        }
        ExecutableDex::RaydiumClmm => {
            // CLMM `swap` / `swap_v2`: `acct[5] = input_vault`, `acct[6] = output_vault`,
            // `sqrt_price_limit_x64 @ 24..40`, `is_base_input @ 40`.
            if data.len() >= 41
                && (data[..8] == raydium_clmm::SWAP_V2_DISC || data[..8] == ANCHOR_SWAP_V1_DISC)
            {
                let amt = u64::from_le_bytes(data[8..16].try_into().ok()?);
                let min_out = u64::from_le_bytes(data[16..24].try_into().ok()?);
                let sqrt_price_limit = u128::from_le_bytes(data[24..40].try_into().ok()?);
                let is_base_in = data[40] != 0;
                if is_base_in {
                    let a_to_b =
                        infer_direction_from_directional_vaults(acct_indices, 5, 6, key_at, meta)?;
                    return Some((amt, min_out, sqrt_price_limit, a_to_b));
                }
            }
            None
        }
        ExecutableDex::MeteoraDlmm => {
            // DLMM `swap` & `swap2`: `reserve_x @ 2, reserve_y @ 3` are FIXED!
            // Direction MUST be proven from `(user_token_in @ 4, user_token_out @ 5, user @ 10)`.
            if data.len() >= 24
                && (data[..8] == meteora_dlmm::SWAP2_DISC || data[..8] == ANCHOR_SWAP_V1_DISC)
            {
                let amt = u64::from_le_bytes(data[8..16].try_into().ok()?);
                let min_out = u64::from_le_bytes(data[16..24].try_into().ok()?);
                if acct_indices.len() < 11 {
                    return None;
                }
                let a_to_b = infer_direction_from_user_atas(
                    acct_indices,
                    4,
                    5,
                    10,
                    key_at,
                    meta,
                    ephemeral_mints,
                    fee_payer_opt,
                    store_opt,
                )?;
                return Some((amt, min_out, 0, a_to_b));
            }
            None
        }
        _ => None,
    }
}

#[inline]
fn cpmm_ceil_div(a: u128, num: u128, den: u128) -> Option<u128> {
    if den == 0 {
        return None;
    }
    a.checked_mul(num)?
        .checked_add(den)?
        .checked_sub(1)?
        .checked_div(den)
}

#[inline]
fn cpmm_floor_div(a: u128, num: u128, den: u128) -> Option<u128> {
    if den == 0 {
        return None;
    }
    a.checked_mul(num)?.checked_div(den)
}

/// Apply a client swap virtually to a stack-cloned [`PoolStateEnum`] so the backrun solver
/// prices the exact post-client-swap state (`0-ULP` on Constant-Product & PumpSwap) without
/// touching `AccountStore`.
pub fn simulate_virtual_post_client_swap(
    pre_state: &PoolStateEnum,
    amount_in: u64,
    client_a_to_b: bool,
) -> Option<PoolStateEnum> {
    simulate_virtual_post_client_swap_with_min_out(pre_state, amount_in, 0, client_a_to_b)
}

/// Same as [`simulate_virtual_post_client_swap`], rejecting reverting victim swaps whose
/// simulated `amount_out < min_out_raw` (`min_out_raw > 0`) so impossible client slippage
/// constraints never create phantom Shred spreads.
pub fn simulate_virtual_post_client_swap_with_min_out(
    pre_state: &PoolStateEnum,
    amount_in: u64,
    min_out_raw: u64,
    client_a_to_b: bool,
) -> Option<PoolStateEnum> {
    simulate_virtual_post_client_swap_with_constraints(
        pre_state,
        amount_in,
        min_out_raw,
        0,
        client_a_to_b,
    )
}

/// Same as [`simulate_virtual_post_client_swap_with_min_out`], while also enforcing concentrated
/// AMM `sqrt_price_limit_x64` (`OrcaWhirlpool` & `RaydiumClmm`) so partial fills and crossed
/// `SqrtPriceOutOfBounds` limits match on-chain execution (`0-ULP`).
pub fn simulate_virtual_post_client_swap_with_constraints(
    pre_state: &PoolStateEnum,
    amount_in: u64,
    min_out_raw: u64,
    sqrt_price_limit_x64: u128,
    client_a_to_b: bool,
) -> Option<PoolStateEnum> {
    match pre_state {
        PoolStateEnum::PumpSwap(ps) => {
            let (next, q) = ps
                .apply_virtual_swap_exact_in(amount_in, client_a_to_b)
                .ok()?;
            if min_out_raw > 0 && q.amount_out < min_out_raw {
                return None;
            }
            Some(PoolStateEnum::PumpSwap(next))
        }
        PoolStateEnum::Core(ep) => match ep.as_ref() {
            ExactPool::RaydiumV4(v4) => {
                let q = v4.quote_exact_in(amount_in, client_a_to_b).ok()?;
                if min_out_raw > 0 && q.amount_out < min_out_raw {
                    return None;
                }
                let mut next = *v4;
                if client_a_to_b {
                    next.coin_vault_amount = next.coin_vault_amount.checked_add(amount_in)?;
                    next.pc_vault_amount = next.pc_vault_amount.checked_sub(q.amount_out)?;
                } else {
                    next.pc_vault_amount = next.pc_vault_amount.checked_add(amount_in)?;
                    next.coin_vault_amount = next.coin_vault_amount.checked_sub(q.amount_out)?;
                }
                Some(PoolStateEnum::Core(Arc::new(ExactPool::RaydiumV4(next))))
            }
            ExactPool::RaydiumCpmm(cp) => {
                let q = cp.quote_exact_in(amount_in, client_a_to_b).ok()?;
                if min_out_raw > 0 && q.amount_out < min_out_raw {
                    return None;
                }
                let (r0, r1) = cp.swap_reserves().ok()?;
                let (rin, rout) = if client_a_to_b { (r0, r1) } else { (r1, r0) };
                let creator_on_input = match cp.creator_fee_on {
                    0 => true,
                    1 => client_a_to_b,
                    2 => !client_a_to_b,
                    _ => return None,
                };
                let creator_rate = if cp.enable_creator_fee {
                    cp.creator_fee_rate
                } else {
                    0
                };
                let d = u128::from(CPMM_FEE_DENOMINATOR);
                let input = u128::from(amount_in);

                let (trade_fee, creator_fee_u128) = if creator_on_input {
                    let total_rate =
                        u128::from(cp.trade_fee_rate).checked_add(u128::from(creator_rate))?;
                    let total_fee = cpmm_ceil_div(input, total_rate, d)?;
                    let c_fee = if creator_rate == 0 || total_rate == 0 {
                        0
                    } else {
                        cpmm_floor_div(total_fee, u128::from(creator_rate), total_rate)?
                    };
                    let t_fee = total_fee.checked_sub(c_fee)?;
                    (t_fee, c_fee)
                } else {
                    let t_fee = cpmm_ceil_div(input, u128::from(cp.trade_fee_rate), d)?;
                    let in_less_fees = input.checked_sub(t_fee)?;
                    let swapped = in_less_fees
                        .checked_mul(u128::from(rout))?
                        .checked_div(u128::from(rin).checked_add(in_less_fees)?)?;
                    let c_fee = cpmm_ceil_div(swapped, u128::from(creator_rate), d)?;
                    (t_fee, c_fee)
                };

                let protocol_fee = u64::try_from(cpmm_floor_div(
                    trade_fee,
                    u128::from(cp.protocol_fee_rate),
                    d,
                )?)
                .ok()?;
                let fund_fee = u64::try_from(cpmm_floor_div(
                    trade_fee,
                    u128::from(cp.fund_fee_rate),
                    d,
                )?)
                .ok()?;
                let creator_fee = u64::try_from(creator_fee_u128).ok()?;

                let mut next = *cp;
                if client_a_to_b {
                    next.vault_0 = next.vault_0.checked_add(amount_in)?;
                    next.vault_1 = next.vault_1.checked_sub(q.amount_out)?;
                    next.protocol_fees_token_0 =
                        next.protocol_fees_token_0.checked_add(protocol_fee)?;
                    next.fund_fees_token_0 = next.fund_fees_token_0.checked_add(fund_fee)?;
                    if creator_on_input {
                        next.creator_fees_token_0 =
                            next.creator_fees_token_0.checked_add(creator_fee)?;
                    } else {
                        next.creator_fees_token_1 =
                            next.creator_fees_token_1.checked_add(creator_fee)?;
                    }
                } else {
                    next.vault_1 = next.vault_1.checked_add(amount_in)?;
                    next.vault_0 = next.vault_0.checked_sub(q.amount_out)?;
                    next.protocol_fees_token_1 =
                        next.protocol_fees_token_1.checked_add(protocol_fee)?;
                    next.fund_fees_token_1 = next.fund_fees_token_1.checked_add(fund_fee)?;
                    if creator_on_input {
                        next.creator_fees_token_1 =
                            next.creator_fees_token_1.checked_add(creator_fee)?;
                    } else {
                        next.creator_fees_token_0 =
                            next.creator_fees_token_0.checked_add(creator_fee)?;
                    }
                }
                next.swap_reserves().ok()?;
                Some(PoolStateEnum::Core(Arc::new(ExactPool::RaydiumCpmm(next))))
            }
            ExactPool::RaydiumClmm(cl) => {
                let (next, q) = cl
                    .apply_virtual_swap_exact_in_with_limit(
                        amount_in,
                        client_a_to_b,
                        sqrt_price_limit_x64,
                        6,
                    )
                    .ok()?;
                if min_out_raw > 0 && q.amount_out < min_out_raw {
                    return None;
                }
                Some(PoolStateEnum::Core(Arc::new(ExactPool::RaydiumClmm(next))))
            }
            ExactPool::Whirlpool(wp) => {
                let (next, q) = wp
                    .apply_virtual_swap_exact_in_with_limit(
                        amount_in,
                        client_a_to_b,
                        sqrt_price_limit_x64,
                        6,
                    )
                    .ok()?;
                if min_out_raw > 0 && q.amount_out < min_out_raw {
                    return None;
                }
                Some(PoolStateEnum::Core(Arc::new(ExactPool::Whirlpool(next))))
            }
            ExactPool::MeteoraDlmm(dl) => {
                let (next, q) = dl
                    .apply_virtual_swap_exact_in(amount_in, client_a_to_b, 6)
                    .ok()?;
                if min_out_raw > 0 && q.amount_out < min_out_raw {
                    return None;
                }
                Some(PoolStateEnum::Core(Arc::new(ExactPool::MeteoraDlmm(next))))
            }
        },
        PoolStateEnum::Unready => None,
    }
}

fn find_v0_alt_lookups_slice(raw_bytes: &[u8]) -> Option<(&[u8], usize, usize)> {
    if raw_bytes.first() == Some(&0x81) {
        return None;
    }
    let msg: &[u8] = if raw_bytes.first() == Some(&0x80) {
        raw_bytes
    } else {
        let mut c = 0usize;
        let num_sigs = read_compact_u16(raw_bytes, &mut c)?;
        if num_sigs == 0 || num_sigs > 16 {
            return None;
        }
        let msg_start = num_sigs.checked_mul(64).and_then(|n| c.checked_add(n))?;
        let slice = raw_bytes.get(msg_start..)?;
        if slice.first() != Some(&0x80) {
            return None;
        }
        slice
    };

    let mut c = 1usize; // skip 0x80 V0 version prefix
    msg.get(c..c + 3)?;
    c += 3;
    let num_static = read_compact_u16(msg, &mut c)?;
    if num_static == 0 || num_static > 128 {
        return None;
    }
    let after_keys_bh = num_static
        .checked_mul(32)
        .and_then(|n| n.checked_add(32))
        .and_then(|n| c.checked_add(n))?;
    if after_keys_bh > msg.len() {
        return None;
    }
    c = after_keys_bh;

    let num_ixs = read_compact_u16(msg, &mut c)?;
    if num_ixs > 64 {
        return None;
    }
    for _ in 0..num_ixs {
        if c >= msg.len() {
            return None;
        }
        c += 1; // prog_idx
        let acct_len = read_compact_u16(msg, &mut c)?;
        let next_c = c.checked_add(acct_len)?;
        if next_c > msg.len() {
            return None;
        }
        c = next_c;
        let data_len = read_compact_u16(msg, &mut c)?;
        let next_c = c.checked_add(data_len)?;
        if next_c > msg.len() {
            return None;
        }
        c = next_c;
    }

    let num_lookups = read_compact_u16(msg, &mut c)?;
    if num_lookups > 16 {
        return None;
    }
    Some((msg, c, num_lookups))
}

#[inline]
fn next_v0_alt_lookup<'a>(
    msg: &'a [u8],
    c: &mut usize,
) -> Option<(Pubkey, &'a [u8], &'a [u8])> {
    let tbl_end = c.checked_add(32)?;
    let tbl_bytes = msg.get(*c..tbl_end)?;
    let mut arr = [0u8; 32];
    arr.copy_from_slice(tbl_bytes);
    let pk = Pubkey::from(arr);
    *c = tbl_end;

    let w_len = read_compact_u16(msg, c)?;
    let w_end = c.checked_add(w_len)?;
    let w_idxs = msg.get(*c..w_end)?;
    *c = w_end;

    let r_len = read_compact_u16(msg, c)?;
    let r_end = c.checked_add(r_len)?;
    let r_idxs = msg.get(*c..r_end)?;
    *c = r_end;

    Some((pk, w_idxs, r_idxs))
}

/// Extract V0 `address_table_lookups` table Pubkeys from a serialized `VersionedTransaction`
/// or `VersionedMessage` (zero allocations beyond the returned `SmallVec`, zero floats).
pub fn extract_v0_alt_table_keys(raw_bytes: &[u8]) -> SmallVec<[Pubkey; 4]> {
    let mut out: SmallVec<[Pubkey; 4]> = SmallVec::new();
    let Some((msg, mut c, num_lookups)) = find_v0_alt_lookups_slice(raw_bytes) else {
        return out;
    };
    for _ in 0..num_lookups {
        let Some((pk, _, _)) = next_v0_alt_lookup(msg, &mut c) else {
            break;
        };
        if !out.contains(&pk) {
            out.push(pk);
        }
    }
    out
}

/// Zero-alloc visitor for V0 `address_table_lookups` resolved through `alts`:
/// invokes `on_key(pubkey_bytes, is_writable)` for every lookup account present in `alts`.
pub fn for_each_v0_alt_resolved_key<F>(
    raw_bytes: &[u8],
    alts: &[AddressLookupTableAccount],
    on_key: F,
) where
    F: FnMut([u8; 32], bool),
{
    for_each_v0_alt_resolved_key_generic(raw_bytes, alts, on_key);
}

/// Zero-copy `Arc<AddressLookupTableAccount>` variant of [`for_each_v0_alt_resolved_key`].
pub fn for_each_v0_alt_resolved_key_arc<F>(
    raw_bytes: &[u8],
    alts: &[std::sync::Arc<AddressLookupTableAccount>],
    on_key: F,
) where
    F: FnMut([u8; 32], bool),
{
    for_each_v0_alt_resolved_key_generic(raw_bytes, alts, on_key);
}

fn for_each_v0_alt_resolved_key_generic<T, F>(
    raw_bytes: &[u8],
    alts: &[T],
    mut on_key: F,
) where
    T: std::borrow::Borrow<AddressLookupTableAccount>,
    F: FnMut([u8; 32], bool),
{
    if alts.is_empty() {
        return;
    }
    let Some((msg, mut c, num_lookups)) = find_v0_alt_lookups_slice(raw_bytes) else {
        return;
    };
    for _ in 0..num_lookups {
        let Some((tbl_pk, w_idxs, r_idxs)) = next_v0_alt_lookup(msg, &mut c) else {
            break;
        };
        let Some(alt_acc) = alts.iter().map(|a| a.borrow()).find(|a| a.key == tbl_pk) else {
            continue;
        };
        for &idx in w_idxs {
            if let Some(pk) = alt_acc.addresses.get(usize::from(idx)) {
                on_key(pk.to_bytes(), true);
            }
        }
        for &idx in r_idxs {
            if let Some(pk) = alt_acc.addresses.get(usize::from(idx)) {
                on_key(pk.to_bytes(), false);
            }
        }
    }
}

/// Returns `true` if a V0 transaction references at least one **writable** ALT index whose
/// lookup table is missing from `resolved_alts` or whose index exceeds the cached table length.
pub fn v0_tx_has_unresolved_writable_alt(
    raw_bytes: &[u8],
    resolved_alts: &[AddressLookupTableAccount],
) -> bool {
    v0_tx_has_unresolved_writable_alt_generic(raw_bytes, resolved_alts)
}

/// Zero-copy `Arc<AddressLookupTableAccount>` variant of [`v0_tx_has_unresolved_writable_alt`].
pub fn v0_tx_has_unresolved_writable_alt_arc(
    raw_bytes: &[u8],
    resolved_alts: &[std::sync::Arc<AddressLookupTableAccount>],
) -> bool {
    v0_tx_has_unresolved_writable_alt_generic(raw_bytes, resolved_alts)
}

fn v0_tx_has_unresolved_writable_alt_generic<T: std::borrow::Borrow<AddressLookupTableAccount>>(
    raw_bytes: &[u8],
    resolved_alts: &[T],
) -> bool {
    let Some((msg, mut c, num_lookups)) = find_v0_alt_lookups_slice(raw_bytes) else {
        return false;
    };
    for _ in 0..num_lookups {
        let Some((tbl_pk, w_idxs, _r_idxs)) = next_v0_alt_lookup(msg, &mut c) else {
            return true; // malformed lookup slice -> conservative fail-closed
        };
        if w_idxs.is_empty() {
            continue;
        }
        let Some(alt_acc) = resolved_alts.iter().map(|a| a.borrow()).find(|a| a.key == tbl_pk) else {
            return true;
        };
        if w_idxs.iter().any(|&idx| usize::from(idx) >= alt_acc.addresses.len()) {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{CuratedPoolMeta, DEFAULT_CALIBRATED_REBATE_BPS};
    use solana_sdk::pubkey::Pubkey;

    #[test]
    fn decodes_simd0385_v1_client_cpmm_swap() {
        let wsol = Pubkey::new_unique();
        let memecoin = Pubkey::new_unique();
        let pool_pk = Pubkey::new_unique();
        let va = Pubkey::new_unique();
        let vb = Pubkey::new_unique();
        let cpmm_prog = Pubkey::from_str_const(raydium_cpmm::CPMM_PROGRAM);
        let spl_prog = Pubkey::new_unique();

        let meta = CuratedPoolMeta {
            pool_pk,
            pool_b58: pool_pk.to_string(),
            dex: ExecutableDex::RaydiumCpmm,
            program_id: cpmm_prog,
            token_a_mint: wsol,
            token_b_mint: memecoin,
            token_a_program: spl_prog,
            token_b_program: spl_prog,
            decimals_a: 9,
            decimals_b: 6,
            vault_a: Some(va),
            vault_b: Some(vb),
            amm_config: None,
            prewarmed_arrays: Vec::new(),
            base_fee_ppm: 2_500,
            empirical_leg_cu_p99: 45_000,
            mev_score_scaled: 1,
        };
        let uni = PoolUniverse::from_curated_pools(
            1,
            1,
            vec![meta],
            wsol,
            Pubkey::new_unique(),
            DEFAULT_CALIBRATED_REBATE_BPS,
        );

        // Addresses: [0]=payer, [1]=cpmm_prog, [2]=pool_pk, [3]=va, [4]=vb, [5]=wsol (input_mint)
        let mut ix_data = raydium_cpmm::SWAP_BASE_INPUT_DISC.to_vec();
        ix_data.extend_from_slice(&500_000_000u64.to_le_bytes());
        ix_data.extend_from_slice(&1_000u64.to_le_bytes());
        let accts: [u8; 11] = [0, 0, 0, 2, 0, 0, 3, 4, 0, 0, 5];

        let mut v1 = Vec::new();
        v1.push(0x81);
        v1.extend_from_slice(&[1u8, 0u8, 4u8]);
        v1.extend_from_slice(&0u32.to_le_bytes());
        v1.extend_from_slice(&[0u8; 32]);
        v1.push(1u8); // n_ixs = 1
        v1.push(6u8); // n_addr = 6
        v1.extend_from_slice(Pubkey::new_unique().as_ref());
        v1.extend_from_slice(cpmm_prog.as_ref());
        v1.extend_from_slice(pool_pk.as_ref());
        v1.extend_from_slice(va.as_ref());
        v1.extend_from_slice(vb.as_ref());
        v1.extend_from_slice(wsol.as_ref());
        v1.push(1u8); // prog_idx = 1 (cpmm_prog)
        v1.push(accts.len() as u8);
        v1.extend_from_slice(&(ix_data.len() as u16).to_le_bytes());
        v1.extend_from_slice(&accts);
        v1.extend_from_slice(&ix_data);
        v1.extend_from_slice(&[0u8; 64]); // 1 sig at END

        let dec = decode_client_swap_bytes_with_alts(&v1, &uni, &wsol, &Pubkey::new_unique(), &[])
            .expect("v1 SIMD-0385 swap must decode");
        assert_eq!(dec.pool_id, 0);
        assert_eq!(dec.non_hub_mint, memecoin);
        assert_eq!(dec.amount_in_raw, 500_000_000);
        assert_eq!(dec.min_out_raw, 1_000);
        assert!(dec.client_a_to_b);

        // 2 non-hub swap instructions (multi-leg / competitor atomic arb) -> fail-closed None
        let mut v1_two = Vec::new();
        v1_two.push(0x81);
        v1_two.extend_from_slice(&[1u8, 0u8, 4u8]);
        v1_two.extend_from_slice(&0u32.to_le_bytes());
        v1_two.extend_from_slice(&[0u8; 32]);
        v1_two.push(2u8); // n_ixs = 2
        v1_two.push(6u8); // n_addr = 6
        v1_two.extend_from_slice(Pubkey::new_unique().as_ref());
        v1_two.extend_from_slice(cpmm_prog.as_ref());
        v1_two.extend_from_slice(pool_pk.as_ref());
        v1_two.extend_from_slice(va.as_ref());
        v1_two.extend_from_slice(vb.as_ref());
        v1_two.extend_from_slice(wsol.as_ref());
        for _ in 0..2 {
            v1_two.push(1u8);
            v1_two.push(accts.len() as u8);
            v1_two.extend_from_slice(&(ix_data.len() as u16).to_le_bytes());
            v1_two.extend_from_slice(&accts);
            v1_two.extend_from_slice(&ix_data);
        }
        v1_two.extend_from_slice(&[0u8; 64]);
        assert!(
            decode_client_swap_bytes_with_alts(&v1_two, &uni, &wsol, &Pubkey::new_unique(), &[])
                .is_none(),
            "multi-leg client swaps must return None"
        );
    }

    #[test]
    fn decodes_pumpswap_v2_and_rejects_reverting_victim_min_out() {
        let wsol = Pubkey::new_unique();
        let memecoin = Pubkey::new_unique();
        let pool_pk = Pubkey::new_unique();
        let va = Pubkey::new_unique();
        let vb = Pubkey::new_unique();
        let pump_prog = Pubkey::from_str_const(ps_cpi::PUMPSWAP_PROGRAM);
        let spl_prog = Pubkey::new_unique();

        let meta = CuratedPoolMeta {
            pool_pk,
            pool_b58: pool_pk.to_string(),
            dex: ExecutableDex::PumpSwap,
            program_id: pump_prog,
            token_a_mint: memecoin,
            token_b_mint: wsol,
            token_a_program: spl_prog,
            token_b_program: spl_prog,
            decimals_a: 6,
            decimals_b: 9,
            vault_a: Some(va),
            vault_b: Some(vb),
            amm_config: None,
            prewarmed_arrays: Vec::new(),
            base_fee_ppm: 2_500,
            empirical_leg_cu_p99: 60_000,
            mev_score_scaled: 1,
        };
        let uni = PoolUniverse::from_curated_pools(
            1,
            1,
            vec![meta],
            wsol,
            Pubkey::new_unique(),
            DEFAULT_CALIBRATED_REBATE_BPS,
        );

        let build_ps_v1_tx = |data: &[u8]| -> Vec<u8> {
            // [0]=payer, [1]=pump_prog, [2]=pool, [3]=base_mint, [4]=quote_mint, [5]=va, [6]=vb
            let accts: [u8; 9] = [2, 0, 0, 3, 4, 0, 0, 5, 6];
            let mut v1 = Vec::new();
            v1.push(0x81);
            v1.extend_from_slice(&[1u8, 0u8, 4u8]);
            v1.extend_from_slice(&0u32.to_le_bytes());
            v1.extend_from_slice(&[0u8; 32]);
            v1.push(1u8);
            v1.push(7u8);
            v1.extend_from_slice(Pubkey::new_unique().as_ref());
            v1.extend_from_slice(pump_prog.as_ref());
            v1.extend_from_slice(pool_pk.as_ref());
            v1.extend_from_slice(memecoin.as_ref());
            v1.extend_from_slice(wsol.as_ref());
            v1.extend_from_slice(va.as_ref());
            v1.extend_from_slice(vb.as_ref());
            v1.push(1u8);
            v1.push(accts.len() as u8);
            v1.extend_from_slice(&(data.len() as u16).to_le_bytes());
            v1.extend_from_slice(&accts);
            v1.extend_from_slice(data);
            v1.extend_from_slice(&[0u8; 64]);
            v1
        };

        let buy_v2_tx = build_ps_v1_tx(&ps_cpi::buy_exact_quote_in_v2_data(400_000_000, 77_777));
        let dec_buy = decode_client_swap_bytes_with_alts(&buy_v2_tx, &uni, &wsol, &Pubkey::new_unique(), &[])
            .expect("buy_exact_quote_in_v2 must decode");
        assert!(!dec_buy.client_a_to_b);
        assert_eq!(dec_buy.amount_in_raw, 400_000_000);
        assert_eq!(dec_buy.min_out_raw, 77_777);

        let sell_v2_tx = build_ps_v1_tx(&ps_cpi::sell_v2_data(900_000_000, 123_456));
        let dec_sell = decode_client_swap_bytes_with_alts(&sell_v2_tx, &uni, &wsol, &Pubkey::new_unique(), &[])
            .expect("sell_v2 must decode");
        assert!(dec_sell.client_a_to_b);
        assert_eq!(dec_sell.amount_in_raw, 900_000_000);
        assert_eq!(dec_sell.min_out_raw, 123_456);

        let cp = PoolStateEnum::Core(Arc::new(ExactPool::RaydiumV4(arb_quote_exact::cp::V4Pool {
            status: 6,
            swap_fee_numerator: 25,
            swap_fee_denominator: 10_000,
            need_take_pnl_coin: 0,
            need_take_pnl_pc: 0,
            pool_open_time: 0,
            coin_vault_amount: 1_000_000_000,
            pc_vault_amount: 1_000_000_000,
            now: None,
        })));
        assert!(simulate_virtual_post_client_swap_with_min_out(&cp, 10_000_000, 1, true).is_some());
        assert!(
            simulate_virtual_post_client_swap_with_min_out(&cp, 10_000_000, 50_000_000, true)
                .is_none(),
            "victim swap exceeding simulated output must be rejected"
        );
    }

    #[test]
    fn decodes_single_leg_wsol_usdc_hub_swap_in_v0_and_v1() {
        let wsol = Pubkey::new_unique();
        let usdc = Pubkey::new_unique();
        let pool_pk = Pubkey::new_unique();
        let va = Pubkey::new_unique();
        let vb = Pubkey::new_unique();
        let cpmm_prog = Pubkey::from_str_const(raydium_cpmm::CPMM_PROGRAM);
        let spl_prog = Pubkey::new_unique();

        let meta = CuratedPoolMeta {
            pool_pk,
            pool_b58: pool_pk.to_string(),
            dex: ExecutableDex::RaydiumCpmm,
            program_id: cpmm_prog,
            token_a_mint: wsol,
            token_b_mint: usdc,
            token_a_program: spl_prog,
            token_b_program: spl_prog,
            decimals_a: 9,
            decimals_b: 6,
            vault_a: Some(va),
            vault_b: Some(vb),
            amm_config: None,
            prewarmed_arrays: Vec::new(),
            base_fee_ppm: 2_500,
            empirical_leg_cu_p99: 45_000,
            mev_score_scaled: 1,
        };
        let uni = PoolUniverse::from_curated_pools(
            1,
            1,
            vec![meta],
            wsol,
            usdc,
            DEFAULT_CALIBRATED_REBATE_BPS,
        );

        let mut ix_data = raydium_cpmm::SWAP_BASE_INPUT_DISC.to_vec();
        ix_data.extend_from_slice(&250_000_000u64.to_le_bytes());
        ix_data.extend_from_slice(&5_000u64.to_le_bytes());
        let accts: [u8; 11] = [0, 0, 0, 2, 0, 0, 3, 4, 0, 0, 5];

        let mut v1 = Vec::new();
        v1.push(0x81);
        v1.extend_from_slice(&[1u8, 0u8, 4u8]);
        v1.extend_from_slice(&0u32.to_le_bytes());
        v1.extend_from_slice(&[0u8; 32]);
        v1.push(1u8);
        v1.push(6u8);
        v1.extend_from_slice(Pubkey::new_unique().as_ref());
        v1.extend_from_slice(cpmm_prog.as_ref());
        v1.extend_from_slice(pool_pk.as_ref());
        v1.extend_from_slice(va.as_ref());
        v1.extend_from_slice(vb.as_ref());
        v1.extend_from_slice(wsol.as_ref());
        v1.push(1u8);
        v1.push(accts.len() as u8);
        v1.extend_from_slice(&(ix_data.len() as u16).to_le_bytes());
        v1.extend_from_slice(&accts);
        v1.extend_from_slice(&ix_data);
        v1.extend_from_slice(&[0u8; 64]);

        let dec = decode_client_swap_bytes_with_alts(&v1, &uni, &wsol, &usdc, &[])
            .expect("single-leg WSOL/USDC hub swap must decode");
        assert_eq!(dec.pool_id, 0);
        assert_eq!(dec.non_hub_mint, wsol);
        assert_eq!(dec.amount_in_raw, 250_000_000);
        assert_eq!(dec.min_out_raw, 5_000);
        assert!(dec.client_a_to_b);
    }

    #[test]
    fn enforces_whirlpool_sqrt_price_limit_and_fails_closed_on_guards() {
        use arb_quote_exact::whirlpool::{off, WhirlpoolPool, WHIRLPOOL_LEN};

        let wsol = Pubkey::new_unique();
        let usdc = Pubkey::new_unique();
        let wp_pool_pk = Pubkey::new_unique();
        let cpmm_pool_pk = Pubkey::new_unique();
        let whirl_prog = Pubkey::from_str_const(orca_whirlpool::WHIRLPOOL_PROGRAM);
        let cpmm_prog = Pubkey::from_str_const(raydium_cpmm::CPMM_PROGRAM);
        let cb_prog = solana_sdk::pubkey!("ComputeBudget111111111111111111111111111111");
        let guard_prog = Pubkey::new_unique();
        let spl_prog = Pubkey::new_unique();

        let meta_wp = CuratedPoolMeta {
            pool_pk: wp_pool_pk,
            pool_b58: wp_pool_pk.to_string(),
            dex: ExecutableDex::OrcaWhirlpool,
            program_id: whirl_prog,
            token_a_mint: wsol,
            token_b_mint: usdc,
            token_a_program: spl_prog,
            token_b_program: spl_prog,
            decimals_a: 9,
            decimals_b: 6,
            vault_a: Some(Pubkey::new_unique()),
            vault_b: Some(Pubkey::new_unique()),
            amm_config: None,
            prewarmed_arrays: Vec::new(),
            base_fee_ppm: 400,
            empirical_leg_cu_p99: 60_000,
            mev_score_scaled: 1,
        };
        let cpmm_va = Pubkey::new_unique();
        let cpmm_vb = Pubkey::new_unique();
        let meta_cp = CuratedPoolMeta {
            pool_pk: cpmm_pool_pk,
            pool_b58: cpmm_pool_pk.to_string(),
            dex: ExecutableDex::RaydiumCpmm,
            program_id: cpmm_prog,
            token_a_mint: wsol,
            token_b_mint: usdc,
            token_a_program: spl_prog,
            token_b_program: spl_prog,
            decimals_a: 9,
            decimals_b: 6,
            vault_a: Some(cpmm_va),
            vault_b: Some(cpmm_vb),
            amm_config: None,
            prewarmed_arrays: Vec::new(),
            base_fee_ppm: 2_500,
            empirical_leg_cu_p99: 45_000,
            mev_score_scaled: 1,
        };
        let uni = PoolUniverse::from_curated_pools(
            1,
            1,
            vec![meta_wp, meta_cp],
            wsol,
            usdc,
            DEFAULT_CALIBRATED_REBATE_BPS,
        );

        // 1. Decode ComputeBudget + Whirlpool swap_v2 and preserve exact `sqrt_price_limit_x64`.
        let tight_limit: u128 = 18_446_744_073_709_551_616u128 + 10_000_000_000_000u128;
        let wp_data = orca_whirlpool::swap_v2_data(60_000_000_000, 1, tight_limit, true, false);
        let accts: [u8; 5] = [0, 0, 0, 0, 2]; // pool at index 4 -> wp_pool_pk
        let cb_data = [2u8, 0, 0, 0, 0];

        let build_msg = |extra_prog: Option<Pubkey>, include_cpmm: bool| -> Vec<u8> {
            let mut n_ixs = 2u8;
            if extra_prog.is_some() {
                n_ixs += 1;
            }
            if include_cpmm {
                n_ixs += 1;
            }
            let mut m = Vec::new();
            m.push(0x80); // V0
            m.extend_from_slice(&[1, 0, 5]); // header
            m.push(9); // static keys = 9
            m.extend_from_slice(Pubkey::new_unique().as_ref()); // 0
            m.extend_from_slice(whirl_prog.as_ref()); // 1
            m.extend_from_slice(wp_pool_pk.as_ref()); // 2
            m.extend_from_slice(cb_prog.as_ref()); // 3
            m.extend_from_slice(extra_prog.unwrap_or(cpmm_prog).as_ref()); // 4
            m.extend_from_slice(cpmm_pool_pk.as_ref()); // 5
            m.extend_from_slice(cpmm_va.as_ref()); // 6
            m.extend_from_slice(cpmm_vb.as_ref()); // 7
            m.extend_from_slice(wsol.as_ref()); // 8
            m.extend_from_slice(&[0u8; 32]); // recent_blockhash
            m.push(n_ixs);
            // ComputeBudget ix
            m.push(3);
            m.push(0);
            m.push(cb_data.len() as u8);
            m.extend_from_slice(&cb_data);
            // Whirlpool swap_v2
            m.push(1);
            m.push(accts.len() as u8);
            m.extend_from_slice(&accts);
            m.push(wp_data.len() as u8);
            m.extend_from_slice(&wp_data);
            if extra_prog.is_some() {
                // Unknown competitor guard / flashloan ix
                m.push(4);
                m.push(1);
                m.push(0);
                m.push(4);
                m.extend_from_slice(&[1, 2, 3, 4]);
            }
            if include_cpmm {
                let mut cpmm_data = raydium_cpmm::SWAP_BASE_INPUT_DISC.to_vec();
                cpmm_data.extend_from_slice(&100_000_000u64.to_le_bytes());
                cpmm_data.extend_from_slice(&1u64.to_le_bytes());
                let cpmm_accts: [u8; 11] = [0, 0, 0, 5, 0, 0, 6, 7, 0, 0, 8];
                m.push(4);
                m.push(cpmm_accts.len() as u8);
                m.extend_from_slice(&cpmm_accts);
                m.push(cpmm_data.len() as u8);
                m.extend_from_slice(&cpmm_data);
            }
            m.push(0); // 0 ALT lookups
            m
        };

        let ok_msg = build_msg(None, false);
        let dec = decode_client_swap_bytes_with_alts(&ok_msg, &uni, &wsol, &usdc, &[])
            .expect("ComputeBudget + Whirlpool swap_v2 must decode");
        assert_eq!(dec.sqrt_price_limit_x64, tight_limit);
        assert!(!dec.client_a_to_b);

        let guard_msg = build_msg(Some(guard_prog), false);
        assert!(
            decode_client_swap_bytes_with_alts(&guard_msg, &uni, &wsol, &usdc, &[]).is_none(),
            "TX with unknown guard/flashloan program must fail closed"
        );

        let multi_msg = build_msg(None, true);
        assert!(
            decode_client_swap_bytes_with_alts(&multi_msg, &uni, &wsol, &usdc, &[]).is_none(),
            "TX with 2 swaps must fail closed"
        );

        // 2. Virtual Whirlpool simulation with tight vs crossed `sqrt_price_limit`.
        let liq = 5_000_000_000_000u128;
        let sqrt_p = 18_446_744_073_709_551_616u128;
        let mut pool_raw = vec![0u8; WHIRLPOOL_LEN];
        pool_raw[..8].copy_from_slice(&[63, 149, 209, 12, 225, 128, 99, 9]);
        pool_raw[off::TICK_SPACING..off::TICK_SPACING + 2].copy_from_slice(&10u16.to_le_bytes());
        pool_raw[off::FEE_TIER_INDEX_SEED..off::FEE_TIER_INDEX_SEED + 2]
            .copy_from_slice(&10u16.to_le_bytes());
        pool_raw[off::FEE_RATE..off::FEE_RATE + 2].copy_from_slice(&400u16.to_le_bytes());
        pool_raw[off::LIQUIDITY..off::LIQUIDITY + 16].copy_from_slice(&liq.to_le_bytes());
        pool_raw[off::SQRT_PRICE..off::SQRT_PRICE + 16].copy_from_slice(&sqrt_p.to_le_bytes());
        pool_raw[off::TICK_CURRENT..off::TICK_CURRENT + 4].copy_from_slice(&0i32.to_le_bytes());
        let mk_ta = |start: i32| -> Vec<u8> {
            let mut ta = vec![0u8; 9988];
            ta[..8].copy_from_slice(&[69, 97, 189, 190, 110, 7, 66, 187]);
            ta[8..12].copy_from_slice(&start.to_le_bytes());
            ta
        };
        let ta_neg = mk_ta(-880);
        let ta_cur = mk_ta(0);
        let ta_pos = mk_ta(880);
        let pre_wp = PoolStateEnum::Core(Arc::new(ExactPool::Whirlpool(
            WhirlpoolPool::from_accounts(&pool_raw, &[&ta_neg, &ta_cur, &ta_pos], &[]).unwrap(),
        )));

        let post_tight = simulate_virtual_post_client_swap_with_constraints(
            &pre_wp,
            60_000_000_000,
            1,
            tight_limit,
            false,
        )
        .expect("valid forward tight sqrt_price_limit must partially fill");
        let PoolStateEnum::Core(ep_tight) = post_tight else {
            unreachable!()
        };
        let ExactPool::Whirlpool(wp_tight) = ep_tight.as_ref() else {
            unreachable!()
        };
        assert_eq!(wp_tight.sqrt_price, tight_limit);

        let crossed_limit = 18_446_744_073_709_551_616u128 - 10_000u128;
        assert!(
            simulate_virtual_post_client_swap_with_constraints(
                &pre_wp,
                60_000_000_000,
                1,
                crossed_limit,
                false,
            )
            .is_none(),
            "already-crossed Whirlpool sqrt_price_limit must fail closed"
        );
    }

    #[test]
    fn v0_alt_resolved_key_visitor_emits_writable_and_readonly_keys() {
        use solana_sdk::hash::Hash;
        use solana_sdk::instruction::{AccountMeta, Instruction};
        use solana_sdk::message::{v0::Message as V0Message, VersionedMessage};
        use solana_sdk::signer::keypair::keypair_from_seed;
        use solana_sdk::signer::Signer;
        use solana_sdk::transaction::VersionedTransaction;

        let payer = keypair_from_seed(&[7u8; 32]).unwrap();
        let prog = Pubkey::new_unique();
        let writable_k = Pubkey::new_unique();
        let readonly_k = Pubkey::new_unique();
        let alt_key = Pubkey::new_unique();
        let alt = AddressLookupTableAccount {
            key: alt_key,
            addresses: vec![writable_k, readonly_k],
        };
        let ix = Instruction {
            program_id: prog,
            accounts: vec![
                AccountMeta::new(writable_k, false),
                AccountMeta::new_readonly(readonly_k, false),
            ],
            data: vec![1, 2, 3],
        };
        let v0_msg = V0Message::try_compile(&payer.pubkey(), &[ix], &[alt.clone()], Hash::new_unique())
            .unwrap();
        let tx = VersionedTransaction::try_new(VersionedMessage::V0(v0_msg), &[&payer]).unwrap();
        let raw = bincode::serialize(&tx).unwrap();

        assert_eq!(extract_v0_alt_table_keys(&raw).as_slice(), &[alt_key]);

        let mut visited: Vec<([u8; 32], bool)> = Vec::new();
        for_each_v0_alt_resolved_key(&raw, &[alt], |k, is_w| visited.push((k, is_w)));
        assert_eq!(
            visited,
            vec![(writable_k.to_bytes(), true), (readonly_k.to_bytes(), false)]
        );
    }

    #[test]
    fn lot5_red_virtual_swap_traverses_six_arrays() {
        use arb_quote_exact::{
            whirlpool::{off, WhirlpoolPool, WHIRLPOOL_LEN},
            ExactPool,
        };

        let liq = 1_000_000_000u128;
        let sqrt_p = 18_446_744_073_709_551_616u128;
        let mut pool_raw = vec![0u8; WHIRLPOOL_LEN];
        pool_raw[..8].copy_from_slice(&[63, 149, 209, 12, 225, 128, 99, 9]);
        pool_raw[off::TICK_SPACING..off::TICK_SPACING + 2].copy_from_slice(&10u16.to_le_bytes());
        pool_raw[off::FEE_TIER_INDEX_SEED..off::FEE_TIER_INDEX_SEED + 2]
            .copy_from_slice(&10u16.to_le_bytes());
        pool_raw[off::FEE_RATE..off::FEE_RATE + 2].copy_from_slice(&400u16.to_le_bytes());
        pool_raw[off::LIQUIDITY..off::LIQUIDITY + 16].copy_from_slice(&liq.to_le_bytes());
        pool_raw[off::SQRT_PRICE..off::SQRT_PRICE + 16].copy_from_slice(&sqrt_p.to_le_bytes());
        pool_raw[off::TICK_CURRENT..off::TICK_CURRENT + 4].copy_from_slice(&0i32.to_le_bytes());
        let mk_ta = |start: i32| -> Vec<u8> {
            let mut ta = vec![0u8; 9988];
            ta[..8].copy_from_slice(&[69, 97, 189, 190, 110, 7, 66, 187]);
            ta[8..12].copy_from_slice(&start.to_le_bytes());
            ta
        };
        let ta0 = mk_ta(0);
        let ta1 = mk_ta(880);
        let ta2 = mk_ta(1760);
        let ta3 = mk_ta(2640);
        let ta4 = mk_ta(3520);
        let pre_wp = PoolStateEnum::Core(Arc::new(ExactPool::Whirlpool(
            WhirlpoolPool::from_accounts(&pool_raw, &[&ta0, &ta1, &ta2, &ta3, &ta4], &[]).unwrap(),
        )));

        // Amount moving price across 4 arrays (0 -> 880 -> 1760 -> 2640 -> ~2800).
        let post = simulate_virtual_post_client_swap_with_constraints(
            &pre_wp,
            150_000_000,
            1,
            0,
            false,
        );
        assert!(
            post.is_some(),
            "client_tx_decoder virtual swap must support up to 6 arrays cleanly"
        );
    }

    #[test]
    fn client_tx_decoder_accepts_phantom_lighthouse_and_rejects_unknown_flashloan_guards() {
        use solana_sdk::signature::keypair::keypair_from_seed;
        use solana_sdk::signer::Signer;

        let wsol = Pubkey::from_str_const("So11111111111111111111111111111111111111112");
        let usdc = Pubkey::from_str_const("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v");
        let meme = Pubkey::new_unique();
        let spl_tok = Pubkey::from_str_const("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
        let lighthouse = Pubkey::from_str_const("L2TExMFKdjpN9kozasaurPirfHy9P8sbXoAN1qA3S95");
        let unknown_guard = Pubkey::new_unique();
        let pool_pk = Pubkey::new_unique();
        let amm_cfg = Pubkey::new_unique();
        let auth = Pubkey::new_unique();
        let va = Pubkey::new_unique();
        let vb = Pubkey::new_unique();
        let obs = Pubkey::new_unique();
        let user_ta = Pubkey::new_unique();
        let user_tb = Pubkey::new_unique();
        let payer = keypair_from_seed(&[0x42u8; 32]).unwrap().pubkey();
        let cpmm_prog: Pubkey = ExecutableDex::RaydiumCpmm.program_id_str().parse().unwrap();

        let uni = PoolUniverse::from_curated_pools(
            1,
            1,
            vec![CuratedPoolMeta {
                pool_pk,
                pool_b58: pool_pk.to_string(),
                dex: ExecutableDex::RaydiumCpmm,
                program_id: cpmm_prog,
                token_a_mint: wsol,
                token_b_mint: meme,
                token_a_program: spl_tok,
                token_b_program: spl_tok,
                decimals_a: 9,
                decimals_b: 6,
                vault_a: Some(va),
                vault_b: Some(vb),
                amm_config: Some(amm_cfg),
                prewarmed_arrays: Vec::new(),
                base_fee_ppm: 2_500,
                empirical_leg_cu_p99: 40_000,
                mev_score_scaled: 1,
            }],
            wsol,
            usdc,
            crate::types::DEFAULT_CALIBRATED_REBATE_BPS,
        );

        let build_msg = |aux_prog: Pubkey| -> Vec<u8> {
            let keys = [
                payer,
                cpmm_prog,
                pool_pk,
                amm_cfg,
                auth,
                va,
                vb,
                obs,
                spl_tok,
                wsol,
                meme,
                user_ta,
                user_tb,
                aux_prog,
            ];
            let mut m = Vec::new();
            m.push(0x80); // V0 prefix
            m.extend_from_slice(&[1, 0, 5]); // header
            m.push(keys.len() as u8);
            for k in keys {
                m.extend_from_slice(k.as_ref());
            }
            m.extend_from_slice(&[0u8; 32]); // recent blockhash
            m.push(2); // 2 instructions: Raydium CPMM swap + aux instruction

            let mut cpmm_data = raydium_cpmm::SWAP_BASE_INPUT_DISC.to_vec();
            cpmm_data.extend_from_slice(&50_000_000u64.to_le_bytes());
            cpmm_data.extend_from_slice(&1u64.to_le_bytes());
            let cpmm_accts: [u8; 13] = [0, 4, 3, 2, 11, 12, 5, 6, 8, 8, 9, 10, 7];
            m.push(1);
            m.push(cpmm_accts.len() as u8);
            m.extend_from_slice(&cpmm_accts);
            m.push(cpmm_data.len() as u8);
            m.extend_from_slice(&cpmm_data);

            // Aux guard instruction at index 13
            m.push(13);
            m.push(1);
            m.push(0);
            m.push(4);
            m.extend_from_slice(&[1, 2, 3, 4]);
            m.push(0); // 0 ALT lookups
            m
        };

        let lh_tx = build_msg(lighthouse);
        let dec = decode_client_swap_bytes_with_alts(&lh_tx, &uni, &wsol, &usdc, &[])
            .expect("Phantom Lighthouse assertion instruction must not block direct 6-DEX swap");
        assert_eq!(dec.amount_in_raw, 50_000_000);
        assert!(dec.client_a_to_b);

        let guard_tx = build_msg(unknown_guard);
        assert!(
            decode_client_swap_bytes_with_alts(&guard_tx, &uni, &wsol, &usdc, &[]).is_none(),
            "Unknown guard/flashloan instruction must still fail closed"
        );
    }

    #[test]
    fn client_tx_decoder_accepts_phantom_fee_program_and_still_rejects_unknown_guard() {
        use solana_sdk::signature::keypair::keypair_from_seed;
        use solana_sdk::signer::Signer;

        let wsol = Pubkey::from_str_const("So11111111111111111111111111111111111111112");
        let usdc = Pubkey::from_str_const("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v");
        let meme = Pubkey::new_unique();
        let spl_tok = Pubkey::from_str_const("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
        let phantom_fee = Pubkey::from_str_const("PFeeUxB6jkeY1Hxd7CsFCAjcbHA9rWtchMGdZ6VojVZ");
        let unknown_prog = Pubkey::new_unique();
        let pool_pk = Pubkey::new_unique();
        let va = Pubkey::new_unique();
        let vb = Pubkey::new_unique();
        let cpmm_prog: Pubkey = ExecutableDex::RaydiumCpmm.program_id_str().parse().unwrap();
        let payer = keypair_from_seed(&[0x55u8; 32]).unwrap().pubkey();

        let uni = PoolUniverse::from_curated_pools(
            1,
            1,
            vec![CuratedPoolMeta {
                pool_pk,
                pool_b58: pool_pk.to_string(),
                dex: ExecutableDex::RaydiumCpmm,
                program_id: cpmm_prog,
                token_a_mint: wsol,
                token_b_mint: meme,
                token_a_program: spl_tok,
                token_b_program: spl_tok,
                decimals_a: 9,
                decimals_b: 6,
                vault_a: Some(va),
                vault_b: Some(vb),
                amm_config: Some(Pubkey::new_unique()),
                prewarmed_arrays: Vec::new(),
                base_fee_ppm: 2_500,
                empirical_leg_cu_p99: 40_000,
                mev_score_scaled: 1,
            }],
            wsol,
            usdc,
            crate::types::DEFAULT_CALIBRATED_REBATE_BPS,
        );

        let build_msg = |aux_prog: Pubkey| -> Vec<u8> {
            let keys = [
                payer,
                cpmm_prog,
                pool_pk,
                Pubkey::new_unique(),
                Pubkey::new_unique(),
                va,
                vb,
                Pubkey::new_unique(),
                spl_tok,
                wsol,
                meme,
                Pubkey::new_unique(),
                Pubkey::new_unique(),
                aux_prog,
            ];
            let mut m = vec![0x80, 1, 0, 5, keys.len() as u8];
            for k in keys {
                m.extend_from_slice(k.as_ref());
            }
            m.extend_from_slice(&[0u8; 32]);
            m.push(2);
            let mut cpmm_data = raydium_cpmm::SWAP_BASE_INPUT_DISC.to_vec();
            cpmm_data.extend_from_slice(&75_000_000u64.to_le_bytes());
            cpmm_data.extend_from_slice(&1u64.to_le_bytes());
            let cpmm_accts: [u8; 13] = [0, 4, 3, 2, 11, 12, 5, 6, 8, 8, 9, 10, 7];
            m.push(1);
            m.push(cpmm_accts.len() as u8);
            m.extend_from_slice(&cpmm_accts);
            m.push(cpmm_data.len() as u8);
            m.extend_from_slice(&cpmm_data);
            m.push(13);
            m.push(1);
            m.push(0);
            m.push(2);
            m.extend_from_slice(&[0xAA, 0xBB]);
            m.push(0);
            m
        };

        let dec = decode_client_swap_bytes_with_alts(&build_msg(phantom_fee), &uni, &wsol, &usdc, &[])
            .expect("Phantom PFee program must be allowed as benign aux");
        assert_eq!(dec.amount_in_raw, 75_000_000);
        assert!(decode_client_swap_bytes_with_alts(&build_msg(unknown_prog), &uni, &wsol, &usdc, &[]).is_none());
    }

    #[test]
    fn client_tx_decoder_resolves_dlmm_non_canonical_accounts_via_transfer_checked_payer_ata_and_store() {
        use solana_sdk::signature::keypair::keypair_from_seed;
        use solana_sdk::signer::Signer;

        let wsol = Pubkey::from_str_const("So11111111111111111111111111111111111111112");
        let usdc = Pubkey::from_str_const("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v");
        let meme = Pubkey::new_unique();
        let spl_tok = Pubkey::from_str_const("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
        let dlmm_prog: Pubkey = ExecutableDex::MeteoraDlmm.program_id_str().parse().unwrap();
        let pool_pk = Pubkey::new_unique();
        let fee_payer = keypair_from_seed(&[0x66u8; 32]).unwrap().pubkey();
        let delegate_owner = Pubkey::new_unique();
        let custom_src_tok = Pubkey::new_unique();
        let custom_dst_tok = Pubkey::new_unique();
        let payer_meme_ata = derive_ata(&fee_payer, &spl_tok, &meme);

        let uni = PoolUniverse::from_curated_pools(
            1,
            1,
            vec![CuratedPoolMeta {
                pool_pk,
                pool_b58: pool_pk.to_string(),
                dex: ExecutableDex::MeteoraDlmm,
                program_id: dlmm_prog,
                token_a_mint: meme,
                token_b_mint: wsol,
                token_a_program: spl_tok,
                token_b_program: spl_tok,
                decimals_a: 6,
                decimals_b: 9,
                vault_a: Some(Pubkey::new_unique()),
                vault_b: Some(Pubkey::new_unique()),
                amm_config: None,
                prewarmed_arrays: Vec::new(),
                base_fee_ppm: 2_500,
                empirical_leg_cu_p99: 80_000,
                mev_score_scaled: 1,
            }],
            wsol,
            usdc,
            crate::types::DEFAULT_CALIBRATED_REBATE_BPS,
        );

        let build_dlmm_msg = |user_src: Pubkey, user_dst: Pubkey, with_transfer_checked: bool| -> Vec<u8> {
            let keys = [
                fee_payer,            // 0
                dlmm_prog,            // 1
                pool_pk,              // 2
                spl_tok,              // 3
                user_src,             // 4
                user_dst,             // 5
                delegate_owner,       // 6
                meme,                 // 7
                wsol,                 // 8
                Pubkey::new_unique(), // 9 (pad)
            ];
            let mut m = vec![0x80, 1, 0, 5, keys.len() as u8];
            for k in keys {
                m.extend_from_slice(k.as_ref());
            }
            m.extend_from_slice(&[0u8; 32]);
            m.push(if with_transfer_checked { 2 } else { 1 });

            let mut dlmm_data = meteora_dlmm::SWAP2_DISC.to_vec();
            dlmm_data.extend_from_slice(&250_000u64.to_le_bytes());
            dlmm_data.extend_from_slice(&1_000u64.to_le_bytes());
            let dlmm_accts: [u8; 11] = [2, 9, 9, 9, 4, 5, 7, 8, 9, 9, 6];
            m.push(1);
            m.push(dlmm_accts.len() as u8);
            m.extend_from_slice(&dlmm_accts);
            m.push(dlmm_data.len() as u8);
            m.extend_from_slice(&dlmm_data);

            if with_transfer_checked {
                // SPL TransferChecked (tag 12): src=4 (custom_src_tok), mint=7 (meme), dst=9 (aux meme acct)
                m.push(3);
                m.push(4);
                m.extend_from_slice(&[4, 7, 9, 6]);
                m.push(10);
                m.push(12);
                m.extend_from_slice(&250_000u64.to_le_bytes());
                m.push(6);
            }
            m.push(0);
            m
        };

        // 1. TransferChecked proves meme -> wsol (`a_to_b == true`) even with non-canonical `custom_*_tok` + PDA `delegate_owner`.
        let tc_dec = decode_client_swap_bytes_with_alts_and_store(
            &build_dlmm_msg(custom_src_tok, custom_dst_tok, true),
            &uni,
            &wsol,
            &usdc,
            &[],
            None,
        )
        .expect("TransferChecked must prove DLMM direction");
        assert!(tc_dec.client_a_to_b);

        // 2. Canonical ATA of `fee_payer` resolves when `owner_pos` is PDA `delegate_owner`.
        let payer_ata_dec = decode_client_swap_bytes_with_alts_and_store(
            &build_dlmm_msg(payer_meme_ata, custom_dst_tok, false),
            &uni,
            &wsol,
            &usdc,
            &[],
            None,
        )
        .expect("fee_payer canonical ATA must prove DLMM direction");
        assert!(payer_ata_dec.client_a_to_b);

        // 3. AccountStore SPL token account lookup proves mint (`b_to_a`: wsol -> meme).
        let mut store = AccountStore::new();
        let mut tok_bytes = vec![0u8; 165];
        tok_bytes[0..32].copy_from_slice(wsol.as_ref());
        store.upsert_with_full_meta(custom_src_tok.to_bytes(), 100, 1, None, spl_tok.to_bytes(), 1, &tok_bytes);
        let store_dec = decode_client_swap_bytes_with_alts_and_store(
            &build_dlmm_msg(custom_src_tok, custom_dst_tok, false),
            &uni,
            &wsol,
            &usdc,
            &[],
            Some(&store),
        )
        .expect("AccountStore mint lookup must prove DLMM direction");
        assert!(!store_dec.client_a_to_b);
    }

    #[test]
    fn client_tx_decoder_tolerates_cold_secondary_alt_when_pool_and_mint_resolve() {
        use solana_sdk::signature::keypair::keypair_from_seed;
        use solana_sdk::signer::Signer;

        let wsol = Pubkey::from_str_const("So11111111111111111111111111111111111111112");
        let usdc = Pubkey::from_str_const("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v");
        let meme = Pubkey::new_unique();
        let spl_tok = Pubkey::from_str_const("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
        let cpmm_prog: Pubkey = ExecutableDex::RaydiumCpmm.program_id_str().parse().unwrap();
        let pool_pk = Pubkey::new_unique();
        let va = Pubkey::new_unique();
        let vb = Pubkey::new_unique();
        let payer = keypair_from_seed(&[0x77u8; 32]).unwrap().pubkey();

        let uni = PoolUniverse::from_curated_pools(
            1,
            1,
            vec![CuratedPoolMeta {
                pool_pk,
                pool_b58: pool_pk.to_string(),
                dex: ExecutableDex::RaydiumCpmm,
                program_id: cpmm_prog,
                token_a_mint: wsol,
                token_b_mint: meme,
                token_a_program: spl_tok,
                token_b_program: spl_tok,
                decimals_a: 9,
                decimals_b: 6,
                vault_a: Some(va),
                vault_b: Some(vb),
                amm_config: Some(Pubkey::new_unique()),
                prewarmed_arrays: Vec::new(),
                base_fee_ppm: 2_500,
                empirical_leg_cu_p99: 40_000,
                mev_score_scaled: 1,
            }],
            wsol,
            usdc,
            crate::types::DEFAULT_CALIBRATED_REBATE_BPS,
        );

        let hot_alt_pk = Pubkey::new_unique();
        let cold_alt_pk = Pubkey::new_unique();
        let alts = vec![
            AddressLookupTableAccount {
                key: hot_alt_pk,
                addresses: vec![pool_pk, va, vb, wsol],
            },
            AddressLookupTableAccount {
                key: cold_alt_pk,
                addresses: vec![COLD_CLIENT_ALT_SENTINEL; 16],
            },
        ];

        // Static keys: [0]=payer, [1]=cpmm_prog; ALT writable: [2]=pool_pk, [3]=va, [4]=vb, [5]=cold_ata; ALT readonly: [6]=wsol
        let mut m = vec![0x80, 1, 0, 1, 2];
        m.extend_from_slice(payer.as_ref());
        m.extend_from_slice(cpmm_prog.as_ref());
        m.extend_from_slice(&[0u8; 32]);
        m.push(1); // 1 ix
        let mut cpmm_data = raydium_cpmm::SWAP_BASE_INPUT_DISC.to_vec();
        cpmm_data.extend_from_slice(&90_000_000u64.to_le_bytes());
        cpmm_data.extend_from_slice(&1u64.to_le_bytes());
        let cpmm_accts: [u8; 11] = [0, 5, 5, 2, 5, 5, 3, 4, 5, 5, 6];
        m.push(1);
        m.push(cpmm_accts.len() as u8);
        m.extend_from_slice(&cpmm_accts);
        m.push(cpmm_data.len() as u8);
        m.extend_from_slice(&cpmm_data);

        // 2 ALT lookup tables
        m.push(2);
        // Table 0 (hot): writable=[0,1,2] -> idx 2,3,4 ; readonly=[3] -> idx 6
        m.extend_from_slice(hot_alt_pk.as_ref());
        m.push(3);
        m.extend_from_slice(&[0, 1, 2]);
        m.push(1);
        m.push(3);
        // Table 1 (cold sentinel): writable=[0] -> idx 5 ; readonly=[]
        m.extend_from_slice(cold_alt_pk.as_ref());
        m.push(1);
        m.push(0);
        m.push(0);

        let dec = decode_client_swap_bytes_with_alts(&m, &uni, &wsol, &usdc, &alts)
            .expect("Cold secondary ALT must not block decode when hot ALT resolves pool + direction");
        assert_eq!(dec.amount_in_raw, 90_000_000);
        assert!(dec.client_a_to_b);
    }
    #[test]
    fn decodes_real_canary3_cases_4_5_6_and_matches_onchain_post_reserves_within_3pct() {
        let wsol = Pubkey::from_str_const("So11111111111111111111111111111111111111112");
        let usdc = Pubkey::from_str_const("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v");
        let spl_tok = Pubkey::from_str_const("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
        let pump_prog = Pubkey::from_str_const(ps_cpi::PUMPSWAP_PROGRAM);
        let v4_prog = Pubkey::from_str_const("675kPX9MHTjS2zt1qfr1NYHuzeLXfQM9H24wFSUt1Mp8");

        let mk_tok = |mint: Pubkey, amt: u64| -> Vec<u8> {
            let mut b = vec![0u8; 165];
            b[0..32].copy_from_slice(mint.as_ref());
            b[64..72].copy_from_slice(&amt.to_le_bytes());
            b[108] = 1;
            b
        };
        let mk_ps_pool = |bm: Pubkey, qm: Pubkey, bv: Pubkey, qv: Pubkey| -> Vec<u8> {
            let mut b = vec![0u8; 245];
            b[..8].copy_from_slice(&arb_quote_exact::pumpswap::POOL_DISC);
            b[43..75].copy_from_slice(bm.as_ref());
            b[75..107].copy_from_slice(qm.as_ref());
            b[139..171].copy_from_slice(bv.as_ref());
            b[171..203].copy_from_slice(qv.as_ref());
            b[203..211].copy_from_slice(&1_000_000u64.to_le_bytes());
            b
        };
        let mk_v4_bridge = |coin_mint: Pubkey, pc_mint: Pubkey, cv: Pubkey, pv: Pubkey| -> Vec<u8> {
            let mut b = vec![0u8; 752];
            b[0..8].copy_from_slice(&6u64.to_le_bytes());
            b[176..184].copy_from_slice(&25u64.to_le_bytes());
            b[184..192].copy_from_slice(&10_000u64.to_le_bytes());
            b[336..368].copy_from_slice(cv.as_ref());
            b[368..400].copy_from_slice(pv.as_ref());
            b[400..432].copy_from_slice(coin_mint.as_ref());
            b[432..464].copy_from_slice(pc_mint.as_ref());
            b
        };

        const CASE4_RAW: &[u8] = &[
            0x81, 0x02, 0x00, 0x1b, 0x0f, 0x00, 0x00, 0x00, 0xd9, 0x3c, 0x1c, 0x58, 0xb5, 0x54, 0x87, 0x88,
            0x6e, 0x43, 0xe8, 0x46, 0xd9, 0x63, 0x7a, 0x88, 0xf4, 0xc6, 0x58, 0x33, 0x63, 0xa9, 0x15, 0x23,
            0x58, 0x51, 0x48, 0x90, 0x69, 0x96, 0xc1, 0xc8, 0x07, 0x2f, 0xd4, 0x52, 0xbe, 0x15, 0x40, 0x7b,
            0x5c, 0xa3, 0xf5, 0xc5, 0x68, 0x89, 0x72, 0x6a, 0x59, 0xe1, 0x8e, 0xc2, 0x97, 0x43, 0xdf, 0x95,
            0x25, 0x36, 0x90, 0x95, 0xc4, 0x24, 0x85, 0xfa, 0x67, 0xf0, 0x5a, 0x57, 0xc6, 0x37, 0x0b, 0xe6,
            0x6a, 0x02, 0x31, 0xe0, 0xb6, 0x9c, 0x64, 0x5d, 0x40, 0x66, 0xc3, 0x9e, 0xdc, 0x7e, 0x61, 0xf8,
            0x22, 0xe7, 0x5e, 0x3d, 0xad, 0x37, 0x1a, 0x5a, 0x2b, 0x04, 0x05, 0x40, 0xa3, 0x83, 0xce, 0x4d,
            0x9c, 0x7c, 0xee, 0xa9, 0x3a, 0x10, 0xf3, 0x00, 0x67, 0x03, 0x77, 0xc6, 0x72, 0xa1, 0xb0, 0x87,
            0x17, 0x35, 0x39, 0xd3, 0x16, 0x09, 0x35, 0x75, 0x36, 0x78, 0x16, 0xd3, 0xca, 0x94, 0x74, 0xc1,
            0xb8, 0x42, 0x8c, 0x3f, 0x46, 0x7a, 0xd8, 0xab, 0x56, 0x8d, 0x02, 0x6e, 0xb3, 0x1f, 0xe3, 0x0c,
            0xd3, 0x2e, 0x91, 0x12, 0x06, 0xa0, 0x14, 0xc8, 0xf8, 0xc5, 0x1a, 0xa2, 0xf0, 0x5a, 0x6f, 0x89,
            0x50, 0xfc, 0xbf, 0x5d, 0xf9, 0xca, 0x39, 0x48, 0x1c, 0x6d, 0xf1, 0x33, 0x05, 0xc8, 0xb8, 0x7c,
            0x64, 0x4f, 0x4d, 0x8c, 0x6d, 0x82, 0x0b, 0x37, 0x89, 0xa6, 0x21, 0x54, 0x50, 0xfa, 0xcc, 0x8b,
            0x05, 0xfd, 0x85, 0xea, 0x7f, 0x73, 0x88, 0x09, 0x72, 0x3f, 0xd7, 0xd6, 0x63, 0x5b, 0x15, 0xf0,
            0x4a, 0x04, 0xa9, 0xaf, 0x96, 0xb3, 0x11, 0x08, 0xc7, 0xbf, 0x3a, 0x23, 0xd0, 0x02, 0xd3, 0xc1,
            0x3b, 0x47, 0x42, 0x58, 0xfa, 0x21, 0xb3, 0x3b, 0x1c, 0x7d, 0x8c, 0x18, 0x10, 0xfd, 0xad, 0xb7,
            0xcc, 0xc0, 0x91, 0x6b, 0xd0, 0x98, 0x0c, 0xe6, 0x0b, 0xd7, 0x62, 0xd5, 0xe1, 0xef, 0x6c, 0xa5,
            0x8e, 0xa9, 0x46, 0x1d, 0x11, 0xc8, 0x60, 0xf6, 0x6b, 0x8a, 0x8c, 0x1d, 0x63, 0x80, 0x5d, 0xb8,
            0x01, 0xe8, 0xbb, 0x10, 0x63, 0x5b, 0x38, 0x81, 0xe8, 0xa7, 0x67, 0x75, 0x4d, 0xa9, 0x75, 0xfd,
            0x26, 0xba, 0xc9, 0x89, 0xe9, 0xe3, 0xc3, 0xc1, 0x3b, 0xb6, 0x17, 0xad, 0x71, 0x4c, 0x50, 0x46,
            0xb6, 0x3a, 0x99, 0xaf, 0x54, 0xe3, 0x20, 0x5a, 0x13, 0xf4, 0x6b, 0xcb, 0x68, 0x45, 0xdc, 0x65,
            0xd3, 0x0c, 0xc6, 0xc0, 0x2d, 0x85, 0xc6, 0x99, 0xfa, 0x77, 0x7b, 0xd2, 0x53, 0xdf, 0x8a, 0xb4,
            0x4e, 0xc9, 0x5e, 0x54, 0x71, 0x9f, 0x27, 0x35, 0x53, 0xf0, 0x82, 0x52, 0x6c, 0x40, 0x40, 0x7d,
            0x6a, 0xa0, 0xef, 0x19, 0x67, 0xbd, 0x4e, 0x96, 0xcd, 0xc8, 0x9b, 0x62, 0x7c, 0x90, 0x25, 0xd0,
            0x9f, 0x5a, 0xeb, 0x01, 0x67, 0x3a, 0x06, 0xe2, 0xf5, 0xc9, 0x8c, 0x7e, 0x66, 0xf3, 0x9e, 0xad,
            0x13, 0x65, 0x75, 0xdd, 0xf7, 0x1f, 0xb2, 0xc0, 0x7d, 0xb2, 0x16, 0x05, 0x03, 0xb1, 0xb3, 0xe0,
            0xfc, 0x56, 0xb8, 0xaa, 0x32, 0x74, 0x1f, 0x0c, 0x05, 0xd3, 0x9b, 0x96, 0xf2, 0x64, 0x1f, 0x22,
            0x98, 0x25, 0x27, 0x1b, 0xc2, 0xdb, 0x71, 0xb1, 0x48, 0xf4, 0x1a, 0x6f, 0x2b, 0x6e, 0x6e, 0x01,
            0x0b, 0x3e, 0x54, 0xf9, 0x9a, 0x04, 0x82, 0x49, 0xcc, 0xb6, 0xa8, 0x25, 0x1e, 0x60, 0xc4, 0x97,
            0x79, 0x32, 0x35, 0x0d, 0xa2, 0x63, 0xd3, 0x4e, 0xda, 0xee, 0x22, 0x6a, 0x9e, 0xb9, 0xa3, 0x8b,
            0xee, 0x82, 0xf3, 0x25, 0xdb, 0x95, 0xfe, 0x64, 0xc2, 0xfb, 0xb4, 0x33, 0x11, 0x3d, 0xad, 0x17,
            0x21, 0x7b, 0x1b, 0x42, 0xbb, 0x2a, 0x9a, 0x85, 0x1e, 0xe8, 0xe9, 0xe2, 0xc9, 0xc4, 0x66, 0x75,
            0xcf, 0x13, 0x04, 0xe4, 0xc2, 0x73, 0xf2, 0xa1, 0xea, 0x1f, 0xd1, 0x4e, 0x30, 0x92, 0x44, 0xfd,
            0x72, 0x6c, 0x4d, 0x39, 0x10, 0x12, 0x94, 0x28, 0x2d, 0x95, 0x3e, 0x40, 0x8e, 0xea, 0x83, 0xe5,
            0x9e, 0xf0, 0xd6, 0xef, 0xa8, 0xc2, 0x58, 0xb4, 0x25, 0x3a, 0xd3, 0x11, 0x89, 0xf9, 0xce, 0x67,
            0x3d, 0x86, 0x8c, 0x8c, 0x70, 0xdd, 0x08, 0xab, 0x19, 0x71, 0xc2, 0xc6, 0x29, 0x4e, 0xff, 0xb4,
            0x9f, 0xad, 0xc1, 0xcb, 0xbd, 0xa9, 0x41, 0xda, 0x6e, 0x8e, 0xe1, 0x3e, 0x1a, 0x73, 0x90, 0x29,
            0xe9, 0xf3, 0x25, 0xfe, 0x77, 0xe2, 0x0a, 0x30, 0x70, 0x5c, 0x2e, 0x89, 0x77, 0x29, 0x8d, 0x60,
            0x50, 0x27, 0x2d, 0x94, 0x52, 0xb5, 0x36, 0x00, 0x1a, 0x6d, 0xf2, 0x45, 0x2f, 0x0a, 0x40, 0x27,
            0x87, 0x41, 0x3f, 0xa1, 0x30, 0xc7, 0xf0, 0x4b, 0xb0, 0x7a, 0x41, 0x04, 0x12, 0xf1, 0x53, 0x87,
            0x91, 0x1a, 0x55, 0x5d, 0xc8, 0x4e, 0xe0, 0x50, 0x27, 0x01, 0xf8, 0x98, 0x39, 0xa1, 0xcb, 0x7d,
            0xe9, 0x59, 0x5d, 0xcd, 0x77, 0xd1, 0xc2, 0x85, 0xd5, 0x6a, 0x76, 0xc8, 0xf5, 0x2b, 0x7d, 0xe4,
            0x2e, 0x4f, 0x1f, 0x78, 0xda, 0x82, 0x1f, 0x6c, 0x4a, 0xdb, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x56, 0xe0, 0xf6, 0x93, 0x66,
            0x5a, 0xcf, 0x44, 0xdb, 0x15, 0x68, 0xbf, 0x17, 0x5b, 0xaa, 0x51, 0x89, 0xcb, 0x97, 0xf5, 0xd2,
            0xff, 0x3b, 0x65, 0x5d, 0x2b, 0xb6, 0xfd, 0x6d, 0x18, 0xb0, 0x04, 0x79, 0xd5, 0x5b, 0xf2, 0x31,
            0xc0, 0x6e, 0xee, 0x74, 0xc5, 0x6e, 0xce, 0x68, 0x15, 0x07, 0xfd, 0xb1, 0xb2, 0xde, 0xa3, 0xf4,
            0x8e, 0x51, 0x02, 0xb1, 0xcd, 0xa2, 0x56, 0xbc, 0x13, 0x8f, 0x05, 0x4a, 0x53, 0x5a, 0x99, 0x29,
            0x21, 0x06, 0x4d, 0x24, 0xe8, 0x71, 0x60, 0xda, 0x38, 0x7c, 0x7c, 0x35, 0xb5, 0xdd, 0xbc, 0x92,
            0xbb, 0x81, 0xe4, 0x1f, 0xa8, 0x40, 0x41, 0x05, 0x44, 0x8d, 0x06, 0x9b, 0x88, 0x57, 0xfe, 0xab,
            0x81, 0x84, 0xfb, 0x68, 0x7f, 0x63, 0x46, 0x18, 0xc0, 0x35, 0xda, 0xc4, 0x39, 0xdc, 0x1a, 0xeb,
            0x3b, 0x55, 0x98, 0xa0, 0xf0, 0x00, 0x00, 0x00, 0x00, 0x01, 0x06, 0xa7, 0xd5, 0x17, 0x18, 0x7b,
            0xd1, 0x66, 0x35, 0xda, 0xd4, 0x04, 0x55, 0xfd, 0xc2, 0xc0, 0xc1, 0x24, 0xc6, 0x8f, 0x21, 0x56,
            0x75, 0xa5, 0xdb, 0xba, 0xcb, 0x5f, 0x08, 0x00, 0x00, 0x00, 0x06, 0xdd, 0xf6, 0xe1, 0xd7, 0x65,
            0xa1, 0x93, 0xd9, 0xcb, 0xe1, 0x46, 0xce, 0xeb, 0x79, 0xac, 0x1c, 0xb4, 0x85, 0xed, 0x5f, 0x5b,
            0x37, 0x91, 0x3a, 0x8c, 0xf5, 0x85, 0x7e, 0xff, 0x00, 0xa9, 0x06, 0xdd, 0xf6, 0xe1, 0xee, 0x75,
            0x8f, 0xde, 0x18, 0x42, 0x5d, 0xbc, 0xe4, 0x6c, 0xcd, 0xda, 0xb6, 0x1a, 0xfc, 0x4d, 0x83, 0xb9,
            0x0d, 0x27, 0xfe, 0xbd, 0xf9, 0x28, 0xd8, 0xa1, 0x8b, 0xfc, 0x0c, 0x14, 0xde, 0xfc, 0x82, 0x5e,
            0xc6, 0x76, 0x94, 0x25, 0x08, 0x18, 0xbb, 0x65, 0x40, 0x65, 0xf4, 0x29, 0x8d, 0x31, 0x56, 0xd5,
            0x71, 0xb4, 0xd4, 0xf8, 0x09, 0x0c, 0x18, 0xe9, 0xa8, 0x63, 0x35, 0x9b, 0x63, 0x88, 0xb8, 0x24,
            0x51, 0x82, 0x6c, 0xbb, 0x83, 0xbb, 0x94, 0x21, 0x7a, 0xf9, 0x65, 0x86, 0x08, 0x62, 0x9f, 0x81,
            0x63, 0x4f, 0x0a, 0x24, 0x49, 0xde, 0x6b, 0x50, 0x9c, 0x76, 0x3a, 0x86, 0x5e, 0x69, 0xee, 0x0f,
            0x54, 0x80, 0xca, 0xbc, 0xf6, 0x63, 0x57, 0xe4, 0xdc, 0x2f, 0x18, 0xd5, 0x8d, 0x45, 0xc1, 0xea,
            0x74, 0x89, 0xfb, 0x37, 0x23, 0xd9, 0x79, 0x3c, 0x72, 0xa6, 0x41, 0x24, 0x6e, 0xcc, 0x7d, 0x78,
            0xfe, 0x81, 0xe4, 0x17, 0x73, 0xa4, 0x69, 0x65, 0x41, 0x99, 0x37, 0x92, 0x3a, 0x07, 0x64, 0x47,
            0x97, 0xdf, 0x6f, 0x3e, 0xb5, 0x14, 0x42, 0x60, 0x10, 0xcb, 0x49, 0xd3, 0xde, 0xc4, 0xc9, 0x03,
            0x94, 0x8f, 0x4d, 0xd5, 0x73, 0x8d, 0xb2, 0x40, 0xf8, 0x8b, 0x40, 0xfe, 0x5b, 0x60, 0x51, 0xa3,
            0x5d, 0x97, 0x01, 0x3d, 0x8f, 0xf0, 0x13, 0xbf, 0xcd, 0x6f, 0x51, 0xaa, 0xbf, 0xbe, 0x2a, 0x1b,
            0xd7, 0x83, 0xd1, 0x92, 0x1f, 0xe6, 0xb7, 0xad, 0x60, 0x81, 0xdf, 0x17, 0x90, 0xdb, 0xd8, 0x1d,
            0xa0, 0xc9, 0x1d, 0x63, 0x4f, 0x10, 0x99, 0x09, 0x37, 0xac, 0x6f, 0x9a, 0xb4, 0xa4, 0xf1, 0x95,
            0x8d, 0xc0, 0xa9, 0xc9, 0x4c, 0x3f, 0xb7, 0x2c, 0x07, 0x99, 0x58, 0x43, 0xed, 0xa4, 0x85, 0xe3,
            0xa2, 0x4f, 0x10, 0xc6, 0x93, 0x99, 0xf8, 0x19, 0x94, 0x0f, 0x82, 0x46, 0x5e, 0x4e, 0xd7, 0x85,
            0x88, 0xde, 0x20, 0x2a, 0x82, 0xd5, 0x50, 0x5e, 0xe0, 0x95, 0x36, 0xe0, 0xfd, 0x56, 0xa2, 0x44,
            0x8f, 0x12, 0xee, 0xd7, 0x00, 0xdb, 0x4d, 0xcf, 0xca, 0x97, 0x89, 0x0b, 0xa6, 0x44, 0xfe, 0x1f,
            0x55, 0xaa, 0x19, 0xf1, 0x1c, 0xd2, 0xd2, 0xec, 0x14, 0xd3, 0x23, 0x3b, 0x6e, 0x0a, 0x4b, 0xea,
            0xee, 0xf7, 0x2b, 0x69, 0x85, 0x8e, 0x21, 0xe1, 0x70, 0xd6, 0x8c, 0x97, 0x25, 0x8f, 0x4e, 0x24,
            0x89, 0xf1, 0xbb, 0x3d, 0x10, 0x29, 0x14, 0x8e, 0x0d, 0x83, 0x0b, 0x5a, 0x13, 0x99, 0xda, 0xff,
            0x10, 0x84, 0x04, 0x8e, 0x7b, 0xd8, 0xdb, 0xe9, 0xf8, 0x59, 0x9f, 0x32, 0xda, 0x9c, 0x1f, 0x6c,
            0x12, 0x50, 0xc0, 0x9b, 0x73, 0x39, 0x23, 0xec, 0xc3, 0x67, 0x0d, 0x28, 0x63, 0xe7, 0xd4, 0x6a,
            0x9c, 0x1c, 0xf4, 0x7d, 0xfd, 0xbb, 0xd0, 0xd5, 0xfe, 0x57, 0xac, 0xf1, 0x36, 0xeb, 0x01, 0xfc,
            0x1c, 0x4e, 0x88, 0x3d, 0x23, 0xc8, 0xb5, 0x84, 0x4a, 0xb5, 0x9a, 0x37, 0xf6, 0x6a, 0xdd, 0x57,
            0xc5, 0xe9, 0xac, 0x3b, 0x53, 0xe0, 0x59, 0xd3, 0x5c, 0x64, 0xb4, 0x3f, 0xfa, 0x27, 0xf5, 0xd7,
            0xf6, 0x4a, 0x74, 0xc0, 0x9b, 0x1f, 0x29, 0x58, 0x79, 0xde, 0x4b, 0x09, 0xab, 0x36, 0xdf, 0xc9,
            0xdd, 0x51, 0x4b, 0x32, 0x1a, 0xa7, 0xb3, 0x8c, 0xe5, 0xe8, 0xc1, 0xa7, 0x22, 0xb8, 0xb2, 0xb9,
            0x6e, 0x2c, 0x00, 0x27, 0x21, 0xcf, 0x9b, 0x20, 0xe8, 0x11, 0x44, 0x68, 0xc3, 0x73, 0x0e, 0x50,
            0xf5, 0xee, 0xd5, 0xd5, 0x23, 0x67, 0xef, 0xa6, 0x62, 0x58, 0xc6, 0xfa, 0x7a, 0xf3, 0xbe, 0xdb,
            0xad, 0x3a, 0x3d, 0x65, 0xf3, 0x6a, 0xab, 0xc9, 0x74, 0x31, 0xb1, 0xbb, 0xe4, 0xc2, 0xd2, 0xf6,
            0xe0, 0xe4, 0x7c, 0xa6, 0x02, 0x03, 0x45, 0x2f, 0x5d, 0x61, 0xe5, 0x4a, 0x70, 0x95, 0x28, 0x83,
            0x9f, 0x61, 0xc0, 0xb9, 0xb8, 0x60, 0x79, 0x89, 0x1c, 0x13, 0x92, 0x16, 0xe4, 0x7a, 0x71, 0xb6,
            0x2f, 0xb7, 0x3b, 0xec, 0x72, 0x16, 0x94, 0x58, 0x74, 0x5e, 0xeb, 0x0b, 0xe0, 0xff, 0xcd, 0x60,
            0xff, 0x6c, 0x45, 0x84, 0x26, 0xef, 0xe6, 0xad, 0x43, 0xc9, 0x31, 0xed, 0x12, 0xd3, 0xa3, 0xd6,
            0x27, 0xf9, 0xdd, 0x7f, 0x58, 0x33, 0xc2, 0x16, 0xa1, 0x1f, 0xfc, 0xd1, 0x3d, 0xa0, 0x41, 0x55,
            0x90, 0x13, 0xcf, 0x4a, 0xeb, 0xa1, 0xa8, 0x4e, 0xd7, 0x02, 0x3a, 0xd4, 0xff, 0x21, 0xa8, 0x47,
            0x47, 0xff, 0x3b, 0x05, 0xab, 0x30, 0xfa, 0x82, 0x07, 0xc3, 0x0a, 0xf1, 0xc3, 0x43, 0x21, 0x88,
            0xca, 0x3a, 0x63, 0x51, 0x35, 0xa1, 0x3a, 0x18, 0x95, 0x1a, 0xce, 0xbd, 0x29, 0xe6, 0xac, 0x2d,
            0xae, 0xa6, 0x0b, 0xf2, 0x5c, 0x87, 0x5c, 0x40, 0x0b, 0xf3, 0xa0, 0x86, 0x01, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x24, 0x96, 0x04, 0x00, 0x00, 0x00, 0x00, 0x04, 0x1a, 0x05, 0x0a, 0x00, 0x1a, 0x04,
            0x0a, 0x00, 0x25, 0x06, 0x01, 0x00, 0x21, 0x37, 0x45, 0x00, 0x14, 0x02, 0x0c, 0x00, 0x17, 0x00,
            0x1b, 0x00, 0x1a, 0x04, 0x0a, 0x00, 0x10, 0x2a, 0x11, 0x01, 0x29, 0x0c, 0x78, 0x74, 0x13, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x06, 0x10, 0x2a, 0x05, 0x01, 0x0c, 0xc8, 0x6c, 0x20, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x06, 0x00, 0x07, 0x01, 0x18, 0x14, 0x1a, 0x01, 0x01, 0x07, 0x0a, 0x24, 0x1f, 0x02,
            0x13, 0x1a, 0x1b, 0x14, 0x2b, 0x1c, 0x15, 0x1e, 0x22, 0x27, 0x10, 0x16, 0x25, 0x20, 0x18, 0x0c,
            0x0e, 0x0d, 0x2c, 0x20, 0x12, 0x06, 0x0f, 0x01, 0x10, 0x07, 0x2a, 0x18, 0x1a, 0x1a, 0x16, 0x28,
            0x16, 0x26, 0x01, 0x09, 0x0b, 0x03, 0x07, 0x10, 0x1a, 0x1a, 0x18, 0x2a, 0x19, 0x2d, 0x16, 0x1d,
            0x23, 0xe0, 0x34, 0x82, 0x8d, 0x49, 0x0a, 0x71, 0xc5, 0x40, 0x17, 0x76, 0x32, 0x00, 0x00, 0x00,
            0x00, 0xfc, 0xa5, 0x78, 0xb3, 0x59, 0x08, 0x00, 0x00, 0x02, 0x28, 0x00, 0x00, 0x00, 0xbb, 0x64,
            0xfa, 0xcc, 0x31, 0xc4, 0xaf, 0x14, 0x40, 0x17, 0x76, 0x32, 0x00, 0x00, 0x00, 0x00, 0xdc, 0x9c,
            0x92, 0x65, 0x03, 0x00, 0x00, 0x00, 0x64, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
            0xcd, 0x00, 0x10, 0x27, 0x00, 0x01, 0x00, 0x04, 0x02, 0x00, 0x00, 0x00, 0x10, 0x27, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x70, 0x66, 0x63, 0x31, 0x3a, 0x65, 0x4e, 0x4c, 0x53, 0x62, 0x4a, 0x52,
            0x66, 0x52, 0x6d, 0x4b, 0x36, 0x7a, 0x45, 0x74, 0x4d, 0x48, 0x52, 0x56, 0x46, 0x63, 0x77, 0x10,
            0x2a, 0x08, 0x01, 0x0c, 0x39, 0xc8, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x06, 0xbd, 0xa4, 0x8c,
            0x9b, 0x75, 0xf7, 0xac, 0xde, 0x02, 0xa8, 0x82, 0x74, 0x5c, 0x2e, 0x48, 0xc4, 0x11, 0xd2, 0x99,
            0x84, 0x51, 0x17, 0xc2, 0xe7, 0x17, 0xe9, 0x65, 0xd8, 0x28, 0x44, 0x45, 0xa8, 0xe4, 0xcd, 0x0f,
            0xfd, 0x42, 0x1d, 0xeb, 0x67, 0x9a, 0x15, 0xe9, 0x76, 0xf6, 0x60, 0xc2, 0x81, 0x80, 0xa6, 0x4e,
            0xd6, 0x6f, 0xe5, 0x03, 0x1c, 0xca, 0x42, 0x03, 0xbb, 0x09, 0xe1, 0xfe, 0x03, 0xae, 0xe3, 0xa9,
            0x28, 0xc3, 0x41, 0xf2, 0xea, 0xed, 0xcf, 0xb6, 0x87, 0x9b, 0x31, 0x04, 0x0c, 0x3b, 0x7f, 0x8d,
            0xa0, 0xbd, 0x64, 0xe7, 0x0e, 0x45, 0xa3, 0xef, 0x80, 0xe4, 0xff, 0xda, 0x03, 0xf1, 0x8a, 0x1e,
            0xe1, 0xf8, 0x5a, 0x5f, 0xb6, 0x61, 0xab, 0x3b, 0xc6, 0xc6, 0x5e, 0x84, 0x03, 0xb4, 0x93, 0x9d,
            0xb8, 0x38, 0x7c, 0x2a, 0x8f, 0x75, 0xdb, 0x49, 0xf0, 0x73, 0x53, 0xd4, 0x0d,
        ];
        const CASE5_RAW: &[u8] = &[
            0x81, 0x02, 0x00, 0x19, 0x0f, 0x00, 0x00, 0x00, 0x92, 0x4b, 0xed, 0x0a, 0x65, 0x4e, 0x68, 0xde,
            0x8c, 0x3b, 0xbd, 0x0e, 0x51, 0x44, 0xbd, 0x14, 0xa7, 0x76, 0xee, 0x47, 0x22, 0xc0, 0x36, 0xe2,
            0xc4, 0xd5, 0x5a, 0x06, 0x7a, 0xe8, 0x7f, 0x6f, 0x04, 0x37, 0x8f, 0xe8, 0xf6, 0x05, 0xd6, 0xe1,
            0xc7, 0x55, 0x6c, 0x37, 0x62, 0xed, 0xbd, 0xd1, 0x6c, 0x1f, 0xa0, 0x97, 0x2d, 0x5c, 0x5b, 0xa8,
            0xe3, 0x69, 0x3e, 0x1f, 0x7a, 0xb9, 0x64, 0xed, 0x56, 0xb4, 0x26, 0xce, 0x09, 0xa1, 0x21, 0x6d,
            0xac, 0x06, 0xab, 0x02, 0xbb, 0xa0, 0x99, 0x1b, 0xae, 0x46, 0x25, 0xeb, 0x3d, 0x82, 0xc9, 0x0e,
            0xf8, 0x4b, 0x40, 0x96, 0x41, 0x1f, 0x2f, 0x84, 0xd3, 0x8a, 0x00, 0x4f, 0x98, 0x99, 0x4d, 0xef,
            0x84, 0x76, 0x06, 0x2f, 0x7a, 0x2e, 0x77, 0x70, 0x97, 0xf3, 0x50, 0x39, 0xd1, 0xbb, 0xb4, 0xe7,
            0xdb, 0x71, 0xc2, 0x1c, 0x19, 0x01, 0xa3, 0x65, 0xb9, 0x3f, 0x16, 0x5f, 0x95, 0x72, 0xc5, 0xa9,
            0x6a, 0xa5, 0x02, 0xdd, 0x51, 0x10, 0x54, 0xa2, 0x6a, 0x6d, 0x25, 0x8e, 0xf7, 0xc1, 0xd6, 0xd6,
            0xc1, 0xae, 0xe1, 0x29, 0x19, 0x14, 0xdc, 0x51, 0x02, 0x32, 0x16, 0xd3, 0xca, 0x94, 0x74, 0xc1,
            0xb8, 0x42, 0x8c, 0x3f, 0x46, 0x7a, 0xd8, 0xab, 0x56, 0x8d, 0x02, 0x6e, 0xb3, 0x1f, 0xe3, 0x0c,
            0xd3, 0x2e, 0x91, 0x12, 0x06, 0xa0, 0x14, 0xc8, 0xf8, 0xc5, 0x32, 0x79, 0xb3, 0x7a, 0x3e, 0x79,
            0x6b, 0x41, 0x0e, 0x99, 0xc7, 0xbe, 0x00, 0x88, 0x95, 0x80, 0xb3, 0x75, 0xa2, 0x28, 0x48, 0xc3,
            0x66, 0xc4, 0xb3, 0xab, 0x23, 0x05, 0xb7, 0x3f, 0xd4, 0xf9, 0x34, 0x57, 0x69, 0xab, 0x63, 0x47,
            0x02, 0xc3, 0x1a, 0x86, 0x3d, 0xce, 0x95, 0x73, 0xb0, 0x52, 0x81, 0x59, 0x58, 0xb6, 0xad, 0x6c,
            0xe6, 0xef, 0xc3, 0x4a, 0x36, 0xa5, 0x65, 0xa0, 0x29, 0x94, 0x56, 0xf8, 0x65, 0xa0, 0xa2, 0x29,
            0x12, 0x0a, 0x8d, 0xe3, 0x18, 0xae, 0x10, 0x42, 0x2e, 0x87, 0x74, 0x6b, 0x4d, 0x8e, 0xc6, 0x77,
            0x96, 0x3c, 0xc2, 0x2a, 0x6f, 0x65, 0x88, 0xe1, 0xc0, 0xc8, 0x58, 0x0c, 0x3a, 0x4d, 0x05, 0xc0,
            0x65, 0x8b, 0x3d, 0xe5, 0xc8, 0x5a, 0x58, 0xb6, 0xf1, 0x97, 0x20, 0x54, 0x98, 0x17, 0xa5, 0x30,
            0x70, 0x44, 0x83, 0xcf, 0xcd, 0x66, 0xcf, 0xf7, 0x88, 0xf0, 0x5e, 0xa8, 0xb5, 0xda, 0xd8, 0x5f,
            0xce, 0x6b, 0x02, 0x8b, 0xc5, 0x35, 0x26, 0xad, 0xf3, 0xa4, 0x0b, 0x3a, 0x1a, 0x69, 0xc5, 0x05,
            0xf2, 0xbd, 0xad, 0xb4, 0xe2, 0xfb, 0x30, 0xf5, 0xcc, 0x05, 0x6b, 0xcb, 0x68, 0x45, 0xdc, 0x65,
            0xd3, 0x0c, 0xc6, 0xc0, 0x2d, 0x85, 0xc6, 0x99, 0xfa, 0x77, 0x7b, 0xd2, 0x53, 0xdf, 0x8a, 0xb4,
            0x4e, 0xc9, 0x5e, 0x54, 0x71, 0x9f, 0x27, 0x35, 0x53, 0xf0, 0x70, 0x2f, 0x9d, 0x03, 0xd9, 0xbe,
            0x66, 0x9e, 0xbf, 0x01, 0x3c, 0x1a, 0xe2, 0xe9, 0x95, 0xae, 0x0e, 0xe5, 0xb0, 0x0f, 0x30, 0xad,
            0xed, 0xc4, 0x2c, 0x4f, 0x52, 0xc7, 0x40, 0x7c, 0x41, 0x9b, 0x79, 0x30, 0x7d, 0xdb, 0x53, 0x26,
            0xbd, 0x7c, 0x5f, 0x33, 0x3b, 0x69, 0x53, 0x2f, 0xc7, 0x60, 0x91, 0x76, 0x83, 0x5f, 0xcb, 0x66,
            0xdc, 0x2e, 0x4b, 0xf7, 0x98, 0xdf, 0x82, 0xa5, 0x96, 0x3a, 0x80, 0x04, 0x8f, 0x55, 0x47, 0x87,
            0xcb, 0x53, 0x17, 0xd1, 0xad, 0x3e, 0xa0, 0xe5, 0xae, 0x1d, 0xee, 0x3f, 0x36, 0x61, 0xb1, 0x23,
            0x23, 0x4f, 0x25, 0xf9, 0x82, 0x85, 0xc6, 0x75, 0x3b, 0x75, 0x85, 0x80, 0xc1, 0xbf, 0x74, 0x72,
            0x51, 0xfa, 0x5b, 0xa4, 0xe4, 0xbe, 0x9f, 0x2e, 0x87, 0x9a, 0xec, 0x34, 0x3f, 0xe4, 0xf3, 0x2b,
            0x02, 0xc7, 0x37, 0x6b, 0x3e, 0x2d, 0x4d, 0x9f, 0xde, 0xa5, 0x8c, 0x8c, 0x24, 0x2b, 0xd5, 0xe2,
            0x2f, 0x8f, 0x98, 0x1e, 0x8f, 0xd0, 0xb7, 0x31, 0x3a, 0xe5, 0x67, 0x3d, 0x44, 0x81, 0x49, 0x26,
            0xbe, 0xf7, 0x9a, 0x04, 0x08, 0xe4, 0x9e, 0x27, 0x36, 0xe0, 0x8c, 0x7e, 0x66, 0xf3, 0x9e, 0xad,
            0x13, 0x65, 0x75, 0xdd, 0xf7, 0x1f, 0xb2, 0xc0, 0x7d, 0xb2, 0x16, 0x05, 0x03, 0xb1, 0xb3, 0xe0,
            0xfc, 0x56, 0xb8, 0xaa, 0x32, 0x74, 0x1f, 0x0c, 0x05, 0xd3, 0xa1, 0x35, 0xe6, 0x09, 0xde, 0x05,
            0x29, 0x45, 0x78, 0xbe, 0xb6, 0xb7, 0x67, 0x58, 0x0b, 0x9a, 0x77, 0xca, 0x43, 0x77, 0x05, 0x6e,
            0x03, 0xb5, 0x6a, 0x90, 0x7b, 0x8f, 0xd3, 0x79, 0x13, 0x99, 0xb2, 0x36, 0x90, 0xd7, 0xd0, 0x75,
            0x8d, 0x1d, 0x5d, 0x8b, 0x89, 0x50, 0xce, 0xc7, 0xa9, 0xb4, 0xd7, 0xc7, 0x9a, 0xe8, 0xff, 0xb5,
            0xc6, 0xba, 0x0d, 0xbd, 0x62, 0xa1, 0x98, 0x37, 0x93, 0x5b, 0xb2, 0xa2, 0x4a, 0x45, 0x1c, 0xbe,
            0x95, 0x5b, 0xe1, 0x28, 0x3a, 0xbf, 0xbd, 0x4f, 0x5a, 0x12, 0xe2, 0x3a, 0x4d, 0xb8, 0xc9, 0xbb,
            0x6b, 0x1f, 0x3c, 0x06, 0x09, 0x57, 0xfe, 0xdc, 0x92, 0xf8, 0xcd, 0x56, 0x7f, 0x9c, 0xa0, 0xf2,
            0xc6, 0x62, 0xb7, 0x3d, 0xf1, 0xb7, 0x52, 0x68, 0x93, 0xb3, 0x2d, 0xae, 0xb6, 0x40, 0xf1, 0x97,
            0xbc, 0x0c, 0xf8, 0x75, 0x1f, 0x59, 0x57, 0x8c, 0xef, 0xb0, 0xc8, 0x4d, 0xf2, 0x43, 0x38, 0x98,
            0x3b, 0xe4, 0xa8, 0x5b, 0x30, 0x97, 0xba, 0xf4, 0x0b, 0xc9, 0x57, 0x11, 0x08, 0xd2, 0x89, 0xac,
            0x00, 0xb3, 0x68, 0xdf, 0x17, 0x5d, 0x44, 0x75, 0xcf, 0x7a, 0xce, 0xc7, 0x2b, 0xf6, 0x16, 0x4c,
            0x2c, 0x2f, 0x33, 0x46, 0xe5, 0xa3, 0x94, 0xc4, 0x6e, 0xe5, 0xf0, 0x43, 0x4a, 0xfd, 0x38, 0xe4,
            0x3e, 0x62, 0xe5, 0xa9, 0xd5, 0xa3, 0x35, 0x7e, 0x53, 0x8f, 0xce, 0xcc, 0x7b, 0xdc, 0x48, 0xfa,
            0x7c, 0xb3, 0x30, 0xc6, 0x26, 0x04, 0x24, 0x43, 0xbb, 0x73, 0x1e, 0x14, 0x36, 0x8f, 0xf4, 0xb5,
            0xe3, 0xe3, 0xd4, 0xf9, 0x7d, 0xe5, 0xaf, 0xa7, 0x8e, 0xdd, 0xd9, 0x85, 0x91, 0xdf, 0xe8, 0xbc,
            0x04, 0x21, 0xd6, 0xdf, 0xe6, 0xd9, 0x24, 0x34, 0x76, 0x6a, 0x11, 0x6c, 0x79, 0xca, 0x64, 0x48,
            0xc6, 0x95, 0x04, 0x65, 0xf4, 0xbd, 0xb0, 0xaf, 0x36, 0x0d, 0xe0, 0x68, 0x4c, 0x78, 0xba, 0x52,
            0x23, 0xce, 0x1d, 0x5d, 0x1f, 0x66, 0x4c, 0xd7, 0x87, 0x06, 0x1e, 0x69, 0x88, 0x40, 0xd5, 0x5d,
            0xc5, 0x01, 0x43, 0x18, 0x20, 0x8c, 0xf2, 0xdc, 0x6a, 0x12, 0xed, 0xb4, 0x64, 0x0f, 0x26, 0x9c,
            0x60, 0x9a, 0xa9, 0xc0, 0xda, 0xca, 0x91, 0xc6, 0xee, 0x90, 0x3a, 0x42, 0xa1, 0xb5, 0x51, 0xbb,
            0xdf, 0x98, 0x3a, 0x49, 0xd4, 0x21, 0x5b, 0xde, 0xe5, 0x41, 0xfa, 0x66, 0x97, 0xa2, 0x90, 0x9a,
            0xbc, 0x99, 0x0c, 0xed, 0x6d, 0x36, 0xfa, 0x78, 0xeb, 0xa0, 0xfc, 0x0c, 0x88, 0x6d, 0xbc, 0xcc,
            0xdc, 0x0a, 0x49, 0x23, 0x76, 0x2f, 0x53, 0x21, 0x58, 0xc6, 0xfc, 0x03, 0x94, 0xb4, 0xf8, 0xf1,
            0x2e, 0xf1, 0xe5, 0x83, 0xfe, 0x53, 0xed, 0x8e, 0x14, 0xcc, 0x67, 0x86, 0x21, 0x3d, 0x3e, 0x71,
            0x64, 0x2a, 0x18, 0x39, 0x62, 0x17, 0x10, 0x51, 0xc7, 0x01, 0xfe, 0x31, 0xcb, 0xc2, 0x3e, 0xda,
            0x0e, 0x0a, 0xed, 0xe2, 0x22, 0x6d, 0x16, 0xd4, 0xcb, 0x36, 0x0f, 0x97, 0xd3, 0xe7, 0x03, 0x7c,
            0xf9, 0x51, 0x62, 0x70, 0x26, 0x6a, 0xe4, 0x9b, 0xf2, 0x7c, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x19, 0xa3, 0x1a, 0x32, 0x68, 0x62,
            0x40, 0x6c, 0xfc, 0x72, 0xe7, 0x67, 0x43, 0xe0, 0x2b, 0x47, 0xa0, 0x83, 0x7b, 0x96, 0xd2, 0x84,
            0xc5, 0x7d, 0x9c, 0xc1, 0x31, 0x68, 0x16, 0xb2, 0x8a, 0x10, 0x20, 0x7c, 0xec, 0xda, 0x5b, 0xcc,
            0x6c, 0xb1, 0xea, 0xf0, 0xf1, 0x6d, 0x68, 0x40, 0x45, 0x66, 0xb1, 0x8d, 0x56, 0xd2, 0x48, 0x1a,
            0xcb, 0x31, 0x70, 0x32, 0x65, 0x6e, 0x90, 0x55, 0x1c, 0x78, 0x35, 0x9b, 0x63, 0x88, 0xb8, 0x24,
            0x51, 0x82, 0x6c, 0xbb, 0x83, 0xbb, 0x94, 0x21, 0x7a, 0xf9, 0x65, 0x86, 0x08, 0x62, 0x9f, 0x81,
            0x63, 0x4f, 0x0a, 0x24, 0x49, 0xde, 0x6b, 0x50, 0x9c, 0x76, 0x41, 0x24, 0x6e, 0xcc, 0x7d, 0x78,
            0xfe, 0x81, 0xe4, 0x17, 0x73, 0xa4, 0x69, 0x65, 0x41, 0x99, 0x37, 0x92, 0x3a, 0x07, 0x64, 0x47,
            0x97, 0xdf, 0x6f, 0x3e, 0xb5, 0x14, 0x42, 0x60, 0x10, 0xcb, 0x4e, 0xbc, 0x01, 0x44, 0x84, 0x2d,
            0xa7, 0x36, 0xe0, 0x61, 0x7b, 0xf7, 0x70, 0xbf, 0x46, 0x2f, 0x76, 0x4f, 0xf0, 0xd3, 0xef, 0x11,
            0x3f, 0xe7, 0x3c, 0xa5, 0x0b, 0x63, 0x83, 0xaf, 0x1b, 0x66, 0x76, 0x43, 0x3d, 0xfe, 0x7e, 0xee,
            0xfd, 0x2a, 0x1d, 0x31, 0xfe, 0x0a, 0x1d, 0x44, 0xe5, 0x46, 0x35, 0x08, 0x34, 0x99, 0x82, 0x9a,
            0x59, 0xda, 0x2a, 0x15, 0x98, 0x28, 0x13, 0xc6, 0xde, 0x78, 0x89, 0x0b, 0xa6, 0x44, 0xfe, 0x1f,
            0x55, 0xaa, 0x19, 0xf1, 0x1c, 0xd2, 0xd2, 0xec, 0x14, 0xd3, 0x23, 0x3b, 0x6e, 0x0a, 0x4b, 0xea,
            0xee, 0xf7, 0x2b, 0x69, 0x85, 0x8e, 0x21, 0xe1, 0x70, 0xd6, 0x8c, 0x97, 0x25, 0x8f, 0x4e, 0x24,
            0x89, 0xf1, 0xbb, 0x3d, 0x10, 0x29, 0x14, 0x8e, 0x0d, 0x83, 0x0b, 0x5a, 0x13, 0x99, 0xda, 0xff,
            0x10, 0x84, 0x04, 0x8e, 0x7b, 0xd8, 0xdb, 0xe9, 0xf8, 0x59, 0x9f, 0x32, 0xda, 0x9c, 0x1f, 0x6c,
            0x12, 0x50, 0xc0, 0x9b, 0x73, 0x39, 0x23, 0xec, 0xc3, 0x67, 0x0d, 0x28, 0x63, 0xe7, 0xd4, 0x6a,
            0x9c, 0x1c, 0xf4, 0x7d, 0xfd, 0xbb, 0xd0, 0xd5, 0xfe, 0x57, 0xb2, 0x70, 0xd6, 0x7f, 0xa9, 0x8c,
            0x51, 0xcf, 0x02, 0x13, 0x05, 0x13, 0x58, 0x96, 0x2b, 0xaf, 0x35, 0x74, 0x2b, 0xed, 0x59, 0xc9,
            0xd9, 0x44, 0x5e, 0x9c, 0x0d, 0x0c, 0x85, 0xc7, 0xcd, 0x91, 0xb5, 0xe3, 0x4a, 0x14, 0xe2, 0xbc,
            0x73, 0x48, 0x69, 0x0e, 0xe1, 0xf5, 0xaf, 0x5d, 0xee, 0xd6, 0x55, 0x38, 0x40, 0xa3, 0x6d, 0xaa,
            0xb8, 0x60, 0xb0, 0x50, 0x60, 0x73, 0xbd, 0xc0, 0x3c, 0x10, 0xc6, 0xfa, 0x7a, 0xf3, 0xbe, 0xdb,
            0xad, 0x3a, 0x3d, 0x65, 0xf3, 0x6a, 0xab, 0xc9, 0x74, 0x31, 0xb1, 0xbb, 0xe4, 0xc2, 0xd2, 0xf6,
            0xe0, 0xe4, 0x7c, 0xa6, 0x02, 0x03, 0x45, 0x2f, 0x5d, 0x61, 0xdb, 0xe1, 0x4c, 0x2b, 0xa6, 0x01,
            0x3d, 0x7b, 0x65, 0x5c, 0x5e, 0x10, 0x3d, 0x36, 0x3a, 0xac, 0x47, 0xbe, 0x87, 0x19, 0x01, 0xa4,
            0x2a, 0x06, 0x2b, 0xb5, 0x09, 0xbb, 0x90, 0x47, 0x50, 0xae, 0xe5, 0x4a, 0x70, 0x95, 0x28, 0x83,
            0x9f, 0x61, 0xc0, 0xb9, 0xb8, 0x60, 0x79, 0x89, 0x1c, 0x13, 0x92, 0x16, 0xe4, 0x7a, 0x71, 0xb6,
            0x2f, 0xb7, 0x3b, 0xec, 0x72, 0x16, 0x94, 0x58, 0x74, 0x5e, 0x0a, 0xf1, 0xc3, 0x43, 0x21, 0x88,
            0xca, 0x3a, 0x63, 0x51, 0x35, 0xa1, 0x3a, 0x18, 0x95, 0x1a, 0xce, 0xbd, 0x29, 0xe6, 0xac, 0x2d,
            0xae, 0x68, 0xa0, 0x68, 0xfb, 0x2c, 0xc9, 0x72, 0x67, 0x9e, 0x04, 0xe9, 0xe1, 0x2f, 0xbc, 0x84,
            0xe8, 0x26, 0xc9, 0x32, 0xcc, 0xe9, 0xe2, 0x64, 0x0c, 0xce, 0x15, 0x59, 0x0c, 0x1c, 0x62, 0x73,
            0xb0, 0x92, 0x57, 0x08, 0xba, 0x3b, 0x85, 0x20, 0xb0, 0xbc, 0x05, 0x4a, 0x53, 0x5a, 0x99, 0x29,
            0x21, 0x06, 0x4d, 0x24, 0xe8, 0x71, 0x60, 0xda, 0x38, 0x7c, 0x7c, 0x35, 0xb5, 0xdd, 0xbc, 0x92,
            0xbb, 0x81, 0xe4, 0x1f, 0xa8, 0x40, 0x41, 0x05, 0x44, 0x8d, 0x0c, 0x14, 0xde, 0xfc, 0x82, 0x5e,
            0xc6, 0x76, 0x94, 0x25, 0x08, 0x18, 0xbb, 0x65, 0x40, 0x65, 0xf4, 0x29, 0x8d, 0x31, 0x56, 0xd5,
            0x71, 0xb4, 0xd4, 0xf8, 0x09, 0x0c, 0x18, 0xe9, 0xa8, 0x63, 0x06, 0x9b, 0x88, 0x57, 0xfe, 0xab,
            0x81, 0x84, 0xfb, 0x68, 0x7f, 0x63, 0x46, 0x18, 0xc0, 0x35, 0xda, 0xc4, 0x39, 0xdc, 0x1a, 0xeb,
            0x3b, 0x55, 0x98, 0xa0, 0xf0, 0x00, 0x00, 0x00, 0x00, 0x01, 0x06, 0xa7, 0xd5, 0x17, 0x18, 0x7b,
            0xd1, 0x66, 0x35, 0xda, 0xd4, 0x04, 0x55, 0xfd, 0xc2, 0xc0, 0xc1, 0x24, 0xc6, 0x8f, 0x21, 0x56,
            0x75, 0xa5, 0xdb, 0xba, 0xcb, 0x5f, 0x08, 0x00, 0x00, 0x00, 0x0d, 0x18, 0xa2, 0xbb, 0xc6, 0xe7,
            0x47, 0xca, 0x64, 0x57, 0x3b, 0xab, 0xed, 0x8b, 0x15, 0x19, 0x96, 0x41, 0x4c, 0x9e, 0x89, 0xa0,
            0xff, 0x1a, 0x8f, 0x76, 0xe6, 0x8f, 0x5d, 0xf0, 0xc7, 0xf4, 0x06, 0xdd, 0xf6, 0xe1, 0xd7, 0x65,
            0xa1, 0x93, 0xd9, 0xcb, 0xe1, 0x46, 0xce, 0xeb, 0x79, 0xac, 0x1c, 0xb4, 0x85, 0xed, 0x5f, 0x5b,
            0x37, 0x91, 0x3a, 0x8c, 0xf5, 0x85, 0x7e, 0xff, 0x00, 0xa9, 0x06, 0xdd, 0xf6, 0xe1, 0xee, 0x75,
            0x8f, 0xde, 0x18, 0x42, 0x5d, 0xbc, 0xe4, 0x6c, 0xcd, 0xda, 0xb6, 0x1a, 0xfc, 0x4d, 0x83, 0xb9,
            0x0d, 0x27, 0xfe, 0xbd, 0xf9, 0x28, 0xd8, 0xa1, 0x8b, 0xfc, 0x0e, 0x03, 0x68, 0x5f, 0x8e, 0x90,
            0x90, 0x53, 0xe4, 0x58, 0x12, 0x1c, 0x66, 0xf5, 0xa7, 0x6a, 0xed, 0xc7, 0x70, 0x6a, 0xa1, 0x1c,
            0x82, 0xf8, 0xaa, 0x95, 0x2a, 0x8f, 0x2b, 0x78, 0x79, 0xa9, 0xa0, 0xb8, 0x11, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x50, 0xdc, 0x08, 0x00, 0x00, 0x00, 0x00, 0x04, 0x29, 0x44, 0xac, 0x00, 0x23, 0x07,
            0x28, 0x00, 0x34, 0x04, 0x0a, 0x00, 0x1e, 0x03, 0x0c, 0x00, 0x34, 0x26, 0x1e, 0x01, 0x24, 0x29,
            0x29, 0x32, 0x35, 0x29, 0x1f, 0x00, 0x17, 0x1b, 0x01, 0x0f, 0x0c, 0x0b, 0x1c, 0x17, 0x14, 0x1f,
            0x2a, 0x1a, 0x2e, 0x01, 0x2f, 0x28, 0x2e, 0x19, 0x06, 0x0d, 0x01, 0x17, 0x05, 0x2a, 0x31, 0x32,
            0x27, 0x0a, 0x10, 0x04, 0x21, 0x36, 0x34, 0x12, 0x15, 0x03, 0x2b, 0x02, 0x16, 0x08, 0x13, 0x30,
            0x18, 0x01, 0x25, 0x1f, 0x31, 0x14, 0x05, 0x11, 0x0e, 0x09, 0x22, 0x20, 0x07, 0x2c, 0xf8, 0xc6,
            0x9e, 0x91, 0xe1, 0x75, 0x87, 0xc8, 0x07, 0x00, 0x00, 0x00, 0x25, 0x1d, 0x07, 0x3e, 0xca, 0x26,
            0xc0, 0x54, 0x64, 0x68, 0xed, 0x62, 0xb8, 0xea, 0xef, 0x47, 0x8a, 0xe3, 0x9c, 0xd2, 0x2e, 0x03,
            0x96, 0x35, 0x52, 0x49, 0xbf, 0x77, 0xd1, 0x65, 0x79, 0xe8, 0xd5, 0xf6, 0xc1, 0x5a, 0x81, 0xdb,
            0x07, 0x91, 0xa2, 0xfa, 0xb5, 0x83, 0x6b, 0xc2, 0x97, 0x11, 0x73, 0xee, 0x54, 0x73, 0x9b, 0x15,
            0x09, 0x84, 0x50, 0xcb, 0x2b, 0x8a, 0x31, 0xec, 0x91, 0x58, 0x02, 0x7d, 0x87, 0xc5, 0x1c, 0x00,
            0x02, 0x56, 0xe3, 0x9a, 0x00, 0x00, 0x00, 0x32, 0x23, 0x1e, 0x66, 0x8d, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x31, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x06, 0xb8,
            0xd0, 0x05, 0x01, 0x00, 0x00, 0x00, 0x00, 0x06, 0x19, 0x6e, 0x6a, 0xb3, 0x3d, 0x00, 0x00, 0x00,
            0x00, 0x03, 0x00, 0x1f, 0x02, 0x00, 0x00, 0x00, 0x08, 0x13, 0x04, 0xc3, 0x6a, 0xcf, 0xbc, 0x00,
            0x00, 0x00, 0x00, 0x01, 0x52, 0xbf, 0x75, 0x9a, 0xb4, 0x0c, 0x00, 0x00, 0x00, 0x00, 0x23, 0x66,
            0x9a, 0x30, 0x51, 0x00, 0x00, 0x00, 0xee, 0x02, 0x00, 0x00, 0x00, 0x33, 0x1d, 0x2a, 0x34, 0x26,
            0x1e, 0x54, 0xa4, 0x58, 0xc4, 0xeb, 0x67, 0x0e, 0xc8, 0x79, 0xc7, 0xba, 0x2d, 0xe7, 0x9a, 0xec,
            0xc8, 0x60, 0x4b, 0xeb, 0x7b, 0x94, 0x20, 0xbd, 0x3a, 0x74, 0x37, 0xd0, 0x53, 0x90, 0xde, 0xd1,
            0x89, 0x75, 0x51, 0x89, 0x89, 0x5b, 0x0f, 0x6c, 0x35, 0x17, 0x2a, 0x1d, 0x01, 0x0c, 0x6c, 0x3c,
            0xb1, 0x00, 0x00, 0x00, 0x00, 0x00, 0x06, 0x00, 0x00, 0x2d, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xce, 0x3b, 0x47, 0x51, 0x6e, 0xe7, 0x2c, 0xa0, 0x9d, 0x2f,
            0x54, 0x39, 0x2d, 0x0b, 0xe0, 0x69, 0x92, 0x4a, 0x77, 0x41, 0x6d, 0x1c, 0xa0, 0x6b, 0x1c, 0x3e,
            0xe5, 0xeb, 0x0d, 0x48, 0x3e, 0x7b, 0x92, 0x8f, 0xda, 0x74, 0x7f, 0xff, 0xbf, 0x78, 0x28, 0x1d,
            0x73, 0xa1, 0x14, 0x9c, 0xcc, 0xc3, 0xb2, 0x03, 0x01, 0x60, 0xcf, 0xe5, 0x7c, 0x6e, 0x51, 0x32,
            0x0d, 0xbb, 0xde, 0xc0, 0xfd, 0x07, 0x43, 0x23, 0x83, 0xf3, 0xf4, 0x17, 0x57, 0x52, 0xa5, 0xbd,
            0xd0, 0x08, 0x1b, 0x0a, 0x2a, 0x27, 0x19, 0xd2, 0x35, 0x54, 0x04, 0x94, 0x40, 0x40, 0x13, 0xc0,
            0x7d, 0x55, 0x7d, 0x6e, 0x1f, 0xa4, 0xea, 0xf4, 0x3f, 0x1b, 0xaf, 0x73, 0x95, 0x68, 0x35, 0xc0,
            0xd9, 0xc1, 0x7c, 0xd4, 0xbf, 0xf9, 0x3d, 0xf7, 0xd9, 0xd4, 0x6d, 0x2a, 0x94, 0xbb, 0x51, 0x6d,
            0x6a, 0x0f, 0xe2, 0xab, 0xf1, 0x0c,
        ];
        const CASE6_RAW: &[u8] = &[
            0x02, 0xce, 0x46, 0x7d, 0xf0, 0xa2, 0x8c, 0xee, 0x39, 0xe6, 0x60, 0x59, 0x4f, 0x06, 0x76, 0x0c,
            0xf8, 0xa4, 0x3b, 0x04, 0x5e, 0x73, 0xe6, 0xce, 0x10, 0x1f, 0xfe, 0xbc, 0xe9, 0xc5, 0x82, 0x07,
            0x7a, 0x1f, 0x06, 0xad, 0xba, 0xf3, 0x34, 0x48, 0xae, 0x52, 0xfb, 0xfa, 0x11, 0xbb, 0x72, 0xb5,
            0xe7, 0x7e, 0xfc, 0x25, 0xc5, 0xf8, 0x9e, 0x3c, 0x97, 0x7f, 0xfc, 0x19, 0x1b, 0x90, 0x20, 0x02,
            0x03, 0x0e, 0x91, 0xac, 0x07, 0x3e, 0x98, 0x87, 0x18, 0x60, 0x02, 0xf7, 0xf9, 0xf5, 0x19, 0x85,
            0x28, 0xf0, 0x34, 0x8a, 0x38, 0x13, 0xbc, 0xb0, 0x29, 0xee, 0x78, 0x94, 0xac, 0x9d, 0xfc, 0x18,
            0xbc, 0x5e, 0xb3, 0x2d, 0x42, 0x39, 0x16, 0x7a, 0xf4, 0x82, 0x63, 0xde, 0x85, 0xbc, 0x02, 0xe2,
            0x19, 0xfe, 0x65, 0x21, 0x0b, 0x6c, 0x10, 0xa2, 0xfd, 0x7c, 0xe3, 0x45, 0x5d, 0x2f, 0x35, 0xe9,
            0x03, 0x80, 0x02, 0x00, 0x04, 0x0b, 0x9e, 0x6b, 0xce, 0x79, 0x00, 0xe4, 0x27, 0x5e, 0xb5, 0xb1,
            0xa4, 0x97, 0x95, 0xdc, 0x18, 0x7a, 0x36, 0xc9, 0x12, 0x57, 0x04, 0xf3, 0x35, 0x92, 0x53, 0x08,
            0x30, 0x3c, 0x69, 0x46, 0x5e, 0x11, 0x7e, 0x17, 0x4c, 0x67, 0xb3, 0x4c, 0xe3, 0x15, 0xeb, 0xf0,
            0xb5, 0x4b, 0xfa, 0x9f, 0xe5, 0x34, 0xca, 0x42, 0x08, 0x54, 0x36, 0x2e, 0x5b, 0x05, 0xb1, 0x25,
            0x01, 0x77, 0xdd, 0x17, 0xdc, 0x07, 0x12, 0x76, 0x10, 0x88, 0xe1, 0xf9, 0x73, 0xba, 0xea, 0x2d,
            0xa5, 0x2d, 0x3d, 0xb9, 0xfc, 0xd2, 0xa1, 0xb7, 0xa1, 0x63, 0x05, 0x41, 0xe8, 0x66, 0x7b, 0x23,
            0x4b, 0x65, 0xec, 0xe3, 0x4d, 0x09, 0x30, 0x1a, 0x4e, 0x87, 0xdf, 0x79, 0x6d, 0x11, 0xef, 0x1c,
            0x45, 0x8c, 0x9c, 0xb7, 0x03, 0x3c, 0xed, 0x2b, 0xb6, 0x94, 0x1c, 0xab, 0xa0, 0xfc, 0x90, 0x5a,
            0xc0, 0x0b, 0x8c, 0x80, 0x8d, 0x28, 0x51, 0xb9, 0x7e, 0xe5, 0x00, 0x56, 0xbb, 0x1c, 0x3c, 0xb7,
            0x9f, 0x6d, 0xf7, 0x86, 0x59, 0xf5, 0x35, 0x06, 0x59, 0xfb, 0xc4, 0x2c, 0x51, 0xdc, 0x7e, 0x85,
            0xb0, 0x97, 0x0f, 0xf8, 0x23, 0x43, 0x7d, 0x4b, 0x35, 0x39, 0xf1, 0x16, 0xa5, 0x6c, 0xee, 0xd5,
            0xe5, 0x52, 0x5c, 0x16, 0x47, 0xab, 0xeb, 0xe8, 0x91, 0xa3, 0xdc, 0xfe, 0xac, 0x30, 0xd8, 0x77,
            0x99, 0x34, 0xc0, 0xed, 0x99, 0x42, 0xf0, 0xb8, 0x30, 0x16, 0x16, 0x97, 0xd3, 0x59, 0xb6, 0x98,
            0x72, 0x2a, 0xb3, 0x21, 0xfc, 0x7e, 0x07, 0xa1, 0xc3, 0xf7, 0xe7, 0x4b, 0x1c, 0xc6, 0xe7, 0xe5,
            0x2b, 0x65, 0x3d, 0x08, 0xcb, 0x3e, 0x03, 0x06, 0x46, 0x6f, 0xe5, 0x21, 0x17, 0x32, 0xff, 0xec,
            0xad, 0xba, 0x72, 0xc3, 0x9b, 0xe7, 0xbc, 0x8c, 0xe5, 0xbb, 0xc5, 0xf7, 0x12, 0x6b, 0x2c, 0x43,
            0x9b, 0x3a, 0x40, 0x00, 0x00, 0x00, 0x04, 0x79, 0xd5, 0x5b, 0xf2, 0x31, 0xc0, 0x6e, 0xee, 0x74,
            0xc5, 0x6e, 0xce, 0x68, 0x15, 0x07, 0xfd, 0xb1, 0xb2, 0xde, 0xa3, 0xf4, 0x8e, 0x51, 0x02, 0xb1,
            0xcd, 0xa2, 0x56, 0xbc, 0x13, 0x8f, 0x06, 0xdd, 0xf6, 0xe1, 0xd7, 0x65, 0xa1, 0x93, 0xd9, 0xcb,
            0xe1, 0x46, 0xce, 0xeb, 0x79, 0xac, 0x1c, 0xb4, 0x85, 0xed, 0x5f, 0x5b, 0x37, 0x91, 0x3a, 0x8c,
            0xf5, 0x85, 0x7e, 0xff, 0x00, 0xa9, 0x8c, 0x97, 0x25, 0x8f, 0x4e, 0x24, 0x89, 0xf1, 0xbb, 0x3d,
            0x10, 0x29, 0x14, 0x8e, 0x0d, 0x83, 0x0b, 0x5a, 0x13, 0x99, 0xda, 0xff, 0x10, 0x84, 0x04, 0x8e,
            0x7b, 0xd8, 0xdb, 0xe9, 0xf8, 0x59, 0x9c, 0x57, 0xc5, 0x32, 0xfa, 0xf2, 0xce, 0x87, 0x5b, 0x75,
            0x8f, 0x02, 0xaa, 0xe2, 0xd5, 0x2f, 0x37, 0xbc, 0x4e, 0xb4, 0xf3, 0x5a, 0xe8, 0xc0, 0x1d, 0x90,
            0xdb, 0x47, 0x2e, 0x10, 0x4f, 0x87, 0x06, 0x0a, 0x07, 0x00, 0x06, 0x01, 0x25, 0x26, 0x09, 0x27,
            0x01, 0x01, 0x09, 0x04, 0x16, 0x25, 0x06, 0x00, 0x0a, 0x0c, 0x2d, 0x44, 0x86, 0x23, 0x00, 0x00,
            0x00, 0x00, 0x06, 0x07, 0x00, 0x05, 0x02, 0x67, 0x31, 0x03, 0x00, 0x0a, 0x06, 0x00, 0x04, 0x01,
            0x17, 0x26, 0x09, 0x01, 0x01, 0x08, 0x3c, 0x01, 0x06, 0x05, 0x25, 0x23, 0x09, 0x19, 0x08, 0x28,
            0x08, 0x24, 0x01, 0x12, 0x02, 0x25, 0x20, 0x14, 0x13, 0x06, 0x02, 0x09, 0x09, 0x15, 0x08, 0x1f,
            0x01, 0x0c, 0x0d, 0x0b, 0x04, 0x02, 0x09, 0x09, 0x17, 0x20, 0x18, 0x22, 0x08, 0x1b, 0x1d, 0x1a,
            0x11, 0x01, 0x1e, 0x23, 0x17, 0x05, 0x04, 0x0f, 0x0e, 0x19, 0x09, 0x26, 0x03, 0x1c, 0x10, 0x21,
            0x1a, 0x00, 0x08, 0x34, 0xbb, 0x64, 0xfa, 0xcc, 0x31, 0xc4, 0xaf, 0x14, 0x2d, 0x44, 0x86, 0x23,
            0x00, 0x00, 0x00, 0x00, 0xb1, 0xe6, 0x8b, 0x6a, 0x0b, 0x00, 0x00, 0x00, 0x2c, 0x01, 0x00, 0x00,
            0x00, 0x00, 0x03, 0x00, 0x00, 0x00, 0xae, 0x01, 0x10, 0x27, 0x00, 0x01, 0xcd, 0x00, 0x10, 0x27,
            0x01, 0x02, 0xc1, 0x00, 0x10, 0x27, 0x02, 0x03, 0x09, 0x03, 0x04, 0x00, 0x01, 0x01, 0x09, 0x04,
            0x6f, 0x3d, 0x4e, 0x57, 0x14, 0x84, 0xe6, 0x98, 0x01, 0x9b, 0xa1, 0xa8, 0xd7, 0x98, 0x77, 0xc4,
            0xc4, 0x4b, 0xdc, 0x42, 0x93, 0x46, 0x1e, 0xb2, 0xe0, 0x56, 0x8c, 0x6f, 0xa7, 0x58, 0x3e, 0x29,
            0x03, 0x36, 0x37, 0x31, 0x0c, 0xeb, 0x32, 0xb4, 0xe6, 0x30, 0xe3, 0x3b, 0xc1, 0x34, 0xf5, 0xe8,
            0x39, 0x78, 0x4d, 0xd3, 0x8b, 0x56, 0x6f, 0xb5, 0x63, 0x45, 0x0f, 0x24, 0xa3, 0xd5, 0xc2, 0xde,
            0x33, 0x23, 0x53, 0x07, 0x0b, 0x01, 0xfe, 0x6b, 0x6d, 0x0d, 0x94, 0x95, 0xc8, 0xc6, 0x37, 0x3c,
            0xb2, 0x04, 0x86, 0x85, 0xaf, 0xac, 0x01, 0x84, 0x8d, 0xa6, 0x39, 0xbd, 0xf1, 0x05, 0x6a, 0x3c,
            0xc7, 0x1b, 0x6a, 0xbd, 0xb8, 0xa2, 0xd3, 0xbf, 0x0c, 0xf6, 0x7b, 0xf9, 0x34, 0xb9, 0x7f, 0x11,
            0xda, 0xb0, 0x36, 0xc2, 0x76, 0xf9, 0x0e, 0x38, 0x04, 0x72, 0x73, 0x78, 0x74, 0x02, 0x75, 0x76,
            0x5e, 0xf3, 0x69, 0xfb, 0xf0, 0xe0, 0x88, 0x7d, 0xb5, 0x5b, 0x5a, 0x50, 0xf5, 0x7a, 0xdc, 0xb0,
            0x08, 0x00, 0xea, 0x1e, 0x9b, 0x2e, 0x4f, 0x5e, 0x3d, 0x03, 0xb5, 0x6f, 0x56, 0x20, 0x7b, 0xc0,
            0x01, 0x12, 0x03, 0x00, 0x0d, 0x0b,
        ];
        let case6_alts: Vec<(&str, &[&str])> = vec![
            ("8VEUUsfEjx8NfmzBPxjeaP2r62rxbTNnWNYxvV95vweg", &[
                "BQLrwtDgXez48Bv9MZU5sEWYbrheQYASkx7JBdEEiubB",
                "8sGHABtcfeCxXuVTobFcAnjiDmYJH6a1NEvsSQqoBy5H",
                "Bs7dRZRfXm7QQ4piBoV6AS9Q1dpDUWpnuDpStV4GwkYF",
                "2zCo6bUowJMvr89ajxuWsPadAqJ2F9akCkxumNsSdgsL",
                "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb",
                "MemoSq4gqABAXKb96qnH8TysNcWxMyWCqXgDLGmfcHr",
                "A1BBtTYJd4i3xU8D6Tc2FzU6ZN4oXZWXKZnCxwbHXr8x",
                "DpzixSzDEqJ647E3RNP9c2By8XD9xRfyBg39mfXX8N7x",
                "4Xn4igWjZHriEFZw7j85aV5vMcGz3MMzQ5BirXWVq39V",
                "CAMMCzo5YL8w4VFF8KVHrK22GGUsp5VTaW7grrKgrWqK",
                "Bq18tUC72BScoJzUvNccXh9jDhW2iwaKx3kNLzYisraR",
                "6ZXPQuLiBgRHbd4gPNiq9LJHvkLmvoDGqjYqA1qSdvg",
                "GfwnSMbtDzHGYhiuiV73kP1ALEYYoquQdHW3tHaSmxfM",
                "ADyA8hdefvWN2dbGGWFotbzWxrAvLW83WG6QCVXvJKqw",
                "pAMMBay6oceH9fJKBRHGP5D4bD4sWpmSwMn52FMfXEA",
                "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb",
                "BqaZiuYoDGSQKMVbn6ALSQzuNNNChKEeUR7HDpwqQNvu",
                "86T4G3zJaBxQAuWAbfXggE5d5XEt4bns3Y41jgVLpump",
                "5PHirr8joyTMp9JMm6nW7hNDVyEYdkzDqazxPD7RaTjx",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                "HjQjngTDqoHE6aaGhUqfz9aQ7WZcBRjy5xB8PScLSr8i",
                "AGGiBzCsR4TqdbPvvTsSaBUjAnKovWhbZiCyBVdfgS4p",
                "So11111111111111111111111111111111111111112",
                "BWNNnhN6id5j71h5wfkzmXjnV2fgF9zA61FqGJJjnakw",
                "7goPydy3dCEVWa5FWr97QYBQXHufxRgsYxTqEt6kHs4u",
                "ADyA8hdefvWN2dbGGWFotbzWxrAvLW83WG6QCVXvJKqw",
                "E5rVQvJaBb6gG6mKjxfwUJE1xPjevN7J8a1MstPGvSmK",
                "C7arDuRGZ3zdoEebnnaoxFwW7fANjYVwbGYaqyXxYvia",
                "E7ijKbThi9xf8JwveQsozQSGfFtjj4acZ387Q7zUqjHR",
                "C2aFPdENg4A2HQsmrd5rTw5TaYBX5Ku887cWjbFKtZpw",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb",
                "5PHirr8joyTMp9JMm6nW7hNDVyEYdkzDqazxPD7RaTjx",
                "pfeeUxB6jkeY1Hxd7CsFCAjcbHA9rWtchMGdZ6VojVZ",
                "8UGh2kSqCbbtSvc2GAskJHHgctM5jupyrVCNyigJRLjf",
                "GXPFM2caqTtQYC2cJ5yJRi9VDkpsYZXzYdwYpGnLmtDL",
                "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL",
                "GVdPtvEu9CMCuTv9JpBQ4uTTAbGB2FzXdSrtXKZ8P71B",
                "GS4CU59F31iL7aR2Q8zVS8DRrcRnXX1yjQ66TqNVQnaR",
                "sFaFCxQG1aVYb8RvBTPViqWF7qAUTXYxRcoEU3nDug4",
                "pAMMBay6oceH9fJKBRHGP5D4bD4sWpmSwMn52FMfXEA",
                "8N3GDaZ2iwN65oxVatKTLPNooAVUJTbfiVJ1ahyqwjSk",
                "BqaZiuYoDGSQKMVbn6ALSQzuNNNChKEeUR7HDpwqQNvu",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                "GS4CU59F31iL7aR2Q8zVS8DRrcRnXX1yjQ66TqNVQnaR",
                "8QEMUXPobeEXYTqwL1PFDoadAkyHHSJoQHEPoZAhSq9u",
                "BY2FcuNS53NDUZCxCAHffXQPF9t1cv2MJaczQY6yMCaY",
                "So11111111111111111111111111111111111111112",
                "4cG31VNF9TzFinNc7BmnjhFvGjxkY3sCETVMtMgbrhPs",
                "ATRsNGv2nDw7hSMfkUTBoVUDsFDwN7po7KbecyiGWNB4",
                "Sysvar1nstructions1111111111111111111111111",
                "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v",
                "BiSoNHVpsVZW2F7rx2eQ59yQwKxzU5NvBcmKshCSUypi",
                "So11111111111111111111111111111111111111112",
                "2Y7HATmn9aJBcxCskE5V2U2epmjvkZmB51zTJBbhj4cU",
                "8FnX3xo2yYw3EUE6w3nQA4GfXGS9wpK6oj3veJpbFzLo",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                "J1to1yufRnoWn81KYg1XkTWzmKjnYSnmE2VY8DGUJ9Qv",
                "JUP6LkbZbjS1jKKwapdHNy74zcZ3tLUZoi5QNyVTaV4",
                "9mYEd71VzXZoa8a3B3Zw5TG6C3N7qLRGnw2JdtocsrrS",
                "9uJeRKizxF4XCBxCqLxEt3bWvMhcJx9tzJy7cAEHA16F",
                "DTNsRz2biRn5sRi6b1n1wHFohdWfE8aMvmQ7CxPXqxt8",
                "675kPX9MHTjS2zt1qfr1NYHuzeLXfQM9H24wFSUt1Mp8",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                "36h9MoDHE7PQZLerLRux7nbsXoHt1YqW1PZpFQWnarLu",
                "So11111111111111111111111111111111111111112",
                "5Q544fKrFoe6tsEbD7S8EmxGTJYAKtTVhAW5Q5pge4j1",
                "CWEmE1zzkeckNqFNRRKhgSRy8Y7umaz2222iApVypump",
                "FB7RxPn1eSmD739BtJquNwUDQp61hRxh6raeDj1ynerq",
                "BqVaGzaDvWdwWByUaeqQEDr4AWSwdBPcwFsxUAsmAwYd",
                "C1bGfsqQM2US2Xx8dQf1mcPbYt3t9uFZGjsujMuh7ezt",
                "675kPX9MHTjS2zt1qfr1NYHuzeLXfQM9H24wFSUt1Mp8",
                "5Q544fKrFoe6tsEbD7S8EmxGTJYAKtTVhAW5Q5pge4j1",
                "So11111111111111111111111111111111111111112",
                "CFsDyZ2JVnxmrNCc1cTnnxhBGnEDTxtYK8q97qtKeyuP",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                "HrgD1cEAi1sNrnCFVBEJXsLLvfVpNngmXLYUwG7fVqb5",
                "FfJhb16nza3PueVZGEUFPrgUf6YQYBeM1XwaBuzXcLYd",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                "BiAQPAoJnPKUskAmTrQwCXUER3r4rZwzmMZMPAr3MwxU",
                "Aab8R1VGdr3csnRdxH5DML4jHtpW8o9yE5sRYQoZ815n",
                "H5zhyinHqif8sL6fkSKyYei1Qjuw2kcK9tN4EtxrcvfN",
                "Cg3bYvYZm1HbY6nMbCWAbpk7kFw2DtLFQPVrGpS2aH4S",
                "FinGexwdmZHwD62Ya8uRBfRg38Cr3NUvd6QBkPBigUmW",
                "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb",
                "8aXoDMh3Tpob7Ba2DHGM1ZjFk89ZbxHTwyL6Q9q9rkxy",
                "MemoSq4gqABAXKb96qnH8TysNcWxMyWCqXgDLGmfcHr",
                "REALQqNEomY6cQGZJUGwywTBD2UmDT32rZcNnfxQ5N2",
                "SKRbvo6Gf7GondiT3BbTfuRDPqLWei4j2Qy2NPGZhW3",
                "EhXBNA4kqMEcR8zSrusV5Mc8Q16nVUgaw2oXJbYJvwSn",
                "GimZSo8wYpv7K3HBtS52LHyW8ihzwZLWgjyRiY4dHtMC",
                "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v",
                "Cgc2VcAefVLKgfueBUAKYNgyiYs4YCHQMeTLJ4DccrTt",
                "So11111111111111111111111111111111111111112",
                "2FgT8tbzYNbanXWA8t8rndGVMEhW6kCnKsST2A7uNEGo",
                "GFqffVbhKEbcqbyvJeeE7WuUiUt8sNe81PLQyzGZomqS",
                "5Q544fKrFoe6tsEbD7S8EmxGTJYAKtTVhAW5Q5pge4j1",
                "BqhNdGtS1Nqtzi2MvZ7G8NN1vRuHZ12UpHGJKe71e1JT",
                "3hvSm1Zg3KjNo8j8dDWDKnibP8qkgfgAS5Mnqo6phpP5",
                "675kPX9MHTjS2zt1qfr1NYHuzeLXfQM9H24wFSUt1Mp8",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                "2XSt5e8hSGtezUCY3XfTjmUhuQsNAZMYA2YPjZXkrP5T",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                "So11111111111111111111111111111111111111112",
                "675kPX9MHTjS2zt1qfr1NYHuzeLXfQM9H24wFSUt1Mp8",
                "9uJMc6ohYjw7qEKqEhnxsNFqJZeYANyBu7YJRCfKMgiV",
                "5Q544fKrFoe6tsEbD7S8EmxGTJYAKtTVhAW5Q5pge4j1",
                "3JtfvzFVzkPh1we7DPDGW5xPsrPB5nX5dbAVgTeVpump",
                "2xbNxATu6S72ced6uAzmq8CCNoVsv1H5yLCA7Ny8xwMN",
                "So11111111111111111111111111111111111111112",
                "76gDMbyohg6yHy6XJ2Rn9kxC22Q6v6uYpPXxkiwR5ota",
                "G6R3dUQWtsq9eA6G6shpYnttmk5DnNpkVhLfSnGd1n2C",
                "VovaAAG7fwJ9fYcjR7ca6VcDrLXVQvSk3y2tSMmdu2i",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                "aFeoYdDF1o4HB5WnqtMg2Cjqe6GpokqZ7sYAgcyTx3U",
                "58K7fEragLVVUbtoLDXb1YW1mZp1stibEmteVigNKAYo",
                "FLUXubRmkEi2q6K3Y9kBPg9248ggaZVsoSFhtJHSrm1X",
                "2RfY9bwhVAWde1QgBWa1grJhJZ6CfFDbZxAfReDcTE17",
                "J3sDsXS6VbWS2oNkXNVtD6FWASgtAJCWkCLaR4UnRtVh",
                "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb",
                "cpamdpZCGKUy5JxQXB4dcpGPiikHawvSWAd6mEn1sGG",
                "HLnpSz9h2S4hiLQ43rnSD9XkcUThA7B8hQMKmDaiTLcC",
                "4JJ9KkiuggXxCLjRomz4FM9jLDhvpjAkk2MN1Yfeyu3J",
                "CsGwfVi3iPVi7sxp33LmRSHoFiEQBMQSQXaq4DjqpBLV",
                "3rmHSu74h1ZcmAisVcWerTCiRDQbUrBKmcwptYGjHfet",
                "FkkHcop9q3D2He6D5DvxPRQsTC4CMRMDb8ZvUC2kgKXr",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                "C9Xb3HY5LAyww3QBzzY1ehfVrcaqN48WwcHdTcmu6Y1W",
                "So11111111111111111111111111111111111111112",
                "9mkDF8T8ZRQtEv5GkS5KgifwJ9rZVqgV29Bx3Mndmwfj",
                "675kPX9MHTjS2zt1qfr1NYHuzeLXfQM9H24wFSUt1Mp8",
                "So11111111111111111111111111111111111111112",
                "5zGp3JSRVz9ZT1nAWTcPC7CyqBasxJKjcKKz5HBh9ciX",
                "73UdJevxaNKXARgkvPHQGKuv8HCZARszuKW2LTL3pump",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                "5Q544fKrFoe6tsEbD7S8EmxGTJYAKtTVhAW5Q5pge4j1",
                "3Q5bDy8GdKQwGPMNjtDBKiLbMXCj1BMv9nj3kMnaSEMX",
                "675kPX9MHTjS2zt1qfr1NYHuzeLXfQM9H24wFSUt1Mp8",
                "DAC9YtbJHjgDTDZZaTTfB5fzQXdXv2ZusKoBQGXMuCq2",
                "3S9rXptjjBg634Ao5TFuQTJRCP2QkKaFyjfQgRYWGdWj",
                "So11111111111111111111111111111111111111112",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                "FUK4eTEZddCPfFtFsHp1KMzv8VVtCiAKW4ih6sEitDkP",
                "5swbWqMc1HKhRia7VbCFLeGyJeoy3qaQPzKDSH9hxJ33",
                "5Q544fKrFoe6tsEbD7S8EmxGTJYAKtTVhAW5Q5pge4j1",
                "EkDsNLLX2sGM6gkTXETMVxPK9gyvMknBf4rc6qMFRUWj",
                "So11111111111111111111111111111111111111112",
                "4ZvHvPv7eYbA9YBFidCdV3zADCHpdkWXSnQnN7Aeb9wy",
                "E976V6rfjHktn3mfXvyU67r8NKd9PrexyL5s5o8cFcnF",
                "675kPX9MHTjS2zt1qfr1NYHuzeLXfQM9H24wFSUt1Mp8",
                "5y64uzYZiPBASMq1vtsyzDFF7Y4gxfdguaMpwvLgdJsi",
                "5Q544fKrFoe6tsEbD7S8EmxGTJYAKtTVhAW5Q5pge4j1",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                "5Q544fKrFoe6tsEbD7S8EmxGTJYAKtTVhAW5Q5pge4j1",
                "6GN6QMcKRaqFyvuJ6YGUGp7hDikPabaXVqNREEP1zn7Y",
                "Fso3Ggq2Um1pQT6Uzq8wDicgRh62vANYZUT8uqJd2fXh",
                "So11111111111111111111111111111111111111112",
                "A76RhnSDrqkpoYDCinCkm3Sf3qy9j5ismnAH7W6v8Hqm",
                "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb",
                "pfeeUxB6jkeY1Hxd7CsFCAjcbHA9rWtchMGdZ6VojVZ",
                "ADyA8hdefvWN2dbGGWFotbzWxrAvLW83WG6QCVXvJKqw",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                "8N3GDaZ2iwN65oxVatKTLPNooAVUJTbfiVJ1ahyqwjSk",
                "C2aFPdENg4A2HQsmrd5rTw5TaYBX5Ku887cWjbFKtZpw",
                "C4t73Had7g2u3kLm8ftPEkrtLugPhdLqyC8K8wApCLbx",
                "pAMMBay6oceH9fJKBRHGP5D4bD4sWpmSwMn52FMfXEA",
                "9M4giFFMxmFGXtc3feFzRai56WbBqehoSeRE5GK7gf7",
                "5k2PMfZgBUKQ2cYTbbPkyaZcyfLZdsfMPYjjMEu4aTJR",
                "Dn6gqg8HbKUoZBkJVQpNRNGTNrsU6fzLFXJxxhMoAiBq",
                "FPywY3qVi5DdJeFx3CWmMTrpvSdw6fBMg1ukZFUmnvYJ",
                "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb",
                "ADyA8hdefvWN2dbGGWFotbzWxrAvLW83WG6QCVXvJKqw",
                "5PHirr8joyTMp9JMm6nW7hNDVyEYdkzDqazxPD7RaTjx",
                "9Hr7N8ra6bzFy2gRxmYQnFAFxfbhpdL7jxgKE7deofTb",
                "pAMMBay6oceH9fJKBRHGP5D4bD4sWpmSwMn52FMfXEA",
                "6rVkF4HSgy1jrnC3HogfRgPHrq4CtLg5f11URpsC4i9D",
                "GS4CU59F31iL7aR2Q8zVS8DRrcRnXX1yjQ66TqNVQnaR",
                "So11111111111111111111111111111111111111112",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                "Dz6tCNfaykGCJrpnDUj2CbUeY78266HDfLox9FR2P3Zb",
                "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb",
                "CMSgLxMAtGnmZBthMp6kqqjL8QceAaRkFCdxP8Xnpump",
                "BqaZiuYoDGSQKMVbn6ALSQzuNNNChKEeUR7HDpwqQNvu",
                "6eXGGmBdgS2n15WVFmDMX8kvSCHi1i54FF7eSF1KRrLD",
                "ADyA8hdefvWN2dbGGWFotbzWxrAvLW83WG6QCVXvJKqw",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                "HS9LnooimGYWAvmNTjH2F4q7b1o2kuE2SBQg6FSm9VEM",
                "675kPX9MHTjS2zt1qfr1NYHuzeLXfQM9H24wFSUt1Mp8",
                "So11111111111111111111111111111111111111112",
                "5Q544fKrFoe6tsEbD7S8EmxGTJYAKtTVhAW5Q5pge4j1",
                "WTjW42N5wHeWVTFdhmgwfEGJHvQfg458gooLavmgDz1",
                "AaWd9LZnjLgUs1iboEx2cgYA9baUrQT8o8sYcW4Apump",
                "8Yqpt2bCFc8UFMBoMhC9tFBj5iqP4fTT3YxDSAihUVsS",
                "ADyA8hdefvWN2dbGGWFotbzWxrAvLW83WG6QCVXvJKqw",
                "2XYgocKz9MvkNVVyj85kdM2VxsUwrJeQUZVD4qmD4dYT",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                "5PHirr8joyTMp9JMm6nW7hNDVyEYdkzDqazxPD7RaTjx",
                "EynXrupWn5cAfWbkQVt2dhABRYhXJEZMaWdmhJA8NoES",
                "CA7v8gHfbquYXyDnDx6QxWW8hmL1H7X6Y2RYDrGLnuck",
                "8L55SbQqQiUhyXPDNJLEiPKuZ4gV33HRJMcW1NnoqU1",
                "GS4CU59F31iL7aR2Q8zVS8DRrcRnXX1yjQ66TqNVQnaR",
                "pAMMBay6oceH9fJKBRHGP5D4bD4sWpmSwMn52FMfXEA",
                "BqaZiuYoDGSQKMVbn6ALSQzuNNNChKEeUR7HDpwqQNvu",
                "Gcx4Zn5tZPG139UW9Dqp83dbsZgK6JNzD2Lre9qzYuju",
                "So11111111111111111111111111111111111111112",
                "BqaZiuYoDGSQKMVbn6ALSQzuNNNChKEeUR7HDpwqQNvu",
                "GS4CU59F31iL7aR2Q8zVS8DRrcRnXX1yjQ66TqNVQnaR",
                "HJruebbKuoKespLBYzeShuF5hXRS63dNx7ascBGn3igr",
                "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL",
                "7rw1FGxpM3zkow6mw2jLW6M3Fg7xraA8PX7bfr3nEqHP",
                "5PHirr8joyTMp9JMm6nW7hNDVyEYdkzDqazxPD7RaTjx",
                "3g6JkSfKPMcTJkFyYoqnMx72XfgYZ7ucETkMnSyDtou6",
                "4SnAj5KMmuRUJvHXED8nm3npLDVFxfFxgkRbobBBLzZN",
                "5Q544fKrFoe6tsEbD7S8EmxGTJYAKtTVhAW5Q5pge4j1",
                "9Qi1ov3sELthBVmsmX2o3sYCt4CToW2fnAxMqk7yCC2p",
                "DZBQBMLW7tJ2b2VU2mi4t5391Q6z3G6dFejZzrRBau1K",
                "So11111111111111111111111111111111111111112",
                "9GuodFwbge2u3aNQyNkgp7bzBya3xZ3qe7yuWDBSpump",
                "FPTCKtMboqdhEWYcjVJfccBQhuRWkUn5MoBfi1BkZacB",
                "6rVFRwu5p9FWwswtmmWaXQTtoeWxMkmbrdBkXP4nFavE",
                "FmkD8vrRaxAeXfmG6WtpUjcd3kXYcWLcNWpmjsE7pump",
                "5Q544fKrFoe6tsEbD7S8EmxGTJYAKtTVhAW5Q5pge4j1",
                "DNTTUFvXthCKotJByvrxB8XaniV3Ma39bzGksWUxc6TD",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                "So11111111111111111111111111111111111111112",
                "675kPX9MHTjS2zt1qfr1NYHuzeLXfQM9H24wFSUt1Mp8",
                "BqaZiuYoDGSQKMVbn6ALSQzuNNNChKEeUR7HDpwqQNvu",
                "5PHirr8joyTMp9JMm6nW7hNDVyEYdkzDqazxPD7RaTjx",
                "TTWofwAge91oFhZs7kpQdyrVRkmevgM88xijGvQFbKo",
                "DsVbGED6hzi82ao7uHTHrwZ17Bi1n3frcCJFWLXZaHjp",
                "pAMMBay6oceH9fJKBRHGP5D4bD4sWpmSwMn52FMfXEA",
                "6sjM3WvWjL8Sub87YXzJySz74C5eV9QsNfgHuH6Cws5F",
                "GS4CU59F31iL7aR2Q8zVS8DRrcRnXX1yjQ66TqNVQnaR",
                "9Xhg9eRG92jZGbBZvNdcWyEoyz7kjHtA9BP6BxniUPWL",
                "9vTNEYDzYJWcfcpvN429qDKnWu9RYkLuGfAMi9xskr82",
                "So11111111111111111111111111111111111111112",
                "Bh3awuC48PYtZkxuJEcf76KFkMWQ7nxCNqU1f5Egpump",
                "E24Zm8MWiwHxrxmPv5TJCnLcvJbyVCqqvK13Bj3GRT3K",
                "675kPX9MHTjS2zt1qfr1NYHuzeLXfQM9H24wFSUt1Mp8",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                "9qH332xisfTrrtpXzEMm77SoCwrCfh1iP9bQqKiPZimh",
                "whirLbMiicVdio4qvUfM5KAg6Ct8VwpYzGff3uctyCc",
                "h3AiFJE5WRUhJgL4GwoeJzn6ffvEwRxEGCKJjpjW5XG",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                "3rPWv5uiw9tE5hD8pM7MdTn7h4d41Pmj7dKVaY64JQzY",
                "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v",
                "H7Xoy1HyrUvNQVuiZTXDUALDrt6dX1zFZA4adPffxyBU",
                "7vfCXTUXx5WJV5JADk17DUJ4ksgau7utNKj4b963voxs",
                "AU971DrPyhhrpRnmEBp5pDTWL2ny7nofb5vYBjDJkR2E",
                "38ciCQrZMoTaRq3sXCzsVeEx7J18HvKAxEzV3oskXJZY",
                "4iznQFptuX2A2L5NNinFjSvnXzc2Vhd6b6w8a4nXCpqA",
                "HjUnuog56WKaqmKibovy1dPHMeGMaP92196jDQfX9hzK",
                "GQtsaU1aSrXRovVQfcWb18bLV9LVvqeHR919idRB5dUd",
                "EYk1gzG24RSYMtfrcS4j1VLg4Lu9StefbxP6Nt9uFT5f",
                "675kPX9MHTjS2zt1qfr1NYHuzeLXfQM9H24wFSUt1Mp8",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
            ]),
            ("96ckibkXivtSYZagam3GnNi2cvjxEsvPCAdHhryoHCss", &[
                "D4FPEruKEHrG5TenZ2mpDGEfu1iUvTiqBxvpU8HLBvC2",
                "AEZjoUACNSpmYHHRNbfknjL8oiBDw6GhtrMm7tZgBfca",
                "5drVBCroYGyD2BMfDEW2fdseVZRHQdUQmUAKLapTyvnZ",
                "H1JUsVuCCcTM33N6Zpki4Fi89WpoY6sAJ7DvgM2onRNd",
                "CPMMoo8L3F4NbTegBCKVNunggL7H1ZpdTHKxQB5qKP1C",
                "So11111111111111111111111111111111111111112",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                "BjcRmwm8e25RgjkyaFE56fc7bxRgGPw96JUkXRJFEroT",
                "GpMZbSM2GgvTKHJirzeGfMFoaZ8UR2X7F4v8vHTvxFbL",
                "8sEyfkybWUScHPNzrtvr3G2oA7DnbyHacxdnbfZtNER5",
                "65hzPL3cJBS3TEFm1yJAeqocFAhBBgfKK4npprntrnfx",
                "GYH1Gae1wJytMSvMvw8JVcv7nuAbxi8i9erNVbERnzXd",
                "ADyA8hdefvWN2dbGGWFotbzWxrAvLW83WG6QCVXvJKqw",
                "3ZiXkZrfSqu2T91jNJvyvsFd6vimzXfhYmRKWCc1rABR",
                "GS4CU59F31iL7aR2Q8zVS8DRrcRnXX1yjQ66TqNVQnaR",
                "pAMMBay6oceH9fJKBRHGP5D4bD4sWpmSwMn52FMfXEA",
                "BqaZiuYoDGSQKMVbn6ALSQzuNNNChKEeUR7HDpwqQNvu",
                "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb",
                "CMvziHsCvi2n66hqygYJWhBL5amq59wDKgrMmN9yKCzp",
                "GMuQjK3KLzdyZTn7fLS99vxD8YGfXeHhLzzb7Dcepump",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                "So11111111111111111111111111111111111111112",
                "5PHirr8joyTMp9JMm6nW7hNDVyEYdkzDqazxPD7RaTjx",
                "8Phbxj5a7EAkLp79rtrGANss8srzQg5TV9qS5pNW63Ni",
                "675kPX9MHTjS2zt1qfr1NYHuzeLXfQM9H24wFSUt1Mp8",
                "GcbVoSYr4Tq818byh5fAfwTm3TT8hC7mqoXvv4L7pYDp",
                "CT6Pn6QxDgBrGV3VR6rFgbonUstoMcyq5SSASsfMhq7R",
                "5Q544fKrFoe6tsEbD7S8EmxGTJYAKtTVhAW5Q5pge4j1",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                "7qjYGxGSUj1sVosx2GEvJRf9gLXy6FELn59VRqNk62kL",
                "So11111111111111111111111111111111111111112",
                "Do9gsdKmwBFTjYzWRbWigJjqBvNsmrPYWGJyKVpPZ7QA",
                "5PHirr8joyTMp9JMm6nW7hNDVyEYdkzDqazxPD7RaTjx",
                "BqaZiuYoDGSQKMVbn6ALSQzuNNNChKEeUR7HDpwqQNvu",
                "ADyA8hdefvWN2dbGGWFotbzWxrAvLW83WG6QCVXvJKqw",
                "So11111111111111111111111111111111111111112",
                "CA7v8gHfbquYXyDnDx6QxWW8hmL1H7X6Y2RYDrGLnuck",
                "GFjuyegQpGkuaafWtsVx8PTkud3HRifpw8CaSusmpump",
                "CBB4rxS3GJTFa5ojFEndYKq2cexhuB7r7Abjxm5oDQz3",
                "pAMMBay6oceH9fJKBRHGP5D4bD4sWpmSwMn52FMfXEA",
                "GS4CU59F31iL7aR2Q8zVS8DRrcRnXX1yjQ66TqNVQnaR",
                "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb",
                "6rkBypmdXAXGMPLWBzHbPsjYTzh7eUvXxQETiHwaRMgx",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                "ADyA8hdefvWN2dbGGWFotbzWxrAvLW83WG6QCVXvJKqw",
                "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb",
                "2Wkip2U5x93mjaAvoq8zaedweP73GgRtbaQhNcwXpump",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                "GhJtb2Am3C61jLZGE7Jsmyb63Awc9t2mWvhav5Z7Z6u3",
                "BqaZiuYoDGSQKMVbn6ALSQzuNNNChKEeUR7HDpwqQNvu",
                "CA7v8gHfbquYXyDnDx6QxWW8hmL1H7X6Y2RYDrGLnuck",
                "5PHirr8joyTMp9JMm6nW7hNDVyEYdkzDqazxPD7RaTjx",
                "GS4CU59F31iL7aR2Q8zVS8DRrcRnXX1yjQ66TqNVQnaR",
                "GiV7bAkQ6dipyPd5rFuoQeLLBJCNrRwP57dETVe6ourc",
                "So11111111111111111111111111111111111111112",
                "pAMMBay6oceH9fJKBRHGP5D4bD4sWpmSwMn52FMfXEA",
                "FUAWgrYMBMRMfmehyGkrVPCfJMn1z4x1gLstkvi1K62s",
                "ADyA8hdefvWN2dbGGWFotbzWxrAvLW83WG6QCVXvJKqw",
                "pAMMBay6oceH9fJKBRHGP5D4bD4sWpmSwMn52FMfXEA",
                "BqaZiuYoDGSQKMVbn6ALSQzuNNNChKEeUR7HDpwqQNvu",
                "5PHirr8joyTMp9JMm6nW7hNDVyEYdkzDqazxPD7RaTjx",
                "HoqHZodyXzaQWZt9opq7PYnkpJ5pTJVd9hMf7rPc8EgL",
                "31nQQSUfBJ7cGG7xTBZEiSUQje6QfzebyLcmgN4xpump",
                "DSL9ZKjVQS1uvCRN4Rrxskgoio8DDfcxUBS9piHoLE3V",
                "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb",
                "4fFdqmjvSHSXMgmMpezJReKpoQQCg8uqqZ2piVdkRrdb",
                "URARfsinxCRw4JpvQhuT4CxavdZXZEMjv9ZwWmWpwag",
                "GS4CU59F31iL7aR2Q8zVS8DRrcRnXX1yjQ66TqNVQnaR",
                "5QhKxqyh58FP564XPk1porPCGn9yPEkjFcZG91kyBkVi",
                "BEoAgjh4XvC2SDLS2SW74mocBcJ8J1ryEziaLZvzPQHq",
                "5Q544fKrFoe6tsEbD7S8EmxGTJYAKtTVhAW5Q5pge4j1",
                "675kPX9MHTjS2zt1qfr1NYHuzeLXfQM9H24wFSUt1Mp8",
                "AEX7HaqZUPnTdABpDoNZkGBGYUQ8U2eiqaufCzAaaLvz",
                "So11111111111111111111111111111111111111112",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                "8X7emJy8CV5pK7UjyBKCywdfc4MTKShpUddqrqyepump",
                "EH9qctu53f3gjed3KkWVSJ6J8xkWNMeM8JVuCYAiMwWh",
                "7hmVkPXmVagxoptAEpx4jBzZVHwGLdFj6c1y42qxpump",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb",
                "pAMMBay6oceH9fJKBRHGP5D4bD4sWpmSwMn52FMfXEA",
                "8z52phbctYyW8FsMbbz9KeWY2n1W4ucGJc9vCsjYpK2n",
                "ADyA8hdefvWN2dbGGWFotbzWxrAvLW83WG6QCVXvJKqw",
                "BqaZiuYoDGSQKMVbn6ALSQzuNNNChKEeUR7HDpwqQNvu",
                "5PHirr8joyTMp9JMm6nW7hNDVyEYdkzDqazxPD7RaTjx",
                "qkYdTGRPHbWTWuBMz45bCiU6a23axRqf6sBHm9295WY",
                "GS4CU59F31iL7aR2Q8zVS8DRrcRnXX1yjQ66TqNVQnaR",
                "Btyc3FTkJnbUnQ3D6jAZh8SFH94LrbuU8uwbfryNHj6o",
                "So11111111111111111111111111111111111111112",
                "aiPsDnrg1yfBAVZQmWgqiRi66kaWaiUFPQNfpjwT76U",
                "5FMAoK6eWQrjQqiittwUiHqWu5MjffLgdzHNdzVQKvPw",
                "2FAZCo5tsatgtZ3g81aYmVrVtmqacyx1G6ueL9F3ByoE",
                "So11111111111111111111111111111111111111112",
                "675kPX9MHTjS2zt1qfr1NYHuzeLXfQM9H24wFSUt1Mp8",
                "CoArYKS1quBjUhbEkPuhEqwng4uLsw1V1RByyNqPnaZ",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                "5Q544fKrFoe6tsEbD7S8EmxGTJYAKtTVhAW5Q5pge4j1",
                "4gbmgEa2sZLBmi5sABJa3DKkaWR9bcbFRb8C4WnTfwnP",
                "GAmSPa55eg4y7w38sbwDt4346weqXovVNXkKjR4nc7E2",
                "dngKhBQM3BGvsDHKhrLnjvRKfY5Q7gEnYGToj9Lk8rk",
                "MemoSq4gqABAXKb96qnH8TysNcWxMyWCqXgDLGmfcHr",
                "LBUZKhRxPF3XUpBCjp4YzTKgLccjZhTSDM9YuVaPwxo",
                "EUHR4aLp2a4KtyXTL9JA3FwstJVCwjA7B7EJLPExgscT",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb",
                "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v",
                "36AuGwroNYu6Hf7H9Ji88N6xXgSiKD1JJkjXf6gue9X4",
                "7fxVst4wpRhsXS6nWfUkfqLpw7pzSiTSTbdPmRKfH7n4",
                "D1ZN9Wj1fRSUQfCjhvnu1hqDMT7hzjzBBpi12nVniYD6",
                "nW1Sh9KpKaDnVTrWV1xb3cApJimDbVcHrtGanNPSj6C",
                "SysvarC1ock11111111111111111111111111111111",
                "SP12tWFxD9oJsVWNavTTBZvMbA6gkAmxtVgxdqvyvhY",
                "sctmKt9g4u1aafD6BHxnQZqqVP352DZGBkjxr8Pvexy",
                "Stake11111111111111111111111111111111111111",
                "So11111111111111111111111111111111111111112",
                "75jTZDE78xpBJokeB2BcimRNY5BZ7U45bWhpgUrTzWZC",
                "Gb79ZGP981qTyswJ8py3LQUeGT2tcQeEeNve3bRqAD5r",
                "3htt7dTPYxtjsZ631gtyDdnkN2JdQHcxU6k87csuQ2TV",
                "Xsv9hRk1z5ystj9MhnA7Lq4vjSsLwzL2nxrwmwtD3re",
                "GS4CU59F31iL7aR2Q8zVS8DRrcRnXX1yjQ66TqNVQnaR",
                "GmfEg4pStKjHCzDMTKKPwGpyeqbZkaA9z37CqVXEVdLe",
                "E4WPsDTte1W2eqeVpbhgSWimhAX7qLgT83rDLMV8ey29",
                "pAMMBay6oceH9fJKBRHGP5D4bD4sWpmSwMn52FMfXEA",
                "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb",
                "5PHirr8joyTMp9JMm6nW7hNDVyEYdkzDqazxPD7RaTjx",
                "4zHofAZWJxqB5zrQrPZ8yh4FWxi7TCXQTM9gLv9STUK4",
                "BqaZiuYoDGSQKMVbn6ALSQzuNNNChKEeUR7HDpwqQNvu",
                "ADyA8hdefvWN2dbGGWFotbzWxrAvLW83WG6QCVXvJKqw",
                "ADyA8hdefvWN2dbGGWFotbzWxrAvLW83WG6QCVXvJKqw",
                "pAMMBay6oceH9fJKBRHGP5D4bD4sWpmSwMn52FMfXEA",
                "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb",
                "5PHirr8joyTMp9JMm6nW7hNDVyEYdkzDqazxPD7RaTjx",
                "2j5SaS7xy776qCBpyPQbZjyQSAtKiFgrwjfErthnW2ZM",
                "BrJJqWdyXtHHocPZuVwRdNSwJraNEc3VmGjguTpSGy5A",
                "9z96dHZQS2UYNxfdFTfcgL9C5K33JSPB7F8VYAgqeiTN",
                "ADyA8hdefvWN2dbGGWFotbzWxrAvLW83WG6QCVXvJKqw",
                "3FHHiLysHWUc4rhFy1K9qaEKuoJuAUDLmtYpHHHoXgyF",
                "3gvCfmn3aZqjXP1ssBws31E8KKqHjFU8XpZRPSd1pump",
                "675kPX9MHTjS2zt1qfr1NYHuzeLXfQM9H24wFSUt1Mp8",
                "5Q544fKrFoe6tsEbD7S8EmxGTJYAKtTVhAW5Q5pge4j1",
                "9JEQCq7QDqM7ndpBvgA14dAp8HZD4i6VLFSHtACVAmoU",
                "7xs4pEqjzfBHXj66bwCaaPTnYgJ5oewGQnS3csZyjbdQ",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                "So11111111111111111111111111111111111111112",
                "CWW2XC25NmN4PAE8BRg33nmF4faAjXcB4W7phVaA1GtY",
                "7UWZDKjBT1dTvAzdjoSCYKnML3SPt9tfFkANGarEq5r3",
                "SysvarStakeHistory1111111111111111111111111",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                "stkitrT1Uoy18Dk1fTrgPw8W6MVzoCfYoAFT4MLsmhq",
                "ASLcX5Cf7MPH1KGo9JQNxxBu8Rb4EuPJbKRCbwd7auDN",
                "Hph2YUf2gKx5w4nL5fsoYvSa8qzXbbXtNvVkre27CNbo",
                "25wDe8y5z4zXFmjat364ThoySaFHU2BnDSiAsrGeBvjL",
                "D3DxbHp7YvgdD2iH8GfsGWdFE5gp37aoYjp4jW5jNMjH",
                "DwwFtYoSdVcekhTMEZwMNUMWDJwM4o6Z9HQcPhKKXH7u",
                "2nQTiofycwhVAnTXyp4XQyoLLzhhcAydjiwvCYr5sV7P",
                "B8JLLmomS71gwHe6jHGb4hpifWJbRwAWWn8Canc4gLc6",
                "675kPX9MHTjS2zt1qfr1NYHuzeLXfQM9H24wFSUt1Mp8",
                "HdP5u4vBv1UgxfxoKAUmT7myoeDJwWBHjq2G1nFWV3LZ",
                "CBM9iEKTUF3EsEvNN7LqFomUYseoKtYFvYMYLqxyMuc2",
                "D4FPEruKEHrG5TenZ2mpDGEfu1iUvTiqBxvpU8HLBvC2",
                "So11111111111111111111111111111111111111112",
                "EgYa7j7s8rHnW6aqFW8PTgmnVA4njLFY1KN9W5iqvGC4",
                "GpMZbSM2GgvTKHJirzeGfMFoaZ8UR2X7F4v8vHTvxFbL",
                "Am7e62oocDWDzMt7svK4UQ6WcQ9JL4ZqPmGcTbK8mGi2",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                "2sFGKrqzJdqTYJ8yxdzzuyBSUXJTiL732HPUCACH1UJA",
                "CPMMoo8L3F4NbTegBCKVNunggL7H1ZpdTHKxQB5qKP1C",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb",
                "BqaZiuYoDGSQKMVbn6ALSQzuNNNChKEeUR7HDpwqQNvu",
                "GS4CU59F31iL7aR2Q8zVS8DRrcRnXX1yjQ66TqNVQnaR",
                "pAMMBay6oceH9fJKBRHGP5D4bD4sWpmSwMn52FMfXEA",
                "Fe7bpDYCs74GqiCUF14HwgUMToPKV1d9mDYVX5BTohFr",
                "5PHirr8joyTMp9JMm6nW7hNDVyEYdkzDqazxPD7RaTjx",
                "So11111111111111111111111111111111111111112",
                "CASRL2zkwDnppxEFQ4LgdwgR9pdz5Q8R8nEMKVZ9QoLp",
                "9WZewEHaLYU1nvnGymodJv3w8im1s58hm76U78FsdPrF",
                "5Q544fKrFoe6tsEbD7S8EmxGTJYAKtTVhAW5Q5pge4j1",
                "675kPX9MHTjS2zt1qfr1NYHuzeLXfQM9H24wFSUt1Mp8",
                "ACneuE5btumGnGo15xauxcSUDbH9D3VEQJTtoYXLG2Se",
                "GPbRrjt2AK6K11rf9yAWhcLLoJMXmRSKoyVmKSV96b84",
                "588zCPxsnBd6Fs3wJ24aUpqyLqRssc3YtA6EWgVGh2Nr",
                "7QKoCu53PLbEgdBrKrp9UUmzCfBZBRyiLtNNdMDopump",
                "So11111111111111111111111111111111111111112",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                "675kPX9MHTjS2zt1qfr1NYHuzeLXfQM9H24wFSUt1Mp8",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                "FEYRcbm82kjMXP3v6vvXwk84EdDA2Zqx96zw3dUrpump",
                "fY5erikBc4B2VYoy8n9UfKKfoAHNRhWq3AicGtA7Gix",
                "5Q544fKrFoe6tsEbD7S8EmxGTJYAKtTVhAW5Q5pge4j1",
                "So11111111111111111111111111111111111111112",
                "6y9EB5KhFLGVU1bLL8FtLj2oyhykyx9eLSDcaDCLwPYS",
                "5c7Ug3oQdZj495bBvQjSWNFihWvbkvgxrwpEGNoMnK3U",
                "So11111111111111111111111111111111111111112",
                "5Q544fKrFoe6tsEbD7S8EmxGTJYAKtTVhAW5Q5pge4j1",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                "DAaSKrMg9AyCoEL4qHjC3BUtN8k2sRqEaavv7tSrtcYo",
                "3hjFUwuPk8Bg28WwJ4UCLneWF1rDrMtQrNkWGgRqTFdV",
                "9Aqo17yjc5sA5vm5B4t5dsyPFm99K4NPuR27wQAp8JTf",
                "675kPX9MHTjS2zt1qfr1NYHuzeLXfQM9H24wFSUt1Mp8",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                "3zyVz4yUJscAfBY9WAg9Rr8gBqM6HLjoEeVM2YcZc1Te",
                "ZK92f6zeaxSdKhmpgANLNjUFVd3XLAn8M7Dp5wRpump",
                "So11111111111111111111111111111111111111112",
                "7z2rW4tcgT9ofPMJtS9Wn5BW6awKi9M6zrSfEAZXpkhJ",
                "APM6BGMAjL2mzETghzATr3YGsURp9NJGNqUb7JyXdVJe",
                "3xH1kdgYLw5W99dW5N88UKcFVZfB51u6FutJsmFjLQzc",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                "FYnT7iPDcHZ2P8QbQtg9sCmDFhNJGCJAm3X4BvbTNSD1",
                "So11111111111111111111111111111111111111112",
                "72xMD9BZEEtT7o2C8tXaeYA5QkV53WJ5W83kZKubuCap",
                "74CtrCCsDuNQHoWT7tG1dREEw6bQXkGij5EzJCBjjaeS",
                "5Q544fKrFoe6tsEbD7S8EmxGTJYAKtTVhAW5Q5pge4j1",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                "Cp1Dxr9zJhit4Mz2ew7469uD4DuaeypMYz1cJ3HKyAhu",
                "675kPX9MHTjS2zt1qfr1NYHuzeLXfQM9H24wFSUt1Mp8",
                "USD1ttGY1N17NEEHLmELoaybftRBUSErhqYiQzvEmuB",
                "QLP1zv6w6MVsBbtqeXrb5sdSadvUWx3MSDEo37GAcVg",
                "3rmHSu74h1ZcmAisVcWerTCiRDQbUrBKmcwptYGjHfet",
                "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb",
                "cpamdpZCGKUy5JxQXB4dcpGPiikHawvSWAd6mEn1sGG",
                "HLnpSz9h2S4hiLQ43rnSD9XkcUThA7B8hQMKmDaiTLcC",
                "HG8pdXXeBcbVFukUB1bVa9FUjfEYtqrwpeVvt9uTzfwx",
                "7L7VZSNRUy5g5ZVvw13wkzAaSFjcJDWkZhKVSfMivDUt",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                "82XVWa4pEfPhZfN3a7ANHSy9iPekmMwm934ZUpkFMUSA",
                "5Q544fKrFoe6tsEbD7S8EmxGTJYAKtTVhAW5Q5pge4j1",
                "2ExhW7wRdDYuyh4djxE6kkRoQ1zs1Tqc4gK9Cw8Jpump",
                "BqaZiuYoDGSQKMVbn6ALSQzuNNNChKEeUR7HDpwqQNvu",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                "So11111111111111111111111111111111111111112",
                "2WX2ZE3xDe3vo2vf7doGBCJ9VjYh5cDR7vDi4bTeqfyp",
                "4X5mEsAFBaFvG99kknaqUqqYjY7ETxKApEbVeXGXihDu",
                "8zJKi6hpXefDtaEC7t1EbE6ohYdnmN6XSfZEvd56ohav",
                "GAFuhgcd328SkkBYHpfadzmef9hTGAFRCi9QoCnsZQug",
                "GS4CU59F31iL7aR2Q8zVS8DRrcRnXX1yjQ66TqNVQnaR",
                "So11111111111111111111111111111111111111112",
                "9nrAoQqi12iQZKUhh3hsejQWkjmmPJLi5bHQRsQEQwfH",
                "675kPX9MHTjS2zt1qfr1NYHuzeLXfQM9H24wFSUt1Mp8",
                "9YUe7k6D2gPRNDMFp1CtMdoqgZpruifvaJkmbxLo5Ukb",
                "E1c9ArW5a1RY47cRnFcFMEuenQWTXKEA2kWY8bKKJ4S8",
                "5Q544fKrFoe6tsEbD7S8EmxGTJYAKtTVhAW5Q5pge4j1",
                "HXhjsbFAMvhzFB1aajzPtrDhfEGJKUParWeg2GLnGXiV",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                "675kPX9MHTjS2zt1qfr1NYHuzeLXfQM9H24wFSUt1Mp8",
                "6yYPxZUKzXj8mvjWBeoZ6ArfzHurkhG3GvKuqmoHbcdm",
                "So11111111111111111111111111111111111111112",
                "5Q544fKrFoe6tsEbD7S8EmxGTJYAKtTVhAW5Q5pge4j1",
                "8sNGKTnYD44aGtywMnHPtLG2aEtFDm5e8PS6Uwpqpump",
            ]),
            ("AXwVmuWdwhYtaMt8zEPAjEfZhY5r5c3SJLnot9xinJs9", &[
                "SysvarStakeHistory1111111111111111111111111",
                "2hN9UhvRFVfPYKL6rZJ5YiLEPCLTpN755pgwDJHWgFbU",
                "DGyGw55U4fFGEnDkDCANEipYFaoJ1LuPjgRDYGJzzVry",
                "Dq3hPy1WjrYXC1hnaZajbtzBSjxhScbDzwmBZRUXsypa",
                "3rBnnH9TTgd3xwu48rnzGsaQkSr1hR64nY71DrDt6VrQ",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                "8Aq4eKvq8YiQEXZFvheaqgWuFzBMdyajuLj4oSJZxn62",
                "unpXTU2Ndrc7WWNyEhQWe4udTzSibLPi25SXv2xbCHQ",
                "SysvarC1ock11111111111111111111111111111111",
                "SPoo1Ku8WFXoNDMHPsrGSTSG1Y47rzgn41SLUNakuHy",
                "6BWVgeAQrdoM3ipgYRYMgkBULx8PRzabSstFjB8YH1KN",
                "BqPJdYKKpReEfXHv8kgdmRcBfLToBSHpt1qThtb52GSs",
                "FixXtH1QBtz54UtUVf4U187wv4KxVuFmDxPy56uEuSyi",
                "7TpPFGnuDDpcPfK3tHcPA67VoV9gpDUqhHYiJxaZZop1",
                "5Pcu8WeQa3VbBz2vdBT49Rj4gbS4hsnfzuL1LmuRaKFY",
                "ALpzvhALRr35nH8mw9SXk2WvmwEYjfw1dvmpFG9Kosu6",
                "2bt4HoD5MU7zJSrk1MqYg1ao2yJ1LufUpnWwHhvg1gKs",
                "EeQmNqm1RcQnee8LTyx6ccVG9FnR8TezQuw2JXq2LC1T",
                "ECdCvoxqAa8K2JJZmGxcVxULRTXzR3tsEYxh6PNy2Sbb",
                "stkitrT1Uoy18Dk1fTrgPw8W6MVzoCfYoAFT4MLsmhq",
                "DP6RNhh6k6z8VvEsZoV5EANY5dp2oATQqPjAnKMed8sS",
                "ADyA8hdefvWN2dbGGWFotbzWxrAvLW83WG6QCVXvJKqw",
                "D4FPEruKEHrG5TenZ2mpDGEfu1iUvTiqBxvpU8HLBvC2",
                "AJgzQtLUDcDzzgmWRrPvRm4UxvJXeqPj2tBGbswkaZSw",
                "GpMZbSM2GgvTKHJirzeGfMFoaZ8UR2X7F4v8vHTvxFbL",
                "5SFCroG7VU2T5GqAeHM9pAwSVWdJdRDiGsPKh9kJjxh7",
                "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                "znv3FZt2HFAvzYf5LxzVyryh3mBXWuTRRng25gEZAjh",
                "So11111111111111111111111111111111111111112",
                "CPMMoo8L3F4NbTegBCKVNunggL7H1ZpdTHKxQB5qKP1C",
                "CXgcuECqdaBpvJWH5cwEir9Y5FY9SKTjhGutMc95bGy3",
                "5exwzc4fcPvd1hrEEdNKMWqadaMLjNRtNDqg4Rj8Vvco",
                "DpooSqZRL3qCmiq82YyB4zWmLfH3iEqx2gy8f2B6zjru",
                "CJX7MA9ewGeaRpBUWgGQXwW1sV79Kcou4zKd8oVFB4Qb",
                "FypPtwbY3FUfzJUtXHSyVRokVKG2jKtH29FmK4ebxRSd",
                "BZ5kZHkrfEyYbJXt8d6gYDAPQcusCEMHnkBGQdhzUaeX",
                "6dcmsnbDr63BAfgTw6RptWfHQmH2xXULqNvkRiNEZh4s",
                "DYNoyS3x5qgbccZg7RPXagm4xQzfnm5iwd9o8pMyJtdE",
                "Stake11111111111111111111111111111111111111",
                "iRv6dYwM51ZraE31jXVbVwUao5XuPKd1KaUYUeCx8To",
                "Gkh6CzdVFxUb4yLbFQPPUstSKi5FaxRchZPgxyXAxH6S",
                "sctmH4QtMqqpxSxZ8VmgVECvV5EruN8v4CYjo1RGA9h",
                "SP12tWFxD9oJsVWNavTTBZvMbA6gkAmxtVgxdqvyvhY",
                "Fv6mDWWcaX5PQgfaXrjcbo2JsDGeS8TzedbfDFkdfX7o",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb",
                "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL",
                "9Baif4BCFxHkgcUryoCX3EcnGMYASRVg3utqFqY2B6db",
                "DiivRWxTm42bbe85UC7L5AERKNChz2LyjbKEyiWLU8Ae",
                "5PHirr8joyTMp9JMm6nW7hNDVyEYdkzDqazxPD7RaTjx",
                "qkYdTGRPHbWTWuBMz45bCiU6a23axRqf6sBHm9295WY",
                "GS4CU59F31iL7aR2Q8zVS8DRrcRnXX1yjQ66TqNVQnaR",
                "So11111111111111111111111111111111111111112",
                "9pPYeCgueHKoESoLi1pgcZ8dUy9TwD5zQUeCLLCDpump",
                "CsDLPvWtEm5hZHVzPwxsZaurz19Lu4aGWo6twx65tZ1r",
                "pAMMBay6oceH9fJKBRHGP5D4bD4sWpmSwMn52FMfXEA",
                "BqaZiuYoDGSQKMVbn6ALSQzuNNNChKEeUR7HDpwqQNvu",
                "C2aFPdENg4A2HQsmrd5rTw5TaYBX5Ku887cWjbFKtZpw",
                "2DAFEsZUZNefVVzvfSRveL2HADsW651Pcu9CokiuvR9b",
                "pfeeUxB6jkeY1Hxd7CsFCAjcbHA9rWtchMGdZ6VojVZ",
                "HEDkThLLrYPfcsZNqFgPPTb6dUDh8BxCRF61toP39FE",
                "A7hAgCzFw14fejgCp387JUJRMNyz4j89JKnhtKU8piqW",
                "AZb4hcAHEmBbJ8n2Yoq5kDvwMuJzJFpzkQ8Mdqec4cyD",
                "2aSWZ3QXsNLVVBr1UB1HxSw7sqMRR2pv2qa5ohsTi5Gp",
                "4kLcFQ2seK32LUm5SFxZ3f3MSgK1eiEoP8y2uWuPysFe",
                "4TToLSH5hgKKnUDzsQLEC1zvxoj2nB34JHxYrtNWjups",
                "8VNUD7EUsDF6w3yHVQcTGH1g5e2uG5VibdYKr6ajSuJF",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                "HLnpSz9h2S4hiLQ43rnSD9XkcUThA7B8hQMKmDaiTLcC",
                "cpamdpZCGKUy5JxQXB4dcpGPiikHawvSWAd6mEn1sGG",
                "3rmHSu74h1ZcmAisVcWerTCiRDQbUrBKmcwptYGjHfet",
                "5Q544fKrFoe6tsEbD7S8EmxGTJYAKtTVhAW5Q5pge4j1",
                "Cv2zMqEcdUWsR9KEcBfAuWcf1zuPi5yWAXbsr6ni1J8g",
                "So11111111111111111111111111111111111111112",
                "CBwM1Y4DRfaAuRa5Ad1a4s5UecdKNGxwkqjzsbA6iKe2",
                "675kPX9MHTjS2zt1qfr1NYHuzeLXfQM9H24wFSUt1Mp8",
                "CrKoD1bS37cG7BtUQTXCcEdzWbF1gH45o8MCgR2BQWq8",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                "7Hxs1qGeJtQf13tUbwzLjWKETGDv8wotYmn77NTQpump",
                "CSszHRd4TJ17JYmqCqJ7eYEGmDVHp4rHJ6n9AEczs1FK",
                "So11111111111111111111111111111111111111112",
                "3zNoqh5oT6py9NohMxsDoaJSQeevmhannJekcGqcspV4",
                "4a9tCoMA2zmCEne4DtZNzj5BD8tLegpmA3o4VtmMaeGf",
                "675kPX9MHTjS2zt1qfr1NYHuzeLXfQM9H24wFSUt1Mp8",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                "5Q544fKrFoe6tsEbD7S8EmxGTJYAKtTVhAW5Q5pge4j1",
                "A7rCWbzUD22fUpv3N8f6tfjhMBHFCMAND7g8ViM2ieJh",
                "GS4CU59F31iL7aR2Q8zVS8DRrcRnXX1yjQ66TqNVQnaR",
                "So11111111111111111111111111111111111111112",
                "5PHirr8joyTMp9JMm6nW7hNDVyEYdkzDqazxPD7RaTjx",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                "9atxDpnmn9M8hKXXiDnUPkdm87JwSTcyYmGsvfrEC6Kq",
                "8T7RjdERSeQNqUhthUgEEUr33g6xdVVxND5YmgjSpump",
                "ADyA8hdefvWN2dbGGWFotbzWxrAvLW83WG6QCVXvJKqw",
                "HjQjngTDqoHE6aaGhUqfz9aQ7WZcBRjy5xB8PScLSr8i",
                "pAMMBay6oceH9fJKBRHGP5D4bD4sWpmSwMn52FMfXEA",
                "BVCDvs7SHsS3FSBqnrcctoUikMPdVHojzjeUWgqqjKzh",
                "4dtWCxLkwUEP92JZ7xFjZ8yBQkAJi7WndpU29QNynhJ7",
                "BqaZiuYoDGSQKMVbn6ALSQzuNNNChKEeUR7HDpwqQNvu",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                "pAMMBay6oceH9fJKBRHGP5D4bD4sWpmSwMn52FMfXEA",
                "BCxPwtkp121xu9FkE9a3kPFq3Chi8ktMu8yrpoa5pump",
                "So11111111111111111111111111111111111111112",
                "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb",
                "GAFuhgcd328SkkBYHpfadzmef9hTGAFRCi9QoCnsZQug",
                "6L2xUSBVrZ1a3Ld2HRKdULMF1q5giixfhL1uKTopRDb7",
                "5PHirr8joyTMp9JMm6nW7hNDVyEYdkzDqazxPD7RaTjx",
                "GS4CU59F31iL7aR2Q8zVS8DRrcRnXX1yjQ66TqNVQnaR",
                "DMzYWyJGq2DqY6WBbWm3ixdJ7B2sNYn4ohAVJ1UhXEpe",
                "BqaZiuYoDGSQKMVbn6ALSQzuNNNChKEeUR7HDpwqQNvu",
                "ADyA8hdefvWN2dbGGWFotbzWxrAvLW83WG6QCVXvJKqw",
                "9k62CKYYGpAnReMD1UnQjTf7dg3jR95t2cjs53MSw4q3",
                "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v",
                "2Tk1fXG1RuEAqqttVWj2DLXSHabb6QvsTJDFqFZa1uT2",
                "4AfxFY8rVFzez9G2MLWq787NdAVbFQ8NHgrpbR6Rn5wc",
                "DyZqY6Fw5ozFmin41h6AUSYoVzXsfVKrqypqmwzfsC3y",
                "Archer8kgiavM61GyusMzaaS2ft5sALtNsD1HxkUPMhy",
                "Es9vMFrzaCERmJfrF4H2FYD4KCoNkY11McCe8BenwNYB",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                "5gVDnqpsmK7nf2i6okZBhCvp7vKicfNHZ5TiUBPYtcnL",
                "So11111111111111111111111111111111111111112",
                "8XsdUEd4Hwk1SwPQAhoVySWAjWbD7Luv3CVmrYDANh3y",
                "6XHhubzSbTU5qsrjcYVT66rb5pg86xiYNCqCuCTFAHtc",
                "MEME4gfGe6itEpxgM1xaBVmiFF5XuCTc4oVXUE5w56F",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                "BPdzK6ywFV3oyUNKXVvN5F61kFbPBsS5m6SUFu3kALWE",
                "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb",
                "3m3EcFTo4wNQDgJptk4gv7pi7xg93i7fTbHX4iHvdrM7",
                "CMSt6T6KZvtH7gXanS1u1R3yHgugCyvn6bF8Sfv9mJEi",
                "4wVyVQ2JZDAq4iWfQjz1HX6egCSracSzedm7bDJZ36VB",
                "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v",
                "BqaZiuYoDGSQKMVbn6ALSQzuNNNChKEeUR7HDpwqQNvu",
                "qkYdTGRPHbWTWuBMz45bCiU6a23axRqf6sBHm9295WY",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                "ADyA8hdefvWN2dbGGWFotbzWxrAvLW83WG6QCVXvJKqw",
                "pAMMBay6oceH9fJKBRHGP5D4bD4sWpmSwMn52FMfXEA",
                "GS4CU59F31iL7aR2Q8zVS8DRrcRnXX1yjQ66TqNVQnaR",
                "BeMn2NsTi9Pg34MAihvWfqAq2vkBtGAkpQMs5knppump",
                "ER1GkQ7zEhghPNcXDY8tU55Uedn93GziBCTrWoynqhXy",
                "EeQmNqm1RcQnee8LTyx6ccVG9FnR8TezQuw2JXq2LC1T",
                "GFTdrzQuid2BrLy3ft7KcLo5Xa2VYxjBT8DSVKgb82R4",
                "Stake11111111111111111111111111111111111111",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                "CtMyWsrUtAwXWiGr9WjHT5fC3p3fgV8cyGpLTo2LJzG1",
                "GMkYeL85vCNNLAV4pzVawcQqkaHVwJrmmZSGNadX39tT",
                "D3xunF9DKNwf8ttuyq47MzugYaATndTi3JX8oFzMTBLZ",
                "5ssDdLYeFsuCaAjkDVXoJefUvytwgv23angFioyH8dCP",
                "3wy7T1aeTjEMamDY6nouxtmbbnAHEhbgs4pHSAJZHG8b",
                "unpXTU2Ndrc7WWNyEhQWe4udTzSibLPi25SXv2xbCHQ",
                "2hN9UhvRFVfPYKL6rZJ5YiLEPCLTpN755pgwDJHWgFbU",
                "FypPtwbY3FUfzJUtXHSyVRokVKG2jKtH29FmK4ebxRSd",
                "noDZ8DqhpjcSxBnGQfX8oxeovaogZ5UCqagxWrW5LyU",
                "5Pcu8WeQa3VbBz2vdBT49Rj4gbS4hsnfzuL1LmuRaKFY",
                "5Q544fKrFoe6tsEbD7S8EmxGTJYAKtTVhAW5Q5pge4j1",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                "gXpuqx33cQpuuQY9YU8zqUsFti8DetAP5uwTCDipump",
                "Hpi5Svvi7S42D8ce6Ve5TDDWJMQYes135EDzCicv6p9A",
                "So11111111111111111111111111111111111111112",
                "HkfxRm8e3DsDa9huDqwQBgodbEm6hwS7xFG44gYyGMuN",
                "675kPX9MHTjS2zt1qfr1NYHuzeLXfQM9H24wFSUt1Mp8",
                "4veLmbzujX1FDFURuJEGe7Mwax9fHuzh718YDwJ4WifT",
                "AXiJD8ZaQQ5r9fCVy2FeQ499XdBB1V3WCdjdtsXV2MJL",
                "82mUhfqZSz1tVvYGYkdKYVHfL1NRLRyGEUBEqLNsR7kN",
                "J34sjwqUYsicH2A6aNoMn91MAPYkUUdXsyfFBLBNDoLL",
                "GpMZbSM2GgvTKHJirzeGfMFoaZ8UR2X7F4v8vHTvxFbL",
                "7Ap8NiqrSCaLfJVuFdZzEfGTrGsG3gR64vQUy12bY6LY",
                "So11111111111111111111111111111111111111112",
                "BgxH5ifebqHDuiADWKhLjXGP5hWZeZLoCdmeWJLkRqLP",
                "Hmdnkp31ysfcKWY2M4Kj547rpDZ5BYF7ub1aEGdKXdPf",
                "CPMMoo8L3F4NbTegBCKVNunggL7H1ZpdTHKxQB5qKP1C",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                "5PHirr8joyTMp9JMm6nW7hNDVyEYdkzDqazxPD7RaTjx",
                "So11111111111111111111111111111111111111112",
                "3NqcK3QZEbpmVbUUNV5D1YNwsx9YfQG2X6skFDisx61u",
                "CS2BDc3GPd3aaNgtgnyU1kkK9qqcQqqjEmynX8NevJQC",
                "AevPbt8T3p1RVZp1bd15AUVTbcyXhtDgRtYFUL6UNKEU",
                "675kPX9MHTjS2zt1qfr1NYHuzeLXfQM9H24wFSUt1Mp8",
                "3t2PfYSF1w3nm3JTXtsABUgpfJSuc1qPjW2WNH2uARdJ",
                "7D8ix2u9xozQvLGqVt8GxWmS1tQJwrhWPyY66nsdekQx",
                "28ubM87XwvFcv2KTRbtik3bDKpThMDYwjUHzQ5vEnQAT",
                "So11111111111111111111111111111111111111112",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                "5Q544fKrFoe6tsEbD7S8EmxGTJYAKtTVhAW5Q5pge4j1",
                "ofBtXFiyKS4vyxjBVtBU6wTjdwdcLRocVujgchoj9fx",
                "675kPX9MHTjS2zt1qfr1NYHuzeLXfQM9H24wFSUt1Mp8",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                "ExUSRwGQMHcUz2WneYzLEr9JBfE6fzVuR816FWFS6bnG",
                "DFXBFodR43GuWNSERo2Mv7FiFfPmiRLufc26iCS9XvGb",
                "AFMVdsKf9NyMx5XHrxrjpg79bW6sw5HKbetHc2dppump",
                "So11111111111111111111111111111111111111112",
                "5Q544fKrFoe6tsEbD7S8EmxGTJYAKtTVhAW5Q5pge4j1",
                "CAMMCzo5YL8w4VFF8KVHrK22GGUsp5VTaW7grrKgrWqK",
                "7UUBN2oVGhPUSSYMRMEfWtTwjhz6S9tVS3HtMfV63GLj",
                "BBosJLw8ZzoATiEyywiifx7AgmrD2Cm3XjFWbhbRhChy",
                "4MRmKmoSeerXpHevq18iSKx4eUraAz3w3FbJc6XE5Tmp",
                "BGgdrF1t3WgGoVURMACU7HLRHjnXuFC6rxF8W4sA1Bpc",
                "CWcQgNqh1rr9pvavfnrY3fEiZSNNodaXjJFaQbhJKw5p",
                "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v",
                "MemoSq4gqABAXKb96qnH8TysNcWxMyWCqXgDLGmfcHr",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                "FdAybyTwCoqFHJnFZyXDK4zPfAaYn7M2g4MK7DNufJJT",
                "HSofGBxHkiaCoGGF3N8hhuQ4SpvEWjhtcHFLwjASuCdu",
                "D6H2fVkFESsT2Z8Sfwr6pp6mZ9CDGjfr8zJqqzfrCDRL",
                "GYXGPDmGigPLQiQ3wDgcieM1nZowmt8SSJ1FaZTZbHJq",
                "A1BBtTYJd4i3xU8D6Tc2FzU6ZN4oXZWXKZnCxwbHXr8x",
                "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb",
                "2N58D7yRsrznvjHzwoTuzdLSLthqdUckJKfXH28PwmQR",
                "4JALsunNwKAv9HCMpYHE6mWZtCeftfnsBgaBUV4RAM6E",
                "FQPqETdpcumtkEkPAZ9sf7E9hC5dHTRm7JgGQS9D7DZw",
                "7SQnatwwtvwDih1dVAoDsDsqhGFBo8MRiM5p8WuEN4HN",
                "56rve2sRp97zyUFnXJFLxSraKYVsMZ9joxBLFZYsU9kc",
                "4DgcCEWjAVYcJP3ENYxT3DfQNMN291od8TvPAGV9LsXi",
                "74SBV4zDXxTRgv1pEMoECskKBkZHc2yGPnc7GYVepump",
                "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                "A1BBtTYJd4i3xU8D6Tc2FzU6ZN4oXZWXKZnCxwbHXr8x",
                "CAMMCzo5YL8w4VFF8KVHrK22GGUsp5VTaW7grrKgrWqK",
                "AsKFjhfRp4kWY6h9AuJ8PfrdC9RsQYcpq4Fhu6zL9Qtd",
                "5nWpVMirTrMBvJYPb3sTdweDbdS6Hji76FCtphUJWCQQ",
                "FqWsJGLgEowTx3mJrHAS2AeTJgF7SycX1VGFbayGnBAc",
                "G7NLFUFofP6dpkL9BVhHoY4ML5veYikaUPyLSk1kgPiV",
                "5Q544fKrFoe6tsEbD7S8EmxGTJYAKtTVhAW5Q5pge4j1",
                "So11111111111111111111111111111111111111112",
                "6Y3usGyCARVY9oAePh7onMzPvDMzUiQTbycZzjFUFaEs",
                "ALpzvhALRr35nH8mw9SXk2WvmwEYjfw1dvmpFG9Kosu6",
                "3yNveJ3XuJgArPSffB7U6kuXzQkyUBTvp9q2gSQSD12N",
                "3DXxDHJR9fHXiYbeZtmeZ9jbAhEmnnJyWR2FCCRKLKiK",
                "SP12tWFxD9oJsVWNavTTBZvMbA6gkAmxtVgxdqvyvhY",
                "7uVeH53WkEpSZh4tqd3HuWWoHgGTQUzbncFRDJHzzf3Y",
                "SPoo1Ku8WFXoNDMHPsrGSTSG1Y47rzgn41SLUNakuHy",
                "74BNCJBd8xShpDMukNE8aA8p5znwPWW8BmMGqzmZzRX5",
                "SysvarC1ock11111111111111111111111111111111",
                "HbJTxftxnXgpePCshA8FubsRj9MW4kfPscfuUfn44fnt",
                "7Q2afV64in6N6SeZsAAB81TJzwDoD6zpqmHkzi9Dcavn",
                "CgCUgEY3myqKQo2UAqqwseEjn1dwp7YEBeZ9rLVUUnYp",
                "Ei2LhH2tDKPERnoNjQV5darTToZmbg45vDvftFFLNNWd",
                "3rBnnH9TTgd3xwu48rnzGsaQkSr1hR64nY71DrDt6VrQ",
                "GLysLmE2bwaTNCioDoadMvt9A4RvdFokE4BZwuFoeSn4",
                "SysvarStakeHistory1111111111111111111111111",
                "6VzAYchU5auQYk7fPzgSu58NDG8VzBfPh51ro9qrVpYn",
                "stkitrT1Uoy18Dk1fTrgPw8W6MVzoCfYoAFT4MLsmhq",
                "AB4mpJD1PKJDM6D1iMJ4wttoWMCMKS2CfzdizHjXyhAv",
                "6aMnRvJuNJtJhHY3nDQ5Vq9Rc1qY9YtXHMr8Xjufpump",
                "675kPX9MHTjS2zt1qfr1NYHuzeLXfQM9H24wFSUt1Mp8",
                "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
            ]),
            ("7PeboxWmTnETqN4KM23YWqgGUNHjnQx93NARb9AUm5cK", &[
                "11111111111111111111111111111111",
                "6EF8rrecthR5Dkzon8Nwu78hRvfCKubJ14M5uBEwF6P",
                "4wTV1YmiEkRvAtNtsSGPtUrqRYQMe5SKy2uB4Jjaxnjf",
                "Hq2wp8uJ9jCPsYgNHex8RtqdvMPfVGoYwjvF1ATiwn2Y",
                "pfeeUxB6jkeY1Hxd7CsFCAjcbHA9rWtchMGdZ6VojVZ",
                "8Wf5TiAheLUqBrKXeYg2JtAFFMWtKdG2BSFgqUcPVwTt",
                "A7hAgCzFw14fejgCp387JUJRMNyz4j89JKnhtKU8piqW",
                "62qc2CNXwrYqQScmEdiZFFAnJR262PxWEuNQtxfafNgV",
                "94qWNrtmfn42h3ZjUZwWvK1MEo9uVmmrBPd2hpNjYDjb",
                "qkYdTGRPHbWTWuBMz45bCiU6a23axRqf6sBHm9295WY",
                "Ce6TQqeHC9p8KetsN6JsjHK7UTZk7nasjjnr7XxXp9F1",
                "D8cy77BBepLMngZx6ZukaTff5hCt1HrWyKk3Hnd9oitf",
                "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb",
                "SysvarRent111111111111111111111111111111111",
                "Es9vMFrzaCERmJfrF4H2FYD4KCoNkY11McCe8BenwNYB",
                "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v",
                "So11111111111111111111111111111111111111112",
                "BfE93v4de3WvmjxZtaMBsfZGg5rinWnm7iL7WCCZN2cn",
                "BfE93v4de3WvmjxZtaMBsfZGg5rinWnm7iL7WCCZN2cn",
                "4cG31VNF9TzFinNc7BmnjhFvGjxkY3sCETVMtMgbrhPs",
                "BAT1Ndpu5gbLTp2AZkSXP79LJBZfCH4B3zGhi6LtvdhK",
                "463MEnMeGyJekNZFQSTUABBEbLnvMTALbT6ZmsxAbAdq",
                "BZeq7y8ajn5Pjpy5KjEhF6eBY2H9ippTpqCtQLQPsmJf",
                "HjQjngTDqoHE6aaGhUqfz9aQ7WZcBRjy5xB8PScLSr8i",
                "44ruRr23MzSTf7r66xEnn7N1PAUvvZHHYry3eha4WRP5",
                "Dpw1EAVrSB1ibxiDQyTAW6Zip3J4Btk2x4SgApQCeFbX",
                "HT2PLQBcG5EiCcNSaMHAjSgd9F98ecpATbk4Sk5oYuM",
                "J1to1yufRnoWn81KYg1XkTWzmKjnYSnmE2VY8DGUJ9Qv",
                "45HT9JFxtNEEKAQ9abyCSf663eZfMAzxUtq2ppsnkKBo",
                "BQ72nSv9f3PRyRKCBnHLVrerrv37CYTHm5h3s9VSGQDV",
                "6pXVFSACE5BND2C3ibGRWMG1fNtV7hfynWrfNKtCXhN3",
                "7u7cD7NxcZEuzRCBaYo8uVpotRdqZwez47vvuwzCov43",
                "8ctcHN52LY21FEipCjr1MVWtoZa1irJQTPyAaTj72h7S",
                "2MFoS3MPtvyQ4Wh4M9pdfPjz6UhVoNbFbGJAskCPCj3h",
                "F3Hej7eXZMWTr141APvCiNM7ZUn22cD9b1p8EcfFH8vn",
                "JSvtokJbtGsYhneKomFBjnJh4djEQLdHV2kAeS43bBZ",
                "H1qQ6Hent1C5wa4Hc3GK2V1sgg4grvDBbmKd5H8dsTmo",
                "9nnLbotNTcUhvbrsA6Mdkx45Sm82G35zo28AqUvjExn8",
                "HTm4PDMyKh6Wv7GQpvTpdWxYr2QT9Q8WYjnFewf4x8Ev",
                "EXrqY7jLTLp83H38L8Zw3GvGkk1KoQbYTckPGBghwD8X",
                "A8kEy5wWgdW4FG593fQJ5QPVbqx1wkfXw9c4L9bPo2CN",
                "6U91aKa8pmMxkJwBCfPTmUEfZi6dHe7DcFq2ALvB2tbB",
                "4mdQgodP1CZsx6fZEQWesU7BtPpGdYn69gCCGYAEYqUj",
                "59v2cSbCsnyaWymLnsq6TWzE6cEN5KJYNTBNrcP4smRH",
                "7x4VcEX8aLd3kFsNWULTp1qFgVtDwyWSxpTGQkoMM6XX",
                "4xDsmeTWPNjgSVSS1VTfzFq3iHZhp77ffPkAmkZkdu71",
                "2mnz3h22QcUCyvpyJP6nQU8RWo7yox7k4WQNa5JqHGeT",
                "m3BrPbv2TFmZZTPpyB9NgsCXqGNujpXvzvGqj8ksars",
                "6zAcFYmxkaH25qWZW5ek4dk4SyQNpSza3ydSoUxjTudD",
                "CapuXNQoDviLvU1PxFiizLgPNQCxrsag1uMeyk6zLVps",
                "GQuvMWcBF1M2wgh2sbxkonq7FtBc6UNurtHjREMRAL1x",
                "Gjmjory7TWKJXD2Jc6hKzAG991wWutFhtbXudzJqgx3p",
                "91bUbswo6Di8235jAPwim1At4cPZLbG2pkpneyqKg4NQ",
                "GGztQqQ6pCPaJQnNpXBgELr5cs3WwDakRbh1iEMzjgSJ",
                "HkphEpUqnFBxBuCPEq5j1HA9L8EwmsmRT6UcFKziptM1",
                "DVCeozFGbe6ew3eWTnZByjHeYqTq1cvbrB7JJhkLxaRJ",
                "g7dD1FHSemkUQrX1Eak37wzvDjscgBW2pFCENwjLdMX",
                "6LXutJvKUw8Q5ue2gCgKHQdAN4suWW8awzFVC6XCguFx",
                "52ASTPfF9PZ8sH4Vqd7k5Vug88RLByLnKEjWo5Xgtc5D",
                "G4CD7aqqZZ6QKCNHrc1MPdS9Aw8BWmQ5ZkDd54W6mAEG",
                "BuqEDKUwyAotZuK37V4JYEykZVKY8qo1zKbpfU9gkJMo",
            ]),
        ];

        let bridge_pk = Pubkey::new_unique();
        let bridge_cv = Pubkey::new_unique();
        let bridge_pv = Pubkey::new_unique();

        let bum_pk = Pubkey::from_str_const("BUMh6YebpBvAh4by4oTGJUvzQ9CvH6dqPgrZvXFDMwC1");
        let bum_mint = Pubkey::from_str_const("5yC9BM8KUsJTPbWPLfA2N8qH1s9V8DQ3Vcw1G6Jdpump");
        let bum_va = Pubkey::new_unique();
        let bum_vb = Pubkey::new_unique();

        let fe7_pk = Pubkey::from_str_const("Fe7bpDYCs74GqiCUF14HwgUMToPKV1d9mDYVX5BTohFr");
        let fe7_mint = Pubkey::from_str_const("2j5SaS7xy776qCBpyPQbZjyQSAtKiFgrwjfErthnW2ZM");
        let fe7_va = Pubkey::new_unique();
        let fe7_vb = Pubkey::new_unique();

        let uni = PoolUniverse::from_curated_pools(
            1,
            100,
            vec![
                CuratedPoolMeta {
                    pool_pk: bridge_pk,
                    pool_b58: bridge_pk.to_string(),
                    dex: ExecutableDex::RaydiumV4,
                    program_id: v4_prog,
                    token_a_mint: wsol,
                    token_b_mint: usdc,
                    token_a_program: spl_tok,
                    token_b_program: spl_tok,
                    decimals_a: 9,
                    decimals_b: 6,
                    vault_a: Some(bridge_cv),
                    vault_b: Some(bridge_pv),
                    amm_config: None,
                    prewarmed_arrays: Vec::new(),
                    base_fee_ppm: 2_500,
                    empirical_leg_cu_p99: 40_000,
                    mev_score_scaled: 1,
                },
                CuratedPoolMeta {
                    pool_pk: bum_pk,
                    pool_b58: bum_pk.to_string(),
                    dex: ExecutableDex::PumpSwap,
                    program_id: pump_prog,
                    token_a_mint: bum_mint,
                    token_b_mint: wsol,
                    token_a_program: spl_tok,
                    token_b_program: spl_tok,
                    decimals_a: 6,
                    decimals_b: 9,
                    vault_a: Some(bum_va),
                    vault_b: Some(bum_vb),
                    amm_config: None,
                    prewarmed_arrays: Vec::new(),
                    base_fee_ppm: 2_500,
                    empirical_leg_cu_p99: 60_000,
                    mev_score_scaled: 1,
                },
                CuratedPoolMeta {
                    pool_pk: fe7_pk,
                    pool_b58: fe7_pk.to_string(),
                    dex: ExecutableDex::PumpSwap,
                    program_id: pump_prog,
                    token_a_mint: fe7_mint,
                    token_b_mint: wsol,
                    token_a_program: spl_tok,
                    token_b_program: spl_tok,
                    decimals_a: 6,
                    decimals_b: 9,
                    vault_a: Some(fe7_va),
                    vault_b: Some(fe7_vb),
                    amm_config: None,
                    prewarmed_arrays: Vec::new(),
                    base_fee_ppm: 2_500,
                    empirical_leg_cu_p99: 60_000,
                    mev_score_scaled: 1,
                },
            ],
            wsol,
            usdc,
            DEFAULT_CALIBRATED_REBATE_BPS,
        );

        let alts: Vec<AddressLookupTableAccount> = case6_alts
            .iter()
            .map(|(k, addrs)| AddressLookupTableAccount {
                key: Pubkey::from_str_const(k),
                addresses: addrs.iter().map(|a| Pubkey::from_str_const(a)).collect(),
            })
            .collect();

        let assert_within_3pct = |actual: u64, sim: u64, label: &str| {
            let diff = actual.abs_diff(sim);
            let pct_bps = u128::from(diff) * 10_000 / u128::from(actual.max(1));
            assert!(
                pct_bps <= 300,
                "{label}: actual={actual}, sim={sim}, diff_bps={pct_bps}"
            );
        };

        let seed_pumpswap_cfg = |st: &mut AccountStore, base_mint: Pubkey| {
            let gcfg_pk =
                Pubkey::from_str_const(arb_quote_exact::pumpswap::PUMPSWAP_GLOBAL_CONFIG_STR);
            let fcfg_pk =
                Pubkey::from_str_const(arb_quote_exact::pumpswap::PUMPSWAP_FEE_CONFIG_STR);
            let mut gcfg = vec![0u8; 64];
            gcfg[8..40].copy_from_slice(&[7u8; 32]);
            gcfg[40..48].copy_from_slice(&20u64.to_le_bytes());
            gcfg[48..56].copy_from_slice(&5u64.to_le_bytes());
            let mut fcfg = vec![0u8; 160];
            fcfg[..8].copy_from_slice(&arb_quote_exact::pumpswap::FEE_CONFIG_DISC);
            fcfg[41..49].copy_from_slice(&20u64.to_le_bytes());
            fcfg[49..57].copy_from_slice(&5u64.to_le_bytes());
            fcfg[57..65].copy_from_slice(&0u64.to_le_bytes());
            fcfg[65..69].copy_from_slice(&0u32.to_le_bytes());
            let mut mint_bytes = vec![0u8; 82];
            mint_bytes[36..44].copy_from_slice(&1_000_000_000_000_000u64.to_le_bytes());
            st.upsert_from_rpc(gcfg_pk.to_bytes(), 100, &gcfg);
            st.upsert_from_rpc(fcfg_pk.to_bytes(), 100, &fcfg);
            st.upsert_from_rpc(base_mint.to_bytes(), 100, &mint_bytes);
        };

        // --- Case #4 (`ver=1`, Pump App `6Vo3245e...` -> PumpSwap `BUMh6Yeb`) ---
        let mut store4 = AccountStore::new();
        seed_pumpswap_cfg(&mut store4, bum_mint);
        store4.upsert_from_rpc(bridge_pk.to_bytes(), 100, &mk_v4_bridge(wsol, usdc, bridge_cv, bridge_pv));
        store4.upsert_from_rpc(bridge_cv.to_bytes(), 100, &mk_tok(wsol, 1_000_000_000_000));
        store4.upsert_from_rpc(bridge_pv.to_bytes(), 100, &mk_tok(usdc, 58_110_000_000));
        store4.upsert_from_rpc(bum_pk.to_bytes(), 100, &mk_ps_pool(bum_mint, wsol, bum_va, bum_vb));
        store4.upsert_from_rpc(bum_va.to_bytes(), 100, &mk_tok(bum_mint, 36_862_241_724_649));
        store4.upsert_from_rpc(bum_vb.to_bytes(), 100, &mk_tok(wsol, 1_866_889_699_672));

        let b4 = decode_client_swaps_option_b_with_alts_and_store(
            CASE4_RAW, &uni, &wsol, &usdc, &[], Some(&store4),
        )
        .expect("Case #4 (Pump App v1) must decode");
        assert_eq!(b4.source, ClientSwapSource::PumpApp);
        assert_eq!(b4.legs.len(), 1);
        let pre4 = hydrate_pool_state_ro(&uni.pools[b4.legs[0].pool_id as usize], &store4, None, 100, 64, 4);
        let post4 = simulate_virtual_post_client_swap(&pre4, b4.legs[0].amount_in_raw, b4.legs[0].client_a_to_b)
            .expect("Case #4 virtual post-swap must succeed");
        match post4 {
            PoolStateEnum::PumpSwap(ps) => {
                assert_within_3pct(36_576_501_173_908, ps.base_reserve, "case4_base_post");
                assert_within_3pct(1_881_475_220_244, ps.quote_reserve, "case4_quote_post");
            }
            _ => panic!("expected PumpSwap"),
        }

        // --- Case #5 (`ver=1`, DFlow `f8c69e91...` -> PumpSwap `Fe7bpDYC`) ---
        let mut store5 = AccountStore::new();
        seed_pumpswap_cfg(&mut store5, fe7_mint);
        store5.upsert_from_rpc(bridge_pk.to_bytes(), 100, &mk_v4_bridge(wsol, usdc, bridge_cv, bridge_pv));
        store5.upsert_from_rpc(bridge_cv.to_bytes(), 100, &mk_tok(wsol, 1_000_000_000_000));
        store5.upsert_from_rpc(bridge_pv.to_bytes(), 100, &mk_tok(usdc, 58_110_000_000));
        store5.upsert_from_rpc(fe7_pk.to_bytes(), 100, &mk_ps_pool(fe7_mint, wsol, fe7_va, fe7_vb));
        store5.upsert_from_rpc(fe7_va.to_bytes(), 100, &mk_tok(fe7_mint, 21_468_250_937_428));
        store5.upsert_from_rpc(fe7_vb.to_bytes(), 100, &mk_tok(wsol, 4_374_445_763_817));

        let b5 = decode_client_swaps_option_b_with_alts_and_store(
            CASE5_RAW, &uni, &wsol, &usdc, &[], Some(&store5),
        )
        .expect("Case #5 (DFlow v1) must decode");
        assert_eq!(b5.source, ClientSwapSource::DFlow);
        assert_eq!(b5.legs.len(), 1);
        let pre5 = hydrate_pool_state_ro(&uni.pools[b5.legs[0].pool_id as usize], &store5, None, 100, 64, 4);
        let post5 = simulate_virtual_post_client_swap(&pre5, b5.legs[0].amount_in_raw, b5.legs[0].client_a_to_b)
            .expect("Case #5 virtual post-swap must succeed");
        match post5 {
            PoolStateEnum::PumpSwap(ps) => {
                assert_within_3pct(21_205_547_910_129, ps.base_reserve, "case5_base_post");
                assert_within_3pct(4_429_004_255_663, ps.quote_reserve, "case5_quote_post");
            }
            _ => panic!("expected PumpSwap"),
        }

        // --- Case #6 (`ver=0` + 4 ALTs, JUP6 `route_v2` `bb64facc...` -> PumpSwap `Fe7bpDYC`) ---
        let mut store6 = AccountStore::new();
        seed_pumpswap_cfg(&mut store6, fe7_mint);
        store6.upsert_from_rpc(bridge_pk.to_bytes(), 100, &mk_v4_bridge(wsol, usdc, bridge_cv, bridge_pv));
        store6.upsert_from_rpc(bridge_cv.to_bytes(), 100, &mk_tok(wsol, 1_000_000_000_000));
        store6.upsert_from_rpc(bridge_pv.to_bytes(), 100, &mk_tok(usdc, 58_110_000_000));
        store6.upsert_from_rpc(fe7_pk.to_bytes(), 100, &mk_ps_pool(fe7_mint, wsol, fe7_va, fe7_vb));
        store6.upsert_from_rpc(fe7_va.to_bytes(), 100, &mk_tok(fe7_mint, 21_286_800_374_330));
        store6.upsert_from_rpc(fe7_vb.to_bytes(), 100, &mk_tok(wsol, 4_412_077_799_761));

        let b6 = decode_client_swaps_option_b_with_alts_and_store(
            CASE6_RAW, &uni, &wsol, &usdc, &alts, Some(&store6),
        )
        .expect("Case #6 (JUP6 route_v2 v0) must decode");
        assert_eq!(b6.source, ClientSwapSource::JupiterV6);
        assert_eq!(b6.legs.len(), 1);
        let pre6 = hydrate_pool_state_ro(&uni.pools[b6.legs[0].pool_id as usize], &store6, None, 100, 64, 4);
        let post6 = simulate_virtual_post_client_swap(&pre6, b6.legs[0].amount_in_raw, b6.legs[0].client_a_to_b)
            .expect("Case #6 virtual post-swap must succeed");
        match post6 {
            PoolStateEnum::PumpSwap(ps) => {
                assert_within_3pct(21_237_760_923_695, ps.base_reserve, "case6_base_post");
                assert_within_3pct(4_422_333_938_266, ps.quote_reserve, "case6_quote_post");
            }
            _ => panic!("expected PumpSwap"),
        }
    }

    #[test]
    fn option_b_handles_pumpswap_buy_v2_multihop_bucket_a_isolation_and_multileg() {
        let wsol = Pubkey::from_str_const("So11111111111111111111111111111111111111112");
        let usdc = Pubkey::from_str_const("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v");
        let spl_tok = Pubkey::from_str_const("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
        let pump_prog = Pubkey::from_str_const(ps_cpi::PUMPSWAP_PROGRAM);
        let aux_prog = Pubkey::new_unique();
        let payer = Pubkey::new_unique();
        let meme = Pubkey::new_unique();
        let pool1 = Pubkey::new_unique();
        let va1 = Pubkey::new_unique();
        let vb1 = Pubkey::new_unique();
        let pool2 = Pubkey::new_unique();
        let va2 = Pubkey::new_unique();
        let vb2 = Pubkey::new_unique();

        let mk_tok = |mint: Pubkey, amt: u64| -> Vec<u8> {
            let mut b = vec![0u8; 165];
            b[0..32].copy_from_slice(mint.as_ref());
            b[64..72].copy_from_slice(&amt.to_le_bytes());
            b[108] = 1;
            b
        };
        let mk_ps_pool = |bm: Pubkey, qm: Pubkey, bv: Pubkey, qv: Pubkey| -> Vec<u8> {
            let mut b = vec![0u8; 245];
            b[..8].copy_from_slice(&arb_quote_exact::pumpswap::POOL_DISC);
            b[43..75].copy_from_slice(bm.as_ref());
            b[75..107].copy_from_slice(qm.as_ref());
            b[139..171].copy_from_slice(bv.as_ref());
            b[171..203].copy_from_slice(qv.as_ref());
            b[203..211].copy_from_slice(&1_000_000u64.to_le_bytes());
            b
        };

        let uni = PoolUniverse::from_curated_pools(
            1,
            100,
            vec![
                CuratedPoolMeta {
                    pool_pk: pool1,
                    pool_b58: pool1.to_string(),
                    dex: ExecutableDex::PumpSwap,
                    program_id: pump_prog,
                    token_a_mint: meme,
                    token_b_mint: wsol,
                    token_a_program: spl_tok,
                    token_b_program: spl_tok,
                    decimals_a: 6,
                    decimals_b: 9,
                    vault_a: Some(va1),
                    vault_b: Some(vb1),
                    amm_config: None,
                    prewarmed_arrays: Vec::new(),
                    base_fee_ppm: 2_500,
                    empirical_leg_cu_p99: 60_000,
                    mev_score_scaled: 1,
                },
                CuratedPoolMeta {
                    pool_pk: pool2,
                    pool_b58: pool2.to_string(),
                    dex: ExecutableDex::PumpSwap,
                    program_id: pump_prog,
                    token_a_mint: meme,
                    token_b_mint: wsol,
                    token_a_program: spl_tok,
                    token_b_program: spl_tok,
                    decimals_a: 6,
                    decimals_b: 9,
                    vault_a: Some(va2),
                    vault_b: Some(vb2),
                    amm_config: None,
                    prewarmed_arrays: Vec::new(),
                    base_fee_ppm: 2_500,
                    empirical_leg_cu_p99: 60_000,
                    mev_score_scaled: 1,
                },
            ],
            wsol,
            usdc,
            DEFAULT_CALIBRATED_REBATE_BPS,
        );

        let seed_pumpswap_cfg = |st: &mut AccountStore, base_mint: Pubkey| {
            let gcfg_pk =
                Pubkey::from_str_const(arb_quote_exact::pumpswap::PUMPSWAP_GLOBAL_CONFIG_STR);
            let fcfg_pk =
                Pubkey::from_str_const(arb_quote_exact::pumpswap::PUMPSWAP_FEE_CONFIG_STR);
            let mut gcfg = vec![0u8; 64];
            gcfg[8..40].copy_from_slice(&[7u8; 32]);
            gcfg[40..48].copy_from_slice(&20u64.to_le_bytes());
            gcfg[48..56].copy_from_slice(&5u64.to_le_bytes());
            let mut fcfg = vec![0u8; 160];
            fcfg[..8].copy_from_slice(&arb_quote_exact::pumpswap::FEE_CONFIG_DISC);
            fcfg[41..49].copy_from_slice(&20u64.to_le_bytes());
            fcfg[49..57].copy_from_slice(&5u64.to_le_bytes());
            fcfg[57..65].copy_from_slice(&0u64.to_le_bytes());
            fcfg[65..69].copy_from_slice(&0u32.to_le_bytes());
            let mut mint_bytes = vec![0u8; 82];
            mint_bytes[36..44].copy_from_slice(&1_000_000_000_000_000u64.to_le_bytes());
            st.upsert_from_rpc(gcfg_pk.to_bytes(), 100, &gcfg);
            st.upsert_from_rpc(fcfg_pk.to_bytes(), 100, &fcfg);
            st.upsert_from_rpc(base_mint.to_bytes(), 100, &mint_bytes);
        };

        let mut store = AccountStore::new();
        seed_pumpswap_cfg(&mut store, meme);
        store.upsert_from_rpc(pool1.to_bytes(), 100, &mk_ps_pool(meme, wsol, va1, vb1));
        store.upsert_from_rpc(va1.to_bytes(), 100, &mk_tok(meme, 10_000_000_000));
        store.upsert_from_rpc(vb1.to_bytes(), 100, &mk_tok(wsol, 5_000_000_000));

        // 1. PumpSwap `buy_v2` (`b817ee6167c5d33d`) + non-writable aux guard -> tolerated & inverted cleanly in Option B
        // Static keys: [0]=payer, [1]=pool1, [2]=va1, [3]=vb1 (all writable signers/non-signers);
        // readonly non-signers (num_ro_nonsig = 4): [4]=pump_prog, [5]=aux_prog, [6]=meme, [7]=wsol
        let mut msg_buy = vec![0x80, 1, 0, 4, 8];
        for k in [payer, pool1, va1, vb1, pump_prog, aux_prog, meme, wsol] {
            msg_buy.extend_from_slice(k.as_ref());
        }
        msg_buy.extend_from_slice(&[0u8; 32]);
        msg_buy.push(2); // 2 ixs
        // ix0: aux_prog touching only payer (not PoolUniverse!)
        msg_buy.extend_from_slice(&[5, 1, 0, 2, 0xAA, 0xBB]);
        // ix1: PumpSwap buy_v2 (base_out = 500_000_000, max_quote_in = 1_000_000_000)
        let mut d_buy = PUMPSWAP_BUY_V2_DISC.to_vec();
        d_buy.extend_from_slice(&500_000_000u64.to_le_bytes());
        d_buy.extend_from_slice(&1_000_000_000u64.to_le_bytes());
        let accts_ps: [u8; 9] = [1, 0, 0, 6, 7, 0, 0, 2, 3];
        msg_buy.push(4);
        msg_buy.push(accts_ps.len() as u8);
        msg_buy.extend_from_slice(&accts_ps);
        msg_buy.push(d_buy.len() as u8);
        msg_buy.extend_from_slice(&d_buy);
        msg_buy.push(0);

        let batch = decode_client_swaps_option_b_with_alts_and_store(
            &msg_buy, &uni, &wsol, &usdc, &[], Some(&store),
        )
        .expect("Option B must allow safe aux guard and invert PumpSwap buy_v2");
        assert_eq!(batch.legs.len(), 1);
        assert!(!batch.legs[0].client_a_to_b);
        assert!(batch.legs[0].amount_in_raw > 250_000_000 && batch.legs[0].amount_in_raw < 300_000_000);

        // 2. If undecoded `aux_prog` has `pool1` as WRITABLE, Option B must still fail closed!
        let mut msg_bad = vec![0x80, 1, 0, 4, 8];
        for k in [payer, pool1, va1, vb1, pump_prog, aux_prog, meme, wsol] {
            msg_bad.extend_from_slice(k.as_ref());
        }
        msg_bad.extend_from_slice(&[0u8; 32]);
        msg_bad.push(1);
        msg_bad.extend_from_slice(&[5, 1, 1, 2, 0xAA, 0xBB]);
        msg_bad.push(0);
        assert!(
            decode_client_swaps_option_b_with_alts_and_store(&msg_bad, &uni, &wsol, &usdc, &[], Some(&store)).is_none(),
            "Undecoded aux program with writable PoolUniverse key must fail closed"
        );

        // 3. Multi-leg top-level swaps across pool1 and pool2 -> Option B returns both sequentially!
        let mut msg_multi = vec![0x80, 1, 0, 4, 10];
        for k in [payer, pool1, va1, vb1, pool2, va2, vb2, pump_prog, meme, wsol] {
            msg_multi.extend_from_slice(k.as_ref());
        }
        msg_multi.extend_from_slice(&[0u8; 32]);
        msg_multi.push(2);
        let d_leg1 = ps_cpi::buy_exact_quote_in_v2_data(200_000_000, 1);
        let a_leg1: [u8; 9] = [1, 0, 0, 8, 9, 0, 0, 2, 3];
        msg_multi.push(7);
        msg_multi.push(a_leg1.len() as u8);
        msg_multi.extend_from_slice(&a_leg1);
        msg_multi.push(d_leg1.len() as u8);
        msg_multi.extend_from_slice(&d_leg1);
        let d_leg2 = ps_cpi::sell_v2_data(300_000_000, 1);
        let a_leg2: [u8; 9] = [4, 0, 0, 8, 9, 0, 0, 5, 6];
        msg_multi.push(7);
        msg_multi.push(a_leg2.len() as u8);
        msg_multi.extend_from_slice(&a_leg2);
        msg_multi.push(d_leg2.len() as u8);
        msg_multi.extend_from_slice(&d_leg2);
        msg_multi.push(0);

        let multi_b = decode_client_swaps_option_b_with_alts_and_store(
            &msg_multi, &uni, &wsol, &usdc, &[], Some(&store),
        )
        .expect("Option B must collect multiple top-level legs");
        assert_eq!(multi_b.legs.len(), 2);
        assert_eq!(multi_b.legs[0].amount_in_raw, 200_000_000);
        assert_eq!(multi_b.legs[1].amount_in_raw, 300_000_000);
    }

    #[test]
    fn v0_tx_has_unresolved_writable_alt_distinguishes_writable_vs_readonly_lookups() {
        use solana_sdk::{
            hash::Hash,
            message::{v0::Message as V0Msg, v0::MessageAddressTableLookup, VersionedMessage},
            transaction::VersionedTransaction,
        };
        let tbl = Pubkey::new_unique();
        let make_tx = |w_idxs: Vec<u8>, r_idxs: Vec<u8>| -> Vec<u8> {
            let mut msg = V0Msg::default();
            msg.header.num_required_signatures = 1;
            msg.account_keys.push(Pubkey::new_unique());
            msg.recent_blockhash = Hash::new_unique();
            msg.address_table_lookups.push(MessageAddressTableLookup {
                account_key: tbl,
                writable_indexes: w_idxs,
                readonly_indexes: r_idxs,
            });
            let tx = VersionedTransaction {
                signatures: vec![solana_sdk::signature::Signature::default()],
                message: VersionedMessage::V0(msg),
            };
            bincode::serialize(&tx).expect("serialize v0 tx")
        };
        // Missing ALT with writable lookup -> true; readonly-only -> false.
        assert!(v0_tx_has_unresolved_writable_alt(&make_tx(vec![0], vec![]), &[]));
        assert!(!v0_tx_has_unresolved_writable_alt(&make_tx(vec![], vec![0, 1]), &[]));
        // Cached ALT with in-bounds writable index -> false; OOB writable index -> true.
        let cached = AddressLookupTableAccount {
            key: tbl,
            addresses: vec![Pubkey::new_unique()],
        };
        assert!(!v0_tx_has_unresolved_writable_alt(&make_tx(vec![0], vec![]), &[cached.clone()]));
        assert!(v0_tx_has_unresolved_writable_alt(&make_tx(vec![1], vec![]), &[cached]));
    }


    #[test]
    fn lot0cter_jup6_route_plan_parser_and_strict_dflow_reject_p1b_ghosts() {
        let wsol = Pubkey::from_str_const("So11111111111111111111111111111111111111112");
        let usdc = Pubkey::from_str_const("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v");
        let usdt = USDT_MINT;
        let v4_prog = Pubkey::from_str_const("675kPX9MHTjS2zt1qfr1NYHuzeLXfQM9H24wFSUt1Mp8");
        let dflow_prog = DFLOW_V4_PROGRAM;
        let jup_prog = JUPITER_V6_PROGRAM;
        let pool_7xaw = Pubkey::from_str_const("7XawhbbxtsRcQA8KTkHT9f9nc6d69UwqCDh6U5EEbEmX");
        let pool_7tbg = Pubkey::new_unique();
        let payer = Pubkey::new_unique();
        let meme = Pubkey::new_unique();

        let mk_meta = |pk: Pubkey, dex: ExecutableDex, prog: Pubkey, ma: Pubkey, mb: Pubkey| CuratedPoolMeta {
            pool_pk: pk,
            pool_b58: pk.to_string(),
            dex,
            program_id: prog,
            token_a_mint: ma,
            token_b_mint: mb,
            token_a_program: Pubkey::from_str_const("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA"),
            token_b_program: Pubkey::from_str_const("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA"),
            decimals_a: 9,
            decimals_b: 6,
            vault_a: Some(Pubkey::new_unique()),
            vault_b: Some(Pubkey::new_unique()),
            amm_config: None,
            prewarmed_arrays: Vec::new(),
            base_fee_ppm: 2500,
            empirical_leg_cu_p99: 40_000,
            mev_score_scaled: 1,
        };
        let mut uni = PoolUniverse::default();
        uni.pools.push(mk_meta(pool_7xaw, ExecutableDex::RaydiumV4, v4_prog, wsol, usdt));
        uni.pool_index_by_pk.insert(pool_7xaw, 0);
        uni.pools.push(mk_meta(pool_7tbg, ExecutableDex::RaydiumV4, v4_prog, usdt, usdc));
        uni.pool_index_by_pk.insert(pool_7tbg, 1);

        // 1. DFlow `0x52` carrying `7Xawhb` (WSOL/USDT hub-hub) must NEVER match RaydiumV4 fallback!
        let mut df_data = vec![0u8; 163];
        df_data[..8].copy_from_slice(&ANCHOR_SWAP_V1_DISC);
        df_data[163 - 22] = 0x52;
        df_data[163 - 21..163 - 13].copy_from_slice(&110_789_526u64.to_le_bytes());
        df_data[163 - 12..163 - 4].copy_from_slice(&188_168_693_541u64.to_le_bytes());
        let mut msg_df = vec![0x80, 1, 0, 2, 4];
        for k in [payer, pool_7xaw, meme, dflow_prog] {
            msg_df.extend_from_slice(k.as_ref());
        }
        msg_df.extend_from_slice(&[0u8; 32]);
        msg_df.push(1);
        msg_df.push(3);
        msg_df.push(2);
        msg_df.extend_from_slice(&[0, 1]);
        msg_df.push(163u8); // compact-u16 163 = [0xa3, 0x01]
        msg_df.pop();
        msg_df.extend_from_slice(&[0xa3, 0x01]);
        msg_df.extend_from_slice(&df_data);
        msg_df.push(0);
        assert!(
            decode_client_swaps_option_b_with_alts_and_store(&msg_df, &uni, &wsol, &usdc, &[], None).is_none(),
            "DFlow 0x52 with only WSOL/USDT RaydiumV4 in accounts must fail closed"
        );

        // 2. DFlow non-0x52/0x53 opcode (P1b #6) must fail closed even on a non-hub PumpSwap pool.
        let ps_pool = Pubkey::new_unique();
        let ps_prog = Pubkey::from_str_const(ps_cpi::PUMPSWAP_PROGRAM);
        uni.pools.push(mk_meta(ps_pool, ExecutableDex::PumpSwap, ps_prog, meme, wsol));
        uni.pool_index_by_pk.insert(ps_pool, 2);
        df_data[163 - 22] = 0x44;
        let mut msg_df2 = vec![0x80, 1, 0, 2, 4];
        for k in [payer, ps_pool, meme, dflow_prog] {
            msg_df2.extend_from_slice(k.as_ref());
        }
        msg_df2.extend_from_slice(&[0u8; 32]);
        msg_df2.push(1);
        msg_df2.push(3);
        msg_df2.push(2);
        msg_df2.extend_from_slice(&[0, 1]);
        msg_df2.extend_from_slice(&[0xa3, 0x01]);
        msg_df2.extend_from_slice(&df_data);
        msg_df2.push(0);
        assert!(
            decode_client_swaps_option_b_with_alts_and_store(&msg_df2, &uni, &wsol, &usdc, &[], None).is_none(),
            "DFlow non-0x52/0x53 must fail closed"
        );

        // 3. `parse_jup6_route_plan` exact checks on CASE6 tail, variable-length variants, DynamicV1/V2 & unknown.
        let case6_plan: &[u8] = &[
            0x03, 0x00, 0x00, 0x00,
            0xae, 0x01, 0x10, 0x27, 0x00, 0x01, // Archer (174), side=1, bps=10000, 0->1
            0xcd, 0x00, 0x10, 0x27, 0x01, 0x02, // BisonFiMarketBackedV3 (205), a_to_b=0, bps=10000, 1->2
            0xc1, 0x00, 0x10, 0x27, 0x02, 0x03, // PumpSwapBuyV4 (193), close=0, bps=10000, 2->3
        ];
        let steps6 = parse_jup6_route_plan(case6_plan, true).expect("CASE6 route_plan must parse");
        assert_eq!(steps6.len(), 3);
        assert_eq!(steps6[0].dex, None);
        assert_eq!(steps6[1].dex, None);
        assert_eq!(steps6[2].dex, Some(ExecutableDex::PumpSwap));
        assert_eq!(steps6[2].dir_hint, Some(Jup6DirHint::PumpBuyQuoteToBase));
        assert_eq!(steps6[2].bps, 10_000);

        // Variable-length WhirlpoolSwapV2 (47) + MeteoraDlmmSwapV2 (75)
        let var_plan: &[u8] = &[
            0x02, 0x00, 0x00, 0x00,
            47, 1, 1, 0x01, 0x00, 0x00, 0x00, 6, 2, 0x10, 0x27, 0, 1, // WhirlpoolSwapV2(a_to_b=true, 1 slice)
            75, 0x01, 0x00, 0x00, 0x00, 0, 1, 0x10, 0x27, 1, 2,       // MeteoraDlmmSwapV2(1 slice)
        ];
        let steps_var = parse_jup6_route_plan(var_plan, true).expect("variable-length variants must parse");
        assert_eq!(steps_var.len(), 2);
        assert_eq!(steps_var[0].dex, Some(ExecutableDex::OrcaWhirlpool));
        assert_eq!(steps_var[0].dir_hint, Some(Jup6DirHint::WhirlpoolAToB(true)));
        assert_eq!(steps_var[1].dex, None);

        // P1b #7 DynamicV2 (0x92 = 146) must fail closed.
        let p1b7_plan: &[u8] = &[
            0x02, 0x00, 0x00, 0x00, 0xa1, 0x01, 0x01, 0x00, 0x00, 0x00, 0xe2, 0x20, 0x00, 0x02,
            0x92, 0x03, 0x00, 0x00, 0x00, 0x1a, 0x01, 0x2e, 0x06, 0x00, 0x00, 0x17, 0xd0, 0x6b,
            0xdf, 0xea, 0xb6, 0x12, 0xab, 0x14, 0xe9, 0x00, 0x00, 0x00, 0x0c, 0x00, 0x04, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x03, 0x00, 0x00, 0x00, 0x00, 0x0c, 0x04, 0x2e, 0x06, 0x00, 0x02,
        ];
        assert!(parse_jup6_route_plan(p1b7_plan, true).is_none());
        // DynamicV1 (111) & unknown variant (250) must fail closed.
        assert!(parse_jup6_route_plan(&[1, 0, 0, 0, 111, 0, 0x10, 0x27, 0, 1], true).is_none());
        assert!(parse_jup6_route_plan(&[1, 0, 0, 0, 250, 0x10, 0x27, 0, 1], true).is_none());

        // 4. Synthetic JUP6 RouteV2 with only Archer (174) + unused RaydiumV4 pool in accounts -> None!
        let mut jup_data = Vec::new();
        jup_data.extend_from_slice(&JUP6_ROUTE_V2_DISC);
        jup_data.extend_from_slice(&1_000_000u64.to_le_bytes());
        jup_data.extend_from_slice(&1_000_000u64.to_le_bytes());
        jup_data.extend_from_slice(&50u16.to_le_bytes());
        jup_data.extend_from_slice(&0u16.to_le_bytes());
        jup_data.extend_from_slice(&0u16.to_le_bytes());
        jup_data.extend_from_slice(&[1, 0, 0, 0, 174, 1, 0x10, 0x27, 0, 1]);
        let r_pool = Pubkey::new_unique();
        uni.pools.push(mk_meta(r_pool, ExecutableDex::RaydiumV4, v4_prog, meme, usdc));
        uni.pool_index_by_pk.insert(r_pool, 3);
        let mut msg_j = vec![0x80, 1, 0, 2, 11];
        for k in [payer, r_pool, payer, usdt, usdc, payer, payer, payer, payer, payer, jup_prog] {
            msg_j.extend_from_slice(k.as_ref());
        }
        msg_j.extend_from_slice(&[0u8; 32]);
        msg_j.push(1);
        msg_j.push(10);
        msg_j.push(10);
        msg_j.extend_from_slice(&[0, 1, 2, 3, 4, 5, 6, 7, 8, 9]);
        msg_j.push(jup_data.len() as u8);
        msg_j.extend_from_slice(&jup_data);
        msg_j.push(0);
        assert!(
            decode_client_swaps_option_b_with_alts_and_store(&msg_j, &uni, &wsol, &usdc, &[], None).is_none(),
            "JUP6 RouteV2 with only Archer in route_plan must NOT decode unused RaydiumV4"
        );
    }

    #[test]
    fn deterministic_10000_mutation_fuzz_client_tx_decoder_never_panics() {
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
        let uni = PoolUniverse::from_curated_pools(
            1,
            100,
            vec![meta],
            wsol,
            usdc,
            DEFAULT_CALIBRATED_REBATE_BPS,
        );
        let store = AccountStore::new();
        let alts = [AddressLookupTableAccount {
            key: Pubkey::new_from_array([9u8; 32]),
            addresses: vec![wsol, usdc, meme, pool_pk],
        }];

        // Reject invalid SIMD-0385 config mask & n_addr > 64 directly
        let mut bad_v1 = vec![0x81u8, 1, 0, 0];
        bad_v1.extend_from_slice(&0x20u32.to_le_bytes()); // invalid high bit
        bad_v1.extend_from_slice(&[0u8; 32]);
        bad_v1.push(0); // n_ixs
        bad_v1.push(1); // n_addr
        bad_v1.extend_from_slice(&[1u8; 32]);
        bad_v1.extend_from_slice(&[0u8; 64]);
        assert!(decode_client_swaps_option_b_with_alts_and_store(
            &bad_v1,
            &uni,
            &wsol,
            &usdc,
            &alts,
            Some(&store),
        )
        .is_none());

        let mut rng: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut next = || -> u64 {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            rng
        };
        for iter in 0..10_000usize {
            let len = (next() as usize) % 256;
            let mut buf: Vec<u8> = (0..len).map(|_| (next() & 0xFF) as u8).collect();
            if iter % 3 == 0 && !buf.is_empty() {
                buf[0] = 0x81; // stress v1 SIMD-0385 path
            } else if iter % 3 == 1 && buf.len() > 65 {
                buf[0] = 1;
                buf[65] = 0x80; // stress v0 path
            }
            let _ = decode_client_swaps_option_b_with_alts_and_store(
                &buf,
                &uni,
                &wsol,
                &usdc,
                &alts,
                Some(&store),
            );
        }
    }

    #[test]
    fn canary2_jup6_tx10_dag_split_propagation_prevents_2x_victim_amplification() {
        // Exact 184-byte Mainnet `shared_accounts_route_v2_with_attestation` payload from Canary #2
        // slot 486265537 tx[10] (`5Yhz8M9v...`):
        //   200 USDC -> split 49.99% HumidiFi (in=0->1) -> 100% of idx 1 on RaydiumClmm 3RA4PDZA (in=1->3)
        //            -> split 50.01% MeteoraDlmm (in=0->3)
        let hex_str = "252ef97ec9a238ca0b00c2eb0b0000000010c5a3ddf5000000c2031400000003000000e30100000001000000bbd2fb1c0000000050006c93cc369585867602dd96192d3611f61de496aede87abcd51e463fdd95f03a48374fc47d8ca63fc5800871300011a102701032689130003015fd3fb1c00000000008cfe03b4b60e93bb33d360095de43be7a3fae21cd0396f4afa096b3cd6142bc5710a4d9fcda40e7193c0f0a24490cf3cc3be6edbc2cef45e52fd24f9b71902ea";
        let data: Vec<u8> = (0..hex_str.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex_str[i..i + 2], 16).unwrap())
            .collect();
        assert_eq!(data.len(), 184);
        let plan_bytes = &data[31..data.len() - 74];
        let steps = parse_jup6_route_plan(plan_bytes, true).expect("parse live tx[10] route_plan");
        assert_eq!(steps.len(), 3);
        assert_eq!(steps[0].bps, 4999);
        assert_eq!((steps[0].input_index, steps[0].output_index), (0, 1));
        assert_eq!(steps[1].dex, Some(ExecutableDex::RaydiumClmm));
        assert_eq!(steps[1].bps, 10_000);
        assert_eq!((steps[1].input_index, steps[1].output_index), (1, 3));
        assert_eq!(steps[2].bps, 5001);
        assert_eq!((steps[2].input_index, steps[2].output_index), (0, 3));

        // DAG flow propagation must scale Step 1 from local 10_000 bps -> effective 4_999 bps!
        let (eff, flow) = compute_jup6_effective_bps(&steps).expect("dag flow");
        assert_eq!(eff[0], 4999);
        assert_eq!(eff[1], 4999, "2nd hop after 49.99% split must NOT amplify to 10000 bps");
        assert_eq!(eff[2], 5001);
        assert_eq!(flow[1], 4999);
        assert_eq!(flow[3], 10_000);

        // Verify decode_jup6_ix on a universe with a WSOL/USDC spot pool (1 SOL = $60 -> 100 USDC = 1.666 SOL)
        // produces ~1.666 WSOL (NOT ~3.333 WSOL!) for the RaydiumClmm watched pool.
        let wsol = Pubkey::from_str_const("So11111111111111111111111111111111111111112");
        let usdc = Pubkey::from_str_const("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v");
        let meme = Pubkey::from_str_const("7JA5eZdCzztSfQbJvS8aVVxMFfd81Rs9VvwnocV1mKHu");
        let spl = Pubkey::from_str_const("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
        let clmm_pool = Pubkey::from_str_const("3RA4PDZAZ49nm6hdDCnCTrnECqQD93ny8oHP4T1CSTcR");
        let hub_pool = Pubkey::new_from_array([0x41; 32]);
        let hub_va = Pubkey::new_from_array([0x42; 32]);
        let hub_vb = Pubkey::new_from_array([0x43; 32]);
        let clmm_va = Pubkey::new_from_array([0x44; 32]);
        let clmm_vb = Pubkey::new_from_array([0x45; 32]);

        let v4_prog = Pubkey::from_str_const("675kPX9MHTjS2zt1qfr1NYHuzeLXfQM9H24wFSUt1Mp8");
        let uni = PoolUniverse::from_curated_pools(
            1,
            486_265_537,
            vec![
                CuratedPoolMeta {
                    pool_pk: hub_pool,
                    pool_b58: hub_pool.to_string(),
                    dex: ExecutableDex::RaydiumV4,
                    program_id: v4_prog,
                    token_a_mint: wsol,
                    token_b_mint: usdc,
                    token_a_program: spl,
                    token_b_program: spl,
                    decimals_a: 9,
                    decimals_b: 6,
                    vault_a: Some(hub_va),
                    vault_b: Some(hub_vb),
                    amm_config: None,
                    prewarmed_arrays: vec![],
                    base_fee_ppm: 100,
                    empirical_leg_cu_p99: 36_000,
                    mev_score_scaled: 1_000_000,
                },
                CuratedPoolMeta {
                    pool_pk: clmm_pool,
                    pool_b58: clmm_pool.to_string(),
                    dex: ExecutableDex::RaydiumClmm,
                    program_id: Pubkey::from_str_const("CAMMCzo5YL8w4VFF8KVHrK22GGUsp5VTaW7grrKgrWqK"),
                    token_a_mint: wsol,
                    token_b_mint: meme,
                    token_a_program: spl,
                    token_b_program: spl,
                    decimals_a: 9,
                    decimals_b: 6,
                    vault_a: Some(clmm_va),
                    vault_b: Some(clmm_vb),
                    amm_config: None,
                    prewarmed_arrays: vec![],
                    base_fee_ppm: 2500,
                    empirical_leg_cu_p99: 55_000,
                    mev_score_scaled: 900_000,
                },
            ],
            wsol,
            usdc,
            DEFAULT_CALIBRATED_REBATE_BPS,
        );
        // Seed hub WSOL/USDC V4 bridge pool at $60/SOL (1000 WSOL = 60,000 USDC -> 100 USDC = 1.6666 WSOL).
        let mut store = AccountStore::new();
        let mut v4_raw = vec![0u8; 752];
        v4_raw[0..8].copy_from_slice(&1u64.to_le_bytes());
        v4_raw[176..184].copy_from_slice(&1u64.to_le_bytes());
        v4_raw[184..192].copy_from_slice(&10_000u64.to_le_bytes());
        v4_raw[336..368].copy_from_slice(hub_va.as_ref());
        v4_raw[368..400].copy_from_slice(hub_vb.as_ref());
        v4_raw[400..432].copy_from_slice(wsol.as_ref());
        v4_raw[432..464].copy_from_slice(usdc.as_ref());
        for pk in [hub_pool, hub_va, hub_vb] {
            store.track(pk.to_bytes());
        }
        store.upsert(hub_pool.to_bytes(), 486_265_537, &v4_raw);
        let make_tok = |amt: u64| {
            let mut b = vec![0u8; 165];
            b[64..72].copy_from_slice(&amt.to_le_bytes());
            b[108] = 1; // AccountState::Initialized
            b
        };
        store.upsert(hub_va.to_bytes(), 486_265_537, &make_tok(1_000_000_000_000));
        store.upsert(hub_vb.to_bytes(), 486_265_537, &make_tok(60_000_000_000));
        store.advance_watermark(486_265_537);

        // Account keys for JUP6_SHARED_ROUTE_V2_ATT_DISC: idx 6 = src_mint (USDC), idx 7 = dst_mint (meme), idx 12 = clmm_pool.
        let mut keys = vec![Pubkey::new_unique(); 14];
        keys[6] = usdc;
        keys[7] = meme;
        keys[12] = clmm_pool;
        let acct_indices: Vec<u8> = (0u8..14u8).collect();
        let decoded = decode_jupiter_v6_ix(
            &acct_indices,
            &data,
            &|i| keys.get(i).copied(),
            &uni,
            &wsol,
            &usdc,
            &[],
            Some(&store),
        )
        .expect("decode live tx[10]");
        assert_eq!(decoded.pool_id, 1);
        assert!(decoded.client_a_to_b);
        assert_eq!(decoded.min_out_raw, 0, "split leg must keep min_out=0");
        // Expected ~1.6663 WSOL (99.98 USDC / 60), strictly < 1.8 WSOL (old buggy code produced ~3.33 WSOL!).
        assert!(
            decoded.amount_in_raw >= 1_600_000_000 && decoded.amount_in_raw <= 1_750_000_000,
            "expected ~1.666 WSOL for 49.99% split of 200 USDC, got {}",
            decoded.amount_in_raw
        );
    }

    #[test]
    fn jup6_same_dex_with_hub_bridge_decodes_unambiguously_and_fails_closed_otherwise() {
        let wsol = Pubkey::from_str_const("So11111111111111111111111111111111111111112");
        let usdc = Pubkey::from_str_const("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v");
        let meme = Pubkey::new_unique();
        let spl = Pubkey::from_str_const("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
        let orca_prog = Pubkey::from_str_const("whirLbMiicVdio4qvUfM5KAg6Ct8VwpYzGff3uctyCc");

        let hub_pool = Pubkey::new_unique();
        let hub_va = Pubkey::new_unique();
        let hub_vb = Pubkey::new_unique();
        let meme_pool = Pubkey::new_unique();
        let meme_va = Pubkey::new_unique();
        let meme_vb = Pubkey::new_unique();

        let uni = PoolUniverse::from_curated_pools(
            1,
            100,
            vec![
                CuratedPoolMeta {
                    pool_pk: hub_pool,
                    pool_b58: hub_pool.to_string(),
                    dex: ExecutableDex::OrcaWhirlpool,
                    program_id: orca_prog,
                    token_a_mint: wsol,
                    token_b_mint: usdc,
                    token_a_program: spl,
                    token_b_program: spl,
                    decimals_a: 9,
                    decimals_b: 6,
                    vault_a: Some(hub_va),
                    vault_b: Some(hub_vb),
                    amm_config: None,
                    prewarmed_arrays: vec![],
                    base_fee_ppm: 400,
                    empirical_leg_cu_p99: 60_000,
                    mev_score_scaled: 1_000_000,
                },
                CuratedPoolMeta {
                    pool_pk: meme_pool,
                    pool_b58: meme_pool.to_string(),
                    dex: ExecutableDex::OrcaWhirlpool,
                    program_id: orca_prog,
                    token_a_mint: wsol,
                    token_b_mint: meme,
                    token_a_program: spl,
                    token_b_program: spl,
                    decimals_a: 9,
                    decimals_b: 6,
                    vault_a: Some(meme_va),
                    vault_b: Some(meme_vb),
                    amm_config: None,
                    prewarmed_arrays: vec![],
                    base_fee_ppm: 2_500,
                    empirical_leg_cu_p99: 60_000,
                    mev_score_scaled: 900_000,
                },
            ],
            wsol,
            usdc,
            DEFAULT_CALIBRATED_REBATE_BPS,
        );

        // Build JUP6_ROUTE_V2 ix: 2 serial Orca WhirlpoolV2 steps (`variant = 47`, `a_to_b`, `remaining_accounts_info = None`):
        // Step 0: `input=0 -> output=1`, `bps=10_000`; Step 1: `input=1 -> output=2`, `bps=10_000`.
        let build_route_v2 = |in_amt: u64, out_amt: u64, step0_a2b: u8, step1_a2b: u8, s0_in: u8, s0_out: u8, s1_in: u8, s1_out: u8| {
            let mut d = Vec::new();
            d.extend_from_slice(&JUP6_ROUTE_V2_DISC);
            d.extend_from_slice(&in_amt.to_le_bytes());
            d.extend_from_slice(&out_amt.to_le_bytes());
            d.extend_from_slice(&50u16.to_le_bytes());
            d.extend_from_slice(&0u16.to_le_bytes());
            d.extend_from_slice(&0u16.to_le_bytes());
            // Vec<RoutePlanStepV2> len = 2
            d.extend_from_slice(&2u32.to_le_bytes());
            // Step 0: WhirlpoolSwapV2 (variant 47) + a_to_b(1) + remaining_accounts_info(Option::None = 0)
            d.extend_from_slice(&[47, step0_a2b, 0]);
            d.extend_from_slice(&10_000u16.to_le_bytes());
            d.push(s0_in);
            d.push(s0_out);
            // Step 1: WhirlpoolSwapV2 (variant 47)
            d.extend_from_slice(&[47, step1_a2b, 0]);
            d.extend_from_slice(&10_000u16.to_le_bytes());
            d.push(s1_in);
            d.push(s1_out);
            d
        };

        // Case A: `MEME -> WSOL (meme_pool, !a_to_b) -> USDC (hub_pool, a_to_b)` on Orca+Orca!
        let data_a = build_route_v2(50_000_000, 100_000_000, 0, 1, 0, 1, 1, 2);
        let mut keys_a = vec![Pubkey::new_unique(); 12];
        keys_a[3] = meme;
        keys_a[4] = usdc;
        keys_a[10] = meme_pool;
        keys_a[11] = hub_pool;
        let idx_a: Vec<u8> = (0u8..12u8).collect();
        let dec_a = decode_jupiter_v6_ix(
            &idx_a,
            &data_a,
            &|i| keys_a.get(i).copied(),
            &uni,
            &wsol,
            &usdc,
            &[],
            None,
        )
        .expect("MEME->WSOL->USDC Orca+Orca with hub bridge must decode");
        assert_eq!(dec_a.pool_id, 1);
        assert!(!dec_a.client_a_to_b);
        assert_eq!(dec_a.amount_in_raw, 50_000_000);

        // Negative 1: Missing curated hub_pool in accounts -> MUST fail closed (`None`).
        let mut keys_no_bridge = keys_a.clone();
        keys_no_bridge[11] = Pubkey::new_unique();
        assert!(
            decode_jupiter_v6_ix(
                &idx_a,
                &data_a,
                &|i| keys_no_bridge.get(i).copied(),
                &uni,
                &wsol,
                &usdc,
                &[],
                None,
            )
            .is_none(),
            "2 same-DEX steps without curated hub bridge in accounts must fail closed"
        );

        // Negative 2: Parallel same-DEX split (`0 -> 1` and `0 -> 1`) -> MUST fail closed (`None`).
        let data_par = build_route_v2(50_000_000, 100_000_000, 0, 0, 0, 1, 0, 1);
        assert!(
            decode_jupiter_v6_ix(
                &idx_a,
                &data_par,
                &|i| keys_a.get(i).copied(),
                &uni,
                &wsol,
                &usdc,
                &[],
                None,
            )
            .is_none(),
            "parallel same-DEX split must fail closed"
        );

        // Case B: `USDC -> WSOL (hub_pool, !a_to_b) -> MEME (meme_pool, a_to_b)` on Orca+Orca!
        // Seed a V4 WSOL/USDC bridge pool in `AccountStore` for `resolve_last_hop_wsol_input` FX quote
        // while `hub_pool` (Orca) sits in `acct_indices` as the curated same-DEX bridge.
        let v4_fx_pool = Pubkey::new_unique();
        let v4_fx_va = Pubkey::new_unique();
        let v4_fx_vb = Pubkey::new_unique();
        let uni_b = PoolUniverse::from_curated_pools(
            1,
            100,
            vec![
                CuratedPoolMeta {
                    pool_pk: v4_fx_pool,
                    pool_b58: v4_fx_pool.to_string(),
                    dex: ExecutableDex::RaydiumV4,
                    program_id: Pubkey::from_str_const("675kPX9MHTjS2zt1qfr1NYHuzeLXfQM9H24wFSUt1Mp8"),
                    token_a_mint: wsol,
                    token_b_mint: usdc,
                    token_a_program: spl,
                    token_b_program: spl,
                    decimals_a: 9,
                    decimals_b: 6,
                    vault_a: Some(v4_fx_va),
                    vault_b: Some(v4_fx_vb),
                    amm_config: None,
                    prewarmed_arrays: vec![],
                    base_fee_ppm: 100,
                    empirical_leg_cu_p99: 36_000,
                    mev_score_scaled: 1_000_000,
                },
                CuratedPoolMeta {
                    pool_pk: hub_pool,
                    pool_b58: hub_pool.to_string(),
                    dex: ExecutableDex::OrcaWhirlpool,
                    program_id: orca_prog,
                    token_a_mint: wsol,
                    token_b_mint: usdc,
                    token_a_program: spl,
                    token_b_program: spl,
                    decimals_a: 9,
                    decimals_b: 6,
                    vault_a: Some(hub_va),
                    vault_b: Some(hub_vb),
                    amm_config: None,
                    prewarmed_arrays: vec![],
                    base_fee_ppm: 400,
                    empirical_leg_cu_p99: 60_000,
                    mev_score_scaled: 950_000,
                },
                CuratedPoolMeta {
                    pool_pk: meme_pool,
                    pool_b58: meme_pool.to_string(),
                    dex: ExecutableDex::OrcaWhirlpool,
                    program_id: orca_prog,
                    token_a_mint: wsol,
                    token_b_mint: meme,
                    token_a_program: spl,
                    token_b_program: spl,
                    decimals_a: 9,
                    decimals_b: 6,
                    vault_a: Some(meme_va),
                    vault_b: Some(meme_vb),
                    amm_config: None,
                    prewarmed_arrays: vec![],
                    base_fee_ppm: 2_500,
                    empirical_leg_cu_p99: 60_000,
                    mev_score_scaled: 900_000,
                },
            ],
            wsol,
            usdc,
            DEFAULT_CALIBRATED_REBATE_BPS,
        );
        let mut store_b = AccountStore::new();
        let mut v4_raw = vec![0u8; 752];
        v4_raw[0..8].copy_from_slice(&1u64.to_le_bytes());
        v4_raw[176..184].copy_from_slice(&1u64.to_le_bytes());
        v4_raw[184..192].copy_from_slice(&10_000u64.to_le_bytes());
        v4_raw[336..368].copy_from_slice(v4_fx_va.as_ref());
        v4_raw[368..400].copy_from_slice(v4_fx_vb.as_ref());
        v4_raw[400..432].copy_from_slice(wsol.as_ref());
        v4_raw[432..464].copy_from_slice(usdc.as_ref());
        for pk in [v4_fx_pool, v4_fx_va, v4_fx_vb] {
            store_b.track(pk.to_bytes());
        }
        store_b.upsert(v4_fx_pool.to_bytes(), 100, &v4_raw);
        let mk_tok = |amt: u64| {
            let mut b = vec![0u8; 165];
            b[64..72].copy_from_slice(&amt.to_le_bytes());
            b[108] = 1;
            b
        };
        store_b.upsert(v4_fx_va.to_bytes(), 100, &mk_tok(1_000_000_000_000));
        store_b.upsert(v4_fx_vb.to_bytes(), 100, &mk_tok(100_000_000_000)); // $100/SOL
        store_b.advance_watermark(100);

        let data_b = build_route_v2(100_000_000, 50_000_000, 0, 1, 0, 1, 1, 2);
        let mut keys_b = vec![Pubkey::new_unique(); 12];
        keys_b[3] = usdc;
        keys_b[4] = meme;
        keys_b[10] = hub_pool;
        keys_b[11] = meme_pool;
        let dec_b = decode_jupiter_v6_ix(
            &idx_a,
            &data_b,
            &|i| keys_b.get(i).copied(),
            &uni_b,
            &wsol,
            &usdc,
            &[],
            Some(&store_b),
        )
        .expect("USDC->WSOL->MEME Orca+Orca with hub bridge must decode");
        assert_eq!(dec_b.pool_id, 2);
        assert!(dec_b.client_a_to_b);
        assert!(
            (950_000_000..=1_050_000_000).contains(&dec_b.amount_in_raw),
            "expected ~1.0 WSOL for 100 USDC @ $100/SOL, got {}",
            dec_b.amount_in_raw
        );

        // Negative 3: Non-chained 3-hop (`USDC -> WSOL [Orca bridge 0->1] -> BONK [Raydium 1->2] -> MEME [untracked Orca 2->3]`)
        // with an unused 0-bps Orca step injecting `meme_pool` into accounts -> MUST fail closed (`None`)!
        let mut data_adv_3hop = Vec::new();
        data_adv_3hop.extend_from_slice(&JUP6_ROUTE_V2_DISC);
        data_adv_3hop.extend_from_slice(&100_000_000u64.to_le_bytes());
        data_adv_3hop.extend_from_slice(&50_000_000u64.to_le_bytes());
        data_adv_3hop.extend_from_slice(&50u16.to_le_bytes());
        data_adv_3hop.extend_from_slice(&0u16.to_le_bytes());
        data_adv_3hop.extend_from_slice(&0u16.to_le_bytes());
        data_adv_3hop.extend_from_slice(&4u32.to_le_bytes());
        // Step 0: Orca bridge USDC->WSOL (0->1, 100%)
        data_adv_3hop.extend_from_slice(&[47, 0, 0]);
        data_adv_3hop.extend_from_slice(&10_000u16.to_le_bytes());
        data_adv_3hop.extend_from_slice(&[0, 1]);
        // Step 1: Raydium V4 (variant 1) WSOL->BONK (1->2, 100%)
        data_adv_3hop.push(1);
        data_adv_3hop.extend_from_slice(&10_000u16.to_le_bytes());
        data_adv_3hop.extend_from_slice(&[1, 2]);
        // Step 2: Untracked Orca BONK->MEME (2->3, 100%)
        data_adv_3hop.extend_from_slice(&[47, 1, 0]);
        data_adv_3hop.extend_from_slice(&10_000u16.to_le_bytes());
        data_adv_3hop.extend_from_slice(&[2, 3]);
        // Step 3: 0-bps Orca step touching curated `meme_pool` (1->3, 0%)
        data_adv_3hop.extend_from_slice(&[47, 1, 0]);
        data_adv_3hop.extend_from_slice(&0u16.to_le_bytes());
        data_adv_3hop.extend_from_slice(&[1, 3]);
        assert!(
            decode_jupiter_v6_ix(
                &idx_a,
                &data_adv_3hop,
                &|i| keys_b.get(i).copied(),
                &uni_b,
                &wsol,
                &usdc,
                &[],
                Some(&store_b),
            )
            .is_none(),
            "non-chained 3-hop or 0-bps same-DEX route must fail closed"
        );

        // Negative 4: Contradictory WhirlpoolAToB direction on the hub-bridge step -> MUST fail closed (`None`)!
        let data_bad_bridge_dir = build_route_v2(50_000_000, 100_000_000, 0, 0, 0, 1, 1, 2);
        assert!(
            decode_jupiter_v6_ix(
                &idx_a,
                &data_bad_bridge_dir,
                &|i| keys_a.get(i).copied(),
                &uni,
                &wsol,
                &usdc,
                &[],
                None,
            )
            .is_none(),
            "hub-bridge WhirlpoolAToB direction mismatch must fail closed"
        );
    }

}
