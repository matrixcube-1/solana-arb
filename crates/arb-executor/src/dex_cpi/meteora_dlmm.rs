//! Meteora DLMM — `swap2` (16 contas fixas + 3 bin arrays como remaining = 19 contas).
//!
//! Layout confirmado contra ix real em mainnet (inner ix, disc
//! `414b3f4ceb5b5b88` = sha256("global:swap2")[0..8], 19 contas):
//! [lb_pair, bitmap_ext, reserve_x, reserve_y, user_token_in,
//!  user_token_out, token_x_mint, token_y_mint, oracle, host_fee_in,
//!  user, token_x_program, token_y_program, memo_program,
//!  event_authority, program] + bin arrays na ordem de travessia.
//!
//! Convenções observadas on-chain:
//! - `host_fee_in` sem host fee = o próprio program id DLMM (readonly placeholder).
//! - `bin_array_bitmap_extension`: `Some(ext)` = writable `AccountMeta::new(ext, false)`;
//!   `None` = readonly `AccountMeta::new_readonly(dlmm_pk, false)` (nunca marcar programa
//!   executável como writable!).
//! - `token_x_mint` (conta 6) e `token_y_mint` (conta 7) são FIXAS em `(MINT_X@88, MINT_Y@120)`
//!   independentemente da direção do swap (`swap_for_y`), alinhadas com `token_x_program` e
//!   `token_y_program`.
//! - `bitmap_extension_pda` usa seed `b"bitmap"` (verificado contra `lb_clmm` on-chain).

pub const DLMM_PROGRAM: &str = "LBUZKhRxPF3XUpBCjp4YzTKgLccjZhTSDM9YuVaPwxo";
/// SPL Memo program — conta na lista `swap2`.
pub const MEMO_PROGRAM: &str = "MemoSq4gqABAXKb96qnH8TysNcWxMyWCqXgDLGmfcHr";

/// sha256("global:swap2")[0..8].
pub const SWAP2_DISC: [u8; 8] = [0x41, 0x4b, 0x3f, 0x4c, 0xeb, 0x5b, 0x5b, 0x88];

/// Bins por BinArray DLMM.
pub const BINS_PER_ARRAY: i32 = 70;

/// Metade do range do bitmap interno DLMM (`[-512, +511]` = 1024 bits).
pub const BIN_ARRAY_BITMAP_SIZE: i32 = 512;

/// Offsets LbPair (904 bytes) — espelha `arb_quote_exact::dlmm::off`.
pub mod off {
    pub const ACTIVE_ID: usize = 76;
    pub const MINT_X: usize = 88;
    pub const MINT_Y: usize = 120;
    pub const RESERVE_X: usize = 152;
    pub const RESERVE_Y: usize = 184;
    pub const ORACLE: usize = 552;
    pub const BIN_ARRAY_BITMAP: usize = 584;
    pub const TOKEN_MINT_X_PROGRAM_FLAG: usize = 880;
    pub const TOKEN_MINT_Y_PROGRAM_FLAG: usize = 881;
    pub const POOL_LEN: usize = 904;
}

/// Map `LbPair.token_mint_{x,y}_program_flag` (`0 = SPL Token`, `1 = Token-2022`) to program ID.
pub fn token_program_from_flag(flag: u8) -> Option<&'static str> {
    match flag {
        0 => Some("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA"),
        1 => Some("TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb"),
        _ => None,
    }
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

/// Os 3 bin array índices contíguos na direção do swap (fallback quando o
/// bitmap não tem bits setados no range padrão).
pub fn traversed_bin_indexes(active_id: i32, swap_for_y: bool) -> [i32; 3] {
    let idx = bin_array_index(active_id);
    let step = if swap_for_y { -1 } else { 1 };
    [idx, idx + step, idx + 2 * step]
}

