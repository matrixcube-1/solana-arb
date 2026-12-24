use core::mem::MaybeUninit;
use pinocchio::{
    cpi::invoke_with_bounds,
    error::ProgramError,
    instruction::{InstructionAccount, InstructionView},
    AccountView, Address, ProgramResult,
};

use crate::dex::{
    encode_swap_ix_data, expected_program_id, TOKEN_2022_PROGRAM_ID, TOKEN_PROGRAM_ID,
};
use crate::wire::{
    err_invalid_input, parse_route, LegView, ERR_KAMINO_REPAY_SHORTFALL,
    ERR_SLIPPAGE_BELOW_MIN_DELTA, ERR_SWAP_CPI_BASE, ERR_ZERO_OUTPUT_BASE, FLAG_KAMINO_MODE,
    MAX_HOP_ACCOUNTS,
};

pub const MIN_TOKEN_ACCOUNT_LEN: usize = 165;

pub trait HopInvoker {
    fn invoke_hop(
        &self,
        leg_idx: u32,
        accounts: &[AccountView],
        leg: &LegView,
        ix_data: &[u8],
    ) -> ProgramResult;
}

pub struct PinocchioCpiInvoker;

impl HopInvoker for PinocchioCpiInvoker {
    fn invoke_hop(
        &self,
        leg_idx: u32,
        accounts: &[AccountView],
        leg: &LegView,
        ix_data: &[u8],
    ) -> ProgramResult {
        invoke_hop_cpi(leg_idx, accounts, leg, ix_data)
    }
}

#[inline(never)]
pub fn invoke_hop_cpi(
    leg_idx: u32,
    accounts: &[AccountView],
    leg: &LegView,
    ix_data: &[u8],
) -> ProgramResult {
    let n = leg.acct_count as usize;
    if n == 0 || n > MAX_HOP_ACCOUNTS {
        return Err(err_invalid_input());
    }

    let mut hop_views = [const { MaybeUninit::<AccountView>::uninit() }; MAX_HOP_ACCOUNTS];
    let mut hop_metas = [const { MaybeUninit::<InstructionAccount>::uninit() }; MAX_HOP_ACCOUNTS];

    let mut k = 0usize;
    while k < n {
        let idx = *leg.acct_indices.get(k).ok_or_else(err_invalid_input)? as usize;
        let acc = accounts.get(idx).ok_or_else(err_invalid_input)?;
        let is_w = ((leg.writable_mask >> k) & 1) != 0;
        let is_s = ((leg.signer_mask >> k) & 1) != 0;
        hop_views
            .get_mut(k)
            .ok_or_else(err_invalid_input)?
            .write(*acc);
        hop_metas
            .get_mut(k)
            .ok_or_else(err_invalid_input)?
            .write(InstructionAccount::new(acc.address(), is_w, is_s));
        k += 1;
    }

    // SAFETY: indices `0..n` were initialized above and `MaybeUninit<T>` has identical
    // size and alignment to `T`. Neither `AccountView` nor `InstructionAccount` implements Drop.
    let views_slice =
        unsafe { core::slice::from_raw_parts(hop_views.as_ptr() as *const AccountView, n) };
    let metas_slice = unsafe {
        core::slice::from_raw_parts(hop_metas.as_ptr() as *const InstructionAccount, n)
    };

    let prog_acc = accounts
        .get(leg.prog_idx as usize)
        .ok_or_else(err_invalid_input)?;
    let ix = InstructionView {
        program_id: prog_acc.address(),
        data: ix_data,
        accounts: metas_slice,
    };

    invoke_with_bounds::<MAX_HOP_ACCOUNTS, AccountView>(&ix, views_slice)
        .map_err(|_| ProgramError::Custom(ERR_SWAP_CPI_BASE + leg_idx))
}

pub const SPL_MULTISIG_LEN: usize = 355;
pub const ACCOUNT_STATE_INITIALIZED: u8 = 1;
pub const TOKEN_2022_ACCOUNT_TYPE_ACCOUNT: u8 = 2;

#[inline(always)]
fn is_spl_token_account(acc: &AccountView) -> bool {
    let len = acc.data_len();
    (acc.owned_by(&TOKEN_PROGRAM_ID) || acc.owned_by(&TOKEN_2022_PROGRAM_ID))
        && len >= MIN_TOKEN_ACCOUNT_LEN
        && len != SPL_MULTISIG_LEN
}

