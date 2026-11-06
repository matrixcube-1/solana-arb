//! Little-endian field readers (no unsafe, no alignment assumptions).
pub fn u8_at(d: &[u8], o: usize) -> Option<u8> {
    d.get(o).copied()
}
pub fn u16_at(d: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes(d.get(o..o + 2)?.try_into().ok()?))
}
pub fn u32_at(d: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(d.get(o..o + 4)?.try_into().ok()?))
}
pub fn i32_at(d: &[u8], o: usize) -> Option<i32> {
    Some(i32::from_le_bytes(d.get(o..o + 4)?.try_into().ok()?))
}
pub fn u64_at(d: &[u8], o: usize) -> Option<u64> {
    Some(u64::from_le_bytes(d.get(o..o + 8)?.try_into().ok()?))
}
pub fn i64_at(d: &[u8], o: usize) -> Option<i64> {
    Some(i64::from_le_bytes(d.get(o..o + 8)?.try_into().ok()?))
}
pub fn u128_at(d: &[u8], o: usize) -> Option<u128> {
    Some(u128::from_le_bytes(d.get(o..o + 16)?.try_into().ok()?))
}
pub fn i128_at(d: &[u8], o: usize) -> Option<i128> {
    Some(i128::from_le_bytes(d.get(o..o + 16)?.try_into().ok()?))
}
pub fn key_at(d: &[u8], o: usize) -> Option<[u8; 32]> {
    d.get(o..o + 32)?.try_into().ok()
}
/// Anchor account discriminator `sha256("account:<Name>")[..8]`
/// (constants precomputed; checked in tests).
pub fn disc_ok(d: &[u8], disc: &[u8; 8]) -> bool {
    d.len() >= 8 && &d[..8] == disc
}
