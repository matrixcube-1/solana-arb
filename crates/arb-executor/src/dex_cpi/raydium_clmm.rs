//! Raydium CLMM — `swap` (9 contas fixas + bitmap_ext + 3 tick arrays = 13 contas).
//!
//! Offsets espelham `arb_quote_exact::raydium_clmm::off` (provados a
//! 0 lamport contra swaps reais). PDAs conforme o programa CLMM:
//! tick array `["tick_array", pool, start.to_be_bytes()]` (i32 BE),
//! observation `["observation", pool]`, bitmap extension
//! `["pool_tick_array_bitmap_extension", pool]`.
//!
//! Direction: `zero_for_one` (input = token_0) empurra o preço para
//! baixo → tick arrays em start_indexes decrescentes.

pub const CLMM_PROGRAM: &str = "CAMMCzo5YL8w4VFF8KVHrK22GGUsp5VTaW7grrKgrWqK";
/// SPL Memo program — exigido na lista de contas do swap_v2 CLMM.
pub const MEMO_PROGRAM: &str = "MemoSq4gqABAXKb96qnH8TysNcWxMyWCqXgDLGmfcHr";
pub const TOKEN_2022_PROGRAM: &str = "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb";

/// sha256("global:swap")[0..8].
pub const SWAP_DISC: [u8; 8] = [0xf8, 0xc6, 0x9e, 0x91, 0xe1, 0x75, 0x87, 0xc8];
/// sha256("global:swap_v2")[0..8].
pub const SWAP_V2_DISC: [u8; 8] = [0x2b, 0x04, 0xed, 0x0b, 0x1a, 0xc9, 0x1e, 0x62];

/// Limites Q64.64 do CLMM (`tick_math::{MIN_SQRT_PRICE_X64+1, MAX_SQRT_PRICE_X64-1}`).
pub const MIN_SQRT_PRICE_X64: u128 = 4_295_048_017;
pub const MAX_SQRT_PRICE_X64: u128 = 79_226_673_521_066_979_257_578_248_090;

/// Ticks por tick-array CLMM.
pub const TICKS_PER_ARRAY: i32 = 60;

/// Metade do range do bitmap interno CLMM (`[-512, +511]` = 1024 bits).
pub const TICK_ARRAY_BITMAP_SIZE: i32 = 512;

