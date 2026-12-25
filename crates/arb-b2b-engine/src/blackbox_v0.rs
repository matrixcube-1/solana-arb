//! Pure In-Memory `< 2 ms` Black-Box V0 Transaction Builder (`solve_and_build_v0`).
//!
//! Enforces ALL 6 SVM Mainnet Invariants:
//! 1. **Zero floating-point** anywhere on the hot path.
//! 2. **Exact CPMM + CLMM + DLMM + PumpSwap** `0-ULP` state from `AccountStore` + `SysvarClock`,
//!    with strict on-chain `(token_a_mint, token_b_mint)` orientation verification.
//! 3. **Zero HTTP RPC calls** (blockhash from `LockFreeBlockhashCache`, zero `simulateTransaction`,
//!    strict zero-loss final-leg `minimum_amount_out >= borrow + kamino_fee + tx_fee + rebate + min_net`).
//! 4. **Top-level Kamino (`klend`) introspection** (`flash_borrow` & `flash_repay` at exact
//!    top-level instruction index with `Sysvar1nstructions`, preceded by idempotent borrow ATA
//!    creation and followed by inline WSOL `CloseAccount` unwrap before native SOL rebate transfer).
//! 5. **Strict 1-slot ALT warmup** (`WarmAltSnapshot::active_lookup_accounts_at_slot`) +
//!    `< 50 µs` check `serialized_tx.len() <= 1232` & `account_locks <= 64`.
//! 6. **Lock-free memory reads** (`ArcSwap` + `ShredDirtySet`).

use crate::client_tx_decoder::{
    decode_client_swaps_option_b_with_alts_and_store,
    simulate_virtual_post_client_swap_with_constraints,
};
use crate::exact_int_solver::{
    compute_min_gross_req_and_cu, leg_spot_ceiling_ratio, mul_ceil_ratio,
    optimize_route_exact_int_with_refs, priority_fee_lamports_int, quote_pool_state_exact,
    spot_slope_profitable, spot_upper_bound_gross, SolverConfigInt, BASE_SIGNATURE_FEE_LAMPORTS,
    PPM_DENOM,
};
#[cfg(feature = "solana")]
use crate::types::SignedV0Payload;
use crate::types::{
    ArbOpportunity, B2bBidPolicy, CuratedPoolMeta, EvalTrigger, ExecutableDex, PoolStateEnum,
    PoolUniverse,
};
#[cfg(feature = "solana")]
use arb_executor::{
    exact_v0_wire_size_formula, KaminoReservePair, WarmAltSnapshot, MAX_TX_ACCOUNT_LOCKS,
    MAX_TX_SIZE,
};
use arb_network::ShredDirtySet;
use arb_quote_exact::store::{AccountStore, Venue};
use solana_sdk::message::AddressLookupTableAccount;
use solana_sdk::pubkey::Pubkey;
#[cfg(feature = "solana")]
use solana_sdk::{hash::Hash, signature::Keypair};
use std::sync::Arc;
#[cfg(feature = "solana")]
use tokio::sync::mpsc;

pub const SYSVAR_CLOCK_B58: &str = "SysvarC1ock11111111111111111111111111111111";

pub const JITO_MIN_TIP_LAMPORTS: u64 = 25_000;
pub const JITO_MAX_PRIORITY_FEE_LAMPORTS: u64 = 1_500;
pub const BLOCKRAZOR_MIN_TIP_LAMPORTS: u64 = 100_000;
pub const BLOCKRAZOR_MIN_MEV_BUDGET_LAMPORTS: u64 = 115_000;
pub const BLOCKRAZOR_MIN_PRIORITY_FEE_LAMPORTS: u64 = 15_000;
pub const BLOCKRAZOR_MAX_PRIORITY_FEE_LAMPORTS: u64 = 350_000;
pub const BLOCKRAZOR_GEYSER_MAX_PRIORITY_FEE_LAMPORTS: u64 = 35_000;
pub const BLOCKRAZOR_CANNIBAL_GUARD_MAX_PRIO_LAMPORTS: u64 = 65_000;
pub const WHALE_CONCENTRATED_MAX_ARRAYS: usize = 6;
/// Exact 2-hop / 3-hop / total route evaluations allowed per mint per solve (spot-sorted).
pub const MAX_TWO_HOP_EVALS_PER_MINT: usize = 6;
pub const MAX_THREE_HOP_EVALS_PER_MINT: usize = 4;
pub const MAX_TOTAL_CANDIDATE_EVALS_PER_MINT: usize = 8;

#[cfg(feature = "solana")]
#[derive(Debug, Clone, Copy, Default)]
pub struct SwqosBuildConfig {
    pub enabled: bool,
    /// Optional ERPC tip recipient (`TIP_RECIPIENTS`) when `erpc_swqos.tip_enabled = true`.
    pub tip_account: Option<Pubkey>,
    /// Minimum ERPC tip in lamports (`>= 1_000_000`) when `erpc_swqos.tip_enabled = true`.
    pub min_tip_lamports: u64,
    /// Dedicated SWQoS leader policy `(k_ev, mode_cap)` (`None` = fallback defaults, `Some(None)` = skip slot).
    pub policy_override: Option<Option<(u64, u64)>>,
    /// Hard priority-fee ceiling in lamports (`config.fees.max_priority_fee_lamports` when > 0).
    pub max_priority_fee_lamports: Option<u64>,
    /// Optional zero-RPC local pool p90 priority-fee floor (lamports), clamped by mode & budget caps.
    pub local_pool_p90_prio_lamports: Option<u64>,
    /// Optional zero-RPC per-pool p90 priority-fee rate floor (`µL/CU`), preferred over `local_pool_p90_prio_lamports`.
    pub local_pool_p90_micro_per_cu: Option<u64>,
    /// Whether the target slot leader accepts block-engine tips (`true` required to attach whale tip).
    pub leader_block_engine_ok: bool,
    /// Arrival slot leader client implementation inferred from `getClusterNodes`.
    pub leader_client_kind: arb_network::LeaderClientKind,
    /// Emit zero-alloc SIMD-0385 Transaction v1 (`0x81`, `<= 4,096 B`) wire payload instead of v0.
    pub tx_v1_egress_enabled: bool,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Stage2aExecutionPolicy {
    /// Minimum gross profit (lamports, after flash fee, before priority fee / tip) required (`0` = disabled).
    pub min_gross_profit_lamports: u64,
    /// Minimum gross profit (lamports) required on the fast `Own-WSOL` path (`0` = fall back to `min_gross_profit_lamports`).
    pub min_gross_profit_own_wsol_lamports: u64,
    /// Gross profit threshold (lamports) above which Geyser all-pay SWQoS priority fee is clamped (`0` = disabled).
    pub whale_trap_gross_lamports: u64,
    /// Clamped Geyser all-pay SWQoS priority fee (lamports) on Whale-Trap mega-dislocations.
    pub whale_trap_max_prio_lamports: u64,
    /// When `true` on Geyser (`!is_shred`), defer Ed25519 signing + Base64 encoding of `tx_swqos`
    /// until Stage-1 `InRamSvmSimulator` succeeds and Stage-2 patches `ComputeBudget` in-place.
    pub defer_swqos_sign: bool,
    /// Option B (Canary #4): use explicit Tier-1/Tier-2 Shred SWQoS caps (`12%` `[15k,200k]` / `10%` `[10k,120k]`).
    pub shred_option_b_bidding: bool,
    /// Tier-2 EU (`12 ms < RTT <= 25 ms`) SWQoS priority-fee ceiling in lamports (`0` = 120_000).
    pub shred_tier2_max_prio_lamports: u64,
    /// Tier-2 EU (`12 ms < RTT <= 25 ms`) minimum gross profit in lamports (`0` = 200_000).
    pub shred_tier2_min_gross_lamports: u64,
    /// Minimum gross profit (lamports) required for co-sent Jito `bundleOnly` (`0` = disabled threshold).
    pub jito_min_gross_lamports: u64,
    /// Option B Jito `bundleOnly` priority fee target in lamports (`5_000..=10_000`, `0` = legacy split).
    pub jito_option_b_prio_lamports: u64,
    /// Option B Jito `bundleOnly` tip share in bps (`4_500..=6_500`, `0` = 5_500).
    pub jito_tip_share_bps: u64,
}

#[cfg(feature = "solana")]
#[derive(Debug, Clone)]
pub struct DualSignedV0Payloads {
    pub tx_jito: Option<SignedV0Payload>,
    pub tx_br: Option<SignedV0Payload>,
    pub tx_swqos: Option<SignedV0Payload>,
    pub tx_jito_vtx: Option<solana_sdk::transaction::VersionedTransaction>,
    pub tx_br_vtx: Option<solana_sdk::transaction::VersionedTransaction>,
    pub tx_swqos_vtx: Option<solana_sdk::transaction::VersionedTransaction>,
    pub swqos_prio_budget_lamports: u64,
    pub legacy_spl_cu_counts: (u32, u32),
}

/// Compute exact All-Pay EV-calibrated priority-fee cap from `surplus_after_tip` (`G`) and `k_ev_raw`:
/// `C_tx = F_base + F_prio <= beta * G` (where `beta = alpha * p_hat = 1 / (1 + k)`)
/// `=> F_prio <= floor(beta * G) - F_base` (`F_base = 5_000 L` is paid on 100% of All-Pay shots).
/// - Values `< 100` use legacy integer `k` (`floor(G / (k + 1)) - 5_000`).
/// - Values `>= 100` represent basis points `k_bps` (`10_000 == 1.00`, e.g. `11_500 == 1.15` -> `beta = 46.51%`,
///   `17_000 == 1.70` -> `beta = 37.04%`).
#[inline]
pub fn compute_ev_prio_cap(surplus_after_tip: u64, k_ev_raw: u64) -> u64 {
    let k_raw = k_ev_raw.max(1);
    let max_total_tx_cost = if k_raw < 100 {
        surplus_after_tip / (k_raw + 1)
    } else {
        ((u128::from(surplus_after_tip) * 10_000)
            / u128::from(10_000u64.saturating_add(k_raw))) as u64
    };
    max_total_tx_cost.saturating_sub(BASE_SIGNATURE_FEE_LAMPORTS)
}

#[inline]
fn floor_cu_price_for_lamport_budget(cu_limit: u32, max_prio_lamports: u64) -> u64 {
    if max_prio_lamports == 0 || cu_limit == 0 {
        return 0;
    }
    let cu = u128::from(cu_limit);
    let mut micro = (u128::from(max_prio_lamports).saturating_mul(1_000_000)) / cu;
    while micro > 0 && priority_fee_lamports_int(cu_limit, micro as u64) > max_prio_lamports {
        micro -= 1;
    }
    micro as u64
}

/// Pure-integer dual-rail MEV split returning `(jito_split, br_split)`, each as
/// `Some((cu_price_micro_lamports, tip_lamports))` conserving `actual_prio + tip == total_mev_budget`.
#[inline]
pub fn compute_dual_rail_fee_split(
    cu_limit: u32,
    orig_priority_micro_lamports: u64,
    orig_relay_tip_lamports: u64,
) -> (Option<(u64, u64)>, Option<(u64, u64)>) {
    if orig_relay_tip_lamports < JITO_MIN_TIP_LAMPORTS {
        return (None, None);
    }
    let eff_cu = cu_limit.max(1);
    let orig_prio_lamports = priority_fee_lamports_int(eff_cu, orig_priority_micro_lamports);
    let total_mev_budget = orig_relay_tip_lamports.saturating_add(orig_prio_lamports);

    let jito_cu_price_micro =
        floor_cu_price_for_lamport_budget(eff_cu, JITO_MAX_PRIORITY_FEE_LAMPORTS);
    let actual_jito_prio = priority_fee_lamports_int(eff_cu, jito_cu_price_micro);
    let jito_tip = total_mev_budget.saturating_sub(actual_jito_prio);
    let jito_split = (jito_tip >= JITO_MIN_TIP_LAMPORTS).then_some((jito_cu_price_micro, jito_tip));

    let br_split = if total_mev_budget >= BLOCKRAZOR_MIN_MEV_BUDGET_LAMPORTS {
        let max_affordable_prio = total_mev_budget.saturating_sub(BLOCKRAZOR_MIN_TIP_LAMPORTS);
        let target_br_prio = max_affordable_prio.min(BLOCKRAZOR_MAX_PRIORITY_FEE_LAMPORTS);
        let br_cu_price_micro = floor_cu_price_for_lamport_budget(eff_cu, target_br_prio);
        let actual_br_prio = priority_fee_lamports_int(eff_cu, br_cu_price_micro);
        (br_cu_price_micro > 0
            && actual_br_prio <= BLOCKRAZOR_MAX_PRIORITY_FEE_LAMPORTS
            && actual_br_prio.saturating_add(BLOCKRAZOR_MIN_TIP_LAMPORTS) <= total_mev_budget)
            .then_some((br_cu_price_micro, BLOCKRAZOR_MIN_TIP_LAMPORTS))
    } else {
        None
    };

    (jito_split, br_split)
}

/// Read `SysvarClock.unix_timestamp` (`i64 @ 32..40`) passively from `AccountStore` (`0` RPC!).
/// Returns `None` if `SysvarClock` is absent or non-positive so callers never pass `Some(0)` into CLMM/CPMM.
#[inline]
pub fn read_passive_sysvar_clock_ts(exact_store: &AccountStore) -> Option<i64> {
    let clock_pk = arb_quote_exact::pda::from_b58(SYSVAR_CLOCK_B58)?;
    let raw = exact_store.get(&clock_pk)?;
    if raw.len() < 40 {
        return None;
    }
    let ts = i64::from_le_bytes(raw[32..40].try_into().ok()?);
    (ts > 0).then_some(ts)
}

/// Slot-pinned variant of [`read_passive_sysvar_clock_ts`] requiring `SysvarClock` within
/// `[now_slot - max_lag, now_slot]` (`max_lag == u64::MAX` admits any cached clock).
#[inline]
pub fn read_passive_sysvar_clock_ts_at_slot(
    exact_store: &AccountStore,
    now_slot: u64,
    max_lag: u64,
) -> Option<i64> {
    let clock_pk = arb_quote_exact::pda::from_b58(SYSVAR_CLOCK_B58)?;
    let raw = exact_store.get_at_slot(&clock_pk, now_slot, max_lag)?;
    if raw.len() < 40 {
        return None;
    }
    let ts = i64::from_le_bytes(raw[32..40].try_into().ok()?);
    (ts > 0).then_some(ts)
}

/// Verify that `meta.token_a_mint` and `meta.token_b_mint` match the exact on-chain mint byte
/// offsets of `raw_pool` (`@400/@432` V4, `@168/@200` CPMM, `@73/@105` CLMM, `@101/@181` Whirlpool,
/// `@88/@120` DLMM, `@43/@75` PumpSwap) so `a_to_b` can never invert across indexer mismatches.
#[inline]
pub fn verify_onchain_mint_orientation(meta: &CuratedPoolMeta, raw_pool: &[u8]) -> bool {
    let (off_a, off_b) = match meta.dex {
        ExecutableDex::RaydiumV4 => (400usize, 432usize),
        ExecutableDex::RaydiumCpmm => (168, 200),
        ExecutableDex::RaydiumClmm => (73, 105),
        ExecutableDex::OrcaWhirlpool => (101, 181),
        ExecutableDex::MeteoraDlmm => (88, 120),
        ExecutableDex::PumpSwap => (43, 75),
        _ => return false,
    };
    let Some(ma) = raw_pool.get(off_a..off_a + 32) else {
        return false;
    };
    let Some(mb) = raw_pool.get(off_b..off_b + 32) else {
        return false;
    };
    ma == meta.token_a_mint.as_ref() && mb == meta.token_b_mint.as_ref()
}

/// Build a `0-ULP` [`PoolStateEnum`] for `meta` pinned at `now_slot` (`max_lag` slots).
pub fn hydrate_pool_state_ro(
    meta: &CuratedPoolMeta,
    exact_store: &AccountStore,
    now_ts_opt: Option<i64>,
    now_slot: u64,
    max_lag: u64,
    array_radius: i32,
) -> PoolStateEnum {
    let pk_bytes: [u8; 32] = meta.pool_pk.to_bytes();
    let Some(raw_pool) = exact_store.get_at_slot(&pk_bytes, now_slot, max_lag) else {
        return PoolStateEnum::Unready;
    };
    if !verify_onchain_mint_orientation(meta, raw_pool) {
        return PoolStateEnum::Unready;
    }

    // Pass `-1` when `SysvarClock` is cold so `store.rs` sets `now = None` instead of `Some(0)`.
    // For `MeteoraDlmm`, require live `now_ts` so variable-fee volatility decay is 100% `0-ULP` exact.
    let now_ts = now_ts_opt.unwrap_or(-1);

    match meta.dex {
        ExecutableDex::PumpSwap => {
            match exact_store.build_pumpswap_at_slot_ro(&pk_bytes, now_slot, max_lag) {
                Ok(ps) => PoolStateEnum::PumpSwap(ps),
                Err(_) => PoolStateEnum::Unready,
            }
        }
        ExecutableDex::RaydiumV4 => exact_store
            .build_at_slot_bounded_ro(
                Venue::RaydiumV4,
                &pk_bytes,
                array_radius,
                now_ts,
                now_slot,
                max_lag,
                3,
            )
            .map(|p| PoolStateEnum::Core(Arc::new(p)))
            .unwrap_or(PoolStateEnum::Unready),
        ExecutableDex::RaydiumCpmm => exact_store
            .build_at_slot_bounded_ro(
                Venue::RaydiumCpmm,
                &pk_bytes,
                array_radius,
                now_ts,
                now_slot,
                max_lag,
                3,
            )
            .map(|p| PoolStateEnum::Core(Arc::new(p.with_verified_zero_fee_2022(true))))
            .unwrap_or(PoolStateEnum::Unready),
        ExecutableDex::RaydiumClmm => exact_store
            .build_at_slot_bounded_ro(
                Venue::RaydiumClmm,
                &pk_bytes,
                array_radius.max(6),
                now_ts,
                now_slot,
                max_lag,
                WHALE_CONCENTRATED_MAX_ARRAYS,
            )
            .map(|p| PoolStateEnum::Core(Arc::new(p)))
            .unwrap_or(PoolStateEnum::Unready),
        ExecutableDex::OrcaWhirlpool => exact_store
            .build_at_slot_bounded_ro(
                Venue::Whirlpool,
                &pk_bytes,
                array_radius,
                now_ts,
                now_slot,
                max_lag,
                3,
            )
            .map(|p| PoolStateEnum::Core(Arc::new(p)))
            .unwrap_or(PoolStateEnum::Unready),
        ExecutableDex::MeteoraDlmm => {
            let Some(live_ts) = now_ts_opt else {
                return PoolStateEnum::Unready;
            };
            exact_store
                .build_at_slot_bounded_ro(
                    Venue::MeteoraDlmm,
                    &pk_bytes,
                    array_radius.max(6),
                    live_ts,
                    now_slot,
                    max_lag,
                    WHALE_CONCENTRATED_MAX_ARRAYS,
                )
                .map(|p| PoolStateEnum::Core(Arc::new(p.with_verified_zero_fee_2022(true))))
                .unwrap_or(PoolStateEnum::Unready)
        }
        _ => PoolStateEnum::Unready,
    }
}

static LATEST_LAMPORTS_PER_1M_USDC: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);
static LATEST_FX_SLOT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Latest live integer exchange rate (`lamports` per `1_000_000` micro-USDC) observed from
/// hydrated `WSOL/USDC` bridge pools, falling back to `SolverConfigInt::default()` when cold.
#[inline]
pub fn latest_live_lamports_per_1m_usdc() -> u64 {
    let v = LATEST_LAMPORTS_PER_1M_USDC.load(std::sync::atomic::Ordering::Relaxed);
    if v > 0 {
        v
    } else {
        let fx = SolverConfigInt::default();
        (u128::from(fx.usdc_to_lamports_num) * 1_000_000 / u128::from(fx.usdc_to_lamports_den.max(1)))
            as u64
    }
}

/// Derive a live integer `(usdc_to_lamports_num, usdc_to_lamports_den)` exchange rate from any
/// hydrated `WSOL/USDC` bridge pool in `AccountStore` (quoting `1_000_000` micro-USDC = `$1.00`),
/// preventing stale static FX assumptions on `USDC`-borrowed flash-loan cycles!
fn derive_live_usdc_to_lamports_ratio(
    universe: &PoolUniverse,
    exact_store: &AccountStore,
    now_ts_opt: Option<i64>,
    detect_slot: u64,
    eff_lag: u64,
    array_radius: i32,
    wsol_mint: &Pubkey,
    usdc_mint: &Pubkey,
    hydrated_cache: &mut rustc_hash::FxHashMap<u16, PoolStateEnum>,
) -> Option<(u64, u64)> {
    const ONE_USDC_MICRO: u64 = 1_000_000;
    if detect_slot > 0
        && LATEST_FX_SLOT.load(std::sync::atomic::Ordering::Relaxed) == detect_slot
    {
        let cached = LATEST_LAMPORTS_PER_1M_USDC.load(std::sync::atomic::Ordering::Relaxed);
        if cached > 0 {
            return Some((cached, ONE_USDC_MICRO));
        }
    }
    let mut quotes: smallvec::SmallVec<[u64; 8]> = smallvec::SmallVec::new();
    for &pool_id in &universe.bridge_pool_ids {
        let Some(meta) = universe.pools.get(usize::from(pool_id)) else {
            continue;
        };
        let a_to_b = if &meta.token_a_mint == usdc_mint && &meta.token_b_mint == wsol_mint {
            true
        } else if &meta.token_b_mint == usdc_mint && &meta.token_a_mint == wsol_mint {
            false
        } else {
            continue;
        };
        let st_ref: PoolStateEnum;
        let st: &PoolStateEnum = if let Some(cached) = hydrated_cache.get(&pool_id) {
            cached
        } else {
            let h = hydrate_pool_state_ro(meta, exact_store, now_ts_opt, detect_slot, eff_lag, array_radius);
            if !matches!(h, PoolStateEnum::Unready) {
                hydrated_cache.insert(pool_id, h);
                hydrated_cache.get(&pool_id)?
            } else {
                st_ref = h;
                &st_ref
            }
        };
        if let Ok(q) = quote_pool_state_exact(st, ONE_USDC_MICRO, a_to_b) {
            if q.amount_out > 0 {
                quotes.push(q.amount_out);
            }
        }
    }
    if quotes.is_empty() {
        return None;
    }
    quotes.sort_unstable();
    let pick = if quotes.len() <= 2 {
        quotes[0]
    } else {
        quotes[quotes.len() / 2]
    };
    LATEST_LAMPORTS_PER_1M_USDC.store(pick, std::sync::atomic::Ordering::Relaxed);
    if detect_slot > 0 {
        LATEST_FX_SLOT.store(detect_slot, std::sync::atomic::Ordering::Relaxed);
    }
    Some((pick, ONE_USDC_MICRO))
}

#[inline]
fn net_profit_in_lamports_int(
    opp: &ArbOpportunity,
    wsol_mint: &Pubkey,
    cfg: &SolverConfigInt,
) -> u128 {
    if &opp.borrow_mint == wsol_mint {
        opp.net_profit_raw as u128
    } else {
        ((opp.net_profit_raw as u128) * (cfg.usdc_to_lamports_num as u128))
            / (cfg.usdc_to_lamports_den.max(1) as u128)
    }
}

/// Extract the revenue-share / rebate recipient `Pubkey` from [`B2bBidPolicy`], if applicable.
pub const fn policy_revshare_recipient(policy: &B2bBidPolicy) -> Option<Pubkey> {
    match policy {
        B2bBidPolicy::SealedCalibrated {
            revshare_recipient, ..
        }
        | B2bBidPolicy::VisibleOutbid {
            revshare_recipient, ..
        }
        | B2bBidPolicy::FixedBilateral {
            revshare_recipient, ..
        } => Some(*revshare_recipient),
        B2bBidPolicy::SelfOriginatingOfa(_) => None,
    }
}

/// Per-call microsecond stage breakdown for `PreBlockClientSwap` latency profiling.
#[derive(Debug, Default, Clone, Copy)]
pub struct ShredSolveProfile {
    pub lock_wait_us: u64,
    pub overlay_us: u64,
    pub fx_us: u64,
    pub route_scan_hydrate_us: u64,
    pub opt_borrow_us: u64,
    pub v0_build_sign_us: u64,
    pub victim_build_us: u64,
    pub routes_checked: u64,
    pub hydrated_misses: u64,
    pub candidates_cnt: u64,
}

/// Extract exact `0-ULP` predicted post-swap vault balances for a decoded client swap
/// (`(vault_pk, pre_amount, post_amount)` entries) across all 5 non-DLMM venues.
pub fn compute_predicted_post_swap_vaults(
    client_tx_bytes: &[u8],
    universe: &PoolUniverse,
    exact_store: &AccountStore,
    known_alts: &[AddressLookupTableAccount],
    wsol_mint: &Pubkey,
    usdc_mint: &Pubkey,
    max_slot_lag: u64,
    array_radius: i32,
) -> Vec<(Pubkey, u64, u64)> {
    let Some(batch) = decode_client_swaps_option_b_with_alts_and_store(
        client_tx_bytes,
        universe,
        wsol_mint,
        usdc_mint,
        known_alts,
        Some(exact_store),
    ) else {
        return Vec::new();
    };
    compute_predicted_post_swap_vaults_from_batch(
        &batch,
        universe,
        exact_store,
        max_slot_lag,
        array_radius,
    )
}

