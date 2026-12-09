//! I2: DEX Router CPI — **LEGACY, DEAD PATH.** The OKX router program
//! `6m2CDdhRgxpH4WjvdzxAYbGxwdGUz5MziiL5jek2kBma` is dead on mainnet:
//! programdata closed, zero activity for ~4 months (verified 2026-11-06,
//! see STATUS.md). `real::swap_ix` must not be called — live execution
//! dispatches through `dex_cpi::real::swap_ix` (direct per-venue CPI).
//! Kept only for the shared types `DexRouterSwapAccounts`, `SwapLeg`,
//! `DexType` used as carriers across resolver → compiler.
//!
//! The DEX Router was an Anchor program aggregating 30+ DEXes.
//! We invoked it via CPI (Cross-Program Invocation) with SwapArgs serialized in Borsh.
//!
//! Key info from docs/archive/2026-04-20/STRATEGIC_INTEL.md:
//!   - Program ID: 6m2CDdhRgxpH4WjvdzxAYbGxwdGUz5MziiL5jek2kBma
//!   - Instruction: `swap` with SwapArgs { amount_in, min_return, routes }
//!   - Dex enum: SplTokenSwap, StableSwap, Whirlpool, MeteoraDynamicpool, RaydiumSwap, RaydiumClmmSwap
//!   - CPI = 0ms routing latency (on-chain, no HTTP)

#[cfg(feature = "solana")]
use crate::tx_builder::DEX_ROUTER_PROGRAM;
use thiserror::Error;

#[derive(Error, Debug)]
pub enum DexRouterError {
    #[error("Invalid pubkey: {0}")]
    InvalidPubkey(String),
    #[error("Amount must be > 0")]
    ZeroAmount,
    #[error("Empty route")]
    EmptyRoute,
    #[error("Unsupported DEX: {0}")]
    UnsupportedDex(String),
}

// ── DEX Router Anchor discriminator: sha256("global:swap")[0..8] ──
pub const SWAP_DISCRIMINATOR: [u8; 8] = [0xf8, 0xc6, 0x9e, 0x91, 0xe1, 0x75, 0x87, 0xc8];

/// Supported DEX types for the router (Borsh-encoded enum variant index).
#[derive(Debug, Clone, Copy, PartialEq)]
#[repr(u8)]
pub enum DexType {
    SplTokenSwap = 0,
    StableSwap = 1,
    RaydiumSwap = 2,
    RaydiumClmmSwap = 3,
    Whirlpool = 4,
    MeteoraDynamicpool = 5,
    MeteoraDlmm = 6,
}

impl DexType {
    pub fn from_str_name(name: &str) -> Result<Self, DexRouterError> {
        match name {
            "SplTokenSwap" => Ok(Self::SplTokenSwap),
            "StableSwap" => Ok(Self::StableSwap),
            "RaydiumSwap" | "RaydiumV4" => Ok(Self::RaydiumSwap),
            "RaydiumClmmSwap" | "RaydiumCLMM" | "RaydiumCPMM" => Ok(Self::RaydiumClmmSwap),
            "Whirlpool" | "Orca" => Ok(Self::Whirlpool),
            "MeteoraDynamicpool" | "MeteoraPools" => Ok(Self::MeteoraDynamicpool),
            "MeteoraDlmm" | "MeteoraDLMM" => Ok(Self::MeteoraDlmm),
            other => Err(DexRouterError::UnsupportedDex(other.into())),
        }
    }

    /// Canonical router name for this variant — what `TxInstruction::
    /// DexRouterSwap::dex_type` should carry so `parse_dex_type` round-trips.
    pub fn router_name(self) -> &'static str {
        match self {
            Self::SplTokenSwap => "SplTokenSwap",
            Self::StableSwap => "StableSwap",
            Self::RaydiumSwap => "RaydiumSwap",
            Self::RaydiumClmmSwap => "RaydiumClmmSwap",
            Self::Whirlpool => "Whirlpool",
            Self::MeteoraDynamicpool => "MeteoraDynamicpool",
            Self::MeteoraDlmm => "MeteoraDlmm",
        }
    }
}

