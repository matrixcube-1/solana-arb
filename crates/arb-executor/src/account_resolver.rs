//! B2: AccountResolver — Resolve all on-chain accounts needed for TX construction.
//!
//! For a flash loan arbitrage TX, we need:
//!   - Kamino: lending_market_authority PDA, reserve, supply_vault, fee_vault, user ATA
//!   - DEX Router: per-leg pool account, vaults, authority, user source/dest ATAs
//!   - Jito: tip account (from rotation)
//!
//! On Windows (stub): returns deterministic placeholder addresses for testing.
//! On RHEL (feature="solana"): derives real PDAs and fetches accounts via RPC.

use crate::kamino_flash::KaminoFlashAccounts;
use crate::dex_router_cpi::{DexRouterSwapAccounts, DexType, SwapLeg};
use crate::tx_builder::{KAMINO_PROGRAM, KAMINO_MARKET, TxInstruction, TxPlan};
use thiserror::Error;

#[cfg(test)]
use crate::solana_tx::WSOL_MINT;

#[derive(Error, Debug)]
pub enum ResolveError {
    #[error("PDA derivation failed: {0}")]
    PdaFailed(String),
    #[error("RPC fetch failed: {0}")]
    RpcFailed(String),
    #[error("Reserve not found for mint: {0}")]
    ReserveNotFound(String),
    #[error("Vault not found for pool: {0}")]
    VaultNotFound(String),
}

/// Resolved accounts for a complete arbitrage TX.
#[derive(Debug, Clone)]
pub struct ResolvedAccounts {
    pub kamino: KaminoFlashAccounts,
    pub swap_legs: Vec<DexRouterSwapAccounts>,
    pub jito_tip_account: String,
}

/// Derive the Kamino lending_market_authority PDA.
/// Seeds: [b"lma", market_pubkey_bytes]
/// Program: KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD
///
/// [JX/M5 PROD 2026-04-27] AR3 fix: the stub version is now gated to
/// non-solana builds (Windows / CI). Under feature="solana" the function
/// delegates to `real::derive_lma_real` so callers can never accidentally
/// pass the stub string `PDA_LMA(...)` into a SignContext.
#[cfg(not(feature = "solana"))]
pub fn derive_lending_market_authority(market: &str, program: &str) -> String {
    format!("PDA_LMA({},{})", &market[..market.len().min(8)], &program[..program.len().min(8)])
}

#[cfg(feature = "solana")]
pub fn derive_lending_market_authority(market: &str, program: &str) -> String {
    // Real derivation with proper PDA. On parse error, falls back to a
    // diagnostic stub so the call site can still log the failure and
    // bail. Never returns a base58-shaped fake PDA.
    real::derive_lma_real(market, program)
        .unwrap_or_else(|e| format!("INVALID_PDA_LMA({}:{})", &market[..market.len().min(8)], e))
}

/// Derive a user's Associated Token Account address.
/// ATA = PDA([wallet, TOKEN_PROGRAM, mint], ASSOCIATED_TOKEN_PROGRAM)
///
/// [JX/M5 PROD 2026-04-27] AR3 fix: same gating as
/// `derive_lending_market_authority` above. Under feature="solana" the
/// real ATA derivation is used; the legacy `ATA(W,M)` stub stays for
/// non-solana builds (test fixtures only).
#[cfg(not(feature = "solana"))]
pub fn derive_ata(wallet: &str, mint: &str) -> String {
    format!("ATA({},{})", &wallet[..wallet.len().min(8)], &mint[..mint.len().min(8)])
}

#[cfg(feature = "solana")]
pub fn derive_ata(wallet: &str, mint: &str) -> String {
    real::derive_ata_real(wallet, mint)
        .unwrap_or_else(|e| format!("INVALID_ATA({}:{})", &wallet[..wallet.len().min(8)], e))
}

/// Resolve all Kamino flash loan accounts for a given wallet and mint.
///
/// Requires: wallet pubkey, reserve address, supply_vault, fee_vault.
/// On Windows: uses placeholder addresses.
/// On RHEL: fetches from RPC and caches.
pub fn resolve_kamino_accounts(
    wallet: &str,
    reserve_address: &str,
    supply_vault: &str,
    fee_vault: &str,
    mint: &str,
) -> Result<KaminoFlashAccounts, ResolveError> {
    let lma = derive_lending_market_authority(KAMINO_MARKET, KAMINO_PROGRAM);
    let user_ata = derive_ata(wallet, mint);

    Ok(KaminoFlashAccounts {
        user_authority: wallet.to_string(),
        lending_market_authority: lma,
        lending_market: KAMINO_MARKET.to_string(),
        reserve: reserve_address.to_string(),
        reserve_liquidity_mint: mint.to_string(),
        reserve_source_liquidity: supply_vault.to_string(),
        user_destination_liquidity: user_ata,
        reserve_liquidity_fee_receiver: fee_vault.to_string(),
    })
}

