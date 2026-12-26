//! Native pure-Rust ERPC Premium Mesh Raw Shreds UDP receiver, Merkle verifier,
//! multi-region deduplicator, and fail-closed `Vec<Entry>` assembler.
//!
//! Zero external crate additions (`Cargo.lock` untouched):
//! - Uses stdlib `UdpSocket` + Linux `libc::recvmmsg` batched zero-alloc receive (`64` datagrams/call).
//! - Built-in FIPS 180-4 SHA-256 for exact Agave Merkle root reconstruction (all 6 Merkle variants:
//!   `0x80`/`0x90`/`0xb0` data, `0x40`/`0x60`/`0x70` coding, chained & resigned).
//! - Built-in GF($2^8$) Reed-Solomon (`RS(32,32)`, polynomial `0x11d`, systematic Vandermonde)
//!   for optional `recover` mode.
//! - Ed25519 leader signature verification amortized 1× per `(slot, fec_set_index)` FEC set via
//!   already-locked `solana_sdk::signature::Signature::verify` (enabled under `feature = "grpc"`).
//! - Strictly bounded ring memory (`64` slots × `256` FEC sets) and slot-window anti-DoS filtering.

use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use tokio::sync::{mpsc, watch};

use crate::leader_schedule::LeaderScheduleTracker;
use crate::shred_dirty::{now_mono_slot_ms, observe_slot_first_seen_global_at};
use crate::shred_entries::{for_each_shred_tx, index_shred_txs, is_zero_entry_block_marker};
use crate::shredstream_grpc::ShredBatch;

/// Maximum UDP datagram payload accepted for an Agave shred.
pub const MAX_SHRED_PACKET_LEN: usize = 1_232;
/// Minimum valid Agave Merkle data shred header size (`64` sig + `19` common + `5` data).
pub const MIN_DATA_SHRED_LEN: usize = 88;
/// Minimum valid Agave Merkle coding shred header size (`64` sig + `19` common + `6` coding).
pub const MIN_CODING_SHRED_LEN: usize = 89;

const DATA_SHRED_PAYLOAD_OFFSET: usize = 88;
const MAX_DATA_SHRED_PAYLOAD: usize = MAX_SHRED_PACKET_LEN - DATA_SHRED_PAYLOAD_OFFSET;
const CODING_SHRED_HEADER_END: usize = 89;
const MERKLE_PROOF_ENTRY_SIZE: usize = 20;
const CHAINED_MERKLE_ROOT_SIZE: usize = 32;
const ED25519_SIG_SIZE: usize = 64;

const DATA_FLAG_COMPLETE: u8 = 0x40;
const DATA_LEAF_PREFIX: &[u8] = b"\x00SOLANA_MERKLE_SHREDS_LEAF";
const MERKLE_NODE_PREFIX: &[u8] = b"\x01SOLANA_MERKLE_SHREDS_NODE";

const MAX_ACTIVE_SLOTS: usize = 64;
const MAX_FEC_SETS_PER_SLOT: usize = 256;
const MAX_SHREDS_PER_SLOT: usize = 8_192;
const SLOT_WINDOW_BEHIND: u64 = 2;
const SLOT_WINDOW_AHEAD: u64 = 16;
const DEFAULT_SO_RCVBUF_BYTES: usize = 134_217_728; // 128 MiB

/// Recovery strategy for missing shreds within an FEC set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShredUdpRecoveryMode {
    /// Emit contiguous segments strictly from received data shreds (lowest latency, fail-closed on gap).
    DataOnly,
    /// Reconstruct missing data shreds via GF(2^8) RS(k,m) once >= `num_data` distinct shreds arrive.
    Recover,
}

impl ShredUdpRecoveryMode {
    pub fn from_config_str(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "data_only" | "data-only" | "dataonly" => Some(Self::DataOnly),
            "recover" | "fec" | "rs" => Some(Self::Recover),
            _ => None,
        }
    }
}

/// Runtime configuration for [`run_udp_shreds_receiver`].
#[derive(Debug, Clone)]
pub struct ShredUdpConfig {
    pub bind_addr: SocketAddr,
    pub allow_ips: Vec<IpAddr>,
    pub recovery_mode: ShredUdpRecoveryMode,
    pub verify_sig: bool,
    pub allow_unscheduled_boot: bool,
    pub so_rcvbuf_bytes: usize,
    /// Linux `SO_BUSY_POLL` spin window in microseconds (`0` = disabled).
    pub busy_poll_us: u32,
}

impl Default for ShredUdpConfig {
    fn default() -> Self {
        Self {
            bind_addr: "0.0.0.0:10001".parse().expect("valid default bind addr"),
            allow_ips: Vec::new(),
            recovery_mode: ShredUdpRecoveryMode::DataOnly,
            verify_sig: true,
            allow_unscheduled_boot: true,
            so_rcvbuf_bytes: DEFAULT_SO_RCVBUF_BYTES,
            busy_poll_us: 0,
        }
    }
}

/// Lock-free telemetry counters exported by the UDP Raw Shreds thread.
#[derive(Debug, Default)]
pub struct ShredUdpStats {
    pub rx_packets: AtomicU64,
    pub source_rejected: AtomicU64,
    pub parse_rejected: AtomicU64,
    pub out_of_window: AtomicU64,
    pub dedup_dropped: AtomicU64,
    pub sig_verified_fec: AtomicU64,
    pub sig_unscheduled: AtomicU64,
    pub sig_rejected: AtomicU64,
    pub fec_recovered_shreds: AtomicU64,
    pub fec_recover_failed: AtomicU64,
    pub batches_emitted: AtomicU64,
    pub segments_invalid_dropped: AtomicU64,
    pub channel_dropped: AtomicU64,
    pub kernel_rcvbuf_bytes: AtomicU64,
}

// ============================================================================
// SHA-256: hardware SHA-NI/AVX2 via `solana_sdk::hash::hashv` (`feature = "grpc"`),
// with pure-Rust FIPS 180-4 fallback (`not(feature = "grpc")`)
// ============================================================================

#[cfg(any(not(feature = "grpc"), test))]
const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

#[cfg(any(not(feature = "grpc"), test))]
struct Sha256 {
    state: [u32; 8],
    buf: [u8; 64],
    buf_len: usize,
    total_len: u64,
}

#[cfg(any(not(feature = "grpc"), test))]
impl Sha256 {
    #[inline]
    fn new() -> Self {
        Self {
            state: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a,
                0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
            ],
            buf: [0u8; 64],
            buf_len: 0,
            total_len: 0,
        }
    }

    #[inline]
    fn compress(state: &mut [u32; 8], block: &[u8; 64]) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                block[i * 4],
                block[i * 4 + 1],
                block[i * 4 + 2],
                block[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(SHA256_K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        state[0] = state[0].wrapping_add(a);
        state[1] = state[1].wrapping_add(b);
        state[2] = state[2].wrapping_add(c);
        state[3] = state[3].wrapping_add(d);
        state[4] = state[4].wrapping_add(e);
        state[5] = state[5].wrapping_add(f);
        state[6] = state[6].wrapping_add(g);
        state[7] = state[7].wrapping_add(h);
    }

    fn update(&mut self, mut data: &[u8]) {
        self.total_len = self.total_len.wrapping_add(data.len() as u64);
        if self.buf_len > 0 {
            let take = (64 - self.buf_len).min(data.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
            self.buf_len += take;
            data = &data[take..];
            if self.buf_len == 64 {
                Self::compress(&mut self.state, &self.buf);
                self.buf_len = 0;
            }
        }
        while data.len() >= 64 {
            let block: &[u8; 64] = data[..64].try_into().unwrap();
            Self::compress(&mut self.state, block);
            data = &data[64..];
        }
        if !data.is_empty() {
            self.buf[..data.len()].copy_from_slice(data);
            self.buf_len = data.len();
        }
    }

    fn finalize(mut self) -> [u8; 32] {
        let bit_len = self.total_len.wrapping_mul(8);
        self.buf[self.buf_len] = 0x80;
        self.buf_len += 1;
        if self.buf_len > 56 {
            self.buf[self.buf_len..64].fill(0);
            Self::compress(&mut self.state, &self.buf);
            self.buf_len = 0;
        }
        self.buf[self.buf_len..56].fill(0);
        self.buf[56..64].copy_from_slice(&bit_len.to_be_bytes());
        Self::compress(&mut self.state, &self.buf);
        let mut out = [0u8; 32];
        for (i, word) in self.state.iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
        }
        out
    }
}

