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

/// Exact `u128` ceiling flash-loan fee `ceil(borrow_lamports * fee_bps / 10_000)`,
/// matching `arb_solver::sizing::repay_ceil_u128(borrow, fee_bps / 10_000.0)` and
/// Kamino KLend on-chain `flashLoanFeeSf` ceiling rounding (`0.1 bp = 10^-5`).
///
/// Uses `10^8` fixed-point scaling per basis point (`DENOM = 10^12` unitless),
/// avoiding both IEEE-754 mantissa inflation (`(1e9_f64 * 1.00001).ceil()` =
/// `1_000_010_001`) and `u64 -> f64` precision loss above `2^53`.
#[inline]
pub fn compute_flash_fee_lamports(borrow_lamports: u64, fee_bps: f64) -> u64 {
    const BPS_SCALE: u128 = 100_000_000; // 1e8 per bp => DENOM = 10_000 * 1e8 = 1e12
    const DENOM: u128 = 10_000 * BPS_SCALE;
    if !(fee_bps > 0.0) || !fee_bps.is_finite() {
        return 0;
    }
    let fee_num = (fee_bps * (BPS_SCALE as f64)).round() as u128;
    let fee = (borrow_lamports as u128)
        .saturating_mul(fee_num)
        .div_ceil(DENOM);
    u64::try_from(fee).unwrap_or(u64::MAX)
}

/// Agave `ComputeBudget` prioritization fee in lamports:
/// `ceil(compute_unit_limit * priority_fee_micro_lamports / 1_000_000)`
/// (matches Agave `PrioritizationFeeDetails::calculate_fee`, which uses
/// `(micro_lamport_price as u128 * compute_unit_limit as u128).div_ceil(1_000_000)`).
#[inline]
pub fn compute_priority_fee_lamports(
    compute_unit_limit: u32,
    priority_fee_micro_lamports: u64,
) -> u64 {
    if compute_unit_limit == 0 || priority_fee_micro_lamports == 0 {
        return 0;
    }
    let prod = (compute_unit_limit as u128).saturating_mul(priority_fee_micro_lamports as u128);
    u64::try_from(prod.div_ceil(1_000_000)).unwrap_or(u64::MAX)
}

/// Total deterministic non-flash native-SOL transaction fee in lamports:
/// `round(base_tx_fee_sol * 1e9) + compute_priority_fee_lamports(cu_limit, micro_lamports)`.
#[inline]
pub fn compute_tx_fee_lamports(
    base_tx_fee_sol: f64,
    compute_unit_limit: u32,
    priority_fee_micro_lamports: u64,
) -> u64 {
    let base_lamports = if base_tx_fee_sol.is_finite() && base_tx_fee_sol > 0.0 {
        (base_tx_fee_sol * 1_000_000_000.0).round() as u64
    } else {
        0
    };
    base_lamports.saturating_add(compute_priority_fee_lamports(
        compute_unit_limit,
        priority_fee_micro_lamports,
    ))
}

/// Minimum wSOL surplus above `flash_repay_amount` required on the final
/// hub-returning swap leg so a landed TX can **never** lose native SOL:
///
/// On-chain, Kamino borrow/repay settles in the wSOL ATA
/// (`wsol_delta = out_last - repay_amount`), whereas `tx_fee_lamports + dynamic_tip`
/// are debited from native SOL (`lamport_delta = -(tx_fee_lamports + dynamic_tip)`).
/// Enforcing `min_return = repay_amount + tx_fee_lamports + dynamic_tip + ceil(min_profit_sol * 1e9)`
/// guarantees `wsol_delta + lamport_delta >= ceil(min_profit_sol * 1e9) >= 0`
/// for every non-reverting execution.
#[inline]
pub fn compute_min_last_leg_surplus_lamports(
    tx_fee_lamports: u64,
    dynamic_tip_lamports: u64,
    min_profit_sol: f64,
) -> u64 {
    let min_net_profit_lamports = if min_profit_sol.is_finite() && min_profit_sol > 0.0 {
        (min_profit_sol * 1_000_000_000.0).ceil() as u64
    } else {
        0
    };
    tx_fee_lamports
        .saturating_add(dynamic_tip_lamports)
        .saturating_add(min_net_profit_lamports)
}

