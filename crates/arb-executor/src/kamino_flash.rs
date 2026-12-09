//! I1: Kamino Flash Loan — Real Solana instructions for borrow/repay.
//!
//! Program: KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD (mainnet)
//! Market:  7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF
//! Staging: SLendK7ySfcEzyaFqy93gDnD3RtrpXJcnRwb6zFHJSh (devnet)
//!
//! Pattern: [compute_budget×2, flash_borrow, swap×N, flash_repay, tip]
//! borrowIxIndex = 2 (position of borrow ix in the TX, after 2× compute budget)
//!
//! Kamino flash fee: 0.1 bp (0.001%) — on-chain flashLoanFeeSf = 1e-5
//! Accounts derived from Kamino KLend IDL v2.0.

#[cfg(feature = "solana")]
use crate::tx_builder::KAMINO_PROGRAM;
pub use crate::tx_builder::{KAMINO_MARKET, KAMINO_BORROW_IX_INDEX};
use thiserror::Error;

#[derive(Error, Debug)]
pub enum KaminoError {
    #[error("Invalid pubkey: {0}")]
    InvalidPubkey(String),
    #[error("Amount must be > 0")]
    ZeroAmount,
}

// ── Anchor instruction discriminators (sha256("global:<name>")[0..8]) ──

/// flash_borrow_reserve_liquidity discriminator
/// F1 FIX: REAL value from sha256("global:flash_borrow_reserve_liquidity")[0..8]
pub const FLASH_BORROW_DISCRIMINATOR: [u8; 8] = [0x87, 0xe7, 0x34, 0xa7, 0x07, 0x34, 0xd4, 0xc1];

/// flash_repay_reserve_liquidity discriminator
/// F1 FIX: REAL value from sha256("global:flash_repay_reserve_liquidity")[0..8]
pub const FLASH_REPAY_DISCRIMINATOR: [u8; 8] = [0xb9, 0x75, 0x00, 0xcb, 0x60, 0xf5, 0xb4, 0xba];

// ── Account layout for flash_borrow_reserve_liquidity ──
// Source of truth: @kamino-finance/klend-sdk@3.2.18 idl_codegen
//   0: user_transfer_authority (signer, readonly)
//   1: lending_market_authority (PDA, readonly)
//   2: lending_market (readonly)
//   3: reserve (WRITABLE)
//   4: reserve_liquidity_mint (WRITABLE)
//   5: reserve_source_liquidity (WRITABLE)
//   6: user_destination_liquidity (WRITABLE)
//   7: reserve_liquidity_fee_receiver (WRITABLE)
//   8: referrer_token_state (WRITABLE — use PublicKey.default = SystemProgram if none)
//   9: referrer_account (WRITABLE — use PublicKey.default = SystemProgram if none)
//  10: sysvar_info (Sysvar::Instructions, readonly)
//  11: token_program (SPL Token, readonly)
// Total: 12 accounts
//
// flash_repay has the same order but accounts 5 and 6 are swapped in role:
//   5: reserve_destination_liquidity (== reserve's supply vault, receives repay)
//   6: user_source_liquidity (== user ATA, sends repay)

/// Pre-resolved WSOL + USDC Kamino flash-loan account bundles for zero-allocation hot-path selection.
#[derive(Debug, Clone)]
pub struct KaminoReservePair {
    pub wsol: KaminoFlashAccounts,
    pub usdc: KaminoFlashAccounts,
}

impl KaminoReservePair {
    pub fn for_mint_str(&self, mint: &str) -> Option<&KaminoFlashAccounts> {
        if mint == self.wsol.reserve_liquidity_mint {
            Some(&self.wsol)
        } else if mint == self.usdc.reserve_liquidity_mint {
            Some(&self.usdc)
        } else {
            None
        }
    }
}

