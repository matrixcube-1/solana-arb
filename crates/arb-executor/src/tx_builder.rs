//! TX Builder — Atomic transaction plan for flash loan arbitrage.
//!
//! Corrected from docs/archive/2026-04-20/STRATEGIC_INTEL.md analysis:
//!   C1: Swap via CPI to DEX-Router 6m2CDdhRgxpH4WjvdzxAYbGxwdGUz5MziiL5jek2kBma
//!   C3: Kamino borrowIxIndex = 2 (after 2× compute budget)
//!   C4: Tip = dynamic ~40µSOL (not 0.001 SOL)
//!   C5: priority_fee = 0 for sendBundle (only tip matters)
//!
//! Final TX order:
//!   ix[0] ComputeBudget::set_limit(800K)
//!   ix[1] ComputeBudget::set_price(0)        ← NO priority fee for bundles
//!   ix[2] Kamino::flash_borrow(amount)        ← borrowIxIndex = 2
//!   ix[3..N] DEXRouter::swap (CPI to 6m2C)   ← on-chain routing, 0ms
//!   ix[N+1] Kamino::flash_repay(amount+9bps)
//!   ix[N+2] SystemProgram::transfer(tip)      ← NOT in ALT
//!
//! On Solana: if ANY instruction fails → entire TX reverts. Zero dust.

use thiserror::Error;

pub const DEX_ROUTER_PROGRAM: &str = "6m2CDdhRgxpH4WjvdzxAYbGxwdGUz5MziiL5jek2kBma";
pub const KAMINO_PROGRAM: &str = "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD";
pub const KAMINO_MARKET: &str = "7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF";
pub const KAMINO_BORROW_IX_INDEX: u8 = 2; // After ix[0] compute_limit + ix[1] compute_price

#[derive(Error, Debug)]
pub enum TxBuildError {
    #[error("Empty swap route")]
    EmptyRoute,
    #[error("Flash loan amount must be positive")]
    InvalidAmount,
    #[error("Tip account required")]
    NoTipAccount,
}

/// Instruction type in the atomic TX plan.
#[derive(Debug, Clone, PartialEq)]
pub enum TxInstruction {
    ComputeUnitLimit(u32),
    ComputeUnitPrice(u64),
    FlashBorrow { amount_lamports: u64 },
    DexRouterSwap {
        program_id: String,    // 6m2CDdhRgxpH4WjvdzxAYbGxwdGUz5MziiL5jek2kBma
        input_mint: String,
        output_mint: String,
        amount_in: u64,
        min_return: u64,       // slippage protection
        dex_type: String,      // "RaydiumSwap", "Whirlpool", etc.
    },
    FlashRepay { amount_lamports: u64 },
    JitoTip { lamports: u64, tip_account: String },
}

/// Complete transaction plan (ordered list of instructions).
#[derive(Debug)]
pub struct TxPlan {
    pub instructions: Vec<TxInstruction>,
    pub flash_borrow_amount: u64,
    pub flash_repay_amount: u64,
    pub jito_tip_lamports: u64,
    pub total_compute_units: u32,
}

