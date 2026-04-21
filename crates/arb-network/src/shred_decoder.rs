//! Lightweight Solana shred header parser.
//!
//! # Wire-format discovery — 2026-04-20 (empirical)
//!
//! We initially assumed AllenHark ShredStream datagrams are raw Solana
//! shreds concatenated back-to-back (this is what their Rust sample in
//! the dashboard suggests: `Shred::from_slice(&buf[..len])`).
//!
//! Live capture on 18.199.22.32 proved that assumption wrong. Every
//! datagram observed (sizes 6.9 KB, 29.9 KB, 61.1 KB) begins with an
//! AllenHark-specific framing header:
//!
//! ```text
//!   0..4   : magic     `7c 71 b5 18`   (little-endian u32 = 0x18b5717c)
//!   4..8   : reserved  `00 00 00 00`   (version? always zero)
//!   8..16  : count     u64 LE          (48 / 42 / 8 — meaning TBD: entries?)
//!   16..24 : seq_or_slot u64 LE        (5501 / 15001 / 8994 — NOT a mainnet
//!                                       Solana slot which is ~330M in 2026)
//!   24..56 : hash      32 B            (entry_hash / block_hash?)
//!   56..64 : constant  `01 00..00`     (always 1 — entry.num_hashes?)
//!   64..   : payload   (looks like a Solana `Transaction` — starts with
//!                       num_signatures=2, then 2 × 64 B signatures, then
//!                       message header bytes)
//! ```
//!
//! The `0x18b5717c` magic is documented nowhere in AllenHark's public
//! docs or the Rust sample in their dashboard. We opened a support
//! ticket to get the exact framing spec. Until then this module keeps
//! the original `ShredHeader::parse` for the **raw Solana shred** format
//! (still useful if we ever integrate with Jito ShredStream which *does*
//! send raw shreds) plus `AH_FRAMING_MAGIC` + `AhFramingHeader` for the
//! AllenHark path.
//!
//! # What this module does NOT do
//!
//! This module does not reach into Solana's `ShredData` / `ShredCode`
//! type-specific bodies. That would pull in hundreds of crates via
//! `solana-ledger`; we defer to a downstream decoder crate once we can
//! confirm the AH framing spec.
//!
//! Intentionally **does not** depend on `solana-ledger` (which would pull
//! in hundreds of crates). We only read the common prefix of every shred
//! variant, which is enough to do three things:
//!
//! 1. Split an AllenHark UDP datagram (multiple shreds concatenated with
//!    possible IP-fragment reassembly) into individual shreds.
//! 2. Extract `(slot, index, fec_set_index, variant, is_data)` per shred.
//! 3. Forward the payload to a downstream decoder that *does* know how
//!    to parse Solana transactions (`solana-ledger`, `solana-entry`).
//!
//! # Shred layout — common prefix (legacy + merkle variants)
//!
//! ```text
//!   0  .. 64   : ed25519 signature
//!   64         : variant byte
//!                   0x5a        → legacy code
//!                   0xa5        → legacy data
//!                   0x40 ..0x4f → merkle code        (no chaining)
//!                   0x60 ..0x6f → merkle code chained
//!                   0x80 ..0x8f → merkle data
//!                   0x90 ..0x9f → merkle data chained
//!   65 .. 73   : slot (u64 little-endian)
//!   73 .. 77   : index (u32 little-endian)
//!   77 .. 79   : shred_version (u16 little-endian)
//!   79 .. 83   : fec_set_index (u32 little-endian)
//! ```
//!
//! Source: Agave validator `ledger/src/shred.rs` as of v2.x.
//!
//! # MTU sizing
//!
//! Legacy shreds are 1228 B payload (+ framing). Merkle shreds are 1228 B
//! overall (root hash + proof inside the payload). AllenHark's `tcpdump`
//! capture shows 18-60 KB UDP datagrams: batches of ~15-50 shreds
//! concatenated back-to-back. We try successively `SHRED_SIZE = 1228`
//! and `SHRED_SIZE = 1232` and pick whichever yields a clean split.

use std::convert::TryInto;

/// AllenHark ShredStream framing magic, little-endian `0x18b5717c`.
/// Observed on every datagram received from `84.32.223.83:9093` to our
/// whitelisted listener on 2026-04-20. Used by `AhFramingHeader::parse`
/// to gate the rest of the decoder: if the magic is absent we refuse
/// to interpret the datagram (fail-closed).
pub const AH_FRAMING_MAGIC: u32 = 0x18b5_717c;

/// AllenHark framing header total length (bytes 0..64 of each datagram).
pub const AH_FRAMING_HEADER_LEN: usize = 64;

