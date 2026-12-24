//! Orca Whirlpool — `swap` (11 contas, Anchor).
//!
//! Layouts confirmados contra a fonte Orca (`instructions/swap.rs`) e
//! espelhados de `arb_dex_parsers::orca_whirlpool` /
//! `arb_quote_exact::whirlpool`.
//!
//! Tick arrays: exatamente 3 PDAs posicionais `["tick_array", pool,
//! start_index.to_string()]` (string decimal ASCII), escolhidos na
//! direção do swap a partir do array que contém `tick_current_index`.
//! Oracle: PDA `["oracle", pool]` — exigido mesmo quando não inicializado.

pub const WHIRLPOOL_PROGRAM: &str = "whirLbMiicVdio4qvUfM5KAg6Ct8VwpYzGff3uctyCc";
pub const MEMO_PROGRAM: &str = "MemoSq4gqABAXKb96qnH8TysNcWxMyWCqXgDLGmfcHr";

/// sha256("global:swap")[0..8].
pub const SWAP_DISC: [u8; 8] = [0xf8, 0xc6, 0x9e, 0x91, 0xe1, 0x75, 0x87, 0xc8];
/// sha256("global:swap_v2")[0..8].
pub const SWAP_V2_DISC: [u8; 8] = [0x2b, 0x04, 0xed, 0x0b, 0x1a, 0xc9, 0x1e, 0x62];

/// Limites de sqrt_price (Q64.64) — "sem limite" em cada direção.
pub const MIN_SQRT_PRICE_X64: u128 = 4_295_048_016;
pub const MAX_SQRT_PRICE_X64: u128 = 79_226_673_515_401_279_992_447_579_055;

/// Ticks por tick-array (88) — combinado com `tick_spacing` define o stride.
pub const TICKS_PER_ARRAY: i32 = 88;

/// Limites globais de tick do Whirlpool (`orca_whirlpools_core::{MIN_TICK_INDEX, MAX_TICK_INDEX}`).
pub const MIN_TICK_INDEX: i32 = -443_636;
pub const MAX_TICK_INDEX: i32 = 443_636;

/// Offsets Whirlpool (Anchor, 653 bytes) — espelha `arb_dex_parsers::orca_whirlpool`.
pub mod off {
    pub const TICK_SPACING: usize = 41;
    pub const FEE_TIER_INDEX_SEED: usize = 43;
    pub const SQRT_PRICE: usize = 65;
    pub const TICK_CURRENT_INDEX: usize = 81;
    pub const MINT_A: usize = 101;
    pub const VAULT_A: usize = 133;
    pub const MINT_B: usize = 181;
    pub const VAULT_B: usize = 213;
    pub const POOL_LEN: usize = 653;
}

/// Instruction data (Borsh LE):
/// `[disc][amount u64][other_amount_threshold u64][sqrt_price_limit u128]
/// [amount_specified_is_input bool][a_to_b bool]`.
pub fn swap_data(
    amount: u64,
    other_amount_threshold: u64,
    sqrt_price_limit: u128,
    amount_specified_is_input: bool,
    a_to_b: bool,
) -> Vec<u8> {
    let mut data = Vec::with_capacity(42);
    data.extend_from_slice(&SWAP_DISC);
    data.extend_from_slice(&amount.to_le_bytes());
    data.extend_from_slice(&other_amount_threshold.to_le_bytes());
    data.extend_from_slice(&sqrt_price_limit.to_le_bytes());
    data.push(amount_specified_is_input as u8);
    data.push(a_to_b as u8);
    data
}

/// Instruction data for Whirlpool `swap_v2` (Borsh LE, empty remaining_accounts_info Option::None = 0u8).
pub fn swap_v2_data(
    amount: u64,
    other_amount_threshold: u64,
    sqrt_price_limit: u128,
    amount_specified_is_input: bool,
    a_to_b: bool,
) -> Vec<u8> {
    let mut data = Vec::with_capacity(43);
    data.extend_from_slice(&SWAP_V2_DISC);
    data.extend_from_slice(&amount.to_le_bytes());
    data.extend_from_slice(&other_amount_threshold.to_le_bytes());
    data.extend_from_slice(&sqrt_price_limit.to_le_bytes());
    data.push(amount_specified_is_input as u8);
    data.push(a_to_b as u8);
    data.push(0u8); // remaining_accounts_info: None
    data
}