/// [AUDIT-FIX C] Map a **parser-level** dex name (snake_case, what
/// `PoolReserves::dex` / `EdgeInfo::dex` carry: "raydium_v4",
/// "orca_whirlpool", …) to the router `DexType`.
///
/// Returns `None` for DEXes the OKX router cannot execute (e.g. PumpSwap —
/// no DexType variant exists) so the caller can drop the leg
/// fail-closed instead of mis-encoding it as a Raydium swap.
pub fn dex_name_to_router_type(dex_name: &str) -> Option<DexType> {
    match dex_name {
        "raydium_v4" | "raydium_cpmm" => Some(DexType::RaydiumSwap),
        "raydium_clmm" => Some(DexType::RaydiumClmmSwap),
        "orca_whirlpool" => Some(DexType::Whirlpool),
        "meteora_pools" => Some(DexType::MeteoraDynamicpool),
        "meteora_dlmm" => Some(DexType::MeteoraDlmm),
        "spl_token_swap" => Some(DexType::SplTokenSwap),
        "stable_swap" => Some(DexType::StableSwap),
        _ => None, // "pumpswap" & unknowns — no router support
    }
}

/// Canonical `TxInstruction::DexRouterSwap::dex_type` label preserving distinct
/// Direct-CPI venue sizing/account counts (`"RaydiumCPMM"` = 10 accts / 24 B vs
/// `"RaydiumSwap"` = 7 accts / 17 B) while remaining round-trippable through
/// `DexType::from_str_name`.
pub fn canonical_plan_dex_name(dex_name: &str) -> Option<&'static str> {
    if dex_name == "raydium_cpmm" {
        return Some("RaydiumCPMM");
    }
    dex_name_to_router_type(dex_name).map(|dt| dt.router_name())
}

/// A single swap leg within a route.
#[derive(Debug, Clone)]
pub struct SwapLeg {
    pub dex: DexType,
    pub pool_address: String,
    pub input_mint: String,
    pub output_mint: String,
    pub amount_in: u64,
    pub min_return: u64,
}

/// Accounts needed for a DEX Router swap instruction.
#[derive(Debug, Clone, Default)]
pub struct DexRouterSwapAccounts {
    pub user_authority: String,          // signer
    pub user_source_token_account: String,  // user ATA for input mint
    pub user_destination_token_account: String, // user ATA for output mint
    pub pool_program: String,            // underlying DEX program
    pub pool_account: String,            // AMM pool account
    pub pool_source_vault: String,       // pool vault for input token
    pub pool_destination_vault: String,  // pool vault for output token
    pub pool_authority: String,          // pool PDA authority
    pub pool_fee_account: Option<String>, // some DEXes have explicit fee accounts
    /// Raw pool account bytes at resolve time — required by the
    /// `dex_cpi` direct-swap builders (tick/bin arrays, vaults, mints
    /// are derived from these bytes). Empty = fail-closed at compile.
    pub pool_data: Vec<u8>,
    /// DLMM `bin_array_bitmap_extension` PDA when the account exists
    /// on-chain (None → DLMM program id placeholder, per IDL convention).
    pub dlmm_bitmap_ext: Option<String>,
    /// CLMM `pool_tick_array_bitmap_extension` PDA when the account exists
    /// on-chain (`None` → omitted in `swap_ix_bounded` so Anchor never fails
    /// `AccountNotInitialized` `0xbc4`).
    pub clmm_bitmap_ext: Option<String>,
    /// When `true` (live `AccountStore` resolution), CLMM/DLMM Direct-CPI
    /// builders pass strictly the initialized `TickArray`/`BinArray` PDAs
    /// without padding uninitialized neighbours.
    pub strict_initialized_arrays: bool,
    /// Explicit ordered `BinArray` indices for Meteora DLMM `swap2`
    /// (`traversed + 1..=2 margin` in swap direction, verified initialized in `AccountStore`).
    pub dlmm_bin_arrays: Vec<i32>,
    /// Optional SPL / Token-2022 program ID for `input_mint` (enables `swap_v2` & PumpSwap Token-2022).
    pub input_token_program: Option<String>,
    /// Optional SPL / Token-2022 program ID for `output_mint` (enables `swap_v2` & PumpSwap Token-2022).
    pub output_token_program: Option<String>,
}

// ════════════════════════════════════════════════════════════
// Borsh serialization of SwapArgs (platform-independent)
// ════════════════════════════════════════════════════════════