/// Build an atomic TX plan from swap pairs.
///
/// Kamino flash fee = 9 bps (0.09%)
pub fn build_tx_plan(
    swap_pairs: &[(String, String)],
    borrow_lamports: u64,
    jito_tip_lamports: u64,
    tip_account: &str,
    compute_unit_limit: u32,
    _priority_fee_micro_lamports: u64,
) -> Result<TxPlan, TxBuildError> {
    if swap_pairs.is_empty() {
        return Err(TxBuildError::EmptyRoute);
    }
    if borrow_lamports == 0 {
        return Err(TxBuildError::InvalidAmount);
    }
    if tip_account.is_empty() {
        return Err(TxBuildError::NoTipAccount);
    }

    // Kamino flash fee: 9 bps = 0.0009
    let flash_fee = (borrow_lamports as f64 * 0.0009).ceil() as u64;
    let repay_amount = borrow_lamports + flash_fee;

    let mut instructions = Vec::with_capacity(swap_pairs.len() + 5);

    // 1. Compute budget (C5: priority_fee = 0 for sendBundle, only tip matters)
    instructions.push(TxInstruction::ComputeUnitLimit(compute_unit_limit));
    instructions.push(TxInstruction::ComputeUnitPrice(0)); // C5: always 0 for bundles

    // 2. Flash borrow
    instructions.push(TxInstruction::FlashBorrow {
        amount_lamports: borrow_lamports,
    });

    // 3. Swaps via CPI to DEX-Router on-chain (C1: not HTTP, direct CPI)
    // M10 FIX: First swap uses borrow amount, subsequent swaps use 0 (= full output of previous)
    for (i, (input, output)) in swap_pairs.iter().enumerate() {
        let swap_amount = if i == 0 { borrow_lamports } else { 0 }; // 0 = use all output from previous
        let min_ret = if swap_amount > 0 {
            // Apply slippage tolerance (e.g., 50 bps = 0.5% loss tolerated)
            (swap_amount as f64 * 0.995) as u64 // conservative 50 bps
        } else {
            1 // minimum 1 lamport to prevent zero-output swaps
        };
        instructions.push(TxInstruction::DexRouterSwap {
            program_id: DEX_ROUTER_PROGRAM.to_string(),
            input_mint: input.clone(),
            output_mint: output.clone(),
            amount_in: swap_amount,
            min_return: min_ret,
            dex_type: "RaydiumSwap".to_string(), // default, refined by route optimizer
        });
    }

    // 4. Flash repay
    instructions.push(TxInstruction::FlashRepay {
        amount_lamports: repay_amount,
    });

    // 5. Jito tip
    instructions.push(TxInstruction::JitoTip {
        lamports: jito_tip_lamports,
        tip_account: tip_account.to_string(),
    });

    Ok(TxPlan {
        instructions,
        flash_borrow_amount: borrow_lamports,
        flash_repay_amount: repay_amount,
        jito_tip_lamports,
        total_compute_units: compute_unit_limit,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_tx_plan_instruction_order() {
        let pairs = vec![
            ("SOL".into(), "WIF".into()),
            ("WIF".into(), "BONK".into()),
            ("BONK".into(), "SOL".into()),
        ];
        let plan = build_tx_plan(&pairs, 1_000_000_000, 10_000, "JITO_TIP", 800_000, 5000).unwrap();

        // Order: CU_limit, CU_price, borrow, swap×3, repay, tip = 8 instructions
        assert_eq!(plan.instructions.len(), 8);
        assert!(matches!(plan.instructions[0], TxInstruction::ComputeUnitLimit(800_000)));
        assert!(matches!(plan.instructions[1], TxInstruction::ComputeUnitPrice(0))); // C5: 0 for bundles
        assert!(matches!(plan.instructions[2], TxInstruction::FlashBorrow { .. }));
        assert!(matches!(plan.instructions[3], TxInstruction::DexRouterSwap { .. }));
        assert!(matches!(plan.instructions[4], TxInstruction::DexRouterSwap { .. }));
        assert!(matches!(plan.instructions[5], TxInstruction::DexRouterSwap { .. }));
        assert!(matches!(plan.instructions[6], TxInstruction::FlashRepay { .. }));
        assert!(matches!(plan.instructions[7], TxInstruction::JitoTip { .. }));
    }

    #[test]
    fn test_flash_fee_9bps() {
        let pairs = vec![("A".into(), "B".into()), ("B".into(), "A".into())];
        let plan = build_tx_plan(&pairs, 1_000_000_000, 10_000, "TIP", 800_000, 0).unwrap();

        // 1 SOL = 1_000_000_000 lamports. Fee = 0.09% = 900_000 lamports
        assert_eq!(plan.flash_borrow_amount, 1_000_000_000);
        assert_eq!(plan.flash_repay_amount, 1_000_900_000);
    }

    #[test]
    fn test_empty_route_error() {
        let err = build_tx_plan(&[], 1_000_000, 10_000, "TIP", 800_000, 0).unwrap_err();
        assert!(matches!(err, TxBuildError::EmptyRoute));
    }

    #[test]
    fn test_zero_amount_error() {
        let pairs = vec![("A".into(), "B".into())];
        let err = build_tx_plan(&pairs, 0, 10_000, "TIP", 800_000, 0).unwrap_err();
        assert!(matches!(err, TxBuildError::InvalidAmount));
    }

    #[test]
    fn test_no_tip_account_error() {
        let pairs = vec![("A".into(), "B".into())];
        let err = build_tx_plan(&pairs, 1_000_000, 10_000, "", 800_000, 0).unwrap_err();
        assert!(matches!(err, TxBuildError::NoTipAccount));
    }

    #[test]
    fn test_dry_run_plan_is_inspectable() {
        let pairs = vec![("SOL".into(), "WIF".into()), ("WIF".into(), "SOL".into())];
        let plan = build_tx_plan(&pairs, 500_000_000, 1_000_000, "TIP_ACC", 400_000, 100).unwrap();

        // Verify plan can be inspected without sending
        assert_eq!(plan.jito_tip_lamports, 1_000_000);
        assert_eq!(plan.total_compute_units, 400_000);
        assert!(plan.flash_repay_amount > plan.flash_borrow_amount);
    }
}
