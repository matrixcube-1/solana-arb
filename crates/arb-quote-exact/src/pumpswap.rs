//! PumpSwap (`pAMMBay6oceH9fJKBRHGP5D4bD4sWpmSwMn52FMfXEA`) bit-exact `0-ULP` quoter.
//!
//! Mirrors `@pump-fun/pump-swap-sdk@2.2.0` (`buy.ts::buyQuoteInput`,
//! `sell.ts::sellBaseInput`, `util.ts::fee` / `ceilDiv`) and `pump_amm.json` IDL:
//! - `token_a` = `base_mint` (`@43`), `token_b` = `quote_mint` (`@75`), matching
//!   `arb_dex_parsers::pumpswap`.
//! - `a_to_b == true` (`base -> quote`) models `sell(base_amount_in, min_quote_amount_out)`:
//!   `quote_out_gross = floor(eff_quote_res * base_in / (base_res + base_in))`,
//!   `lp_fee = ceil(quote_out_gross * lp_bps / 10_000)`,
//!   `proto_fee = ceil(quote_out_gross * proto_bps / 10_000)`,
//!   `creator_fee = ceil(quote_out_gross * creator_bps / 10_000)` (0 if `coin_creator == [0; 32]`),
//!   guarded by `quote_res - (protocol_fees + creator_fees) >= quote_out_gross - lp_fee`.
//! - `a_to_b == false` (`quote -> base`) models `buy_exact_quote_in(spendable_quote_in, ...)`:
//!   `effective_quote = floor(spendable * 10_000 / (10_000 + total_bps))`, adjusted down if
//!   `effective_quote + lp_fee + proto_fee + creator_fee > spendable`, then
//!   `input_amount = effective_quote - 1` (exact 1-ULP on-chain deduction) and
//!   `base_out = floor(base_res * input_amount / (eff_quote_res + input_amount))`.

use crate::bytes::{key_at, u64_at, u8_at};
use crate::{ExactQuote, Quote, QuoteError};

pub const PUMPSWAP_PROGRAM_STR: &str = "pAMMBay6oceH9fJKBRHGP5D4bD4sWpmSwMn52FMfXEA";
pub const PUMP_PROGRAM_STR: &str = "6EF8rrecthR5Dkzon8Nwu78hRvfCKubJ14M5uBEwF6P";
pub const PUMPSWAP_GLOBAL_CONFIG_STR: &str = "ADyA8hdefvWN2dbGGWFotbzWxrAvLW83WG6QCVXvJKqw";
pub const PUMPSWAP_FEE_CONFIG_STR: &str = "5PHirr8joyTMp9JMm6nW7hNDVyEYdkzDqazxPD7RaTjx";
pub const PUMPSWAP_DEFAULT_PROTOCOL_FEE_RECIPIENT_STR: &str =
    "2aSWZ3QXsNLVVBr1UB1HxSw7sqMRR2pv2qa5ohsTi5Gp";
pub const PUMPSWAP_DEFAULT_BUYBACK_FEE_RECIPIENT_STR: &str =
    "A7hAgCzFw14fejgCp387JUJRMNyz4j89JKnhtKU8piqW";

pub const POOL_DISC: [u8; 8] = [0xf1, 0x9a, 0x6d, 0x04, 0x11, 0xb1, 0x6d, 0xbc];
pub const MIN_POOL_LEN: usize = 211;

pub const OFF_POOL_CREATOR: usize = 11;
pub const OFF_BASE_MINT: usize = 43;
pub const OFF_QUOTE_MINT: usize = 75;
pub const OFF_BASE_VAULT: usize = 139;
pub const OFF_QUOTE_VAULT: usize = 171;
pub const OFF_LP_SUPPLY: usize = 203;
pub const OFF_COIN_CREATOR: usize = 211;
pub const OFF_IS_MAYHEM_MODE: usize = 243;
pub const OFF_IS_CASHBACK_COIN: usize = 244;
pub const OFF_VIRTUAL_QUOTE_RESERVES: usize = 245; // i128 (16 bytes)
pub const OFF_POOL_CREATOR_FEE_BPS: usize = 261;   // u64
pub const OFF_PROTOCOL_FEES: usize = 271;          // u64
pub const OFF_CREATOR_FEES: usize = 279;           // u64

/// Mainnet `GlobalConfig` (`ADyA8hdefvWN2dbGGWFotbzWxrAvLW83WG6QCVXvJKqw`) offsets.
pub const GLOBAL_CFG_MIN_LEN: usize = 57;
pub const GLOBAL_CFG_OFF_LP_FEE_BPS: usize = 40;
pub const GLOBAL_CFG_OFF_PROTO_FEE_BPS: usize = 48;
pub const GLOBAL_CFG_OFF_DISABLE_FLAGS: usize = 56;
pub const GLOBAL_CFG_OFF_PROTOCOL_FEE_RECIPIENTS: usize = 57; // [Pubkey; 8] = 256 bytes
pub const GLOBAL_CFG_OFF_CREATOR_FEE_BPS: usize = 313;
pub const GLOBAL_CFG_OFF_BUYBACK_FEE_RECIPIENTS: usize = 643; // [Pubkey; 8] = 256 bytes (ends @899)