/// Parsed AllenHark framing header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AhFramingHeader {
    pub magic: u32,
    pub version: u32,
    /// Unknown semantic. Empirical values 48 / 42 / 8 on 2026-04-20.
    /// Suspected to be the count of entries carried in the payload.
    pub count: u64,
    /// Unknown semantic. Empirical values 5501 / 15001 / 8994 —
    /// definitely **not** a Solana slot (mainnet slot ≈ 330M in 2026).
    /// Suspected to be a per-stream sequence number or epoch-local slot.
    pub seq_or_slot: u64,
    pub hash: [u8; 32],
    /// Constant `1` observed; possibly `num_hashes` of the first entry.
    pub constant_trailer: u64,
}

impl AhFramingHeader {
    /// Try to parse the 64-byte AllenHark framing header.
    /// Returns `None` if the slice is too short or the magic doesn't
    /// match. **Never panics, never allocates.**
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < AH_FRAMING_HEADER_LEN {
            return None;
        }
        let magic = u32::from_le_bytes(bytes[0..4].try_into().ok()?);
        if magic != AH_FRAMING_MAGIC {
            return None;
        }
        let version = u32::from_le_bytes(bytes[4..8].try_into().ok()?);
        let count = u64::from_le_bytes(bytes[8..16].try_into().ok()?);
        let seq_or_slot = u64::from_le_bytes(bytes[16..24].try_into().ok()?);
        let mut hash = [0u8; 32];
        hash.copy_from_slice(&bytes[24..56]);
        let constant_trailer = u64::from_le_bytes(bytes[56..64].try_into().ok()?);
        Some(Self {
            magic,
            version,
            count,
            seq_or_slot,
            hash,
            constant_trailer,
        })
    }
}

/// Common shred header length (offsets 0..83 inclusive).
pub const SHRED_HEADER_LEN: usize = 83;

/// Legacy shred total size (most common on mainnet).
pub const LEGACY_SHRED_SIZE: usize = 1228;

/// Merkle shred total size (newer validators).
pub const MERKLE_SHRED_SIZE: usize = 1228;

/// Candidate shred sizes tried when splitting a batched datagram.
pub const SHRED_SIZE_CANDIDATES: [usize; 2] = [1228, 1232];

/// One decoded shred header + payload slice.
#[derive(Debug, Clone)]
pub struct ShredHeader<'a> {
    pub variant: u8,
    pub slot: u64,
    pub index: u32,
    pub shred_version: u16,
    pub fec_set_index: u32,
    pub is_data: bool,
    pub is_merkle: bool,
    /// Full shred bytes (header + payload), zero-copy slice into the
    /// original datagram buffer.
    pub raw: &'a [u8],
}

impl<'a> ShredHeader<'a> {
    /// Parse a single shred from a byte slice. Returns `None` if the
    /// slice is too short or the variant byte is not recognised.
    pub fn parse(bytes: &'a [u8]) -> Option<Self> {
        if bytes.len() < SHRED_HEADER_LEN {
            return None;
        }
        let variant = bytes[64];
        let (is_data, is_merkle) = classify_variant(variant)?;
        let slot = u64::from_le_bytes(bytes[65..73].try_into().ok()?);
        let index = u32::from_le_bytes(bytes[73..77].try_into().ok()?);
        let shred_version = u16::from_le_bytes(bytes[77..79].try_into().ok()?);
        let fec_set_index = u32::from_le_bytes(bytes[79..83].try_into().ok()?);
        Some(Self {
            variant,
            slot,
            index,
            shred_version,
            fec_set_index,
            is_data,
            is_merkle,
            raw: bytes,
        })
    }
}

/// Classify the variant byte.
///
/// Returns `(is_data, is_merkle)`. Returns `None` for unknown variants.
///
/// The `resigned` variants (`0x70..=0x7f` and `0xb0..=0xbf`) were empirically
/// observed on the AllenHark ShredStream live feed on 2026-04-21 (23 %
/// of merkle-code traffic, 23 % of merkle-data traffic). They correspond to
/// Agave v2.x re-signed merkle chained shreds.
#[inline]
pub fn classify_variant(variant: u8) -> Option<(bool, bool)> {
    match variant {
        0x5a => Some((false, false)),          // legacy code
        0xa5 => Some((true, false)),           // legacy data
        0x40..=0x4f => Some((false, true)),    // merkle code
        0x60..=0x6f => Some((false, true)),    // merkle code chained
        0x70..=0x7f => Some((false, true)),    // merkle code chained resigned
        0x80..=0x8f => Some((true, true)),     // merkle data
        0x90..=0x9f => Some((true, true)),     // merkle data chained
        0xb0..=0xbf => Some((true, true)),     // merkle data chained resigned
        _ => None,
    }
}

