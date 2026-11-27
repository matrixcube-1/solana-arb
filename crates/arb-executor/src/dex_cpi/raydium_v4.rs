//! Raydium AMM V4 — swap pós-upgrade OpenBook (8 contas).
//!
//! Formato confirmado contra transação real em mainnet
//! (`HnpGDZ5v…5qt`, slot 466110376): o programa upgradeado aceita a
//! variante sem contas Serum/OpenBook. Data = tag u8 `0x10` +
//! `amount_in`/`min_amount_out` (u64 LE) — programa pre-Anchor, sem
//! discriminador sha256.

pub const V4_PROGRAM: &str = "675kPX9MHTjS2zt1qfr1NYHuzeLXfQM9H24wFSUt1Mp8";

/// Tag da instruction de swap sem contas market (observada on-chain).
pub const SWAP_BASE_IN_V2_TAG: u8 = 16;

/// Authority PDA do V4: `["amm authority"]` → constante global.
pub const V4_AUTHORITY: &str = "5Q544fKrFoe6tsEbD7S8EmxGTJYAKtTVhAW5Q5pge4j1";

/// Offsets AmmInfo (752 bytes, repr(C, packed)) — espelha
/// `arb_dex_parsers::raydium_v4`.
pub mod off {
    pub const COIN_VAULT: usize = 336;
    pub const PC_VAULT: usize = 368;
    pub const COIN_MINT: usize = 400;
    pub const PC_MINT: usize = 432;
    pub const POOL_LEN: usize = 752;
}

/// Instruction data: `[tag=0x10][amount_in u64 LE][min_amount_out u64 LE]`.
pub fn swap_base_in_v2_data(amount_in: u64, minimum_amount_out: u64) -> Vec<u8> {
    let mut data = Vec::with_capacity(17);
    data.push(SWAP_BASE_IN_V2_TAG);
    data.extend_from_slice(&amount_in.to_le_bytes());
    data.extend_from_slice(&minimum_amount_out.to_le_bytes());
    data
}

#[cfg(feature = "solana")]
pub mod real {
    use super::*;
    use crate::dex_cpi::{read_pubkey_bytes, DexCpiError};
    use solana_sdk::instruction::{AccountMeta, Instruction};
    use solana_sdk::pubkey::Pubkey;
    use std::str::FromStr;

    fn pk_at(data: &[u8], offset: usize) -> Result<Pubkey, DexCpiError> {
        Ok(Pubkey::from(read_pubkey_bytes(data, offset, "v4_pool")?))
    }

    fn parse_pk(s: &str) -> Result<Pubkey, DexCpiError> {
        Pubkey::from_str(s).map_err(|_| DexCpiError::InvalidPubkey(s.into()))
    }

    /// Monta a `Instruction` de swap V2 (8 contas, sem Serum).
    ///
    /// Ordem confirmada on-chain: token_program, amm, amm_authority,
    /// pool_coin_vault, pool_pc_vault, user_source, user_dest, user_owner.
    pub fn swap_base_in_v2_ix(
        pool: &Pubkey,
        pool_data: &[u8],
        payer: &Pubkey,
        input_mint: &Pubkey,
        output_mint: &Pubkey,
        input_ata: &Pubkey,
        output_ata: &Pubkey,
        amount_in: u64,
        minimum_amount_out: u64,
    ) -> Result<Instruction, DexCpiError> {
        if amount_in == 0 {
            return Err(DexCpiError::InvalidPoolData(format!(
                "v4 swap_base_in_v2 amount_in=0 on pool {pool}"
            )));
        }
        if pool_data.len() < off::POOL_LEN {
            return Err(DexCpiError::InvalidPoolData(format!(
                "v4 AmmInfo len {} < {}",
                pool_data.len(),
                off::POOL_LEN
            )));
        }
        if input_mint == output_mint {
            return Err(DexCpiError::MintMismatch(
                input_mint.to_string(),
                pool.to_string(),
            ));
        }

        let coin_mint = pk_at(pool_data, off::COIN_MINT)?;
        let pc_mint = pk_at(pool_data, off::PC_MINT)?;
        let valid_pair = (input_mint == &coin_mint && output_mint == &pc_mint)
            || (input_mint == &pc_mint && output_mint == &coin_mint);
        if !valid_pair {
            let bad = if input_mint != &coin_mint && input_mint != &pc_mint {
                input_mint
            } else {
                output_mint
            };
            return Err(DexCpiError::MintMismatch(bad.to_string(), pool.to_string()));
        }

        Ok(Instruction {
            program_id: parse_pk(V4_PROGRAM)?,
            accounts: vec![
                AccountMeta::new_readonly(spl_token_program(), false),
                AccountMeta::new(*pool, false),
                AccountMeta::new_readonly(parse_pk(V4_AUTHORITY)?, false),
                AccountMeta::new(pk_at(pool_data, off::COIN_VAULT)?, false),
                AccountMeta::new(pk_at(pool_data, off::PC_VAULT)?, false),
                AccountMeta::new(*input_ata, false),
                AccountMeta::new(*output_ata, false),
                AccountMeta::new_readonly(*payer, true),
            ],
            data: swap_base_in_v2_data(amount_in, minimum_amount_out),
        })
    }

    fn spl_token_program() -> Pubkey {
        parse_pk("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA").expect("token const")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_layout_is_tag_amounts() {
        let d = swap_base_in_v2_data(30_090_364, 1);
        assert_eq!(d.len(), 17);
        assert_eq!(d[0], 0x10);
        assert_eq!(&d[1..9], &30_090_364u64.to_le_bytes());
        assert_eq!(&d[9..17], &1u64.to_le_bytes());
    }
}
