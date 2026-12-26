//! J2-E (2026-04-24): Solend Flash Loan — real on-chain instruction builders.
//!
//! Program: `So1endDq2YkqhipRh3WViPa8hdiSpxWy6z3Z6tMCpAo` (mainnet).
//! Fee: 30 bps (published) — overridable per reserve via live gRPC stats.
//!
//! # Relation to [`crate::flashloan::SolendProvider`]
//!
//! The [`SolendProvider`] type in `flashloan.rs` exposes the instruction
//! **data** via the [`FlashloanProvider`] trait (tag 19 for borrow, tag 20
//! for repay, little-endian u64 amount, trailing `borrow_ix_index` byte on
//! repay). That is stable, account-free, and testable on Windows.
//!
//! This module adds the **accounts side** — the ordered `AccountMeta` list
//! required to build a complete `solana_sdk::Instruction`. It mirrors the
//! Kamino module ([`crate::kamino_flash`]) so the two providers stay
//! structurally symmetric.
//!
//! # Account layout — Solend Program v2
//!
//! Source of truth: `solendprotocol/solana-program-library@mainnet`
//! (`token-lending/program/src/processor.rs` & `token-lending/sdk/src/instruction.rs`),
//! variants `FlashBorrowReserveLiquidity` (tag 19) and
//! `FlashRepayReserveLiquidity` (tag 20).
//!
//! `flash_borrow_reserve_liquidity` (tag 19) — 7 accounts:
//!   0. `[writable]` Source liquidity (reserve supply SPL token account).
//!   1. `[writable]` Destination liquidity (user SPL token account).
//!   2. `[writable]` Reserve account.
//!   3. `[]`         Lending market account.
//!   4. `[]`         Derived lending market authority (PDA).
//!   5. `[]`         Sysvar instructions (`Sysvar1nstructions1111111111111111111111111`).
//!   6. `[]`         Token program id (SPL Token).
//!
//! `flash_repay_reserve_liquidity` (tag 20) — 9 accounts:
//!   0. `[writable]` Source liquidity (user SPL token account, debited).
//!   1. `[writable]` Destination liquidity (reserve supply SPL token, credited).
//!   2. `[writable]` Reserve liquidity fee receiver.
//!   3. `[writable]` Host fee receiver.
//!   4. `[writable]` Reserve account.
//!   5. `[]`         Lending market.
//!   6. `[signer]`   User transfer authority.
//!   7. `[]`         Sysvar instructions.
//!   8. `[]`         Token program id.
//!
//! Note the **ordering asymmetry** vs Kamino: Solend puts the signer only
//! on repay (index 6), whereas Kamino puts it on both legs at index 0.
//! The borrow leg is "permissionless" in Solend's v2 — anyone can initiate
//! because the on-chain checker enforces the matching repay via
//! `sysvar_instructions` introspection.
//!
//! # No-degradation guarantee
//!
//! This module is **additive**. Kamino is the default routed provider in
//! `main.rs` (J2-M) and nothing changes unless the caller explicitly
//! passes `provider = "solend"` in the builder + `SolendFlashAccounts`
//! in `plan_to_instructions`.

use thiserror::Error;

/// Base-58 program id of Solend Protocol v2 on mainnet.
pub const SOLEND_PROGRAM: &str = "So1endDq2YkqhipRh3WViPa8hdiSpxWy6z3Z6tMCpAo";

/// Instruction tag for `FlashBorrowReserveLiquidity` (re-exported from
/// [`crate::flashloan`] for ergonomics so callers don't need to pull the
/// whole router module).
pub const SOLEND_FLASH_BORROW_TAG: u8 = crate::flashloan::SOLEND_FLASH_BORROW_TAG;

/// Instruction tag for `FlashRepayReserveLiquidity`.
pub const SOLEND_FLASH_REPAY_TAG: u8 = crate::flashloan::SOLEND_FLASH_REPAY_TAG;

