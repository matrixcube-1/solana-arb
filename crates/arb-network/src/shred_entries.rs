//! Minimal bincode walk over a shredstream `Entry.entries` payload —
//! a serialized `Vec<solana_entry::entry::Entry>`. We only extract each
//! transaction's *static account keys*: those are enough to decide
//! whether a pre-block tx touches a tracked pool/vault/program without
//! pulling in `solana-ledger`/`solana-entry` (hundreds of crates).
//!
//! Wire layout (serde/bincode, little-endian):
//!   Vec<Entry>            u64 count
//!   Entry                 num_hashes u64, hash [u8;32],
//!                         transactions Vec<VersionedTransaction>
//!   VersionedTransaction  signatures Vec<[u8;64]>, message enum u32
//!   Message (legacy v0)   header 3B, account_keys Vec<[u8;32]>,
//!                         recent_blockhash 32B,
//!                         instructions Vec<CompiledIx>
//!   Message (v0=enum 1)   same + address_table_lookups Vec<…>
//!   CompiledIx            program_id_index u8, accounts Vec<u8>, data Vec<u8>

/// One decoded transaction: its static account keys (ATL-resolved keys
/// are skipped — they're only reachable via the pool's own tables).
pub type TxAccountKeys = Vec<[u8; 32]>;

/// Set of 32-byte account keys a shred tx is matched against — either
/// the static DEX program filter or the hot-loop-refreshed set of
/// tracked pool/vault addresses.
pub type AccountFilter = std::collections::HashSet<[u8; 32]>;

/// Decode a base58 Solana address into raw 32 bytes. `None` for
/// anything that isn't exactly a 32-byte pubkey.
pub fn account_from_base58(s: &str) -> Option<[u8; 32]> {
    bs58::decode(s).into_vec().ok()?.try_into().ok()
}

/// Static filter of the DEX program IDs our parsers handle — a shred
/// tx touching one of these *may* move a tracked pool (every pool
/// mutation goes through its program). Pool-level precision comes from
/// the shared watch set the hot loop keeps updated.
pub fn dex_program_filter() -> AccountFilter {
    [
        arb_dex_parsers::RAYDIUM_V4_PROGRAM,
        arb_dex_parsers::RAYDIUM_CLMM_PROGRAM,
        arb_dex_parsers::RAYDIUM_CPMM_PROGRAM,
        arb_dex_parsers::ORCA_WHIRLPOOL_PROGRAM,
        arb_dex_parsers::METEORA_DLMM_PROGRAM,
        arb_dex_parsers::METEORA_POOLS_PROGRAM,
        arb_dex_parsers::PUMPSWAP_PROGRAM,
    ]
    .iter()
    .filter_map(|s| account_from_base58(s))
    .collect()
}

/// True when any of the transaction's static account keys is in `filter`.
pub fn tx_touches(keys: &[[u8; 32]], filter: &AccountFilter) -> bool {
    keys.iter().any(|k| filter.contains(k))
}

struct Cursor<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let end = self.pos.checked_add(n)?;
        let s = self.buf.get(self.pos..end)?;
        self.pos = end;
        Some(s)
    }
    fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }
    fn u8(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }
    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    /// Skip a `Vec<u8>`-style field: u64 len + bytes.
    fn skip_bytes_vec(&mut self) -> Option<()> {
        let n = self.u64()? as usize;
        self.take(n).map(|_| ())
    }
    /// Skip `n` bytes; returns None past end.
    fn skip(&mut self, n: usize) -> Option<()> {
        self.take(n).map(|_| ())
    }
}

