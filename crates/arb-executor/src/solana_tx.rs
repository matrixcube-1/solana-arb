//! Solana TX — Real transaction building, signing, and submission.
//!
//! Phase A: I1 (Kamino), I2 (DEX Router CPI), I4 (SDK), M1 (ATA), M2 (vaults), M5 (wSOL)
//! Phase B: I7 (sandwich), I17 (simulation), M3 (ALT), M4 (CU estimation)
//!
//! This module compiles ONLY with feature "solana" (Linux/RHEL).
//! On Windows it provides type stubs for the rest of the codebase.

use crate::tx_builder::{TxInstruction, TxPlan};

// ═══════════════════════════════════════════════════════
// Program IDs & Constants (verified from official docs)
// ═══════════════════════════════════════════════════════

pub const WSOL_MINT: &str = "So11111111111111111111111111111111111111112";
pub const ASSOCIATED_TOKEN_PROGRAM: &str = "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL";
pub const TOKEN_PROGRAM: &str = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA";
pub const SYSTEM_PROGRAM: &str = "11111111111111111111111111111111";
pub const JITODONTFRONT: &str = "jitodontfront111111111111111111111111111111";
pub const KAMINO_STAGING: &str = "SLendK7ySfcEzyaFqy93gDnD3RtrpXJcnRwb6zFHJSh";

/// M5: wSOL wrap amount (sync_native after transfer)
#[derive(Debug, Clone)]
pub struct WsolWrapPlan {
    pub amount_lamports: u64,
    pub user_wsol_ata: String,
}

/// M1: ATA creation (idempotent — won't fail if already exists)
#[derive(Debug, Clone)]
pub struct AtaCreatePlan {
    pub mint: String,
    pub owner: String,
}

/// M2: Vault accounts needed for each swap leg
#[derive(Debug, Clone)]
pub struct VaultAccounts {
    pub pool_address: String,
    pub vault_a: String,
    pub vault_b: String,
    pub token_a_mint: String,
    pub token_b_mint: String,
}

/// I7: Sandwich protection — jitodontfront account
#[derive(Debug, Clone)]
pub struct SandwichProtection {
    pub enabled: bool,
    pub pubkey: String,
}

impl Default for SandwichProtection {
    fn default() -> Self {
        Self {
            enabled: true,
            pubkey: JITODONTFRONT.to_string(),
        }
    }
}

/// M4: Dynamic CU estimation based on swap count and DEX type
pub fn estimate_compute_units(swap_count: usize, has_flash_loan: bool) -> u32 {
    let base = if has_flash_loan { 100_000 } else { 50_000 };
    let per_swap = 120_000; // Raydium ≈ 80K, Orca CLMM ≈ 150K, average 120K
    let overhead = 30_000; // compute budget + tip + ATA
    let total = base + (per_swap * swap_count as u32) + overhead;
    total.min(1_400_000) // Solana max
}

/// I15: Relay selection based on PnL
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RelayChoice {
    JitoBundle,          // Atomic bundle, 50ms auction
    JitoSendTransaction, // Single TX, MEV protection, faster than bundle
    Skip,                // Not profitable enough
}

pub fn select_relay(
    estimated_pnl_sol: f64,
    tip_profit_share_pct: f64,
    jito_min_tip_lamports: u64,
) -> (RelayChoice, u64) {
    let pnl = if estimated_pnl_sol.is_finite() {
        estimated_pnl_sol.max(0.0)
    } else {
        0.0
    };
    let share = if tip_profit_share_pct.is_finite() {
        tip_profit_share_pct.clamp(0.0, 100.0)
    } else {
        0.0
    };
    let jito_tip = ((pnl * share / 100.0) * 1_000_000_000.0).round() as u64;
    let jito_tip = jito_tip.max(jito_min_tip_lamports);

    if pnl > 0.0005 {
        // Jito sendTransaction for medium PnL
        (RelayChoice::JitoSendTransaction, jito_tip)
    } else if pnl > 0.0001 {
        // Jito bundle for small PnL (lowest tip)
        (RelayChoice::JitoBundle, jito_min_tip_lamports)
    } else {
        (RelayChoice::Skip, 0)
    }
}