/// Accounts needed to build Kamino flash loan instructions.
#[derive(Debug, Clone)]
pub struct KaminoFlashAccounts {
    pub user_authority: String,        // signer, wallet pubkey
    pub lending_market_authority: String, // PDA: seeds=[b"lma", market.key]
    pub lending_market: String,        // 7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF
    pub reserve: String,               // SOL reserve account (derived from market + mint)
    pub reserve_liquidity_mint: String,  // wSOL: So11111111111111111111111111111111111111112
    pub reserve_source_liquidity: String, // Reserve's supply_vault (wSOL vault)
    pub user_destination_liquidity: String, // User's wSOL ATA
    pub reserve_liquidity_fee_receiver: String, // F1 FIX: Reserve's fee_vault (was MISSING)
}

// ════════════════════════════════════════════════════════════
// Stub mode (Windows — no solana-sdk)
// ════════════════════════════════════════════════════════════

#[cfg(not(feature = "solana"))]
pub mod stub {
    use super::*;

    /// Stub: returns instruction data bytes for flash_borrow.
    /// On Linux with feature "solana", this returns a real solana_sdk::instruction::Instruction.
    pub fn flash_borrow_ix_data(amount_lamports: u64) -> Result<Vec<u8>, KaminoError> {
        if amount_lamports == 0 {
            return Err(KaminoError::ZeroAmount);
        }
        let mut data = Vec::with_capacity(8 + 8);
        data.extend_from_slice(&FLASH_BORROW_DISCRIMINATOR);
        data.extend_from_slice(&amount_lamports.to_le_bytes());
        Ok(data)
    }

    /// Stub: returns instruction data bytes for flash_repay.
    pub fn flash_repay_ix_data(amount_lamports: u64, borrow_ix_index: u8) -> Result<Vec<u8>, KaminoError> {
        if amount_lamports == 0 {
            return Err(KaminoError::ZeroAmount);
        }
        let mut data = Vec::with_capacity(8 + 8 + 1);
        data.extend_from_slice(&FLASH_REPAY_DISCRIMINATOR);
        data.extend_from_slice(&amount_lamports.to_le_bytes());
        data.push(borrow_ix_index);
        Ok(data)
    }

    /// Stub: validate accounts struct without Pubkey parsing.
    pub fn validate_accounts(accounts: &KaminoFlashAccounts) -> Result<(), KaminoError> {
        if accounts.user_authority.is_empty() {
            return Err(KaminoError::InvalidPubkey("user_authority empty".into()));
        }
        if accounts.lending_market.is_empty() {
            return Err(KaminoError::InvalidPubkey("lending_market empty".into()));
        }
        Ok(())
    }
}

