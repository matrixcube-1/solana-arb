//! Constant-product venues: Raydium AMM V4 and Raydium CPMM.
use crate::bytes::*;
use crate::{ExactQuote, Quote, QuoteError};

// ── Raydium AMM V4 ──────────────────────────────────────────────────
// AmmInfo (repr(C, packed), 752 B) — see arb-dex-parsers raydium_v4.rs.
const V4_LEN: usize = 752;
const V4_STATUS: usize = 0;
const V4_SWAP_FEE_NUM: usize = 176;
const V4_SWAP_FEE_DEN: usize = 184;
const V4_NEED_TAKE_PNL_COIN: usize = 192;
const V4_NEED_TAKE_PNL_PC: usize = 200;
const V4_POOL_OPEN_TIME: usize = 224;
pub const V4_OFF_COIN_VAULT: usize = 336;
pub const V4_OFF_PC_VAULT: usize = 368;

/// Raydium AMM V4 pre-state needed by `process_swap_base_in(_v2)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct V4Pool {
    pub status: u64,
    pub swap_fee_numerator: u64,
    pub swap_fee_denominator: u64,
    pub need_take_pnl_coin: u64,
    pub need_take_pnl_pc: u64,
    pub pool_open_time: u64,
    /// Raw SPL balances of coin / pc vault.
    pub coin_vault_amount: u64,
    pub pc_vault_amount: u64,
    /// Block timestamp for the `WaitingTrade` open-time check (None = skip).
    pub now: Option<u64>,
}

impl V4Pool {
    pub fn from_accounts(amm: &[u8], coin_vault: u64, pc_vault: u64) -> Result<Self, QuoteError> {
        if amm.len() < V4_LEN {
            return Err(QuoteError::BadAccount("raydium_v4 AmmInfo length"));
        }
        let r = |o| u64_at(amm, o).ok_or(QuoteError::BadAccount("raydium_v4 read"));
        Ok(Self {
            status: r(V4_STATUS)?,
            swap_fee_numerator: r(V4_SWAP_FEE_NUM)?,
            swap_fee_denominator: r(V4_SWAP_FEE_DEN)?,
            need_take_pnl_coin: r(V4_NEED_TAKE_PNL_COIN)?,
            need_take_pnl_pc: r(V4_NEED_TAKE_PNL_PC)?,
            pool_open_time: r(V4_POOL_OPEN_TIME)?,
            coin_vault_amount: coin_vault,
            pc_vault_amount: pc_vault,
            now: None,
        })
    }
}

impl ExactQuote for V4Pool {
    /// `a_to_b` = coin → pc (`SwapDirection::Coin2PC`).
    fn quote_exact_in(&self, amount_in: u64, a_to_b: bool) -> Result<Quote, QuoteError> {
        if amount_in == 0 {
            return Err(QuoteError::ZeroAmount);
        }
        // AmmStatus::swap_permission: Initialized(1) | SwapOnly(6) | WaitingTrade(7)
        match self.status {
            1 | 6 => {}
            7 => match self.now {
                Some(t) if t >= self.pool_open_time => {}
                _ => return Err(QuoteError::Disabled),
            },
            _ => return Err(QuoteError::Disabled),
        }
        // calc_total_without_take_pnl_no_orderbook: checked_sub → program error
        let pc = self
            .pc_vault_amount
            .checked_sub(self.need_take_pnl_pc)
            .ok_or(QuoteError::Math)?;
        let coin = self
            .coin_vault_amount
            .checked_sub(self.need_take_pnl_coin)
            .ok_or(QuoteError::Math)?;
        if self.swap_fee_denominator == 0 {
            return Err(QuoteError::Math);
        }
        // swap_fee = ceil(amount_in * num / den)   (U128 checked_ceil_div)
        let num = amount_in as u128 * self.swap_fee_numerator as u128;
        let den = self.swap_fee_denominator as u128;
        let fee = num / den + u128::from(num % den != 0);
        let in_after_fee = (amount_in as u128).checked_sub(fee).ok_or(QuoteError::Math)?;
        let (reserve_in, reserve_out) = if a_to_b { (coin, pc) } else { (pc, coin) };
        // amount_out = reserve_out * in / (reserve_in + in)   (floor)
        let denom = reserve_in as u128 + in_after_fee;
        if denom == 0 {
            return Err(QuoteError::Math);
        }
        let out = reserve_out as u128 * in_after_fee / denom;
        if out == 0 {
            return Err(QuoteError::ZeroAmount);
        }
        // program: `swap_amount_out >= total_*_without_take_pnl` → error
        if out >= reserve_out as u128 {
            return Err(QuoteError::InsufficientLiquidity);
        }
        Ok(Quote { amount_in, amount_out: out as u64, fee: fee as u64 })
    }
}