#[derive(Error, Debug, PartialEq, Eq)]
pub enum SolendError {
    #[error("Invalid pubkey: {0}")]
    InvalidPubkey(String),
    #[error("Amount must be > 0")]
    ZeroAmount,
}

/// Accounts needed to build Solend flash loan instructions.
///
/// All fields are base-58 pubkey strings so the struct is reusable in
/// stub mode (Windows / CI). The `real` submodule parses them on demand
/// via `solana_sdk::pubkey::Pubkey::from_str`.
///
/// Field meanings mirror the on-chain variants (see module doc):
/// - For borrow: `user_source_liquidity` is unused (index 0 is the
///   reserve supply, index 1 is the user destination).
/// - For repay: we reuse the same struct but the roles of indices 0 and
///   1 flip — `user_destination_liquidity` debits the user and
///   `reserve_source_liquidity` credits the reserve supply.
///
/// The struct is deliberately symmetrical with [`crate::kamino_flash::KaminoFlashAccounts`]
/// so operators can resolve both in a single pass at boot.
#[derive(Debug, Clone)]
pub struct SolendFlashAccounts {
    /// Signer who initiates the repay (and pays the fee). Same keypair
    /// used throughout the TX.
    pub user_authority: String,
    /// Lending market account — Solend's equivalent of Kamino's market.
    pub lending_market: String,
    /// Derived PDA, `find_program_address(&[lending_market.key], &SOLEND_PROGRAM)`.
    /// Solend uses a 1-seed derivation (vs Kamino's `[b"lma", market]`).
    pub lending_market_authority: String,
    /// Reserve account for the borrowed token (wSOL reserve for our cycles).
    pub reserve: String,
    /// Reserve's supply SPL token account (source for borrow, destination
    /// for repay).
    pub reserve_source_liquidity: String,
    /// User's SPL token account (destination for borrow, source for repay).
    pub user_destination_liquidity: String,
    /// Reserve's flash loan fee receiver SPL token account.
    pub reserve_liquidity_fee_receiver: String,
    /// Host fee receiver SPL token account. Set equal to
    /// `reserve_liquidity_fee_receiver` when no host referrer is used.
    pub host_fee_receiver: String,
}

// ════════════════════════════════════════════════════════════
// Stub mode — no solana-sdk
// ════════════════════════════════════════════════════════════

#[cfg(not(feature = "solana"))]
pub mod stub {
    use super::*;

    /// Stub: returns the raw instruction data bytes for flash_borrow.
    /// Wraps [`crate::flashloan::SolendProvider::borrow_ix_data`] so the
    /// exact same on-wire bytes flow through both paths.
    pub fn flash_borrow_ix_data(amount_lamports: u64) -> Result<Vec<u8>, SolendError> {
        if amount_lamports == 0 {
            return Err(SolendError::ZeroAmount);
        }
        use crate::flashloan::FlashloanProvider;
        crate::flashloan::SolendProvider
            .borrow_ix_data(amount_lamports)
            .map_err(|_| SolendError::ZeroAmount)
    }

    /// Stub: returns the raw instruction data bytes for flash_repay.
    pub fn flash_repay_ix_data(
        amount_lamports: u64,
        borrow_ix_index: u8,
    ) -> Result<Vec<u8>, SolendError> {
        if amount_lamports == 0 {
            return Err(SolendError::ZeroAmount);
        }
        use crate::flashloan::FlashloanProvider;
        crate::flashloan::SolendProvider
            .repay_ix_data(amount_lamports, borrow_ix_index)
            .map_err(|_| SolendError::ZeroAmount)
    }

