//! PumpSwap (`pAMMBay6oceH9fJKBRHGP5D4bD4sWpmSwMn52FMfXEA`) Direct-CPI instruction builder.
//!
//! Matches the official `pump_amm.json` IDL (`@pump-fun/pump-swap-sdk@2.2.0`):
//! - `quote -> base` (`!a_to_b`): `buy_exact_quote_in` (`disc = [198, 46, 21, 82, 180, 217, 232, 112]`),
//!   23 accounts, payload `[disc(8)][spendable_quote_in(u64)][min_base_amount_out(u64)][track_volume=0u8]`.
//! - `base -> quote` (`a_to_b`): `sell` (`disc = [51, 230, 133, 164, 1, 127, 131, 173]`),
//!   21 accounts, payload `[disc(8)][base_amount_in(u64)][min_quote_amount_out(u64)]`.

pub const PUMPSWAP_PROGRAM: &str = "pAMMBay6oceH9fJKBRHGP5D4bD4sWpmSwMn52FMfXEA";
pub const PUMPSWAP_GLOBAL_CONFIG: &str = "ADyA8hdefvWN2dbGGWFotbzWxrAvLW83WG6QCVXvJKqw";
pub const PUMPSWAP_DEFAULT_PROTOCOL_FEE_RECIPIENT: &str =
    "2aSWZ3QXsNLVVBr1UB1HxSw7sqMRR2pv2qa5ohsTi5Gp";
pub const PUMPSWAP_DEFAULT_BUYBACK_FEE_RECIPIENT: &str =
    "A7hAgCzFw14fejgCp387JUJRMNyz4j89JKnhtKU8piqW";
pub const PUMPSWAP_EVENT_AUTHORITY: &str = "GS4CU59F31iL7aR2Q8zVS8DRrcRnXX1yjQ66TqNVQnaR";
pub const PUMPSWAP_FEE_PROGRAM: &str = "pfeeUxB6jkeY1Hxd7CsFCAjcbHA9rWtchMGdZ6VojVZ";

/// `sha256("global:buy_exact_quote_in")[..8]`
pub const BUY_EXACT_QUOTE_IN_DISC: [u8; 8] = [198, 46, 21, 82, 180, 217, 232, 112];
/// `sha256("global:sell")[..8]`
pub const SELL_DISC: [u8; 8] = [51, 230, 133, 164, 1, 127, 131, 173];
/// `sha256("global:buy_exact_quote_in_v2")[..8]`
pub const BUY_EXACT_QUOTE_IN_V2_DISC: [u8; 8] = [194, 171, 28, 70, 104, 77, 91, 47];
/// `sha256("global:sell_v2")[..8]`
pub const SELL_V2_DISC: [u8; 8] = [93, 246, 130, 60, 231, 233, 64, 178];

pub mod off {
    pub const BASE_MINT: usize = 43;
    pub const QUOTE_MINT: usize = 75;
    pub const POOL_BASE_VAULT: usize = 139;
    pub const POOL_QUOTE_VAULT: usize = 171;
    pub const COIN_CREATOR: usize = 211;
    pub const MIN_POOL_LEN: usize = 211;
}

/// Borsh payload for `buy_exact_quote_in` (25 bytes: 8 disc + 8 u64 + 8 u64 + 1 OptionBool(false)).
pub fn buy_exact_quote_in_data(spendable_quote_in: u64, min_base_amount_out: u64) -> Vec<u8> {
    let mut d = Vec::with_capacity(25);
    d.extend_from_slice(&BUY_EXACT_QUOTE_IN_DISC);
    d.extend_from_slice(&spendable_quote_in.to_le_bytes());
    d.extend_from_slice(&min_base_amount_out.to_le_bytes());
    d.push(0u8); // OptionBool(false) -> skip volume tracking overhead
    d
}

/// Borsh payload for `sell` (24 bytes: 8 disc + 8 u64 + 8 u64).
pub fn sell_data(base_amount_in: u64, min_quote_amount_out: u64) -> Vec<u8> {
    let mut d = Vec::with_capacity(24);
    d.extend_from_slice(&SELL_DISC);
    d.extend_from_slice(&base_amount_in.to_le_bytes());
    d.extend_from_slice(&min_quote_amount_out.to_le_bytes());
    d
}

