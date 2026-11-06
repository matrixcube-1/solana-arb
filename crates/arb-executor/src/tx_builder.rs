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
//!   ix[N+1] Kamino::flash_repay(amount+0.1bp)
//!   ix[N+2] SystemProgram::transfer(tip)      ← NOT in ALT
//!
//! On Solana: if ANY instruction fails → entire TX reverts. Zero dust.

use thiserror::Error;

pub const DEX_ROUTER_PROGRAM: &str = "6m2CDdhRgxpH4WjvdzxAYbGxwdGUz5MziiL5jek2kBma";
pub const KAMINO_PROGRAM: &str = "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD";
pub const KAMINO_MARKET: &str = "7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF";
pub const KAMINO_BORROW_IX_INDEX: u8 = 2; // After ix[0] compute_limit + ix[1] compute_price

/// J2-M: Default provider name (keeps backwards-compat with pre-router callers).
/// Downstream dispatch in `tx_compiler::real::plan_to_instructions` matches on this.
pub const KAMINO_PROVIDER_NAME: &str = "kamino";
/// J2-M: Default fee bps for Kamino (matches `FlashloanProvider::fee_bps` for `KaminoProvider`).
/// Measured on-chain: `flashLoanFeeSf = 1e-5` = 0.1 bp (SOL/USDC reserves, offset 4904).
pub const KAMINO_FEE_BPS: f64 = 0.1;

#[derive(Error, Debug)]
pub enum TxBuildError {
    #[error("Empty swap route")]
    EmptyRoute,
    #[error("Flash loan amount must be positive")]
    InvalidAmount,
    #[error("Tip account required")]
    NoTipAccount,
    #[error("Invalid fee_bps: {0} (must be in (0, 1000])")]
    InvalidFeeBps(f64),
    #[error("Empty provider name")]
    EmptyProvider,
    #[error("dex_types length {0} does not match swap legs {1}")]
    DexTypeMismatch(usize, usize),
}

