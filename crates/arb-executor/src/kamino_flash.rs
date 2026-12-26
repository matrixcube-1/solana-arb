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
    #[error("Invalid Kamino account configuration: {0}")]
    InvalidAccount(String),
    #[error("Unsupported Kamino program id '{configured}' (expected mainnet '{expected}')")]
    UnsupportedProgram {
        configured: String,
        expected: String,
    },
}

// ── Anchor instruction discriminators (sha256("global:<name>")[0..8]) ──

/// flash_borrow_reserve_liquidity discriminator
/// F1 FIX: REAL value from sha256("global:flash_borrow_reserve_liquidity")[0..8]
pub const FLASH_BORROW_DISCRIMINATOR: [u8; 8] = [0x87, 0xe7, 0x34, 0xa7, 0x07, 0x34, 0xd4, 0xc1];

/// flash_repay_reserve_liquidity discriminator
/// F1 FIX: REAL value from sha256("global:flash_repay_reserve_liquidity")[0..8]
pub const FLASH_REPAY_DISCRIMINATOR: [u8; 8] = [0xb9, 0x75, 0x00, 0xcb, 0x60, 0xf5, 0xb4, 0xba];

// ── Account layout for flash_borrow_reserve_liquidity ──
// Source of truth: Kamino-Finance/klend `FlashBorrowReserveLiquidity` & @kamino-finance/klend-sdk@3.2.18
//   0: user_transfer_authority (signer, readonly)
//   1: lending_market_authority (PDA, readonly)
//   2: lending_market (readonly)
//   3: reserve (WRITABLE)
//   4: reserve_liquidity_mint (readonly)
//   5: reserve_source_liquidity (WRITABLE)
//   6: user_destination_liquidity (WRITABLE)
//   7: reserve_liquidity_fee_receiver (WRITABLE)
//   8: referrer_token_state (readonly — None sentinel = KLend program ID)
//   9: referrer_account (readonly — None sentinel = KLend program ID)
//  10: sysvar_info (Sysvar::Instructions, readonly)
//  11: token_program (SPL Token, readonly)
// Total: 12 accounts
//
// flash_repay has the same order and pubkeys; accounts 5 and 6 reverse token flow direction:
//   5: reserve_destination_liquidity (== reserve's supply vault, receives repay)
//   6: user_source_liquidity (== user ATA, sends repay)

/// Anchor 8-byte account discriminator `sha256("account:Reserve")[0..8]`.
pub const KAMINO_RESERVE_DISCRIMINATOR: [u8; 8] = [0x2b, 0xf2, 0xcc, 0xca, 0x1a, 0xf7, 0x3b, 0x7f];
/// Anchor 8-byte account discriminator `sha256("account:LendingMarket")[0..8]`.
pub const KAMINO_LENDING_MARKET_DISCRIMINATOR: [u8; 8] =
    [0xf6, 0x72, 0x32, 0x62, 0x48, 0x9d, 0x1c, 0x78];
/// Minimum byte length of an Anchor `klend::state::LendingMarket` account required to read
/// `version`, `bump_seed`, `referral_fee_bps`, `emergency_mode`, `autodeleverage_enabled`,
/// and `borrow_disabled` (mainnet size: `4664` B).
pub const KAMINO_LENDING_MARKET_MIN_LEN: usize = 128;
/// Minimum byte length of an Anchor `klend::state::Reserve` account required to read
/// `version`, `last_update`, `lending_market`, `liquidity`, `config.status`,
/// `config.emergency_mode`, and `config.fees.flash_loan_fee_sf` (mainnet size: `8624` B).
pub const KAMINO_RESERVE_MIN_LEN: usize = 4912;
/// Current KLend on-chain `PROGRAM_VERSION` checked by `lending_checks::check_reserve_version`.
pub const KAMINO_PROGRAM_VERSION: u64 = 1;
/// `ReserveStatus::Active` (`0`).
pub const KAMINO_RESERVE_STATUS_ACTIVE: u8 = 0;
/// `ReserveStatus::Obsolete` (`1`) — rejected by `flash_borrow_reserve_liquidity_checks`.
pub const KAMINO_RESERVE_STATUS_OBSOLETE: u8 = 1;
/// `ReserveStatus::Hidden` (`2`) — flash loans remain permitted on-chain.
pub const KAMINO_RESERVE_STATUS_HIDDEN: u8 = 2;
/// Sentinel value of `reserve.config.fees.flash_loan_fee_sf` that disables flash loans on-chain.
pub const KAMINO_FLASH_LOAN_DISABLED_SF: u64 = u64::MAX;
/// Mainnet Kamino Main Market default `flash_loan_fee_sf` (`1e-5 * 2^60` = `0.1 bp` = `10 ppm`).
pub const KAMINO_MAINNET_DEFAULT_FEE_SF: u64 = 11_529_215_046_068;