// ── Raydium CPMM (raydium-cp-swap) ──────────────────────────────────
const CPMM_POOL_LEN: usize = 637;
const CPMM_POOL_DISC: [u8; 8] = [247, 237, 227, 245, 215, 195, 222, 70];
const CPMM_CONFIG_DISC: [u8; 8] = [218, 244, 33, 104, 203, 203, 43, 111];
pub const CPMM_FEE_DENOMINATOR: u64 = 1_000_000;
pub const CPMM_OFF_AMM_CONFIG: usize = 8;
pub const CPMM_OFF_VAULT_0: usize = 72;
pub const CPMM_OFF_VAULT_1: usize = 104;

/// PoolState (repr(C, packed)) + AmmConfig (borsh) fields used by
/// `swap_base_input`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CpmmPool {
    pub amm_config: [u8; 32],
    pub status: u8,
    pub protocol_fees_token_0: u64,
    pub protocol_fees_token_1: u64,
    pub fund_fees_token_0: u64,
    pub fund_fees_token_1: u64,
    pub creator_fees_token_0: u64,
    pub creator_fees_token_1: u64,
    pub open_time: u64,
    pub creator_fee_on: u8,
    pub enable_creator_fee: bool,
    pub token_0_is_2022: bool,
    pub token_1_is_2022: bool,
    /// Explicitly certified `0-bps` transfer-fee Token-2022 mint (via `token2022_shield`).
    pub verified_zero_fee_2022: bool,
    // AmmConfig
    pub trade_fee_rate: u64,
    pub protocol_fee_rate: u64,
    pub fund_fee_rate: u64,
    pub creator_fee_rate: u64,
    // raw vault balances
    pub vault_0: u64,
    pub vault_1: u64,
    pub now: Option<u64>,
}

const TOKEN_2022: [u8; 32] = [
    6, 221, 246, 225, 238, 117, 143, 222, 24, 66, 93, 188, 228, 108, 205, 218, 182, 26, 252, 77,
    131, 185, 13, 39, 254, 189, 249, 40, 216, 161, 139, 252,
];

impl CpmmPool {
    pub fn from_accounts(
        pool: &[u8],
        config: &[u8],
        vault_0: u64,
        vault_1: u64,
    ) -> Result<Self, QuoteError> {
        if pool.len() < CPMM_POOL_LEN || !disc_ok(pool, &CPMM_POOL_DISC) {
            return Err(QuoteError::BadAccount("raydium_cpmm PoolState"));
        }
        if !disc_ok(config, &CPMM_CONFIG_DISC) || config.len() < 116 {
            return Err(QuoteError::BadAccount("raydium_cpmm AmmConfig"));
        }
        let e = QuoteError::BadAccount("raydium_cpmm read");
        let cfg_key = key_at(pool, 8).ok_or(e)?;
        Ok(Self {
            amm_config: cfg_key,
            status: u8_at(pool, 329).ok_or(e)?,
            protocol_fees_token_0: u64_at(pool, 341).ok_or(e)?,
            protocol_fees_token_1: u64_at(pool, 349).ok_or(e)?,
            fund_fees_token_0: u64_at(pool, 357).ok_or(e)?,
            fund_fees_token_1: u64_at(pool, 365).ok_or(e)?,
            open_time: u64_at(pool, 373).ok_or(e)?,
            creator_fee_on: u8_at(pool, 389).ok_or(e)?,
            enable_creator_fee: u8_at(pool, 390).ok_or(e)? != 0,
            creator_fees_token_0: u64_at(pool, 397).ok_or(e)?,
            creator_fees_token_1: u64_at(pool, 405).ok_or(e)?,
            token_0_is_2022: key_at(pool, 232).ok_or(e)? == TOKEN_2022,
            token_1_is_2022: key_at(pool, 264).ok_or(e)? == TOKEN_2022,
            verified_zero_fee_2022: false,
            trade_fee_rate: u64_at(config, 12).ok_or(e)?,
            protocol_fee_rate: u64_at(config, 20).ok_or(e)?,
            fund_fee_rate: u64_at(config, 28).ok_or(e)?,
            creator_fee_rate: u64_at(config, 108).ok_or(e)?,
            vault_0,
            vault_1,
            now: None,
        })
    }

    pub const fn with_verified_zero_fee_2022(mut self, verified: bool) -> Self {
        self.verified_zero_fee_2022 = verified;
        self
    }

