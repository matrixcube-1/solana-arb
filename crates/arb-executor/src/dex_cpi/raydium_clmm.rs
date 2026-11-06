//! Raydium CLMM — `swap` (9 contas fixas + tick arrays como remaining).
//!
//! Offsets espelham `arb_quote_exact::raydium_clmm::off` (provados a
//! 0 lamport contra swaps reais). PDAs conforme o programa CLMM:
//! tick array `["tick_array", pool, start.to_be_bytes()]` (i32 BE),
//! observation `["observation", pool]`, bitmap extension
//! `["pool_tick_array_bitmap_extension", pool]`.
//!
//! Direction: `zero_for_one` (input = token_0) empurra o preço para
//! baixo → tick arrays em start_indexes decrescentes.

use super::DexCpiError;

pub const CLMM_PROGRAM: &str = "CAMMCzo5YL8w4VFF8KVHrK22GGUsp5VTaW7grrKgrWqK";
/// SPL Memo program — exigido na lista de contas do swap CLMM.
pub const MEMO_PROGRAM: &str = "MemoSq4gqABAXKb96qnH8TysNcWxMyWCqXgDLGmfcHr";
pub const TOKEN_2022_PROGRAM: &str = "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb";

/// sha256("global:swap")[0..8].
const SWAP_DISC: [u8; 8] = [0xf8, 0xc6, 0x9e, 0x91, 0xe1, 0x75, 0x87, 0xc8];

/// Limites Q64.64 do CLMM ("sem limite" por direção).
pub const MIN_SQRT_PRICE_X64: u128 = 4_295_048_017;
pub const MAX_SQRT_PRICE_X64: u128 = 79_226_673_515_401_279_992_447_579_054;

/// Ticks por tick-array CLMM.
pub const TICKS_PER_ARRAY: i32 = 60;

/// Offsets PoolState (1544 bytes) — espelha `arb_quote_exact::raydium_clmm::off`.
pub mod off {
    pub const AMM_CONFIG: usize = 9;
    pub const MINT_0: usize = 73;
    pub const MINT_1: usize = 105;
    pub const VAULT_0: usize = 137;
    pub const VAULT_1: usize = 169;
    pub const TICK_SPACING: usize = 235;
    pub const TICK_CURRENT: usize = 269;
    pub const POOL_LEN: usize = 1544;
}

/// Instruction data (Borsh LE):
/// `[disc][amount u64][other_amount_threshold u64]
/// [sqrt_price_limit_x64 u128][is_base_input bool]`.
pub fn swap_data(
    amount: u64,
    other_amount_threshold: u64,
    sqrt_price_limit_x64: u128,
    is_base_input: bool,
) -> Vec<u8> {
    let mut data = Vec::with_capacity(41);
    data.extend_from_slice(&SWAP_DISC);
    data.extend_from_slice(&amount.to_le_bytes());
    data.extend_from_slice(&other_amount_threshold.to_le_bytes());
    data.extend_from_slice(&sqrt_price_limit_x64.to_le_bytes());
    data.push(is_base_input as u8);
    data
}

/// Start_index do tick array que contém `tick` (múltiplos de 60*spacing).
pub fn array_start_index(tick: i32, tick_spacing: i32) -> i32 {
    let stride = TICKS_PER_ARRAY * tick_spacing;
    tick.div_euclid(stride) * stride
}

/// Os 3 start_indexes na direção do swap (zero_for_one desce o preço).
pub fn traversed_array_starts(tick_current: i32, tick_spacing: i32, zero_for_one: bool) -> [i32; 3] {
    let stride = TICKS_PER_ARRAY * tick_spacing;
    let first = array_start_index(tick_current, tick_spacing);
    let step = if zero_for_one { -stride } else { stride };
    [first, first + step, first + 2 * step]
}

#[cfg(feature = "solana")]
pub mod real {
    use super::*;
    use crate::dex_cpi::read_pubkey_bytes;
    use solana_sdk::instruction::{AccountMeta, Instruction};
    use solana_sdk::pubkey::Pubkey;
    use std::str::FromStr;

    fn pk_at(data: &[u8], offset: usize) -> Result<Pubkey, DexCpiError> {
        Ok(Pubkey::from(read_pubkey_bytes(data, offset, "clmm_pool")?))
    }

    fn parse_pk(s: &str) -> Result<Pubkey, DexCpiError> {
        Pubkey::from_str(s).map_err(|_| DexCpiError::InvalidPubkey(s.into()))
    }

    fn i32_at(data: &[u8], offset: usize) -> Result<i32, DexCpiError> {
        data.get(offset..offset + 4)
            .and_then(|s| <[u8; 4]>::try_from(s).ok())
            .map(i32::from_le_bytes)
            .ok_or_else(|| DexCpiError::InvalidPoolData(format!("clmm: i32 @{offset}")))
    }

    fn u16_at(data: &[u8], offset: usize) -> Result<u16, DexCpiError> {
        data.get(offset..offset + 2)
            .and_then(|s| <[u8; 2]>::try_from(s).ok())
            .map(u16::from_le_bytes)
            .ok_or_else(|| DexCpiError::InvalidPoolData(format!("clmm: u16 @{offset}")))
    }

