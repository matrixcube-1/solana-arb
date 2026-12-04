//! CPI direta nos programas DEX — substitui `dex_router_cpi` (router OKX
//! `6m2CDdhR`, morto em mainnet: programdata fechado, sem atividade desde
//! ~3,7 meses). Cada venue expõe o builder da instruction de swap com o
//! layout de contas exigido on-chain, validado contra transações reais
//! e testado em fork (Surfpool).

pub mod raydium_cpmm;
pub mod raydium_v4;
pub mod orca_whirlpool;
pub mod raydium_clmm;
pub mod meteora_dlmm;

/// Venue DEX com CPI direta implementada e provada em fork.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DexVenue {
    RaydiumCpmm,
    RaydiumV4,
    OrcaWhirlpool,
    RaydiumClmm,
    MeteoraDlmm,
}

/// Program id → venue. `None` para programas sem CPI direta (fail-closed:
/// o dispatcher recusa em vez de cair no router morto).
pub fn venue_from_program(program_id: &str) -> Option<DexVenue> {
    match program_id {
        raydium_cpmm::CPMM_PROGRAM => Some(DexVenue::RaydiumCpmm),
        raydium_v4::V4_PROGRAM => Some(DexVenue::RaydiumV4),
        orca_whirlpool::WHIRLPOOL_PROGRAM => Some(DexVenue::OrcaWhirlpool),
        raydium_clmm::CLMM_PROGRAM => Some(DexVenue::RaydiumClmm),
        meteora_dlmm::DLMM_PROGRAM => Some(DexVenue::MeteoraDlmm),
        _ => None,
    }
}

/// Erros de construção de instruções CPI por venue.
#[derive(Debug, thiserror::Error)]
pub enum DexCpiError {
    #[error("pool data inválida: {0}")]
    InvalidPoolData(String),
    #[error("pubkey inválida '{0}'")]
    InvalidPubkey(String),
    #[error("mint '{0}' não pertence ao pool {1}")]
    MintMismatch(String, String),
}

/// Lê um Pubkey (32 bytes) em `offset` de `data`, retornando bytes crus.
/// Shared entre venues — cada builder traduz para o tipo que precisa.
pub fn read_pubkey_bytes(data: &[u8], offset: usize, ctx: &str) -> Result<[u8; 32], DexCpiError> {
    data.get(offset..offset + 32)
        .and_then(|s| <[u8; 32]>::try_from(s).ok())
        .ok_or_else(|| {
            DexCpiError::InvalidPoolData(format!(
                "{ctx}: pubkey @{offset} out of bounds (len={})",
                data.len()
            ))
        })
}

#[cfg(feature = "solana")]
pub mod real {
    //! Dispatcher tipado: `SwapLeg` + `DexRouterSwapAccounts` → `Instruction`
    //! CPI direta no programa DEX real (substitui `dex_router_cpi::real::swap_ix`,
    //! que apontava para o router OKX morto).

    use super::*;
    use crate::dex_router_cpi::{DexRouterSwapAccounts, SwapLeg};
    use solana_sdk::instruction::Instruction;
    use solana_sdk::pubkey::Pubkey;
    use std::str::FromStr;

    fn pk(s: &str) -> Result<Pubkey, DexCpiError> {
        Pubkey::from_str(s).map_err(|_| DexCpiError::InvalidPubkey(s.to_string()))
    }