/// Resolve DEX Router swap accounts for a single leg.
///
/// `source_vault` / `destination_vault` must ALREADY be oriented by swap
/// direction (callers pick `vault_a`/`vault_b` according to whether the
/// leg is A→B or B→A — see `resolve_cycle_accounts`).
pub fn resolve_swap_accounts(
    wallet: &str,
    input_mint: &str,
    output_mint: &str,
    pool_address: &str,
    pool_program: &str,
    source_vault: &str,
    destination_vault: &str,
    pool_authority: &str,
    fee_account: Option<&str>,
) -> Result<DexRouterSwapAccounts, ResolveError> {
    let user_src = derive_ata(wallet, input_mint);
    let user_dst = derive_ata(wallet, output_mint);

    Ok(DexRouterSwapAccounts {
        user_authority: wallet.to_string(),
        user_source_token_account: user_src,
        user_destination_token_account: user_dst,
        pool_program: pool_program.to_string(),
        pool_account: pool_address.to_string(),
        pool_source_vault: source_vault.to_string(),
        pool_destination_vault: destination_vault.to_string(),
        pool_authority: pool_authority.to_string(),
        pool_fee_account: fee_account.map(|s| s.to_string()),
        ..Default::default()
    })
}

/// Resolve all accounts for a complete arbitrage cycle.
///
/// `pool_infos`: Vec of (pool_address, pool_program, vault_a, vault_b, pool_authority, fee_account)
/// from the ParsedPool data cached by the snapshot service.
pub fn resolve_cycle_accounts(
    wallet: &str,
    borrow_mint: &str,
    kamino_reserve: &str,
    kamino_supply_vault: &str,
    kamino_fee_vault: &str,
    swap_mints: &[(String, String)],  // (input_mint, output_mint) per leg
    pool_infos: &[PoolInfo],
    jito_tip_account: &str,
) -> Result<ResolvedAccounts, ResolveError> {
    let kamino = resolve_kamino_accounts(
        wallet, kamino_reserve, kamino_supply_vault, kamino_fee_vault, borrow_mint,
    )?;

    let mut swap_legs = Vec::with_capacity(swap_mints.len());
    for (i, (input_mint, output_mint)) in swap_mints.iter().enumerate() {
        if i >= pool_infos.len() {
            return Err(ResolveError::VaultNotFound(format!("leg {} missing pool info", i)));
        }
        let pi = &pool_infos[i];
        if input_mint == output_mint {
            return Err(ResolveError::VaultNotFound(format!(
                "leg {} degenerate swap: input_mint '{}' == output_mint on pool {}",
                i, input_mint, pi.pool_address,
            )));
        }
        // [SYN-F01] Orient vaults by swap direction AND verify BOTH input_mint
        // and output_mint match the pool's two mints fail-closed.
        let (src_vault, dst_vault) =
            if input_mint == &pi.token_a_mint && output_mint == &pi.token_b_mint {
                (&pi.vault_a, &pi.vault_b)
            } else if input_mint == &pi.token_b_mint && output_mint == &pi.token_a_mint {
                (&pi.vault_b, &pi.vault_a)
            } else {
                return Err(ResolveError::VaultNotFound(format!(
                    "leg {} mint pair ('{}' -> '{}') does not match pool {} mints ('{}', '{}')",
                    i, input_mint, output_mint, pi.pool_address, pi.token_a_mint, pi.token_b_mint,
                )));
            };
        let mut accts = resolve_swap_accounts(
            wallet, input_mint, output_mint,
            &pi.pool_address, &pi.pool_program,
            src_vault, dst_vault, &pi.pool_authority,
            pi.fee_account.as_deref(),
        )?;
        // [DEX-CPI] Raw pool bytes + CLMM/DLMM bitmap-ext PDAs propagated to the
        // direct-swap builders. Empty pool_data fails closed at compile.
        accts.pool_data = pi.pool_data.clone();
        accts.dlmm_bitmap_ext = pi.dlmm_bitmap_ext.clone();
        accts.clmm_bitmap_ext = pi.clmm_bitmap_ext.clone();
        accts.strict_initialized_arrays = pi.strict_initialized_arrays;
        accts.dlmm_bin_arrays = pi.dlmm_bin_arrays.clone();
        swap_legs.push(accts);
    }

    Ok(ResolvedAccounts {
        kamino,
        swap_legs,
        jito_tip_account: jito_tip_account.to_string(),
    })
}

/// Pool info extracted from ParsedPool + cached data.
#[derive(Debug, Clone, Default)]
pub struct PoolInfo {
    pub pool_address: String,
    pub pool_program: String,
    /// Vault holding `token_a` (parser convention: `vault_a` ↔
    /// `token_a_mint`, `vault_b` ↔ `token_b_mint` for every supported
    /// parser — raydium_v4/clmm, whirlpool, dlmm, pumpswap).
    pub vault_a: String,
    pub vault_b: String,
    pub pool_authority: String,
    /// [AUDIT-FIX D] Mint addresses so `resolve_cycle_accounts` can pick
    /// the source/destination vault matching each leg's direction —
    /// a B→A swap must present `vault_b` as source, not `vault_a`.
    pub token_a_mint: String,
    pub token_b_mint: String,
    pub fee_account: Option<String>,
    /// Raw pool account bytes from the snapshot/AccountStore — required
    /// by `dex_cpi` direct-swap builders. Empty → the leg fails closed
    /// at compile time (`InvalidPoolData`).
    pub pool_data: Vec<u8>,
    /// DLMM `bin_array_bitmap_extension` PDA if the account exists
    /// on-chain (None → placeholder convention).
    pub dlmm_bitmap_ext: Option<String>,
    /// CLMM `pool_tick_array_bitmap_extension` PDA if the account exists
    /// on-chain (`None` → omitted in `swap_ix_bounded`).
    pub clmm_bitmap_ext: Option<String>,
    /// Enforce strictly initialized `TickArray`/`BinArray` PDAs on CLMM/DLMM.
    pub strict_initialized_arrays: bool,
    /// Explicit ordered `BinArray` indices (`traversed + 1..=2 margin`) for Meteora DLMM `swap2`.
    pub dlmm_bin_arrays: Vec<i32>,
}

