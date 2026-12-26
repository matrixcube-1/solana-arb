//! Wire decoder for Jito/eRPC `ShredstreamProxy` `Entry.entries` payloads.
//!
//! Handles BOTH legacy/v0 `bincode` transactions (`0x80` / legacy) AND Agave 4.2
//! `wincode` **Transaction V1 (SIMD-0385, `0x81`)** — extracting raw tx slices and
//! static/writable account keys with zero external proto or serde dependencies.

/// Static account keys extracted from one transaction.
pub type TxAccountKeys = Vec<[u8; 32]>;

/// Zero-allocation slice view over one decoded wire transaction inside `Entry.entries`.
#[derive(Debug, Clone, Copy)]
pub struct ShredTxSlice<'a> {
    pub raw_tx: &'a [u8],
    pub keys_bytes: &'a [u8],
    pub num_keys: usize,
    pub writable_signed_end: usize,
    pub num_req_sigs: usize,
    pub writable_unsigned_end: usize,
}

/// Zero-`unsafe` compact offset index for one parsed transaction inside `ShredBatch::entries`,
/// enabling `O(1)` reconstruction of [`ShredTxSlice`] without re-walking the batch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShredTxIndex {
    pub tx_start: u32,
    pub tx_end: u32,
    pub keys_start: u32,
    pub num_keys: u16,
    pub writable_signed_end: u8,
    pub num_req_sigs: u8,
    pub writable_unsigned_end: u8,
}

impl<'a> ShredTxSlice<'a> {
    /// Reconstruct a [`ShredTxSlice`] in `O(1)` from a previously validated [`ShredTxIndex`].
    #[inline]
    pub fn from_index(entries: &'a [u8], idx: &ShredTxIndex) -> Option<Self> {
        let raw_tx = entries.get(idx.tx_start as usize..idx.tx_end as usize)?;
        let num_keys = usize::from(idx.num_keys);
        let keys_len = num_keys.checked_mul(32)?;
        let keys_start = idx.keys_start as usize;
        let keys_end = keys_start.checked_add(keys_len)?;
        let keys_bytes = entries.get(keys_start..keys_end)?;
        Some(Self {
            raw_tx,
            keys_bytes,
            num_keys,
            writable_signed_end: usize::from(idx.writable_signed_end),
            num_req_sigs: usize::from(idx.num_req_sigs),
            writable_unsigned_end: usize::from(idx.writable_unsigned_end),
        })
    }

    #[inline]
    pub fn key_at(&self, idx: usize) -> Option<[u8; 32]> {
        if idx >= self.num_keys {
            return None;
        }
        let off = idx * 32;
        let mut out = [0u8; 32];
        out.copy_from_slice(self.keys_bytes.get(off..off + 32)?);
        Some(out)
    }

    #[inline]
    pub fn touches_any<F>(&self, pred: F) -> bool
    where
        F: Fn(&[u8; 32]) -> bool,
    {
        for chunk in self.keys_bytes.chunks_exact(32) {
            let mut k = [0u8; 32];
            k.copy_from_slice(chunk);
            if pred(&k) {
                return true;
            }
        }
        false
    }

    #[inline]
    pub fn for_each_writable_key<F>(&self, mut f: F)
    where
        F: FnMut([u8; 32]),
    {
        for idx in 0..self.num_keys {
            let is_w = idx < self.writable_signed_end
                || (idx >= self.num_req_sigs && idx < self.writable_unsigned_end);
            if is_w {
                if let Some(k) = self.key_at(idx) {
                    f(k);
                }
            }
        }
    }
}

/// Set of 32-byte account keys a shred tx is matched against.
pub type AccountFilter = std::collections::HashSet<[u8; 32]>;

pub fn account_from_base58(s: &str) -> Option<[u8; 32]> {
    bs58::decode(s).into_vec().ok()?.try_into().ok()
}