/// Build the complete production TX instruction list from a TxPlan.
/// Adds: wSOL wrap, ATA creation, sandwich protection, dynamic CU.
pub fn build_production_instructions(
    plan: &TxPlan,
    wallet_pubkey: &str,
    vaults: &[VaultAccounts],
    sandwich: &SandwichProtection,
) -> ProductionTxPlan {
    let swap_count = plan
        .instructions
        .iter()
        .filter(|ix| matches!(ix, TxInstruction::DexRouterSwap { .. }))
        .count();
    let cu = estimate_compute_units(swap_count, true);

    // M1: Collect all mints that need ATAs
    let mut ata_mints: Vec<String> = Vec::new();
    ata_mints.push(WSOL_MINT.to_string()); // Always need wSOL ATA for flash loan
    for v in vaults {
        if !ata_mints.contains(&v.token_a_mint) {
            ata_mints.push(v.token_a_mint.clone());
        }
        if !ata_mints.contains(&v.token_b_mint) {
            ata_mints.push(v.token_b_mint.clone());
        }
    }

    // M2: Vault accounts for execution
    let vault_count = vaults.len();

    // Account count estimate (M3: ALT check)
    let estimated_accounts = 5 // compute budget + flash borrow/repay + tip + signer
        + ata_mints.len() * 4 // each ATA: mint, owner, ata, token_program
        + vault_count * 3 // each vault: pool, vault_a, vault_b
        + if sandwich.enabled { 1 } else { 0 };
    // [JX/M5 PROD 2026-04-27] ST4 fix: align with alt_manager::ALT_USEFUL_THRESHOLD
    // (32) so the legacy ProductionTxPlan and the live `should_use_alt()` path
    // never disagree about ALT necessity.
    let needs_alt = estimated_accounts >= crate::alt_manager::ALT_USEFUL_THRESHOLD;

    ProductionTxPlan {
        compute_unit_limit: cu,
        ata_creates: ata_mints
            .iter()
            .map(|m| AtaCreatePlan {
                mint: m.clone(),
                owner: wallet_pubkey.to_string(),
            })
            .collect(),
        wsol_wrap: Some(WsolWrapPlan {
            amount_lamports: plan.flash_borrow_amount,
            user_wsol_ata: format!("ATA({},{})", wallet_pubkey, WSOL_MINT),
        }),
        sandwich_protection: sandwich.clone(),
        original_plan: plan.instructions.clone(),
        flash_borrow_amount: plan.flash_borrow_amount,
        flash_repay_amount: plan.flash_repay_amount,
        jito_tip_lamports: plan.jito_tip_lamports,
        vaults: vaults.to_vec(),
        estimated_accounts,
        needs_alt,
    }
}

/// M11: Platform-independent instruction description.
/// Converts to real solana_sdk::Instruction on RHEL via tx_compiler.
///
/// J2-M (2026-04-24): `FlashBorrow`/`FlashRepay` carry the flashloan
/// `provider` tag so that any consumer inspecting this flattened
/// descriptor list (metrics, dry-run logs, debug tooling) stays consistent
/// with the underlying `TxInstruction` variants. Values are copied from
/// the first `TxInstruction::FlashBorrow` found in `ProductionTxPlan::original_plan`.
#[derive(Debug, Clone, PartialEq)]
pub enum InstructionDesc {
    ComputeLimit(u32),
    ComputePrice(u64),
    CreateAta {
        mint: String,
        owner: String,
    },
    WsolTransfer {
        amount_lamports: u64,
        user_wsol_ata: String,
    },
    SyncNative {
        user_wsol_ata: String,
    },
    FlashBorrow {
        amount_lamports: u64,
        provider: String,
    },
    Swap {
        program_id: String,
        input_mint: String,
        output_mint: String,
        amount_in: u64,
        min_return: u64,
        dex_type: String,
    },
    FlashRepay {
        amount_lamports: u64,
        provider: String,
    },
    JitoTip {
        lamports: u64,
    },
}

