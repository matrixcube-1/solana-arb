//! Zero-copy Pre-Block Client Swap Decoder & Stack-Local Virtual Post-Swap State Simulator.
//!
//! Parses Legacy & V0 pre-block client transactions (including V0 `address_table_lookups`),
//! enforces strict fail-closed direction proofs (zero guessing!), skips `WSOL/USDC` bridge
//! hops on multi-leg client routes, and computes stack-local post-swap state with zero floats.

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
    if raw_bytes.first() == Some(&0x81) {
        return decode_tx_v1_simd0385(raw_bytes, universe, wsol_mint, usdc_mint, store_opt);
    }
    decode_as_message(
        raw_bytes,
        universe,
        wsol_mint,
        usdc_mint,
        known_alts,
        store_opt,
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
        )
    })
}

fn decode_tx_v1_simd0385(
    raw_bytes: &[u8],
    universe: &PoolUniverse,
    wsol_mint: &Pubkey,
    usdc_mint: &Pubkey,
    store_opt: Option<&AccountStore>,
) -> Option<DecodedClientSwap> {
    if raw_bytes.first() != Some(&0x81) {
        return None;
    }
    let num_req = usize::from(*raw_bytes.get(1)?);
    if num_req == 0 || num_req > 20 {
        return None;
    }
    let mask = u32::from_le_bytes(raw_bytes.get(4..8)?.try_into().ok()?);
    let n_ixs = usize::from(*raw_bytes.get(40)?);
    let n_addr = usize::from(*raw_bytes.get(41)?);
    if n_addr == 0 || num_req > n_addr || n_ixs > 64 {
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

    scan_wire_ixs_for_client_swap(
        &wire_ixs,
        &resolve_key_at,
        universe,
        wsol_mint,
        usdc_mint,
        store_opt,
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

fn scan_wire_ixs_for_client_swap<F>(
    wire_ixs: &[WireIx<'_>],
    resolve_key_at: &F,
    universe: &PoolUniverse,
    wsol_mint: &Pubkey,
    usdc_mint: &Pubkey,
    store_opt: Option<&AccountStore>,
) -> Option<DecodedClientSwap>
where
    F: Fn(usize) -> Option<Pubkey>,
{
    let fee_payer_opt = resolve_key_at(0).filter(|pk| *pk != COLD_CLIENT_ALT_SENTINEL);
    let ephemeral_mints =
        collect_ephemeral_token_account_mints(wire_ixs, resolve_key_at, wsol_mint);
    let mut matched: Option<DecodedClientSwap> = None;
    let mut hub_matched: Option<DecodedClientSwap> = None;
    let mut hub_count: usize = 0;

    for wix in wire_ixs {
        let prog_pk = resolve_key_at(wix.prog_idx)?;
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
                return None;
            }
            continue;
        };
        let meta = universe.pools.get(usize::from(pool_id))?;
        let a_is_hub = &meta.token_a_mint == wsol_mint || &meta.token_a_mint == usdc_mint;
        let b_is_hub = &meta.token_b_mint == wsol_mint || &meta.token_b_mint == usdc_mint;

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
                return None;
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
        if matched.is_some() {
            // Multi-leg / competitor atomic arb TX: fail closed instead of half-simulating leg 1!
            return None;
        }
        let non_hub_mint = if !a_is_hub {
            meta.token_a_mint
        } else {
            meta.token_b_mint
        };
        matched = Some(DecodedClientSwap {
            pool_id,
            non_hub_mint,
            amount_in_raw,
            min_out_raw,
            sqrt_price_limit_x64,
            client_a_to_b,
        });
    }
    if matched.is_some() && hub_count > 0 {
        return None;
    }
    matched.or(if hub_count == 1 { hub_matched } else { None })
}

struct WireIx<'a> {
    prog_idx: usize,
    acct_indices: &'a [u8],
    ix_data: &'a [u8],
}

fn decode_as_message(
    msg: &[u8],
    universe: &PoolUniverse,
    wsol_mint: &Pubkey,
    usdc_mint: &Pubkey,
    known_alts: &[AddressLookupTableAccount],
    store_opt: Option<&AccountStore>,
) -> Option<DecodedClientSwap> {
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
    let _ro_s = usize::from(*msg.get(c + 1)?);
    let _ro_u = usize::from(*msg.get(c + 2)?);
    c += 3;

    let num_static_keys = read_compact_u16(msg, &mut c)?;
    if num_static_keys == 0 || num_static_keys > 128 || num_req > num_static_keys {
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
            let matched_alt = known_alts.iter().find(|a| a.key == tbl_pk);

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

    scan_wire_ixs_for_client_swap(&wire_ixs, &resolve_key_at, universe, wsol_mint, usdc_mint, store_opt)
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
    mut on_key: F,
) where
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
        let Some(alt_acc) = alts.iter().find(|a| a.key == tbl_pk) else {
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
}
