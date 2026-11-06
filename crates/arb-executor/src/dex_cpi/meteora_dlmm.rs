//! Meteora DLMM — `swap2` (16 contas fixas + bin arrays como remaining).
//!
//! Layout confirmado contra ix real em mainnet (inner ix, disc
//! `414b3f4ceb5b5b88` = sha256("global:swap2")[0..8], 19 contas):
//! [lb_pair, bitmap_ext, reserve_x, reserve_y, user_token_in,
//!  user_token_out, token_x_mint, token_y_mint, oracle, host_fee_in,
//!  user, token_x_program, token_y_program, memo_program,
//!  event_authority, program] + bin arrays na ordem de travessia.
//!
//! Convenções observadas on-chain:
//! - `host_fee_in` sem host fee = o próprio program id DLMM (placeholder).
//! - `bin_array_bitmap_extension` inexistente = mesmo placeholder.
//! - `event_authority` = PDA `["__event_authority"]` (constante).
//!
//! Args swap2 = amount_in u64 + min_amount_out u64 +
//! remaining_accounts_info (Vec vazio = u32 0).
//!
//! Direction: input = token_x (`swap_for_y`) desce o active_id → bin
//! arrays em índices decrescentes a partir de active_id/70.

use super::DexCpiError;

pub const DLMM_PROGRAM: &str = "LBUZKhRxPF3XUpBCjp4YzTKgLccjZhTSDM9YuVaPwxo";
/// SPL Memo program — conta opcional na lista `swap2`.
pub const MEMO_PROGRAM: &str = "MemoSq4gqABAXKb96qnH8TysNcWxMyWCqXgDLGmfcHr";

/// sha256("global:swap2")[0..8].
const SWAP2_DISC: [u8; 8] = [0x41, 0x4b, 0x3f, 0x4c, 0xeb, 0x5b, 0x5b, 0x88];

/// Bins por BinArray DLMM.
pub const BINS_PER_ARRAY: i32 = 70;

/// Offsets LbPair (904 bytes) — espelha `arb_dex_parsers::meteora_dlmm`.
pub mod off {
    pub const ACTIVE_ID: usize = 76;
    pub const MINT_X: usize = 88;
    pub const MINT_Y: usize = 120;
    pub const RESERVE_X: usize = 152;
    pub const RESERVE_Y: usize = 184;
    pub const POOL_LEN: usize = 904;
}

/// Instruction data: `[disc][amount_in u64][min_out u64][u32 = 0]`
/// (o u32 final é `remaining_accounts_info` = Vec vazio).
pub fn swap2_data(amount_in: u64, min_amount_out: u64) -> Vec<u8> {
    let mut data = Vec::with_capacity(28);
    data.extend_from_slice(&SWAP2_DISC);
    data.extend_from_slice(&amount_in.to_le_bytes());
    data.extend_from_slice(&min_amount_out.to_le_bytes());
    data.extend_from_slice(&0u32.to_le_bytes());
    data
}

/// Índice do bin array que contém `active_id` (70 bins/array).
pub fn bin_array_index(active_id: i32) -> i32 {
    active_id.div_euclid(BINS_PER_ARRAY)
}

/// Os 3 bin array índices na direção do swap. `swap_for_y` (input=token_x)
/// desce o active_id; o inverso sobe.
pub fn traversed_bin_indexes(active_id: i32, swap_for_y: bool) -> [i32; 3] {
    let idx = bin_array_index(active_id);
    let step = if swap_for_y { -1 } else { 1 };
    [idx, idx + step, idx + 2 * step]
}

#[cfg(feature = "solana")]
pub mod real {
    use super::*;
    use crate::dex_cpi::read_pubkey_bytes;
    use solana_sdk::instruction::{AccountMeta, Instruction};
    use solana_sdk::pubkey::Pubkey;
    use std::str::FromStr;

    fn pk_at(data: &[u8], offset: usize) -> Result<Pubkey, DexCpiError> {
        Ok(Pubkey::from(read_pubkey_bytes(data, offset, "dlmm_pool")?))
    }

    fn parse_pk(s: &str) -> Result<Pubkey, DexCpiError> {
        Pubkey::from_str(s).map_err(|_| DexCpiError::InvalidPubkey(s.into()))
    }

    fn i32_at(data: &[u8], offset: usize) -> Result<i32, DexCpiError> {
        data.get(offset..offset + 4)
            .and_then(|s| <[u8; 4]>::try_from(s).ok())
            .map(i32::from_le_bytes)
            .ok_or_else(|| DexCpiError::InvalidPoolData(format!("dlmm: i32 @{offset}")))
    }

    /// PDA `["bin_array", lb_pair, index.to_le_bytes()]` — i64 little-endian.
    pub fn bin_array_pda(pool: &Pubkey, index: i32) -> Pubkey {
        let program = parse_pk(DLMM_PROGRAM).expect("dlmm const");
        Pubkey::find_program_address(
            &[b"bin_array", pool.as_ref(), &(index as i64).to_le_bytes()],
            &program,
        )
        .0
    }