// ════════════════════════════════════════════════════════════
// JX/M2b (2026-04-24) — TxPlan ↔ SignContext adapter helpers
// ════════════════════════════════════════════════════════════

/// Parse a `TxInstruction::DexRouterSwap.dex_type` string into the typed
/// [`DexType`] enum. Thin wrapper that delegates to [`DexType::from_str_name`]
/// and re-maps the crate-local error into a [`ResolveError::PdaFailed`] so
/// every adapter function in this module surfaces a single error type.
///
/// The canonical aliases live in `dex_router_cpi.rs` (so they stay in sync
/// with the router's Borsh discriminants). Current coverage as of J2-E:
/// SplTokenSwap / StableSwap / RaydiumSwap (alias `"RaydiumV4"`) /
/// RaydiumClmmSwap (aliases `"RaydiumCLMM"`, `"RaydiumCPMM"`) / Whirlpool
/// (alias `"Orca"`) / MeteoraDynamicpool (alias `"MeteoraPools"`) /
/// MeteoraDlmm (alias `"MeteoraDLMM"`).
pub fn parse_dex_type(s: &str) -> Result<DexType, ResolveError> {
    DexType::from_str_name(s).map_err(|e| ResolveError::PdaFailed(format!(
        "unsupported dex_type '{}': {}", s, e
    )))
}

/// JX/M2b: extract the `Vec<SwapLeg>` + `Vec<DexRouterSwapAccounts>` pair
/// that `tx_compiler::real::plan_to_instructions` (and therefore the
/// JX/M1 `SignContext`) expects, starting from:
/// - a plan built by `build_tx_plan_for_provider` (carries
///   `TxInstruction::DexRouterSwap { input_mint, output_mint, amount_in,
///   min_return, dex_type }` — everything SwapLeg needs *except* the
///   on-chain accounts),
/// - a previously-resolved [`ResolvedAccounts`] bundle (whose internal
///   `swap_legs` field is actually `Vec<DexRouterSwapAccounts>` — the
///   naming predates the SwapLeg type and stays for backward compat).
///
/// The returned vectors are **index-aligned by construction** so callers
/// can pass them straight into `SignContext { swap_legs, swap_accts, .. }`.
///
/// # Errors
///
/// - `ResolveError::VaultNotFound` when the plan's DexRouterSwap count
///   mismatches `resolved.swap_legs.len()`.
/// - `ResolveError::PdaFailed` when a `dex_type` string is unknown.
pub fn extract_swap_bundles_from_plan(
    plan: &TxPlan,
    resolved: &ResolvedAccounts,
) -> Result<(Vec<SwapLeg>, Vec<DexRouterSwapAccounts>), ResolveError> {
    // Collect DexRouterSwap instructions from the plan in order.
    let swap_ixs: Vec<&TxInstruction> = plan
        .instructions
        .iter()
        .filter(|ix| matches!(ix, TxInstruction::DexRouterSwap { .. }))
        .collect();

    if swap_ixs.len() != resolved.swap_legs.len() {
        return Err(ResolveError::VaultNotFound(format!(
            "plan has {} DexRouterSwap ixs but resolved bundle has {} account groups",
            swap_ixs.len(),
            resolved.swap_legs.len(),
        )));
    }

    let mut legs = Vec::with_capacity(swap_ixs.len());
    for (i, ix) in swap_ixs.iter().enumerate() {
        let TxInstruction::DexRouterSwap {
            input_mint,
            output_mint,
            amount_in,
            min_return,
            dex_type,
            ..
        } = ix
        else {
            unreachable!("filtered above");
        };
        legs.push(SwapLeg {
            dex: parse_dex_type(dex_type)?,
            pool_address: resolved.swap_legs[i].pool_account.clone(),
            input_mint: input_mint.clone(),
            output_mint: output_mint.clone(),
            amount_in: *amount_in,
            min_return: *min_return,
        });
    }

    Ok((legs, resolved.swap_legs.clone()))
}

// ════════════════════════════════════════════════════════════
// Feature "solana" — Real PDA derivation
// ════════════════════════════════════════════════════════════

#[cfg(feature = "solana")]
pub mod real {
    use super::*;
    use solana_sdk::pubkey::Pubkey;
    use std::str::FromStr;

    /// Derive real lending_market_authority PDA.
    pub fn derive_lma_real(market: &str, program: &str) -> Result<String, ResolveError> {
        let market_pk = Pubkey::from_str(market)
            .map_err(|e| ResolveError::PdaFailed(format!("market: {}", e)))?;
        let program_pk = Pubkey::from_str(program)
            .map_err(|e| ResolveError::PdaFailed(format!("program: {}", e)))?;
        let (pda, _bump) = Pubkey::find_program_address(
            &[b"lma", market_pk.as_ref()],
            &program_pk,
        );
        Ok(pda.to_string())
    }

    // [JX/M5 PROD 2026-04-27] AR6 fix: cache the ATA / Token program
    // pubkey parses behind a `OnceLock`. Previously each `derive_ata_real`
    // call paid two `Pubkey::from_str` parses (~1µs each). With 4-leg
    // cycles at 5 ticks/sec → 40 µs/sec wasted. Now: parsed once, reused
    // forever. `OnceLock::get_or_init` is lock-free after the first call.
    use std::sync::OnceLock;
    static ATA_PROGRAM_PK: OnceLock<Pubkey> = OnceLock::new();
    static TOKEN_PROGRAM_PK: OnceLock<Pubkey> = OnceLock::new();