#[derive(Debug)]
pub struct ProductionTxPlan {
    pub compute_unit_limit: u32,
    pub ata_creates: Vec<AtaCreatePlan>,
    pub wsol_wrap: Option<WsolWrapPlan>,
    pub sandwich_protection: SandwichProtection,
    pub original_plan: Vec<TxInstruction>,
    pub flash_borrow_amount: u64,
    pub flash_repay_amount: u64,
    pub jito_tip_lamports: u64,
    pub vaults: Vec<VaultAccounts>,
    pub estimated_accounts: usize,
    pub needs_alt: bool,
}

impl ProductionTxPlan {
    /// Total instruction count in the final TX
    pub fn total_instructions(&self) -> usize {
        2 // compute budget (limit + price)
        + self.ata_creates.len() // ATA creates
        + if self.wsol_wrap.is_some() { 2 } else { 0 } // wrap (transfer + sync_native)
        + 1 // flash borrow
        + self.original_plan.iter().filter(|ix| matches!(ix, TxInstruction::DexRouterSwap { .. })).count() // swaps
        + 1 // flash repay
        // sandwich protection: jitodontfront is added as read-only account in an existing ix, not a separate ix
        + 1 // jito tip
    }

    /// M11 FIX: Convert this plan into a flat list of instruction descriptions.
    /// On Windows (stub), returns the instruction names and accounts as strings.
    /// On RHEL (feature="solana"), returns real solana_sdk::Instruction via tx_compiler.
    pub fn to_instruction_sequence(&self) -> Vec<InstructionDesc> {
        let mut ixs = Vec::with_capacity(self.total_instructions());

        // J2-M: recover the flashloan provider tag from the plan so the
        // descriptor stays coherent with the real dispatch path. The builder
        // always emits exactly one `FlashBorrow` so `find_map` is sufficient.
        // Fallback = Kamino (matches `build_tx_plan` legacy default) — ensures
        // older paths that somehow skip `build_tx_plan_for_provider` still
        // produce a well-formed descriptor.
        let flash_provider = self
            .original_plan
            .iter()
            .find_map(|ix| match ix {
                TxInstruction::FlashBorrow { provider, .. } => Some(provider.clone()),
                _ => None,
            })
            .unwrap_or_else(|| crate::tx_builder::KAMINO_PROVIDER_NAME.to_string());

        // 1. Compute budget
        ixs.push(InstructionDesc::ComputeLimit(self.compute_unit_limit));
        ixs.push(InstructionDesc::ComputePrice(0)); // C5: 0 for bundles

        // 2. ATA creation (idempotent — safe to create even if exists)
        for ata in &self.ata_creates {
            ixs.push(InstructionDesc::CreateAta {
                mint: ata.mint.clone(),
                owner: ata.owner.clone(),
            });
        }

        // 3. wSOL wrap (transfer SOL → ATA + sync_native)
        if let Some(ref wrap) = self.wsol_wrap {
            ixs.push(InstructionDesc::WsolTransfer {
                amount_lamports: wrap.amount_lamports,
                user_wsol_ata: wrap.user_wsol_ata.clone(),
            });
            ixs.push(InstructionDesc::SyncNative {
                user_wsol_ata: wrap.user_wsol_ata.clone(),
            });
        }

        // 4. Flash borrow (J2-M: provider tag)
        ixs.push(InstructionDesc::FlashBorrow {
            amount_lamports: self.flash_borrow_amount,
            provider: flash_provider.clone(),
        });

        // 5. Swaps
        for ix in &self.original_plan {
            if let TxInstruction::DexRouterSwap {
                program_id,
                input_mint,
                output_mint,
                amount_in,
                min_return,
                dex_type,
            } = ix
            {
                ixs.push(InstructionDesc::Swap {
                    program_id: program_id.clone(),
                    input_mint: input_mint.clone(),
                    output_mint: output_mint.clone(),
                    amount_in: *amount_in,
                    min_return: *min_return,
                    dex_type: dex_type.clone(),
                });
            }
        }

        // 6. Flash repay (J2-M: same provider tag as the borrow)
        // [FEE-AUDIT 2026-11-04 — K1 FIX] liquidity_amount = principal
        // only; the Kamino program adds the fee itself and the borrow
        // symmetry check requires the same amount as the borrow ix.
        ixs.push(InstructionDesc::FlashRepay {
            amount_lamports: self.flash_borrow_amount,
            provider: flash_provider,
        });

        // 7. Jito tip
        ixs.push(InstructionDesc::JitoTip {
            lamports: self.jito_tip_lamports,
        });

        ixs
    }