#[inline(always)]
fn check_token_account_header(data: &[u8]) -> Result<(), ProgramError> {
    if data.get(108) != Some(&ACCOUNT_STATE_INITIALIZED) {
        return Err(err_invalid_input());
    }
    if data.len() > MIN_TOKEN_ACCOUNT_LEN
        && data.get(MIN_TOKEN_ACCOUNT_LEN) != Some(&TOKEN_2022_ACCOUNT_TYPE_ACCOUNT)
    {
        return Err(err_invalid_input());
    }
    Ok(())
}

#[inline(always)]
fn read_token_account_fields(acc: &AccountView) -> Result<([u8; 32], [u8; 32], u64), ProgramError> {
    if !is_spl_token_account(acc) {
        return Err(err_invalid_input());
    }
    let data = acc.try_borrow()?;
    check_token_account_header(&data)?;
    let mint: [u8; 32] = data
        .get(0..32)
        .and_then(|s| <[u8; 32]>::try_from(s).ok())
        .ok_or_else(err_invalid_input)?;
    let owner: [u8; 32] = data
        .get(32..64)
        .and_then(|s| <[u8; 32]>::try_from(s).ok())
        .ok_or_else(err_invalid_input)?;
    let amount = data
        .get(64..72)
        .and_then(|s| <[u8; 8]>::try_from(s).ok())
        .map(u64::from_le_bytes)
        .ok_or_else(err_invalid_input)?;
    Ok((mint, owner, amount))
}

#[inline(always)]
fn read_token_amount(acc: &AccountView) -> Result<u64, ProgramError> {
    if !is_spl_token_account(acc) {
        return Err(err_invalid_input());
    }
    let data = acc.try_borrow()?;
    check_token_account_header(&data)?;
    data.get(64..72)
        .and_then(|s| <[u8; 8]>::try_from(s).ok())
        .map(u64::from_le_bytes)
        .ok_or_else(err_invalid_input)
}

pub fn execute(
    program_id: &Address,
    accounts: &[AccountView],
    instruction_data: &[u8],
) -> ProgramResult {
    execute_with_invoker(program_id, accounts, instruction_data, &PinocchioCpiInvoker)
}