    /// Stub: validate the account bundle without parsing Pubkeys.
    pub fn validate_accounts(accounts: &SolendFlashAccounts) -> Result<(), SolendError> {
        if accounts.user_authority.is_empty() {
            return Err(SolendError::InvalidPubkey("user_authority empty".into()));
        }
        if accounts.lending_market.is_empty() {
            return Err(SolendError::InvalidPubkey("lending_market empty".into()));
        }
        if accounts.reserve.is_empty() {
            return Err(SolendError::InvalidPubkey("reserve empty".into()));
        }
        if accounts.reserve_source_liquidity.is_empty() {
            return Err(SolendError::InvalidPubkey("reserve_source_liquidity empty".into()));
        }
        if accounts.user_destination_liquidity.is_empty() {
            return Err(SolendError::InvalidPubkey("user_destination_liquidity empty".into()));
        }
        if accounts.reserve_liquidity_fee_receiver.is_empty() {
            return Err(SolendError::InvalidPubkey("reserve_liquidity_fee_receiver empty".into()));
        }
        Ok(())
    }
}

// ════════════════════════════════════════════════════════════
// Real mode — Linux / RHEL with solana-sdk
// ════════════════════════════════════════════════════════════

#[cfg(feature = "solana")]
pub mod real {
    use super::*;
    use solana_sdk::{
        instruction::{AccountMeta, Instruction},
        pubkey::Pubkey,
        sysvar,
    };
    use std::str::FromStr;

    const TOKEN_PROGRAM_ID: &str = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA";

    fn parse_pk(s: &str) -> Result<Pubkey, SolendError> {
        Pubkey::from_str(s).map_err(|_| SolendError::InvalidPubkey(s.to_string()))
    }

    /// Derive Solend's `lending_market_authority` PDA.
    ///
    /// Solend v2 uses a **single-seed** derivation:
    /// `find_program_address(&[lending_market.key], &SOLEND_PROGRAM)`.
    /// (Compare to Kamino's `find_program_address(&[b"lma", market], &KLEND)`.)
    pub fn derive_lending_market_authority(lending_market: &Pubkey) -> Result<Pubkey, SolendError> {
        let program = parse_pk(SOLEND_PROGRAM)?;
        let (pda, _bump) = Pubkey::find_program_address(&[lending_market.as_ref()], &program);
        Ok(pda)
    }

    /// Build a real `flash_borrow_reserve_liquidity` Instruction for Solend.
    ///
    /// Instruction data = `[tag=19, u64::to_le_bytes(amount)]` (9 bytes).
    /// Accounts = 7 metas matching `solendprotocol/solana-program-library@mainnet`
    /// `process_flash_borrow_reserve_liquidity` (`processor.rs:2599`).
    pub fn flash_borrow_ix(
        accounts: &SolendFlashAccounts,
        amount_lamports: u64,
    ) -> Result<Instruction, SolendError> {
        if amount_lamports == 0 {
            return Err(SolendError::ZeroAmount);
        }

        let program_id = parse_pk(SOLEND_PROGRAM)?;
        let token_program = parse_pk(TOKEN_PROGRAM_ID)?;

        // Data: [tag, amount_le_bytes]
        let mut data = Vec::with_capacity(9);
        data.push(SOLEND_FLASH_BORROW_TAG);
        data.extend_from_slice(&amount_lamports.to_le_bytes());

        let accounts_meta = vec![
            // 0: source_liquidity (reserve supply) — WRITABLE
            AccountMeta::new(parse_pk(&accounts.reserve_source_liquidity)?, false),
            // 1: destination_liquidity (user ATA) — WRITABLE
            AccountMeta::new(parse_pk(&accounts.user_destination_liquidity)?, false),
            // 2: reserve — WRITABLE
            AccountMeta::new(parse_pk(&accounts.reserve)?, false),
            // 3: lending_market — readonly
            AccountMeta::new_readonly(parse_pk(&accounts.lending_market)?, false),
            // 4: lending_market_authority (PDA) — readonly
            AccountMeta::new_readonly(parse_pk(&accounts.lending_market_authority)?, false),
            // 5: sysvar_instructions — readonly
            AccountMeta::new_readonly(sysvar::instructions::id(), false),
            // 6: token_program — readonly
            AccountMeta::new_readonly(token_program, false),
        ];

        Ok(Instruction {
            program_id,
            accounts: accounts_meta,
            data,
        })
    }