/// Start_index do tick array que contém `tick` (múltiplos de 88*spacing).
/// Retorna `0` sem pânico caso `tick_spacing <= 0` (`swap_ix` rejeita com `Err`).
pub fn array_start_index(tick: i32, tick_spacing: i32) -> i32 {
    if tick_spacing <= 0 {
        return 0;
    }
    let stride = TICKS_PER_ARRAY * tick_spacing;
    tick.div_euclid(stride) * stride
}

/// Os 3 start_indexes na direção do swap: a_to_b desce o preço
/// (arrays para baixo); b_to_a sobe (arrays para cima).
/// Clamped em `[min_start, max_start]` derivados de `MIN_TICK_INDEX..=MAX_TICK_INDEX`
/// para que Splash Pools (`tick_spacing = 32_896`, `stride = 2_894_848`) e pools na
/// fronteira repitam o array limite válido em vez de derivar PDAs fora do protocolo.
pub fn traversed_array_starts(tick_current: i32, tick_spacing: i32, a_to_b: bool) -> [i32; 3] {
    if tick_spacing <= 0 {
        return [0, 0, 0];
    }
    let stride = TICKS_PER_ARRAY.saturating_mul(tick_spacing);
    if stride <= 0 {
        return [0, 0, 0];
    }
    let min_start = MIN_TICK_INDEX.div_euclid(stride).saturating_mul(stride);
    let max_start = MAX_TICK_INDEX.div_euclid(stride).saturating_mul(stride);
    let first = array_start_index(tick_current, tick_spacing).clamp(min_start, max_start);
    let step = if a_to_b { -stride } else { stride };
    let second = first.saturating_add(step).clamp(min_start, max_start);
    let third = second.saturating_add(step).clamp(min_start, max_start);
    [first, second, third]
}

#[cfg(feature = "solana")]
pub mod real {
    use super::*;
    use crate::dex_cpi::{read_pubkey_bytes, DexCpiError};
    use solana_sdk::instruction::{AccountMeta, Instruction};
    use solana_sdk::pubkey::Pubkey;
    use std::str::FromStr;

    fn pk_at(data: &[u8], offset: usize) -> Result<Pubkey, DexCpiError> {
        Ok(Pubkey::from(read_pubkey_bytes(data, offset, "whirlpool")?))
    }

    fn parse_pk(s: &str) -> Result<Pubkey, DexCpiError> {
        Pubkey::from_str(s).map_err(|_| DexCpiError::InvalidPubkey(s.into()))
    }

    fn i32_at(data: &[u8], offset: usize) -> Result<i32, DexCpiError> {
        data.get(offset..offset + 4)
            .and_then(|s| <[u8; 4]>::try_from(s).ok())
            .map(i32::from_le_bytes)
            .ok_or_else(|| DexCpiError::InvalidPoolData(format!("whirlpool: i32 @{offset}")))
    }

    fn u16_at(data: &[u8], offset: usize) -> Result<u16, DexCpiError> {
        data.get(offset..offset + 2)
            .and_then(|s| <[u8; 2]>::try_from(s).ok())
            .map(u16::from_le_bytes)
            .ok_or_else(|| DexCpiError::InvalidPoolData(format!("whirlpool: u16 @{offset}")))
    }