/// B3: Serialize SwapArgs into Borsh-compatible bytes matching the REAL OKX DEX Router IDL.
///
/// Layout (Borsh):
///   discriminator(8) + amountIn(u64) + expectAmountOut(u64) + minReturn(u64)
///   + amounts(Vec<u64>) + routes(Vec<Vec<Route>>) + order_id(u64)
///
/// Route = { dexes: Vec<Dex(u8)>, weights: Vec<u8> }
///
/// Source: github.com/okxlabs/DEX-Router-Solana-V1/programs/dex-solana/src/lib.rs
pub fn encode_swap_data(
    amount_in: u64,
    expect_amount_out: u64,
    min_return: u64,
    dex: DexType,
    order_id: u64,
) -> Result<Vec<u8>, DexRouterError> {
    // [JX/M5 PROD 2026-04-27 PHASE H — H-4 fix] `amount_in == 0` is a
    // valid M10 signal meaning "use full ATA balance from previous swap"
    // — see `tx_builder.rs::build_tx_plan_for_provider` where every leg
    // after the first is intentionally emitted with `amount_in: 0`. The
    // OKX DEX Router accepts that on-chain. Rejecting it here was the
    // root cause of the `Amount must be > 0` flood observed live on
    // 2026-04-27 14:01 (post-G1-expansion), where 31 of 32 cycles failed
    // compile because every cycle longer than 1 swap carried at least
    // one cascade leg. We keep the empty-route guard below so genuinely
    // empty plans are still rejected.
    let mut data = Vec::with_capacity(128);
    // 1. Anchor discriminator
    data.extend_from_slice(&SWAP_DISCRIMINATOR);
    // 2. SwapArgs fields (Borsh LE)
    data.extend_from_slice(&amount_in.to_le_bytes());
    data.extend_from_slice(&expect_amount_out.to_le_bytes());
    data.extend_from_slice(&min_return.to_le_bytes());
    // 3. amounts: Vec<u64> — single split (full amount)
    data.extend_from_slice(&1u32.to_le_bytes()); // vec length = 1
    data.extend_from_slice(&amount_in.to_le_bytes());
    // 4. routes: Vec<Vec<Route>> — single route, single dex
    data.extend_from_slice(&1u32.to_le_bytes()); // outer vec length = 1
    data.extend_from_slice(&1u32.to_le_bytes()); // inner vec length = 1
    // Route { dexes: Vec<Dex>, weights: Vec<u8> }
    data.extend_from_slice(&1u32.to_le_bytes()); // dexes vec length = 1
    data.push(dex as u8);                        // single dex
    data.extend_from_slice(&1u32.to_le_bytes()); // weights vec length = 1
    data.push(100);                              // weight = 100%
    // 5. order_id
    data.extend_from_slice(&order_id.to_le_bytes());
    Ok(data)
}

// ════════════════════════════════════════════════════════════
// Stub mode (Windows)
// ════════════════════════════════════════════════════════════

#[cfg(not(feature = "solana"))]
pub mod stub {
    use super::*;

    /// Stub: Build swap instruction data bytes (without real Instruction type).
    pub fn swap_ix_data(leg: &SwapLeg, order_id: u64) -> Result<Vec<u8>, DexRouterError> {
        encode_swap_data(leg.amount_in, leg.amount_in, leg.min_return, leg.dex, order_id)
    }

    /// Stub: validate swap accounts without Pubkey parsing.
    pub fn validate_swap_accounts(accts: &DexRouterSwapAccounts) -> Result<(), DexRouterError> {
        if accts.user_authority.is_empty() {
            return Err(DexRouterError::InvalidPubkey("user_authority empty".into()));
        }
        if accts.pool_account.is_empty() {
            return Err(DexRouterError::InvalidPubkey("pool_account empty".into()));
        }
        Ok(())
    }
}

// ════════════════════════════════════════════════════════════
// Real mode (Linux/RHEL)
// ════════════════════════════════════════════════════════════

#[cfg(feature = "solana")]
pub mod real {
    use super::*;
    use solana_sdk::{
        instruction::{AccountMeta, Instruction},
        pubkey::Pubkey,
    };
    use std::str::FromStr;

    const TOKEN_PROGRAM_ID: &str = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA";

    fn parse_pk(s: &str) -> Result<Pubkey, DexRouterError> {
        Pubkey::from_str(s).map_err(|_| DexRouterError::InvalidPubkey(s.to_string()))
    }