    /// Build a real `flash_repay_reserve_liquidity` Instruction for Solend.
    ///
    /// Instruction data = `[tag=20, u64::to_le_bytes(amount), borrow_ix_index]` (10 bytes).
    /// Accounts = 9 metas; account 6 is the `user_authority` signer.
    pub fn flash_repay_ix(
        accounts: &SolendFlashAccounts,
        repay_amount_lamports: u64,
        borrow_ix_index: u8,
    ) -> Result<Instruction, SolendError> {
        if repay_amount_lamports == 0 {
            return Err(SolendError::ZeroAmount);
        }

        let program_id = parse_pk(SOLEND_PROGRAM)?;
        let token_program = parse_pk(TOKEN_PROGRAM_ID)?;

        // Data: [tag, amount_le_bytes, borrow_ix_index]
        let mut data = Vec::with_capacity(10);
        data.push(SOLEND_FLASH_REPAY_TAG);
        data.extend_from_slice(&repay_amount_lamports.to_le_bytes());
        data.push(borrow_ix_index);

        let accounts_meta = vec![
            // 0: source_liquidity (user ATA, debited) — WRITABLE
            AccountMeta::new(parse_pk(&accounts.user_destination_liquidity)?, false),
            // 1: destination_liquidity (reserve supply, credited) — WRITABLE
            AccountMeta::new(parse_pk(&accounts.reserve_source_liquidity)?, false),
            // 2: flash_loan_fee_receiver — WRITABLE
            AccountMeta::new(parse_pk(&accounts.reserve_liquidity_fee_receiver)?, false),
            // 3: host_fee_receiver — WRITABLE
            AccountMeta::new(parse_pk(&accounts.host_fee_receiver)?, false),
            // 4: reserve — WRITABLE
            AccountMeta::new(parse_pk(&accounts.reserve)?, false),
            // 5: lending_market — readonly
            AccountMeta::new_readonly(parse_pk(&accounts.lending_market)?, false),
            // 6: user_transfer_authority — signer, readonly
            AccountMeta::new_readonly(parse_pk(&accounts.user_authority)?, true),
            // 7: sysvar_instructions — readonly
            AccountMeta::new_readonly(sysvar::instructions::id(), false),
            // 8: token_program — readonly
            AccountMeta::new_readonly(token_program, false),
        ];

        Ok(Instruction {
            program_id,
            accounts: accounts_meta,
            data,
        })
    }
}

