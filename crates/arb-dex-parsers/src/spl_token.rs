//! SPL Token vault balance parser (165 bytes).
//! Used by VaultTracker for live reserve updates.

use crate::helpers::*;

/// Parse balance from an SPL Token account (offset 64, 8 bytes LE).
/// Requires `AccountState::Initialized == 1` at byte 108 (rejecting both
/// `0 = Uninitialized` and `2 = Frozen`, since frozen vaults revert swaps).
pub fn parse_balance(data: &[u8]) -> Option<u64> {
    if data.len() < 109 { return None; }
    let state = data[108];
    if state != 1 { return None; } // 0 = uninitialized, 2 = frozen
    read_u64_le(data, 64)
}

/// Parse mint from an SPL Token account (offset 0, 32 bytes).
pub fn parse_mint(data: &[u8]) -> Option<String> {
    read_pubkey_bs58(data, 0)
}

/// Parse owner from an SPL Token account (offset 32, 32 bytes).
pub fn parse_owner(data: &[u8]) -> Option<String> {
    read_pubkey_bs58(data, 32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_spl_token_account(amount: u64) -> Vec<u8> {
        let mut data = vec![0u8; 165];
        // mint at 0..32
        for i in 0..32 { data[i] = (i + 1) as u8; }
        // owner at 32..64
        for i in 32..64 { data[i] = (i - 31) as u8; }
        // amount at 64..72
        data[64..72].copy_from_slice(&amount.to_le_bytes());
        // state at 108 = 1 (initialized)
        data[108] = 1;
        data
    }

    #[test]
    fn test_parse_balance() {
        let data = make_spl_token_account(1_000_000_000);
        assert_eq!(parse_balance(&data), Some(1_000_000_000));
    }

    #[test]
    fn test_parse_uninitialized() {
        let mut data = make_spl_token_account(1000);
        data[108] = 0;
        assert!(parse_balance(&data).is_none());
    }

    #[test]
    fn test_parse_mint() {
        let data = make_spl_token_account(0);
        assert!(parse_mint(&data).is_some());
    }

    #[test]
    fn test_parse_too_short() {
        assert!(parse_balance(&[0u8; 50]).is_none());
    }
}