#[cfg(any(not(feature = "grpc"), test))]
#[inline]
fn sha256_slices_scalar(parts: &[&[u8]]) -> [u8; 32] {
    let mut h = Sha256::new();
    for p in parts {
        h.update(p);
    }
    h.finalize()
}

#[cfg(feature = "grpc")]
#[inline]
fn sha256_slices(parts: &[&[u8]]) -> [u8; 32] {
    solana_sdk::hash::hashv(parts).to_bytes()
}

#[cfg(not(feature = "grpc"))]
#[inline]
fn sha256_slices(parts: &[&[u8]]) -> [u8; 32] {
    sha256_slices_scalar(parts)
}

// ============================================================================
// Pure-Rust GF(2^8) Reed-Solomon RS(k, m) (poly 0x11d, systematic Vandermonde)
// ============================================================================

struct GfTables {
    exp: [u8; 512],
    log: [u8; 256],
}

fn gf_tables() -> &'static GfTables {
    static TABLES: OnceLock<GfTables> = OnceLock::new();
    TABLES.get_or_init(|| {
        let mut exp = [0u8; 512];
        let mut log = [0u8; 256];
        let mut x: u16 = 1;
        for i in 0..255usize {
            exp[i] = x as u8;
            log[x as usize] = i as u8;
            x <<= 1;
            if (x & 0x100) != 0 {
                x ^= 0x11d;
            }
        }
        for i in 255..512 {
            exp[i] = exp[i - 255];
        }
        GfTables { exp, log }
    })
}

#[inline]
fn gf_mul(t: &GfTables, a: u8, b: u8) -> u8 {
    if a == 0 || b == 0 {
        0
    } else {
        t.exp[usize::from(t.log[usize::from(a)]) + usize::from(t.log[usize::from(b)])]
    }
}

#[inline]
fn gf_inv(t: &GfTables, a: u8) -> Option<u8> {
    if a == 0 {
        None
    } else {
        Some(t.exp[255 - usize::from(t.log[usize::from(a)])])
    }
}

#[inline]
fn gf_pow(t: &GfTables, a: u8, p: usize) -> u8 {
    if p == 0 {
        return 1;
    }
    if a == 0 {
        return 0;
    }
    t.exp[(usize::from(t.log[usize::from(a)]) * p) % 255]
}

fn mat_inv_gf256(t: &GfTables, mat: &[Vec<u8>]) -> Option<Vec<Vec<u8>>> {
    let n = mat.len();
    let mut aug: Vec<Vec<u8>> = Vec::with_capacity(n);
    for (i, row) in mat.iter().enumerate() {
        let mut r = Vec::with_capacity(n * 2);
        r.extend_from_slice(row);
        r.resize(n * 2, 0);
        r[n + i] = 1;
        aug.push(r);
    }
    for col in 0..n {
        let piv = (col..n).find(|&r| aug[r][col] != 0)?;
        if piv != col {
            aug.swap(col, piv);
        }
        let inv = gf_inv(t, aug[col][col])?;
        for v in &mut aug[col][col..2 * n] {
            *v = gf_mul(t, *v, inv);
        }
        let pivot_row = aug[col][col..2 * n].to_vec();
        for (r, row) in aug.iter_mut().enumerate() {
            if r != col && row[col] != 0 {
                let factor = row[col];
                for (dst, &pv) in row[col..2 * n].iter_mut().zip(pivot_row.iter()) {
                    *dst ^= gf_mul(t, factor, pv);
                }
            }
        }
    }
    Some(aug.into_iter().map(|r| r[n..].to_vec()).collect())
}

fn rs_parity_matrix(k: usize, m: usize) -> Option<Vec<Vec<u8>>> {
    let t = gf_tables();
    let mut v_top = vec![vec![0u8; k]; k];
    for (r, row) in v_top.iter_mut().enumerate() {
        for (c, cell) in row.iter_mut().enumerate() {
            *cell = gf_pow(t, r as u8, c);
        }
    }
    let top_inv = mat_inv_gf256(t, &v_top)?;
    let mut parity = vec![vec![0u8; k]; m];
    for (pr, prow) in parity.iter_mut().enumerate() {
        let r = (k + pr) as u8;
        let mut vr = vec![0u8; k];
        for (c, cell) in vr.iter_mut().enumerate() {
            *cell = gf_pow(t, r, c);
        }
        for (c, out_cell) in prow.iter_mut().enumerate() {
            let mut acc = 0u8;
            for (j, &vij) in vr.iter().enumerate() {
                acc ^= gf_mul(t, vij, top_inv[j][c]);
            }
            *out_cell = acc;
        }
    }
    Some(parity)
}

fn rs32_32_parity_matrix() -> &'static [Vec<u8>] {
    static PARITY: OnceLock<Vec<Vec<u8>>> = OnceLock::new();
    PARITY.get_or_init(|| rs_parity_matrix(32, 32).expect("RS(32,32) parity matrix valid"))
}

/// Recover all missing data shards `[0..num_data]` given at least `num_data` distinct
/// shards from `(present_data, present_code)` of equal length `shard_len`.
pub fn rs_recover_data_shards(
    num_data: usize,
    num_coding: usize,
    present_data: &[(usize, &[u8])],
    present_code: &[(usize, &[u8])],
    shard_len: usize,
) -> Option<Vec<(usize, Vec<u8>)>> {
    if num_data == 0
        || num_data > 64
        || num_coding == 0
        || num_coding > 64
        || shard_len == 0
        || present_data.len() + present_code.len() < num_data
    {
        return None;
    }
    let mut data_present = vec![false; num_data];
    for &(idx, bytes) in present_data {
        if idx >= num_data || bytes.len() != shard_len {
            return None;
        }
        data_present[idx] = true;
    }
    let missing: Vec<usize> = (0..num_data).filter(|&i| !data_present[i]).collect();
    if missing.is_empty() {
        return Some(Vec::new());
    }

    let parity_owned;
    let parity: &[Vec<u8>] = if num_data == 32 && num_coding == 32 {
        rs32_32_parity_matrix()
    } else {
        parity_owned = rs_parity_matrix(num_data, num_coding)?;
        &parity_owned
    };

    let t = gf_tables();
    let mut sub_mat: Vec<Vec<u8>> = Vec::with_capacity(num_data);
    let mut sub_shards: Vec<&[u8]> = Vec::with_capacity(num_data);
    for &(idx, bytes) in present_data {
        if sub_mat.len() == num_data {
            break;
        }
        let mut row = vec![0u8; num_data];
        row[idx] = 1;
        sub_mat.push(row);
        sub_shards.push(bytes);
    }
    for &(pos, bytes) in present_code {
        if sub_mat.len() == num_data {
            break;
        }
        if pos >= num_coding || bytes.len() != shard_len {
            return None;
        }
        sub_mat.push(parity[pos].clone());
        sub_shards.push(bytes);
    }
    if sub_mat.len() != num_data {
        return None;
    }

    let inv = mat_inv_gf256(t, &sub_mat)?;
    let mut recovered = Vec::with_capacity(missing.len());
    for target_idx in missing {
        let mut out = vec![0u8; shard_len];
        for (j, &coeff) in inv[target_idx].iter().enumerate() {
            if coeff == 0 {
                continue;
            }
            if coeff == 1 {
                for (d, &s) in out.iter_mut().zip(sub_shards[j].iter()) {
                    *d ^= s;
                }
            } else {
                let log_c = usize::from(t.log[usize::from(coeff)]);
                for (d, &s) in out.iter_mut().zip(sub_shards[j].iter()) {
                    if s != 0 {
                        *d ^= t.exp[log_c + usize::from(t.log[usize::from(s)])];
                    }
                }
            }
        }
        recovered.push((target_idx, out));
    }
    Some(recovered)
}

// ============================================================================
// Wire Parser & Merkle Root Verifier (all 6 Agave Merkle variants)
// ============================================================================

