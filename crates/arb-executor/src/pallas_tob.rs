//! OKX DEX Router `swap_tob_v3` Borsh encoder, decoder, trailer X-ray auditor,
//! and 14-account layout validator.
//!
//! Verified against `github.com/okxlabs/Web3-DEX-Router-Solana-V1` and
//! `carbon-okx-dex-decoder`:
//! - Anchor discriminator `sha256("global:swap_tob_v3")[0..8]` =
//!   `[14, 191, 44, 246, 142, 225, 224, 157]` (`0x0ebf2cf68ee1e09d`)
//! - Borsh payload:
//!   `disc[8] || SwapArgs { amount_in, expect_amount_out, min_return, amounts, routes }
//!    || commission_info: u32 || trim_rate: u8 || platform_fee_rate: u16 || order_id: u64`
//! - 14 fixed accounts (`[0..14]`) + `remaining_accounts` (`[14..N]`)
//! - Fail-closed rejection of closed legacy V1 router `6m2CDdhRgxpH4WjvdzxAYbGxwdGUz5MziiL5jek2kBma`.

use thiserror::Error;

/// `sha256("global:swap_tob_v3")[0..8]` (`0x0ebf2cf68ee1e09d`).
pub const SWAP_TOB_V3_DISCRIMINATOR: [u8; 8] = [14, 191, 44, 246, 142, 225, 224, 157];

/// Closed legacy V1 OKX DEX Router program ID (`programdata` closed on mainnet).
/// Any instruction targeting this program MUST be rejected fail-closed.
pub const DEAD_OKX_V1_ROUTER_PROGRAM: &str = "6m2CDdhRgxpH4WjvdzxAYbGxwdGUz5MziiL5jek2kBma";

/// Exact number of fixed Anchor accounts preceding `remaining_accounts` in `swap_tob_v3`.
pub const FIXED_ACCOUNTS_LEN: usize = 14;

/// Fixed 15-byte trailer at the tail of every `swap_tob_v3` instruction:
/// `commission_info: u32` (4B) + `trim_rate: u8` (1B) + `platform_fee_rate: u16` (2B) + `order_id: u64` (8B).
pub const TRAILER_BYTES_LEN: usize = 15;

/// Minimum byte length of a valid `swap_tob_v3` instruction payload:
/// 8 (disc) + 24 (`amount_in` + `expect_amount_out` + `min_return`) + 15 (trailer) = 47 bytes
/// (55 bytes including the two 4-byte Vec length headers).
pub const MIN_SWAP_TOB_V3_BYTES: usize = 47;

/// Dynamic runtime balance sweep sentinel (`executionMode = "maxIn"`).
pub const MAX_IN_AMOUNT: u64 = u64::MAX;

pub const SPL_TOKEN_PROGRAM_ID: &str = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA";
pub const ASSOCIATED_TOKEN_PROGRAM_ID: &str = "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL";
pub const SYSTEM_PROGRAM_ID: &str = "11111111111111111111111111111111";

#[derive(Error, Debug, Clone, PartialEq, Eq)]
pub enum PallasTobError {
    #[error("dead or invalid OKX router program ID rejected fail-closed: '{0}'")]
    DeadRouterProgram(String),
    #[error("invalid swap_tob_v3 discriminator: got {0:?}, expected [14, 191, 44, 246, 142, 225, 224, 157]")]
    InvalidDiscriminator([u8; 8]),
    #[error("swap_tob_v3 payload too short: got {got} bytes, need >= {min}")]
    DataTooShort { got: usize, min: usize },
    #[error("Borsh decode error: {0}")]
    BorshDecode(String),
    #[error("invalid route layout: {0}")]
    InvalidRoute(String),
    #[error("swap_tob_v3 requires >= {min} fixed accounts, got {got}")]
    InsufficientAccounts { got: usize, min: usize },
    #[error("invalid account metadata: {0}")]
    InvalidAccountMeta(String),
    #[error("invalid base58 pubkey '{0}'")]
    InvalidPubkey(String),
    #[error("hidden router fee/trim rejected (commission_info={commission_info}, trim_rate={trim_rate}, platform_fee_rate={platform_fee_rate})")]
    HiddenFeeOrTrim {
        commission_info: u32,
        trim_rate: u8,
        platform_fee_rate: u16,
    },
    #[error("min_return {got} below required repayment floor {required}")]
    InsufficientMinReturn { got: u64, required: u64 },
}

/// One hop's parallel venue split inside `SwapArgs::routes`.
///
/// `dexes` holds single-byte Borsh enum discriminants of OKX's `Dex` enum
/// (`0..=255`), and `weights` holds parallel percentage splits summing to `100`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(
    feature = "solana",
    derive(borsh::BorshSerialize, borsh::BorshDeserialize)
)]
pub struct Route {
    pub dexes: Vec<u8>,
    pub weights: Vec<u8>,
}