/// Minimum `SetComputeUnitPrice` (in micro-lamports per CU) enforced whenever a
/// transaction is submitted on a non-Jito SWQoS/RPC path (`Item 3`: prevents the
/// `CU price = 0` validator drop trap even if a config left `priority_fee_micro_lamports = 0`).
pub const NON_JITO_MIN_CU_PRICE_MICRO_LAMPORTS: u64 = 10_000;

/// Resolve the effective `SetComputeUnitPrice` (micro-lamports / CU) for a channel:
/// - Pure Jito bundle path (`bundleOnly=true`): `0` (Jito auctions rank by `tip / CU`,
///   so `cu_price = 0` avoids paying priority fee if a bundle ever reverted).
/// - Non-Jito SWQoS / RPC path (e.g. BlockRazor `mode="fast"`): strictly non-zero,
///   floored at [`NON_JITO_MIN_CU_PRICE_MICRO_LAMPORTS`].
#[inline]
pub fn effective_cu_price_micro_lamports(
    configured_micro_lamports: u64,
    is_jito_bundle_path: bool,
) -> u64 {
    if is_jito_bundle_path {
        0
    } else {
        configured_micro_lamports.max(NON_JITO_MIN_CU_PRICE_MICRO_LAMPORTS)
    }
}

/// Task 4: Dynamic `SetComputeUnitPrice` (micro-lamports / CU) for non-bundle paths:
/// - Pure bundle paths (`is_jito_bundle_path == true`) always emit `0`.
/// - Non-bundle paths compute `target_prio_lamports = round(gross_lamports * share_pct / 100)`,
///   clamped to `[min_prio, max_priority_fee_lamports]`, and convert to micro-lamports/CU
///   strictly `>= NON_JITO_MIN_CU_PRICE_MICRO_LAMPORTS` while respecting `max_priority_fee_lamports`.
#[inline]
pub fn compute_non_bundle_cu_price_micro_lamports(
    gross_lamports: u64,
    cu_limit: u32,
    configured_floor_micro_lamports: u64,
    profit_share_pct: f64,
    max_priority_fee_lamports: u64,
    is_jito_bundle_path: bool,
) -> u64 {
    if is_jito_bundle_path || cu_limit == 0 {
        return 0;
    }
    let min_micro = configured_floor_micro_lamports.max(NON_JITO_MIN_CU_PRICE_MICRO_LAMPORTS);
    let share_clamped = if profit_share_pct.is_finite() {
        profit_share_pct.clamp(0.0, 50.0)
    } else {
        0.0
    };
    let mut target_lamports =
        ((gross_lamports as f64) * (share_clamped / 100.0)).round() as u64;
    if max_priority_fee_lamports > 0 {
        target_lamports = target_lamports.min(max_priority_fee_lamports);
    }
    let from_profit_micro =
        ((u128::from(target_lamports) * 1_000_000u128) / u128::from(cu_limit)) as u64;
    let chosen = from_profit_micro.max(min_micro);
    if max_priority_fee_lamports > 0 {
        let cap_micro =
            ((u128::from(max_priority_fee_lamports) * 1_000_000u128) / u128::from(cu_limit)) as u64;
        if cap_micro == 0 {
            1 // strictly > 0 on non-bundle paths
        } else {
            chosen.min(cap_micro).max(1)
        }
    } else {
        chosen.max(1)
    }
}

/// Task 4: Calibrate `SetComputeUnitLimit` directly from `[SIM]` measured `unitsConsumed`:
/// `ceil(sim_cu_used * 1.10)`, clamped to `[50_000, cap_cu]`.
#[inline]
pub fn compute_sim_calibrated_cu_limit(sim_cu_used: u64, cap_cu: u32) -> u32 {
    let scaled = (u128::from(sim_cu_used).saturating_mul(110)).div_ceil(100);
    let raw = u32::try_from(scaled).unwrap_or(u32::MAX).max(50_000);
    if cap_cu == 0 {
        raw
    } else if cap_cu < 50_000 {
        cap_cu
    } else {
        raw.min(cap_cu)
    }
}