pub fn dex_program_filter() -> AccountFilter {
    [
        arb_dex_parsers::RAYDIUM_V4_PROGRAM,
        arb_dex_parsers::RAYDIUM_CLMM_PROGRAM,
        arb_dex_parsers::RAYDIUM_CPMM_PROGRAM,
        arb_dex_parsers::ORCA_WHIRLPOOL_PROGRAM,
        arb_dex_parsers::METEORA_DLMM_PROGRAM,
        arb_dex_parsers::PUMPSWAP_PROGRAM,
    ]
    .iter()
    .filter_map(|s| account_from_base58(s))
    .collect()
}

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
    fn skip(&mut self, n: usize) -> Option<()> {
        self.take(n).map(|_| ())
    }
    fn short_len(&mut self) -> Option<usize> {
        let mut len = 0usize;
        let mut shift = 0u32;
        for i in 0..3 {
            let b = self.u8()?;
            if i > 0 && b == 0 {
                return None; // non-minimal trailing 0x00
            }
            if i == 2 && b > 0x03 {
                return None; // overflow beyond u16
            }
            len |= ((b & 0x7f) as usize) << shift;
            if b & 0x80 == 0 {
                return Some(len);
            }
            shift += 7;
        }
        None
    }
    fn skip_sv_bytes(&mut self) -> Option<()> {
        let n = self.short_len()?;
        self.skip(n)
    }
}

const MESSAGE_VERSION_PREFIX: u8 = 0x80;
const TX_V1_PREFIX: u8 = 0x81;

fn walk_tx_v1<'a>(c: &mut Cursor<'a>, tx_start: usize) -> Result<ShredTxSlice<'a>, &'static str> {
    c.skip(1).ok_or("v1 prefix")?; // 0x81
    let hdr = c.take(3).ok_or("v1 header")?;
    let n_sigs = hdr[0] as usize;
    let n_ro_s = hdr[1] as usize;
    let n_ro_u = hdr[2] as usize;
    if n_sigs == 0 || n_sigs > 64 {
        return Err("v1 sigs len");
    }
    let mask = u32::from_le_bytes(
        c.take(4)
            .ok_or("v1 cfg mask")?
            .try_into()
            .map_err(|_| "v1 cfg")?,
    );
    if (mask & !0x1F) != 0 || ((mask & 0b11) != 0 && (mask & 0b11) != 0b11) {
        return Err("v1 cfg mask");
    }
    c.skip(32).ok_or("v1 lifetime")?;
    let n_ixs = c.u8().ok_or("v1 n_ixs")? as usize;
    let n_addr = c.u8().ok_or("v1 n_addr")? as usize;
    if n_addr == 0 || n_addr > 64 || n_sigs > n_addr || n_ro_s > n_sigs || n_sigs + n_ro_u > n_addr {
        return Err("v1 header bounds");
    }
    if n_ixs > 64 {
        return Err("v1 n_ixs");
    }
    let keys_bytes = c
        .take(n_addr.checked_mul(32).ok_or("v1 addrs ovf")?)
        .ok_or("v1 addrs")?;
    c.skip(mask.count_ones() as usize * 4)
        .ok_or("v1 cfg values")?;
    let hdrs = c.take(n_ixs * 4).ok_or("v1 ix hdrs")?;
    for i in 0..n_ixs {
        let h = &hdrs[i * 4..i * 4 + 4];
        if usize::from(h[0]) >= n_addr {
            return Err("v1 prog_idx");
        }
        let payload = h[1] as usize + u16::from_le_bytes([h[2], h[3]]) as usize;
        c.skip(payload).ok_or("v1 ix payload")?;
    }
    c.skip(n_sigs.checked_mul(64).ok_or("v1 sigs ovf")?)
        .ok_or("v1 sigs")?;
    let raw_tx = c.buf.get(tx_start..c.pos).ok_or("v1 raw_tx slice")?;
    let w_s_end = n_sigs - n_ro_s;
    let w_u_end = n_addr - n_ro_u;
    Ok(ShredTxSlice {
        raw_tx,
        keys_bytes,
        num_keys: n_addr,
        writable_signed_end: w_s_end,
        num_req_sigs: n_sigs,
        writable_unsigned_end: w_u_end,
    })
}

const MAX_ENTRIES_PER_SLICE: u64 = 4_096;
const MAX_TXS_PER_ENTRY: u64 = 4_096;