// ════════════════════════════════════════════════════════════
// Tests — run on all platforms (stub API)
// ════════════════════════════════════════════════════════════

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(feature = "solana"))]
    fn sample_accounts() -> SolendFlashAccounts {
        SolendFlashAccounts {
            user_authority: "wallet111111111111111111111111111111".into(),
            lending_market: "market1111111111111111111111111111111".into(),
            lending_market_authority: "lma1111111111111111111111111111111111".into(),
            reserve: "reserve11111111111111111111111111111111".into(),
            reserve_source_liquidity: "vault11111111111111111111111111111111".into(),
            user_destination_liquidity: "ata111111111111111111111111111111111".into(),
            reserve_liquidity_fee_receiver: "feer1111111111111111111111111111111".into(),
            host_fee_receiver: "host1111111111111111111111111111111".into(),
        }
    }

    #[test]
    fn test_solend_program_id_canonical() {
        assert_eq!(SOLEND_PROGRAM, "So1endDq2YkqhipRh3WViPa8hdiSpxWy6z3Z6tMCpAo");
    }

    #[test]
    fn test_solend_tags_match_flashloan_module() {
        assert_eq!(SOLEND_FLASH_BORROW_TAG, 19);
        assert_eq!(SOLEND_FLASH_REPAY_TAG, 20);
    }

    #[cfg(not(feature = "solana"))]
    #[test]
    fn test_stub_borrow_ix_data_wraps_flashloan_module() {
        // Bit-identical to calling SolendProvider::borrow_ix_data directly —
        // that's the whole point of the wrapper: one source of truth for
        // on-wire bytes across the stub and real paths.
        use crate::flashloan::{FlashloanProvider, SolendProvider};
        let a = stub::flash_borrow_ix_data(500_000_000).unwrap();
        let b = SolendProvider.borrow_ix_data(500_000_000).unwrap();
        assert_eq!(a, b);
        assert_eq!(a.len(), 9); // 1 tag + 8 amount
        assert_eq!(a[0], SOLEND_FLASH_BORROW_TAG);
    }

    #[cfg(not(feature = "solana"))]
    #[test]
    fn test_stub_repay_ix_data_embeds_borrow_index() {
        use crate::flashloan::{FlashloanProvider, SolendProvider};
        let a = stub::flash_repay_ix_data(500_000_000, 2).unwrap();
        let b = SolendProvider.repay_ix_data(500_000_000, 2).unwrap();
        assert_eq!(a, b);
        assert_eq!(a.len(), 10);
        assert_eq!(a[0], SOLEND_FLASH_REPAY_TAG);
        assert_eq!(a[9], 2); // borrow_ix_index trailing byte
    }

    #[cfg(not(feature = "solana"))]
    #[test]
    fn test_stub_zero_amount_rejected() {
        assert_eq!(stub::flash_borrow_ix_data(0), Err(SolendError::ZeroAmount));
        assert_eq!(stub::flash_repay_ix_data(0, 2), Err(SolendError::ZeroAmount));
    }

    #[cfg(not(feature = "solana"))]
    #[test]
    fn test_stub_validate_accounts_accepts_complete_bundle() {
        assert!(stub::validate_accounts(&sample_accounts()).is_ok());
    }

    #[cfg(not(feature = "solana"))]
    #[test]
    fn test_stub_validate_accounts_rejects_missing_fields() {
        let mut a = sample_accounts();
        a.user_authority.clear();
        assert!(stub::validate_accounts(&a).is_err());

        let mut b = sample_accounts();
        b.reserve.clear();
        assert!(stub::validate_accounts(&b).is_err());
    }

    // ─── J2-E/M1: real module structural tests ───────────────────
    //
    // These run only under `--features solana`. They verify the
    // on-chain account layout matches the Solend Protocol v2 spec
    // documented at the top of this module.

    #[cfg(feature = "solana")]
    fn real_sample_accounts() -> SolendFlashAccounts {
        // 32-byte base58 pubkeys (all 1's, 2's, etc.) — structurally valid
        // but never match real accounts. Sufficient for signature / layout
        // assertions below.
        SolendFlashAccounts {
            user_authority: "11111111111111111111111111111112".into(),
            lending_market: "11111111111111111111111111111113".into(),
            lending_market_authority: "11111111111111111111111111111114".into(),
            reserve: "11111111111111111111111111111115".into(),
            reserve_source_liquidity: "11111111111111111111111111111116".into(),
            user_destination_liquidity: "11111111111111111111111111111117".into(),
            reserve_liquidity_fee_receiver: "11111111111111111111111111111118".into(),
            host_fee_receiver: "11111111111111111111111111111119".into(),
        }
    }

    #[cfg(feature = "solana")]
    #[test]
    fn test_real_flash_borrow_ix_layout() {
        let ix = real::flash_borrow_ix(&real_sample_accounts(), 500_000_000).unwrap();
        assert_eq!(
            ix.program_id.to_string(),
            SOLEND_PROGRAM,
            "flash_borrow must target Solend program"
        );
        assert_eq!(
            ix.accounts.len(),
            7,
            "flash_borrow must have 7 account metas matching Solend mainnet processor"
        );
        assert_eq!(ix.data.len(), 9, "flash_borrow data = tag(1) + amount(8)");
        assert_eq!(ix.data[0], SOLEND_FLASH_BORROW_TAG);
        // Borrow leg has NO signer (permissionless — the repay enforces atomicity).
        assert!(
            !ix.accounts.iter().any(|m| m.is_signer),
            "Solend flash_borrow must be permissionless (no signer on this ix)"
        );
    }

    #[cfg(feature = "solana")]
    #[test]
    fn test_real_flash_repay_ix_layout_and_signer() {
        let ix = real::flash_repay_ix(&real_sample_accounts(), 501_500_000, 2).unwrap();
        assert_eq!(ix.program_id.to_string(), SOLEND_PROGRAM);
        assert_eq!(ix.accounts.len(), 9, "flash_repay must have 9 account metas");
        assert_eq!(ix.data.len(), 10, "flash_repay data = tag(1) + amount(8) + borrow_ix_index(1)");
        assert_eq!(ix.data[0], SOLEND_FLASH_REPAY_TAG);
        assert_eq!(ix.data[9], 2, "trailing byte = borrow_ix_index");
        // Repay leg has exactly ONE signer, at index 6 (user_transfer_authority).
        let signer_indices: Vec<usize> = ix
            .accounts
            .iter()
            .enumerate()
            .filter_map(|(i, m)| if m.is_signer { Some(i) } else { None })
            .collect();
        assert_eq!(signer_indices, vec![6], "only account 6 must be signer");
    }

    #[cfg(feature = "solana")]
    #[test]
    fn test_real_flash_borrow_matches_mainnet_solend_processor_accounts() {
        use solana_sdk::{pubkey::Pubkey, sysvar};
        use std::str::FromStr;

        let accts = real_sample_accounts();
        let ix = real::flash_borrow_ix(&accts, 500_000_000).unwrap();
        // Official solendprotocol/solana-program-library@mainnet processor.rs:2599:
        // [source_liquidity(w), dest_liquidity(w), reserve(w), lending_market(r),
        //  lending_market_authority(r), sysvar::instructions(r), spl_token(r)]
        assert_eq!(ix.accounts.len(), 7, "Solend mainnet FlashBorrow takes exactly 7 accounts");
        assert_eq!(ix.accounts[0].pubkey, Pubkey::from_str(&accts.reserve_source_liquidity).unwrap());
        assert!(ix.accounts[0].is_writable);
        assert_eq!(ix.accounts[1].pubkey, Pubkey::from_str(&accts.user_destination_liquidity).unwrap());
        assert!(ix.accounts[1].is_writable);
        assert_eq!(ix.accounts[2].pubkey, Pubkey::from_str(&accts.reserve).unwrap());
        assert!(ix.accounts[2].is_writable);
        assert_eq!(ix.accounts[3].pubkey, Pubkey::from_str(&accts.lending_market).unwrap());
        assert!(!ix.accounts[3].is_writable);
        assert_eq!(ix.accounts[4].pubkey, Pubkey::from_str(&accts.lending_market_authority).unwrap());
        assert!(!ix.accounts[4].is_writable);
        assert_eq!(ix.accounts[5].pubkey, sysvar::instructions::id());
        assert!(!ix.accounts[5].is_writable);
        assert_eq!(
            ix.accounts[6].pubkey,
            Pubkey::from_str("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA").unwrap()
        );
        assert!(!ix.accounts[6].is_writable);
    }

    #[cfg(feature = "solana")]
    #[test]
    fn test_real_rejects_zero_amount() {
        assert_eq!(
            real::flash_borrow_ix(&real_sample_accounts(), 0),
            Err(SolendError::ZeroAmount)
        );
        assert_eq!(
            real::flash_repay_ix(&real_sample_accounts(), 0, 2),
            Err(SolendError::ZeroAmount)
        );
    }
}
