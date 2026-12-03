//! Binary parsing helpers — safe byte reading with bounds checks.

#[inline]
pub fn read_pubkey_bs58(data: &[u8], offset: usize) -> Option<String> {
    if data.len() < offset + 32 { return None; }
    Some(bs58::encode(&data[offset..offset + 32]).into_string())
}

#[inline]
pub fn read_u64_le(data: &[u8], offset: usize) -> Option<u64> {
    if data.len() < offset + 8 { return None; }
    Some(u64::from_le_bytes(data[offset..offset + 8].try_into().ok()?))
}

#[inline]
pub fn read_u128_le(data: &[u8], offset: usize) -> Option<u128> {
    if data.len() < offset + 16 { return None; }
    Some(u128::from_le_bytes(data[offset..offset + 16].try_into().ok()?))
}

#[inline]
pub fn read_u16_le(data: &[u8], offset: usize) -> Option<u16> {
    if data.len() < offset + 2 { return None; }
    Some(u16::from_le_bytes(data[offset..offset + 2].try_into().ok()?))
}

#[inline]
pub fn read_i32_le(data: &[u8], offset: usize) -> Option<i32> {
    if data.len() < offset + 4 { return None; }
    Some(i32::from_le_bytes(data[offset..offset + 4].try_into().ok()?))
}

#[inline]
pub fn read_u32_le(data: &[u8], offset: usize) -> Option<u32> {
    if data.len() < offset + 4 { return None; }
    Some(u32::from_le_bytes(data[offset..offset + 4].try_into().ok()?))
}

#[inline]
pub fn read_i128_le(data: &[u8], offset: usize) -> Option<i128> {
    if data.len() < offset + 16 { return None; }
    Some(i128::from_le_bytes(data[offset..offset + 16].try_into().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_read_u64_le() {
        let data = 1000u64.to_le_bytes();
        assert_eq!(read_u64_le(&data, 0), Some(1000));
    }

    #[test]
    fn test_read_u64_out_of_bounds() {
        assert_eq!(read_u64_le(&[0u8; 4], 0), None);
    }

    #[test]
    fn test_read_pubkey_bs58_length() {
        let data = [1u8; 64];
        let pk = read_pubkey_bs58(&data, 0).unwrap();
        assert!(pk.len() >= 32 && pk.len() <= 44);
    }

    #[test]
    fn test_read_u128_le() {
        let val: u128 = 999_999_999_999;
        let mut data = vec![0u8; 32];
        data[0..16].copy_from_slice(&val.to_le_bytes());
        assert_eq!(read_u128_le(&data, 0), Some(val));
    }
}