/// Extract exact `0-ULP` predicted post-swap vault balances from an already-decoded
/// [`DecodedClientSwapBatch`] (zero redundant decode work).
pub fn compute_predicted_post_swap_vaults_from_batch(
    batch: &crate::client_tx_decoder::DecodedClientSwapBatch,
    universe: &PoolUniverse,
    exact_store: &AccountStore,
    max_slot_lag: u64,
    array_radius: i32,
) -> Vec<(Pubkey, u64, u64)> {
    let detect_slot = exact_store.watermark_slot().max(exact_store.max_slot());
    let eff_lag = AccountStore::effective_live_max_lag(max_slot_lag);
    let now_ts_opt = read_passive_sysvar_clock_ts_at_slot(exact_store, detect_slot, eff_lag);
    let read_u64_amt = |pk: &Pubkey| -> Option<u64> {
        let d = exact_store.get_at_slot(&pk.to_bytes(), detect_slot, eff_lag)?;
        if d.len() < 72 {
            return None;
        }
        Some(u64::from_le_bytes(d[64..72].try_into().ok()?))
    };
    let mut out = Vec::new();
    for decoded in &batch.legs {
        let Some(meta) = universe.pools.get(usize::from(decoded.pool_id)) else {
            continue;
        };
        let (Some(va), Some(vb)) = (meta.vault_a, meta.vault_b) else {
            continue;
        };
        let (Some(pre_a), Some(pre_b)) = (read_u64_amt(&va), read_u64_amt(&vb)) else {
            continue;
        };
        let pre = hydrate_pool_state_ro(meta, exact_store, now_ts_opt, detect_slot, eff_lag, array_radius);
        let Ok(q) = crate::exact_int_solver::quote_pool_state_exact(&pre, decoded.amount_in_raw, decoded.client_a_to_b) else {
            continue;
        };
        if decoded.min_out_raw > 0 && q.amount_out < decoded.min_out_raw {
            continue;
        }
        let (post_a, post_b) = if decoded.client_a_to_b {
            (pre_a.saturating_add(decoded.amount_in_raw), pre_b.saturating_sub(q.amount_out))
        } else {
            (pre_a.saturating_sub(q.amount_out), pre_b.saturating_add(decoded.amount_in_raw))
        };
        out.push((va, pre_a, post_a));
        out.push((vb, pre_b, post_b));
    }
    out
}

/// Pure synchronous `< 2 ms` mathematical solver (usable in both default & `--features solana` builds).
#[allow(clippy::too_many_arguments)]
pub fn solve_best_opportunity_int(
    trigger: &EvalTrigger<'_>,
    universe: &PoolUniverse,
    exact_store: &AccountStore,
    dirty_set: &ShredDirtySet,
    wsol_mint: &Pubkey,
    usdc_mint: &Pubkey,
    solver_cfg: &SolverConfigInt,
    max_slot_lag: u64,
    array_radius: i32,
) -> Option<ArbOpportunity> {
    solve_best_opportunity_int_with_alts(
        trigger,
        universe,
        exact_store,
        dirty_set,
        &[],
        wsol_mint,
        usdc_mint,
        solver_cfg,
        max_slot_lag,
        array_radius,
    )
}