    /// Verify the plan is valid before building real instructions
    pub fn validate(&self) -> Result<(), String> {
        if self.flash_borrow_amount == 0 {
            return Err("Flash borrow amount is zero".into());
        }
        if self.flash_repay_amount <= self.flash_borrow_amount {
            return Err("Flash repay must exceed borrow".into());
        }
        if self.estimated_accounts > 64 {
            return Err(format!(
                "Too many accounts: {} (max 64)",
                self.estimated_accounts
            ));
        }
        if self.compute_unit_limit > 1_400_000 {
            return Err(format!(
                "CU limit {} exceeds max 1.4M",
                self.compute_unit_limit
            ));
        }
        Ok(())
    }
}

// ════════════════════════════════════════════════════════════
// J1-M: ALT decision helpers (2026-04-24)
// ════════════════════════════════════════════════════════════
//
// These two helpers feed `crate::alt_manager::should_use_alt` so the
// hot loop can emit a conservative warning *before* building a real TX
// that would exceed the Solana 1232-byte limit. J1-E will consume the
// same helpers to trigger the actual ALT creation path; for J1-M they
// only drive an observability warning.
//
// Numbers are deliberately on the **high side** (over-estimate) so
// false-positives trigger ALT early rather than letting real TXs hit
// the size cap. They are calibrated against a 2-leg Kamino + DEX Router
// cycle (~26 unique accounts, below the `ALT_USEFUL_THRESHOLD` of 32)
// so that 3-leg+ cycles cross the threshold as intended.

/// J1-M: conservative upper bound on the number of unique Solana
/// accounts a `TxPlan` will reference once compiled into a V0
/// `VersionedMessage`.
///
/// Breakdown (per instruction type):
/// - Base: 2 shared accounts (payer + `ComputeBudget` program).
/// - `ComputeUnitLimit` / `ComputeUnitPrice`: 0 extra (program already
///   counted by the base).
/// - `FlashBorrow { provider = "kamino" }`: 8 extra accounts
///   (reserve liquidity + lending market + lending market authority +
///   user destination ATA + fee receiver + referrer state + sysvar
///   instructions + Kamino program). Payer is already in the base.
/// - `DexRouterSwap`: 6 extra accounts per swap (pool + token_a_vault
///   + token_b_vault + user src/dst ATA + dex router program). The
///   estimate intentionally ignores account-sharing across consecutive
///   swaps so the number grows linearly with cycle length.
/// - `FlashRepay`: 2 extra (referrer token account + fee payer
///   distinct from borrow; most accounts are already cached from the
///   matching borrow).
/// - `JitoTip`: 2 extra (tip account + `System` program).
///
/// For a 2-leg cycle: 2 + 8 + 6 + 6 + 2 + 2 = **26** (below ALT).
/// For a 3-leg cycle: 2 + 8 + 6 * 3 + 2 + 2 = **32** (borderline).
/// For a 4-leg cycle: 2 + 8 + 6 * 4 + 2 + 2 = **38** (needs ALT).
/// [SYN-H06] Per-venue conservative upper bound on unique accounts added by a
/// single swap leg under `dex_cpi` (excluding payer and shared base accounts).
///
/// Calibrated against on-chain `dex_cpi` account layouts:
/// - `MeteoraDlmm` (`swap2`, 19 metas): ~16 unique per-leg accounts
/// - `RaydiumClmmSwap` (`swap`, 13 metas): ~11 unique per-leg accounts
/// - `RaydiumCPMM` (`swap_base_input`, 13 metas): ~10 unique per-leg accounts
/// - `Whirlpool` (`swap`, 11 metas): ~9 unique per-leg accounts
/// - `RaydiumSwap` / `RaydiumV4` (`swap_base_in_v2`, 8 metas): ~8 unique per-leg accounts
pub fn estimate_swap_leg_accounts(dex_type: &str) -> usize {
    match dex_type {
        "MeteoraDlmm" | "MeteoraDLMM" | "meteora_dlmm" => 16,
        "RaydiumClmmSwap" | "RaydiumCLMM" | "raydium_clmm" => 11,
        "RaydiumCPMM" | "raydium_cpmm" => 10,
        "Whirlpool" | "Orca" | "orca_whirlpool" => 9,
        "RaydiumSwap" | "RaydiumV4" | "raydium_v4" => 7,
        _ => 8,
    }
}