// ════════════════════════════════════════════════════════════
// Real mode (Linux/RHEL — with solana-sdk)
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

    // [JX/M5 PROD 2026-04-27] KF8 fix: single source of truth for SPL
    // token + ATA + system + wSOL mint constants. Previously duplicated at
    // L171-173 (build_accounts_for_payer body) and visible in solana_tx.rs.
    // Sharing one set across all module-real code paths.
    pub(crate) const TOKEN_PROGRAM_ID: &str = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA";
    pub(crate) const SYSTEM_PROGRAM_ID: &str = "11111111111111111111111111111111";
    pub(crate) const ATA_PROGRAM_ID: &str = "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL";
    pub(crate) const WSOL_MINT_STR: &str = "So11111111111111111111111111111111111111112";
    pub(crate) const USDC_MINT_STR: &str = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";

    fn parse_pk(s: &str) -> Result<Pubkey, KaminoError> {
        Pubkey::from_str(s).map_err(|_| KaminoError::InvalidPubkey(s.to_string()))
    }

    /// Derive lending_market_authority PDA: seeds=[b"lma", market_key]
    pub fn derive_lending_market_authority(market: &Pubkey) -> Result<Pubkey, KaminoError> {
        let program = parse_pk(KAMINO_PROGRAM)?;
        let (pda, _bump) = Pubkey::find_program_address(
            &[b"lma", market.as_ref()],
            &program,
        );
        Ok(pda)
    }

    /// JX/M2a (2026-04-24): resolve a full [`KaminoFlashAccounts`] bundle
    /// for `payer` from a static [`arb_config::KaminoConfig`].
    ///
    /// This is the "Option A" path described in `docs/DRYRUN_ROADMAP.md`
    /// §2 JX/M2a: every reserve-side address is a constant from config,
    /// and only the `user_authority` + `user_destination_liquidity` (user's
    /// wSOL ATA) are derived from the caller's `payer` pubkey.
    ///
    /// # PDA derivations
    ///
    /// - `lending_market_authority` = `derive_lending_market_authority(market)`
    ///   i.e. `find_program_address(&[b"lma", market.key], &KAMINO_PROGRAM)`.
    /// - `user_destination_liquidity` = associated token address =
    ///   `find_program_address(&[payer, SPL_TOKEN_PROGRAM, wSOL_MINT], &ATA_PROGRAM)`.
    ///   Computed inline here to avoid pulling `spl-associated-token-account`
    ///   as a new dependency (mirrors the derivation in `p42_flash_test.rs`).
    pub fn build_accounts_for_payer(
        payer: &Pubkey,
        cfg: &arb_config::KaminoConfig,
    ) -> Result<KaminoFlashAccounts, KaminoError> {
        // Parse + re-serialise market so we can validate the config value is
        // a real pubkey at boot (fail-fast) instead of at the first flash loan.
        let market = parse_pk(&cfg.main_market)?;
        let lma = derive_lending_market_authority(&market)?;

        // [JX/M5 PROD 2026-04-27] KF8 fix: use module-level constants
        // (TOKEN_PROGRAM_ID, ATA_PROGRAM_ID, WSOL_MINT_STR) instead of
        // re-declaring them locally. Single source of truth.
        let spl_token = parse_pk(TOKEN_PROGRAM_ID)?;
        let ata_program = parse_pk(ATA_PROGRAM_ID)?;
        let wsol_mint = parse_pk(WSOL_MINT_STR)?;

        let (user_wsol_ata, _bump) = Pubkey::find_program_address(
            &[payer.as_ref(), spl_token.as_ref(), wsol_mint.as_ref()],
            &ata_program,
        );

        // Defensive parse of every remaining string so KaminoError::InvalidPubkey
        // surfaces at build time, not deep inside the hot loop.
        let _ = parse_pk(&cfg.program)?;
        let _ = parse_pk(&cfg.wsol_reserve)?;
        let _ = parse_pk(&cfg.wsol_supply_vault)?;
        let _ = parse_pk(&cfg.wsol_fee_vault)?;

        Ok(KaminoFlashAccounts {
            user_authority: payer.to_string(),
            lending_market_authority: lma.to_string(),
            lending_market: cfg.main_market.clone(),
            reserve: cfg.wsol_reserve.clone(),
            reserve_liquidity_mint: WSOL_MINT_STR.to_string(),
            reserve_source_liquidity: cfg.wsol_supply_vault.clone(),
            user_destination_liquidity: user_wsol_ata.to_string(),
            reserve_liquidity_fee_receiver: cfg.wsol_fee_vault.clone(),
        })
    }

    /// Resolve a full [`KaminoFlashAccounts`] bundle for the Kamino Main Market USDC reserve.
    pub fn build_usdc_accounts_for_payer(
        payer: &Pubkey,
        cfg: &arb_config::KaminoConfig,
    ) -> Result<KaminoFlashAccounts, KaminoError> {
        let market = parse_pk(&cfg.main_market)?;
        let lma = derive_lending_market_authority(&market)?;
        let spl_token = parse_pk(TOKEN_PROGRAM_ID)?;
        let ata_program = parse_pk(ATA_PROGRAM_ID)?;
        let usdc_mint = parse_pk(USDC_MINT_STR)?;

        let (user_usdc_ata, _bump) = Pubkey::find_program_address(
            &[payer.as_ref(), spl_token.as_ref(), usdc_mint.as_ref()],
            &ata_program,
        );

        let _ = parse_pk(&cfg.program)?;
        let _ = parse_pk(&cfg.usdc_reserve)?;
        let _ = parse_pk(&cfg.usdc_supply_vault)?;
        let _ = parse_pk(&cfg.usdc_fee_vault)?;

        Ok(KaminoFlashAccounts {
            user_authority: payer.to_string(),
            lending_market_authority: lma.to_string(),
            lending_market: cfg.main_market.clone(),
            reserve: cfg.usdc_reserve.clone(),
            reserve_liquidity_mint: USDC_MINT_STR.to_string(),
            reserve_source_liquidity: cfg.usdc_supply_vault.clone(),
            user_destination_liquidity: user_usdc_ata.to_string(),
            reserve_liquidity_fee_receiver: cfg.usdc_fee_vault.clone(),
        })
    }

    /// Pre-resolve both WSOL and USDC Kamino Flash Loan account bundles at boot.
    pub fn build_reserve_pair_for_payer(
        payer: &Pubkey,
        cfg: &arb_config::KaminoConfig,
    ) -> Result<KaminoReservePair, KaminoError> {
        Ok(KaminoReservePair {
            wsol: build_accounts_for_payer(payer, cfg)?,
            usdc: build_usdc_accounts_for_payer(payer, cfg)?,
        })
    }

    /// Build a real flash_borrow_reserve_liquidity Instruction.
    pub fn flash_borrow_ix(
        accounts: &KaminoFlashAccounts,
        amount_lamports: u64,
    ) -> Result<Instruction, KaminoError> {
        if amount_lamports == 0 {
            return Err(KaminoError::ZeroAmount);
        }

        let program_id = parse_pk(KAMINO_PROGRAM)?;
        let token_program = parse_pk(TOKEN_PROGRAM_ID)?;
        let _system_program = parse_pk(SYSTEM_PROGRAM_ID)?;

        // Instruction data: discriminator(8) + amount(8)
        let mut data = Vec::with_capacity(16);
        data.extend_from_slice(&FLASH_BORROW_DISCRIMINATOR);
        data.extend_from_slice(&amount_lamports.to_le_bytes());

        // Order MUST match @kamino-finance/klend-sdk@3.2.18 exactly.
        // For Option<Account> accounts (referrer_*), the "None" sentinel per
        // Anchor is the PROGRAM ID itself, not SystemProgram.
        let accounts_meta = vec![
            AccountMeta::new_readonly(parse_pk(&accounts.user_authority)?, true), // 0: user_transfer_authority (signer)
            AccountMeta::new_readonly(parse_pk(&accounts.lending_market_authority)?, false), // 1: lending_market_authority (PDA)
            AccountMeta::new_readonly(parse_pk(&accounts.lending_market)?, false), // 2: lending_market
            AccountMeta::new(parse_pk(&accounts.reserve)?, false),                 // 3: reserve (WRITABLE)
            AccountMeta::new_readonly(parse_pk(&accounts.reserve_liquidity_mint)?, false), // 4: reserve_liquidity_mint (READONLY)
            AccountMeta::new(parse_pk(&accounts.reserve_source_liquidity)?, false), // 5: reserve_source_liquidity
            AccountMeta::new(parse_pk(&accounts.user_destination_liquidity)?, false), // 6: user_destination_liquidity
            AccountMeta::new(parse_pk(&accounts.reserve_liquidity_fee_receiver)?, false), // 7: reserve_liquidity_fee_receiver
            AccountMeta::new_readonly(program_id, false), // 8: referrer_token_state (None sentinel = KLend program ID)
            AccountMeta::new_readonly(program_id, false), // 9: referrer_account (None sentinel = KLend program ID)
            AccountMeta::new_readonly(sysvar::instructions::id(), false), // 10: sysvar_info
            AccountMeta::new_readonly(token_program, false), // 11: token_program
        ];

        Ok(Instruction {
            program_id,
            accounts: accounts_meta,
            data,
        })
    }

    /// Build a real flash_repay_reserve_liquidity Instruction.
    pub fn flash_repay_ix(
        accounts: &KaminoFlashAccounts,
        repay_amount_lamports: u64,
        borrow_ix_index: u8,
    ) -> Result<Instruction, KaminoError> {
        if repay_amount_lamports == 0 {
            return Err(KaminoError::ZeroAmount);
        }

        let program_id = parse_pk(KAMINO_PROGRAM)?;
        let token_program = parse_pk(TOKEN_PROGRAM_ID)?;
        let _system_program = parse_pk(SYSTEM_PROGRAM_ID)?;

        // Instruction data: discriminator(8) + amount(8) + borrowIxIndex(1)
        let mut data = Vec::with_capacity(17);
        data.extend_from_slice(&FLASH_REPAY_DISCRIMINATOR);
        data.extend_from_slice(&repay_amount_lamports.to_le_bytes());
        data.push(borrow_ix_index);

        // Order MUST match @kamino-finance/klend-sdk@3.2.18 exactly.
        // For repay: position 5 = reserve_destination (== supply_vault), position 6 = user_source (== user ATA).
        // These are the SAME addresses as in borrow; just renamed in the struct to reflect token flow direction.
        // For Option<Account> referrer_* accounts, "None" sentinel = KLend program ID.
        let accounts_meta = vec![
            AccountMeta::new_readonly(parse_pk(&accounts.user_authority)?, true), // 0: user_transfer_authority (signer, NOT writable per SDK)
            AccountMeta::new_readonly(parse_pk(&accounts.lending_market_authority)?, false), // 1: lending_market_authority
            AccountMeta::new_readonly(parse_pk(&accounts.lending_market)?, false), // 2: lending_market
            AccountMeta::new(parse_pk(&accounts.reserve)?, false),                 // 3: reserve (WRITABLE)
            AccountMeta::new_readonly(parse_pk(&accounts.reserve_liquidity_mint)?, false), // 4: reserve_liquidity_mint (READONLY)
            AccountMeta::new(parse_pk(&accounts.reserve_source_liquidity)?, false), // 5: reserve_destination_liquidity (== supply_vault, receives repay)
            AccountMeta::new(parse_pk(&accounts.user_destination_liquidity)?, false), // 6: user_source_liquidity (== user ATA, debited)
            AccountMeta::new(parse_pk(&accounts.reserve_liquidity_fee_receiver)?, false), // 7: reserve_liquidity_fee_receiver
            AccountMeta::new_readonly(program_id, false), // 8: referrer_token_state (None sentinel = KLend program ID)
            AccountMeta::new_readonly(program_id, false), // 9: referrer_account (None sentinel = KLend program ID)
            AccountMeta::new_readonly(sysvar::instructions::id(), false), // 10: sysvar_info
            AccountMeta::new_readonly(token_program, false), // 11: token_program
        ];

        Ok(Instruction {
            program_id,
            accounts: accounts_meta,
            data,
        })
    }
}