/// Borsh payload for `buy_exact_quote_in_v2` (24 bytes: 8 disc + 8 u64 + 8 u64).
pub fn buy_exact_quote_in_v2_data(spendable_quote_in: u64, min_base_amount_out: u64) -> Vec<u8> {
    let mut d = Vec::with_capacity(24);
    d.extend_from_slice(&BUY_EXACT_QUOTE_IN_V2_DISC);
    d.extend_from_slice(&spendable_quote_in.to_le_bytes());
    d.extend_from_slice(&min_base_amount_out.to_le_bytes());
    d
}

/// Borsh payload for `sell_v2` (24 bytes: 8 disc + 8 u64 + 8 u64).
pub fn sell_v2_data(base_amount_in: u64, min_quote_amount_out: u64) -> Vec<u8> {
    let mut d = Vec::with_capacity(24);
    d.extend_from_slice(&SELL_V2_DISC);
    d.extend_from_slice(&base_amount_in.to_le_bytes());
    d.extend_from_slice(&min_quote_amount_out.to_le_bytes());
    d
}

#[cfg(feature = "solana")]
#[allow(deprecated)]
pub mod real {
    use super::*;
    use crate::dex_cpi::{read_pubkey_bytes, DexCpiError};
    use solana_sdk::instruction::{AccountMeta, Instruction};
    use solana_sdk::pubkey::Pubkey;
    use solana_sdk::system_program;
    use std::str::FromStr;

    const ATA_PROGRAM: &str = "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL";
    const TOKEN_PROGRAM: &str = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA";

    fn parse_pk(s: &str) -> Result<Pubkey, DexCpiError> {
        Pubkey::from_str(s).map_err(|_| DexCpiError::InvalidPubkey(s.to_string()))
    }

    fn pk_at(data: &[u8], offset: usize) -> Result<Pubkey, DexCpiError> {
        Ok(Pubkey::from(read_pubkey_bytes(data, offset, "pumpswap_pool")?))
    }

    pub fn derive_ata(owner: &Pubkey, token_program: &Pubkey, mint: &Pubkey) -> Pubkey {
        use std::collections::HashMap;
        use std::sync::{OnceLock, RwLock};
        static CACHE: OnceLock<RwLock<HashMap<(Pubkey, Pubkey, Pubkey), Pubkey>>> = OnceLock::new();
        let lock = CACHE.get_or_init(|| RwLock::new(HashMap::new()));
        let key = (*owner, *token_program, *mint);
        if let Ok(r) = lock.read() {
            if let Some(&pk) = r.get(&key) {
                return pk;
            }
        }
        const ATA_PROG: Pubkey = Pubkey::from_str_const(ATA_PROGRAM);
        let derived = Pubkey::find_program_address(
            &[owner.as_ref(), token_program.as_ref(), mint.as_ref()],
            &ATA_PROG,
        )
        .0;
        if let Ok(mut w) = lock.write() {
            if w.len() >= 16_384 {
                w.clear();
            }
            w.insert(key, derived);
        }
        derived
    }

    pub fn creator_vault_authority_pda(coin_creator: &Pubkey) -> Pubkey {
        const PROG: Pubkey = Pubkey::from_str_const(PUMPSWAP_PROGRAM);
        Pubkey::find_program_address(&[b"creator_vault", coin_creator.as_ref()], &PROG).0
    }

    pub fn global_volume_accumulator_pda() -> Pubkey {
        use std::sync::OnceLock;
        static GVA: OnceLock<Pubkey> = OnceLock::new();
        *GVA.get_or_init(|| {
            const PROG: Pubkey = Pubkey::from_str_const(PUMPSWAP_PROGRAM);
            Pubkey::find_program_address(&[b"global_volume_accumulator"], &PROG).0
        })
    }

    pub fn user_volume_accumulator_pda(user: &Pubkey) -> Pubkey {
        use std::collections::HashMap;
        use std::sync::{OnceLock, RwLock};
        static CACHE: OnceLock<RwLock<HashMap<Pubkey, Pubkey>>> = OnceLock::new();
        let lock = CACHE.get_or_init(|| RwLock::new(HashMap::new()));
        if let Ok(r) = lock.read() {
            if let Some(&pk) = r.get(user) {
                return pk;
            }
        }
        const PROG: Pubkey = Pubkey::from_str_const(PUMPSWAP_PROGRAM);
        let derived =
            Pubkey::find_program_address(&[b"user_volume_accumulator", user.as_ref()], &PROG).0;
        if let Ok(mut w) = lock.write() {
            if w.len() >= 128 {
                w.clear();
            }
            w.insert(*user, derived);
        }
        derived
    }