    /// Monta a instruction de swap CPI direta para a venue do leg.
    ///
    /// Fail-closed: venue desconhecida, `amount_in == 0`, `input_mint == output_mint`,
    /// mint fora do pool, ou `pool_data` ausente → `Err` e o compile aborta antes de assinar.
    pub fn swap_ix(
        leg: &SwapLeg,
        accts: &DexRouterSwapAccounts,
        payer: &Pubkey,
    ) -> Result<Instruction, DexCpiError> {
        let venue = venue_from_program(&accts.pool_program).ok_or_else(|| {
            DexCpiError::InvalidPubkey(format!(
                "pool_program '{}' não é uma venue CPI direta",
                accts.pool_program
            ))
        })?;
        if accts.pool_data.is_empty() {
            return Err(DexCpiError::InvalidPoolData(format!(
                "pool_data ausente para pool {}",
                accts.pool_account
            )));
        }
        if leg.amount_in == 0 {
            return Err(DexCpiError::InvalidPoolData(format!(
                "amount_in=0 no leg (cascade não existe em CPI direta) — pool {}",
                accts.pool_account
            )));
        }
        let pool = pk(&accts.pool_account)?;
        let input_mint = pk(&leg.input_mint)?;
        let output_mint = pk(&leg.output_mint)?;
        if input_mint == output_mint {
            return Err(DexCpiError::MintMismatch(
                leg.input_mint.clone(),
                accts.pool_account.clone(),
            ));
        }
        let input_ata = pk(&accts.user_source_token_account)?;
        let output_ata = pk(&accts.user_destination_token_account)?;

        match venue {
            DexVenue::RaydiumCpmm => raydium_cpmm::real::swap_base_input_ix(
                &pool,
                &accts.pool_data,
                payer,
                &input_mint,
                &output_mint,
                &input_ata,
                &output_ata,
                leg.amount_in,
                leg.min_return,
            ),
            DexVenue::RaydiumV4 => raydium_v4::real::swap_base_in_v2_ix(
                &pool,
                &accts.pool_data,
                payer,
                &input_mint,
                &output_mint,
                &input_ata,
                &output_ata,
                leg.amount_in,
                leg.min_return,
            ),
            DexVenue::OrcaWhirlpool => {
                let mint_a = Pubkey::from(read_pubkey_bytes(&accts.pool_data, 101, "whirlpool")?);
                let (ata_a, ata_b) = if input_mint == mint_a {
                    (input_ata, output_ata)
                } else {
                    (output_ata, input_ata)
                };
                orca_whirlpool::real::swap_ix(
                    &pool,
                    &accts.pool_data,
                    payer,
                    &input_mint,
                    &output_mint,
                    &ata_a,
                    &ata_b,
                    leg.amount_in,
                    leg.min_return,
                )
            }
            DexVenue::RaydiumClmm => {
                if accts.strict_initialized_arrays {
                    let ext = accts.clmm_bitmap_ext.as_deref().map(pk).transpose()?;
                    raydium_clmm::real::swap_ix_bounded(
                        &pool,
                        &accts.pool_data,
                        payer,
                        &input_mint,
                        &output_mint,
                        &input_ata,
                        &output_ata,
                        leg.amount_in,
                        leg.min_return,
                        ext,
                    )
                } else {
                    raydium_clmm::real::swap_ix(
                        &pool,
                        &accts.pool_data,
                        payer,
                        &input_mint,
                        &output_mint,
                        &input_ata,
                        &output_ata,
                        leg.amount_in,
                        leg.min_return,
                    )
                }
            }
            DexVenue::MeteoraDlmm => {
                if accts.pool_data.len() < meteora_dlmm::off::POOL_LEN {
                    return Err(DexCpiError::InvalidPoolData(format!(
                        "dlmm LbPair len {} < {}",
                        accts.pool_data.len(),
                        meteora_dlmm::off::POOL_LEN
                    )));
                }
                let ext = accts.dlmm_bitmap_ext.as_deref().map(pk).transpose()?;
                let flag_x = accts.pool_data[meteora_dlmm::off::TOKEN_MINT_X_PROGRAM_FLAG];
                let flag_y = accts.pool_data[meteora_dlmm::off::TOKEN_MINT_Y_PROGRAM_FLAG];
                let prog_x_str = meteora_dlmm::token_program_from_flag(flag_x).ok_or_else(|| {
                    DexCpiError::InvalidPoolData(format!("dlmm unsupported token_x flag {flag_x}"))
                })?;
                let prog_y_str = meteora_dlmm::token_program_from_flag(flag_y).ok_or_else(|| {
                    DexCpiError::InvalidPoolData(format!("dlmm unsupported token_y flag {flag_y}"))
                })?;
                let prog_x = pk(prog_x_str)?;
                let prog_y = pk(prog_y_str)?;
                if !accts.dlmm_bin_arrays.is_empty() {
                    meteora_dlmm::real::swap2_ix_with_bin_arrays(
                        &pool,
                        &accts.pool_data,
                        payer,
                        &input_mint,
                        &output_mint,
                        &input_ata,
                        &output_ata,
                        leg.amount_in,
                        leg.min_return,
                        ext,
                        &prog_x,
                        &prog_y,
                        &accts.dlmm_bin_arrays,
                    )
                } else {
                    meteora_dlmm::real::swap2_ix_bounded(
                        &pool,
                        &accts.pool_data,
                        payer,
                        &input_mint,
                        &output_mint,
                        &input_ata,
                        &output_ata,
                        leg.amount_in,
                        leg.min_return,
                        ext,
                        &prog_x,
                        &prog_y,
                        accts.strict_initialized_arrays,
                    )
                }
            }
        }
    }
}