/// Offsets PoolState (1544 bytes) — espelha `arb_quote_exact::raydium_clmm::off`.
pub mod off {
    pub const AMM_CONFIG: usize = 9;
    pub const MINT_0: usize = 73;
    pub const MINT_1: usize = 105;
    pub const VAULT_0: usize = 137;
    pub const VAULT_1: usize = 169;
    pub const OBSERVATION_KEY: usize = 201;
    pub const TICK_SPACING: usize = 235;
    pub const TICK_CURRENT: usize = 269;
    pub const TICK_ARRAY_BITMAP: usize = 904;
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

/// Instruction data for Raydium CLMM `swap_v2` (Token-2022 + Memo compatible).
pub fn swap_v2_data(
    amount: u64,
    other_amount_threshold: u64,
    sqrt_price_limit_x64: u128,
    is_base_input: bool,
) -> Vec<u8> {
    let mut data = Vec::with_capacity(41);
    data.extend_from_slice(&SWAP_V2_DISC);
    data.extend_from_slice(&amount.to_le_bytes());
    data.extend_from_slice(&other_amount_threshold.to_le_bytes());
    data.extend_from_slice(&sqrt_price_limit_x64.to_le_bytes());
    data.push(is_base_input as u8);
    data
}

/// Start_index do tick array que contém `tick` (múltiplos de 60*spacing).
/// Retorna `0` sem pânico caso `tick_spacing <= 0` (`swap_ix` rejeita com `Err`).
pub fn array_start_index(tick: i32, tick_spacing: i32) -> i32 {
    if tick_spacing <= 0 {
        return 0;
    }
    let stride = TICKS_PER_ARRAY * tick_spacing;
    tick.div_euclid(stride) * stride
}

/// Os 3 start_indexes contíguos na direção do swap (fallback quando bitmap vazio).
pub fn traversed_array_starts(
    tick_current: i32,
    tick_spacing: i32,
    zero_for_one: bool,
) -> [i32; 3] {
    if tick_spacing <= 0 {
        return [0, 0, 0];
    }
    let stride = TICKS_PER_ARRAY * tick_spacing;
    let first = array_start_index(tick_current, tick_spacing);
    let step = if zero_for_one { -stride } else { stride };
    [first, first + step, first + 2 * step]
}

/// Resolve até 3 `start_index` inicializados a partir do `tick_array_bitmap` interno
/// do `PoolState` (`off::TICK_ARRAY_BITMAP @ 904`, 16 × u64 LE = 1024 bits cobrindo
/// `compressed` em `0..1024`, onde `start_index = (compressed - 512) * 60 * tick_spacing`).
/// Preenche slots restantes com offsets contíguos caso menos de 3 bits estejam ativos.
pub fn resolve_array_starts_from_bitmap(
    pool_data: &[u8],
    tick_current: i32,
    tick_spacing: i32,
    zero_for_one: bool,
) -> [i32; 3] {
    if tick_spacing <= 0 {
        return [0, 0, 0];
    }
    let stride = TICKS_PER_ARRAY * tick_spacing;
    let step = if zero_for_one { -stride } else { stride };

    let Some(bm_bytes) = pool_data.get(off::TICK_ARRAY_BITMAP..off::TICK_ARRAY_BITMAP + 128) else {
        return traversed_array_starts(tick_current, tick_spacing, zero_for_one);
    };

    let mut bitmap = [0u64; 16];
    for (i, word) in bitmap.iter_mut().enumerate() {
        let o = i * 8;
        *word = u64::from_le_bytes([
            bm_bytes[o],
            bm_bytes[o + 1],
            bm_bytes[o + 2],
            bm_bytes[o + 3],
            bm_bytes[o + 4],
            bm_bytes[o + 5],
            bm_bytes[o + 6],
            bm_bytes[o + 7],
        ]);
    }

    let is_set = |compressed: i32| -> bool {
        if !(0..1024).contains(&compressed) {
            return false;
        }
        let bit_pos = compressed as usize;
        ((bitmap[bit_pos / 64] >> (bit_pos % 64)) & 1) != 0
    };

    let start_compressed = tick_current.div_euclid(stride) + TICK_ARRAY_BITMAP_SIZE;
    let mut resolved = Vec::with_capacity(3);

    if (0..1024).contains(&start_compressed) {
        if zero_for_one {
            let mut c = start_compressed;
            while c >= 0 && resolved.len() < 3 {
                if is_set(c) {
                    resolved.push((c - TICK_ARRAY_BITMAP_SIZE) * stride);
                }
                c -= 1;
            }
        } else {
            let mut c = start_compressed;
            while c < 1024 && resolved.len() < 3 {
                if is_set(c) {
                    resolved.push((c - TICK_ARRAY_BITMAP_SIZE) * stride);
                }
                c += 1;
            }
        }
    }

    if resolved.is_empty() {
        return traversed_array_starts(tick_current, tick_spacing, zero_for_one);
    }
    while resolved.len() < 3 {
        let next = resolved[resolved.len() - 1] + step;
        resolved.push(next);
    }
    [resolved[0], resolved[1], resolved[2]]
}

/// Byte offset of `positive_tick_array_bitmap` inside `TickArrayBitmapExtension` (1832 B).
pub const EXT_POSITIVE_BITMAP_OFF: usize = 40;
/// Byte offset of `negative_tick_array_bitmap` inside `TickArrayBitmapExtension` (1832 B).
pub const EXT_NEGATIVE_BITMAP_OFF: usize = 936;
/// Minimum valid account length of `TickArrayBitmapExtension`.
pub const EXT_BITMAP_ACCOUNT_LEN: usize = 1832;
/// Maximum array slot covered per extension side (`14 * 512` slots beyond `±512`).
const EXT_SEGMENTS: i32 = 14;
const MAX_EXT_SLOT_INCL: i32 = 512 + EXT_SEGMENTS * TICK_ARRAY_BITMAP_SIZE - 1; // 7679
const MIN_EXT_SLOT_INCL: i32 = -(512 + EXT_SEGMENTS * TICK_ARRAY_BITMAP_SIZE); // -7680

#[inline]
fn read_u64_le(bytes: &[u8], off: usize) -> Option<u64> {
    let slice = bytes.get(off..off + 8)?;
    Some(u64::from_le_bytes([
        slice[0], slice[1], slice[2], slice[3], slice[4], slice[5], slice[6], slice[7],
    ]))
}

/// Resolve estritamente os `1..=3` `start_index` inicializados a partir do `tick_array_bitmap`
/// interno do `PoolState`, **sem** preencher slots restantes com `TickArray`s não
/// inicializados (evita `AccountNotInitialized` `0xbc4` em pools com 1 ou 2 ranges).
pub fn resolve_initialized_array_starts_from_bitmap(
    pool_data: &[u8],
    tick_current: i32,
    tick_spacing: i32,
    zero_for_one: bool,
) -> Vec<i32> {
    resolve_initialized_array_starts_with_ext(
        pool_data,
        None,
        tick_current,
        tick_spacing,
        zero_for_one,
    )
}

/// Resolve até 3 `start_index` inicializados varrendo o `tick_array_bitmap` interno
/// (`[-512..512) * stride`) e, quando fornecido, a conta `TickArrayBitmapExtension`
/// (`@40..936` positive `512..7680`, `@936..1832` negative `-7680..-512`).
pub fn resolve_initialized_array_starts_with_ext(
    pool_data: &[u8],
    bitmap_ext_data: Option<&[u8]>,
    tick_current: i32,
    tick_spacing: i32,
    zero_for_one: bool,
) -> Vec<i32> {
    resolve_initialized_array_starts_with_ext_max(
        pool_data,
        bitmap_ext_data,
        tick_current,
        tick_spacing,
        zero_for_one,
        3,
    )
}

pub fn resolve_initialized_array_starts_with_ext_max(
    pool_data: &[u8],
    ext: Option<&[u8]>,
    tick_current: i32,
    tick_spacing: i32,
    zero_for_one: bool,
    max_count: usize,
) -> Vec<i32> {
    let cap = max_count.clamp(1, 8);
    if tick_spacing <= 0 || pool_data.len() < off::TICK_ARRAY_BITMAP + 128 {
        return Vec::new();
    }
    let stride = TICKS_PER_ARRAY * tick_spacing;
    if stride <= 0 {
        return Vec::new();
    }
    let mut default_bm = [0u64; 16];
    for (i, slot) in default_bm.iter_mut().enumerate() {
        let byte_off = off::TICK_ARRAY_BITMAP + i * 8;
        *slot = read_u64_le(pool_data, byte_off).unwrap_or(0);
    }
    let ext_valid = ext.filter(|b| b.len() >= EXT_BITMAP_ACCOUNT_LEN);
    let is_slot_set = |slot_idx: i32| -> bool {
        if (-TICK_ARRAY_BITMAP_SIZE..TICK_ARRAY_BITMAP_SIZE).contains(&slot_idx) {
            let bit_pos = (slot_idx + TICK_ARRAY_BITMAP_SIZE) as usize;
            ((default_bm[bit_pos / 64] >> (bit_pos % 64)) & 1) != 0
        } else {
            let Some(ext_bytes) = ext_valid else {
                return false;
            };
            if !(MIN_EXT_SLOT_INCL..=MAX_EXT_SLOT_INCL).contains(&slot_idx) {
                return false;
            }
            if slot_idx >= TICK_ARRAY_BITMAP_SIZE {
                let rel = (slot_idx - TICK_ARRAY_BITMAP_SIZE) as usize;
                let seg = rel / 512;
                let bit = rel % 512;
                if seg >= 14 {
                    return false;
                }
                let byte_off = EXT_POSITIVE_BITMAP_OFF + seg * 64 + (bit / 64) * 8;
                read_u64_le(ext_bytes, byte_off)
                    .map(|w| ((w >> (bit % 64)) & 1) != 0)
                    .unwrap_or(false)
            } else {
                let dist = (-TICK_ARRAY_BITMAP_SIZE - 1 - slot_idx) as usize;
                let seg = dist / 512;
                let rem = dist % 512;
                if seg >= 14 {
                    return false;
                }
                let bit = 511 - rem;
                let byte_off = EXT_NEGATIVE_BITMAP_OFF + seg * 64 + (bit / 64) * 8;
                read_u64_le(ext_bytes, byte_off)
                    .map(|w| ((w >> (bit % 64)) & 1) != 0)
                    .unwrap_or(false)
            }
        }
    };
    let (min_slot, max_slot) = if ext_valid.is_some() {
        (MIN_EXT_SLOT_INCL, MAX_EXT_SLOT_INCL)
    } else {
        (-TICK_ARRAY_BITMAP_SIZE, TICK_ARRAY_BITMAP_SIZE - 1)
    };
    let max_tick_slot = (443_636i32.div_euclid(stride) + 1).max(0);
    let min_search = min_slot.max(-max_tick_slot);
    let max_search = max_slot.min(max_tick_slot);
    let start_slot = tick_current.div_euclid(stride);
    let mut resolved = Vec::with_capacity(cap);
    if zero_for_one {
        let mut s = start_slot.min(max_search);
        while s >= min_search && resolved.len() < cap {
            if is_slot_set(s) {
                resolved.push(s * stride);
            }
            s -= 1;
        }
    } else {
        let mut s = start_slot.max(min_search);
        while s <= max_search && resolved.len() < cap {
            if is_slot_set(s) {
                resolved.push(s * stride);
            }
            s += 1;
        }
    }
    resolved
}

#[cfg(feature = "solana")]
pub mod real {
    use super::*;
    use crate::dex_cpi::{read_pubkey_bytes, DexCpiError};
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