    /// PDA `["tick_array", pool, start_index.to_be_bytes()]` — i32 big-endian.
    pub fn tick_array_pda(pool: &Pubkey, start_index: i32) -> Pubkey {
        let program = parse_pk(CLMM_PROGRAM).expect("clmm const");
        Pubkey::find_program_address(
            &[b"tick_array", pool.as_ref(), &start_index.to_be_bytes()],
            &program,
        )
        .0
    }

    /// PDA `["observation", pool]`.
    pub fn observation_pda(pool: &Pubkey) -> Pubkey {
        let program = parse_pk(CLMM_PROGRAM).expect("clmm const");
        Pubkey::find_program_address(&[b"observation", pool.as_ref()], &program).0
    }

    /// PDA `["pool_tick_array_bitmap_extension", pool]` (necessária apenas
    /// quando a travessia sai do bitmap interno).
    pub fn bitmap_extension_pda(pool: &Pubkey) -> Pubkey {
        let program = parse_pk(CLMM_PROGRAM).expect("clmm const");
        Pubkey::find_program_address(&[b"pool_tick_array_bitmap_extension", pool.as_ref()], &program).0
    }

    /// Monta a `Instruction` de `swap` CLMM.
    ///
    /// `zero_for_one = (input_mint == mint_0@73)`. ATAs do pagador para
    /// in/out devem existir. Os 3 tick arrays são derivados na direção do
    /// swap a partir de `tick_current@269` + `tick_spacing@235` e passados
    /// como remaining accounts (o programa consome só o que atravessa).
    pub fn swap_ix(
        pool: &Pubkey,
        pool_data: &[u8],
        payer: &Pubkey,
        input_mint: &Pubkey,
        _output_mint: &Pubkey,
        input_ata: &Pubkey,
        output_ata: &Pubkey,
        amount_in: u64,
        minimum_amount_out: u64,
    ) -> Result<Instruction, DexCpiError> {
        if pool_data.len() < off::POOL_LEN {
            return Err(DexCpiError::InvalidPoolData(format!(
                "clmm PoolState len {} < {}", pool_data.len(), off::POOL_LEN
            )));
        }
        let zero_for_one = input_mint == &pk_at(pool_data, off::MINT_0)?;
        if !zero_for_one && input_mint != &pk_at(pool_data, off::MINT_1)? {
            return Err(DexCpiError::MintMismatch(input_mint.to_string(), pool.to_string()));
        }
        let (in_vault, out_vault) = if zero_for_one {
            (pk_at(pool_data, off::VAULT_0)?, pk_at(pool_data, off::VAULT_1)?)
        } else {
            (pk_at(pool_data, off::VAULT_1)?, pk_at(pool_data, off::VAULT_0)?)
        };
        let tick_current = i32_at(pool_data, off::TICK_CURRENT)?;
        let tick_spacing = i32::from(u16_at(pool_data, off::TICK_SPACING)?);
        let starts = traversed_array_starts(tick_current, tick_spacing, zero_for_one);
        let sqrt_price_limit = if zero_for_one { MIN_SQRT_PRICE_X64 } else { MAX_SQRT_PRICE_X64 };
        let token_program = parse_pk("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA")?;

        // Layout `swap` confirmado contra ix real em mainnet (slot
        // 466110083): 9 contas fixas + remaining. Token-2022/memo/mints
        // pertencem à `swap_v2`, não à `swap`.
        let mut accounts = vec![
            AccountMeta::new_readonly(*payer, true),
            AccountMeta::new_readonly(pk_at(pool_data, off::AMM_CONFIG)?, false),
            AccountMeta::new(*pool, false),
            AccountMeta::new(*input_ata, false),
            AccountMeta::new(*output_ata, false),
            AccountMeta::new(in_vault, false),
            AccountMeta::new(out_vault, false),
            AccountMeta::new(observation_pda(pool), false),
            AccountMeta::new_readonly(token_program, false),
        ];
        // Remaining accounts observadas on-chain: [tick_array_atual,
        // bitmap_extension, tick_array_1, tick_array_2]. A extensão é
        // necessária quando a travessia sai do bitmap interno
        // (|tick| > ~16k×spacing); o programa a reconhece pela PDA.
        let mut remaining = vec![
            AccountMeta::new(tick_array_pda(pool, starts[0]), false),
            AccountMeta::new(bitmap_extension_pda(pool), false),
        ];
        for s in &starts[1..] {
            remaining.push(AccountMeta::new(tick_array_pda(pool, *s), false));
        }
        accounts.extend(remaining);

        Ok(Instruction {
            program_id: parse_pk(CLMM_PROGRAM)?,
            accounts,
            data: swap_data(amount_in, minimum_amount_out, sqrt_price_limit, true),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_layout() {
        let d = swap_data(1_000, 999, MAX_SQRT_PRICE_X64, true);
        assert_eq!(d.len(), 41);
        assert_eq!(&d[..8], &[0xf8, 0xc6, 0x9e, 0x91, 0xe1, 0x75, 0x87, 0xc8]);
        assert_eq!(d[40], 1); // is_base_input
    }

    #[test]
    fn array_starts_direction() {
        // spacing 60 → stride 3600; tick -24025 → first = -25200
        assert_eq!(array_start_index(-24025, 60), -25200);
        assert_eq!(traversed_array_starts(-24025, 60, true), [-25200, -28800, -32400]);
        assert_eq!(traversed_array_starts(-24025, 60, false), [-25200, -21600, -18000]);
    }
}