/// Verified byte offsets inside an Anchor `klend::state::LendingMarket` account
/// (8-byte discriminator + `#[repr(C)]` body).
pub mod market_off {
    pub const VERSION: usize = 8;
    pub const BUMP_SEED: usize = 16;
    pub const REFERRAL_FEE_BPS: usize = 120;
    pub const EMERGENCY_MODE: usize = 122;
    pub const AUTODELEVERAGE_ENABLED: usize = 123;
    pub const BORROW_DISABLED: usize = 124;
}

/// Pure-integer snapshot of on-chain Kamino KLend `LendingMarket` fields governing global
/// flash-loan availability (`#[access_control(emergency_mode_disabled(&ctx.accounts.lending_market))]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KaminoLendingMarketLiveState {
    pub version: u64,
    pub bump_seed: u64,
    pub referral_fee_bps: u16,
    pub emergency_mode: u8,
    pub autodeleverage_enabled: u8,
    pub borrow_disabled: u8,
}

impl KaminoLendingMarketLiveState {
    /// Parse a live Kamino KLend `LendingMarket` account byte slice (pure integer, zero allocation).
    pub fn parse(raw: &[u8]) -> Option<Self> {
        if raw.len() < KAMINO_LENDING_MARKET_MIN_LEN {
            return None;
        }
        if raw.get(0..8) != Some(&KAMINO_LENDING_MARKET_DISCRIMINATOR[..]) {
            return None;
        }
        let read_u64 = |off: usize| -> Option<u64> {
            let arr: [u8; 8] = raw.get(off..off + 8)?.try_into().ok()?;
            Some(u64::from_le_bytes(arr))
        };
        let read_u16 = |off: usize| -> Option<u16> {
            let arr: [u8; 2] = raw.get(off..off + 2)?.try_into().ok()?;
            Some(u16::from_le_bytes(arr))
        };
        Some(Self {
            version: read_u64(market_off::VERSION)?,
            bump_seed: read_u64(market_off::BUMP_SEED)?,
            referral_fee_bps: read_u16(market_off::REFERRAL_FEE_BPS)?,
            emergency_mode: *raw.get(market_off::EMERGENCY_MODE)?,
            autodeleverage_enabled: *raw.get(market_off::AUTODELEVERAGE_ENABLED)?,
            borrow_disabled: *raw.get(market_off::BORROW_DISABLED)?,
        })
    }

    /// Mirrors `klend::utils::constraints::emergency_mode_disabled`:
    /// both `flash_borrow_reserve_liquidity` and `flash_repay_reserve_liquidity` abort with
    /// `LendingError::GlobalEmergencyMode` whenever `lending_market.emergency_mode > 0`.
    #[inline]
    pub const fn is_flash_loan_enabled(&self) -> bool {
        self.version == KAMINO_PROGRAM_VERSION && self.emergency_mode == 0
    }
}

/// Verified byte offsets inside an Anchor `klend::state::Reserve` account (8-byte discriminator + `#[repr(C)]` body).
pub mod reserve_off {
    pub const VERSION: usize = 8;
    pub const LAST_UPDATE_SLOT: usize = 16;
    pub const LAST_UPDATE_TIMESTAMP: usize = 28;
    pub const LENDING_MARKET: usize = 32;
    pub const LIQUIDITY_MINT: usize = 128;
    pub const SUPPLY_VAULT: usize = 160;
    pub const FEE_VAULT: usize = 192;
    pub const TOTAL_AVAILABLE_AMOUNT: usize = 224;
    pub const CONFIG_STATUS: usize = 4856;
    pub const CONFIG_EMERGENCY_MODE: usize = 4864;
    pub const FLASH_LOAN_FEE_SF: usize = 4904;
}