    pub fn fee_config_pda() -> Pubkey {
        use std::sync::OnceLock;
        static FCFG: OnceLock<Pubkey> = OnceLock::new();
        *FCFG.get_or_init(|| {
            const PUMP_AMM: Pubkey = Pubkey::from_str_const(PUMPSWAP_PROGRAM);
            const FEE_PROG: Pubkey = Pubkey::from_str_const(PUMPSWAP_FEE_PROGRAM);
            Pubkey::find_program_address(&[b"fee_config", PUMP_AMM.as_ref()], &FEE_PROG).0
        })
    }

    /// Pool-v2 PDA (`["pool-v2", base_mint]`) required as trailing readonly account for
    /// PumpSwap `sell` / `buy_exact_quote_in` on upgraded pools (prevents `Custom(6062) InvalidPoolV2`).
    pub fn pool_v2_pda(base_mint: &Pubkey) -> Pubkey {
        const PROG: Pubkey = Pubkey::from_str_const(PUMPSWAP_PROGRAM);
        Pubkey::find_program_address(&[b"pool-v2", base_mint.as_ref()], &PROG).0
    }

    /// Build exact-in Direct-CPI instruction for PumpSwap (`sell` when `input_mint == base_mint`,
    /// `buy_exact_quote_in` when `input_mint == quote_mint`).
    #[allow(clippy::too_many_arguments)]
    pub fn swap_exact_in_ix(
        pool: &Pubkey,
        pool_data: &[u8],
        payer: &Pubkey,
        input_mint: &Pubkey,
        output_mint: &Pubkey,
        input_ata: &Pubkey,
        output_ata: &Pubkey,
        amount_in: u64,
        minimum_amount_out: u64,
        base_token_program: Option<&Pubkey>,
        quote_token_program: Option<&Pubkey>,
        protocol_fee_recipient_override: Option<&Pubkey>,
    ) -> Result<Instruction, DexCpiError> {
        if amount_in == 0 {
            return Err(DexCpiError::InvalidPoolData(format!(
                "pumpswap amount_in=0 on pool {pool}"
            )));
        }
        if pool_data.len() < off::MIN_POOL_LEN {
            return Err(DexCpiError::InvalidPoolData(format!(
                "pumpswap Pool len {} < {}",
                pool_data.len(),
                off::MIN_POOL_LEN
            )));
        }
        const POOL_DISC: [u8; 8] = [0xf1, 0x9a, 0x6d, 0x04, 0x11, 0xb1, 0x6d, 0xbc];
        if pool_data[..8] != POOL_DISC {
            return Err(DexCpiError::InvalidPoolData(
                "pumpswap Pool invalid 8-byte Anchor discriminator".to_string(),
            ));
        }
        if pool_data.len() > 243 && pool_data[243] != 0 {
            return Err(DexCpiError::InvalidPoolData(
                "pumpswap Pool mayhem_mode unsupported".to_string(),
            ));
        }
        if pool_data.len() > 244 && pool_data[244] != 0 {
            return Err(DexCpiError::InvalidPoolData(
                "pumpswap Pool cashback_coin unsupported".to_string(),
            ));
        }
        if input_mint == output_mint {
            return Err(DexCpiError::MintMismatch(
                input_mint.to_string(),
                pool.to_string(),
            ));
        }
        let base_mint = pk_at(pool_data, off::BASE_MINT)?;
        let quote_mint = pk_at(pool_data, off::QUOTE_MINT)?;
        let pool_base_vault = pk_at(pool_data, off::POOL_BASE_VAULT)?;
        let pool_quote_vault = pk_at(pool_data, off::POOL_QUOTE_VAULT)?;
        let coin_creator = if pool_data.len() >= off::COIN_CREATOR + 32 {
            pk_at(pool_data, off::COIN_CREATOR)?
        } else {
            Pubkey::default()
        };

        let is_sell = if input_mint == &base_mint && output_mint == &quote_mint {
            true
        } else if input_mint == &quote_mint && output_mint == &base_mint {
            false
        } else {
            return Err(DexCpiError::MintMismatch(
                input_mint.to_string(),
                pool.to_string(),
            ));
        };

        let default_spl = parse_pk(TOKEN_PROGRAM)?;
        let base_prog = base_token_program.copied().unwrap_or(default_spl);
        let quote_prog = quote_token_program.copied().unwrap_or(default_spl);
        let (user_base_ata, user_quote_ata) = if is_sell {
            (*input_ata, *output_ata)
        } else {
            (*output_ata, *input_ata)
        };

        let pump_prog = parse_pk(PUMPSWAP_PROGRAM)?;
        let global_cfg = parse_pk(PUMPSWAP_GLOBAL_CONFIG)?;
        let proto_fee_recipient = match protocol_fee_recipient_override {
            Some(pk) => *pk,
            None => parse_pk(PUMPSWAP_DEFAULT_PROTOCOL_FEE_RECIPIENT)?,
        };
        let proto_fee_ata = derive_ata(&proto_fee_recipient, &quote_prog, &quote_mint);
        let ata_prog = parse_pk(ATA_PROGRAM)?;
        let event_auth = parse_pk(PUMPSWAP_EVENT_AUTHORITY)?;
        let creator_vault_auth = creator_vault_authority_pda(&coin_creator);
        let creator_vault_ata = derive_ata(&creator_vault_auth, &quote_prog, &quote_mint);
        let fee_cfg = fee_config_pda();
        let fee_prog = parse_pk(PUMPSWAP_FEE_PROGRAM)?;

        let mut accounts = Vec::with_capacity(24);
        accounts.push(AccountMeta::new(*pool, false));                   // 0: pool
        accounts.push(AccountMeta::new(*payer, true));                   // 1: user
        accounts.push(AccountMeta::new_readonly(global_cfg, false));     // 2: global_config
        accounts.push(AccountMeta::new_readonly(base_mint, false));      // 3: base_mint
        accounts.push(AccountMeta::new_readonly(quote_mint, false));     // 4: quote_mint
        accounts.push(AccountMeta::new(user_base_ata, false));           // 5: user_base_token_account
        accounts.push(AccountMeta::new(user_quote_ata, false));          // 6: user_quote_token_account
        accounts.push(AccountMeta::new(pool_base_vault, false));         // 7: pool_base_token_account
        accounts.push(AccountMeta::new(pool_quote_vault, false));        // 8: pool_quote_token_account
        accounts.push(AccountMeta::new_readonly(proto_fee_recipient, false)); // 9: protocol_fee_recipient
        accounts.push(AccountMeta::new(proto_fee_ata, false));           // 10: protocol_fee_recipient_token_account
        accounts.push(AccountMeta::new_readonly(base_prog, false));      // 11: base_token_program
        accounts.push(AccountMeta::new_readonly(quote_prog, false));     // 12: quote_token_program
        accounts.push(AccountMeta::new_readonly(system_program::id(), false)); // 13: system_program
        accounts.push(AccountMeta::new_readonly(ata_prog, false));       // 14: associated_token_program
        accounts.push(AccountMeta::new_readonly(event_auth, false));     // 15: event_authority
        accounts.push(AccountMeta::new_readonly(pump_prog, false));      // 16: program
        accounts.push(AccountMeta::new(creator_vault_ata, false));       // 17: coin_creator_vault_ata
        accounts.push(AccountMeta::new_readonly(creator_vault_auth, false)); // 18: coin_creator_vault_authority

        let pool_v2 = pool_v2_pda(&base_mint);
        let data = if is_sell {
            accounts.push(AccountMeta::new_readonly(fee_cfg, false));    // 19: fee_config
            accounts.push(AccountMeta::new_readonly(fee_prog, false));   // 20: fee_program
            accounts.push(AccountMeta::new_readonly(pool_v2, false));    // 21: pool_v2 remaining account
            sell_data(amount_in, minimum_amount_out.max(1))
        } else {
            accounts.push(AccountMeta::new_readonly(global_volume_accumulator_pda(), false)); // 19
            accounts.push(AccountMeta::new(user_volume_accumulator_pda(payer), false));       // 20
            accounts.push(AccountMeta::new_readonly(fee_cfg, false));                         // 21
            accounts.push(AccountMeta::new_readonly(fee_prog, false));                        // 22
            accounts.push(AccountMeta::new_readonly(pool_v2, false));                         // 23: pool_v2 remaining account
            buy_exact_quote_in_data(amount_in, minimum_amount_out.max(1))
        };

        Ok(Instruction {
            program_id: pump_prog,
            accounts,
            data,
        })
    }