impl Route {
    /// Single-venue hop (`100%` weight).
    pub fn single(dex_discriminant: u8) -> Self {
        Self {
            dexes: vec![dex_discriminant],
            weights: vec![100],
        }
    }

    /// Multi-venue parallel hop split (`weights` must match `dexes.len()` and sum to `100`).
    pub fn split(dexes: Vec<u8>, weights: Vec<u8>) -> Result<Self, PallasTobError> {
        let r = Self { dexes, weights };
        r.validate()?;
        Ok(r)
    }

    pub fn validate(&self) -> Result<(), PallasTobError> {
        if self.dexes.is_empty() {
            return Err(PallasTobError::InvalidRoute("Route.dexes is empty".into()));
        }
        if self.dexes.len() != self.weights.len() {
            return Err(PallasTobError::InvalidRoute(format!(
                "Route.dexes len {} != Route.weights len {}",
                self.dexes.len(),
                self.weights.len()
            )));
        }
        let weight_sum: u16 = self.weights.iter().map(|&w| u16::from(w)).sum();
        if weight_sum != 100 {
            return Err(PallasTobError::InvalidRoute(format!(
                "Route.weights sum {} != 100",
                weight_sum
            )));
        }
        Ok(())
    }
}

/// Core `SwapArgs` inside `swap_tob_v3`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(
    feature = "solana",
    derive(borsh::BorshSerialize, borsh::BorshDeserialize)
)]
pub struct SwapArgs {
    /// Input amount in atomic units (`u64::MAX` in `"maxIn"` dynamic balance-sweep mode).
    pub amount_in: u64,
    /// Expected output amount before slippage/trim.
    pub expect_amount_out: u64,
    /// Hard on-chain minimum output threshold (reverts if realized output < `min_return`).
    pub min_return: u64,
    /// First-level split input amounts.
    pub amounts: Vec<u64>,
    /// Outer `Vec` = split paths; inner `Vec<Route>` = sequential hops along that path.
    pub routes: Vec<Vec<Route>>,
}

impl SwapArgs {
    /// True when `amount_in == u64::MAX` (`executionMode = "maxIn"`).
    pub fn is_max_in(&self) -> bool {
        self.amount_in == MAX_IN_AMOUNT
    }

    /// Construct a `"maxIn"` dynamic balance-sweep `SwapArgs` (`amount_in = u64::MAX`).
    pub fn new_max_in(
        expect_amount_out: u64,
        min_return: u64,
        routes: Vec<Vec<Route>>,
    ) -> Self {
        Self {
            amount_in: MAX_IN_AMOUNT,
            expect_amount_out,
            min_return,
            amounts: vec![MAX_IN_AMOUNT],
            routes,
        }
    }

    pub fn validate(&self) -> Result<(), PallasTobError> {
        if self.amounts.is_empty() {
            return Err(PallasTobError::InvalidRoute(
                "SwapArgs.amounts is empty".into(),
            ));
        }
        if self.routes.is_empty() {
            return Err(PallasTobError::InvalidRoute(
                "SwapArgs.routes is empty".into(),
            ));
        }
        if self.amounts.len() != self.routes.len() {
            return Err(PallasTobError::InvalidRoute(format!(
                "SwapArgs.amounts len {} != SwapArgs.routes len {}",
                self.amounts.len(),
                self.routes.len()
            )));
        }
        for (split_idx, hops) in self.routes.iter().enumerate() {
            if hops.is_empty() {
                return Err(PallasTobError::InvalidRoute(format!(
                    "SwapArgs.routes[{split_idx}] has 0 hops"
                )));
            }
            for hop in hops {
                hop.validate()?;
            }
        }
        Ok(())
    }
}

/// Complete `swap_tob_v3` instruction body (following the 8-byte discriminator).
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(
    feature = "solana",
    derive(borsh::BorshSerialize, borsh::BorshDeserialize)
)]
pub struct SwapTobV3Data {
    pub args: SwapArgs,
    pub commission_info: u32,
    pub trim_rate: u8,
    pub platform_fee_rate: u16,
    pub order_id: u64,
}

pub type SwapTobV3InstructionData = SwapTobV3Data;

impl SwapTobV3Data {
    pub fn has_hidden_fee_or_trim(&self) -> bool {
        self.commission_info != 0 || self.trim_rate != 0 || self.platform_fee_rate != 0
    }
}

/// Fixed-offset `O(1)` X-ray snapshot of any `swap_tob_v3` instruction byte slice
/// (works even when OKX introduces new `Dex` enum variants with custom payloads inside `routes`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SwapTobV3Trailer {
    pub amount_in: u64,
    pub expect_amount_out: u64,
    pub min_return: u64,
    pub commission_info: u32,
    pub trim_rate: u8,
    pub platform_fee_rate: u16,
    pub order_id: u64,
}