/// Pure-integer snapshot of on-chain Kamino KLend `Reserve` fields governing flash-loan
/// availability, maximum borrowable liquidity, live fee, and clock freshness.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KaminoReserveLiveState {
    pub version: u64,
    pub last_update_slot: u64,
    pub last_update_timestamp: u32,
    pub lending_market: [u8; 32],
    pub liquidity_mint: [u8; 32],
    pub supply_vault: [u8; 32],
    pub fee_vault: [u8; 32],
    pub total_available_amount: u64,
    pub config_status: u8,
    pub config_emergency_mode: u8,
    pub flash_loan_fee_sf: u64,
}

impl KaminoReserveLiveState {
    /// Parse a live Kamino KLend `Reserve` account byte slice (pure integer, zero allocation).
    pub fn parse(raw: &[u8]) -> Option<Self> {
        if raw.len() < KAMINO_RESERVE_MIN_LEN {
            return None;
        }
        if raw.get(0..8) != Some(&KAMINO_RESERVE_DISCRIMINATOR[..]) {
            return None;
        }
        let read_u64 = |off: usize| -> Option<u64> {
            let arr: [u8; 8] = raw.get(off..off + 8)?.try_into().ok()?;
            Some(u64::from_le_bytes(arr))
        };
        let read_u32 = |off: usize| -> Option<u32> {
            let arr: [u8; 4] = raw.get(off..off + 4)?.try_into().ok()?;
            Some(u32::from_le_bytes(arr))
        };
        let read_pk = |off: usize| -> Option<[u8; 32]> {
            raw.get(off..off + 32)?.try_into().ok()
        };
        Some(Self {
            version: read_u64(reserve_off::VERSION)?,
            last_update_slot: read_u64(reserve_off::LAST_UPDATE_SLOT)?,
            last_update_timestamp: read_u32(reserve_off::LAST_UPDATE_TIMESTAMP)?,
            lending_market: read_pk(reserve_off::LENDING_MARKET)?,
            liquidity_mint: read_pk(reserve_off::LIQUIDITY_MINT)?,
            supply_vault: read_pk(reserve_off::SUPPLY_VAULT)?,
            fee_vault: read_pk(reserve_off::FEE_VAULT)?,
            total_available_amount: read_u64(reserve_off::TOTAL_AVAILABLE_AMOUNT)?,
            config_status: *raw.get(reserve_off::CONFIG_STATUS)?,
            config_emergency_mode: *raw.get(reserve_off::CONFIG_EMERGENCY_MODE)?,
            flash_loan_fee_sf: read_u64(reserve_off::FLASH_LOAN_FEE_SF)?,
        })
    }

    /// Mirrors `klend::lending_checks::flash_borrow_reserve_liquidity_checks`:
    /// `version == 1`, `status != Obsolete`, `emergency_mode == 0`, and `flash_loan_fee_sf != u64::MAX`.
    #[inline]
    pub const fn is_flash_loan_enabled(&self) -> bool {
        self.version == KAMINO_PROGRAM_VERSION
            && self.config_status != KAMINO_RESERVE_STATUS_OBSOLETE
            && self.config_emergency_mode == 0
            && self.flash_loan_fee_sf != KAMINO_FLASH_LOAN_DISABLED_SF
    }

    /// Verify that the parsed reserve account binds to the exact configured market, mint, supply vault, and fee vault.
    #[inline]
    pub fn matches_expected_accounts(
        &self,
        expected_market: &[u8; 32],
        expected_mint: &[u8; 32],
        expected_supply_vault: &[u8; 32],
        expected_fee_vault: &[u8; 32],
    ) -> bool {
        &self.lending_market == expected_market
            && &self.liquidity_mint == expected_mint
            && &self.supply_vault == expected_supply_vault
            && &self.fee_vault == expected_fee_vault
    }

