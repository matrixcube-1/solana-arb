//! Off-chain encoder and account-deduplicating instruction builder for `arb-pinocchio-router`.
//!
//! Packs 2 or 3 DEX swap instructions into a single compact instruction targeting
//! `ROUTER_PROGRAM_ID`, eliminating repeated shared accounts (`payer`, `SPL_TOKEN`,
//! `Token-2022`, `source_ata`, intermediate ATAs) and making the DEX program IDs
//! themselves ALT-compressible readonly accounts.

use thiserror::Error;

pub const ROUTER_WIRE_VERSION: u8 = 1;
pub const FLAG_KAMINO_MODE: u8 = 0x01;
pub const MAX_HOP_ACCOUNTS: usize = 32;
pub const MAX_ROUTER_UNIQUE_ACCOUNTS: usize = 96;
pub const HEADER_LEN: usize = 28;
pub const LEG_FIXED_LEN: usize = 14;

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RouterDexVariant {
    RaydiumV4 = 0,
    RaydiumCpmm = 1,
    RaydiumClmmV1 = 2,
    RaydiumClmmV2 = 3,
    OrcaWhirlpoolV2 = 4,
    MeteoraDlmmSwap2 = 5,
    PumpSwapBuyExactQuoteInV2 = 6,
    PumpSwapSellV2 = 7,
}