/// Mainnet `FeeConfig` (`5PHirr8joyTMp9JMm6nW7hNDVyEYdkzDqazxPD7RaTjx`) offsets.
pub const FEE_CONFIG_DISC: [u8; 8] = [0x8f, 0x34, 0x92, 0xbb, 0xdb, 0x7b, 0x4c, 0x9b];
pub const FEE_CONFIG_OFF_FLAT_FEES: usize = 41; // (u64 lp, u64 proto, u64 creator)
pub const FEE_CONFIG_OFF_TIERS_LEN: usize = 65; // u32
pub const FEE_CONFIG_OFF_TIERS_START: usize = 69; // N * 40 bytes
pub const FEE_CONFIG_TIER_SIZE: usize = 40;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PumpSwapFeeTier {
    pub market_cap_lamports_threshold: u128,
    pub lp_fee_bps: u64,
    pub protocol_fee_bps: u64,
    pub creator_fee_bps: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PumpSwapFeeConfig {
    pub flat_lp_fee_bps: u64,
    pub flat_protocol_fee_bps: u64,
    pub flat_creator_fee_bps: u64,
    pub tiers: Vec<PumpSwapFeeTier>,
}

impl PumpSwapFeeConfig {
    /// Select `(lp_fee_bps, protocol_fee_bps, creator_fee_bps)` per PumpSwap `FeeConfig` tiers:
    /// non-canonical pools (`!is_pump_pool`), empty tier lists, or unknown market cap use flat fees;
    /// canonical pump pools with market cap use the highest tier whose threshold `<= market_cap_lamports`.
    pub fn select_fees(&self, market_cap_lamports: Option<u128>, is_pump_pool: bool) -> (u64, u64, u64) {
        if !is_pump_pool || self.tiers.is_empty() {
            return (
                self.flat_lp_fee_bps,
                self.flat_protocol_fee_bps,
                self.flat_creator_fee_bps,
            );
        }
        let Some(mc) = market_cap_lamports else {
            return (
                self.flat_lp_fee_bps,
                self.flat_protocol_fee_bps,
                self.flat_creator_fee_bps,
            );
        };
        let mut chosen = self.tiers[0];
        for &tier in &self.tiers {
            if tier.market_cap_lamports_threshold <= mc {
                chosen = tier;
            }
        }
        (chosen.lp_fee_bps, chosen.protocol_fee_bps, chosen.creator_fee_bps)
    }
}

/// Extract active non-zero `protocol_fee_recipients` pubkeys from `GlobalConfig` (`@57..313`).
pub fn parse_protocol_fee_recipients(global_cfg: &[u8]) -> Result<Vec<[u8; 32]>, QuoteError> {
    if global_cfg.len() < GLOBAL_CFG_OFF_CREATOR_FEE_BPS {
        return Err(QuoteError::BadAccount("pumpswap GlobalConfig too short for recipients"));
    }
    let mut out = Vec::with_capacity(8);
    for i in 0..8 {
        if let Some(pk) = key_at(global_cfg, GLOBAL_CFG_OFF_PROTOCOL_FEE_RECIPIENTS + i * 32) {
            if pk != [0u8; 32] {
                out.push(pk);
            }
        }
    }
    Ok(out)
}

/// Extract active non-zero `buyback_fee_recipients` pubkeys from `GlobalConfig` (`@643..899`).
pub fn parse_buyback_fee_recipients(global_cfg: &[u8]) -> Result<Vec<[u8; 32]>, QuoteError> {
    if global_cfg.len() < GLOBAL_CFG_OFF_BUYBACK_FEE_RECIPIENTS + 8 * 32 {
        return Err(QuoteError::BadAccount("pumpswap GlobalConfig too short for buyback recipients"));
    }
    let mut out = Vec::with_capacity(8);
    for i in 0..8 {
        if let Some(pk) = key_at(global_cfg, GLOBAL_CFG_OFF_BUYBACK_FEE_RECIPIENTS + i * 32) {
            if pk != [0u8; 32] {
                out.push(pk);
            }
        }
    }
    Ok(out)
}

/// Return `true` iff `pool_creator` equals `PDA([b"pool-authority", base_mint], PUMP_PROGRAM)`
/// (canonical PumpSwap pool eligible for dynamic `FeeConfig::fee_tiers` instead of `flat_fees`).
pub fn is_canonical_pump_pool(base_mint: &[u8; 32], pool_creator: &[u8; 32]) -> bool {
    use parking_lot::RwLock;
    use rustc_hash::FxHashMap;
    use std::sync::OnceLock;

    static AUTH_CACHE: OnceLock<RwLock<FxHashMap<[u8; 32], [u8; 32]>>> = OnceLock::new();
    let cache = AUTH_CACHE.get_or_init(|| RwLock::new(FxHashMap::default()));
    if let Some(auth) = cache.read().get(base_mint).copied() {
        return auth == *pool_creator;
    }
    let Some(pump_prog) = crate::pda::from_b58(PUMP_PROGRAM_STR) else {
        return false;
    };
    let Some((auth, _)) = crate::pda::find_program_address(&[b"pool-authority", base_mint], &pump_prog) else {
        return false;
    };
    let mut w = cache.write();
    if w.len() >= 4_096 {
        w.clear();
    }
    w.insert(*base_mint, auth);
    auth == *pool_creator
}

/// Parse Mainnet PumpSwap `FeeConfig` flat fees (`@41..65`) and dynamic cap-tier schedule (`@65..`).
pub fn parse_fee_config_tiers(fee_cfg: &[u8]) -> Result<PumpSwapFeeConfig, QuoteError> {
    if fee_cfg.len() < FEE_CONFIG_OFF_TIERS_START || fee_cfg[..8] != FEE_CONFIG_DISC {
        return Err(QuoteError::BadAccount("pumpswap FeeConfig discriminator/len"));
    }
    let flat_lp_fee_bps =
        u64_at(fee_cfg, FEE_CONFIG_OFF_FLAT_FEES).ok_or(QuoteError::BadAccount("fee_cfg flat lp"))?;
    let flat_protocol_fee_bps = u64_at(fee_cfg, FEE_CONFIG_OFF_FLAT_FEES + 8)
        .ok_or(QuoteError::BadAccount("fee_cfg flat proto"))?;
    let flat_creator_fee_bps = u64_at(fee_cfg, FEE_CONFIG_OFF_FLAT_FEES + 16)
        .ok_or(QuoteError::BadAccount("fee_cfg flat creator"))?;
    let tiers_len = u32::from_le_bytes(
        fee_cfg[FEE_CONFIG_OFF_TIERS_LEN..FEE_CONFIG_OFF_TIERS_LEN + 4]
            .try_into()
            .map_err(|_| QuoteError::BadAccount("fee_cfg tiers_len"))?,
    ) as usize;
    let needed = FEE_CONFIG_OFF_TIERS_START
        .checked_add(tiers_len.checked_mul(FEE_CONFIG_TIER_SIZE).ok_or(QuoteError::Math)?)
        .ok_or(QuoteError::Math)?;
    if fee_cfg.len() < needed {
        return Err(QuoteError::BadAccount("pumpswap FeeConfig truncated tiers"));
    }
    let mut tiers = Vec::with_capacity(tiers_len.min(64));
    for i in 0..tiers_len {
        let off = FEE_CONFIG_OFF_TIERS_START + i * FEE_CONFIG_TIER_SIZE;
        let market_cap_lamports_threshold = u128::from_le_bytes(
            fee_cfg[off..off + 16]
                .try_into()
                .map_err(|_| QuoteError::BadAccount("fee_cfg tier threshold"))?,
        );
        let lp_fee_bps = u64_at(fee_cfg, off + 16).ok_or(QuoteError::BadAccount("fee_cfg tier lp"))?;
        let protocol_fee_bps =
            u64_at(fee_cfg, off + 24).ok_or(QuoteError::BadAccount("fee_cfg tier proto"))?;
        let creator_fee_bps =
            u64_at(fee_cfg, off + 32).ok_or(QuoteError::BadAccount("fee_cfg tier creator"))?;
        tiers.push(PumpSwapFeeTier {
            market_cap_lamports_threshold,
            lp_fee_bps,
            protocol_fee_bps,
            creator_fee_bps,
        });
    }
    Ok(PumpSwapFeeConfig {
        flat_lp_fee_bps,
        flat_protocol_fee_bps,
        flat_creator_fee_bps,
        tiers,
    })
}

/// Verified Mainnet defaults when `GlobalConfig` bytes are not provided.
pub const DEFAULT_LP_FEE_BPS: u64 = 20;
pub const DEFAULT_PROTOCOL_FEE_BPS: u64 = 5;
pub const DEFAULT_CREATOR_FEE_BPS: u64 = 5;

const BPS_DENOM: u128 = 10_000;

#[inline]
fn ceil_div_u128(num: u128, den: u128) -> Option<u128> {
    if den == 0 {
        return None;
    }
    if num == 0 {
        return Some(0);
    }
    num.checked_add(den - 1)?.checked_div(den)
}

#[inline]
fn fee_bps_ceil(amount: u128, bps: u64) -> Option<u128> {
    if bps == 0 || amount == 0 {
        return Some(0);
    }
    ceil_div_u128(amount.checked_mul(bps as u128)?, BPS_DENOM)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PumpSwapGlobalFees {
    pub lp_fee_bps: u64,
    pub protocol_fee_bps: u64,
    pub creator_fee_bps: u64,
    pub disable_flags: u8,
}

impl Default for PumpSwapGlobalFees {
    fn default() -> Self {
        Self {
            lp_fee_bps: DEFAULT_LP_FEE_BPS,
            protocol_fee_bps: DEFAULT_PROTOCOL_FEE_BPS,
            creator_fee_bps: DEFAULT_CREATOR_FEE_BPS,
            disable_flags: 0,
        }
    }
}

impl PumpSwapGlobalFees {
    pub fn from_global_config_bytes(cfg: &[u8]) -> Result<Self, QuoteError> {
        if cfg.len() < GLOBAL_CFG_MIN_LEN {
            return Err(QuoteError::BadAccount("pumpswap GlobalConfig length"));
        }
        let lp_fee_bps =
            u64_at(cfg, GLOBAL_CFG_OFF_LP_FEE_BPS).ok_or(QuoteError::BadAccount("pumpswap lp_fee"))?;
        let protocol_fee_bps = u64_at(cfg, GLOBAL_CFG_OFF_PROTO_FEE_BPS)
            .ok_or(QuoteError::BadAccount("pumpswap proto_fee"))?;
        let disable_flags = u8_at(cfg, GLOBAL_CFG_OFF_DISABLE_FLAGS).unwrap_or(0);
        let creator_fee_bps = if cfg.len() >= GLOBAL_CFG_OFF_CREATOR_FEE_BPS + 8 {
            u64_at(cfg, GLOBAL_CFG_OFF_CREATOR_FEE_BPS).unwrap_or(DEFAULT_CREATOR_FEE_BPS)
        } else {
            0
        };
        Ok(Self {
            lp_fee_bps,
            protocol_fee_bps,
            creator_fee_bps,
            disable_flags,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PumpSwapPool {
    pub base_mint: [u8; 32],
    pub quote_mint: [u8; 32],
    pub coin_creator: [u8; 32],
    pub base_reserve: u64,
    pub quote_reserve: u64,
    /// Signed virtual quote adjustment (`boost_reserves - (protocol_fees + creator_fees)`):
    /// commonly `< 0` on active v2/v3 Mainnet pools with unswept fees in `quote_vault`.
    pub virtual_quote_reserves: i128,
    pub accrued_fee_buckets: u64,
    pub lp_fee_bps: u64,
    pub protocol_fee_bps: u64,
    pub creator_fee_bps: u64,
    pub disable_flags: u8,
}

impl PumpSwapPool {
    pub fn from_accounts(
        pool: &[u8],
        global_cfg: Option<&[u8]>,
        base_vault: u64,
        quote_vault: u64,
    ) -> Result<Self, QuoteError> {
        Self::from_accounts_with_fee_config(pool, global_cfg, None, None, base_vault, quote_vault)
    }

    pub fn from_accounts_with_fee_config(
        pool: &[u8],
        global_cfg: Option<&[u8]>,
        fee_cfg: Option<&[u8]>,
        base_mint_supply: Option<u64>,
        base_vault: u64,
        quote_vault: u64,
    ) -> Result<Self, QuoteError> {
        if pool.len() < MIN_POOL_LEN || pool[..8] != POOL_DISC {
            return Err(QuoteError::BadAccount("pumpswap Pool discriminator/len"));
        }
        let lp_supply = u64_at(pool, OFF_LP_SUPPLY).ok_or(QuoteError::BadAccount("pumpswap lp_supply"))?;
        if lp_supply == 0 {
            return Err(QuoteError::Disabled);
        }
        let pool_creator =
            key_at(pool, OFF_POOL_CREATOR).ok_or(QuoteError::BadAccount("pumpswap pool_creator"))?;
        let base_mint = key_at(pool, OFF_BASE_MINT).ok_or(QuoteError::BadAccount("pumpswap base_mint"))?;
        let quote_mint = key_at(pool, OFF_QUOTE_MINT).ok_or(QuoteError::BadAccount("pumpswap quote_mint"))?;
        let coin_creator = if pool.len() >= OFF_COIN_CREATOR + 32 {
            key_at(pool, OFF_COIN_CREATOR).unwrap_or([0u8; 32])
        } else {
            [0u8; 32]
        };
        if pool.len() > OFF_IS_MAYHEM_MODE && pool[OFF_IS_MAYHEM_MODE] != 0 {
            return Err(QuoteError::Unsupported("pumpswap mayhem_mode"));
        }
        if pool.len() > OFF_IS_CASHBACK_COIN && pool[OFF_IS_CASHBACK_COIN] != 0 {
            return Err(QuoteError::Unsupported("pumpswap cashback_coin"));
        }
        let virtual_quote_reserves = if pool.len() >= OFF_VIRTUAL_QUOTE_RESERVES + 16 {
            i128::from_le_bytes(
                pool[OFF_VIRTUAL_QUOTE_RESERVES..OFF_VIRTUAL_QUOTE_RESERVES + 16]
                    .try_into()
                    .map_err(|_| QuoteError::BadAccount("pumpswap virtual_quote"))?,
            )
        } else {
            0i128
        };
        let eff_check = (quote_vault as i128)
            .checked_add(virtual_quote_reserves)
            .ok_or(QuoteError::Math)?;
        if eff_check <= 0 || eff_check > u64::MAX as i128 {
            return Err(QuoteError::InsufficientLiquidity);
        }
        let protocol_fees = if pool.len() >= OFF_PROTOCOL_FEES + 8 {
            u64_at(pool, OFF_PROTOCOL_FEES).unwrap_or(0)
        } else {
            0
        };
        let creator_fees = if pool.len() >= OFF_CREATOR_FEES + 8 {
            u64_at(pool, OFF_CREATOR_FEES).unwrap_or(0)
        } else {
            0
        };
        let accrued_fee_buckets = protocol_fees.checked_add(creator_fees).ok_or(QuoteError::Math)?;

        let gf = match global_cfg {
            Some(b) => PumpSwapGlobalFees::from_global_config_bytes(b)?,
            None => PumpSwapGlobalFees::default(),
        };
        let pool_creator_bps = if pool.len() >= OFF_POOL_CREATOR_FEE_BPS + 8 {
            u64_at(pool, OFF_POOL_CREATOR_FEE_BPS).unwrap_or(0)
        } else {
            0
        };
        let has_creator = coin_creator != [0u8; 32];
        let is_pump_pool = is_canonical_pump_pool(&base_mint, &pool_creator);
        let mut lp_fee_bps = gf.lp_fee_bps;
        let mut protocol_fee_bps = gf.protocol_fee_bps;
        let mut dynamic_creator_bps = gf.creator_fee_bps;

        if let Some(fcfg_bytes) = fee_cfg {
            let fcfg = parse_fee_config_tiers(fcfg_bytes)?;
            if let Some(supply) = base_mint_supply {
                if supply > 0 && base_vault > 0 {
                    let mc = (eff_check as u128)
                        .checked_mul(supply as u128)
                        .and_then(|num| num.checked_div(base_vault as u128));
                    let (t_lp, t_proto, t_cr) = fcfg.select_fees(mc, is_pump_pool);
                    lp_fee_bps = t_lp;
                    protocol_fee_bps = t_proto;
                    dynamic_creator_bps = t_cr;
                }
            }
        }

        let effective_creator_bps = if !has_creator {
            0
        } else if pool_creator_bps > 0 {
            pool_creator_bps
        } else {
            dynamic_creator_bps
        };

        Ok(Self {
            base_mint,
            quote_mint,
            coin_creator,
            base_reserve: base_vault,
            quote_reserve: quote_vault,
            virtual_quote_reserves,
            accrued_fee_buckets,
            lp_fee_bps,
            protocol_fee_bps,
            creator_fee_bps: effective_creator_bps,
            disable_flags: gf.disable_flags,
        })
    }

    #[inline]
    fn has_coin_creator(&self) -> bool {
        self.coin_creator != [0u8; 32]
    }

    /// True effective quote liquidity (`quote_reserve + virtual_quote_reserves`), accounting
    /// for signed v2/v3 unswept fee deductions (`virtual_quote_reserves < 0`).
    #[inline]
    pub fn effective_quote_reserve(&self) -> Result<u64, QuoteError> {
        let eff = (self.quote_reserve as i128)
            .checked_add(self.virtual_quote_reserves)
            .ok_or(QuoteError::Math)?;
        if eff <= 0 {
            return Err(QuoteError::InsufficientLiquidity);
        }
        u64::try_from(eff).map_err(|_| QuoteError::Math)
    }

    /// Return a post-swap virtual copy of `self` after an exact-in client trade
    /// (`a_to_b == true` = client sells base; `a_to_b == false` = client buys base with quote).
    pub fn apply_virtual_swap_exact_in(&self, amount_in: u64, a_to_b: bool) -> Result<(Self, Quote), QuoteError> {
        let q = self.quote_exact_in(amount_in, a_to_b)?;
        let mut next = *self;
        if a_to_b {
            // Client sold `amount_in` base -> base_reserve increases by `amount_in`,
            // quote_reserve decreases by `quote_out_gross - lp_fee` (LP fee stays in pool!).
            let eff_quote = self.effective_quote_reserve()? as u128;
            let quote_out_gross = eff_quote
                .checked_mul(amount_in as u128)
                .ok_or(QuoteError::Math)?
                .checked_div((self.base_reserve as u128).checked_add(amount_in as u128).ok_or(QuoteError::Math)?)
                .ok_or(QuoteError::Math)?;
            let lp_fee = fee_bps_ceil(quote_out_gross, self.lp_fee_bps).ok_or(QuoteError::Math)?;
            let vault_out = quote_out_gross.checked_sub(lp_fee).ok_or(QuoteError::Math)? as u64;
            next.base_reserve = self.base_reserve.checked_add(amount_in).ok_or(QuoteError::Math)?;
            next.quote_reserve = self.quote_reserve.checked_sub(vault_out).ok_or(QuoteError::InsufficientLiquidity)?;
        } else {
            // Client bought `q.amount_out` base using `amount_in` quote:
            // quote vault gains `input_amount + ceil(input_amount * lp_fee_bps / 10_000)` where `input_amount = eff_q - 1`
            // (exact 1-ULP parity with `quote_exact_in`), base vault loses `q.amount_out`.
            let creator_bps = if self.has_coin_creator() { self.creator_fee_bps } else { 0 };
            let total_bps = (self.lp_fee_bps as u128)
                .checked_add(self.protocol_fee_bps as u128)
                .and_then(|x| x.checked_add(creator_bps as u128))
                .ok_or(QuoteError::Math)?;
            let spendable = amount_in as u128;
            let mut eff_q = spendable.checked_mul(BPS_DENOM).ok_or(QuoteError::Math)? / (BPS_DENOM + total_bps);
            let lp_fee = fee_bps_ceil(eff_q, self.lp_fee_bps).ok_or(QuoteError::Math)?;
            let proto_fee = fee_bps_ceil(eff_q, self.protocol_fee_bps).ok_or(QuoteError::Math)?;
            let cr_fee = fee_bps_ceil(eff_q, creator_bps).ok_or(QuoteError::Math)?;
            let tot = eff_q + lp_fee + proto_fee + cr_fee;
            if tot > spendable {
                eff_q = eff_q.checked_sub(tot - spendable).ok_or(QuoteError::ZeroAmount)?;
            }
            if eff_q <= 1 {
                return Err(QuoteError::ZeroAmount);
            }
            let input_amount = eff_q - 1;
            let lp_fee_in = fee_bps_ceil(input_amount, self.lp_fee_bps).ok_or(QuoteError::Math)?;
            let vault_in = u64::try_from(input_amount.checked_add(lp_fee_in).ok_or(QuoteError::Math)?)
                .map_err(|_| QuoteError::Math)?;
            next.quote_reserve = self.quote_reserve.checked_add(vault_in).ok_or(QuoteError::Math)?;
            next.base_reserve = self.base_reserve.checked_sub(q.amount_out).ok_or(QuoteError::InsufficientLiquidity)?;
        }
        Ok((next, q))
    }
}

impl ExactQuote for PumpSwapPool {
    fn quote_exact_in(&self, amount_in: u64, a_to_b: bool) -> Result<Quote, QuoteError> {
        if amount_in == 0 {
            return Err(QuoteError::ZeroAmount);
        }
        if self.base_reserve == 0 || self.quote_reserve == 0 {
            return Err(QuoteError::InsufficientLiquidity);
        }
        let eff_quote_res = self.effective_quote_reserve()? as u128;
        let base_res = self.base_reserve as u128;
        let creator_bps = if self.has_coin_creator() {
            self.creator_fee_bps
        } else {
            0
        };

        if a_to_b {
            // `sell`: base -> quote (`disable_flags` bit 4 = disable sell)
            if (self.disable_flags & (1 << 4)) != 0 {
                return Err(QuoteError::Disabled);
            }
            let base_in = amount_in as u128;
            let quote_out_gross = eff_quote_res
                .checked_mul(base_in)
                .ok_or(QuoteError::Math)?
                .checked_div(base_res.checked_add(base_in).ok_or(QuoteError::Math)?)
                .ok_or(QuoteError::Math)?;
            if quote_out_gross == 0 {
                return Err(QuoteError::ZeroAmount);
            }
            let lp_fee = fee_bps_ceil(quote_out_gross, self.lp_fee_bps).ok_or(QuoteError::Math)?;
            let proto_fee =
                fee_bps_ceil(quote_out_gross, self.protocol_fee_bps).ok_or(QuoteError::Math)?;
            let creator_fee =
                fee_bps_ceil(quote_out_gross, creator_bps).ok_or(QuoteError::Math)?;

            let without_lp = quote_out_gross.checked_sub(lp_fee).ok_or(QuoteError::Math)?;
            let real_quote_avail = (self.quote_reserve as u128)
                .checked_sub(self.accrued_fee_buckets as u128)
                .ok_or(QuoteError::InsufficientLiquidity)?;
            if real_quote_avail < without_lp {
                return Err(QuoteError::InsufficientLiquidity);
            }
            let user_out = without_lp
                .checked_sub(creator_fee)
                .and_then(|x| x.checked_sub(proto_fee))
                .ok_or(QuoteError::ZeroAmount)?;
            if user_out == 0 {
                return Err(QuoteError::ZeroAmount);
            }
            let total_fee = lp_fee
                .checked_add(proto_fee)
                .and_then(|x| x.checked_add(creator_fee))
                .ok_or(QuoteError::Math)?;
            Ok(Quote {
                amount_in,
                amount_out: u64::try_from(user_out).map_err(|_| QuoteError::Math)?,
                fee: u64::try_from(total_fee).map_err(|_| QuoteError::Math)?,
            })
        } else {
            // `buy_exact_quote_in`: quote -> base (`disable_flags` bit 3 = disable buy)
            if (self.disable_flags & (1 << 3)) != 0 {
                return Err(QuoteError::Disabled);
            }
            let spendable = amount_in as u128;
            let total_bps = (self.lp_fee_bps as u128)
                .checked_add(self.protocol_fee_bps as u128)
                .and_then(|x| x.checked_add(creator_bps as u128))
                .ok_or(QuoteError::Math)?;
            let denom = BPS_DENOM.checked_add(total_bps).ok_or(QuoteError::Math)?;
            let mut effective_quote = spendable
                .checked_mul(BPS_DENOM)
                .ok_or(QuoteError::Math)?
                .checked_div(denom)
                .ok_or(QuoteError::Math)?;
            if effective_quote == 0 {
                return Err(QuoteError::ZeroAmount);
            }
            let lp_fee =
                fee_bps_ceil(effective_quote, self.lp_fee_bps).ok_or(QuoteError::Math)?;
            let proto_fee =
                fee_bps_ceil(effective_quote, self.protocol_fee_bps).ok_or(QuoteError::Math)?;
            let creator_fee =
                fee_bps_ceil(effective_quote, creator_bps).ok_or(QuoteError::Math)?;
            let total_with_fees = effective_quote
                .checked_add(lp_fee)
                .and_then(|x| x.checked_add(proto_fee))
                .and_then(|x| x.checked_add(creator_fee))
                .ok_or(QuoteError::Math)?;
            if total_with_fees > spendable {
                effective_quote = effective_quote
                    .checked_sub(total_with_fees - spendable)
                    .ok_or(QuoteError::ZeroAmount)?;
            }
            // Exact 1-ULP rule from `buy.ts`: `const inputAmount = effectiveQuote.subn(1);`
            if effective_quote <= 1 {
                return Err(QuoteError::ZeroAmount);
            }
            let input_amount = effective_quote - 1;
            let base_out = base_res
                .checked_mul(input_amount)
                .ok_or(QuoteError::Math)?
                .checked_div(eff_quote_res.checked_add(input_amount).ok_or(QuoteError::Math)?)
                .ok_or(QuoteError::Math)?;
            if base_out == 0 {
                return Err(QuoteError::ZeroAmount);
            }
            if base_out >= base_res {
                return Err(QuoteError::InsufficientLiquidity);
            }
            let total_fee = spendable.saturating_sub(effective_quote);
            Ok(Quote {
                amount_in,
                amount_out: u64::try_from(base_out).map_err(|_| QuoteError::Math)?,
                fee: u64::try_from(total_fee).map_err(|_| QuoteError::Math)?,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_pool(coin_creator_nonzero: bool) -> PumpSwapPool {
        let mut raw = vec![0u8; 300];
        raw[..8].copy_from_slice(&POOL_DISC);
        raw[OFF_BASE_MINT..OFF_BASE_MINT + 32].copy_from_slice(&[1u8; 32]);
        raw[OFF_QUOTE_MINT..OFF_QUOTE_MINT + 32].copy_from_slice(&[2u8; 32]);
        raw[OFF_LP_SUPPLY..OFF_LP_SUPPLY + 8].copy_from_slice(&1_000_000u64.to_le_bytes());
        if coin_creator_nonzero {
            raw[OFF_COIN_CREATOR..OFF_COIN_CREATOR + 32].copy_from_slice(&[9u8; 32]);
        }
        PumpSwapPool::from_accounts(&raw, None, 500_000_000_000_000, 85_000_000_000).unwrap()
    }

    #[test]
    fn buy_exact_quote_in_matches_sdk_subn1_and_ceil_fees() {
        let p = sample_pool(true); // lp=20, proto=5, creator=5 => total=30 bps
        let spendable = 1_000_000_000u64; // 1 SOL
        let q = p.quote_exact_in(spendable, false).unwrap();

        // Manual SDK verification:
        // eff = floor(1_000_000_000 * 10_000 / 10_030) = 997_008_973
        // lp = ceil(997_008_973 * 20 / 10_000) = 1_994_018
        // proto = ceil(997_008_973 * 5 / 10_000) = 498_505
        // creator = ceil(997_008_973 * 5 / 10_000) = 498_505
        // sum = 997_008_973 + 1_994_018 + 498_505 + 498_505 = 1_000_000_001 > 1_000_000_000 (excess = 1!)
        // adjusted eff = 997_008_972, input_amount = eff - 1 = 997_008_971
        let expected_in = 997_008_971u128;
        let expected_base = (500_000_000_000_000u128 * expected_in) / (85_000_000_000u128 + expected_in);
        assert_eq!(q.amount_out, expected_base as u64);
    }

    #[test]
    fn sell_base_input_matches_sdk_ceil_fees_and_bucket_guard() {
        let mut p = sample_pool(false); // coin_creator == [0;32] => lp=20, proto=5, creator=0
        let base_in = 10_000_000_000_000u64;
        let q = p.quote_exact_in(base_in, true).unwrap();

        let gross = (85_000_000_000u128 * base_in as u128) / (500_000_000_000_000u128 + base_in as u128);
        let lp = (gross * 20 + 9_999) / 10_000;
        let proto = (gross * 5 + 9_999) / 10_000;
        assert_eq!(q.amount_out, (gross - lp - proto) as u64);

        // Exhausting real quote reserves after fee buckets fails closed
        p.accrued_fee_buckets = 84_999_999_900;
        assert_eq!(p.quote_exact_in(base_in, true), Err(QuoteError::InsufficientLiquidity));
    }

    #[test]
    fn negative_virtual_quote_reserves_v2_v3_unswept_fees_quote_accurately() {
        let mut raw = vec![0u8; 300];
        raw[..8].copy_from_slice(&POOL_DISC);
        raw[OFF_BASE_MINT..OFF_BASE_MINT + 32].copy_from_slice(&[1u8; 32]);
        raw[OFF_QUOTE_MINT..OFF_QUOTE_MINT + 32].copy_from_slice(&[2u8; 32]);
        raw[OFF_LP_SUPPLY..OFF_LP_SUPPLY + 8].copy_from_slice(&1_000_000u64.to_le_bytes());
        // -50_000_000 lamports (-0.05 SOL) unswept protocol + creator fees in virtual_quote_reserves
        let neg_vqr: i128 = -50_000_000;
        raw[OFF_VIRTUAL_QUOTE_RESERVES..OFF_VIRTUAL_QUOTE_RESERVES + 16]
            .copy_from_slice(&neg_vqr.to_le_bytes());
        raw[OFF_PROTOCOL_FEES..OFF_PROTOCOL_FEES + 8].copy_from_slice(&25_000_000u64.to_le_bytes());
        raw[OFF_CREATOR_FEES..OFF_CREATOR_FEES + 8].copy_from_slice(&25_000_000u64.to_le_bytes());

        let p = PumpSwapPool::from_accounts(&raw, None, 500_000_000_000_000, 85_050_000_000).unwrap();
        assert_eq!(p.virtual_quote_reserves, -50_000_000);
        assert_eq!(p.effective_quote_reserve().unwrap(), 85_000_000_000);
        let q = p.quote_exact_in(1_000_000_000, false).unwrap();
        assert!(q.amount_out > 0);
    }

    #[test]
    fn parses_protocol_fee_recipients_and_fee_config_tiers() {
        let mut gcfg = vec![0u8; 400];
        gcfg[GLOBAL_CFG_OFF_PROTOCOL_FEE_RECIPIENTS..GLOBAL_CFG_OFF_PROTOCOL_FEE_RECIPIENTS + 32]
            .copy_from_slice(&[7u8; 32]);
        gcfg[GLOBAL_CFG_OFF_PROTOCOL_FEE_RECIPIENTS + 32
            ..GLOBAL_CFG_OFF_PROTOCOL_FEE_RECIPIENTS + 64]
            .copy_from_slice(&[8u8; 32]);
        let recips = parse_protocol_fee_recipients(&gcfg).unwrap();
        assert_eq!(recips, vec![[7u8; 32], [8u8; 32]]);

        let mut fcfg = vec![0u8; FEE_CONFIG_OFF_TIERS_START + 2 * FEE_CONFIG_TIER_SIZE];
        fcfg[..8].copy_from_slice(&FEE_CONFIG_DISC);
        fcfg[FEE_CONFIG_OFF_FLAT_FEES..FEE_CONFIG_OFF_FLAT_FEES + 8]
            .copy_from_slice(&25u64.to_le_bytes());
        fcfg[FEE_CONFIG_OFF_FLAT_FEES + 8..FEE_CONFIG_OFF_FLAT_FEES + 16]
            .copy_from_slice(&5u64.to_le_bytes());
        fcfg[FEE_CONFIG_OFF_FLAT_FEES + 16..FEE_CONFIG_OFF_FLAT_FEES + 24]
            .copy_from_slice(&0u64.to_le_bytes());
        fcfg[FEE_CONFIG_OFF_TIERS_LEN..FEE_CONFIG_OFF_TIERS_LEN + 4]
            .copy_from_slice(&2u32.to_le_bytes());
        // Tier 0
        fcfg[FEE_CONFIG_OFF_TIERS_START..FEE_CONFIG_OFF_TIERS_START + 16]
            .copy_from_slice(&0u128.to_le_bytes());
        fcfg[FEE_CONFIG_OFF_TIERS_START + 16..FEE_CONFIG_OFF_TIERS_START + 24]
            .copy_from_slice(&2u64.to_le_bytes());
        fcfg[FEE_CONFIG_OFF_TIERS_START + 24..FEE_CONFIG_OFF_TIERS_START + 32]
            .copy_from_slice(&93u64.to_le_bytes());
        fcfg[FEE_CONFIG_OFF_TIERS_START + 32..FEE_CONFIG_OFF_TIERS_START + 40]
            .copy_from_slice(&30u64.to_le_bytes());
        // Tier 1
        let t1 = FEE_CONFIG_OFF_TIERS_START + FEE_CONFIG_TIER_SIZE;
        fcfg[t1..t1 + 16].copy_from_slice(&1_000_000u128.to_le_bytes());
        fcfg[t1 + 16..t1 + 24].copy_from_slice(&20u64.to_le_bytes());
        fcfg[t1 + 24..t1 + 32].copy_from_slice(&5u64.to_le_bytes());
        fcfg[t1 + 32..t1 + 40].copy_from_slice(&5u64.to_le_bytes());

        let parsed = parse_fee_config_tiers(&fcfg).unwrap();
        assert_eq!(parsed.flat_lp_fee_bps, 25);
        assert_eq!(parsed.flat_protocol_fee_bps, 5);
        assert_eq!(parsed.tiers.len(), 2);
        assert_eq!(parsed.tiers[0].lp_fee_bps, 2);
        assert_eq!(parsed.tiers[0].protocol_fee_bps, 93);
        assert_eq!(parsed.tiers[0].creator_fee_bps, 30);
        assert_eq!(parsed.tiers[1].market_cap_lamports_threshold, 1_000_000);

        // Canonical PumpSwap pool selects tiers vs permissionless pool uses flat_fees
        assert_eq!(parsed.select_fees(Some(2_000_000), true), (20, 5, 5));
        assert_eq!(parsed.select_fees(Some(2_000_000), false), (25, 5, 0));

        // Canonical pool authority check
        let sample_mint = [11u8; 32];
        let pump_prog = crate::pda::from_b58(PUMP_PROGRAM_STR).unwrap();
        let (canonical_creator, _) =
            crate::pda::find_program_address(&[b"pool-authority", &sample_mint], &pump_prog)
                .unwrap();
        assert!(is_canonical_pump_pool(&sample_mint, &canonical_creator));
        assert!(!is_canonical_pump_pool(&sample_mint, &[99u8; 32]));

        // Parse buyback fee recipients (@643..899)
        let mut gcfg_bb = vec![0u8; GLOBAL_CFG_OFF_BUYBACK_FEE_RECIPIENTS + 8 * 32];
        gcfg_bb[GLOBAL_CFG_OFF_BUYBACK_FEE_RECIPIENTS..GLOBAL_CFG_OFF_BUYBACK_FEE_RECIPIENTS + 32]
            .copy_from_slice(&[5u8; 32]);
        gcfg_bb[GLOBAL_CFG_OFF_BUYBACK_FEE_RECIPIENTS + 224
            ..GLOBAL_CFG_OFF_BUYBACK_FEE_RECIPIENTS + 256]
            .copy_from_slice(&[6u8; 32]);
        assert_eq!(
            parse_buyback_fee_recipients(&gcfg_bb).unwrap(),
            vec![[5u8; 32], [6u8; 32]]
        );
    }

    #[test]
    fn mainnet_buy_exact_quote_in_v2_hdngvf_slot_479863804_exact_0_ulp() {
        // Real Mainnet BuyExactQuoteInV2 TX 32wEP8Umn... (slot 479863804, pool HdngvF...):
        // pool_base_token_reserves = 28_961_889_755_808, quote_vault = 908_145_798_523,
        // virtual_quote_reserves = +480_636_169, fees (lp=20, proto=5, creator=50),
        // spendable_quote_in = 3_045_682_929 -> on-chain base_amount_out = 96_037_016_130.
        let mut raw = vec![0u8; 301];
        raw[..8].copy_from_slice(&POOL_DISC);
        raw[OFF_BASE_MINT..OFF_BASE_MINT + 32].copy_from_slice(&[1u8; 32]);
        raw[OFF_QUOTE_MINT..OFF_QUOTE_MINT + 32].copy_from_slice(&[2u8; 32]);
        raw[OFF_LP_SUPPLY..OFF_LP_SUPPLY + 8].copy_from_slice(&1_000_000u64.to_le_bytes());
        raw[OFF_COIN_CREATOR..OFF_COIN_CREATOR + 32].copy_from_slice(&[9u8; 32]);
        let vqr: i128 = 480_636_169;
        raw[OFF_VIRTUAL_QUOTE_RESERVES..OFF_VIRTUAL_QUOTE_RESERVES + 16]
            .copy_from_slice(&vqr.to_le_bytes());

        let mut pool = PumpSwapPool::from_accounts(
            &raw,
            None,
            28_961_889_755_808,
            908_145_798_523,
        )
        .unwrap();
        pool.lp_fee_bps = 20;
        pool.protocol_fee_bps = 5;
        pool.creator_fee_bps = 50;

        let q = pool.quote_exact_in(3_045_682_929, false).unwrap();
        assert_eq!(q.amount_out, 96_037_016_130);
    }

    #[test]
    fn lot3_red_corrupt_fee_config_fails_closed() {
        let mut raw = vec![0u8; 301];
        raw[..8].copy_from_slice(&POOL_DISC);
        raw[OFF_BASE_MINT..OFF_BASE_MINT + 32].copy_from_slice(&[1u8; 32]);
        raw[OFF_QUOTE_MINT..OFF_QUOTE_MINT + 32].copy_from_slice(&[2u8; 32]);
        raw[OFF_LP_SUPPLY..OFF_LP_SUPPLY + 8].copy_from_slice(&1_000_000u64.to_le_bytes());

        let mut gcfg = vec![0u8; 64];
        gcfg[8..40].copy_from_slice(&[7u8; 32]);
        gcfg[40..48].copy_from_slice(&20u64.to_le_bytes());

        let bad_fcfg = vec![0xAAu8; 16];
        let res = PumpSwapPool::from_accounts_with_fee_config(
            &raw,
            Some(&gcfg),
            Some(&bad_fcfg),
            Some(1_000_000_000),
            1_000_000_000,
            1_000_000_000,
        );
        assert!(
            matches!(res, Err(QuoteError::BadAccount(_))),
            "corrupt FeeConfig must fail closed instead of falling back to GlobalConfig, got {res:?}"
        );
    }
}