/// [SYN-H06] Per-venue serialized instruction data byte length under `dex_cpi`.
pub fn estimate_swap_leg_ix_bytes(dex_type: &str) -> usize {
    match dex_type {
        "MeteoraDlmm" | "MeteoraDLMM" | "meteora_dlmm" => 28,
        "RaydiumClmmSwap" | "RaydiumCLMM" | "raydium_clmm" => 41,
        "Whirlpool" | "Orca" | "orca_whirlpool" => 42,
        "RaydiumCPMM" | "raydium_cpmm" => 24,
        "RaydiumSwap" | "RaydiumV4" | "raydium_v4" => 17,
        _ => 24,
    }
}

pub fn estimate_unique_accounts(plan: &TxPlan) -> usize {
    // Base: payer + ComputeBudget program are always present.
    let mut count: usize = 2;

    for ix in &plan.instructions {
        count += match ix {
            TxInstruction::ComputeUnitLimit(_) | TxInstruction::ComputeUnitPrice(_) => 0,
            TxInstruction::FlashBorrow { .. } => 8,
            TxInstruction::DexRouterSwap { dex_type, .. } => estimate_swap_leg_accounts(dex_type),
            TxInstruction::FlashRepay { .. } => 2,
            TxInstruction::CloseWsolAta => 0,
            TxInstruction::JitoTip { .. } => 2,
        };
    }

    count
}