/// Historical per-cycle-type `SetComputeUnitLimit` fallback (used when HTTP `[SIM]`
/// is intentionally skipped, e.g. live Jito `sendBundle` path), calibrated directly
/// on Mainnet `unitsConsumed` measurements (`L=2` DLMM×2: `173k–188k` CU;
/// `L=3` Whirlpool×3: `190k` CU; `L=3` CLMM×2+DLMM: `223k–231k` CU).
#[inline]
pub fn estimate_tight_cu_limit(
    leg_dex_types: &[String],
    total_intermediate_mints: usize,
    new_atas_needed: usize,
    inline_close_wsol: bool,
    cap_cu: u32,
) -> u32 {
    let base_cu: u32 = if inline_close_wsol { 72_000 } else { 66_000 };
    let existing_atas = total_intermediate_mints.saturating_sub(new_atas_needed);
    let ata_cu: u32 = (new_atas_needed as u32)
        .saturating_mul(24_000)
        .saturating_add((existing_atas as u32).saturating_mul(5_000));
    let mut swap_cu: u32 = 0;
    for d in leg_dex_types {
        let per_leg = match d.as_str() {
            "RaydiumSwap" | "RaydiumAmm" | "raydium_v4" => 36_000,
            "RaydiumCPMM" | "RaydiumCpmmSwap" | "raydium_cpmm" => 44_000,
            "Whirlpool" | "OrcaWhirlpool" | "orca_whirlpool" => 58_000,
            "RaydiumClmmSwap" | "RaydiumClmmSwapV2" | "RaydiumClmm" | "raydium_clmm" => 64_000,
            "MeteoraDlmm" | "meteora_dlmm" => 95_000,
            _ => 65_000,
        };
        swap_cu = swap_cu.saturating_add(per_leg);
    }
    let raw = base_cu.saturating_add(ata_cu).saturating_add(swap_cu);
    if cap_cu == 0 {
        raw.max(150_000)
    } else if cap_cu < 150_000 {
        cap_cu
    } else {
        raw.clamp(150_000, cap_cu)
    }
}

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
    /// Close payer's wSOL ATA inline right after `FlashRepay` so net wSOL profits
    /// sweep back to native SOL immediately to fund `JitoTip` and `base_tx_fee`.
    CloseWsolAta,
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
/// [issue #2 / BUG-A4 FIX] `min_last_leg_surplus_lamports`: minimum wSOL
/// surplus above `repay_amount` required on the last leg when the cycle
/// closes back into `hub_mint`. On-chain, flash borrow/repay settles in the
/// wSOL ATA (`wsol_delta = out_last - repay_amount`), while `tx_fee + tip`
/// are paid in native SOL (`lamport_delta = -(tx_fee + tip)`). Production
/// callers MUST pass `tx_fee_lamports + dynamic_tip_lamports + min_net_profit_lamports`
/// (see [`compute_min_last_leg_surplus_lamports`]) so any slippage landing
/// below `repay + tx_fee + tip + min_profit` reverts atomically at the final
/// swap instead of landing at a net SOL loss. `0` keeps legacy `repay`-only
/// behaviour for offline tests.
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
    min_last_leg_surplus_lamports: u64,
    leg_amounts: Option<&[u64]>,
) -> Result<TxPlan, TxBuildError> {
    build_tx_plan_for_provider_with_guards(
        swap_pairs,
        dex_types,
        borrow_lamports,
        jito_tip_lamports,
        tip_account,
        compute_unit_limit,
        provider_name,
        fee_bps,
        hub_mint,
        priority_fee_micro_lamports,
        min_last_leg_surplus_lamports,
        leg_amounts,
        false,
        false,
    )
}

