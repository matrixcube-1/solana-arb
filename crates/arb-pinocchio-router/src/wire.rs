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
    let slice = data.get(off..end).ok_or_else(err_invalid_input)?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

#[inline(always)]
fn read_u64_le(data: &[u8], off: usize) -> Result<u64, ProgramError> {
    let end = off.checked_add(8).ok_or_else(err_invalid_input)?;
    let slice = data.get(off..end).ok_or_else(err_invalid_input)?;
    Ok(u64::from_le_bytes([
        slice[0], slice[1], slice[2], slice[3], slice[4], slice[5], slice[6], slice[7],
    ]))
}

pub fn parse_route(data: &[u8], num_accounts: usize) -> Result<ParsedRoute, ProgramError> {
    if data.len() < HEADER_LEN {
        return Err(err_invalid_input());
    }

    let version = data[0];
    let flags = data[1];
    let n_legs = data[2];
    let source_ata_idx = data[3];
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

    for leg_slot in legs.iter_mut().take(n_legs as usize) {
        let fixed_end = offset
            .checked_add(LEG_FIXED_LEN)
            .ok_or_else(err_invalid_input)?;
        if fixed_end > data.len() {
            return Err(err_invalid_input());
        }

        let dex_variant = data[offset];
        let a_to_b = data[offset + 1];
        let prog_idx = data[offset + 2];
        let in_ata_idx = data[offset + 3];
        let out_ata_idx = data[offset + 4];
        let writable_mask = read_u32_le(data, offset + 5)?;
        let signer_mask = read_u32_le(data, offset + 9)?;
        let acct_count = data[offset + 13];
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
        for (k, slot) in acct_indices.iter_mut().take(acct_count as usize).enumerate() {
            let idx = data[offset + k];
            if (idx as usize) >= num_accounts {
                return Err(err_invalid_input());
            }
            *slot = idx;
        }
        offset = indices_end;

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
    }

    if offset != data.len() {
        return Err(err_invalid_input());
    }

    let n = n_legs as usize;
    if legs[0].in_ata_idx != source_ata_idx {
        return Err(err_invalid_input());
    }
    if legs[n - 1].out_ata_idx != source_ata_idx {
        return Err(err_invalid_input());
    }
    if legs[0].out_ata_idx == source_ata_idx {
        return Err(err_invalid_input());
    }
    for i in 1..n {
        if legs[i].in_ata_idx != legs[i - 1].out_ata_idx {
            return Err(err_invalid_input());
        }
    }
    if n == 3
        && (legs[1].out_ata_idx == source_ata_idx || legs[1].out_ata_idx == legs[0].out_ata_idx)
    {
        return Err(err_invalid_input());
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