/// Parsed and Merkle-root-computed Agave shred header + slice bounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShredKind {
    Data {
        parent_offset: u16,
        flags: u8,
        size: u16,
    },
    Coding {
        num_data: u16,
        num_coding: u16,
        position: u16,
    },
}

#[derive(Debug, Clone, Copy)]
pub struct ParsedShred<'a> {
    pub raw: &'a [u8],
    pub sig: [u8; ED25519_SIG_SIZE],
    pub variant: u8,
    pub proof_size: u8,
    pub chained: bool,
    pub resigned: bool,
    pub slot: u64,
    pub index: u32,
    pub version: u16,
    pub fec_set_index: u32,
    pub pos_in_fec: usize,
    pub erasure_end: usize,
    pub merkle_root: [u8; 32],
    pub kind: ShredKind,
}

impl<'a> ParsedShred<'a> {
    #[inline]
    pub fn erasure_shard(&self) -> &'a [u8] {
        match self.kind {
            ShredKind::Data { .. } => &self.raw[ED25519_SIG_SIZE..self.erasure_end],
            ShredKind::Coding { .. } => &self.raw[CODING_SHRED_HEADER_END..self.erasure_end],
        }
    }

    #[inline]
    pub fn data_payload(&self) -> Option<&'a [u8]> {
        match self.kind {
            ShredKind::Data { size, .. } => {
                let end = usize::from(size);
                if end >= DATA_SHRED_PAYLOAD_OFFSET && end <= self.erasure_end {
                    Some(&self.raw[DATA_SHRED_PAYLOAD_OFFSET..end])
                } else {
                    None
                }
            }
            ShredKind::Coding { .. } => None,
        }
    }
}

/// Parse an Agave Merkle shred datagram and compute its Merkle root.
/// Rejects non-Merkle variants, truncated/oversized packets, and invalid header/proof bounds.
pub fn parse_merkle_shred(pkt: &[u8]) -> Option<ParsedShred<'_>> {
    if pkt.len() < MIN_DATA_SHRED_LEN || pkt.len() > MAX_SHRED_PACKET_LEN {
        return None;
    }
    let variant = pkt[64];
    let hi = variant & 0xf0;
    let proof_size = variant & 0x0f;
    let (is_data, chained, resigned) = match hi {
        0x80 => (true, false, false),
        0x90 => (true, true, false),
        0xb0 => (true, true, true),
        0x40 => (false, false, false),
        0x60 => (false, true, false),
        0x70 => (false, true, true),
        _ => return None,
    };

    let slot = u64::from_le_bytes(pkt[65..73].try_into().ok()?);
    let index = u32::from_le_bytes(pkt[73..77].try_into().ok()?);
    let version = u16::from_le_bytes(pkt[77..79].try_into().ok()?);
    let fec_set_index = u32::from_le_bytes(pkt[79..83].try_into().ok()?);

    let proof_end = pkt.len().checked_sub(if resigned { ED25519_SIG_SIZE } else { 0 })?;
    let proof_bytes = usize::from(proof_size).checked_mul(MERKLE_PROOF_ENTRY_SIZE)?;
    let proof_start = proof_end.checked_sub(proof_bytes)?;
    let erasure_end =
        proof_start.checked_sub(if chained { CHAINED_MERKLE_ROOT_SIZE } else { 0 })?;

    let (kind, pos_in_fec) = if is_data {
        if index < fec_set_index || erasure_end < DATA_SHRED_PAYLOAD_OFFSET {
            return None;
        }
        let parent_offset = u16::from_le_bytes(pkt[83..85].try_into().ok()?);
        let flags = pkt[85];
        let size = u16::from_le_bytes(pkt[86..88].try_into().ok()?);
        let size_us = usize::from(size);
        if size_us < DATA_SHRED_PAYLOAD_OFFSET || size_us > erasure_end {
            return None;
        }
        let pos = usize::try_from(index - fec_set_index).ok()?;
        if pos >= 64 {
            return None;
        }
        (
            ShredKind::Data {
                parent_offset,
                flags,
                size,
            },
            pos,
        )
    } else {
        if pkt.len() < MIN_CODING_SHRED_LEN || erasure_end <= CODING_SHRED_HEADER_END {
            return None;
        }
        let num_data = u16::from_le_bytes(pkt[83..85].try_into().ok()?);
        let num_coding = u16::from_le_bytes(pkt[85..87].try_into().ok()?);
        let position = u16::from_le_bytes(pkt[87..89].try_into().ok()?);
        if num_data == 0 || num_coding == 0 || num_data > 64 || num_coding > 64 {
            return None;
        }
        if position >= num_coding {
            return None;
        }
        let pos = usize::from(num_data).checked_add(usize::from(position))?;
        (
            ShredKind::Coding {
                num_data,
                num_coding,
                position,
            },
            pos,
        )
    };

    if (pos_in_fec >> usize::from(proof_size)) != 0 {
        return None;
    }

    let mut node = sha256_slices(&[DATA_LEAF_PREFIX, &pkt[ED25519_SIG_SIZE..proof_start]]);
    let mut tree_idx = pos_in_fec;
    for step in 0..usize::from(proof_size) {
        let sib_off = proof_start + step * MERKLE_PROOF_ENTRY_SIZE;
        let sib = &pkt[sib_off..sib_off + MERKLE_PROOF_ENTRY_SIZE];
        let cur = &node[..MERKLE_PROOF_ENTRY_SIZE];
        node = if (tree_idx & 1) == 0 {
            sha256_slices(&[MERKLE_NODE_PREFIX, cur, sib])
        } else {
            sha256_slices(&[MERKLE_NODE_PREFIX, sib, cur])
        };
        tree_idx >>= 1;
    }

    let mut sig = [0u8; ED25519_SIG_SIZE];
    sig.copy_from_slice(&pkt[..ED25519_SIG_SIZE]);

    Some(ParsedShred {
        raw: pkt,
        sig,
        variant,
        proof_size,
        chained,
        resigned,
        slot,
        index,
        version,
        fec_set_index,
        pos_in_fec,
        erasure_end,
        merkle_root: node,
        kind,
    })
}

#[cfg(feature = "grpc")]
#[inline]
pub fn verify_ed25519_merkle_root(pubkey: &[u8; 32], root: &[u8; 32], sig: &[u8; 64]) -> bool {
    solana_sdk::signature::Signature::try_from(sig.as_slice())
        .map(|s| s.verify(pubkey, root))
        .unwrap_or(false)
}

#[cfg(not(feature = "grpc"))]
#[inline]
pub fn verify_ed25519_merkle_root(_pubkey: &[u8; 32], _root: &[u8; 32], _sig: &[u8; 64]) -> bool {
    true
}

// ============================================================================
// Bounded Multi-Region Dedup + FEC Recovery + Fail-Closed Segment Assembler
// ============================================================================

#[derive(Clone)]
struct StoredDataShred {
    flags: u8,
    fec_set_index: u32,
    payload_len: u16,
    payload: [u8; MAX_DATA_SHRED_PAYLOAD],
}

impl StoredDataShred {
    #[cfg(test)]
    #[inline]
    fn from_slice(flags: u8, fec_set_index: u32, data: &[u8]) -> Option<Self> {
        if data.len() > MAX_DATA_SHRED_PAYLOAD {
            return None;
        }
        let mut payload = [0u8; MAX_DATA_SHRED_PAYLOAD];
        payload[..data.len()].copy_from_slice(data);
        Some(Self {
            flags,
            fec_set_index,
            payload_len: data.len() as u16,
            payload,
        })
    }

    #[inline]
    fn payload(&self) -> &[u8] {
        &self.payload[..usize::from(self.payload_len)]
    }
}

struct FecSetState {
    fec_set_index: u32,
    verified_sig_root: ([u8; ED25519_SIG_SIZE], [u8; 32]),
    data_mask: u64,
    code_mask: u64,
    num_data: u16,
    num_coding: u16,
    shard_len: usize,
    recovered_done: bool,
    data_shards: Vec<(usize, Vec<u8>)>,
    code_shards: Vec<(usize, Vec<u8>)>,
}

