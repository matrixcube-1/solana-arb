//! Program-derived addresses without `solana-sdk` (pure Rust, builds on
//! Windows/MSVC): `sha256(seeds ‖ bump ‖ program ‖ "ProgramDerivedAddress")`,
//! first bump (255 → 0) whose hash is *off* the ed25519 curve.

use curve25519_dalek::edwards::CompressedEdwardsY;
use sha2::{Digest, Sha256};

pub type Pubkey = [u8; 32];

fn on_curve(b: &Pubkey) -> bool {
    CompressedEdwardsY(*b).decompress().is_some()
}

pub fn find_program_address(seeds: &[&[u8]], program: &Pubkey) -> Option<(Pubkey, u8)> {
    for bump in (0..=255u8).rev() {
        let mut h = Sha256::new();
        for s in seeds {
            h.update(s);
        }
        h.update([bump]);
        h.update(program);
        h.update(b"ProgramDerivedAddress");
        let k: Pubkey = h.finalize().into();
        if !on_curve(&k) {
            return Some((k, bump));
        }
    }
    None
}

pub fn b58(k: &Pubkey) -> String {
    bs58::encode(k).into_string()
}

pub fn from_b58(s: &str) -> Option<Pubkey> {
    bs58::decode(s).into_vec().ok()?.try_into().ok()
}

pub const RAYDIUM_V4: &str = "675kPX9MHTjS2zt1qfr1NYHuzeLXfQM9H24wFSUt1Mp8";
pub const RAYDIUM_CPMM: &str = "CPMMoo8L3F4NbTegBCKVNunggL7H1ZpdTHKxQB5qKP1C";
pub const RAYDIUM_CLMM: &str = "CAMMCzo5YL8w4VFF8KVHrK22GGUsp5VTaW7grrKgrWqK";
pub const WHIRLPOOL: &str = "whirLbMiicVdio4qvUfM5KAg6Ct8VwpYzGff3uctyCc";
pub const METEORA_DLMM: &str = "LBUZKhRxPF3XUpBCjp4YzTKgLccjZhTSDM9YuVaPwxo";

/// Raydium CLMM tick array: `["tick_array", pool, start.to_be_bytes()]`.
pub fn clmm_tick_array(pool: &Pubkey, start: i32) -> Option<Pubkey> {
    let p = from_b58(RAYDIUM_CLMM)?;
    find_program_address(&[b"tick_array", pool, &start.to_be_bytes()], &p).map(|x| x.0)
}

/// Raydium CLMM `TickArrayBitmapExtension`: `["pool_tick_array_bitmap_extension", pool]`.
pub fn clmm_bitmap_extension(pool: &Pubkey) -> Option<Pubkey> {
    let p = from_b58(RAYDIUM_CLMM)?;
    find_program_address(&[b"pool_tick_array_bitmap_extension", pool], &p).map(|x| x.0)
}

/// Orca tick array: `["tick_array", whirlpool, start.to_string()]`.
pub fn whirlpool_tick_array(pool: &Pubkey, start: i32) -> Option<Pubkey> {
    let p = from_b58(WHIRLPOOL)?;
    find_program_address(&[b"tick_array", pool, start.to_string().as_bytes()], &p).map(|x| x.0)
}

/// Meteora bin array: `["bin_array", lb_pair, index.to_le_bytes()]`.
pub fn dlmm_bin_array(pair: &Pubkey, index: i64) -> Option<Pubkey> {
    let p = from_b58(METEORA_DLMM)?;
    find_program_address(&[b"bin_array", pair, &index.to_le_bytes()], &p).map(|x| x.0)
}

/// Meteora `BinArrayBitmapExtension`: `["bitmap", lb_pair]`.
pub fn dlmm_bitmap_extension(pair: &Pubkey) -> Option<Pubkey> {
    let p = from_b58(METEORA_DLMM)?;
    find_program_address(&[b"bitmap", pair], &p).map(|x| x.0)
}