/// Live-execution guarded plan builder adding:
/// - **Invariant C (`chain_inter_leg_min_returns`)**: intermediate leg `k < L - 1`
///   enforces `minimum_amount_out = leg_amounts[k + 1]` on-chain so any unfavorable
///   drift fails fast at leg `k` rather than triggering downstream `0x28` or burning dust.
/// - **Invariant D (`inline_close_wsol_ata`)**: closes payer's wSOL ATA right after
///   `FlashRepay` and before `JitoTip` so profits return immediately as native SOL.
#[allow(clippy::too_many_arguments)]
pub fn build_tx_plan_for_provider_with_guards(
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
    min_last_leg_surplus_lamports: u64,
    leg_amounts: Option<&[u64]>,
    chain_inter_leg_min_returns: bool,
    inline_close_wsol_ata: bool,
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

    // Exact u128 ceiling fee math matching `arb_solver::sizing::repay_ceil_u128`
    // and Kamino KLend `flashLoanFeeSf` ceiling rounding (no f64 mantissa drift).
    let flash_fee = compute_flash_fee_lamports(borrow_lamports, fee_bps);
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
            repay_amount.saturating_add(min_last_leg_surplus_lamports)
        } else if chain_inter_leg_min_returns {
            leg_amounts
                .and_then(|v| v.get(i + 1).copied())
                .filter(|&next_in| next_in > 0)
                .unwrap_or(1)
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

    if inline_close_wsol_ata && hub_mint == crate::solana_tx::WSOL_MINT {
        instructions.push(TxInstruction::CloseWsolAta);
    }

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

    #[test]
    fn test_flash_fee_u128_boundary_parity_with_kamino_0_1bp() {
        // Exact u128 ceiling `ceil(borrow * 10^-5)` across rounding boundaries and > 2^53:
        let cases: &[(u64, u64)] = &[
            (1, 1),
            (99_999, 1),
            (100_000, 1),
            (100_001, 2),
            (1_000_000_000, 10_000),            // 1 SOL -> 10,000 lamports (not 10,001!)
            (28_480_000_000, 284_800),          // 28.48 SOL canary budget
            (500_000_000_000, 5_000_000),       // 500 SOL
            (10_000_000_000_000_001, 100_000_000_001), // > 2^53 where f64 loses the +1 lamport!
        ];
        let pairs = vec![("SOL".into(), "USDC".into()), ("USDC".into(), "SOL".into())];
        for &(borrow, expected_fee) in cases {
            assert_eq!(
                compute_flash_fee_lamports(borrow, KAMINO_FEE_BPS),
                expected_fee,
                "borrow={borrow}"
            );
            let plan = build_tx_plan(&pairs, borrow, 10_000, "TIP", 800_000, 0).unwrap();
            assert_eq!(
                plan.flash_repay_amount,
                borrow.saturating_add(expected_fee),
                "repay mismatch at borrow={borrow}"
            );
        }
    }

    #[test]
    fn test_priority_and_tx_fee_match_agave_div_ceil() {
        // Agave uses `(cu_limit * micro_lamports).div_ceil(1_000_000)`:
        assert_eq!(compute_priority_fee_lamports(800_000, 0), 0);
        assert_eq!(compute_priority_fee_lamports(0, 50_000), 0);
        // 800_000 * 1 / 1_000_000 = 0.8 -> ceil = 1 lamport (floor would undercount to 0)
        assert_eq!(compute_priority_fee_lamports(800_000, 1), 1);
        // 800_000 * 5_000 / 1_000_000 = 4_000 exact
        assert_eq!(compute_priority_fee_lamports(800_000, 5_000), 4_000);
        // 350_000 * 333 / 1_000_000 = 116.55 -> ceil = 117 lamports
        assert_eq!(compute_priority_fee_lamports(350_000, 333), 117);
        assert_eq!(compute_tx_fee_lamports(0.000_005, 350_000, 333), 5_117);
    }

    #[test]
    fn test_last_leg_surplus_prevents_native_sol_loss_under_58pct_tip_share() {
        // Reproduce BUG-A4 at tip_share = 58.03% on a 0.10 SOL (100_000_000 lamport) gross arb:
        let pairs = vec![("SOL".into(), "USDC".into()), ("USDC".into(), "SOL".into())];
        let borrow = 10_000_000_000u64; // 10 SOL
        let gross_lamports = 100_000_000u64; // 0.10 SOL gross above repay
        let dynamic_tip = 58_030_000u64;     // 58.03% of gross
        let tx_fee = compute_tx_fee_lamports(0.000_005, 800_000, 5_000); // 5_000 + 4_000 = 9_000
        let min_profit_sol = 0.000_1;        // 100_000 lamports
        let min_surplus = compute_min_last_leg_surplus_lamports(tx_fee, dynamic_tip, min_profit_sol);
        assert_eq!(min_surplus, 9_000 + 58_030_000 + 100_000);

        let plan = build_tx_plan_for_provider_with_dex(
            &pairs, &[], borrow, dynamic_tip, "TIP", 800_000, "kamino", KAMINO_FEE_BPS,
            "SOL", 5_000, min_surplus, None,
        )
        .unwrap();
        let repay = plan.flash_repay_amount; // 10_000_100_000
        let min_return = plan
            .instructions
            .iter()
            .filter_map(|ix| match ix {
                TxInstruction::DexRouterSwap { min_return, .. } => Some(*min_return),
                _ => None,
            })
            .last()
            .unwrap();

        // 1) Old buggy floor `repay + pnl_net` (~repay + 41.96M) let slipped swaps in
        //    [repay + 41.96M, repay + 58.039M) land on-chain and LOSE real SOL!
        //    Prove any slipped output below `repay + tx_fee + tip + min_profit` fails `min_return`:
        let pnl_net_lamports = gross_lamports - dynamic_tip - tx_fee; // 41_961_000 < 58_039_000!
        let slipped_in_loss_band = repay + pnl_net_lamports;
        let slipped_one_below_breakeven = repay + tx_fee + dynamic_tip + 99_999;
        assert!(slipped_in_loss_band < min_return, "slipped swap in old loss band must revert");
        assert!(slipped_one_below_breakeven < min_return, "1 lamport below min_profit floor must revert");

        // 2) Unslipped gate-passing cycle (`expected_out_last = repay + gross`) satisfies `min_return`
        //    and yields positive combined wSOL + native lamport PnL >= min_profit:
        let expected_out_last = repay + gross_lamports;
        assert!(expected_out_last >= min_return, "unslipped cycle must pass min_return");
        let min_realized_net_lamports =
            (min_return as i128 - repay as i128) - (tx_fee as i128 + dynamic_tip as i128);
        assert_eq!(min_realized_net_lamports, 100_000);
    }

    #[test]
    fn guarded_plan_chains_intermediate_min_returns_and_closes_wsol_inline() {
        let pairs = vec![
            (crate::solana_tx::WSOL_MINT.into(), "MINT_A".into()),
            ("MINT_A".into(), "MINT_B".into()),
            ("MINT_B".into(), crate::solana_tx::WSOL_MINT.into()),
        ];
        let dexes = vec![
            "RaydiumAmm".into(),
            "RaydiumClmm".into(),
            "OrcaWhirlpool".into(),
        ];
        let leg_amounts = [50_000_000u64, 123_456u64, 789_012u64];
        let plan = build_tx_plan_for_provider_with_guards(
            &pairs,
            &dexes,
            50_000_000,
            100_000,
            "TIP",
            600_000,
            "kamino",
            KAMINO_FEE_BPS,
            crate::solana_tx::WSOL_MINT,
            0,
            150_000,
            Some(&leg_amounts),
            true,
            true,
        )
        .unwrap();

        let swaps: Vec<(u64, u64)> = plan
            .instructions
            .iter()
            .filter_map(|ix| match ix {
                TxInstruction::DexRouterSwap {
                    amount_in,
                    min_return,
                    ..
                } => Some((*amount_in, *min_return)),
                _ => None,
            })
            .collect();
        assert_eq!(swaps.len(), 3);
        assert_eq!(swaps[0], (50_000_000, 123_456));
        assert_eq!(swaps[1], (123_456, 789_012));
        assert_eq!(swaps[2], (789_012, plan.flash_repay_amount + 150_000));

        // Verify FlashRepay -> CloseWsolAta -> JitoTip strict ordering:
        let pos_repay = plan
            .instructions
            .iter()
            .position(|ix| matches!(ix, TxInstruction::FlashRepay { .. }))
            .unwrap();
        let pos_close = plan
            .instructions
            .iter()
            .position(|ix| matches!(ix, TxInstruction::CloseWsolAta))
            .unwrap();
        let pos_tip = plan
            .instructions
            .iter()
            .position(|ix| matches!(ix, TxInstruction::JitoTip { .. }))
            .unwrap();
        assert!(pos_repay < pos_close && pos_close < pos_tip);

        // Non-wSOL hub must NOT inject CloseWsolAta even if flag is true:
        let non_wsol_pairs = vec![("MINT_A".into(), "MINT_B".into())];
        let non_wsol_plan = build_tx_plan_for_provider_with_guards(
            &non_wsol_pairs,
            &["RaydiumAmm".into()],
            50_000_000,
            100_000,
            "TIP",
            600_000,
            "kamino",
            KAMINO_FEE_BPS,
            "MINT_A",
            0,
            10_000,
            None,
            true,
            true,
        )
        .unwrap();
        assert!(!non_wsol_plan
            .instructions
            .iter()
            .any(|ix| matches!(ix, TxInstruction::CloseWsolAta)));
    }

    #[test]
    fn tight_cu_limit_and_non_jito_cu_price_invariants() {
        let l2 = vec!["RaydiumSwap".to_string(), "RaydiumClmmSwapV2".to_string()];
        let cu_l2 = estimate_tight_cu_limit(&l2, 1, 1, true, 800_000);
        // 72k + 24k + 36k + 64k = 196k (calibrated to observed 167k * ~1.17x)
        assert_eq!(cu_l2, 196_000);

        let l4 = vec![
            "Whirlpool".to_string(),
            "RaydiumSwap".to_string(),
            "RaydiumClmmSwapV2".to_string(),
            "MeteoraDlmm".to_string(),
        ];
        let cu_l4 = estimate_tight_cu_limit(&l4, 3, 2, true, 800_000);
        // 72k + (2*24k + 1*5k) + (58k + 36k + 64k + 95k) = 378k
        assert_eq!(cu_l4, 378_000);

        // Task 4: SIM * 1.10 exact ceiling calibration
        assert_eq!(compute_sim_calibrated_cu_limit(173_426, 800_000), 190_769);
        assert_eq!(compute_sim_calibrated_cu_limit(230_982, 800_000), 254_081);

        // Non-Jito path never emits 0 CU price; Jito bundle path emits 0 CU price:
        assert_eq!(effective_cu_price_micro_lamports(0, false), NON_JITO_MIN_CU_PRICE_MICRO_LAMPORTS);
        assert_eq!(effective_cu_price_micro_lamports(25_000, false), 25_000);
        assert_eq!(effective_cu_price_micro_lamports(25_000, true), 0);

        // Dynamic profit-share CU price with hard lamport ceiling:
        assert_eq!(
            compute_non_bundle_cu_price_micro_lamports(200_000, 200_000, 10_000, 10.0, 50_000, true),
            0
        );
        // 10% of 200_000 = 20_000 lamports over 200_000 CU -> 100_000 micro-lamports/CU:
        assert_eq!(
            compute_non_bundle_cu_price_micro_lamports(200_000, 200_000, 10_000, 10.0, 50_000, false),
            100_000
        );
        // Capped at max_priority_fee_lamports = 5_000 over 200_000 CU -> 25_000 micro-lamports/CU:
        assert_eq!(
            compute_non_bundle_cu_price_micro_lamports(2_000_000, 200_000, 10_000, 10.0, 5_000, false),
            25_000
        );
    }
}