pub fn execute_with_invoker<I: HopInvoker>(
    _program_id: &Address,
    accounts: &[AccountView],
    instruction_data: &[u8],
    invoker: &I,
) -> ProgramResult {
    let parsed = parse_route(instruction_data, accounts.len())?;
    let n_legs = parsed.header.n_legs as usize;

    let source_ata = accounts
        .get(parsed.header.source_ata_idx as usize)
        .ok_or_else(err_invalid_input)?;
    if !source_ata.is_writable() {
        return Err(err_invalid_input());
    }
    let (source_mint, source_owner, start_balance) = read_token_account_fields(source_ata)?;

    let mut owner_signed = false;
    for acc in accounts {
        if acc.is_signer() && acc.address().as_ref() == &source_owner {
            owner_signed = true;
            break;
        }
    }
    if !owner_signed {
        return Err(err_invalid_input());
    }

    let source_addr = *source_ata.address();
    let mut cached_inter: [Option<(Address, [u8; 32], [u8; 32])>; 2] = [None; 2];
    let mut cached_inter_count = 0usize;

    let mut read_cached_token_fields = |acc: &AccountView| -> Result<([u8; 32], [u8; 32]), ProgramError> {
        let addr = *acc.address();
        if addr == source_addr {
            return Ok((source_mint, source_owner));
        }
        let mut idx = 0usize;
        while idx < cached_inter_count {
            if let Some((c_addr, c_mint, c_owner)) = cached_inter[idx] {
                if c_addr == addr {
                    return Ok((c_mint, c_owner));
                }
            }
            idx += 1;
        }
        let (mint, owner, _) = read_token_account_fields(acc)?;
        if let Some(slot) = cached_inter.get_mut(cached_inter_count) {
            *slot = Some((addr, mint, owner));
            cached_inter_count += 1;
        }
        Ok((mint, owner))
    };

    for i in 0..n_legs {
        let leg = parsed.legs.get(i).ok_or_else(err_invalid_input)?;
        let expected_prog = expected_program_id(leg.dex_variant).ok_or_else(err_invalid_input)?;
        let prog_acc = accounts
            .get(leg.prog_idx as usize)
            .ok_or_else(err_invalid_input)?;
        if prog_acc.address() != expected_prog || !prog_acc.executable() {
            return Err(err_invalid_input());
        }

        let in_ata = accounts
            .get(leg.in_ata_idx as usize)
            .ok_or_else(err_invalid_input)?;
        let out_ata = accounts
            .get(leg.out_ata_idx as usize)
            .ok_or_else(err_invalid_input)?;
        if !in_ata.is_writable() || !out_ata.is_writable() {
            return Err(err_invalid_input());
        }
        if in_ata.address() == out_ata.address() {
            return Err(err_invalid_input());
        }

        let (in_mint, in_owner) = read_cached_token_fields(in_ata)?;
        let (out_mint, out_owner) = read_cached_token_fields(out_ata)?;
        if in_owner != source_owner || out_owner != source_owner || in_mint == out_mint {
            return Err(err_invalid_input());
        }
        if i == 0 && in_mint != source_mint {
            return Err(err_invalid_input());
        }
        if i + 1 < n_legs && out_ata.address() == source_ata.address() {
            return Err(err_invalid_input());
        }
        if i + 1 == n_legs && out_mint != source_mint {
            return Err(err_invalid_input());
        }

        for k in 0..(leg.acct_count as usize) {
            let acc_idx = *leg.acct_indices.get(k).ok_or_else(err_invalid_input)? as usize;
            let acc = accounts.get(acc_idx).ok_or_else(err_invalid_input)?;
            if ((leg.writable_mask >> k) & 1) != 0 && !acc.is_writable() {
                return Err(err_invalid_input());
            }
            if ((leg.signer_mask >> k) & 1) != 0 && !acc.is_signer() {
                return Err(err_invalid_input());
            }
        }
    }

    if n_legs == 3 {
        let leg0 = parsed.legs.first().ok_or_else(err_invalid_input)?;
        let leg1 = parsed.legs.get(1).ok_or_else(err_invalid_input)?;
        let inter0 = accounts
            .get(leg0.out_ata_idx as usize)
            .ok_or_else(err_invalid_input)?;
        let inter1 = accounts
            .get(leg1.out_ata_idx as usize)
            .ok_or_else(err_invalid_input)?;
        if inter0.address() == inter1.address() {
            return Err(err_invalid_input());
        }
    }

    let mut cur_in = parsed.header.amount_in;
    let mut ix_buf = [0u8; 48];
    let mut last_out_after = None;
    let mut last_out_is_source = false;

    for i in 0..n_legs {
        let leg = parsed.legs.get(i).ok_or_else(err_invalid_input)?;
        let out_ata = accounts
            .get(leg.out_ata_idx as usize)
            .ok_or_else(err_invalid_input)?;
        let before = read_token_amount(out_ata)?;
        let ix_data = encode_swap_ix_data(leg.dex_variant, leg.a_to_b, cur_in, &mut ix_buf)?;

        invoker.invoke_hop(i as u32, accounts, leg, ix_data)?;

        let after = read_token_amount(out_ata)?;
        let delta = after
            .checked_sub(before)
            .ok_or(ProgramError::Custom(ERR_ZERO_OUTPUT_BASE + i as u32))?;
        if delta == 0 {
            return Err(ProgramError::Custom(ERR_ZERO_OUTPUT_BASE + i as u32));
        }
        cur_in = delta;
        if i + 1 == n_legs {
            last_out_after = Some(after);
            last_out_is_source = leg.out_ata_idx == parsed.header.source_ata_idx
                || out_ata.address() == source_ata.address();
        }
    }

    let end_balance = match (last_out_is_source, last_out_after) {
        (true, Some(after)) => after,
        _ => read_token_amount(source_ata)?,
    };
    if (parsed.header.flags & FLAG_KAMINO_MODE) != 0 {
        let pre_borrow = start_balance
            .checked_sub(parsed.header.amount_in)
            .ok_or(ProgramError::Custom(ERR_KAMINO_REPAY_SHORTFALL))?;
        let final_out = end_balance
            .checked_sub(pre_borrow)
            .ok_or(ProgramError::Custom(ERR_KAMINO_REPAY_SHORTFALL))?;
        if final_out < parsed.header.repay_total {
            return Err(ProgramError::Custom(ERR_KAMINO_REPAY_SHORTFALL));
        }
    }

    let gross_delta = end_balance
        .checked_sub(start_balance)
        .ok_or(ProgramError::Custom(ERR_SLIPPAGE_BELOW_MIN_DELTA))?;
    if gross_delta < parsed.header.min_gross_delta {
        return Err(ProgramError::Custom(ERR_SLIPPAGE_BELOW_MIN_DELTA));
    }

    Ok(())
}
