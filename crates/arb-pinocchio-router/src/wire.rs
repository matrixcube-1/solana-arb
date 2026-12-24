use pinocchio::error::ProgramError;

pub const WIRE_VERSION: u8 = 1;
pub const FLAG_KAMINO_MODE: u8 = 0x01;
pub const MAX_LEGS: usize = 3;
pub const MAX_HOP_ACCOUNTS: usize = 32;
pub const HEADER_LEN: usize = 28;
pub const LEG_FIXED_LEN: usize = 14;

/// Custom error codes (all >= 0x100 so they are non-zero in Solana u64 error space).
pub const ERR_SWAP_CPI_BASE: u32 = 0x100;
pub const ERR_ZERO_OUTPUT_BASE: u32 = 0x200;
pub const ERR_SLIPPAGE_BELOW_MIN_DELTA: u32 = 0x300;
pub const ERR_KAMINO_REPAY_SHORTFALL: u32 = 0x301;
pub const ERR_INVALID_INPUT: u32 = 0x400;

#[inline(always)]
pub const fn err_invalid_input() -> ProgramError {
    ProgramError::Custom(ERR_INVALID_INPUT)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RouteHeader {
    pub version: u8,
    pub flags: u8,
    pub n_legs: u8,
    pub source_ata_idx: u8,
    pub amount_in: u64,
    pub min_gross_delta: u64,
    pub repay_total: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LegView {
    pub dex_variant: u8,
    pub a_to_b: u8,
    pub prog_idx: u8,
    pub in_ata_idx: u8,
    pub out_ata_idx: u8,
    pub writable_mask: u32,
    pub signer_mask: u32,
    pub acct_count: u8,
    pub acct_indices: [u8; MAX_HOP_ACCOUNTS],
}

impl LegView {
    pub const fn empty() -> Self {
        Self {
            dex_variant: 0,
            a_to_b: 0,
            prog_idx: 0,
            in_ata_idx: 0,
            out_ata_idx: 0,
            writable_mask: 0,
            signer_mask: 0,
            acct_count: 0,
            acct_indices: [0u8; MAX_HOP_ACCOUNTS],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParsedRoute {
    pub header: RouteHeader,
    pub legs: [LegView; MAX_LEGS],
}

#[inline(always)]
fn read_u32_le(data: &[u8], off: usize) -> Result<u32, ProgramError> {
    let end = off.checked_add(4).ok_or_else(err_invalid_input)?;
    data.get(off..end)
        .and_then(|s| <[u8; 4]>::try_from(s).ok())
        .map(u32::from_le_bytes)
        .ok_or_else(err_invalid_input)
}

#[inline(always)]
fn read_u64_le(data: &[u8], off: usize) -> Result<u64, ProgramError> {
    let end = off.checked_add(8).ok_or_else(err_invalid_input)?;
    data.get(off..end)
        .and_then(|s| <[u8; 8]>::try_from(s).ok())
        .map(u64::from_le_bytes)
        .ok_or_else(err_invalid_input)
}

#[inline(never)]
pub fn parse_route(data: &[u8], num_accounts: usize) -> Result<ParsedRoute, ProgramError> {
    if data.len() < HEADER_LEN {
        return Err(err_invalid_input());
    }

    let Some(&[version, flags, n_legs, source_ata_idx]) = data.get(0..4) else {
        return Err(err_invalid_input());
    };
    let amount_in = read_u64_le(data, 4)?;
    let min_gross_delta = read_u64_le(data, 12)?;
    let repay_total = read_u64_le(data, 20)?;

    if version != WIRE_VERSION {
        return Err(err_invalid_input());
    }
    if (flags & !FLAG_KAMINO_MODE) != 0 {
        return Err(err_invalid_input());
    }
    if n_legs != 2 && n_legs != 3 {
        return Err(err_invalid_input());
    }
    if amount_in == 0 {
        return Err(err_invalid_input());
    }
    if (flags & FLAG_KAMINO_MODE) != 0 {
        if repay_total < amount_in {
            return Err(err_invalid_input());
        }
    } else if repay_total != 0 {
        return Err(err_invalid_input());
    }
    if (source_ata_idx as usize) >= num_accounts {
        return Err(err_invalid_input());
    }

    let mut legs = [LegView::empty(); MAX_LEGS];
    let mut offset = HEADER_LEN;

    let mut i = 0usize;
    while i < n_legs as usize {
        let fixed_end = offset
            .checked_add(LEG_FIXED_LEN)
            .ok_or_else(err_invalid_input)?;
        let fixed = data.get(offset..fixed_end).ok_or_else(err_invalid_input)?;
        let &[
            dex_variant,
            a_to_b,
            prog_idx,
            in_ata_idx,
            out_ata_idx,
            _,
            _,
            _,
            _,
            _,
            _,
            _,
            _,
            acct_count,
        ] = fixed
        else {
            return Err(err_invalid_input());
        };
        let writable_mask = read_u32_le(fixed, 5)?;
        let signer_mask = read_u32_le(fixed, 9)?;
        offset = fixed_end;

        if dex_variant > 7 || a_to_b > 1 {
            return Err(err_invalid_input());
        }
        if (prog_idx as usize) >= num_accounts
            || (in_ata_idx as usize) >= num_accounts
            || (out_ata_idx as usize) >= num_accounts
        {
            return Err(err_invalid_input());
        }
        if in_ata_idx == out_ata_idx {
            return Err(err_invalid_input());
        }
        if acct_count == 0 || (acct_count as usize) > MAX_HOP_ACCOUNTS {
            return Err(err_invalid_input());
        }
        if (acct_count as usize) < 32 {
            let valid_mask = (1u32 << acct_count) - 1;
            if (writable_mask & !valid_mask) != 0 || (signer_mask & !valid_mask) != 0 {
                return Err(err_invalid_input());
            }
        }

        let indices_end = offset
            .checked_add(acct_count as usize)
            .ok_or_else(err_invalid_input)?;
        if indices_end > data.len() {
            return Err(err_invalid_input());
        }

        let mut acct_indices = [0u8; MAX_HOP_ACCOUNTS];
        let mut k = 0usize;
        while k < acct_count as usize {
            let idx = *data.get(offset + k).ok_or_else(err_invalid_input)?;
            if (idx as usize) >= num_accounts {
                return Err(err_invalid_input());
            }
            let slot = acct_indices.get_mut(k).ok_or_else(err_invalid_input)?;
            *slot = idx;
            k += 1;
        }
        offset = indices_end;

        let leg_slot = legs.get_mut(i).ok_or_else(err_invalid_input)?;
        *leg_slot = LegView {
            dex_variant,
            a_to_b,
            prog_idx,
            in_ata_idx,
            out_ata_idx,
            writable_mask,
            signer_mask,
            acct_count,
            acct_indices,
        };
        i += 1;
    }

    if offset != data.len() {
        return Err(err_invalid_input());
    }

    let n = n_legs as usize;
    let leg0 = legs.first().ok_or_else(err_invalid_input)?;
    let leg_last = n
        .checked_sub(1)
        .and_then(|idx| legs.get(idx))
        .ok_or_else(err_invalid_input)?;
    if leg0.in_ata_idx != source_ata_idx {
        return Err(err_invalid_input());
    }
    if leg_last.out_ata_idx != source_ata_idx {
        return Err(err_invalid_input());
    }
    if leg0.out_ata_idx == source_ata_idx {
        return Err(err_invalid_input());
    }
    let mut j = 1usize;
    while j < n {
        let prev = legs.get(j - 1).ok_or_else(err_invalid_input)?;
        let curr = legs.get(j).ok_or_else(err_invalid_input)?;
        if curr.in_ata_idx != prev.out_ata_idx {
            return Err(err_invalid_input());
        }
        j += 1;
    }
    if n == 3 {
        let leg1 = legs.get(1).ok_or_else(err_invalid_input)?;
        if leg1.out_ata_idx == source_ata_idx || leg1.out_ata_idx == leg0.out_ata_idx {
            return Err(err_invalid_input());
        }
    }

    Ok(ParsedRoute {
        header: RouteHeader {
            version,
            flags,
            n_legs,
            source_ata_idx,
            amount_in,
            min_gross_delta,
            repay_total,
        },
        legs,
    })
}