    fn ata_program_cached() -> Result<&'static Pubkey, ResolveError> {
        if let Some(pk) = ATA_PROGRAM_PK.get() {
            return Ok(pk);
        }
        let parsed = Pubkey::from_str("ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL")
            .map_err(|e| ResolveError::PdaFailed(format!("ata_program: {}", e)))?;
        let _ = ATA_PROGRAM_PK.set(parsed);
        Ok(ATA_PROGRAM_PK.get().expect("just set"))
    }

    fn token_program_cached() -> Result<&'static Pubkey, ResolveError> {
        if let Some(pk) = TOKEN_PROGRAM_PK.get() {
            return Ok(pk);
        }
        let parsed = Pubkey::from_str("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA")
            .map_err(|e| ResolveError::PdaFailed(format!("token_program: {}", e)))?;
        let _ = TOKEN_PROGRAM_PK.set(parsed);
        Ok(TOKEN_PROGRAM_PK.get().expect("just set"))
    }

    /// Derive real ATA address.
    pub fn derive_ata_real(wallet: &str, mint: &str) -> Result<String, ResolveError> {
        let wallet_pk = Pubkey::from_str(wallet)
            .map_err(|e| ResolveError::PdaFailed(format!("wallet: {}", e)))?;
        let mint_pk = Pubkey::from_str(mint)
            .map_err(|e| ResolveError::PdaFailed(format!("mint: {}", e)))?;
        // [JX/M5 PROD 2026-04-27] AR6 fix: cached pubkey parses (lock-free
        // after the first call) instead of re-parsing on every cycle.
        let ata_program = ata_program_cached()?;
        let token_program = token_program_cached()?;
        let (ata, _bump) = Pubkey::find_program_address(
            &[wallet_pk.as_ref(), token_program.as_ref(), mint_pk.as_ref()],
            ata_program,
        );
        Ok(ata.to_string())
    }
}

// ════════════════════════════════════════════════════════════
// JX/M2c-hot-loop (2026-04-26) — PoolInfo construction helper
// ════════════════════════════════════════════════════════════

/// [AUDIT-FIX D] Raydium AMM V4 **global** pool authority PDA —
/// `Pubkey::find_program_address(&[b"amm authority"], RAYDIUM_V4_PROGRAM)`
/// (verified against docs.raydium.io / on-chain program source). One PDA
/// signs vault moves for every V4 pool.
pub const RAYDIUM_V4_AUTHORITY: &str = "5Q544fKrFoe6tsEbD7S8EmxGTJYAKtTVhAW5Q5pge4j1";

/// Raydium CPMM program — needed to derive its global vault authority.
pub const RAYDIUM_CPMM_PROGRAM: &str = "CPMMoo8L3F4NbTegBCKVNunggL7H1ZpdTHKxQB5qKP1C";

/// pump.fun AMM ("PumpSwap") program — pool authority is a per-base-mint
/// PDA `["pool-authority", base_mint]` under this program.
pub const PUMP_PROGRAM: &str = "6EF8rrecthR5Dkzon8Nwu78hRvfCKubJ14M5uBEwF6P";

/// [AUDIT-FIX D] Resolve the **real** pool authority for a parser-level
/// dex name. Verified against official docs / program source:
///
/// | dex (parser name)   | authority                                        |
/// |---------------------|--------------------------------------------------|
/// | `raydium_v4`        | global PDA `["amm authority"]` → [`RAYDIUM_V4_AUTHORITY`] |
/// | `raydium_cpmm`      | global PDA `["vault_and_lp_mint_auth_seed"]` under CPMM |
/// | `raydium_clmm`      | the pool-state account itself (vaults are pool-PDAs)  |
/// | `orca_whirlpool`    | the whirlpool account itself                     |
/// | `meteora_dlmm`      | the `lb_pair` account itself (reserves are pool-PDAs) |
/// | `meteora_pools`     | the pool account itself                          |
/// | `pumpswap`          | PDA `["pool-authority", base_mint]` under pump program  |
/// | anything else       | `""` — fail closed (downstream `Pubkey::from_str`
///   rejects the leg instead of silently signing with a bogus
///   authority)                                                 |
pub fn pool_authority_for_dex(dex_name: &str, pool_address: &str, base_mint: &str) -> String {
    match dex_name {
        "raydium_v4" => RAYDIUM_V4_AUTHORITY.to_string(),
        "raydium_cpmm" => derive_global_pda(b"vault_and_lp_mint_auth_seed", RAYDIUM_CPMM_PROGRAM),
        // CLMM / Whirlpool / DLMM / Dynamic-AMM: the pool account IS the
        // authority over its vaults — no separate PDA exists.
        "raydium_clmm" | "orca_whirlpool" | "meteora_dlmm" | "meteora_pools" => {
            pool_address.to_string()
        }
        "pumpswap" => derive_pump_pool_authority(base_mint),
        _ => String::new(), // fail closed — never a placeholder System Program
    }
}

#[cfg(feature = "solana")]
fn derive_global_pda(seed: &[u8], program: &str) -> String {
    use solana_sdk::pubkey::Pubkey;
    use std::str::FromStr;
    match Pubkey::from_str(program) {
        Ok(prog) => Pubkey::find_program_address(&[seed], &prog).0.to_string(),
        Err(e) => format!("INVALID_GLOBAL_PDA({})", e),
    }
}