/// Conservative upper bound on total serialized instruction data bytes a
/// `TxPlan` will emit across `ComputeBudget`, flashloan borrow/repay,
/// venue-specific `dex_cpi` swap payloads, and tip transfer.
pub fn estimate_ix_data(plan: &TxPlan) -> usize {
    plan.instructions
        .iter()
        .map(|ix| match ix {
            TxInstruction::ComputeUnitLimit(_) => 5,
            TxInstruction::ComputeUnitPrice(_) => 9,
            TxInstruction::FlashBorrow { .. } => 16,
            TxInstruction::DexRouterSwap { dex_type, .. } => estimate_swap_leg_ix_bytes(dex_type),
            TxInstruction::FlashRepay { .. } => 17,
            TxInstruction::CloseWsolAta => 1,
            TxInstruction::JitoTip { .. } => 12,
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tx_builder;

    #[test]
    fn test_cu_estimation_3_swaps() {
        let cu = estimate_compute_units(3, true);
        assert!(
            cu >= 400_000 && cu <= 600_000,
            "3 swaps + flash should be 400-600K CU, got {}",
            cu
        );
    }

    #[test]
    fn test_cu_estimation_caps_at_max() {
        let cu = estimate_compute_units(20, true);
        assert_eq!(cu, 1_400_000);
    }

    #[test]
    fn test_relay_selection_high_pnl_jito() {
        // BlockRazor is the hot-loop primary; the relay picker only
        // distinguishes Jito paths — high PnL takes sendTransaction.
        let (relay, tip) = select_relay(0.05, 50.0, 1000);
        assert_eq!(relay, RelayChoice::JitoSendTransaction);
        assert!(tip >= 1000);
    }

    #[test]
    fn test_relay_selection_medium_pnl_jito() {
        let (relay, tip) = select_relay(0.005, 50.0, 1000);
        assert_eq!(relay, RelayChoice::JitoSendTransaction);
        assert!(tip >= 1000);
    }

    #[test]
    fn test_relay_selection_low_pnl_skip() {
        let (relay, _) = select_relay(0.00005, 50.0, 1000);
        assert_eq!(relay, RelayChoice::Skip);
    }

    #[test]
    fn test_relay_small_pnl_jito_bundle() {
        let (relay, tip) = select_relay(0.0002, 50.0, 1000);
        assert_eq!(relay, RelayChoice::JitoBundle);
        assert_eq!(tip, 1000);
    }

    #[test]
    fn test_sandwich_protection_default() {
        let sp = SandwichProtection::default();
        assert!(sp.enabled);
        assert!(sp.pubkey.starts_with("jitodontfront"));
    }

    #[test]
    fn test_production_plan_validation() {
        let pairs = vec![("SOL".into(), "WIF".into()), ("WIF".into(), "SOL".into())];
        let plan =
            tx_builder::build_tx_plan(&pairs, 1_000_000_000, 10_000, "TIP", 800_000, 0).unwrap();
        let vaults = vec![VaultAccounts {
            pool_address: "pool1".into(),
            vault_a: "va".into(),
            vault_b: "vb".into(),
            token_a_mint: WSOL_MINT.into(),
            token_b_mint: "WIF_MINT".into(),
        }];
        let prod =
            build_production_instructions(&plan, "WALLET", &vaults, &SandwichProtection::default());

        assert!(prod.validate().is_ok());
        assert!(prod.compute_unit_limit < 1_400_000);
        assert!(!prod.ata_creates.is_empty());
        assert!(prod.wsol_wrap.is_some());
    }

    #[test]
    fn test_production_plan_too_many_accounts() {
        let pairs = vec![("A".into(), "B".into())];
        let plan = tx_builder::build_tx_plan(&pairs, 1_000_000, 10_000, "TIP", 800_000, 0).unwrap();
        // Create 20 vaults to push account count over 64
        let vaults: Vec<VaultAccounts> = (0..20)
            .map(|i| VaultAccounts {
                pool_address: format!("pool{}", i),
                vault_a: format!("va{}", i),
                vault_b: format!("vb{}", i),
                token_a_mint: format!("mint_a{}", i),
                token_b_mint: format!("mint_b{}", i),
            })
            .collect();
        let prod =
            build_production_instructions(&plan, "W", &vaults, &SandwichProtection::default());
        // Should flag needs_alt or fail validation
        assert!(prod.needs_alt || prod.estimated_accounts > 25);
    }

    #[test]
    fn test_wsol_always_in_ata_creates() {
        let pairs = vec![("A".into(), "B".into())];
        let plan = tx_builder::build_tx_plan(&pairs, 1_000_000, 10_000, "TIP", 800_000, 0).unwrap();
        let prod = build_production_instructions(&plan, "W", &[], &SandwichProtection::default());
        assert!(
            prod.ata_creates.iter().any(|a| a.mint == WSOL_MINT),
            "wSOL ATA must always be created"
        );
    }

    /// J2-M: the descriptor list produced by `to_instruction_sequence()`
    /// carries the flashloan provider tag on both `FlashBorrow` and
    /// `FlashRepay`, recovered from the original `TxPlan`. This keeps
    /// dry-run logs, metrics and debug tooling consistent with the real
    /// dispatch performed by `tx_compiler::real::plan_to_instructions`.
    #[test]
    fn test_instruction_desc_carries_provider_from_original_plan() {
        let pairs = vec![("A".into(), "B".into())];

        // Default (Kamino) path
        let plan_k =
            tx_builder::build_tx_plan(&pairs, 1_000_000, 10_000, "TIP", 800_000, 0).unwrap();
        let prod_k =
            build_production_instructions(&plan_k, "W", &[], &SandwichProtection::default());
        let seq_k = prod_k.to_instruction_sequence();
        let borrow_k = seq_k.iter().find_map(|d| match d {
            InstructionDesc::FlashBorrow { provider, .. } => Some(provider.clone()),
            _ => None,
        });
        let repay_k = seq_k.iter().find_map(|d| match d {
            InstructionDesc::FlashRepay { provider, .. } => Some(provider.clone()),
            _ => None,
        });
        assert_eq!(borrow_k.as_deref(), Some("kamino"));
        assert_eq!(repay_k.as_deref(), Some("kamino"));

        // Explicit provider path (using build_tx_plan_for_provider with Solend fee)
        let plan_s = tx_builder::build_tx_plan_for_provider(
            &pairs, 1_000_000, 10_000, "TIP", 800_000, 0, "solend", 30.0,
        )
        .unwrap();
        let prod_s =
            build_production_instructions(&plan_s, "W", &[], &SandwichProtection::default());
        let seq_s = prod_s.to_instruction_sequence();
        let borrow_s = seq_s.iter().find_map(|d| match d {
            InstructionDesc::FlashBorrow { provider, .. } => Some(provider.clone()),
            _ => None,
        });
        let repay_s = seq_s.iter().find_map(|d| match d {
            InstructionDesc::FlashRepay { provider, .. } => Some(provider.clone()),
            _ => None,
        });
        assert_eq!(borrow_s.as_deref(), Some("solend"));
        assert_eq!(repay_s.as_deref(), Some("solend"));
    }

    #[test]
    fn test_estimate_unique_accounts_two_leg_below_alt_threshold() {
        let pairs = vec![("A".into(), "B".into()), ("B".into(), "A".into())];
        let plan = tx_builder::build_tx_plan(&pairs, 1_000_000, 10_000, "TIP", 800_000, 0).unwrap();

        let accounts = estimate_unique_accounts(&plan);
        let ix_data = estimate_ix_data(&plan);

        // 2 leg default RaydiumSwap (V4) cycle: 2 (base) + 8 (borrow) + 7*2 (swaps) + 2 (repay) + 2 (tip) = 28
        assert_eq!(
            accounts, 28,
            "2-leg default RaydiumSwap cycle should estimate 28 unique accounts"
        );
        assert!(
            !crate::alt_manager::should_use_alt(accounts, ix_data),
            "2-leg RaydiumSwap cycle stays under ALT threshold (accounts={}, ix_data={})",
            accounts,
            ix_data,
        );
    }

    #[test]
    fn test_estimate_unique_accounts_four_leg_triggers_alt() {
        let pairs = vec![
            ("A".into(), "B".into()),
            ("B".into(), "C".into()),
            ("C".into(), "D".into()),
            ("D".into(), "A".into()),
        ];
        let plan = tx_builder::build_tx_plan(&pairs, 1_000_000, 10_000, "TIP", 800_000, 0).unwrap();

        let accounts = estimate_unique_accounts(&plan);
        let ix_data = estimate_ix_data(&plan);

        // 4-leg: 2 (base) + 8 (borrow) + 7*4 (swaps) + 2 (repay) + 2 (tip) = 42
        assert_eq!(
            accounts, 42,
            "4-leg cycle should estimate 42 unique accounts"
        );
        assert!(
            crate::alt_manager::should_use_alt(accounts, ix_data),
            "4-leg cycle must trigger ALT warning (accounts={}, ix_data={})",
            accounts,
            ix_data,
        );
    }

    /// [SYN-H06] Concentrated-liquidity legs (Meteora DLMM + Raydium CLMM)
    /// carry 16 and 11 unique accounts per leg and 28 / 41 B ix payloads,
    /// so even a 2-leg DLMM+CLMM flashloan cycle crosses `ALT_USEFUL_THRESHOLD`.
    #[test]
    fn test_per_venue_account_and_ix_data_estimates_syn_h06() {
        let pairs = vec![("SOL".into(), "USDC".into()), ("USDC".into(), "SOL".into())];
        let dexes = vec!["MeteoraDlmm".to_string(), "RaydiumClmmSwap".to_string()];
        let plan = tx_builder::build_tx_plan_for_provider_with_dex(
            &pairs,
            &dexes,
            1_000_000_000,
            10_000,
            "TIP",
            800_000,
            "kamino",
            0.1,
            "SOL",
            0,
            0,
            Some(&[1_000_000_000, 150_000_000]),
        )
        .unwrap();

        let accounts = estimate_unique_accounts(&plan);
        let ix_data = estimate_ix_data(&plan);
        // 2 + 8 + 16 (DLMM) + 11 (CLMM) + 2 + 2 = 41
        assert_eq!(accounts, 41);
        // 5 + 9 + 16 + 28 + 41 + 17 + 12 = 128
        assert_eq!(ix_data, 128);
        assert!(crate::alt_manager::should_use_alt(accounts, ix_data));
    }
}