    /// PDA `["tick_array", pool, start_index.to_string()]` — seed string decimal (memoized).
    pub fn tick_array_pda(pool: &Pubkey, start_index: i32) -> Pubkey {
        use std::collections::HashMap;
        use std::sync::{OnceLock, RwLock};
        static CACHE: OnceLock<RwLock<HashMap<(Pubkey, i32), Pubkey>>> = OnceLock::new();
        let lock = CACHE.get_or_init(|| RwLock::new(HashMap::new()));
        let key = (*pool, start_index);
        if let Ok(r) = lock.read() {
            if let Some(&pk) = r.get(&key) {
                return pk;
            }
        }
        const PROG: Pubkey = Pubkey::from_str_const(WHIRLPOOL_PROGRAM);
        let derived = Pubkey::find_program_address(
            &[b"tick_array", pool.as_ref(), start_index.to_string().as_bytes()],
            &PROG,
        )
        .0;
        if let Ok(mut w) = lock.write() {
            if w.len() >= 32_768 {
                w.clear();
            }
            w.insert(key, derived);
        }
        derived
    }

    /// PDA `["oracle", pool]` (memoized).
    pub fn oracle_pda(pool: &Pubkey) -> Pubkey {
        use std::collections::HashMap;
        use std::sync::{OnceLock, RwLock};
        static CACHE: OnceLock<RwLock<HashMap<Pubkey, Pubkey>>> = OnceLock::new();
        let lock = CACHE.get_or_init(|| RwLock::new(HashMap::new()));
        if let Ok(r) = lock.read() {
            if let Some(&pk) = r.get(pool) {
                return pk;
            }
        }
        const PROG: Pubkey = Pubkey::from_str_const(WHIRLPOOL_PROGRAM);
        let derived = Pubkey::find_program_address(&[b"oracle", pool.as_ref()], &PROG).0;
        if let Ok(mut w) = lock.write() {
            if w.len() >= 8_192 {
                w.clear();
            }
            w.insert(*pool, derived);
        }
        derived
    }