    /// PDA `["oracle", lb_pair]`.
    pub fn oracle_pda(pool: &Pubkey) -> Pubkey {
        let program = parse_pk(DLMM_PROGRAM).expect("dlmm const");
        Pubkey::find_program_address(&[b"oracle", pool.as_ref()], &program).0
    }

    /// PDA `["bin_array_bitmap_extension", lb_pair]` (opcional — pode não
    /// existir; nesse caso o program id é passado como placeholder).
    pub fn bitmap_extension_pda(pool: &Pubkey) -> Pubkey {
        let program = parse_pk(DLMM_PROGRAM).expect("dlmm const");
        Pubkey::find_program_address(
            &[b"bin_array_bitmap_extension", pool.as_ref()],
            &program,
        )
        .0
    }

    /// PDA `["__event_authority"]` — constante do programa DLMM.
    pub fn event_authority_pda() -> Pubkey {
        let program = parse_pk(DLMM_PROGRAM).expect("dlmm const");
        Pubkey::find_program_address(&[b"__event_authority"], &program).0
    }

    /// Monta a `Instruction` de `swap2` DLMM.
    ///
    /// `swap_for_y = (input_mint == token_x_mint@88)`. ATAs do pagador
    /// para in/out devem existir. Os 3 bin arrays são derivados na
    /// direção do swap a partir de `active_id@76`.
    ///
    /// `bitmap_ext`/`host_fee_in`: passar `Some(pda)` quando a conta
    /// existir on-chain; `None` → placeholder = program id DLMM
    /// (convenção OptionalAccount observada on-chain).
    pub fn swap2_ix(
        pool: &Pubkey,
        pool_data: &[u8],
        payer: &Pubkey,
        input_mint: &Pubkey,
        output_mint: &Pubkey,
        input_ata: &Pubkey,
        output_ata: &Pubkey,
        amount_in: u64,
        min_amount_out: u64,
        bitmap_ext: Option<Pubkey>,
        token_x_program: &Pubkey,
        token_y_program: &Pubkey,
    ) -> Result<Instruction, DexCpiError> {
        if pool_data.len() < off::POOL_LEN {
            return Err(DexCpiError::InvalidPoolData(format!(
                "dlmm LbPair len {} < {}", pool_data.len(), off::POOL_LEN
            )));
        }
        let program = parse_pk(DLMM_PROGRAM)?;
        let swap_for_y = input_mint == &pk_at(pool_data, off::MINT_X)?;
        if !swap_for_y && input_mint != &pk_at(pool_data, off::MINT_Y)? {
            return Err(DexCpiError::MintMismatch(input_mint.to_string(), pool.to_string()));
        }
        let active_id = i32_at(pool_data, off::ACTIVE_ID)?;
        let indexes = traversed_bin_indexes(active_id, swap_for_y);
        let dlmm_pk: Pubkey = DLMM_PROGRAM.parse().map_err(|_| DexCpiError::InvalidPubkey(DLMM_PROGRAM.into()))?;

        let accounts = vec![
            AccountMeta::new(*pool, false),
            AccountMeta::new(bitmap_ext.unwrap_or(dlmm_pk), false),
            AccountMeta::new(pk_at(pool_data, off::RESERVE_X)?, false),
            AccountMeta::new(pk_at(pool_data, off::RESERVE_Y)?, false),
            AccountMeta::new(*input_ata, false),
            AccountMeta::new(*output_ata, false),
            AccountMeta::new_readonly(*input_mint, false),
            AccountMeta::new_readonly(*output_mint, false),
            AccountMeta::new(oracle_pda(pool), false),
            AccountMeta::new_readonly(dlmm_pk, false), // host_fee_in: no host fee
            AccountMeta::new(*payer, true),
            AccountMeta::new_readonly(*token_x_program, false),
            AccountMeta::new_readonly(*token_y_program, false),
            AccountMeta::new_readonly(parse_pk(MEMO_PROGRAM)?, false),
            AccountMeta::new_readonly(event_authority_pda(), false),
            AccountMeta::new_readonly(dlmm_pk, false), // program
        ];
        let mut accounts = accounts;
        for i in indexes {
            accounts.push(AccountMeta::new(bin_array_pda(pool, i), false));
        }

        Ok(Instruction {
            program_id: program,
            accounts,
            data: swap2_data(amount_in, min_amount_out),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_layout() {
        let d = swap2_data(1_000, 999);
        assert_eq!(d.len(), 28);
        assert_eq!(&d[..8], &SWAP2_DISC);
        assert_eq!(&d[24..], &[0u8; 4]); // remaining_accounts_info vazio
    }

    #[test]
    fn bin_indexes_direction() {
        // active_id -2406 → idx -35; X→Y desce
        assert_eq!(bin_array_index(-2406), -35);
        assert_eq!(traversed_bin_indexes(-2406, true), [-35, -36, -37]);
        assert_eq!(traversed_bin_indexes(-2406, false), [-35, -34, -33]);
    }
}