    /// Build a real DEX Router swap Instruction for a single leg.
    pub fn swap_ix(
        leg: &SwapLeg,
        accts: &DexRouterSwapAccounts,
    ) -> Result<Instruction, DexRouterError> {
        // [JX/M5 PROD 2026-04-27 PHASE H — H-4 fix] `leg.amount_in == 0`
        // is a valid M10 signal ("use full ATA balance"). Do not reject;
        // see the matching comment in `encode_swap_data` above.
        let program_id = parse_pk(DEX_ROUTER_PROGRAM)?;
        let token_program = parse_pk(TOKEN_PROGRAM_ID)?;

        // Conservative: expect_amount_out = min_return (worst-case expectation),
        // order_id = 0 (no user-specific ordering here; caller may override via wrapper).
        let data = encode_swap_data(leg.amount_in, leg.min_return, leg.min_return, leg.dex, 0)?;

        let mut accounts_meta = vec![
            AccountMeta::new_readonly(parse_pk(&accts.user_authority)?, true),  // signer
            AccountMeta::new(parse_pk(&accts.user_source_token_account)?, false), // writable
            AccountMeta::new(parse_pk(&accts.user_destination_token_account)?, false), // writable
            AccountMeta::new_readonly(parse_pk(&accts.pool_program)?, false), // underlying DEX program
            AccountMeta::new(parse_pk(&accts.pool_account)?, false), // writable (AMM state)
            AccountMeta::new(parse_pk(&accts.pool_source_vault)?, false), // writable
            AccountMeta::new(parse_pk(&accts.pool_destination_vault)?, false), // writable
            AccountMeta::new_readonly(parse_pk(&accts.pool_authority)?, false), // PDA
            AccountMeta::new_readonly(token_program, false),
        ];

        // Optional fee account (Raydium V4 has one, Orca doesn't)
        if let Some(ref fee_acct) = accts.pool_fee_account {
            accounts_meta.push(AccountMeta::new(parse_pk(fee_acct)?, false));
        }

        Ok(Instruction {
            program_id,
            accounts: accounts_meta,
            data,
        })
    }

    /// Build swap instructions for an entire route (multiple legs).
    pub fn route_swap_ixs(
        legs: &[SwapLeg],
        accts_per_leg: &[DexRouterSwapAccounts],
    ) -> Result<Vec<Instruction>, DexRouterError> {
        if legs.is_empty() {
            return Err(DexRouterError::EmptyRoute);
        }
        if legs.len() != accts_per_leg.len() {
            return Err(DexRouterError::EmptyRoute);
        }
        legs.iter()
            .zip(accts_per_leg.iter())
            .map(|(leg, accts)| swap_ix(leg, accts))
            .collect()
    }
}