fn walk_slice<'a, F>(c: &mut Cursor<'a>, mut f: F) -> Result<usize, &'static str>
where
    F: FnMut(ShredTxSlice<'a>),
{
    let n_entries_u64 = c.u64().ok_or("len(entries)")?;
    if n_entries_u64 == 0 || n_entries_u64 > MAX_ENTRIES_PER_SLICE {
        return Err("entries bounds");
    }
    let n_entries = n_entries_u64 as usize;
    let mut total_txs = 0usize;
    for _ in 0..n_entries {
        c.skip(8 + 32).ok_or("entry head")?;
        let n_txs_u64 = c.u64().ok_or("len(txs)")?;
        if n_txs_u64 > MAX_TXS_PER_ENTRY {
            return Err("txs bounds");
        }
        let n_txs = n_txs_u64 as usize;
        for _ in 0..n_txs {
            total_txs += 1;
            let tx_start = c.pos;
            if c.buf.get(c.pos) == Some(&TX_V1_PREFIX) {
                f(walk_tx_v1(c, tx_start)?);
                continue;
            }
            let n_sigs = c.short_len().ok_or("sigs len")?;
            if n_sigs > 20 {
                return Err("sigs len");
            }
            c.skip(n_sigs.checked_mul(64).ok_or("sigs overflow")?)
                .ok_or("sigs")?;
            let first = c.u8().ok_or("msg prefix")?;
            let versioned = first & MESSAGE_VERSION_PREFIX != 0;
            if versioned && (first & !MESSAGE_VERSION_PREFIX) != 0 {
                return Err("msg version");
            }
            let hdr = if versioned {
                let h = c.take(3).ok_or("header")?;
                [h[0] as usize, h[1] as usize, h[2] as usize]
            } else {
                let h = c.take(2).ok_or("header")?;
                [first as usize, h[0] as usize, h[1] as usize]
            };
            let n_keys = c.short_len().ok_or("keys len")?;
            if n_keys > 256 {
                return Err("keys len");
            }
            let keys_bytes = c
                .take(n_keys.checked_mul(32).ok_or("keys ovf")?)
                .ok_or("keys")?;
            c.skip(32).ok_or("blockhash")?;
            let n_ixs = c.short_len().ok_or("ixs len")?;
            if n_ixs > 256 {
                return Err("ixs len");
            }
            for _ in 0..n_ixs {
                c.u8().ok_or("ix pid")?;
                c.skip_sv_bytes().ok_or("ix accounts")?;
                c.skip_sv_bytes().ok_or("ix data")?;
            }
            if versioned {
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
            let raw_tx = c.buf.get(tx_start..c.pos).ok_or("raw_tx slice")?;
            let req = hdr[0].min(n_keys);
            let w_s_end = req.saturating_sub(hdr[1]);
            let w_u_end = n_keys.saturating_sub(hdr[2]).max(req);
            f(ShredTxSlice {
                raw_tx,
                keys_bytes,
                num_keys: n_keys,
                writable_signed_end: w_s_end,
                num_req_sigs: req,
                writable_unsigned_end: w_u_end,
            });
        }
    }
    if c.pos != c.buf.len() {
        return Err("trailing bytes");
    }
    Ok(total_txs)
}

/// Validate and index every transaction inside an `Entry.entries` payload in a single pass
/// (zero `unsafe`). Returns `None` if parsing fails or offsets overflow `u32`/`u16`/`u8`.
pub fn index_shred_txs(entries: &[u8]) -> Option<Vec<ShredTxIndex>> {
    let base = entries.as_ptr() as usize;
    let mut out = Vec::new();
    let mut overflow = false;
    let res = for_each_shred_tx(entries, |sl| {
        if overflow {
            return;
        }
        let tx_start = sl.raw_tx.as_ptr() as usize;
        let keys_start = sl.keys_bytes.as_ptr() as usize;
        let (Some(rel_tx_start), Some(rel_tx_end), Some(rel_keys_start)) = (
            tx_start.checked_sub(base).and_then(|v| u32::try_from(v).ok()),
            tx_start
                .checked_sub(base)
                .and_then(|v| v.checked_add(sl.raw_tx.len()))
                .and_then(|v| u32::try_from(v).ok()),
            keys_start.checked_sub(base).and_then(|v| u32::try_from(v).ok()),
        ) else {
            overflow = true;
            return;
        };
        let (Ok(num_keys), Ok(ws), Ok(rs), Ok(wu)) = (
            u16::try_from(sl.num_keys),
            u8::try_from(sl.writable_signed_end),
            u8::try_from(sl.num_req_sigs),
            u8::try_from(sl.writable_unsigned_end),
        ) else {
            overflow = true;
            return;
        };
        out.push(ShredTxIndex {
            tx_start: rel_tx_start,
            tx_end: rel_tx_end,
            keys_start: rel_keys_start,
            num_keys,
            writable_signed_end: ws,
            num_req_sigs: rs,
            writable_unsigned_end: wu,
        });
    });
    if res.is_ok() && !overflow {
        Some(out)
    } else {
        None
    }
}

/// Returns `true` for a valid Agave `0`-entry segment or BlockMarker (`BlockHeader` / `BlockFooter`
/// / `UpdateParent`, SIMD-0326 / Alpenglow) whose leading `u64` `n_entries` is `0`.
///
/// On Solana Mainnet, every slot opens with a 54-byte BlockHeader marker (`0000000000000000 0100...`)
/// on shreds `0..=31` and closes with a 560/565-byte BlockFooter marker (`0000000000000000 0100...`).
#[inline]
pub fn is_zero_entry_block_marker(entries: &[u8]) -> bool {
    entries.len() >= 8 && entries[..8] == [0u8; 8]
}

/// Zero-allocation visitor over every wire transaction in an `Entry.entries` batch.
pub fn for_each_shred_tx<'a, F>(entries: &'a [u8], f: F) -> Result<usize, &'static str>
where
    F: FnMut(ShredTxSlice<'a>),
{
    let mut c = Cursor {
        buf: entries,
        pos: 0,
    };
    walk_slice(&mut c, f)
}

pub fn decode_tx_account_keys(entries: &[u8]) -> Option<Vec<TxAccountKeys>> {
    decode_tx_account_keys_probe(entries).ok()
}

pub fn decode_tx_account_keys_probe(entries: &[u8]) -> Result<Vec<TxAccountKeys>, &'static str> {
    let mut out = Vec::new();
    for_each_shred_tx(entries, |tx| {
        let mut keys = Vec::with_capacity(tx.num_keys);
        for chunk in tx.keys_bytes.chunks_exact(32) {
            let mut k = [0u8; 32];
            k.copy_from_slice(chunk);
            keys.push(k);
        }
        out.push(keys);
    })?;
    Ok(out)
}

pub fn decode_probe_offset(entries: &[u8]) -> (usize, &'static str) {
    let mut c = Cursor {
        buf: entries,
        pos: 0,
    };
    match walk_slice(&mut c, |_| {}) {
        Ok(_) => (entries.len(), "ok"),
        Err(stage) => (c.pos.min(entries.len()), stage),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn push_u64(v: &mut Vec<u8>, n: u64) {
        v.extend_from_slice(&n.to_le_bytes());
    }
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
    fn push_sv_bytes(v: &mut Vec<u8>, b: &[u8]) {
        push_sv(v, b.len());
        v.extend_from_slice(b);
    }

    fn sample_entries() -> Vec<u8> {
        let mut e = Vec::new();
        push_u64(&mut e, 1);
        e.extend_from_slice(&7u64.to_le_bytes());
        e.extend_from_slice(&[9u8; 32]);
        push_u64(&mut e, 1);
        push_sv(&mut e, 2);
        e.extend_from_slice(&[0xAA; 64]);
        e.extend_from_slice(&[0xBB; 64]);
        e.push(0x80);
        e.extend_from_slice(&[2, 1, 1]);
        push_sv(&mut e, 2);
        e.extend_from_slice(&[0x11; 32]);
        e.extend_from_slice(&[0x22; 32]);
        e.extend_from_slice(&[0x33; 32]);
        push_sv(&mut e, 1);
        e.push(0);
        push_sv_bytes(&mut e, &[0, 1]);
        push_sv_bytes(&mut e, &[1, 2, 3]);
        push_sv(&mut e, 1);
        e.extend_from_slice(&[0x44; 32]);
        push_sv_bytes(&mut e, &[1]);
        push_sv_bytes(&mut e, &[1]);
        e
    }

    fn sample_entries_v1() -> Vec<u8> {
        let mut e = Vec::new();
        push_u64(&mut e, 1);
        e.extend_from_slice(&3u64.to_le_bytes());
        e.extend_from_slice(&[9u8; 32]);
        push_u64(&mut e, 1);
        e.push(0x81);
        e.extend_from_slice(&[2, 1, 0]);
        e.extend_from_slice(&0x0fu32.to_le_bytes());
        e.extend_from_slice(&[0x55; 32]);
        e.push(1);
        e.push(3);
        e.extend_from_slice(&[0x11; 32]);
        e.extend_from_slice(&[0x22; 32]);
        e.extend_from_slice(&[0x33; 32]);
        e.extend_from_slice(&[0x10; 16]);
        e.extend_from_slice(&[2, 2, 5, 0]);
        e.extend_from_slice(&[0, 1]);
        e.extend_from_slice(&[9, 9, 9, 9, 9]);
        e.extend_from_slice(&[0xAA; 64]);
        e.extend_from_slice(&[0xBB; 64]);
        e
    }

    #[test]
    fn decodes_v0_and_v1_tx_account_keys_and_zero_alloc_slices() {
        let keys_v0 = decode_tx_account_keys(&sample_entries()).unwrap();
        assert_eq!(keys_v0.len(), 1);
        assert_eq!(keys_v0[0], vec![[0x11; 32], [0x22; 32]]);

        let keys_v1 = decode_tx_account_keys(&sample_entries_v1()).unwrap();
        assert_eq!(keys_v1.len(), 1);
        assert_eq!(keys_v1[0], vec![[0x11; 32], [0x22; 32], [0x33; 32]]);

        let mut writable = Vec::new();
        let cnt = for_each_shred_tx(&sample_entries_v1(), |sl| {
            assert_eq!(sl.raw_tx[0], 0x81);
            sl.for_each_writable_key(|k| writable.push(k));
        })
        .unwrap();
        assert_eq!(cnt, 1);
        // req=2, ro_s=1 -> idx 0 writable signed, idx 1 readonly signed, idx 2 writable unsigned:
        assert_eq!(writable, vec![[0x11; 32], [0x33; 32]]);

        let entries_v1 = sample_entries_v1();
        let idxs = index_shred_txs(&entries_v1).unwrap();
        assert_eq!(idxs.len(), 1);
        let sl = ShredTxSlice::from_index(&entries_v1, &idxs[0]).unwrap();
        assert_eq!(sl.num_keys, 3);
        assert_eq!(sl.raw_tx[0], 0x81);
        assert_eq!(sl.key_at(2), Some([0x33; 32]));
    }

    #[test]
    fn v1_truncated_signature_rejected() {
        let e = sample_entries_v1();
        assert!(decode_tx_account_keys(&e[..e.len() - 10]).is_none());
    }

    #[test]
    fn mixed_v0_v1_entry_decodes() {
        let mut e = Vec::new();
        push_u64(&mut e, 1);
        e.extend_from_slice(&1u64.to_le_bytes());
        e.extend_from_slice(&[7u8; 32]);
        push_u64(&mut e, 2);
        push_sv(&mut e, 1);
        e.extend_from_slice(&[0xAA; 64]);
        e.push(0x80);
        e.extend_from_slice(&[1, 0, 0]);
        push_sv(&mut e, 1);
        e.extend_from_slice(&[0x77; 32]);
        e.extend_from_slice(&[0x33; 32]);
        push_sv(&mut e, 0);
        push_sv(&mut e, 0);
        e.push(0x81);
        e.extend_from_slice(&[1, 0, 0]);
        e.extend_from_slice(&0u32.to_le_bytes());
        e.extend_from_slice(&[0x55; 32]);
        e.push(0);
        e.push(2);
        e.extend_from_slice(&[0x88; 32]);
        e.extend_from_slice(&[0x99; 32]);
        e.extend_from_slice(&[0xAA; 64]);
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
        e.push(0x81);
        assert!(decode_tx_account_keys(&e).is_none());
    }

    #[test]
    fn dex_program_filter_and_touches_work() {
        let f = dex_program_filter();
        assert_eq!(f.len(), 6);
        let wp = account_from_base58(arb_dex_parsers::ORCA_WHIRLPOOL_PROGRAM).unwrap();
        assert!(f.contains(&wp));
        // Aggregator routers are out of scope: only wired DEX programs are matched.
        for router in [
            "JUP6LkbZbjS1jKKwapdHNy74zcZ3tLUZoi5QNyVTaV4",
            "DF1ow4tspfHX9JwWJsAb9epbkA8hmpSEAtxXy1V27QBH",
            "T1TANpTeScyeqVzzgNViGDNrkQ6qHz9KrSBS4aNXvGT",
            "6m2CDdhRgxpH4WjvdzxAYbGxwdGUz5MziiL5jek2kBma",
        ] {
            let r = account_from_base58(router).unwrap();
            assert!(!f.contains(&r));
            assert!(!tx_touches(&[[0xAA; 32], r], &f));
        }
        assert!(tx_touches(&[[0xAA; 32], wp], &f));
        assert!(!tx_touches(&[[0xAA; 32], [0xBB; 32]], &f));
    }

    #[test]
    fn strict_bounds_reject_trailing_garbage_non_minimal_shortvec_and_invalid_v1_headers() {
        // 1. Trailing garbage rejected (fixes mid-slot resync false positives)
        let mut with_tail = sample_entries_v1();
        with_tail.push(0x00);
        assert!(for_each_shred_tx(&with_tail, |_| {}).is_err());

        // 2. Zero entries rejected
        let mut zero_entries = Vec::new();
        push_u64(&mut zero_entries, 0);
        assert!(for_each_shred_tx(&zero_entries, |_| {}).is_err());

        // 3. Huge n_entries rejected before looping
        let mut huge_entries = Vec::new();
        push_u64(&mut huge_entries, 5_000);
        assert!(for_each_shred_tx(&huge_entries, |_| {}).is_err());

        // 4. Non-minimal compact-u16 trailing 0x00 rejected
        let mut bad_sv = Cursor {
            buf: &[0x81, 0x00],
            pos: 0,
        };
        assert_eq!(bad_sv.short_len(), None);
        let mut ovf_sv = Cursor {
            buf: &[0x80, 0x80, 0x04],
            pos: 0,
        };
        assert_eq!(ovf_sv.short_len(), None);

        // 5. Invalid v1 config mask (high bit set) rejected
        let mut bad_mask = sample_entries_v1();
        // entry head (8 + 8 + 32 + 8 = 56), prefix (56), hdr (57..60), mask (60..64)
        bad_mask[60..64].copy_from_slice(&0x20u32.to_le_bytes());
        assert!(for_each_shred_tx(&bad_mask, |_| {}).is_err());

        // 6. Partial v1 mask (bit 0 set without bit 1) rejected
        let mut bad_pair = sample_entries_v1();
        bad_pair[60..64].copy_from_slice(&0x01u32.to_le_bytes());
        assert!(for_each_shred_tx(&bad_pair, |_| {}).is_err());

        // 7. Invalid v1 prog_idx >= n_addr rejected
        let mut bad_pid = sample_entries_v1();
        // 56 + 1 + 3 + 4 + 32 + 1 + 1 + 3*32 + 16 = 210
        bad_pid[210] = 3; // n_addr == 3 -> OOB!
        assert!(for_each_shred_tx(&bad_pid, |_| {}).is_err());
    }

    #[test]
    fn deterministic_10000_mutation_fuzz_shred_parsers_never_panic() {
        let base_v0 = sample_entries();
        let base_v1 = sample_entries_v1();
        let mut asm = crate::shreds_udp::ShredUdpAssembler::new(
            crate::shreds_udp::ShredUdpRecoveryMode::DataOnly,
            false,
            true,
        );
        let stats = crate::shreds_udp::ShredUdpStats::default();
        let mut rng: u64 = 0xD1B5_4A32_D192_ED03;
        let mut next = || -> u64 {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            rng
        };

        for iter in 0..10_000usize {
            let buf: Vec<u8> = match iter % 4 {
                0 => {
                    let mut m = base_v1.clone();
                    let flips = 1 + (next() as usize % 4);
                    for _ in 0..flips {
                        let idx = next() as usize % m.len();
                        m[idx] = (next() & 0xFF) as u8;
                    }
                    if next() % 3 == 0 {
                        m.truncate(next() as usize % m.len());
                    }
                    m
                }
                1 => {
                    let mut m = base_v0.clone();
                    let flips = 1 + (next() as usize % 4);
                    for _ in 0..flips {
                        let idx = next() as usize % m.len();
                        m[idx] = (next() & 0xFF) as u8;
                    }
                    if next() % 3 == 0 {
                        m.truncate(next() as usize % m.len());
                    }
                    m
                }
                _ => {
                    let len = (next() as usize) % 280;
                    (0..len).map(|_| (next() & 0xFF) as u8).collect()
                }
            };
            let _ = for_each_shred_tx(&buf, |_| {});
            let _ = crate::shred_dirty::extract_tx_writable_static_keys(&buf);
            let _ = crate::shreds_udp::parse_merkle_shred(&buf);
            let _ = asm.ingest_packet(&buf, None, &stats);
        }
    }
}