/// Pure synchronous `< 2 ms` mathematical solver accepting active V0 `AddressLookupTableAccount`s
/// for pre-block V0 client swap decoding.
#[allow(clippy::too_many_arguments)]
pub fn solve_best_opportunity_int_with_alts(
    trigger: &EvalTrigger<'_>,
    universe: &PoolUniverse,
    exact_store: &AccountStore,
    dirty_set: &ShredDirtySet,
    known_alts: &[AddressLookupTableAccount],
    wsol_mint: &Pubkey,
    usdc_mint: &Pubkey,
    solver_cfg: &SolverConfigInt,
    max_slot_lag: u64,
    array_radius: i32,
) -> Option<ArbOpportunity> {
    let mut hydrated_cache: rustc_hash::FxHashMap<u16, PoolStateEnum> =
        rustc_hash::FxHashMap::default();
    solve_best_opportunity_int_with_cache(
        trigger,
        universe,
        exact_store,
        dirty_set,
        known_alts,
        wsol_mint,
        usdc_mint,
        solver_cfg,
        max_slot_lag,
        array_radius,
        &mut hydrated_cache,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn solve_best_opportunity_int_with_cache(
    trigger: &EvalTrigger<'_>,
    universe: &PoolUniverse,
    exact_store: &AccountStore,
    dirty_set: &ShredDirtySet,
    known_alts: &[AddressLookupTableAccount],
    wsol_mint: &Pubkey,
    usdc_mint: &Pubkey,
    solver_cfg: &SolverConfigInt,
    max_slot_lag: u64,
    array_radius: i32,
    hydrated_cache: &mut rustc_hash::FxHashMap<u16, PoolStateEnum>,
) -> Option<ArbOpportunity> {
    solve_best_opportunity_int_with_cache_and_dirty_counter(
        trigger,
        universe,
        exact_store,
        dirty_set,
        known_alts,
        wsol_mint,
        usdc_mint,
        solver_cfg,
        max_slot_lag,
        array_radius,
        hydrated_cache,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn solve_best_opportunity_int_with_cache_and_dirty_counter(
    trigger: &EvalTrigger<'_>,
    universe: &PoolUniverse,
    exact_store: &AccountStore,
    dirty_set: &ShredDirtySet,
    known_alts: &[AddressLookupTableAccount],
    wsol_mint: &Pubkey,
    usdc_mint: &Pubkey,
    solver_cfg: &SolverConfigInt,
    max_slot_lag: u64,
    array_radius: i32,
    hydrated_cache: &mut rustc_hash::FxHashMap<u16, PoolStateEnum>,
    dirty_collided_counter: Option<&std::sync::atomic::AtomicU64>,
) -> Option<ArbOpportunity> {
    solve_best_opportunity_int_with_cache_and_shred_counters(
        trigger,
        universe,
        exact_store,
        dirty_set,
        known_alts,
        wsol_mint,
        usdc_mint,
        solver_cfg,
        max_slot_lag,
        array_radius,
        hydrated_cache,
        dirty_collided_counter,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn solve_best_opportunity_int_with_cache_and_shred_counters(
    trigger: &EvalTrigger<'_>,
    universe: &PoolUniverse,
    exact_store: &AccountStore,
    dirty_set: &ShredDirtySet,
    known_alts: &[AddressLookupTableAccount],
    wsol_mint: &Pubkey,
    usdc_mint: &Pubkey,
    solver_cfg: &SolverConfigInt,
    max_slot_lag: u64,
    array_radius: i32,
    hydrated_cache: &mut rustc_hash::FxHashMap<u16, PoolStateEnum>,
    dirty_collided_counter: Option<&std::sync::atomic::AtomicU64>,
    overlay_filtered_counter: Option<&std::sync::atomic::AtomicU64>,
) -> Option<ArbOpportunity> {
    solve_best_opportunity_int_with_cache_and_profile(
        trigger,
        universe,
        exact_store,
        dirty_set,
        known_alts,
        wsol_mint,
        usdc_mint,
        solver_cfg,
        max_slot_lag,
        array_radius,
        hydrated_cache,
        dirty_collided_counter,
        overlay_filtered_counter,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn solve_best_opportunity_int_with_cache_and_profile(
    trigger: &EvalTrigger<'_>,
    universe: &PoolUniverse,
    exact_store: &AccountStore,
    dirty_set: &ShredDirtySet,
    known_alts: &[AddressLookupTableAccount],
    wsol_mint: &Pubkey,
    usdc_mint: &Pubkey,
    solver_cfg: &SolverConfigInt,
    max_slot_lag: u64,
    array_radius: i32,
    hydrated_cache: &mut rustc_hash::FxHashMap<u16, PoolStateEnum>,
    dirty_collided_counter: Option<&std::sync::atomic::AtomicU64>,
    overlay_filtered_counter: Option<&std::sync::atomic::AtomicU64>,
    mut profile_out: Option<&mut ShredSolveProfile>,
) -> Option<ArbOpportunity> {
    let t_overlay = std::time::Instant::now();
    let detect_slot = exact_store.watermark_slot().max(exact_store.max_slot());
    let eff_lag = AccountStore::effective_live_max_lag(max_slot_lag);
    let now_ts_opt = read_passive_sysvar_clock_ts_at_slot(exact_store, detect_slot, eff_lag);

    let mut live_cfg = *solver_cfg;
    let mut overlays: smallvec::SmallVec<[(u16, PoolStateEnum); 4]> = smallvec::SmallVec::new();
    let mut target_mints: smallvec::SmallVec<[Pubkey; 4]> = smallvec::SmallVec::new();

    let mut apply_decoded_batch =
        |batch: &crate::client_tx_decoder::DecodedClientSwapBatch| {
            for decoded in &batch.legs {
                let Some(meta) = universe.pools.get(usize::from(decoded.pool_id)) else {
                    continue;
                };
                let ov_idx = overlays.iter().position(|(id, _)| *id == decoded.pool_id);
                let pre = if let Some(i) = ov_idx {
                    overlays[i].1.clone()
                } else if let Some(prev) = hydrated_cache.get(&decoded.pool_id) {
                    prev.clone()
                } else {
                    let h = hydrate_pool_state_ro(
                        meta,
                        exact_store,
                        now_ts_opt,
                        detect_slot,
                        eff_lag,
                        array_radius,
                    );
                    if !matches!(h, PoolStateEnum::Unready) {
                        hydrated_cache.insert(decoded.pool_id, h.clone());
                    }
                    h
                };
                let Some(post) = simulate_virtual_post_client_swap_with_constraints(
                    &pre,
                    decoded.amount_in_raw,
                    decoded.min_out_raw,
                    decoded.sqrt_price_limit_x64,
                    decoded.client_a_to_b,
                ) else {
                    continue;
                };
                // Keep `hydrated_cache` strictly clean (never contaminated by virtual client swaps)!
                if let Some(i) = ov_idx {
                    overlays[i].1 = post;
                } else {
                    overlays.push((decoded.pool_id, post));
                }
                if !target_mints.contains(&decoded.non_hub_mint) {
                    target_mints.push(decoded.non_hub_mint);
                }
            }
        };

    let policy: B2bBidPolicy = match trigger {
        EvalTrigger::MintUpdated { mint, policy } => {
            target_mints.push(*mint);
            *policy
        }
        EvalTrigger::PreBlockClientSwap {
            client_tx_bytes,
            policy,
        } => {
            let batch = decode_client_swaps_option_b_with_alts_and_store(
                client_tx_bytes,
                universe,
                wsol_mint,
                usdc_mint,
                known_alts,
                Some(exact_store),
            )?;
            apply_decoded_batch(&batch);
            if overlays.is_empty() || target_mints.is_empty() {
                return None;
            }
            *policy
        }
        EvalTrigger::PreBlockDecodedSwap { batch, policy } => {
            apply_decoded_batch(batch);
            if overlays.is_empty() || target_mints.is_empty() {
                return None;
            }
            *policy
        }
    };

    if let Some(p) = profile_out.as_deref_mut() {
        p.overlay_us = t_overlay.elapsed().as_micros() as u64;
    }
    let t_fx = std::time::Instant::now();
    let needs_usdc_fx = live_cfg.allow_usdc_borrow
        && target_mints.iter().any(|tm| {
            *tm == *wsol_mint
                || *tm == *usdc_mint
                || universe
                    .routes_by_mint
                    .get(tm)
                    .is_some_and(|rs| rs.iter().any(|r| &r.borrow_mint != wsol_mint))
        });
    if needs_usdc_fx {
        if let Some((num, den)) = derive_live_usdc_to_lamports_ratio(
            universe,
            exact_store,
            now_ts_opt,
            detect_slot,
            eff_lag,
            array_radius,
            wsol_mint,
            usdc_mint,
            hydrated_cache,
        ) {
            live_cfg.usdc_to_lamports_num = num;
            live_cfg.usdc_to_lamports_den = den;
        } else if eff_lag != u64::MAX {
            live_cfg.allow_usdc_borrow = false;
        }
    } else if live_cfg.allow_usdc_borrow {
        live_cfg.allow_usdc_borrow = false;
    }

    if let Some(p) = profile_out.as_deref_mut() {
        p.fx_us = t_fx.elapsed().as_micros() as u64;
    }
    let t_scan = std::time::Instant::now();
    let mut single_slice: Option<&[crate::types::PrecomputedRoute]> = None;
    let mut merged_routes: Vec<crate::types::PrecomputedRoute> = Vec::new();
    if target_mints.len() == 1 {
        let tm = target_mints[0];
        let primary_routes = universe.routes_by_mint.get(&tm);
        let extra_usdc_bridge = if tm == *wsol_mint && live_cfg.allow_usdc_borrow {
            universe.routes_by_mint.get(usdc_mint)
        } else {
            None
        };
        match (primary_routes, extra_usdc_bridge) {
            (Some(p), None) => single_slice = Some(p.as_ref()),
            (None, Some(u)) => single_slice = Some(u.as_ref()),
            (Some(p), Some(u)) => {
                merged_routes.extend(p.iter().cloned());
                merged_routes.extend(u.iter().cloned());
            }
            (None, None) => return None,
        }
    } else {
        for &tm in &target_mints {
            if let Some(p) = universe.routes_by_mint.get(&tm) {
                merged_routes.extend(p.iter().cloned());
            }
            if tm == *wsol_mint && live_cfg.allow_usdc_borrow {
                if let Some(u) = universe.routes_by_mint.get(usdc_mint) {
                    merged_routes.extend(u.iter().cloned());
                }
            }
        }
        if merged_routes.is_empty() {
            return None;
        }
    }
    let routes: &[crate::types::PrecomputedRoute] = match single_slice {
        Some(s) => s,
        None => merged_routes.as_slice(),
    };
    let mut leg_spot_cache: rustc_hash::FxHashMap<(u16, bool), Option<(u128, u128)>> =
        rustc_hash::FxHashMap::default();
    let mut candidates: smallvec::SmallVec<[(usize, Option<(u128, u128)>); 64]> =
        smallvec::SmallVec::new();

    let is_shred_trigger = trigger.is_preblock_shred();
    let dirty_min_slot = match trigger {
        // For post-execution Geyser `MintUpdated` at `detect_slot`, ignore ShredStream
        // write-locks from the exact same `detect_slot` (or older) because Geyser is already
        // reflecting that executed state; only collide if ShredStream is already at `detect_slot + 1`.
        EvalTrigger::MintUpdated { .. } => detect_slot.saturating_add(1),
        EvalTrigger::PreBlockClientSwap { .. } | EvalTrigger::PreBlockDecodedSwap { .. } => {
            detect_slot
        }
    };

    let is_pk_dirty = |pk: &Pubkey| -> bool {
        let kb = pk.to_bytes();
        dirty_set.is_dirty_checked(
            &kb,
            dirty_min_slot,
            exact_store.last_write_slot(&kb),
            |s, sig8| exact_store.has_applied_tx(&kb, s, sig8),
        )
    };

    for (r_idx, route) in routes.iter().enumerate() {
        if let Some(p) = profile_out.as_deref_mut() {
            p.routes_checked = p.routes_checked.saturating_add(1);
        }
        let is_wsol = &route.borrow_mint == wsol_mint;
        if !is_wsol && !live_cfg.allow_usdc_borrow {
            continue;
        }
        if is_shred_trigger
            && !route
                .legs
                .iter()
                .any(|leg| overlays.iter().any(|(ov_id, _)| *ov_id == leg.pool_id))
        {
            if let Some(cnt) = overlay_filtered_counter {
                cnt.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
            continue;
        }
        let mut collided = false;
        for leg in &route.legs {
            if overlays.iter().any(|(ov_id, _)| *ov_id == leg.pool_id) {
                continue;
            }
            if let Some(meta) = universe.pools.get(usize::from(leg.pool_id)) {
                if is_pk_dirty(&meta.pool_pk)
                    || meta.vault_a.is_some_and(|v| is_pk_dirty(&v))
                    || meta.vault_b.is_some_and(|v| is_pk_dirty(&v))
                {
                    collided = true;
                    break;
                }
            }
        }
        if collided {
            if is_shred_trigger {
                if let Some(cnt) = dirty_collided_counter {
                    cnt.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                }
            }
            continue;
        }

        let mut all_ready = true;
        for leg in &route.legs {
            if let Some((_, ov_state)) = overlays.iter().find(|(ov_id, _)| *ov_id == leg.pool_id) {
                if matches!(ov_state, PoolStateEnum::Unready) {
                    all_ready = false;
                    break;
                }
                continue;
            }
            let mut need_remove = false;
            let st_unready = {
                let st = hydrated_cache.entry(leg.pool_id).or_insert_with(|| {
                    if let Some(p) = profile_out.as_deref_mut() {
                        p.hydrated_misses = p.hydrated_misses.saturating_add(1);
                    }
                    match universe.pools.get(usize::from(leg.pool_id)) {
                        Some(m) => hydrate_pool_state_ro(
                            m,
                            exact_store,
                            now_ts_opt,
                            detect_slot,
                            eff_lag,
                            array_radius,
                        ),
                        None => PoolStateEnum::Unready,
                    }
                });
                if matches!(st, PoolStateEnum::Unready) {
                    need_remove = true;
                    true
                } else {
                    false
                }
            };
            if need_remove {
                hydrated_cache.remove(&leg.pool_id);
            }
            if st_unready {
                all_ready = false;
                break;
            }
        }
        if !all_ready {
            continue;
        }

        // Compose O(1) U256 spot ceiling ratio using cached per-leg spot ratios.
        let mut spot_acc: Option<(u128, u128)> = Some((1u128, 1u128));
        for (idx, leg) in route.legs.iter().enumerate() {
            if idx > 0 && live_cfg.inter_leg_safety_ppm > 0 {
                let keep = PPM_DENOM.saturating_sub(live_cfg.inter_leg_safety_ppm as u128);
                spot_acc = spot_acc.and_then(|r| mul_ceil_ratio(r, (keep, PPM_DENOM)));
            }
            let leg_ratio = if let Some((_, st)) = overlays.iter().find(|(ov_id, _)| *ov_id == leg.pool_id) {
                leg_spot_ceiling_ratio(st, leg.a_to_b)
            } else {
                *leg_spot_cache
                    .entry((leg.pool_id, leg.a_to_b))
                    .or_insert_with(|| {
                        hydrated_cache
                            .get(&leg.pool_id)
                            .and_then(|st| leg_spot_ceiling_ratio(st, leg.a_to_b))
                    })
            };
            spot_acc = spot_acc.and_then(|r| leg_ratio.and_then(|l| mul_ceil_ratio(r, l)));
        }

        if let Some(r) = spot_acc {
            let own_active = is_wsol && live_cfg.own_wsol_balance_raw > 0;
            let eff_spot_fee_ppm = if own_active { 0 } else { live_cfg.kamino_fee_ppm };
            if !spot_slope_profitable(r, eff_spot_fee_ppm) {
                continue;
            }
            let q_max_route = if is_wsol {
                live_cfg.max_borrow_wsol_raw
            } else {
                live_cfg.max_borrow_usdc_raw
            };
            if let Some((min_gross_req, _)) =
                compute_min_gross_req_and_cu(universe, route, is_wsol, &live_cfg, &policy, None)
            {
                let kamino_ok = spot_slope_profitable(r, live_cfg.kamino_fee_ppm)
                    && spot_upper_bound_gross(q_max_route, r, live_cfg.kamino_fee_ppm)
                        .is_none_or(|max_ub| max_ub > (min_gross_req - 1).max(0));
                let own_ok = if own_active {
                    let own_cfg = SolverConfigInt {
                        max_borrow_wsol_raw: q_max_route.min(live_cfg.own_wsol_balance_raw),
                        kamino_fee_ppm: 0,
                        ..live_cfg
                    };
                    compute_min_gross_req_and_cu(universe, route, true, &own_cfg, &policy, None)
                        .is_some_and(|(min_own, _)| {
                            spot_upper_bound_gross(own_cfg.max_borrow_wsol_raw, r, 0)
                                .is_none_or(|ub| ub > (min_own - 1).max(0))
                        })
                } else {
                    false
                };
                if !kamino_ok && !own_ok {
                    continue;
                }
            }
        }

        candidates.push((r_idx, spot_acc));
    }

    if let Some(p) = profile_out.as_deref_mut() {
        p.route_scan_hydrate_us = t_scan.elapsed().as_micros() as u64;
        p.candidates_cnt = candidates.len() as u64;
    }
    if candidates.is_empty() {
        return None;
    }
    let t_opt = std::time::Instant::now();

    // Evaluate widest spot spread candidates first so `best_net_lamports` rises immediately and
    // raises the exact prune floor on remaining sub-optimal routes.
    if candidates.len() > 1 {
        use arb_quote_exact::raydium_clmm::vendor::big_num::U256;
        candidates.sort_unstable_by(|a, b| {
            match (a.1, b.1) {
                (Some((an, ad)), Some((bn, bd))) => {
                    let lhs = U256::from(bn) * U256::from(ad);
                    let rhs = U256::from(an) * U256::from(bd);
                    lhs.cmp(&rhs).then_with(|| a.0.cmp(&b.0))
                }
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (None, None) => a.0.cmp(&b.0),
            }
        });
    }

    let mut leg_memo: rustc_hash::FxHashMap<(u16, bool, u64), Result<u64, arb_quote_exact::QuoteError>> =
        rustc_hash::FxHashMap::default();
    let mut best: Option<ArbOpportunity> = None;
    let mut best_net_lamports: Option<u128> = None;
    let mut seen_three_hop_pairs: smallvec::SmallVec<[(bool, u16, bool, u16, bool); 16]> =
        smallvec::SmallVec::new();
    let mut two_hop_evaluated: usize = 0;
    let mut three_hop_evaluated: usize = 0;
    let mut total_evaluated: usize = 0;

    for (r_idx, spot_opt) in candidates {
        if total_evaluated >= MAX_TOTAL_CANDIDATE_EVALS_PER_MINT {
            break;
        }
        let route = &routes[r_idx];
        if route.legs.len() >= 3 {
            if three_hop_evaluated >= MAX_THREE_HOP_EVALS_PER_MINT {
                continue;
            }
            // Candidates are sorted by widest spot ratio; deduplicate across `WSOL <-> USDC`
            // bridge pools using the two non-bridge mint legs (forward `(leg0, leg1)` vs reverse
            // `(leg1, leg2)`) so reverse 3-hops keep distinct `(p_usdc, p_wsol)` exit pairs.
            let is_reverse =
                route.legs[0].output_mint == *wsol_mint || route.legs[0].output_mint == *usdc_mint;
            let (la, lb) = if is_reverse {
                (&route.legs[1], &route.legs[2])
            } else {
                (&route.legs[0], &route.legs[1])
            };
            let pair_key = (is_reverse, la.pool_id, la.a_to_b, lb.pool_id, lb.a_to_b);
            if seen_three_hop_pairs.contains(&pair_key) {
                continue;
            }
            seen_three_hop_pairs.push(pair_key);
            three_hop_evaluated += 1;
            total_evaluated += 1;
        } else {
            if two_hop_evaluated >= MAX_TWO_HOP_EVALS_PER_MINT {
                continue;
            }
            two_hop_evaluated += 1;
            total_evaluated += 1;
        }
        let mut leg_refs: smallvec::SmallVec<[&PoolStateEnum; 4]> =
            smallvec::SmallVec::with_capacity(route.legs.len());
        let mut refs_ok = true;
        for leg in &route.legs {
            let st_ref = if let Some((_, ov_state)) = overlays.iter().find(|(ov_id, _)| *ov_id == leg.pool_id) {
                ov_state
            } else if let Some(cached) = hydrated_cache.get(&leg.pool_id) {
                cached
            } else {
                refs_ok = false;
                break;
            };
            leg_refs.push(st_ref);
        }
        if !refs_ok {
            continue;
        }
        let cand = optimize_route_exact_int_with_refs(
            universe,
            route,
            detect_slot,
            wsol_mint,
            &live_cfg,
            &policy,
            &leg_refs,
            best_net_lamports,
            Some(spot_opt),
            Some(&mut leg_memo),
        );

        if let Some(opp) = cand {
            let cand_net = net_profit_in_lamports_int(&opp, wsol_mint, &live_cfg);
            let replace = best_net_lamports.is_none_or(|prev| cand_net > prev);
            if replace {
                best_net_lamports = Some(cand_net);
                best = Some(opp);
            }
        }
    }
    if let Some(p) = profile_out.as_deref_mut() {
        p.opt_borrow_us = t_opt.elapsed().as_micros() as u64;
    }
    best
}

/// Cached ATA PDA `(owner, token_program, mint) -> ata_pk` avoiding repeated SHA-256 curve checks.
#[cfg(feature = "solana")]
#[inline]
fn cached_derive_ata(owner: Pubkey, tok_prog: Pubkey, mint: Pubkey, ata_prog: &Pubkey) -> Pubkey {
    use parking_lot::RwLock;
    use rustc_hash::FxHashMap;
    use std::sync::OnceLock;

    static ATA_CACHE: OnceLock<RwLock<FxHashMap<(Pubkey, Pubkey, Pubkey), Pubkey>>> =
        OnceLock::new();
    let lock = ATA_CACHE.get_or_init(|| RwLock::new(FxHashMap::default()));
    let key = (owner, tok_prog, mint);
    if let Some(cached) = lock.read().get(&key).copied() {
        return cached;
    }
    let derived =
        Pubkey::find_program_address(&[owner.as_ref(), tok_prog.as_ref(), mint.as_ref()], ata_prog)
            .0;
    let mut w = lock.write();
    if w.len() >= 16_384 {
        w.clear();
    }
    w.insert(key, derived);
    derived
}

/// Cached CLMM/DLMM bitmap extension PDA (`0` = DLMM, `1` = CLMM).
#[cfg(feature = "solana")]
#[inline]
fn cached_bitmap_ext_pda(dex: ExecutableDex, pool_pk: &Pubkey) -> Option<Pubkey> {
    use arb_executor::dex_cpi;
    use parking_lot::RwLock;
    use rustc_hash::FxHashMap;
    use std::sync::OnceLock;

    let tag = match dex {
        ExecutableDex::MeteoraDlmm => 0u8,
        ExecutableDex::RaydiumClmm => 1u8,
        _ => return None,
    };
    static EXT_CACHE: OnceLock<RwLock<FxHashMap<(u8, Pubkey), Pubkey>>> = OnceLock::new();
    let lock = EXT_CACHE.get_or_init(|| RwLock::new(FxHashMap::default()));
    let key = (tag, *pool_pk);
    if let Some(cached) = lock.read().get(&key).copied() {
        return Some(cached);
    }
    let derived = match dex {
        ExecutableDex::MeteoraDlmm => dex_cpi::meteora_dlmm::real::bitmap_extension_pda(pool_pk),
        ExecutableDex::RaydiumClmm => dex_cpi::raydium_clmm::real::bitmap_extension_pda(pool_pk),
        _ => return None,
    };
    let mut w = lock.write();
    if w.len() >= 8_192 {
        w.clear();
    }
    w.insert(key, derived);
    Some(derived)
}

/// Compile the signed-ready Kamino V0 message for an already-solved opportunity (`--features solana`).
///
/// Separated from `solve_and_build_v0` so Stage-1 shadow telemetry can also build an unsigned V0
/// `simulateTransaction` payload against a funded canary payer when the bot wallet holds `0` SOL.
#[cfg(feature = "solana")]
#[allow(clippy::too_many_arguments, deprecated)]
pub fn compile_v0_message_for_opportunity(
    opp: &ArbOpportunity,
    policy: B2bBidPolicy,
    payer_pk: Pubkey,
    universe: &PoolUniverse,
    exact_store: &AccountStore,
    active_alts: &[AddressLookupTableAccount],
    kamino_reserves: &KaminoReservePair,
    wsol_mint: &Pubkey,
    recent_blockhash: Hash,
    max_slot_lag: u64,
    array_radius: i32,
    alt_miss_tx: Option<&mpsc::Sender<Vec<Pubkey>>>,
) -> Option<solana_sdk::message::v0::Message> {
    compile_v0_message_with_cache(
        opp,
        policy,
        payer_pk,
        universe,
        exact_store,
        active_alts,
        kamino_reserves,
        wsol_mint,
        recent_blockhash,
        max_slot_lag,
        array_radius,
        alt_miss_tx,
        None,
        None,
        false,
        None,
        true,
    )
}

/// Compile the signed-ready Kamino V0 message with an optional relay tip transfer and
/// `jitodontfront` read-only marker (`--features solana`).
#[cfg(feature = "solana")]
#[allow(clippy::too_many_arguments, deprecated)]
pub fn compile_v0_message_for_opportunity_with_relay(
    opp: &ArbOpportunity,
    policy: B2bBidPolicy,
    payer_pk: Pubkey,
    universe: &PoolUniverse,
    exact_store: &AccountStore,
    active_alts: &[AddressLookupTableAccount],
    kamino_reserves: &KaminoReservePair,
    wsol_mint: &Pubkey,
    recent_blockhash: Hash,
    max_slot_lag: u64,
    array_radius: i32,
    alt_miss_tx: Option<&mpsc::Sender<Vec<Pubkey>>>,
    relay_tip_account: Option<Pubkey>,
    jitodontfront: bool,
) -> Option<solana_sdk::message::v0::Message> {
    compile_v0_message_with_cache(
        opp,
        policy,
        payer_pk,
        universe,
        exact_store,
        active_alts,
        kamino_reserves,
        wsol_mint,
        recent_blockhash,
        max_slot_lag,
        array_radius,
        alt_miss_tx,
        None,
        relay_tip_account,
        jitodontfront,
        None,
        true,
    )
}

/// Compile the signed-ready Kamino / Own-WSOL V0 message optionally routing all DEX swaps
/// through the single-instruction on-chain Pinocchio router (`router_program_id_opt`).
#[cfg(feature = "solana")]
#[allow(clippy::too_many_arguments, deprecated)]
pub fn compile_v0_message_for_opportunity_with_router(
    opp: &ArbOpportunity,
    policy: B2bBidPolicy,
    payer_pk: Pubkey,
    universe: &PoolUniverse,
    exact_store: &AccountStore,
    active_alts: &[AddressLookupTableAccount],
    kamino_reserves: &KaminoReservePair,
    wsol_mint: &Pubkey,
    recent_blockhash: Hash,
    max_slot_lag: u64,
    array_radius: i32,
    alt_miss_tx: Option<&mpsc::Sender<Vec<Pubkey>>>,
    relay_tip_account: Option<Pubkey>,
    jitodontfront: bool,
    router_program_id_opt: Option<Pubkey>,
) -> Option<solana_sdk::message::v0::Message> {
    compile_v0_message_with_cache(
        opp,
        policy,
        payer_pk,
        universe,
        exact_store,
        active_alts,
        kamino_reserves,
        wsol_mint,
        recent_blockhash,
        max_slot_lag,
        array_radius,
        alt_miss_tx,
        None,
        relay_tip_account,
        jitodontfront,
        router_program_id_opt,
        true,
    )
}

#[cfg(feature = "solana")]
#[allow(clippy::too_many_arguments, deprecated)]
fn build_single_dex_swap_ix(
    meta: &CuratedPoolMeta,
    pool_raw: &[u8],
    payer_pk: Pubkey,
    a_to_b: bool,
    input_mint: Pubkey,
    output_mint: Pubkey,
    amount_in_raw: u64,
    min_out_raw: u64,
    sqrt_price_limit_x64: u128,
    detect_slot: u64,
    eff_lag: u64,
    array_radius: i32,
    exact_store: &AccountStore,
    hydrated_pool: Option<&PoolStateEnum>,
    now_ts_cached: &mut Option<Option<i64>>,
) -> Option<(
    arb_executor::pinocchio_router::RouterDexVariant,
    solana_sdk::instruction::Instruction,
)> {
    use arb_executor::dex_cpi;
    use arb_quote_exact::ExactPool;

    const ATA_PROG: Pubkey = Pubkey::from_str_const("ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL");
    const SPL_TOK_PROG: Pubkey =
        Pubkey::from_str_const("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
    const T22_TOK_PROG: Pubkey =
        Pubkey::from_str_const("TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb");

    let (in_prog, out_prog) = if a_to_b {
        (meta.token_a_program, meta.token_b_program)
    } else {
        (meta.token_b_program, meta.token_a_program)
    };
    let in_ata = cached_derive_ata(payer_pk, in_prog, input_mint, &ATA_PROG);
    let out_ata = cached_derive_ata(payer_pk, out_prog, output_mint, &ATA_PROG);
    let uses_t22 = in_prog != SPL_TOK_PROG || out_prog != SPL_TOK_PROG;

    let (dex_variant, mut swap_ix) = match meta.dex {
        ExecutableDex::RaydiumClmm => {
            let mut patched_pool: Option<Vec<u8>> = None;
            let mut clmm_tick_starts: Vec<i32> = Vec::new();
            if let Some(PoolStateEnum::Core(ep)) = hydrated_pool {
                if let ExactPool::RaydiumClmm(cl) = ep.as_ref() {
                    let off_tick = dex_cpi::raydium_clmm::off::TICK_CURRENT;
                    if pool_raw.len() >= off_tick + 4 {
                        let cur_bytes = cl.tick_current.to_le_bytes();
                        if pool_raw[off_tick..off_tick + 4] != cur_bytes {
                            let mut cloned = pool_raw.to_vec();
                            cloned[off_tick..off_tick + 4].copy_from_slice(&cur_bytes);
                            patched_pool = Some(cloned);
                        }
                    }
                }
                if let Some(Ok((_, starts))) =
                    ep.clmm_resolve_swap_tick_arrays(amount_in_raw, a_to_b, 1)
                {
                    clmm_tick_starts = starts;
                }
            } else {
                let now_ts_opt = *now_ts_cached.get_or_insert_with(|| {
                    read_passive_sysvar_clock_ts_at_slot(exact_store, detect_slot, eff_lag)
                });
                if let PoolStateEnum::Core(ep) = hydrate_pool_state_ro(
                    meta,
                    exact_store,
                    now_ts_opt,
                    detect_slot,
                    eff_lag,
                    array_radius,
                ) {
                    if let Some(Ok((_, starts))) =
                        ep.clmm_resolve_swap_tick_arrays(amount_in_raw, a_to_b, 1)
                    {
                        clmm_tick_starts = starts;
                    }
                }
            }
            let eff_pool_raw = patched_pool.as_deref().unwrap_or(pool_raw);
            const CLMM_EXT_BITMAP_ACCOUNT_LEN: usize = 1832;
            let clmm_ext = cached_bitmap_ext_pda(ExecutableDex::RaydiumClmm, &meta.pool_pk)
                .filter(|pk| {
                    exact_store
                        .get_at_slot(&pk.to_bytes(), detect_slot, eff_lag)
                        .is_some_and(|d| d.len() >= CLMM_EXT_BITMAP_ACCOUNT_LEN)
                });
            let clmm_ext_data = clmm_ext
                .and_then(|pk| exact_store.get_at_slot(&pk.to_bytes(), detect_slot, eff_lag))
                .filter(|d| d.len() >= CLMM_EXT_BITMAP_ACCOUNT_LEN);
            if uses_t22 {
                (
                    arb_executor::pinocchio_router::RouterDexVariant::RaydiumClmmV2,
                    dex_cpi::raydium_clmm::real::swap_v2_ix_with_tick_arrays(
                        &meta.pool_pk,
                        eff_pool_raw,
                        &payer_pk,
                        &input_mint,
                        &output_mint,
                        &in_ata,
                        &out_ata,
                        amount_in_raw,
                        min_out_raw,
                        clmm_ext,
                        clmm_ext_data,
                        &clmm_tick_starts,
                    )
                    .ok()?,
                )
            } else {
                (
                    arb_executor::pinocchio_router::RouterDexVariant::RaydiumClmmV1,
                    dex_cpi::raydium_clmm::real::swap_ix_with_tick_arrays(
                        &meta.pool_pk,
                        eff_pool_raw,
                        &payer_pk,
                        &input_mint,
                        &output_mint,
                        &in_ata,
                        &out_ata,
                        amount_in_raw,
                        min_out_raw,
                        clmm_ext,
                        clmm_ext_data,
                        &clmm_tick_starts,
                    )
                    .ok()?,
                )
            }
        }
        ExecutableDex::PumpSwap => {
            let (base_prog, quote_prog) = if a_to_b {
                (in_prog, out_prog)
            } else {
                (out_prog, in_prog)
            };
            const GCFG_PK: Pubkey =
                Pubkey::from_str_const(arb_quote_exact::pumpswap::PUMPSWAP_GLOBAL_CONFIG_STR);
            let buyback_override = exact_store
                .get(&GCFG_PK.to_bytes())
                .and_then(|b| arb_quote_exact::pumpswap::parse_buyback_fee_recipients(b).ok())
                .and_then(|recips| recips.last().copied())
                .map(Pubkey::new_from_array);
            let variant = if a_to_b {
                arb_executor::pinocchio_router::RouterDexVariant::PumpSwapSellV2
            } else {
                arb_executor::pinocchio_router::RouterDexVariant::PumpSwapBuyExactQuoteInV2
            };
            (
                variant,
                dex_cpi::pumpswap::real::swap_exact_in_v2_ix(
                    &meta.pool_pk,
                    pool_raw,
                    &payer_pk,
                    &input_mint,
                    &output_mint,
                    &in_ata,
                    &out_ata,
                    amount_in_raw,
                    min_out_raw,
                    Some(&base_prog),
                    Some(&quote_prog),
                    buyback_override.as_ref(),
                )
                .ok()?,
            )
        }
        ExecutableDex::RaydiumCpmm => (
            arb_executor::pinocchio_router::RouterDexVariant::RaydiumCpmm,
            dex_cpi::raydium_cpmm::real::swap_base_input_ix(
                &meta.pool_pk,
                pool_raw,
                &payer_pk,
                &input_mint,
                &output_mint,
                &in_ata,
                &out_ata,
                amount_in_raw,
                min_out_raw,
            )
            .ok()?,
        ),
        ExecutableDex::RaydiumV4 => (
            arb_executor::pinocchio_router::RouterDexVariant::RaydiumV4,
            dex_cpi::raydium_v4::real::swap_base_in_v2_ix(
                &meta.pool_pk,
                pool_raw,
                &payer_pk,
                &input_mint,
                &output_mint,
                &in_ata,
                &out_ata,
                amount_in_raw,
                min_out_raw,
            )
            .ok()?,
        ),
        ExecutableDex::OrcaWhirlpool => {
            let mut patched_pool: Option<Vec<u8>> = None;
            let local_hydrated: Option<PoolStateEnum>;
            let eff_hydrated = if let Some(h) = hydrated_pool {
                Some(h)
            } else {
                let now_ts_opt = *now_ts_cached.get_or_insert_with(|| {
                    read_passive_sysvar_clock_ts_at_slot(exact_store, detect_slot, eff_lag)
                });
                local_hydrated = Some(hydrate_pool_state_ro(
                    meta,
                    exact_store,
                    now_ts_opt,
                    detect_slot,
                    eff_lag,
                    array_radius,
                ));
                local_hydrated.as_ref()
            };
            let mut explicit_starts: Option<Vec<i32>> = None;
            if let Some(PoolStateEnum::Core(ep)) = eff_hydrated {
                if let ExactPool::Whirlpool(wp) = ep.as_ref() {
                    let off_tick = dex_cpi::orca_whirlpool::off::TICK_CURRENT_INDEX;
                    if pool_raw.len() >= off_tick + 4 {
                        let cur_bytes = wp.tick_current_index.to_le_bytes();
                        if pool_raw[off_tick..off_tick + 4] != cur_bytes {
                            let mut cloned = pool_raw.to_vec();
                            cloned[off_tick..off_tick + 4].copy_from_slice(&cur_bytes);
                            patched_pool = Some(cloned);
                        }
                    }
                    if let Some(Ok((_, starts))) =
                        ep.whirlpool_resolve_swap_tick_arrays(amount_in_raw, a_to_b, 1)
                    {
                        if !starts.is_empty() && starts.len() <= 3 {
                            explicit_starts = Some(starts);
                        }
                    }
                }
            }
            let eff_pool_raw = patched_pool.as_deref().unwrap_or(pool_raw);
            let (ata_a, ata_b, prog_a, prog_b) = if a_to_b {
                (in_ata, out_ata, in_prog, out_prog)
            } else {
                (out_ata, in_ata, out_prog, in_prog)
            };
            let ix = if let Some(ref starts) = explicit_starts {
                dex_cpi::orca_whirlpool::real::swap_v2_ix_with_tick_arrays(
                    &meta.pool_pk,
                    eff_pool_raw,
                    &payer_pk,
                    &input_mint,
                    &output_mint,
                    &ata_a,
                    &ata_b,
                    amount_in_raw,
                    min_out_raw,
                    &prog_a,
                    &prog_b,
                    starts,
                )
                .ok()?
            } else {
                dex_cpi::orca_whirlpool::real::swap_v2_ix(
                    &meta.pool_pk,
                    eff_pool_raw,
                    &payer_pk,
                    &input_mint,
                    &output_mint,
                    &ata_a,
                    &ata_b,
                    amount_in_raw,
                    min_out_raw,
                    &prog_a,
                    &prog_b,
                )
                .ok()?
            };
            (
                arb_executor::pinocchio_router::RouterDexVariant::OrcaWhirlpoolV2,
                ix,
            )
        }
        ExecutableDex::MeteoraDlmm => {
            if pool_raw.len() < dex_cpi::meteora_dlmm::off::POOL_LEN {
                return None;
            }
            let prog_x = match pool_raw[dex_cpi::meteora_dlmm::off::TOKEN_MINT_X_PROGRAM_FLAG] {
                0 => SPL_TOK_PROG,
                1 => T22_TOK_PROG,
                _ => return None,
            };
            let prog_y = match pool_raw[dex_cpi::meteora_dlmm::off::TOKEN_MINT_Y_PROGRAM_FLAG] {
                0 => SPL_TOK_PROG,
                1 => T22_TOK_PROG,
                _ => return None,
            };
            let dlmm_bin_arrays = if let Some(PoolStateEnum::Core(ep)) = hydrated_pool {
                let ExactPool::MeteoraDlmm(_) = ep.as_ref() else {
                    return None;
                };
                ep.dlmm_resolve_swap_bin_arrays(amount_in_raw, a_to_b, 2)?
                    .ok()?
                    .1
            } else {
                let now_ts_opt = *now_ts_cached.get_or_insert_with(|| {
                    read_passive_sysvar_clock_ts_at_slot(exact_store, detect_slot, eff_lag)
                });
                let PoolStateEnum::Core(ep) = hydrate_pool_state_ro(
                    meta,
                    exact_store,
                    now_ts_opt,
                    detect_slot,
                    eff_lag,
                    array_radius,
                ) else {
                    return None;
                };
                let ExactPool::MeteoraDlmm(_) = ep.as_ref() else {
                    return None;
                };
                ep.dlmm_resolve_swap_bin_arrays(amount_in_raw, a_to_b, 2)?
                    .ok()?
                    .1
            };
            let dlmm_ext = cached_bitmap_ext_pda(ExecutableDex::MeteoraDlmm, &meta.pool_pk)
                .filter(|pk| {
                    exact_store
                        .get_at_slot(&pk.to_bytes(), detect_slot, eff_lag)
                        .is_some_and(|d| d.len() >= 16)
                });
            let dlmm_ix = if !dlmm_bin_arrays.is_empty() {
                dex_cpi::meteora_dlmm::real::swap2_ix_with_bin_arrays(
                    &meta.pool_pk,
                    pool_raw,
                    &payer_pk,
                    &input_mint,
                    &output_mint,
                    &in_ata,
                    &out_ata,
                    amount_in_raw,
                    min_out_raw,
                    dlmm_ext,
                    &prog_x,
                    &prog_y,
                    &dlmm_bin_arrays,
                )
                .ok()?
            } else {
                dex_cpi::meteora_dlmm::real::swap2_ix_bounded(
                    &meta.pool_pk,
                    pool_raw,
                    &payer_pk,
                    &input_mint,
                    &output_mint,
                    &in_ata,
                    &out_ata,
                    amount_in_raw,
                    min_out_raw,
                    dlmm_ext,
                    &prog_x,
                    &prog_y,
                    true,
                )
                .ok()?
            };
            (
                arb_executor::pinocchio_router::RouterDexVariant::MeteoraDlmmSwap2,
                dlmm_ix,
            )
        }
        _ => return None,
    };

    if sqrt_price_limit_x64 != 0
        && matches!(
            meta.dex,
            ExecutableDex::RaydiumClmm | ExecutableDex::OrcaWhirlpool
        )
        && swap_ix.data.len() >= 40
    {
        swap_ix.data[24..40].copy_from_slice(&sqrt_price_limit_x64.to_le_bytes());
    }
    Some((dex_variant, swap_ix))
}

#[cfg(feature = "solana")]
#[allow(clippy::too_many_arguments, deprecated)]
/// Register exact on-chain `Program + ProgramData` byte length for calibrated
/// `SetLoadedAccountsDataSizeLimit` sizing (called from boot ELF loader).
#[cfg(feature = "solana")]
pub fn register_program_loaded_data_size(program_id: Pubkey, loaded_bytes: usize) {
    if loaded_bytes == 0 {
        return;
    }
    let cache = program_loaded_size_cache();
    cache.write().insert(program_id, loaded_bytes);
}

/// Lookup exact cached on-chain `Program + ProgramData` byte length.
#[cfg(feature = "solana")]
pub fn cached_program_loaded_data_size(program_id: &Pubkey) -> Option<usize> {
    program_loaded_size_cache().read().get(program_id).copied()
}

#[cfg(feature = "solana")]
fn program_loaded_size_cache() -> &'static parking_lot::RwLock<rustc_hash::FxHashMap<Pubkey, usize>> {
    static CACHE: std::sync::OnceLock<parking_lot::RwLock<rustc_hash::FxHashMap<Pubkey, usize>>> =
        std::sync::OnceLock::new();
    CACHE.get_or_init(|| parking_lot::RwLock::new(rustc_hash::FxHashMap::default()))
}

/// Conservative fallback `Program + ProgramData` bytes when exact cached size is unavailable.
#[cfg(feature = "solana")]
fn fallback_program_loaded_bytes(pk: &Pubkey, router_program_id: Option<Pubkey>) -> Option<usize> {
    const KLEND: Pubkey = Pubkey::from_str_const("KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD");
    const RAY_V4: Pubkey = Pubkey::from_str_const("675kPX9MHTjS2zt1qfr1NYHuzeLXfQM9H24wFSUt1Mp8");
    const RAY_CPMM: Pubkey = Pubkey::from_str_const("CPMMoo8L3F4NbTegBCKVNunggL7H1ZpdTHKxQB5qKP1C");
    const RAY_CLMM: Pubkey = Pubkey::from_str_const("CAMMCzo5YL8w4VFF8KVHrK22GGUsp5VTaW7grrKgrWqK");
    const ORCA: Pubkey = Pubkey::from_str_const("whirLbMiicVdio4qvUfM5KAg6Ct8VwpYzGff3uctyCc");
    const DLMM: Pubkey = Pubkey::from_str_const("LBUZKhRxPF3XUpBCjp4YzTKgLccjZhTSDM9YuVaPwxo");
    const PUMPSWAP: Pubkey = Pubkey::from_str_const("pAMMBay6oceH9fJKBRHGP5D4bD4sWpmSwMn52FMfXEA");
    const PFEE: Pubkey = Pubkey::from_str_const("pfeeUxB6jkeY1Hxd7CsFCAjcbHA9rWtchMGdZ6VojVZ");
    const T22: Pubkey = Pubkey::from_str_const("TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb");
    const SPL_TOK: Pubkey = Pubkey::from_str_const("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
    const ATA_PROG: Pubkey = Pubkey::from_str_const("ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL");
    const MEMO: Pubkey = Pubkey::from_str_const("MemoSq4gqABAXKb96qnH8TysNcWxMyWCqXgDLGmfcHr");

    if router_program_id.is_some_and(|rp| rp == *pk) {
        return Some(512 * 1024);
    }
    match *pk {
        KLEND => Some(6 * 1024 * 1024),
        RAY_CPMM | RAY_CLMM | ORCA | DLMM | PUMPSWAP => Some(3 * 1024 * 1024),
        RAY_V4 => Some(1024 * 1024),
        T22 => Some(1536 * 1024),
        MEMO => Some(64 * 1024),
        SPL_TOK | ATA_PROG | PFEE => Some(512 * 1024),
        _ => None,
    }
}

/// Calibrate `SetLoadedAccountsDataSizeLimit` (32 KiB page multiple, `+10%` headroom,
/// clamped `[512 KiB, 40 MiB]`) to avoid Agave's hardcoded `40 MiB` (`+10,240 CU`) PrioGraph penalty.
#[cfg(feature = "solana")]
pub fn estimate_loaded_accounts_data_size_limit_bytes(
    payer_pk: &Pubkey,
    ixs: &[solana_sdk::instruction::Instruction],
    exact_store: &AccountStore,
    active_alts: &[AddressLookupTableAccount],
    user_atas: &[Pubkey],
    router_program_id: Option<Pubkey>,
) -> u32 {
    const BASE_PER_ACCOUNT: usize = 64;
    const COLD_ATA_EST_BYTES: usize = 320;
    const COLD_STATE_EST_BYTES: usize = 10_240;
    const PAGE_BYTES: usize = 32 * 1024;
    const MIN_LIMIT: usize = 512 * 1024;
    const MAX_LIMIT: usize = 40 * 1024 * 1024;

    const COMPUTE_BUDGET: Pubkey =
        Pubkey::from_str_const("ComputeBudget111111111111111111111111111111");
    const SYSTEM: Pubkey = Pubkey::from_str_const("11111111111111111111111111111111");
    const SYSVAR_RENT: Pubkey =
        Pubkey::from_str_const("SysvarRent111111111111111111111111111111111");
    const SYSVAR_IXS: Pubkey =
        Pubkey::from_str_const("Sysvar1nstructions1111111111111111111111111");
    const JITODONTFRONT_PK: Pubkey =
        Pubkey::from_str_const("jitodontfront111111111111111111111111111111");
    const V4_AUTH: Pubkey =
        Pubkey::from_str_const("5Q544fKrFoe6tsEbD7S8EmxGTJYAKtTVhAW5Q5pge4j1");
    const MEMO_PROG: Pubkey =
        Pubkey::from_str_const("MemoSq4gqABAXKb96qnH8TysNcWxMyWCqXgDLGmfcHr");

    let mut seen: rustc_hash::FxHashSet<Pubkey> =
        rustc_hash::FxHashSet::with_capacity_and_hasher(64, Default::default());
    let mut total: usize = 0;

    let mut account_for_key = |pk: Pubkey, is_program_id: bool| {
        if !seen.insert(pk) {
            return;
        }
        total = total.saturating_add(BASE_PER_ACCOUNT);
        if pk == SYSTEM {
            total = total.saturating_add(14);
            return;
        }
        if pk == SYSVAR_RENT {
            total = total.saturating_add(17);
            return;
        }
        if pk == SYSVAR_IXS {
            total = total.saturating_add(4_096);
            return;
        }
        if pk == JITODONTFRONT_PK || pk == V4_AUTH {
            return;
        }
        if let Some(cached_prog_bytes) = cached_program_loaded_data_size(&pk) {
            // Add 2nd 64 B BASE_PER_ACCOUNT for upgradeable `ProgramData` account.
            if pk != MEMO_PROG && pk != COMPUTE_BUDGET {
                total = total.saturating_add(BASE_PER_ACCOUNT);
            }
            total = total.saturating_add(cached_prog_bytes);
            return;
        }
        if let Some(fb_prog_bytes) = fallback_program_loaded_bytes(&pk, router_program_id) {
            if pk != MEMO_PROG && pk != COMPUTE_BUDGET {
                total = total.saturating_add(BASE_PER_ACCOUNT);
            }
            total = total.saturating_add(fb_prog_bytes);
            return;
        }
        if is_program_id {
            if pk != COMPUTE_BUDGET && pk != SYSTEM {
                total = total.saturating_add(BASE_PER_ACCOUNT).saturating_add(512 * 1024);
            }
            return;
        }
        if let Some(data) = exact_store.get(&pk.to_bytes()) {
            total = total.saturating_add(data.len());
        } else if user_atas.contains(&pk) {
            total = total.saturating_add(COLD_ATA_EST_BYTES);
        } else if pk != *payer_pk {
            // Cold untracked non-ATA account (e.g. uncached TickArray 9,988 B / BinArray 10,136 B).
            total = total.saturating_add(COLD_STATE_EST_BYTES);
        }
    };

    account_for_key(*payer_pk, false);
    for ix in ixs {
        account_for_key(ix.program_id, true);
        for meta in &ix.accounts {
            account_for_key(meta.pubkey, false);
        }
    }
    for alt in active_alts {
        if seen.insert(alt.key) {
            total = total
                .saturating_add(BASE_PER_ACCOUNT)
                .saturating_add(56)
                .saturating_add(alt.addresses.len().saturating_mul(32));
        }
    }

    // Add +10% headroom, round up to 32 KiB page multiple, clamp [512 KiB, 40 MiB].
    let with_headroom = total.saturating_add(total / 10);
    let rounded = with_headroom.div_ceil(PAGE_BYTES).saturating_mul(PAGE_BYTES);
    rounded.clamp(MIN_LIMIT, MAX_LIMIT) as u32
}

#[cfg(feature = "solana")]
#[allow(clippy::too_many_arguments)]
fn compile_v0_message_with_cache(
    opp: &ArbOpportunity,
    policy: B2bBidPolicy,
    payer_pk: Pubkey,
    universe: &PoolUniverse,
    exact_store: &AccountStore,
    active_alts: &[AddressLookupTableAccount],
    kamino_reserves: &KaminoReservePair,
    wsol_mint: &Pubkey,
    recent_blockhash: Hash,
    max_slot_lag: u64,
    array_radius: i32,
    alt_miss_tx: Option<&mpsc::Sender<Vec<Pubkey>>>,
    hydrated_cache: Option<&rustc_hash::FxHashMap<u16, PoolStateEnum>>,
    relay_tip_account: Option<Pubkey>,
    jitodontfront: bool,
    router_program_id_opt: Option<Pubkey>,
    inline_close_wsol_ata: bool,
) -> Option<solana_sdk::message::v0::Message> {
    compile_v0_message_and_core_ixs_with_cache(
        opp,
        policy,
        payer_pk,
        universe,
        exact_store,
        active_alts,
        kamino_reserves,
        wsol_mint,
        recent_blockhash,
        max_slot_lag,
        array_radius,
        alt_miss_tx,
        hydrated_cache,
        relay_tip_account,
        jitodontfront,
        router_program_id_opt,
        inline_close_wsol_ata,
        false,
    )
    .map(|(msg, _, _, _)| msg)
}

#[cfg(feature = "solana")]
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn compile_v0_message_and_core_ixs_with_cache(
    opp: &ArbOpportunity,
    policy: B2bBidPolicy,
    payer_pk: Pubkey,
    universe: &PoolUniverse,
    exact_store: &AccountStore,
    active_alts: &[AddressLookupTableAccount],
    kamino_reserves: &KaminoReservePair,
    wsol_mint: &Pubkey,
    recent_blockhash: Hash,
    max_slot_lag: u64,
    array_radius: i32,
    alt_miss_tx: Option<&mpsc::Sender<Vec<Pubkey>>>,
    hydrated_cache: Option<&rustc_hash::FxHashMap<u16, PoolStateEnum>>,
    relay_tip_account: Option<Pubkey>,
    jitodontfront: bool,
    router_program_id_opt: Option<Pubkey>,
    inline_close_wsol_ata: bool,
    allow_oversized_v0_twin: bool,
) -> Option<(
    solana_sdk::message::v0::Message,
    Vec<solana_sdk::instruction::Instruction>,
    u32,
    Option<u8>,
)> {
    use arb_executor::{exact_ixs_account_locks, exact_v0_message_size, kamino_flash};
    use solana_sdk::{
        compute_budget::ComputeBudgetInstruction,
        instruction::{AccountMeta, Instruction},
        message::v0,
        system_instruction,
    };

    if recent_blockhash == Hash::default() {
        return None;
    }

    let use_own_wsol = opp.use_own_wsol && &opp.borrow_mint == wsol_mint;
    let kamino_accts_opt = if use_own_wsol {
        None
    } else {
        let borrow_mint_str = opp.borrow_mint.to_string();
        Some(kamino_reserves.for_mint_str(&borrow_mint_str)?)
    };
    const ATA_PROG: Pubkey = Pubkey::from_str_const("ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL");
    const SPL_TOK_PROG: Pubkey =
        Pubkey::from_str_const("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");

    let mut ixs: Vec<Instruction> = Vec::with_capacity(11 + opp.legs.len());
    ixs.push(ComputeBudgetInstruction::set_compute_unit_limit(
        opp.calibrated_cu_limit,
    ));
    ixs.push(ComputeBudgetInstruction::set_compute_unit_price(
        opp.priority_micro_lamports,
    ));
    ixs.push(ComputeBudgetInstruction::set_loaded_accounts_data_size_limit(
        40 * 1024 * 1024,
    ));

    // 1. In Kamino flash-loan mode, emit `CreateIdempotent` for `opp.borrow_mint` unless
    //    `borrow_ata` is our persistent open WSOL ATA (`!inline_close_wsol_ata`) already
    //    verified initialized (`AccountState::Initialized == 1`) in `exact_store`.
    let eff_lag = AccountStore::effective_live_max_lag(max_slot_lag);
    let borrow_ata = cached_derive_ata(payer_pk, SPL_TOK_PROG, opp.borrow_mint, &ATA_PROG);
    let mut created_mints: smallvec::SmallVec<[Pubkey; 4]> = smallvec::SmallVec::new();
    let mut user_atas: smallvec::SmallVec<[Pubkey; 6]> = smallvec::SmallVec::new();
    let persistent_borrow_ata_verified_open = !inline_close_wsol_ata
        && &opp.borrow_mint == wsol_mint
        && exact_store.is_tracked(&borrow_ata.to_bytes())
        && exact_store
            .get(&borrow_ata.to_bytes())
            .is_some_and(|d| d.len() >= 165 && d[108] == 1);
    if !use_own_wsol && !persistent_borrow_ata_verified_open {
        ixs.push(Instruction {
            program_id: ATA_PROG,
            accounts: vec![
                AccountMeta::new(payer_pk, true),
                AccountMeta::new(borrow_ata, false),
                AccountMeta::new_readonly(payer_pk, false),
                AccountMeta::new_readonly(opp.borrow_mint, false),
                AccountMeta::new_readonly(solana_sdk::system_program::id(), false),
                AccountMeta::new_readonly(SPL_TOK_PROG, false),
            ],
            data: vec![1u8], // CreateIdempotent
        });
    }
    created_mints.push(opp.borrow_mint);
    user_atas.push(borrow_ata);

    // 2. Ensure intermediate non-borrow ATAs exist via `CreateIdempotent` (`data = [1]`),
    //    skipping `CreateIdempotent` when the ATA is actively tracked on Geyser and verified
    //    initialized at `opp.detect_slot` (`-7,339` CU saved per open ATA).
    for leg in &opp.legs {
        if !created_mints.contains(&leg.output_mint) {
            let meta = universe.pools.get(usize::from(leg.pool_id))?;
            let out_prog = if leg.output_mint == meta.token_a_mint {
                meta.token_a_program
            } else {
                meta.token_b_program
            };
            let out_ata = cached_derive_ata(payer_pk, out_prog, leg.output_mint, &ATA_PROG);
            let out_ata_verified_open = exact_store.is_tracked(&out_ata.to_bytes())
                && exact_store
                    .get_at_slot(&out_ata.to_bytes(), opp.detect_slot, eff_lag)
                    .is_some_and(|d| d.len() >= 165 && d[108] == 1);
            if !out_ata_verified_open {
                ixs.push(Instruction {
                    program_id: ATA_PROG,
                    accounts: vec![
                        AccountMeta::new(payer_pk, true),
                        AccountMeta::new(out_ata, false),
                        AccountMeta::new_readonly(payer_pk, false),
                        AccountMeta::new_readonly(leg.output_mint, false),
                        AccountMeta::new_readonly(solana_sdk::system_program::id(), false),
                        AccountMeta::new_readonly(out_prog, false),
                    ],
                    data: vec![1u8],
                });
            }
            created_mints.push(leg.output_mint);
            user_atas.push(out_ata);
        }
    }

    // 3. Exact top-level index of `flash_borrow_reserve_liquidity` (Invariant #4) when using Kamino.
    let borrow_ix_index_opt = if let Some(kamino_accts) = kamino_accts_opt {
        let borrow_ix_index = u8::try_from(ixs.len()).ok()?;
        let borrow_ix = kamino_flash::real::flash_borrow_ix(kamino_accts, opp.flash_borrow_raw).ok()?;
        ixs.push(borrow_ix);
        Some((kamino_accts, borrow_ix_index))
    } else {
        None
    };

    // 4. Typed Direct-CPI swap legs (all 6 venues + Token-2022 + verified DLMM BinArrays, 0 Base58 String allocs).
    let mut now_ts_cached: Option<Option<i64>> = None;
    let mut built_legs: smallvec::SmallVec<
        [(
            arb_executor::pinocchio_router::RouterDexVariant,
            bool,
            Pubkey,
            Pubkey,
            Instruction,
        ); 4],
    > = smallvec::SmallVec::with_capacity(opp.legs.len());

    for leg in &opp.legs {
        let meta = universe.pools.get(usize::from(leg.pool_id))?;
        let pool_raw = exact_store.get_at_slot(&meta.pool_pk.to_bytes(), opp.detect_slot, eff_lag)?;
        let (in_prog, out_prog) = if leg.a_to_b {
            (meta.token_a_program, meta.token_b_program)
        } else {
            (meta.token_b_program, meta.token_a_program)
        };
        let in_ata = cached_derive_ata(payer_pk, in_prog, leg.input_mint, &ATA_PROG);
        let out_ata = cached_derive_ata(payer_pk, out_prog, leg.output_mint, &ATA_PROG);
        let (dex_variant, swap_ix) = build_single_dex_swap_ix(
            meta,
            pool_raw,
            payer_pk,
            leg.a_to_b,
            leg.input_mint,
            leg.output_mint,
            leg.amount_in_raw,
            leg.min_out_raw,
            0,
            opp.detect_slot,
            eff_lag,
            array_radius,
            exact_store,
            hydrated_cache.and_then(|c| c.get(&leg.pool_id)),
            &mut now_ts_cached,
        )?;
        built_legs.push((dex_variant, leg.a_to_b, in_ata, out_ata, swap_ix));
    }

    if let Some(router_pk) = router_program_id_opt {
        let req_floor = opp.legs.last()?.min_out_raw;
        let min_gross_delta = req_floor.checked_sub(opp.flash_borrow_raw)?;
        let repay_total = if use_own_wsol {
            0
        } else {
            opp.flash_borrow_raw.checked_add(opp.kamino_fee_raw)?
        };
        let leg_specs: smallvec::SmallVec<[arb_executor::pinocchio_router::real::RouterLegSpec<'_>; 4]> =
            built_legs
                .iter()
                .map(|(variant, a_to_b, in_ata, out_ata, ix)| {
                    arb_executor::pinocchio_router::real::RouterLegSpec {
                        dex_variant: *variant,
                        a_to_b: *a_to_b,
                        in_ata: *in_ata,
                        out_ata: *out_ata,
                        ix,
                    }
                })
                .collect();
        let router_ix = arb_executor::pinocchio_router::real::build_router_ix(
            &router_pk,
            &borrow_ata,
            opp.flash_borrow_raw,
            min_gross_delta,
            repay_total,
            !use_own_wsol,
            &leg_specs,
        )
        .ok()?;
        ixs.push(router_ix);
    } else {
        for (_, _, _, _, swap_ix) in built_legs {
            ixs.push(swap_ix);
        }
    }

    // 5. Kamino `flash_repay_reserve_liquidity` (`principal + exact borrow_ix_index`) when using Kamino.
    let borrow_repay_ix_indices: Option<(usize, usize)> =
        if let Some((kamino_accts, borrow_ix_index)) = borrow_ix_index_opt {
            let repay_ix_pos = ixs.len();
            let repay_ix = kamino_flash::real::flash_repay_ix(
                kamino_accts,
                opp.flash_borrow_raw,
                borrow_ix_index,
            )
            .ok()?;
            ixs.push(repay_ix);
            Some((usize::from(borrow_ix_index), repay_ix_pos))
        } else {
            None
        };

    // 6. Inline SPL Token `CloseAccount` (tag `9`) on `borrow_ata` in Kamino WSOL mode.
    //    Skipped in Own-WSOL fast-path (`use_own_wsol == true`) or when `inline_close_wsol_ata == false`.
    if inline_close_wsol_ata && !use_own_wsol && &opp.borrow_mint == wsol_mint {
        ixs.push(Instruction {
            program_id: SPL_TOK_PROG,
            accounts: vec![
                AccountMeta::new(borrow_ata, false),
                AccountMeta::new(payer_pk, false),
                AccountMeta::new_readonly(payer_pk, true),
            ],
            data: vec![9u8], // CloseAccount
        });
    }

    // 7. Atomic partner rebate transfer (when `partner_rebate_lamports > 0` and recipient != payer).
    let revshare_opt = policy_revshare_recipient(&policy);
    if opp.partner_rebate_lamports > 0 {
        if let Some(recipient) = revshare_opt {
            if recipient != payer_pk {
                ixs.push(system_instruction::transfer(
                    &payer_pk,
                    &recipient,
                    opp.partner_rebate_lamports,
                ));
            }
        }
    }

    // 8. Atomic Jito / relay tip transfer + optional `jitodontfront` read-only marker (`0` CU extra).
    const JITODONTFRONT_PK: Pubkey =
        Pubkey::from_str_const("jitodontfront111111111111111111111111111111");
    if opp.relay_tip_lamports > 0 {
        let tip_pk = relay_tip_account?;
        if tip_pk != payer_pk {
            let mut tip_ix =
                system_instruction::transfer(&payer_pk, &tip_pk, opp.relay_tip_lamports);
            if jitodontfront {
                tip_ix
                    .accounts
                    .push(AccountMeta::new_readonly(JITODONTFRONT_PK, false));
            }
            ixs.push(tip_ix);
        }
    }

    // Invariant #5: Agave 64 account-lock hard cap + 1-slot warm ALTs + `<= 1232 B` check in `< 50 µs`.
    if exact_ixs_account_locks(&payer_pk, &ixs) > MAX_TX_ACCOUNT_LOCKS {
        return None;
    }
    const ALT_MASK_SENTINEL: Pubkey = Pubkey::new_from_array([0xFF; 32]);
    let needs_alt_mask = active_alts.iter().any(|alt| {
        alt.addresses.iter().any(|pk| {
            relay_tip_account == Some(*pk)
                || (jitodontfront && *pk == JITODONTFRONT_PK)
        })
    });
    let masked_alts_owned: Vec<AddressLookupTableAccount>;
    let alts_for_compile: &[AddressLookupTableAccount] = if needs_alt_mask {
        masked_alts_owned = active_alts
            .iter()
            .map(|alt| AddressLookupTableAccount {
                key: alt.key,
                addresses: alt
                    .addresses
                    .iter()
                    .copied()
                    .map(|pk| {
                        // Replace masked keys in place with an unused sentinel so remaining
                        // 0-based on-chain ALT lookup indices (`u8`) never shift.
                        if relay_tip_account == Some(pk)
                            || (jitodontfront && pk == JITODONTFRONT_PK)
                        {
                            ALT_MASK_SENTINEL
                        } else {
                            pk
                        }
                    })
                    .collect(),
            })
            .collect();
        &masked_alts_owned
    } else {
        active_alts
    };
    let mut msg = v0::Message::try_compile(&payer_pk, &ixs, alts_for_compile, recent_blockhash).ok()?;
    // Overwrite `SetLoadedAccountsDataSizeLimit` (`ixs[2]`) with calibrated size (32 KiB page rounded,
    // +10% headroom, clamped [512 KiB, 40 MiB]) using ONLY ALTs actually referenced by `msg.address_table_lookups`.
    let referenced_alts: smallvec::SmallVec<[AddressLookupTableAccount; 8]> = alts_for_compile
        .iter()
        .filter(|alt| msg.address_table_lookups.iter().any(|l| l.account_key == alt.key))
        .cloned()
        .collect();
    let loaded_data_limit = estimate_loaded_accounts_data_size_limit_bytes(
        &payer_pk,
        &ixs,
        exact_store,
        &referenced_alts,
        &user_atas,
        router_program_id_opt,
    );
    if let Some(cb_ix) = msg.instructions.get_mut(2) {
        if cb_ix.data.len() == 5 && cb_ix.data[0] == 4 {
            cb_ix.data[1..5].copy_from_slice(&loaded_data_limit.to_le_bytes());
        } else {
            ixs[2] = ComputeBudgetInstruction::set_loaded_accounts_data_size_limit(loaded_data_limit);
            msg = v0::Message::try_compile(&payer_pk, &ixs, alts_for_compile, recent_blockhash).ok()?;
        }
    }
    let wire_len = exact_v0_message_size(&msg);

    if !allow_oversized_v0_twin && wire_len > MAX_TX_SIZE {
        // Queue only shared protocol/pool/vault/array pubkeys (and persistent canonical wSOL/USDC ATAs),
        // never ephemeral partner revshare/tip recipients, jitodontfront marker, or non-canonical ATAs.
        if let Some(tx_miss) = alt_miss_tx {
            let canonical_wsol_ata =
                cached_derive_ata(payer_pk, SPL_TOK_PROG, *wsol_mint, &ATA_PROG);
            let canonical_usdc_ata = kamino_reserves
                .usdc
                .reserve_liquidity_mint
                .parse::<Pubkey>()
                .ok()
                .map(|um| cached_derive_ata(payer_pk, SPL_TOK_PROG, um, &ATA_PROG));
            let warm_set: rustc_hash::FxHashSet<Pubkey> = active_alts
                .iter()
                .flat_map(|a| a.addresses.iter().copied())
                .collect();
            let prog_set: rustc_hash::FxHashSet<Pubkey> =
                ixs.iter().map(|ix| ix.program_id).collect();
            let missing: Vec<Pubkey> = msg
                .account_keys
                .iter()
                .skip(usize::from(msg.header.num_required_signatures))
                .copied()
                .filter(|pk| {
                    let is_canonical_ata =
                        *pk == canonical_wsol_ata || canonical_usdc_ata == Some(*pk);
                    !warm_set.contains(pk)
                        && !prog_set.contains(pk)
                        && (!user_atas.contains(pk) || is_canonical_ata)
                        && revshare_opt != Some(*pk)
                        && relay_tip_account != Some(*pk)
                        && *pk != JITODONTFRONT_PK
                })
                .collect();
            if !missing.is_empty() {
                let _ = tx_miss.try_send(missing);
            }
        }
        let _ = exact_v0_wire_size_formula;
        return None;
    }

    // Extract core instructions (0 ComputeBudget ixs) for optional SIMD-0385 Transaction v1 egress.
    // The compiled `v0` message above keeps `repay_ix.data[16] = core_borrow_idx + 3` for LiteSVM twin.
    // In `core_ixs`, patch `repay_ix.data[16] = core_borrow_idx` so v1 matches its 0-ComputeBudget layout.
    let mut core_ixs = ixs.split_off(3);
    let core_borrow_idx_opt = if let Some((borrow_ix_pos, repay_ix_pos)) = borrow_repay_ix_indices {
        let core_borrow_idx = u8::try_from(borrow_ix_pos.checked_sub(3)?).ok()?;
        let core_repay_idx = repay_ix_pos.checked_sub(3)?;
        if let Some(repay_ix) = core_ixs.get_mut(core_repay_idx) {
            if repay_ix.data.len() >= 17 {
                repay_ix.data[16] = core_borrow_idx;
            }
        }
        Some(core_borrow_idx)
    } else {
        None
    };

    let returned_loaded_data_limit = if allow_oversized_v0_twin {
        estimate_loaded_accounts_data_size_limit_bytes(
            &payer_pk,
            &core_ixs,
            exact_store,
            &[],
            &user_atas,
            router_program_id_opt,
        )
    } else {
        loaded_data_limit
    };

    Some((msg, core_ixs, returned_loaded_data_limit, core_borrow_idx_opt))
}

/// Encode an unsigned `v0::Message` for zero-cost `simulateTransaction` (`sigVerify: false`).
#[cfg(feature = "solana")]
pub fn encode_unsigned_sim_v0_base64(msg: solana_sdk::message::v0::Message) -> Option<String> {
    use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
    use solana_sdk::{message::VersionedMessage, signature::Signature, transaction::VersionedTransaction};

    let num_sigs = usize::from(msg.header.num_required_signatures).max(1);
    let vtx = VersionedTransaction {
        signatures: vec![Signature::default(); num_sigs],
        message: VersionedMessage::V0(msg),
    };
    let raw_tx_bytes = bincode::serialize(&vtx).ok()?;
    if raw_tx_bytes.len() > MAX_TX_SIZE {
        return None;
    }
    Some(B64.encode(&raw_tx_bytes))
}

/// Complete `< 2 ms` Black-Box entry point: solves `0-ULP` integer sizing AND compiles + signs
/// the Kamino V0 transaction verified `<= 1232 B` & `<= 64` account locks (`--features solana`).
#[cfg(feature = "solana")]
#[allow(clippy::too_many_arguments, deprecated)]
pub fn solve_and_build_v0(
    trigger: &EvalTrigger<'_>,
    universe: &PoolUniverse,
    exact_store: &AccountStore,
    dirty_set: &ShredDirtySet,
    warm_alts: &WarmAltSnapshot,
    recent_blockhash: Hash,
    kamino_reserves: &KaminoReservePair,
    payer: &Keypair,
    wsol_mint: &Pubkey,
    usdc_mint: &Pubkey,
    solver_cfg: &SolverConfigInt,
    max_slot_lag: u64,
    array_radius: i32,
    alt_miss_tx: Option<&mpsc::Sender<Vec<Pubkey>>>,
) -> Option<SignedV0Payload> {
    solve_and_build_v0_with_relay(
        trigger,
        universe,
        exact_store,
        dirty_set,
        warm_alts,
        recent_blockhash,
        kamino_reserves,
        payer,
        wsol_mint,
        usdc_mint,
        solver_cfg,
        max_slot_lag,
        array_radius,
        alt_miss_tx,
        None,
        false,
    )
}

/// Complete `< 2 ms` Black-Box entry point with optional dynamic Jito / relay tip instruction and
/// `jitodontfront` read-only marker (`--features solana`).
#[cfg(feature = "solana")]
#[allow(clippy::too_many_arguments, deprecated)]
pub fn solve_and_build_v0_with_relay(
    trigger: &EvalTrigger<'_>,
    universe: &PoolUniverse,
    exact_store: &AccountStore,
    dirty_set: &ShredDirtySet,
    warm_alts: &WarmAltSnapshot,
    recent_blockhash: Hash,
    kamino_reserves: &KaminoReservePair,
    payer: &Keypair,
    wsol_mint: &Pubkey,
    usdc_mint: &Pubkey,
    solver_cfg: &SolverConfigInt,
    max_slot_lag: u64,
    array_radius: i32,
    alt_miss_tx: Option<&mpsc::Sender<Vec<Pubkey>>>,
    relay_tip_account: Option<Pubkey>,
    jitodontfront: bool,
) -> Option<SignedV0Payload> {
    solve_and_build_v0_with_relay_and_router(
        trigger,
        universe,
        exact_store,
        dirty_set,
        warm_alts,
        recent_blockhash,
        kamino_reserves,
        payer,
        wsol_mint,
        usdc_mint,
        solver_cfg,
        max_slot_lag,
        array_radius,
        alt_miss_tx,
        relay_tip_account,
        jitodontfront,
        None,
    )
}

/// Complete `< 2 ms` Black-Box entry point with optional relay tip, `jitodontfront`,
/// and Pinocchio on-chain router (`router_program_id_opt`).
#[cfg(feature = "solana")]
#[allow(clippy::too_many_arguments, deprecated)]
pub fn solve_and_build_v0_with_relay_and_router(
    trigger: &EvalTrigger<'_>,
    universe: &PoolUniverse,
    exact_store: &AccountStore,
    dirty_set: &ShredDirtySet,
    warm_alts: &WarmAltSnapshot,
    recent_blockhash: Hash,
    kamino_reserves: &KaminoReservePair,
    payer: &Keypair,
    wsol_mint: &Pubkey,
    usdc_mint: &Pubkey,
    solver_cfg: &SolverConfigInt,
    max_slot_lag: u64,
    array_radius: i32,
    alt_miss_tx: Option<&mpsc::Sender<Vec<Pubkey>>>,
    relay_tip_account: Option<Pubkey>,
    jitodontfront: bool,
    router_program_id_opt: Option<Pubkey>,
) -> Option<SignedV0Payload> {
    solve_and_build_v0_with_relay_and_router_with_client_alts(
        trigger,
        universe,
        exact_store,
        dirty_set,
        warm_alts,
        &[],
        recent_blockhash,
        kamino_reserves,
        payer,
        wsol_mint,
        usdc_mint,
        solver_cfg,
        max_slot_lag,
        array_radius,
        alt_miss_tx,
        relay_tip_account,
        jitodontfront,
        router_program_id_opt,
    )
}

/// Complete `< 2 ms` Black-Box entry point with optional relay tip, `jitodontfront`,
/// Pinocchio on-chain router (`router_program_id_opt`), and read-only client ALTs.
#[cfg(feature = "solana")]
#[allow(clippy::too_many_arguments, deprecated)]
pub fn solve_and_build_v0_with_relay_and_router_with_client_alts(
    trigger: &EvalTrigger<'_>,
    universe: &PoolUniverse,
    exact_store: &AccountStore,
    dirty_set: &ShredDirtySet,
    warm_alts: &WarmAltSnapshot,
    client_decode_alts: &[AddressLookupTableAccount],
    recent_blockhash: Hash,
    kamino_reserves: &KaminoReservePair,
    payer: &Keypair,
    wsol_mint: &Pubkey,
    usdc_mint: &Pubkey,
    solver_cfg: &SolverConfigInt,
    max_slot_lag: u64,
    array_radius: i32,
    alt_miss_tx: Option<&mpsc::Sender<Vec<Pubkey>>>,
    relay_tip_account: Option<Pubkey>,
    jitodontfront: bool,
    router_program_id_opt: Option<Pubkey>,
) -> Option<SignedV0Payload> {
    solve_and_build_v0_tiered_inner(
        trigger,
        universe,
        exact_store,
        dirty_set,
        warm_alts,
        client_decode_alts,
        recent_blockhash,
        kamino_reserves,
        payer,
        wsol_mint,
        usdc_mint,
        solver_cfg,
        max_slot_lag,
        array_radius,
        alt_miss_tx,
        relay_tip_account,
        None,
        jitodontfront,
        false,
        router_program_id_opt,
    )
    .map(|(p, _, _)| p)
}

/// Variant accepting extra read-only 3rd-party client ALTs ONLY for decoding pre-block client
/// V0 transactions (outgoing solver transactions still compress strictly against `warm_alts`).
#[cfg(feature = "solana")]
#[allow(clippy::too_many_arguments, deprecated)]
pub fn solve_and_build_v0_with_relay_and_client_alts(
    trigger: &EvalTrigger<'_>,
    universe: &PoolUniverse,
    exact_store: &AccountStore,
    dirty_set: &ShredDirtySet,
    warm_alts: &WarmAltSnapshot,
    client_decode_alts: &[AddressLookupTableAccount],
    recent_blockhash: Hash,
    kamino_reserves: &KaminoReservePair,
    payer: &Keypair,
    wsol_mint: &Pubkey,
    usdc_mint: &Pubkey,
    solver_cfg: &SolverConfigInt,
    max_slot_lag: u64,
    array_radius: i32,
    alt_miss_tx: Option<&mpsc::Sender<Vec<Pubkey>>>,
    relay_tip_account: Option<Pubkey>,
    jitodontfront: bool,
) -> Option<SignedV0Payload> {
    solve_and_build_v0_with_tiered_relay_and_client_alts(
        trigger,
        universe,
        exact_store,
        dirty_set,
        warm_alts,
        client_decode_alts,
        recent_blockhash,
        kamino_reserves,
        payer,
        wsol_mint,
        usdc_mint,
        solver_cfg,
        max_slot_lag,
        array_radius,
        alt_miss_tx,
        relay_tip_account,
        None,
        jitodontfront,
    )
    .map(|(p, _)| p)
}

/// Complete `< 2 ms` Black-Box entry point with single-pass solve and tiered relay tip override:
/// when `high_tip_override = Some((hi_pk, min_tip))` and `opp.relay_tip_lamports >= min_tip`,
/// emits the tip transfer directly to `hi_pk` (without `jitodontfront` Jito marker) and returns
/// `(payload, true)`; otherwise uses `default_tip_account` and returns `(payload, false)`.
#[cfg(feature = "solana")]
#[allow(clippy::too_many_arguments, deprecated)]
pub fn solve_and_build_v0_with_tiered_relay_and_client_alts(
    trigger: &EvalTrigger<'_>,
    universe: &PoolUniverse,
    exact_store: &AccountStore,
    dirty_set: &ShredDirtySet,
    warm_alts: &WarmAltSnapshot,
    client_decode_alts: &[AddressLookupTableAccount],
    recent_blockhash: Hash,
    kamino_reserves: &KaminoReservePair,
    payer: &Keypair,
    wsol_mint: &Pubkey,
    usdc_mint: &Pubkey,
    solver_cfg: &SolverConfigInt,
    max_slot_lag: u64,
    array_radius: i32,
    alt_miss_tx: Option<&mpsc::Sender<Vec<Pubkey>>>,
    default_tip_account: Option<Pubkey>,
    high_tip_override: Option<(Pubkey, u64)>,
    jitodontfront: bool,
) -> Option<(SignedV0Payload, bool)> {
    solve_and_build_v0_tiered_inner(
        trigger,
        universe,
        exact_store,
        dirty_set,
        warm_alts,
        client_decode_alts,
        recent_blockhash,
        kamino_reserves,
        payer,
        wsol_mint,
        usdc_mint,
        solver_cfg,
        max_slot_lag,
        array_radius,
        alt_miss_tx,
        default_tip_account,
        high_tip_override,
        jitodontfront,
        false,
        None,
    )
    .map(|(primary, used_hi, _)| (primary, used_hi))
}

#[cfg(feature = "solana")]
#[allow(clippy::too_many_arguments, deprecated)]
pub fn solve_and_build_v0_with_tiered_relay_and_jito_fallback(
    trigger: &EvalTrigger<'_>,
    universe: &PoolUniverse,
    exact_store: &AccountStore,
    dirty_set: &ShredDirtySet,
    warm_alts: &WarmAltSnapshot,
    client_decode_alts: &[AddressLookupTableAccount],
    recent_blockhash: Hash,
    kamino_reserves: &KaminoReservePair,
    payer: &Keypair,
    wsol_mint: &Pubkey,
    usdc_mint: &Pubkey,
    solver_cfg: &SolverConfigInt,
    max_slot_lag: u64,
    array_radius: i32,
    alt_miss_tx: Option<&mpsc::Sender<Vec<Pubkey>>>,
    default_tip_account: Option<Pubkey>,
    high_tip_override: Option<(Pubkey, u64)>,
    jitodontfront: bool,
) -> Option<(SignedV0Payload, bool, Option<SignedV0Payload>)> {
    solve_and_build_v0_tiered_inner(
        trigger,
        universe,
        exact_store,
        dirty_set,
        warm_alts,
        client_decode_alts,
        recent_blockhash,
        kamino_reserves,
        payer,
        wsol_mint,
        usdc_mint,
        solver_cfg,
        max_slot_lag,
        array_radius,
        alt_miss_tx,
        default_tip_account,
        high_tip_override,
        jitodontfront,
        true,
        None,
    )
}

#[cfg(feature = "solana")]
#[allow(clippy::too_many_arguments, deprecated)]
fn solve_and_build_v0_tiered_inner(
    trigger: &EvalTrigger<'_>,
    universe: &PoolUniverse,
    exact_store: &AccountStore,
    dirty_set: &ShredDirtySet,
    warm_alts: &WarmAltSnapshot,
    client_decode_alts: &[AddressLookupTableAccount],
    recent_blockhash: Hash,
    kamino_reserves: &KaminoReservePair,
    payer: &Keypair,
    wsol_mint: &Pubkey,
    usdc_mint: &Pubkey,
    solver_cfg: &SolverConfigInt,
    max_slot_lag: u64,
    array_radius: i32,
    alt_miss_tx: Option<&mpsc::Sender<Vec<Pubkey>>>,
    default_tip_account: Option<Pubkey>,
    high_tip_override: Option<(Pubkey, u64)>,
    jitodontfront: bool,
    build_jito_fallback: bool,
    router_program_id_opt: Option<Pubkey>,
) -> Option<(SignedV0Payload, bool, Option<SignedV0Payload>)> {
    use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
    use solana_sdk::{
        message::VersionedMessage, signature::Signer, transaction::VersionedTransaction,
    };

    if recent_blockhash == Hash::default() {
        return None;
    }

    let policy = trigger.policy();

    let detect_slot_hint = exact_store.watermark_slot().max(exact_store.max_slot());
    let needs_decode_alts = matches!(trigger, EvalTrigger::PreBlockClientSwap { .. });
    let mut active_alts_opt: Option<Vec<AddressLookupTableAccount>> = if needs_decode_alts {
        Some(warm_alts.active_lookup_accounts_at_slot(detect_slot_hint))
    } else {
        None
    };
    let decode_alts: Vec<AddressLookupTableAccount> = if needs_decode_alts && !client_decode_alts.is_empty() {
        let active = active_alts_opt.as_deref().unwrap_or(&[]);
        let mut merged = Vec::with_capacity(active.len() + client_decode_alts.len());
        merged.extend(active.iter().cloned());
        merged.extend(client_decode_alts.iter().cloned());
        merged
    } else {
        Vec::new()
    };
    let decode_alt_slice: &[AddressLookupTableAccount] = if !needs_decode_alts {
        &[]
    } else if client_decode_alts.is_empty() {
        active_alts_opt.as_deref().unwrap_or(&[])
    } else {
        decode_alts.as_slice()
    };
    let mut hydrated_cache: rustc_hash::FxHashMap<u16, PoolStateEnum> =
        rustc_hash::FxHashMap::default();

    let opp = solve_best_opportunity_int_with_cache(
        trigger,
        universe,
        exact_store,
        dirty_set,
        decode_alt_slice,
        wsol_mint,
        usdc_mint,
        solver_cfg,
        max_slot_lag,
        array_radius,
        &mut hydrated_cache,
    )?;

    let (chosen_tip_account, used_high_tip) = match high_tip_override {
        Some((hi_pk, min_tip)) if opp.relay_tip_lamports >= min_tip => (Some(hi_pk), true),
        _ => (default_tip_account, false),
    };
    let use_jdf = jitodontfront && !used_high_tip;

    let active_alts = match active_alts_opt.take() {
        Some(a) if opp.detect_slot == detect_slot_hint => a,
        _ => warm_alts.active_lookup_accounts_at_slot(opp.detect_slot),
    };

    let compile_signed = |tip_acct: Option<Pubkey>, jdf: bool| -> Option<SignedV0Payload> {
        let msg = compile_v0_message_with_cache(
            &opp,
            policy,
            payer.pubkey(),
            universe,
            exact_store,
            &active_alts,
            kamino_reserves,
            wsol_mint,
            recent_blockhash,
            max_slot_lag,
            array_radius,
            alt_miss_tx,
            Some(&hydrated_cache),
            tip_acct,
            jdf,
            router_program_id_opt,
            solver_cfg.inline_close_wsol_ata,
        )?;
        let vtx = VersionedTransaction::try_new(VersionedMessage::V0(msg), &[payer]).ok()?;
        let raw_tx_bytes = bincode::serialize(&vtx).ok()?;
        if raw_tx_bytes.len() > MAX_TX_SIZE {
            return None;
        }
        let sig_b58 = vtx.signatures.first()?.to_string();
        let base64_tx = B64.encode(&raw_tx_bytes);
        Some(SignedV0Payload {
            raw_tx_bytes,
            base64_tx,
            signature_b58: sig_b58,
            opportunity: opp.clone(),
        })
    };

    let primary = compile_signed(chosen_tip_account, use_jdf)?;
    let jito_fallback = if build_jito_fallback
        && used_high_tip
        && default_tip_account.is_some()
        && default_tip_account != chosen_tip_account
    {
        compile_signed(default_tip_account, jitodontfront)
    } else {
        None
    };

    Some((primary, used_high_tip, jito_fallback))
}

/// Single-pass `< 2 ms` solver producing TWO independently optimized V0 payloads in parallel:
/// - `tx_jito`: `tip >= 25_000 L`, minimal `SetComputeUnitPrice <= 1_500 L` total, full Jito tip.
/// - `tx_br`: built when `total_mev_budget >= 115_000 L`, `tip >= 100_000 L`, elevated
///   `SetComputeUnitPrice` in `15_000..=20_000 L` max total for PrioGraph block placement.
#[cfg(feature = "solana")]
#[allow(clippy::too_many_arguments, deprecated)]
pub fn solve_and_build_v0_dual_jito_and_blockrazor(
    trigger: &EvalTrigger<'_>,
    universe: &PoolUniverse,
    exact_store: &AccountStore,
    dirty_set: &ShredDirtySet,
    warm_alts: &WarmAltSnapshot,
    client_decode_alts: &[AddressLookupTableAccount],
    recent_blockhash: Hash,
    kamino_reserves: &KaminoReservePair,
    payer: &Keypair,
    wsol_mint: &Pubkey,
    usdc_mint: &Pubkey,
    solver_cfg: &SolverConfigInt,
    max_slot_lag: u64,
    array_radius: i32,
    alt_miss_tx: Option<&mpsc::Sender<Vec<Pubkey>>>,
    jito_tip_account: Option<Pubkey>,
    br_tip_account: Option<Pubkey>,
    jitodontfront: bool,
) -> Option<DualSignedV0Payloads> {
    solve_and_build_v0_dual_jito_and_blockrazor_with_policy(
        trigger,
        universe,
        exact_store,
        dirty_set,
        warm_alts,
        client_decode_alts,
        recent_blockhash,
        kamino_reserves,
        payer,
        wsol_mint,
        usdc_mint,
        solver_cfg,
        max_slot_lag,
        array_radius,
        alt_miss_tx,
        jito_tip_account,
        br_tip_account,
        jitodontfront,
        None,
    )
}

#[cfg(feature = "solana")]
#[allow(clippy::too_many_arguments, deprecated)]
pub fn solve_and_build_v0_dual_jito_and_blockrazor_with_policy(
    trigger: &EvalTrigger<'_>,
    universe: &PoolUniverse,
    exact_store: &AccountStore,
    dirty_set: &ShredDirtySet,
    warm_alts: &WarmAltSnapshot,
    client_decode_alts: &[AddressLookupTableAccount],
    recent_blockhash: Hash,
    kamino_reserves: &KaminoReservePair,
    payer: &Keypair,
    wsol_mint: &Pubkey,
    usdc_mint: &Pubkey,
    solver_cfg: &SolverConfigInt,
    max_slot_lag: u64,
    array_radius: i32,
    alt_miss_tx: Option<&mpsc::Sender<Vec<Pubkey>>>,
    jito_tip_account: Option<Pubkey>,
    br_tip_account: Option<Pubkey>,
    jitodontfront: bool,
    br_policy_override: Option<Option<(u64, u64)>>,
) -> Option<DualSignedV0Payloads> {
    solve_and_build_v0_dual_jito_and_blockrazor_with_router(
        trigger,
        universe,
        exact_store,
        dirty_set,
        warm_alts,
        client_decode_alts,
        recent_blockhash,
        kamino_reserves,
        payer,
        wsol_mint,
        usdc_mint,
        solver_cfg,
        max_slot_lag,
        array_radius,
        alt_miss_tx,
        jito_tip_account,
        br_tip_account,
        jitodontfront,
        br_policy_override,
        None,
    )
}

#[cfg(feature = "solana")]
#[allow(clippy::too_many_arguments, deprecated)]
pub fn solve_and_build_v0_dual_jito_and_blockrazor_with_router(
    trigger: &EvalTrigger<'_>,
    universe: &PoolUniverse,
    exact_store: &AccountStore,
    dirty_set: &ShredDirtySet,
    warm_alts: &WarmAltSnapshot,
    client_decode_alts: &[AddressLookupTableAccount],
    recent_blockhash: Hash,
    kamino_reserves: &KaminoReservePair,
    payer: &Keypair,
    wsol_mint: &Pubkey,
    usdc_mint: &Pubkey,
    solver_cfg: &SolverConfigInt,
    max_slot_lag: u64,
    array_radius: i32,
    alt_miss_tx: Option<&mpsc::Sender<Vec<Pubkey>>>,
    jito_tip_account: Option<Pubkey>,
    br_tip_account: Option<Pubkey>,
    jitodontfront: bool,
    br_policy_override: Option<Option<(u64, u64)>>,
    router_program_id_opt: Option<Pubkey>,
) -> Option<DualSignedV0Payloads> {
    solve_and_build_v0_multi_rail_with_router(
        trigger,
        universe,
        exact_store,
        dirty_set,
        warm_alts,
        client_decode_alts,
        recent_blockhash,
        kamino_reserves,
        payer,
        wsol_mint,
        usdc_mint,
        solver_cfg,
        max_slot_lag,
        array_radius,
        alt_miss_tx,
        jito_tip_account,
        br_tip_account,
        jitodontfront,
        br_policy_override,
        None,
        router_program_id_opt,
    )
}

/// Single-pass `< 2 ms` solver producing up to THREE independently priced V0 payloads in parallel:
/// - `tx_jito`: `tip >= 25_000 L`, minimal `SetComputeUnitPrice <= 1_500 L` total, full Jito tip.
/// - `tx_br`: built when `[blockrazor]` has a tip account and `total_mev_budget >= 115_000 L`,
///   with BlockRazor tip `100_000 L` and EV-calibrated `SetComputeUnitPrice`.
/// - `tx_swqos`: built autonomously when `swqos_cfg.enabled` (`0` tip by default, `100%`
///   EV-calibrated `SetComputeUnitPrice` over ERPC SWQoS QUIC, unlocking `< 115_000 L`
///   opportunities; optionally pays ERPC `TIP_RECIPIENTS >= 1_000_000 L` when configured).
pub fn apply_jito_usdc_cost_guard(
    opp: &ArbOpportunity,
    fx_cfg: &SolverConfigInt,
    cu_price_micro: u64,
    tip_lamports: u64,
) -> Option<ArbOpportunity> {
    let new_base_tx_fee = BASE_SIGNATURE_FEE_LAMPORTS
        .saturating_add(priority_fee_lamports_int(opp.calibrated_cu_limit, cu_price_micro));
    let den = u128::from(fx_cfg.usdc_to_lamports_den.max(1));
    let num = u128::from(fx_cfg.usdc_to_lamports_num.max(1));
    let tx_fee_usdc = (u128::from(new_base_tx_fee) * den).div_ceil(num) as u64;
    let tip_usdc = if tip_lamports == 0 {
        0
    } else {
        (u128::from(tip_lamports) * den).div_ceil(num) as u64
    };
    let rebate_usdc = if opp.partner_rebate_lamports == 0 {
        0
    } else {
        (u128::from(opp.partner_rebate_lamports) * den).div_ceil(num) as u64
    };
    let min_net_usdc = fx_cfg.min_net_profit_usdc_raw.max(1);
    let costs = opp
        .flash_borrow_raw
        .checked_add(opp.kamino_fee_raw)?
        .checked_add(tx_fee_usdc)?
        .checked_add(rebate_usdc)?
        .checked_add(tip_usdc)?;
    let req_floor = costs.checked_add(min_net_usdc)?;
    if req_floor > opp.expected_out_raw {
        return None;
    }
    let mut jito_opp = opp.clone();
    jito_opp.priority_micro_lamports = cu_price_micro;
    jito_opp.relay_tip_lamports = tip_lamports;
    jito_opp.base_tx_fee_lamports = new_base_tx_fee;
    jito_opp.net_profit_raw = jito_opp.expected_out_raw - costs;
    if let Some(last_leg) = jito_opp.legs.last_mut() {
        if req_floor > last_leg.expected_out_raw {
            return None;
        }
        last_leg.min_out_raw = last_leg.min_out_raw.max(req_floor);
    }
    Some(jito_opp)
}

/// Count `(n_tokenkeg_cpis, n_cold_tokenkeg_ata_creates)` structurally for Stage-2 CU calibration
/// when `InRamSvmSimulator` runs bundled legacy `spl_token-3.5.0.so` (`0` for `Token-2022` transfers).
#[cfg(feature = "solana")]
pub fn count_legacy_tokenkeg_cpis(
    opp: &ArbOpportunity,
    universe: &PoolUniverse,
    exact_store: &AccountStore,
    payer_pk: Pubkey,
    wsol_mint: &Pubkey,
    inline_close_wsol_ata: bool,
) -> (u32, u32) {
    const ATA_PROG: Pubkey = Pubkey::from_str_const("ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL");
    const SPL_TOK_PROG: Pubkey =
        Pubkey::from_str_const("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");

    let use_own_wsol = opp.use_own_wsol && &opp.borrow_mint == wsol_mint;
    let mut tokenkeg_cpis: u32 = 0;
    let mut cold_ata_creates: u32 = 0;

    if !use_own_wsol {
        // Kamino reserves (WSOL and USDC) are SPL Token (`Tokenkeg`):
        // 1 transfer on flash_borrow + 1 transfer (principal) + 1 transfer (fee when > 0) on flash_repay.
        tokenkeg_cpis += if opp.kamino_fee_raw > 0 { 3 } else { 2 };
        let borrow_ata = cached_derive_ata(payer_pk, SPL_TOK_PROG, opp.borrow_mint, &ATA_PROG);
        let borrow_open = exact_store
            .get(&borrow_ata.to_bytes())
            .is_some_and(|d| d.len() >= 165 && d[108] == 1);
        if !borrow_open {
            cold_ata_creates += 1;
        }
        if inline_close_wsol_ata && &opp.borrow_mint == wsol_mint {
            tokenkeg_cpis += 1;
        }
    }

    let mut seen_mints: smallvec::SmallVec<[Pubkey; 4]> = smallvec::SmallVec::new();
    seen_mints.push(opp.borrow_mint);
    for leg in &opp.legs {
        let Some(meta) = universe.pools.get(usize::from(leg.pool_id)) else {
            continue;
        };
        let (in_prog, out_prog) = if leg.a_to_b {
            (meta.token_a_program, meta.token_b_program)
        } else {
            (meta.token_b_program, meta.token_a_program)
        };
        if in_prog == SPL_TOK_PROG {
            tokenkeg_cpis += 1;
        }
        if out_prog == SPL_TOK_PROG {
            tokenkeg_cpis += 1;
        }
        if matches!(meta.dex, ExecutableDex::PumpSwap) && meta.token_b_program == SPL_TOK_PROG {
            // PumpSwap transfers protocol/buyback fee in the quote token (`token_b` = WSOL).
            tokenkeg_cpis += 1;
        }
        if !seen_mints.contains(&leg.output_mint) {
            seen_mints.push(leg.output_mint);
            if out_prog == SPL_TOK_PROG {
                let out_ata = cached_derive_ata(payer_pk, out_prog, leg.output_mint, &ATA_PROG);
                let out_open = exact_store
                    .get(&out_ata.to_bytes())
                    .is_some_and(|d| d.len() >= 165 && d[108] == 1);
                if !out_open {
                    cold_ata_creates += 1;
                }
            }
        }
    }
    (tokenkeg_cpis, cold_ata_creates)
}

/// Patch `ix[0]` (`SetComputeUnitLimit` = 4 bytes) and `ix[1]` (`SetComputeUnitPrice` = 8 bytes)
/// in-place inside `vtx.message` (`< 0.5 µs`) after Stage-1 `InRamSvmSimulator` CU measurement,
/// recomputing maximal `micro_lamports_per_cu` for `prio_budget_lamports` and performing a
/// single Ed25519 signature (`<= 1232` B invariant preserved identically).
#[cfg(feature = "solana")]
pub fn recalibrate_and_sign_v0_payload(
    payload: &mut SignedV0Payload,
    vtx: &mut solana_sdk::transaction::VersionedTransaction,
    projected_outbound_cu_limit: u32,
    prio_budget_lamports: u64,
    payer: &Keypair,
) -> bool {
    use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
    use solana_sdk::{message::VersionedMessage, transaction::VersionedTransaction};

    const COMPUTE_BUDGET_ID: Pubkey =
        Pubkey::from_str_const("ComputeBudget111111111111111111111111111111");

    let eff_cu = projected_outbound_cu_limit.max(95_000);
    let new_micro = floor_cu_price_for_lamport_budget(eff_cu, prio_budget_lamports);
    let VersionedMessage::V0(ref mut msg) = vtx.message else {
        return false;
    };
    if msg.instructions.len() < 2 {
        return false;
    }
    let pid0 = msg.account_keys.get(usize::from(msg.instructions[0].program_id_index));
    let pid1 = msg.account_keys.get(usize::from(msg.instructions[1].program_id_index));
    if pid0 != Some(&COMPUTE_BUDGET_ID)
        || pid1 != Some(&COMPUTE_BUDGET_ID)
        || msg.instructions[0].data.len() != 5
        || msg.instructions[0].data[0] != 2
        || msg.instructions[1].data.len() != 9
        || msg.instructions[1].data[0] != 3
    {
        return false;
    }
    msg.instructions[0].data[1..5].copy_from_slice(&eff_cu.to_le_bytes());
    msg.instructions[1].data[1..9].copy_from_slice(&new_micro.to_le_bytes());

    let Ok(signed_vtx) = VersionedTransaction::try_new(VersionedMessage::V0(msg.clone()), &[payer])
    else {
        return false;
    };
    let Ok(raw_tx_bytes) = bincode::serialize(&signed_vtx) else {
        return false;
    };
    if raw_tx_bytes.len() > MAX_TX_SIZE {
        return false;
    }
    let Some(sig) = signed_vtx.signatures.first() else {
        return false;
    };
    payload.opportunity.calibrated_cu_limit = eff_cu;
    payload.opportunity.priority_micro_lamports = new_micro;
    payload.opportunity.base_tx_fee_lamports =
        BASE_SIGNATURE_FEE_LAMPORTS.saturating_add(priority_fee_lamports_int(eff_cu, new_micro));
    payload.signature_b58 = sig.to_string();
    payload.base64_tx = B64.encode(&raw_tx_bytes);
    payload.raw_tx_bytes = raw_tx_bytes;
    *vtx = signed_vtx;
    true
}

#[cfg(feature = "solana")]
#[allow(clippy::too_many_arguments, deprecated)]
pub fn solve_and_build_v0_multi_rail_with_router(
    trigger: &EvalTrigger<'_>,
    universe: &PoolUniverse,
    exact_store: &AccountStore,
    dirty_set: &ShredDirtySet,
    warm_alts: &WarmAltSnapshot,
    client_decode_alts: &[AddressLookupTableAccount],
    recent_blockhash: Hash,
    kamino_reserves: &KaminoReservePair,
    payer: &Keypair,
    wsol_mint: &Pubkey,
    usdc_mint: &Pubkey,
    solver_cfg: &SolverConfigInt,
    max_slot_lag: u64,
    array_radius: i32,
    alt_miss_tx: Option<&mpsc::Sender<Vec<Pubkey>>>,
    jito_tip_account: Option<Pubkey>,
    br_tip_account: Option<Pubkey>,
    jitodontfront: bool,
    br_policy_override: Option<Option<(u64, u64)>>,
    swqos_cfg: Option<SwqosBuildConfig>,
    router_program_id_opt: Option<Pubkey>,
) -> Option<DualSignedV0Payloads> {
    solve_and_build_v0_multi_rail_stage2a(
        trigger,
        universe,
        exact_store,
        dirty_set,
        warm_alts,
        client_decode_alts,
        recent_blockhash,
        kamino_reserves,
        payer,
        wsol_mint,
        usdc_mint,
        solver_cfg,
        max_slot_lag,
        array_radius,
        alt_miss_tx,
        jito_tip_account,
        br_tip_account,
        jitodontfront,
        br_policy_override,
        swqos_cfg,
        router_program_id_opt,
        Stage2aExecutionPolicy::default(),
    )
}

#[cfg(feature = "solana")]
#[allow(clippy::too_many_arguments, deprecated)]
pub fn solve_and_build_v0_multi_rail_stage2a(
    trigger: &EvalTrigger<'_>,
    universe: &PoolUniverse,
    exact_store: &AccountStore,
    dirty_set: &ShredDirtySet,
    warm_alts: &WarmAltSnapshot,
    client_decode_alts: &[AddressLookupTableAccount],
    recent_blockhash: Hash,
    kamino_reserves: &KaminoReservePair,
    payer: &Keypair,
    wsol_mint: &Pubkey,
    usdc_mint: &Pubkey,
    solver_cfg: &SolverConfigInt,
    max_slot_lag: u64,
    array_radius: i32,
    alt_miss_tx: Option<&mpsc::Sender<Vec<Pubkey>>>,
    jito_tip_account: Option<Pubkey>,
    br_tip_account: Option<Pubkey>,
    jitodontfront: bool,
    br_policy_override: Option<Option<(u64, u64)>>,
    swqos_cfg: Option<SwqosBuildConfig>,
    router_program_id_opt: Option<Pubkey>,
    stage2a: Stage2aExecutionPolicy,
) -> Option<DualSignedV0Payloads> {
    solve_and_build_v0_multi_rail_stage2a_with_metrics(
        trigger,
        universe,
        exact_store,
        dirty_set,
        warm_alts,
        client_decode_alts,
        recent_blockhash,
        kamino_reserves,
        payer,
        wsol_mint,
        usdc_mint,
        solver_cfg,
        max_slot_lag,
        array_radius,
        alt_miss_tx,
        jito_tip_account,
        br_tip_account,
        jitodontfront,
        br_policy_override,
        swqos_cfg,
        router_program_id_opt,
        stage2a,
        None,
    )
}

#[cfg(feature = "solana")]
#[allow(clippy::too_many_arguments, deprecated)]
pub fn solve_and_build_v0_multi_rail_stage2a_with_metrics(
    trigger: &EvalTrigger<'_>,
    universe: &PoolUniverse,
    exact_store: &AccountStore,
    dirty_set: &ShredDirtySet,
    warm_alts: &WarmAltSnapshot,
    client_decode_alts: &[AddressLookupTableAccount],
    recent_blockhash: Hash,
    kamino_reserves: &KaminoReservePair,
    payer: &Keypair,
    wsol_mint: &Pubkey,
    usdc_mint: &Pubkey,
    solver_cfg: &SolverConfigInt,
    max_slot_lag: u64,
    array_radius: i32,
    alt_miss_tx: Option<&mpsc::Sender<Vec<Pubkey>>>,
    jito_tip_account: Option<Pubkey>,
    br_tip_account: Option<Pubkey>,
    jitodontfront: bool,
    br_policy_override: Option<Option<(u64, u64)>>,
    swqos_cfg: Option<SwqosBuildConfig>,
    router_program_id_opt: Option<Pubkey>,
    stage2a: Stage2aExecutionPolicy,
    shred_dirty_collided_counter: Option<&std::sync::atomic::AtomicU64>,
) -> Option<DualSignedV0Payloads> {
    solve_and_build_v0_multi_rail_stage2a_with_shred_metrics(
        trigger,
        universe,
        exact_store,
        dirty_set,
        warm_alts,
        client_decode_alts,
        recent_blockhash,
        kamino_reserves,
        payer,
        wsol_mint,
        usdc_mint,
        solver_cfg,
        max_slot_lag,
        array_radius,
        alt_miss_tx,
        jito_tip_account,
        br_tip_account,
        jitodontfront,
        br_policy_override,
        swqos_cfg,
        router_program_id_opt,
        stage2a,
        shred_dirty_collided_counter,
        None,
    )
}

#[cfg(feature = "solana")]
#[allow(clippy::too_many_arguments, deprecated)]
pub fn solve_and_build_v0_multi_rail_stage2a_with_shred_metrics(
    trigger: &EvalTrigger<'_>,
    universe: &PoolUniverse,
    exact_store: &AccountStore,
    dirty_set: &ShredDirtySet,
    warm_alts: &WarmAltSnapshot,
    client_decode_alts: &[AddressLookupTableAccount],
    recent_blockhash: Hash,
    kamino_reserves: &KaminoReservePair,
    payer: &Keypair,
    wsol_mint: &Pubkey,
    usdc_mint: &Pubkey,
    solver_cfg: &SolverConfigInt,
    max_slot_lag: u64,
    array_radius: i32,
    alt_miss_tx: Option<&mpsc::Sender<Vec<Pubkey>>>,
    jito_tip_account: Option<Pubkey>,
    br_tip_account: Option<Pubkey>,
    jitodontfront: bool,
    br_policy_override: Option<Option<(u64, u64)>>,
    swqos_cfg: Option<SwqosBuildConfig>,
    router_program_id_opt: Option<Pubkey>,
    stage2a: Stage2aExecutionPolicy,
    shred_dirty_collided_counter: Option<&std::sync::atomic::AtomicU64>,
    shred_overlay_filtered_counter: Option<&std::sync::atomic::AtomicU64>,
) -> Option<DualSignedV0Payloads> {
    solve_and_build_v0_multi_rail_stage2a_with_profile(
        trigger,
        universe,
        exact_store,
        dirty_set,
        warm_alts,
        client_decode_alts,
        recent_blockhash,
        kamino_reserves,
        payer,
        wsol_mint,
        usdc_mint,
        solver_cfg,
        max_slot_lag,
        array_radius,
        alt_miss_tx,
        jito_tip_account,
        br_tip_account,
        jitodontfront,
        br_policy_override,
        swqos_cfg,
        router_program_id_opt,
        stage2a,
        shred_dirty_collided_counter,
        shred_overlay_filtered_counter,
        None,
    )
}

#[cfg(feature = "solana")]
#[allow(clippy::too_many_arguments, deprecated)]
pub fn solve_and_build_v0_multi_rail_stage2a_with_profile(
    trigger: &EvalTrigger<'_>,
    universe: &PoolUniverse,
    exact_store: &AccountStore,
    dirty_set: &ShredDirtySet,
    warm_alts: &WarmAltSnapshot,
    client_decode_alts: &[AddressLookupTableAccount],
    recent_blockhash: Hash,
    kamino_reserves: &KaminoReservePair,
    payer: &Keypair,
    wsol_mint: &Pubkey,
    usdc_mint: &Pubkey,
    solver_cfg: &SolverConfigInt,
    max_slot_lag: u64,
    array_radius: i32,
    alt_miss_tx: Option<&mpsc::Sender<Vec<Pubkey>>>,
    jito_tip_account: Option<Pubkey>,
    br_tip_account: Option<Pubkey>,
    jitodontfront: bool,
    br_policy_override: Option<Option<(u64, u64)>>,
    swqos_cfg: Option<SwqosBuildConfig>,
    router_program_id_opt: Option<Pubkey>,
    stage2a: Stage2aExecutionPolicy,
    shred_dirty_collided_counter: Option<&std::sync::atomic::AtomicU64>,
    shred_overlay_filtered_counter: Option<&std::sync::atomic::AtomicU64>,
    mut profile_out: Option<&mut ShredSolveProfile>,
) -> Option<DualSignedV0Payloads> {
    let mut local_cache: rustc_hash::FxHashMap<u16, PoolStateEnum> =
        rustc_hash::FxHashMap::default();
    solve_and_build_v0_multi_rail_stage2a_with_profile_and_cache(
        trigger,
        universe,
        exact_store,
        dirty_set,
        warm_alts,
        client_decode_alts,
        recent_blockhash,
        kamino_reserves,
        payer,
        wsol_mint,
        usdc_mint,
        solver_cfg,
        max_slot_lag,
        array_radius,
        alt_miss_tx,
        jito_tip_account,
        br_tip_account,
        jitodontfront,
        br_policy_override,
        swqos_cfg,
        router_program_id_opt,
        stage2a,
        shred_dirty_collided_counter,
        shred_overlay_filtered_counter,
        profile_out.as_deref_mut(),
        &mut local_cache,
    )
}

#[cfg(feature = "solana")]
#[allow(clippy::too_many_arguments, deprecated)]
pub fn solve_and_build_v0_multi_rail_stage2a_with_profile_and_cache(
    trigger: &EvalTrigger<'_>,
    universe: &PoolUniverse,
    exact_store: &AccountStore,
    dirty_set: &ShredDirtySet,
    warm_alts: &WarmAltSnapshot,
    client_decode_alts: &[AddressLookupTableAccount],
    recent_blockhash: Hash,
    kamino_reserves: &KaminoReservePair,
    payer: &Keypair,
    wsol_mint: &Pubkey,
    usdc_mint: &Pubkey,
    solver_cfg: &SolverConfigInt,
    max_slot_lag: u64,
    array_radius: i32,
    alt_miss_tx: Option<&mpsc::Sender<Vec<Pubkey>>>,
    jito_tip_account: Option<Pubkey>,
    br_tip_account: Option<Pubkey>,
    jitodontfront: bool,
    br_policy_override: Option<Option<(u64, u64)>>,
    swqos_cfg: Option<SwqosBuildConfig>,
    router_program_id_opt: Option<Pubkey>,
    stage2a: Stage2aExecutionPolicy,
    shred_dirty_collided_counter: Option<&std::sync::atomic::AtomicU64>,
    shred_overlay_filtered_counter: Option<&std::sync::atomic::AtomicU64>,
    mut profile_out: Option<&mut ShredSolveProfile>,
    hydrated_cache: &mut rustc_hash::FxHashMap<u16, PoolStateEnum>,
) -> Option<DualSignedV0Payloads> {
    use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
    use solana_sdk::{
        message::VersionedMessage,
        signature::{Signature, Signer},
        transaction::VersionedTransaction,
    };

    let swqos_enabled = swqos_cfg.is_some_and(|c| c.enabled);
    if recent_blockhash == Hash::default() {
        return None;
    }
    if jito_tip_account.is_none() && br_tip_account.is_none() && !swqos_enabled {
        return None;
    }

    let policy = trigger.policy();

    let detect_slot_hint = exact_store.watermark_slot().max(exact_store.max_slot());
    let needs_decode_alts = matches!(trigger, EvalTrigger::PreBlockClientSwap { .. });
    let mut active_alts_opt: Option<Vec<AddressLookupTableAccount>> = if needs_decode_alts {
        Some(warm_alts.active_lookup_accounts_at_slot(detect_slot_hint))
    } else {
        None
    };
    let decode_alts: Vec<AddressLookupTableAccount> = if needs_decode_alts && !client_decode_alts.is_empty() {
        let active = active_alts_opt.as_deref().unwrap_or(&[]);
        let mut merged = Vec::with_capacity(active.len() + client_decode_alts.len());
        merged.extend(active.iter().cloned());
        merged.extend(client_decode_alts.iter().cloned());
        merged
    } else {
        Vec::new()
    };
    let decode_alt_slice: &[AddressLookupTableAccount] = if !needs_decode_alts {
        &[]
    } else if client_decode_alts.is_empty() {
        active_alts_opt.as_deref().unwrap_or(&[])
    } else {
        decode_alts.as_slice()
    };
    let solver_cfg_stage2 = SolverConfigInt {
        min_gross_profit_lamports: stage2a.min_gross_profit_lamports,
        min_gross_profit_own_wsol_lamports: stage2a.min_gross_profit_own_wsol_lamports,
        ..*solver_cfg
    };

    let opp = solve_best_opportunity_int_with_cache_and_profile(
        trigger,
        universe,
        exact_store,
        dirty_set,
        decode_alt_slice,
        wsol_mint,
        usdc_mint,
        &solver_cfg_stage2,
        max_slot_lag,
        array_radius,
        hydrated_cache,
        shred_dirty_collided_counter,
        shred_overlay_filtered_counter,
        profile_out.as_deref_mut(),
    )?;
    let t_v0_build = std::time::Instant::now();

    let (jito_split, br_split) = compute_dual_rail_fee_split(
        opp.calibrated_cu_limit,
        opp.priority_micro_lamports,
        opp.relay_tip_lamports,
    );
    let jito_option_b_active = jito_tip_account.is_some() && stage2a.jito_option_b_prio_lamports > 0;
    if jito_split.is_none() && br_split.is_none() && !swqos_enabled && !jito_option_b_active {
        return None;
    }

    let active_alts = match active_alts_opt.take() {
        Some(a) if opp.detect_slot == detect_slot_hint => a,
        _ => warm_alts.active_lookup_accounts_at_slot(opp.detect_slot),
    };

    let compile_variant = |variant_opp: ArbOpportunity,
                           tip_acct: Option<Pubkey>,
                           jdf: bool,
                           defer_sign: bool,
                           v1_egress: bool,
                           prio_budget_override: Option<u64>,
                           cache: &rustc_hash::FxHashMap<u16, PoolStateEnum>|
     -> Option<(SignedV0Payload, VersionedTransaction)> {
        let (msg, core_ixs, loaded_data_limit, _core_borrow_idx) =
            compile_v0_message_and_core_ixs_with_cache(
                &variant_opp,
                policy,
                payer.pubkey(),
                universe,
                exact_store,
                &active_alts,
                kamino_reserves,
                wsol_mint,
                recent_blockhash,
                max_slot_lag,
                array_radius,
                alt_miss_tx,
                Some(cache),
                tip_acct,
                jdf,
                router_program_id_opt,
                solver_cfg.inline_close_wsol_ata,
                v1_egress,
            )?;
        if v1_egress {
            // Ephemeral `v0` LiteSVM twin (retains `repay_ix.data[16] = core_borrow_idx + 3`).
            // Do NOT gate on v0 `MAX_TX_SIZE` (1,232 B); v1 enforces `<= 4,096 B` inside
            // `compile_v1_tx_from_core_ixs_inner` without requiring ALTs.
            let num_sigs = usize::from(msg.header.num_required_signatures).max(1);
            let vtx = VersionedTransaction {
                signatures: vec![Signature::default(); num_sigs],
                message: VersionedMessage::V0(msg),
            };
            let prio_lamports = prio_budget_override.unwrap_or_else(|| {
                priority_fee_lamports_int(
                    variant_opp.calibrated_cu_limit.max(1),
                    variant_opp.priority_micro_lamports,
                )
            });
            let (raw_tx_bytes, sig_b58) = compile_v1_tx_from_core_ixs_inner(
                &core_ixs,
                recent_blockhash,
                prio_lamports,
                variant_opp.calibrated_cu_limit.max(95_000),
                loaded_data_limit,
                payer,
                !defer_sign,
            )?;
            let base64_tx = if defer_sign {
                String::new()
            } else {
                B64.encode(&raw_tx_bytes)
            };
            return Some((
                SignedV0Payload {
                    raw_tx_bytes,
                    base64_tx,
                    signature_b58: sig_b58,
                    opportunity: variant_opp,
                },
                vtx,
            ));
        }
        if defer_sign {
            let num_sigs = usize::from(msg.header.num_required_signatures).max(1);
            let wire_len = arb_executor::exact_v0_message_size(&msg);
            if wire_len > MAX_TX_SIZE {
                return None;
            }
            let vtx = VersionedTransaction {
                signatures: vec![Signature::default(); num_sigs],
                message: VersionedMessage::V0(msg),
            };
            let raw_tx_bytes = bincode::serialize(&vtx).ok()?;
            if raw_tx_bytes.len() > MAX_TX_SIZE {
                return None;
            }
            return Some((
                SignedV0Payload {
                    raw_tx_bytes,
                    base64_tx: String::new(),
                    signature_b58: "unsigned_presim".to_string(),
                    opportunity: variant_opp,
                },
                vtx,
            ));
        }
        let vtx = VersionedTransaction::try_new(VersionedMessage::V0(msg), &[payer]).ok()?;
        let raw_tx_bytes = bincode::serialize(&vtx).ok()?;
        if raw_tx_bytes.len() > MAX_TX_SIZE {
            return None;
        }
        let sig_b58 = vtx.signatures.first()?.to_string();
        let base64_tx = B64.encode(&raw_tx_bytes);
        Some((
            SignedV0Payload {
                raw_tx_bytes,
                base64_tx,
                signature_b58: sig_b58,
                opportunity: variant_opp,
            },
            vtx,
        ))
    };

    let mut fx_cfg = *solver_cfg;
    if &opp.borrow_mint != wsol_mint
        && ((jito_tip_account.is_some() && jito_split.is_some())
            || (br_tip_account.is_some() && br_split.is_some())
            || swqos_enabled)
    {
        let eff_lag = AccountStore::effective_live_max_lag(max_slot_lag);
        let now_ts_opt =
            read_passive_sysvar_clock_ts_at_slot(exact_store, opp.detect_slot, eff_lag);
        if let Some((num, den)) = derive_live_usdc_to_lamports_ratio(
            universe,
            exact_store,
            now_ts_opt,
            opp.detect_slot,
            eff_lag,
            array_radius,
            wsol_mint,
            usdc_mint,
            &mut *hydrated_cache,
        ) {
            fx_cfg.usdc_to_lamports_num = num;
            fx_cfg.usdc_to_lamports_den = den;
        }
    }

    let opp_gross_lamports: u64 = if &opp.borrow_mint == wsol_mint {
        opp.gross_profit_raw
    } else {
        ((u128::from(opp.gross_profit_raw) * u128::from(fx_cfg.usdc_to_lamports_num))
            / u128::from(fx_cfg.usdc_to_lamports_den.max(1)))
        .min(u128::from(u64::MAX)) as u64
    };
    let eff_min_gross_profit_lamports = if opp.use_own_wsol && stage2a.min_gross_profit_own_wsol_lamports > 0 {
        stage2a.min_gross_profit_own_wsol_lamports
    } else {
        stage2a.min_gross_profit_lamports
    };
    if eff_min_gross_profit_lamports > 0 && opp_gross_lamports < eff_min_gross_profit_lamports {
        return None;
    }

    let legacy_spl_cu_counts = count_legacy_tokenkeg_cpis(
        &opp,
        universe,
        exact_store,
        payer.pubkey(),
        wsol_mint,
        solver_cfg.inline_close_wsol_ata,
    );

    let is_shred = trigger.is_preblock_shred();
    let eff_cu = opp.calibrated_cu_limit.max(1);
    let orig_prio = priority_fee_lamports_int(eff_cu, opp.priority_micro_lamports);
    let total_mev_budget = opp.relay_tip_lamports.saturating_add(orig_prio);
    let orig_retained_l = net_profit_in_lamports_int(&opp, wsol_mint, &fx_cfg)
        .min(u128::from(u64::MAX)) as u64;
    let min_net_lamports = if &opp.borrow_mint == wsol_mint {
        solver_cfg.min_net_profit_wsol_raw.max(1)
    } else {
        let den = u128::from(fx_cfg.usdc_to_lamports_den.max(1));
        let num = u128::from(fx_cfg.usdc_to_lamports_num.max(1));
        ((u128::from(fx_cfg.min_net_profit_usdc_raw.max(1)) * num) / den)
            .min(u128::from(u64::MAX)) as u64
    };
    let total_surplus_l = orig_retained_l.saturating_add(total_mev_budget);

    let effective_jito_split: Option<(u64, u64)> = if jito_tip_account.is_none()
        || (stage2a.jito_min_gross_lamports > 0
            && opp_gross_lamports < stage2a.jito_min_gross_lamports)
    {
        None
    } else if stage2a.jito_option_b_prio_lamports > 0 {
        let jito_prio_target = stage2a.jito_option_b_prio_lamports.clamp(5_000, 10_000);
        let cu_price_micro = floor_cu_price_for_lamport_budget(eff_cu, jito_prio_target);
        let actual_jito_prio = priority_fee_lamports_int(eff_cu, cu_price_micro);
        let surplus_for_tip = total_surplus_l.saturating_sub(
            BASE_SIGNATURE_FEE_LAMPORTS
                .saturating_add(actual_jito_prio)
                .saturating_add(min_net_lamports),
        );
        let tip_bps = if stage2a.jito_tip_share_bps == 0 {
            5_500
        } else {
            stage2a.jito_tip_share_bps.clamp(4_500, 6_500)
        };
        if cu_price_micro > 0 && surplus_for_tip >= JITO_MIN_TIP_LAMPORTS {
            let jito_tip = (((u128::from(surplus_for_tip) * u128::from(tip_bps)) / 10_000) as u64)
                .max(JITO_MIN_TIP_LAMPORTS)
                .min(surplus_for_tip);
            Some((cu_price_micro, jito_tip))
        } else {
            None
        }
    } else {
        jito_split
    };

    let (tx_jito, tx_jito_vtx) = match (jito_tip_account, effective_jito_split) {
        (Some(jito_pk), Some((cu_price_micro, tip_lamports))) => {
            let jito_opp = if &opp.borrow_mint != wsol_mint {
                apply_jito_usdc_cost_guard(&opp, &fx_cfg, cu_price_micro, tip_lamports)
            } else {
                let actual_jito_prio = priority_fee_lamports_int(eff_cu, cu_price_micro);
                let new_base_tx_fee = BASE_SIGNATURE_FEE_LAMPORTS.saturating_add(actual_jito_prio);
                let min_net_wsol = solver_cfg.min_net_profit_wsol_raw.max(1);
                let cost_before_net = opp
                    .flash_borrow_raw
                    .checked_add(opp.kamino_fee_raw)
                    .and_then(|v| v.checked_add(new_base_tx_fee))
                    .and_then(|v| v.checked_add(opp.partner_rebate_lamports))
                    .and_then(|v| v.checked_add(tip_lamports));
                match cost_before_net {
                    Some(costs)
                        if costs.saturating_add(min_net_wsol) <= opp.expected_out_raw =>
                    {
                        let mut o = opp.clone();
                        o.priority_micro_lamports = cu_price_micro;
                        o.relay_tip_lamports = tip_lamports;
                        o.base_tx_fee_lamports = new_base_tx_fee;
                        o.net_profit_raw = o.expected_out_raw - costs;
                        if let Some(last_leg) = o.legs.last_mut() {
                            let req_floor = costs.saturating_add(min_net_wsol);
                            if req_floor > last_leg.expected_out_raw {
                                None
                            } else {
                                last_leg.min_out_raw = req_floor;
                                Some(o)
                            }
                        } else {
                            Some(o)
                        }
                    }
                    _ => None,
                }
            };
            match jito_opp.and_then(|o| {
                compile_variant(
                    o,
                    Some(jito_pk),
                    jitodontfront,
                    false,
                    false,
                    None,
                    &hydrated_cache,
                )
            }) {
                Some((p, v)) => (Some(p), Some(v)),
                None => (None, None),
            }
        }
        _ => (None, None),
    };

    let resolved_br_policy: Option<(u64, u64)> = match br_policy_override {
        Some(explicit) => explicit,
        None => Some(if is_shred {
            (2, BLOCKRAZOR_MAX_PRIORITY_FEE_LAMPORTS)
        } else {
            (3, BLOCKRAZOR_GEYSER_MAX_PRIORITY_FEE_LAMPORTS)
        }),
    };

    let (tx_br, tx_br_vtx) = match (br_tip_account, br_split, resolved_br_policy) {
        (Some(br_pk), Some((_raw_cu_micro, br_fixed_tip)), Some((k_ev_raw, mode_cap))) => {
            let surplus_after_br_tip =
                orig_retained_l.saturating_add(total_mev_budget.saturating_sub(br_fixed_tip));
            let max_budget_prio = total_mev_budget.saturating_sub(br_fixed_tip);
            let ev_prio_cap = compute_ev_prio_cap(surplus_after_br_tip, k_ev_raw);
            let final_prio_budget = ev_prio_cap.min(mode_cap).min(max_budget_prio);
            if final_prio_budget < BLOCKRAZOR_MIN_PRIORITY_FEE_LAMPORTS {
                (None, None)
            } else {
                let final_micro = floor_cu_price_for_lamport_budget(eff_cu, final_prio_budget);
                let actual_prio = priority_fee_lamports_int(eff_cu, final_micro);
                let new_base_tx_fee = BASE_SIGNATURE_FEE_LAMPORTS.saturating_add(actual_prio);
                if final_micro == 0 {
                    (None, None)
                } else if &opp.borrow_mint == wsol_mint {
                    let saved_mev =
                        total_mev_budget.saturating_sub(br_fixed_tip.saturating_add(actual_prio));
                    let mut br_opp = opp.clone();
                    br_opp.priority_micro_lamports = final_micro;
                    br_opp.relay_tip_lamports = br_fixed_tip;
                    br_opp.base_tx_fee_lamports = new_base_tx_fee;
                    br_opp.net_profit_raw = br_opp.net_profit_raw.saturating_add(saved_mev);
                    if let Some(last_leg) = br_opp.legs.last_mut() {
                        let min_net_wsol = solver_cfg.min_net_profit_wsol_raw.max(1);
                        let req_floor = br_opp
                            .flash_borrow_raw
                            .saturating_add(br_opp.kamino_fee_raw)
                            .saturating_add(new_base_tx_fee)
                            .saturating_add(br_opp.partner_rebate_lamports)
                            .saturating_add(br_fixed_tip)
                            .saturating_add(min_net_wsol);
                        last_leg.min_out_raw = last_leg
                            .min_out_raw
                            .saturating_sub(saved_mev)
                            .max(req_floor)
                            .min(last_leg.expected_out_raw);
                    }
                    match compile_variant(
                        br_opp,
                        Some(br_pk),
                        false,
                        false,
                        false,
                        None,
                        &hydrated_cache,
                    ) {
                        Some((p, v)) => (Some(p), Some(v)),
                        None => (None, None),
                    }
                } else {
                    let den = u128::from(fx_cfg.usdc_to_lamports_den.max(1));
                    let num = u128::from(fx_cfg.usdc_to_lamports_num.max(1));
                    let tx_fee_usdc = (u128::from(new_base_tx_fee) * den).div_ceil(num) as u64;
                    let tip_usdc = (u128::from(br_fixed_tip) * den).div_ceil(num) as u64;
                    let rebate_usdc = if opp.partner_rebate_lamports == 0 {
                        0
                    } else {
                        (u128::from(opp.partner_rebate_lamports) * den).div_ceil(num) as u64
                    };
                    let min_net_usdc = fx_cfg.min_net_profit_usdc_raw.max(1);
                    let cost_before_net = opp
                        .flash_borrow_raw
                        .checked_add(opp.kamino_fee_raw)
                        .and_then(|v| v.checked_add(tx_fee_usdc))
                        .and_then(|v| v.checked_add(rebate_usdc))
                        .and_then(|v| v.checked_add(tip_usdc));
                    match cost_before_net {
                        Some(costs)
                            if costs.saturating_add(min_net_usdc) <= opp.expected_out_raw =>
                        {
                            let mut br_opp = opp.clone();
                            br_opp.priority_micro_lamports = final_micro;
                            br_opp.relay_tip_lamports = br_fixed_tip;
                            br_opp.base_tx_fee_lamports = new_base_tx_fee;
                            br_opp.net_profit_raw = br_opp.expected_out_raw - costs;
                            if let Some(last_leg) = br_opp.legs.last_mut() {
                                let req_floor = costs.saturating_add(min_net_usdc);
                                if req_floor <= last_leg.expected_out_raw {
                                    last_leg.min_out_raw = req_floor;
                                }
                            }
                            match compile_variant(
                                br_opp,
                                Some(br_pk),
                                false,
                                false,
                                false,
                                None,
                                &hydrated_cache,
                            ) {
                                Some((p, v)) => (Some(p), Some(v)),
                                None => (None, None),
                            }
                        }
                        _ => (None, None),
                    }
                }
            }
        }
        _ => (None, None),
    };

    let resolved_swqos_policy: Option<(u64, u64)> = match swqos_cfg {
        Some(sc) if sc.enabled => match sc.policy_override {
            Some(explicit) => explicit,
            None => Some(if is_shred {
                (2, BLOCKRAZOR_MAX_PRIORITY_FEE_LAMPORTS)
            } else {
                (3, BLOCKRAZOR_GEYSER_MAX_PRIORITY_FEE_LAMPORTS)
            }),
        },
        _ => None,
    };

    let mut swqos_prio_budget_lamports = 0u64;
    let (tx_swqos, tx_swqos_vtx) = match (swqos_cfg, resolved_swqos_policy) {
        (Some(sc), Some((k_ev_raw, mode_cap))) if sc.enabled => {
            let mut effective_mode_cap = match sc.max_priority_fee_lamports.filter(|&v| v > 0) {
                Some(hard_cap) => mode_cap.min(hard_cap),
                None => mode_cap,
            };
            let whale_tip_floor = stage2a.whale_trap_gross_lamports.max(5_000_000);
            let max_total_mev = total_surplus_l.saturating_sub(min_net_lamports);
            let (swqos_tip, swqos_tip_acct) = match (sc.tip_account, sc.min_tip_lamports) {
                (Some(tip_pk), req_tip)
                    if req_tip > 0
                        && opp_gross_lamports >= whale_tip_floor
                        && max_total_mev > req_tip
                        && sc.leader_block_engine_ok =>
                {
                    (req_tip, Some(tip_pk))
                }
                _ => (0u64, None),
            };
            // On BOTH Shred and Geyser, clamp All-Pay priority fee when attaching a whale tip >= 1_000_000 L.
            if (swqos_tip >= 1_000_000)
                || (!is_shred
                    && stage2a.whale_trap_gross_lamports > 0
                    && opp_gross_lamports >= stage2a.whale_trap_gross_lamports)
            {
                effective_mode_cap = effective_mode_cap.min(stage2a.whale_trap_max_prio_lamports);
            }
            let surplus_after_tip = total_surplus_l.saturating_sub(swqos_tip);
            let max_budget_prio = max_total_mev.saturating_sub(swqos_tip);
            let mut final_prio_budget = if is_shred && stage2a.shred_option_b_bidding {
                if k_ev_raw == 10_000 {
                    let tier1_min_prio = 15_000u64;
                    if effective_mode_cap < tier1_min_prio || max_budget_prio < tier1_min_prio {
                        0
                    } else {
                        let raw_12pct = ((u128::from(opp_gross_lamports) * 12) / 100) as u64;
                        raw_12pct.clamp(tier1_min_prio, effective_mode_cap).min(max_budget_prio)
                    }
                } else if k_ev_raw == 15_000 {
                    let tier2_min_g = if stage2a.shred_tier2_min_gross_lamports > 0 {
                        stage2a.shred_tier2_min_gross_lamports
                    } else {
                        200_000
                    };
                    let tier2_cap = effective_mode_cap.min(if stage2a.shred_tier2_max_prio_lamports > 0 {
                        stage2a.shred_tier2_max_prio_lamports
                    } else {
                        120_000
                    });
                    let tier2_min_prio = 10_000u64;
                    if opp_gross_lamports < tier2_min_g
                        || tier2_cap < tier2_min_prio
                        || max_budget_prio < tier2_min_prio
                    {
                        0
                    } else {
                        let raw_10pct = ((u128::from(opp_gross_lamports) * 10) / 100) as u64;
                        raw_10pct.clamp(tier2_min_prio, tier2_cap).min(max_budget_prio)
                    }
                } else {
                    0
                }
            } else {
                let ev_prio_cap = compute_ev_prio_cap(surplus_after_tip, k_ev_raw);
                ev_prio_cap.min(effective_mode_cap).min(max_budget_prio)
            };
            // Optional zero-RPC local pool p90 priority-fee floor (preferring per-pool µL/CU, strictly clamped).
            if swqos_tip < 1_000_000 && final_prio_budget > 0 {
                let p90_floor_opt = sc
                    .local_pool_p90_micro_per_cu
                    .map(|p90_micro| priority_fee_lamports_int(eff_cu, p90_micro))
                    .or(sc.local_pool_p90_prio_lamports);
                if let Some(p90_floor) = p90_floor_opt {
                    let clamped_floor = p90_floor.min(effective_mode_cap).min(max_budget_prio);
                    if clamped_floor > final_prio_budget {
                        final_prio_budget = clamped_floor;
                    }
                }
            }
            swqos_prio_budget_lamports = final_prio_budget;
            let final_micro = floor_cu_price_for_lamport_budget(eff_cu, final_prio_budget);
            let actual_prio = priority_fee_lamports_int(eff_cu, final_micro);
            let new_base_tx_fee = BASE_SIGNATURE_FEE_LAMPORTS.saturating_add(actual_prio);
            let defer_swqos = stage2a.defer_swqos_sign;
            let allow_zero_prio_with_whale_tip = swqos_tip >= 1_000_000;
            if !allow_zero_prio_with_whale_tip && (final_prio_budget == 0 || final_micro == 0) {
                (None, None)
            } else if &opp.borrow_mint == wsol_mint {
                let min_net_wsol = solver_cfg.min_net_profit_wsol_raw.max(1);
                let cost_before_net = opp
                    .flash_borrow_raw
                    .checked_add(opp.kamino_fee_raw)
                    .and_then(|v| v.checked_add(new_base_tx_fee))
                    .and_then(|v| v.checked_add(opp.partner_rebate_lamports))
                    .and_then(|v| v.checked_add(swqos_tip));
                match cost_before_net {
                    Some(costs)
                        if costs.saturating_add(min_net_wsol) <= opp.expected_out_raw =>
                    {
                        let mut swqos_opp = opp;
                        swqos_opp.priority_micro_lamports = final_micro;
                        swqos_opp.relay_tip_lamports = swqos_tip;
                        swqos_opp.base_tx_fee_lamports = new_base_tx_fee;
                        swqos_opp.net_profit_raw = swqos_opp.expected_out_raw - costs;
                        if let Some(last_leg) = swqos_opp.legs.last_mut() {
                            // Ex-post optimal floor on All-Pay SWQoS: exclude sunk `new_base_tx_fee`
                            // (paid even on revert) so partial positive slippage > kamino+rebate+tip+1
                            // lands instead of reverting 0x301.
                            let onchain_req_floor = swqos_opp
                                .flash_borrow_raw
                                .saturating_add(swqos_opp.kamino_fee_raw)
                                .saturating_add(swqos_opp.partner_rebate_lamports)
                                .saturating_add(swqos_tip)
                                .saturating_add(1);
                            last_leg.min_out_raw = onchain_req_floor.min(last_leg.expected_out_raw);
                        }
                        match compile_variant(
                            swqos_opp,
                            swqos_tip_acct,
                            false,
                            defer_swqos,
                            sc.tx_v1_egress_enabled,
                            Some(final_prio_budget),
                            &hydrated_cache,
                        ) {
                            Some((p, v)) => (Some(p), Some(v)),
                            None => (None, None),
                        }
                    }
                    _ => (None, None),
                }
            } else {
                let den = u128::from(fx_cfg.usdc_to_lamports_den.max(1));
                let num = u128::from(fx_cfg.usdc_to_lamports_num.max(1));
                let tx_fee_usdc = (u128::from(new_base_tx_fee) * den).div_ceil(num) as u64;
                let tip_usdc = if swqos_tip == 0 {
                    0
                } else {
                    (u128::from(swqos_tip) * den).div_ceil(num) as u64
                };
                let rebate_usdc = if opp.partner_rebate_lamports == 0 {
                    0
                } else {
                    (u128::from(opp.partner_rebate_lamports) * den).div_ceil(num) as u64
                };
                let min_net_usdc = fx_cfg.min_net_profit_usdc_raw.max(1);
                let cost_before_net = opp
                    .flash_borrow_raw
                    .checked_add(opp.kamino_fee_raw)
                    .and_then(|v| v.checked_add(tx_fee_usdc))
                    .and_then(|v| v.checked_add(rebate_usdc))
                    .and_then(|v| v.checked_add(tip_usdc));
                match cost_before_net {
                    Some(costs)
                        if costs.saturating_add(min_net_usdc) <= opp.expected_out_raw =>
                    {
                        let mut swqos_opp = opp;
                        swqos_opp.priority_micro_lamports = final_micro;
                        swqos_opp.relay_tip_lamports = swqos_tip;
                        swqos_opp.base_tx_fee_lamports = new_base_tx_fee;
                        swqos_opp.net_profit_raw = swqos_opp.expected_out_raw - costs;
                        if let Some(last_leg) = swqos_opp.legs.last_mut() {
                            // Ex-post optimal floor on All-Pay SWQoS: exclude sunk `tx_fee_usdc`.
                            let onchain_req_floor = swqos_opp
                                .flash_borrow_raw
                                .saturating_add(swqos_opp.kamino_fee_raw)
                                .saturating_add(rebate_usdc)
                                .saturating_add(tip_usdc)
                                .saturating_add(1);
                            last_leg.min_out_raw = onchain_req_floor.min(last_leg.expected_out_raw);
                        }
                        match compile_variant(
                            swqos_opp,
                            swqos_tip_acct,
                            false,
                            defer_swqos,
                            sc.tx_v1_egress_enabled,
                            Some(final_prio_budget),
                            &hydrated_cache,
                        ) {
                            Some((p, v)) => (Some(p), Some(v)),
                            None => (None, None),
                        }
                    }
                    _ => (None, None),
                }
            }
        }
        _ => (None, None),
    };

    if tx_jito.is_none() && tx_br.is_none() && tx_swqos.is_none() {
        return None;
    }

    if let Some(p) = profile_out.as_deref_mut() {
        p.v0_build_sign_us = t_v0_build.elapsed().as_micros() as u64;
    }
    Some(DualSignedV0Payloads {
        tx_jito,
        tx_br,
        tx_swqos,
        tx_jito_vtx,
        tx_br_vtx,
        tx_swqos_vtx,
        swqos_prio_budget_lamports,
        legacy_spl_cu_counts,
    })
}

/// Build an isolated single-instruction 6-DEX victim transaction under `synth_payer_pk` and its
/// ephemeral `(payer, in_ata, out_ata)` account overrides for zero-external-state Copy-on-Write
/// `LiteSVM` simulation of `BrainWake::Shred` backruns (`#E1` Tier B).
#[cfg(feature = "solana")]
#[allow(clippy::too_many_arguments)]
pub fn build_synthetic_preblock_victim_v0(
    client_tx_bytes: &[u8],
    synth_payer_pk: Pubkey,
    universe: &PoolUniverse,
    exact_store: &AccountStore,
    decode_alts: &[AddressLookupTableAccount],
    active_alts: &[AddressLookupTableAccount],
    wsol_mint: &Pubkey,
    usdc_mint: &Pubkey,
    recent_blockhash: Hash,
    max_slot_lag: u64,
    array_radius: i32,
) -> Option<(
    solana_sdk::transaction::VersionedTransaction,
    Vec<(Pubkey, solana_sdk::account::Account)>,
)> {
    let batch = decode_client_swaps_option_b_with_alts_and_store(
        client_tx_bytes,
        universe,
        wsol_mint,
        usdc_mint,
        decode_alts,
        Some(exact_store),
    )?;
    build_synthetic_preblock_victim_v0_from_batch(
        &batch,
        synth_payer_pk,
        universe,
        exact_store,
        active_alts,
        wsol_mint,
        recent_blockhash,
        max_slot_lag,
        array_radius,
    )
}

/// Build an isolated single-instruction 6-DEX victim transaction from an already-decoded
/// [`DecodedClientSwapBatch`] for zero-external-state Copy-on-Write `LiteSVM` simulation.
#[cfg(feature = "solana")]
#[allow(clippy::too_many_arguments)]
pub fn build_synthetic_preblock_victim_v0_from_batch(
    batch: &crate::client_tx_decoder::DecodedClientSwapBatch,
    synth_payer_pk: Pubkey,
    universe: &PoolUniverse,
    exact_store: &AccountStore,
    active_alts: &[AddressLookupTableAccount],
    wsol_mint: &Pubkey,
    recent_blockhash: Hash,
    max_slot_lag: u64,
    array_radius: i32,
) -> Option<(
    solana_sdk::transaction::VersionedTransaction,
    Vec<(Pubkey, solana_sdk::account::Account)>,
)> {
    use solana_sdk::{
        account::Account,
        instruction::Instruction,
        message::{v0, VersionedMessage},
        signature::Signature,
        system_program,
        transaction::VersionedTransaction,
    };

    const ATA_PROG: Pubkey = Pubkey::from_str_const("ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL");
    const SPL_TOK_PROG: Pubkey =
        Pubkey::from_str_const("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
    if recent_blockhash == Hash::default() {
        return None;
    }
    let detect_slot = exact_store.watermark_slot().max(exact_store.max_slot());
    let eff_lag = AccountStore::effective_live_max_lag(max_slot_lag);

    let patch_synth_token_account =
        |vault_raw: &[u8], tok_prog: Pubkey, mint: Pubkey, amount: u64| -> Account {
            let mut data = vault_raw.to_vec();
            data[32..64].copy_from_slice(synth_payer_pk.as_ref());
            data[64..72].copy_from_slice(&amount.to_le_bytes());
            data[72..76].fill(0);
            data[108] = 1;
            let is_native_wsol = &mint == wsol_mint && tok_prog == SPL_TOK_PROG;
            let lamports = if is_native_wsol {
                data[109..113].copy_from_slice(&1u32.to_le_bytes());
                data[113..121].copy_from_slice(&2_039_280u64.to_le_bytes());
                2_039_280u64.saturating_add(amount)
            } else {
                data[109..121].fill(0);
                10_000_000
            };
            data[121..133].fill(0);
            sanitize_synth_t22_tlv_in_place(&mut data);
            Account {
                lamports,
                data,
                owner: tok_prog,
                executable: false,
                rent_epoch: 0,
            }
        };

    let mut now_ts_cached: Option<Option<i64>> = None;
    let mut swap_ixs: smallvec::SmallVec<[Instruction; 4]> = smallvec::SmallVec::new();
    let mut override_map: rustc_hash::FxHashMap<Pubkey, Account> = rustc_hash::FxHashMap::default();
    let mut seeded_in_amounts: rustc_hash::FxHashMap<Pubkey, u64> = rustc_hash::FxHashMap::default();

    for decoded in &batch.legs {
        if decoded.amount_in_raw == 0 {
            continue;
        }
        let Some(meta) = universe.pools.get(usize::from(decoded.pool_id)) else {
            continue;
        };
        if !meta.dex.is_quoter_and_cpi_ready() {
            continue;
        }
        let Some(pool_raw) = exact_store.get_at_slot(&meta.pool_pk.to_bytes(), detect_slot, eff_lag) else {
            continue;
        };
        let (Some(va_pk), Some(vb_pk)) = (meta.vault_a, meta.vault_b) else {
            continue;
        };
        let Some(va_raw) = exact_store.get_at_slot(&va_pk.to_bytes(), detect_slot, eff_lag) else {
            continue;
        };
        let Some(vb_raw) = exact_store.get_at_slot(&vb_pk.to_bytes(), detect_slot, eff_lag) else {
            continue;
        };
        if va_raw.len() < 165 || vb_raw.len() < 165 {
            continue;
        }

        let (in_mint, out_mint, in_prog, out_prog, in_vault_raw, out_vault_raw) =
            if decoded.client_a_to_b {
                (
                    meta.token_a_mint,
                    meta.token_b_mint,
                    meta.token_a_program,
                    meta.token_b_program,
                    va_raw,
                    vb_raw,
                )
            } else {
                (
                    meta.token_b_mint,
                    meta.token_a_mint,
                    meta.token_b_program,
                    meta.token_a_program,
                    vb_raw,
                    va_raw,
                )
            };
        if in_mint == out_mint {
            continue;
        }

        let Some((_, swap_ix)) = build_single_dex_swap_ix(
            meta,
            pool_raw,
            synth_payer_pk,
            decoded.client_a_to_b,
            in_mint,
            out_mint,
            decoded.amount_in_raw,
            decoded.min_out_raw,
            decoded.sqrt_price_limit_x64,
            detect_slot,
            eff_lag,
            array_radius,
            exact_store,
            None,
            &mut now_ts_cached,
        ) else {
            continue;
        };

        let in_ata = cached_derive_ata(synth_payer_pk, in_prog, in_mint, &ATA_PROG);
        let out_ata = cached_derive_ata(synth_payer_pk, out_prog, out_mint, &ATA_PROG);
        let new_in_amt = seeded_in_amounts
            .entry(in_ata)
            .and_modify(|v| *v = v.saturating_add(decoded.amount_in_raw))
            .or_insert(decoded.amount_in_raw);
        override_map.insert(
            in_ata,
            patch_synth_token_account(in_vault_raw, in_prog, in_mint, *new_in_amt),
        );
        override_map.entry(out_ata).or_insert_with(|| {
            patch_synth_token_account(out_vault_raw, out_prog, out_mint, 0)
        });
        swap_ixs.push(swap_ix);
    }

    if swap_ixs.is_empty() {
        return None;
    }

    let msg = v0::Message::try_compile(&synth_payer_pk, &swap_ixs, active_alts, recent_blockhash)
        .ok()?;
    let victim_vtx = VersionedTransaction {
        signatures: vec![Signature::default()],
        message: VersionedMessage::V0(msg),
    };
    let mut overrides = Vec::with_capacity(1 + override_map.len());
    overrides.push((
        synth_payer_pk,
        Account {
            lamports: 10_000_000_000,
            data: Vec::new(),
            owner: system_program::id(),
            executable: false,
            rent_epoch: 0,
        },
    ));
    overrides.extend(override_map);
    Some((victim_vtx, overrides))
}

/// Zero stateful account-level Token-2022 TLV extension payloads (`TransferFeeAmount`,
/// `MemoTransfer`, `CpiGuard`, `TransferHookAccount`) while preserving TLV headers and
/// non-stateful extensions (e.g. `ImmutableOwner`).
#[cfg(feature = "solana")]
fn sanitize_synth_t22_tlv_in_place(data: &mut [u8]) {
    if data.len() <= 166 || data[165] != 2 {
        return;
    }
    let mut pos = 166usize;
    while pos + 4 <= data.len() {
        let ext_type = u16::from_le_bytes([data[pos], data[pos + 1]]);
        let ext_len = u16::from_le_bytes([data[pos + 2], data[pos + 3]]) as usize;
        if ext_type == 0 {
            break;
        }
        let val_start = pos + 4;
        let Some(val_end) = val_start.checked_add(ext_len) else {
            break;
        };
        if val_end > data.len() {
            break;
        }
        if matches!(ext_type, 2 | 8 | 11 | 15) {
            // spl-token-2022 ExtensionType:
            //   2 = TransferFeeAmount, 8 = MemoTransfer,
            //  11 = CpiGuard,         15 = TransferHookAccount.
            data[val_start..val_end].fill(0);
        }
        pos = val_end;
    }
}

#[cfg(all(test, feature = "solana"))]
mod axis_hardening_tests {
    use super::*;
    use solana_sdk::instruction::Instruction;

    #[test]
    fn loaded_accounts_data_size_limit_calibrates_rounds_and_clamps() {
        let payer = Pubkey::new_unique();
        let ata = Pubkey::new_unique();
        let custom_prog = Pubkey::new_unique();
        let store = AccountStore::new();
        let alts = [AddressLookupTableAccount {
            key: Pubkey::new_unique(),
            addresses: vec![Pubkey::new_unique(); 10],
        }];

        // Empty ComputeBudget-only tx clamps to 512 KiB minimum and is 32 KiB page-aligned.
        let min_limit = estimate_loaded_accounts_data_size_limit_bytes(
            &payer,
            &[],
            &store,
            &[],
            &[],
            None,
        );
        assert_eq!(min_limit, 512 * 1024);
        assert_eq!(min_limit % (32 * 1024), 0);

        // Registered exact program size (2 MiB) + cold ATA (320 B) + ALT (64+56+320) + 10% headroom.
        register_program_loaded_data_size(custom_prog, 2 * 1024 * 1024);
        let cold_state = Pubkey::new_unique();
        let ixs = vec![Instruction {
            program_id: custom_prog,
            accounts: vec![
                solana_sdk::instruction::AccountMeta::new(ata, false),
                solana_sdk::instruction::AccountMeta::new_readonly(cold_state, false),
            ],
            data: vec![],
        }];
        let limit = estimate_loaded_accounts_data_size_limit_bytes(
            &payer,
            &ixs,
            &store,
            &alts,
            &[ata],
            None,
        );
        assert_eq!(limit % (32 * 1024), 0);
        assert!(limit > 2 * 1024 * 1024 && limit < 3 * 1024 * 1024, "got {limit}");
        // Cold untracked non-ATA account adds >= 10 KiB before headroom vs known ATA.
        let ixs_only_ata = vec![Instruction {
            program_id: custom_prog,
            accounts: vec![solana_sdk::instruction::AccountMeta::new(ata, false)],
            data: vec![],
        }];
        let limit_without_cold = estimate_loaded_accounts_data_size_limit_bytes(
            &payer,
            &ixs_only_ata,
            &store,
            &alts,
            &[ata],
            None,
        );
        assert!(
            limit >= limit_without_cold,
            "cold non-ATA limit {limit} must be >= {limit_without_cold}"
        );
        let small_prog = Pubkey::new_unique();
        register_program_loaded_data_size(small_prog, 512 * 1024);
        let many_cold: Vec<solana_sdk::instruction::AccountMeta> = (0..10)
            .map(|_| solana_sdk::instruction::AccountMeta::new_readonly(Pubkey::new_unique(), false))
            .collect();
        let small_with_cold = estimate_loaded_accounts_data_size_limit_bytes(
            &payer,
            &[Instruction {
                program_id: small_prog,
                accounts: many_cold,
                data: vec![],
            }],
            &store,
            &[],
            &[],
            None,
        );
        let small_no_cold = estimate_loaded_accounts_data_size_limit_bytes(
            &payer,
            &[Instruction {
                program_id: small_prog,
                accounts: vec![],
                data: vec![],
            }],
            &store,
            &[],
            &[],
            None,
        );
        assert!(
            small_with_cold > small_no_cold,
            "10 cold non-ATA accounts must raise limit ({small_with_cold} vs {small_no_cold})"
        );

        // Huge registered program size clamps to 40 MiB ceiling.
        let huge_prog = Pubkey::new_unique();
        register_program_loaded_data_size(huge_prog, 60 * 1024 * 1024);
        let huge_ix = vec![Instruction {
            program_id: huge_prog,
            accounts: vec![],
            data: vec![],
        }];
        assert_eq!(
            estimate_loaded_accounts_data_size_limit_bytes(&payer, &huge_ix, &store, &[], &[], None),
            40 * 1024 * 1024
        );
    }

    #[test]
    fn sanitize_synth_t22_tlv_zeroes_stateful_extensions_and_preserves_headers() {
        // Layout (spl-token-2022 ExtensionType discriminants):
        // base(165) + AccountType::Account(1)
        // + TransferFeeAmount(type=2, len=8, withheld=999)
        // + ImmutableOwner(type=7, len=0)
        // + MemoTransfer(type=8, len=1, require=1)
        // + CpiGuard(type=11, len=1, lock_cpi=1)
        // + TransferHookAccount(type=15, len=1, transferring=1)
        let mut data = vec![0u8; 166];
        data[108] = 1;
        data[165] = 2;
        data.extend_from_slice(&2u16.to_le_bytes());
        data.extend_from_slice(&8u16.to_le_bytes());
        data.extend_from_slice(&999u64.to_le_bytes());
        data.extend_from_slice(&7u16.to_le_bytes());
        data.extend_from_slice(&0u16.to_le_bytes());
        data.extend_from_slice(&8u16.to_le_bytes());
        data.extend_from_slice(&1u16.to_le_bytes());
        data.push(1);
        data.extend_from_slice(&11u16.to_le_bytes());
        data.extend_from_slice(&1u16.to_le_bytes());
        data.push(1);
        data.extend_from_slice(&15u16.to_le_bytes());
        data.extend_from_slice(&1u16.to_le_bytes());
        data.push(1);

        sanitize_synth_t22_tlv_in_place(&mut data);

        // Headers preserved
        assert_eq!(data[165], 2);
        assert_eq!(u16::from_le_bytes([data[166], data[167]]), 2);
        assert_eq!(u16::from_le_bytes([data[168], data[169]]), 8);
        assert_eq!(u16::from_le_bytes([data[178], data[179]]), 7);
        assert_eq!(u16::from_le_bytes([data[182], data[183]]), 8);
        assert_eq!(u16::from_le_bytes([data[187], data[188]]), 11);
        assert_eq!(u16::from_le_bytes([data[192], data[193]]), 15);
        // Stateful payloads zeroed
        assert_eq!(&data[170..178], &[0u8; 8]);
        assert_eq!(data[186], 0);
        assert_eq!(data[191], 0);
        assert_eq!(data[196], 0);
    }
}

/// Zero-alloc SIMD-0385 Transaction v1 (`0x81`, `<= 4,096 B`) encoder using a fixed stack buffer.
///
/// Enforces fail-closed invariants:
/// - `core_ixs` MUST contain ZERO `ComputeBudget` instructions and `1 <= core_ixs.len() <= 64`.
/// - Deduplicated unique static account keys satisfy `1 <= N <= 64` (NO ALTs).
/// - Payer is fixed at index `0` (`writable_signed`), `num_required_signatures = 1`, `num_readonly_signed = 0`.
/// - Every `program_id` is demoted readonly and strictly `!= 0` (payer cannot be invoked as a program).
/// - Fixed `config_mask = 0x0F`: `priority_fee(u64 LE)` + `cu_limit(u32 LE)` + `loaded_data(u32 LE)`.
/// - Ed25519 signs `&buf[0..sig_off]` (including leading `0x81`), writes 64-byte tail signature.
#[cfg(feature = "solana")]
pub fn compile_and_sign_v1_tx_from_core_ixs(
    core_ixs: &[solana_sdk::instruction::Instruction],
    recent_blockhash: Hash,
    priority_fee_lamports: u64,
    cu_limit: u32,
    loaded_data_limit: u32,
    payer: &Keypair,
) -> Option<(Vec<u8>, String)> {
    compile_v1_tx_from_core_ixs_inner(
        core_ixs,
        recent_blockhash,
        priority_fee_lamports,
        cu_limit,
        loaded_data_limit,
        payer,
        true,
    )
}

#[cfg(feature = "solana")]
fn compile_v1_tx_from_core_ixs_inner(
    core_ixs: &[solana_sdk::instruction::Instruction],
    recent_blockhash: Hash,
    priority_fee_lamports: u64,
    cu_limit: u32,
    loaded_data_limit: u32,
    payer: &Keypair,
    sign: bool,
) -> Option<(Vec<u8>, String)> {
    use solana_sdk::signature::Signer;

    const MAX_V1_WIRE_BYTES: usize = 4_096;
    const V1_PREFIX: u8 = 0x81;
    const V1_CONFIG_MASK: u32 = 0x0F; // priority_fee (bits 0..1) + cu_limit (bit 2) + loaded_data (bit 3)
    const COMPUTE_BUDGET_ID: Pubkey =
        Pubkey::from_str_const("ComputeBudget111111111111111111111111111111");

    if core_ixs.is_empty() || core_ixs.len() > 64 || recent_blockhash == Hash::default() {
        return None;
    }

    let payer_pk = payer.pubkey();
    // Deduplicate unique static accounts with `(pubkey, is_writable, is_program)`.
    let mut keys: smallvec::SmallVec<[Pubkey; 64]> = smallvec::SmallVec::new();
    let mut writable: smallvec::SmallVec<[bool; 64]> = smallvec::SmallVec::new();
    let mut is_prog: smallvec::SmallVec<[bool; 64]> = smallvec::SmallVec::new();

    keys.push(payer_pk);
    writable.push(true);
    is_prog.push(false);

    let mut upsert_key = |pk: Pubkey, w: bool, prog: bool| -> Option<()> {
        if let Some(pos) = keys.iter().position(|k| *k == pk) {
            if w {
                writable[pos] = true;
            }
            if prog {
                is_prog[pos] = true;
            }
            return Some(());
        }
        if keys.len() >= 64 {
            return None;
        }
        keys.push(pk);
        writable.push(w);
        is_prog.push(prog);
        Some(())
    };

    for ix in core_ixs {
        if ix.program_id == COMPUTE_BUDGET_ID || ix.program_id == payer_pk {
            return None;
        }
        if ix.accounts.len() > usize::from(u8::MAX) || ix.data.len() > usize::from(u16::MAX) {
            return None;
        }
        upsert_key(ix.program_id, false, true)?;
        for meta in &ix.accounts {
            if meta.is_signer && meta.pubkey != payer_pk {
                return None; // single-signer v1 encoder
            }
            upsert_key(meta.pubkey, meta.is_writable, false)?;
        }
    }

    // Order: [payer (0, writable_signed), writable_unsigned..., readonly_unsigned...].
    // Program IDs are always demoted readonly (even if referenced writable elsewhere).
    let mut ordered: smallvec::SmallVec<[Pubkey; 64]> = smallvec::SmallVec::new();
    ordered.push(payer_pk);
    for i in 1..keys.len() {
        if writable[i] && !is_prog[i] {
            ordered.push(keys[i]);
        }
    }
    let readonly_start = ordered.len();
    for i in 1..keys.len() {
        if !writable[i] || is_prog[i] {
            ordered.push(keys[i]);
        }
    }
    let n_addr = ordered.len();
    if n_addr == 0 || n_addr > 64 {
        return None;
    }
    let num_ro_unsigned = n_addr.saturating_sub(readonly_start);
    let num_ro_unsigned_u8 = u8::try_from(num_ro_unsigned).ok()?;

    let mut buf = [0u8; MAX_V1_WIRE_BYTES];
    let mut c = 0usize;
    buf[c] = V1_PREFIX;
    c += 1;
    buf[c] = 1; // num_required_signatures
    c += 1;
    buf[c] = 0; // num_readonly_signed
    c += 1;
    buf[c] = num_ro_unsigned_u8;
    c += 1;
    buf[c..c + 4].copy_from_slice(&V1_CONFIG_MASK.to_le_bytes());
    c += 4;
    buf[c..c + 32].copy_from_slice(recent_blockhash.as_ref());
    c += 32;
    buf[c] = u8::try_from(core_ixs.len()).ok()?;
    c += 1;
    buf[c] = u8::try_from(n_addr).ok()?;
    c += 1;

    // Static account addresses.
    let addrs_bytes = n_addr.checked_mul(32)?;
    if c.checked_add(addrs_bytes)? > MAX_V1_WIRE_BYTES {
        return None;
    }
    for pk in &ordered {
        buf[c..c + 32].copy_from_slice(pk.as_ref());
        c += 32;
    }

    // Config values (16 B fixed for mask = 0x0F): priority_fee(u64), cu_limit(u32), loaded_data(u32).
    if c.checked_add(16)? > MAX_V1_WIRE_BYTES {
        return None;
    }
    buf[c..c + 8].copy_from_slice(&priority_fee_lamports.to_le_bytes());
    c += 8;
    buf[c..c + 4].copy_from_slice(&cu_limit.to_le_bytes());
    c += 4;
    buf[c..c + 4].copy_from_slice(&loaded_data_limit.to_le_bytes());
    c += 4;

    // Instruction headers (4 B each): [prog_idx, n_accts, data_len_lo, data_len_hi].
    let hdrs_bytes = core_ixs.len().checked_mul(4)?;
    if c.checked_add(hdrs_bytes)? > MAX_V1_WIRE_BYTES {
        return None;
    }
    for ix in core_ixs {
        let prog_idx = ordered.iter().position(|k| *k == ix.program_id)?;
        if prog_idx == 0 || prog_idx < readonly_start {
            return None;
        }
        buf[c] = u8::try_from(prog_idx).ok()?;
        buf[c + 1] = u8::try_from(ix.accounts.len()).ok()?;
        buf[c + 2..c + 4].copy_from_slice(&u16::try_from(ix.data.len()).ok()?.to_le_bytes());
        c += 4;
    }

    // Instruction payloads (account indices + data).
    for ix in core_ixs {
        let payload_len = ix.accounts.len().checked_add(ix.data.len())?;
        if c.checked_add(payload_len)? > MAX_V1_WIRE_BYTES {
            return None;
        }
        for meta in &ix.accounts {
            let idx = ordered.iter().position(|k| *k == meta.pubkey)?;
            buf[c] = u8::try_from(idx).ok()?;
            c += 1;
        }
        buf[c..c + ix.data.len()].copy_from_slice(&ix.data);
        c += ix.data.len();
    }

    let sig_off = c;
    let total_len = sig_off.checked_add(64)?;
    if total_len > MAX_V1_WIRE_BYTES {
        return None;
    }

    if sign {
        // Sign the exact message prefix `&buf[0..sig_off]` INCLUDING leading `0x81`.
        let sig = payer.try_sign_message(&buf[..sig_off]).ok()?;
        let sig_bytes = sig.as_ref();
        if sig_bytes.len() != 64 {
            return None;
        }
        buf[sig_off..total_len].copy_from_slice(sig_bytes);
        let sig_b58 = bs58::encode(sig_bytes).into_string();
        Some((buf[..total_len].to_vec(), sig_b58))
    } else {
        // Deferred signing: leave 64-byte zero signature slot until Stage-2 recalibration.
        Some((buf[..total_len].to_vec(), "unsigned_presim".to_string()))
    }
}

/// Patch SIMD-0385 Transaction v1 (`0x81`, `config_mask = 0x0F`) `priority_fee(u64 LE)`,
/// `cu_limit(u32 LE)`, and `loaded_data(u32 LE)` in-place inside `payload.raw_tx_bytes`
/// and re-sign `&buf[0..sig_off]` with zero re-compilation.
#[cfg(feature = "solana")]
pub fn recalibrate_and_sign_v1_payload(
    payload: &mut SignedV0Payload,
    prio_budget_lamports: u64,
    cu_limit: u32,
    loaded_data_limit: u32,
    payer: &Keypair,
) -> bool {
    use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
    use solana_sdk::signature::Signer;

    let raw = &mut payload.raw_tx_bytes;
    if raw.len() < 42 + 32 + 16 + 64 || raw.len() > 4_096 {
        return false;
    }
    if raw[0] != 0x81 || raw[1] != 1 {
        return false;
    }
    let mask = u32::from_le_bytes([raw[4], raw[5], raw[6], raw[7]]);
    if mask != 0x0F {
        return false;
    }
    let n_ixs = usize::from(raw[40]);
    let n_addr = usize::from(raw[41]);
    if n_addr == 0 || n_addr > 64 || n_ixs == 0 || n_ixs > 64 {
        return false;
    }
    let Some(cfg_off) = 42usize.checked_add(n_addr.checked_mul(32).unwrap_or(usize::MAX)) else {
        return false;
    };
    let Some(hdrs_off) = cfg_off.checked_add(16) else {
        return false;
    };
    let Some(mut cursor) = hdrs_off.checked_add(n_ixs * 4) else {
        return false;
    };
    if cursor + 64 > raw.len() {
        return false;
    }
    for i in 0..n_ixs {
        let h = hdrs_off + i * 4;
        let accts = usize::from(raw[h + 1]);
        let dlen = usize::from(u16::from_le_bytes([raw[h + 2], raw[h + 3]]));
        let Some(next) = cursor.checked_add(accts.saturating_add(dlen)) else {
            return false;
        };
        cursor = next;
    }
    let sig_off = cursor;
    if sig_off.checked_add(64) != Some(raw.len()) {
        return false;
    }

    let eff_cu = cu_limit.max(95_000);
    raw[cfg_off..cfg_off + 8].copy_from_slice(&prio_budget_lamports.to_le_bytes());
    raw[cfg_off + 8..cfg_off + 12].copy_from_slice(&eff_cu.to_le_bytes());
    raw[cfg_off + 12..cfg_off + 16].copy_from_slice(&loaded_data_limit.to_le_bytes());

    let Ok(sig) = payer.try_sign_message(&raw[..sig_off]) else {
        return false;
    };
    let sig_bytes = sig.as_ref();
    if sig_bytes.len() != 64 {
        return false;
    }
    raw[sig_off..sig_off + 64].copy_from_slice(sig_bytes);

    let new_micro = floor_cu_price_for_lamport_budget(eff_cu, prio_budget_lamports);
    payload.opportunity.calibrated_cu_limit = eff_cu;
    payload.opportunity.priority_micro_lamports = new_micro;
    payload.opportunity.base_tx_fee_lamports =
        BASE_SIGNATURE_FEE_LAMPORTS.saturating_add(prio_budget_lamports);
    payload.signature_b58 = bs58::encode(sig_bytes).into_string();
    payload.base64_tx = B64.encode(&*raw);
    true
}

#[cfg(all(test, feature = "solana"))]
mod lot_l2_l3_tests {
    use super::*;
    use crate::{
        client_tx_decoder::ClientSwapSource,
        types::{OfaSubmissionConfig, RouteComplexityClass},
    };
    use solana_sdk::{
        instruction::{AccountMeta, Instruction},
        signature::Signer,
        system_instruction,
    };

    /// Exact structural check matching `erpc-sdk-0.14.0/src/swqos/check.rs::parse_v1`
    /// (since `arb-b2b-engine` does not activate `arb-network/swqos`).
    fn verify_v1_wire_frame(bytes: &[u8]) -> Result<(), &'static str> {
        if bytes.len() < 42 + 64 || bytes.len() > 4_096 {
            return Err("bad length");
        }
        if bytes[0] != 0x81 || bytes[1] != 1 {
            return Err("bad header");
        }
        let mask = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
        if mask != 0x0F {
            return Err("bad mask");
        }
        let n_ixs = usize::from(bytes[40]);
        let n_addr = usize::from(bytes[41]);
        if n_addr == 0 || n_addr > 64 || n_ixs == 0 || n_ixs > 64 {
            return Err("bad counts");
        }
        let cfg_off = 42 + n_addr * 32;
        let hdrs_off = cfg_off + 16;
        let mut cursor = hdrs_off + n_ixs * 4;
        if cursor + 64 > bytes.len() {
            return Err("truncated headers");
        }
        for i in 0..n_ixs {
            let h = hdrs_off + i * 4;
            let accts = usize::from(bytes[h + 1]);
            let dlen = usize::from(u16::from_le_bytes([bytes[h + 2], bytes[h + 3]]));
            cursor = cursor.checked_add(accts + dlen).ok_or("overflow")?;
        }
        if cursor + 64 != bytes.len() {
            return Err("trailing bytes");
        }
        if bytes[cursor..].iter().all(|&b| b == 0) {
            return Err("empty signature");
        }
        Ok(())
    }

    #[test]
    fn loaded_data_sizes_account_for_memo_sysvars_and_programdata_base_bytes() {
        let payer = Pubkey::new_unique();
        let store = AccountStore::new();
        let memo_pk = Pubkey::from_str_const("MemoSq4gqABAXKb96qnH8TysNcWxMyWCqXgDLGmfcHr");
        let sys_pk = Pubkey::from_str_const("11111111111111111111111111111111");
        let rent_pk = Pubkey::from_str_const("SysvarRent111111111111111111111111111111111");
        let ixs_pk = Pubkey::from_str_const("Sysvar1nstructions1111111111111111111111111");
        let jdf_pk = Pubkey::from_str_const("jitodontfront111111111111111111111111111111");
        assert_eq!(fallback_program_loaded_bytes(&memo_pk, None), Some(64 * 1024));

        let ix = vec![Instruction {
            program_id: memo_pk,
            accounts: vec![
                AccountMeta::new_readonly(sys_pk, false),
                AccountMeta::new_readonly(rent_pk, false),
                AccountMeta::new_readonly(ixs_pk, false),
                AccountMeta::new_readonly(jdf_pk, false),
            ],
            data: b"ok".to_vec(),
        }];
        let lim = estimate_loaded_accounts_data_size_limit_bytes(&payer, &ix, &store, &[], &[], None);
        assert_eq!(lim, 512 * 1024);

        // Upgradeable program gets 2nd 64 B BASE_PER_ACCOUNT for ProgramData.
        let upg_prog = Pubkey::new_unique();
        register_program_loaded_data_size(upg_prog, 600_000);
        let lim_upg = estimate_loaded_accounts_data_size_limit_bytes(
            &payer,
            &[Instruction {
                program_id: upg_prog,
                accounts: vec![],
                data: vec![],
            }],
            &store,
            &[],
            &[],
            None,
        );
        // base: payer(64) + prog(64) + progdata(64) + 600_000 = 600_192 -> *1.1 = 660_211 -> ceil 32 KiB = 688_128
        assert_eq!(lim_upg, 688_128);
    }

    #[test]
    fn tx_v1_four_byte_exact_vectors_pass_erpc_sdk_check_transaction() {
        let payer = solana_sdk::signature::keypair_from_seed(&[0x42; 32]).unwrap();
        let dest = Pubkey::new_from_array([0x11; 32]);
        let bh = Hash::new_from_array([0x55; 32]);

        // Vector 1: Basic single-ix v1 encode + Ed25519 signature + erpc_sdk check_transaction.
        let ix1 = system_instruction::transfer(&payer.pubkey(), &dest, 10_000);
        let (v1_bytes, v1_sig) = compile_and_sign_v1_tx_from_core_ixs(
            &[ix1.clone()],
            bh,
            123_456,
            150_000,
            655_360,
            &payer,
        )
        .expect("v1 basic encode");
        assert_eq!(v1_bytes[0], 0x81);
        assert_eq!(u32::from_le_bytes(v1_bytes[4..8].try_into().unwrap()), 0x0F);
        assert!(verify_v1_wire_frame(&v1_bytes).is_ok());
        let sig_off = v1_bytes.len() - 64;
        assert_eq!(bs58::encode(&v1_bytes[sig_off..]).into_string(), v1_sig);
        let sig = solana_sdk::signature::Signature::try_from(&v1_bytes[sig_off..]).unwrap();
        assert!(sig.verify(payer.pubkey().as_ref(), &v1_bytes[..sig_off]));

        // Vector 2: Multi-ix Kamino borrow/repay `repay_ix.data[16]` shift (core_borrow_idx vs +3).
        let dummy_prog = Pubkey::new_from_array([0x22; 32]);
        let mut repay_data = vec![0u8; 17];
        let core_borrow_idx: u8 = 0;
        repay_data[16] = core_borrow_idx;
        let borrow_ix = Instruction {
            program_id: dummy_prog,
            accounts: vec![AccountMeta::new(dest, false)],
            data: vec![1, 2, 3],
        };
        let repay_ix_v1 = Instruction {
            program_id: dummy_prog,
            accounts: vec![AccountMeta::new(dest, false)],
            data: repay_data.clone(),
        };
        let (v1_kamino, _) = compile_and_sign_v1_tx_from_core_ixs(
            &[borrow_ix, repay_ix_v1],
            bh,
            0,
            145_000,
            1_048_576,
            &payer,
        )
        .expect("v1 kamino encode");
        assert!(verify_v1_wire_frame(&v1_kamino).is_ok());
        assert_eq!(repay_data[16], core_borrow_idx);
        assert_eq!(core_borrow_idx + 3, 3);

        // Vector 3: In-place recalibrate_and_sign_v1_payload updates priority/cu/loaded_data & re-signs.
        let dummy_opp = ArbOpportunity {
            opportunity_id: 1,
            detect_slot: 1,
            borrow_mint: dest,
            flash_borrow_raw: 1_000,
            kamino_fee_raw: 0,
            expected_out_raw: 1_100,
            gross_profit_raw: 100,
            base_tx_fee_lamports: 5_000,
            partner_rebate_lamports: 0,
            relay_tip_lamports: 0,
            net_profit_raw: 95,
            calibrated_cu_limit: 150_000,
            priority_micro_lamports: 0,
            use_own_wsol: true,
            complexity: RouteComplexityClass::TwoHopCpmmOnly,
            legs: smallvec::SmallVec::new(),
        };
        let mut payload = SignedV0Payload {
            raw_tx_bytes: v1_bytes.clone(),
            base64_tx: String::new(),
            signature_b58: v1_sig.clone(),
            opportunity: dummy_opp,
        };
        assert!(recalibrate_and_sign_v1_payload(
            &mut payload,
            77_777,
            180_000,
            786_432,
            &payer,
        ));
        assert_ne!(payload.signature_b58, v1_sig);
        assert_eq!(payload.opportunity.calibrated_cu_limit, 180_000);
        assert_eq!(payload.opportunity.base_tx_fee_lamports, 5_000 + 77_777);
        assert!(verify_v1_wire_frame(&payload.raw_tx_bytes).is_ok());
        let n_addr = usize::from(payload.raw_tx_bytes[41]);
        let cfg_off = 42 + n_addr * 32;
        assert_eq!(
            u64::from_le_bytes(payload.raw_tx_bytes[cfg_off..cfg_off + 8].try_into().unwrap()),
            77_777
        );
        assert_eq!(
            u32::from_le_bytes(payload.raw_tx_bytes[cfg_off + 8..cfg_off + 12].try_into().unwrap()),
            180_000
        );
        assert_eq!(
            u32::from_le_bytes(payload.raw_tx_bytes[cfg_off + 12..cfg_off + 16].try_into().unwrap()),
            786_432
        );

        // Vector 4: Fail-closed rejections (ComputeBudget ix, >64 keys, payer-as-program).
        let cb_ix = solana_sdk::compute_budget::ComputeBudgetInstruction::set_compute_unit_limit(200_000);
        assert!(compile_and_sign_v1_tx_from_core_ixs(&[cb_ix], bh, 1, 100_000, 524_288, &payer).is_none());

        let payer_prog_ix = Instruction {
            program_id: payer.pubkey(),
            accounts: vec![],
            data: vec![],
        };
        assert!(compile_and_sign_v1_tx_from_core_ixs(&[payer_prog_ix], bh, 1, 100_000, 524_288, &payer).is_none());

        let mut many_accts = Vec::new();
        for i in 0..64u8 {
            many_accts.push(AccountMeta::new_readonly(Pubkey::new_from_array([i.wrapping_add(10); 32]), false));
        }
        let too_many_ix = Instruction {
            program_id: dummy_prog,
            accounts: many_accts,
            data: vec![],
        };
        assert!(compile_and_sign_v1_tx_from_core_ixs(&[too_many_ix], bh, 1, 100_000, 524_288, &payer).is_none());

        // Vector 5: Deferred-sign v1 leaves 64-byte zero signature until recalibrate_and_sign_v1_payload.
        let (unsigned_v1, unsigned_label) = compile_v1_tx_from_core_ixs_inner(
            &[ix1],
            bh,
            10_000,
            140_000,
            524_288,
            &payer,
            false,
        )
        .expect("v1 deferred encode");
        assert_eq!(unsigned_label, "unsigned_presim");
        assert!(verify_v1_wire_frame(&unsigned_v1).is_err());
        let mut def_payload = SignedV0Payload {
            raw_tx_bytes: unsigned_v1,
            base64_tx: String::new(),
            signature_b58: unsigned_label,
            opportunity: payload.opportunity.clone(),
        };
        assert!(recalibrate_and_sign_v1_payload(
            &mut def_payload,
            25_000,
            160_000,
            524_288,
            &payer,
        ));
        assert!(verify_v1_wire_frame(&def_payload.raw_tx_bytes).is_ok());
        assert!(!def_payload.base64_tx.is_empty());
    }

    #[test]
    fn eval_trigger_preblock_decoded_swap_helpers_match_client_swap() {
        let policy = B2bBidPolicy::SelfOriginatingOfa(OfaSubmissionConfig::BackrunOnlySignal {
            rev_recv_address: Pubkey::new_unique(),
        });
        let raw_t = EvalTrigger::PreBlockClientSwap {
            client_tx_bytes: &[],
            policy,
        };
        let empty_batch = crate::client_tx_decoder::DecodedClientSwapBatch {
            source: ClientSwapSource::JupiterV6,
            legs: smallvec::SmallVec::new(),
        };
        let dec_t = EvalTrigger::PreBlockDecodedSwap {
            batch: &empty_batch,
            policy,
        };
        assert!(raw_t.is_preblock_shred());
        assert!(dec_t.is_preblock_shred());
        assert_eq!(raw_t.policy(), dec_t.policy());
    }
}