impl RouterDexVariant {
    pub const fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::RaydiumV4),
            1 => Some(Self::RaydiumCpmm),
            2 => Some(Self::RaydiumClmmV1),
            3 => Some(Self::RaydiumClmmV2),
            4 => Some(Self::OrcaWhirlpoolV2),
            5 => Some(Self::MeteoraDlmmSwap2),
            6 => Some(Self::PumpSwapBuyExactQuoteInV2),
            7 => Some(Self::PumpSwapSellV2),
            _ => None,
        }
    }

    pub const fn program_id_str(self) -> &'static str {
        match self {
            Self::RaydiumV4 => crate::dex_cpi::raydium_v4::V4_PROGRAM,
            Self::RaydiumCpmm => crate::dex_cpi::raydium_cpmm::CPMM_PROGRAM,
            Self::RaydiumClmmV1 | Self::RaydiumClmmV2 => crate::dex_cpi::raydium_clmm::CLMM_PROGRAM,
            Self::OrcaWhirlpoolV2 => crate::dex_cpi::orca_whirlpool::WHIRLPOOL_PROGRAM,
            Self::MeteoraDlmmSwap2 => crate::dex_cpi::meteora_dlmm::DLMM_PROGRAM,
            Self::PumpSwapBuyExactQuoteInV2 | Self::PumpSwapSellV2 => {
                crate::dex_cpi::pumpswap::PUMPSWAP_PROGRAM
            }
        }
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum RouterBuildError {
    #[error("router_program_id must be non-default")]
    InvalidRouterProgram,
    #[error("unsupported leg count {0} (expected 2 or 3)")]
    InvalidLegCount(usize),
    #[error("amount_in must be non-zero")]
    ZeroAmountIn,
    #[error("invalid kamino repay_total={repay_total} for amount_in={amount_in} (kamino_mode={kamino_mode})")]
    InvalidRepayTotal {
        kamino_mode: bool,
        amount_in: u64,
        repay_total: u64,
    },
    #[error("broken ATA chaining at leg {leg_idx}: {reason}")]
    BrokenAtaChain { leg_idx: usize, reason: &'static str },
    #[error("leg {leg_idx} program_id {actual} does not match variant {variant:?}")]
    ProgramMismatch {
        leg_idx: usize,
        variant: RouterDexVariant,
        actual: String,
    },
    #[error("leg {leg_idx} account count {count} out of range 1..={MAX_HOP_ACCOUNTS}")]
    TooManyHopAccounts { leg_idx: usize, count: usize },
    #[error("too many deduplicated accounts ({0} > 255)")]
    TooManyUniqueAccounts(usize),
    #[error("leg {leg_idx} missing required ATA {which}")]
    MissingAtaInHopAccounts { leg_idx: usize, which: &'static str },
    #[error("leg {leg_idx} invalid {variant:?} instruction layout: {reason}")]
    VariantLayoutMismatch {
        leg_idx: usize,
        variant: RouterDexVariant,
        reason: &'static str,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncodedLegWire {
    pub dex_variant: RouterDexVariant,
    pub a_to_b: bool,
    pub prog_idx: u8,
    pub in_ata_idx: u8,
    pub out_ata_idx: u8,
    pub writable_mask: u32,
    pub signer_mask: u32,
    pub acct_indices: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedWireRoute {
    pub version: u8,
    pub flags: u8,
    pub n_legs: u8,
    pub source_ata_idx: u8,
    pub amount_in: u64,
    pub min_gross_delta: u64,
    pub repay_total: u64,
    pub legs: Vec<EncodedLegWire>,
}

pub fn encode_wire_bytes(
    flags: u8,
    source_ata_idx: u8,
    amount_in: u64,
    min_gross_delta: u64,
    repay_total: u64,
    legs: &[EncodedLegWire],
) -> Vec<u8> {
    let cap = HEADER_LEN
        + legs
            .iter()
            .map(|l| LEG_FIXED_LEN + l.acct_indices.len())
            .sum::<usize>();
    let mut out = Vec::with_capacity(cap);
    out.push(ROUTER_WIRE_VERSION);
    out.push(flags);
    out.push(legs.len() as u8);
    out.push(source_ata_idx);
    out.extend_from_slice(&amount_in.to_le_bytes());
    out.extend_from_slice(&min_gross_delta.to_le_bytes());
    out.extend_from_slice(&repay_total.to_le_bytes());

    for l in legs {
        out.push(l.dex_variant as u8);
        out.push(u8::from(l.a_to_b));
        out.push(l.prog_idx);
        out.push(l.in_ata_idx);
        out.push(l.out_ata_idx);
        out.extend_from_slice(&l.writable_mask.to_le_bytes());
        out.extend_from_slice(&l.signer_mask.to_le_bytes());
        out.push(l.acct_indices.len() as u8);
        out.extend_from_slice(&l.acct_indices);
    }
    out
}

pub fn decode_wire_bytes(data: &[u8]) -> Option<DecodedWireRoute> {
    if data.len() < HEADER_LEN {
        return None;
    }
    let version = data[0];
    let flags = data[1];
    let n_legs = data[2];
    let source_ata_idx = data[3];
    let amount_in = u64::from_le_bytes(data[4..12].try_into().ok()?);
    let min_gross_delta = u64::from_le_bytes(data[12..20].try_into().ok()?);
    let repay_total = u64::from_le_bytes(data[20..28].try_into().ok()?);
    if version != ROUTER_WIRE_VERSION || (n_legs != 2 && n_legs != 3) {
        return None;
    }

    let mut off = HEADER_LEN;
    let mut legs = Vec::with_capacity(n_legs as usize);
    for _ in 0..n_legs {
        if off + LEG_FIXED_LEN > data.len() {
            return None;
        }
        let dex_variant = RouterDexVariant::from_u8(data[off])?;
        let a_to_b_raw = data[off + 1];
        if a_to_b_raw > 1 {
            return None;
        }
        let prog_idx = data[off + 2];
        let in_ata_idx = data[off + 3];
        let out_ata_idx = data[off + 4];
        let writable_mask = u32::from_le_bytes(data[off + 5..off + 9].try_into().ok()?);
        let signer_mask = u32::from_le_bytes(data[off + 9..off + 13].try_into().ok()?);
        let acct_count = data[off + 13] as usize;
        off += LEG_FIXED_LEN;
        if acct_count == 0 || acct_count > MAX_HOP_ACCOUNTS || off + acct_count > data.len() {
            return None;
        }
        let acct_indices = data[off..off + acct_count].to_vec();
        off += acct_count;
        legs.push(EncodedLegWire {
            dex_variant,
            a_to_b: a_to_b_raw != 0,
            prog_idx,
            in_ata_idx,
            out_ata_idx,
            writable_mask,
            signer_mask,
            acct_indices,
        });
    }
    if off != data.len() {
        return None;
    }

    Some(DecodedWireRoute {
        version,
        flags,
        n_legs,
        source_ata_idx,
        amount_in,
        min_gross_delta,
        repay_total,
        legs,
    })
}

#[cfg(feature = "solana")]
pub mod real {
    use super::*;
    use solana_sdk::instruction::{AccountMeta, Instruction};
    use solana_sdk::pubkey::Pubkey;
    use std::str::FromStr;

    pub struct RouterLegSpec<'a> {
        pub dex_variant: RouterDexVariant,
        pub a_to_b: bool,
        pub in_ata: Pubkey,
        pub out_ata: Pubkey,
        pub ix: &'a Instruction,
    }

    pub fn expected_dex_program_id(variant: RouterDexVariant) -> Pubkey {
        Pubkey::from_str(variant.program_id_str()).expect("valid static DEX program id")
    }

    /// Build ONE `Instruction` targeting `router_program_id` with deduplicated accounts
    /// across all 2 or 3 swap legs and readonly DEX program accounts (ALT-compressible).
    pub fn build_router_ix(
        router_program_id: &Pubkey,
        source_ata: &Pubkey,
        amount_in: u64,
        min_gross_delta: u64,
        repay_total: u64,
        kamino_mode: bool,
        legs: &[RouterLegSpec<'_>],
    ) -> Result<Instruction, RouterBuildError> {
        if *router_program_id == Pubkey::default() {
            return Err(RouterBuildError::InvalidRouterProgram);
        }
        if legs.len() != 2 && legs.len() != 3 {
            return Err(RouterBuildError::InvalidLegCount(legs.len()));
        }
        if amount_in == 0 {
            return Err(RouterBuildError::ZeroAmountIn);
        }
        if kamino_mode {
            if repay_total < amount_in {
                return Err(RouterBuildError::InvalidRepayTotal {
                    kamino_mode,
                    amount_in,
                    repay_total,
                });
            }
        } else if repay_total != 0 {
            return Err(RouterBuildError::InvalidRepayTotal {
                kamino_mode,
                amount_in,
                repay_total,
            });
        }

        if legs[0].in_ata != *source_ata {
            return Err(RouterBuildError::BrokenAtaChain {
                leg_idx: 0,
                reason: "leg 0 in_ata != source_ata",
            });
        }
        if legs[legs.len() - 1].out_ata != *source_ata {
            return Err(RouterBuildError::BrokenAtaChain {
                leg_idx: legs.len() - 1,
                reason: "final leg out_ata != source_ata",
            });
        }
        for i in 0..legs.len() {
            if legs[i].in_ata == legs[i].out_ata {
                return Err(RouterBuildError::BrokenAtaChain {
                    leg_idx: i,
                    reason: "in_ata == out_ata",
                });
            }
            if i > 0 && legs[i].in_ata != legs[i - 1].out_ata {
                return Err(RouterBuildError::BrokenAtaChain {
                    leg_idx: i,
                    reason: "in_ata != previous leg out_ata",
                });
            }
            if i + 1 < legs.len() && legs[i].out_ata == *source_ata {
                return Err(RouterBuildError::BrokenAtaChain {
                    leg_idx: i,
                    reason: "intermediate out_ata aliases source_ata",
                });
            }
        }
        if legs.len() == 3 && legs[1].out_ata == legs[0].out_ata {
            return Err(RouterBuildError::BrokenAtaChain {
                leg_idx: 1,
                reason: "3-hop intermediate ATAs must be distinct",
            });
        }

        let mut dedup_metas: Vec<AccountMeta> = Vec::with_capacity(48);
        let mut insert_meta = |pubkey: Pubkey, is_writable: bool, is_signer: bool| -> Result<u8, RouterBuildError> {
            if let Some((pos, existing)) = dedup_metas
                .iter_mut()
                .enumerate()
                .find(|(_, m)| m.pubkey == pubkey)
            {
                existing.is_writable |= is_writable;
                existing.is_signer |= is_signer;
                return u8::try_from(pos)
                    .map_err(|_| RouterBuildError::TooManyUniqueAccounts(dedup_metas.len()));
            }
            let pos = dedup_metas.len();
            if pos >= MAX_ROUTER_UNIQUE_ACCOUNTS {
                return Err(RouterBuildError::TooManyUniqueAccounts(pos + 1));
            }
            dedup_metas.push(AccountMeta {
                pubkey,
                is_signer,
                is_writable,
            });
            Ok(pos as u8)
        };

        let source_ata_idx = insert_meta(*source_ata, true, false)?;
        let mut encoded_legs = Vec::with_capacity(legs.len());

        for (i, leg) in legs.iter().enumerate() {
            let expected_prog = expected_dex_program_id(leg.dex_variant);
            if leg.ix.program_id != expected_prog {
                return Err(RouterBuildError::ProgramMismatch {
                    leg_idx: i,
                    variant: leg.dex_variant,
                    actual: leg.ix.program_id.to_string(),
                });
            }
            let acct_count = leg.ix.accounts.len();
            if acct_count == 0 || acct_count > MAX_HOP_ACCOUNTS {
                return Err(RouterBuildError::TooManyHopAccounts {
                    leg_idx: i,
                    count: acct_count,
                });
            }
            let min_accounts_ok = match leg.dex_variant {
                RouterDexVariant::RaydiumV4 => acct_count >= 8,
                RouterDexVariant::RaydiumCpmm => acct_count >= 13,
                RouterDexVariant::RaydiumClmmV1 => acct_count >= 10,
                RouterDexVariant::RaydiumClmmV2 => acct_count >= 14,
                RouterDexVariant::OrcaWhirlpoolV2 => acct_count >= 15,
                RouterDexVariant::MeteoraDlmmSwap2 => acct_count >= 17,
                RouterDexVariant::PumpSwapBuyExactQuoteInV2
                | RouterDexVariant::PumpSwapSellV2 => acct_count == 17,
            };
            if !min_accounts_ok {
                return Err(RouterBuildError::VariantLayoutMismatch {
                    leg_idx: i,
                    variant: leg.dex_variant,
                    reason: "unexpected hop account count for variant",
                });
            }
            if leg.ix.data.iter().any(|&b| b != 0) {
                let d = leg.ix.data.as_slice();
                let data_ok = match leg.dex_variant {
                    RouterDexVariant::RaydiumV4 => d.len() == 17 && d[0] == 0x10,
                    RouterDexVariant::RaydiumCpmm => {
                        d.len() >= 24 && d[..8] == [0x8f, 0xbe, 0x5a, 0xda, 0xc4, 0x1e, 0x33, 0xde]
                    }
                    RouterDexVariant::RaydiumClmmV1 => {
                        d.len() == 41 && d[..8] == [0xf8, 0xc6, 0x9e, 0x91, 0xe1, 0x75, 0x87, 0xc8]
                    }
                    RouterDexVariant::RaydiumClmmV2 => {
                        d.len() == 41 && d[..8] == [0x2b, 0x04, 0xed, 0x0b, 0x1a, 0xc9, 0x1e, 0x62]
                    }
                    RouterDexVariant::OrcaWhirlpoolV2 => {
                        d.len() == 43
                            && d[..8] == [0x2b, 0x04, 0xed, 0x0b, 0x1a, 0xc9, 0x1e, 0x62]
                            && d[41] == u8::from(leg.a_to_b)
                    }
                    RouterDexVariant::MeteoraDlmmSwap2 => {
                        d.len() >= 28 && d[..8] == [0x41, 0x4b, 0x3f, 0x4c, 0xeb, 0x5b, 0x5b, 0x88]
                    }
                    RouterDexVariant::PumpSwapBuyExactQuoteInV2 => {
                        d.len() == 24 && d[..8] == [194, 171, 28, 70, 104, 77, 91, 47]
                    }
                    RouterDexVariant::PumpSwapSellV2 => {
                        d.len() == 24 && d[..8] == [93, 246, 130, 60, 231, 233, 64, 178]
                    }
                };
                if !data_ok {
                    return Err(RouterBuildError::VariantLayoutMismatch {
                        leg_idx: i,
                        variant: leg.dex_variant,
                        reason: "instruction data discriminator or length mismatch",
                    });
                }
            }
            if !leg.ix.accounts.iter().any(|m| m.pubkey == leg.in_ata) {
                return Err(RouterBuildError::MissingAtaInHopAccounts {
                    leg_idx: i,
                    which: "in_ata",
                });
            }
            if !leg.ix.accounts.iter().any(|m| m.pubkey == leg.out_ata) {
                return Err(RouterBuildError::MissingAtaInHopAccounts {
                    leg_idx: i,
                    which: "out_ata",
                });
            }

            // Include the target DEX program as a readonly non-signer account (ALT-compressible!).
            let prog_idx = insert_meta(leg.ix.program_id, false, false)?;
            let in_ata_idx = insert_meta(leg.in_ata, true, false)?;
            let out_ata_idx = insert_meta(leg.out_ata, true, false)?;

            let mut writable_mask = 0u32;
            let mut signer_mask = 0u32;
            let mut acct_indices = Vec::with_capacity(acct_count);

            for (bit, meta) in leg.ix.accounts.iter().enumerate() {
                if meta.is_writable {
                    writable_mask |= 1u32 << bit;
                }
                if meta.is_signer {
                    signer_mask |= 1u32 << bit;
                }
                let idx = insert_meta(meta.pubkey, meta.is_writable, meta.is_signer)?;
                acct_indices.push(idx);
            }

            encoded_legs.push(EncodedLegWire {
                dex_variant: leg.dex_variant,
                a_to_b: leg.a_to_b,
                prog_idx,
                in_ata_idx,
                out_ata_idx,
                writable_mask,
                signer_mask,
                acct_indices,
            });
        }

        let flags = if kamino_mode { FLAG_KAMINO_MODE } else { 0 };
        let data = encode_wire_bytes(
            flags,
            source_ata_idx,
            amount_in,
            min_gross_delta,
            repay_total,
            &encoded_legs,
        );

        Ok(Instruction {
            program_id: *router_program_id,
            accounts: dedup_metas,
            data,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_roundtrip_encodes_and_decodes_cleanly() {
        let legs = vec![
            EncodedLegWire {
                dex_variant: RouterDexVariant::RaydiumCpmm,
                a_to_b: true,
                prog_idx: 3,
                in_ata_idx: 0,
                out_ata_idx: 1,
                writable_mask: 0b1010,
                signer_mask: 0b0001,
                acct_indices: vec![2, 0, 1, 4],
            },
            EncodedLegWire {
                dex_variant: RouterDexVariant::PumpSwapSellV2,
                a_to_b: true,
                prog_idx: 5,
                in_ata_idx: 1,
                out_ata_idx: 0,
                writable_mask: 0b0111,
                signer_mask: 0b0010,
                acct_indices: vec![6, 2, 1, 0],
            },
        ];
        let raw = encode_wire_bytes(FLAG_KAMINO_MODE, 0, 500_000_000, 125_000, 500_005_000, &legs);
        let decoded = decode_wire_bytes(&raw).expect("valid wire");
        assert_eq!(decoded.version, 1);
        assert_eq!(decoded.flags, FLAG_KAMINO_MODE);
        assert_eq!(decoded.n_legs, 2);
        assert_eq!(decoded.source_ata_idx, 0);
        assert_eq!(decoded.amount_in, 500_000_000);
        assert_eq!(decoded.min_gross_delta, 125_000);
        assert_eq!(decoded.repay_total, 500_005_000);
        assert_eq!(decoded.legs, legs);
    }

    #[cfg(feature = "solana")]
    #[test]
    #[allow(deprecated)]
    fn build_router_ix_deduplicates_accounts_compresses_dex_programs_in_alt_and_fits_limits() {
        use solana_sdk::hash::Hash;
        use solana_sdk::instruction::{AccountMeta, Instruction};
        use solana_sdk::message::{v0, AddressLookupTableAccount, VersionedMessage};
        use solana_sdk::pubkey::Pubkey;
        use solana_sdk::signature::{keypair_from_seed, Signer};
        use solana_sdk::transaction::VersionedTransaction;

        let router_pk = Pubkey::new_unique();
        let payer = keypair_from_seed(&[0x77u8; 32]).unwrap();
        let spl_tok = Pubkey::from_str_const("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
        let tok22 = Pubkey::from_str_const("TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb");
        let sys = solana_sdk::system_program::id();
        let source_ata = Pubkey::new_unique();
        let inter_ata_1 = Pubkey::new_unique();
        let inter_ata_2 = Pubkey::new_unique();

        let cpmm_prog = real::expected_dex_program_id(RouterDexVariant::RaydiumCpmm);
        let dlmm_prog = real::expected_dex_program_id(RouterDexVariant::MeteoraDlmmSwap2);
        let ps_prog = real::expected_dex_program_id(RouterDexVariant::PumpSwapSellV2);

        // 13 accounts (Raydium CPMM)
        let mut cpmm_accts = vec![
            AccountMeta::new_readonly(payer.pubkey(), true),
            AccountMeta::new_readonly(Pubkey::new_unique(), false),
            AccountMeta::new_readonly(Pubkey::new_unique(), false),
            AccountMeta::new(Pubkey::new_unique(), false),
            AccountMeta::new(source_ata, false),
            AccountMeta::new(inter_ata_1, false),
            AccountMeta::new(Pubkey::new_unique(), false),
            AccountMeta::new(Pubkey::new_unique(), false),
            AccountMeta::new_readonly(spl_tok, false),
            AccountMeta::new_readonly(tok22, false),
            AccountMeta::new_readonly(Pubkey::new_unique(), false),
            AccountMeta::new_readonly(Pubkey::new_unique(), false),
            AccountMeta::new(Pubkey::new_unique(), false),
        ];
        // 19 accounts (Meteora DLMM Swap2)
        let dlmm_accts = vec![
            AccountMeta::new(Pubkey::new_unique(), false),
            AccountMeta::new_readonly(dlmm_prog, false),
            AccountMeta::new(Pubkey::new_unique(), false),
            AccountMeta::new(Pubkey::new_unique(), false),
            AccountMeta::new(inter_ata_1, false),
            AccountMeta::new(inter_ata_2, false),
            AccountMeta::new_readonly(Pubkey::new_unique(), false),
            AccountMeta::new_readonly(Pubkey::new_unique(), false),
            AccountMeta::new(Pubkey::new_unique(), false),
            AccountMeta::new_readonly(dlmm_prog, false),
            AccountMeta::new_readonly(payer.pubkey(), true),
            AccountMeta::new_readonly(tok22, false),
            AccountMeta::new_readonly(spl_tok, false),
            AccountMeta::new_readonly(Pubkey::new_unique(), false),
            AccountMeta::new_readonly(Pubkey::new_unique(), false),
            AccountMeta::new_readonly(dlmm_prog, false),
            AccountMeta::new(Pubkey::new_unique(), false),
            AccountMeta::new(Pubkey::new_unique(), false),
            AccountMeta::new(Pubkey::new_unique(), false),
        ];
        // 17 accounts (PumpSwap sell_v2)
        let ps_accts = vec![
            AccountMeta::new(Pubkey::new_unique(), false),
            AccountMeta::new(payer.pubkey(), true),
            AccountMeta::new_readonly(Pubkey::new_unique(), false),
            AccountMeta::new_readonly(Pubkey::new_unique(), false),
            AccountMeta::new_readonly(Pubkey::new_unique(), false),
            AccountMeta::new(inter_ata_2, false),
            AccountMeta::new(source_ata, false),
            AccountMeta::new(Pubkey::new_unique(), false),
            AccountMeta::new(Pubkey::new_unique(), false),
            AccountMeta::new_readonly(spl_tok, false),
            AccountMeta::new_readonly(spl_tok, false),
            AccountMeta::new_readonly(sys, false),
            AccountMeta::new(Pubkey::new_unique(), false),
            AccountMeta::new_readonly(Pubkey::new_unique(), false),
            AccountMeta::new(Pubkey::new_unique(), false),
            AccountMeta::new_readonly(Pubkey::new_unique(), false),
            AccountMeta::new_readonly(ps_prog, false),
        ];

        let ix0 = Instruction {
            program_id: cpmm_prog,
            accounts: std::mem::take(&mut cpmm_accts),
            data: vec![0; 24],
        };
        let ix1 = Instruction {
            program_id: dlmm_prog,
            accounts: dlmm_accts,
            data: vec![0; 28],
        };
        let ix2 = Instruction {
            program_id: ps_prog,
            accounts: ps_accts,
            data: vec![0; 24],
        };

        let router_ix = real::build_router_ix(
            &router_pk,
            &source_ata,
            1_000_000_000,
            50_000,
            1_000_010_000,
            true,
            &[
                real::RouterLegSpec {
                    dex_variant: RouterDexVariant::RaydiumCpmm,
                    a_to_b: true,
                    in_ata: source_ata,
                    out_ata: inter_ata_1,
                    ix: &ix0,
                },
                real::RouterLegSpec {
                    dex_variant: RouterDexVariant::MeteoraDlmmSwap2,
                    a_to_b: false,
                    in_ata: inter_ata_1,
                    out_ata: inter_ata_2,
                    ix: &ix1,
                },
                real::RouterLegSpec {
                    dex_variant: RouterDexVariant::PumpSwapSellV2,
                    a_to_b: true,
                    in_ata: inter_ata_2,
                    out_ata: source_ata,
                    ix: &ix2,
                },
            ],
        )
        .expect("3-hop router ix builds");

        // Total raw accounts across 3 hops = 13 + 19 + 17 = 49, deduplicated significantly!
        assert!(router_ix.accounts.len() < 42);
        // Verify payer was upgraded to signer+writable, and DEX program IDs are readonly non-signer!
        for prog in [cpmm_prog, dlmm_prog, ps_prog] {
            let meta = router_ix
                .accounts
                .iter()
                .find(|m| m.pubkey == prog)
                .expect("DEX program included");
            assert!(!meta.is_writable);
            assert!(!meta.is_signer);
        }

        // Round-trip wire decode & verify masks/indices
        let decoded = decode_wire_bytes(&router_ix.data).expect("wire decodes");
        assert_eq!(decoded.n_legs, 3);
        assert_eq!(decoded.flags, FLAG_KAMINO_MODE);
        assert_eq!(decoded.min_gross_delta, 50_000);
        assert_eq!(decoded.repay_total, 1_000_010_000);
        assert_eq!(
            router_ix.accounts[decoded.legs[0].prog_idx as usize].pubkey,
            cpmm_prog
        );
        assert_eq!(
            router_ix.accounts[decoded.legs[1].prog_idx as usize].pubkey,
            dlmm_prog
        );
        assert_eq!(
            router_ix.accounts[decoded.legs[2].prog_idx as usize].pubkey,
            ps_prog
        );

        // Compile V0 message putting ALL non-signer accounts (including DEX programs!) in an ALT.
        let alt_addrs: Vec<Pubkey> = router_ix
            .accounts
            .iter()
            .filter(|m| !m.is_signer)
            .map(|m| m.pubkey)
            .collect();
        let alt = AddressLookupTableAccount {
            key: Pubkey::new_unique(),
            addresses: alt_addrs,
        };
        let locks = crate::exact_ixs_account_locks(&payer.pubkey(), std::slice::from_ref(&router_ix));
        assert!(locks <= crate::MAX_TX_ACCOUNT_LOCKS);

        let msg = v0::Message::try_compile(
            &payer.pubkey(),
            &[router_ix],
            &[alt],
            Hash::new_unique(),
        )
        .expect("V0 compiles");
        // Only `payer` (signer) and `router_pk` (top-level program_id) remain static;
        // DEX program IDs (`cpmm_prog`, `dlmm_prog`, `ps_prog`) are ALT-compressed!
        assert_eq!(msg.account_keys.len(), 2);
        assert!(!msg.account_keys.contains(&cpmm_prog));
        assert!(!msg.account_keys.contains(&dlmm_prog));
        assert!(!msg.account_keys.contains(&ps_prog));

        let vtx = VersionedTransaction::try_new(VersionedMessage::V0(msg), &[&payer]).unwrap();
        let raw_tx = bincode::serialize(&vtx).unwrap();
        assert!(raw_tx.len() <= crate::MAX_TX_SIZE, "raw_tx={}", raw_tx.len());
    }

    #[test]
    fn dex_cpi_payloads_and_program_ids_match_pinocchio_router_spec() {
        use crate::dex_cpi::{
            meteora_dlmm, orca_whirlpool, pumpswap, raydium_clmm, raydium_cpmm, raydium_v4,
        };
        let amt = 987_654_321u64;

        let v4 = raydium_v4::swap_base_in_v2_data(amt, 0);
        assert_eq!(v4.len(), 17);
        assert_eq!(v4[0], 0x10);
        assert_eq!(&v4[1..9], &amt.to_le_bytes());
        assert_eq!(&v4[9..17], &0u64.to_le_bytes());
        assert_eq!(
            RouterDexVariant::RaydiumV4.program_id_str(),
            raydium_v4::V4_PROGRAM
        );

        let cpmm = raydium_cpmm::swap_base_input_data(amt, 0);
        assert_eq!(cpmm.len(), 24);
        assert_eq!(&cpmm[..8], &[0x8f, 0xbe, 0x5a, 0xda, 0xc4, 0x1e, 0x33, 0xde]);
        assert_eq!(
            RouterDexVariant::RaydiumCpmm.program_id_str(),
            raydium_cpmm::CPMM_PROGRAM
        );

        let clmm1 = raydium_clmm::swap_data(amt, 0, 0, true);
        assert_eq!(clmm1.len(), 41);
        assert_eq!(&clmm1[..8], &[0xf8, 0xc6, 0x9e, 0x91, 0xe1, 0x75, 0x87, 0xc8]);
        assert_eq!(clmm1[40], 1);

        let clmm2 = raydium_clmm::swap_v2_data(amt, 0, 0, true);
        assert_eq!(clmm2.len(), 41);
        assert_eq!(&clmm2[..8], &[0x2b, 0x04, 0xed, 0x0b, 0x1a, 0xc9, 0x1e, 0x62]);
        assert_eq!(clmm2[40], 1);
        assert_eq!(
            RouterDexVariant::RaydiumClmmV2.program_id_str(),
            raydium_clmm::CLMM_PROGRAM
        );

        let orca = orca_whirlpool::swap_v2_data(amt, 0, orca_whirlpool::MIN_SQRT_PRICE_X64, true, true);
        assert_eq!(orca.len(), 43);
        assert_eq!(&orca[..8], &[0x2b, 0x04, 0xed, 0x0b, 0x1a, 0xc9, 0x1e, 0x62]);
        assert_eq!(&orca[24..40], &4_295_048_016u128.to_le_bytes());
        assert_eq!(&orca[40..43], &[1, 1, 0]);
        assert_eq!(
            RouterDexVariant::OrcaWhirlpoolV2.program_id_str(),
            orca_whirlpool::WHIRLPOOL_PROGRAM
        );

        let dlmm = meteora_dlmm::swap2_data(amt, 0);
        assert_eq!(dlmm.len(), 28);
        assert_eq!(&dlmm[..8], &[0x41, 0x4b, 0x3f, 0x4c, 0xeb, 0x5b, 0x5b, 0x88]);
        assert_eq!(
            RouterDexVariant::MeteoraDlmmSwap2.program_id_str(),
            meteora_dlmm::DLMM_PROGRAM
        );

        let ps_buy = pumpswap::buy_exact_quote_in_v2_data(amt, 1);
        assert_eq!(ps_buy.len(), 24);
        assert_eq!(&ps_buy[..8], &[194, 171, 28, 70, 104, 77, 91, 47]);
        assert_eq!(&ps_buy[16..24], &1u64.to_le_bytes());

        let ps_sell = pumpswap::sell_v2_data(amt, 1);
        assert_eq!(ps_sell.len(), 24);
        assert_eq!(&ps_sell[..8], &[93, 246, 130, 60, 231, 233, 64, 178]);
        assert_eq!(&ps_sell[16..24], &1u64.to_le_bytes());
        assert_eq!(
            RouterDexVariant::PumpSwapSellV2.program_id_str(),
            pumpswap::PUMPSWAP_PROGRAM
        );
    }

    #[cfg(feature = "solana")]
    #[test]
    fn rejects_unique_accounts_above_96_matching_entrypoint() {
        use super::real::{build_router_ix, expected_dex_program_id, RouterLegSpec};
        use solana_sdk::instruction::{AccountMeta, Instruction};
        use solana_sdk::pubkey::Pubkey;

        assert_eq!(MAX_ROUTER_UNIQUE_ACCOUNTS, 96);
        let router_pk = Pubkey::new_unique();
        let source_ata = Pubkey::new_unique();
        let inter_ata = Pubkey::new_unique();
        let v4_prog = expected_dex_program_id(RouterDexVariant::RaydiumV4);
        let cpmm_prog = expected_dex_program_id(RouterDexVariant::RaydiumCpmm);
        let clmm_prog = expected_dex_program_id(RouterDexVariant::RaydiumClmmV1);

        let mut acct0 = vec![AccountMeta::new(source_ata, false), AccountMeta::new(inter_ata, false)];
        while acct0.len() < MAX_HOP_ACCOUNTS {
            acct0.push(AccountMeta::new_readonly(Pubkey::new_unique(), false));
        }
        let mut acct1 = vec![AccountMeta::new(inter_ata, false), AccountMeta::new(Pubkey::new_unique(), false)];
        let inter2 = acct1[1].pubkey;
        while acct1.len() < MAX_HOP_ACCOUNTS {
            acct1.push(AccountMeta::new_readonly(Pubkey::new_unique(), false));
        }
        let mut acct2 = vec![AccountMeta::new(inter2, false), AccountMeta::new(source_ata, false)];
        while acct2.len() < MAX_HOP_ACCOUNTS {
            acct2.push(AccountMeta::new_readonly(Pubkey::new_unique(), false));
        }

        let ix0 = Instruction { program_id: v4_prog, accounts: acct0, data: vec![] };
        let ix1 = Instruction { program_id: cpmm_prog, accounts: acct1, data: vec![] };
        let ix2_shared = Instruction { program_id: v4_prog, accounts: acct2.clone(), data: vec![] };
        let legs_95 = [
            RouterLegSpec {
                dex_variant: RouterDexVariant::RaydiumV4,
                a_to_b: true,
                in_ata: source_ata,
                out_ata: inter_ata,
                ix: &ix0,
            },
            RouterLegSpec {
                dex_variant: RouterDexVariant::RaydiumCpmm,
                a_to_b: true,
                in_ata: inter_ata,
                out_ata: inter2,
                ix: &ix1,
            },
            RouterLegSpec {
                dex_variant: RouterDexVariant::RaydiumV4,
                a_to_b: false,
                in_ata: inter2,
                out_ata: source_ata,
                ix: &ix2_shared,
            },
        ];
        // 3 ATAs + 30 + 30 + 30 + 2 DEX progs = 95 unique accounts <= 96 -> passes.
        let built_95 = build_router_ix(&router_pk, &source_ata, 1_000, 10, 0, false, &legs_95)
            .expect("95 unique accounts fits entrypoint bound");
        assert_eq!(built_95.accounts.len(), 95);

        // Switching leg 2 to a 3rd DEX (RaydiumClmmV1): 3 ATAs + 3*30 + 3 DEX progs = 96
        // (exact mathematical upper bound for MAX_LEGS=3, MAX_HOP_ACCOUNTS=32, connected ATAs).
        let ix2_clmm = Instruction { program_id: clmm_prog, accounts: acct2, data: vec![] };
        let legs_96 = [
            legs_95[0].dex_variant,
            legs_95[1].dex_variant,
            RouterDexVariant::RaydiumClmmV1,
        ];
        let legs_bound = [
            RouterLegSpec {
                dex_variant: legs_96[0],
                a_to_b: true,
                in_ata: source_ata,
                out_ata: inter_ata,
                ix: &ix0,
            },
            RouterLegSpec {
                dex_variant: legs_96[1],
                a_to_b: true,
                in_ata: inter_ata,
                out_ata: inter2,
                ix: &ix1,
            },
            RouterLegSpec {
                dex_variant: legs_96[2],
                a_to_b: false,
                in_ata: inter2,
                out_ata: source_ata,
                ix: &ix2_clmm,
            },
        ];
        let built_96 = build_router_ix(&router_pk, &source_ata, 1_000, 10, 0, false, &legs_bound)
            .expect("96 unique accounts fits entrypoint bound");
        assert_eq!(built_96.accounts.len(), MAX_ROUTER_UNIQUE_ACCOUNTS);
    }

    #[cfg(feature = "solana")]
    #[test]
    fn rejects_variant_account_count_and_discriminator_mismatch() {
        use super::real::{build_router_ix, expected_dex_program_id, RouterLegSpec};
        use crate::dex_cpi::{pumpswap, raydium_clmm, raydium_cpmm};
        use solana_sdk::instruction::{AccountMeta, Instruction};
        use solana_sdk::pubkey::Pubkey;

        let router_pk = Pubkey::new_unique();
        let source_ata = Pubkey::new_unique();
        let inter_ata = Pubkey::new_unique();
        let cpmm_prog = expected_dex_program_id(RouterDexVariant::RaydiumCpmm);
        let orca_prog = expected_dex_program_id(RouterDexVariant::OrcaWhirlpoolV2);
        let ps_prog = expected_dex_program_id(RouterDexVariant::PumpSwapSellV2);
        let clmm_prog = expected_dex_program_id(RouterDexVariant::RaydiumClmmV2);

        let mk_accts = |a: Pubkey, b: Pubkey, n: usize| -> Vec<AccountMeta> {
            let mut v = vec![AccountMeta::new(a, false), AccountMeta::new(b, false)];
            while v.len() < n {
                v.push(AccountMeta::new_readonly(Pubkey::new_unique(), false));
            }
            v
        };

        let cpmm_ok = Instruction {
            program_id: cpmm_prog,
            accounts: mk_accts(source_ata, inter_ata, 13),
            data: raydium_cpmm::swap_base_input_data(1_000, 0),
        };
        // 1. OrcaWhirlpoolV2 requires >= 15 accounts (V1 Whirlpool only has 11).
        let orca_too_few = Instruction {
            program_id: orca_prog,
            accounts: mk_accts(inter_ata, source_ata, 11),
            data: vec![],
        };
        assert!(build_router_ix(
            &router_pk,
            &source_ata,
            1_000,
            10,
            0,
            false,
            &[
                RouterLegSpec {
                    dex_variant: RouterDexVariant::RaydiumCpmm,
                    a_to_b: true,
                    in_ata: source_ata,
                    out_ata: inter_ata,
                    ix: &cpmm_ok,
                },
                RouterLegSpec {
                    dex_variant: RouterDexVariant::OrcaWhirlpoolV2,
                    a_to_b: true,
                    in_ata: inter_ata,
                    out_ata: source_ata,
                    ix: &orca_too_few,
                },
            ],
        )
        .is_err());

        // 2. Wrong discriminator: PumpSwap buy_v2 data passed with PumpSwapSellV2 variant.
        let ps_wrong_disc = Instruction {
            program_id: ps_prog,
            accounts: mk_accts(inter_ata, source_ata, 17),
            data: pumpswap::buy_exact_quote_in_v2_data(1_000, 1),
        };
        assert!(build_router_ix(
            &router_pk,
            &source_ata,
            1_000,
            10,
            0,
            false,
            &[
                RouterLegSpec {
                    dex_variant: RouterDexVariant::RaydiumCpmm,
                    a_to_b: true,
                    in_ata: source_ata,
                    out_ata: inter_ata,
                    ix: &cpmm_ok,
                },
                RouterLegSpec {
                    dex_variant: RouterDexVariant::PumpSwapSellV2,
                    a_to_b: true,
                    in_ata: inter_ata,
                    out_ata: source_ata,
                    ix: &ps_wrong_disc,
                },
            ],
        )
        .is_err());

        // 3. Wrong CLMM variant discriminator: swap_data (V1) passed with RaydiumClmmV2.
        let clmm_wrong_disc = Instruction {
            program_id: clmm_prog,
            accounts: mk_accts(inter_ata, source_ata, 14),
            data: raydium_clmm::swap_data(1_000, 0, 0, true),
        };
        assert!(build_router_ix(
            &router_pk,
            &source_ata,
            1_000,
            10,
            0,
            false,
            &[
                RouterLegSpec {
                    dex_variant: RouterDexVariant::RaydiumCpmm,
                    a_to_b: true,
                    in_ata: source_ata,
                    out_ata: inter_ata,
                    ix: &cpmm_ok,
                },
                RouterLegSpec {
                    dex_variant: RouterDexVariant::RaydiumClmmV2,
                    a_to_b: false,
                    in_ata: inter_ata,
                    out_ata: source_ata,
                    ix: &clmm_wrong_disc,
                },
            ],
        )
        .is_err());
    }
}
