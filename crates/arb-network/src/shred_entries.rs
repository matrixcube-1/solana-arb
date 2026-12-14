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

impl<'a> ShredTxSlice<'a> {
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
        arb_dex_parsers::METEORA_POOLS_PROGRAM,
        arb_dex_parsers::PUMPSWAP_PROGRAM,
        "JUP6LkbZbjS1jKKwapdHNy74zcZ3tLUZoi5QNyVTaV4",
        "DF1ow4tspfHX9JwWJsAb9epbkA8hmpSEAtxXy1V27QBH",
        "T1TANpTeScyeqVzzgNViGDNrkQ6qHz9KrSBS4aNXvGT",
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
    if n_sigs > 20 {
        return Err("v1 sigs len");
    }
    let mask = u32::from_le_bytes(
        c.take(4)
            .ok_or("v1 cfg mask")?
            .try_into()
            .map_err(|_| "v1 cfg")?,
    );
    c.skip(32).ok_or("v1 lifetime")?;
    let n_ixs = c.u8().ok_or("v1 n_ixs")? as usize;
    let n_addr = c.u8().ok_or("v1 n_addr")? as usize;
    let keys_bytes = c
        .take(n_addr.checked_mul(32).ok_or("v1 addrs ovf")?)
        .ok_or("v1 addrs")?;
    c.skip(mask.count_ones() as usize * 4)
        .ok_or("v1 cfg values")?;
    let hdrs = c.take(n_ixs * 4).ok_or("v1 ix hdrs")?;
    for i in 0..n_ixs {
        let h = &hdrs[i * 4..i * 4 + 4];
        let payload = h[1] as usize + u16::from_le_bytes([h[2], h[3]]) as usize;
        c.skip(payload).ok_or("v1 ix payload")?;
    }
    c.skip(n_sigs.checked_mul(64).ok_or("v1 sigs ovf")?)
        .ok_or("v1 sigs")?;
    let raw_tx = c.buf.get(tx_start..c.pos).ok_or("v1 raw_tx slice")?;
    let w_s_end = n_sigs.saturating_sub(n_ro_s).min(n_addr);
    let w_u_end = n_addr.saturating_sub(n_ro_u).max(n_sigs.min(n_addr));
    Ok(ShredTxSlice {
        raw_tx,
        keys_bytes,
        num_keys: n_addr,
        writable_signed_end: w_s_end,
        num_req_sigs: n_sigs.min(n_addr),
        writable_unsigned_end: w_u_end,
    })
}

fn walk_slice<'a, F>(c: &mut Cursor<'a>, mut f: F) -> Result<usize, &'static str>
where
    F: FnMut(ShredTxSlice<'a>),
{
    let n_entries = c.u64().ok_or("len(entries)")? as usize;
    let mut total_txs = 0usize;
    for _ in 0..n_entries {
        c.skip(8 + 32).ok_or("entry head")?;
        let n_txs = c.u64().ok_or("len(txs)")? as usize;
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
    Ok(total_txs)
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
        assert_eq!(f.len(), 10);
        let wp = account_from_base58(arb_dex_parsers::ORCA_WHIRLPOOL_PROGRAM).unwrap();
        let jup_v6 = account_from_base58("JUP6LkbZbjS1jKKwapdHNy74zcZ3tLUZoi5QNyVTaV4").unwrap();
        let dflow = account_from_base58("DF1ow4tspfHX9JwWJsAb9epbkA8hmpSEAtxXy1V27QBH").unwrap();
        let titan = account_from_base58("T1TANpTeScyeqVzzgNViGDNrkQ6qHz9KrSBS4aNXvGT").unwrap();
        let okx = account_from_base58("6m2CDdhRgxpH4WjvdzxAYbGxwdGUz5MziiL5jek2kBma").unwrap();
        assert!(f.contains(&wp));
        assert!(f.contains(&jup_v6));
        assert!(f.contains(&dflow));
        assert!(f.contains(&titan));
        // The closed OKX V1 router can never appear in a live transaction.
        assert!(!f.contains(&okx));
        assert!(tx_touches(&[[0xAA; 32], wp], &f));
        assert!(tx_touches(&[[0xAA; 32], dflow], &f));
        assert!(!tx_touches(&[[0xAA; 32], [0xBB; 32]], &f));
    }
}
