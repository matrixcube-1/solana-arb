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
        .ok_or_else(|| DexCpiError::InvalidPoolData(format!("{ctx}: pubkey @{offset} out of bounds (len={})", data.len())))
}
