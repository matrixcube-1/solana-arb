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
use crate::dex_router_cpi::DexRouterSwapAccounts;
use crate::tx_builder::{KAMINO_PROGRAM, KAMINO_MARKET};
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
pub fn derive_lending_market_authority(market: &str, program: &str) -> String {
    // Deterministic PDA derivation: sha256(["lma", market, bump]) mod ed25519
    // On Windows stub: return a deterministic string based on inputs
    // On RHEL with feature="solana": use Pubkey::find_program_address
    format!("PDA_LMA({},{})", &market[..8], &program[..8])
}

/// Derive a user's Associated Token Account address.
/// ATA = PDA([wallet, TOKEN_PROGRAM, mint], ASSOCIATED_TOKEN_PROGRAM)
pub fn derive_ata(wallet: &str, mint: &str) -> String {
    format!("ATA({},{})", &wallet[..wallet.len().min(8)], &mint[..mint.len().min(8)])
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
/// Requires: parsed pool data (vault addresses from parser).
pub fn resolve_swap_accounts(
    wallet: &str,
    input_mint: &str,
    output_mint: &str,
    pool_address: &str,
    pool_program: &str,
    vault_a: &str,
    vault_b: &str,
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
        pool_source_vault: vault_a.to_string(),
        pool_destination_vault: vault_b.to_string(),
        pool_authority: pool_authority.to_string(),
        pool_fee_account: fee_account.map(|s| s.to_string()),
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
        let accts = resolve_swap_accounts(
            wallet, input_mint, output_mint,
            &pi.pool_address, &pi.pool_program,
            &pi.vault_a, &pi.vault_b, &pi.pool_authority,
            pi.fee_account.as_deref(),
        )?;
        swap_legs.push(accts);
    }

    Ok(ResolvedAccounts {
        kamino,
        swap_legs,
        jito_tip_account: jito_tip_account.to_string(),
    })
}

/// Pool info extracted from ParsedPool + cached data.
#[derive(Debug, Clone)]
pub struct PoolInfo {
    pub pool_address: String,
    pub pool_program: String,
    pub vault_a: String,
    pub vault_b: String,
    pub pool_authority: String,
    pub fee_account: Option<String>,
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

    /// Derive real ATA address.
    pub fn derive_ata_real(wallet: &str, mint: &str) -> Result<String, ResolveError> {
        let wallet_pk = Pubkey::from_str(wallet)
            .map_err(|e| ResolveError::PdaFailed(format!("wallet: {}", e)))?;
        let mint_pk = Pubkey::from_str(mint)
            .map_err(|e| ResolveError::PdaFailed(format!("mint: {}", e)))?;
        let ata_program = Pubkey::from_str("ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL")
            .map_err(|e| ResolveError::PdaFailed(format!("ata_program: {}", e)))?;
        let token_program = Pubkey::from_str("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA")
            .map_err(|e| ResolveError::PdaFailed(format!("token_program: {}", e)))?;
        let (ata, _bump) = Pubkey::find_program_address(
            &[wallet_pk.as_ref(), token_program.as_ref(), mint_pk.as_ref()],
            &ata_program,
        );
        Ok(ata.to_string())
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
                pool_authority: "auth1".into(), fee_account: None,
            },
            PoolInfo {
                pool_address: "p2".into(), pool_program: "orca".into(),
                vault_a: "va2".into(), vault_b: "vb2".into(),
                pool_authority: "auth2".into(), fee_account: Some("fee2".into()),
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
}
