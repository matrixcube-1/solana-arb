//! Minimal bincode walk over a shredstream `Entry.entries` payload —
//! a serialized `Vec<solana_entry::entry::Entry>`. We only extract each
//! transaction's *static account keys*: those are enough to decide
//! whether a pre-block tx touches a tracked pool/vault/program without
//! pulling in `solana-ledger`/`solana-entry` (hundreds of crates).
//!
//! Wire layout (bincode 1.3 fixint, little-endian):
//!   Vec<Entry>            u64 count
//!   Entry                 num_hashes u64, hash [u8;32],
//!                         transactions Vec<VersionedTransaction> (u64 len)
//!   VersionedTransaction  signatures short_vec + 64B each, then
//!                         VersionedMessage (serde tuple — NO enum tag):
//!     legacy  first byte IS header.num_required_signatures (<0x80)
//!     v0      prefix u8 = 0x80|version (0x80), then v0::Message
//!   Message (both)        header 3B, account_keys short_vec + 32B each,
//!                         recent_blockhash 32B,
//!                         instructions short_vec × CompiledIx
//!   CompiledIx            program_id_index u8, accounts short_vec bytes,
//!                         data short_vec bytes
//!   v0 extra              address_table_lookups short_vec ×
//!                         { key 32B, writable short_vec, readonly short_vec }
//!
//! Since Agave 4.2 the stream also carries transaction **v1** (SIMD-0385,
//! live since epoch 1035) — wincode, not bincode, and it has NO short_vec
//! prefixes. A v1 tx starts with `0x81` where a legacy/v0 tx would put
//! its signature count — 129 sigs is impossible on-chain, so the byte
//! discriminates unambiguously:
//!   v1   0x81, header 3B, config_mask u32 (popcount × 4B values later),
//!        lifetime 32B, n_ix u8, n_addr u8, addresses n_addr×32B,
//!        config values, ix headers n_ix×4B (pid, n_accts, data_len u16),
//!        ix payloads (accts u8s + data), signatures n_req_sigs×64B AT END.
//!
//! `short_vec` = Solana compact varint: 7 data bits per byte, MSB =
//! continuation, little-endian groups. NOT the bincode u64 default.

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

/// The transaction's static account keys that are in `filter` — the
/// pool/vault addresses a pre-block tx actually mutates. May repeat a
/// key when it appears twice in the tx; the consumer dedupes before
/// forwarding to the snapshot's staleness map.
pub fn tx_touched_accounts<'a>(
    keys: &'a [[u8; 32]],
    filter: &'a AccountFilter,
) -> impl Iterator<Item = &'a [u8; 32]> {
    keys.iter().filter(|k| filter.contains(*k))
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
    /// Skip `n` bytes; returns None past end.
    fn skip(&mut self, n: usize) -> Option<()> {
        self.take(n).map(|_| ())
    }
    /// Solana short_vec length: 7-bit groups, MSB = continuation.
    /// Bounded to 3 bytes (2^21) — anything longer is malformed for
    /// the vec kinds present in a transaction.
    fn short_len(&mut self) -> Option<usize> {
        let mut len = 0usize;
        let mut shift = 0u32;
        loop {
            let b = self.u8()?;
            len |= ((b & 0x7f) as usize) << shift;
            if b & 0x80 == 0 {
                return Some(len);
            }
            shift += 7;
            if shift > 21 {
                return None;
            }
        }
    }
    /// Skip a short_vec-delimited byte vec (short_len + raw bytes).
    fn skip_sv_bytes(&mut self) -> Option<()> {
        let n = self.short_len()?;
        self.skip(n)
    }
}

const MESSAGE_VERSION_PREFIX: u8 = 0x80;
/// Transaction v1 prefix byte (SIMD-0385): 0x80 | version, at the
/// transaction level — where legacy/v0 would carry their short_vec
/// signature count. 129 signatures cannot exist on-chain, so this byte
/// discriminates a v1 tx unambiguously.
const TX_V1_PREFIX: u8 = 0x81;

