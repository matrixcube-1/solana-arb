//! arb-executor — Transaction building, flash loans, route mapping, Jito submission.
//!
//! G6: TX builder (V0 atomic: compute_budget → flash_borrow → swaps → flash_repay → tip)
//! G6b: Route mapper (cycle indices → mint Pubkeys)
//! G6c: Flash loan builder (Kamino borrow/repay instructions)
//! G10: Keypair loader (file/env, never Keypair::new())
//!
//! Feature "solana" enables real Solana SDK types. Without it, logic is testable with stubs.
//!
//! Phase A modules (I1-I4):
//!   kamino_flash    — I1: Real Kamino flash_borrow/flash_repay instructions
//!   dex_router_cpi  — I2: Real DEX Router swap CPI (6m2C... Anchor program)
//!   tx_compiler     — I4: Keypair, blockhash, V0 message compile, sign, base64

pub mod route_mapper;
pub mod tx_builder;
pub mod keypair;
pub mod solana_tx;
pub mod kamino_flash;
pub mod solend_flash;
pub mod dex_router_cpi;
pub mod dex_cpi;
pub mod tx_compiler;
pub mod account_resolver;
pub mod alt_manager;
pub mod confirmation;
pub mod flashloan;

pub use route_mapper::RouteMapper;
pub use tx_builder::{
    TxPlan, TxInstruction, TxBuildError, build_tx_plan, build_tx_plan_for_provider,
    build_tx_plan_for_provider_with_dex, KAMINO_PROVIDER_NAME, KAMINO_FEE_BPS,
};
pub use keypair::load_keypair_path;
pub use solana_tx::{
    ProductionTxPlan, InstructionDesc, build_production_instructions, estimate_compute_units,
    estimate_unique_accounts, estimate_ix_data,
    select_relay, RelayChoice, SandwichProtection, VaultAccounts, WsolWrapPlan, AtaCreatePlan,
};
pub use kamino_flash::KaminoFlashAccounts;
pub use solend_flash::{SolendFlashAccounts, SolendError, SOLEND_PROGRAM};
pub use dex_router_cpi::{DexType, SwapLeg, DexRouterSwapAccounts, dex_name_to_router_type};
pub use tx_compiler::SignedTxResult;
pub use account_resolver::{
    ResolvedAccounts, PoolInfo, ResolveError, resolve_cycle_accounts,
    extract_swap_bundles_from_plan, parse_dex_type, pool_info_from_pool_data,
    pool_authority_for_dex, RAYDIUM_V4_AUTHORITY, RAYDIUM_CPMM_PROGRAM, PUMP_PROGRAM,
};
pub use alt_manager::{
    AltManager, AltRecord, AltError, should_use_alt, estimate_tx_size_no_alt,
    estimate_tx_size_with_alt, exceeds_account_lock_limit,
    ADDRESS_LOOKUP_TABLE_PROGRAM_ID, ALT_MAX_ADDRESSES,
    EXTEND_BATCH_LIMIT, MAX_TX_SIZE, MAX_TX_ACCOUNT_LOCKS,
};
pub use confirmation::{realized_delta_sol, OwnedTokenDelta, CONFIRM_TIMEOUT};
pub use flashloan::{
    FlashloanError, FlashloanProvider, FlashloanRouter, KaminoProvider,
    ProviderStats, ScoreWeights, SolendProvider,
    SOLEND_FLASH_BORROW_TAG, SOLEND_FLASH_REPAY_TAG,
};
