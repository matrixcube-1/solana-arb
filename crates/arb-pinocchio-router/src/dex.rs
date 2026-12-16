use crate::wire::err_invalid_input;
use pinocchio::{error::ProgramError, Address};

pub const TOKEN_PROGRAM_ID: Address = Address::new_from_array([
    6, 221, 246, 225, 215, 101, 161, 147, 217, 203, 225, 70, 206, 235, 121, 172, 28, 180, 133,
    237, 95, 91, 55, 145, 58, 140, 245, 133, 126, 255, 0, 169,
]);

pub const TOKEN_2022_PROGRAM_ID: Address = Address::new_from_array([
    6, 221, 246, 225, 238, 117, 143, 222, 24, 66, 93, 188, 228, 108, 205, 218, 182, 26, 252, 77,
    131, 185, 13, 39, 254, 189, 249, 40, 216, 161, 139, 252,
]);

pub const RAYDIUM_V4_PROGRAM_ID: Address = Address::new_from_array([
    75, 217, 73, 196, 54, 2, 195, 63, 32, 119, 144, 237, 22, 163, 82, 76, 161, 185, 151, 92, 241,
    33, 162, 169, 12, 255, 236, 125, 248, 182, 138, 205,
]);

pub const RAYDIUM_CPMM_PROGRAM_ID: Address = Address::new_from_array([
    169, 42, 90, 139, 79, 41, 89, 82, 132, 37, 80, 170, 147, 253, 91, 149, 181, 172, 230, 168,
    235, 146, 12, 147, 148, 46, 67, 105, 12, 32, 236, 115,
]);

pub const RAYDIUM_CLMM_PROGRAM_ID: Address = Address::new_from_array([
    165, 213, 202, 158, 4, 207, 93, 181, 144, 183, 20, 186, 47, 227, 44, 177, 89, 19, 63, 193,
    193, 146, 183, 34, 87, 253, 7, 211, 156, 176, 64, 30,
]);

pub const ORCA_WHIRLPOOL_PROGRAM_ID: Address = Address::new_from_array([
    14, 3, 104, 95, 142, 144, 144, 83, 228, 88, 18, 28, 102, 245, 167, 106, 237, 199, 112, 106,
    161, 28, 130, 248, 170, 149, 42, 143, 43, 120, 121, 169,
]);

pub const METEORA_DLMM_PROGRAM_ID: Address = Address::new_from_array([
    4, 233, 225, 47, 188, 132, 232, 38, 201, 50, 204, 233, 226, 100, 12, 206, 21, 89, 12, 28, 98,
    115, 176, 146, 87, 8, 186, 59, 133, 32, 176, 188,
]);

pub const PUMPSWAP_PROGRAM_ID: Address = Address::new_from_array([
    12, 20, 222, 252, 130, 94, 198, 118, 148, 37, 8, 24, 187, 101, 64, 101, 244, 41, 141, 49, 86,
    213, 113, 180, 212, 248, 9, 12, 24, 233, 168, 99,
]);

pub const VARIANT_RAYDIUM_V4: u8 = 0;
pub const VARIANT_RAYDIUM_CPMM: u8 = 1;
pub const VARIANT_RAYDIUM_CLMM_V1: u8 = 2;
pub const VARIANT_RAYDIUM_CLMM_V2: u8 = 3;
pub const VARIANT_ORCA_WHIRLPOOL_V2: u8 = 4;
pub const VARIANT_METEORA_DLMM_SWAP2: u8 = 5;
pub const VARIANT_PUMPSWAP_BUY_EXACT_QUOTE_IN_V2: u8 = 6;
pub const VARIANT_PUMPSWAP_SELL_V2: u8 = 7;

const RAYDIUM_CPMM_DISC: [u8; 8] = [0x8f, 0xbe, 0x5a, 0xda, 0xc4, 0x1e, 0x33, 0xde];
const RAYDIUM_CLMM_SWAP_DISC: [u8; 8] = [0xf8, 0xc6, 0x9e, 0x91, 0xe1, 0x75, 0x87, 0xc8];
const RAYDIUM_CLMM_SWAP_V2_DISC: [u8; 8] = [0x2b, 0x04, 0xed, 0x0b, 0x1a, 0xc9, 0x1e, 0x62];
const ORCA_WHIRLPOOL_SWAP_V2_DISC: [u8; 8] = [0x2b, 0x04, 0xed, 0x0b, 0x1a, 0xc9, 0x1e, 0x62];
const METEORA_DLMM_SWAP2_DISC: [u8; 8] = [0x41, 0x4b, 0x3f, 0x4c, 0xeb, 0x5b, 0x5b, 0x88];
const PUMPSWAP_BUY_V2_DISC: [u8; 8] = [194, 171, 28, 70, 104, 77, 91, 47];
const PUMPSWAP_SELL_V2_DISC: [u8; 8] = [93, 246, 130, 60, 231, 233, 64, 178];