    /// Build 17-account exact-in Direct-CPI V2 instruction for PumpSwap
    /// (`sell_v2` when `input_mint == base_mint`, `buy_exact_quote_in_v2` when `input_mint == quote_mint`).
    /// Eliminates trailing `pool_v2` / buyback remaining accounts (`Custom(6058)`/`6062`) by passing
    /// `buyback_fee_recipient` quote-mint ATA directly at account index 14.
    #[allow(clippy::too_many_arguments)]
    pub fn swap_exact_in_v2_ix(
        pool: &Pubkey,
        pool_data: &[u8],
        payer: &Pubkey,
        input_mint: &Pubkey,
        output_mint: &Pubkey,
        input_ata: &Pubkey,
        output_ata: &Pubkey,
        amount_in: u64,
        minimum_amount_out: u64,
        base_token_program: Option<&Pubkey>,
        quote_token_program: Option<&Pubkey>,
        buyback_fee_recipient_override: Option<&Pubkey>,
    ) -> Result<Instruction, DexCpiError> {
        if amount_in == 0 {
            return Err(DexCpiError::InvalidPoolData(format!(
                "pumpswap amount_in=0 on pool {pool}"
            )));
        }
        if pool_data.len() < off::MIN_POOL_LEN {
            return Err(DexCpiError::InvalidPoolData(format!(
                "pumpswap Pool len {} < {}",
                pool_data.len(),
                off::MIN_POOL_LEN
            )));
        }
        const POOL_DISC: [u8; 8] = [0xf1, 0x9a, 0x6d, 0x04, 0x11, 0xb1, 0x6d, 0xbc];
        if pool_data[..8] != POOL_DISC {
            return Err(DexCpiError::InvalidPoolData(
                "pumpswap Pool invalid 8-byte Anchor discriminator".to_string(),
            ));
        }
        if pool_data.len() > 243 && pool_data[243] != 0 {
            return Err(DexCpiError::InvalidPoolData(
                "pumpswap Pool mayhem_mode unsupported".to_string(),
            ));
        }
        if pool_data.len() > 244 && pool_data[244] != 0 {
            return Err(DexCpiError::InvalidPoolData(
                "pumpswap Pool cashback_coin unsupported".to_string(),
            ));
        }
        if input_mint == output_mint {
            return Err(DexCpiError::MintMismatch(
                input_mint.to_string(),
                pool.to_string(),
            ));
        }
        let base_mint = pk_at(pool_data, off::BASE_MINT)?;
        let quote_mint = pk_at(pool_data, off::QUOTE_MINT)?;
        let pool_base_vault = pk_at(pool_data, off::POOL_BASE_VAULT)?;
        let pool_quote_vault = pk_at(pool_data, off::POOL_QUOTE_VAULT)?;

        let is_sell = if input_mint == &base_mint && output_mint == &quote_mint {
            true
        } else if input_mint == &quote_mint && output_mint == &base_mint {
            false
        } else {
            return Err(DexCpiError::MintMismatch(
                input_mint.to_string(),
                pool.to_string(),
            ));
        };

        let default_spl = parse_pk(TOKEN_PROGRAM)?;
        let base_prog = base_token_program.copied().unwrap_or(default_spl);
        let quote_prog = quote_token_program.copied().unwrap_or(default_spl);
        let (user_base_ata, user_quote_ata) = if is_sell {
            (*input_ata, *output_ata)
        } else {
            (*output_ata, *input_ata)
        };

        let pump_prog = parse_pk(PUMPSWAP_PROGRAM)?;
        let global_cfg = parse_pk(PUMPSWAP_GLOBAL_CONFIG)?;
        let event_auth = parse_pk(PUMPSWAP_EVENT_AUTHORITY)?;
        let fee_cfg = fee_config_pda();
        let buyback_wallet = match buyback_fee_recipient_override {
            Some(pk) => *pk,
            None => parse_pk(PUMPSWAP_DEFAULT_BUYBACK_FEE_RECIPIENT)?,
        };
        let buyback_ata = derive_ata(&buyback_wallet, &quote_prog, &quote_mint);

        let accounts = vec![
            AccountMeta::new(*pool, false),                                  // 0: pool
            AccountMeta::new(*payer, true),                                  // 1: user
            AccountMeta::new_readonly(global_cfg, false),                    // 2: global_config
            AccountMeta::new_readonly(base_mint, false),                     // 3: base_mint
            AccountMeta::new_readonly(quote_mint, false),                    // 4: quote_mint
            AccountMeta::new(user_base_ata, false),                          // 5: user_base_token_account
            AccountMeta::new(user_quote_ata, false),                         // 6: user_quote_token_account
            AccountMeta::new(pool_base_vault, false),                        // 7: pool_base_token_account
            AccountMeta::new(pool_quote_vault, false),                       // 8: pool_quote_token_account
            AccountMeta::new_readonly(base_prog, false),                     // 9: base_token_program
            AccountMeta::new_readonly(quote_prog, false),                    // 10: quote_token_program
            AccountMeta::new_readonly(system_program::id(), false),          // 11: system_program
            AccountMeta::new(user_volume_accumulator_pda(payer), false),     // 12: user_volume_accumulator
            AccountMeta::new_readonly(fee_cfg, false),                       // 13: fee_config
            AccountMeta::new(buyback_ata, false),                            // 14: buyback_fee_recipient
            AccountMeta::new_readonly(event_auth, false),                    // 15: event_authority
            AccountMeta::new_readonly(pump_prog, false),                     // 16: program
        ];
        let data = if is_sell {
            sell_v2_data(amount_in, minimum_amount_out.max(1))
        } else {
            buy_exact_quote_in_v2_data(amount_in, minimum_amount_out.max(1))
        };

        Ok(Instruction {
            program_id: pump_prog,
            accounts,
            data,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buy_exact_quote_in_and_sell_payloads_match_idl() {
        let b = buy_exact_quote_in_data(50_000_000, 123_456_789);
        assert_eq!(b.len(), 25);
        assert_eq!(&b[..8], &BUY_EXACT_QUOTE_IN_DISC);
        assert_eq!(&b[8..16], &50_000_000u64.to_le_bytes());
        assert_eq!(&b[16..24], &123_456_789u64.to_le_bytes());
        assert_eq!(b[24], 0u8);

        let s = sell_data(999_000, 45_000);
        assert_eq!(s.len(), 24);
        assert_eq!(&s[..8], &SELL_DISC);
        assert_eq!(&s[8..16], &999_000u64.to_le_bytes());
        assert_eq!(&s[16..24], &45_000u64.to_le_bytes());
    }

    #[cfg(feature = "solana")]
    #[test]
    fn swap_exact_in_ix_appends_readonly_pool_v2_pda_on_sell_and_buy() {
        use solana_sdk::pubkey::Pubkey;
        let pool = Pubkey::new_unique();
        let payer = Pubkey::new_unique();
        let base_mint = Pubkey::new_unique();
        let quote_mint = Pubkey::new_unique();
        let mut pool_data = vec![0u8; 301];
        pool_data[..8].copy_from_slice(&[0xf1, 0x9a, 0x6d, 0x04, 0x11, 0xb1, 0x6d, 0xbc]);
        pool_data[off::BASE_MINT..off::BASE_MINT + 32].copy_from_slice(base_mint.as_ref());
        pool_data[off::QUOTE_MINT..off::QUOTE_MINT + 32].copy_from_slice(quote_mint.as_ref());
        pool_data[off::POOL_BASE_VAULT..off::POOL_BASE_VAULT + 32]
            .copy_from_slice(Pubkey::new_unique().as_ref());
        pool_data[off::POOL_QUOTE_VAULT..off::POOL_QUOTE_VAULT + 32]
            .copy_from_slice(Pubkey::new_unique().as_ref());
        let expected_v2 = real::pool_v2_pda(&base_mint);

        let sell_ix = real::swap_exact_in_ix(
            &pool,
            &pool_data,
            &payer,
            &base_mint,
            &quote_mint,
            &Pubkey::new_unique(),
            &Pubkey::new_unique(),
            10_000,
            1_000,
            None,
            None,
            None,
        )
        .expect("sell ix builds");
        assert_eq!(sell_ix.accounts.len(), 22);
        assert_eq!(sell_ix.accounts[21].pubkey, expected_v2);
        assert!(!sell_ix.accounts[21].is_writable);
        assert!(!sell_ix.accounts[21].is_signer);

        let buy_ix = real::swap_exact_in_ix(
            &pool,
            &pool_data,
            &payer,
            &quote_mint,
            &base_mint,
            &Pubkey::new_unique(),
            &Pubkey::new_unique(),
            10_000,
            1_000,
            None,
            None,
            None,
        )
        .expect("buy_exact_quote_in ix builds");
        assert_eq!(buy_ix.accounts.len(), 24);
        assert_eq!(buy_ix.accounts[23].pubkey, expected_v2);
        assert!(!buy_ix.accounts[23].is_writable);
        assert!(!buy_ix.accounts[23].is_signer);
    }

    #[cfg(feature = "solana")]
    #[test]
    fn swap_exact_in_v2_ix_matches_17_account_idl_for_buy_and_sell() {
        use solana_sdk::pubkey::Pubkey;
        let pool = Pubkey::new_unique();
        let payer = Pubkey::new_unique();
        let base_mint = Pubkey::new_unique();
        let quote_mint = Pubkey::new_unique();
        let buyback_wallet = Pubkey::new_unique();
        let mut pool_data = vec![0u8; 301];
        pool_data[..8].copy_from_slice(&[0xf1, 0x9a, 0x6d, 0x04, 0x11, 0xb1, 0x6d, 0xbc]);
        pool_data[off::BASE_MINT..off::BASE_MINT + 32].copy_from_slice(base_mint.as_ref());
        pool_data[off::QUOTE_MINT..off::QUOTE_MINT + 32].copy_from_slice(quote_mint.as_ref());
        pool_data[off::POOL_BASE_VAULT..off::POOL_BASE_VAULT + 32]
            .copy_from_slice(Pubkey::new_unique().as_ref());
        pool_data[off::POOL_QUOTE_VAULT..off::POOL_QUOTE_VAULT + 32]
            .copy_from_slice(Pubkey::new_unique().as_ref());

        let sell_ix = real::swap_exact_in_v2_ix(
            &pool,
            &pool_data,
            &payer,
            &base_mint,
            &quote_mint,
            &Pubkey::new_unique(),
            &Pubkey::new_unique(),
            10_000,
            1_000,
            None,
            None,
            Some(&buyback_wallet),
        )
        .expect("sell_v2 ix builds");
        assert_eq!(sell_ix.accounts.len(), 17);
        assert_eq!(sell_ix.data.len(), 24);
        assert_eq!(&sell_ix.data[..8], &SELL_V2_DISC);
        assert!(sell_ix.accounts[12].is_writable);
        assert!(!sell_ix.accounts[13].is_writable);
        assert_eq!(sell_ix.accounts[13].pubkey, real::fee_config_pda());
        assert!(sell_ix.accounts[14].is_writable);
        assert_eq!(
            sell_ix.accounts[14].pubkey,
            real::derive_ata(&buyback_wallet, &sell_ix.accounts[10].pubkey, &quote_mint)
        );

        let buy_ix = real::swap_exact_in_v2_ix(
            &pool,
            &pool_data,
            &payer,
            &quote_mint,
            &base_mint,
            &Pubkey::new_unique(),
            &Pubkey::new_unique(),
            50_000,
            2_500,
            None,
            None,
            Some(&buyback_wallet),
        )
        .expect("buy_exact_quote_in_v2 ix builds");
        assert_eq!(buy_ix.accounts.len(), 17);
        assert_eq!(buy_ix.data.len(), 24);
        assert_eq!(&buy_ix.data[..8], &BUY_EXACT_QUOTE_IN_V2_DISC);
        assert_eq!(buy_ix.accounts[14].pubkey, sell_ix.accounts[14].pubkey);
    }
}