struct SlotShredState {
    slot: u64,
    leader_pk: Option<Option<[u8; 32]>>,
    fec_sets: Vec<FecSetState>,
    data_shreds: Vec<Option<StoredDataShred>>,
    emitted_up_to: Option<u32>,
    last_complete_idx: Option<u32>,
    resync_attempted_up_to: Option<u32>,
}

impl SlotShredState {
    fn new(slot: u64) -> Self {
        Self {
            slot,
            leader_pk: None,
            fec_sets: Vec::with_capacity(16),
            data_shreds: Vec::with_capacity(256),
            emitted_up_to: None,
            last_complete_idx: None,
            resync_attempted_up_to: None,
        }
    }

    fn reset_for_slot(&mut self, slot: u64) {
        self.slot = slot;
        self.leader_pk = None;
        self.fec_sets.clear();
        self.data_shreds.clear();
        // Bound retained backing capacity so an anomalous 8,192-shred slot never permanently pins
        // ~9.5 MiB under `RLIMIT_MEMLOCK`, while normal <= 2,048-shred slots recycle with 0 syscalls.
        const MAX_RETAINED_SHRED_CAP: usize = 2_048;
        if self.data_shreds.capacity() > MAX_RETAINED_SHRED_CAP {
            self.data_shreds.shrink_to(MAX_RETAINED_SHRED_CAP);
        }
        self.emitted_up_to = None;
        self.last_complete_idx = None;
        self.resync_attempted_up_to = None;
    }

    fn store_data_shred_into(
        data_shreds: &mut Vec<Option<StoredDataShred>>,
        index: u32,
        fec_set_index: u32,
        flags: u8,
        payload: &[u8],
    ) -> bool {
        let idx = index as usize;
        if idx >= MAX_SHREDS_PER_SLOT || payload.len() > MAX_DATA_SHRED_PAYLOAD {
            return false;
        }
        if idx >= data_shreds.len() {
            data_shreds.resize_with(idx + 1, || None);
        }
        if data_shreds[idx].is_some() {
            return false;
        }
        let entry = data_shreds[idx].insert(StoredDataShred {
            flags,
            fec_set_index,
            payload_len: payload.len() as u16,
            payload: [0u8; MAX_DATA_SHRED_PAYLOAD],
        });
        entry.payload[..payload.len()].copy_from_slice(payload);
        true
    }

    fn store_data_shred(&mut self, index: u32, fec_set_index: u32, flags: u8, payload: &[u8]) -> bool {
        Self::store_data_shred_into(&mut self.data_shreds, index, fec_set_index, flags, payload)
    }

    fn collect_ready_segments(&mut self, stats: &ShredUdpStats) -> Vec<ShredBatch> {
        let mut out = Vec::new();
        let scan_start = self.emitted_up_to.map(|v| v.saturating_add(1)).unwrap_or(0) as usize;
        let len = self.data_shreds.len();
        let mut end_idx = scan_start;
        while end_idx < len {
            let Some(ref end_sh) = self.data_shreds[end_idx] else {
                end_idx += 1;
                continue;
            };
            if (end_sh.flags & DATA_FLAG_COMPLETE) == 0 {
                end_idx += 1;
                continue;
            }
            // Determine contiguous segment start:
            // 1) Immediately after last completed segment (or index 0 if none)
            // 2) Fallback resync at `end_sh.fec_set_index` (only accepted if `for_each_shred_tx` passes!)
            let primary_start = self.last_complete_idx.map(|c| c.saturating_add(1)).unwrap_or(0) as usize;
            let resync_fec_start = end_sh.fec_set_index as usize;
            let allow_resync = resync_fec_start != primary_start
                && (self.emitted_up_to.is_none() || end_idx.saturating_sub(primary_start) >= 96)
                && self
                    .resync_attempted_up_to
                    .is_none_or(|prev| (end_idx as u32) > prev);
            let candidate_starts: &[(usize, bool)] = if allow_resync {
                &[(primary_start, false), (resync_fec_start, true)]
            } else {
                &[(primary_start, false)]
            };

            let mut emitted_this = false;
            for &(start, is_resync) in candidate_starts {
                if start > end_idx || start < scan_start {
                    continue;
                }
                if !is_resync && start > 0 {
                    // Require previous shred to genuinely carry DATA_COMPLETE so we never merge half-entries.
                    let prev_ok = self
                        .data_shreds
                        .get(start - 1)
                        .and_then(|o| o.as_ref())
                        .is_some_and(|p| (p.flags & DATA_FLAG_COMPLETE) != 0);
                    if !prev_ok {
                        continue;
                    }
                }
                // Fail-closed: every single shred in [start..=end_idx] must be present & no earlier
                // DATA_COMPLETE marker may exist strictly inside [start..end_idx].
                let mut total_bytes = 0usize;
                let mut contiguous = true;
                for i in start..=end_idx {
                    match self.data_shreds[i] {
                        Some(ref sh) => {
                            if i < end_idx && (sh.flags & DATA_FLAG_COMPLETE) != 0 {
                                contiguous = false;
                                break;
                            }
                            total_bytes += sh.payload().len();
                        }
                        None => {
                            contiguous = false;
                            break;
                        }
                    }
                }
                if !contiguous {
                    continue;
                }
                let mut entries = Vec::with_capacity(total_bytes);
                for i in start..=end_idx {
                    if let Some(ref sh) = self.data_shreds[i] {
                        entries.extend_from_slice(sh.payload());
                    }
                }
                if is_zero_entry_block_marker(&entries) {
                    // Valid Agave 0-entry tick or BlockHeader/BlockFooter marker (`n_entries == 0`,
                    // e.g. 54 B header on shreds 0..=31 and 560/565 B footer at slot end): advance
                    // segment cursor cleanly without dropping or stalling shreds 32..=95!
                    self.emitted_up_to = Some(end_idx as u32);
                    self.last_complete_idx = Some(end_idx as u32);
                    self.resync_attempted_up_to = None;
                    emitted_this = true;
                    break;
                }
                let mut valid_tx_index = None;
                let parsed_ok = match index_shred_txs(&entries) {
                    Some(idxs) => {
                        valid_tx_index = Some(idxs);
                        true
                    }
                    None => for_each_shred_tx(&entries, |_| ()).is_ok(),
                };
                if parsed_ok {
                    self.emitted_up_to = Some(end_idx as u32);
                    self.last_complete_idx = Some(end_idx as u32);
                    self.resync_attempted_up_to = None;
                    stats.batches_emitted.fetch_add(1, Ordering::Relaxed);
                    out.push(ShredBatch {
                        slot: self.slot,
                        entries,
                        tx_index: valid_tx_index,
                        fec_set_index: Some(end_sh.fec_set_index),
                        max_shred_index: Some(end_idx as u32),
                        reference_tick: Some(end_sh.flags & 0x3F),
                        last_in_slot: (end_sh.flags & 0xC0) == 0xC0,
                    });
                    emitted_this = true;
                    break;
                } else if is_resync {
                    // Remember speculative resync end_idx so we never re-probe it on every shred.
                    self.resync_attempted_up_to = Some(end_idx as u32);
                } else {
                    // Contiguous segment bounded by DATA_FLAG_COMPLETE on both sides failed
                    // parsing: count it ONCE and advance cursor so subsequent shreds in this
                    // slot are never blinded or re-dropped on every incoming shred.
                    self.emitted_up_to = Some(end_idx as u32);
                    self.last_complete_idx = Some(end_idx as u32);
                    self.resync_attempted_up_to = None;
                    stats
                        .segments_invalid_dropped
                        .fetch_add(1, Ordering::Relaxed);
                    emitted_this = true;
                    break;
                }
            }
            if !emitted_this && self.last_complete_idx.is_none() {
                // Keep waiting for missing earlier shreds in this segment.
            }
            end_idx += 1;
        }
        out
    }
}

/// Pure-logic bounded shred assembler (directly unit-testable offline on real Mainnet vectors).
pub struct ShredUdpAssembler {
    recovery_mode: ShredUdpRecoveryMode,
    verify_sig: bool,
    allow_unscheduled_boot: bool,
    slots: Vec<SlotShredState>,
    highest_seen_slot: u64,
}