/// Resolve até 3 índices de `BinArray` inicializados a partir do bitmap interno
/// do `LbPair` (`off::BIN_ARRAY_BITMAP @ 584`, 16 × u64 LE = 1024 bits cobrindo
/// `[-512, +511]`). Se menos de 3 arrays inicializados forem encontrados no bitmap,
/// preenche os slots restantes com offsets contíguos na direção do swap.
pub fn resolve_bin_indexes_from_bitmap(
    pool_data: &[u8],
    active_id: i32,
    swap_for_y: bool,
) -> [i32; 3] {
    let start = bin_array_index(active_id);
    let step = if swap_for_y { -1 } else { 1 };

    let Some(bm_bytes) = pool_data.get(off::BIN_ARRAY_BITMAP..off::BIN_ARRAY_BITMAP + 128) else {
        return traversed_bin_indexes(active_id, swap_for_y);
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

    let is_set = |idx: i32| -> bool {
        if !(-BIN_ARRAY_BITMAP_SIZE..BIN_ARRAY_BITMAP_SIZE).contains(&idx) {
            return false;
        }
        let bit_pos = (idx + BIN_ARRAY_BITMAP_SIZE) as usize;
        ((bitmap[bit_pos / 64] >> (bit_pos % 64)) & 1) != 0
    };

    let mut resolved = Vec::with_capacity(3);
    if (-BIN_ARRAY_BITMAP_SIZE..BIN_ARRAY_BITMAP_SIZE).contains(&start) {
        if swap_for_y {
            let mut idx = start;
            while idx >= -BIN_ARRAY_BITMAP_SIZE && resolved.len() < 3 {
                if is_set(idx) {
                    resolved.push(idx);
                }
                idx -= 1;
            }
        } else {
            let mut idx = start;
            while idx < BIN_ARRAY_BITMAP_SIZE && resolved.len() < 3 {
                if is_set(idx) {
                    resolved.push(idx);
                }
                idx += 1;
            }
        }
    }

    if resolved.is_empty() {
        return traversed_bin_indexes(active_id, swap_for_y);
    }
    while resolved.len() < 3 {
        let next = resolved[resolved.len() - 1] + step;
        resolved.push(next);
    }
    [resolved[0], resolved[1], resolved[2]]
}

/// Resolve estritamente até `max_count` índices de `BinArray` inicializados no bitmap
/// interno do `LbPair` (`[-512, +511]`) na direção do swap, **sem** preencher slots
/// faltantes com PDAs não inicializados (evita `AccountNotInitialized` `0xbc4` on-chain).
pub fn resolve_initialized_bin_indexes_from_bitmap(
    pool_data: &[u8],
    active_id: i32,
    swap_for_y: bool,
) -> Vec<i32> {
    resolve_initialized_bin_indexes_from_bitmap_with_max(pool_data, active_id, swap_for_y, 5)
}

pub fn resolve_initialized_bin_indexes_from_bitmap_with_max(
    pool_data: &[u8],
    active_id: i32,
    swap_for_y: bool,
    max_count: usize,
) -> Vec<i32> {
    let start = bin_array_index(active_id);
    let Some(bm_bytes) = pool_data.get(off::BIN_ARRAY_BITMAP..off::BIN_ARRAY_BITMAP + 128) else {
        return Vec::new();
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

    let is_set = |idx: i32| -> bool {
        if !(-BIN_ARRAY_BITMAP_SIZE..BIN_ARRAY_BITMAP_SIZE).contains(&idx) {
            return false;
        }
        let bit_pos = (idx + BIN_ARRAY_BITMAP_SIZE) as usize;
        ((bitmap[bit_pos / 64] >> (bit_pos % 64)) & 1) != 0
    };

    let mut resolved = Vec::with_capacity(max_count);
    if (-BIN_ARRAY_BITMAP_SIZE..BIN_ARRAY_BITMAP_SIZE).contains(&start) {
        if swap_for_y {
            let mut idx = start;
            while idx >= -BIN_ARRAY_BITMAP_SIZE && resolved.len() < max_count {
                if is_set(idx) {
                    resolved.push(idx);
                }
                idx -= 1;
            }
        } else {
            let mut idx = start;
            while idx < BIN_ARRAY_BITMAP_SIZE && resolved.len() < max_count {
                if is_set(idx) {
                    resolved.push(idx);
                }
                idx += 1;
            }
        }
    }
    resolved
}

/// Validate that an explicit slice of `BinArray` indices is non-empty and strictly
/// ordered in `swap2` traversal order (`descending` for `swap_for_y`, `ascending` otherwise).
pub fn validate_bin_array_order(indexes: &[i32], swap_for_y: bool) -> bool {
    !indexes.is_empty()
        && indexes
            .windows(2)
            .all(|w| if swap_for_y { w[0] > w[1] } else { w[0] < w[1] })
}

#[cfg(feature = "solana")]
pub mod real {
    use super::*;
    use crate::dex_cpi::{read_pubkey_bytes, DexCpiError};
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

    /// PDA `["bin_array", lb_pair, index.to_le_bytes()]` — i64 little-endian (memoized).
    pub fn bin_array_pda(pool: &Pubkey, index: i32) -> Pubkey {
        use std::collections::HashMap;
        use std::sync::{OnceLock, RwLock};
        static CACHE: OnceLock<RwLock<HashMap<(Pubkey, i32), Pubkey>>> = OnceLock::new();
        let lock = CACHE.get_or_init(|| RwLock::new(HashMap::new()));
        let key = (*pool, index);
        if let Ok(r) = lock.read() {
            if let Some(&pk) = r.get(&key) {
                return pk;
            }
        }
        const PROG: Pubkey = Pubkey::from_str_const(DLMM_PROGRAM);
        let derived = Pubkey::find_program_address(
            &[b"bin_array", pool.as_ref(), &(index as i64).to_le_bytes()],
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

    /// PDA `["oracle", lb_pair]` (memoized).
    pub fn oracle_pda(pool: &Pubkey) -> Pubkey {
        const PROG: Pubkey = Pubkey::from_str_const(DLMM_PROGRAM);
        Pubkey::find_program_address(&[b"oracle", pool.as_ref()], &PROG).0
    }

    /// [SYN-F03] PDA `["bitmap", lb_pair]` — matches Meteora `lb_clmm` on-chain
    /// and `arb_quote_exact::pda::dlmm_bitmap_extension` (memoized).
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
        const PROG: Pubkey = Pubkey::from_str_const(DLMM_PROGRAM);
        let derived = Pubkey::find_program_address(&[b"bitmap", pool.as_ref()], &PROG).0;
        if let Ok(mut w) = lock.write() {
            if w.len() >= 8_192 {
                w.clear();
            }
            w.insert(*pool, derived);
        }
        derived
    }

    /// PDA `["__event_authority"]` — constante do programa DLMM (`OnceLock`).
    pub fn event_authority_pda() -> Pubkey {
        use std::sync::OnceLock;
        static AUTH: OnceLock<Pubkey> = OnceLock::new();
        *AUTH.get_or_init(|| {
            const PROG: Pubkey = Pubkey::from_str_const(DLMM_PROGRAM);
            Pubkey::find_program_address(&[b"__event_authority"], &PROG).0
        })
    }

    /// Monta a `Instruction` de `swap2` DLMM.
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
        if amount_in == 0 {
            return Err(DexCpiError::InvalidPoolData(format!(
                "dlmm swap2 amount_in=0 on pool {pool}"
            )));
        }
        if pool_data.len() < off::POOL_LEN {
            return Err(DexCpiError::InvalidPoolData(format!(
                "dlmm LbPair len {} < {}",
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

        let program = parse_pk(DLMM_PROGRAM)?;
        let mint_x = pk_at(pool_data, off::MINT_X)?;
        let mint_y = pk_at(pool_data, off::MINT_Y)?;

        let swap_for_y = if input_mint == &mint_x && output_mint == &mint_y {
            true
        } else if input_mint == &mint_y && output_mint == &mint_x {
            false
        } else if input_mint != &mint_x && input_mint != &mint_y {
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

        let active_id = i32_at(pool_data, off::ACTIVE_ID)?;
        let oracle = pk_at(pool_data, off::ORACLE)?;
        if oracle == Pubkey::default() {
            return Err(DexCpiError::InvalidPoolData(format!(
                "dlmm oracle is zero on pool {pool}"
            )));
        }
        let indexes = resolve_bin_indexes_from_bitmap(pool_data, active_id, swap_for_y);
        let dlmm_pk: Pubkey = DLMM_PROGRAM
            .parse()
            .map_err(|_| DexCpiError::InvalidPubkey(DLMM_PROGRAM.into()))?;

        // [SYN-F02] Account 1: readonly program placeholder when None, writable PDA when Some(ext).
        let bitmap_ext_meta = match bitmap_ext {
            Some(ext) => AccountMeta::new(ext, false),
            None => AccountMeta::new_readonly(dlmm_pk, false),
        };

        // [SYN-F02] Accounts 6 & 7: fixed `(mint_x, mint_y)` + aligned `(token_x_program, token_y_program)`.
        let mut accounts = vec![
            AccountMeta::new(*pool, false),
            bitmap_ext_meta,
            AccountMeta::new(pk_at(pool_data, off::RESERVE_X)?, false),
            AccountMeta::new(pk_at(pool_data, off::RESERVE_Y)?, false),
            AccountMeta::new(*input_ata, false),
            AccountMeta::new(*output_ata, false),
            AccountMeta::new_readonly(mint_x, false),
            AccountMeta::new_readonly(mint_y, false),
            AccountMeta::new(oracle, false),
            AccountMeta::new_readonly(dlmm_pk, false), // host_fee_in: no host fee
            AccountMeta::new_readonly(*payer, true),
            AccountMeta::new_readonly(*token_x_program, false),
            AccountMeta::new_readonly(*token_y_program, false),
            AccountMeta::new_readonly(parse_pk(MEMO_PROGRAM)?, false),
            AccountMeta::new_readonly(event_authority_pda(), false),
            AccountMeta::new_readonly(dlmm_pk, false), // program
        ];
        for i in indexes {
            accounts.push(AccountMeta::new(bin_array_pda(pool, i), false));
        }

        Ok(Instruction {
            program_id: program,
            accounts,
            data: swap2_data(amount_in, min_amount_out),
        })
    }

    /// Monta `swap2` DLMM incluindo em `remaining_accounts` **apenas** os `BinArray`s
    /// efetivamente inicializados quando `strict_initialized == true` (sem padding de
    /// PDAs vazios que reverteriam com Anchor `AccountNotInitialized` `0xbc4`).
    #[allow(clippy::too_many_arguments)]
    pub fn swap2_ix_bounded(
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
        strict_initialized: bool,
    ) -> Result<Instruction, DexCpiError> {
        if !strict_initialized {
            return swap2_ix(
                pool,
                pool_data,
                payer,
                input_mint,
                output_mint,
                input_ata,
                output_ata,
                amount_in,
                min_amount_out,
                bitmap_ext,
                token_x_program,
                token_y_program,
            );
        }
        if amount_in == 0 {
            return Err(DexCpiError::InvalidPoolData(format!(
                "dlmm swap2 amount_in=0 on pool {pool}"
            )));
        }
        if pool_data.len() < off::POOL_LEN {
            return Err(DexCpiError::InvalidPoolData(format!(
                "dlmm LbPair len {} < {}",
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

        let program = parse_pk(DLMM_PROGRAM)?;
        let mint_x = pk_at(pool_data, off::MINT_X)?;
        let mint_y = pk_at(pool_data, off::MINT_Y)?;
        let swap_for_y = if input_mint == &mint_x && output_mint == &mint_y {
            true
        } else if input_mint == &mint_y && output_mint == &mint_x {
            false
        } else if input_mint != &mint_x && input_mint != &mint_y {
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

        let active_id = i32_at(pool_data, off::ACTIVE_ID)?;
        let mut indexes = resolve_initialized_bin_indexes_from_bitmap(pool_data, active_id, swap_for_y);
        if indexes.is_empty()
            && bitmap_ext.is_some()
            && !(-BIN_ARRAY_BITMAP_SIZE..BIN_ARRAY_BITMAP_SIZE).contains(&bin_array_index(active_id))
        {
            indexes.push(bin_array_index(active_id));
        }
        if indexes.is_empty() {
            return Err(DexCpiError::InvalidPoolData(format!(
                "dlmm pool {pool} has zero initialized bin arrays in direction swap_for_y={swap_for_y}"
            )));
        }

        let oracle = pk_at(pool_data, off::ORACLE)?;
        if oracle == Pubkey::default() {
            return Err(DexCpiError::InvalidPoolData(format!(
                "dlmm oracle is zero on pool {pool}"
            )));
        }

        let dlmm_pk: Pubkey = DLMM_PROGRAM
            .parse()
            .map_err(|_| DexCpiError::InvalidPubkey(DLMM_PROGRAM.into()))?;
        let bitmap_ext_meta = match bitmap_ext {
            Some(ext) => AccountMeta::new(ext, false),
            None => AccountMeta::new_readonly(dlmm_pk, false),
        };

        let mut accounts = vec![
            AccountMeta::new(*pool, false),
            bitmap_ext_meta,
            AccountMeta::new(pk_at(pool_data, off::RESERVE_X)?, false),
            AccountMeta::new(pk_at(pool_data, off::RESERVE_Y)?, false),
            AccountMeta::new(*input_ata, false),
            AccountMeta::new(*output_ata, false),
            AccountMeta::new_readonly(mint_x, false),
            AccountMeta::new_readonly(mint_y, false),
            AccountMeta::new(oracle, false),
            AccountMeta::new_readonly(dlmm_pk, false),
            AccountMeta::new_readonly(*payer, true),
            AccountMeta::new_readonly(*token_x_program, false),
            AccountMeta::new_readonly(*token_y_program, false),
            AccountMeta::new_readonly(parse_pk(MEMO_PROGRAM)?, false),
            AccountMeta::new_readonly(event_authority_pda(), false),
            AccountMeta::new_readonly(dlmm_pk, false),
        ];
        for i in indexes {
            accounts.push(AccountMeta::new(bin_array_pda(pool, i), false));
        }

        Ok(Instruction {
            program_id: program,
            accounts,
            data: swap2_data(amount_in, min_amount_out),
        })
    }

    /// Build `swap2` with an explicit quote-verified list of `BinArray` indices
    /// (`traversed + 1..=2 margin` in swap traversal order).
    #[allow(clippy::too_many_arguments)]
    pub fn swap2_ix_with_bin_arrays(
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
        explicit_bin_arrays: &[i32],
    ) -> Result<Instruction, DexCpiError> {
        if explicit_bin_arrays.is_empty() {
            return swap2_ix_bounded(
                pool,
                pool_data,
                payer,
                input_mint,
                output_mint,
                input_ata,
                output_ata,
                amount_in,
                min_amount_out,
                bitmap_ext,
                token_x_program,
                token_y_program,
                true,
            );
        }
        if amount_in == 0 {
            return Err(DexCpiError::InvalidPoolData(format!(
                "dlmm swap2 amount_in=0 on pool {pool}"
            )));
        }
        if pool_data.len() < off::POOL_LEN {
            return Err(DexCpiError::InvalidPoolData(format!(
                "dlmm LbPair len {} < {}",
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
        let program = parse_pk(DLMM_PROGRAM)?;
        let mint_x = pk_at(pool_data, off::MINT_X)?;
        let mint_y = pk_at(pool_data, off::MINT_Y)?;
        let swap_for_y = if input_mint == &mint_x && output_mint == &mint_y {
            true
        } else if input_mint == &mint_y && output_mint == &mint_x {
            false
        } else if input_mint != &mint_x && input_mint != &mint_y {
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
        if !validate_bin_array_order(explicit_bin_arrays, swap_for_y) {
            return Err(DexCpiError::InvalidPoolData(format!(
                "dlmm bin_arrays {:?} violate swap2 traversal order (swap_for_y={swap_for_y})",
                explicit_bin_arrays
            )));
        }
        let oracle = pk_at(pool_data, off::ORACLE)?;
        if oracle == Pubkey::default() {
            return Err(DexCpiError::InvalidPoolData(format!(
                "dlmm oracle is zero on pool {pool}"
            )));
        }
        let dlmm_pk: Pubkey = DLMM_PROGRAM
            .parse()
            .map_err(|_| DexCpiError::InvalidPubkey(DLMM_PROGRAM.into()))?;
        let bitmap_ext_meta = match bitmap_ext {
            Some(ext) => AccountMeta::new(ext, false),
            None => AccountMeta::new_readonly(dlmm_pk, false),
        };
        let mut accounts = vec![
            AccountMeta::new(*pool, false),
            bitmap_ext_meta,
            AccountMeta::new(pk_at(pool_data, off::RESERVE_X)?, false),
            AccountMeta::new(pk_at(pool_data, off::RESERVE_Y)?, false),
            AccountMeta::new(*input_ata, false),
            AccountMeta::new(*output_ata, false),
            AccountMeta::new_readonly(mint_x, false),
            AccountMeta::new_readonly(mint_y, false),
            AccountMeta::new(oracle, false),
            AccountMeta::new_readonly(dlmm_pk, false),
            AccountMeta::new_readonly(*payer, true),
            AccountMeta::new_readonly(*token_x_program, false),
            AccountMeta::new_readonly(*token_y_program, false),
            AccountMeta::new_readonly(parse_pk(MEMO_PROGRAM)?, false),
            AccountMeta::new_readonly(event_authority_pda(), false),
            AccountMeta::new_readonly(dlmm_pk, false),
        ];
        for &i in explicit_bin_arrays {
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
        assert_eq!(&d[24..], &[0u8; 4]);
    }

    #[test]
    fn bin_indexes_direction() {
        assert_eq!(bin_array_index(-2406), -35);
        assert_eq!(traversed_bin_indexes(-2406, true), [-35, -36, -37]);
        assert_eq!(traversed_bin_indexes(-2406, false), [-35, -34, -33]);
    }

    #[test]
    fn bitmap_skips_uninitialized_bin_arrays() {
        let mut pool_data = vec![0u8; off::POOL_LEN];
        let set_bit = |buf: &mut [u8], idx: i32| {
            let bit_pos = (idx + BIN_ARRAY_BITMAP_SIZE) as usize;
            let word_off = off::BIN_ARRAY_BITMAP + (bit_pos / 64) * 8;
            let mut w = u64::from_le_bytes(buf[word_off..word_off + 8].try_into().unwrap());
            w |= 1u64 << (bit_pos % 64);
            buf[word_off..word_off + 8].copy_from_slice(&w.to_le_bytes());
        };
        // Set bits at -35, -38, -41 (skipping -36, -37, -39, -40)
        set_bit(&mut pool_data, -35);
        set_bit(&mut pool_data, -38);
        set_bit(&mut pool_data, -41);
        assert_eq!(
            resolve_bin_indexes_from_bitmap(&pool_data, -2406, true),
            [-35, -38, -41]
        );
    }

    #[test]
    fn dlmm_reads_explicit_oracle_and_token_program_flags() {
        assert_eq!(
            token_program_from_flag(0),
            Some("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA")
        );
        assert_eq!(
            token_program_from_flag(1),
            Some("TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb")
        );
        assert_eq!(token_program_from_flag(2), None);
    }

    #[test]
    fn initialized_bitmap_resolves_up_to_five_arrays_with_margin_and_order_check() {
        let mut pool_data = vec![0u8; off::POOL_LEN];
        let set_bit = |buf: &mut [u8], idx: i32| {
            let bit_pos = (idx + BIN_ARRAY_BITMAP_SIZE) as usize;
            let word_off = off::BIN_ARRAY_BITMAP + (bit_pos / 64) * 8;
            let mut w = u64::from_le_bytes(buf[word_off..word_off + 8].try_into().unwrap());
            w |= 1u64 << (bit_pos % 64);
            buf[word_off..word_off + 8].copy_from_slice(&w.to_le_bytes());
        };
        for idx in [-35, -36, -37, -38, -39] {
            set_bit(&mut pool_data, idx);
        }
        let resolved = resolve_initialized_bin_indexes_from_bitmap(&pool_data, -2406, true);
        assert_eq!(resolved, vec![-35, -36, -37, -38, -39]);
        assert!(validate_bin_array_order(&resolved, true));
        assert!(!validate_bin_array_order(&resolved, false));
        assert!(validate_bin_array_order(&[-39, -38, -37], false));
    }
}