/// Instruction type in the atomic TX plan.
///
/// J2-M (2026-04-24): `FlashBorrow` and `FlashRepay` carry a `provider` tag so
/// the downstream compiler can dispatch to the correct on-chain program
/// (Kamino today, Solend at J2-E). `matches!(ix, TxInstruction::FlashBorrow { .. })`
/// patterns remain valid thanks to the `..` rest wildcard — no existing test
/// needs to be updated.
#[derive(Debug, Clone, PartialEq)]
pub enum TxInstruction {
    ComputeUnitLimit(u32),
    ComputeUnitPrice(u64),
    FlashBorrow {
        amount_lamports: u64,
        /// Provider tag (e.g. `"kamino"`). Consumed by `tx_compiler::real` to
        /// build the correct program instruction.
        provider: String,
    },
    DexRouterSwap {
        program_id: String,    // 6m2CDdhRgxpH4WjvdzxAYbGxwdGUz5MziiL5jek2kBma
        input_mint: String,
        output_mint: String,
        amount_in: u64,
        min_return: u64,       // slippage protection
        dex_type: String,      // "RaydiumSwap", "Whirlpool", etc.
    },
    FlashRepay {
        amount_lamports: u64,
        /// Must match the borrow's `provider` — enforced by `build_tx_plan_for_provider`.
        provider: String,
    },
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

/// Build an atomic TX plan from swap pairs, **hard-coded to Kamino 0.1 bp**.
///
/// This is the legacy entry point kept for backwards compatibility with
/// all existing callers (main.rs pre-J2-M, 22 test call-sites). It
/// delegates to [`build_tx_plan_for_provider`] with `"kamino"` / 0.1 bp.
///
/// New callers aware of the [`FlashloanRouter`](crate::flashloan::FlashloanRouter)
/// should use [`build_tx_plan_for_provider`] directly.
pub fn build_tx_plan(
    swap_pairs: &[(String, String)],
    borrow_lamports: u64,
    jito_tip_lamports: u64,
    tip_account: &str,
    compute_unit_limit: u32,
    priority_fee_micro_lamports: u64,
) -> Result<TxPlan, TxBuildError> {
    build_tx_plan_for_provider(
        swap_pairs,
        borrow_lamports,
        jito_tip_lamports,
        tip_account,
        compute_unit_limit,
        priority_fee_micro_lamports,
        KAMINO_PROVIDER_NAME,
        KAMINO_FEE_BPS,
    )
}

/// J2-M: build an atomic TX plan parameterised by flashloan provider.
///
/// * `provider_name` — short tag (`"kamino"`, `"solend"`) recorded on the
///   `FlashBorrow`/`FlashRepay` instructions so `tx_compiler::real` knows
///   which program to invoke.
/// * `fee_bps` — provider's flash-loan fee in basis points. Kamino = 0.1,
///   Solend ≈ 30. The caller typically reads this from
///   `FlashloanProvider::fee_bps()` after the router has picked a backend.
///
/// Validation :
/// * `fee_bps` must be `1..=1000` (0.01 % – 10 %). 0 is invalid because
///   flashloans always have a fee; values above 10 % suggest a misconfig.
/// * `provider_name` must be non-empty.
///
/// Fee math uses integer ceiling: `(principal * fee_bps + 9_999) / 10_000`.
/// This preserves ceiling semantics: `(1 SOL * 0.1) / 10_000 = 10_000`
/// (previously 9 bps → 900_000; fee corrected to on-chain `flashLoanFeeSf`).
#[allow(clippy::too_many_arguments)]
pub fn build_tx_plan_for_provider(
    swap_pairs: &[(String, String)],
    borrow_lamports: u64,
    jito_tip_lamports: u64,
    tip_account: &str,
    compute_unit_limit: u32,
    priority_fee_micro_lamports: u64,
    provider_name: &str,
    fee_bps: f64,
) -> Result<TxPlan, TxBuildError> {
    build_tx_plan_for_provider_with_dex(
        swap_pairs,
        &[],
        borrow_lamports,
        jito_tip_lamports,
        tip_account,
        compute_unit_limit,
        provider_name,
        fee_bps,
        "",
        priority_fee_micro_lamports,
        // [issue #2] Legacy callers don't thread expected profit — keeps
        // the old `min_return = repay` floor. Pre-canary only.
        0,
        None,
    )
}

/// [AUDIT-FIX C] DEX-aware plan builder. `dex_types[i]` carries the router
/// `DexType` NAME for leg `i` (see `DexType::from_str_name` and
/// `dex_name_to_router_type`); an empty slice keeps the legacy
/// `"RaydiumSwap"` default for every leg.
///
/// [AUDIT-FIX E2] `hub_mint`: when non-empty and the LAST swap outputs the
/// hub/borrow mint, that leg's `min_return` is raised to the repay amount —
/// an under-returning final swap then fails at the swap ix itself (same
/// atomicity, better error signal) instead of relying solely on the repay
/// ix. Intermediate legs keep `min_return = 1` (see TB2 rationale below).
///
/// [issue #2] `min_return_last_leg_profit_lamports`: optional extra floor
/// added to the last-leg `min_return` when the cycle returns to the hub
/// mint. The floor becomes `repay_amount + expected_profit_lamports`,
/// enforcing on-chain that the cycle produces at least the profit the
/// gate thought it was getting. `0` keeps the legacy behaviour
/// (floor = repay only — preserves backwards compatibility with existing
/// callers that have not threaded the expected profit through). Pre-canary
/// callers MUST pass the bit-exact `pnl_net_sol × 1e9` from the sizing
/// layer; a `0` value here means the TX can land at exactly the repay
/// amount (zero profit, gas + tip wasted) — acceptable for dry-run / fork
/// PoC, NOT acceptable before signing with real funds.
/// [DEX-CPI] `leg_amounts`: montants d'input explicites par leg (unités
/// de base de l'input mint de chaque leg). Requis pour la CPI directe :
/// les programmes DEX ne lisent pas les soldes — `amount_in = 0`
/// (la convention cascade du router OKX, mort) produit un revert
/// `ZeroTradableAmount`. Quand `None`, le comportement legacy est
/// conservé (leg 0 = borrow, cascade 0) — acceptable pour le stub /
/// tests, PAS pour l'exécution réelle.
#[allow(clippy::too_many_arguments)]
pub fn build_tx_plan_for_provider_with_dex(
    swap_pairs: &[(String, String)],
    dex_types: &[String],
    borrow_lamports: u64,
    jito_tip_lamports: u64,
    tip_account: &str,
    compute_unit_limit: u32,
    provider_name: &str,
    fee_bps: f64,
    hub_mint: &str,
    priority_fee_micro_lamports: u64,
    min_return_last_leg_profit_lamports: u64,
    leg_amounts: Option<&[u64]>,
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
    if provider_name.is_empty() {
        return Err(TxBuildError::EmptyProvider);
    }
    // 1 bps = 0.01 %, 1000 bps = 10 %. Reject 0 and anything unrealistic.
    if !(fee_bps > 0.0) || fee_bps > 1000.0 {
        return Err(TxBuildError::InvalidFeeBps(fee_bps));
    }
    if !dex_types.is_empty() && dex_types.len() != swap_pairs.len() {
        return Err(TxBuildError::DexTypeMismatch(dex_types.len(), swap_pairs.len()));
    }

    // Ceiling fee math: ceil(borrow * fee_bps / 10_000), matching the
    // but avoids FP rounding quirks for very large principals.
    let flash_fee = (borrow_lamports as f64 * fee_bps / 10_000.0).ceil() as u64;
    let repay_amount = borrow_lamports.saturating_add(flash_fee);

    let mut instructions = Vec::with_capacity(swap_pairs.len() + 5);

    // 1. Compute budget (C5: priority_fee = 0 for sendBundle, only tip matters).
    // [PRIORITY-FEE FIX] The parameter was declared, forwarded, then dropped
    // (`_priority_fee_micro_lamports`) and the ix hardcoded to 0 — every TOML
    // carried the field but serde→builder never reached it. Now wired:
    // configs keep 0 for Jito/BlockRazor bundle paths; a nonzero value pays
    // real CU price on every LANDED tx (success or revert) on direct-submit
    // paths where priority auctions matter.
    instructions.push(TxInstruction::ComputeUnitLimit(compute_unit_limit));
    instructions.push(TxInstruction::ComputeUnitPrice(priority_fee_micro_lamports));

    // 2. Flash borrow (J2-M: provider tag carried downstream)
    instructions.push(TxInstruction::FlashBorrow {
        amount_lamports: borrow_lamports,
        provider: provider_name.to_string(),
    });

    // 3. Swaps via CPI to DEX-Router on-chain (C1: not HTTP, direct CPI)
    // M10 FIX: First swap uses borrow amount, subsequent swaps use 0 (= full output of previous)
    //
    // [JX/M5 PROD 2026-04-27] TB1+TB2 fix: per-leg min_return semantics.
    //
    // Previous code computed `min_return = swap_amount × 0.995` for the
    // first leg, which is **dimensionally wrong**: `min_return` is an
    // output quantity (in the OUTPUT mint's decimals), but the formula
    // treats it as if it were the input. The "50 bps slippage tolerance"
    // it claimed to provide was therefore vacuous.
    //
    // The CORRECT design relies on Solana's atomicity invariant: if any
    // step in the cycle (including the final flash_repay) fails the
    // budget check, the ENTIRE transaction reverts atomically. We pay
    // gas + tip on revert but never lose principal. So `min_return = 1`
    // (just enough to refuse a literally zero output) is the safest
    // conservative default. True slippage protection is enforced at:
    //   1. MILP input stage (alpha cap = 0.20, fees in beta, gamma).
    //   2. Flash_repay sanity check on-chain (atomic revert if balance
    //      insufficient after the final swap).
    //
    // For tighter per-leg slippage (e.g. to prevent sandwich attacks
    // when a single mempool watcher front-runs us), pass a non-default
    // `min_return_per_leg` via a future overload — out of scope here.
    for (i, (input, output)) in swap_pairs.iter().enumerate() {
        // [DEX-CPI] With `leg_amounts`, every leg carries its explicit
        // raw input amount (typically the quoted out of the previous
        // leg). Legacy fallback: leg 0 = borrow, others cascade 0 (dead
        // OKX router convention — reverts on-chain under direct CPI).
        let amount_in = match leg_amounts {
            Some(v) => *v.get(i).unwrap_or(&0),
            None => if i == 0 { borrow_lamports } else { 0 },
        };
        // [AUDIT-FIX E2] Last-leg floor: when the cycle returns to the
        // borrowed mint, require the swap to produce at least the repay.
        // Atomicity already protects principal — this just turns the
        // failure into a swap-ix revert with a meaningful error instead
        // of a cryptic repay-ix shortfall.
        //
        // [issue #2] The floor is `repay_amount + expected_profit_lamports`
        // when the caller has threaded the bit-exact net PnL from the
        // sizing layer. Without the profit floor, a TX landing at exactly
        // `repay_amount` succeeds — burning gas + Jito tip for zero PnL.
        // A TX landing at `repay + 0.0001 SOL` also succeeds — far below
        // the profit the gate thought it was getting. Both are silent
        // money losers. The profit floor reverts those at the swap ix.
        let min_return = if i + 1 == swap_pairs.len()
            && !hub_mint.is_empty()
            && output == hub_mint
        {
            repay_amount.saturating_add(min_return_last_leg_profit_lamports)
        } else {
            1
        };
        instructions.push(TxInstruction::DexRouterSwap {
            // Dead field: nothing consumes program_id — the compile path
            // resolves the real venue program from accts.pool_program
            // (dex_cpi dispatch). Left empty so no corpse is stamped.
            program_id: String::new(),
            input_mint: input.clone(),
            output_mint: output.clone(),
            amount_in,
            min_return,
            // [AUDIT-FIX C] Per-leg DEX — the graph's edge dex carried up
            // from the snapshot, not a blanket "RaydiumSwap".
            dex_type: dex_types
                .get(i)
                .cloned()
                .unwrap_or_else(|| "RaydiumSwap".to_string()),
        });
    }

    // 4. Flash repay (J2-M: same provider tag as the borrow)
    // [FEE-AUDIT 2026-11-04 — K1 FIX] Kamino `flash_repay_reserve_liquidity`
    // expects liquidity_amount == the ORIGINAL BORROWED PRINCIPAL: the
    // program computes principal+fee itself and the sysvar introspection
    // check requires symmetry with the borrow ix. Passing borrow+fee made
    // the repay argument mismatch the borrow → revert (InvalidFlashRepay)
    // or double fee. `repay_amount` (borrow+fee) stays correct for the
    // last-swap min_return floor and `flash_repay_amount` accounting.
    instructions.push(TxInstruction::FlashRepay {
        amount_lamports: borrow_lamports,
        provider: provider_name.to_string(),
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

    /// [AUDIT-FIX C] Per-leg dex_type must come from `dex_types[i]`, not a
    /// blanket "RaydiumSwap" — a Whirlpool leg encoded as RaydiumSwap
    /// produces garbage accounts.
    #[test]
    fn test_dex_types_propagate_per_leg() {
        let pairs = vec![
            ("SOL".into(), "A".into()),
            ("A".into(), "B".into()),
            ("B".into(), "SOL".into()),
        ];
        let dex = vec![
            "MeteoraDlmm".to_string(),
            "Whirlpool".to_string(),
            "RaydiumClmmSwap".to_string(),
        ];
        let plan = build_tx_plan_for_provider_with_dex(
            &pairs, &dex, 1_000_000_000, 10_000, "TIP", 800_000, "kamino", 9.0, "", 0, 0, None,
        )
        .unwrap();
        let got: Vec<String> = plan
            .instructions
            .iter()
            .filter_map(|ix| match ix {
                TxInstruction::DexRouterSwap { dex_type, .. } => Some(dex_type.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(got, dex);
    }

    /// [AUDIT-FIX C] Empty dex_types keeps the legacy default — back-compat.
    #[test]
    fn test_dex_types_empty_defaults_raydium() {
        let pairs = vec![("SOL".into(), "A".into()), ("A".into(), "SOL".into())];
        let plan = build_tx_plan_for_provider_with_dex(
            &pairs, &[], 1_000_000_000, 10_000, "TIP", 800_000, "kamino", 9.0, "", 0, 0, None,
        )
        .unwrap();
        for ix in &plan.instructions {
            if let TxInstruction::DexRouterSwap { dex_type, .. } = ix {
                assert_eq!(dex_type, "RaydiumSwap");
            }
        }
    }

    #[test]
    fn test_dex_types_length_mismatch_errors() {
        let pairs = vec![("SOL".into(), "A".into()), ("A".into(), "SOL".into())];
        let dex = vec!["Whirlpool".to_string()];
        let err = build_tx_plan_for_provider_with_dex(
            &pairs, &dex, 1_000_000_000, 10_000, "TIP", 800_000, "kamino", 9.0, "", 0, 0, None,
        )
        .expect_err("1 dex for 2 legs must error");
        assert!(matches!(err, TxBuildError::DexTypeMismatch(1, 2)));
    }

    /// [AUDIT-FIX E2] Final leg returning to the hub mint must demand the
    /// repay amount — intermediate legs keep the 1-lamport floor.
    ///
    /// [issue #2] When `min_return_last_leg_profit_lamports = 0` (legacy
    /// callers), the floor stays at `repay` exactly — back-compat for
    /// callers that have not threaded the expected profit through.
    #[test]
    fn test_last_leg_min_return_is_repay_when_output_is_hub() {
        let pairs = vec![
            ("SOL".into(), "A".into()),
            ("A".into(), "SOL".into()),
        ];
        let borrow = 1_000_000_000u64;
        let plan = build_tx_plan_for_provider_with_dex(
            &pairs, &[], borrow, 10_000, "TIP", 800_000, "kamino", 9.0,
            "SOL", 0, 0, None,
        )
        .unwrap();
        let repay = plan.flash_repay_amount;
        let swaps: Vec<&TxInstruction> = plan
            .instructions
            .iter()
            .filter(|ix| matches!(ix, TxInstruction::DexRouterSwap { .. }))
            .collect();
        assert!(matches!(
            swaps[0],
            TxInstruction::DexRouterSwap { min_return: 1, .. }
        ));
        assert!(matches!(
            swaps[1],
            TxInstruction::DexRouterSwap { min_return, .. } if *min_return == repay
        ));
    }

    /// [issue #2] Pre-canary path: when the caller threads the bit-exact
    /// expected profit (in lamports), the last-leg floor becomes
    /// `repay + expected_profit`. A TX landing below this floor reverts
    /// at the swap ix — atomic, no silent money-losing success.
    #[test]
    fn test_last_leg_min_return_includes_expected_profit() {
        let pairs = vec![
            ("SOL".into(), "A".into()),
            ("A".into(), "SOL".into()),
        ];
        let borrow = 1_000_000_000u64; // 1 SOL
        let expected_profit_lamports = 50_000u64; // 0.00005 SOL = 50k lamports
        let plan = build_tx_plan_for_provider_with_dex(
            &pairs, &[], borrow, 10_000, "TIP", 800_000, "kamino", 9.0,
            "SOL", 0, expected_profit_lamports, None,
        )
        .unwrap();
        let repay = plan.flash_repay_amount;
        let last = plan
            .instructions
            .iter()
            .filter(|ix| matches!(ix, TxInstruction::DexRouterSwap { .. }))
            .last()
            .unwrap();
        let expected_floor = repay + expected_profit_lamports;
        assert!(
            matches!(last, TxInstruction::DexRouterSwap { min_return, .. } if *min_return == expected_floor),
            "last leg min_return must be repay ({}) + profit ({}) = {}, got {:?}",
            repay, expected_profit_lamports, expected_floor, last
        );
    }

    /// [issue #2] The profit floor is saturated: passing `u64::MAX` does
    /// not panic, it saturates to `repay + u64::MAX = u64::MAX`. This is
    /// the conservative behaviour — a misconfigured huge profit floor
    /// simply reverts every TX rather than panicking or underflowing.
    #[test]
    fn test_last_leg_min_return_saturates_on_huge_profit() {
        let pairs = vec![
            ("SOL".into(), "A".into()),
            ("A".into(), "SOL".into()),
        ];
        let plan = build_tx_plan_for_provider_with_dex(
            &pairs, &[], 1_000_000_000, 10_000, "TIP", 800_000, "kamino", 9.0,
            "SOL", 0, u64::MAX, None,
        )
        .unwrap();
        let last = plan
            .instructions
            .iter()
            .filter(|ix| matches!(ix, TxInstruction::DexRouterSwap { .. }))
            .last()
            .unwrap();
        assert!(
            matches!(last, TxInstruction::DexRouterSwap { min_return: u64::MAX, .. }),
            "saturating add must clamp to u64::MAX, got {:?}", last
        );
    }

    /// Hub-floor must NOT fire when the last leg outputs a different mint
    /// (arbs ending in a non-hub token are settled elsewhere — leaving a
    /// repay-sized floor would falsely reject them).
    #[test]
    fn test_last_leg_min_return_stays_1_on_foreign_mint() {
        let pairs = vec![
            ("SOL".into(), "A".into()),
            ("A".into(), "B".into()), // ends in B, not the hub
        ];
        let plan = build_tx_plan_for_provider_with_dex(
            &pairs, &[], 1_000_000_000, 10_000, "TIP", 800_000, "kamino", 9.0,
            "SOL", 0, 0, None,
        )
        .unwrap();
        let last = plan
            .instructions
            .iter()
            .filter(|ix| matches!(ix, TxInstruction::DexRouterSwap { .. }))
            .last()
            .unwrap();
        assert!(matches!(
            last,
            TxInstruction::DexRouterSwap { min_return: 1, .. }
        ));
    }

    /// hub_mint = "" disables the raise entirely (back-compat).
    #[test]
    fn test_last_leg_min_return_stays_1_without_hub() {
        let pairs = vec![
            ("SOL".into(), "A".into()),
            ("A".into(), "SOL".into()),
        ];
        let plan = build_tx_plan_for_provider_with_dex(
            &pairs, &[], 1_000_000_000, 10_000, "TIP", 800_000, "kamino", 9.0, "", 0, 0, None,
        )
        .unwrap();
        for ix in &plan.instructions {
            if let TxInstruction::DexRouterSwap { min_return, .. } = ix {
                assert_eq!(*min_return, 1);
            }
        }
    }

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
        // Priority fee is the caller-supplied lamports/CU (was hardcoded 0 —
        // config `priority_fee_micro_lamports` now reaches this ix; bundles keep 0).
        assert!(matches!(plan.instructions[1], TxInstruction::ComputeUnitPrice(5000)));
        assert!(matches!(plan.instructions[2], TxInstruction::FlashBorrow { .. }));
        assert!(matches!(plan.instructions[3], TxInstruction::DexRouterSwap { .. }));
        assert!(matches!(plan.instructions[4], TxInstruction::DexRouterSwap { .. }));
        assert!(matches!(plan.instructions[5], TxInstruction::DexRouterSwap { .. }));
        assert!(matches!(plan.instructions[6], TxInstruction::FlashRepay { .. }));
        assert!(matches!(plan.instructions[7], TxInstruction::JitoTip { .. }));
    }

    #[test]
    fn test_flash_fee_0_1bp() {
        let pairs = vec![("A".into(), "B".into()), ("B".into(), "A".into())];
        let plan = build_tx_plan(&pairs, 1_000_000_000, 10_000, "TIP", 800_000, 0).unwrap();

        // 1 SOL = 1_000_000_000 lamports. Fee = 0.001% = 10_000 lamports
        // (flashLoanFeeSf = 1e-5, verified on-chain at offset 4904).
        assert_eq!(plan.flash_borrow_amount, 1_000_000_000);
        assert_eq!(plan.flash_repay_amount, 1_000_010_000);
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

    // ─── J2-M: FlashloanRouter wire-up — new test coverage ─────────────

    /// J2-M regression: the legacy `build_tx_plan` entry must still tag
    /// borrow / repay instructions with `provider = "kamino"` so that the
    /// downstream `tx_compiler::real` dispatch invokes Kamino unchanged.
    #[test]
    fn test_default_build_tx_plan_tags_provider_kamino() {
        let pairs = vec![("A".into(), "B".into()), ("B".into(), "A".into())];
        let plan = build_tx_plan(&pairs, 1_000_000_000, 10_000, "TIP", 800_000, 0).unwrap();

        let mut found_borrow_provider = false;
        let mut found_repay_provider = false;
        for ix in &plan.instructions {
            match ix {
                TxInstruction::FlashBorrow { provider, .. } => {
                    assert_eq!(provider, KAMINO_PROVIDER_NAME);
                    found_borrow_provider = true;
                }
                TxInstruction::FlashRepay { provider, .. } => {
                    assert_eq!(provider, KAMINO_PROVIDER_NAME);
                    found_repay_provider = true;
                }
                _ => {}
            }
        }
        assert!(found_borrow_provider && found_repay_provider,
            "Both borrow and repay must carry the provider tag");
    }

    /// J2-M: `build_tx_plan_for_provider` honours the provided `fee_bps`
    /// independently of the provider tag. This proves that the router can
    /// in the future pass Solend's 30 bps without re-writing the builder.
    #[test]
    fn test_build_tx_plan_for_provider_uses_custom_fee_bps() {
        let pairs = vec![("A".into(), "B".into())];

        // 9 bps baseline (Kamino)
        let plan_9 = build_tx_plan_for_provider(
            &pairs, 1_000_000_000, 10_000, "TIP", 800_000, 0, "kamino", 9.0,
        ).unwrap();
        let fee_9 = plan_9.flash_repay_amount - plan_9.flash_borrow_amount;
        assert_eq!(fee_9, 900_000, "Kamino 9 bps on 1 SOL = 900_000 lamports");

        // 30 bps (Solend mainnet reference)
        let plan_30 = build_tx_plan_for_provider(
            &pairs, 1_000_000_000, 10_000, "TIP", 800_000, 0, "solend", 30.0,
        ).unwrap();
        let fee_30 = plan_30.flash_repay_amount - plan_30.flash_borrow_amount;
        assert_eq!(fee_30, 3_000_000, "Solend 30 bps on 1 SOL = 3_000_000 lamports");

        // Repay carries the provider tag ("solend"), not a stale "kamino".
        let repay_provider = plan_30.instructions.iter().find_map(|ix| match ix {
            TxInstruction::FlashRepay { provider, .. } => Some(provider.clone()),
            _ => None,
        });
        assert_eq!(repay_provider.as_deref(), Some("solend"));
    }

    /// J2-M: `build_tx_plan_for_provider` rejects invalid fee_bps and
    /// empty provider names to prevent silent mis-dispatch on-chain.
    #[test]
    fn test_build_tx_plan_for_provider_rejects_invalid_inputs() {
        let pairs = vec![("A".into(), "B".into())];

        // fee_bps = 0 → invalid (flashloans always have a fee).
        let err = build_tx_plan_for_provider(
            &pairs, 1_000_000, 10_000, "TIP", 800_000, 0, "kamino", 0.0,
        ).unwrap_err();
        assert!(matches!(err, TxBuildError::InvalidFeeBps(x) if x == 0.0));

        // fee_bps > 1000 (> 10 %) → reject as misconfig.
        let err = build_tx_plan_for_provider(
            &pairs, 1_000_000, 10_000, "TIP", 800_000, 0, "kamino", 5_000.0,
        ).unwrap_err();
        assert!(matches!(err, TxBuildError::InvalidFeeBps(x) if x == 5_000.0));

        // Empty provider name → reject (would silently skip dispatch downstream).
        let err = build_tx_plan_for_provider(
            &pairs, 1_000_000, 10_000, "TIP", 800_000, 0, "", 9.0,
        ).unwrap_err();
        assert!(matches!(err, TxBuildError::EmptyProvider));
    }
}