// ════════════════════════════════════════════════════════════
// Tests
// ════════════════════════════════════════════════════════════

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_swap_discriminator_length() {
        assert_eq!(SWAP_DISCRIMINATOR.len(), 8);
    }

    #[test]
    fn test_dex_type_from_str() {
        assert_eq!(DexType::from_str_name("RaydiumSwap").unwrap(), DexType::RaydiumSwap);
        assert_eq!(DexType::from_str_name("Whirlpool").unwrap(), DexType::Whirlpool);
        assert_eq!(DexType::from_str_name("Orca").unwrap(), DexType::Whirlpool);
        assert_eq!(DexType::from_str_name("MeteoraDLMM").unwrap(), DexType::MeteoraDlmm);
        assert!(DexType::from_str_name("UnknownDex").is_err());
    }

    /// [AUDIT-FIX C] Parser snake_case names must map to the right router
    /// type, and the resulting `router_name()` must round-trip through
    /// `from_str_name` — otherwise `parse_dex_type` downstream rejects
    /// what we just produced.
    #[test]
    fn test_dex_name_to_router_type_mapping_and_roundtrip() {
        let cases = [
            ("raydium_v4", DexType::RaydiumSwap),
            ("raydium_cpmm", DexType::RaydiumSwap),
            ("raydium_clmm", DexType::RaydiumClmmSwap),
            ("orca_whirlpool", DexType::Whirlpool),
            ("meteora_pools", DexType::MeteoraDynamicpool),
            ("meteora_dlmm", DexType::MeteoraDlmm),
        ];
        for (name, expected) in cases {
            let dt = dex_name_to_router_type(name)
                .unwrap_or_else(|| panic!("{name} should map"));
            assert_eq!(dt, expected, "{name}");
            // Round-trip: router_name → from_str_name must succeed.
            assert_eq!(
                DexType::from_str_name(dt.router_name()).unwrap(),
                expected
            );
        }
        // Unsupported DEXes fail closed.
        assert!(dex_name_to_router_type("pumpswap").is_none());
        assert!(dex_name_to_router_type("unknown_dex").is_none());
    }

    #[test]
    fn test_encode_swap_data_layout() {
        let data = encode_swap_data(1_000_000, 950_000, 900_000, DexType::RaydiumSwap, 42).unwrap();
        // Verify discriminator
        assert_eq!(&data[0..8], &SWAP_DISCRIMINATOR);
        // Verify amountIn
        let amount_in = u64::from_le_bytes(data[8..16].try_into().unwrap());
        assert_eq!(amount_in, 1_000_000);
        // Verify expectAmountOut
        let expect = u64::from_le_bytes(data[16..24].try_into().unwrap());
        assert_eq!(expect, 950_000);
        // Verify minReturn
        let min_ret = u64::from_le_bytes(data[24..32].try_into().unwrap());
        assert_eq!(min_ret, 900_000);
        // Verify data is non-trivial (includes amounts, routes, order_id)
        assert!(data.len() > 50, "Full SwapArgs should be >50 bytes, got {}", data.len());
    }

    #[test]
    fn test_encode_swap_data_accepts_zero_amount_m10_signal() {
        // [JX/M5 PROD 2026-04-27 PHASE H — H-4] After the H-4 fix,
        // `amount_in == 0` is the valid M10 signal "use full ATA
        // balance from previous swap" used by every cascade leg
        // emitted by `tx_builder::build_tx_plan_for_provider`. The
        // encoder must produce a well-formed Borsh blob for this
        // case so the downstream OKX DEX Router can act on the
        // signal at runtime.
        let data = encode_swap_data(0, 0, 0, DexType::Whirlpool, 0)
            .expect("zero amount must be a valid M10 cascade signal");
        // Discriminator + 3 × u64 (amountIn / expectAmountOut /
        // minReturn) + at least the amounts/routes/order_id tail
        // → comfortably > 50 B.
        assert!(data.len() > 50, "Full SwapArgs Borsh, got {}", data.len());
    }

    #[cfg(not(feature = "solana"))]
    #[test]
    fn test_stub_swap_ix_data() {
        let leg = SwapLeg {
            dex: DexType::Whirlpool,
            pool_address: "pool1".into(),
            input_mint: "SOL".into(),
            output_mint: "WIF".into(),
            amount_in: 500_000,
            min_return: 450_000,
        };
        let data = stub::swap_ix_data(&leg, 1).unwrap();
        assert!(data.len() > 50, "Full SwapArgs Borsh, got {}", data.len());
    }

    #[cfg(not(feature = "solana"))]
    #[test]
    fn test_stub_validate_swap_accounts() {
        let accts = DexRouterSwapAccounts {
            user_authority: "wallet".into(),
            user_source_token_account: "src_ata".into(),
            user_destination_token_account: "dst_ata".into(),
            pool_program: "raydium".into(),
            pool_account: "pool1".into(),
            pool_source_vault: "vault_a".into(),
            pool_destination_vault: "vault_b".into(),
            pool_authority: "pool_pda".into(),
            pool_fee_account: None,
            ..Default::default()
        };
        assert!(stub::validate_swap_accounts(&accts).is_ok());
    }

    #[test]
    fn test_dex_router_program_id() {
        assert_eq!(crate::tx_builder::DEX_ROUTER_PROGRAM, "6m2CDdhRgxpH4WjvdzxAYbGxwdGUz5MziiL5jek2kBma");
    }

    #[test]
    fn test_all_dex_types_have_distinct_values() {
        let values = vec![
            DexType::SplTokenSwap as u8,
            DexType::StableSwap as u8,
            DexType::RaydiumSwap as u8,
            DexType::RaydiumClmmSwap as u8,
            DexType::Whirlpool as u8,
            DexType::MeteoraDynamicpool as u8,
            DexType::MeteoraDlmm as u8,
        ];
        let unique: std::collections::HashSet<u8> = values.iter().copied().collect();
        assert_eq!(unique.len(), 7, "All DEX types must have unique discriminant values");
    }
}