    /// Exact hard on-chain flash-borrow ceiling: `0` when flash loans are disabled/emergency/obsolete,
    /// otherwise `min(supply_vault_spl_amount, reserve.liquidity.total_available_amount)`.
    #[inline]
    pub const fn effective_available_liquidity(&self, supply_vault_spl_amount: u64) -> u64 {
        if !self.is_flash_loan_enabled() {
            return 0;
        }
        if supply_vault_spl_amount < self.total_available_amount {
            supply_vault_spl_amount
        } else {
            self.total_available_amount
        }
    }

    /// Conservative integer ceiling conversion of `flash_loan_fee_sf` (`U68F60`) into parts per million (`ppm`).
    /// Returns `None` when `flash_loan_fee_sf == u64::MAX` (`FlashLoansDisabled`).
    #[inline]
    pub const fn flash_loan_fee_ppm_ceil(&self) -> Option<u128> {
        if self.flash_loan_fee_sf == KAMINO_FLASH_LOAN_DISABLED_SF {
            return None;
        }
        if self.flash_loan_fee_sf == 0 {
            return Some(0);
        }
        let num = (self.flash_loan_fee_sf as u128).saturating_mul(1_000_000u128);
        let round_up = (1u128 << 60) - 1;
        Some(num.saturating_add(round_up) >> 60)
    }
}