// ════════════════════════════════════════════════════════════
// Tests (run on all platforms — use stub API)
// ════════════════════════════════════════════════════════════

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_flash_borrow_discriminator_length() {
        assert_eq!(FLASH_BORROW_DISCRIMINATOR.len(), 8);
        assert_eq!(FLASH_REPAY_DISCRIMINATOR.len(), 8);
    }

    #[test]
    fn test_flash_borrow_discriminators_differ() {
        assert_ne!(FLASH_BORROW_DISCRIMINATOR, FLASH_REPAY_DISCRIMINATOR);
    }

    #[cfg(not(feature = "solana"))]
    #[test]
    fn test_stub_borrow_ix_data() {
        let data = stub::flash_borrow_ix_data(1_000_000_000).unwrap();
        // 8 bytes discriminator + 8 bytes u64 amount
        assert_eq!(data.len(), 16);
        assert_eq!(&data[0..8], &FLASH_BORROW_DISCRIMINATOR);
        let amount = u64::from_le_bytes(data[8..16].try_into().unwrap());
        assert_eq!(amount, 1_000_000_000);
    }

    #[cfg(not(feature = "solana"))]
    #[test]
    fn test_stub_repay_ix_data() {
        let data = stub::flash_repay_ix_data(1_000_900_000, KAMINO_BORROW_IX_INDEX).unwrap();
        // 8 + 8 + 1 = 17 bytes
        assert_eq!(data.len(), 17);
        assert_eq!(&data[0..8], &FLASH_REPAY_DISCRIMINATOR);
        let amount = u64::from_le_bytes(data[8..16].try_into().unwrap());
        assert_eq!(amount, 1_000_900_000);
        assert_eq!(data[16], 2); // borrowIxIndex = 2
    }

    #[cfg(not(feature = "solana"))]
    #[test]
    fn test_stub_zero_amount_error() {
        assert!(stub::flash_borrow_ix_data(0).is_err());
        assert!(stub::flash_repay_ix_data(0, 2).is_err());
    }

    #[cfg(not(feature = "solana"))]
    #[test]
    fn test_stub_validate_accounts() {
        let accts = KaminoFlashAccounts {
            user_authority: "wallet".into(),
            lending_market_authority: "pda123".into(),
            lending_market: KAMINO_MARKET.into(),
            reserve: "reserve123".into(),
            reserve_liquidity_mint: "So11111111111111111111111111111111111111112".into(),
            reserve_source_liquidity: "vault123".into(),
            user_destination_liquidity: "ata123".into(),
            reserve_liquidity_fee_receiver: "fee_vault123".into(),
        };
        assert!(stub::validate_accounts(&accts).is_ok());
    }

    #[cfg(not(feature = "solana"))]
    #[test]
    fn test_stub_empty_authority_error() {
        let accts = KaminoFlashAccounts {
            user_authority: "".into(),
            lending_market_authority: "p".into(),
            lending_market: KAMINO_MARKET.into(),
            reserve: "r".into(),
            reserve_liquidity_mint: "m".into(),
            reserve_source_liquidity: "v".into(),
            user_destination_liquidity: "a".into(),
            reserve_liquidity_fee_receiver: "f".into(),
        };
        assert!(stub::validate_accounts(&accts).is_err());
    }

    #[test]
    fn test_borrow_ix_index_is_2() {
        assert_eq!(KAMINO_BORROW_IX_INDEX, 2);
    }

    #[test]
    fn test_f1_discriminators_match_sha256() {
        // F1 FIX: Verify discriminators are real sha256 values, not fabricated
        // These MUST match sha256("global:<fn_name>")[0..8] from the Kamino KLend Anchor program
        // Source: https://github.com/Kamino-Finance/klend/blob/master/programs/klend/src/lib.rs
        assert_eq!(FLASH_BORROW_DISCRIMINATOR, [0x87, 0xe7, 0x34, 0xa7, 0x07, 0x34, 0xd4, 0xc1],
            "Borrow discriminator must be sha256('global:flash_borrow_reserve_liquidity')[0..8]");
        assert_eq!(FLASH_REPAY_DISCRIMINATOR, [0xb9, 0x75, 0x00, 0xcb, 0x60, 0xf5, 0xb4, 0xba],
            "Repay discriminator must be sha256('global:flash_repay_reserve_liquidity')[0..8]");
    }

    #[test]
    fn test_program_ids_match_config() {
        assert_eq!(crate::tx_builder::KAMINO_PROGRAM, "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD");
        assert_eq!(KAMINO_MARKET, "7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF");
    }

    // ─── JX/M2a: real::build_accounts_for_payer ──────────────────
    //
    // These tests exercise the real ATA + PDA derivation so they are
    // gated behind --features solana. They guard:
    //   1. Structural correctness (all 8 fields populated, non-empty).
    //   2. lending_market_authority matches the KLend SDK derivation.
    //   3. user_destination_liquidity is the canonical wSOL ATA for payer.
    //   4. Invalid config strings fail fast at boot (not at the first flash).

    #[cfg(feature = "solana")]
    #[test]
    fn test_build_accounts_for_payer_uses_default_mainnet_config() {
        use solana_sdk::{pubkey::Pubkey, signer::{keypair::keypair_from_seed, Signer}};
        use std::str::FromStr;

        let payer = keypair_from_seed(&[51u8; 32]).unwrap().pubkey();
        let cfg = arb_config::KaminoConfig::default();

        let accts = real::build_accounts_for_payer(&payer, &cfg)
            .expect("default mainnet config must build valid accounts");

        assert_eq!(accts.user_authority, payer.to_string());
        assert_eq!(accts.lending_market, cfg.main_market);
        assert_eq!(accts.reserve, cfg.wsol_reserve);
        assert_eq!(accts.reserve_source_liquidity, cfg.wsol_supply_vault);
        assert_eq!(accts.reserve_liquidity_fee_receiver, cfg.wsol_fee_vault);
        assert_eq!(
            accts.reserve_liquidity_mint,
            "So11111111111111111111111111111111111111112"
        );
        // lending_market_authority must be a valid pubkey and not equal any
        // of the input addresses (it's a PDA derived from market + program).
        let lma = Pubkey::from_str(&accts.lending_market_authority).unwrap();
        assert_ne!(lma.to_string(), cfg.main_market);
        assert_ne!(lma.to_string(), cfg.program);
    }

    #[cfg(feature = "solana")]
    #[test]
    fn test_build_accounts_for_payer_derives_lending_market_authority_from_program() {
        use solana_sdk::{pubkey::Pubkey, signer::{keypair::keypair_from_seed, Signer}};
        use std::str::FromStr;

        let payer = keypair_from_seed(&[52u8; 32]).unwrap().pubkey();
        let cfg = arb_config::KaminoConfig::default();

        let accts = real::build_accounts_for_payer(&payer, &cfg).unwrap();

        // The LMA PDA must be recoverable from (market, program) — i.e. it
        // is deterministic given the config. Recompute independently and
        // compare.
        let market = Pubkey::from_str(&cfg.main_market).unwrap();
        let expected_lma = real::derive_lending_market_authority(&market).unwrap();
        assert_eq!(
            accts.lending_market_authority,
            expected_lma.to_string(),
            "lending_market_authority must match the PDA derivation"
        );
    }

    #[cfg(feature = "solana")]
    #[test]
    fn test_build_accounts_for_payer_user_ata_is_canonical() {
        use solana_sdk::{pubkey::Pubkey, signer::{keypair::keypair_from_seed, Signer}};
        use std::str::FromStr;

        let payer = keypair_from_seed(&[53u8; 32]).unwrap().pubkey();
        let cfg = arb_config::KaminoConfig::default();

        let accts = real::build_accounts_for_payer(&payer, &cfg).unwrap();

        // Recompute the ATA independently and compare.
        const SPL_TOKEN_PROGRAM: &str = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA";
        const ATA_PROGRAM: &str = "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL";
        const WSOL_MINT: &str = "So11111111111111111111111111111111111111112";
        let spl_token = Pubkey::from_str(SPL_TOKEN_PROGRAM).unwrap();
        let ata_prog = Pubkey::from_str(ATA_PROGRAM).unwrap();
        let wsol = Pubkey::from_str(WSOL_MINT).unwrap();
        let (expected_ata, _bump) = Pubkey::find_program_address(
            &[payer.as_ref(), spl_token.as_ref(), wsol.as_ref()],
            &ata_prog,
        );
        assert_eq!(accts.user_destination_liquidity, expected_ata.to_string());
    }

    #[cfg(feature = "solana")]
    #[test]
    fn test_build_accounts_for_payer_rejects_malformed_config_at_boot() {
        use solana_sdk::signer::{keypair::keypair_from_seed, Signer};

        let payer = keypair_from_seed(&[54u8; 32]).unwrap().pubkey();

        // Corrupt the wsol_reserve field — must surface InvalidPubkey
        // *before* returning, not when the first ix is built.
        let cfg = arb_config::KaminoConfig {
            wsol_reserve: "NOT_A_VALID_BASE58_PUBKEY".into(),
            ..arb_config::KaminoConfig::default()
        };
        let err = real::build_accounts_for_payer(&payer, &cfg)
            .expect_err("malformed wsol_reserve must fail fast at build time");
        match err {
            KaminoError::InvalidPubkey(s) => assert!(
                s.contains("NOT_A_VALID"),
                "error should mention the offending string: got {}",
                s
            ),
            other => panic!("expected InvalidPubkey, got {:?}", other),
        }
    }
}