/// Statistics about a decoded datagram.
#[derive(Debug, Default, Clone)]
pub struct DatagramDecode {
    pub total_bytes: usize,
    pub shreds_parsed: usize,
    pub data_shreds: usize,
    pub coding_shreds: usize,
    pub legacy_shreds: usize,
    pub merkle_shreds: usize,
    pub first_slot: Option<u64>,
    pub last_slot: Option<u64>,
    pub trailing_bytes: usize,
    pub chosen_stride: Option<usize>,
}

/// Split a UDP datagram into consecutive shreds, trying each candidate
/// stride in turn. The first stride that yields >=1 cleanly-parsing
/// shred at offset 0 wins. Returns decoded metadata + a callback-ready
/// list of (offset, stride) you can use to dispatch the full payload
/// slice for each shred.
pub fn decode_datagram<F>(data: &[u8], mut on_shred: F) -> DatagramDecode
where
    F: FnMut(ShredHeader<'_>),
{
    let mut stats = DatagramDecode {
        total_bytes: data.len(),
        ..Default::default()
    };

    for &stride in &SHRED_SIZE_CANDIDATES {
        if data.len() < stride {
            continue;
        }
        if let Some(first) = ShredHeader::parse(&data[..stride]) {
            // Lock-in this stride and walk forward.
            stats.chosen_stride = Some(stride);
            update_counters(&mut stats, &first);
            on_shred(first);

            let mut offset = stride;
            while offset + stride <= data.len() {
                if let Some(h) = ShredHeader::parse(&data[offset..offset + stride]) {
                    update_counters(&mut stats, &h);
                    on_shred(h);
                    offset += stride;
                } else {
                    // Corrupted or unknown variant mid-datagram; stop.
                    break;
                }
            }
            stats.trailing_bytes = data.len() - offset;
            return stats;
        }
    }
    // No stride worked at offset 0 — return empty-ish stats.
    stats
}

#[inline]
fn update_counters(stats: &mut DatagramDecode, h: &ShredHeader<'_>) {
    stats.shreds_parsed += 1;
    if h.is_data {
        stats.data_shreds += 1;
    } else {
        stats.coding_shreds += 1;
    }
    if h.is_merkle {
        stats.merkle_shreds += 1;
    } else {
        stats.legacy_shreds += 1;
    }
    if stats.first_slot.is_none() {
        stats.first_slot = Some(h.slot);
    }
    stats.last_slot = Some(h.slot);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn craft_shred(stride: usize, variant: u8, slot: u64, index: u32, fec: u32) -> Vec<u8> {
        let mut buf = vec![0u8; stride];
        buf[64] = variant;
        buf[65..73].copy_from_slice(&slot.to_le_bytes());
        buf[73..77].copy_from_slice(&index.to_le_bytes());
        buf[77..79].copy_from_slice(&42u16.to_le_bytes());
        buf[79..83].copy_from_slice(&fec.to_le_bytes());
        buf
    }

    #[test]
    fn parse_legacy_data_shred() {
        let bytes = craft_shred(1228, 0xa5, 300_000_000, 17, 16);
        let h = ShredHeader::parse(&bytes).expect("parse ok");
        assert_eq!(h.variant, 0xa5);
        assert_eq!(h.slot, 300_000_000);
        assert_eq!(h.index, 17);
        assert_eq!(h.shred_version, 42);
        assert_eq!(h.fec_set_index, 16);
        assert!(h.is_data);
        assert!(!h.is_merkle);
    }

    #[test]
    fn parse_legacy_code_shred() {
        let bytes = craft_shred(1228, 0x5a, 1, 0, 0);
        let h = ShredHeader::parse(&bytes).unwrap();
        assert!(!h.is_data);
        assert!(!h.is_merkle);
    }

    #[test]
    fn parse_merkle_data_chained() {
        let bytes = craft_shred(1228, 0x93, 12345, 5, 4);
        let h = ShredHeader::parse(&bytes).unwrap();
        assert!(h.is_data);
        assert!(h.is_merkle);
    }

    #[test]
    fn parse_rejects_unknown_variant() {
        let bytes = craft_shred(1228, 0x00, 0, 0, 0);
        assert!(ShredHeader::parse(&bytes).is_none());
    }

    #[test]
    fn parse_merkle_code_chained_resigned() {
        // 0x76 = merkle code chained + resigned — observed live on
        // AllenHark ShredStream 2026-04-21 (fanout 6, chained, resigned).
        let bytes = craft_shred(1228, 0x76, 414_699_935, 575, 544);
        let h = ShredHeader::parse(&bytes).unwrap();
        assert_eq!(h.variant, 0x76);
        assert!(!h.is_data);
        assert!(h.is_merkle);
    }

    #[test]
    fn parse_merkle_data_chained_resigned() {
        // 0xb6 = merkle data chained + resigned — observed live on
        // AllenHark ShredStream 2026-04-21.
        let bytes = craft_shred(1228, 0xb6, 414_699_935, 561, 544);
        let h = ShredHeader::parse(&bytes).unwrap();
        assert_eq!(h.variant, 0xb6);
        assert!(h.is_data);
        assert!(h.is_merkle);
    }

    #[test]
    fn parse_rejects_short_slice() {
        let bytes = vec![0u8; 82];
        assert!(ShredHeader::parse(&bytes).is_none());
    }

    #[test]
    fn decode_datagram_multi_shred() {
        // Pack 5 shreds × 1228 B = 6140 B
        let shreds: Vec<Vec<u8>> = (0..5u32)
            .map(|i| craft_shred(1228, 0xa5, 100, i, 0))
            .collect();
        let datagram: Vec<u8> = shreds.into_iter().flatten().collect();
        let mut collected = Vec::new();
        let stats = decode_datagram(&datagram, |h| collected.push(h.index));
        assert_eq!(stats.shreds_parsed, 5);
        assert_eq!(stats.data_shreds, 5);
        assert_eq!(stats.chosen_stride, Some(1228));
        assert_eq!(collected, vec![0, 1, 2, 3, 4]);
        assert_eq!(stats.trailing_bytes, 0);
    }

    #[test]
    fn decode_datagram_mixed_slot_and_variant() {
        let mut datagram = Vec::new();
        datagram.extend(craft_shred(1228, 0xa5, 10, 0, 0));
        datagram.extend(craft_shred(1228, 0x5a, 10, 0, 0));
        datagram.extend(craft_shred(1228, 0x88, 11, 0, 0));
        let stats = decode_datagram(&datagram, |_| {});
        assert_eq!(stats.shreds_parsed, 3);
        assert_eq!(stats.data_shreds, 2); // 0xa5 + 0x88
        assert_eq!(stats.coding_shreds, 1); // 0x5a
        assert_eq!(stats.legacy_shreds, 2); // 0xa5 + 0x5a
        assert_eq!(stats.merkle_shreds, 1); // 0x88
        assert_eq!(stats.first_slot, Some(10));
        assert_eq!(stats.last_slot, Some(11));
    }

    // ── AllenHark framing header tests ───────────────────────────────
    //
    // Golden-vector: first 64 bytes of datagram 1 captured on 2026-04-20
    // from 84.32.223.83:9093 → 18.199.22.32:8001.
    const AH_DG1_FIRST_64: [u8; 64] = [
        0x7c, 0x71, 0xb5, 0x18, 0x00, 0x00, 0x00, 0x00,
        0x30, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x7d, 0x15, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x57, 0xbe, 0x03, 0x4f, 0x16, 0x1e, 0x95, 0x8e,
        0x9c, 0x77, 0x7f, 0xf6, 0x64, 0xa4, 0x63, 0x78,
        0x59, 0xcc, 0x9e, 0x12, 0x07, 0xf5, 0x73, 0xb8,
        0xf1, 0xb9, 0xf9, 0x47, 0x3d, 0x80, 0xde, 0x21,
        0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    ];

    #[test]
    fn parse_ah_framing_header_golden_vector() {
        let h = AhFramingHeader::parse(&AH_DG1_FIRST_64).expect("magic ok");
        assert_eq!(h.magic, AH_FRAMING_MAGIC);
        assert_eq!(h.version, 0);
        assert_eq!(h.count, 48);
        assert_eq!(h.seq_or_slot, 5501);
        assert_eq!(h.constant_trailer, 1);
        assert_eq!(h.hash[0], 0x57);
        assert_eq!(h.hash[31], 0x21);
    }

    #[test]
    fn parse_ah_framing_header_rejects_wrong_magic() {
        let mut bytes = AH_DG1_FIRST_64;
        bytes[0] = 0xff;
        assert!(AhFramingHeader::parse(&bytes).is_none());
    }

    #[test]
    fn parse_ah_framing_header_rejects_short_slice() {
        assert!(AhFramingHeader::parse(&[0u8; 63]).is_none());
    }

    #[test]
    fn decode_datagram_refuses_when_first_shred_invalid() {
        // First byte of variant is garbage → no candidate stride works.
        let mut datagram = vec![0u8; 1228];
        datagram[64] = 0x01;
        let stats = decode_datagram(&datagram, |_| {});
        assert_eq!(stats.shreds_parsed, 0);
        assert_eq!(stats.chosen_stride, None);
    }
}