/// Transaction v1 walk (wincode, fixed-width counts, message-first /
/// signatures-last — see SIMD-0385). Extracts the `Addresses` array as
/// the transaction's static account keys.
fn walk_tx_v1(c: &mut Cursor) -> Result<TxAccountKeys, &'static str> {
    c.skip(1).ok_or("v1 prefix")?; // 0x81
    let hdr = c.take(3).ok_or("v1 header")?;
    let n_sigs = hdr[0] as usize; // header[0] = num_required_signatures
    let mask = u32::from_le_bytes(
        c.take(4).ok_or("v1 cfg mask")?.try_into().map_err(|_| "v1 cfg")?,
    );
    c.skip(32).ok_or("v1 lifetime")?; // recent blockhash / nonce
    let n_ixs = c.u8().ok_or("v1 n_ixs")? as usize;
    let n_addr = c.u8().ok_or("v1 n_addr")? as usize;
    let mut keys = Vec::with_capacity(n_addr);
    for _ in 0..n_addr {
        keys.push(
            c.take(32)
                .ok_or("v1 addrs")?
                .try_into()
                .map_err(|_| "v1 addrs cast")?,
        );
    }
    // One 4-byte value per set bit of the config mask.
    c.skip(mask.count_ones() as usize * 4).ok_or("v1 cfg values")?;
    // SIMD-0385: ix headers form a contiguous array FIRST (n_ix × 4B),
    // then all payloads concatenate. Interleaving them desyncs the walk.
    let hdrs = c.take(n_ixs * 4).ok_or("v1 ix hdrs")?;
    for i in 0..n_ixs {
        let h = &hdrs[i * 4..i * 4 + 4];
        let payload = h[1] as usize
            + u16::from_le_bytes([h[2], h[3]]) as usize;
        c.skip(payload).ok_or("v1 ix payload")?;
    }
    c.skip(n_sigs.checked_mul(64).ok_or("v1 sigs ovf")?)
        .ok_or("v1 sigs")?;
    Ok(keys)
}

/// Decode every transaction's static account keys from an `entries`
/// payload. Returns `None` on malformed input; an empty Vec on a
/// well-formed empty entry list.
pub fn decode_tx_account_keys(entries: &[u8]) -> Option<Vec<TxAccountKeys>> {
    decode_tx_account_keys_probe(entries).ok()
}

fn walk(c: &mut Cursor, out: &mut Vec<TxAccountKeys>) -> Result<(), &'static str> {
    let n_entries = c.u64().ok_or("len(entries)")? as usize;
    for _ in 0..n_entries {
        c.skip(8 + 32).ok_or("entry head")?; // num_hashes + hash
        let n_txs = c.u64().ok_or("len(txs)")? as usize;
        for _ in 0..n_txs {
            // v1 discriminates on the first byte: 0x81 = wincode v1 tx
            // (message-first, sigs-last); anything else = bincode-style
            // short_vec signature count.
            if c.buf.get(c.pos) == Some(&TX_V1_PREFIX) {
                out.push(walk_tx_v1(c)?);
                continue;
            }
            let n_sigs = c.short_len().ok_or("sigs len")?;
            // Sanity bound: an on-chain tx can't carry >20 signatures
            // (1232-byte packet limit). Larger = desynced walk — fail here
            // instead of skipping megabytes into garbage.
            if n_sigs > 20 {
                return Err("sigs len");
            }
            c.skip(n_sigs.checked_mul(64).ok_or("sigs overflow")?)
                .ok_or("sigs")?;
            // VersionedMessage prefix byte: >=0x80 → 0x80|version
            // (v0), <0x80 → legacy and the byte is header[0].
            let first = c.u8().ok_or("msg prefix")?;
            let versioned = first & MESSAGE_VERSION_PREFIX != 0;
            if versioned && (first & !MESSAGE_VERSION_PREFIX) != 0 {
                return Err("msg version"); // unknown message version
            }
            // MessageHeader is 3 bytes in both variants; for legacy the
            // prefix byte doubles as header[0] (num_required_signatures).
            c.skip(if versioned { 3 } else { 2 }).ok_or("header")?;
            let n_keys = c.short_len().ok_or("keys len")?;
            if n_keys > 256 {
                return Err("keys len");
            }
            let mut keys = Vec::with_capacity(n_keys);
            for _ in 0..n_keys {
                let k: [u8; 32] = c
                    .take(32)
                    .ok_or("keys")?
                    .try_into()
                    .map_err(|_| "keys cast")?;
                keys.push(k);
            }
            out.push(keys);
            // recent_blockhash + instructions short_vec × CompiledIx
            c.skip(32).ok_or("blockhash")?;
            let n_ixs = c.short_len().ok_or("ixs len")?;
            if n_ixs > 256 {
                return Err("ixs len");
            }
            for _ in 0..n_ixs {
                c.u8().ok_or("ix pid")?; // program_id_index
                c.skip_sv_bytes().ok_or("ix accounts")?; // accounts
                c.skip_sv_bytes().ok_or("ix data")?; // data
            }
            if versioned {
                // v0: address_table_lookups short_vec ×
                // { key 32B, writable_indexes sv, readonly_indexes sv }
                let n_lookups = c.short_len().ok_or("atl len")?;
                if n_lookups > 64 {
                    return Err("atl len");
                }
                for _ in 0..n_lookups {
                    c.skip(32).ok_or("atl key")?;
                    c.skip_sv_bytes().ok_or("atl writable")?;
                    c.skip_sv_bytes().ok_or("atl readonly")?;
                }
            }
        }
    }
    Ok(())
}