/// Inspect the 8-byte discriminator, 24-byte `SwapArgs` header, and 15-byte fee/trim trailer
/// in `O(1)` without needing to deserialize variable-length `Dex` variants.
pub fn inspect_swap_tob_v3_trailer(ix_data: &[u8]) -> Result<SwapTobV3Trailer, PallasTobError> {
    if ix_data.len() < MIN_SWAP_TOB_V3_BYTES {
        return Err(PallasTobError::DataTooShort {
            got: ix_data.len(),
            min: MIN_SWAP_TOB_V3_BYTES,
        });
    }
    let disc: [u8; 8] = <[u8; 8]>::try_from(&ix_data[0..8])
        .map_err(|_| PallasTobError::BorshDecode("discriminator slice".into()))?;
    if disc != SWAP_TOB_V3_DISCRIMINATOR {
        return Err(PallasTobError::InvalidDiscriminator(disc));
    }
    let amount_in = u64::from_le_bytes(
        <[u8; 8]>::try_from(&ix_data[8..16])
            .map_err(|_| PallasTobError::BorshDecode("amount_in slice".into()))?,
    );
    let expect_amount_out = u64::from_le_bytes(
        <[u8; 8]>::try_from(&ix_data[16..24])
            .map_err(|_| PallasTobError::BorshDecode("expect_amount_out slice".into()))?,
    );
    let min_return = u64::from_le_bytes(
        <[u8; 8]>::try_from(&ix_data[24..32])
            .map_err(|_| PallasTobError::BorshDecode("min_return slice".into()))?,
    );

    let n = ix_data.len();
    let commission_info = u32::from_le_bytes(
        <[u8; 4]>::try_from(&ix_data[n - 15..n - 11])
            .map_err(|_| PallasTobError::BorshDecode("commission_info slice".into()))?,
    );
    let trim_rate = ix_data[n - 11];
    let platform_fee_rate = u16::from_le_bytes(
        <[u8; 2]>::try_from(&ix_data[n - 10..n - 8])
            .map_err(|_| PallasTobError::BorshDecode("platform_fee_rate slice".into()))?,
    );
    let order_id = u64::from_le_bytes(
        <[u8; 8]>::try_from(&ix_data[n - 8..n])
            .map_err(|_| PallasTobError::BorshDecode("order_id slice".into()))?,
    );

    Ok(SwapTobV3Trailer {
        amount_in,
        expect_amount_out,
        min_return,
        commission_info,
        trim_rate,
        platform_fee_rate,
        order_id,
    })
}

/// Tier-3 "Rayon X" zero-skim guard: fails closed if `commission_info != 0`,
/// `trim_rate != 0`, or `platform_fee_rate != 0`.
pub fn assert_zero_hidden_fees(ix_data: &[u8]) -> Result<SwapTobV3Trailer, PallasTobError> {
    let t = inspect_swap_tob_v3_trailer(ix_data)?;
    if t.commission_info != 0 || t.trim_rate != 0 || t.platform_fee_rate != 0 {
        return Err(PallasTobError::HiddenFeeOrTrim {
            commission_info: t.commission_info,
            trim_rate: t.trim_rate,
            platform_fee_rate: t.platform_fee_rate,
        });
    }
    Ok(t)
}

/// Verify that `min_return` in a closing `swap_tob_v3` instruction covers at least
/// `required_repay_plus_fees_lamports`.
pub fn assert_min_return_covers(
    ix_data: &[u8],
    required_lamports: u64,
) -> Result<SwapTobV3Trailer, PallasTobError> {
    let t = inspect_swap_tob_v3_trailer(ix_data)?;
    if t.min_return < required_lamports {
        return Err(PallasTobError::InsufficientMinReturn {
            got: t.min_return,
            required: required_lamports,
        });
    }
    Ok(t)
}

/// Encode `SwapTobV3Data` into exact `swap_tob_v3` instruction bytes
/// (`SWAP_TOB_V3_DISCRIMINATOR || Borsh(SwapTobV3Data)`).
pub fn encode_swap_tob_v3(payload: &SwapTobV3Data) -> Result<Vec<u8>, PallasTobError> {
    payload.args.validate()?;

    let mut out = Vec::with_capacity(96);
    out.extend_from_slice(&SWAP_TOB_V3_DISCRIMINATOR);

    // SwapArgs
    out.extend_from_slice(&payload.args.amount_in.to_le_bytes());
    out.extend_from_slice(&payload.args.expect_amount_out.to_le_bytes());
    out.extend_from_slice(&payload.args.min_return.to_le_bytes());

    let amounts_len = u32::try_from(payload.args.amounts.len())
        .map_err(|_| PallasTobError::InvalidRoute("amounts length overflow".into()))?;
    out.extend_from_slice(&amounts_len.to_le_bytes());
    for &amt in &payload.args.amounts {
        out.extend_from_slice(&amt.to_le_bytes());
    }

    let routes_len = u32::try_from(payload.args.routes.len())
        .map_err(|_| PallasTobError::InvalidRoute("routes outer length overflow".into()))?;
    out.extend_from_slice(&routes_len.to_le_bytes());
    for hops in &payload.args.routes {
        let hops_len = u32::try_from(hops.len())
            .map_err(|_| PallasTobError::InvalidRoute("routes inner length overflow".into()))?;
        out.extend_from_slice(&hops_len.to_le_bytes());
        for route in hops {
            let dexes_len = u32::try_from(route.dexes.len())
                .map_err(|_| PallasTobError::InvalidRoute("dexes length overflow".into()))?;
            out.extend_from_slice(&dexes_len.to_le_bytes());
            out.extend_from_slice(&route.dexes);

            let weights_len = u32::try_from(route.weights.len())
                .map_err(|_| PallasTobError::InvalidRoute("weights length overflow".into()))?;
            out.extend_from_slice(&weights_len.to_le_bytes());
            out.extend_from_slice(&route.weights);
        }
    }

    // 15-byte trailer
    out.extend_from_slice(&payload.commission_info.to_le_bytes());
    out.push(payload.trim_rate);
    out.extend_from_slice(&payload.platform_fee_rate.to_le_bytes());
    out.extend_from_slice(&payload.order_id.to_le_bytes());

    Ok(out)
}