#[cfg(not(feature = "solana"))]
fn derive_global_pda(seed: &[u8], program: &str) -> String {
    format!(
        "PDA_GLOBAL({},{})",
        String::from_utf8_lossy(seed),
        &program[..program.len().min(8)]
    )
}

#[cfg(feature = "solana")]
fn derive_pump_pool_authority(base_mint: &str) -> String {
    use solana_sdk::pubkey::Pubkey;
    use std::str::FromStr;
    match (Pubkey::from_str(base_mint), Pubkey::from_str(PUMP_PROGRAM)) {
        (Ok(mint), Ok(prog)) => {
            Pubkey::find_program_address(&[b"pool-authority", mint.as_ref()], &prog)
                .0
                .to_string()
        }
        _ => String::new(), // unparsable inputs → fail closed
    }
}

#[cfg(not(feature = "solana"))]
fn derive_pump_pool_authority(base_mint: &str) -> String {
    format!("PDA_PUMPAUTH({})", &base_mint[..base_mint.len().min(8)])
}

/// JX/M2c-hot-loop: build a [`PoolInfo`] from the minimal fields the
/// `SnapshotService` already persists per `PoolReserves`, **without**
/// pulling `arb-graph` into `arb-executor` as a dependency.
///
/// Callers (typically `src/main.rs`) own the `arb-graph::PoolReserves`
/// reference and pass its individual fields here, isolating the
/// conversion logic behind a single tested entry point.
///
/// # Notes on partial fields
///
/// - `vault_a` / `vault_b`: when the upstream parser does not surface a
///   vault (CLMM/DLMM cases), the returned `PoolInfo` carries the empty
///   string for that side. Downstream `resolve_swap_accounts` will then
///   produce a `DexRouterSwapAccounts` with empty vault fields — the TX
///   will be compilable but `simulateTransaction` will reject it with a
///   clear "InvalidAccountData" / missing-vault error. Acceptable for
///   dry-run observability (JX/M4) where we only validate that the
///   pipeline reaches the signing stage; swap-side correctness will be
///   tightened in a follow-up once a CLMM vault resolver lands.
/// - [AUDIT-FIX D] `pool_authority`: now resolved per-DEX via
///   [`pool_authority_for_dex`] (global PDA for Raydium V4/CPMM, the
///   pool account itself for CLMM/Whirlpool/DLMM, per-mint PDA for
///   PumpSwap). Unknown dexes yield `""` → the leg fails closed at
///   `Pubkey::from_str` instead of silently signing with the System
///   Program placeholder the previous version used.
/// - `token_a_mint` / `token_b_mint`: carried so `resolve_cycle_accounts`
///   can orient source/destination vaults by swap direction (B→A legs
///   were previously mis-wired with vault_a as source).
/// - `fee_account`: always `None` here — same rationale.
pub fn pool_info_from_pool_data(
    pool_address: &str,
    pool_program: &str,
    vault_a: Option<&str>,
    vault_b: Option<&str>,
    dex: &str,
    token_a_mint: &str,
    token_b_mint: &str,
) -> PoolInfo {
    PoolInfo {
        pool_address: pool_address.to_string(),
        pool_program: pool_program.to_string(),
        vault_a: vault_a.unwrap_or("").to_string(),
        vault_b: vault_b.unwrap_or("").to_string(),
        pool_authority: pool_authority_for_dex(dex, pool_address, token_a_mint),
        token_a_mint: token_a_mint.to_string(),
        token_b_mint: token_b_mint.to_string(),
        fee_account: None,
        pool_data: Vec::new(),
        dlmm_bitmap_ext: None,
        clmm_bitmap_ext: None,
        strict_initialized_arrays: false,
        dlmm_bin_arrays: Vec::new(),
    }
}