/// Same as `decode_tx_account_keys` but reports the failure stage —
/// live payloads showed ~85% decode failures; the probe tells us which
/// field the walk disagrees with instead of guessing.
pub fn decode_tx_account_keys_probe(
    entries: &[u8],
) -> Result<Vec<TxAccountKeys>, &'static str> {
    let mut c = Cursor { buf: entries, pos: 0 };
    let mut out = Vec::new();
    walk(&mut c, &mut out).map(|_| out)
}

/// Where in the payload the walk stopped (byte offset) + failing stage
/// — for one-shot live diagnostics.
pub fn decode_probe_offset(entries: &[u8]) -> (usize, &'static str) {
    let mut c = Cursor { buf: entries, pos: 0 };
    let mut out = Vec::new();
    match walk(&mut c, &mut out) {
        Ok(()) => (entries.len(), "ok"),
        Err(stage) => (c.pos.min(entries.len()), stage),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn push_u64(v: &mut Vec<u8>, n: u64) { v.extend_from_slice(&n.to_le_bytes()); }
    /// Solana short_vec encoding of a small length.
    fn push_sv(v: &mut Vec<u8>, n: usize) {
        let mut n = n;
        loop {
            let mut b = (n & 0x7f) as u8;
            n >>= 7;
            if n > 0 {
                b |= 0x80;
            }
            v.push(b);
            if n == 0 {
                break;
            }
        }
    }
    fn push_sv_bytes(v: &mut Vec<u8>, b: &[u8]) { push_sv(v, b.len()); v.extend_from_slice(b); }

    /// Build a 1-entry, 1-tx v0 payload with known account keys.
    fn sample_entries() -> Vec<u8> {
        let mut e = Vec::new();
        push_u64(&mut e, 1); // 1 entry
        e.extend_from_slice(&7u64.to_le_bytes()); // num_hashes
        e.extend_from_slice(&[9u8; 32]); // hash
        push_u64(&mut e, 1); // 1 tx
        push_sv(&mut e, 2); // 2 signatures
        e.extend_from_slice(&[0xAA; 64]);
        e.extend_from_slice(&[0xBB; 64]);
        e.push(0x80); // v0 prefix
        e.extend_from_slice(&[2, 1, 1]); // header
        push_sv(&mut e, 2); // 2 account keys
        e.extend_from_slice(&[0x11; 32]); // key0 — pretend pool
        e.extend_from_slice(&[0x22; 32]); // key1 — pretend vault
        e.extend_from_slice(&[0x33; 32]); // recent_blockhash
        push_sv(&mut e, 1); // 1 instruction
        e.push(0); // program_id_index
        push_sv_bytes(&mut e, &[0, 1]); // accounts
        push_sv_bytes(&mut e, &[1, 2, 3]); // data
        push_sv(&mut e, 1); // 1 ATL
        e.extend_from_slice(&[0x44; 32]); // lookup table key
        push_sv_bytes(&mut e, &[1]); // writable_indexes
        push_sv_bytes(&mut e, &[1]); // readonly_indexes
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
    fn legacy_variant_decodes() {
        let mut e = Vec::new();
        push_u64(&mut e, 1);
        e.extend_from_slice(&0u64.to_le_bytes());
        e.extend_from_slice(&[0u8; 32]);
        push_u64(&mut e, 1);
        push_sv(&mut e, 1);
        e.extend_from_slice(&[0u8; 64]);
        e.push(1); // legacy: first byte = num_required_signatures
        e.extend_from_slice(&[0, 1]); // rest of header
        push_sv(&mut e, 1);
        e.extend_from_slice(&[0x77; 32]);
        e.extend_from_slice(&[0x33; 32]);
        push_sv(&mut e, 0); // no instructions
        assert_eq!(decode_tx_account_keys(&e).unwrap()[0], vec![[0x77; 32]]);
    }

    /// v1 fixture per SIMD-0385: 0x81, header, config mask u32,
    /// blockhash, n_ix, n_addr, addresses, config values (popcount×4B),
    /// ix headers 4B each, payloads, signatures LAST.
    fn sample_entries_v1() -> Vec<u8> {
        let mut e = Vec::new();
        push_u64(&mut e, 1); // 1 entry
        e.extend_from_slice(&3u64.to_le_bytes()); // num_hashes
        e.extend_from_slice(&[9u8; 32]); // hash
        push_u64(&mut e, 1); // 1 tx
        // ── v1 tx ──
        e.push(0x81); // VersionByte
        e.extend_from_slice(&[2, 1, 0]); // header: 2 req sigs
        e.extend_from_slice(&0x0fu32.to_le_bytes()); // mask=15 → 4 cfg values
        e.extend_from_slice(&[0x55; 32]); // lifetime/blockhash
        e.push(1); // NumInstructions = 1
        e.push(3); // NumAddresses = 3
        e.extend_from_slice(&[0x11; 32]); // addr0 — pretend pool
        e.extend_from_slice(&[0x22; 32]); // addr1 — pretend vault
        e.extend_from_slice(&[0x33; 32]); // addr2 — program
        e.extend_from_slice(&[0x10; 16]); // 4 config values × 4B
        // ix header: pid_idx=2, 2 accts, 5B data
        e.extend_from_slice(&[2, 2, 5, 0]);
        e.extend_from_slice(&[0, 1]); // account indexes
        e.extend_from_slice(&[9, 9, 9, 9, 9]); // ix data
        e.extend_from_slice(&[0xAA; 64]); // sig 0
        e.extend_from_slice(&[0xBB; 64]); // sig 1 — signatures at END
        e
    }

    #[test]
    fn decodes_v1_tx_account_keys() {
        let keys = decode_tx_account_keys(&sample_entries_v1()).unwrap();
        assert_eq!(keys.len(), 1);
        assert_eq!(keys[0], vec![[0x11; 32], [0x22; 32], [0x33; 32]]);
    }

    #[test]
    fn v1_truncated_signature_rejected() {
        let e = sample_entries_v1();
        assert!(decode_tx_account_keys(&e[..e.len() - 10]).is_none());
    }

    #[test]
    fn mixed_v0_v1_entry_decodes() {
        // v0 tx then v1 tx in the same entry — the byte-level
        // discriminator must route each correctly.
        let mut e = Vec::new();
        push_u64(&mut e, 1);
        e.extend_from_slice(&1u64.to_le_bytes());
        e.extend_from_slice(&[7u8; 32]);
        push_u64(&mut e, 2); // 2 txs
        // v0 tx (short_vec layout)
        push_sv(&mut e, 1);
        e.extend_from_slice(&[0xAA; 64]);
        e.push(0x80);
        e.extend_from_slice(&[1, 0, 0]);
        push_sv(&mut e, 1);
        e.extend_from_slice(&[0x77; 32]);
        e.extend_from_slice(&[0x33; 32]);
        push_sv(&mut e, 0);
        push_sv(&mut e, 0); // no ATLs
        // v1 tx (wincode layout)
        e.push(0x81);
        e.extend_from_slice(&[1, 0, 0]);
        e.extend_from_slice(&0u32.to_le_bytes()); // mask=0 → no cfg
        e.extend_from_slice(&[0x55; 32]);
        e.push(0); // 0 ixs
        e.push(2); // 2 addrs
        e.extend_from_slice(&[0x88; 32]);
        e.extend_from_slice(&[0x99; 32]);
        e.extend_from_slice(&[0xAA; 64]); // 1 sig
        let keys = decode_tx_account_keys(&e).unwrap();
        assert_eq!(keys.len(), 2);
        assert_eq!(keys[0], vec![[0x77; 32]]);
        assert_eq!(keys[1], vec![[0x88; 32], [0x99; 32]]);
    }

    #[test]
    fn unknown_version_rejected() {
        let mut e = Vec::new();
        push_u64(&mut e, 1);
        e.extend_from_slice(&0u64.to_le_bytes());
        e.extend_from_slice(&[0u8; 32]);
        push_u64(&mut e, 1);
        push_sv(&mut e, 1);
        e.extend_from_slice(&[0u8; 64]);
        e.push(0x81); // prefix + version 1 (v1 doesn't exist)
        assert!(decode_tx_account_keys(&e).is_none());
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
    fn tx_touched_accounts_returns_only_matches() {
        let mut f = AccountFilter::new();
        f.insert([0x11; 32]);
        f.insert([0x22; 32]);
        let keys = vec![
            [0xAA; 32],
            [0x11; 32],
            [0xBB; 32],
            [0x22; 32],
            [0x11; 32], // duplicate hit — caller dedupes
        ];
        let hits: Vec<[u8; 32]> = tx_touched_accounts(&keys, &f).copied().collect();
        assert_eq!(hits, vec![[0x11; 32], [0x22; 32], [0x11; 32]]);
        assert!(tx_touched_accounts(&[[0xAA; 32]], &f).next().is_none());
        assert!(tx_touched_accounts(&[], &f).next().is_none());
        assert!(tx_touched_accounts(&[[0x11; 32]], &AccountFilter::new())
            .next()
            .is_none());
    }
}