/// Decode `swap_tob_v3` instruction bytes (`SWAP_TOB_V3_DISCRIMINATOR || Borsh(SwapTobV3Data)`).
pub fn decode_swap_tob_v3(ix_data: &[u8]) -> Result<SwapTobV3Data, PallasTobError> {
    if ix_data.len() < MIN_SWAP_TOB_V3_BYTES {
        return Err(PallasTobError::DataTooShort {
            got: ix_data.len(),
            min: MIN_SWAP_TOB_V3_BYTES,
        });
    }
    let disc: [u8; 8] = <[u8; 8]>::try_from(&ix_data[0..8])
        .map_err(|_| PallasTobError::BorshDecode("discriminator slice".into()))?;
    if disc != SWAP_TOB_V3_DISCRIMINATOR {
        return Err(PallasTobError::InvalidDiscriminator(disc));
    }

    let mut pos = 8usize;

    let read_u8 = |buf: &[u8], p: &mut usize| -> Result<u8, PallasTobError> {
        let b = *buf
            .get(*p)
            .ok_or_else(|| PallasTobError::BorshDecode(format!("unexpected EOF at byte {}", *p)))?;
        *p += 1;
        Ok(b)
    };
    let read_u16 = |buf: &[u8], p: &mut usize| -> Result<u16, PallasTobError> {
        let s = buf.get(*p..*p + 2).ok_or_else(|| {
            PallasTobError::BorshDecode(format!("unexpected EOF reading u16 at byte {}", *p))
        })?;
        let arr = <[u8; 2]>::try_from(s)
            .map_err(|_| PallasTobError::BorshDecode("u16 slice".into()))?;
        *p += 2;
        Ok(u16::from_le_bytes(arr))
    };
    let read_u32 = |buf: &[u8], p: &mut usize| -> Result<u32, PallasTobError> {
        let s = buf.get(*p..*p + 4).ok_or_else(|| {
            PallasTobError::BorshDecode(format!("unexpected EOF reading u32 at byte {}", *p))
        })?;
        let arr = <[u8; 4]>::try_from(s)
            .map_err(|_| PallasTobError::BorshDecode("u32 slice".into()))?;
        *p += 4;
        Ok(u32::from_le_bytes(arr))
    };
    let read_u64 = |buf: &[u8], p: &mut usize| -> Result<u64, PallasTobError> {
        let s = buf.get(*p..*p + 8).ok_or_else(|| {
            PallasTobError::BorshDecode(format!("unexpected EOF reading u64 at byte {}", *p))
        })?;
        let arr = <[u8; 8]>::try_from(s)
            .map_err(|_| PallasTobError::BorshDecode("u64 slice".into()))?;
        *p += 8;
        Ok(u64::from_le_bytes(arr))
    };

    let amount_in = read_u64(ix_data, &mut pos)?;
    let expect_amount_out = read_u64(ix_data, &mut pos)?;
    let min_return = read_u64(ix_data, &mut pos)?;

    let amounts_len = read_u32(ix_data, &mut pos)? as usize;
    if amounts_len > 256 {
        return Err(PallasTobError::BorshDecode(format!(
            "unreasonable amounts_len {amounts_len}"
        )));
    }
    let mut amounts = Vec::with_capacity(amounts_len);
    for _ in 0..amounts_len {
        amounts.push(read_u64(ix_data, &mut pos)?);
    }

    let routes_len = read_u32(ix_data, &mut pos)? as usize;
    if routes_len > 256 {
        return Err(PallasTobError::BorshDecode(format!(
            "unreasonable routes_len {routes_len}"
        )));
    }
    let mut routes = Vec::with_capacity(routes_len);
    for _ in 0..routes_len {
        let hops_len = read_u32(ix_data, &mut pos)? as usize;
        if hops_len > 64 {
            return Err(PallasTobError::BorshDecode(format!(
                "unreasonable hops_len {hops_len}"
            )));
        }
        let mut hops = Vec::with_capacity(hops_len);
        for _ in 0..hops_len {
            let dexes_len = read_u32(ix_data, &mut pos)? as usize;
            let dexes_end = pos.checked_add(dexes_len).ok_or_else(|| {
                PallasTobError::BorshDecode("Route.dexes length overflow".into())
            })?;
            let dexes_slice = ix_data.get(pos..dexes_end).ok_or_else(|| {
                PallasTobError::BorshDecode("unexpected EOF reading Route.dexes".into())
            })?;
            pos = dexes_end;

            let weights_len = read_u32(ix_data, &mut pos)? as usize;
            let weights_end = pos.checked_add(weights_len).ok_or_else(|| {
                PallasTobError::BorshDecode("Route.weights length overflow".into())
            })?;
            let weights_slice = ix_data.get(pos..weights_end).ok_or_else(|| {
                PallasTobError::BorshDecode("unexpected EOF reading Route.weights".into())
            })?;
            pos = weights_end;

            hops.push(Route {
                dexes: dexes_slice.to_vec(),
                weights: weights_slice.to_vec(),
            });
        }
        routes.push(hops);
    }

    let commission_info = read_u32(ix_data, &mut pos)?;
    let trim_rate = read_u8(ix_data, &mut pos)?;
    let platform_fee_rate = read_u16(ix_data, &mut pos)?;
    let order_id = read_u64(ix_data, &mut pos)?;

    if pos != ix_data.len() {
        return Err(PallasTobError::BorshDecode(format!(
            "trailing {} undecoded bytes after swap_tob_v3 payload",
            ix_data.len() - pos
        )));
    }

    let decoded = SwapTobV3Data {
        args: SwapArgs {
            amount_in,
            expect_amount_out,
            min_return,
            amounts,
            routes,
        },
        commission_info,
        trim_rate,
        platform_fee_rate,
        order_id,
    };
    decoded.args.validate()?;
    Ok(decoded)
}

