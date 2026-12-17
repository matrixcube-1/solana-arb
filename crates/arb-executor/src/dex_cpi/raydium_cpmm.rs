//! Raydium CPMM — `swap_base_input` (13 contas, ordem Anchor).
//!
//! Layout do PoolState (637B) — o mesmo documentado em
//! `arb_dex_parsers::raydium_cpmm`; discriminador da instrução verificado:
//! `sha256("global:swap_base_input")[0..8]`.

pub const CPMM_PROGRAM: &str = "CPMMoo8L3F4NbTegBCKVNunggL7H1ZpdTHKxQB5qKP1C";

/// sha256("global:swap_base_input")[0..8].
pub const SWAP_BASE_INPUT_DISC: [u8; 8] = [0x8f, 0xbe, 0x5a, 0xda, 0xc4, 0x1e, 0x33, 0xde];

/// Offsets PoolState (Anchor, 637 bytes) — espelha `arb_dex_parsers::raydium_cpmm`.
pub mod off {
    pub const AMM_CONFIG: usize = 8;
    pub const TOKEN_0_VAULT: usize = 72;
    pub const TOKEN_1_VAULT: usize = 104;
    pub const TOKEN_0_MINT: usize = 168;
    pub const TOKEN_1_MINT: usize = 200;
    pub const TOKEN_0_PROGRAM: usize = 232;
    pub const TOKEN_1_PROGRAM: usize = 264;
    pub const OBSERVATION_STATE: usize = 296;
    pub const POOL_LEN: usize = 637;
}

/// Instruction data (Borsh LE): `[disc][amount_in u64][minimum_amount_out u64]`.
pub fn swap_base_input_data(amount_in: u64, minimum_amount_out: u64) -> Vec<u8> {
    let mut data = Vec::with_capacity(24);
    data.extend_from_slice(&SWAP_BASE_INPUT_DISC);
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

    const AUTH_SEED: &[u8] = b"vault_and_lp_mint_auth_seed";
    const ATA_PROGRAM: &str = "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL";
    const TOKEN_PROGRAM: &str = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA";

    fn pk_at(data: &[u8], offset: usize) -> Result<Pubkey, DexCpiError> {
        Ok(Pubkey::from(read_pubkey_bytes(data, offset, "cpmm_pool")?))
    }

    fn parse_pk(s: &str) -> Result<Pubkey, DexCpiError> {
        Pubkey::from_str(s).map_err(|_| DexCpiError::InvalidPubkey(s.into()))
    }

    /// ATA de `owner` para `mint` sob `token_program`.
    pub fn derive_user_ata(owner: &Pubkey, mint: &Pubkey, token_program: &Pubkey) -> Pubkey {
        Pubkey::find_program_address(
            &[owner.as_ref(), token_program.as_ref(), mint.as_ref()],
            &parse_pk(ATA_PROGRAM).expect("ATA program const"),
        )
        .0
    }

    /// Authority PDA do CPMM: `["vault_and_lp_mint_auth_seed"]` (`OnceLock`).
    pub fn cpmm_authority() -> Pubkey {
        use std::sync::OnceLock;
        static AUTH: OnceLock<Pubkey> = OnceLock::new();
        *AUTH.get_or_init(|| {
            const PROG: Pubkey = Pubkey::from_str_const(CPMM_PROGRAM);
            Pubkey::find_program_address(&[AUTH_SEED], &PROG).0
        })
    }

    /// Monta a `Instruction` de `swap_base_input`.
    pub fn swap_base_input_ix(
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
                "cpmm swap_base_input amount_in=0 on pool {pool}"
            )));
        }
        if pool_data.len() < off::POOL_LEN {
            return Err(DexCpiError::InvalidPoolData(format!(
                "cpmm PoolState len {} < {}",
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

        let mint_0 = pk_at(pool_data, off::TOKEN_0_MINT)?;
        let mint_1 = pk_at(pool_data, off::TOKEN_1_MINT)?;
        let a_to_b = if input_mint == &mint_0 && output_mint == &mint_1 {
            true
        } else if input_mint == &mint_1 && output_mint == &mint_0 {
            false
        } else if input_mint != &mint_0 && input_mint != &mint_1 {
            return Err(DexCpiError::MintMismatch(
                input_mint.to_string(),
                pool.to_string(),
            ));
        } else {
            return Err(DexCpiError::MintMismatch(
                output_mint.to_string(),
                pool.to_string(),
            ));
        };

        let (in_vault, out_vault, in_prog, out_prog) = if a_to_b {
            (
                pk_at(pool_data, off::TOKEN_0_VAULT)?,
                pk_at(pool_data, off::TOKEN_1_VAULT)?,
                pk_at(pool_data, off::TOKEN_0_PROGRAM)?,
                pk_at(pool_data, off::TOKEN_1_PROGRAM)?,
            )
        } else {
            (
                pk_at(pool_data, off::TOKEN_1_VAULT)?,
                pk_at(pool_data, off::TOKEN_0_VAULT)?,
                pk_at(pool_data, off::TOKEN_1_PROGRAM)?,
                pk_at(pool_data, off::TOKEN_0_PROGRAM)?,
            )
        };

        Ok(Instruction {
            program_id: parse_pk(CPMM_PROGRAM)?,
            accounts: vec![
                AccountMeta::new_readonly(*payer, true),
                AccountMeta::new_readonly(cpmm_authority(), false),
                AccountMeta::new_readonly(pk_at(pool_data, off::AMM_CONFIG)?, false),
                AccountMeta::new(*pool, false),
                AccountMeta::new(*input_ata, false),
                AccountMeta::new(*output_ata, false),
                AccountMeta::new(in_vault, false),
                AccountMeta::new(out_vault, false),
                AccountMeta::new_readonly(in_prog, false),
                AccountMeta::new_readonly(out_prog, false),
                AccountMeta::new_readonly(*input_mint, false),
                AccountMeta::new_readonly(*output_mint, false),
                AccountMeta::new(pk_at(pool_data, off::OBSERVATION_STATE)?, false),
            ],
            data: swap_base_input_data(amount_in, minimum_amount_out),
        })
    }

    /// Programa SPL Token padrão (`Tokenkeg`).
    pub fn spl_token_program() -> Pubkey {
        parse_pk(TOKEN_PROGRAM).expect("token const")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_layout_is_disc_amounts() {
        let d = swap_base_input_data(1_000_000, 999_000);
        assert_eq!(&d[..8], &[0x8f, 0xbe, 0x5a, 0xda, 0xc4, 0x1e, 0x33, 0xde]);
        assert_eq!(&d[8..16], &1_000_000u64.to_le_bytes());
        assert_eq!(&d[16..24], &999_000u64.to_le_bytes());
        assert_eq!(d.len(), 24);
    }
}