impl ShredUdpAssembler {
    pub fn new(
        recovery_mode: ShredUdpRecoveryMode,
        verify_sig: bool,
        allow_unscheduled_boot: bool,
    ) -> Self {
        Self {
            recovery_mode,
            verify_sig,
            allow_unscheduled_boot,
            slots: Vec::with_capacity(MAX_ACTIVE_SLOTS),
            highest_seen_slot: 0,
        }
    }

    pub fn active_slot_count(&self) -> usize {
        self.slots.len()
    }

    fn slot_mut_or_insert(&mut self, slot: u64) -> &mut SlotShredState {
        if let Some(pos) = self.slots.iter().position(|s| s.slot == slot) {
            return &mut self.slots[pos];
        }
        if self.slots.len() >= MAX_ACTIVE_SLOTS {
            let oldest_pos = self
                .slots
                .iter()
                .enumerate()
                .min_by_key(|(_, s)| s.slot)
                .map(|(i, _)| i)
                .unwrap_or(0);
            self.slots[oldest_pos].reset_for_slot(slot);
            return &mut self.slots[oldest_pos];
        }
        self.slots.push(SlotShredState::new(slot));
        let last = self.slots.len() - 1;
        &mut self.slots[last]
    }

    /// Process a single raw UDP shred datagram, returning zero or more complete validated [`ShredBatch`]es.
    pub fn ingest_packet(
        &mut self,
        pkt: &[u8],
        tracker: Option<&LeaderScheduleTracker>,
        stats: &ShredUdpStats,
    ) -> Vec<ShredBatch> {
        self.ingest_packet_at(pkt, tracker, stats, now_mono_slot_ms())
    }

    /// Process a single raw UDP shred datagram with an explicit monotonic receipt timestamp `rx_ms`.
    pub fn ingest_packet_at(
        &mut self,
        pkt: &[u8],
        tracker: Option<&LeaderScheduleTracker>,
        stats: &ShredUdpStats,
        rx_ms: u64,
    ) -> Vec<ShredBatch> {
        let Some(parsed) = parse_merkle_shred(pkt) else {
            stats.parse_rejected.fetch_add(1, Ordering::Relaxed);
            return Vec::new();
        };

        let ref_slot = self
            .highest_seen_slot
            .max(tracker.map(|t| t.live_slot()).unwrap_or(0));
        if ref_slot > 0
            && (parsed.slot < ref_slot.saturating_sub(SLOT_WINDOW_BEHIND)
                || parsed.slot > ref_slot.saturating_add(SLOT_WINDOW_AHEAD))
        {
            stats.out_of_window.fetch_add(1, Ordering::Relaxed);
            return Vec::new();
        }

        let verify_sig = self.verify_sig;
        let allow_unscheduled_boot = self.allow_unscheduled_boot;
        let recovery_mode = self.recovery_mode;

        let slot_state = self.slot_mut_or_insert(parsed.slot);
        let leader_pk_opt = match slot_state.leader_pk {
            Some(cached) => cached,
            None => {
                let fetched = tracker.and_then(|t| t.leader_pubkey_bytes(parsed.slot));
                // Only cache negative lookup if tracker already has a schedule covering past slots,
                // otherwise leave uncached so newly polled leader schedules take effect immediately.
                if fetched.is_some() {
                    slot_state.leader_pk = Some(fetched);
                }
                fetched
            }
        };

        let fec_pos = if let Some(p) = slot_state
            .fec_sets
            .iter()
            .position(|f| f.fec_set_index == parsed.fec_set_index)
        {
            p
        } else {
            if verify_sig {
                match leader_pk_opt {
                    Some(pk) => {
                        if !verify_ed25519_merkle_root(&pk, &parsed.merkle_root, &parsed.sig) {
                            stats.sig_rejected.fetch_add(1, Ordering::Relaxed);
                            return Vec::new();
                        }
                        stats.sig_verified_fec.fetch_add(1, Ordering::Relaxed);
                    }
                    None => {
                        stats.sig_unscheduled.fetch_add(1, Ordering::Relaxed);
                        if !allow_unscheduled_boot {
                            stats.sig_rejected.fetch_add(1, Ordering::Relaxed);
                            return Vec::new();
                        }
                    }
                }
            }
            if slot_state.fec_sets.len() >= MAX_FEC_SETS_PER_SLOT {
                let oldest = slot_state
                    .fec_sets
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, f)| f.fec_set_index)
                    .map(|(i, _)| i)
                    .unwrap_or(0);
                slot_state.fec_sets.swap_remove(oldest);
            }
            slot_state.fec_sets.push(FecSetState {
                fec_set_index: parsed.fec_set_index,
                verified_sig_root: (parsed.sig, parsed.merkle_root),
                data_mask: 0,
                code_mask: 0,
                num_data: 32,
                num_coding: 32,
                shard_len: parsed.erasure_shard().len(),
                recovered_done: false,
                data_shards: Vec::new(),
                code_shards: Vec::new(),
            });
            slot_state.fec_sets.len() - 1
        };

        let fec = &mut slot_state.fec_sets[fec_pos];
        if parsed.sig != fec.verified_sig_root.0 || parsed.merkle_root != fec.verified_sig_root.1 {
            stats.sig_rejected.fetch_add(1, Ordering::Relaxed);
            return Vec::new();
        }

        // Security fix: anchor slot clock ONLY after Ed25519/FEC check passes; advance
        // `self.highest_seen_slot` below once the mutable borrow on `slot_state` ends.
        let is_first_data = matches!(parsed.kind, ShredKind::Data { .. }) && parsed.index == 0;
        observe_slot_first_seen_global_at(parsed.slot, rx_ms, !is_first_data);
        if let Some(t) = tracker {
            t.observe_slot(parsed.slot);
        }

        let mut new_data_added = false;
        let mut recovered_entries: Vec<(u32, u8, u16, Vec<u8>)> = Vec::new();
        match parsed.kind {
            ShredKind::Data { flags, .. } => {
                let bit = 1u64 << parsed.pos_in_fec;
                if (fec.data_mask & bit) != 0 {
                    stats.dedup_dropped.fetch_add(1, Ordering::Relaxed);
                    return Vec::new();
                }
                fec.data_mask |= bit;
                if recovery_mode == ShredUdpRecoveryMode::Recover {
                    let shard = parsed.erasure_shard();
                    if shard.len() == fec.shard_len {
                        fec.data_shards.push((parsed.pos_in_fec, shard.to_vec()));
                    }
                }
                if let Some(payload) = parsed.data_payload() {
                    if SlotShredState::store_data_shred_into(
                        &mut slot_state.data_shreds,
                        parsed.index,
                        parsed.fec_set_index,
                        flags,
                        payload,
                    ) {
                        new_data_added = true;
                    }
                }
            }
            ShredKind::Coding {
                num_data,
                num_coding,
                position,
            } => {
                let bit = 1u64 << usize::from(position);
                if (fec.code_mask & bit) != 0 {
                    stats.dedup_dropped.fetch_add(1, Ordering::Relaxed);
                    return Vec::new();
                }
                fec.code_mask |= bit;
                fec.num_data = num_data;
                fec.num_coding = num_coding;
                if recovery_mode == ShredUdpRecoveryMode::Recover {
                    let shard = parsed.erasure_shard();
                    if shard.len() == fec.shard_len {
                        fec.code_shards.push((usize::from(position), shard.to_vec()));
                    }
                }
            }
        }

        if recovery_mode == ShredUdpRecoveryMode::Recover
            && !fec.recovered_done
            && fec.data_shards.len() < usize::from(fec.num_data)
            && !fec.code_shards.is_empty()
            && fec.data_shards.len() + fec.code_shards.len() >= usize::from(fec.num_data)
        {
            let d_refs: Vec<(usize, &[u8])> = fec
                .data_shards
                .iter()
                .map(|(i, b)| (*i, b.as_slice()))
                .collect();
            let c_refs: Vec<(usize, &[u8])> = fec
                .code_shards
                .iter()
                .map(|(i, b)| (*i, b.as_slice()))
                .collect();
            match rs_recover_data_shards(
                usize::from(fec.num_data),
                usize::from(fec.num_coding),
                &d_refs,
                &c_refs,
                fec.shard_len,
            ) {
                Some(recovered) => {
                    fec.recovered_done = true;
                    let base_idx = fec.fec_set_index;
                    for (pos, shard) in recovered {
                        // Reconstructed shard begins at offset 64 of the original data shred (`[64..erasure_end]`).
                        if shard.len() < (DATA_SHRED_PAYLOAD_OFFSET - ED25519_SIG_SIZE) {
                            continue;
                        }
                        let rec_flags = shard[85 - ED25519_SIG_SIZE];
                        let rec_size = u16::from_le_bytes([
                            shard[86 - ED25519_SIG_SIZE],
                            shard[87 - ED25519_SIG_SIZE],
                        ]);
                        let pay_start = DATA_SHRED_PAYLOAD_OFFSET - ED25519_SIG_SIZE;
                        let pay_end = usize::from(rec_size).saturating_sub(ED25519_SIG_SIZE);
                        if pay_end < pay_start || pay_end > shard.len() {
                            stats.fec_recover_failed.fetch_add(1, Ordering::Relaxed);
                            continue;
                        }
                        let idx = base_idx.saturating_add(pos as u32);
                        fec.data_mask |= 1u64 << pos;
                        recovered_entries.push((
                            idx,
                            rec_flags,
                            rec_size,
                            shard[pay_start..pay_end].to_vec(),
                        ));
                    }
                    if !recovered_entries.is_empty() {
                        stats
                            .fec_recovered_shreds
                            .fetch_add(recovered_entries.len() as u64, Ordering::Relaxed);
                        new_data_added = true;
                    }
                }
                None => {
                    stats.fec_recover_failed.fetch_add(1, Ordering::Relaxed);
                }
            }
        }

        if !recovered_entries.is_empty() {
            let fec_base = slot_state.fec_sets[fec_pos].fec_set_index;
            for (idx, r_flags, r_size, r_payload) in recovered_entries {
                let _ = r_size;
                slot_state.store_data_shred(idx, fec_base, r_flags, &r_payload);
            }
        }

        let ready = if new_data_added {
            slot_state.collect_ready_segments(stats)
        } else {
            Vec::new()
        };
        if parsed.slot > self.highest_seen_slot {
            self.highest_seen_slot = parsed.slot;
        }
        ready
    }
}