/// Validate a 32-byte base58 pubkey string (available regardless of `solana` feature).
pub fn validate_pubkey_base58(s: &str) -> Result<[u8; 32], PallasTobError> {
    let raw = bs58::decode(s)
        .into_vec()
        .map_err(|_| PallasTobError::InvalidPubkey(s.to_string()))?;
    <[u8; 32]>::try_from(raw.as_slice()).map_err(|_| PallasTobError::InvalidPubkey(s.to_string()))
}

/// Fail-closed validation of an OKX DEX Router program ID.
/// Rejects empty strings, invalid base58, and the closed legacy V1 program
/// `6m2CDdhRgxpH4WjvdzxAYbGxwdGUz5MziiL5jek2kBma`.
pub fn validate_router_program_id(program_id: &str) -> Result<[u8; 32], PallasTobError> {
    if program_id.is_empty() || program_id == DEAD_OKX_V1_ROUTER_PROGRAM {
        return Err(PallasTobError::DeadRouterProgram(program_id.to_string()));
    }
    validate_pubkey_base58(program_id)
}

/// Platform-independent representation of an instruction account meta.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PallasAccountMeta {
    pub pubkey: String,
    pub is_signer: bool,
    pub is_writable: bool,
}

impl PallasAccountMeta {
    pub fn new(pubkey: impl Into<String>, is_signer: bool) -> Self {
        Self {
            pubkey: pubkey.into(),
            is_signer,
            is_writable: true,
        }
    }

    pub fn new_readonly(pubkey: impl Into<String>, is_signer: bool) -> Self {
        Self {
            pubkey: pubkey.into(),
            is_signer,
            is_writable: false,
        }
    }
}

/// Ordered 14 fixed accounts + per-hop `remaining_accounts` for `swap_tob_v3`:
/// `[0]` `payer` (`mut`, `signer`), `[1]` `source_token_account` (`mut`),
/// `[2]` `destination_token_account` (`mut`), `[3]` `source_mint`, `[4]` `destination_mint`,
/// `[5]` `commission_account`, `[6]` `platform_fee_account`, `[7]` `sa_authority`,
/// `[8]` `source_token_sa`, `[9]` `destination_token_sa`, `[10]` `source_token_program`,
/// `[11]` `destination_token_program`, `[12]` `associated_token_program`,
/// `[13]` `system_program`, `[14..N]` `remaining_accounts`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SwapTobV3Accounts {
    pub payer: String,
    pub source_token_account: String,
    pub destination_token_account: String,
    pub source_mint: String,
    pub destination_mint: String,
    pub commission_account: Option<String>,
    pub platform_fee_account: Option<String>,
    pub sa_authority: Option<String>,
    pub source_token_sa: Option<String>,
    pub destination_token_sa: Option<String>,
    pub source_token_program: String,
    pub destination_token_program: String,
    pub associated_token_program: String,
    pub system_program: String,
    pub remaining_accounts: Vec<PallasAccountMeta>,
}