/// Decode every transaction's static account keys from an `entries`
/// payload. Returns `None` on malformed input; an empty Vec on a
/// well-formed empty entry list.
pub fn decode_tx_account_keys(entries: &[u8]) -> Option<Vec<TxAccountKeys>> {
    let mut c = Cursor { buf: entries, pos: 0 };
    let n_entries = c.u64()? as usize;
    let mut out = Vec::new();
    for _ in 0..n_entries {
        c.skip(8 + 32)?; // num_hashes + hash
        let n_txs = c.u64()? as usize;
        for _ in 0..n_txs {
            let n_sigs = c.u64()? as usize;
            c.skip(n_sigs.checked_mul(64)?)?;
            let variant = c.u32()?;
            // header (3B) + account_keys Vec<Pubkey>
            c.skip(3)?;
            let n_keys = c.u64()? as usize;
            let mut keys = Vec::with_capacity(n_keys);
            for _ in 0..n_keys {
                let k: [u8; 32] = c.take(32)?.try_into().ok()?;
                keys.push(k);
            }
            out.push(keys);
            // recent_blockhash + instructions Vec<CompiledIx>
            c.skip(32)?;
            let n_ixs = c.u64()? as usize;
            for _ in 0..n_ixs {
                c.u8()?; // program_id_index
                c.skip_bytes_vec()?; // accounts
                c.skip_bytes_vec()?; // data
            }
            if variant == 1 {
                // v0: address_table_lookups Vec<MessageAddressTableLookup>
                let n_lookups = c.u64()? as usize;
                for _ in 0..n_lookups {
                    c.skip(32)?; // lookup table account_key
                    c.skip_bytes_vec()?; // writable_indexes
                    c.skip_bytes_vec()?; // readonly_indexes
                }
            } else if variant != 0 {
                return None; // unknown message variant
            }
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn push_u64(v: &mut Vec<u8>, n: u64) { v.extend_from_slice(&n.to_le_bytes()); }
    fn push_vec_u8(v: &mut Vec<u8>, b: &[u8]) { push_u64(v, b.len() as u64); v.extend_from_slice(b); }

    /// Build a 1-entry, 1-tx v0 payload with known account keys.
    fn sample_entries() -> Vec<u8> {
        let mut e = Vec::new();
        push_u64(&mut e, 1); // 1 entry
        e.extend_from_slice(&7u64.to_le_bytes()); // num_hashes
        e.extend_from_slice(&[9u8; 32]); // hash
        push_u64(&mut e, 1); // 1 tx
        push_u64(&mut e, 2); // 2 signatures
        e.extend_from_slice(&[0xAA; 64]);
        e.extend_from_slice(&[0xBB; 64]);
        e.extend_from_slice(&1u32.to_le_bytes()); // v0 message
        e.extend_from_slice(&[2, 1, 1]); // header
        push_u64(&mut e, 2); // 2 account keys
        e.extend_from_slice(&[0x11; 32]); // key0 — pretend pool
        e.extend_from_slice(&[0x22; 32]); // key1 — pretend vault
        e.extend_from_slice(&[0x33; 32]); // recent_blockhash
        push_u64(&mut e, 1); // 1 instruction
        e.push(0); // program_id_index
        push_vec_u8(&mut e, &[0, 1]); // accounts
        push_vec_u8(&mut e, &[1, 2, 3]); // data
        push_u64(&mut e, 1); // 1 ATL
        e.extend_from_slice(&[0x44; 32]); // lookup table key
        push_vec_u8(&mut e, &[1]); // writable_indexes
        push_vec_u8(&mut e, &[1]); // readonly_indexes
        e
    }

    #[test]
    fn decodes_v0_tx_account_keys() {
        let keys = decode_tx_account_keys(&sample_entries()).unwrap();
        assert_eq!(keys.len(), 1);
        assert_eq!(keys[0], vec![[0x11; 32], [0x22; 32]]);
    }

    #[test]
    fn empty_entry_list() {
        let e = 0u64.to_le_bytes().to_vec();
        assert_eq!(decode_tx_account_keys(&e).unwrap(), Vec::<TxAccountKeys>::new());
    }

    #[test]
    fn truncated_payload_rejected() {
        let e = sample_entries();
        assert!(decode_tx_account_keys(&e[..e.len() - 3]).is_none());
        assert!(decode_tx_account_keys(&e[..4]).is_none());
    }

    #[test]
    fn system_program_is_32_zero_bytes() {
        let k = account_from_base58("11111111111111111111111111111111").unwrap();
        assert_eq!(k, [0u8; 32]);
    }

    #[test]
    fn base58_rejects_garbage() {
        assert!(account_from_base58("not-a-pubkey").is_none());
        assert!(account_from_base58("").is_none());
    }

    #[test]
    fn dex_program_filter_decodes_all() {
        let f = dex_program_filter();
        // 7 program constants — none may fail bs58 decoding.
        assert_eq!(f.len(), 7);
        // Spot-check: whirlpool program is in the set.
        let wp = account_from_base58(arb_dex_parsers::ORCA_WHIRLPOOL_PROGRAM).unwrap();
        assert!(f.contains(&wp));
    }

    #[test]
    fn tx_touches_hit_and_miss() {
        let mut f = AccountFilter::new();
        f.insert([0x11; 32]);
        assert!(tx_touches(&[[0xAA; 32], [0x11; 32]], &f));
        assert!(!tx_touches(&[[0xAA; 32], [0xBB; 32]], &f));
        assert!(!tx_touches(&[], &f));
        assert!(!tx_touches(&[[0x11; 32]], &AccountFilter::new()));
    }

    #[test]
    fn legacy_variant_decodes() {
        let mut e = Vec::new();
        push_u64(&mut e, 1);
        e.extend_from_slice(&0u64.to_le_bytes());
        e.extend_from_slice(&[0u8; 32]);
        push_u64(&mut e, 1);
        push_u64(&mut e, 1);
        e.extend_from_slice(&[0u8; 64]);
        e.extend_from_slice(&0u32.to_le_bytes()); // legacy
        e.extend_from_slice(&[1, 0, 1]);
        push_u64(&mut e, 1);
        e.extend_from_slice(&[0x77; 32]);
        e.extend_from_slice(&[0x33; 32]);
        push_u64(&mut e, 0); // no instructions
        assert_eq!(decode_tx_account_keys(&e).unwrap()[0], vec![[0x77; 32]]);
    }
}