// ════════════════════════════════════════════════════════════
// Tests
// ════════════════════════════════════════════════════════════

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_derive_lma_deterministic() {
        let lma1 = derive_lending_market_authority(KAMINO_MARKET, KAMINO_PROGRAM);
        let lma2 = derive_lending_market_authority(KAMINO_MARKET, KAMINO_PROGRAM);
        assert_eq!(lma1, lma2, "PDA must be deterministic");
        assert!(!lma1.is_empty());
    }

    #[test]
    fn test_derive_ata_deterministic() {
        let ata1 = derive_ata("wallet123", WSOL_MINT);
        let ata2 = derive_ata("wallet123", WSOL_MINT);
        assert_eq!(ata1, ata2);
        assert!(ata1.contains("wallet12"));
    }

    #[test]
    fn test_resolve_kamino_accounts() {
        let accts = resolve_kamino_accounts(
            "wallet_pubkey",
            "reserve_address",
            "supply_vault",
            "fee_vault",
            WSOL_MINT,
        ).unwrap();
        assert_eq!(accts.user_authority, "wallet_pubkey");
        assert_eq!(accts.lending_market, KAMINO_MARKET);
        assert_eq!(accts.reserve, "reserve_address");
        assert_eq!(accts.reserve_source_liquidity, "supply_vault");
        assert_eq!(accts.reserve_liquidity_fee_receiver, "fee_vault");
        assert!(accts.user_destination_liquidity.contains("ATA("));
    }

    #[test]
    fn test_resolve_swap_accounts() {
        let accts = resolve_swap_accounts(
            "wallet", "SOL_MINT", "WIF_MINT",
            "pool1", "raydium_program",
            "vault_a", "vault_b", "pool_auth",
            Some("fee_acct"),
        ).unwrap();
        assert_eq!(accts.pool_account, "pool1");
        assert!(accts.user_source_token_account.contains("ATA("));
        assert!(accts.user_destination_token_account.contains("ATA("));
        assert_eq!(accts.pool_fee_account, Some("fee_acct".to_string()));
    }

    #[test]
    fn test_resolve_cycle_complete() {
        let pool_infos = vec![
            PoolInfo {
                pool_address: "p1".into(), pool_program: "ray".into(),
                vault_a: "va1".into(), vault_b: "vb1".into(),
                pool_authority: "auth1".into(),
                token_a_mint: "SOL".into(), token_b_mint: "WIF".into(),
                fee_account: None,
                ..Default::default()
            },
            PoolInfo {
                pool_address: "p2".into(), pool_program: "orca".into(),
                vault_a: "va2".into(), vault_b: "vb2".into(),
                pool_authority: "auth2".into(),
                token_a_mint: "SOL".into(), token_b_mint: "WIF".into(),
                fee_account: Some("fee2".into()),
                ..Default::default()
            },
        ];
        let mints = vec![
            ("SOL".into(), "WIF".into()),
            ("WIF".into(), "SOL".into()),
        ];
        let resolved = resolve_cycle_accounts(
            "wallet", WSOL_MINT,
            "reserve", "supply_vault", "fee_vault",
            &mints, &pool_infos, "jito_tip_acct",
        ).unwrap();

        assert_eq!(resolved.swap_legs.len(), 2);
        assert_eq!(resolved.jito_tip_account, "jito_tip_acct");
        assert_eq!(resolved.kamino.reserve, "reserve");
        // [AUDIT-FIX D] Vault orientation: leg 1 is A→B (SOL=a, WIF=b)
        // → source va1/dest vb1; leg 2 is B→A on p2 → source vb2/dest va2.
        assert_eq!(resolved.swap_legs[0].pool_source_vault, "va1");
        assert_eq!(resolved.swap_legs[0].pool_destination_vault, "vb1");
        assert_eq!(resolved.swap_legs[1].pool_source_vault, "vb2");
        assert_eq!(resolved.swap_legs[1].pool_destination_vault, "va2");
    }

    /// [AUDIT-FIX D] A leg whose input mint belongs to neither side of
    /// the resolved pool is a wiring inconsistency — fail closed.
    #[test]
    fn test_resolve_cycle_rejects_mint_outside_pool() {
        let pool_infos = vec![PoolInfo {
            pool_address: "p1".into(), pool_program: "ray".into(),
            vault_a: "va1".into(), vault_b: "vb1".into(),
            pool_authority: "auth1".into(),
            token_a_mint: "SOL".into(), token_b_mint: "WIF".into(),
            fee_account: None,
            ..Default::default()
        }];
        let mints = vec![("BONK".into(), "SOL".into())]; // BONK ∉ pool
        let err = resolve_cycle_accounts(
            "w", WSOL_MINT, "r", "sv", "fv", &mints, &pool_infos, "tip",
        )
        .expect_err("input mint outside pool sides must error");
        match err {
            ResolveError::VaultNotFound(msg) => {
                assert!(msg.contains("BONK") && msg.contains("p1"));
            }
            other => panic!("expected VaultNotFound, got {:?}", other),
        }
    }

    #[test]
    fn test_resolve_cycle_rejects_same_input_and_output_mint() {
        let pool_infos = vec![PoolInfo {
            pool_address: "p1".into(),
            pool_program: "ray".into(),
            vault_a: "va1".into(),
            vault_b: "vb1".into(),
            pool_authority: "auth1".into(),
            token_a_mint: "SOL".into(),
            token_b_mint: "WIF".into(),
            fee_account: None,
            ..Default::default()
        }];
        let mints = vec![("SOL".into(), "SOL".into())];
        let err = resolve_cycle_accounts("w", WSOL_MINT, "r", "sv", "fv", &mints, &pool_infos, "tip")
            .expect_err("input_mint == output_mint must fail closed");
        assert!(matches!(err, ResolveError::VaultNotFound(_)));
    }

    #[test]
    fn test_resolve_cycle_rejects_mismatched_output_mint() {
        let pool_infos = vec![PoolInfo {
            pool_address: "p1".into(),
            pool_program: "ray".into(),
            vault_a: "va1".into(),
            vault_b: "vb1".into(),
            pool_authority: "auth1".into(),
            token_a_mint: "SOL".into(),
            token_b_mint: "WIF".into(),
            fee_account: None,
            ..Default::default()
        }];
        // input_mint ("SOL") is in pool, but output_mint ("BONK") is NOT ("WIF").
        let mints = vec![("SOL".into(), "BONK".into())];
        let err = resolve_cycle_accounts("w", WSOL_MINT, "r", "sv", "fv", &mints, &pool_infos, "tip")
            .expect_err("wrong output_mint must fail closed (SYN-F01)");
        assert!(matches!(err, ResolveError::VaultNotFound(_)));
    }

    /// [AUDIT-FIX D] Per-DEX pool authority table — verified against
    /// official docs / on-chain program source. The System Program
    /// placeholder is gone; unknown dexes return "" (fail closed).
    #[test]
    fn test_pool_authority_for_dex_table() {
        // Raydium V4: global PDA — same for every pool.
        assert_eq!(
            pool_authority_for_dex("raydium_v4", "poolX", "mintA"),
            RAYDIUM_V4_AUTHORITY
        );
        // CLMM / Whirlpool / DLMM / dynamic pools: pool account itself.
        for dex in ["raydium_clmm", "orca_whirlpool", "meteora_dlmm", "meteora_pools"] {
            assert_eq!(
                pool_authority_for_dex(dex, "poolY", "mintB"),
                "poolY",
                "{dex}"
            );
        }
        // PumpSwap: derived per base_mint — never the pool itself, never
        // empty for a valid mint (under `solana` this is a real PDA).
        let pump = pool_authority_for_dex("pumpswap", "poolZ", WSOL_MINT);
        assert!(!pump.is_empty() && pump != "poolZ");
        // Unknown dex → "" so downstream Pubkey::from_str fails closed.
        assert_eq!(pool_authority_for_dex("unknown_dex", "pool", "m"), "");
        assert_ne!(RAYDIUM_V4_AUTHORITY, "11111111111111111111111111111111");
    }

    #[test]
    fn test_resolve_cycle_missing_pool_info() {
        let mints = vec![("A".into(), "B".into()), ("B".into(), "A".into())];
        let pool_infos = vec![]; // Empty — should fail
        let result = resolve_cycle_accounts(
            "w", WSOL_MINT, "r", "sv", "fv",
            &mints, &pool_infos, "tip",
        );
        assert!(result.is_err());
    }

    // ─── JX/M2b: TxPlan ↔ SignContext adapter helpers ─────────────

    /// Every canonical dex name (and its aliases) must round-trip through
    /// `parse_dex_type` → `DexType` via the shared `DexType::from_str_name`
    /// dispatcher in `dex_router_cpi.rs`. Guards against adapter drift if
    /// the router ever adds a new DEX without updating both sides.
    #[test]
    fn test_parse_dex_type_delegates_to_canonical_from_str_name() {
        assert_eq!(parse_dex_type("SplTokenSwap").unwrap(), DexType::SplTokenSwap);
        assert_eq!(parse_dex_type("StableSwap").unwrap(), DexType::StableSwap);
        assert_eq!(parse_dex_type("RaydiumSwap").unwrap(), DexType::RaydiumSwap);
        assert_eq!(parse_dex_type("RaydiumV4").unwrap(), DexType::RaydiumSwap);
        assert_eq!(parse_dex_type("RaydiumClmmSwap").unwrap(), DexType::RaydiumClmmSwap);
        assert_eq!(parse_dex_type("RaydiumCLMM").unwrap(), DexType::RaydiumClmmSwap);
        assert_eq!(parse_dex_type("Whirlpool").unwrap(), DexType::Whirlpool);
        assert_eq!(parse_dex_type("Orca").unwrap(), DexType::Whirlpool);
        assert_eq!(parse_dex_type("MeteoraDlmm").unwrap(), DexType::MeteoraDlmm);
        assert_eq!(parse_dex_type("MeteoraDLMM").unwrap(), DexType::MeteoraDlmm);
        assert_eq!(parse_dex_type("MeteoraDynamicpool").unwrap(), DexType::MeteoraDynamicpool);
    }

    /// Unknown names must surface an error that mentions the offending
    /// token so operators can see what string the parser rejected.
    #[test]
    fn test_parse_dex_type_rejects_unknown() {
        let err = parse_dex_type("pump_fun").expect_err("pump_fun is not currently wired");
        match err {
            ResolveError::PdaFailed(s) => assert!(s.contains("pump_fun")),
            other => panic!("expected PdaFailed with dex name, got {:?}", other),
        }
    }

    #[test]
    fn test_extract_swap_bundles_happy_path_two_leg() {
        // Build a minimal TxPlan with 2 DexRouterSwap ixs matching the
        // canonical 2-leg cycle SOL -> WIF -> SOL. The surrounding ixs
        // (CU, FlashBorrow/Repay, JitoTip) must be ignored by the
        // extractor — this test guards that invariant.
        let plan = crate::tx_builder::build_tx_plan(
            &[("SOL".into(), "WIF".into()), ("WIF".into(), "SOL".into())],
            1_000_000_000,
            10_000,
            "TIP_ACCOUNT",
            800_000,
            0,
        )
        .unwrap();

        let pool_infos = vec![
            PoolInfo {
                pool_address: "pool_SOL_WIF".into(),
                pool_program: "ray".into(),
                vault_a: "va1".into(),
                vault_b: "vb1".into(),
                pool_authority: "auth1".into(),
                token_a_mint: "SOL".into(),
                token_b_mint: "WIF".into(),
                fee_account: None,
                ..Default::default()
            },
            PoolInfo {
                pool_address: "pool_WIF_SOL".into(),
                pool_program: "orca".into(),
                vault_a: "va2".into(),
                vault_b: "vb2".into(),
                pool_authority: "auth2".into(),
                token_a_mint: "SOL".into(),
                token_b_mint: "WIF".into(),
                fee_account: Some("fee2".into()),
                ..Default::default()
            },
        ];
        let resolved = resolve_cycle_accounts(
            "WALLET",
            WSOL_MINT,
            "RES",
            "SUP",
            "FEE",
            &[("SOL".into(), "WIF".into()), ("WIF".into(), "SOL".into())],
            &pool_infos,
            "TIP_ACCOUNT",
        )
        .unwrap();

        let (legs, accts) = extract_swap_bundles_from_plan(&plan, &resolved)
            .expect("happy 2-leg path must extract both bundles");

        assert_eq!(legs.len(), 2);
        assert_eq!(accts.len(), 2);
        assert_eq!(legs[0].input_mint, "SOL");
        assert_eq!(legs[0].output_mint, "WIF");
        assert_eq!(legs[0].pool_address, "pool_SOL_WIF");
        assert_eq!(legs[1].input_mint, "WIF");
        assert_eq!(legs[1].output_mint, "SOL");
        assert_eq!(legs[1].pool_address, "pool_WIF_SOL");
        // By construction index-aligned:
        assert_eq!(legs[0].pool_address, accts[0].pool_account);
        assert_eq!(legs[1].pool_address, accts[1].pool_account);
    }

    #[test]
    fn test_extract_swap_bundles_count_mismatch_errors() {
        // 2-leg plan but resolved bundle only has 1 swap_accts → error.
        let plan = crate::tx_builder::build_tx_plan(
            &[("A".into(), "B".into()), ("B".into(), "A".into())],
            1_000_000_000,
            10_000,
            "TIP",
            800_000,
            0,
        )
        .unwrap();
        let resolved = ResolvedAccounts {
            kamino: resolve_kamino_accounts("W", "R", "S", "F", WSOL_MINT).unwrap(),
            swap_legs: vec![DexRouterSwapAccounts {
                user_authority: "W".into(),
                user_source_token_account: "src".into(),
                user_destination_token_account: "dst".into(),
                pool_program: "ray".into(),
                pool_account: "pool1".into(),
                pool_source_vault: "va".into(),
                pool_destination_vault: "vb".into(),
                pool_authority: "auth".into(),
                pool_fee_account: None,
                ..Default::default()
            }], // only 1 account group, plan has 2 swap ixs
            jito_tip_account: "TIP".into(),
        };

        let err = extract_swap_bundles_from_plan(&plan, &resolved)
            .expect_err("2-leg plan vs 1-leg resolved must error");
        match err {
            ResolveError::VaultNotFound(msg) => {
                assert!(msg.contains("2") && msg.contains("1"));
            }
            other => panic!("expected VaultNotFound, got {:?}", other),
        }
    }

    // ────────────────────────────────────────────────────────────
    // JX/M2c-hot-loop tests for `pool_info_from_pool_data`
    // ────────────────────────────────────────────────────────────

    #[test]
    fn test_pool_info_from_pool_data_full_fields() {
        // Happy path: parser surfaced both vaults + program.
        let pi = pool_info_from_pool_data(
            "PoolAddr111",
            "675kPX9MHTjS2zt1qfr1NYHuzeLXfQM9H24wFSUt1Mp8",
            Some("VaultA222"),
            Some("VaultB333"),
            "raydium_v4",
            "MintA",
            "MintB",
        );
        assert_eq!(pi.pool_address, "PoolAddr111");
        assert_eq!(pi.pool_program, "675kPX9MHTjS2zt1qfr1NYHuzeLXfQM9H24wFSUt1Mp8");
        assert_eq!(pi.vault_a, "VaultA222");
        assert_eq!(pi.vault_b, "VaultB333");
        // [AUDIT-FIX D] Real V4 global authority PDA — no more System
        // Program placeholder.
        assert_eq!(pi.pool_authority, RAYDIUM_V4_AUTHORITY);
        assert_eq!(pi.token_a_mint, "MintA");
        assert_eq!(pi.token_b_mint, "MintB");
        assert!(pi.fee_account.is_none());
    }

    /// [AUDIT-FIX D] A CLMM pool carries its own account as authority.
    #[test]
    fn test_pool_info_clmm_authority_is_pool_itself() {
        let pi = pool_info_from_pool_data(
            "ClmmPool9",
            "CAMMCzo5YL8w4VFF8KVHrK22GGUsp5VTaW7grrKgrWqK",
            Some("vA"),
            Some("vB"),
            "raydium_clmm",
            "MintA",
            "MintB",
        );
        assert_eq!(pi.pool_authority, "ClmmPool9");
    }

    /// [AUDIT-FIX D] Unknown dex → empty authority so the leg fails
    /// closed at Pubkey::from_str — never a fake signer.
    #[test]
    fn test_pool_info_unknown_dex_fails_closed() {
        let pi = pool_info_from_pool_data(
            "Pool",
            "Prog",
            Some("vA"),
            Some("vB"),
            "totally_unknown",
            "MintA",
            "MintB",
        );
        assert_eq!(pi.pool_authority, "");
    }

    #[test]
    fn test_pool_info_from_pool_data_missing_vaults_yield_empty_strings() {
        // CLMM/DLMM case: parser did not surface vaults → empty strings,
        // not panic. The downstream simulateTransaction will reject with
        // a clear error during JX/M4 dry-run, which is acceptable.
        let pi = pool_info_from_pool_data(
            "ClmmPool",
            "CAMMCzo5YL8w4VFF8KVHrK22GGUsp5VTaW7grrKgrWqK",
            None,
            None,
            "raydium_clmm",
            "MintA",
            "MintB",
        );
        assert_eq!(pi.vault_a, "");
        assert_eq!(pi.vault_b, "");
        assert_eq!(pi.pool_program, "CAMMCzo5YL8w4VFF8KVHrK22GGUsp5VTaW7grrKgrWqK");
    }
}
