//! Binary SPL & `Token-2022` (`TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb`) Anti-Toxic Mint Shield.
//!
//! Enforces **Hard Filter #8** with fail-closed `spl-token-2022` binary invariants:
//! - Standard SPL Token (`Tokenkeg`) Mint must be exactly `82 B` and initialized.
//! - Extended `Token-2022` (`TokenzQd`) Mint must either be `82 B` (unextended) or `> 166 B`
//!   (`!= 355 B` Multisig), zero-padded across `82..165`, with `AccountType::Mint == 1` at byte `165`
//!   and valid TLV records (`[type: u16 LE][len: u16 LE][payload]`) starting at byte `166`.
//! - Strictly whitelists benign metadata/pointer Mint extensions and rejects any Mint with:
//!   - `TransferFeeConfig` (`ext == 1`) having `older_bps > 0`, `newer_bps > 0`, OR an active
//!     non-zero `transfer_fee_config_authority` (`payload[0..32] != [0; 32]`, which could hike fees!),
//!   - `DefaultAccountState` (`ext == 6`) `!= 1` (`AccountState::Initialized`),
//!   - `NonTransferable` (`ext == 9`) or `Pausable` (`ext == 26`),
//!   - `PermanentDelegate` (`ext == 12`) `< 32 B` or non-zero delegate,
//!   - `TransferHook` (`ext == 14`) `< 64 B` or non-zero authority / hook program,
//!   - Any unknown / confidential / unwhitelisted `ExtensionType`.

use solana_sdk::pubkey::Pubkey;

pub const SPL_TOKEN_PROGRAM_STR: &str = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA";
pub const TOKEN_2022_PROGRAM_STR: &str = "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb";