    /// PDA `["tick_array", pool, start_index.to_be_bytes()]` — i32 big-endian (memoized).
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
        const PROG: Pubkey = Pubkey::from_str_const(CLMM_PROGRAM);
        let derived = Pubkey::find_program_address(
            &[b"tick_array", pool.as_ref(), &start_index.to_be_bytes()],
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

    /// For legacy PDA comparison tests ONLY — never pass to CLMM swap instructions;
    /// read `PoolState[201..233]` (`off::OBSERVATION_KEY`) directly instead.
    pub fn observation_pda(pool: &Pubkey) -> Pubkey {
        const PROG: Pubkey = Pubkey::from_str_const(CLMM_PROGRAM);
        Pubkey::find_program_address(&[b"observation", pool.as_ref()], &PROG).0
    }

    /// PDA `["pool_tick_array_bitmap_extension", pool]` (memoized).
    pub fn bitmap_extension_pda(pool: &Pubkey) -> Pubkey {
        use std::collections::HashMap;
        use std::sync::{OnceLock, RwLock};
        static CACHE: OnceLock<RwLock<HashMap<Pubkey, Pubkey>>> = OnceLock::new();
        let lock = CACHE.get_or_init(|| RwLock::new(HashMap::new()));
        if let Ok(r) = lock.read() {
            if let Some(&pk) = r.get(pool) {
                return pk;
            }
        }
        const PROG: Pubkey = Pubkey::from_str_const(CLMM_PROGRAM);
        let derived = Pubkey::find_program_address(
            &[b"pool_tick_array_bitmap_extension", pool.as_ref()],
            &PROG,
        )
        .0;
        if let Ok(mut w) = lock.write() {
            if w.len() >= 8_192 {
                w.clear();
            }
            w.insert(*pool, derived);
        }
        derived
    }

    /// Monta a `Instruction` de `swap` CLMM.
    pub fn swap_ix(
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
                "clmm swap amount_in=0 on pool {pool}"
            )));
        }
        if pool_data.len() < off::POOL_LEN {
            return Err(DexCpiError::InvalidPoolData(format!(
                "clmm PoolState len {} < {}",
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

        let mint_0 = pk_at(pool_data, off::MINT_0)?;
        let mint_1 = pk_at(pool_data, off::MINT_1)?;
        let zero_for_one = if input_mint == &mint_0 && output_mint == &mint_1 {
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

        let tick_spacing_u16 = u16_at(pool_data, off::TICK_SPACING)?;
        if tick_spacing_u16 == 0 {
            return Err(DexCpiError::InvalidPoolData(format!(
                "clmm tick_spacing == 0 on pool {pool}"
            )));
        }
        let tick_spacing = i32::from(tick_spacing_u16);
        let tick_current = i32_at(pool_data, off::TICK_CURRENT)?;

        let (in_vault, out_vault) = if zero_for_one {
            (pk_at(pool_data, off::VAULT_0)?, pk_at(pool_data, off::VAULT_1)?)
        } else {
            (pk_at(pool_data, off::VAULT_1)?, pk_at(pool_data, off::VAULT_0)?)
        };

        let observation_key = pk_at(pool_data, off::OBSERVATION_KEY)?;
        if observation_key == Pubkey::default() {
            return Err(DexCpiError::InvalidPoolData(format!(
                "clmm observation_key is zero on pool {pool}"
            )));
        }

        let starts =
            resolve_array_starts_from_bitmap(pool_data, tick_current, tick_spacing, zero_for_one);
        // Passing `sqrt_price_limit_x64 = 0` matches `arb-quote-exact` (Raydium CLMM maps 0 to
        // MIN+1/MAX-1 AND enforces `amount_remaining == 0`, blocking partial fills).
        let sqrt_price_limit = 0u128;
        let token_program = parse_pk("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA")?;

        let mut accounts = vec![
            AccountMeta::new_readonly(*payer, true),
            AccountMeta::new_readonly(pk_at(pool_data, off::AMM_CONFIG)?, false),
            AccountMeta::new(*pool, false),
            AccountMeta::new(*input_ata, false),
            AccountMeta::new(*output_ata, false),
            AccountMeta::new(in_vault, false),
            AccountMeta::new(out_vault, false),
            AccountMeta::new(observation_key, false),
            AccountMeta::new_readonly(token_program, false),
        ];
        let mut remaining = vec![
            AccountMeta::new(tick_array_pda(pool, starts[0]), false),
            AccountMeta::new_readonly(bitmap_extension_pda(pool), false),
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

    /// Monta `swap` CLMM incluindo apenas `TickArray`s inicializados e omitindo
    /// `TickArrayBitmapExtension` quando `bitmap_ext.is_none()` (evita `AccountNotInitialized`
    /// `0xbc4` em pools sem PDA de extensão ou com menos de 3 `TickArray`s inicializados).
    #[allow(clippy::too_many_arguments)]
    pub fn swap_ix_bounded(
        pool: &Pubkey,
        pool_data: &[u8],
        payer: &Pubkey,
        input_mint: &Pubkey,
        output_mint: &Pubkey,
        input_ata: &Pubkey,
        output_ata: &Pubkey,
        amount_in: u64,
        minimum_amount_out: u64,
        bitmap_ext: Option<Pubkey>,
    ) -> Result<Instruction, DexCpiError> {
        swap_ix_with_ext_data(
            pool,
            pool_data,
            payer,
            input_mint,
            output_mint,
            input_ata,
            output_ata,
            amount_in,
            minimum_amount_out,
            bitmap_ext,
            None,
        )
    }

    /// Monta `swap` CLMM com `TickArrayBitmapExtension` carregada para resolução exata
    /// de arrays inicializados fora do bitmap padrão `[-512..512)`.
    #[allow(clippy::too_many_arguments)]
    pub fn swap_ix_with_ext_data(
        pool: &Pubkey,
        pool_data: &[u8],
        payer: &Pubkey,
        input_mint: &Pubkey,
        output_mint: &Pubkey,
        input_ata: &Pubkey,
        output_ata: &Pubkey,
        amount_in: u64,
        minimum_amount_out: u64,
        bitmap_ext: Option<Pubkey>,
        bitmap_ext_data: Option<&[u8]>,
    ) -> Result<Instruction, DexCpiError> {
        if amount_in == 0 {
            return Err(DexCpiError::InvalidPoolData(format!(
                "clmm swap amount_in=0 on pool {pool}"
            )));
        }
        if pool_data.len() < off::POOL_LEN {
            return Err(DexCpiError::InvalidPoolData(format!(
                "clmm PoolState len {} < {}",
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

        let mint_0 = pk_at(pool_data, off::MINT_0)?;
        let mint_1 = pk_at(pool_data, off::MINT_1)?;
        let zero_for_one = if input_mint == &mint_0 && output_mint == &mint_1 {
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

        let tick_spacing_u16 = u16_at(pool_data, off::TICK_SPACING)?;
        if tick_spacing_u16 == 0 {
            return Err(DexCpiError::InvalidPoolData(format!(
                "clmm tick_spacing == 0 on pool {pool}"
            )));
        }
        let tick_spacing = i32::from(tick_spacing_u16);
        let tick_current = i32_at(pool_data, off::TICK_CURRENT)?;
        let stride = TICKS_PER_ARRAY * tick_spacing;
        let (in_vault, out_vault) = if zero_for_one {
            (pk_at(pool_data, off::VAULT_0)?, pk_at(pool_data, off::VAULT_1)?)
        } else {
            (pk_at(pool_data, off::VAULT_1)?, pk_at(pool_data, off::VAULT_0)?)
        };

        let mut starts: Vec<i32> = resolve_initialized_array_starts_with_ext_max(
            pool_data,
            bitmap_ext_data,
            tick_current,
            tick_spacing,
            zero_for_one,
            6,
        )
        .into_iter()
        .collect();
        if starts.is_empty()
            && bitmap_ext.is_some()
            && bitmap_ext_data.is_none()
            && !(0..1024).contains(&(tick_current.div_euclid(stride) + TICK_ARRAY_BITMAP_SIZE))
        {
            starts.push(array_start_index(tick_current, tick_spacing));
        }
        if starts.is_empty() {
            return Err(DexCpiError::InvalidPoolData(format!(
                "clmm pool {pool} has zero initialized tick arrays in direction zero_for_one={zero_for_one}"
            )));
        }

        let observation_key = pk_at(pool_data, off::OBSERVATION_KEY)?;
        if observation_key == Pubkey::default() {
            return Err(DexCpiError::InvalidPoolData(format!(
                "clmm observation_key is zero on pool {pool}"
            )));
        }

        let sqrt_price_limit = 0u128;
        let token_program = parse_pk("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA")?;

        let mut accounts = vec![
            AccountMeta::new_readonly(*payer, true),
            AccountMeta::new_readonly(pk_at(pool_data, off::AMM_CONFIG)?, false),
            AccountMeta::new(*pool, false),
            AccountMeta::new(*input_ata, false),
            AccountMeta::new(*output_ata, false),
            AccountMeta::new(in_vault, false),
            AccountMeta::new(out_vault, false),
            AccountMeta::new(observation_key, false),
            AccountMeta::new_readonly(token_program, false),
            AccountMeta::new(tick_array_pda(pool, starts[0]), false),
        ];
        if let Some(ext) = bitmap_ext {
            accounts.push(AccountMeta::new_readonly(ext, false));
        }
        for s in &starts[1..] {
            accounts.push(AccountMeta::new(tick_array_pda(pool, *s), false));
        }

        Ok(Instruction {
            program_id: parse_pk(CLMM_PROGRAM)?,
            accounts,
            data: swap_data(amount_in, minimum_amount_out, sqrt_price_limit, true),
        })
    }

    /// Monta `swap` CLMM usando os `start_tick_index` exatos percorridos pelo quoter (+ margem hidratada).
    #[allow(clippy::too_many_arguments)]
    pub fn swap_ix_with_tick_arrays(
        pool: &Pubkey,
        pool_data: &[u8],
        payer: &Pubkey,
        input_mint: &Pubkey,
        output_mint: &Pubkey,
        input_ata: &Pubkey,
        output_ata: &Pubkey,
        amount_in: u64,
        minimum_amount_out: u64,
        bitmap_ext: Option<Pubkey>,
        bitmap_ext_data: Option<&[u8]>,
        explicit_starts: &[i32],
    ) -> Result<Instruction, DexCpiError> {
        if explicit_starts.is_empty() {
            return swap_ix_with_ext_data(
                pool,
                pool_data,
                payer,
                input_mint,
                output_mint,
                input_ata,
                output_ata,
                amount_in,
                minimum_amount_out,
                bitmap_ext,
                bitmap_ext_data,
            );
        }
        let mut ix = swap_ix_with_ext_data(
            pool,
            pool_data,
            payer,
            input_mint,
            output_mint,
            input_ata,
            output_ata,
            amount_in,
            minimum_amount_out,
            bitmap_ext,
            bitmap_ext_data,
        )?;
        // Layout of `swap` v1 accounts: 9 fixed accounts, `[9] = starts[0]`, optional `[10] = bitmap_ext`, then `starts[1..]`.
        ix.accounts.truncate(9);
        ix.accounts
            .push(AccountMeta::new(tick_array_pda(pool, explicit_starts[0]), false));
        if let Some(ext) = bitmap_ext {
            ix.accounts.push(AccountMeta::new_readonly(ext, false));
        }
        for &s in explicit_starts.iter().skip(1).take(5) {
            ix.accounts
                .push(AccountMeta::new(tick_array_pda(pool, s), false));
        }
        Ok(ix)
    }

    /// Monta `swap_v2` CLMM (13 contas fixas + bitmap_ext opcional + tick_arrays inicializados)
    /// para suporte completo a Token-2022 e pools SPL padrão.
    #[allow(clippy::too_many_arguments)]
    pub fn swap_v2_ix_bounded(
        pool: &Pubkey,
        pool_data: &[u8],
        payer: &Pubkey,
        input_mint: &Pubkey,
        output_mint: &Pubkey,
        input_ata: &Pubkey,
        output_ata: &Pubkey,
        amount_in: u64,
        minimum_amount_out: u64,
        bitmap_ext: Option<Pubkey>,
    ) -> Result<Instruction, DexCpiError> {
        swap_v2_ix_with_ext_data(
            pool,
            pool_data,
            payer,
            input_mint,
            output_mint,
            input_ata,
            output_ata,
            amount_in,
            minimum_amount_out,
            bitmap_ext,
            None,
        )
    }

    /// Monta `swap_v2` CLMM com bytes de `TickArrayBitmapExtension` opcionais para pools
    /// cujo range ativo reside na tabela de extensão (`@40..1832`).
    #[allow(clippy::too_many_arguments)]
    pub fn swap_v2_ix_with_ext_data(
        pool: &Pubkey,
        pool_data: &[u8],
        payer: &Pubkey,
        input_mint: &Pubkey,
        output_mint: &Pubkey,
        input_ata: &Pubkey,
        output_ata: &Pubkey,
        amount_in: u64,
        minimum_amount_out: u64,
        bitmap_ext: Option<Pubkey>,
        bitmap_ext_data: Option<&[u8]>,
    ) -> Result<Instruction, DexCpiError> {
        if amount_in == 0 {
            return Err(DexCpiError::InvalidPoolData(format!(
                "clmm swap_v2 amount_in=0 on pool {pool}"
            )));
        }
        if pool_data.len() < off::POOL_LEN {
            return Err(DexCpiError::InvalidPoolData(format!(
                "clmm PoolState len {} < {}",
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

        let mint_0 = pk_at(pool_data, off::MINT_0)?;
        let mint_1 = pk_at(pool_data, off::MINT_1)?;
        let zero_for_one = if input_mint == &mint_0 && output_mint == &mint_1 {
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

        let tick_spacing_u16 = u16_at(pool_data, off::TICK_SPACING)?;
        if tick_spacing_u16 == 0 {
            return Err(DexCpiError::InvalidPoolData(format!(
                "clmm tick_spacing == 0 on pool {pool}"
            )));
        }
        let tick_spacing = i32::from(tick_spacing_u16);
        let tick_current = i32_at(pool_data, off::TICK_CURRENT)?;
        let stride = TICKS_PER_ARRAY * tick_spacing;
        let (in_vault, out_vault) = if zero_for_one {
            (pk_at(pool_data, off::VAULT_0)?, pk_at(pool_data, off::VAULT_1)?)
        } else {
            (pk_at(pool_data, off::VAULT_1)?, pk_at(pool_data, off::VAULT_0)?)
        };

        let mut starts: Vec<i32> = resolve_initialized_array_starts_with_ext_max(
            pool_data,
            bitmap_ext_data,
            tick_current,
            tick_spacing,
            zero_for_one,
            6,
        )
        .into_iter()
        .collect();
        if starts.is_empty()
            && bitmap_ext.is_some()
            && bitmap_ext_data.is_none()
            && !(0..1024).contains(&(tick_current.div_euclid(stride) + TICK_ARRAY_BITMAP_SIZE))
        {
            starts.push(array_start_index(tick_current, tick_spacing));
        }
        if starts.is_empty() {
            return Err(DexCpiError::InvalidPoolData(format!(
                "clmm pool {pool} has zero initialized tick arrays in direction zero_for_one={zero_for_one}"
            )));
        }

        let observation_key = pk_at(pool_data, off::OBSERVATION_KEY)?;
        if observation_key == Pubkey::default() {
            return Err(DexCpiError::InvalidPoolData(format!(
                "clmm observation_key is zero on pool {pool}"
            )));
        }

        let mut accounts = vec![
            AccountMeta::new_readonly(*payer, true),
            AccountMeta::new_readonly(pk_at(pool_data, off::AMM_CONFIG)?, false),
            AccountMeta::new(*pool, false),
            AccountMeta::new(*input_ata, false),
            AccountMeta::new(*output_ata, false),
            AccountMeta::new(in_vault, false),
            AccountMeta::new(out_vault, false),
            AccountMeta::new(observation_key, false),
            AccountMeta::new_readonly(parse_pk("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA")?, false),
            AccountMeta::new_readonly(parse_pk(TOKEN_2022_PROGRAM)?, false),
            AccountMeta::new_readonly(parse_pk(MEMO_PROGRAM)?, false),
            AccountMeta::new_readonly(*input_mint, false),
            AccountMeta::new_readonly(*output_mint, false),
        ];
        if let Some(ext) = bitmap_ext {
            accounts.push(AccountMeta::new_readonly(ext, false));
        }
        for s in starts {
            accounts.push(AccountMeta::new(tick_array_pda(pool, s), false));
        }

        Ok(Instruction {
            program_id: parse_pk(CLMM_PROGRAM)?,
            accounts,
            data: swap_v2_data(amount_in, minimum_amount_out, 0u128, true),
        })
    }

    /// Monta `swap_v2` CLMM usando os `start_tick_index` exatos percorridos pelo quoter (+ margem hidratada).
    #[allow(clippy::too_many_arguments)]
    pub fn swap_v2_ix_with_tick_arrays(
        pool: &Pubkey,
        pool_data: &[u8],
        payer: &Pubkey,
        input_mint: &Pubkey,
        output_mint: &Pubkey,
        input_ata: &Pubkey,
        output_ata: &Pubkey,
        amount_in: u64,
        minimum_amount_out: u64,
        bitmap_ext: Option<Pubkey>,
        bitmap_ext_data: Option<&[u8]>,
        explicit_starts: &[i32],
    ) -> Result<Instruction, DexCpiError> {
        if explicit_starts.is_empty() {
            return swap_v2_ix_with_ext_data(
                pool,
                pool_data,
                payer,
                input_mint,
                output_mint,
                input_ata,
                output_ata,
                amount_in,
                minimum_amount_out,
                bitmap_ext,
                bitmap_ext_data,
            );
        }
        let mut ix = swap_v2_ix_with_ext_data(
            pool,
            pool_data,
            payer,
            input_mint,
            output_mint,
            input_ata,
            output_ata,
            amount_in,
            minimum_amount_out,
            bitmap_ext,
            bitmap_ext_data,
        )?;
        // Layout of `swap_v2` accounts: 13 fixed accounts, optional `bitmap_ext`, then `tick_arrays[0..]`.
        ix.accounts.truncate(13);
        if let Some(ext) = bitmap_ext {
            ix.accounts.push(AccountMeta::new_readonly(ext, false));
        }
        for &s in explicit_starts.iter().take(6) {
            ix.accounts
                .push(AccountMeta::new(tick_array_pda(pool, s), false));
        }
        Ok(ix)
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
        assert_eq!(d[40], 1);
    }

    #[test]
    fn array_starts_direction() {
        assert_eq!(array_start_index(-24025, 60), -25200);
        assert_eq!(
            traversed_array_starts(-24025, 60, true),
            [-25200, -28800, -32400]
        );
        assert_eq!(
            traversed_array_starts(-24025, 60, false),
            [-25200, -21600, -18000]
        );
        // Zero spacing must never panic
        assert_eq!(array_start_index(100, 0), 0);
        assert_eq!(traversed_array_starts(100, 0, true), [0, 0, 0]);
    }

    #[test]
    fn clmm_bitmap_skips_uninitialized_arrays() {
        let mut pool_data = vec![0u8; off::POOL_LEN];
        let set_bit = |buf: &mut [u8], start_idx: i32, spacing: i32| {
            let stride = TICKS_PER_ARRAY * spacing;
            let c = (start_idx / stride + TICK_ARRAY_BITMAP_SIZE) as usize;
            let word_off = off::TICK_ARRAY_BITMAP + (c / 64) * 8;
            let mut w = u64::from_le_bytes(buf[word_off..word_off + 8].try_into().unwrap());
            w |= 1u64 << (c % 64);
            buf[word_off..word_off + 8].copy_from_slice(&w.to_le_bytes());
        };
        set_bit(&mut pool_data, -25200, 60);
        set_bit(&mut pool_data, -32400, 60); // skips -28800
        set_bit(&mut pool_data, -39600, 60); // skips -36000
        assert_eq!(
            resolve_array_starts_from_bitmap(&pool_data, -24025, 60, true),
            [-25200, -32400, -39600]
        );
    }

    #[cfg(feature = "solana")]
    #[test]
    fn swap_ix_reads_explicit_observation_key_not_pda() {
        use solana_sdk::pubkey::Pubkey;

        let pool = Pubkey::new_unique();
        let payer = Pubkey::new_unique();
        let m0 = Pubkey::new_unique();
        let m1 = Pubkey::new_unique();
        let explicit_obs = Pubkey::new_unique();
        assert_ne!(explicit_obs, real::observation_pda(&pool));

        let mut pdata = vec![0u8; off::POOL_LEN];
        pdata[off::AMM_CONFIG..off::AMM_CONFIG + 32].copy_from_slice(Pubkey::new_unique().as_ref());
        pdata[off::MINT_0..off::MINT_0 + 32].copy_from_slice(m0.as_ref());
        pdata[off::MINT_1..off::MINT_1 + 32].copy_from_slice(m1.as_ref());
        pdata[off::VAULT_0..off::VAULT_0 + 32].copy_from_slice(Pubkey::new_unique().as_ref());
        pdata[off::VAULT_1..off::VAULT_1 + 32].copy_from_slice(Pubkey::new_unique().as_ref());
        pdata[off::OBSERVATION_KEY..off::OBSERVATION_KEY + 32]
            .copy_from_slice(explicit_obs.as_ref());
        pdata[off::TICK_SPACING..off::TICK_SPACING + 2].copy_from_slice(&1u16.to_le_bytes());
        let word8_off = off::TICK_ARRAY_BITMAP + 8 * 8;
        pdata[word8_off..word8_off + 8].copy_from_slice(&1u64.to_le_bytes());

        let ata_in = Pubkey::new_unique();
        let ata_out = Pubkey::new_unique();
        let ix1 = real::swap_ix_bounded(&pool, &pdata, &payer, &m0, &m1, &ata_in, &ata_out, 1_000, 1, None)
            .expect("swap_ix_bounded must read observation_key");
        assert_eq!(ix1.accounts[7].pubkey, explicit_obs);
        assert!(ix1.accounts[7].is_writable);

        let ext = real::bitmap_extension_pda(&pool);
        let ix2 = real::swap_v2_ix_bounded(&pool, &pdata, &payer, &m0, &m1, &ata_in, &ata_out, 1_000, 1, Some(ext))
            .expect("swap_v2_ix_bounded must compile");
        assert_eq!(ix2.data[..8], SWAP_V2_DISC);
        assert_eq!(ix2.accounts[7].pubkey, explicit_obs);
        assert_eq!(ix2.accounts[9].pubkey.to_string(), TOKEN_2022_PROGRAM);
        assert_eq!(ix2.accounts[10].pubkey.to_string(), MEMO_PROGRAM);
        assert_eq!(ix2.accounts[13].pubkey, ext);
    }

    #[test]
    fn clmm_extension_bitmap_resolves_positive_and_negative_bounds() {
        let pool_data = vec![0u8; off::POOL_LEN];
        let mut ext_data = vec![0u8; EXT_BITMAP_ACCOUNT_LEN];
        let spacing = 1i32;
        let stride = TICKS_PER_ARRAY * spacing; // 60 (1025 * 60 = 61,500 << 443,636)

        let set_ext_bit = |buf: &mut [u8], slot: i32| {
            if slot >= TICK_ARRAY_BITMAP_SIZE {
                let rel = slot - TICK_ARRAY_BITMAP_SIZE;
                let seg = (rel / TICK_ARRAY_BITMAP_SIZE) as usize;
                let bit = (rel % TICK_ARRAY_BITMAP_SIZE) as usize;
                let byte_off = EXT_POSITIVE_BITMAP_OFF + seg * 64 + (bit / 64) * 8;
                let mut w = u64::from_le_bytes(buf[byte_off..byte_off + 8].try_into().unwrap());
                w |= 1u64 << (bit % 64);
                buf[byte_off..byte_off + 8].copy_from_slice(&w.to_le_bytes());
            } else {
                let seg = (-slot - 1) / TICK_ARRAY_BITMAP_SIZE - 1;
                let bit = (slot + (seg + 2) * TICK_ARRAY_BITMAP_SIZE) as usize;
                let byte_off = EXT_NEGATIVE_BITMAP_OFF + (seg as usize) * 64 + (bit / 64) * 8;
                let mut w = u64::from_le_bytes(buf[byte_off..byte_off + 8].try_into().unwrap());
                w |= 1u64 << (bit % 64);
                buf[byte_off..byte_off + 8].copy_from_slice(&w.to_le_bytes());
            }
        };

        set_ext_bit(&mut ext_data, 512);
        set_ext_bit(&mut ext_data, 1024);
        set_ext_bit(&mut ext_data, -513);
        set_ext_bit(&mut ext_data, -1024);
        set_ext_bit(&mut ext_data, -1025);

        let pos = resolve_initialized_array_starts_with_ext(
            &pool_data,
            Some(&ext_data),
            511 * stride,
            spacing,
            false,
        );
        assert_eq!(pos, vec![512 * stride, 1024 * stride]);

        let neg = resolve_initialized_array_starts_with_ext(
            &pool_data,
            Some(&ext_data),
            -512 * stride,
            spacing,
            true,
        );
        assert_eq!(neg, vec![-513 * stride, -1024 * stride, -1025 * stride]);
    }

    #[test]
    fn v36_resolve_up_to_six_tick_arrays_across_default_and_ext() {
        let spacing = 1i32;
        let stride = TICKS_PER_ARRAY * spacing;
        let mut pool_data = vec![0u8; 1544];
        let mut ext_data = vec![0u8; EXT_BITMAP_ACCOUNT_LEN];

        let set_default_bit = |data: &mut [u8], slot: i32| {
            let bit_pos = (slot + TICK_ARRAY_BITMAP_SIZE) as usize;
            let byte_off = off::TICK_ARRAY_BITMAP + (bit_pos / 64) * 8;
            let mut w = read_u64_le(data, byte_off).unwrap();
            w |= 1u64 << (bit_pos % 64);
            data[byte_off..byte_off + 8].copy_from_slice(&w.to_le_bytes());
        };
        let set_ext_bit = |data: &mut [u8], slot: i32| {
            let rel = (slot - TICK_ARRAY_BITMAP_SIZE) as usize;
            let seg = rel / 512;
            let bit = rel % 512;
            let byte_off = EXT_POSITIVE_BITMAP_OFF + seg * 64 + (bit / 64) * 8;
            let mut w = read_u64_le(data, byte_off).unwrap();
            w |= 1u64 << (bit % 64);
            data[byte_off..byte_off + 8].copy_from_slice(&w.to_le_bytes());
        };

        for s in [509, 510, 511] {
            set_default_bit(&mut pool_data, s);
        }
        for s in [512, 513, 514, 515] {
            set_ext_bit(&mut ext_data, s);
        }

        let six = resolve_initialized_array_starts_with_ext_max(
            &pool_data,
            Some(&ext_data),
            509 * stride,
            spacing,
            false,
            6,
        );
        assert_eq!(
            six,
            vec![
                509 * stride,
                510 * stride,
                511 * stride,
                512 * stride,
                513 * stride,
                514 * stride,
            ]
        );
        // Legacy wrapper remains strictly capped at 3.
        let three = resolve_initialized_array_starts_with_ext(
            &pool_data,
            Some(&ext_data),
            509 * stride,
            spacing,
            false,
        );
        assert_eq!(three, vec![509 * stride, 510 * stride, 511 * stride]);
    }
}