    /// `vault_amount_without_fee`
    pub fn swap_reserves(&self) -> Result<(u64, u64), QuoteError> {
        let f0 = self
            .protocol_fees_token_0
            .checked_add(self.fund_fees_token_0)
            .and_then(|x| x.checked_add(self.creator_fees_token_0))
            .ok_or(QuoteError::Math)?;
        let f1 = self
            .protocol_fees_token_1
            .checked_add(self.fund_fees_token_1)
            .and_then(|x| x.checked_add(self.creator_fees_token_1))
            .ok_or(QuoteError::Math)?;
        Ok((
            self.vault_0.checked_sub(f0).ok_or(QuoteError::Math)?,
            self.vault_1.checked_sub(f1).ok_or(QuoteError::Math)?,
        ))
    }
}

fn ceil_div(a: u128, num: u128, den: u128) -> Option<u128> {
    if den == 0 {
        return None;
    }
    a.checked_mul(num)?.checked_add(den)?.checked_sub(1)?.checked_div(den)
}

impl ExactQuote for CpmmPool {
    /// `a_to_b` = token_0 → token_1 (`TradeDirection::ZeroForOne`).
    fn quote_exact_in(&self, amount_in: u64, a_to_b: bool) -> Result<Quote, QuoteError> {
        // get_status_by_bit(Swap): bit 2 set = disabled; open_time gate
        if self.status & (1 << 2) != 0 {
            return Err(QuoteError::Disabled);
        }
        if let Some(now) = self.now {
            if now < self.open_time {
                return Err(QuoteError::Disabled);
            }
        }
        if amount_in == 0 {
            return Err(QuoteError::ZeroAmount);
        }
        if (self.token_0_is_2022 || self.token_1_is_2022) && !self.verified_zero_fee_2022 {
            return Err(QuoteError::Unsupported("raydium_cpmm token-2022 transfer fee"));
        }
        let (r0, r1) = self.swap_reserves()?;
        if r0 == 0 || r1 == 0 {
            return Err(QuoteError::InsufficientLiquidity);
        }
        let (rin, rout) = if a_to_b { (r0, r1) } else { (r1, r0) };
        // CreatorFeeOn: 0 BothToken, 1 OnlyToken0, 2 OnlyToken1
        let creator_on_input = match self.creator_fee_on {
            0 => true,
            1 => a_to_b,
            2 => !a_to_b,
            _ => return Err(QuoteError::BadAccount("cpmm creator_fee_on")),
        };
        let creator_rate = if self.enable_creator_fee { self.creator_fee_rate } else { 0 };
        let d = CPMM_FEE_DENOMINATOR as u128;
        let input = amount_in as u128;
        let (in_less_fees, charged_fee) = if creator_on_input {
            let total_rate = (self.trade_fee_rate as u128)
                .checked_add(creator_rate as u128)
                .ok_or(QuoteError::Math)?;
            let total = ceil_div(input, total_rate, d).ok_or(QuoteError::Math)?;
            (input.checked_sub(total).ok_or(QuoteError::Math)?, total)
        } else {
            let t = ceil_div(input, self.trade_fee_rate as u128, d).ok_or(QuoteError::Math)?;
            (input.checked_sub(t).ok_or(QuoteError::Math)?, t)
        };
        // ConstantProductCurve::swap_base_input_without_fees
        let swapped = in_less_fees
            .checked_mul(rout as u128)
            .and_then(|n| n.checked_div(rin as u128 + in_less_fees))
            .ok_or(QuoteError::Math)?;
        let out = if creator_on_input {
            swapped
        } else {
            let c = ceil_div(swapped, creator_rate as u128, d).ok_or(QuoteError::Math)?;
            swapped.checked_sub(c).ok_or(QuoteError::Math)?
        };
        // new_output_vault_amount = rout - swapped must stay strictly > 0
        if swapped >= rout as u128 {
            return Err(QuoteError::InsufficientLiquidity);
        }
        if out == 0 {
            return Err(QuoteError::ZeroAmount); // require_gt!(amount_received, 0)
        }
        Ok(Quote { amount_in, amount_out: out as u64, fee: charged_fee as u64 })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v4(coin: u64, pc: u64) -> V4Pool {
        V4Pool {
            status: 6,
            swap_fee_numerator: 25,
            swap_fee_denominator: 10_000,
            need_take_pnl_coin: 0,
            need_take_pnl_pc: 0,
            pool_open_time: 0,
            coin_vault_amount: coin,
            pc_vault_amount: pc,
            now: None,
        }
    }

    #[test]
    fn v4_fee_is_ceil_and_out_is_floor() {
        // in=1001: fee = ceil(1001*25/10000)=ceil(2.5025)=3 → 998 in
        let q = v4(1_000_000, 2_000_000).quote_exact_in(1001, true).unwrap();
        assert_eq!(q.fee, 3);
        assert_eq!(q.amount_out, (2_000_000u128 * 998 / (1_000_000 + 998)) as u64);
    }

    #[test]
    fn v4_need_take_pnl_is_deducted() {
        let mut p = v4(1_000_000, 2_000_000);
        p.need_take_pnl_pc = 1_000_000;
        let q = p.quote_exact_in(10_000, true).unwrap();
        let fee = 25u128; // ceil(10000*25/10000)=25
        assert_eq!(q.amount_out, (1_000_000u128 * (10_000 - fee) / (1_000_000 + 10_000 - fee)) as u64);
        p.need_take_pnl_coin = 2_000_000; // > vault → program checked_sub error
        assert_eq!(p.quote_exact_in(10_000, true), Err(QuoteError::Math));
    }

    #[test]
    fn v4_status_gate() {
        let mut p = v4(1_000_000, 2_000_000);
        p.status = 4;
        assert_eq!(p.quote_exact_in(10, true), Err(QuoteError::Disabled));
        p.status = 7;
        p.pool_open_time = 100;
        p.now = Some(99);
        assert_eq!(p.quote_exact_in(10_000, true), Err(QuoteError::Disabled));
        p.now = Some(100);
        assert!(p.quote_exact_in(10_000, true).is_ok());
    }

    fn cpmm(v0: u64, v1: u64) -> CpmmPool {
        CpmmPool {
            amm_config: [0; 32],
            status: 0,
            protocol_fees_token_0: 0,
            protocol_fees_token_1: 0,
            fund_fees_token_0: 0,
            fund_fees_token_1: 0,
            creator_fees_token_0: 0,
            creator_fees_token_1: 0,
            open_time: 0,
            creator_fee_on: 0,
            enable_creator_fee: false,
            token_0_is_2022: false,
            token_1_is_2022: false,
            verified_zero_fee_2022: false,
            trade_fee_rate: 2500,
            protocol_fee_rate: 120_000,
            fund_fee_rate: 40_000,
            creator_fee_rate: 0,
            vault_0: v0,
            vault_1: v1,
            now: None,
        }
    }

    #[test]
    fn cpmm_reserves_exclude_accrued_fees_and_fee_rate_from_config() {
        let mut p = cpmm(1_000_100, 5_000_000);
        p.protocol_fees_token_0 = 60;
        p.fund_fees_token_0 = 40;
        // trade fee 0.25% (2500/1e6): in=10_000 → ceil(25) = 25
        let q = p.quote_exact_in(10_000, true).unwrap();
        assert_eq!(q.fee, 25);
        assert_eq!(q.amount_out, (9_975u128 * 5_000_000 / (1_000_000 + 9_975)) as u64);
        // a 1% tier (10_000/1e6) is read from config, not hard-coded 25 bps
        p.trade_fee_rate = 10_000;
        let q = p.quote_exact_in(10_000, true).unwrap();
        assert_eq!(q.fee, 100);
    }

    #[test]
    fn cpmm_creator_fee_on_output() {
        let mut p = cpmm(1_000_000, 1_000_000);
        p.enable_creator_fee = true;
        p.creator_fee_rate = 1000; // 0.1%
        p.creator_fee_on = 2; // only token1 → a_to_b: creator fee on OUTPUT
        let q = p.quote_exact_in(10_000, true).unwrap();
        let swapped = 9_975u128 * 1_000_000 / (1_000_000 + 9_975);
        let creator = (swapped * 1000 + 999_999) / 1_000_000;
        assert_eq!(q.amount_out as u128, swapped - creator);
        // b_to_a → creator fee on input: total=ceil(in*(2500+1000)/1e6)
        let q = p.quote_exact_in(10_000, false).unwrap();
        let total = (10_000u128 * 3500 + 999_999) / 1_000_000; // 35
        let _creator = total * 1000 / 3500; // 10
        assert_eq!(q.fee as u128, total);
        assert_eq!(q.amount_out as u128, (10_000 - total) * 1_000_000 / (1_000_000 + 10_000 - total));
    }

    #[test]
    fn cpmm_swap_disabled_bit() {
        let mut p = cpmm(1_000_000, 1_000_000);
        p.status = 0b100;
        assert_eq!(p.quote_exact_in(100, true), Err(QuoteError::Disabled));
    }

    #[test]
    fn cpmm_rejects_token_2022_transfer_fee() {
        let mut p = cpmm(1_000_000, 1_000_000);
        p.token_0_is_2022 = true;
        assert_eq!(
            p.quote_exact_in(100, true),
            Err(QuoteError::Unsupported("raydium_cpmm token-2022 transfer fee"))
        );
        let spl_q = cpmm(1_000_000, 1_000_000).quote_exact_in(10_000, true).unwrap();
        let verified_q = p.with_verified_zero_fee_2022(true).quote_exact_in(10_000, true).unwrap();
        assert_eq!(verified_q, spl_q);
    }
}