    /// Monta a `Instruction` de `swap` Whirlpool (11 contas).
    pub fn swap_ix(
        pool: &Pubkey,
        pool_data: &[u8],
        payer: &Pubkey,
        input_mint: &Pubkey,
        output_mint: &Pubkey,
        owner_ata_a: &Pubkey,
        owner_ata_b: &Pubkey,
        amount_in: u64,
        minimum_amount_out: u64,
    ) -> Result<Instruction, DexCpiError> {
        if amount_in == 0 {
            return Err(DexCpiError::InvalidPoolData(format!(
                "whirlpool swap amount_in=0 on pool {pool}"
            )));
        }
        if pool_data.len() < off::POOL_LEN {
            return Err(DexCpiError::InvalidPoolData(format!(
                "whirlpool len {} < {}",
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

        let mint_a = pk_at(pool_data, off::MINT_A)?;
        let mint_b = pk_at(pool_data, off::MINT_B)?;
        let a_to_b = if input_mint == &mint_a && output_mint == &mint_b {
            true
        } else if input_mint == &mint_b && output_mint == &mint_a {
            false
        } else if input_mint != &mint_a && input_mint != &mint_b {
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

        let tick_spacing_u16 = u16_at(pool_data, off::TICK_SPACING)?;
        if tick_spacing_u16 == 0 {
            return Err(DexCpiError::InvalidPoolData(format!(
                "whirlpool tick_spacing == 0 on pool {pool}"
            )));
        }
        let fee_tier_index = u16_at(pool_data, off::FEE_TIER_INDEX_SEED)?;
        if fee_tier_index != tick_spacing_u16 {
            return Err(DexCpiError::InvalidPoolData(format!(
                "whirlpool adaptive fee unsupported on pool {pool} (fee_tier_index={fee_tier_index} != tick_spacing={tick_spacing_u16})"
            )));
        }
        let tick_spacing = i32::from(tick_spacing_u16);
        let tick_current = i32_at(pool_data, off::TICK_CURRENT_INDEX)?;
        let starts = traversed_array_starts(tick_current, tick_spacing, a_to_b);
        let sqrt_price_limit = if a_to_b {
            MIN_SQRT_PRICE_X64
        } else {
            MAX_SQRT_PRICE_X64
        };

        Ok(Instruction {
            program_id: parse_pk(WHIRLPOOL_PROGRAM)?,
            accounts: vec![
                AccountMeta::new_readonly(spl_token_program(), false),
                AccountMeta::new_readonly(*payer, true),
                AccountMeta::new(*pool, false),
                AccountMeta::new(*owner_ata_a, false),
                AccountMeta::new(pk_at(pool_data, off::VAULT_A)?, false),
                AccountMeta::new(*owner_ata_b, false),
                AccountMeta::new(pk_at(pool_data, off::VAULT_B)?, false),
                AccountMeta::new(tick_array_pda(pool, starts[0]), false),
                AccountMeta::new(tick_array_pda(pool, starts[1]), false),
                AccountMeta::new(tick_array_pda(pool, starts[2]), false),
                AccountMeta::new(oracle_pda(pool), false),
            ],
            data: swap_data(amount_in, minimum_amount_out, sqrt_price_limit, true, a_to_b),
        })
    }

    /// Monta `swap_v2` Orca Whirlpool (15 contas fixas para SPL / Token-2022 + Memo).
    #[allow(clippy::too_many_arguments)]
    pub fn swap_v2_ix(
        pool: &Pubkey,
        pool_data: &[u8],
        payer: &Pubkey,
        input_mint: &Pubkey,
        output_mint: &Pubkey,
        owner_ata_a: &Pubkey,
        owner_ata_b: &Pubkey,
        amount_in: u64,
        minimum_amount_out: u64,
        token_program_a: &Pubkey,
        token_program_b: &Pubkey,
    ) -> Result<Instruction, DexCpiError> {
        swap_v2_ix_inner(
            pool,
            pool_data,
            payer,
            input_mint,
            output_mint,
            owner_ata_a,
            owner_ata_b,
            amount_in,
            minimum_amount_out,
            token_program_a,
            token_program_b,
            None,
        )
    }

    /// Monta `swap_v2` Orca Whirlpool com `TickArray` start indices explícitos,
    /// repetindo `*explicit_starts.last()` nos slots não utilizados (`[s0, s0, s0]`
    /// ou `[s0, s1, s1]`) para deduplicar write-locks on-chain.
    #[allow(clippy::too_many_arguments)]
    pub fn swap_v2_ix_with_tick_arrays(
        pool: &Pubkey,
        pool_data: &[u8],
        payer: &Pubkey,
        input_mint: &Pubkey,
        output_mint: &Pubkey,
        owner_ata_a: &Pubkey,
        owner_ata_b: &Pubkey,
        amount_in: u64,
        minimum_amount_out: u64,
        token_program_a: &Pubkey,
        token_program_b: &Pubkey,
        explicit_starts: &[i32],
    ) -> Result<Instruction, DexCpiError> {
        if explicit_starts.is_empty() || explicit_starts.len() > 3 {
            return Err(DexCpiError::InvalidPoolData(format!(
                "whirlpool swap_v2 explicit_starts len {} invalid (expected 1..=3) on pool {pool}",
                explicit_starts.len()
            )));
        }
        swap_v2_ix_inner(
            pool,
            pool_data,
            payer,
            input_mint,
            output_mint,
            owner_ata_a,
            owner_ata_b,
            amount_in,
            minimum_amount_out,
            token_program_a,
            token_program_b,
            Some(explicit_starts),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn swap_v2_ix_inner(
        pool: &Pubkey,
        pool_data: &[u8],
        payer: &Pubkey,
        input_mint: &Pubkey,
        output_mint: &Pubkey,
        owner_ata_a: &Pubkey,
        owner_ata_b: &Pubkey,
        amount_in: u64,
        minimum_amount_out: u64,
        token_program_a: &Pubkey,
        token_program_b: &Pubkey,
        explicit_starts: Option<&[i32]>,
    ) -> Result<Instruction, DexCpiError> {
        if amount_in == 0 {
            return Err(DexCpiError::InvalidPoolData(format!(
                "whirlpool swap_v2 amount_in=0 on pool {pool}"
            )));
        }
        if pool_data.len() < off::POOL_LEN {
            return Err(DexCpiError::InvalidPoolData(format!(
                "whirlpool len {} < {}",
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

        let mint_a = pk_at(pool_data, off::MINT_A)?;
        let mint_b = pk_at(pool_data, off::MINT_B)?;
        let a_to_b = if input_mint == &mint_a && output_mint == &mint_b {
            true
        } else if input_mint == &mint_b && output_mint == &mint_a {
            false
        } else if input_mint != &mint_a && input_mint != &mint_b {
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

        let tick_spacing_u16 = u16_at(pool_data, off::TICK_SPACING)?;
        if tick_spacing_u16 == 0 {
            return Err(DexCpiError::InvalidPoolData(format!(
                "whirlpool tick_spacing == 0 on pool {pool}"
            )));
        }
        let fee_tier_index = u16_at(pool_data, off::FEE_TIER_INDEX_SEED)?;
        if fee_tier_index != tick_spacing_u16 {
            return Err(DexCpiError::InvalidPoolData(format!(
                "whirlpool adaptive fee unsupported on pool {pool}"
            )));
        }
        let tick_current = i32_at(pool_data, off::TICK_CURRENT_INDEX)?;
        let starts = if let Some(exp) = explicit_starts {
            let s0 = exp[0];
            let s1 = exp.get(1).copied().unwrap_or(s0);
            let s2 = exp.get(2).copied().unwrap_or(s1);
            [s0, s1, s2]
        } else {
            traversed_array_starts(tick_current, i32::from(tick_spacing_u16), a_to_b)
        };
        let sqrt_price_limit = if a_to_b {
            MIN_SQRT_PRICE_X64
        } else {
            MAX_SQRT_PRICE_X64
        };

        Ok(Instruction {
            program_id: parse_pk(WHIRLPOOL_PROGRAM)?,
            accounts: vec![
                AccountMeta::new_readonly(*token_program_a, false),
                AccountMeta::new_readonly(*token_program_b, false),
                AccountMeta::new_readonly(parse_pk(MEMO_PROGRAM)?, false),
                AccountMeta::new_readonly(*payer, true),
                AccountMeta::new(*pool, false),
                AccountMeta::new_readonly(mint_a, false),
                AccountMeta::new_readonly(mint_b, false),
                AccountMeta::new(*owner_ata_a, false),
                AccountMeta::new(pk_at(pool_data, off::VAULT_A)?, false),
                AccountMeta::new(*owner_ata_b, false),
                AccountMeta::new(pk_at(pool_data, off::VAULT_B)?, false),
                AccountMeta::new(tick_array_pda(pool, starts[0]), false),
                AccountMeta::new(tick_array_pda(pool, starts[1]), false),
                AccountMeta::new(tick_array_pda(pool, starts[2]), false),
                AccountMeta::new(oracle_pda(pool), false),
            ],
            data: swap_v2_data(amount_in, minimum_amount_out, sqrt_price_limit, true, a_to_b),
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
    fn data_layout() {
        let d = swap_data(1_000, 999, MIN_SQRT_PRICE_X64, true, true);
        assert_eq!(d.len(), 42);
        assert_eq!(&d[..8], &[0xf8, 0xc6, 0x9e, 0x91, 0xe1, 0x75, 0x87, 0xc8]);
        assert_eq!(d[40], 1);
        assert_eq!(d[41], 1);
    }

    #[test]
    fn array_starts_direction() {
        assert_eq!(array_start_index(23600, 64), 22528);
        assert_eq!(traversed_array_starts(23600, 64, false), [22528, 28160, 33792]);
        assert_eq!(traversed_array_starts(23600, 64, true), [22528, 16896, 11264]);
        assert_eq!(array_start_index(-1, 64), -5632);
        assert_eq!(array_start_index(100, 0), 0);
        assert_eq!(traversed_array_starts(100, 0, true), [0, 0, 0]);
    }

    #[cfg(feature = "solana")]
    #[test]
    fn adaptive_fee_rejected_and_swap_v2_builds() {
        use solana_sdk::pubkey::Pubkey;

        let pool = Pubkey::new_unique();
        let payer = Pubkey::new_unique();
        let ma = Pubkey::new_unique();
        let mb = Pubkey::new_unique();
        let mut pdata = vec![0u8; off::POOL_LEN];
        pdata[off::TICK_SPACING..off::TICK_SPACING + 2].copy_from_slice(&64u16.to_le_bytes());
        pdata[off::FEE_TIER_INDEX_SEED..off::FEE_TIER_INDEX_SEED + 2]
            .copy_from_slice(&128u16.to_le_bytes());
        pdata[off::MINT_A..off::MINT_A + 32].copy_from_slice(ma.as_ref());
        pdata[off::MINT_B..off::MINT_B + 32].copy_from_slice(mb.as_ref());
        assert!(real::swap_ix(&pool, &pdata, &payer, &ma, &mb, &payer, &payer, 1000, 1).is_err());

        pdata[off::FEE_TIER_INDEX_SEED..off::FEE_TIER_INDEX_SEED + 2]
            .copy_from_slice(&64u16.to_le_bytes());
        let tok = solana_sdk::pubkey::Pubkey::new_unique();
        let ix2 = real::swap_v2_ix(&pool, &pdata, &payer, &ma, &mb, &payer, &payer, 1000, 1, &tok, &tok)
            .expect("swap_v2_ix must build when non-adaptive");
        assert_eq!(ix2.data[..8], SWAP_V2_DISC);
        assert_eq!(ix2.accounts.len(), 15);
        assert_eq!(ix2.accounts[2].pubkey.to_string(), MEMO_PROGRAM);
        assert!(ix2.accounts[14].is_writable, "swap_v2 oracle PDA must be writable");

        // Explicit 1-array and 2-array deduplication repeat the last start index across remaining slots.
        let ta_0 = real::tick_array_pda(&pool, 22_528);
        let ta_1 = real::tick_array_pda(&pool, 28_160);
        let ix_1 = real::swap_v2_ix_with_tick_arrays(
            &pool,
            &pdata,
            &payer,
            &ma,
            &mb,
            &payer,
            &payer,
            1000,
            1,
            &tok,
            &tok,
            &[22_528],
        )
        .expect("1-array explicit starts");
        assert_eq!(ix_1.accounts[11].pubkey, ta_0);
        assert_eq!(ix_1.accounts[12].pubkey, ta_0);
        assert_eq!(ix_1.accounts[13].pubkey, ta_0);

        let ix_2 = real::swap_v2_ix_with_tick_arrays(
            &pool,
            &pdata,
            &payer,
            &ma,
            &mb,
            &payer,
            &payer,
            1000,
            1,
            &tok,
            &tok,
            &[22_528, 28_160],
        )
        .expect("2-array explicit starts");
        assert_eq!(ix_2.accounts[11].pubkey, ta_0);
        assert_eq!(ix_2.accounts[12].pubkey, ta_1);
        assert_eq!(ix_2.accounts[13].pubkey, ta_1);

        assert!(
            real::swap_v2_ix_with_tick_arrays(
                &pool,
                &pdata,
                &payer,
                &ma,
                &mb,
                &payer,
                &payer,
                1000,
                1,
                &tok,
                &tok,
                &[],
            )
            .is_err(),
            "empty explicit_starts must fail closed"
        );
        assert!(
            real::swap_v2_ix_with_tick_arrays(
                &pool,
                &pdata,
                &payer,
                &ma,
                &mb,
                &payer,
                &payer,
                1000,
                1,
                &tok,
                &tok,
                &[0, 5_632, 11_264, 16_896],
            )
            .is_err(),
            "explicit_starts len > 3 must fail closed instead of silently truncating"
        );
    }
}