impl SwapTobV3Accounts {
    /// Construct direct user-ATA (`useOkxSa = false`, zero commission/platform fee)
    /// account bundle where optional accounts `[5..=9]` use the router `program_id`
    /// readonly placeholder per Anchor optional-account convention.
    pub fn direct_no_sa(
        payer: impl Into<String>,
        source_token_account: impl Into<String>,
        destination_token_account: impl Into<String>,
        source_mint: impl Into<String>,
        destination_mint: impl Into<String>,
        source_token_program: impl Into<String>,
        destination_token_program: impl Into<String>,
        remaining_accounts: Vec<PallasAccountMeta>,
    ) -> Self {
        Self {
            payer: payer.into(),
            source_token_account: source_token_account.into(),
            destination_token_account: destination_token_account.into(),
            source_mint: source_mint.into(),
            destination_mint: destination_mint.into(),
            commission_account: None,
            platform_fee_account: None,
            sa_authority: None,
            source_token_sa: None,
            destination_token_sa: None,
            source_token_program: source_token_program.into(),
            destination_token_program: destination_token_program.into(),
            associated_token_program: ASSOCIATED_TOKEN_PROGRAM_ID.to_string(),
            system_program: SYSTEM_PROGRAM_ID.to_string(),
            remaining_accounts,
        }
    }

    /// Materialize the ordered `14 + remaining_accounts.len()` account metas,
    /// validating `router_program_id` (fail-closed on dead `6m2CDdhR...`) and all base58 pubkeys.
    pub fn to_account_metas(
        &self,
        router_program_id: &str,
    ) -> Result<Vec<PallasAccountMeta>, PallasTobError> {
        validate_router_program_id(router_program_id)?;

        let opt_meta = |opt: &Option<String>, writable_when_some: bool| -> Result<PallasAccountMeta, PallasTobError> {
            match opt {
                Some(pk) if pk != router_program_id => {
                    validate_pubkey_base58(pk)?;
                    Ok(PallasAccountMeta {
                        pubkey: pk.clone(),
                        is_signer: false,
                        is_writable: writable_when_some,
                    })
                }
                _ => Ok(PallasAccountMeta::new_readonly(router_program_id, false)),
            }
        };

        for fixed in [
            &self.payer,
            &self.source_token_account,
            &self.destination_token_account,
            &self.source_mint,
            &self.destination_mint,
            &self.source_token_program,
            &self.destination_token_program,
            &self.associated_token_program,
            &self.system_program,
        ] {
            validate_pubkey_base58(fixed)?;
        }
        for rem in &self.remaining_accounts {
            validate_pubkey_base58(&rem.pubkey)?;
        }

        let mut metas = Vec::with_capacity(FIXED_ACCOUNTS_LEN + self.remaining_accounts.len());
        metas.push(PallasAccountMeta::new(&self.payer, true)); // [0] payer (mut, signer)
        metas.push(PallasAccountMeta::new(&self.source_token_account, false)); // [1] src ATA (mut)
        metas.push(PallasAccountMeta::new(&self.destination_token_account, false)); // [2] dst ATA (mut)
        metas.push(PallasAccountMeta::new_readonly(&self.source_mint, false)); // [3] src mint
        metas.push(PallasAccountMeta::new_readonly(&self.destination_mint, false)); // [4] dst mint
        metas.push(opt_meta(&self.commission_account, true)?); // [5] commission_account
        metas.push(opt_meta(&self.platform_fee_account, true)?); // [6] platform_fee_account
        metas.push(opt_meta(&self.sa_authority, false)?); // [7] sa_authority
        metas.push(opt_meta(&self.source_token_sa, true)?); // [8] source_token_sa
        metas.push(opt_meta(&self.destination_token_sa, true)?); // [9] destination_token_sa
        metas.push(PallasAccountMeta::new_readonly(&self.source_token_program, false)); // [10]
        metas.push(PallasAccountMeta::new_readonly(&self.destination_token_program, false)); // [11]
        metas.push(PallasAccountMeta::new_readonly(&self.associated_token_program, false)); // [12]
        metas.push(PallasAccountMeta::new_readonly(&self.system_program, false)); // [13]

        debug_assert_eq!(metas.len(), FIXED_ACCOUNTS_LEN);
        metas.extend(self.remaining_accounts.iter().cloned());
        Ok(metas)
    }
}

/// Validate a raw `swap_tob_v3` account meta list emitted by Pallas `instructionLists`.
pub fn validate_swap_tob_v3_accounts(
    program_id: &str,
    accounts: &[PallasAccountMeta],
) -> Result<(), PallasTobError> {
    validate_router_program_id(program_id)?;
    if accounts.len() < FIXED_ACCOUNTS_LEN {
        return Err(PallasTobError::InsufficientAccounts {
            got: accounts.len(),
            min: FIXED_ACCOUNTS_LEN,
        });
    }
    if !accounts[0].is_signer || !accounts[0].is_writable {
        return Err(PallasTobError::InvalidAccountMeta(
            "account[0] (payer) must be signer + writable".into(),
        ));
    }
    if !accounts[1].is_writable || !accounts[2].is_writable {
        return Err(PallasTobError::InvalidAccountMeta(
            "accounts[1..=2] (source/destination token accounts) must be writable".into(),
        ));
    }
    for meta in accounts {
        validate_pubkey_base58(&meta.pubkey)?;
        // Never allow an executable router placeholder to be marked writable.
        if meta.pubkey == program_id && meta.is_writable {
            return Err(PallasTobError::InvalidAccountMeta(
                "router program_id placeholder marked writable (InvalidWritableAccount)".into(),
            ));
        }
    }
    Ok(())
}