const EXT_UNINITIALIZED: u16 = 0;
const EXT_TRANSFER_FEE_CONFIG: u16 = 1;
const EXT_MINT_CLOSE_AUTHORITY: u16 = 3;
const EXT_DEFAULT_ACCOUNT_STATE: u16 = 6;
const EXT_NON_TRANSFERABLE: u16 = 9;
const EXT_INTEREST_BEARING_MINT: u16 = 10;
const EXT_PERMANENT_DELEGATE: u16 = 12;
const EXT_TRANSFER_HOOK: u16 = 14;
const EXT_METADATA_POINTER: u16 = 18;
const EXT_TOKEN_METADATA: u16 = 19;
const EXT_GROUP_POINTER: u16 = 20;
const EXT_TOKEN_GROUP: u16 = 21;
const EXT_GROUP_MEMBER_POINTER: u16 = 22;
const EXT_TOKEN_GROUP_MEMBER: u16 = 23;
const EXT_SCALED_UI_AMOUNT: u16 = 25;
const EXT_PAUSABLE: u16 = 26;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MintSafetyVerdict {
    Safe {
        token_program: Pubkey,
        decimals: u8,
        has_freeze_authority: bool,
    },
    Rejected(&'static str),
}

impl MintSafetyVerdict {
    pub const fn is_safe(&self) -> bool {
        matches!(self, Self::Safe { .. })
    }
}

/// Inspect raw on-chain `Mint` account bytes and its owning program (`Tokenkeg` vs `TokenzQd`).
pub fn inspect_mint_account_bytes(
    owner_program_str: &str,
    data: &[u8],
    reject_freeze_authority: bool,
) -> MintSafetyVerdict {
    if data.len() < 82 {
        return MintSafetyVerdict::Rejected("mint_data_too_short");
    }
    let decimals = data[44];
    let is_initialized = data[45] == 1;
    if !is_initialized {
        return MintSafetyVerdict::Rejected("mint_uninitialized");
    }
    let freeze_coption = u32::from_le_bytes([data[46], data[47], data[48], data[49]]);
    if freeze_coption > 1 {
        return MintSafetyVerdict::Rejected("invalid_freeze_coption");
    }
    let has_freeze_authority = freeze_coption == 1;
    if reject_freeze_authority && has_freeze_authority {
        return MintSafetyVerdict::Rejected("active_freeze_authority");
    }

    if owner_program_str == SPL_TOKEN_PROGRAM_STR {
        if data.len() != 82 {
            return MintSafetyVerdict::Rejected("spl_mint_invalid_length");
        }
        let Ok(prog) = SPL_TOKEN_PROGRAM_STR.parse::<Pubkey>() else {
            return MintSafetyVerdict::Rejected("bad_spl_program_const");
        };
        return MintSafetyVerdict::Safe {
            token_program: prog,
            decimals,
            has_freeze_authority,
        };
    }

    if owner_program_str != TOKEN_2022_PROGRAM_STR {
        return MintSafetyVerdict::Rejected("unknown_token_program_owner");
    }
    let Ok(prog_2022) = TOKEN_2022_PROGRAM_STR.parse::<Pubkey>() else {
        return MintSafetyVerdict::Rejected("bad_2022_program_const");
    };

    if data.len() == 82 {
        return MintSafetyVerdict::Safe {
            token_program: prog_2022,
            decimals,
            has_freeze_authority,
        };
    }
    // Extended Token-2022 Mint: > 166 bytes, != 355 (Multisig::LEN), zero padding 82..165, byte[165] == 1.
    if data.len() <= 166
        || data.len() == 355
        || data[165] != 1
        || !data[82..165].iter().all(|&b| b == 0)
    {
        return MintSafetyVerdict::Rejected("token2022_invalid_account_type_header");
    }

    let mut pos = 166usize;
    while pos + 4 <= data.len() {
        let ext_type = u16::from_le_bytes([data[pos], data[pos + 1]]);
        if ext_type == EXT_UNINITIALIZED {
            // Remaining bytes must be pure zero padding
            if !data[pos..].iter().all(|&b| b == 0) {
                return MintSafetyVerdict::Rejected("token2022_non_zero_trailing_padding");
            }
            pos = data.len();
            break;
        }
        let ext_len = usize::from(u16::from_le_bytes([data[pos + 2], data[pos + 3]]));
        pos += 4;
        let Some(payload) = data.get(pos..pos.saturating_add(ext_len)) else {
            return MintSafetyVerdict::Rejected("token2022_truncated_tlv_extension");
        };
        pos += ext_len;

        match ext_type {
            EXT_TRANSFER_FEE_CONFIG => {
                if payload.len() < 108 {
                    return MintSafetyVerdict::Rejected("token2022_malformed_transfer_fee");
                }
                let older_bps = u16::from_le_bytes([payload[88], payload[89]]);
                let newer_bps = u16::from_le_bytes([payload[106], payload[107]]);
                if older_bps > 0 || newer_bps > 0 {
                    return MintSafetyVerdict::Rejected("token2022_nonzero_transfer_fee");
                }
                if payload[0..32] != [0u8; 32] {
                    return MintSafetyVerdict::Rejected("token2022_mutable_transfer_fee_authority");
                }
            }
            EXT_DEFAULT_ACCOUNT_STATE => {
                if payload.first().copied() != Some(1) {
                    return MintSafetyVerdict::Rejected("token2022_default_frozen");
                }
            }
            EXT_NON_TRANSFERABLE | EXT_PAUSABLE => {
                return MintSafetyVerdict::Rejected("token2022_non_transferable_or_pausable");
            }
            EXT_PERMANENT_DELEGATE => {
                if payload.len() < 32 || payload[..32] != [0u8; 32] {
                    return MintSafetyVerdict::Rejected("token2022_permanent_delegate");
                }
            }
            EXT_TRANSFER_HOOK => {
                if payload.len() < 64
                    || payload[0..32] != [0u8; 32]
                    || payload[32..64] != [0u8; 32]
                {
                    return MintSafetyVerdict::Rejected("token2022_active_transfer_hook");
                }
            }
            // Benign metadata / display / close-authority Mint extensions that never alter transfer math:
            EXT_MINT_CLOSE_AUTHORITY
            | EXT_INTEREST_BEARING_MINT
            | EXT_METADATA_POINTER
            | EXT_TOKEN_METADATA
            | EXT_GROUP_POINTER
            | EXT_TOKEN_GROUP
            | EXT_GROUP_MEMBER_POINTER
            | EXT_TOKEN_GROUP_MEMBER
            | EXT_SCALED_UI_AMOUNT => {}
            _ => {
                return MintSafetyVerdict::Rejected("token2022_unknown_or_unsafe_extension");
            }
        }
    }

    if pos < data.len() && !data[pos..].iter().all(|&b| b == 0) {
        return MintSafetyVerdict::Rejected("token2022_trailing_corrupt_bytes");
    }

    MintSafetyVerdict::Safe {
        token_program: prog_2022,
        decimals,
        has_freeze_authority,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_base_token2022_mint() -> Vec<u8> {
        let mut d = vec![0u8; 166];
        d[44] = 6; // decimals
        d[45] = 1; // is_initialized = true
        d[165] = 1; // AccountType::Mint
        d
    }

    #[test]
    fn token2022_shield_rejects_nonzero_transfer_fee_and_hook_and_accepts_zero_fee() {
        // 1. Safe Token-2022 with immutable 0 bps TransferFeeConfig + MetadataPointer
        let mut safe_2022 = make_base_token2022_mint();
        safe_2022.extend_from_slice(&EXT_TRANSFER_FEE_CONFIG.to_le_bytes());
        safe_2022.extend_from_slice(&108u16.to_le_bytes());
        safe_2022.extend_from_slice(&[0u8; 108]);
        safe_2022.extend_from_slice(&EXT_METADATA_POINTER.to_le_bytes());
        safe_2022.extend_from_slice(&64u16.to_le_bytes());
        safe_2022.extend_from_slice(&[0u8; 64]);
        assert!(inspect_mint_account_bytes(TOKEN_2022_PROGRAM_STR, &safe_2022, false).is_safe());

        // 2. Non-zero newer_transfer_fee_bps (@106..108) -> REJECTED!
        let mut fee_2022 = make_base_token2022_mint();
        fee_2022.extend_from_slice(&EXT_TRANSFER_FEE_CONFIG.to_le_bytes());
        fee_2022.extend_from_slice(&108u16.to_le_bytes());
        let mut payload = [0u8; 108];
        payload[106..108].copy_from_slice(&50u16.to_le_bytes());
        fee_2022.extend_from_slice(&payload);
        assert_eq!(
            inspect_mint_account_bytes(TOKEN_2022_PROGRAM_STR, &fee_2022, false),
            MintSafetyVerdict::Rejected("token2022_nonzero_transfer_fee")
        );

        // 3. Mutable transfer_fee_config_authority (@0..32 != 0) even at 0 bps -> REJECTED!
        let mut mut_auth = make_base_token2022_mint();
        mut_auth.extend_from_slice(&EXT_TRANSFER_FEE_CONFIG.to_le_bytes());
        mut_auth.extend_from_slice(&108u16.to_le_bytes());
        let mut auth_pay = [0u8; 108];
        auth_pay[0] = 1;
        mut_auth.extend_from_slice(&auth_pay);
        assert_eq!(
            inspect_mint_account_bytes(TOKEN_2022_PROGRAM_STR, &mut_auth, false),
            MintSafetyVerdict::Rejected("token2022_mutable_transfer_fee_authority")
        );

        // 4. Active TransferHook -> REJECTED!
        let mut hook_2022 = make_base_token2022_mint();
        hook_2022.extend_from_slice(&EXT_TRANSFER_HOOK.to_le_bytes());
        hook_2022.extend_from_slice(&64u16.to_le_bytes());
        let mut hpay = [0u8; 64];
        hpay[32] = 0xAA;
        hook_2022.extend_from_slice(&hpay);
        assert_eq!(
            inspect_mint_account_bytes(TOKEN_2022_PROGRAM_STR, &hook_2022, false),
            MintSafetyVerdict::Rejected("token2022_active_transfer_hook")
        );

        // 5. Unknown extension discriminant (e.g. 99) -> fail-closed REJECTED!
        let mut unk = make_base_token2022_mint();
        unk.extend_from_slice(&99u16.to_le_bytes());
        unk.extend_from_slice(&8u16.to_le_bytes());
        unk.extend_from_slice(&[0u8; 8]);
        assert_eq!(
            inspect_mint_account_bytes(TOKEN_2022_PROGRAM_STR, &unk, false),
            MintSafetyVerdict::Rejected("token2022_unknown_or_unsafe_extension")
        );
    }

    #[test]
    fn token2022_shield_accepts_interest_bearing_mint_10_and_rejects_transfer_hook_account_15() {
        // spl-token-2022 ExtensionType::InterestBearingConfig == 10 (64-byte payload on Mint) -> SAFE
        let mut ib_mint = make_base_token2022_mint();
        ib_mint.extend_from_slice(&10u16.to_le_bytes());
        ib_mint.extend_from_slice(&64u16.to_le_bytes());
        ib_mint.extend_from_slice(&[0u8; 64]);
        assert!(inspect_mint_account_bytes(TOKEN_2022_PROGRAM_STR, &ib_mint, false).is_safe());

        // spl-token-2022 ExtensionType::TransferHookAccount == 15 (account-only extension) -> REJECTED on Mint
        let mut bad_15 = make_base_token2022_mint();
        bad_15.extend_from_slice(&15u16.to_le_bytes());
        bad_15.extend_from_slice(&1u16.to_le_bytes());
        bad_15.push(1);
        assert_eq!(
            inspect_mint_account_bytes(TOKEN_2022_PROGRAM_STR, &bad_15, false),
            MintSafetyVerdict::Rejected("token2022_unknown_or_unsafe_extension")
        );
    }
}