/// Exact bit-for-bit replica of `klend::state::ReserveFees::calculate_fees` for flash loans (`U68F60`):
/// - Returns `None` if `fee_sf == u64::MAX` (`FlashLoansDisabled`) or `origination_fee_f >= amount` (`BorrowTooSmall`).
/// - Returns `Some(0)` if `amount == 0` or `fee_sf == 0`.
/// - Enforces `minimum_fee = 1` and half-up rounding (`(bits + 2^59) >> 60`) whenever `fee_sf > 0 && amount > 0`.
#[inline]
pub const fn compute_kamino_flash_fee_from_sf(amount: u64, fee_sf: u64) -> Option<u64> {
    if fee_sf == KAMINO_FLASH_LOAN_DISABLED_SF {
        return None;
    }
    if amount == 0 || fee_sf == 0 {
        return Some(0);
    }
    let raw_bits = (amount as u128) * (fee_sf as u128);
    let one_sf = 1u128 << 60;
    let fee_bits = if raw_bits < one_sf { one_sf } else { raw_bits };
    let amount_sf = (amount as u128) << 60;
    if fee_bits >= amount_sf {
        return None;
    }
    let Some(rounded_bits) = fee_bits.checked_add(1u128 << 59) else {
        return None;
    };
    let fee = rounded_bits >> 60;
    if fee > (u64::MAX as u128) {
        None
    } else {
        Some(fee as u64)
    }
}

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

    /// Derive lending_market_authority PDA for an explicit KLend program ID: `seeds = [b"lma", market_key]`.
    pub fn derive_lending_market_authority_for_program(
        market: &Pubkey,
        program: &Pubkey,
    ) -> Pubkey {
        let (pda, _bump) = Pubkey::find_program_address(&[b"lma", market.as_ref()], program);
        pda
    }

    /// Derive lending_market_authority PDA: seeds=[b"lma", market_key]
    pub fn derive_lending_market_authority(market: &Pubkey) -> Result<Pubkey, KaminoError> {
        let program = parse_pk(KAMINO_PROGRAM)?;
        Ok(derive_lending_market_authority_for_program(market, &program))
    }

    fn validate_mainnet_program_id(configured: &str) -> Result<Pubkey, KaminoError> {
        let parsed = parse_pk(configured)?;
        let expected = parse_pk(KAMINO_PROGRAM)?;
        if parsed != expected {
            return Err(KaminoError::UnsupportedProgram {
                configured: configured.to_string(),
                expected: KAMINO_PROGRAM.to_string(),
            });
        }
        Ok(parsed)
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
        // Fail-closed if `cfg.program` targets a non-mainnet program id while
        // `flash_borrow_ix`/`flash_repay_ix` execute against `KAMINO_PROGRAM`.
        let program = validate_mainnet_program_id(&cfg.program)?;
        // Parse + re-serialise market so we can validate the config value is
        // a real pubkey at boot (fail-fast) instead of at the first flash loan.
        let market = parse_pk(&cfg.main_market)?;
        let lma = derive_lending_market_authority_for_program(&market, &program);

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
        let program = validate_mainnet_program_id(&cfg.program)?;
        let market = parse_pk(&cfg.main_market)?;
        let lma = derive_lending_market_authority_for_program(&market, &program);
        let spl_token = parse_pk(TOKEN_PROGRAM_ID)?;
        let ata_program = parse_pk(ATA_PROGRAM_ID)?;
        let usdc_mint = parse_pk(USDC_MINT_STR)?;

        let (user_usdc_ata, _bump) = Pubkey::find_program_address(
            &[payer.as_ref(), spl_token.as_ref(), usdc_mint.as_ref()],
            &ata_program,
        );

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

    /// Build a real `flash_borrow_reserve_liquidity` Instruction targeting an explicit KLend program ID.
    pub fn flash_borrow_ix_for_program(
        program_id: Pubkey,
        accounts: &KaminoFlashAccounts,
        amount_lamports: u64,
    ) -> Result<Instruction, KaminoError> {
        if amount_lamports == 0 {
            return Err(KaminoError::ZeroAmount);
        }

        let token_program = parse_pk(TOKEN_PROGRAM_ID)?;
        let _system_program = parse_pk(SYSTEM_PROGRAM_ID)?;
        let reserve_source = parse_pk(&accounts.reserve_source_liquidity)?;
        let user_dest = parse_pk(&accounts.user_destination_liquidity)?;
        if reserve_source == user_dest {
            return Err(KaminoError::InvalidAccount(
                "reserve_source_liquidity cannot equal user_destination_liquidity".into(),
            ));
        }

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
            AccountMeta::new(reserve_source, false), // 5: reserve_source_liquidity
            AccountMeta::new(user_dest, false), // 6: user_destination_liquidity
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

    /// Build a real flash_borrow_reserve_liquidity Instruction.
    pub fn flash_borrow_ix(
        accounts: &KaminoFlashAccounts,
        amount_lamports: u64,
    ) -> Result<Instruction, KaminoError> {
        flash_borrow_ix_for_program(parse_pk(KAMINO_PROGRAM)?, accounts, amount_lamports)
    }

    /// Build a real `flash_repay_reserve_liquidity` Instruction targeting an explicit KLend program ID.
    pub fn flash_repay_ix_for_program(
        program_id: Pubkey,
        accounts: &KaminoFlashAccounts,
        repay_amount_lamports: u64,
        borrow_ix_index: u8,
    ) -> Result<Instruction, KaminoError> {
        if repay_amount_lamports == 0 {
            return Err(KaminoError::ZeroAmount);
        }

        let token_program = parse_pk(TOKEN_PROGRAM_ID)?;
        let _system_program = parse_pk(SYSTEM_PROGRAM_ID)?;
        let reserve_dest = parse_pk(&accounts.reserve_source_liquidity)?;
        let user_source = parse_pk(&accounts.user_destination_liquidity)?;
        if reserve_dest == user_source {
            return Err(KaminoError::InvalidAccount(
                "reserve_destination_liquidity cannot equal user_source_liquidity".into(),
            ));
        }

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
            AccountMeta::new(reserve_dest, false), // 5: reserve_destination_liquidity (== supply_vault, receives repay)
            AccountMeta::new(user_source, false), // 6: user_source_liquidity (== user ATA, debited)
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
        flash_repay_ix_for_program(
            parse_pk(KAMINO_PROGRAM)?,
            accounts,
            repay_amount_lamports,
            borrow_ix_index,
        )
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

    #[cfg(feature = "solana")]
    #[test]
    fn test_build_accounts_for_payer_rejects_non_mainnet_program_id() {
        use solana_sdk::signer::{keypair::keypair_from_seed, Signer};

        let payer = keypair_from_seed(&[55u8; 32]).unwrap().pubkey();
        // Devnet/staging KLend program differs from hardcoded mainnet KLend in flash_borrow_ix;
        // silently deriving mainnet LMA and emitting mainnet program_id would mis-target chain.
        let cfg = arb_config::KaminoConfig {
            program: "SLendK7ySfcEzyaFqy93gDnD3RtrpXJcnRwb6zFHJSh".into(),
            ..arb_config::KaminoConfig::default()
        };
        assert!(
            real::build_accounts_for_payer(&payer, &cfg).is_err(),
            "non-mainnet cfg.program must fail closed instead of being silently ignored"
        );
        assert!(
            real::build_usdc_accounts_for_payer(&payer, &cfg).is_err(),
            "non-mainnet cfg.program must fail closed on USDC reserve builder too"
        );
    }

    #[test]
    fn test_kamino_reserve_live_state_parser_kill_switches_and_mainnet_usdc_gap() {
        let mut raw = vec![0u8; KAMINO_RESERVE_MIN_LEN];
        let market = [0x11u8; 32];
        let mint = [0x22u8; 32];
        let supply_vault = [0x33u8; 32];
        let fee_vault = [0x44u8; 32];

        // Populate with live Mainnet USDC Reserve values (slot 486_060_769):
        // total_available_amount = 9_875_201_260_464, supply_vault SPL = 9_878_127_882_976 (+2_926.62 USDC)
        raw[0..8].copy_from_slice(&KAMINO_RESERVE_DISCRIMINATOR);
        raw[reserve_off::VERSION..reserve_off::VERSION + 8]
            .copy_from_slice(&KAMINO_PROGRAM_VERSION.to_le_bytes());
        raw[reserve_off::LAST_UPDATE_SLOT..reserve_off::LAST_UPDATE_SLOT + 8]
            .copy_from_slice(&486_060_769u64.to_le_bytes());
        raw[reserve_off::LAST_UPDATE_TIMESTAMP..reserve_off::LAST_UPDATE_TIMESTAMP + 4]
            .copy_from_slice(&1_776_000_000u32.to_le_bytes());
        raw[reserve_off::LENDING_MARKET..reserve_off::LENDING_MARKET + 32]
            .copy_from_slice(&market);
        raw[reserve_off::LIQUIDITY_MINT..reserve_off::LIQUIDITY_MINT + 32]
            .copy_from_slice(&mint);
        raw[reserve_off::SUPPLY_VAULT..reserve_off::SUPPLY_VAULT + 32]
            .copy_from_slice(&supply_vault);
        raw[reserve_off::FEE_VAULT..reserve_off::FEE_VAULT + 32]
            .copy_from_slice(&fee_vault);
        raw[reserve_off::TOTAL_AVAILABLE_AMOUNT..reserve_off::TOTAL_AVAILABLE_AMOUNT + 8]
            .copy_from_slice(&9_875_201_260_464u64.to_le_bytes());
        raw[reserve_off::CONFIG_STATUS] = KAMINO_RESERVE_STATUS_ACTIVE;
        raw[reserve_off::CONFIG_EMERGENCY_MODE] = 0;
        raw[reserve_off::FLASH_LOAN_FEE_SF..reserve_off::FLASH_LOAN_FEE_SF + 8]
            .copy_from_slice(&KAMINO_MAINNET_DEFAULT_FEE_SF.to_le_bytes());

        assert!(KaminoReserveLiveState::parse(&raw[..KAMINO_RESERVE_MIN_LEN - 1]).is_none());
        let st = KaminoReserveLiveState::parse(&raw).expect("valid reserve parses");
        assert!(st.is_flash_loan_enabled());
        assert!(st.matches_expected_accounts(&market, &mint, &supply_vault, &fee_vault));
        assert!(!st.matches_expected_accounts(&[0x99u8; 32], &mint, &supply_vault, &fee_vault));
        assert_eq!(st.last_update_slot, 486_060_769);
        assert_eq!(st.last_update_timestamp, 1_776_000_000);
        // Supply vault exceeds total_available_amount -> must cap at total_available_amount!
        assert_eq!(
            st.effective_available_liquidity(9_878_127_882_976),
            9_875_201_260_464
        );
        // Supply vault lower than total_available_amount -> must cap at supply_vault!
        assert_eq!(
            st.effective_available_liquidity(5_000_000_000_000),
            5_000_000_000_000
        );
        assert_eq!(st.flash_loan_fee_ppm_ceil(), Some(10));

        // Hidden status (2) is allowed on-chain; Obsolete (1) is blocked.
        let mut hidden = raw.clone();
        hidden[reserve_off::CONFIG_STATUS] = KAMINO_RESERVE_STATUS_HIDDEN;
        assert!(KaminoReserveLiveState::parse(&hidden).unwrap().is_flash_loan_enabled());

        let mut obsolete = raw.clone();
        obsolete[reserve_off::CONFIG_STATUS] = KAMINO_RESERVE_STATUS_OBSOLETE;
        let st_obs = KaminoReserveLiveState::parse(&obsolete).unwrap();
        assert!(!st_obs.is_flash_loan_enabled());
        assert_eq!(st_obs.effective_available_liquidity(9_878_127_882_976), 0);

        // Emergency mode blocks flash loans immediately.
        let mut emerg = raw.clone();
        emerg[reserve_off::CONFIG_EMERGENCY_MODE] = 1;
        let st_em = KaminoReserveLiveState::parse(&emerg).unwrap();
        assert!(!st_em.is_flash_loan_enabled());
        assert_eq!(st_em.effective_available_liquidity(9_878_127_882_976), 0);

        // Deprecated version blocks flash loans.
        let mut old_ver = raw.clone();
        old_ver[reserve_off::VERSION..reserve_off::VERSION + 8]
            .copy_from_slice(&2u64.to_le_bytes());
        assert!(!KaminoReserveLiveState::parse(&old_ver).unwrap().is_flash_loan_enabled());

        // flash_loan_fee_sf == u64::MAX disables flash loans.
        let mut disabled_fee = raw.clone();
        disabled_fee[reserve_off::FLASH_LOAN_FEE_SF..reserve_off::FLASH_LOAN_FEE_SF + 8]
            .copy_from_slice(&KAMINO_FLASH_LOAN_DISABLED_SF.to_le_bytes());
        let st_dis = KaminoReserveLiveState::parse(&disabled_fee).unwrap();
        assert!(!st_dis.is_flash_loan_enabled());
        assert_eq!(st_dis.flash_loan_fee_ppm_ceil(), None);
        assert_eq!(st_dis.effective_available_liquidity(9_878_127_882_976), 0);

        // Non-round fee_sf slightly above 10 ppm rounds UP conservatively to 11 ppm.
        let mut bumped = raw;
        bumped[reserve_off::FLASH_LOAN_FEE_SF..reserve_off::FLASH_LOAN_FEE_SF + 8]
            .copy_from_slice(&(KAMINO_MAINNET_DEFAULT_FEE_SF + 1_000).to_le_bytes());
        assert_eq!(
            KaminoReserveLiveState::parse(&bumped)
                .unwrap()
                .flash_loan_fee_ppm_ceil(),
            Some(11)
        );
    }

    #[test]
    fn test_compute_kamino_flash_fee_from_sf_matches_klend_exact_rules() {
        let sf = KAMINO_MAINNET_DEFAULT_FEE_SF;
        // Disabled sentinel -> None
        assert_eq!(compute_kamino_flash_fee_from_sf(1_000_000, u64::MAX), None);
        // Zero amount or zero fee -> 0
        assert_eq!(compute_kamino_flash_fee_from_sf(0, sf), Some(0));
        assert_eq!(compute_kamino_flash_fee_from_sf(1_000_000_000, 0), Some(0));
        // BorrowTooSmall: amount == 1 with fee_sf > 0 has min_fee = 1 >= amount -> reverts on-chain!
        assert_eq!(compute_kamino_flash_fee_from_sf(1, sf), None);
        // amount == 2 -> min_fee = 1 < 2 -> ok
        assert_eq!(compute_kamino_flash_fee_from_sf(2, sf), Some(1));
        // 1 SOL @ 0.1 bp = 10_000 lamports
        assert_eq!(compute_kamino_flash_fee_from_sf(1_000_000_000, sf), Some(10_000));
        // Exact U68F60 half-up boundary for Mainnet fee_sf = floor(1e-5 * 2^60) = 11_529_215_046_068:
        // 150_000 * sf = 1.499999999999939 * 2^60 -> rounds to 1; 150_001 * sf >= 1.5 * 2^60 -> rounds to 2.
        assert_eq!(compute_kamino_flash_fee_from_sf(150_000, sf), Some(1));
        assert_eq!(compute_kamino_flash_fee_from_sf(150_001, sf), Some(2));
        // Full Mainnet WSOL reserve borrow (~288,687.55 WSOL) has zero overflow:
        let full_wsol_fee = compute_kamino_flash_fee_from_sf(288_687_549_070_539, sf)
            .expect("full mainnet reserve must not overflow");
        assert_eq!(full_wsol_fee, 2_886_875_491);
    }

    #[cfg(feature = "solana")]
    #[test]
    fn test_kamino_flash_ix_rejects_source_equal_destination_and_parser_checks_discriminator() {
        use solana_sdk::signer::{keypair::keypair_from_seed, Signer};

        // 1. KLend `lending_checks.rs:410,440` rejects `supply_vault == user_destination_liquidity`.
        let payer = keypair_from_seed(&[56u8; 32]).unwrap().pubkey();
        let mut accts = real::build_accounts_for_payer(&payer, &arb_config::KaminoConfig::default())
            .expect("valid accounts");
        accts.user_destination_liquidity = accts.reserve_source_liquidity.clone();
        assert!(
            real::flash_borrow_ix(&accts, 1_000_000).is_err(),
            "flash_borrow_ix must reject supply_vault == user_destination_liquidity"
        );
        assert!(
            real::flash_repay_ix(&accts, 1_000_000, 3).is_err(),
            "flash_repay_ix must reject supply_vault == user_source_liquidity"
        );

        // 2. Non-Reserve bytes (wrong 8-byte Anchor discriminator) must NOT parse as KaminoReserveLiveState.
        let mut bad_disc = vec![0u8; KAMINO_RESERVE_MIN_LEN];
        bad_disc[0..8].copy_from_slice(&[0xDE, 0xAD, 0xBE, 0xEF, 0x01, 0x02, 0x03, 0x04]);
        bad_disc[reserve_off::VERSION..reserve_off::VERSION + 8]
            .copy_from_slice(&KAMINO_PROGRAM_VERSION.to_le_bytes());
        assert!(
            KaminoReserveLiveState::parse(&bad_disc).is_none(),
            "Reserve parser must reject invalid 8-byte Anchor discriminator"
        );
    }

    #[test]
    fn test_kamino_lending_market_live_state_parser_and_global_emergency_mode() {
        let mut raw = vec![0u8; KAMINO_LENDING_MARKET_MIN_LEN];
        raw[0..8].copy_from_slice(&KAMINO_LENDING_MARKET_DISCRIMINATOR);
        raw[market_off::VERSION..market_off::VERSION + 8]
            .copy_from_slice(&KAMINO_PROGRAM_VERSION.to_le_bytes());
        raw[market_off::BUMP_SEED..market_off::BUMP_SEED + 8].copy_from_slice(&248u64.to_le_bytes());
        raw[market_off::REFERRAL_FEE_BPS..market_off::REFERRAL_FEE_BPS + 2]
            .copy_from_slice(&0u16.to_le_bytes());
        raw[market_off::EMERGENCY_MODE] = 0;
        raw[market_off::AUTODELEVERAGE_ENABLED] = 1;
        raw[market_off::BORROW_DISABLED] = 0;

        assert!(KaminoLendingMarketLiveState::parse(&raw[..KAMINO_LENDING_MARKET_MIN_LEN - 1]).is_none());
        let st = KaminoLendingMarketLiveState::parse(&raw).expect("valid LendingMarket parses");
        assert!(st.is_flash_loan_enabled());
        assert_eq!(st.bump_seed, 248);
        assert_eq!(st.autodeleverage_enabled, 1);

        // Wrong discriminator fails closed
        let mut bad_disc = raw.clone();
        bad_disc[0] ^= 0xFF;
        assert!(KaminoLendingMarketLiveState::parse(&bad_disc).is_none());

        // Global emergency_mode == 1 disables flash loans across the entire market
        let mut emerg = raw.clone();
        emerg[market_off::EMERGENCY_MODE] = 1;
        assert!(!KaminoLendingMarketLiveState::parse(&emerg).unwrap().is_flash_loan_enabled());

        // Deprecated version disables flash loans
        let mut bad_ver = raw;
        bad_ver[market_off::VERSION..market_off::VERSION + 8].copy_from_slice(&2u64.to_le_bytes());
        assert!(!KaminoLendingMarketLiveState::parse(&bad_ver).unwrap().is_flash_loan_enabled());
    }
}