// ============================================================================
// OS Thread UDP Receiver (Linux `recvmmsg` batching + SO_RCVBUFFORCE + SO_BUSY_POLL)
// ============================================================================

#[cfg(target_os = "linux")]
fn configure_udp_socket_linux(socket: &UdpSocket, requested_bytes: usize, busy_poll_us: u32) -> usize {
    use std::os::unix::io::AsRawFd;
    const SO_RCVBUFFORCE_LINUX: libc::c_int = 33;
    const SO_BUSY_POLL_LINUX: libc::c_int = 46;
    const SO_PREFER_BUSY_POLL_LINUX: libc::c_int = 69;
    const SO_BUSY_POLL_BUDGET_LINUX: libc::c_int = 70;

    let fd = socket.as_raw_fd();
    let req = requested_bytes.min(i32::MAX as usize) as libc::c_int;
    unsafe {
        let rc = libc::setsockopt(
            fd,
            libc::SOL_SOCKET,
            SO_RCVBUFFORCE_LINUX,
            (&req as *const libc::c_int).cast(),
            std::mem::size_of::<libc::c_int>() as libc::socklen_t,
        );
        if rc != 0 {
            let _ = libc::setsockopt(
                fd,
                libc::SOL_SOCKET,
                libc::SO_RCVBUF,
                (&req as *const libc::c_int).cast(),
                std::mem::size_of::<libc::c_int>() as libc::socklen_t,
            );
        }
        if busy_poll_us > 0 {
            let bp = busy_poll_us.min(i32::MAX as u32) as libc::c_int;
            if libc::setsockopt(
                fd,
                libc::SOL_SOCKET,
                SO_BUSY_POLL_LINUX,
                (&bp as *const libc::c_int).cast(),
                std::mem::size_of::<libc::c_int>() as libc::socklen_t,
            ) != 0
            {
                let err = std::io::Error::last_os_error();
                tracing::debug!(busy_poll_us, error = %err, "[SHRED-UDP] SO_BUSY_POLL unavailable");
            }
            let prefer: libc::c_int = 1;
            let _ = libc::setsockopt(
                fd,
                libc::SOL_SOCKET,
                SO_PREFER_BUSY_POLL_LINUX,
                (&prefer as *const libc::c_int).cast(),
                std::mem::size_of::<libc::c_int>() as libc::socklen_t,
            );
            let budget: libc::c_int = 64;
            let _ = libc::setsockopt(
                fd,
                libc::SOL_SOCKET,
                SO_BUSY_POLL_BUDGET_LINUX,
                (&budget as *const libc::c_int).cast(),
                std::mem::size_of::<libc::c_int>() as libc::socklen_t,
            );
        }
        let mut actual: libc::c_int = 0;
        let mut len = std::mem::size_of::<libc::c_int>() as libc::socklen_t;
        if libc::getsockopt(
            fd,
            libc::SOL_SOCKET,
            libc::SO_RCVBUF,
            (&mut actual as *mut libc::c_int).cast(),
            &mut len,
        ) == 0
            && actual > 0
        {
            return actual as usize;
        }
    }
    0
}

#[cfg(all(unix, not(target_os = "linux")))]
fn configure_udp_socket_linux(socket: &UdpSocket, requested_bytes: usize, _busy_poll_us: u32) -> usize {
    use std::os::unix::io::AsRawFd;
    let fd = socket.as_raw_fd();
    let req = requested_bytes.min(i32::MAX as usize) as libc::c_int;
    unsafe {
        let _ = libc::setsockopt(
            fd,
            libc::SOL_SOCKET,
            libc::SO_RCVBUF,
            (&req as *const libc::c_int).cast(),
            std::mem::size_of::<libc::c_int>() as libc::socklen_t,
        );
        let mut actual: libc::c_int = 0;
        let mut len = std::mem::size_of::<libc::c_int>() as libc::socklen_t;
        if libc::getsockopt(
            fd,
            libc::SOL_SOCKET,
            libc::SO_RCVBUF,
            (&mut actual as *mut libc::c_int).cast(),
            &mut len,
        ) == 0
            && actual > 0
        {
            return actual as usize;
        }
    }
    0
}

#[cfg(not(unix))]
fn configure_udp_socket_linux(_socket: &UdpSocket, _requested_bytes: usize, _busy_poll_us: u32) -> usize {
    0
}

#[inline]
fn is_ip_allowed(allow_ips: &[IpAddr], src: IpAddr) -> bool {
    allow_ips.is_empty() || allow_ips.contains(&src)
}

/// Blocking OS-thread UDP Raw Shreds loop feeding reconstructed [`ShredBatch`]es into `tx`.
/// Run on a dedicated OS thread (`fra-shred-udp`) outside `fra-brain-rt`.
pub fn run_udp_shreds_receiver(
    cfg: ShredUdpConfig,
    tracker: Arc<LeaderScheduleTracker>,
    stats: Arc<ShredUdpStats>,
    tx: mpsc::Sender<ShredBatch>,
    shutdown: watch::Receiver<bool>,
) {
    let socket = match UdpSocket::bind(cfg.bind_addr) {
        Ok(s) => s,
        Err(e) => {
            tracing::error!(bind = %cfg.bind_addr, error = %e, "[SHRED-UDP] failed to bind UDP socket");
            return;
        }
    };
    let actual_buf = configure_udp_socket_linux(&socket, cfg.so_rcvbuf_bytes, cfg.busy_poll_us);
    stats
        .kernel_rcvbuf_bytes
        .store(actual_buf as u64, Ordering::Relaxed);
    let _ = socket.set_read_timeout(Some(Duration::from_millis(50)));

    tracing::info!(
        bind = %cfg.bind_addr,
        allow_ips = ?cfg.allow_ips,
        recovery_mode = ?cfg.recovery_mode,
        verify_sig = cfg.verify_sig,
        so_rcvbuf_bytes = actual_buf,
        busy_poll_us = cfg.busy_poll_us,
        "[SHRED-UDP] ERPC Raw Shreds UDP receiver active"
    );

    let mut assembler = ShredUdpAssembler::new(
        cfg.recovery_mode,
        cfg.verify_sig,
        cfg.allow_unscheduled_boot,
    );

    #[cfg(target_os = "linux")]
    run_linux_recvmmsg_loop(socket, &cfg, &tracker, &stats, &mut assembler, &tx, &shutdown);

    #[cfg(not(target_os = "linux"))]
    run_portable_recv_loop(socket, &cfg, &tracker, &stats, &mut assembler, &tx, &shutdown);

    tracing::info!(
        rx = stats.rx_packets.load(Ordering::Relaxed),
        dedup = stats.dedup_dropped.load(Ordering::Relaxed),
        sig_ok = stats.sig_verified_fec.load(Ordering::Relaxed),
        sig_rej = stats.sig_rejected.load(Ordering::Relaxed),
        fec_rec = stats.fec_recovered_shreds.load(Ordering::Relaxed),
        batches = stats.batches_emitted.load(Ordering::Relaxed),
        "[SHRED-UDP] stopped cleanly"
    );
}