const ORCA_MIN_SQRT_PRICE_X64: u128 = 4_295_048_016;
const ORCA_MAX_SQRT_PRICE_X64: u128 = 79_226_673_515_401_279_992_447_579_055;

#[inline(always)]
pub const fn expected_program_id(dex_variant: u8) -> Option<&'static Address> {
    match dex_variant {
        VARIANT_RAYDIUM_V4 => Some(&RAYDIUM_V4_PROGRAM_ID),
        VARIANT_RAYDIUM_CPMM => Some(&RAYDIUM_CPMM_PROGRAM_ID),
        VARIANT_RAYDIUM_CLMM_V1 | VARIANT_RAYDIUM_CLMM_V2 => Some(&RAYDIUM_CLMM_PROGRAM_ID),
        VARIANT_ORCA_WHIRLPOOL_V2 => Some(&ORCA_WHIRLPOOL_PROGRAM_ID),
        VARIANT_METEORA_DLMM_SWAP2 => Some(&METEORA_DLMM_PROGRAM_ID),
        VARIANT_PUMPSWAP_BUY_EXACT_QUOTE_IN_V2 | VARIANT_PUMPSWAP_SELL_V2 => {
            Some(&PUMPSWAP_PROGRAM_ID)
        }
        _ => None,
    }
}

pub fn encode_swap_ix_data<'a>(
    dex_variant: u8,
    a_to_b: u8,
    cur_in: u64,
    buf: &'a mut [u8; 48],
) -> Result<&'a [u8], ProgramError> {
    if cur_in == 0 || a_to_b > 1 {
        return Err(err_invalid_input());
    }
    let in_bytes = cur_in.to_le_bytes();
    let zero_u64 = [0u8; 8];

    match dex_variant {
        VARIANT_RAYDIUM_V4 => {
            buf[0] = 0x10;
            buf[1..9].copy_from_slice(&in_bytes);
            buf[9..17].copy_from_slice(&zero_u64);
            Ok(&buf[..17])
        }
        VARIANT_RAYDIUM_CPMM => {
            buf[..8].copy_from_slice(&RAYDIUM_CPMM_DISC);
            buf[8..16].copy_from_slice(&in_bytes);
            buf[16..24].copy_from_slice(&zero_u64);
            Ok(&buf[..24])
        }
        VARIANT_RAYDIUM_CLMM_V1 => {
            buf[..8].copy_from_slice(&RAYDIUM_CLMM_SWAP_DISC);
            buf[8..16].copy_from_slice(&in_bytes);
            buf[16..24].copy_from_slice(&zero_u64);
            buf[24..40].copy_from_slice(&0u128.to_le_bytes());
            buf[40] = 1u8;
            Ok(&buf[..41])
        }
        VARIANT_RAYDIUM_CLMM_V2 => {
            buf[..8].copy_from_slice(&RAYDIUM_CLMM_SWAP_V2_DISC);
            buf[8..16].copy_from_slice(&in_bytes);
            buf[16..24].copy_from_slice(&zero_u64);
            buf[24..40].copy_from_slice(&0u128.to_le_bytes());
            buf[40] = 1u8;
            Ok(&buf[..41])
        }
        VARIANT_ORCA_WHIRLPOOL_V2 => {
            let sqrt_limit = if a_to_b != 0 {
                ORCA_MIN_SQRT_PRICE_X64
            } else {
                ORCA_MAX_SQRT_PRICE_X64
            };
            buf[..8].copy_from_slice(&ORCA_WHIRLPOOL_SWAP_V2_DISC);
            buf[8..16].copy_from_slice(&in_bytes);
            buf[16..24].copy_from_slice(&zero_u64);
            buf[24..40].copy_from_slice(&sqrt_limit.to_le_bytes());
            buf[40] = 1u8;
            buf[41] = a_to_b;
            buf[42] = 0u8;
            Ok(&buf[..43])
        }
        VARIANT_METEORA_DLMM_SWAP2 => {
            buf[..8].copy_from_slice(&METEORA_DLMM_SWAP2_DISC);
            buf[8..16].copy_from_slice(&in_bytes);
            buf[16..24].copy_from_slice(&zero_u64);
            buf[24..28].copy_from_slice(&0u32.to_le_bytes());
            Ok(&buf[..28])
        }
        VARIANT_PUMPSWAP_BUY_EXACT_QUOTE_IN_V2 => {
            buf[..8].copy_from_slice(&PUMPSWAP_BUY_V2_DISC);
            buf[8..16].copy_from_slice(&in_bytes);
            buf[16..24].copy_from_slice(&1u64.to_le_bytes());
            Ok(&buf[..24])
        }
        VARIANT_PUMPSWAP_SELL_V2 => {
            buf[..8].copy_from_slice(&PUMPSWAP_SELL_V2_DISC);
            buf[8..16].copy_from_slice(&in_bytes);
            buf[16..24].copy_from_slice(&1u64.to_le_bytes());
            Ok(&buf[..24])
        }
        _ => Err(err_invalid_input()),
    }
}
