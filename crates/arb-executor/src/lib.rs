//! arb-executor — Transaction building, flash loans, route mapping, Jito submission.
//!
//! G6: TX builder (V0 atomic: compute_budget → flash_borrow → swaps → flash_repay → tip)
//! G6b: Route mapper (cycle indices → mint Pubkeys)
//! G6c: Flash loan builder (Kamino borrow/repay instructions)
//! G10: Keypair loader (file/env, never Keypair::new())
//!
//! Feature "solana" enables real Solana SDK types. Without it, logic is testable with stubs.

pub mod route_mapper;
pub mod tx_builder;
pub mod keypair;
pub mod solana_tx;
pub mod kamino_flash;
pub mod solend_flash;
pub mod dex_router_cpi;
pub mod dex_cpi;
pub mod pallas_tob;
pub mod tx_compiler;
pub mod account_resolver;
pub mod alt_manager;
pub mod confirmation;
pub mod flashloan;
pub mod pinocchio_router;

pub use route_mapper::RouteMapper;
pub use tx_builder::{
    TxPlan, TxInstruction, TxBuildError, build_tx_plan, build_tx_plan_for_provider,
    build_tx_plan_for_provider_with_dex, build_tx_plan_for_provider_with_guards,
    compute_flash_fee_lamports, compute_min_last_leg_surplus_lamports,
    compute_non_bundle_cu_price_micro_lamports, compute_priority_fee_lamports,
    compute_sim_calibrated_cu_limit, compute_tx_fee_lamports,
    effective_cu_price_micro_lamports, estimate_tight_cu_limit,
    NON_JITO_MIN_CU_PRICE_MICRO_LAMPORTS, KAMINO_PROVIDER_NAME, KAMINO_FEE_BPS,
};
pub use keypair::load_keypair_path;
pub use solana_tx::{
    ProductionTxPlan, InstructionDesc, build_production_instructions, estimate_compute_units,
    estimate_unique_accounts, estimate_ix_data, estimate_swap_leg_accounts, estimate_swap_leg_ix_bytes,
    select_relay, RelayChoice, SandwichProtection, VaultAccounts, WsolWrapPlan, AtaCreatePlan,
};
pub use kamino_flash::{KaminoFlashAccounts, KaminoReservePair};
pub use solend_flash::{SolendFlashAccounts, SolendError, SOLEND_PROGRAM};
pub use dex_router_cpi::{
    DexType, SwapLeg, DexRouterSwapAccounts, dex_name_to_router_type, canonical_plan_dex_name,
};
pub use pallas_tob::{
    SWAP_TOB_V3_DISCRIMINATOR, DEAD_OKX_V1_ROUTER_PROGRAM, FIXED_ACCOUNTS_LEN, MAX_IN_AMOUNT,
    PallasTobError, PallasAccountMeta, Route as PallasRoute, SwapArgs as PallasSwapArgs,
    SwapTobV3Data, SwapTobV3InstructionData, SwapTobV3Accounts, SwapTobV3Trailer,
    encode_swap_tob_v3, decode_swap_tob_v3, inspect_swap_tob_v3_trailer, assert_zero_hidden_fees,
    validate_router_program_id, validate_swap_tob_v3_accounts,
};
pub use tx_compiler::SignedTxResult;
pub use account_resolver::{
    ResolvedAccounts, PoolInfo, ResolveError, resolve_cycle_accounts,
    extract_swap_bundles_from_plan, parse_dex_type, pool_info_from_pool_data,
    pool_authority_for_dex, RAYDIUM_V4_AUTHORITY, RAYDIUM_CPMM_PROGRAM, PUMP_PROGRAM,
};
#[cfg(feature = "solana")]
pub use alt_manager::{exact_ixs_account_locks, exact_v0_message_size};
pub use alt_manager::{
    AltManager, AltRecord, AltError, should_use_alt, estimate_tx_size_no_alt,
    estimate_tx_size_with_alt, exceeds_account_lock_limit, short_u16_len,
    exact_v0_wire_size_formula, V0_BASE_OVERHEAD_BYTES, V0_ALT_TABLE_OVERHEAD_BYTES,
    ADDRESS_LOOKUP_TABLE_PROGRAM_ID, ALT_MAX_ADDRESSES, ALT_TX_FEE_LAMPORTS,
    EXTEND_BATCH_LIMIT, EXTEND_WIRE_SAFE_BATCH, MAX_TX_SIZE, MAX_TX_ACCOUNT_LOCKS,
    parse_onchain_alt_account, parse_onchain_alt_account_readonly,
    estimate_alt_provisioning_cost_lamports, estimate_alt_provisioning_cost_sol,
    max_affordable_alt_keys,
    WarmAltTable, WarmAltSnapshot, LockFreeWarmAltCache,
};
pub use confirmation::{
    realized_delta_sol, realized_delta_sol_with_ata_rent, OwnedTokenDelta, CONFIRM_TIMEOUT,
    ATA_RENT_LAMPORTS, ATA_RENT_SOL,
};
pub use flashloan::{
    FlashloanError, FlashloanProvider, FlashloanRouter, KaminoProvider,
    ProviderStats, ScoreWeights, SolendProvider,
    SOLEND_FLASH_BORROW_TAG, SOLEND_FLASH_REPAY_TAG,
};