#[cfg(target_os = "linux")]
fn run_linux_recvmmsg_loop(
    socket: UdpSocket,
    cfg: &ShredUdpConfig,
    tracker: &LeaderScheduleTracker,
    stats: &ShredUdpStats,
    assembler: &mut ShredUdpAssembler,
    tx: &mpsc::Sender<ShredBatch>,
    shutdown: &watch::Receiver<bool>,
) {
    use std::os::unix::io::AsRawFd;
    const BATCH: usize = 64;
    const BUF_CAP: usize = 2_048;

    let fd = socket.as_raw_fd();
    let mut bufs: Vec<[u8; BUF_CAP]> = vec![[0u8; BUF_CAP]; BATCH];
    let mut addrs: [libc::sockaddr_storage; BATCH] = unsafe { std::mem::zeroed() };
    let mut iovecs: [libc::iovec; BATCH] = unsafe { std::mem::zeroed() };
    let mut msgs: [libc::mmsghdr; BATCH] = unsafe { std::mem::zeroed() };

    for i in 0..BATCH {
        iovecs[i].iov_base = bufs[i].as_mut_ptr().cast();
        iovecs[i].iov_len = BUF_CAP;
        msgs[i].msg_hdr.msg_name = (&mut addrs[i] as *mut libc::sockaddr_storage).cast();
        msgs[i].msg_hdr.msg_namelen = std::mem::size_of::<libc::sockaddr_storage>() as libc::socklen_t;
        msgs[i].msg_hdr.msg_iov = &mut iovecs[i];
        msgs[i].msg_hdr.msg_iovlen = 1;
    }

    while !*shutdown.borrow() {
        for i in 0..BATCH {
            msgs[i].msg_hdr.msg_namelen =
                std::mem::size_of::<libc::sockaddr_storage>() as libc::socklen_t;
            msgs[i].msg_len = 0;
        }
        let mut ts = libc::timespec {
            tv_sec: 0,
            tv_nsec: 50_000_000,
        };
        let n = unsafe {
            libc::recvmmsg(
                fd,
                msgs.as_mut_ptr(),
                BATCH as libc::c_uint,
                libc::MSG_WAITFORONE,
                &mut ts,
            )
        };
        if n < 0 {
            let err = std::io::Error::last_os_error();
            if matches!(
                err.kind(),
                std::io::ErrorKind::WouldBlock
                    | std::io::ErrorKind::TimedOut
                    | std::io::ErrorKind::Interrupted
            ) {
                continue;
            }
            tracing::warn!(error = %err, "[SHRED-UDP] recvmmsg error");
            std::thread::sleep(Duration::from_millis(5));
            continue;
        }
        if n == 0 {
            continue;
        }
        let count = n as usize;
        let rx_ms = now_mono_slot_ms();
        stats.rx_packets.fetch_add(count as u64, Ordering::Relaxed);
        for i in 0..count {
            let pkt_len = msgs[i].msg_len as usize;
            let src_ip = unsafe { sockaddr_to_ip(&addrs[i]) };
            match src_ip {
                Some(ip) if is_ip_allowed(&cfg.allow_ips, ip) => {}
                _ => {
                    stats.source_rejected.fetch_add(1, Ordering::Relaxed);
                    continue;
                }
            }
            if pkt_len > BUF_CAP {
                stats.parse_rejected.fetch_add(1, Ordering::Relaxed);
                continue;
            }
            let batches =
                assembler.ingest_packet_at(&bufs[i][..pkt_len], Some(tracker), stats, rx_ms);
            for b in batches {
                if tx.try_send(b).is_err() {
                    stats.channel_dropped.fetch_add(1, Ordering::Relaxed);
                }
            }
        }
    }
}

#[cfg(target_os = "linux")]
unsafe fn sockaddr_to_ip(ss: &libc::sockaddr_storage) -> Option<IpAddr> {
    match ss.ss_family as libc::c_int {
        libc::AF_INET => {
            let sin = *(ss as *const libc::sockaddr_storage).cast::<libc::sockaddr_in>();
            Some(IpAddr::V4(std::net::Ipv4Addr::from(u32::from_be(
                sin.sin_addr.s_addr,
            ))))
        }
        libc::AF_INET6 => {
            let sin6 = *(ss as *const libc::sockaddr_storage).cast::<libc::sockaddr_in6>();
            Some(IpAddr::V6(std::net::Ipv6Addr::from(sin6.sin6_addr.s6_addr)))
        }
        _ => None,
    }
}