#[cfg(feature = "solana")]
pub mod real {
    use super::*;
    use solana_sdk::{
        instruction::{AccountMeta, Instruction},
        pubkey::Pubkey,
    };
    use std::str::FromStr;

    fn parse_pk(s: &str) -> Result<Pubkey, PallasTobError> {
        Pubkey::from_str(s).map_err(|_| PallasTobError::InvalidPubkey(s.to_string()))
    }

    /// Build a `solana_sdk::instruction::Instruction` from structured `SwapTobV3Accounts`
    /// and `SwapTobV3Data` (rejecting dead `6m2CDdhR...` and hidden fees if requested).
    pub fn build_swap_tob_v3_ix(
        router_program_id: &str,
        accounts: &SwapTobV3Accounts,
        payload: &SwapTobV3Data,
    ) -> Result<Instruction, PallasTobError> {
        validate_router_program_id(router_program_id)?;
        let metas = accounts.to_account_metas(router_program_id)?;
        let data = encode_swap_tob_v3(payload)?;
        raw_pallas_ix_to_solana(router_program_id, &metas, data)
    }

    /// Convert a raw instruction from Pallas `POST /swap-instruction` (`instructionLists[i]`)
    /// into a `solana_sdk::instruction::Instruction`, enforcing dead-router rejection and
    /// (when the instruction is `swap_tob_v3`) 14-account + zero-hidden-fee invariants.
    pub fn raw_pallas_ix_to_solana(
        program_id: &str,
        accounts: &[PallasAccountMeta],
        data: Vec<u8>,
    ) -> Result<Instruction, PallasTobError> {
        validate_router_program_id(program_id)?;
        if data.len() >= 8 && data[..8] == SWAP_TOB_V3_DISCRIMINATOR {
            validate_swap_tob_v3_accounts(program_id, accounts)?;
            assert_zero_hidden_fees(&data)?;
        }
        let prog_pk = parse_pk(program_id)?;
        let mut sdk_metas = Vec::with_capacity(accounts.len());
        for m in accounts {
            let pk = parse_pk(&m.pubkey)?;
            let meta = if m.is_writable {
                AccountMeta::new(pk, m.is_signer)
            } else {
                AccountMeta::new_readonly(pk, m.is_signer)
            };
            sdk_metas.push(meta);
        }
        Ok(Instruction {
            program_id: prog_pk,
            accounts: sdk_metas,
            data,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ACTIVE_ROUTER: &str = "proVF4pMXVaYqmy4NjniPh4pqKNfMmsihgd4wdkCX3u";
    const WSOL: &str = "So11111111111111111111111111111111111111112";
    const USDC: &str = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";
    const JUP: &str = "JUPyiwrYJFskUPiHa7hkeR8VUtAeFoSYbKedZNsDvCN";

    #[test]
    fn test_discriminator_constant_exact_bytes() {
        assert_eq!(
            SWAP_TOB_V3_DISCRIMINATOR,
            [14, 191, 44, 246, 142, 225, 224, 157]
        );
        assert_ne!(SWAP_TOB_V3_DISCRIMINATOR, crate::dex_router_cpi::SWAP_DISCRIMINATOR);
    }

    #[cfg(feature = "solana")]
    #[test]
    fn test_discriminator_matches_sha256_global_swap_tob_v3() {
        use sha2::{Digest, Sha256};
        let hash = Sha256::digest(b"global:swap_tob_v3");
        assert_eq!(&hash[..8], &SWAP_TOB_V3_DISCRIMINATOR);
    }

    #[test]
    fn test_roundtrip_single_hop_and_max_in_u64_max() {
        let payload = SwapTobV3Data {
            args: SwapArgs::new_max_in(
                205_000_000,
                200_100_000,
                vec![vec![Route::single(4), Route::split(vec![2, 6], vec![60, 40]).unwrap()]],
            ),
            commission_info: 0,
            trim_rate: 0,
            platform_fee_rate: 0,
            order_id: 987_654_321,
        };
        assert!(payload.args.is_max_in());
        let bytes = encode_swap_tob_v3(&payload).unwrap();
        assert_eq!(&bytes[0..8], &SWAP_TOB_V3_DISCRIMINATOR);
        assert_eq!(
            u64::from_le_bytes(bytes[8..16].try_into().unwrap()),
            u64::MAX
        );

        let decoded = decode_swap_tob_v3(&bytes).unwrap();
        assert_eq!(decoded, payload);

        let trailer = assert_zero_hidden_fees(&bytes).unwrap();
        assert_eq!(trailer.amount_in, u64::MAX);
        assert_eq!(trailer.expect_amount_out, 205_000_000);
        assert_eq!(trailer.min_return, 200_100_000);
        assert_eq!(trailer.order_id, 987_654_321);
        assert!(assert_min_return_covers(&bytes, 200_010_000).is_ok());
        assert!(matches!(
            assert_min_return_covers(&bytes, 201_000_000),
            Err(PallasTobError::InsufficientMinReturn { .. })
        ));
    }

    #[cfg(feature = "solana")]
    #[test]
    fn test_differential_borsh_crate_parity() {
        let payload = SwapTobV3Data {
            args: SwapArgs {
                amount_in: 500_000_000,
                expect_amount_out: 75_123_456,
                min_return: 74_900_000,
                amounts: vec![300_000_000, 200_000_000],
                routes: vec![
                    vec![Route::single(3), Route::single(12)],
                    vec![Route::split(vec![4, 6], vec![70, 30]).unwrap()],
                ],
            },
            commission_info: 0,
            trim_rate: 0,
            platform_fee_rate: 0,
            order_id: 42,
        };

        let manual = encode_swap_tob_v3(&payload).unwrap();
        let mut expected = SWAP_TOB_V3_DISCRIMINATOR.to_vec();
        expected.extend_from_slice(&borsh::to_vec(&payload).unwrap());
        assert_eq!(manual, expected, "manual encoder must match borsh::to_vec bit-for-bit");

        let via_borsh: SwapTobV3Data = borsh::from_slice(&manual[8..]).unwrap();
        assert_eq!(via_borsh, payload);
    }

    #[test]
    fn test_rejects_hidden_commission_trim_or_platform_fee() {
        let mut payload = SwapTobV3Data {
            args: SwapArgs {
                amount_in: 100_000,
                expect_amount_out: 100_000,
                min_return: 99_000,
                amounts: vec![100_000],
                routes: vec![vec![Route::single(2)]],
            },
            commission_info: 0,
            trim_rate: 5, // positive-slippage skim!
            platform_fee_rate: 0,
            order_id: 1,
        };
        let bytes = encode_swap_tob_v3(&payload).unwrap();
        assert!(matches!(
            assert_zero_hidden_fees(&bytes),
            Err(PallasTobError::HiddenFeeOrTrim { trim_rate: 5, .. })
        ));

        payload.trim_rate = 0;
        payload.platform_fee_rate = 10;
        let bytes2 = encode_swap_tob_v3(&payload).unwrap();
        assert!(matches!(
            assert_zero_hidden_fees(&bytes2),
            Err(PallasTobError::HiddenFeeOrTrim {
                platform_fee_rate: 10,
                ..
            })
        ));
    }

    #[test]
    fn test_rejects_dead_6m2c_router_and_builds_14_plus_remaining_accounts() {
        assert!(matches!(
            validate_router_program_id(DEAD_OKX_V1_ROUTER_PROGRAM),
            Err(PallasTobError::DeadRouterProgram(_))
        ));
        assert!(validate_router_program_id(ACTIVE_ROUTER).is_ok());

        let rem = vec![
            PallasAccountMeta::new_readonly("whirLbMiicVdio4qvUfM5KAg6Ct8VwpYzGff3uctyCc", false),
            PallasAccountMeta::new(JUP, false),
        ];
        let accts = SwapTobV3Accounts::direct_no_sa(
            "96gYZGLnJYVFmbjzopPSU6QiEV5fGqZNyN9nmNhvrZU5",
            "HFqU5x63VTqvQss8hp11i4wVV8bD44PvwucfZ2bU7gRe",
            "Cw8CFyM9FkoMi7K7Crf6HNQqf4uEMzpKw6QNghXLvLkY",
            WSOL,
            USDC,
            SPL_TOKEN_PROGRAM_ID,
            SPL_TOKEN_PROGRAM_ID,
            rem,
        );

        assert!(matches!(
            accts.to_account_metas(DEAD_OKX_V1_ROUTER_PROGRAM),
            Err(PallasTobError::DeadRouterProgram(_))
        ));

        let metas = accts.to_account_metas(ACTIVE_ROUTER).unwrap();
        assert_eq!(metas.len(), 16); // 14 fixed + 2 remaining
        assert!(metas[0].is_signer && metas[0].is_writable);
        assert!(metas[1].is_writable && !metas[1].is_signer);
        assert!(metas[2].is_writable && !metas[2].is_signer);
        // Optional placeholders [5..=9] must be readonly ACTIVE_ROUTER
        for idx in 5..=9 {
            assert_eq!(metas[idx].pubkey, ACTIVE_ROUTER);
            assert!(!metas[idx].is_writable);
        }
        assert!(validate_swap_tob_v3_accounts(ACTIVE_ROUTER, &metas).is_ok());
    }
}