#[cfg(not(target_os = "linux"))]
fn run_portable_recv_loop(
    socket: UdpSocket,
    cfg: &ShredUdpConfig,
    tracker: &LeaderScheduleTracker,
    stats: &ShredUdpStats,
    assembler: &mut ShredUdpAssembler,
    tx: &mpsc::Sender<ShredBatch>,
    shutdown: &watch::Receiver<bool>,
) {
    let mut buf = [0u8; 2_048];
    while !*shutdown.borrow() {
        match socket.recv_from(&mut buf) {
            Ok((len, addr)) => {
                let rx_ms = now_mono_slot_ms();
                stats.rx_packets.fetch_add(1, Ordering::Relaxed);
                if !is_ip_allowed(&cfg.allow_ips, addr.ip()) {
                    stats.source_rejected.fetch_add(1, Ordering::Relaxed);
                    continue;
                }
                let batches = assembler.ingest_packet_at(&buf[..len], Some(tracker), stats, rx_ms);
                for b in batches {
                    if tx.try_send(b).is_err() {
                        stats.channel_dropped.fetch_add(1, Ordering::Relaxed);
                    }
                }
            }
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock
                        | std::io::ErrorKind::TimedOut
                        | std::io::ErrorKind::Interrupted
                ) => {}
            Err(e) => {
                tracing::warn!(error = %e, "[SHRED-UDP] recv_from error");
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }
}

#[cfg(test)]
mod security_tests {
    use super::*;

    #[test]
    fn bad_ed25519_shred_does_not_advance_highest_seen_slot_and_busy_poll_defaults_zero() {
        assert_eq!(ShredUdpConfig::default().busy_poll_us, 0);
        let mut asm = ShredUdpAssembler::new(ShredUdpRecoveryMode::DataOnly, true, false);
        let tracker = LeaderScheduleTracker::new();
        let leader_b58 = bs58::encode([0x11u8; 32]).into_string();
        let slot = 482_500_000u64;
        tracker.update(crate::leader_schedule::LeaderScheduleSnapshot {
            start_slot: slot,
            slot_leaders: vec![leader_b58],
            jito_identities: std::collections::HashSet::new(),
            updated_at_ms: 1,
        });
        let stats = ShredUdpStats::default();
        // Minimal valid Merkle data shred header (variant 0x80, proof_size=0, len=100, size=100).
        let mut pkt = vec![0u8; 100];
        pkt[64] = 0x80;
        pkt[65..73].copy_from_slice(&slot.to_le_bytes());
        pkt[73..77].copy_from_slice(&0u32.to_le_bytes());
        pkt[79..83].copy_from_slice(&0u32.to_le_bytes());
        pkt[86..88].copy_from_slice(&100u16.to_le_bytes());

        let out = asm.ingest_packet_at(&pkt, Some(&tracker), &stats, 100);
        assert!(out.is_empty());
        #[cfg(feature = "grpc")]
        {
            assert_eq!(asm.highest_seen_slot, 0);
            assert!(stats.sig_rejected.load(Ordering::Relaxed) >= 1);
        }
    }

    #[test]
    fn sha256_slices_matches_scalar_on_multi_slice_inputs() {
        let big_payload: Vec<u8> = (0..1_144usize).map(|i| ((i * 37) ^ 0x5A) as u8).collect();
        let node_a = [0xA5u8; MERKLE_PROOF_ENTRY_SIZE];
        let node_b = [0x3Cu8; MERKLE_PROOF_ENTRY_SIZE];
        let cases: &[&[&[u8]]] = &[
            &[],
            &[b""],
            &[b"abc"],
            &[b"a", b"b", b"c"],
            &[DATA_LEAF_PREFIX, &big_payload[..55]],
            &[DATA_LEAF_PREFIX, &big_payload[..56]],
            &[DATA_LEAF_PREFIX, &big_payload[..63]],
            &[DATA_LEAF_PREFIX, &big_payload[..64]],
            &[DATA_LEAF_PREFIX, &big_payload[..65]],
            &[DATA_LEAF_PREFIX, &big_payload],
            &[MERKLE_NODE_PREFIX, &node_a, &node_b],
            &[MERKLE_NODE_PREFIX, &node_b, &node_a],
            &[b"", &big_payload[..17], b"", &big_payload[17..128], &big_payload[128..300]],
        ];
        for parts in cases {
            assert_eq!(
                sha256_slices(parts),
                sha256_slices_scalar(parts),
                "sha256_slices mismatch against scalar Sha256"
            );
        }
    }

    #[test]
    fn stored_data_shred_inline_buffer_enforces_cap_and_preserves_bytes() {
        assert_eq!(MAX_DATA_SHRED_PAYLOAD, 1_144);
        let empty = StoredDataShred::from_slice(0x40, 0, &[]).expect("empty payload valid");
        assert!(empty.payload().is_empty());

        let max_bytes: Vec<u8> = (0..MAX_DATA_SHRED_PAYLOAD).map(|i| (i & 0xFF) as u8).collect();
        let full = StoredDataShred::from_slice(0xC0, 32, &max_bytes).expect("max payload valid");
        assert_eq!(full.payload(), max_bytes.as_slice());
        assert_eq!(full.flags, 0xC0);
        assert_eq!(full.fec_set_index, 32);

        let oversized = vec![0xEEu8; MAX_DATA_SHRED_PAYLOAD + 1];
        assert!(StoredDataShred::from_slice(0, 0, &oversized).is_none());
    }

    #[test]
    fn slot_shred_state_recycles_buffers_on_eviction_and_bounds_capacity() {
        let mut asm = ShredUdpAssembler::new(ShredUdpRecoveryMode::DataOnly, false, true);
        // Fill MAX_ACTIVE_SLOTS slots, inflating slot 1's buffer beyond MAX_RETAINED_SHRED_CAP (2_048).
        for s in 1..=(MAX_ACTIVE_SLOTS as u64) {
            let st = asm.slot_mut_or_insert(s);
            if s == 1 {
                assert!(st.store_data_shred(3_000, 3_000, 0, b"spike"));
                assert!(st.data_shreds.capacity() > 2_048);
            } else {
                assert!(st.store_data_shred(0, 0, 0x40, b"ok"));
            }
        }
        assert_eq!(asm.active_slot_count(), MAX_ACTIVE_SLOTS);
        // Next slot evicts oldest (slot 1) in-place, resetting metadata and bounding capacity.
        let recycled = asm.slot_mut_or_insert((MAX_ACTIVE_SLOTS as u64) + 1);
        assert_eq!(recycled.slot, (MAX_ACTIVE_SLOTS as u64) + 1);
        assert!(recycled.data_shreds.is_empty());
        assert!(recycled.fec_sets.is_empty());
        assert!(recycled.emitted_up_to.is_none());
        assert!(recycled.last_complete_idx.is_none());
        assert!(
            recycled.data_shreds.capacity() <= 2_048,
            "recycled buffer must bound outlier capacity, got {}",
            recycled.data_shreds.capacity()
        );
        // Ensure recycled slot stores & reads new payloads cleanly.
        assert!(recycled.store_data_shred(0, 0, 0x40, b"fresh"));
        assert_eq!(recycled.data_shreds[0].as_ref().unwrap().payload(), b"fresh");
    }

    #[test]
    fn agave_zero_entry_block_header_and_footer_advance_cursor_with_zero_seg_drop() {
        let mut st = SlotShredState::new(486_247_394);
        let stats = ShredUdpStats::default();

        // Exact 54-byte Mainnet Agave BlockHeader marker prefix observed on shreds 0..=31:
        let mut block_header = vec![0u8; 54];
        block_header[8..16].copy_from_slice(&[0x01, 0x00, 0x01, 0x29, 0x00, 0x01, 0xe1, 0x8b]);
        assert!(st.store_data_shred(0, 0, DATA_FLAG_COMPLETE, &block_header));
        let b0 = st.collect_ready_segments(&stats);
        assert!(b0.is_empty(), "0-entry BlockHeader emits no TX batch");
        assert_eq!(
            stats.segments_invalid_dropped.load(Ordering::Relaxed),
            0,
            "BlockHeader marker must NOT increment seg_drop"
        );
        assert_eq!(st.emitted_up_to, Some(0));
        assert_eq!(st.last_complete_idx, Some(0));

        // Immediately following segment (shred 1, e.g. shreds 32..=63) with a valid 1-entry tick:
        // 1 entry: num_hashes (8B) + hash (32B) + n_txs=0 (8B) = 56 B total
        let mut valid_entry = Vec::with_capacity(56);
        valid_entry.extend_from_slice(&1u64.to_le_bytes()); // n_entries = 1
        valid_entry.extend_from_slice(&1u64.to_le_bytes()); // num_hashes = 1
        valid_entry.extend_from_slice(&[0xABu8; 32]); // hash
        valid_entry.extend_from_slice(&0u64.to_le_bytes()); // n_txs = 0
        assert!(st.store_data_shred(1, 1, DATA_FLAG_COMPLETE, &valid_entry));
        let b1 = st.collect_ready_segments(&stats);
        assert_eq!(
            b1.len(),
            1,
            "top-of-block segment right after BlockHeader MUST emit immediately without 96-shred stall"
        );
        assert_eq!(stats.batches_emitted.load(Ordering::Relaxed), 1);
        assert_eq!(stats.segments_invalid_dropped.load(Ordering::Relaxed), 0);

        // Exact 560-byte Mainnet Agave BlockFooter marker (`flags = 0x7f`):
        let mut block_footer = vec![0u8; 560];
        block_footer[8..14].copy_from_slice(&[0x01, 0x00, 0x00, 0x23, 0x02, 0x01]);
        assert!(st.store_data_shred(2, 2, 0x7f, &block_footer));
        let b2 = st.collect_ready_segments(&stats);
        assert!(b2.is_empty());
        assert_eq!(stats.segments_invalid_dropped.load(Ordering::Relaxed), 0);
        assert_eq!(st.last_complete_idx, Some(2));

        // Truly malformed non-zero contiguous segment drops ONCE and does NOT block next valid segment:
        let bad_seg = vec![0xFFu8; 32];
        assert!(st.store_data_shred(3, 3, DATA_FLAG_COMPLETE, &bad_seg));
        let b3 = st.collect_ready_segments(&stats);
        assert!(b3.is_empty());
        assert_eq!(stats.segments_invalid_dropped.load(Ordering::Relaxed), 1);
        assert_eq!(st.last_complete_idx, Some(3));

        // Next valid segment at shred 4 emits cleanly AND seg_drop remains 1 (never re-dropped!):
        assert!(st.store_data_shred(4, 4, DATA_FLAG_COMPLETE, &valid_entry));
        let b4 = st.collect_ready_segments(&stats);
        assert_eq!(b4.len(), 1);
        assert_eq!(stats.segments_invalid_dropped.load(Ordering::Relaxed), 1);
    }
}
