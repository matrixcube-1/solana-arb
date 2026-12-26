//! `frankfurt_b2b_engine` — Turnkey Production Orchestrator for the Pure-Integer (`0-ULP`)
//! Frankfurt B2B WebSocket Solver & Dual-Mode Kolibrio OFA Kamino V0 Engine.
//!
//! Wires all 8 production runtime seams end-to-end without touching the legacy `src/main.rs` core:
//! 1. `[b2b]` TOML config + `arb_rt::init_rt` (`mlockall` with `RLIMIT_MEMLOCK`/`CAP_IPC_LOCK` guard,
//!    `SCHED_FIFO` brain core with graceful `CAP_SYS_NICE` fallback, `SCHED_OTHER` workers)
//! 2. Dedicated OS-thread `arb-monitor` WAL/SQLite journal (with `SIGTERM`/`SIGINT` `fdatasync` flush)
//!    & periodic zero-float TUI dashboard
//! 3. Dual-hub `KaminoReservePair` (`WSOL` + `USDC`), `SharedPoolUniverse`, `AccountStore` (with PumpSwap),
//!    `ShredDirtySet` (`131,072` buckets), and `LockFreeWarmAltCache` (`S+1` warmup)
//! 4. Off-core `GraphCurator` (`PinaxTokenApiSource` + RPC Stage-2 hydration -> `ArcSwap<PoolUniverse>`
//!    -> dynamic Yellowstone/ERPC `new_vaults_tx` subscription)
//! 5. Geyser `AccountStore` consumer + differential `EvalTrigger::MintUpdated` -> `solve_and_build_v0`
//!    -> `OfaDualModeHttpTransport` (strictly skipping live HTTP broadcast when `dry_run = true`)
//! 6. Background `alt_miss_rx` ALT warmer (strictly skipping on-chain ALT TXs when `dry_run = true`)
//!    & `Confirmed` blockhash safety refresher
//! 7. Concurrent `TCP_NODELAY` supervised B2B WebSocket sessions (`Kolibrio`, `FLOWRA 200ms OOA`,
//!    `Frankfurt 80/20 Tx Senders`) -> `EvalTrigger::PreBlockClientSwap` -> `< 2 ms` V0 WS reply
//!    (strictly skipping live WS replies when `dry_run = true`)
//! 8. Off-core on-chain signature reconciler (`getSignatureStatuses` -> `ExecutionReconciled`)
//!    + `--check-only [CONFIG_PATH]` zero-network pre-flight CLI verifier.

use anyhow::{bail, Context, Result};
use arb_b2b_engine::blackbox_v0::{
    collect_prioritized_alt_keys, derive_pumpswap_fee_accounts, estimate_realistic_v0_tx_bytes,
    CachedStaticAltSnapshot, CandidateFrequencyTracker, PoolWinRateTracker,
};
use arb_b2b_engine::{
    build_synthetic_preblock_victim_v0_from_batch, compute_predicted_post_swap_vaults_from_batch,
    decode_client_swaps_option_b_with_arc_alts_and_store, encode_unsigned_sim_v0_base64,
    extract_v0_alt_table_keys, for_each_v0_alt_resolved_key_arc, new_shared_pool_universe,
    recalibrate_and_sign_v0_payload, recalibrate_and_sign_v1_payload,
    reconcile_post_sim_swqos_prio_budget, solve_and_build_v0_multi_rail_stage2a,
    solve_and_build_v0_multi_rail_stage2a_with_profile_and_cache,
    solve_and_build_v0_with_relay_and_router_with_client_alts,
    v0_tx_has_unresolved_writable_alt_arc, verify_v1_wire_frame, ArbOpportunity, B2bBidPolicy,
    ClientSwapSource, EvalTrigger, ExecutableDex, OfaSubmissionConfig, PoolStateEnum, PoolUniverse,
    SharedPoolUniverse, ShredRejectReason, ShredSolveProfile, SignedV0Payload, SolverConfigInt,
    Stage2aExecutionPolicy, SwqosBuildConfig, BLOCKRAZOR_CANNIBAL_GUARD_MAX_PRIO_LAMPORTS,
    BLOCKRAZOR_GEYSER_MAX_PRIORITY_FEE_LAMPORTS, BLOCKRAZOR_MAX_PRIORITY_FEE_LAMPORTS,
    DEFAULT_CALIBRATED_REBATE_BPS, KAMINO_DEFAULT_FEE_PPM, SYSVAR_CLOCK_B58,
};
use arb_config::{
    AppConfig, B2bOfaConfig, B2bWsPartnerConfig, DEFAULT_SLOT_DURATION_MS, SOL_MINT, USDC_MINT,
};
use arb_executor::alt_manager::ALT_DEACTIVATION_COOLDOWN_SLOTS;
use arb_executor::{
    estimate_alt_provisioning_cost_lamports, kamino_flash, load_keypair_path,
    max_affordable_alt_keys, parse_onchain_alt_account_readonly, AltManager,
    LockFreeWarmAltCache, WarmAltSnapshot, ALT_MAX_ADDRESSES, ALT_TX_FEE_LAMPORTS,
    EXTEND_WIRE_SAFE_BATCH, MAX_TX_SIZE,
};
use arb_gate::RiskManager;
use arb_graph_curator::{
    decode_onchain_pool_topology, CuratorFilterConfig, GeyserDiscoveredPoolHint, GraphCurator,
    PinaxTokenApiSource, PoolDiscoverySource, SharedGeyserDiscoveredPools,
};
use arb_monitor::{
    render_hft_tui_frame, spawn_offcore_telemetry_worker, TelemetryEvent, TelemetryHandle,
    TelemetryWorkerConfig,
};
use arb_network::{
    erpc_tip_recipient_bytes, for_each_shred_tx, global_confirmed_blockhash_cache,
    run_erpc_leader_slots_poller, run_leader_schedule_poller_with_fallback,
    run_udp_shreds_receiver, run_shredstream_with_shutdown, ShredUdpConfig, ShredUdpRecoveryMode,
    ShredUdpStats,
    run_yellowstone_stream_with_control, BlockrazorClient, ErpcSwqosRail,
    ExactAccountUpdate, ExactFeedControl, LeaderClientKind, LeaderScheduleTracker, PoolUpdate,
    ShredBatch, ShredDirtySet, VaultFeed, DEFAULT_JITO_VALIDATORS_URL,
};
use arb_svm_sim::{
    project_mainnet_cu_limit, InRamSvmOutcome, InRamSvmSimulator, ATA_PROGRAM_ID,
    SIM_MEASURE_CU_CAP, SPL_TOKEN_PROGRAM_ID, SYNTH_PREBLOCK_VICTIM_PK, TOKEN_2022_PROGRAM_ID,
};
use arb_ofa_b2b::{
    prepare_outbound_b2b_reply, B2bPartnerKind, B2bWsSessionConfig, KolibrioBroadcastMode,
    KolibrioQueryOptions, OfaAndB2bTransport, OfaDualModeHttpTransport, OfaProviderFlavor,
};
use arb_quote_exact::pumpswap::{
    PUMPSWAP_FEE_CONFIG_STR, PUMPSWAP_GLOBAL_CONFIG_STR, PUMPSWAP_PROGRAM_STR,
};
use arb_quote_exact::store::{AccountStore, StreamScope};
use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use solana_client::nonblocking::rpc_client::RpcClient as NonblockingRpcClient;
use solana_sdk::address_lookup_table::AddressLookupTableAccount;
use solana_sdk::commitment_config::CommitmentConfig;
use solana_sdk::hash::Hash;
use solana_sdk::pubkey::Pubkey;
use solana_sdk::signature::{read_keypair_file, Keypair, Signature, Signer};
use solana_sdk::transaction::VersionedTransaction;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex as StdMutex, OnceLock, RwLock as StdRwLock};
use parking_lot::RwLock as PlRwLock;
use rustc_hash::{FxHashMap, FxHashSet};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::{mpsc, watch, Mutex as TokioMutex};
use tokio::task::JoinHandle;
use tracing::{debug, error, info, warn};

#[derive(Debug, Clone, PartialEq, Eq)]
enum CliMode {
    Help,
    CheckOnly { config_path: String },
    CheckSwqos { config_path: String },
    Run { config_path: String },
}

fn parse_cli_args<I>(args: I) -> Result<CliMode>
where
    I: IntoIterator<Item = String>,
{
    let mut check_only = false;
    let mut check_swqos = false;
    let mut config_path: Option<String> = None;

    for arg in args.into_iter().skip(1) {
        match arg.as_str() {
            "-h" | "--help" => return Ok(CliMode::Help),
            "--check-only" => check_only = true,
            "--check-swqos" => check_swqos = true,
            flag if flag.starts_with('-') => {
                bail!(
                    "unknown CLI flag '{}' (expected '--check-only', '--check-swqos', or '--help')",
                    flag
                );
            }
            positional => {
                if let Some(prev) = &config_path {
                    bail!(
                        "unexpected extra argument '{}' (config path already set to '{}')",
                        positional,
                        prev
                    );
                }
                config_path = Some(positional.to_string());
            }
        }
    }

    if check_only && check_swqos {
        bail!("'--check-only' and '--check-swqos' cannot be combined");
    }

    let resolved = config_path.unwrap_or_else(|| "config.toml".to_string());
    if check_only {
        Ok(CliMode::CheckOnly {
            config_path: resolved,
        })
    } else if check_swqos {
        Ok(CliMode::CheckSwqos {
            config_path: resolved,
        })
    } else {
        Ok(CliMode::Run {
            config_path: resolved,
        })
    }
}

fn print_usage() {
    println!(
        "Usage:\n  \
         frankfurt_b2b_engine [CONFIG_TOML_PATH]\n  \
         frankfurt_b2b_engine --check-only [CONFIG_TOML_PATH]\n  \
         frankfurt_b2b_engine --check-swqos [CONFIG_TOML_PATH]\n\n\
         Options:\n  \
         --check-only   Validate TOML schema, Kamino WSOL/USDC reserves, keypair, and\n                 \
                        Kolibrio/ERPC/Pinax URLs without opening any network streams.\n  \
         --check-swqos  Open the ERPC SWQoS QUIC handshake from [erpc_swqos], print\n                 \
                        identity/endpoint/handshake/RTT, close cleanly, and exit.\n  \
         -h, --help     Print this help message and exit."
    );
}

const DEFAULT_ALT_PERSIST_PATH: &str = "/var/lib/solana-arb/alt_tables.txt";
const DEFAULT_ALT_PENDING_PATH: &str = "/var/lib/solana-arb/alt_tables.pending";
const DEFAULT_ALT_DEACTIVATING_PATH: &str = "/var/lib/solana-arb/alt_tables.deactivating";
static GLOBAL_SLOT_DURATION_MS: AtomicU64 = AtomicU64::new(DEFAULT_SLOT_DURATION_MS);
const PUBLIC_SOLANA_FALLBACK_RPC: &str = "https://api.mainnet-beta.solana.com";
const MAX_MANAGED_ALTS: usize = 8;
const ATA_RENT_LAMPORTS: u64 = 1_488_440;
const TOKEN_2022_ATA_RENT_LAMPORTS: u64 = 1_574_800;
const SPL_TOKEN_PROGRAM_STR: &str = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA";
const TOKEN_2022_PROGRAM_STR: &str = "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb";
const ATA_PROGRAM_STR: &str = "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL";

#[derive(Clone)]
struct DispatchedPending {
    sig: Signature,
    sig_b58: String,
    slot: u64,
    dispatched_at: Instant,
    opp_group_key: (u64, u64),
    is_wsol: bool,
    use_own_wsol: bool,
    is_blockrazor: bool,
    is_swqos: bool,
    is_shred_source: bool,
    leg_pool_ids: arb_b2b_engine::smallvec::SmallVec<[u16; 4]>,
    expected_net_raw: u64,
    rebate_lamports: u64,
    fee_lamports: u64,
    lamports_per_1m_usdc: u64,
    get_tx_retries: u8,
    out_atas: Vec<Pubkey>,
}

struct PoolFeeRing {
    samples: std::collections::VecDeque<(u64, u64)>, // (slot, eff_micro_per_cu)
    cap: usize,
    ttl_slots: u64,
}

impl PoolFeeRing {
    fn new(cap: usize, ttl_slots: u64) -> Self {
        let eff_cap = cap.clamp(8, 64);
        Self {
            samples: std::collections::VecDeque::with_capacity(eff_cap),
            cap: eff_cap,
            ttl_slots,
        }
    }

    fn record_sample_at_slot(&mut self, slot: u64, micro_per_cu: u64) {
        if micro_per_cu == 0 {
            return;
        }
        while let Some(&(s, _)) = self.samples.front() {
            if slot > 0 && s > 0 && slot.saturating_sub(s) > self.ttl_slots {
                self.samples.pop_front();
            } else {
                break;
            }
        }
        if self.samples.len() >= self.cap {
            self.samples.pop_front();
        }
        self.samples.push_back((slot, micro_per_cu));
    }

    /// Winsorized p90 `µL/CU` rate resisting single-sample spoofing spikes (`> 3x` median)
    /// and evicting entries older than `ttl_slots` when `cur_slot > 0`.
    fn winsorized_p90_micro_per_cu_at_slot(&self, cur_slot: u64) -> u64 {
        let mut sorted: Vec<u64> = self
            .samples
            .iter()
            .filter(|(s, _)| {
                cur_slot == 0 || *s == 0 || cur_slot.saturating_sub(*s) <= self.ttl_slots
            })
            .map(|(_, rate)| *rate)
            .collect();
        if sorted.is_empty() {
            return 0;
        }
        sorted.sort_unstable();
        let median = sorted[sorted.len() / 2];
        let ceil = median.saturating_mul(3).max(median);
        for v in &mut sorted {
            if *v > ceil {
                *v = ceil;
            }
        }
        let idx = (sorted.len().saturating_sub(1) * 9) / 10;
        sorted[idx]
    }
}

/// Sharded per-pool priority-fee rate oracle (`µL/CU`) eliminating cross-pool fee pollution.
struct PoolFeeOracle {
    rings: HashMap<u16, PoolFeeRing>,
    cap: usize,
    ttl_slots: u64,
    epoch_id: u64,
}

impl PoolFeeOracle {
    fn new(cap: usize) -> Self {
        Self {
            rings: HashMap::with_capacity(256),
            cap: cap.clamp(8, 64),
            ttl_slots: 64,
            epoch_id: 0,
        }
    }

    fn sync_epoch(&mut self, epoch_id: u64) {
        if epoch_id != 0 && self.epoch_id != 0 && self.epoch_id != epoch_id {
            self.rings.clear();
        }
        if epoch_id != 0 {
            self.epoch_id = epoch_id;
        }
    }

    fn record_sample_for_pools(&mut self, slot: u64, pool_ids: &[u16], micro_per_cu: u64) {
        if micro_per_cu == 0 || pool_ids.is_empty() {
            return;
        }
        if self.rings.len() > 4_096 && slot > 0 {
            let ttl = self.ttl_slots;
            self.rings.retain(|_, r| {
                r.samples
                    .back()
                    .is_some_and(|&(s, _)| s == 0 || slot.saturating_sub(s) <= ttl)
            });
        }
        let cap = self.cap;
        let ttl_slots = self.ttl_slots;
        for &pool_id in pool_ids {
            self.rings
                .entry(pool_id)
                .or_insert_with(|| PoolFeeRing::new(cap, ttl_slots))
                .record_sample_at_slot(slot, micro_per_cu);
        }
    }

    /// Return the highest per-pool winsorized p90 priority-fee rate (`µL/CU`) across `pool_ids`.
    #[cfg_attr(not(test), allow(dead_code))]
    fn winsorized_p90_micro_per_cu_for_pools(&self, cur_slot: u64, pool_ids: &[u16]) -> u64 {
        self.winsorized_p90_micro_per_cu_for_pools_in_epoch(0, cur_slot, pool_ids)
    }

    /// Epoch-checked per-pool winsorized p90 priority-fee rate (`µL/CU`), returning `0` if
    /// `epoch_id` has rolled over before any new-epoch Shred sample has cleared stale `pool_id`s.
    fn winsorized_p90_micro_per_cu_for_pools_in_epoch(
        &self,
        epoch_id: u64,
        cur_slot: u64,
        pool_ids: &[u16],
    ) -> u64 {
        if epoch_id != 0 && self.epoch_id != 0 && self.epoch_id != epoch_id {
            return 0;
        }
        let mut max_p90 = 0u64;
        for &pool_id in pool_ids {
            if let Some(ring) = self.rings.get(&pool_id) {
                let p90 = ring.winsorized_p90_micro_per_cu_at_slot(cur_slot);
                if p90 > max_p90 {
                    max_p90 = p90;
                }
            }
        }
        max_p90
    }
}

#[inline]
fn is_simd0170_builtin_program(prog: &[u8]) -> bool {
    const BUILTINS: [[u8; 32]; 13] = [
        Pubkey::from_str_const("ComputeBudget111111111111111111111111111111").to_bytes(),
        Pubkey::from_str_const("11111111111111111111111111111111").to_bytes(),
        Pubkey::from_str_const("AddressLookupTab1e1111111111111111111111111").to_bytes(),
        Pubkey::from_str_const("Ed25519SigVerify111111111111111111111111111").to_bytes(),
        Pubkey::from_str_const("KeccakSecp256k11111111111111111111111111111").to_bytes(),
        Pubkey::from_str_const("Secp256r1SigVerify1111111111111111111111111").to_bytes(),
        Pubkey::from_str_const("Vote111111111111111111111111111111111111111").to_bytes(),
        Pubkey::from_str_const("Stake11111111111111111111111111111111111111").to_bytes(),
        Pubkey::from_str_const("Config1111111111111111111111111111111111111").to_bytes(),
        Pubkey::from_str_const("BPFLoaderUpgradeab1e11111111111111111111111").to_bytes(),
        Pubkey::from_str_const("BPFLoader2111111111111111111111111111111111").to_bytes(),
        Pubkey::from_str_const("BPFLoader1111111111111111111111111111111111").to_bytes(),
        Pubkey::from_str_const("LoaderV411111111111111111111111111111111111").to_bytes(),
    ];
    BUILTINS.iter().any(|b| b.as_slice() == prog)
}

/// Zero-RPC extraction of `(priority_fee_lamports, eff_micro_per_cu)` from SIMD-0385 v1 (`0x81`),
/// v0 (`0x80`), or Legacy wire TX using exact SIMD-0170 CU limits (dropping samples with `cu_limit < 1_000`).
fn extract_tx_priority_fee_and_micro_per_cu(raw_tx: &[u8]) -> Option<(u64, u64)> {
    const MIN_VALID_CU_LIMIT: u64 = 1_000;
    const MAX_VALID_CU_LIMIT: u64 = 1_400_000;
    const SIMD0170_BUILTIN_CU: u64 = 3_000;
    const SIMD0170_NON_BUILTIN_CU: u64 = 200_000;

    if raw_tx.first() == Some(&0x81) {
        let n_sigs = usize::from(*raw_tx.get(1)?);
        let mask = u32::from_le_bytes(raw_tx.get(4..8)?.try_into().ok()?);
        if n_sigs == 0 || n_sigs > 64 || (mask & !0x1F) != 0 || (mask & 0b11) != 0b11 {
            return None;
        }
        let n_ixs = usize::from(*raw_tx.get(40)?);
        let n_addr = usize::from(*raw_tx.get(41)?);
        if n_addr == 0 || n_addr > 64 || n_sigs > n_addr || n_ixs > 64 {
            return None;
        }
        let cfg_off = 42usize.checked_add(n_addr.checked_mul(32)?)?;
        let cfg_len = (mask.count_ones() as usize).checked_mul(4)?;
        let hdrs_off = cfg_off.checked_add(cfg_len)?;
        let min_frame_len = hdrs_off
            .checked_add(n_ixs.checked_mul(4)?)?
            .checked_add(n_sigs.checked_mul(64)?)?;
        if raw_tx.len() < min_frame_len {
            return None;
        }
        let fee = u64::from_le_bytes(raw_tx.get(cfg_off..cfg_off + 8)?.try_into().ok()?);
        if fee == 0 {
            return None;
        }
        let cu_limit = if (mask & 0x04) != 0 {
            u64::from(u32::from_le_bytes(
                raw_tx.get(cfg_off + 8..cfg_off + 12)?.try_into().ok()?,
            ))
        } else {
            let mut default_cu = 0u64;
            for i in 0..n_ixs {
                let prog_idx = usize::from(*raw_tx.get(hdrs_off.checked_add(i * 4)?)?);
                if prog_idx >= n_addr {
                    return None;
                }
                let ko = 42 + prog_idx * 32;
                let prog_bytes = raw_tx.get(ko..ko + 32)?;
                let step = if is_simd0170_builtin_program(prog_bytes) {
                    SIMD0170_BUILTIN_CU
                } else {
                    SIMD0170_NON_BUILTIN_CU
                };
                default_cu = default_cu.saturating_add(step).min(MAX_VALID_CU_LIMIT);
            }
            default_cu
        };
        if !(MIN_VALID_CU_LIMIT..=MAX_VALID_CU_LIMIT).contains(&cu_limit) {
            return None;
        }
        let micro_per_cu = ((u128::from(fee) * 1_000_000) / u128::from(cu_limit))
            .min(u128::from(u64::MAX)) as u64;
        return (micro_per_cu > 0).then_some((fee, micro_per_cu));
    }
    // Parse v0 / Legacy ComputeBudget SetComputeUnitLimit (tag 2) + SetComputeUnitPrice (tag 3)
    // with exact SIMD-0170 default CU budget when SetComputeUnitLimit is omitted.
    const CB_BYTES: [u8; 32] =
        Pubkey::from_str_const("ComputeBudget111111111111111111111111111111").to_bytes();
    let mut c = 0usize;
    let n_sigs = arb_network::shred_dirty::read_compact_u16(raw_tx, &mut c)?;
    if n_sigs == 0 || n_sigs > 64 {
        return None;
    }
    c = c.checked_add(n_sigs.checked_mul(64)?)?;
    let first_msg_byte = *raw_tx.get(c)?;
    if (first_msg_byte & 0x80) != 0 {
        if first_msg_byte != 0x80 {
            return None;
        }
        c += 1;
    }
    c = c.checked_add(3)?;
    let n_keys = arb_network::shred_dirty::read_compact_u16(raw_tx, &mut c)?;
    if n_keys == 0 || n_keys > 256 {
        return None;
    }
    let keys_start = c;
    c = c.checked_add(n_keys.checked_mul(32)?)?.checked_add(32)?;
    let n_ixs = arb_network::shred_dirty::read_compact_u16(raw_tx, &mut c)?;
    if n_ixs == 0 || n_ixs > 64 {
        return None;
    }
    let mut explicit_cu_limit: Option<u64> = None;
    let mut cu_price_micro: Option<u64> = None;
    let mut simd0170_default_cu: u64 = 0;
    for _ in 0..n_ixs {
        let pid_idx = usize::from(*raw_tx.get(c)?);
        c += 1;
        if pid_idx >= n_keys {
            return None;
        }
        let a_len = arb_network::shred_dirty::read_compact_u16(raw_tx, &mut c)?;
        c = c.checked_add(a_len)?;
        let d_len = arb_network::shred_dirty::read_compact_u16(raw_tx, &mut c)?;
        let data = raw_tx.get(c..c.checked_add(d_len)?)?;
        c += d_len;
        let ko = keys_start + pid_idx * 32;
        let prog_bytes = raw_tx.get(ko..ko + 32)?;
        let step_cu = if is_simd0170_builtin_program(prog_bytes) {
            SIMD0170_BUILTIN_CU
        } else {
            SIMD0170_NON_BUILTIN_CU
        };
        simd0170_default_cu = simd0170_default_cu
            .saturating_add(step_cu)
            .min(MAX_VALID_CU_LIMIT);
        if prog_bytes == &CB_BYTES[..] {
            if data.len() == 5 && data[0] == 2 {
                if explicit_cu_limit.is_some() {
                    return None;
                }
                explicit_cu_limit = Some(u64::from(u32::from_le_bytes(data[1..5].try_into().ok()?)));
            } else if data.len() == 9 && data[0] == 3 {
                if cu_price_micro.is_some() {
                    return None;
                }
                cu_price_micro = Some(u64::from_le_bytes(data[1..9].try_into().ok()?));
            }
        }
    }
    let cu_limit = explicit_cu_limit.unwrap_or(simd0170_default_cu);
    if !(MIN_VALID_CU_LIMIT..=MAX_VALID_CU_LIMIT).contains(&cu_limit) {
        return None;
    }
    let micro = cu_price_micro?;
    if micro == 0 {
        return None;
    }
    let fee = ((u128::from(cu_limit) * u128::from(micro)).div_ceil(1_000_000))
        .min(u128::from(u64::MAX)) as u64;
    if fee == 0 {
        return None;
    }
    let eff_micro_per_cu = ((u128::from(fee) * 1_000_000) / u128::from(cu_limit))
        .min(u128::from(u64::MAX)) as u64;
    (eff_micro_per_cu > 0).then_some((fee, eff_micro_per_cu))
}

/// Encode a `0x81` Transaction v1 for `simulateTransaction`: prefer the unsigned `v0` twin when
/// it fits `<= 1_232 B` (`encode_unsigned_sim_v0_base64`), falling back cleanly to native `0x81`
/// base64 (Agave 4.2+) when the `v0` twin exceeds `1_232 B` or is unavailable.
#[inline]
fn resolve_v1_rpc_sim_base64(
    raw_tx_bytes: &[u8],
    v0_twin: Option<&VersionedTransaction>,
) -> String {
    v0_twin
        .and_then(|v| match &v.message {
            solana_sdk::message::VersionedMessage::V0(m) => {
                encode_unsigned_sim_v0_base64(m.clone())
            }
            _ => None,
        })
        .unwrap_or_else(|| B64.encode(raw_tx_bytes))
}

struct ShutdownSignals {
    #[cfg(unix)]
    sigterm: Option<tokio::signal::unix::Signal>,
}

impl ShutdownSignals {
    fn install() -> Self {
        #[cfg(unix)]
        {
            let sigterm =
                match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
                    Ok(s) => Some(s),
                    Err(e) => {
                        warn!(
                            "[SHUTDOWN] Failed to install Unix SIGTERM handler ({}) — falling back to Ctrl-C / kill-switch",
                            e
                        );
                        None
                    }
                };
            Self { sigterm }
        }
        #[cfg(not(unix))]
        {
            Self {}
        }
    }

    async fn recv_sigterm(&mut self) {
        #[cfg(unix)]
        {
            match self.sigterm.as_mut() {
                Some(s) => {
                    let _ = s.recv().await;
                }
                None => std::future::pending::<()>().await,
            }
        }
        #[cfg(not(unix))]
        {
            std::future::pending::<()>().await
        }
    }
}

/// Replace `{VAR}` / `${VAR}` placeholders with a syntactic token so `reqwest::Url::parse`
/// can verify scheme + host + path structure in Stage-1 `--check-only` even before secrets
/// are exported into the shell environment.
fn sanitize_placeholders_for_url_parse(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let bytes = raw.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if i + 1 < bytes.len() && bytes[i] == b'$' && bytes[i + 1] == b'{' {
            if let Some(close_rel) = raw[i + 2..].find('}') {
                let inner = &raw[i + 2..i + 2 + close_rel];
                if !inner.is_empty()
                    && inner
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '_')
                {
                    out.push_str("ENV_PLACEHOLDER");
                    i += 2 + close_rel + 1;
                    continue;
                }
            }
        }
        if bytes[i] == b'{' {
            if let Some(close_rel) = raw[i + 1..].find('}') {
                let inner = &raw[i + 1..i + 1 + close_rel];
                if !inner.is_empty()
                    && inner
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '_')
                {
                    out.push_str("ENV_PLACEHOLDER");
                    i += 1 + close_rel + 1;
                    continue;
                }
            }
        }
        let Some(ch) = raw[i..].chars().next() else {
            break;
        };
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn validate_endpoint_url(label: &str, raw_url: &str, allowed_schemes: &[&str]) -> Result<()> {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() {
        bail!("{} cannot be empty", label);
    }
    let sanitized = sanitize_placeholders_for_url_parse(trimmed);
    let parsed = reqwest::Url::parse(&sanitized).map_err(|e| {
        anyhow::anyhow!(
            "invalid URL in {} ('{}'): {}",
            label,
            arb_config::redact_url(trimmed),
            e
        )
    })?;
    if !allowed_schemes
        .iter()
        .any(|s| parsed.scheme().eq_ignore_ascii_case(s))
    {
        bail!(
            "{} must use {:?} scheme (got '{}' in '{}')",
            label,
            allowed_schemes,
            parsed.scheme(),
            arb_config::redact_url(trimmed)
        );
    }
    let host = parsed.host_str().unwrap_or("");
    if host.is_empty() {
        bail!(
            "{} is missing a hostname ('{}')",
            label,
            arb_config::redact_url(trimmed)
        );
    }
    Ok(())
}

fn collect_configured_alt_pubkeys(config: &AppConfig) -> Result<Vec<Pubkey>> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let single = config.execution.alt_table_pubkey.trim();
    if !single.is_empty() {
        let pk = Pubkey::from_str(single).with_context(|| {
            format!(
                "invalid execution.alt_table_pubkey '{}'",
                config.execution.alt_table_pubkey
            )
        })?;
        if seen.insert(pk) {
            out.push(pk);
        }
    }
    for raw in &config.execution.alt_table_pubkeys {
        let s = raw.trim();
        if s.is_empty() {
            continue;
        }
        let pk = Pubkey::from_str(s)
            .with_context(|| format!("invalid execution.alt_table_pubkeys entry '{}'", raw))?;
        if seen.insert(pk) {
            out.push(pk);
        }
    }
    Ok(out)
}

fn build_ws_session_configs(
    partners: &[B2bWsPartnerConfig],
    fallback_recipient: Pubkey,
    calibrated_bps: [u16; 4],
) -> Result<Vec<B2bWsSessionConfig>> {
    let mut out = Vec::with_capacity(partners.len());
    for (idx, p) in partners.iter().enumerate() {
        validate_endpoint_url(
            &format!("b2b.ws_partners[{idx}].ws_url"),
            &p.ws_url,
            &["ws", "wss"],
        )?;
        let kind = B2bPartnerKind::from_config_str(&p.kind).ok_or_else(|| {
            anyhow::anyhow!(
                "unknown b2b.ws_partners[{idx}].kind '{}' (expected 'kolibrio', 'flowra', or 'bilateral')",
                p.kind
            )
        })?;
        let recipient = if p.revshare_recipient.trim().is_empty() {
            fallback_recipient
        } else {
            Pubkey::from_str(p.revshare_recipient.trim()).with_context(|| {
                format!(
                    "invalid b2b.ws_partners[{idx}].revshare_recipient '{}'",
                    p.revshare_recipient
                )
            })?
        };
        let auth_bearer = p.resolve_auth_bearer();
        out.push(B2bWsSessionConfig {
            partner: kind,
            ws_url: p.ws_url.trim().to_string(),
            auth_bearer,
            default_revshare_recipient: recipient,
            calibrated_rebate_bps: calibrated_bps,
            flowra_max_rebate_bps: p.flowra_max_rebate_bps.min(9_800),
            bilateral_partner_rebate_bps: p.bilateral_partner_rebate_bps.min(9_800),
        });
    }
    Ok(out)
}

fn build_ofa_transport(
    ofa_cfg: &B2bOfaConfig,
    payer_pk: Pubkey,
    dry_run: bool,
) -> Result<Option<(Arc<OfaDualModeHttpTransport>, OfaSubmissionConfig)>> {
    if !ofa_cfg.enabled {
        return Ok(None);
    }
    let flavor = match ofa_cfg.provider.trim().to_ascii_lowercase().as_str() {
        "kolibrio" | "kolibrio_fra" | "kolibrio_ofa" => OfaProviderFlavor::KolibrioFrankfurt,
        "helius" => OfaProviderFlavor::HeliusBackrunRebate,
        "bloxroute" => OfaProviderFlavor::BloxrouteOfa,
        other => bail!(
            "unknown b2b.ofa.provider '{}' (expected 'kolibrio', 'helius', or 'bloxroute')",
            other
        ),
    };
    let endpoint_url = ofa_cfg.normalized_endpoint_url();
    validate_endpoint_url("b2b.ofa.endpoint_url", &endpoint_url, &["http", "https"])?;

    let rev_recv = if ofa_cfg.rev_recv_address.trim().is_empty() {
        payer_pk
    } else {
        Pubkey::from_str(ofa_cfg.rev_recv_address.trim()).with_context(|| {
            format!(
                "invalid b2b.ofa.rev_recv_address '{}'",
                ofa_cfg.rev_recv_address
            )
        })?
    };
    let mode = if ofa_cfg.backrun_only {
        OfaSubmissionConfig::BackrunOnlySignal {
            rev_recv_address: rev_recv,
        }
    } else {
        OfaSubmissionConfig::FullAtomicCapture {
            rev_recv_address: rev_recv,
            priority_micro_lamports: ofa_cfg.priority_micro_lamports,
        }
    };
    let auth = ofa_cfg.resolve_auth_header();
    let mut transport = OfaDualModeHttpTransport::new(
        flavor,
        endpoint_url,
        auth,
        mode,
        ofa_cfg.timeout_ms,
    )?
    .with_dry_run(dry_run);
    if flavor == OfaProviderFlavor::KolibrioFrankfurt {
        let trimmed_mode = ofa_cfg.broadcast_mode.trim();
        let atomic_broadcast_mode = if trimmed_mode.is_empty() {
            if !dry_run {
                Some(KolibrioBroadcastMode::Jito)
            } else {
                None
            }
        } else {
            let parsed = KolibrioBroadcastMode::from_query_str(trimmed_mode).ok_or_else(|| {
                anyhow::anyhow!("unknown b2b.ofa.broadcast_mode '{}'", ofa_cfg.broadcast_mode)
            })?;
            if !dry_run && parsed == KolibrioBroadcastMode::Public {
                warn!(
                    "[OFA SAFETY] Overriding b2b.ofa.broadcast_mode='public' -> 'jito' in Stage-2 Live to prevent public revert leaks"
                );
                Some(KolibrioBroadcastMode::Jito)
            } else {
                Some(parsed)
            }
        };
        OFA_LIVE_BUNDLE_SAFE.store(
            ofa_cfg.enabled
                && matches!(
                    atomic_broadcast_mode,
                    Some(
                        KolibrioBroadcastMode::Jito
                            | KolibrioBroadcastMode::BackrunOnly
                            | KolibrioBroadcastMode::Subsidy
                            | KolibrioBroadcastMode::TipsRebate
                    )
                ),
            Ordering::Release,
        );
        transport = transport.with_kolibrio_options(KolibrioQueryOptions {
            atomic_broadcast_mode,
            frontrun_protection: ofa_cfg.frontrun_protection.or(Some(true)),
            delay_ms: if ofa_cfg.backrun_only {
                ofa_cfg.delay_ms
            } else {
                ofa_cfg.delay_ms.or(Some(0))
            },
        });
    }
    Ok(Some((Arc::new(transport), mode)))
}

/// Dual master gate: live execution is armed ONLY when `dry_run = false` AND `live_enabled = true`.
#[inline]
fn effective_dry_run(config: &AppConfig) -> bool {
    config.execution.dry_run || !config.execution.live_enabled
}

fn parse_enabled_dexes(dex_names: &[String]) -> Vec<ExecutableDex> {
    let mut out = Vec::new();
    for raw in dex_names {
        let dex = match raw.trim().to_ascii_lowercase().as_str() {
            "raydium_v4" | "raydium" => Some(ExecutableDex::RaydiumV4),
            "raydium_cpmm" | "cpmm" => Some(ExecutableDex::RaydiumCpmm),
            "raydium_clmm" | "clmm" => Some(ExecutableDex::RaydiumClmm),
            "orca_whirlpool" | "orca" | "whirlpool" => Some(ExecutableDex::OrcaWhirlpool),
            "meteora_dlmm" | "dlmm" | "meteora" => Some(ExecutableDex::MeteoraDlmm),
            "pumpswap" => Some(ExecutableDex::PumpSwap),
            _ => None,
        };
        if let Some(d) = dex {
            if !out.contains(&d) {
                out.push(d);
            }
        }
    }
    out
}

fn build_solver_config_int(config: &AppConfig) -> SolverConfigInt {
    let defaults = SolverConfigInt::default();
    let min_net_wsol = config.fees.min_profit_margin_lamports.max(1_000);
    let kamino_fee_ppm = if config.fees.kamino_flash_fee_bps > 0.0
        && config.fees.kamino_flash_fee_bps.is_finite()
    {
        ((config.fees.kamino_flash_fee_bps * 100.0 - 1e-9).ceil().max(1.0)) as u128
    } else {
        KAMINO_DEFAULT_FEE_PPM
    };
    const MAX_SAFE_BORROW_WSOL: f64 = 10_000_000.0; // 1e16 lamports (< u64::MAX, >> Kamino reserve)
    const MAX_SAFE_BORROW_USDC: f64 = 10_000_000_000.0; // 1e16 micro-USDC (< u64::MAX, >> Kamino reserve)
    let dedicated = |v: f64| v.is_finite() && v > 0.0;
    let max_borrow_wsol_raw = if dedicated(config.b2b.max_borrow_wsol) {
        (config.b2b.max_borrow_wsol.min(MAX_SAFE_BORROW_WSOL) * 1_000_000_000.0).round() as u64
    } else if config.brain.budget_sol > 0.0 && config.brain.budget_sol.is_finite() {
        ((config.brain.budget_sol.min(MAX_SAFE_BORROW_WSOL) * 1_000_000_000.0).round() as u64)
            .max(100_000_000)
    } else {
        defaults.max_borrow_wsol_raw
    };
    let pinocchio_router_enabled = config.execution.pinocchio_router_enabled;
    let (inter_leg_safety_ppm, adaptive_inter_leg_safety_max_ppm, inter_leg_atomic_guard) =
        if pinocchio_router_enabled {
            (0, 0, 0)
        } else {
            let safety_ppm = if config.execution.inter_leg_safety_bps.is_finite()
                && config.execution.inter_leg_safety_bps > 0.0
            {
                (config.execution.inter_leg_safety_bps.clamp(0.0, 25.0) * 100.0).round() as u64
            } else {
                0
            };
            let atomic_guard = config.execution.inter_leg_atomic_guard.min(1_000);
            (safety_ppm, 1_200u64.max(safety_ppm), atomic_guard)
        };
    let has_tip_accounts = config
        .network
        .jito_tip_accounts
        .iter()
        .any(|s| Pubkey::from_str(s.trim()).is_ok());
    let mode_lower = config.b2b.ofa.broadcast_mode.trim().to_ascii_lowercase();
    let ofa_backrun_only = config.b2b.ofa.enabled && config.b2b.ofa.backrun_only;
    let kolibrio_jito = config.b2b.ofa.enabled
        && config.b2b.ofa.is_kolibrio()
        && !ofa_backrun_only
        && has_tip_accounts
        && matches!(mode_lower.as_str(), "jito" | "tips_rebate");
    let jito_direct = config.execution.jito_bundle_enabled
        && !ofa_backrun_only
        && !config.network.jito_block_engine_url.trim().is_empty()
        && has_tip_accounts;
    let (relay_tip_share_bps, relay_tip_max_lamports, relay_tip_min_protocol_lamports) =
        if kolibrio_jito || jito_direct {
            let pct = if config.fees.tip_profit_share_pct.is_finite()
                && config.fees.tip_profit_share_pct > 0.0
            {
                config.fees.tip_profit_share_pct.clamp(0.0, 98.0)
            } else {
                50.0
            };
            (
                (pct * 100.0).round() as u16,
                config.fees.max_tip_lamports,
                1_000,
            )
        } else {
            (0, 0, 0)
        };
    let sol_usd = if config.scanner.sol_usd_price > 0.0 && config.scanner.sol_usd_price.is_finite() {
        config.scanner.sol_usd_price
    } else {
        150.0
    };
    let max_borrow_usdc_raw = if dedicated(config.b2b.max_borrow_usdc) {
        (config.b2b.max_borrow_usdc.min(MAX_SAFE_BORROW_USDC) * 1_000_000.0).round() as u64
    } else if config.brain.budget_sol > 0.0 && config.brain.budget_sol.is_finite() {
        (((config.brain.budget_sol * sol_usd).min(MAX_SAFE_BORROW_USDC) * 1_000_000.0).round() as u64)
            .max(defaults.max_borrow_usdc_raw)
    } else {
        defaults.max_borrow_usdc_raw
    };
    let min_net_profit_usdc_raw = if dedicated(config.b2b.min_net_profit_usdc) {
        ((config.b2b.min_net_profit_usdc * 1_000_000.0).round() as u64).max(1)
    } else {
        defaults.min_net_profit_usdc_raw
    };
    SolverConfigInt {
        max_borrow_wsol_raw,
        max_borrow_usdc_raw,
        min_net_profit_wsol_raw: min_net_wsol,
        min_net_profit_usdc_raw,
        kamino_fee_ppm,
        allow_usdc_borrow: config.b2b.allow_usdc_borrow,
        inter_leg_safety_ppm,
        adaptive_inter_leg_safety_max_ppm,
        inter_leg_atomic_guard,
        usdc_to_lamports_num: defaults.usdc_to_lamports_num,
        usdc_to_lamports_den: defaults.usdc_to_lamports_den,
        default_cu_price_micro_lamports: if config.fees.priority_fee_micro_lamports > 0 {
            config.fees.priority_fee_micro_lamports
        } else {
            defaults.default_cu_price_micro_lamports
        },
        max_cu_limit: config.execution.compute_unit_limit,
        max_priority_fee_lamports: config.fees.max_priority_fee_lamports,
        relay_tip_share_bps,
        relay_tip_max_lamports,
        relay_tip_min_protocol_lamports,
        whale_relay_tip_share_cap_bps: 5_500,
        pinocchio_router_enabled,
        inline_close_wsol_ata: config.execution.inline_close_wsol_ata
            && !config.execution.own_wsol_enabled,
        ..defaults
    }
}

#[inline]
fn derive_ata_pubkey(owner: &Pubkey, tok_prog: &Pubkey, mint: &Pubkey) -> Pubkey {
    let ata_prog = Pubkey::from_str(ATA_PROGRAM_STR).expect("ATA program const");
    Pubkey::find_program_address(&[owner.as_ref(), tok_prog.as_ref(), mint.as_ref()], &ata_prog).0
}

#[inline]
fn wsol_ata_remains_open_if_created(
    opp: &ArbOpportunity,
    wsol_mint: &Pubkey,
    inline_close_wsol_ata: bool,
) -> bool {
    !opp.use_own_wsol && (!inline_close_wsol_ata || &opp.borrow_mint != wsol_mint)
}

fn collect_non_wsol_output_atas(
    snap: &PoolUniverse,
    signed: &SignedV0Payload,
    payer_pk: &Pubkey,
    wsol_mint: &Pubkey,
    inline_close_wsol_ata: bool,
) -> Vec<Pubkey> {
    let keep_wsol =
        wsol_ata_remains_open_if_created(&signed.opportunity, wsol_mint, inline_close_wsol_ata);
    let mut out = Vec::new();
    for leg in &signed.opportunity.legs {
        if &leg.output_mint == wsol_mint && !keep_wsol {
            continue;
        }
        if let Some(meta) = snap.pools.get(usize::from(leg.pool_id)) {
            let tok_prog = if leg.output_mint == meta.token_a_mint {
                meta.token_a_program
            } else {
                meta.token_b_program
            };
            let ata = derive_ata_pubkey(payer_pk, &tok_prog, &leg.output_mint);
            if !out.contains(&ata) {
                out.push(ata);
            }
        }
    }
    out
}

fn estimate_uncached_ata_rent_lamports(
    snap: &PoolUniverse,
    signed: &SignedV0Payload,
    payer_pk: &Pubkey,
    wsol_mint: &Pubkey,
    open_atas: &StdRwLock<HashSet<Pubkey>>,
    inline_close_wsol_ata: bool,
) -> u64 {
    let keep_wsol =
        wsol_ata_remains_open_if_created(&signed.opportunity, wsol_mint, inline_close_wsol_ata);
    let t22_prog = Pubkey::from_str(TOKEN_2022_PROGRAM_STR).ok();
    let mut seen: Vec<Pubkey> = Vec::new();
    let mut total = 0u64;
    let open_guard = open_atas.read().ok();
    for leg in &signed.opportunity.legs {
        if &leg.output_mint == wsol_mint && !keep_wsol {
            continue;
        }
        if let Some(meta) = snap.pools.get(usize::from(leg.pool_id)) {
            let tok_prog = if leg.output_mint == meta.token_a_mint {
                meta.token_a_program
            } else {
                meta.token_b_program
            };
            let ata = derive_ata_pubkey(payer_pk, &tok_prog, &leg.output_mint);
            if seen.contains(&ata) {
                continue;
            }
            seen.push(ata);
            let is_open = open_guard.as_ref().is_some_and(|g| g.contains(&ata));
            if !is_open {
                let unit = if t22_prog.is_none_or(|t22| tok_prog == t22) {
                    TOKEN_2022_ATA_RENT_LAMPORTS
                } else {
                    ATA_RENT_LAMPORTS
                };
                total = total.saturating_add(unit);
            }
        }
    }
    total
}

fn build_alt_account_from_record(
    rec: &arb_executor::AltRecord,
) -> Option<AddressLookupTableAccount> {
    let key = Pubkey::from_str(&rec.table_pubkey).ok()?;
    let mut addresses = Vec::with_capacity(rec.addresses.len());
    for a in &rec.addresses {
        addresses.push(Pubkey::from_str(a).ok()?);
    }
    Some(AddressLookupTableAccount { key, addresses })
}

static MONO_EPOCH: OnceLock<Instant> = OnceLock::new();

#[inline]
fn now_mono_ms() -> u64 {
    MONO_EPOCH
        .get_or_init(Instant::now)
        .elapsed()
        .as_millis() as u64
        + 86_400_000
}

#[inline]
fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

#[inline]
fn push_touched_mints(snap: &PoolUniverse, key_b58: &str, out: &mut Vec<Pubkey>) {
    if let Ok(pk) = Pubkey::from_str(key_b58) {
        out.extend_from_slice(snap.mints_for_account(&pk));
    }
}

const GEYSER_TX_COALESCE_QUIET_US: u64 = 250;
const GEYSER_TX_COALESCE_MAX_AGE_US: u64 = 750;
const GEYSER_TX_COALESCE_MAX_STAGED: usize = 256;

struct StagedGeyserTx {
    updates: Vec<ExactAccountUpdate>,
    first_seen: Instant,
    last_seen: Instant,
}

/// Groups intra-slot Yellowstone account updates sharing the same `(slot, txn_sig)`
/// before committing them atomically to `AccountStore`, preventing pool-vault/array state tearing.
struct GeyserTxCoalescer {
    staged: FxHashMap<(u64, [u8; 8]), StagedGeyserTx>,
    max_seen_slot: u64,
    immediate: Vec<ExactAccountUpdate>,
}

impl GeyserTxCoalescer {
    fn new() -> Self {
        Self {
            staged: FxHashMap::default(),
            max_seen_slot: 0,
            immediate: Vec::new(),
        }
    }

    fn push(&mut self, upd: ExactAccountUpdate, now: Instant) {
        self.max_seen_slot = self.max_seen_slot.max(upd.slot);
        if let Some(sig) = upd.txn_sig {
            let entry = self
                .staged
                .entry((upd.slot, sig))
                .or_insert_with(|| StagedGeyserTx {
                    updates: Vec::with_capacity(4),
                    first_seen: now,
                    last_seen: now,
                });
            entry.last_seen = now;
            entry.updates.push(upd);
        } else {
            self.immediate.push(upd);
        }
    }

    fn clear_staged(&mut self) {
        self.staged.clear();
    }

    fn next_flush_deadline(&self) -> Option<Instant> {
        let quiet = Duration::from_micros(GEYSER_TX_COALESCE_QUIET_US);
        let max_age = Duration::from_micros(GEYSER_TX_COALESCE_MAX_AGE_US);
        self.staged
            .values()
            .map(|st| (st.last_seen + quiet).min(st.first_seen + max_age))
            .min()
    }

    fn drain_ready(&mut self, now: Instant, force_all: bool) -> (Vec<ExactAccountUpdate>, u64, u64) {
        let quiet = Duration::from_micros(GEYSER_TX_COALESCE_QUIET_US);
        let max_age = Duration::from_micros(GEYSER_TX_COALESCE_MAX_AGE_US);
        let mut ready: Vec<ExactAccountUpdate> = Vec::new();
        if !self.immediate.is_empty() {
            ready.append(&mut self.immediate);
        }
        let mut ready_keys: Vec<(u64, [u8; 8])> = Vec::new();
        for (&key, st) in &self.staged {
            if force_all
                || key.0 < self.max_seen_slot
                || now.saturating_duration_since(st.last_seen) >= quiet
                || now.saturating_duration_since(st.first_seen) >= max_age
            {
                ready_keys.push(key);
            }
        }
        let mut ready_txs: Vec<(u64, u64, Vec<ExactAccountUpdate>)> =
            Vec::with_capacity(ready_keys.len());
        for key in ready_keys {
            if let Some(mut st) = self.staged.remove(&key) {
                st.updates.sort_by_key(|u| u.write_version);
                let min_wv = st.updates.first().map_or(0, |u| u.write_version);
                ready_txs.push((key.0, min_wv, st.updates));
            }
        }
        if self.staged.len() > GEYSER_TX_COALESCE_MAX_STAGED {
            let overflow = self.staged.len() - GEYSER_TX_COALESCE_MAX_STAGED;
            let mut by_age: Vec<((u64, [u8; 8]), Instant)> = self
                .staged
                .iter()
                .map(|(&k, st)| (k, st.first_seen))
                .collect();
            by_age.sort_by_key(|(_, ts)| *ts);
            for (key, _) in by_age.into_iter().take(overflow) {
                if let Some(mut st) = self.staged.remove(&key) {
                    st.updates.sort_by_key(|u| u.write_version);
                    let min_wv = st.updates.first().map_or(0, |u| u.write_version);
                    ready_txs.push((key.0, min_wv, st.updates));
                }
            }
        }
        ready_txs.sort_by_key(|(slot, min_wv, _)| (*slot, *min_wv));
        let mut tx_batches = 0u64;
        let mut multi_acct_batches = 0u64;
        for (_, _, mut ups) in ready_txs {
            tx_batches += 1;
            if ups.len() >= 2 {
                multi_acct_batches += 1;
            }
            ready.append(&mut ups);
        }
        (ready, tx_batches, multi_acct_batches)
    }
}

fn collect_unhydrated_concentrated_neighbors(
    snap: &PoolUniverse,
    store: &AccountStore,
    pubkey_b58: &str,
    raw_data: &[u8],
    out: &mut Vec<Pubkey>,
) {
    let Some(pk_bytes) = arb_quote_exact::pda::from_b58(pubkey_b58) else {
        return;
    };
    let pool_pk = Pubkey::new_from_array(pk_bytes);
    let Some(&pool_idx) = snap.pool_index_by_pk.get(&pool_pk) else {
        return;
    };
    let Some(meta) = snap.pools.get(usize::from(pool_idx)) else {
        return;
    };
    match meta.dex {
        ExecutableDex::RaydiumClmm => {
            if raw_data.len() < 273 {
                return;
            }
            let tick_spacing = i32::from(u16::from_le_bytes([raw_data[235], raw_data[236]]));
            if tick_spacing <= 0 {
                return;
            }
            let tick_current = i32::from_le_bytes([
                raw_data[269],
                raw_data[270],
                raw_data[271],
                raw_data[272],
            ]);
            let stride = 60i32.saturating_mul(tick_spacing);
            if stride <= 0 {
                return;
            }
            let base_start = tick_current.div_euclid(stride).saturating_mul(stride);
            for d in -3..=3i32 {
                if let Some(start_idx) = d
                    .checked_mul(stride)
                    .and_then(|off| base_start.checked_add(off))
                {
                    let pda =
                        arb_executor::dex_cpi::raydium_clmm::real::tick_array_pda(&pool_pk, start_idx);
                    if !store.contains_or_absent(&pda.to_bytes()) && !out.contains(&pda) {
                        out.push(pda);
                    }
                }
            }
        }
        ExecutableDex::OrcaWhirlpool => {
            if raw_data.len() < 85 {
                return;
            }
            let tick_spacing = i32::from(u16::from_le_bytes([raw_data[41], raw_data[42]]));
            if tick_spacing <= 0 {
                return;
            }
            let tick_current =
                i32::from_le_bytes([raw_data[81], raw_data[82], raw_data[83], raw_data[84]]);
            let stride = 88i32.saturating_mul(tick_spacing);
            if stride <= 0 {
                return;
            }
            let base_start = tick_current.div_euclid(stride).saturating_mul(stride);
            for d in -3..=3i32 {
                if let Some(start_idx) = d
                    .checked_mul(stride)
                    .and_then(|off| base_start.checked_add(off))
                {
                    let pda = arb_executor::dex_cpi::orca_whirlpool::real::tick_array_pda(
                        &pool_pk, start_idx,
                    );
                    if !store.contains_or_absent(&pda.to_bytes()) && !out.contains(&pda) {
                        out.push(pda);
                    }
                }
            }
        }
        ExecutableDex::MeteoraDlmm => {
            if raw_data.len() < 80 {
                return;
            }
            let active_id =
                i32::from_le_bytes([raw_data[76], raw_data[77], raw_data[78], raw_data[79]]);
            let base_idx = active_id.div_euclid(70);
            for d in -3..=3i32 {
                if let Some(bin_idx) = base_idx.checked_add(d) {
                    let pda =
                        arb_executor::dex_cpi::meteora_dlmm::real::bin_array_pda(&pool_pk, bin_idx);
                    if !store.contains_or_absent(&pda.to_bytes()) && !out.contains(&pda) {
                        out.push(pda);
                    }
                }
            }
        }
        _ => {}
    }
}

fn enqueue_backfill_keys(
    backfill_tx: Option<&mpsc::Sender<Vec<Pubkey>>>,
    in_flight: &PlRwLock<FxHashSet<Pubkey>>,
    store: &AccountStore,
    keys: &[Pubkey],
) {
    let Some(tx) = backfill_tx else {
        return;
    };
    if keys.is_empty() {
        return;
    }
    let mut batch: Vec<Pubkey> = Vec::new();
    {
        let mut infl = in_flight.write();
        if infl.len() > 65_536 {
            infl.clear();
        }
        for &pk in keys {
            if pk != Pubkey::default()
                && !store.contains_or_absent(&pk.to_bytes())
                && infl.insert(pk)
            {
                batch.push(pk);
            }
        }
    }
    if !batch.is_empty() {
        if let Err(err) = tx.try_send(batch) {
            let mut infl = in_flight.write();
            for pk in err.into_inner() {
                infl.remove(&pk);
            }
        }
    }
}

static GEYSER_RESET_GEN: AtomicU64 = AtomicU64::new(0);
static RPC_BACKFILL_GEN: AtomicU64 = AtomicU64::new(0);

/// Extract parent `pool_pk` from known Anchor TickArray / BinArray account layouts
/// so dynamic array mutations invalidate only the owning pool instead of clearing all states.
#[inline]
fn extract_parent_pool_from_array_bytes(data: &[u8]) -> Option<[u8; 32]> {
    // Raydium CLMM TickArrayState: disc[0..8], pool_id[8..40]
    const CLMM_TA_DISC: [u8; 8] = [192, 155, 85, 205, 49, 249, 129, 42];
    // Orca Whirlpool FixedTickArray: disc[0..8], start_tick[8..12], whirlpool[12..44] (len 9988)
    const WHIRL_FIXED_DISC: [u8; 8] = [69, 97, 189, 190, 110, 7, 66, 187];
    // Orca Whirlpool DynamicTickArray: disc[0..8], start_tick[8..12], whirlpool[12..44]
    const WHIRL_DYN_DISC: [u8; 8] = [17, 216, 246, 142, 225, 199, 218, 56];
    // Meteora DLMM BinArray: disc[0..8], index[8..16], version[16], padding[17..24], lb_pair[24..56]
    const DLMM_BIN_DISC: [u8; 8] = [92, 142, 92, 220, 5, 148, 70, 181];
    // Raydium CLMM BitmapExtension: disc[0..8], pool_id[8..40]
    const CLMM_EXT_DISC: [u8; 8] = [60, 150, 36, 219, 97, 128, 139, 153];
    // Meteora DLMM BitmapExtension: disc[0..8], lb_pair[8..40]
    const DLMM_EXT_DISC: [u8; 8] = [80, 111, 124, 113, 55, 237, 18, 5];

    let disc: [u8; 8] = data.get(..8)?.try_into().ok()?;
    let off = if disc == CLMM_TA_DISC || disc == CLMM_EXT_DISC || disc == DLMM_EXT_DISC {
        8usize
    } else if disc == WHIRL_FIXED_DISC {
        // FixedTickArray (9988 B): disc[0..8], start_tick[8..12], ticks[12..9956], whirlpool[9956..9988].
        if data.len() != 9_988 {
            return None;
        }
        9_956usize
    } else if disc == WHIRL_DYN_DISC {
        12usize
    } else if disc == DLMM_BIN_DISC {
        24usize
    } else {
        return None;
    };
    data.get(off..off + 32)?.try_into().ok()
}

/// Thread-local (`fra-brain-rt`) persistent hydrated `PoolStateEnum` cache with exact
/// reverse-index invalidation on every Geyser commit (`0` stale states, never stores virtual overlays).
struct PersistentPoolStateCache {
    universe_epoch_id: u64,
    universe_ptr: usize,
    last_reset_gen: u64,
    last_backfill_gen: u64,
    states: FxHashMap<u16, PoolStateEnum>,
    acct_to_pools: FxHashMap<[u8; 32], Vec<u16>>,
    pool_pk_to_pid: FxHashMap<[u8; 32], u16>,
    clock_sensitive_pids: Vec<u16>,
    owner_to_pids: FxHashMap<[u8; 32], Vec<u16>>,
    dex_and_fee_owners: FxHashSet<[u8; 32]>,
}

impl PersistentPoolStateCache {
    fn new() -> Self {
        let mut dex_and_fee_owners = FxHashSet::default();
        for s in [
            arb_quote_exact::pda::RAYDIUM_V4,
            arb_quote_exact::pda::RAYDIUM_CPMM,
            arb_quote_exact::pda::RAYDIUM_CLMM,
            arb_quote_exact::pda::WHIRLPOOL,
            arb_quote_exact::pda::METEORA_DLMM,
            PUMPSWAP_PROGRAM_STR,
            "pfeeUxB6jkeY1Hxd7CsFCAjcbHA9rWtchMGdZ6VojVZ",
        ] {
            if let Some(b) = arb_quote_exact::pda::from_b58(s) {
                dex_and_fee_owners.insert(b);
            }
        }
        Self {
            universe_epoch_id: u64::MAX,
            universe_ptr: 0,
            last_reset_gen: 0,
            last_backfill_gen: 0,
            states: FxHashMap::default(),
            acct_to_pools: FxHashMap::default(),
            pool_pk_to_pid: FxHashMap::default(),
            clock_sensitive_pids: Vec::new(),
            owner_to_pids: FxHashMap::default(),
            dex_and_fee_owners,
        }
    }

    fn sync_universe(&mut self, snap: &PoolUniverse) {
        let cur_reset = GEYSER_RESET_GEN.load(Ordering::Acquire);
        let cur_bf = RPC_BACKFILL_GEN.load(Ordering::Acquire);
        if cur_reset != self.last_reset_gen || cur_bf != self.last_backfill_gen {
            self.last_reset_gen = cur_reset;
            self.last_backfill_gen = cur_bf;
            self.states.clear();
        }
        let ptr = snap as *const PoolUniverse as usize;
        if snap.epoch_id == self.universe_epoch_id && ptr == self.universe_ptr {
            return;
        }
        self.universe_epoch_id = snap.epoch_id;
        self.universe_ptr = ptr;
        self.states.clear();
        self.acct_to_pools.clear();
        self.pool_pk_to_pid.clear();
        self.clock_sensitive_pids.clear();
        self.owner_to_pids.clear();
        const PUMPSWAP_GLOBAL_CFG: &str = "ADyA8hdefvWN2dbGGWFotbzWxrAvLW83WG6QCVXvJKqw";
        const PUMPSWAP_FEE_CFG: &str = "5PHirr8joyTMp9JMm6nW7hNDVyEYdkzDqazxPD7RaTjx";
        let ps_global_b = arb_quote_exact::pda::from_b58(PUMPSWAP_GLOBAL_CFG);
        let ps_fee_b = arb_quote_exact::pda::from_b58(PUMPSWAP_FEE_CFG);
        for (idx, meta) in snap.pools.iter().enumerate() {
            let Ok(pid) = u16::try_from(idx) else {
                break;
            };
            self.pool_pk_to_pid.insert(meta.pool_pk.to_bytes(), pid);
            self.owner_to_pids
                .entry(meta.program_id.to_bytes())
                .or_default()
                .push(pid);
            if matches!(meta.dex, ExecutableDex::MeteoraDlmm | ExecutableDex::RaydiumClmm) {
                self.clock_sensitive_pids.push(pid);
            }
            let mut add = |pk: Pubkey| {
                let entry = self.acct_to_pools.entry(pk.to_bytes()).or_default();
                if !entry.contains(&pid) {
                    entry.push(pid);
                }
            };
            add(meta.pool_pk);
            if let Some(va) = meta.vault_a {
                add(va);
            }
            if let Some(vb) = meta.vault_b {
                add(vb);
            }
            if let Some(cfg) = meta.amm_config {
                add(cfg);
            }
            match meta.dex {
                ExecutableDex::RaydiumClmm => {
                    let (ext, _) = Pubkey::find_program_address(
                        &[b"pool_tick_array_bitmap_extension", meta.pool_pk.as_ref()],
                        &meta.program_id,
                    );
                    add(ext);
                }
                ExecutableDex::MeteoraDlmm => {
                    let (ext, _) = Pubkey::find_program_address(
                        &[b"bitmap", meta.pool_pk.as_ref()],
                        &meta.program_id,
                    );
                    add(ext);
                }
                ExecutableDex::PumpSwap => {
                    add(meta.token_a_mint);
                    if let Some(gb) = ps_global_b {
                        add(Pubkey::new_from_array(gb));
                    }
                    if let Some(fb) = ps_fee_b {
                        add(Pubkey::new_from_array(fb));
                    }
                }
                _ => {}
            }
            for arr in &meta.prewarmed_arrays {
                add(*arr);
            }
        }
    }

    #[inline]
    fn invalidate_update(
        &mut self,
        pubkey_b58: &str,
        pk_bytes: &[u8; 32],
        owner: &[u8; 32],
        data: &[u8],
    ) {
        if self.states.is_empty() {
            return;
        }
        if pubkey_b58 == SYSVAR_CLOCK_B58 {
            for &pid in &self.clock_sensitive_pids {
                self.states.remove(&pid);
            }
            return;
        }
        if let Some(pids) = self.acct_to_pools.get(pk_bytes) {
            for pid in pids {
                self.states.remove(pid);
            }
        } else if self.dex_and_fee_owners.contains(owner) {
            if let Some(parent_pk) = extract_parent_pool_from_array_bytes(data) {
                if let Some(&pid) = self.pool_pk_to_pid.get(&parent_pk) {
                    self.acct_to_pools
                        .entry(*pk_bytes)
                        .or_default()
                        .push(pid);
                    self.states.remove(&pid);
                    return;
                }
            }
            if let Some(owner_pids) = self.owner_to_pids.get(owner) {
                for pid in owner_pids {
                    self.states.remove(pid);
                }
            } else {
                // Unknown fee/global owner (e.g. PumpSwap pfee) -> safe clear.
                self.states.clear();
            }
        }
    }

    #[inline]
    fn clear_states(&mut self) {
        self.states.clear();
    }
}

#[allow(clippy::too_many_arguments)]
fn drain_and_commit_geyser_updates(
    first_opt: Option<ExactAccountUpdate>,
    exact_meta_rx: &mut mpsc::Receiver<ExactAccountUpdate>,
    coalescer: &mut GeyserTxCoalescer,
    drops_ing: &AtomicU64,
    store_ing: &PlRwLock<AccountStore>,
    dirty_ing: &ShredDirtySet,
    snap: &PoolUniverse,
    geyser_upd_ing: &AtomicU64,
    geyser_tx_batches_ing: &AtomicU64,
    geyser_tx_multi_ing: &AtomicU64,
    touched_mints: &mut Vec<Pubkey>,
    payer_pk_b58: &str,
    wal_lamports: &AtomicU64,
    wal_lamports_slot: &AtomicU64,
    payer_wsol_ata_b58: &str,
    own_wsol_bal: &AtomicU64,
    backfill_tx: Option<&mpsc::Sender<Vec<Pubkey>>>,
    in_flight_backfill: &PlRwLock<FxHashSet<Pubkey>>,
    force_flush: bool,
    max_try_recv: usize,
    mut pool_cache_opt: Option<&mut PersistentPoolStateCache>,
) -> Option<(u64, u64)> {
    let now = Instant::now();
    if let Some(first) = first_opt {
        coalescer.push(first, now);
    }
    for _ in 0..max_try_recv {
        let Ok(upd) = exact_meta_rx.try_recv() else {
            break;
        };
        coalescer.push(upd, now);
    }
    let dropped = drops_ing.swap(0, Ordering::AcqRel);
    if dropped > 0 {
        coalescer.clear_staged();
        if let Some(pc) = pool_cache_opt.as_deref_mut() {
            pc.clear_states();
        }
    }
    let (ready, tx_batches, multi_batches) = coalescer.drain_ready(now, force_flush);
    if ready.is_empty() {
        if dropped > 0 {
            store_ing.write().reset_watermark();
            GEYSER_RESET_GEN.fetch_add(1, Ordering::Release);
        }
        return None;
    }

    let mut batch_upd_cnt = 0u64;
    let mut max_slot = 0u64;
    let mut max_wv = 0u64;
    let mut proactive_neighbors: Vec<Pubkey> = Vec::new();
    let out_meta = {
        let mut st = store_ing.write();
        if dropped > 0 {
            st.reset_watermark();
            GEYSER_RESET_GEN.fetch_add(1, Ordering::Release);
        }
        for upd in ready {
            observe_slot_first_seen(upd.slot);
            batch_upd_cnt += 1;
            max_slot = max_slot.max(upd.slot);
            max_wv = max_wv.max(upd.write_version);
            if upd.pubkey == payer_pk_b58 {
                update_native_wal_monotonic(
                    wal_lamports,
                    wal_lamports_slot,
                    upd.slot,
                    upd.lamports,
                );
            } else if upd.pubkey == payer_wsol_ata_b58 {
                update_own_wsol_ata_balance(own_wsol_bal, upd.lamports, &upd.data);
            }
            let upserted = st.upsert_if_tracked_with_full_meta(
                &upd.pubkey,
                upd.slot,
                upd.write_version,
                upd.txn_sig,
                upd.owner,
                upd.lamports,
                &upd.data,
            );
            if backfill_tx.is_some() {
                collect_unhydrated_concentrated_neighbors(
                    snap,
                    &st,
                    &upd.pubkey,
                    &upd.data,
                    &mut proactive_neighbors,
                );
            }
            if let Some(pk_b) = arb_quote_exact::pda::from_b58(&upd.pubkey) {
                if upserted {
                    if let Some(pc) = pool_cache_opt.as_deref_mut() {
                        pc.invalidate_update(&upd.pubkey, &pk_b, &upd.owner, &upd.data);
                    }
                }
                dirty_ing.ack_geyser_tx(
                    &pk_b,
                    upd.slot,
                    upd.txn_sig.map(u64::from_le_bytes),
                );
                clear_intra_slot_shred_lock_for_account(snap, &pk_b);
            }
            push_touched_mints(snap, &upd.pubkey, touched_mints);
        }
        geyser_upd_ing.fetch_add(batch_upd_cnt, Ordering::Relaxed);
        if tx_batches > 0 {
            geyser_tx_batches_ing.fetch_add(tx_batches, Ordering::Relaxed);
        }
        if multi_batches > 0 {
            geyser_tx_multi_ing.fetch_add(multi_batches, Ordering::Relaxed);
        }
        arb_metrics::METRICS.record_grpc_msgs(batch_upd_cnt);
        if dropped == 0 {
            st.advance_watermark(max_slot);
        }
        (st.watermark_slot().max(st.max_slot()), max_wv)
    };
    if !proactive_neighbors.is_empty() {
        let st_ro = store_ing.read();
        enqueue_backfill_keys(
            backfill_tx,
            in_flight_backfill,
            &st_ro,
            &proactive_neighbors,
        );
    }
    Some(out_meta)
}

async fn send_rpc_json_with_fallback(
    http_client: &reqwest::Client,
    endpoint: &str,
    body: &serde_json::Value,
) -> std::result::Result<serde_json::Value, String> {
    let mut last_err: Option<String> = None;
    for attempt in 0..3u32 {
        if attempt > 0 {
            tokio::time::sleep(Duration::from_millis(1_500 * u64::from(attempt))).await;
        }
        match http_client.post(endpoint).json(body).send().await {
            Ok(r) if r.status() == reqwest::StatusCode::TOO_MANY_REQUESTS => {
                last_err = Some("HTTP 429 Too Many Requests".to_string());
                continue;
            }
            Ok(r) => match r.error_for_status() {
                Ok(ok_r) => match ok_r.json::<serde_json::Value>().await {
                    Ok(v) => return Ok(v),
                    Err(e) => last_err = Some(e.to_string()),
                },
                Err(e) => {
                    last_err = Some(e.to_string());
                    break;
                }
            },
            Err(e) => last_err = Some(e.to_string()),
        }
    }
    Err(last_err.unwrap_or_else(|| "RPC request failed".to_string()))
}

/// Fast direct `reqwest` JSON-RPC `getMultipleAccounts` hydration (`10s` timeout, `120ms` pacing,
/// max 1 short `1.5s` retry on HTTP 429 — never sleeps 60s inside `solana-rpc-client`).
/// Retries any key whose `verified_slot < tracked_since` once after `1200ms` so RPC slot lag behind
/// Frankfurt Yellowstone Geyser cannot permanently lock out newly tracked static accounts, and
/// automatically fails over to `fallback_rpc_url` on HTTP 402/403/429/transport errors.
async fn hydrate_missing_accounts_into_store(
    http_client: &reqwest::Client,
    rpc_url: &str,
    fallback_rpc_url: Option<&str>,
    exact_store: &Arc<PlRwLock<AccountStore>>,
    keys: &[Pubkey],
    universe_opt: Option<&PoolUniverse>,
) -> (usize, usize) {
    let mut hydrated = 0usize;
    let mut marked_absent = 0usize;
    let mut active_url = rpc_url;
    let mut fallback_logged = false;
    for pass in 0..2u32 {
        if pass > 0 {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let missing: Vec<Pubkey> = {
            let st = exact_store.read();
            keys.iter()
                .copied()
                .filter(|pk| !st.is_hydrated_and_promotable(&pk.to_bytes()))
                .collect()
        };
        if missing.is_empty() {
            break;
        }

        // Pack each pool's root (`pool_pk`) together with ALL of its siblings (`vault_a`, `vault_b`,
        // `amm_config`, `prewarmed_arrays`, bitmap ext, PumpSwap mints) into the SAME `<= 100`-key
        // `getMultipleAccounts` chunk so sibling accounts never hydrate across different slots.
        let mut chunks: Vec<Vec<Pubkey>> = Vec::new();
        let mut cur_chunk: Vec<Pubkey> = Vec::with_capacity(100);
        let mut cur_set: HashSet<Pubkey> = HashSet::with_capacity(100);
        let mut emitted: HashSet<Pubkey> = HashSet::with_capacity(missing.len());

        if let Some(uni) = universe_opt {
            let missing_set: HashSet<Pubkey> = missing.iter().copied().collect();
            for meta in &uni.pools {
                let mut group: Vec<Pubkey> = Vec::with_capacity(8 + meta.prewarmed_arrays.len());
                group.push(meta.pool_pk);
                if let Some(va) = meta.vault_a {
                    group.push(va);
                }
                if let Some(vb) = meta.vault_b {
                    group.push(vb);
                }
                if let Some(cfg) = meta.amm_config {
                    group.push(cfg);
                }
                for arr in &meta.prewarmed_arrays {
                    group.push(*arr);
                }
                match meta.dex {
                    ExecutableDex::MeteoraDlmm => {
                        if let Some(ext) =
                            arb_quote_exact::pda::dlmm_bitmap_extension(&meta.pool_pk.to_bytes())
                        {
                            group.push(Pubkey::new_from_array(ext));
                        }
                    }
                    ExecutableDex::RaydiumClmm => {
                        if let Some(ext) =
                            arb_quote_exact::pda::clmm_bitmap_extension(&meta.pool_pk.to_bytes())
                        {
                            group.push(Pubkey::new_from_array(ext));
                        }
                    }
                    ExecutableDex::PumpSwap => {
                        group.push(meta.token_a_mint);
                        group.push(meta.token_b_mint);
                    }
                    _ => {}
                }
                if !group.iter().any(|pk| missing_set.contains(pk)) {
                    continue;
                }
                // Deduplicate within group
                let mut uniq_group: Vec<Pubkey> = Vec::with_capacity(group.len());
                for pk in group {
                    if !uniq_group.contains(&pk) {
                        uniq_group.push(pk);
                    }
                }
                let to_add: usize = uniq_group
                    .iter()
                    .filter(|pk| !cur_set.contains(pk))
                    .count();
                if !cur_chunk.is_empty() && cur_chunk.len() + to_add > 100 {
                    chunks.push(std::mem::take(&mut cur_chunk));
                    cur_set.clear();
                }
                for pk in uniq_group {
                    if cur_chunk.len() < 100 && cur_set.insert(pk) {
                        cur_chunk.push(pk);
                    }
                    emitted.insert(pk);
                }
            }
        }
        for pk in &missing {
            if emitted.insert(*pk) {
                if cur_chunk.len() >= 100 {
                    chunks.push(std::mem::take(&mut cur_chunk));
                    cur_set.clear();
                }
                if cur_set.insert(*pk) {
                    cur_chunk.push(*pk);
                }
            }
        }
        if !cur_chunk.is_empty() {
            chunks.push(cur_chunk);
        }

        let _ = (&mut active_url, &mut fallback_logged);
        for wave in chunks.chunks(16) {
            let mut join_set = tokio::task::JoinSet::new();
            for chunk in wave.iter().cloned() {
                let cl = http_client.clone();
                let prim = rpc_url.to_string();
                let fb_opt = fallback_rpc_url.map(str::to_string);
                join_set.spawn(async move {
                    let str_keys: Vec<String> = chunk.iter().map(ToString::to_string).collect();
                    let body = serde_json::json!({
                        "jsonrpc": "2.0",
                        "id": 1,
                        "method": "getMultipleAccounts",
                        "params": [
                            str_keys,
                            { "encoding": "base64", "commitment": "processed" }
                        ]
                    });
                    let resp = match send_rpc_json_with_fallback(&cl, &prim, &body).await {
                        Ok(v) => v,
                        Err(primary_err) => {
                            if let Some(ref fb) = fb_opt {
                                match send_rpc_json_with_fallback(&cl, fb, &body).await {
                                    Ok(v) => v,
                                    Err(fb_err) => {
                                        warn!(
                                            "[CURATOR] Parallel getMultipleAccounts failed ({} keys): {}",
                                            chunk.len(),
                                            arb_config::redact_url(&fb_err)
                                        );
                                        return None;
                                    }
                                }
                            } else {
                                warn!(
                                    "[CURATOR] Parallel getMultipleAccounts failed ({} keys): {}",
                                    chunk.len(),
                                    arb_config::redact_url(&primary_err)
                                );
                                return None;
                            }
                        }
                    };
                    let result = resp.get("result")?;
                    let rpc_slot = result
                        .get("context")
                        .and_then(|c| c.get("slot"))
                        .and_then(serde_json::Value::as_u64)
                        .unwrap_or(0);
                    let vals = result.get("value").and_then(serde_json::Value::as_array)?;
                    let mut decoded_batch: Vec<([u8; 32], Option<([u8; 32], u64, Vec<u8>)>)> =
                        Vec::with_capacity(chunk.len());
                    for (pk, entry) in chunk.iter().zip(vals.iter()) {
                        if entry.is_null() {
                            decoded_batch.push((pk.to_bytes(), None));
                            continue;
                        }
                        let owner_bytes = entry
                            .get("owner")
                            .and_then(serde_json::Value::as_str)
                            .and_then(|s| Pubkey::from_str(s).ok())
                            .map(|p| p.to_bytes())
                            .unwrap_or([0u8; 32]);
                        let lamports = entry
                            .get("lamports")
                            .and_then(serde_json::Value::as_u64)
                            .unwrap_or(0);
                        let b64_str = entry
                            .get("data")
                            .and_then(serde_json::Value::as_array)
                            .and_then(|a| a.first())
                            .and_then(serde_json::Value::as_str)
                            .unwrap_or_default();
                        decoded_batch.push((
                            pk.to_bytes(),
                            B64.decode(b64_str)
                                .ok()
                                .map(|raw| (owner_bytes, lamports, raw)),
                        ));
                    }
                    Some((rpc_slot, decoded_batch))
                });
            }
            while let Some(joined) = join_set.join_next().await {
                let Ok(Some((rpc_slot, decoded_batch))) = joined else {
                    continue;
                };
                let mut st = exact_store.write();
                let mut abs_guard = global_rpc_confirmed_absent_pks().write();
                let mut abs_changed = false;
                for (pk_bytes, acct_opt) in decoded_batch {
                    let pk_obj = Pubkey::new_from_array(pk_bytes);
                    if let Some((owner_bytes, lamports, raw)) = acct_opt {
                        st.upsert_from_rpc_with_meta(
                            pk_bytes,
                            rpc_slot,
                            owner_bytes,
                            lamports,
                            &raw,
                        );
                        if let Some(uni) = universe_opt {
                            clear_intra_slot_shred_lock_for_account(uni, &pk_bytes);
                        } else {
                            clear_intra_slot_shred_lock_raw(&pk_bytes);
                        }
                        if abs_guard.remove(&pk_obj) {
                            abs_changed = true;
                        }
                        hydrated += 1;
                    } else {
                        st.mark_absent(pk_bytes);
                        if abs_guard.len() < 262_144 && abs_guard.insert(pk_obj) {
                            abs_changed = true;
                        }
                        marked_absent += 1;
                    }
                }
                if abs_changed {
                    RPC_CONFIRMED_ABSENT_GEN.fetch_add(1, Ordering::Release);
                }
            }
        }
    }
    if hydrated > 0 || marked_absent > 0 {
        RPC_BACKFILL_GEN.fetch_add(1, Ordering::Release);
    }
    (hydrated, marked_absent)
}

#[derive(Debug)]
enum SimGateFailure {
    StaleRpcMinContextSlot {
        detect_slot: u64,
        rpc_context_slot: Option<u64>,
    },
    Other(anyhow::Error),
}

impl std::fmt::Display for SimGateFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::StaleRpcMinContextSlot {
                detect_slot,
                rpc_context_slot,
            } => write!(
                f,
                "RPC behind minContextSlot={} (rpc_context_slot={:?})",
                detect_slot, rpc_context_slot
            ),
            Self::Other(e) => write!(f, "{}", e),
        }
    }
}

/// Parse Solana `-32016` (`MinContextSlotNotReached`) AND eRPC proxy `-32000` when wrapping a
/// stale-slot error (requires explicit min-context-slot text or `contextSlot` metadata so
/// generic `ERPC_UPSTREAM_ERROR` HTTP/upstream failures are not misclassified).
fn parse_min_context_slot_not_reached(rpc_err: &serde_json::Value) -> Option<Option<u64>> {
    let code = rpc_err.get("code").and_then(serde_json::Value::as_i64);
    let msg = rpc_err
        .get("message")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default();
    let ctx_slot = rpc_err
        .pointer("/data/contextSlot")
        .and_then(serde_json::Value::as_u64);
    let err_str = rpc_err.to_string();
    let has_min_slot_text = msg.contains("Minimum context slot")
        || msg.contains("MinContextSlot")
        || err_str.contains("Minimum context slot")
        || err_str.contains("MinContextSlot");
    let is_erpc_wrapped = code == Some(-32000)
        && (has_min_slot_text || (ctx_slot.is_some() && err_str.contains("ERPC_UPSTREAM_ERROR")));
    if code == Some(-32016) || is_erpc_wrapped || has_min_slot_text {
        Some(ctx_slot)
    } else {
        None
    }
}

#[allow(clippy::too_many_arguments)]
async fn simulate_v0_rpc_opts(
    http_client: &reqwest::Client,
    rpc_url: &str,
    base64_tx: &str,
    cu_limit: u32,
    replace_recent_blockhash: bool,
    min_context_slot: Option<u64>,
    max_min_slot_retries: u32,
    retry_delay_ms: u64,
) -> std::result::Result<u64, SimGateFailure> {
    let mut cfg = serde_json::Map::new();
    cfg.insert("encoding".to_string(), serde_json::json!("base64"));
    cfg.insert("sigVerify".to_string(), serde_json::json!(false));
    cfg.insert(
        "replaceRecentBlockhash".to_string(),
        serde_json::json!(replace_recent_blockhash),
    );
    cfg.insert("commitment".to_string(), serde_json::json!("processed"));
    if let Some(min_slot) = min_context_slot.filter(|&s| s > 0) {
        cfg.insert("minContextSlot".to_string(), serde_json::json!(min_slot));
    }
    let body = serde_json::json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "simulateTransaction",
        "params": [base64_tx, serde_json::Value::Object(cfg)]
    });

    for attempt in 0..=max_min_slot_retries {
        let resp = http_client
            .post(rpc_url)
            .json(&body)
            .send()
            .await
            .map_err(|e| {
                SimGateFailure::Other(anyhow::anyhow!(
                    "simulateTransaction HTTP error: {}",
                    arb_config::redact_err_str(&e.to_string())
                ))
            })?;
        let resp = resp
            .error_for_status()
            .map_err(|e| SimGateFailure::Other(anyhow::Error::new(e)))?;
        let v: serde_json::Value = resp
            .json()
            .await
            .map_err(|e| SimGateFailure::Other(anyhow::Error::new(e)))?;
        if let Some(rpc_err) = v.get("error") {
            if let Some(ctx_slot_opt) = parse_min_context_slot_not_reached(rpc_err) {
                let target_slot = min_context_slot.unwrap_or(0);
                let within_catchup = ctx_slot_opt
                    .is_none_or(|cs| target_slot.saturating_sub(cs) <= 2);
                if attempt < max_min_slot_retries && within_catchup && retry_delay_ms > 0 {
                    tokio::time::sleep(Duration::from_millis(retry_delay_ms)).await;
                    continue;
                }
                return Err(SimGateFailure::StaleRpcMinContextSlot {
                    detect_slot: target_slot,
                    rpc_context_slot: ctx_slot_opt,
                });
            }
            return Err(SimGateFailure::Other(anyhow::anyhow!(
                "simulateTransaction JSON-RPC error: {}",
                arb_config::redact_err_str(&rpc_err.to_string())
            )));
        }
        let val = v
            .get("result")
            .and_then(|r| r.get("value"))
            .ok_or_else(|| {
                SimGateFailure::Other(anyhow::anyhow!(
                    "simulateTransaction missing result.value"
                ))
            })?;
        if let Some(sim_err) = val.get("err").filter(|e| !e.is_null()) {
            let log_snippet = val
                .get("logs")
                .and_then(serde_json::Value::as_array)
                .map(|arr| {
                    let matched: Vec<&str> = arr
                        .iter()
                        .filter_map(serde_json::Value::as_str)
                        .filter(|s| {
                            s.contains("AnchorError")
                                || s.contains("Error Code:")
                                || s.contains("custom program error")
                                || s.contains("failed:")
                        })
                        .take(2)
                        .collect();
                    let joined = matched.join(" | ");
                    if joined.len() > 220 {
                        format!("{}...", &joined[..220])
                    } else {
                        joined
                    }
                })
                .unwrap_or_default();
            let detail = if log_snippet.is_empty() {
                format!("simulateTransaction runtime err: {}", sim_err)
            } else {
                format!(
                    "simulateTransaction runtime err: {} | logs: {}",
                    sim_err, log_snippet
                )
            };
            return Err(SimGateFailure::Other(anyhow::anyhow!("{}", detail)));
        }
        let units = val
            .get("unitsConsumed")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0);
        if units > u64::from(cu_limit) {
            return Err(SimGateFailure::Other(anyhow::anyhow!(
                "simulateTransaction unitsConsumed {} > calibrated cu_limit {}",
                units,
                cu_limit
            )));
        }
        return Ok(units);
    }

    Err(SimGateFailure::StaleRpcMinContextSlot {
        detect_slot: min_context_slot.unwrap_or(0),
        rpc_context_slot: None,
    })
}

async fn simulate_v0_rpc(
    http_client: &reqwest::Client,
    rpc_url: &str,
    base64_tx: &str,
    cu_limit: u32,
    min_context_slot: Option<u64>,
    retry_delay_ms: u64,
) -> std::result::Result<u64, SimGateFailure> {
    let max_retries = if retry_delay_ms == 0 { 0 } else { 10 };
    simulate_v0_rpc_opts(
        http_client,
        rpc_url,
        base64_tx,
        cu_limit,
        false,
        min_context_slot,
        max_retries,
        retry_delay_ms,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn simulate_v0_post_send_diag(
    http_client: reqwest::Client,
    rpc_url: String,
    base64_tx: String,
    sig: String,
    source: &'static str,
    route: String,
    detect_slot: u64,
    cu_limit: u32,
    tip_lamports: u64,
    expected_net_raw: u64,
) {
    let mut cfg = serde_json::Map::new();
    cfg.insert("encoding".to_string(), serde_json::json!("base64"));
    cfg.insert("sigVerify".to_string(), serde_json::json!(false));
    cfg.insert("replaceRecentBlockhash".to_string(), serde_json::json!(false));
    cfg.insert("commitment".to_string(), serde_json::json!("processed"));
    if detect_slot > 0 {
        cfg.insert("minContextSlot".to_string(), serde_json::json!(detect_slot));
    }
    let body = serde_json::json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "simulateTransaction",
        "params": [base64_tx, serde_json::Value::Object(cfg)]
    });
    let mut v = serde_json::Value::Null;
    for attempt in 0..=3u32 {
        let resp = match http_client.post(&rpc_url).json(&body).send().await {
            Ok(r) => r,
            Err(e) => {
                warn!(
                    source,
                    detect_slot,
                    %route,
                    sig = %sig,
                    err = %arb_config::redact_err_str(&e.to_string()),
                    "[POST-SEND SIM RPC-ERR] simulateTransaction transport failed"
                );
                return;
            }
        };
        v = match resp.json().await {
            Ok(val) => val,
            Err(e) => {
                warn!(
                    source,
                    detect_slot,
                    %route,
                    sig = %sig,
                    err = %arb_config::redact_err_str(&e.to_string()),
                    "[POST-SEND SIM RPC-ERR] simulateTransaction JSON parse failed"
                );
                return;
            }
        };
        if let Some(rpc_err) = v.get("error") {
            if attempt < 3 && parse_min_context_slot_not_reached(rpc_err).is_some() {
                tokio::time::sleep(Duration::from_millis(60)).await;
                continue;
            }
            warn!(
                source,
                detect_slot,
                %route,
                sig = %sig,
                err = %arb_config::redact_err_str(&rpc_err.to_string()),
                "[POST-SEND SIM RPC-ERR] simulateTransaction JSON-RPC error"
            );
            return;
        }
        break;
    }
    let sim_slot = v
        .get("result")
        .and_then(|r| r.get("context"))
        .and_then(|c| c.get("slot"))
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(0);
    let Some(val) = v.get("result").and_then(|r| r.get("value")) else {
        warn!(
            source,
            detect_slot,
            sim_slot,
            %route,
            sig = %sig,
            "[POST-SEND SIM RPC-ERR] simulateTransaction missing result.value"
        );
        return;
    };
    let units_consumed = val
        .get("unitsConsumed")
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(0);

    if let Some(sim_err) = val.get("err").filter(|e| !e.is_null()) {
        let mut interesting: Vec<&str> = Vec::new();
        let all_logs: Vec<&str> = val
            .get("logs")
            .and_then(serde_json::Value::as_array)
            .map(|arr| arr.iter().filter_map(|x| x.as_str()).collect())
            .unwrap_or_default();
        for l in &all_logs {
            if l.contains("failed")
                || l.contains("Error")
                || l.contains("error")
                || l.contains("Custom")
                || l.contains("consumed")
                || l.contains("Program log:")
            {
                interesting.push(*l);
            }
        }
        let chosen: Vec<&str> = if interesting.is_empty() {
            all_logs.iter().rev().take(8).copied().collect::<Vec<_>>().into_iter().rev().collect()
        } else {
            let n = interesting.len();
            interesting[n.saturating_sub(8)..].to_vec()
        };
        let mut logs_summary = chosen.join(" | ");
        if logs_summary.len() > 700 {
            let mut end = 700;
            while !logs_summary.is_char_boundary(end) {
                end = end.saturating_sub(1);
            }
            logs_summary.truncate(end);
            logs_summary.push_str("...");
        }
        warn!(
            source,
            detect_slot,
            sim_slot,
            %route,
            err = %sim_err,
            units_consumed,
            cu_limit,
            tip_lamports,
            expected_net_raw,
            logs = %logs_summary,
            sig = %sig,
            "[POST-SEND SIM ERR] On-chain simulation failed"
        );
    } else {
        info!(
            source,
            detect_slot,
            sim_slot,
            %route,
            units_consumed,
            cu_limit,
            tip_lamports,
            expected_net_raw,
            sig = %sig,
            "[POST-SEND SIM OK] Simulated cleanly on RPC"
        );
    }
}

async fn resolve_funded_sim_payer_pubkey(
    http_client: &reqwest::Client,
    rpc_url: &str,
) -> Option<Pubkey> {
    const CANARY_PAYER: &str = "HNZT1MmhRzetvtaUZ8h2cbBcD618GuYeABxVDTsPNfqq";
    const SYSTEM_PROGRAM: &str = "11111111111111111111111111111111";

    async fn pick_system_funded(
        client: &reqwest::Client,
        rpc_url: &str,
        candidates: &[Pubkey],
    ) -> Option<Pubkey> {
        let str_keys: Vec<String> = candidates.iter().map(ToString::to_string).collect();
        let body = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "getMultipleAccounts",
            "params": [str_keys, { "encoding": "base64", "commitment": "processed" }]
        });
        let resp = client.post(rpc_url).json(&body).send().await.ok()?;
        let val: serde_json::Value = resp.error_for_status().ok()?.json().await.ok()?;
        let arr = val.pointer("/result/value")?.as_array()?;
        for (pk, entry) in candidates.iter().zip(arr.iter()) {
            let lamports = entry.get("lamports").and_then(|v| v.as_u64()).unwrap_or(0);
            let owner = entry
                .get("owner")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            let data_empty = entry
                .pointer("/data/0")
                .and_then(|v| v.as_str())
                .map(str::is_empty)
                .unwrap_or(false);
            if lamports >= 100_000_000 && owner == SYSTEM_PROGRAM && data_empty {
                return Some(*pk);
            }
        }
        None
    }

    if let Ok(pref) = Pubkey::from_str(CANARY_PAYER) {
        if let Some(pk) = pick_system_funded(http_client, rpc_url, &[pref]).await {
            return Some(pk);
        }
    }

    let vote_body = serde_json::json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "getVoteAccounts",
        "params": [{ "commitment": "confirmed" }]
    });
    let resp = http_client.post(rpc_url).json(&vote_body).send().await.ok()?;
    let val: serde_json::Value = resp.error_for_status().ok()?.json().await.ok()?;
    let candidates: Vec<Pubkey> = val
        .pointer("/result/current")?
        .as_array()?
        .iter()
        .take(20)
        .filter_map(|x| x.get("nodePubkey").and_then(|v| v.as_str()))
        .filter_map(|s| Pubkey::from_str(s).ok())
        .collect();
    if candidates.is_empty() {
        return None;
    }
    pick_system_funded(http_client, rpc_url, &candidates).await
}

/// Remaps an already-compiled V0 payload from the zero-SOL live bot wallet (`real_payer`)
/// onto a funded Mainnet canary fee-payer (`sim_payer`) solely for zero-cost `simulateTransaction`
/// (`sigVerify: false`), preserving exact wire length (`<= 1232 B`) and zeroing signatures.
fn rewrite_signed_v0_for_sim_payer(
    signed: &SignedV0Payload,
    real_payer: Pubkey,
    sim_payer: Pubkey,
) -> Option<String> {
    use solana_sdk::message::VersionedMessage;
    use solana_sdk::transaction::VersionedTransaction;

    if signed.raw_tx_bytes.first() == Some(&0x81) {
        return None; // SIMD-0385 Transaction v1 uses static keys; v0 canary rewrite not applicable.
    }
    let mut vtx: VersionedTransaction = bincode::deserialize(&signed.raw_tx_bytes).ok()?;
    if real_payer != sim_payer {
        let ata_prog = Pubkey::from_str_const(ATA_PROGRAM_STR);
        let spl_prog = Pubkey::from_str_const(SPL_TOKEN_PROGRAM_STR);
        let t22_prog = Pubkey::from_str_const(TOKEN_2022_PROGRAM_STR);
        let derive_ata = |owner: &Pubkey, tok_prog: &Pubkey, mint: &Pubkey| -> Pubkey {
            Pubkey::find_program_address(
                &[owner.as_ref(), tok_prog.as_ref(), mint.as_ref()],
                &ata_prog,
            )
            .0
        };

        let mut mints: Vec<Pubkey> = Vec::with_capacity(1 + signed.opportunity.legs.len() * 2);
        let mut push_unique_mint = |m: Pubkey| {
            if !mints.contains(&m) {
                mints.push(m);
            }
        };
        push_unique_mint(signed.opportunity.borrow_mint);
        for leg in &signed.opportunity.legs {
            push_unique_mint(leg.input_mint);
            push_unique_mint(leg.output_mint);
        }

        let mut remap: Vec<(Pubkey, Pubkey)> = Vec::with_capacity(2 + mints.len() * 2);
        remap.push((real_payer, sim_payer));
        remap.push((
            arb_executor::dex_cpi::pumpswap::real::user_volume_accumulator_pda(&real_payer),
            arb_executor::dex_cpi::pumpswap::real::user_volume_accumulator_pda(&sim_payer),
        ));
        for mint in &mints {
            for tok_prog in [&spl_prog, &t22_prog] {
                remap.push((
                    derive_ata(&real_payer, tok_prog, mint),
                    derive_ata(&sim_payer, tok_prog, mint),
                ));
            }
        }

        let VersionedMessage::V0(ref mut msg) = vtx.message else {
            return None;
        };
        if msg.account_keys.first() != Some(&real_payer) {
            return None;
        }
        for key in &mut msg.account_keys {
            if let Some((_, new_k)) = remap.iter().find(|(old_k, _)| old_k == key) {
                *key = *new_k;
            }
        }
        for i in 0..msg.account_keys.len() {
            for j in (i + 1)..msg.account_keys.len() {
                if msg.account_keys[i] == msg.account_keys[j] {
                    return None;
                }
            }
        }
    }

    let sig_len = vtx.signatures.len().max(1);
    vtx.signatures = vec![Signature::default(); sig_len];
    let raw = bincode::serialize(&vtx).ok()?;
    if raw.len() != signed.raw_tx_bytes.len() || raw.len() > MAX_TX_SIZE {
        return None;
    }
    Some(B64.encode(&raw))
}

#[inline]
fn update_native_wal_monotonic(
    wal_lamports: &AtomicU64,
    wal_slot: &AtomicU64,
    slot: u64,
    new_lamports: u64,
) -> u64 {
    let mut prev_slot = wal_slot.load(Ordering::Acquire);
    while slot >= prev_slot {
        match wal_slot.compare_exchange_weak(
            prev_slot,
            slot,
            Ordering::AcqRel,
            Ordering::Acquire,
        ) {
            Ok(_) => {
                wal_lamports.store(new_lamports, Ordering::Release);
                return new_lamports;
            }
            Err(actual) => prev_slot = actual,
        }
    }
    wal_lamports.load(Ordering::Acquire)
}

#[inline]
fn should_requeue_missing_confirmed_tx(
    has_tx_json: bool,
    retries: u8,
    sent_slot: u64,
    cur_slot: u64,
) -> bool {
    const MAX_GET_TX_RETRIES: u8 = 5;
    !has_tx_json && retries < MAX_GET_TX_RETRIES && sent_slot.saturating_add(150) >= cur_slot
}

/// Parse `(raw_payer_delta_lamports, recoverable_created_rent_lamports, post_payer_lamports)`
/// from a `getTransaction` JSON `result`.
fn parse_confirmed_balance_rent_and_post_lamports(
    result: &serde_json::Value,
    payer_b58: &str,
    known_rent_pks: &[String],
) -> Option<(i64, u64, u64)> {
    let meta = result.get("meta")?;
    let pre = meta.get("preBalances")?.as_array()?;
    let post = meta.get("postBalances")?.as_array()?;
    let post_payer_lamports = post.first()?.as_u64()?;
    let raw_delta = (post_payer_lamports as i64).saturating_sub(pre.first()?.as_i64()?);

    let mut payer_token_indices: Vec<usize> = Vec::new();
    let mut payer_post_wsol_raw: Vec<(usize, u64)> = Vec::new();
    if let Some(post_toks) = meta.get("postTokenBalances").and_then(|v| v.as_array()) {
        for entry in post_toks {
            let is_payer = entry
                .get("owner")
                .and_then(|v| v.as_str())
                .is_some_and(|o| o == payer_b58);
            if is_payer {
                if let Some(idx) = entry.get("accountIndex").and_then(|v| v.as_u64()) {
                    let idx_u = idx as usize;
                    payer_token_indices.push(idx_u);
                    if entry.get("mint").and_then(|v| v.as_str()) == Some(SOL_MINT) {
                        if let Some(raw_amt) = entry
                            .pointer("/uiTokenAmount/amount")
                            .and_then(|v| v.as_str())
                            .and_then(|s| s.parse::<u64>().ok())
                        {
                            payer_post_wsol_raw.push((idx_u, raw_amt));
                        }
                    }
                }
            }
        }
    }

    let static_keys = result
        .pointer("/transaction/message/accountKeys")
        .and_then(|v| v.as_array());
    let loaded_w = meta
        .pointer("/loadedAddresses/writable")
        .and_then(|v| v.as_array());
    let loaded_r = meta
        .pointer("/loadedAddresses/readonly")
        .and_then(|v| v.as_array());
    fn extract_pk_str(v: &serde_json::Value) -> Option<&str> {
        v.as_str()
            .or_else(|| v.get("pubkey").and_then(|p| p.as_str()))
    }
    let resolve_key_str = |idx: usize| -> Option<&str> {
        let s_len = static_keys.map_or(0, Vec::len);
        if idx < s_len {
            return static_keys?.get(idx).and_then(extract_pk_str);
        }
        let rem = idx - s_len;
        let w_len = loaded_w.map_or(0, Vec::len);
        if rem < w_len {
            return loaded_w?.get(rem).and_then(extract_pk_str);
        }
        let rem2 = rem - w_len;
        loaded_r?.get(rem2).and_then(extract_pk_str)
    };

    let mut created_rent: u64 = 0;
    for (idx, (pr, po)) in pre.iter().zip(post.iter()).enumerate().skip(1) {
        let pr_u = pr.as_u64().unwrap_or(0);
        let po_u = po.as_u64().unwrap_or(0);
        if pr_u == 0 && po_u > 0 {
            let is_owned_token_acct = payer_token_indices.contains(&idx);
            let is_known_rent_acct = !known_rent_pks.is_empty()
                && resolve_key_str(idx).is_some_and(|k| known_rent_pks.iter().any(|p| p == k));
            if is_owned_token_acct || is_known_rent_acct {
                // Subtract wrapped SOL token balance on newly created WSOL ATAs so WSOL profit
                // is never double-counted in both `created_rent` and `wsol_token_delta`.
                let wsol_raw = payer_post_wsol_raw
                    .iter()
                    .find(|(i, _)| *i == idx)
                    .map(|(_, amt)| *amt)
                    .unwrap_or(0);
                created_rent = created_rent.saturating_add(po_u.saturating_sub(wsol_raw));
            }
        }
    }
    Some((raw_delta, created_rent, post_payer_lamports))
}

#[cfg(test)]
fn parse_confirmed_balance_and_rent_lamports(
    result: &serde_json::Value,
    payer_b58: &str,
    known_rent_pks: &[String],
) -> Option<(i64, u64)> {
    parse_confirmed_balance_rent_and_post_lamports(result, payer_b58, known_rent_pks)
        .map(|(delta, rent, _)| (delta, rent))
}

/// Guard against late Shred marks: skips any key whose `AccountStore` state has already moved
/// past `slot` or already applied `(slot, sig8)` via Geyser.
#[inline]
fn mark_shred_dirty_guarded(
    dirty: &ShredDirtySet,
    store: &AccountStore,
    keys: &[[u8; 32]],
    slot: u64,
    sig8: Option<u64>,
) {
    if slot == 0 || store.watermark_slot().max(store.max_slot()) > slot {
        return;
    }
    for k in keys {
        if store.last_write_slot(k).is_some_and(|s| s > slot) {
            continue;
        }
        if sig8.is_some_and(|s8| store.has_applied_tx(k, slot, s8)) {
            continue;
        }
        dirty.mark_write_locked_with_sig(k, slot, sig8);
    }
}

/// Pure predicate deciding whether `fra-brain-rt` can short-circuit the full solver
/// on `leader_geo_skips` (caller MUST still mark `writable_watched` dirty before continuing).
#[inline]
fn should_skip_shred_solver_on_geo(
    swqos_armed: bool,
    swqos_policy_ok: bool,
    tip_armed: bool,
    br_armed: bool,
) -> bool {
    !((swqos_armed && swqos_policy_ok) || tip_armed || br_armed)
}

/// Sticky RPC failover + token-bucket + exponential backoff with deterministic jitter on HTTP 429.
struct RpcFailoverGuard {
    primary_unsupported: std::sync::atomic::AtomicBool,
    min_spacing_ms: u64,
    last_fallback_ms: AtomicU64,
}

impl RpcFailoverGuard {
    fn new(min_spacing_ms: u64) -> Self {
        Self {
            primary_unsupported: std::sync::atomic::AtomicBool::new(false),
            min_spacing_ms,
            last_fallback_ms: AtomicU64::new(0),
        }
    }

    async fn pace_fallback(&self) {
        if self.min_spacing_ms == 0 {
            return;
        }
        let now = now_mono_ms();
        let prev = self.last_fallback_ms.load(Ordering::Relaxed);
        let elapsed = now.saturating_sub(prev);
        if prev > 0 && elapsed < self.min_spacing_ms {
            tokio::time::sleep(Duration::from_millis(self.min_spacing_ms - elapsed)).await;
        }
        self.last_fallback_ms.store(now_mono_ms(), Ordering::Relaxed);
    }

    #[inline]
    fn is_plan_unsupported(v: &serde_json::Value) -> bool {
        matches!(
            v.get("error").and_then(|e| e.get("code")).and_then(|c| c.as_i64()),
            Some(-32601) | Some(-32011)
        )
    }

    async fn post_json(
        &self,
        http_client: &reqwest::Client,
        primary_url: &str,
        fallback_url: &str,
        body: &serde_json::Value,
    ) -> Option<serde_json::Value> {
        let sticky_fb = self.primary_unsupported.load(Ordering::Acquire)
            && !fallback_url.is_empty()
            && fallback_url != primary_url;
        if !sticky_fb {
            if let Ok(resp) = http_client.post(primary_url).json(body).send().await {
                if let Ok(ok_r) = resp.error_for_status() {
                    if let Ok(v) = ok_r.json::<serde_json::Value>().await {
                        if !Self::is_plan_unsupported(&v) {
                            return Some(v);
                        }
                        self.primary_unsupported.store(true, Ordering::Release);
                    }
                }
            }
        }
        if fallback_url.is_empty() || fallback_url == primary_url {
            return None;
        }
        for attempt in 0..3u32 {
            self.pace_fallback().await;
            if attempt > 0 {
                let base_ms = 500u64 << (attempt - 1);
                let jitter_ms = (now_mono_ms().wrapping_mul(37)) % 250;
                tokio::time::sleep(Duration::from_millis(base_ms + jitter_ms)).await;
            }
            match http_client.post(fallback_url).json(body).send().await {
                Ok(resp) if resp.status() == reqwest::StatusCode::TOO_MANY_REQUESTS => continue,
                Ok(resp) => {
                    let ok_r = resp.error_for_status().ok()?;
                    return ok_r.json::<serde_json::Value>().await.ok();
                }
                Err(_) => continue,
            }
        }
        None
    }
}

/// Resolve `AUTO_PUBLIC_FALLBACK` RPC URL without leaking any secret (testable pure helper):
/// 1) `config.erpc.edge_rpc_endpoint` (expanded, no `{`, distinct from primary),
/// 2) `edge_env_key` (`ERPC_EDGE_KEY`) -> `https://edge.erpc.global?api-key=<KEY>` (distinct from primary),
/// 3) `config.network.rpc_url` (no `{`, distinct from primary),
/// 4) `https://api.mainnet-beta.solana.com`.
fn resolve_failover_rpc_url_with_edge_key(
    config: &AppConfig,
    primary_rpc_url: &str,
    edge_env_key: Option<&str>,
) -> String {
    let primary_norm = primary_rpc_url.trim().trim_end_matches('/');
    if config.erpc.enabled && !config.erpc.edge_rpc_endpoint.trim().is_empty() {
        let edge = config.effective_edge_rpc_url();
        let edge_norm = edge.trim().trim_end_matches('/');
        if !edge_norm.is_empty() && !edge_norm.contains('{') && edge_norm != primary_norm {
            return edge;
        }
    }
    if let Some(k) = edge_env_key.map(str::trim).filter(|k| !k.is_empty()) {
        let edge = format!("https://edge.erpc.global?api-key={k}");
        if edge.trim_end_matches('/') != primary_norm {
            return edge;
        }
    }
    let net_url = config.network.rpc_url.trim();
    if !net_url.is_empty()
        && !net_url.contains('{')
        && net_url.trim_end_matches('/') != primary_norm
    {
        return net_url.to_string();
    }
    PUBLIC_SOLANA_FALLBACK_RPC.to_string()
}

fn resolve_failover_rpc_url(config: &AppConfig, primary_rpc_url: &str) -> String {
    let edge_key = std::env::var("ERPC_EDGE_KEY").ok();
    resolve_failover_rpc_url_with_edge_key(config, primary_rpc_url, edge_key.as_deref())
}

/// Minimum keys required before creating a brand-new ALT table on a tight budget,
/// preventing rent fragmentation across half-empty tables (`EXTEND_WIRE_SAFE_BATCH = 24`).
const MIN_NEW_ALT_BATCH_KEYS: usize = EXTEND_WIRE_SAFE_BATCH;

/// Compute the largest affordable prefix of `candidate_keys` and its exact total lamport
/// requirement (`reserve_lamports + provisioning_cost`) using `EXTEND_WIRE_SAFE_BATCH` (24)
/// and `ALT_TX_FEE_LAMPORTS` (`10_000` L/TX).
///
/// Returns `None` when `0` keys are affordable OR when creating a brand-new table on a tight
/// budget cannot fund at least `MIN_NEW_ALT_BATCH_KEYS` (`24` keys).
fn plan_affordable_alt_batch(
    cur_bal_lamports: u64,
    reserve_lamports: u64,
    needs_new_table: bool,
    candidate_keys: usize,
) -> Option<(usize, u64)> {
    if candidate_keys == 0 {
        return None;
    }
    let affordable = max_affordable_alt_keys(
        cur_bal_lamports,
        reserve_lamports,
        needs_new_table,
        candidate_keys,
    );
    if affordable == 0 {
        return None;
    }
    if needs_new_table
        && affordable < MIN_NEW_ALT_BATCH_KEYS
        && max_affordable_alt_keys(
            cur_bal_lamports,
            reserve_lamports,
            true,
            MIN_NEW_ALT_BATCH_KEYS,
        ) < MIN_NEW_ALT_BATCH_KEYS
    {
        return None;
    }
    let cost = estimate_alt_provisioning_cost_lamports(needs_new_table, affordable);
    Some((affordable, reserve_lamports.saturating_add(cost)))
}

const E8_SURVIVAL_WSOL_RESERVE_LAMPORTS: u64 = 5_000_000;
const E8_MAX_PROTECTED_OWN_WSOL_LAMPORTS: u64 = 100_000_000;

/// Dynamic WSOL reserve floor for the `#E8` WSOL -> Native SOL rebalancer.
///
/// When `own_wsol_enabled` is armed and native SOL is healthy (`>= min_hub_balance_lamports`,
/// e.g. `0.030 SOL`), preserve the boot `Own-WSOL` fast-path capital (capped at `0.10 SOL`, floor
/// `0.005 SOL`) so `#E8` only sweeps surplus arbitrage profits above the fast-path capital.
/// When native SOL drops below `min_hub_balance_lamports` (survival mode), drop the floor to
/// `5_000_000 L` (`0.005 SOL`) to rescue native gas and prevent shutdown.
fn compute_e8_wsol_reserve_lamports(
    own_wsol_enabled: bool,
    boot_own_wsol_lamports: u64,
    cur_native_lamports: u64,
    min_hub_balance_lamports: u64,
) -> u64 {
    if own_wsol_enabled && cur_native_lamports >= min_hub_balance_lamports {
        boot_own_wsol_lamports
            .min(E8_MAX_PROTECTED_OWN_WSOL_LAMPORTS)
            .max(E8_SURVIVAL_WSOL_RESERVE_LAMPORTS)
    } else {
        E8_SURVIVAL_WSOL_RESERVE_LAMPORTS
    }
}

// `derive_pumpswap_fee_accounts`, `collect_prioritized_alt_keys`, `build_realistic_p2_static_alt`,
// and `estimate_realistic_v0_tx_bytes` are hosted in `arb_b2b_engine::blackbox_v0` for direct
// Windows MinGW-GNU unit testability (`T4`).

async fn fetch_confirmed_tx_json(
    http_client: &reqwest::Client,
    rpc_url: &str,
    fallback_rpc_url: &str,
    guard: &RpcFailoverGuard,
    sig_b58: &str,
) -> Option<serde_json::Value> {
    let body = serde_json::json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "getTransaction",
        "params": [
            sig_b58,
            {
                "encoding": "json",
                "maxSupportedTransactionVersion": 1,
                "commitment": "confirmed"
            }
        ]
    });
    let v = guard.post_json(http_client, rpc_url, fallback_rpc_url, &body).await?;
    v.get("result").filter(|r| !r.is_null()).cloned()
}

#[allow(dead_code)]
async fn fetch_confirmed_balance_and_rent_lamports(
    http_client: &reqwest::Client,
    rpc_url: &str,
    sig_b58: &str,
    payer_b58: &str,
    known_rent_pks: &[String],
) -> Option<(i64, u64)> {
    let guard = RpcFailoverGuard::new(0);
    let result = fetch_confirmed_tx_json(http_client, rpc_url, "", &guard, sig_b58).await?;
    parse_confirmed_balance_rent_and_post_lamports(&result, payer_b58, known_rent_pks)
        .map(|(delta, rent, _)| (delta, rent))
}

async fn fetch_confirmed_blockhash_atomic(
    http_client: &reqwest::Client,
    rpc_url: &str,
) -> Option<(u64, [u8; 32], u64)> {
    let body = serde_json::json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "getLatestBlockhash",
        "params": [{ "commitment": "confirmed" }]
    });
    let resp = http_client.post(rpc_url).json(&body).send().await.ok()?;
    let v: serde_json::Value = resp.error_for_status().ok()?.json().await.ok()?;
    let res = v.get("result")?;
    let slot = res.get("context")?.get("slot")?.as_u64()?;
    let val = res.get("value")?;
    let bh_str = val.get("blockhash")?.as_str()?;
    let height = val.get("lastValidBlockHeight")?.as_u64().unwrap_or(0);
    let mut bh = [0u8; 32];
    let written = bs58::decode(bh_str).onto(&mut bh).ok()?;
    (written == 32).then_some((slot, bh, height))
}

fn try_claim_jito_interval(last_jito_ms: &AtomicU64, min_interval_ms: u64) -> bool {
    let now = now_mono_ms();
    let prev = last_jito_ms.load(Ordering::Relaxed);
    if now.saturating_sub(prev) < min_interval_ms {
        return false;
    }
    last_jito_ms
        .compare_exchange(prev, now, Ordering::AcqRel, Ordering::Relaxed)
        .is_ok()
}

#[inline]
fn extract_first_tx_sig(raw_tx: &[u8]) -> Option<[u8; 64]> {
    if raw_tx.first().copied() == Some(0x81) {
        let n_sigs = usize::from(*raw_tx.get(1)?);
        let sigs_bytes = n_sigs.checked_mul(64)?;
        if n_sigs == 0 || n_sigs > 64 || raw_tx.len() < 42usize.saturating_add(sigs_bytes) {
            return None;
        }
        let start = raw_tx.len() - sigs_bytes;
        return raw_tx.get(start..start + 64)?.try_into().ok();
    }
    if raw_tx.len() < 65 || !(1..=127).contains(&raw_tx[0]) {
        return None;
    }
    raw_tx[1..65].try_into().ok()
}

#[inline]
fn required_native_sol_lamports(
    min_sol_lamports: u64,
    rent_needed: u64,
    opp: &ArbOpportunity,
    wsol_mint: &Pubkey,
    inline_close_wsol_ata: bool,
) -> u64 {
    let no_close_unwrap = !inline_close_wsol_ata || opp.use_own_wsol || opp.borrow_mint != *wsol_mint;
    let native_reserve = if no_close_unwrap {
        opp.relay_tip_lamports
            .saturating_add(opp.base_tx_fee_lamports)
            .saturating_add(opp.partner_rebate_lamports)
    } else {
        0
    };
    min_sol_lamports
        .saturating_add(rent_needed)
        .saturating_add(native_reserve)
}

static OFA_LIVE_BUNDLE_SAFE: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
static RPC_CONFIRMED_ABSENT_GEN: AtomicU64 = AtomicU64::new(0);

fn global_rpc_confirmed_absent_pks() -> &'static PlRwLock<FxHashSet<Pubkey>> {
    static SET: std::sync::OnceLock<PlRwLock<FxHashSet<Pubkey>>> = std::sync::OnceLock::new();
    SET.get_or_init(|| PlRwLock::new(FxHashSet::default()))
}

/// Clamp `max_borrow_wsol_raw` & `max_borrow_usdc_raw` in `O(1)` (`~15 ns`, `0` RPC) to `99.5%`
/// of the live free liquidity sitting in Kamino's on-chain SPL supply vaults (`AccountStore`).
/// Borrow ceiling after the live Kamino vault: 99.5% of the available liquidity, never
/// below `own_inventory_raw` (funds already held, which need no loan).
#[inline]
fn risk_pnl_lamports_with_fx(
    sol_trading_pnl: i64,
    is_wsol: bool,
    realized_usdc_delta_raw: Option<i64>,
    lamports_per_1m_usdc: u64,
) -> i64 {
    let Some(delta) = realized_usdc_delta_raw.filter(|_| !is_wsol) else {
        return sol_trading_pnl;
    };
    let (num, den) = if lamports_per_1m_usdc > 0 {
        (i128::from(lamports_per_1m_usdc), 1_000_000i128)
    } else {
        let fx = SolverConfigInt::default();
        (
            i128::from(fx.usdc_to_lamports_num),
            i128::from(fx.usdc_to_lamports_den.max(1)),
        )
    };
    let conv = (i128::from(delta) * num) / den;
    sol_trading_pnl.saturating_add(conv.clamp(i128::from(i64::MIN), i128::from(i64::MAX)) as i64)
}

#[cfg(test)]
#[inline]
fn risk_pnl_lamports(sol_trading_pnl: i64, is_wsol: bool, realized_usdc_delta_raw: Option<i64>) -> i64 {
    risk_pnl_lamports_with_fx(sol_trading_pnl, is_wsol, realized_usdc_delta_raw, 0)
}

/// Sum of the payer-owned token balance change for `mint_b58` in a `getTransaction` JSON `result`.
fn parse_payer_token_delta_raw(
    result: &serde_json::Value,
    payer_b58: &str,
    mint_b58: &str,
) -> Option<i64> {
    let meta = result.get("meta")?;
    // A token account created inside the TX (cold ATA) has no pre-entry, and some RPC
    // encodings omit / null an empty side entirely. Treat ONE missing side as empty, but
    // stay `None` (unknown) when the node returned no token-balance data at all.
    let pre_present = meta.get("preTokenBalances").is_some_and(|v| v.is_array());
    let post_present = meta.get("postTokenBalances").is_some_and(|v| v.is_array());
    if !pre_present && !post_present {
        return None;
    }
    let sum = |key: &str| -> Option<i128> {
        let mut total: i128 = 0;
        let arr = match meta.get(key) {
            None | Some(serde_json::Value::Null) => return Some(0),
            Some(v) => v.as_array()?,
        };
        for e in arr {
            let owner_ok = e.get("owner").and_then(|v| v.as_str()) == Some(payer_b58);
            let mint_ok = e.get("mint").and_then(|v| v.as_str()) == Some(mint_b58);
            if owner_ok && mint_ok {
                let amt = e.pointer("/uiTokenAmount/amount")?.as_str()?.parse::<i128>().ok()?;
                total += amt;
            }
        }
        Some(total)
    };
    let d = sum("postTokenBalances")? - sum("preTokenBalances")?;
    i64::try_from(d).ok()
}

/// Returns `ΔWSOL` (`postTokenBalances[SOL_MINT] - preTokenBalances[SOL_MINT]`) across ALL
/// WSOL-denominated trades (`is_wsol == true`), covering both `Own-WSOL` and `Kamino Flash-Loan WSOL`
/// when `inline_close_wsol_ata = false` leaves realized profit inside the persistent WSOL ATA.
#[inline]
fn reconcile_wsol_token_delta(
    tx_res_opt: Option<&serde_json::Value>,
    payer_b58: &str,
    is_wsol: bool,
) -> i64 {
    if is_wsol {
        tx_res_opt
            .and_then(|res| parse_payer_token_delta_raw(res, payer_b58, SOL_MINT))
            .unwrap_or(0)
    } else {
        0
    }
}

#[inline]
fn update_own_wsol_ata_balance(own_wsol_bal: &AtomicU64, lamports: u64, data: &[u8]) {
    if lamports == 0 || data.len() < 72 {
        own_wsol_bal.store(0, Ordering::Relaxed);
        return;
    }
    if let Ok(amt_bytes) = <[u8; 8]>::try_from(&data[64..72]) {
        own_wsol_bal.store(u64::from_le_bytes(amt_bytes), Ordering::Relaxed);
    }
}

#[inline]
fn sync_live_own_wsol_into_solver_cfg(
    eval_cfg: &mut SolverConfigInt,
    own_wsol_enabled: bool,
    live_own_wsol_raw: u64,
) {
    eval_cfg.own_wsol_balance_raw = if own_wsol_enabled {
        live_own_wsol_raw
    } else {
        0
    };
    if own_wsol_enabled || eval_cfg.own_wsol_balance_raw > 0 {
        eval_cfg.inline_close_wsol_ata = false;
    }
}

#[inline]
fn apply_boot_static_keys_scope(
    store: &mut AccountStore,
    boot_static_keys: &mut HashSet<String>,
    watch_dyn: &Arc<std::sync::RwLock<HashSet<String>>>,
    full_bin_scope: &Arc<PlRwLock<FxHashSet<[u8; 32]>>>,
    extra_pks: &[Pubkey],
) {
    {
        let mut w_dyn = watch_dyn.write().expect("watch_arc write");
        let mut f_dyn = full_bin_scope.write();
        for &pk in extra_pks {
            let s = pk.to_string();
            boot_static_keys.insert(s.clone());
            w_dyn.insert(s);
            let kb = pk.to_bytes();
            f_dyn.insert(kb);
            store.track(kb);
        }
    }
    store.set_stream_scope(Some(StreamScope {
        static_keys: boot_static_keys.clone(),
        dynamic: Arc::clone(watch_dyn),
    }));
}

#[inline]
fn should_penalize_risk_on_revert(
    opp_group_key: (u64, u64),
    landed_opp_groups: &FxHashSet<(u64, u64)>,
) -> bool {
    !landed_opp_groups.contains(&opp_group_key)
}

#[inline]
fn should_defer_reverted_sibling_for_settlement(
    _opp_group_key: (u64, u64),
    get_tx_retries: u8,
    has_active_inflight_sibling: bool,
) -> bool {
    has_active_inflight_sibling && get_tx_retries < 2
}

fn apply_reconciled_revert_to_risk(
    rm: &mut RiskManager,
    loss_lamports: u64,
    new_wal_lamports: u64,
    penalize_risk: bool,
) {
    if penalize_risk {
        rm.record_cycle_lamports(
            -(loss_lamports.min(i64::MAX as u64) as i64),
            new_wal_lamports,
        );
        rm.record_revert_outcome(true);
    } else {
        rm.record_collateral_fee_loss_lamports(loss_lamports, new_wal_lamports);
    }
}

#[inline]
const fn effective_simgate_retry_ms(_config: &AppConfig) -> u64 {
    0
}

fn validate_live_env_keys(config: &AppConfig, dry_run: bool) -> Result<Vec<String>> {
    let mut warnings = Vec::new();
    let erpc_key_missing = config.erpc.enabled
        && !config.erpc.api_key_env.trim().is_empty()
        && config.erpc.resolve_api_key().trim().is_empty();
    let pinax_jwt_missing = config.b2b.enabled
        && !config.b2b.pinax_jwt_env.trim().is_empty()
        && config.b2b.resolve_pinax_jwt().trim().is_empty();
    if erpc_key_missing {
        if !dry_run {
            bail!(
                "Stage-2 live validation failed: {} is unset/empty",
                config.erpc.api_key_env
            );
        }
        warnings.push(format!(
            "{} is unset — export it before Stage-2 live launch",
            config.erpc.api_key_env
        ));
    }
    if pinax_jwt_missing {
        if !dry_run {
            bail!(
                "Stage-2 live validation failed: {} is unset/empty",
                config.b2b.pinax_jwt_env
            );
        }
        warnings.push(format!(
            "{} is unset — Pinax curation will degrade to native DEX feeds",
            config.b2b.pinax_jwt_env
        ));
    }
    Ok(warnings)
}

fn validate_live_router_prereqs(config: &AppConfig, dry_run: bool) -> Result<()> {
    if !dry_run && config.execution.pinocchio_router_enabled {
        let pk = Pubkey::from_str(config.execution.pinocchio_router_program_id.trim())
            .context("invalid execution.pinocchio_router_program_id")?;
        if pk == Pubkey::default() {
            bail!("execution.pinocchio_router_program_id cannot be default Pubkey when enabled");
        }
        if config.execution.in_ram_svm_sim_enabled {
            let elf_path = Path::new(config.execution.pinocchio_router_elf_path.trim());
            if !elf_path.is_file() {
                bail!(
                    "execution.pinocchio_router_elf_path missing in Stage-2 Live: {}",
                    elf_path.display()
                );
            }
        }
    }
    Ok(())
}

fn validate_live_outbound_rails(
    dry_run: bool,
    has_ofa: bool,
    has_jito: bool,
    has_br: bool,
    has_swqos: bool,
) -> Result<()> {
    if !dry_run && !has_ofa && !has_jito && !has_br && !has_swqos {
        bail!(
            "Stage-2 Live boot aborted: 0 outbound execution rails armed (erpc_swqos/ofa/jito/blockrazor all disabled or failed to connect)"
        );
    }
    Ok(())
}

#[inline]
fn is_inram_svm_ready_for_router(
    sim: &InRamSvmSimulator,
    router_program_id_opt: Option<Pubkey>,
) -> bool {
    sim.is_boot_ready()
        && sim.loaded_program_count() > 0
        && router_program_id_opt.map_or(true, |rpk| sim.has_program(&rpk))
}

fn init_inram_svm_for_startup(enabled: bool) -> Option<Arc<InRamSvmSimulator>> {
    enabled.then(|| {
        let sim = Arc::new(InRamSvmSimulator::new_empty());
        sim.set_boot_ready(false);
        sim
    })
}

#[inline]
fn is_shadow_alt_pk(pk: &Pubkey) -> bool {
    pk.as_ref()[..31].iter().all(|&b| b == 0x5Au8)
}

fn tx_uses_shadow_alt(raw_tx_bytes: &[u8]) -> bool {
    if raw_tx_bytes.first() == Some(&0x81) {
        return false; // SIMD-0385 Transaction v1 uses static keys only (zero ALTs).
    }
    let Ok(tx) = bincode::deserialize::<solana_sdk::transaction::VersionedTransaction>(raw_tx_bytes)
    else {
        return false;
    };
    match &tx.message {
        solana_sdk::message::VersionedMessage::V0(v0) => v0
            .address_table_lookups
            .iter()
            .any(|l| is_shadow_alt_pk(&l.account_key)),
        _ => false,
    }
}

#[inline]
const fn effective_exact_max_slot_lag(configured: u64) -> u64 {
    if configured == 0 {
        2
    } else {
        configured
    }
}

#[inline]
fn slot_tx_budget_exhausted(packed: &AtomicU64, slot: u64, max_per_slot: u32) -> bool {
    if max_per_slot == 0 || slot == 0 {
        return false;
    }
    let cur = packed.load(Ordering::Acquire);
    (cur >> 16) == slot && ((cur & 0xFFFF) as u32) >= max_per_slot
}

#[inline]
fn try_claim_slot_tx_budget(packed: &AtomicU64, slot: u64, max_per_slot: u32) -> bool {
    if max_per_slot == 0 || slot == 0 {
        return true;
    }
    let max_cnt = max_per_slot.min(0xFFFF) as u64;
    let mut cur = packed.load(Ordering::Acquire);
    loop {
        let (cur_slot, cur_cnt) = (cur >> 16, cur & 0xFFFF);
        let next = if cur_slot > slot {
            // Strictly monotonic across Shred (S+1) vs Geyser (S): never let an older slot reset a newer slot's budget.
            return false;
        } else if cur_slot < slot {
            (slot << 16) | 1
        } else if cur_cnt >= max_cnt {
            return false;
        } else {
            (slot << 16) | (cur_cnt + 1)
        };
        match packed.compare_exchange_weak(cur, next, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => return true,
            Err(actual) => cur = actual,
        }
    }
}

#[inline]
fn session_loss_limit_reached(
    session_pnl_lamports: &AtomicI64,
    max_session_loss_lamports: u64,
) -> bool {
    if max_session_loss_lamports == 0 {
        return false;
    }
    let threshold = -(max_session_loss_lamports.min(i64::MAX as u64) as i64);
    session_pnl_lamports.load(Ordering::Acquire) <= threshold
}

/// Reconciled + live Geyser mark-to-market session stop-loss guard:
/// trips immediately if reconciled `session_pnl_lamports <= -max_session_loss_lamports`, OR
/// (when `inflight_txs == 0`) if live on-chain `(SOL_t + WSOL_t + recoverable_credits_t)` has
/// drawn down by at least `max_session_loss_lamports` below boot `(SOL_0 + WSOL_0)`.
#[inline]
#[allow(clippy::too_many_arguments)]
fn session_equity_loss_limit_reached(
    session_pnl_lamports: &AtomicI64,
    initial_equity_lamports: u64,
    cur_sol_lamports: u64,
    cur_wsol_lamports: u64,
    recoverable_credits_lamports: u64,
    inflight_txs: usize,
    max_session_loss_lamports: u64,
) -> bool {
    if max_session_loss_lamports == 0 {
        return false;
    }
    if session_loss_limit_reached(session_pnl_lamports, max_session_loss_lamports) {
        return true;
    }
    if initial_equity_lamports > 0 && inflight_txs == 0 && cur_sol_lamports > 0 {
        let cur_equity = cur_sol_lamports
            .saturating_add(cur_wsol_lamports)
            .saturating_add(recoverable_credits_lamports);
        if initial_equity_lamports.saturating_sub(cur_equity) >= max_session_loss_lamports {
            return true;
        }
    }
    false
}

/// Panic-safe RAII counter marking an on-chain ALT create/extend TX as in-flight so
/// live Geyser mark-to-market equity checks never trip on transient rent debits before
/// `alt_rent_spent_lamports` is reconciled (reconciled `session_pnl_lamports` stop-loss
/// remains 100% enforced throughout).
struct AltInflightGuard<'a>(&'a AtomicUsize);

impl<'a> AltInflightGuard<'a> {
    #[inline]
    fn new(counter: &'a AtomicUsize) -> Self {
        counter.fetch_add(1, Ordering::AcqRel);
        Self(counter)
    }
}

impl Drop for AltInflightGuard<'_> {
    #[inline]
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

#[inline]
fn compute_profit_factor_x100(
    gross_captured_lamports: u64,
    tx_cost_spent_lamports: u64,
) -> u64 {
    if tx_cost_spent_lamports == 0 {
        return 0;
    }
    ((u128::from(gross_captured_lamports) * 100) / u128::from(tx_cost_spent_lamports))
        .min(u128::from(u64::MAX)) as u64
}

#[allow(clippy::too_many_arguments)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DryInramVerdict {
    Skipped,
    Ok {
        units_consumed: u64,
        est_mainnet_cu: u64,
        outbound_cu_limit: u64,
    },
    VictimReverted,
    OurTxReverted,
    IncompleteState,
}

/// Extract the calibrated `loaded_accounts_data_size_limit` (u32 LE) from a SIMD-0385
/// Transaction v1 (`0x81`, `config_mask = 0x0F`) payload so in-place CU/priority recalibration
/// preserves the original page-aligned limit.
fn extract_v1_loaded_data_limit(raw: &[u8]) -> Option<u32> {
    if raw.len() < 42 + 32 + 16 + 64 || raw[0] != 0x81 {
        return None;
    }
    let mask = u32::from_le_bytes([raw[4], raw[5], raw[6], raw[7]]);
    if mask != 0x0F {
        return None;
    }
    let n_addr = usize::from(raw[41]);
    if n_addr == 0 || n_addr > 64 {
        return None;
    }
    let cfg_off = 42usize.checked_add(n_addr.checked_mul(32)?)?;
    let end = cfg_off.checked_add(16)?;
    if end + 64 > raw.len() {
        return None;
    }
    Some(u32::from_le_bytes([
        raw[cfg_off + 12],
        raw[cfg_off + 13],
        raw[cfg_off + 14],
        raw[cfg_off + 15],
    ]))
}

#[inline]
fn recalibrate_and_sign_payload(
    payload: &mut SignedV0Payload,
    vtx: &mut VersionedTransaction,
    cu_limit: u32,
    prio_budget_lamports: u64,
    payer: &Keypair,
) -> bool {
    if payload.raw_tx_bytes.first() == Some(&0x81) {
        let loaded_data_limit =
            extract_v1_loaded_data_limit(&payload.raw_tx_bytes).unwrap_or(512 * 1024);
        recalibrate_and_sign_v1_payload(
            payload,
            prio_budget_lamports,
            cu_limit,
            loaded_data_limit,
            payer,
        )
    } else {
        recalibrate_and_sign_v0_payload(payload, vtx, cu_limit, prio_budget_lamports, payer)
    }
}

fn run_dry_run_inram_svm_check(
    inram_svm: Option<&Arc<InRamSvmSimulator>>,
    store: &Arc<PlRwLock<AccountStore>>,
    warm_alts: &Arc<LockFreeWarmAltCache>,
    signed: &SignedV0Payload,
    sim_vtx: Option<&VersionedTransaction>,
    legacy_spl_counts: (u32, u32),
    route: &str,
    source: &str,
    slot: u64,
    last_sim_ms: &mut u64,
    ok_cnt: &AtomicU64,
    rej_cnt: &AtomicU64,
    fb_cnt: &AtomicU64,
    backfill_tx: Option<&mpsc::Sender<Vec<Pubkey>>>,
    in_flight_backfill: &PlRwLock<FxHashSet<Pubkey>>,
    preblock_victim_opt: Option<&(VersionedTransaction, Vec<(Pubkey, solana_sdk::account::Account)>)>,
    realistic_tx_bytes_opt: Option<usize>,
    client_sig: &str,
) -> (Option<(u64, u64, u64)>, DryInramVerdict) {
    let Some(sim) = inram_svm else {
        return (None, DryInramVerdict::Skipped);
    };
    if !sim.is_boot_ready() || sim.loaded_program_count() == 0 {
        return (None, DryInramVerdict::Skipped);
    }
    let now_ms = now_mono_ms();
    if now_ms.saturating_sub(*last_sim_ms) < 5 {
        return (None, DryInramVerdict::Skipped);
    }
    let victim_built = preblock_victim_opt.is_some();
    *last_sim_ms = now_ms;
    static LAST_DRY_SYNCED_ABS_GEN: AtomicU64 = AtomicU64::new(0);
    let cur_gen = RPC_CONFIRMED_ABSENT_GEN.load(Ordering::Acquire);
    if cur_gen != LAST_DRY_SYNCED_ABS_GEN.load(Ordering::Relaxed) {
        sim.sync_verified_absent_set(&global_rpc_confirmed_absent_pks().read());
        LAST_DRY_SYNCED_ABS_GEN.store(cur_gen, Ordering::Relaxed);
    }
    let out = {
        let st_guard = store.read();
        let alt_tables = warm_alts.load().active_lookup_accounts_at_slot(slot);
        if let Some((victim_vtx, overrides)) = preblock_victim_opt {
            let owned_vtx;
            let our_vtx_opt = if let Some(twin) = sim_vtx {
                Some(twin)
            } else {
                owned_vtx = bincode::deserialize::<VersionedTransaction>(&signed.raw_tx_bytes).ok();
                owned_vtx.as_ref()
            };
            match our_vtx_opt {
                Some(our_vtx) => sim.simulate_v0_with_preblock_victim_from_store(
                    victim_vtx,
                    overrides,
                    our_vtx,
                    &st_guard,
                    &alt_tables,
                    SIM_MEASURE_CU_CAP,
                    500_000_000,
                ),
                None => InRamSvmOutcome::IncompleteState {
                    reason: "failed bincode deserialization of VersionedTransaction".to_string(),
                    missing_keys: Vec::new(),
                    sim_us: 0,
                },
            }
        } else if let Some(twin) = sim_vtx {
            sim.simulate_v0_from_store_with_payer_lamports(
                twin,
                &st_guard,
                &alt_tables,
                SIM_MEASURE_CU_CAP,
                500_000_000,
            )
        } else {
            sim.simulate_v0_bytes_from_store_with_payer_lamports(
                &signed.raw_tx_bytes,
                &st_guard,
                &alt_tables,
                SIM_MEASURE_CU_CAP,
                500_000_000,
            )
        }
    };
    match out {
        InRamSvmOutcome::Ok {
            units_consumed,
            sim_us,
        } => {
            ok_cnt.fetch_add(1, Ordering::Relaxed);
            let (est_mainnet_cu, outbound_cu_limit) = project_mainnet_cu_limit(
                units_consumed,
                legacy_spl_counts,
                sim.uses_legacy_bundled_tokenkeg(),
            );
            let realistic_bytes = realistic_tx_bytes_opt.unwrap_or(signed.raw_tx_bytes.len());
            info!(
                source,
                slot,
                %route,
                client_sig,
                victim_built,
                litesvm_cu = units_consumed,
                est_mainnet_cu,
                outbound_cu_limit,
                sim_us,
                borrow_raw = signed.opportunity.flash_borrow_raw,
                gross_raw = signed.opportunity.gross_profit_raw,
                net_raw = signed.opportunity.net_profit_raw,
                wire_bytes = signed.raw_tx_bytes.len(),
                tx_v0_realistic_bytes = realistic_bytes,
                fits_1232 = realistic_bytes <= MAX_TX_SIZE,
                "[SHADOW INRAM-SVM PASS] LiteSVM simulated V0 bundle cleanly in RAM (0 SOL spent)"
            );
            (
                Some((units_consumed, est_mainnet_cu, outbound_cu_limit)),
                DryInramVerdict::Ok {
                    units_consumed,
                    est_mainnet_cu,
                    outbound_cu_limit,
                },
            )
        }
        InRamSvmOutcome::RuntimeError { err, sim_us } => {
            let victim_reverted = err.starts_with("preblock_victim_reverted:");
            if source == "SHRED"
                && preblock_victim_opt.is_none()
                && (err.contains("Custom(769)") || err.contains("Custom(768)"))
            {
                info!(
                    source,
                    slot,
                    %route,
                    client_sig,
                    victim_built,
                    sim_us,
                    net_raw = signed.opportunity.net_profit_raw,
                    reason = %err,
                    "[SHADOW INRAM-SVM EXPECTED-PREBLOCK-SLIPPAGE] Store holds pre-client-swap reserves in dry-run"
                );
                return (None, DryInramVerdict::OurTxReverted);
            }
            rej_cnt.fetch_add(1, Ordering::Relaxed);
            let realistic_bytes = realistic_tx_bytes_opt.unwrap_or(signed.raw_tx_bytes.len());
            info!(
                source,
                slot,
                %route,
                client_sig,
                victim_built,
                victim_reverted,
                sim_us,
                net_raw = signed.opportunity.net_profit_raw,
                tx_v0_realistic_bytes = realistic_bytes,
                fits_1232 = realistic_bytes <= MAX_TX_SIZE,
                reason = %err,
                "[SHADOW INRAM-SVM REJECT] LiteSVM reverted simulated V0 bundle"
            );
            (
                None,
                if victim_reverted {
                    DryInramVerdict::VictimReverted
                } else {
                    DryInramVerdict::OurTxReverted
                },
            )
        }
        InRamSvmOutcome::IncompleteState {
            reason,
            missing_keys,
            sim_us,
        } => {
            if !missing_keys.is_empty() {
                let st_ro = store.read();
                enqueue_backfill_keys(backfill_tx, in_flight_backfill, &st_ro, &missing_keys);
            }
            let prev_fb = fb_cnt.fetch_add(1, Ordering::Relaxed);
            if prev_fb < 50 || prev_fb % 25 == 0 {
                let missing_b58 = missing_keys
                    .iter()
                    .take(6)
                    .map(|k| k.to_string())
                    .collect::<Vec<_>>()
                    .join(",");
                info!(
                    source,
                    slot,
                    %route,
                    client_sig,
                    victim_built,
                    sim_us,
                    missing_cnt = missing_keys.len(),
                    missing_keys = %missing_b58,
                    reason = %reason,
                    "[SHADOW INRAM-SVM FALLBACK] Incomplete account state in RAM -> queued reactive backfill"
                );
            }
            (None, DryInramVerdict::IncompleteState)
        }
    }
}

#[cfg(test)]
fn clamp_borrow_cap_to_vault(
    configured_cap: u64,
    vault_available: u64,
    own_inventory_raw: u64,
) -> u64 {
    arb_b2b_engine::clamp_borrow_cap_to_vault(configured_cap, vault_available, own_inventory_raw)
}

#[inline]
fn swqos_interval_ms_from_cfg(cfg: &arb_config::ErpcSwqosConfig) -> u64 {
    cfg.min_send_interval_us().div_ceil(1_000)
}

#[inline]
fn effective_solver_relay_tip_floor(jito_tip_floor_lamports: u64, swqos_armed: bool) -> u64 {
    if swqos_armed {
        0
    } else {
        jito_tip_floor_lamports
    }
}

#[inline]
fn pick_swqos_build_config(
    enabled: bool,
    tip_enabled: bool,
    min_tip_lamports: u64,
    tip_cursor: &AtomicUsize,
) -> Option<SwqosBuildConfig> {
    if !enabled {
        return None;
    }
    let tip_account = if tip_enabled {
        let idx = tip_cursor.fetch_add(1, Ordering::Relaxed);
        Some(Pubkey::new_from_array(erpc_tip_recipient_bytes(idx)))
    } else {
        None
    };
    Some(SwqosBuildConfig {
        enabled: true,
        tip_account,
        min_tip_lamports: if tip_enabled { min_tip_lamports } else { 0 },
        ..Default::default()
    })
}

#[inline]
fn clamp_eval_cfg_to_live_kamino_vaults(
    eval_cfg: &mut SolverConfigInt,
    store: &AccountStore,
    kamino: &arb_executor::KaminoReservePair,
) {
    arb_b2b_engine::clamp_solver_config_to_live_kamino_state(eval_cfg, store, kamino);
}

fn intra_slot_shred_locks() -> &'static PlRwLock<(u64, FxHashSet<[u8; 32]>)> {
    static LOCKS: std::sync::OnceLock<PlRwLock<(u64, FxHashSet<[u8; 32]>)>> =
        std::sync::OnceLock::new();
    LOCKS.get_or_init(|| PlRwLock::new((0, FxHashSet::default())))
}

#[inline]
fn has_intra_slot_shred_lock(slot: u64, keys: &[[u8; 32]]) -> bool {
    if keys.is_empty() {
        return false;
    }
    let guard = intra_slot_shred_locks().read();
    guard.0 == slot && keys.iter().any(|k| guard.1.contains(k))
}

#[inline]
fn record_intra_slot_shred_locks(slot: u64, keys: &[[u8; 32]]) {
    if keys.is_empty() {
        return;
    }
    let mut guard = intra_slot_shred_locks().write();
    if guard.0 != slot {
        guard.0 = slot;
        guard.1.clear();
    }
    for k in keys {
        guard.1.insert(*k);
    }
}

#[inline]
fn clear_intra_slot_shred_lock_raw(key: &[u8; 32]) {
    intra_slot_shred_locks().write().1.remove(key);
}

#[inline]
fn clear_intra_slot_shred_lock_for_account(uni: &PoolUniverse, key: &[u8; 32]) {
    let mut guard = intra_slot_shred_locks().write();
    if guard.1.is_empty() {
        return;
    }
    guard.1.remove(key);
    let pk = Pubkey::new_from_array(*key);
    if let Some(&pid) = uni.pool_index_by_pk.get(&pk) {
        if let Some(meta) = uni.pools.get(usize::from(pid)) {
            if let Some(va) = meta.vault_a {
                guard.1.remove(&va.to_bytes());
            }
            if let Some(vb) = meta.vault_b {
                guard.1.remove(&vb.to_bytes());
            }
        }
        return;
    }
    for meta in &uni.pools {
        let hit_a = meta.vault_a.is_some_and(|v| v == pk);
        let hit_b = meta.vault_b.is_some_and(|v| v == pk);
        if hit_a || hit_b {
            guard.1.remove(&meta.pool_pk.to_bytes());
            if let Some(va) = meta.vault_a {
                guard.1.remove(&va.to_bytes());
            }
            if let Some(vb) = meta.vault_b {
                guard.1.remove(&vb.to_bytes());
            }
        }
    }
}

fn traded_pool_and_vault_keys(uni: &PoolUniverse, signed: &SignedV0Payload) -> Vec<[u8; 32]> {
    let mut out = Vec::with_capacity(signed.opportunity.legs.len() * 3);
    for leg in &signed.opportunity.legs {
        if let Some(meta) = uni.pools.get(usize::from(leg.pool_id)) {
            out.push(meta.pool_pk.to_bytes());
            if let Some(va) = meta.vault_a {
                out.push(va.to_bytes());
            }
            if let Some(vb) = meta.vault_b {
                out.push(vb.to_bytes());
            }
        }
    }
    out
}

fn build_strict_pool_and_vault_watch_set(uni: &PoolUniverse) -> FxHashSet<[u8; 32]> {
    let mut set = FxHashSet::default();
    set.reserve(uni.pools.len().saturating_mul(3));
    for meta in &uni.pools {
        set.insert(meta.pool_pk.to_bytes());
        if let Some(va) = meta.vault_a {
            set.insert(va.to_bytes());
        }
        if let Some(vb) = meta.vault_b {
            set.insert(vb.to_bytes());
        }
    }
    set
}

fn extend_universe_svm_extra_keys(
    uni: &PoolUniverse,
    store: &AccountStore,
    sub_keys: &mut Vec<Pubkey>,
) {
    let whirlpool_pid: Pubkey = arb_quote_exact::pda::WHIRLPOOL.parse().expect("whirlpool pid");
    let dlmm_pid: Pubkey = arb_quote_exact::pda::METEORA_DLMM.parse().expect("dlmm pid");
    let clmm_pid: Pubkey = arb_quote_exact::pda::RAYDIUM_CLMM.parse().expect("clmm pid");
    let mut sub_seen: FxHashSet<Pubkey> = sub_keys.iter().copied().collect();
    for meta in &uni.pools {
        for m in [meta.token_a_mint, meta.token_b_mint] {
            if sub_seen.insert(m) {
                sub_keys.push(m);
            }
        }
        if let Some(raw) = store.get_at_slot(&meta.pool_pk.to_bytes(), u64::MAX, u64::MAX) {
            let mut extract_offsets: [Option<usize>; 2] = [None, None];
            match meta.dex {
                ExecutableDex::RaydiumClmm => {
                    if raw.len() >= 41 {
                        extract_offsets[0] = Some(9);
                    }
                    if raw.len() >= arb_executor::dex_cpi::raydium_clmm::off::OBSERVATION_KEY + 32 {
                        extract_offsets[1] =
                            Some(arb_executor::dex_cpi::raydium_clmm::off::OBSERVATION_KEY);
                    }
                }
                ExecutableDex::RaydiumCpmm => {
                    if raw.len() >= 40 {
                        extract_offsets[0] = Some(8);
                    }
                    if raw.len()
                        >= arb_executor::dex_cpi::raydium_cpmm::off::OBSERVATION_STATE + 32
                    {
                        extract_offsets[1] =
                            Some(arb_executor::dex_cpi::raydium_cpmm::off::OBSERVATION_STATE);
                    }
                }
                ExecutableDex::MeteoraDlmm => {
                    if raw.len() >= arb_executor::dex_cpi::meteora_dlmm::off::ORACLE + 32 {
                        extract_offsets[0] =
                            Some(arb_executor::dex_cpi::meteora_dlmm::off::ORACLE);
                    }
                }
                _ => {}
            }
            for off in extract_offsets.into_iter().flatten() {
                let mut arr = [0u8; 32];
                arr.copy_from_slice(&raw[off..off + 32]);
                let pk = Pubkey::new_from_array(arr);
                if pk != Pubkey::default() && sub_seen.insert(pk) {
                    sub_keys.push(pk);
                }
            }
        }
        let extra_pda = match meta.dex {
            ExecutableDex::MeteoraDlmm => Some(
                Pubkey::find_program_address(&[b"bitmap", meta.pool_pk.as_ref()], &dlmm_pid).0,
            ),
            ExecutableDex::RaydiumClmm => Some(
                Pubkey::find_program_address(
                    &[b"pool_tick_array_bitmap_extension", meta.pool_pk.as_ref()],
                    &clmm_pid,
                )
                .0,
            ),
            ExecutableDex::OrcaWhirlpool => Some(
                Pubkey::find_program_address(&[b"oracle", meta.pool_pk.as_ref()], &whirlpool_pid).0,
            ),
            _ => None,
        };
        if let Some(epk) = extra_pda {
            if sub_seen.insert(epk) {
                sub_keys.push(epk);
            }
        }
    }
}

fn v0_tx_needs_alt_extension_refresh(raw_tx: &[u8], target_alt: &Pubkey, cur_len: usize) -> bool {
    let mut c = 0usize;
    let Some(num_sigs) = arb_network::read_compact_u16(raw_tx, &mut c) else {
        return false;
    };
    let Some(msg_start) = c.checked_add(num_sigs.saturating_mul(64)) else {
        return false;
    };
    let Some(msg) = raw_tx.get(msg_start..) else {
        return false;
    };
    if msg.first() != Some(&0x80) || msg.len() < 5 {
        return false;
    }
    let mut mc = 4usize;
    let Some(n_keys) = arb_network::read_compact_u16(msg, &mut mc) else {
        return false;
    };
    mc = match mc.checked_add(n_keys * 32 + 32) {
        Some(v) if v <= msg.len() => v,
        _ => return false,
    };
    let Some(n_ixs) = arb_network::read_compact_u16(msg, &mut mc) else {
        return false;
    };
    for _ in 0..n_ixs {
        mc += 1;
        let Some(al) = arb_network::read_compact_u16(msg, &mut mc) else {
            return false;
        };
        mc += al;
        let Some(dl) = arb_network::read_compact_u16(msg, &mut mc) else {
            return false;
        };
        mc += dl;
        if mc > msg.len() {
            return false;
        }
    }
    let Some(n_lookups) = arb_network::read_compact_u16(msg, &mut mc) else {
        return false;
    };
    let target_bytes = target_alt.as_ref();
    for _ in 0..n_lookups {
        let Some(k_slice) = msg.get(mc..mc + 32) else {
            return false;
        };
        mc += 32;
        let Some(wl) = arb_network::read_compact_u16(msg, &mut mc) else {
            return false;
        };
        let Some(w_idxs) = msg.get(mc..mc + wl) else {
            return false;
        };
        mc += wl;
        let Some(rl) = arb_network::read_compact_u16(msg, &mut mc) else {
            return false;
        };
        let Some(r_idxs) = msg.get(mc..mc + rl) else {
            return false;
        };
        mc += rl;
        if k_slice == target_bytes {
            if w_idxs
                .iter()
                .chain(r_idxs.iter())
                .any(|&idx| usize::from(idx) >= cur_len)
            {
                return true;
            }
        }
    }
    false
}

#[inline]
fn observe_slot_first_seen(slot: u64) {
    arb_network::observe_slot_first_seen_global(slot);
}

#[inline]
fn global_slot_elapsed_ms(slot: u64) -> u64 {
    arb_network::global_slot_elapsed_ms(slot)
}

static UNAUTH_JITO_GLOBAL_LAST_MS: AtomicU64 = AtomicU64::new(0);

#[inline]
fn any_jito_endpoint_available_with_auth(
    pool: &[(String, AtomicU64)],
    min_interval_ms: u64,
    has_auth_uuid: bool,
    unauth_global_last_ms: &AtomicU64,
) -> bool {
    if pool.is_empty() {
        return false;
    }
    let now = now_mono_ms();
    if !has_auth_uuid {
        return now.saturating_sub(unauth_global_last_ms.load(Ordering::Relaxed))
            >= min_interval_ms.max(1_100);
    }
    pool.iter()
        .any(|(_, last_ms)| now.saturating_sub(last_ms.load(Ordering::Relaxed)) >= min_interval_ms)
}

#[inline]
fn any_jito_endpoint_available(pool: &[(String, AtomicU64)], min_interval_ms: u64) -> bool {
    any_jito_endpoint_available_with_auth(
        pool,
        min_interval_ms,
        jito_auth_uuid_from_env().is_some(),
        &UNAUTH_JITO_GLOBAL_LAST_MS,
    )
}

#[inline]
fn gross_lamports_for_opp_with_fx(
    opp: &arb_b2b_engine::ArbOpportunity,
    wsol_mint: &Pubkey,
    cfg: &arb_b2b_engine::SolverConfigInt,
    lamports_per_1m_usdc: u64,
) -> u64 {
    if &opp.borrow_mint == wsol_mint {
        opp.gross_profit_raw
    } else {
        let (num, den) = if lamports_per_1m_usdc > 0 {
            (u128::from(lamports_per_1m_usdc), 1_000_000u128)
        } else {
            (
                u128::from(cfg.usdc_to_lamports_num.max(1)),
                u128::from(cfg.usdc_to_lamports_den.max(1)),
            )
        };
        ((u128::from(opp.gross_profit_raw) * num) / den).min(u128::from(u64::MAX)) as u64
    }
}

#[inline]
fn gross_lamports_for_opp(
    opp: &arb_b2b_engine::ArbOpportunity,
    wsol_mint: &Pubkey,
    cfg: &arb_b2b_engine::SolverConfigInt,
) -> u64 {
    gross_lamports_for_opp_with_fx(
        opp,
        wsol_mint,
        cfg,
        arb_b2b_engine::blackbox_v0::latest_live_lamports_per_1m_usdc(),
    )
}

#[inline]
fn route_target_mint(
    opp: &arb_b2b_engine::ArbOpportunity,
    wsol_mint: &Pubkey,
    usdc_mint: &Pubkey,
) -> Option<Pubkey> {
    opp.legs
        .iter()
        .map(|l| l.output_mint)
        .find(|m| m != wsol_mint && m != usdc_mint)
        .or_else(|| opp.legs.first().map(|l| l.output_mint))
}

#[inline]
fn shred_mint_in_cooldown(
    shred_mint_cd: &PlRwLock<FxHashMap<Pubkey, u64>>,
    mint: &Pubkey,
    slot: u64,
    cooldown_slots: u64,
) -> bool {
    let eff = cooldown_slots.max(1);
    shred_mint_cd
        .read()
        .get(mint)
        .is_some_and(|&prev_slot| slot <= prev_slot.saturating_add(eff))
}

#[inline]
fn record_dispatch_cooldowns(
    route_cooldown: &PlRwLock<FxHashMap<(u16, u16), u64>>,
    shred_mint_cooldown: Option<&PlRwLock<FxHashMap<Pubkey, u64>>>,
    route_pair_key: (u16, u16),
    target_mint: Option<Pubkey>,
    slot: u64,
    route_cooldown_slots: u64,
) {
    if route_cooldown_slots > 0 {
        let mut cg = route_cooldown.write();
        if cg.len() > 8_192 {
            cg.clear();
        }
        cg.insert(route_pair_key, slot);
    }
    if let (Some(sm_cd), Some(mint)) = (shred_mint_cooldown, target_mint) {
        let mut mg = sm_cd.write();
        if mg.len() > 8_192 {
            mg.clear();
        }
        mg.insert(mint, slot);
    }
}

#[inline]
const fn effective_initial_equity_lamports(
    initial_equity_lamports: u64,
    preboot_reclaimed_rent_lamports: u64,
) -> u64 {
    if initial_equity_lamports > 0 {
        initial_equity_lamports.saturating_add(preboot_reclaimed_rent_lamports)
    } else {
        0
    }
}

/// Synchronize in-RAM ATA caches, `AccountStore`, and Stage-2A session equity ledgers
/// when `#E2` closes zero/dust intermediate ATAs on-chain:
/// 1. Evicts every closed ATA from `known_open_atas` so pre-dispatch `estimate_uncached_ata_rent_lamports`
///    and fallback `get_balance` reconciliation accurately account for re-creation rent.
/// 2. Marks tracked closed ATAs empty (`&[]`) in `AccountStore` immediately so `compile_v0`
///    never omits `CreateIdempotent` while awaiting Geyser close propagation.
/// 3. Conserves `cur_equity - effective_initial_equity == -tx_fee_lamports` (`0-ULP` phantom-gain free)
///    across both pre-boot seeded ATAs and session-opened ATAs (including open -> reap -> re-open -> reap).
#[allow(clippy::too_many_arguments)]
fn apply_reclaimed_ata_hygiene(
    closed_atas: &[(Pubkey, u64)],
    tx_fee_lamports: u64,
    known_open_atas: &StdRwLock<HashSet<Pubkey>>,
    preboot_open_atas: &StdMutex<HashSet<Pubkey>>,
    exact_store: Option<&PlRwLock<AccountStore>>,
    session_recoverable_credits: &AtomicU64,
    preboot_reclaimed_rent: &AtomicU64,
    session_pnl: &AtomicI64,
) {
    if !closed_atas.is_empty() {
        if let Ok(mut open) = known_open_atas.write() {
            for (ata_pk, _) in closed_atas {
                open.remove(ata_pk);
            }
        }
        let mut preboot_rent = 0u64;
        let mut session_rent = 0u64;
        let mut pb_guard = preboot_open_atas.lock().ok();
        for &(ata_pk, lamports) in closed_atas {
            let was_preboot = pb_guard.as_mut().is_some_and(|pb| pb.remove(&ata_pk));
            if was_preboot {
                preboot_rent = preboot_rent.saturating_add(lamports);
            } else {
                session_rent = session_rent.saturating_add(lamports);
            }
        }
        drop(pb_guard);

        let mut deducted = 0u64;
        if session_rent > 0 {
            let mut cur = session_recoverable_credits.load(Ordering::Relaxed);
            loop {
                let d = cur.min(session_rent);
                match session_recoverable_credits.compare_exchange_weak(
                    cur,
                    cur - d,
                    Ordering::Relaxed,
                    Ordering::Relaxed,
                ) {
                    Ok(_) => {
                        deducted = d;
                        break;
                    }
                    Err(actual) => cur = actual,
                }
            }
        }
        let unabsorbed = session_rent.saturating_sub(deducted);
        let add_initial = preboot_rent.saturating_add(unabsorbed);
        if add_initial > 0 {
            preboot_reclaimed_rent.fetch_add(add_initial, Ordering::Relaxed);
        }

        if let Some(store_lock) = exact_store {
            let mut st = store_lock.write();
            let slot = st.watermark_slot().max(st.max_slot()).max(1);
            for (ata_pk, _) in closed_atas {
                let kb = ata_pk.to_bytes();
                if st.is_tracked(&kb) {
                    st.upsert(kb, slot, &[]);
                }
            }
        }
    }
    if tx_fee_lamports > 0 {
        session_pnl.fetch_sub(tx_fee_lamports as i64, Ordering::Relaxed);
    }
}

#[inline]
fn apply_alt_table_rent_delta(
    pre_table_lamports: u64,
    post_table_lamports: u64,
    tx_fee_lamports: u64,
    alt_rent_lamports: &AtomicU64,
    session_pnl: &AtomicI64,
) -> u64 {
    let rent_delta = post_table_lamports.saturating_sub(pre_table_lamports);
    if rent_delta > 0 {
        alt_rent_lamports.fetch_add(rent_delta, Ordering::Relaxed);
    } else if pre_table_lamports > post_table_lamports {
        let reclaimed = pre_table_lamports - post_table_lamports;
        let mut cur = alt_rent_lamports.load(Ordering::Relaxed);
        while let Err(actual) = alt_rent_lamports.compare_exchange_weak(
            cur,
            cur.saturating_sub(reclaimed),
            Ordering::Relaxed,
            Ordering::Relaxed,
        ) {
            cur = actual;
        }
    }
    if tx_fee_lamports > 0 {
        session_pnl.fetch_sub(tx_fee_lamports as i64, Ordering::Relaxed);
    }
    rent_delta
}

fn build_jito_eu_endpoints(primary: &str) -> Vec<(String, AtomicU64)> {
    let trimmed = primary.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return Vec::new();
    }
    let mut urls: Vec<String> = Vec::with_capacity(5);
    if trimmed.contains("block-engine.jito.wtf") {
        for regional in [
            "https://frankfurt.mainnet.block-engine.jito.wtf",
            "https://amsterdam.mainnet.block-engine.jito.wtf",
            "https://london.mainnet.block-engine.jito.wtf",
            "https://dublin.mainnet.block-engine.jito.wtf",
        ] {
            if !urls.iter().any(|u| u.eq_ignore_ascii_case(regional)) {
                urls.push(regional.to_string());
            }
        }
    }
    if !urls.iter().any(|u| u.eq_ignore_ascii_case(trimmed))
        && !trimmed.eq_ignore_ascii_case("https://mainnet.block-engine.jito.wtf")
    {
        urls.insert(0, trimmed.to_string());
    }
    urls.into_iter().map(|u| (u, AtomicU64::new(0))).collect()
}

fn jito_auth_uuid_from_env() -> Option<&'static str> {
    static CACHE: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    CACHE
        .get_or_init(|| {
            std::env::var("JITO_AUTH_UUID")
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        })
        .as_deref()
}

fn claim_jito_endpoints_with_auth(
    pool: &[(String, AtomicU64)],
    min_interval_ms: u64,
    max_targets: usize,
    reserve_frankfurt_for_vip: bool,
    has_auth_uuid: bool,
    unauth_global_last_ms: &AtomicU64,
) -> Vec<String> {
    if pool.is_empty() || max_targets == 0 {
        return Vec::new();
    }
    if !has_auth_uuid {
        // Without a partner JITO_AUTH_UUID, Jito enforces a strict 1 req/s IP-global limit
        // across all European endpoints: always target primary Frankfurt (`pool[0]`) cleanly.
        return if try_claim_jito_interval(unauth_global_last_ms, min_interval_ms.max(1_100)) {
            vec![pool[0].0.clone()]
        } else {
            Vec::new()
        };
    }
    let mut chosen = Vec::with_capacity(max_targets.min(pool.len()));
    let start_idx = if reserve_frankfurt_for_vip && pool.len() > 1 {
        1
    } else {
        0
    };
    for (url, last_ms) in pool.iter().skip(start_idx) {
        if chosen.len() >= max_targets {
            break;
        }
        if try_claim_jito_interval(last_ms, min_interval_ms) {
            chosen.push(url.clone());
        }
    }
    chosen
}

fn claim_jito_endpoints(
    pool: &[(String, AtomicU64)],
    min_interval_ms: u64,
    max_targets: usize,
    reserve_frankfurt_for_vip: bool,
) -> Vec<String> {
    claim_jito_endpoints_with_auth(
        pool,
        min_interval_ms,
        max_targets,
        reserve_frankfurt_for_vip,
        jito_auth_uuid_from_env().is_some(),
        &UNAUTH_JITO_GLOBAL_LAST_MS,
    )
}

#[allow(clippy::too_many_arguments)]
async fn submit_jito_eu_fanout(
    j_cl: &reqwest::Client,
    pool: &[(String, AtomicU64)],
    tip_strs: &[String],
    base64_tx: &str,
    min_interval_ms: u64,
    max_targets: usize,
    source: &'static str,
    detect_slot: u64,
    tip_lamports: u64,
    sig_b58: &str,
    jito_bundle_only: bool,
) -> (bool, bool, Option<arb_network::JitoSubmitError>) {
    if pool.is_empty() || tip_strs.is_empty() || tip_lamports < 1_000 {
        return (false, false, None);
    }
    let reserve_vip = source == "SHRED" && tip_lamports < 75_000;
    let targets = claim_jito_endpoints(pool, min_interval_ms, max_targets, reserve_vip);
    if targets.is_empty() {
        return (false, false, None);
    }
    let auth_uuid = jito_auth_uuid_from_env();
    let mut results: Vec<(String, Result<String, arb_network::JitoSubmitError>)> =
        Vec::with_capacity(targets.len());
    match targets.as_slice() {
        [ep0] => {
            let r0 = if jito_bundle_only {
                arb_network::jito_submitter::send_transaction(j_cl, ep0, base64_tx, true).await
            } else {
                arb_network::submit_bundle_with_auth(
                    j_cl,
                    ep0,
                    tip_strs,
                    base64_tx,
                    0,
                    auth_uuid,
                )
                .await
            };
            results.push((ep0.clone(), r0));
        }
        [ep0, ep1, ..] => {
            let (r0, r1) = if jito_bundle_only {
                tokio::join!(
                    arb_network::jito_submitter::send_transaction(j_cl, ep0, base64_tx, true),
                    arb_network::jito_submitter::send_transaction(j_cl, ep1, base64_tx, true),
                )
            } else {
                tokio::join!(
                    arb_network::submit_bundle_with_auth(
                        j_cl,
                        ep0,
                        tip_strs,
                        base64_tx,
                        0,
                        auth_uuid,
                    ),
                    arb_network::submit_bundle_with_auth(
                        j_cl,
                        ep1,
                        tip_strs,
                        base64_tx,
                        0,
                        auth_uuid,
                    ),
                )
            };
            results.push((ep0.clone(), r0));
            results.push((ep1.clone(), r1));
        }
        [] => {}
    }

    let mut any_ok = false;
    let mut first_err: Option<arb_network::JitoSubmitError> = None;
    for (ep, res) in results {
        match res {
            Ok(bundle_id) => {
                any_ok = true;
                let cl_st = j_cl.clone();
                let sig_st = sig_b58.to_string();
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(3_500)).await;
                    let mut st_res = arb_network::get_inflight_bundle_status_with_auth(
                        &cl_st,
                        &ep,
                        &bundle_id,
                        auth_uuid,
                    )
                    .await;
                    if matches!(st_res.as_deref(), Ok("Pending")) {
                        tokio::time::sleep(Duration::from_millis(3_500)).await;
                        st_res = arb_network::get_inflight_bundle_status_with_auth(
                            &cl_st,
                            &ep,
                            &bundle_id,
                            auth_uuid,
                        )
                        .await;
                    }
                    let final_st = match st_res.as_deref() {
                        Ok(s) if s == "Invalid" || s.starts_with("Landed") => Some(
                            arb_network::get_bundle_status(&cl_st, &ep, &bundle_id, auth_uuid)
                                .await,
                        ),
                        _ => None,
                    };
                    match st_res {
                        Ok(status) => info!(
                            source,
                            detect_slot,
                            endpoint = %ep,
                            bundle_id = %bundle_id,
                            %status,
                            final_status = ?final_st,
                            tip_lamports,
                            sig = %sig_st,
                            "[JITO BUNDLE STATUS] Post-send inflight bundle status"
                        ),
                        Err(e) => debug!(
                            source,
                            detect_slot,
                            endpoint = %ep,
                            bundle_id = %bundle_id,
                            err = ?e,
                            sig = %sig_st,
                            "[JITO BUNDLE STATUS] Query failed"
                        ),
                    }
                });
            }
            Err(e) => {
                if e.to_string().contains("429") {
                    let extra_backoff = 1_250u64.saturating_sub(min_interval_ms);
                    for (u, ts) in pool {
                        if u == &ep {
                            ts.store(now_mono_ms().saturating_add(extra_backoff), Ordering::Release);
                        }
                    }
                }
                if first_err.is_none() {
                    first_err = Some(e);
                }
            }
        }
    }
    (true, any_ok, first_err)
}

struct ActiveCountGuard(Arc<AtomicUsize>);

impl ActiveCountGuard {
    #[inline]
    fn new(counter: Arc<AtomicUsize>) -> Self {
        counter.fetch_add(1, Ordering::AcqRel);
        Self(counter)
    }

    #[inline]
    fn new_already_counted(counter: Arc<AtomicUsize>) -> Self {
        Self(counter)
    }
}

impl Drop for ActiveCountGuard {
    #[inline]
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

#[inline]
fn pick_blockrazor_tip_account(
    br_client: Option<&BlockrazorClient>,
    br_tips: &[Pubkey],
    br_cursor: &AtomicUsize,
) -> Option<Pubkey> {
    br_client?;
    if br_tips.is_empty() {
        return None;
    }
    let idx = br_cursor.fetch_add(1, Ordering::Relaxed) % br_tips.len();
    Some(br_tips[idx])
}

#[inline]
fn try_claim_blockrazor_for_geyser(
    last_br_ms: &AtomicU64,
    shred_br_active: &AtomicUsize,
    shred_preblock_queued: &AtomicUsize,
    br_min_interval_ms: u64,
    yield_ms: u64,
) -> bool {
    if shred_br_active.load(Ordering::Acquire) > 0
        || shred_preblock_queued.load(Ordering::Acquire) > 0
    {
        return false;
    }
    try_claim_jito_interval(last_br_ms, br_min_interval_ms.saturating_add(yield_ms))
}

#[inline]
fn format_route_label(snap: &PoolUniverse, signed: &SignedV0Payload) -> String {
    signed
        .opportunity
        .legs
        .iter()
        .map(|leg| {
            if let Some(meta) = snap.pools.get(usize::from(leg.pool_id)) {
                let short_pk = &meta.pool_b58[..meta.pool_b58.len().min(6)];
                format!("{:?}({})", meta.dex, short_pk)
            } else {
                format!("Pool({})", leg.pool_id)
            }
        })
        .collect::<Vec<_>>()
        .join(" -> ")
}

#[allow(clippy::too_many_arguments)]
async fn submit_jito_and_kolibrio_and_record(
    ofa_cl: Option<&OfaDualModeHttpTransport>,
    jito_http_opt: Option<&reqwest::Client>,
    jito_pool: &[(String, AtomicU64)],
    jito_tip_strs: &[String],
    jito_direct_enabled: bool,
    jito_bundle_only: bool,
    jito_min_interval_ms: u64,
    leader_tracker_opt: Option<&LeaderScheduleTracker>,
    jito_leader_skips_cl: &AtomicU64,
    tel_cl: &TelemetryHandle,
    rec_cl: &mpsc::Sender<DispatchedPending>,
    infl_cl: &AtomicUsize,
    ofa_sent_cl: &AtomicU64,
    ofa_err_cl: &AtomicU64,
    sim_cl: reqwest::Client,
    rpc_cl: String,
    signed: &SignedV0Payload,
    source: &'static str,
    route_lbl: String,
    detect_slot: u64,
    solve_us: u64,
    wsol_mint: Pubkey,
    out_atas: Vec<Pubkey>,
) {
    let tip_lamports = signed.opportunity.relay_tip_lamports;
    let cu_limit = signed.opportunity.calibrated_cu_limit;
    let wire_bytes = signed.raw_tx_bytes.len();
    let max_targets = if jito_bundle_only || jito_auth_uuid_from_env().is_none() {
        1
    } else if tip_lamports >= 500_000 {
        2
    } else {
        1
    };
    let slot_elapsed_ms = global_slot_elapsed_ms(detect_slot);
    let mut non_jito_arrival = false;
    let allow_jito_leader = if jito_direct_enabled && tip_lamports >= 1_000 {
        if leader_tracker_opt
            .and_then(|t| {
                t.is_jito_arrival_slot(
                    detect_slot,
                    slot_elapsed_ms,
                    GLOBAL_SLOT_DURATION_MS.load(Ordering::Relaxed),
                )
            })
            == Some(false)
        {
            jito_leader_skips_cl.fetch_add(1, Ordering::Relaxed);
            non_jito_arrival = true;
            false
        } else {
            true
        }
    } else {
        false
    };
    let kol_is_bundle_safe = ofa_cl.is_some() && OFA_LIVE_BUNDLE_SAFE.load(Ordering::Acquire);
    let (kol_res_opt, jito_fanout) = if allow_jito_leader {
        if let Some(j_cl) = jito_http_opt {
            if let Some(cl) = ofa_cl.filter(|_| kol_is_bundle_safe) {
                let (jf, kol_res) = tokio::join!(
                    submit_jito_eu_fanout(
                        j_cl,
                        jito_pool,
                        jito_tip_strs,
                        &signed.base64_tx,
                        jito_min_interval_ms,
                        max_targets,
                        source,
                        detect_slot,
                        tip_lamports,
                        &signed.signature_b58,
                        jito_bundle_only,
                    ),
                    cl.submit_signed_v0(signed)
                );
                (Some(kol_res), jf)
            } else {
                let jf = submit_jito_eu_fanout(
                    j_cl,
                    jito_pool,
                    jito_tip_strs,
                    &signed.base64_tx,
                    jito_min_interval_ms,
                    max_targets,
                    source,
                    detect_slot,
                    tip_lamports,
                    &signed.signature_b58,
                    jito_bundle_only,
                )
                .await;
                (None, jf)
            }
        } else if let Some(cl) = ofa_cl.filter(|_| kol_is_bundle_safe) {
            (Some(cl.submit_signed_v0(signed).await), (false, false, None))
        } else {
            return;
        }
    } else if !non_jito_arrival {
        if let Some(cl) = ofa_cl.filter(|_| kol_is_bundle_safe) {
            (Some(cl.submit_signed_v0(signed).await), (false, false, None))
        } else {
            return;
        }
    } else {
        return;
    };

    let (send_jito, jito_ok, jito_err_opt) = jito_fanout;
    let kol_ok = matches!(&kol_res_opt, Some(Ok(r)) if r.accepted);
    if kol_ok || jito_ok {
        if send_jito && !jito_ok {
            warn!(
                source,
                slot = detect_slot,
                jito_err = ?jito_err_opt,
                sig = %signed.signature_b58,
                "[JITO] Direct fan-out failed while Kolibrio accepted"
            );
        }
        if kol_res_opt.is_some() && !kol_ok {
            warn!(
                source,
                slot = detect_slot,
                kol_res = ?kol_res_opt,
                sig = %signed.signature_b58,
                "[OFA] Kolibrio rejected while Jito accepted"
            );
        }
        ofa_sent_cl.fetch_add(1, Ordering::Relaxed);
        arb_metrics::METRICS.record_tx_submitted(arb_metrics::RelayType::Jito);
        let used_chan = if kol_ok {
            ofa_cl
                .map(|c| c.channel_name())
                .unwrap_or("jito_bundle_only")
        } else {
            "jito_bundle_only"
        };
        record_dispatch_and_maybe_queue_reconcile(
            tel_cl,
            Some(rec_cl),
            Some(infl_cl),
            used_chan,
            source == "SHRED",
            signed,
            solve_us,
            wsol_mint,
            out_atas,
        );
        let ofa_rtt_us = kol_res_opt
            .as_ref()
            .and_then(|r| r.as_ref().ok())
            .map(|r| r.elapsed_us)
            .unwrap_or(0);
        let provider_id = kol_res_opt
            .as_ref()
            .and_then(|r| r.as_ref().ok())
            .and_then(|r| r.provider_id.clone());
        info!(
            source,
            slot = detect_slot,
            route = %route_lbl,
            borrow_raw = signed.opportunity.flash_borrow_raw,
            expected_net_raw = signed.opportunity.net_profit_raw,
            tip_lamports,
            cu_limit,
            wire_bytes,
            solve_us,
            ofa_rtt_us,
            kol_ok,
            jito_ok,
            provider_id = ?provider_id,
            sig = %signed.signature_b58,
            "[OFA SENT] Signed V0 accepted by Jito/Kolibrio"
        );
        tokio::spawn(simulate_v0_post_send_diag(
            sim_cl,
            rpc_cl,
            signed.base64_tx.clone(),
            signed.signature_b58.clone(),
            source,
            route_lbl,
            detect_slot,
            cu_limit,
            tip_lamports,
            signed.opportunity.net_profit_raw,
        ));
    } else if let Some(Err(e)) = kol_res_opt {
        ofa_err_cl.fetch_add(1, Ordering::Relaxed);
        tel_cl.record_solve_us(solve_us);
        warn!(
            source,
            slot = detect_slot,
            route = %route_lbl,
            solve_us,
            jito_err = ?jito_err_opt,
            sig = %signed.signature_b58,
            "[OFA ERROR] Jito/Kolibrio submit error: {}",
            arb_config::redact_url(&e.to_string())
        );
    } else {
        ofa_err_cl.fetch_add(1, Ordering::Relaxed);
        tel_cl.record_solve_us(solve_us);
        warn!(
            source,
            slot = detect_slot,
            route = %route_lbl,
            solve_us,
            jito_err = ?jito_err_opt,
            sig = %signed.signature_b58,
            "[OFA REJECTED] Jito/Kolibrio did not accept submission (accepted=false)"
        );
    }
}

#[allow(clippy::too_many_arguments)]
async fn submit_blockrazor_and_record(
    br_cl: &BlockrazorClient,
    tel_cl: &TelemetryHandle,
    rec_cl: &mpsc::Sender<DispatchedPending>,
    infl_cl: &AtomicUsize,
    ofa_sent_cl: &AtomicU64,
    ofa_err_cl: &AtomicU64,
    br_sent_src_cl: Option<&AtomicU64>,
    sim_cl: reqwest::Client,
    rpc_cl: String,
    signed: &SignedV0Payload,
    source: &'static str,
    route_lbl: String,
    detect_slot: u64,
    solve_us: u64,
    wsol_mint: Pubkey,
    out_atas: Vec<Pubkey>,
) {
    let t0 = Instant::now();
    match br_cl.send_transaction(&signed.base64_tx).await {
        Ok(br_sig) => {
            let br_rtt_us = u64::try_from(t0.elapsed().as_micros()).unwrap_or(u64::MAX);
            ofa_sent_cl.fetch_add(1, Ordering::Relaxed);
            if let Some(src_cnt) = br_sent_src_cl {
                src_cnt.fetch_add(1, Ordering::Relaxed);
            }
            arb_metrics::METRICS.record_tx_submitted(arb_metrics::RelayType::Blockrazor);
            record_dispatch_and_maybe_queue_reconcile(
                tel_cl,
                Some(rec_cl),
                Some(infl_cl),
                "blockrazor_swqos",
                source == "SHRED",
                signed,
                solve_us,
                wsol_mint,
                out_atas,
            );
            info!(
                source,
                slot = detect_slot,
                route = %route_lbl,
                borrow_raw = signed.opportunity.flash_borrow_raw,
                expected_net_raw = signed.opportunity.net_profit_raw,
                tip_lamports = signed.opportunity.relay_tip_lamports,
                cu_limit = signed.opportunity.calibrated_cu_limit,
                wire_bytes = signed.raw_tx_bytes.len(),
                solve_us,
                br_rtt_us,
                br_sig = %br_sig,
                sig = %signed.signature_b58,
                "[BLOCKRAZOR SENT] Signed V0 accepted by Frankfurt SWQoS"
            );
            tokio::spawn(simulate_v0_post_send_diag(
                sim_cl,
                rpc_cl,
                signed.base64_tx.clone(),
                signed.signature_b58.clone(),
                source,
                route_lbl,
                detect_slot,
                signed.opportunity.calibrated_cu_limit,
                signed.opportunity.relay_tip_lamports,
                signed.opportunity.net_profit_raw,
            ));
        }
        Err(e) => {
            ofa_err_cl.fetch_add(1, Ordering::Relaxed);
            tel_cl.record_solve_us(solve_us);
            warn!(
                source,
                slot = detect_slot,
                route = %route_lbl,
                solve_us,
                tip_lamports = signed.opportunity.relay_tip_lamports,
                sig = %signed.signature_b58,
                "[BLOCKRAZOR ERROR] Submit error: {}",
                arb_config::redact_url(&e.to_string())
            );
        }
    }
}

/// Hot-path ERPC SWQoS QUIC egress running directly on `fra-exec-rt` (SCHED_FIFO 85),
/// offloading telemetry, metrics, logging, and post-send HTTP diagnostics onto `diag_handle` (`io_handle`).
#[allow(clippy::too_many_arguments)]
async fn submit_erpc_swqos_and_record(
    rail: Arc<ErpcSwqosRail>,
    diag_handle: tokio::runtime::Handle,
    tel_cl: TelemetryHandle,
    rec_cl: mpsc::Sender<DispatchedPending>,
    infl_cl: Arc<AtomicUsize>,
    ofa_sent_cl: Arc<AtomicU64>,
    ofa_err_cl: Arc<AtomicU64>,
    swqos_sent_src_cl: Option<Arc<AtomicU64>>,
    sim_cl: reqwest::Client,
    rpc_cl: String,
    signed: SignedV0Payload,
    source: &'static str,
    route_lbl: String,
    detect_slot: u64,
    solve_us: u64,
    wsol_mint: Pubkey,
    out_atas: Vec<Pubkey>,
) {
    let t0 = Instant::now();
    let max_swqos_rtt_ms = ErpcSwqosRail::DEFAULT_MAX_SWQOS_RTT_MS;
    if rail.rtt_exceeds_ms(max_swqos_rtt_ms) {
        let cur_rtt = rail.current_rtt_ms().unwrap_or(u64::MAX);
        diag_handle.spawn(async move {
            warn!(
                source,
                slot = detect_slot,
                cur_rtt_ms = cur_rtt,
                max_swqos_rtt_ms,
                sig = %signed.signature_b58,
                "[ERPC SWQOS RTT WATCHDOG #H5] Active QUIC tunnel RTT exceeds ceiling; aborting send"
            );
        });
        return;
    }
    let raw_send = signed.raw_tx_bytes.clone();
    let send_res = rail.send(raw_send).await;
    let quic_us = u64::try_from(t0.elapsed().as_micros()).unwrap_or(u64::MAX);
    match send_res {
        Ok(()) => {
            diag_handle.spawn(async move {
                ofa_sent_cl.fetch_add(1, Ordering::Relaxed);
                arb_metrics::METRICS.record_tx_submitted(arb_metrics::RelayType::Swqos);
                if let Some(src_cnt) = swqos_sent_src_cl {
                    src_cnt.fetch_add(1, Ordering::Relaxed);
                }
                record_dispatch_and_maybe_queue_reconcile(
                    &tel_cl,
                    Some(&rec_cl),
                    Some(&infl_cl),
                    "erpc_swqos",
                    source == "SHRED",
                    &signed,
                    solve_us,
                    wsol_mint,
                    out_atas,
                );
                info!(
                    source,
                    slot = detect_slot,
                    route = %route_lbl,
                    borrow_raw = signed.opportunity.flash_borrow_raw,
                    expected_net_raw = signed.opportunity.net_profit_raw,
                    tip_lamports = signed.opportunity.relay_tip_lamports,
                    priority_micro_lamports = signed.opportunity.priority_micro_lamports,
                    cu_limit = signed.opportunity.calibrated_cu_limit,
                    wire_bytes = signed.raw_tx_bytes.len(),
                    solve_us,
                    quic_us,
                    sig = %signed.signature_b58,
                    "[ERPC SWQOS SENT] Signed TX handed to staked QUIC"
                );
                simulate_v0_post_send_diag(
                    sim_cl,
                    rpc_cl,
                    signed.base64_tx,
                    signed.signature_b58,
                    source,
                    route_lbl,
                    detect_slot,
                    signed.opportunity.calibrated_cu_limit,
                    signed.opportunity.relay_tip_lamports,
                    signed.opportunity.net_profit_raw,
                )
                .await;
            });
        }
        Err(e) => {
            diag_handle.spawn(async move {
                ofa_err_cl.fetch_add(1, Ordering::Relaxed);
                tel_cl.record_solve_us(solve_us);
                warn!(
                    source,
                    slot = detect_slot,
                    route = %route_lbl,
                    solve_us,
                    tip_lamports = signed.opportunity.relay_tip_lamports,
                    sig = %signed.signature_b58,
                    "[ERPC SWQOS ERROR] Submit error: {}",
                    arb_config::redact_url(&e)
                );
            });
        }
    }
}

async fn seed_known_open_atas(
    http_client: &reqwest::Client,
    rpc_url: &str,
    fallback_rpc_url: &str,
    guard: &RpcFailoverGuard,
    owner: &Pubkey,
) -> HashSet<Pubkey> {
    let mut set = HashSet::new();
    let owner_str = owner.to_string();
    for tok_prog in [SPL_TOKEN_PROGRAM_STR, TOKEN_2022_PROGRAM_STR] {
        let body = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "getTokenAccountsByOwner",
            "params": [
                owner_str,
                { "programId": tok_prog },
                { "encoding": "base64", "dataSlice": { "offset": 0, "length": 0 }, "commitment": "confirmed" }
            ]
        });
        if let Some(v) = guard.post_json(http_client, rpc_url, fallback_rpc_url, &body).await {
            if let Some(arr) = v
                .get("result")
                .and_then(|r| r.get("value"))
                .and_then(serde_json::Value::as_array)
            {
                for item in arr {
                    if let Some(pk_s) = item.get("pubkey").and_then(serde_json::Value::as_str) {
                        if let Ok(pk) = Pubkey::from_str(pk_s) {
                            set.insert(pk);
                        }
                    }
                }
            }
        }
    }
    set
}

fn run_check_only(config_path: &str) -> Result<()> {
    let config = AppConfig::load(Path::new(config_path))
        .with_context(|| format!("failed to load TOML config '{}'", config_path))?;

    let dry_run = effective_dry_run(&config);
    for w in config.unwired_field_warnings() {
        println!(" [WARN] UNWIRED CONFIG: {}", w);
    }
    if !config.execution.dry_run && !config.execution.live_enabled {
        println!(
            " [WARN] execution.dry_run=false while execution.live_enabled=false -> keeping STAGE-1 DRY-RUN (set BOTH dry_run=false and live_enabled=true for Stage-2)."
        );
    }
    config.validate()?;
    config.b2b.validate_ready(dry_run)?;
    let live_env_check = config.validate_live_ready();
    if !dry_run {
        live_env_check
            .as_ref()
            .map_err(|e| anyhow::anyhow!("Stage-2 live validation failed: {}", e))?;
    }
    for w in validate_live_env_keys(&config, dry_run)? {
        println!(" [WARN] {}", w);
    }

    // 1. Validate canonical WSOL & USDC hub mints
    let expected_wsol = Pubkey::from_str(SOL_MINT)?;
    let expected_usdc = Pubkey::from_str(USDC_MINT)?;
    let configured_wsol = Pubkey::from_str(config.hub.sol_mint.trim())
        .with_context(|| format!("invalid hub.sol_mint '{}'", config.hub.sol_mint))?;
    let configured_usdc = Pubkey::from_str(config.hub.usdc_mint.trim())
        .with_context(|| format!("invalid hub.usdc_mint '{}'", config.hub.usdc_mint))?;
    if configured_wsol != expected_wsol {
        bail!(
            "hub.sol_mint '{}' does not match canonical WSOL '{}'",
            configured_wsol,
            expected_wsol
        );
    }
    if configured_usdc != expected_usdc {
        bail!(
            "hub.usdc_mint '{}' does not match canonical USDC '{}'",
            configured_usdc,
            expected_usdc
        );
    }

    // 2. Check wallet keypair path (validate pubkey if present; report gracefully if missing in --check-only)
    let synthetic_check_pk = Pubkey::new_from_array([1u8; 32]);
    let (check_payer_pk, keypair_summary) = match load_keypair_path(&config.wallet.keypair_path) {
        Ok(resolved_path) if Path::new(&resolved_path).exists() => {
            let kp = read_keypair_file(&resolved_path).map_err(|e| {
                anyhow::anyhow!(
                    "keypair file '{}' exists but failed 64-byte Ed25519 validation: {}",
                    resolved_path,
                    e
                )
            })?;
            let pk = kp.pubkey();
            (
                pk,
                format!("VALIDATED ({pk}) [{}]", resolved_path),
            )
        }
        Ok(resolved_path) => (
            synthetic_check_pk,
            format!(
                "MISSING at '{}' (reported gracefully in --check-only; provision before engine boot)",
                resolved_path
            ),
        ),
        Err(_) => (
            synthetic_check_pk,
            format!(
                "MISSING at '{}' (reported gracefully in --check-only; provision before engine boot)",
                config.wallet.keypair_path
            ),
        ),
    };

    // 3. Validate Kamino Main Market WSOL + USDC Flash-Loan Reserve Resolution
    let kamino_reserves =
        kamino_flash::real::build_reserve_pair_for_payer(&check_payer_pk, &config.kamino)
            .context("failed to resolve Kamino WSOL + USDC flash-loan reserves")?;

    // 4. Validate RPC, Edge RPC, ERPC/Yellowstone Geyser, Pinax, Kolibrio OFA, B2B WS & static ALT configs
    let rpc_url = config.effective_rpc_url();
    validate_endpoint_url("effective_rpc_url", &rpc_url, &["http", "https"])?;
    let edge_rpc_url = config.effective_edge_rpc_url();
    validate_endpoint_url("effective_edge_rpc_url", &edge_rpc_url, &["http", "https"])?;

    let (geyser_provider, geyser_url, geyser_token_set) =
        if config.erpc.enabled && !config.erpc.grpc_endpoint.trim().is_empty() {
            (
                "eRPC Frankfurt Geyser",
                config.erpc.grpc_endpoint.trim().to_string(),
                !config.erpc.resolve_api_key().trim().is_empty(),
            )
        } else {
            (
                "Yellowstone gRPC",
                config.yellowstone.endpoint.trim().to_string(),
                !config.yellowstone.x_token.trim().is_empty(),
            )
        };
    validate_endpoint_url("geyser_endpoint", &geyser_url, &["http", "https"])?;

    validate_endpoint_url(
        "b2b.pinax_endpoint",
        &config.b2b.pinax_endpoint,
        &["http", "https"],
    )?;
    let pinax_jwt = config.b2b.resolve_pinax_jwt();
    let _pinax_check =
        PinaxTokenApiSource::new(config.b2b.pinax_endpoint.clone(), pinax_jwt.clone())
            .context("failed to construct PinaxTokenApiSource client")?;

    let fallback_revshare = if config.b2b.revshare_default_recipient.trim().is_empty() {
        check_payer_pk
    } else {
        Pubkey::from_str(config.b2b.revshare_default_recipient.trim()).with_context(|| {
            format!(
                "invalid b2b.revshare_default_recipient '{}'",
                config.b2b.revshare_default_recipient
            )
        })?
    };
    let ws_sessions = build_ws_session_configs(
        &config.b2b.ws_partners,
        fallback_revshare,
        DEFAULT_CALIBRATED_REBATE_BPS,
    )?;
    let ofa_pair = build_ofa_transport(&config.b2b.ofa, check_payer_pk, dry_run)?;
    validate_live_router_prereqs(&config, dry_run)?;
    let configured_alts = collect_configured_alt_pubkeys(&config)?;

    // 5. Inspect OS / Linux Bare-Metal RT readiness (read-only, zero syscalls mutating process state)
    let rt_rep = arb_rt::inspect_rt_platform();
    let stage_banner = if dry_run {
        "STAGE-1 SHADOW DRY-RUN (0 live HTTP OFA / 0 live WS replies / 0 on-chain ALT TXs)"
    } else {
        "STAGE-2 LIVE EXECUTION (Kolibrio OFA & B2B WS broadcast ARMED)"
    };
    let env_readiness = match &live_env_check {
        Ok(()) => "READY (all live URL placeholders expanded)".to_string(),
        Err(e) => format!(
            "STAGE-1 ONLY ({} — export secrets before flipping dry_run=false)",
            arb_config::redact_url(&e.to_string())
        ),
    };
    let ofa_summary = match &ofa_pair {
        Some((client, mode)) => {
            let mode_desc = match mode {
                OfaSubmissionConfig::FullAtomicCapture {
                    rev_recv_address,
                    priority_micro_lamports,
                } => format!(
                    "FullAtomicCapture (rev_recv={rev_recv_address}, prio={priority_micro_lamports} uLamports/CU)"
                ),
                OfaSubmissionConfig::BackrunOnlySignal { rev_recv_address } => {
                    format!("BackrunOnlySignal (rev_recv={rev_recv_address}, tx_broadcast_mode=backrun_only)")
                }
            };
            format!(
                "ENABLED [{}] -> {} | {} | transport_dry_run={}",
                client.channel_name(),
                arb_config::redact_url(client.endpoint_url()),
                mode_desc,
                client.is_dry_run()
            )
        }
        None => "DISABLED (b2b.ofa.enabled = false)".to_string(),
    };
    let memlock_str = if rt_rep.memlock_unlimited {
        "unlimited".to_string()
    } else if let Some(b) = rt_rep.memlock_soft_bytes {
        format!("{} KiB", b / 1024)
    } else {
        "n/a".to_string()
    };

    println!("================================================================================");
    println!(" SOLANA-ARB FRANKFURT B2B (100% ERPC) — PRE-FLIGHT READINESS (--check-only)");
    println!("================================================================================");
    println!(" Config File      : {}", config_path);
    println!(" Launch Stage     : {}", stage_banner);
    println!(" Live Env Secrets : {}", env_readiness);
    println!(" Solver Wallet    : {}", keypair_summary);
    println!(
        " Kamino Market    : {} (LMA PDA: {})",
        kamino_reserves.wsol.lending_market, kamino_reserves.wsol.lending_market_authority
    );
    println!(
        " Kamino WSOL Resv : {} (vault: {})",
        kamino_reserves.wsol.reserve, kamino_reserves.wsol.reserve_source_liquidity
    );
    println!(
        " Kamino USDC Resv : {} (vault: {})",
        kamino_reserves.usdc.reserve, kamino_reserves.usdc.reserve_source_liquidity
    );
    println!(
        " Geyser Stream    : {} -> {} (token={})",
        geyser_provider,
        arb_config::redact_url(&geyser_url),
        if geyser_token_set { "SET" } else { "UNSET/IP-ACL" }
    );
    println!(
        " ShredStream      : {} (preblock_live_send={}, simgate_retry={}ms)",
        if config.erpc.shredstream_endpoint.trim().is_empty() {
            "DISABLED (erpc.shredstream_endpoint unset)".to_string()
        } else {
            arb_config::redact_url(config.erpc.shredstream_endpoint.trim())
        },
        config.execution.shredstream_preblock_live_send,
        effective_simgate_retry_ms(&config)
    );
    println!(
        " UDP Raw Shreds   : {}",
        if config.erpc.udp_shreds_enabled {
            format!(
                "ENABLED (bind={}, allow_ips={:?}, recovery={}, verify_sig={})",
                config.erpc.udp_shreds_bind,
                config.erpc.udp_shreds_allow_ips,
                config.erpc.udp_shreds_recovery_mode,
                config.erpc.udp_shreds_verify_sig
            )
        } else {
            "DISABLED".to_string()
        }
    );
    println!(
        " Solana JSON-RPC  : {}",
        arb_config::redact_url(&rpc_url)
    );
    println!(
        " Edge JSON-RPC    : {} (leader_slots={}, region={}, refresh={}s)",
        arb_config::redact_url(&edge_rpc_url),
        config.erpc.enabled && config.erpc.leader_slots_enabled,
        config.erpc.leader_slots_region,
        config.erpc.leader_slots_refresh_secs
    );
    println!(
        " Pinax Curation   : {} (JWT={}, max_pools={}, refresh={}s)",
        arb_config::redact_url(&config.b2b.pinax_endpoint),
        if !pinax_jwt.trim().is_empty() {
            "SET"
        } else {
            "UNSET"
        },
        config.b2b.max_curated_pools,
        config.b2b.curator_refresh_secs.max(90)
    );
    println!(" Outbound OFA     : {}", ofa_summary);
    println!(
        " BlockRazor SWQoS : {}",
        if config.blockrazor.enabled {
            format!(
                "ENABLED ({}, mode={}, apikey={})",
                arb_config::redact_url(&config.blockrazor.endpoint),
                config.blockrazor.mode,
                if config.blockrazor.resolve_api_key().trim().is_empty() {
                    "UNSET"
                } else {
                    "SET"
                }
            )
        } else {
            "DISABLED".to_string()
        }
    );
    println!(
        " eRPC SWQoS QUIC  : {}",
        if config.erpc_swqos.enabled {
            format!(
                "ENABLED (autonomous, region={}, max_rps={}, send_on_shred={}, tip_enabled={}, min_tip={}L)",
                config.erpc_swqos.region,
                config.erpc_swqos.max_rps.min(arb_config::ERPC_SWQOS_MAX_RPS),
                config.erpc_swqos.send_on_shred,
                config.erpc_swqos.tip_enabled,
                if config.erpc_swqos.tip_enabled {
                    config.erpc_swqos.min_tip_lamports.max(arb_config::ERPC_SWQOS_MIN_TIP_LAMPORTS)
                } else {
                    0
                }
            )
        } else {
            "DISABLED".to_string()
        }
    );
    println!(
        " Pinocchio Router : {}",
        if config.execution.pinocchio_router_enabled {
            let elf_p = Path::new(config.execution.pinocchio_router_elf_path.trim());
            format!(
                "ENABLED (program_id={}, elf_exists={}, elf_path={})",
                config.execution.pinocchio_router_program_id.trim(),
                elf_p.exists(),
                elf_p.display()
            )
        } else {
            "DISABLED".to_string()
        }
    );
    println!(
        " Inbound B2B WS   : {} configured session(s)",
        ws_sessions.len()
    );
    println!(
        " Static V0 ALTs   : {} pre-configured table(s) | max_slot_lag={}",
        configured_alts.len(),
        effective_exact_max_slot_lag(config.execution.exact_max_slot_lag)
    );
    println!(
        " Host / Linux RT  : {}/{} ({} CPUs, kernel={}, PREEMPT_RT={}) | rt.enabled={} (CPUs=[brain={},net={},dec={},exec={}], prio={}, mlockall={}) | CAP_SYS_NICE={} CAP_IPC_LOCK={} CAP_NET_ADMIN={} RLIMIT_MEMLOCK={}",
        rt_rep.os,
        rt_rep.arch,
        rt_rep.online_cpus,
        rt_rep.kernel_release,
        rt_rep.preempt_rt,
        config.rt.enabled,
        config.rt.brain_cpu,
        config.rt.network_cpu,
        config.rt.decode_cpu.unwrap_or(config.rt.network_cpu),
        config.rt.execution_cpu,
        config.rt.brain_priority,
        config.rt.mlockall,
        rt_rep.has_cap_sys_nice,
        rt_rep.has_cap_ipc_lock,
        rt_rep.has_cap_net_admin,
        memlock_str
    );
    if config.rt.enabled && config.rt.brain_cpu >= rt_rep.online_cpus {
        println!(
            " [WARN] rt.brain_cpu={} >= online_cpus={} (arb-rt will degrade gracefully without aborting boot)",
            config.rt.brain_cpu, rt_rep.online_cpus
        );
    }
    println!("================================================================================");
    println!("[CHECK-ONLY] PASS — readiness verified cleanly (0 network streams opened).");
    Ok(())
}

async fn run_check_swqos(config_path: &str) -> Result<()> {
    let config = AppConfig::load(Path::new(config_path))
        .with_context(|| format!("failed to load TOML config '{}'", config_path))?;
    let mut sw_cfg = config.erpc_swqos.clone();
    sw_cfg.enabled = true;
    sw_cfg.validate()?;
    let rail = ErpcSwqosRail::connect(&sw_cfg)
        .await
        .map_err(|e| anyhow::anyhow!("ERPC SWQoS handshake failed: {e}"))?;
    let conns = rail.connection_summaries();
    println!("================================================================================");
    println!(" ERPC SWQOS PREMIUM QUIC — HANDSHAKE PROBE (--check-swqos)");
    println!("================================================================================");
    println!(" Config File      : {}", config_path);
    println!(" Region           : {}", sw_cfg.region);
    println!(" Identity Pubkey  : {}", rail.identity_pubkey());
    println!(" Connections      : {}", conns.len());
    for (region, addr, handshake, rtt) in &conns {
        println!(
            "   - {} {} handshake={:?} rtt={:?}",
            region, addr, handshake, rtt
        );
    }
    rail.close().await;
    if conns.is_empty() {
        bail!("ERPC SWQoS connected without any active QUIC connection summary");
    }
    println!("[CHECK-SWQOS] PASS — QUIC handshake verified.");
    Ok(())
}

fn main() -> Result<()> {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();

    let cli_mode = parse_cli_args(std::env::args())?;
    match cli_mode {
        CliMode::Help => {
            print_usage();
            Ok(())
        }
        CliMode::CheckOnly { config_path } => run_check_only(&config_path),
        CliMode::CheckSwqos { config_path } => {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            rt.block_on(run_check_swqos(&config_path))
        }
        CliMode::Run { config_path } => {
            tracing_subscriber::fmt()
                .with_env_filter(
                    tracing_subscriber::EnvFilter::try_from_default_env()
                        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
                )
                .with_target(false)
                .init();

            let config = AppConfig::load(Path::new(&config_path))?;
            let dry_run = effective_dry_run(&config);

            config.validate()?;
            config.b2b.validate_ready(dry_run)?;
            if !dry_run {
                config.validate_live_ready()?;
            }
            for w in validate_live_env_keys(&config, dry_run)? {
                warn!("[BOOT ENV] {}", w);
            }
            validate_live_router_prereqs(&config, dry_run)?;
            if !config.execution.kill_switch_path.is_empty()
                && Path::new(&config.execution.kill_switch_path).exists()
            {
                warn!(
                    "[KILL_SWITCH] {} present at boot — exiting cleanly",
                    config.execution.kill_switch_path
                );
                return Ok(());
            }

            arb_rt::init_rt_memory_lock_only(config.rt.enabled, config.rt.mlockall)?;
            arb_rt::print_diagnostics();

            let rt_enabled = config.rt.enabled;
            let brain_cpu = config.rt.brain_cpu;
            let net_cpu = config.rt.network_cpu;
            let dec_cpu = config.rt.decode_cpu.unwrap_or(net_cpu);
            let exec_cpu = config.rt.execution_cpu;
            let brain_prio = config.rt.brain_priority;
            let prefault_bytes = config.rt.prefault_stack_bytes;
            let io_excl: Vec<usize> = if dec_cpu == net_cpu {
                vec![brain_cpu, net_cpu, exec_cpu]
            } else {
                vec![brain_cpu, net_cpu, dec_cpu, exec_cpu]
            };
            let io_excl_rt = io_excl.clone();
            let io_excl_exec = io_excl.clone();

            let mut rt_builder = tokio::runtime::Builder::new_multi_thread();
            rt_builder
                .worker_threads(3)
                .thread_name("fra-b2b-io")
                .enable_all();
            if rt_enabled && prefault_bytes > 0 {
                let clamped = prefault_bytes.min(arb_rt::MAX_PREFAULT_STACK_BYTES);
                rt_builder
                    .thread_stack_size(clamped.saturating_add(arb_rt::STACK_HEADROOM_BYTES));
            }
            rt_builder.on_thread_start(move || {
                if rt_enabled {
                    let _ = arb_rt::pin_thread_to_cpus_except_slice(&io_excl_rt);
                    let _ = arb_rt::set_sched_other();
                }
            });

            let runtime = rt_builder.build()?;
            let io_handle = runtime.handle().clone();
            if rt_enabled {
                let _ = arb_rt::pin_thread_to_cpus_except_slice(&io_excl);
                let _ = arb_rt::set_sched_other();
            }

            // Dedicated 1-worker QUIC / SWQoS execution runtime pinned to `execution_cpu`.
            let exec_idx = Arc::new(AtomicUsize::new(0));
            let exec_idx_cl = Arc::clone(&exec_idx);
            let mut exec_builder = tokio::runtime::Builder::new_multi_thread();
            exec_builder
                .worker_threads(1)
                .thread_name("fra-exec-rt")
                .enable_all();
            if rt_enabled && prefault_bytes > 0 {
                let clamped = prefault_bytes.min(arb_rt::MAX_PREFAULT_STACK_BYTES);
                exec_builder
                    .thread_stack_size(clamped.saturating_add(arb_rt::STACK_HEADROOM_BYTES));
            }
            exec_builder.on_thread_start(move || {
                let idx = exec_idx_cl.fetch_add(1, Ordering::Relaxed);
                if rt_enabled {
                    if idx == 0 {
                        let _ = arb_rt::pin_thread_to_cpu(exec_cpu);
                        if prefault_bytes > 0 {
                            arb_rt::prefault_stack(prefault_bytes);
                        }
                        let _ = arb_rt::set_sched_fifo(brain_prio.saturating_sub(5).max(1));
                    } else {
                        let _ = arb_rt::pin_thread_to_cpus_except_slice(&io_excl_exec);
                        let _ = arb_rt::set_sched_other();
                    }
                }
            });
            let exec_rt = exec_builder.build()?;
            let exec_handle = exec_rt.handle().clone();
            let res = runtime.block_on(run_frankfurt_b2b_engine(
                config_path,
                config,
                io_handle,
                exec_handle,
            ));
            exec_rt.shutdown_timeout(Duration::from_secs(2));
            res
        }
    }
}

async fn run_frankfurt_b2b_engine(
    config_path: String,
    config: AppConfig,
    io_handle: tokio::runtime::Handle,
    exec_handle: tokio::runtime::Handle,
) -> Result<()> {
    let dry_run = effective_dry_run(&config);
    info!("╔══════════════════════════════════════════════════════════════════════╗");
    info!("║  SOLANA-ARB FRANKFURT — BLACK-BOX 0-ULP KAMINO B2B + KOLIBRIO OFA    ║");
    info!("╚══════════════════════════════════════════════════════════════════════╝");
    for w in config.unwired_field_warnings() {
        warn!("[CONFIG] UNWIRED FIELD: {}", w);
    }
    if !config.execution.dry_run && !config.execution.live_enabled {
        warn!(
            "execution.dry_run=false while execution.live_enabled=false -> holding STAGE-1 SHADOW DRY-RUN until BOTH are armed for Stage-2"
        );
    }
    if dry_run {
        info!(
            "Config: {} | STAGE-1 SHADOW (dry_run=true -> 0-ULP solve + V0 build + WAL telemetry ON; live HTTP OFA, live WS replies & on-chain ALT TXs OFF)",
            config_path
        );
    } else {
        warn!(
            "Config: {} | STAGE-2 LIVE EXECUTION (dry_run=false & live_enabled=true -> Kolibrio OFA & B2B WS broadcast ARMED)",
            config_path
        );
    }

    let kp_path = load_keypair_path(&config.wallet.keypair_path)
        .context("frankfurt_b2b_engine requires a valid wallet keypair path")?;
    let payer = Arc::new(
        read_keypair_file(&kp_path)
            .map_err(|e| anyhow::anyhow!("failed to read keypair '{}': {}", kp_path, e))?,
    );
    let payer_pk = payer.pubkey();
    info!("Solver Wallet: {}", payer_pk);

    let wsol_mint = Pubkey::from_str(SOL_MINT)?;
    let usdc_mint = Pubkey::from_str(USDC_MINT)?;
    let kamino_reserves = Arc::new(
        kamino_flash::real::build_reserve_pair_for_payer(&payer_pk, &config.kamino)
            .context("failed to resolve Kamino WSOL + USDC reserves")?,
    );

    // 1. Dedicated OS-thread Telemetry + TUI Worker
    let (telemetry, telemetry_thread) = spawn_offcore_telemetry_worker(TelemetryWorkerConfig {
        excluded_brain_cpu: config.rt.enabled.then_some(config.rt.brain_cpu),
        excluded_cpus: if config.rt.enabled {
            let mut v = vec![
                config.rt.brain_cpu,
                config.rt.network_cpu,
                config.rt.execution_cpu,
            ];
            if let Some(dc) = config.rt.decode_cpu {
                if !v.contains(&dc) {
                    v.push(dc);
                }
            }
            v
        } else {
            Vec::new()
        },
        wal_jsonl_path: (!config.b2b.monitor.wal_jsonl_path.is_empty())
            .then(|| PathBuf::from(&config.b2b.monitor.wal_jsonl_path)),
        sqlite_sql_log_path: (!config.b2b.monitor.sqlite_sql_log_path.is_empty())
            .then(|| PathBuf::from(&config.b2b.monitor.sqlite_sql_log_path)),
        ..TelemetryWorkerConfig::default()
    })?;

    // 2. Lock-free Shared State (`SharedPoolUniverse`, `AccountStore`, `ShredDirtySet`, `LockFreeWarmAltCache`)
    let enabled_dexes = parse_enabled_dexes(&config.scanner.dexes);
    let pumpswap_enabled = enabled_dexes.contains(&ExecutableDex::PumpSwap);
    let slot_duration_ms = config.execution.slot_duration_ms;
    GLOBAL_SLOT_DURATION_MS.store(slot_duration_ms, Ordering::Relaxed);
    let cand_freq = Arc::new(CandidateFrequencyTracker::new(4_096));
    let pool_win_rate = Arc::new(PoolWinRateTracker::default());
    let shared_universe: SharedPoolUniverse = new_shared_pool_universe();
    let max_slot_lag = effective_exact_max_slot_lag(config.execution.exact_max_slot_lag);
    let payer_pk_b58 = payer_pk.to_string();
    let spl_tok_prog = Pubkey::from_str("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA")
        .expect("SPL token program const");
    let payer_wsol_ata = derive_ata_pubkey(&payer_pk, &spl_tok_prog, &wsol_mint);
    let payer_wsol_ata_b58 = payer_wsol_ata.to_string();
    let payer_usdc_ata = derive_ata_pubkey(&payer_pk, &spl_tok_prog, &usdc_mint);
    let payer_usdc_ata_b58 = payer_usdc_ata.to_string();
    let mut init_store = AccountStore::with_max_slot_lag(max_slot_lag);
    let mut boot_static_keys: HashSet<String> = HashSet::new();
    let wsol_mint_b58 = wsol_mint.to_string();
    let usdc_mint_b58 = usdc_mint.to_string();
    let mut boot_keys: Vec<&str> = vec![
        SYSVAR_CLOCK_B58,
        payer_pk_b58.as_str(),
        payer_wsol_ata_b58.as_str(),
        payer_usdc_ata_b58.as_str(),
        wsol_mint_b58.as_str(),
        usdc_mint_b58.as_str(),
        kamino_reserves.wsol.lending_market.as_str(),
        kamino_reserves.wsol.lending_market_authority.as_str(),
        kamino_reserves.wsol.reserve.as_str(),
        kamino_reserves.wsol.reserve_source_liquidity.as_str(),
        kamino_reserves.wsol.reserve_liquidity_fee_receiver.as_str(),
        kamino_reserves.usdc.lending_market.as_str(),
        kamino_reserves.usdc.lending_market_authority.as_str(),
        kamino_reserves.usdc.reserve.as_str(),
        kamino_reserves.usdc.reserve_source_liquidity.as_str(),
        kamino_reserves.usdc.reserve_liquidity_fee_receiver.as_str(),
    ];
    if pumpswap_enabled {
        boot_keys.push(PUMPSWAP_GLOBAL_CONFIG_STR);
        boot_keys.push(PUMPSWAP_FEE_CONFIG_STR);
    }
    for gk in boot_keys {
        boot_static_keys.insert(gk.to_string());
        if let Some(pk_b) = arb_quote_exact::pda::from_b58(gk) {
            init_store.track(pk_b);
        }
    }
    let watch_arc: Arc<std::sync::RwLock<HashSet<String>>> =
        Arc::new(std::sync::RwLock::new(boot_static_keys.clone()));
    let bin_watch_arc: Arc<PlRwLock<FxHashSet<[u8; 32]>>> =
        Arc::new(PlRwLock::new(FxHashSet::default()));
    let full_bin_scope_set: FxHashSet<[u8; 32]> = boot_static_keys
        .iter()
        .filter_map(|s| arb_quote_exact::pda::from_b58(s))
        .collect();
    let full_bin_scope_arc: Arc<PlRwLock<FxHashSet<[u8; 32]>>> =
        Arc::new(PlRwLock::new(full_bin_scope_set));
    init_store.set_stream_scope(Some(StreamScope {
        static_keys: boot_static_keys.clone(),
        dynamic: Arc::clone(&watch_arc),
    }));
    init_store.set_binary_dynamic_scope(Some(Arc::clone(&full_bin_scope_arc)));
    let exact_store = Arc::new(PlRwLock::new(init_store));
    let dirty_set = Arc::new(ShredDirtySet::new());
    let warm_alt_cache = Arc::new(LockFreeWarmAltCache::new());

    let rpc_url = config.effective_rpc_url();
    validate_endpoint_url("effective_rpc_url", &rpc_url, &["http", "https"])?;
    let failover_rpc_url: String = resolve_failover_rpc_url(&config, &rpc_url);
    let fallback_rpc_url: Option<String> = Some(failover_rpc_url.clone());
    info!(
        primary = %arb_config::redact_url(&rpc_url),
        failover = %arb_config::redact_url(&failover_rpc_url),
        "[RPC] Initialized AUTO_PUBLIC_FALLBACK failover routing"
    );
    let rpc_client = Arc::new(NonblockingRpcClient::new_with_commitment(
        rpc_url.clone(),
        CommitmentConfig::confirmed(),
    ));
    let fallback_rpc_client: Option<Arc<NonblockingRpcClient>> = Some(Arc::new(
        NonblockingRpcClient::new_with_commitment(
            failover_rpc_url.clone(),
            CommitmentConfig::confirmed(),
        ),
    ));
    let ata_failover_guard = Arc::new(RpcFailoverGuard::new(600));
    let reconcile_failover_guard = Arc::new(RpcFailoverGuard::new(600));
    let curator_http_client = reqwest::Client::builder()
        .user_agent("solana-arb-b2b/0.1.0")
        .timeout(Duration::from_secs(10))
        .build()?;
    let sim_http_client = arb_network::build_router_client(if dry_run { 2_500 } else { 500 });
    let reconcile_http_client = reqwest::Client::builder()
        .user_agent("solana-arb-b2b/0.1.0")
        .timeout(Duration::from_secs(5))
        .build()?;
    let jito_url = config.network.jito_block_engine_url.trim().to_string();
    let jito_tip_pubkeys: Vec<Pubkey> = config
        .network
        .jito_tip_accounts
        .iter()
        .filter_map(|s| Pubkey::from_str(s.trim()).ok())
        .collect();
    let jito_http_client = (config.execution.jito_bundle_enabled
        && !jito_url.is_empty()
        && !jito_tip_pubkeys.is_empty())
    .then(|| arb_network::build_router_client(500));
    let jito_tip_strs: Arc<Vec<String>> = Arc::new(
        config
            .network
            .jito_tip_accounts
            .iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect(),
    );

    let min_sol_lamports = (config.risk.min_hub_balance_sol.max(0.0) * 1_000_000_000.0) as u64;
    let mut initial_bal_opt: Option<u64> = None;
    for attempt in 1..=3u8 {
        match rpc_client.get_balance(&payer_pk).await {
            Ok(bal) => {
                initial_bal_opt = Some(bal);
                break;
            }
            Err(e) => {
                warn!(
                    attempt,
                    "[WALLET] Boot RPC get_balance attempt failed: {}",
                    arb_config::redact_url(&e.to_string())
                );
                if attempt < 3 {
                    tokio::time::sleep(Duration::from_millis(250)).await;
                }
            }
        }
    }
    let initial_bal_lamports: u64 = match initial_bal_opt {
        Some(bal) if bal < min_sol_lamports => {
            warn!(
                "[WALLET] Native SOL balance {} lamports ({:.6} SOL) is below risk.min_hub_balance_sol ({:.6} SOL) — fund wallet for ATAs/ALTs/fees before Stage-2",
                bal,
                bal as f64 / 1_000_000_000.0,
                config.risk.min_hub_balance_sol
            );
            bal
        }
        Some(bal) => {
            info!(
                "[WALLET] Confirmed SOL balance: {} lamports ({:.6} SOL)",
                bal,
                bal as f64 / 1_000_000_000.0
            );
            bal
        }
        None if dry_run => {
            warn!(
                "[WALLET] Boot RPC get_balance failed after 3 attempts in dry_run; defaulting tracker to 0"
            );
            0
        }
        None => {
            bail!(
                "[WALLET] Fail-CLOSED: initial RPC get_balance failed after 3 attempts in live mode"
            );
        }
    };
    let wallet_lamports = Arc::new(AtomicU64::new(initial_bal_lamports));
    let wallet_lamports_slot = Arc::new(AtomicU64::new(0));
    let initial_bal_sol = initial_bal_lamports as f64 / 1_000_000_000.0;

    let risk_state_path = PathBuf::from(&config.risk.state_path);
    let mut rm = match RiskManager::load_state_strict(
        &risk_state_path,
        config.risk.min_hub_balance_sol,
        config.risk.max_consecutive_failures,
        config.risk.failure_cooldown_ms,
    ) {
        Ok(Some(loaded)) => loaded,
        Ok(None) => RiskManager::new(
            initial_bal_sol,
            config.risk.min_hub_balance_sol,
            config.risk.max_consecutive_failures,
            config.risk.failure_cooldown_ms,
        ),
        Err(e) => {
            bail!(
                "[RISK] Fail-CLOSED: corrupt or unreadable RiskManager state at {}: {}",
                risk_state_path.display(),
                e
            );
        }
    };
    rm.set_hard_circuit_breaker(config.risk.circuit_breaker_on_max_failures);
    rm.set_hub_balance_lamports(initial_bal_lamports);
    rm.set_max_daily_loss(config.risk.max_daily_loss_sol);
    rm.set_max_revert_rate_pct(config.risk.max_revert_rate_pct);
    let (rm_ok, rm_reason) = rm.can_trade();
    info!(
        "[RISK] Initialized RiskManager | state_path={} | balance={:.6} SOL | min_hub={:.6} SOL | max_revert={:.1}% | max_daily_loss={:.4} SOL | can_trade={} ({})",
        config.risk.state_path,
        initial_bal_sol,
        config.risk.min_hub_balance_sol,
        config.risk.max_revert_rate_pct,
        config.risk.max_daily_loss_sol,
        rm_ok,
        rm_reason
    );
    let risk_mgr = Arc::new(StdMutex::new(rm));

    let seeded_atas = seed_known_open_atas(
        &reconcile_http_client,
        &rpc_url,
        &failover_rpc_url,
        &ata_failover_guard,
        &payer_pk,
    )
    .await;
    info!("[WALLET] Seeded {} open token ATA(s) on boot", seeded_atas.len());
    {
        let mut st = exact_store.write();
        let ata_vec: Vec<Pubkey> = seeded_atas.iter().copied().collect();
        apply_boot_static_keys_scope(
            &mut st,
            &mut boot_static_keys,
            &watch_arc,
            &full_bin_scope_arc,
            &ata_vec,
        );
    }
    let preboot_open_atas = Arc::new(StdMutex::new(seeded_atas.clone()));
    let preboot_reclaimed_rent_lamports = Arc::new(AtomicU64::new(0));
    let known_open_atas = Arc::new(StdRwLock::new(seeded_atas));
    let boot_hydrate_pks: Vec<Pubkey> = boot_static_keys
        .iter()
        .filter_map(|s| Pubkey::from_str(s).ok())
        .collect();
    let _ = hydrate_missing_accounts_into_store(
        &reconcile_http_client,
        &rpc_url,
        fallback_rpc_url.as_deref(),
        &exact_store,
        &boot_hydrate_pks,
        None,
    )
    .await;
    if pumpswap_enabled {
        let ps_boot_pks = derive_pumpswap_fee_accounts(
            None,
            &exact_store.read(),
            &payer_pk,
            &wsol_mint,
            &usdc_mint,
        );
        {
            let mut st = exact_store.write();
            apply_boot_static_keys_scope(
                &mut st,
                &mut boot_static_keys,
                &watch_arc,
                &full_bin_scope_arc,
                &ps_boot_pks,
            );
        }
        let _ = hydrate_missing_accounts_into_store(
            &reconcile_http_client,
            &rpc_url,
            fallback_rpc_url.as_deref(),
            &exact_store,
            &ps_boot_pks,
            None,
        )
        .await;
    }
    let init_own_wsol_raw: u64 = {
        let st = exact_store.read();
        st.get(&payer_wsol_ata.to_bytes())
            .filter(|d| d.len() >= 72)
            .and_then(|d| <[u8; 8]>::try_from(&d[64..72]).ok())
            .map(u64::from_le_bytes)
            .unwrap_or(0)
    };
    let own_wsol_balance_raw = Arc::new(AtomicU64::new(init_own_wsol_raw));
    let initial_equity_lamports: u64 = if initial_bal_lamports > 0 {
        initial_bal_lamports.saturating_add(init_own_wsol_raw)
    } else {
        0
    };
    info!(
        ata = %payer_wsol_ata_b58,
        own_wsol_lamports = init_own_wsol_raw,
        initial_equity_lamports,
        own_wsol_enabled = config.execution.own_wsol_enabled,
        "[WALLET] Initialized Own-WSOL ATA balance tracker"
    );
    let inflight_txs = Arc::new(AtomicUsize::new(0));
    let last_dispatch_ms = Arc::new(AtomicU64::new(0));

    // Hydrate configured + persisted ALT tables (read-only `getAccountInfo`, zero on-chain mutation)
    let mut alt_mgr = AltManager::new();
    let mut boot_alt_pks: Vec<Pubkey> = collect_configured_alt_pubkeys(&config)?;
    let mut seen_alt_pks: HashSet<Pubkey> = boot_alt_pks.iter().copied().collect();
    for s in AltManager::load_table_pubkeys(Path::new(DEFAULT_ALT_PERSIST_PATH)) {
        if let Ok(pk) = Pubkey::from_str(&s) {
            if seen_alt_pks.insert(pk) {
                boot_alt_pks.push(pk);
            }
        }
    }
    for (pending_s, _) in AltManager::load_pending_alts(Path::new(DEFAULT_ALT_PENDING_PATH)) {
        if let Ok(pk) = Pubkey::from_str(&pending_s) {
            if seen_alt_pks.insert(pk) {
                info!(table = %pending_s, "[ALT] Probing pending ALT journaled before restart");
                boot_alt_pks.push(pk);
            }
        }
    }
    for alt_pk in boot_alt_pks {
        let alt_pk_str = alt_pk.to_string();
        match arb_executor::alt_manager::real::hydrate_alt_from_chain(
            &rpc_client,
            &alt_pk_str,
            &payer_pk,
        )
        .await
        {
            Ok(record) => {
                alt_mgr.insert(record);
            }
            Err(_) => {
                if let Ok(acct) = rpc_client.get_account(&alt_pk).await {
                    if let Ok(record) = parse_onchain_alt_account_readonly(&alt_pk_str, &acct.data)
                    {
                        if record.authority == payer_pk.to_string() {
                            alt_mgr.insert(record);
                        } else {
                            alt_mgr.insert_readonly(record);
                        }
                    }
                }
            }
        }
    }
    if !alt_mgr.is_empty() {
        warm_alt_cache.publish(WarmAltSnapshot::from_alt_manager(&alt_mgr));
        info!(
            "[ALT] Hydrated {} static/persisted on-chain ALT table(s) at boot",
            alt_mgr.total_table_count()
        );
    }
    let persisted_deactivating = AltManager::load_deactivating_alts(
        Path::new(DEFAULT_ALT_DEACTIVATING_PATH),
        &payer_pk.to_string(),
    );
    if !persisted_deactivating.is_empty() {
        info!(
            count = persisted_deactivating.len(),
            "[ALT] Restored deactivating ALT table(s) awaiting 513-slot cooldown"
        );
        alt_mgr.restore_deactivating_records(persisted_deactivating);
    }
    let alt_mgr = Arc::new(TokioMutex::new(alt_mgr));

    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let (alt_miss_tx, mut alt_miss_rx) = mpsc::channel::<Vec<Pubkey>>(256);
    let (reconcile_tx, mut reconcile_rx) = mpsc::channel::<DispatchedPending>(2_048);
    let mut bg_tasks: Vec<JoinHandle<()>> = Vec::with_capacity(14);

    let initial_tip_floor_lamports =
        if config.fees.jito_tip_sol.is_finite() && config.fees.jito_tip_sol > 0.0 {
            ((config.fees.jito_tip_sol * 1_000_000_000.0).round() as u64).max(1_000)
        } else {
            36_000
        };
    let jito_tip_floor_lamports = Arc::new(AtomicU64::new(initial_tip_floor_lamports));
    let jito_tip_cursor = Arc::new(AtomicUsize::new(0));
    let jito_eu_endpoints = Arc::new(build_jito_eu_endpoints(&jito_url));

    // Seed canonical `confirmed` blockhash synchronously at boot (zero processed contamination).
    if let Some((slot, bh, height)) =
        fetch_confirmed_blockhash_atomic(&reconcile_http_client, &rpc_url).await
    {
        global_confirmed_blockhash_cache().store(slot, bh, height);
    } else if let Some(ref fb_url) = fallback_rpc_url {
        if let Some((slot, bh, height)) =
            fetch_confirmed_blockhash_atomic(&reconcile_http_client, fb_url).await
        {
            global_confirmed_blockhash_cache().store(slot, bh, height);
        }
    }

    // 3. Confirmed Blockhash Refresher (single atomic JSON-RPC call every 3s -> confirmed cache)
    {
        let bh_http = reconcile_http_client.clone();
        let bh_url = rpc_url.clone();
        let fb_url = fallback_rpc_url.clone();
        let mut s_rx = shutdown_rx.clone();
        bg_tasks.push(tokio::spawn(async move {
            let mut ticker = tokio::time::interval(Duration::from_millis(slot_duration_ms));
            loop {
                tokio::select! {
                    _ = s_rx.changed() => {
                        if *s_rx.borrow() { break; }
                    }
                    _ = ticker.tick() => {
                        if let Some((slot, bh, height)) =
                            fetch_confirmed_blockhash_atomic(&bh_http, &bh_url).await
                        {
                            global_confirmed_blockhash_cache().store(slot, bh, height);
                        } else if let Some(ref fb) = fb_url {
                            if let Some((slot, bh, height)) =
                                fetch_confirmed_blockhash_atomic(&bh_http, fb).await
                            {
                                global_confirmed_blockhash_cache().store(slot, bh, height);
                            }
                        }
                    }
                }
            }
        }));
    }

    // 3b. Dynamic Jito Tip Floor Oracle + HTTP/2 Warm Keep-Alive
    if let Some(ref j_http) = jito_http_client {
        let j_cl = j_http.clone();
        let floor_arc = Arc::clone(&jito_tip_floor_lamports);
        let max_tip_cap = config.fees.max_tip_lamports;
        let jito_eu_warm = Arc::clone(&jito_eu_endpoints);
        let mut s_rx = shutdown_rx.clone();
        bg_tasks.push(tokio::spawn(async move {
            let mut floor_ticker = tokio::time::interval(Duration::from_secs(15));
            let mut warm_ticker = tokio::time::interval(Duration::from_secs(25));
            let ping_body = serde_json::json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "getTipAccounts",
                "params": []
            });
            loop {
                tokio::select! {
                    _ = s_rx.changed() => {
                        if *s_rx.borrow() { break; }
                    }
                    _ = floor_ticker.tick() => {
                        if let Ok(tip_floor) = arb_network::fetch_tip_floor(&j_cl).await {
                            if tip_floor.p75_sol.is_finite() && tip_floor.p75_sol > 0.0 {
                                let mut p75_lamports =
                                    ((tip_floor.p75_sol * 1_000_000_000.0).round() as u64)
                                        .max(1_000);
                                let floor_cap = if max_tip_cap > 0 {
                                    max_tip_cap
                                } else {
                                    2_000_000
                                };
                                p75_lamports = p75_lamports.min(floor_cap);
                                floor_arc.store(p75_lamports, Ordering::Relaxed);
                            }
                        }
                    }
                    _ = warm_ticker.tick() => {
                        let now_ms = now_mono_ms();
                        for (ep_base, last_ms) in jito_eu_warm.iter() {
                            if now_ms.saturating_sub(last_ms.load(Ordering::Relaxed)) >= 25_000 {
                                let ep_url = format!("{}/api/v1/bundles", ep_base.trim_end_matches('/'));
                                let _ = j_cl.post(&ep_url).json(&ping_body).send().await;
                            }
                        }
                    }
                }
            }
        }));
    }

    let array_radius = config.execution.exact_array_radius.clamp(2, 6);
    let simgate_retry_ms = config.execution.simgate_min_slot_retry_ms;
    let preblock_skip_window_ms = config.execution.preblock_skip_window_ms;
    let fee_oracle = Arc::new(PlRwLock::new(PoolFeeOracle::new(32)));
    let shredstream_live_send = config.execution.shredstream_preblock_live_send;
    let shred_endpoint = config.erpc.shredstream_endpoint.trim().to_string();
    let shred_x_token = {
        let k = config.erpc.resolve_api_key();
        (!k.trim().is_empty()).then_some(k)
    };

    // 4. Off-Core GraphCurator Loop (`PinaxTokenApiSource` -> Stage -> Hydrate -> Prune/Swap -> Geyser replace_watch)
    let simulate_in_dry_run = config.execution.simulate_in_dry_run;
    let sim_payer_override: Option<Pubkey> = if dry_run && simulate_in_dry_run {
        let resolved = resolve_funded_sim_payer_pubkey(&curator_http_client, &rpc_url).await;
        info!(
            "[SHADOW SIM-GATE] Stage-1 on-chain simulateTransaction ARMED against {} (canary_sim_payer={:?})",
            arb_config::redact_url(&rpc_url),
            resolved
        );
        resolved
    } else {
        None
    };

    let (new_vaults_tx, new_vaults_rx) = mpsc::channel::<Vec<String>>(128);
    let (backfill_tx, mut backfill_rx) = mpsc::channel::<Vec<Pubkey>>(512);
    let in_flight_backfill: Arc<PlRwLock<FxHashSet<Pubkey>>> =
        Arc::new(PlRwLock::new(FxHashSet::default()));
    let session_realized_pnl_lamports = Arc::new(AtomicI64::new(0));
    let session_recoverable_credits_lamports = Arc::new(AtomicU64::new(0));
    let session_gross_captured_lamports = Arc::new(AtomicU64::new(0));
    let session_tx_cost_spent_lamports = Arc::new(AtomicU64::new(0));
    let slot_tx_packed = Arc::new(AtomicU64::new(0));
    let route_cooldown_map: Arc<PlRwLock<FxHashMap<(u16, u16), u64>>> =
        Arc::new(PlRwLock::new(FxHashMap::default()));
    let shred_mint_cooldown_map: Arc<PlRwLock<FxHashMap<Pubkey, u64>>> =
        Arc::new(PlRwLock::new(FxHashMap::default()));
    let session_loss_alerted = Arc::new(AtomicBool::new(false));
    let risk_halt_alerted = Arc::new(AtomicBool::new(false));
    let leader_geo_skips_total = Arc::new(AtomicU64::new(0));
    {
        let http_bf = curator_http_client.clone();
        let rpc_bf = rpc_url.clone();
        let fb_rpc_bf = fallback_rpc_url.clone();
        let store_bf = Arc::clone(&exact_store);
        let uni_bf = Arc::clone(&shared_universe);
        let full_scope_bf = Arc::clone(&full_bin_scope_arc);
        let nv_tx_bf = new_vaults_tx.clone();
        let infl_bf = Arc::clone(&in_flight_backfill);
        let mut s_bf = shutdown_rx.clone();
        bg_tasks.push(tokio::spawn(async move {
            let mut batches_processed = 0u64;
            loop {
                let first_batch = tokio::select! {
                    _ = s_bf.changed() => {
                        if *s_bf.borrow() { break; }
                        continue;
                    }
                    maybe_b = backfill_rx.recv() => {
                        let Some(b) = maybe_b else { break; };
                        b
                    }
                };
                let mut uniq: Vec<Pubkey> = Vec::with_capacity(first_batch.len().min(100));
                let mut seen: FxHashSet<Pubkey> = FxHashSet::default();
                for pk in first_batch {
                    if seen.insert(pk) {
                        uniq.push(pk);
                    }
                }
                while uniq.len() < 100 {
                    let Ok(more) = backfill_rx.try_recv() else {
                        break;
                    };
                    for pk in more {
                        if seen.insert(pk) {
                            uniq.push(pk);
                        }
                    }
                }
                if uniq.is_empty() {
                    continue;
                }
                {
                    let mut st = store_bf.write();
                    let mut f_dyn = full_scope_bf.write();
                    for pk in &uniq {
                        let kb = pk.to_bytes();
                        st.track(kb);
                        f_dyn.insert(kb);
                    }
                }
                let b58_keys: Vec<String> = uniq.iter().map(ToString::to_string).collect();
                let _ = nv_tx_bf.try_send(b58_keys);
                let uni_snap = uni_bf.load();
                let (hydr, abs) = hydrate_missing_accounts_into_store(
                    &http_bf,
                    &rpc_bf,
                    fb_rpc_bf.as_deref(),
                    &store_bf,
                    &uniq,
                    Some(&uni_snap),
                )
                .await;
                {
                    let mut infl = infl_bf.write();
                    for pk in &uniq {
                        infl.remove(pk);
                    }
                }
                batches_processed += 1;
                if batches_processed <= 10 || batches_processed % 25 == 0 {
                    info!(
                        batch = batches_processed,
                        requested = uniq.len(),
                        hydrated = hydr,
                        absent = abs,
                        "[BACKFILL] Hydrated concentrated array / missing SVM accounts & subscribed on Geyser"
                    );
                } else {
                    debug!(
                        batch = batches_processed,
                        requested = uniq.len(),
                        hydrated = hydr,
                        absent = abs,
                        "[BACKFILL] Hydrated accounts"
                    );
                }
            }
        }));
    }
    let (replace_watch_tx, replace_watch_rx) = mpsc::channel::<Vec<String>>(16);
    let (discovery_tx, mut discovery_rx) = mpsc::channel::<([u8; 32], [u8; 32], Vec<u8>)>(8_192);
    let geyser_live_pools: SharedGeyserDiscoveredPools =
        Arc::new(std::sync::RwLock::new(rustc_hash::FxHashMap::default()));
    enum PreBlockShredEvent {
        DecodedSwap {
            slot: u64,
            universe_epoch_id: u64,
            tx_sig8: Option<u64>,
            tx_sig_full: Option<[u8; 64]>,
            decoded_batch: arb_b2b_engine::DecodedClientSwapBatch,
            writable_watched: Vec<[u8; 32]>,
            decode_source: Option<ClientSwapSource>,
            fec_set_index: Option<u32>,
            max_shred_index: Option<u32>,
            reference_tick: Option<u8>,
            last_in_slot: bool,
        },
        UndecodedDirty {
            slot: u64,
            tx_sig8: Option<u64>,
            writable_watched: Vec<[u8; 32]>,
        },
    }
    let (preblock_tx, mut preblock_rx) = mpsc::channel::<PreBlockShredEvent>(16_384);
    let geyser_updates_total = Arc::new(AtomicU64::new(0));
    let mint_evals_total = Arc::new(AtomicU64::new(0));
    let shadow_sims_total = Arc::new(AtomicU64::new(0));
    let onchain_sim_pass_total = Arc::new(AtomicU64::new(0));
    let onchain_sim_fail_total = Arc::new(AtomicU64::new(0));
    let dry_sim_inflight = Arc::new(AtomicU64::new(0));
    let alt_misses_total = Arc::new(AtomicU64::new(0));
    let alt_rent_spent_lamports = Arc::new(AtomicU64::new(0));
    let alt_provisioning_inflight = Arc::new(AtomicUsize::new(0));
    let live_cands_total = Arc::new(AtomicU64::new(0));
    let simgate_pass_total = Arc::new(AtomicU64::new(0));
    let simgate_abort_total = Arc::new(AtomicU64::new(0));
    let simgate_stale_abort_total = Arc::new(AtomicU64::new(0));
    let shred_watched_txs_total = Arc::new(AtomicU64::new(0));
    let shred_touches_pool_total = Arc::new(AtomicU64::new(0));
    let shred_decode_ok_total = Arc::new(AtomicU64::new(0));
    let shred_overlay_filtered_total = Arc::new(AtomicU64::new(0));
    let shred_dirty_collided_total = Arc::new(AtomicU64::new(0));
    let shred_ch_drop_total = Arc::new(AtomicU64::new(0));
    let shred_dec_direct_total = Arc::new(AtomicU64::new(0));
    let shred_dec_jup_total = Arc::new(AtomicU64::new(0));
    let shred_dec_pumpapp_total = Arc::new(AtomicU64::new(0));
    let shred_dec_dflow_total = Arc::new(AtomicU64::new(0));
    let shred_dec_okx_total = Arc::new(AtomicU64::new(0));
    let shred_dec_titan_total = Arc::new(AtomicU64::new(0));
    let shred_gate_skip_total = Arc::new(AtomicU64::new(0));
    let shred_preblock_cands_total = Arc::new(AtomicU64::new(0));
    let shred_rej_min_gross_total = Arc::new(AtomicU64::new(0));
    let shred_rej_ev_total = Arc::new(AtomicU64::new(0));
    let shred_rej_p90_total = Arc::new(AtomicU64::new(0));
    let shred_rej_tx_size_total = Arc::new(AtomicU64::new(0));
    let shred_rej_overlay_none_total = Arc::new(AtomicU64::new(0));
    let shred_top_rej_gross_lamports = Arc::new(AtomicU64::new(0));
    let br_sent_shred_total = Arc::new(AtomicU64::new(0));
    let br_sent_geyser_total = Arc::new(AtomicU64::new(0));
    let swqos_sent_shred_total = Arc::new(AtomicU64::new(0));
    let swqos_sent_geyser_total = Arc::new(AtomicU64::new(0));
    let geyser_presim_ok_total = Arc::new(AtomicU64::new(0));
    let geyser_presim_slow_total = Arc::new(AtomicU64::new(0));
    let geyser_presim_rejected_total = Arc::new(AtomicU64::new(0));
    let geyser_br_yielded_total = Arc::new(AtomicU64::new(0));
    let geyser_stale_jito_fallback_total = Arc::new(AtomicU64::new(0));
    let landed_jito_total = Arc::new(AtomicU64::new(0));
    let landed_br_total = Arc::new(AtomicU64::new(0));
    let landed_swqos_total = Arc::new(AtomicU64::new(0));
    let reverted_jito_total = Arc::new(AtomicU64::new(0));
    let reverted_br_total = Arc::new(AtomicU64::new(0));
    let reverted_swqos_total = Arc::new(AtomicU64::new(0));
    let geyser_tx_batches_total = Arc::new(AtomicU64::new(0));
    let geyser_tx_multi_acct_total = Arc::new(AtomicU64::new(0));
    let client_alt_hits_total = Arc::new(AtomicU64::new(0));
    let client_alt_misses_total = Arc::new(AtomicU64::new(0));
    let shred_v0_pool_hits_total = Arc::new(AtomicU64::new(0));
    let shred_bad_batches_total = Arc::new(AtomicU64::new(0));
    let ofa_sent_total = Arc::new(AtomicU64::new(0));
    let ofa_err_total = Arc::new(AtomicU64::new(0));
    let curated_promotable = Arc::new(AtomicU64::new(0));
    let curated_total = Arc::new(AtomicU64::new(0));
    let shred_preblock_queued = Arc::new(AtomicUsize::new(0));
    let inram_sim_ok_total = Arc::new(AtomicU64::new(0));
    let inram_sim_rej_total = Arc::new(AtomicU64::new(0));
    let inram_sim_fb_total = Arc::new(AtomicU64::new(0));
    let jito_leader_skips_total = Arc::new(AtomicU64::new(0));
    let router_program_id_opt: Option<Pubkey> = if config.execution.pinocchio_router_enabled {
        let pk = Pubkey::from_str(config.execution.pinocchio_router_program_id.trim())
            .context("invalid execution.pinocchio_router_program_id")?;
        if pk == Pubkey::default() {
            bail!("execution.pinocchio_router_program_id cannot be default Pubkey when enabled");
        }
        info!(router_program = %pk, "[PINOCCHIO-ROUTER] Enabled on-chain swap router");
        Some(pk)
    } else {
        None
    };
    let inram_svm = init_inram_svm_for_startup(config.execution.in_ram_svm_sim_enabled);
    if let (Some(ref sim), Some(router_pk)) = (&inram_svm, router_program_id_opt) {
        let elf_path = Path::new(config.execution.pinocchio_router_elf_path.trim());
        match sim.load_program_elf_from_path(router_pk, elf_path) {
            Ok(sha256) => {
                if let Some(sz) = sim.loaded_program_data_size(&router_pk) {
                    arb_b2b_engine::blackbox_v0::register_program_loaded_data_size(router_pk, sz);
                }
                info!(
                    program = %router_pk,
                    elf_path = %elf_path.display(),
                    sha256 = %sha256,
                    "[INRAM-SVM] Loaded Pinocchio router ELF at startup"
                );
            }
            Err(e) => {
                if !dry_run {
                    bail!(
                        "[INRAM-SVM] Failed loading Pinocchio router ELF {} for live program {}: {}",
                        elf_path.display(),
                        router_pk,
                        e
                    );
                }
                warn!(
                    program = %router_pk,
                    elf_path = %elf_path.display(),
                    error = %e,
                    "[INRAM-SVM] Pinocchio router ELF not loaded at startup"
                );
            }
        }
    }
    if config.execution.in_ram_svm_sim_enabled && !rpc_url.contains('{') {
        if let Some(ref sim) = inram_svm {
            sim.set_boot_ready(false);
            if let Ok(lma_wsol) = Pubkey::from_str(&kamino_reserves.wsol.lending_market_authority) {
                sim.register_stateless_pda(lma_wsol);
            }
            if let Ok(lma_usdc) = Pubkey::from_str(&kamino_reserves.usdc.lending_market_authority) {
                sim.register_stateless_pda(lma_usdc);
            }
            let sim_cl = Arc::clone(sim);
            let rpc_cl = rpc_url.clone();
            let include_dlmm_elf = config
                .scanner
                .dexes
                .iter()
                .any(|d| d.eq_ignore_ascii_case("meteora_dlmm"));
            bg_tasks.push(tokio::spawn(async move {
                let mut program_strs: Vec<&str> = vec![
                    arb_quote_exact::pda::RAYDIUM_V4,
                    arb_quote_exact::pda::RAYDIUM_CPMM,
                    arb_quote_exact::pda::RAYDIUM_CLMM,
                    arb_quote_exact::pda::WHIRLPOOL,
                    PUMPSWAP_PROGRAM_STR,
                    "pfeeUxB6jkeY1Hxd7CsFCAjcbHA9rWtchMGdZ6VojVZ",
                    "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD",
                ];
                if include_dlmm_elf {
                    program_strs.push(arb_quote_exact::pda::METEORA_DLMM);
                }
                let mut pids: Vec<Pubkey> = program_strs
                    .iter()
                    .filter_map(|s| Pubkey::from_str(s).ok())
                    .collect();
                if let Some(router_pk) = router_program_id_opt {
                    if !sim_cl.has_program(&router_pk) {
                        pids.push(router_pk);
                    }
                }
                let loaded = sim_cl
                    .fetch_and_cache_mainnet_programs(
                        &rpc_cl,
                        &pids,
                        Some(Path::new("/var/lib/solana-arb/programs")),
                    )
                    .await;
                let router_elf_ready =
                    router_program_id_opt.map_or(true, |rpk| sim_cl.has_program(&rpk));
                if loaded > 0 && router_elf_ready {
                    sim_cl.set_boot_ready(true);
                } else if !router_elf_ready {
                    error!(
                        router = ?router_program_id_opt,
                        "[INRAM-SVM] Pinocchio router ELF missing after preload — keeping boot_ready=false"
                    );
                }
                let spl_loaded = sim_cl
                    .fetch_and_cache_mainnet_programs(
                        &rpc_cl,
                        &[
                            SPL_TOKEN_PROGRAM_ID,
                            TOKEN_2022_PROGRAM_ID,
                            ATA_PROGRAM_ID,
                        ],
                        Some(Path::new("/var/lib/solana-arb/programs")),
                    )
                    .await;
                for (pid, sz) in sim_cl.loaded_program_data_sizes() {
                    arb_b2b_engine::blackbox_v0::register_program_loaded_data_size(pid, sz);
                }
                arb_b2b_engine::blackbox_v0::register_program_loaded_data_size(
                    Pubkey::from_str_const("MemoSq4gqABAXKb96qnH8TysNcWxMyWCqXgDLGmfcHr"),
                    64 * 1024,
                );
                let (warmed_progs, warmup_us) = sim_cl.warmup_loaded_programs();
                info!(
                    warmed_progs,
                    warmup_us,
                    "[INRAM-SVM] Warmed loaded sBPF programs & SysvarCache in RAM at boot"
                );
                info!(
                    spl_loaded,
                    uses_legacy_bundled_tokenkeg = sim_cl.uses_legacy_bundled_tokenkeg(),
                    "[INRAM-SVM] Checked optional Mainnet SPL/Token-2022/ATA ELF overrides for CU calibration"
                );
                if loaded < pids.len() {
                    warn!(
                        loaded,
                        total = pids.len(),
                        "[INRAM-SVM] Partial DEX/Kamino ELF preload — unloaded programs will fall back via IncompleteState"
                    );
                } else {
                    info!(
                        loaded,
                        total = pids.len(),
                        "[INRAM-SVM] Preloaded Mainnet DEX/Kamino ELF programs into RAM"
                    );
                }
            }));
        }
    }
    let leader_tracker = Arc::new(LeaderScheduleTracker::new());
    if config.execution.leader_schedule_enabled {
        let should_spawn_autonomous_leader_poller = (!config.erpc.enabled
            || config.erpc.poll_slot_leaders
            || !config.erpc.leader_slots_enabled
            || config.execution.fail_closed_on_unknown_rtt)
            && !rpc_url.contains('{');
        if should_spawn_autonomous_leader_poller {
            info!(
                rpc = %arb_config::redact_url(&rpc_url),
                fail_closed_on_unknown_rtt = config.execution.fail_closed_on_unknown_rtt,
                max_leader_rtt_ms = config.execution.max_leader_rtt_ms,
                enforce_next_leader_on_last_slot = config.execution.enforce_next_leader_on_last_slot,
                "[LEADER-SCHEDULE] Starting autonomous getSlotLeaders + getClusterNodes TCP RTT prober"
            );
            let jito_vals_url = if config.execution.jito_bundle_enabled {
                DEFAULT_JITO_VALIDATORS_URL.to_string()
            } else {
                String::new()
            };
            bg_tasks.push(tokio::spawn(run_leader_schedule_poller_with_fallback(
                rpc_url.clone(),
                fallback_rpc_url.clone(),
                jito_vals_url,
                Arc::clone(&leader_tracker),
                shutdown_rx.clone(),
            )));
        }
        if config.erpc.enabled && config.erpc.leader_slots_enabled {
            let edge_leader_slots_url = config.effective_edge_rpc_url();
            if !edge_leader_slots_url.contains('{') {
                info!(
                    endpoint = %arb_config::redact_url(&edge_leader_slots_url),
                    region = %config.erpc.leader_slots_region,
                    refresh_secs = config.erpc.leader_slots_refresh_secs,
                    "[ERPC] Starting getLeaderSlots poller"
                );
                bg_tasks.push(tokio::spawn(run_erpc_leader_slots_poller(
                    edge_leader_slots_url,
                    config.erpc.leader_slots_region.clone(),
                    config.erpc.leader_slots_refresh_secs,
                    Arc::clone(&leader_tracker),
                    shutdown_rx.clone(),
                )));
            } else {
                warn!(
                    endpoint = %arb_config::redact_url(&edge_leader_slots_url),
                    "[ERPC] getLeaderSlots poller skipped: unexpanded env placeholder in edge RPC URL — export ERPC_EDGE_KEY / ERPC_API_KEY"
                );
            }
        }
    }

    let client_alt_cache: Arc<PlRwLock<FxHashMap<Pubkey, Arc<AddressLookupTableAccount>>>> =
        Arc::new(PlRwLock::new(FxHashMap::default()));
    const CLIENT_ALT_CACHE_TSV_PATH: &str = "/var/lib/solana-arb/client_alts.tsv";
    if let Ok(raw_tsv) = std::fs::read_to_string(CLIENT_ALT_CACHE_TSV_PATH) {
        let mut guard = client_alt_cache.write();
        for line in raw_tsv.lines() {
            let mut parts = line.split('\t');
            let (Some(k_s), Some(addrs_s)) = (parts.next(), parts.next()) else {
                continue;
            };
            let Ok(key) = Pubkey::from_str(k_s.trim()) else {
                continue;
            };
            let addresses: Vec<Pubkey> = addrs_s
                .split(',')
                .filter_map(|s| Pubkey::from_str(s.trim()).ok())
                .collect();
            if !addresses.is_empty() && guard.len() < 32_768 {
                guard.insert(key, Arc::new(AddressLookupTableAccount { key, addresses }));
            }
        }
        info!(
            loaded_tables = guard.len(),
            path = CLIENT_ALT_CACHE_TSV_PATH,
            "[SHRED ALT-CACHE] Warmed persisted 3rd-party V0 ALTs from disk at boot"
        );
    }

    // Global RAM 3rd-party V0 ALT cache hydrator (bounded FIFO up to 32,768 tables),
    // shared across ShredStream pre-block decoding and Inbound B2B WebSocket V0 decoding.
    let (client_alt_req_tx, mut client_alt_req_rx) = mpsc::channel::<Pubkey>(16_384);
    let (client_alt_refresh_tx, mut client_alt_refresh_rx) = mpsc::channel::<Pubkey>(2_048);
    {
        let rpc_calt = Arc::clone(&rpc_client);
        let cache_calt = Arc::clone(&client_alt_cache);
        let mut s_rx = shutdown_rx.clone();
        bg_tasks.push(tokio::spawn(async move {
                const MAX_CLIENT_ALTS: usize = 32_768;
                const MAX_QUEUED_ALTS: usize = 16_384;
                const RPC_ALT_BATCH_SIZE: usize = 100;
                let mut queued: std::collections::VecDeque<Pubkey> =
                    std::collections::VecDeque::with_capacity(MAX_QUEUED_ALTS);
                let mut seen_attempted: FxHashSet<Pubkey> = FxHashSet::default();
                let mut last_refresh_ms: FxHashMap<Pubkey, u64> = FxHashMap::default();
                let mut evict_order: std::collections::VecDeque<Pubkey> =
                    std::collections::VecDeque::with_capacity(MAX_CLIENT_ALTS);
                for existing_pk in cache_calt.read().keys().copied() {
                    seen_attempted.insert(existing_pk);
                    evict_order.push_back(existing_pk);
                }
                let mut ticker = tokio::time::interval(Duration::from_millis(3));
                ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

                async fn flush_alt_batch(
                    rpc_calt: &NonblockingRpcClient,
                    cache_calt: &PlRwLock<FxHashMap<Pubkey, Arc<AddressLookupTableAccount>>>,
                    queued: &mut std::collections::VecDeque<Pubkey>,
                    seen_attempted: &mut FxHashSet<Pubkey>,
                    last_refresh_ms: &mut FxHashMap<Pubkey, u64>,
                    evict_order: &mut std::collections::VecDeque<Pubkey>,
                    max_alts: usize,
                    batch_limit: usize,
                ) {
                    if queued.is_empty() {
                        return;
                    }
                    let take_n = queued.len().min(batch_limit);
                    let batch: Vec<Pubkey> = queued.drain(..take_n).collect();
                    if let Ok(accts) = rpc_calt.get_multiple_accounts(&batch).await {
                        let mut parsed: Vec<(Pubkey, AddressLookupTableAccount)> = Vec::new();
                        let mut resolved_pks: FxHashSet<Pubkey> = FxHashSet::default();
                        for (pk, acct_opt) in batch.iter().zip(accts.into_iter()) {
                            if let Some(acct) = acct_opt {
                                if let Ok(rec) =
                                    parse_onchain_alt_account_readonly(&pk.to_string(), &acct.data)
                                {
                                    if let Some(alt_acc) = build_alt_account_from_record(&rec) {
                                        resolved_pks.insert(*pk);
                                        parsed.push((*pk, alt_acc));
                                    }
                                }
                            }
                        }
                        // Clear unhydrated / RPC-lagged keys individually so mixed batches never
                        // permanently ban brand-new client ALTs seen first on ShredStream (`#E4`).
                        for pk in &batch {
                            if !resolved_pks.contains(pk) {
                                seen_attempted.remove(pk);
                                last_refresh_ms.remove(pk);
                            }
                        }
                        if !parsed.is_empty() {
                            let mut persist_snapshot: Option<Vec<(Pubkey, Vec<Pubkey>)>> = None;
                            {
                                let mut guard = cache_calt.write();
                                let prev_len = guard.len();
                                let mut extended_existing = false;
                                for (pk, acc) in parsed {
                                    if let Some(prev_acc) = guard.get(&pk) {
                                        if acc.addresses.len() > prev_acc.addresses.len() {
                                            extended_existing = true;
                                        }
                                    } else {
                                        while guard.len() >= max_alts {
                                            if let Some(oldest) = evict_order.pop_front() {
                                                guard.remove(&oldest);
                                                seen_attempted.remove(&oldest);
                                                last_refresh_ms.remove(&oldest);
                                            } else {
                                                break;
                                            }
                                        }
                                        evict_order.push_back(pk);
                                    }
                                    guard.insert(pk, Arc::new(acc));
                                }
                                if extended_existing || guard.len() / 64 > prev_len / 64 {
                                    persist_snapshot = Some(
                                        guard
                                            .iter()
                                            .map(|(k, t)| (*k, t.addresses.clone()))
                                            .collect(),
                                    );
                                }
                            }
                            if let Some(rows) = persist_snapshot {
                                tokio::task::spawn_blocking(move || {
                                    let mut buf = String::with_capacity(rows.len() * 128);
                                    for (k, addrs) in rows {
                                        buf.push_str(&k.to_string());
                                        buf.push('\t');
                                        for (i, a) in addrs.iter().enumerate() {
                                            if i > 0 {
                                                buf.push(',');
                                            }
                                            buf.push_str(&a.to_string());
                                        }
                                        buf.push('\n');
                                    }
                                    let tmp = format!("{CLIENT_ALT_CACHE_TSV_PATH}.tmp");
                                    if std::fs::write(&tmp, buf).is_ok() {
                                        let _ = std::fs::rename(&tmp, CLIENT_ALT_CACHE_TSV_PATH);
                                    }
                                });
                            }
                        }
                    } else {
                        for pk in &batch {
                            seen_attempted.remove(pk);
                        }
                    }
                    if last_refresh_ms.len() > max_alts.saturating_mul(2) {
                        let guard = cache_calt.read();
                        last_refresh_ms.retain(|k, _| guard.contains_key(k));
                    }
                }

                loop {
                    tokio::select! {
                        biased;
                        _ = s_rx.changed() => {
                            if *s_rx.borrow() { break; }
                        }
                        maybe_ext_pk = client_alt_refresh_rx.recv() => {
                            if let Some(pk) = maybe_ext_pk {
                                let now = now_mono_ms();
                                if now.saturating_sub(last_refresh_ms.get(&pk).copied().unwrap_or(0)) >= 5_000
                                    && queued.len() < MAX_QUEUED_ALTS
                                {
                                    last_refresh_ms.insert(pk, now);
                                    seen_attempted.insert(pk);
                                    queued.push_back(pk);
                                }
                            }
                        }
                        maybe_pk = client_alt_req_rx.recv() => {
                            let Some(pk) = maybe_pk else { break; };
                            if seen_attempted.len() > MAX_CLIENT_ALTS.saturating_mul(2) {
                                let guard = cache_calt.read();
                                seen_attempted.retain(|k| guard.contains_key(k) || queued.contains(k));
                            }
                            if !seen_attempted.contains(&pk) && queued.len() < MAX_QUEUED_ALTS {
                                seen_attempted.insert(pk);
                                queued.push_back(pk);
                            }
                            while queued.len() >= RPC_ALT_BATCH_SIZE {
                                flush_alt_batch(
                                    &rpc_calt,
                                    &cache_calt,
                                    &mut queued,
                                    &mut seen_attempted,
                                    &mut last_refresh_ms,
                                    &mut evict_order,
                                    MAX_CLIENT_ALTS,
                                    RPC_ALT_BATCH_SIZE,
                                )
                                .await;
                            }
                        }
                        _ = ticker.tick() => {
                            flush_alt_batch(
                                &rpc_calt,
                                &cache_calt,
                                &mut queued,
                                &mut seen_attempted,
                                &mut last_refresh_ms,
                                &mut evict_order,
                                MAX_CLIENT_ALTS,
                                RPC_ALT_BATCH_SIZE,
                            )
                            .await;
                        }
                    }
                }
            }));
    }

    let udp_shreds_enabled = config.erpc.enabled && config.erpc.udp_shreds_enabled;
    let shred_input_enabled = udp_shreds_enabled || !shred_endpoint.is_empty();
    let udp_shred_stats = Arc::new(ShredUdpStats::default());
    let mut shred_dec_thread: Option<std::thread::JoinHandle<()>> = None;
    if shred_input_enabled {
        let (shred_batch_tx, mut shred_batch_rx) = mpsc::channel::<ShredBatch>(256);
        if udp_shreds_enabled {
            let bind_addr = config
                .erpc
                .udp_shreds_bind
                .trim()
                .parse::<std::net::SocketAddr>()
                .context("invalid erpc.udp_shreds_bind")?;
            let allow_ips: Vec<std::net::IpAddr> = config
                .erpc
                .udp_shreds_allow_ips
                .iter()
                .filter_map(|s| s.trim().parse().ok())
                .collect();
            let recovery_mode = ShredUdpRecoveryMode::from_config_str(&config.erpc.udp_shreds_recovery_mode)
                .unwrap_or(ShredUdpRecoveryMode::DataOnly);
            let udp_cfg = ShredUdpConfig {
                bind_addr,
                allow_ips,
                recovery_mode,
                verify_sig: config.erpc.udp_shreds_verify_sig,
                allow_unscheduled_boot: true,
                so_rcvbuf_bytes: 134_217_728,
                busy_poll_us: if config.rt.enabled { 50 } else { 0 },
            };
            let tr_udp = Arc::clone(&leader_tracker);
            let st_udp = Arc::clone(&udp_shred_stats);
            let tx_udp = shred_batch_tx.clone();
            let rx_udp = shutdown_rx.clone();
            let udp_rt_enabled = config.rt.enabled;
            let udp_net_cpu = config.rt.network_cpu;
            // Strictly outrank `fra-shred-dec` (`brain_priority - 10 = 80`) when co-located on `network_cpu`
            // so `recvmmsg` packet drain immediately preempts heavy JUP6/ALT decode bursts.
            let udp_prio = config.rt.brain_priority.saturating_sub(8).clamp(1, 99);
            std::thread::Builder::new()
                .name("fra-shred-udp".to_string())
                .spawn(move || {
                    if udp_rt_enabled {
                        let _ = arb_rt::pin_thread_to_cpu(udp_net_cpu);
                        let _ = arb_rt::set_sched_fifo(udp_prio);
                        info!(
                            "[RT] Dedicated OS thread fra-shred-udp active on CPU {} (SCHED_FIFO {})",
                            udp_net_cpu, udp_prio
                        );
                    }
                    run_udp_shreds_receiver(udp_cfg, tr_udp, st_udp, tx_udp, rx_udp);
                })
                .context("spawn fra-shred-udp thread")?;
        }
        if !shred_endpoint.is_empty() && (!udp_shreds_enabled || config.erpc.udp_shreds_fallback_grpc) {
            let shred_ep_cl = shred_endpoint.clone();
            let shred_tok_cl = shred_x_token.clone();
            let shred_s_rx = shutdown_rx.clone();
            bg_tasks.push(tokio::spawn(async move {
                run_shredstream_with_shutdown(shred_ep_cl, shred_tok_cl, shred_batch_tx, shred_s_rx)
                    .await;
            }));
        } else {
            drop(shred_batch_tx);
        }

        let enabled_dex_progs: FxHashSet<[u8; 32]> = enabled_dexes
            .iter()
            .filter_map(|d| match d {
                ExecutableDex::RaydiumV4 => arb_quote_exact::pda::from_b58(arb_quote_exact::pda::RAYDIUM_V4),
                ExecutableDex::RaydiumCpmm => arb_quote_exact::pda::from_b58(arb_quote_exact::pda::RAYDIUM_CPMM),
                ExecutableDex::RaydiumClmm => arb_quote_exact::pda::from_b58(arb_quote_exact::pda::RAYDIUM_CLMM),
                ExecutableDex::OrcaWhirlpool => arb_quote_exact::pda::from_b58(arb_quote_exact::pda::WHIRLPOOL),
                ExecutableDex::MeteoraDlmm => arb_quote_exact::pda::from_b58(arb_quote_exact::pda::METEORA_DLMM),
                ExecutableDex::PumpSwap => arb_quote_exact::pda::from_b58(PUMPSWAP_PROGRAM_STR),
                _ => None,
            })
            .collect();
        let retail_router_progs: FxHashSet<[u8; 32]> = [
            "JUP6LkbZbjS1jKKwapdHNy74zcZ3tLUZoi5QNyVTaV4",
            "6Vo3245eszAb5wuqEMw8mGdbfRUdKbHhDHP5LcaGuTAB",
            "DF1ow4tspfHX9JwWJsAb9epbkA8hmpSEAtxXy1V27QBH",
            "proVF4pMXVaYqmy4NjniPh4pqKNfMmsihgd4wdkCX3u",
            "T1TANpTeScyeqVzzgNViGDNrkQ6qHz9KrSBS4aNXvGT",
        ]
        .into_iter()
        .filter_map(arb_quote_exact::pda::from_b58)
        .collect();
        let mev_noise_progs: FxHashSet<[u8; 32]> = [
            "EHbpdi8WraHgjcQebkPTjgRQEHUhiayDr3SXFyc2uPpr",
            "7pgPoPsNymmvhZbYHnpqNuFf64YZj4aQik6QVvzbX8MZ",
            "DiabLokxisGR8P4Qqp2QL6PmBhhVsdzPstCE4WoLxc5z",
            "8Tww5R7ZqEH1YNULRsPfhodvpePaeWSj7LiQnSiQ413y",
            "MEViEnscUm6tsQRoGd9h6nLQaQspKj7DB2M5FwM3Xvz",
            "SoLS1k73b1QeSMCGZETKKFKGnv6AfNajrsb166CJZSj",
            "Arby1HsjAqVtBprbMDDbEjv2dNh9MM9JNmYyypGTh9zc",
            "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD",
            "FLASHX8DrLbgeR8FcfNV1F5krxYcYMUdBkrP1EPBtxB9",
            "L2TExMFKdjpN9kozasaurPirfHy9P8sbXoAN1qA3S95",
            "Ku9WHfyZYTHuPK3WTSTXBaCrLb18sR9dqowAHwpTkkn",
            "HiP3dRdEbzPETVLrwu7Mht6G3XQkPVF6dUgXtDFeiRvH",
            "XXXaoN1GUF9895Tf9ojksGiGJa37F5op23QTYPvUH5H",
            "HipFvDe8YeZ4WP8MFUoo5YefNv7JzKkiiBT1wnFZq9pC",
            "Prism8hsRo6Ww5jiN5Zeh3YDPLZHqHduCPSAV7JF7qv",
        ]
        .into_iter()
        .filter_map(arb_quote_exact::pda::from_b58)
        .collect();
        let calt_refresh_shred = client_alt_refresh_tx.clone();
        let watch_shred = Arc::clone(&bin_watch_arc);
        let uni_shred = Arc::clone(&shared_universe);
        let store_shred = Arc::clone(&exact_store);
        let dirty_shred = Arc::clone(&dirty_set);
        let watched_txs_shred = Arc::clone(&shred_watched_txs_total);
        let touches_pool_shred = Arc::clone(&shred_touches_pool_total);
        let client_alt_hits_shred = Arc::clone(&client_alt_hits_total);
        let client_alt_misses_shred = Arc::clone(&client_alt_misses_total);
        let shred_v0_pool_hits_shred = Arc::clone(&shred_v0_pool_hits_total);
        let shred_bad_batches_shred = Arc::clone(&shred_bad_batches_total);
        let calt_shred = Arc::clone(&client_alt_cache);
        let calt_req_shred = client_alt_req_tx.clone();
        let preblock_tx_cl = preblock_tx.clone();
        let shred_ch_drop_shred = Arc::clone(&shred_ch_drop_total);
        let shred_q_shred = Arc::clone(&shred_preblock_queued);
        let leader_tracker_shred = Arc::clone(&leader_tracker);
        let fee_oracle_shred = Arc::clone(&fee_oracle);
        let mut dec_s_rx = shutdown_rx.clone();
        let dec_rt_enabled = config.rt.enabled;
        let dec_net_cpu = config.rt.decode_cpu.unwrap_or(config.rt.network_cpu);
        let dec_prio = config.rt.brain_priority.saturating_sub(10).clamp(1, 99);
        let dec_prefault = config.rt.prefault_stack_bytes;
        let mut dec_builder = std::thread::Builder::new().name("fra-shred-dec".to_string());
        if dec_rt_enabled && dec_prefault > 0 {
            let clamped = dec_prefault.min(arb_rt::MAX_PREFAULT_STACK_BYTES);
            dec_builder =
                dec_builder.stack_size(clamped.saturating_add(arb_rt::STACK_HEADROOM_BYTES));
        }
        shred_dec_thread = Some(
            dec_builder
                .spawn(move || {
                    if dec_rt_enabled {
                        let _ = arb_rt::pin_thread_to_cpu(dec_net_cpu);
                        if dec_prefault > 0 {
                            arb_rt::prefault_stack(dec_prefault);
                        }
                        let _ = arb_rt::set_sched_fifo(dec_prio);
                        info!(
                            "[RT] Dedicated OS thread fra-shred-dec active on CPU {} (SCHED_FIFO {})",
                            dec_net_cpu, dec_prio
                        );
                    }
                    let Ok(dec_rt) = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                    else {
                        error!("[RT] Failed to build fra-shred-dec local event loop");
                        return;
                    };
                    dec_rt.block_on(async move {
            let mut bad_batches = 0u64;
            loop {
                tokio::select! {
                    biased;
                    _ = dec_s_rx.changed() => {
                        if *dec_s_rx.borrow() { break; }
                    }
                    maybe_batch = shred_batch_rx.recv() => {
                        let Some(batch) = maybe_batch else { break; };
                        observe_slot_first_seen(batch.slot);
                        leader_tracker_shred.observe_slot(batch.slot);
                        let watch_ro = watch_shred.read();
                        if watch_ro.is_empty() {
                            continue;
                        }
                        let snap = uni_shred.load();
                        let mut handle_shred_tx = |tx_slice: arb_network::shred_entries::ShredTxSlice<'_>| {
                            let touches_static_watched = tx_slice.touches_any(|k| watch_ro.contains(k));
                            let v0_alts = extract_v0_alt_table_keys(tx_slice.raw_tx);
                            let mut matched_client_alts: Vec<Arc<AddressLookupTableAccount>> =
                                Vec::new();
                            let mut has_known_client_alt = false;
                            let mut client_alt_misses = 0u64;
                            if !v0_alts.is_empty() {
                                let calt_ro = calt_shred.read();
                                let mut hits = 0u64;
                                for tbl_pk in &v0_alts {
                                    if let Some(acc) = calt_ro.get(tbl_pk) {
                                        hits += 1;
                                        has_known_client_alt = true;
                                        if v0_tx_needs_alt_extension_refresh(
                                            tx_slice.raw_tx,
                                            tbl_pk,
                                            acc.addresses.len(),
                                        ) {
                                            let _ = calt_refresh_shred.try_send(*tbl_pk);
                                        }
                                        matched_client_alts.push(acc.clone());
                                    } else {
                                        client_alt_misses += 1;
                                        let _ = calt_req_shred.try_send(*tbl_pk);
                                    }
                                }
                                if !has_known_client_alt && !touches_static_watched {
                                    matched_client_alts.clear();
                                }
                                if hits > 0 {
                                    client_alt_hits_shred.fetch_add(hits, Ordering::Relaxed);
                                }
                                if client_alt_misses > 0 {
                                    client_alt_misses_shred.fetch_add(client_alt_misses, Ordering::Relaxed);
                                }
                            }
                            if !touches_static_watched && matched_client_alts.is_empty() {
                                return;
                            }
                            let mut writable_watched: Vec<[u8; 32]> = Vec::with_capacity(6);
                            let mut touched_pool_ids = [0u16; 16];
                            let mut touched_pool_len = 0usize;
                            if touches_static_watched {
                                tx_slice.for_each_writable_key(|k| {
                                    if watch_ro.contains(&k) {
                                        writable_watched.push(k);
                                    }
                                });
                            }
                            for chunk in tx_slice.keys_bytes.chunks_exact(32) {
                                let mut k = [0u8; 32];
                                k.copy_from_slice(chunk);
                                if let Some(&pid) =
                                    snap.pool_index_by_pk.get(&Pubkey::new_from_array(k))
                                {
                                    if touched_pool_len < touched_pool_ids.len()
                                        && !touched_pool_ids[..touched_pool_len].contains(&pid)
                                    {
                                        touched_pool_ids[touched_pool_len] = pid;
                                        touched_pool_len += 1;
                                    }
                                }
                            }
                            let touches_static_pool_pk = touched_pool_len > 0;
                            let mut touches_alt_pool = false;
                            let mut touches_retail_router_alt = false;
                            let mut touches_mev_noise_alt = false;
                            if !matched_client_alts.is_empty() {
                                for_each_v0_alt_resolved_key_arc(
                                    tx_slice.raw_tx,
                                    &matched_client_alts,
                                    |k, is_writable| {
                                        if is_writable
                                            && watch_ro.contains(&k)
                                            && !writable_watched.contains(&k)
                                        {
                                            writable_watched.push(k);
                                        }
                                        if let Some(&pid) = snap
                                            .pool_index_by_pk
                                            .get(&Pubkey::new_from_array(k))
                                        {
                                            touches_alt_pool = true;
                                            if touched_pool_len < touched_pool_ids.len()
                                                && !touched_pool_ids[..touched_pool_len]
                                                    .contains(&pid)
                                            {
                                                touched_pool_ids[touched_pool_len] = pid;
                                                touched_pool_len += 1;
                                            }
                                        }
                                        if retail_router_progs.contains(&k) {
                                            touches_retail_router_alt = true;
                                        }
                                        if mev_noise_progs.contains(&k) {
                                            touches_mev_noise_alt = true;
                                        }
                                    },
                                );
                            }
                            if touches_alt_pool {
                                shred_v0_pool_hits_shred.fetch_add(1, Ordering::Relaxed);
                            }
                            if touches_static_watched || !writable_watched.is_empty() || touches_alt_pool {
                                watched_txs_shred.fetch_add(1, Ordering::Relaxed);
                                if touched_pool_len > 0 {
                                    if let Some((_fee_l, micro_per_cu)) =
                                        extract_tx_priority_fee_and_micro_per_cu(tx_slice.raw_tx)
                                    {
                                        if let Some(mut fo) = fee_oracle_shred.try_write() {
                                            fo.sync_epoch(snap.epoch_id);
                                            fo.record_sample_for_pools(
                                                batch.slot,
                                                &touched_pool_ids[..touched_pool_len],
                                                micro_per_cu,
                                            );
                                        }
                                    }
                                }
                            }
                            let touches_retail_router = touches_retail_router_alt
                                || tx_slice.touches_any(|k| retail_router_progs.contains(k));
                            let touches_mev_noise = touches_mev_noise_alt
                                || tx_slice.touches_any(|k| mev_noise_progs.contains(k));
                            let touches_static_pool = touches_static_watched
                                && !writable_watched.is_empty()
                                && touches_static_pool_pk
                                && (touches_retail_router
                                    || tx_slice.touches_any(|k| enabled_dex_progs.contains(k)));
                            let touches_any_dex_prog = (!enabled_dex_progs.is_empty()
                                && (tx_slice.touches_any(|k| enabled_dex_progs.contains(k))
                                    || touches_alt_pool))
                                || touches_retail_router;
                            let touches_any_pool = touches_static_pool
                                || (touches_alt_pool && touches_any_dex_prog);
                            let pre_decoded = if touches_any_pool
                                || touches_retail_router
                                || !matched_client_alts.is_empty()
                            {
                                let st_try = store_shred.try_read();
                                decode_client_swaps_option_b_with_arc_alts_and_store(
                                    tx_slice.raw_tx,
                                    &snap,
                                    &wsol_mint,
                                    &usdc_mint,
                                    &matched_client_alts,
                                    st_try.as_deref(),
                                )
                            } else {
                                None
                            };
                            if let Some(ref batch_dec) = pre_decoded {
                                for dec in &batch_dec.legs {
                                    if let Some(meta) = snap.pools.get(usize::from(dec.pool_id)) {
                                        let p_bytes = meta.pool_pk.to_bytes();
                                        if !writable_watched.contains(&p_bytes) {
                                            writable_watched.push(p_bytes);
                                        }
                                        if let Some(va) = meta.vault_a {
                                            let b = va.to_bytes();
                                            if !writable_watched.contains(&b) {
                                                writable_watched.push(b);
                                            }
                                        }
                                        if let Some(vb) = meta.vault_b {
                                            let b = vb.to_bytes();
                                            if !writable_watched.contains(&b) {
                                                writable_watched.push(b);
                                            }
                                        }
                                    }
                                }
                            } else if writable_watched.is_empty() {
                                return;
                            }
                            let tx_sig_full: Option<[u8; 64]> = extract_first_tx_sig(tx_slice.raw_tx);
                            let tx_sig8: Option<u64> = tx_sig_full
                                .and_then(|s| s[..8].try_into().ok())
                                .map(u64::from_le_bytes);
                            let has_unresolved_w_alt = client_alt_misses > 0
                                && v0_tx_has_unresolved_writable_alt_arc(
                                    tx_slice.raw_tx,
                                    &matched_client_alts,
                                );
                            let should_mark_undecoded_dirty = pre_decoded.is_none()
                                && touches_any_dex_prog
                                && !touches_mev_noise
                                && (writable_watched.len() >= 2
                                    || (has_unresolved_w_alt && !writable_watched.is_empty()));
                            let decode_source = pre_decoded.as_ref().map(|b| b.source);
                            if let Some(decoded_batch) = pre_decoded {
                                touches_pool_shred.fetch_add(1, Ordering::Relaxed);
                                match preblock_tx_cl.try_send(PreBlockShredEvent::DecodedSwap {
                                    slot: batch.slot,
                                    universe_epoch_id: snap.epoch_id,
                                    tx_sig8,
                                    tx_sig_full,
                                    decoded_batch,
                                    writable_watched,
                                    decode_source,
                                    fec_set_index: batch.fec_set_index,
                                    max_shred_index: batch.max_shred_index,
                                    reference_tick: batch.reference_tick,
                                    last_in_slot: batch.last_in_slot,
                                }) {
                                    Ok(()) => {
                                        shred_q_shred.fetch_add(1, Ordering::AcqRel);
                                    }
                                    Err(try_err) => {
                                        shred_ch_drop_shred.fetch_add(1, Ordering::Relaxed);
                                        if let PreBlockShredEvent::DecodedSwap {
                                            writable_watched,
                                            tx_sig8,
                                            slot,
                                            ..
                                        } = try_err.into_inner()
                                        {
                                            for k in writable_watched {
                                                dirty_shred.mark_write_locked_with_sig(
                                                    &k, slot, tx_sig8,
                                                );
                                            }
                                        }
                                    }
                                }
                            } else if should_mark_undecoded_dirty {
                                match preblock_tx_cl.try_send(PreBlockShredEvent::UndecodedDirty {
                                    slot: batch.slot,
                                    tx_sig8,
                                    writable_watched,
                                }) {
                                    Ok(()) => {}
                                    Err(try_err) => {
                                        // Fail-closed backpressure: never silently drop dirty state!
                                        shred_ch_drop_shred.fetch_add(1, Ordering::Relaxed);
                                        if let PreBlockShredEvent::UndecodedDirty {
                                            writable_watched,
                                            tx_sig8,
                                            slot,
                                        } = try_err.into_inner()
                                        {
                                            for k in writable_watched {
                                                dirty_shred.mark_write_locked_with_sig(
                                                    &k, slot, tx_sig8,
                                                );
                                            }
                                        }
                                    }
                                }
                            }
                        };
                        let walk_res: std::result::Result<(), &'static str> =
                            if let Some(ref idxs) = batch.tx_index {
                                let mut ok = true;
                                for idx in idxs {
                                    if let Some(sl) =
                                        arb_network::shred_entries::ShredTxSlice::from_index(
                                            &batch.entries,
                                            idx,
                                        )
                                    {
                                        handle_shred_tx(sl);
                                    } else {
                                        ok = false;
                                        break;
                                    }
                                }
                                if ok {
                                    Ok(())
                                } else {
                                    for_each_shred_tx(&batch.entries, &mut handle_shred_tx)
                                        .map(|_| ())
                                }
                            } else {
                                for_each_shred_tx(&batch.entries, &mut handle_shred_tx).map(|_| ())
                            };
                        if walk_res.is_err() {
                            bad_batches = bad_batches.saturating_add(1);
                            shred_bad_batches_shred.fetch_add(1, Ordering::Relaxed);
                            if bad_batches <= 5 || bad_batches % 100 == 0 {
                                warn!("[SHRED] Entry walk skipped malformed batch (slot={}, total_bad={})", batch.slot, bad_batches);
                            }
                        }
                    }
                }
            }
                    });
                })
                .context("spawn fra-shred-dec thread")?,
        );
    }
    drop(preblock_tx);

    // Start off-core Prometheus /metrics HTTP server when enabled in TOML (`[metrics]`).
    if config.metrics.enabled && !config.metrics.bind.trim().is_empty() {
        let metrics_bind = config.metrics.bind.trim().to_string();
        let s_rx = shutdown_rx.clone();
        bg_tasks.push(tokio::spawn(async move {
            if let Err(e) = arb_metrics::serve_with_shutdown(&metrics_bind, s_rx).await {
                warn!("[METRICS] Prometheus endpoint {} stopped: {}", metrics_bind, e);
            }
        }));
    }

    // Off-core 24/7 Treasury WSOL->SOL Rebalancer (#E8) + Zero-Balance ATA Reaper (#E2).
    if !dry_run {
        let rpc_hyg = Arc::clone(&rpc_client);
        let rpc_hyg_read = fallback_rpc_client
            .as_ref()
            .map(Arc::clone)
            .unwrap_or_else(|| Arc::clone(&rpc_client));
        let payer_hyg = Arc::clone(&payer);
        let wal_hyg = Arc::clone(&wallet_lamports);
        let wal_slot_hyg = Arc::clone(&wallet_lamports_slot);
        let own_wsol_hyg = Arc::clone(&own_wsol_balance_raw);
        let payer_wsol_ata_hyg = payer_wsol_ata;
        let own_wsol_enabled_hyg = config.execution.own_wsol_enabled;
        let boot_own_wsol_hyg = init_own_wsol_raw;
        let min_hub_bal_lamports_hyg =
            (config.risk.min_hub_balance_sol.max(0.0) * 1_000_000_000.0).round() as u64;
        let atas_hyg = Arc::clone(&known_open_atas);
        let preboot_atas_hyg = Arc::clone(&preboot_open_atas);
        let store_hyg = Arc::clone(&exact_store);
        let session_rec_cred_hyg = Arc::clone(&session_recoverable_credits_lamports);
        let preboot_rec_rent_hyg = Arc::clone(&preboot_reclaimed_rent_lamports);
        let session_pnl_hyg = Arc::clone(&session_realized_pnl_lamports);
        let mut s_rx_hyg = shutdown_rx.clone();
        let min_native_sol_hyg = config.risk.min_hub_balance_sol.max(0.05);
        let target_native_sol_hyg = (min_native_sol_hyg * 2.0).max(0.10);
        let protected_hub_mints = [wsol_mint, usdc_mint];
        bg_tasks.push(tokio::spawn(async move {
            let mut ticker = tokio::time::interval(Duration::from_secs(120));
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tokio::select! {
                    _ = s_rx_hyg.changed() => {
                        if *s_rx_hyg.borrow() { break; }
                    }
                    _ = ticker.tick() => {
                        match arb_executor::confirmation::real::reclaim_dust_intermediate_atas_excluding_mints_with_read_rpc(
                            &rpc_hyg,
                            &rpc_hyg_read,
                            &payer_hyg,
                            &protected_hub_mints,
                            1_000,
                        ).await {
                            Ok(rep) if !rep.closed_atas.is_empty() => {
                                let closed = rep.closed_atas.len();
                                let reclaimed = rep.lamports_reclaimed;
                                let tx_fee = (rep.tx_count as u64).saturating_mul(5_000);
                                apply_reclaimed_ata_hygiene(
                                    &rep.closed_atas,
                                    tx_fee,
                                    &atas_hyg,
                                    &preboot_atas_hyg,
                                    Some(&store_hyg),
                                    &session_rec_cred_hyg,
                                    &preboot_rec_rent_hyg,
                                    &session_pnl_hyg,
                                );
                                if let Ok(fresh_bal) = rpc_hyg.get_balance(&payer_hyg.pubkey()).await {
                                    let slot_w = store_hyg.read().watermark_slot();
                                    update_native_wal_monotonic(&wal_hyg, &wal_slot_hyg, slot_w, fresh_bal);
                                }
                                if let Some(ref err) = rep.partial_err {
                                    debug!(closed, reclaimed, err = %err, "[HYGIENE #E2] Partial dust ATA reclaim landed before RPC error");
                                } else {
                                    info!(closed, reclaimed, "[HYGIENE #E2] Reclaimed zero/dust intermediate ATAs");
                                }
                            }
                            Ok(_) => {}
                            Err(e) => debug!("[HYGIENE #E2] ATA reaper skipped: {}", e),
                        }
                        let cur_native_for_e8 = wal_hyg.load(Ordering::Acquire);
                        let e8_wsol_reserve = compute_e8_wsol_reserve_lamports(
                            own_wsol_enabled_hyg,
                            boot_own_wsol_hyg,
                            cur_native_for_e8,
                            min_hub_bal_lamports_hyg,
                        );
                        match arb_executor::confirmation::real::maybe_rebalance_wsol_to_native_ephemeral_detailed_with_read_rpc(
                            &rpc_hyg,
                            &rpc_hyg_read,
                            &payer_hyg,
                            min_native_sol_hyg,
                            target_native_sol_hyg,
                            e8_wsol_reserve,
                        ).await {
                            Ok(Some(rep)) => {
                                own_wsol_hyg.fetch_min(rep.post_wsol_lamports, Ordering::AcqRel);
                                session_pnl_hyg.fetch_sub(
                                    arb_b2b_engine::exact_int_solver::BASE_SIGNATURE_FEE_LAMPORTS as i64,
                                    Ordering::Relaxed,
                                );
                                if let Ok(wsol_acc) = rpc_hyg.get_account(&payer_wsol_ata_hyg).await {
                                    if wsol_acc.data.len() >= 72 {
                                        if let Ok(arr) = <[u8; 8]>::try_from(&wsol_acc.data[64..72]) {
                                            let onchain_wsol = u64::from_le_bytes(arr);
                                            if onchain_wsol <= rep.post_wsol_lamports {
                                                own_wsol_hyg.fetch_min(onchain_wsol, Ordering::AcqRel);
                                                let slot_w = store_hyg.read().watermark_slot();
                                                store_hyg.write().upsert(
                                                    payer_wsol_ata_hyg.to_bytes(),
                                                    slot_w,
                                                    &wsol_acc.data,
                                                );
                                            }
                                        }
                                    }
                                }
                                if let Ok(fresh_bal) = rpc_hyg.get_balance(&payer_hyg.pubkey()).await {
                                    let slot_w = store_hyg.read().watermark_slot();
                                    update_native_wal_monotonic(&wal_hyg, &wal_slot_hyg, slot_w, fresh_bal);
                                }
                                info!(
                                    sig = %rep.signature,
                                    unwrapped_lamports = rep.unwrapped_lamports,
                                    post_wsol_lamports = rep.post_wsol_lamports,
                                    e8_wsol_reserve,
                                    "[HYGIENE #E8] Ephemeral WSOL -> Native SOL rebalance landed"
                                );
                            }
                            Ok(None) => {}
                            Err(e) => debug!("[HYGIENE #E8] WSOL->SOL rebalance skipped: {}", e),
                        }
                    }
                }
            }
        }));
    }
    {
        let uni_cur = Arc::clone(&shared_universe);
        let store_cur = Arc::clone(&exact_store);
        let tel_cur = telemetry.clone();
        let alt_miss_cur = alt_miss_tx.clone();
        let freq_cur = Arc::clone(&cand_freq);
        let kamino_cur = kamino_reserves.clone();
        let alt_cur = Arc::clone(&warm_alt_cache);
        let rep_watch_tx = replace_watch_tx.clone();
        let cur_prom_cnt = Arc::clone(&curated_promotable);
        let cur_tot_cnt = Arc::clone(&curated_total);
        let bin_watch_cur = Arc::clone(&bin_watch_arc);
        let full_bin_scope_cur = Arc::clone(&full_bin_scope_arc);
        let pinax_url = config.b2b.pinax_endpoint.clone();
        let pinax_jwt = config.b2b.resolve_pinax_jwt();
        let rpc_for_cur = rpc_url.clone();
        let fb_rpc_for_cur = fallback_rpc_url.clone();
        let rpc_hydr = Arc::clone(&rpc_client);
        let fb_rpc_hydr = fallback_rpc_client.clone();
        let http_hydr = curator_http_client.clone();
        let max_pools = config.b2b.max_curated_pools;
        let min_pool_liq_usd = config.scanner.min_pool_liquidity_usd;
        let refresh_secs = config.b2b.curator_refresh_secs.max(30);
        let freeze_after_warmup = config.b2b.freeze_after_warmup;
        let dexes_cur = enabled_dexes.clone();
        let static_watch_keys: Vec<String> = boot_static_keys.iter().cloned().collect();
        let geyser_live_cur = Arc::clone(&geyser_live_pools);
        let mut s_rx = shutdown_rx.clone();

        bg_tasks.push(tokio::spawn(async move {
            let min_tvl_usd = if min_pool_liq_usd.is_finite() && min_pool_liq_usd > 0.0 {
                min_pool_liq_usd
            } else {
                400.0
            };
            let filter_cfg = CuratorFilterConfig {
                min_tvl_usd,
                max_tvl_usd: 500_000_000.0,
                min_quote_reserve_usd: 200.0,
                min_concentrated_active_band_2pct_usd: 150.0,
                min_volume_24h_usd: 0.0,
                min_volume_1h_usd: 0.0,
                min_swaps_30m: 0,
                min_distinct_signers_1h: 1,
                min_max_single_swap_usd_1h: 0.0,
                max_base_fee_ppm: 25_000,
                max_dlmm_avg_total_fee_ppm_1h: 50_000,
                max_curated_pools: max_pools.clamp(2, 32_768),
                max_pools_per_mint: 16,
                prewarm_array_radius: array_radius.max(6),
                counterparty_pool_mode: true,
                enabled_dexes: dexes_cur.clone(),
                ..Default::default()
            };
            let mut curator = GraphCurator::new(filter_cfg, wsol_mint, usdc_mint);

            let Ok(pinax_src) = PinaxTokenApiSource::new(pinax_url, pinax_jwt) else {
                error!("[CURATOR] Failed to initialize PinaxTokenApiSource");
                return;
            };
            let pinax_arc = Arc::new(
                pinax_src
                    .with_rpc_url(rpc_for_cur.clone())
                    .with_fallback_rpc_url(fb_rpc_for_cur.clone())
                    .with_enabled_dexes(dexes_cur)
                    .with_max_candidates(max_pools)
                    .with_geyser_live_pools(Arc::clone(&geyser_live_cur)),
            );
            let sources: Vec<Arc<dyn PoolDiscoverySource>> =
                vec![Arc::clone(&pinax_arc) as Arc<dyn PoolDiscoverySource>];

            let mut ticker = tokio::time::interval(Duration::from_secs(refresh_secs));
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            let mut fast_boot_followup_at: Option<tokio::time::Instant> = None;
            loop {
                tokio::select! {
                    _ = s_rx.changed() => {
                        if *s_rx.borrow() { break; }
                        continue;
                    }
                    _ = async {
                        if let Some(dl) = fast_boot_followup_at {
                            tokio::time::sleep_until(dl).await;
                        }
                    }, if fast_boot_followup_at.is_some() => {
                        fast_boot_followup_at = None;
                    }
                    _ = ticker.tick() => {}
                }
                {
                        let mut cur_slot = store_cur.read().max_slot();
                        if cur_slot == 0 {
                            cur_slot = rpc_hydr
                                .get_slot_with_commitment(CommitmentConfig::confirmed())
                                .await
                                .unwrap_or(0);
                            if cur_slot == 0 {
                                if let Some(ref fb) = fb_rpc_hydr {
                                    cur_slot = fb
                                        .get_slot_with_commitment(CommitmentConfig::confirmed())
                                        .await
                                        .unwrap_or(0);
                                }
                            }
                        }
                        let staged_uni = new_shared_pool_universe();
                        match curator.curate_from_sources(&sources, cur_slot, None, &staged_uni).await {
                            Ok(rep) => {
                                let staged_snap = staged_uni.load();
                                let mut sub_keys = staged_snap.all_subscribed_account_pubkeys();
                                for gk in &static_watch_keys {
                                    if let Ok(pk) = Pubkey::from_str(gk) {
                                        if !sub_keys.contains(&pk) {
                                            sub_keys.push(pk);
                                        }
                                    }
                                }
                                let prefetched = pinax_arc.drain_prefetched_accounts();
                                let mut prefetched_reused = 0usize;
                                {
                                    let active_pre_track: HashSet<[u8; 32]> =
                                        sub_keys.iter().map(|pk| pk.to_bytes()).collect();
                                    for chunk in sub_keys.chunks(256) {
                                        {
                                            let mut st = store_cur.write();
                                            for pk in chunk {
                                                st.track(pk.to_bytes());
                                            }
                                        }
                                        tokio::task::yield_now().await;
                                    }
                                    for chunk in prefetched.chunks(256) {
                                        {
                                            let mut st = store_cur.write();
                                            for (pk_str, owner_str, raw, rpc_slot, lamports) in chunk {
                                                if let Ok(pk) = Pubkey::from_str(pk_str) {
                                                    let kb = pk.to_bytes();
                                                    if active_pre_track.contains(&kb) {
                                                        if let Ok(owner_pk) = Pubkey::from_str(owner_str) {
                                                            st.upsert_from_rpc_with_meta(
                                                                kb,
                                                                *rpc_slot,
                                                                owner_pk.to_bytes(),
                                                                *lamports,
                                                                raw,
                                                            );
                                                        } else {
                                                            st.upsert_from_rpc(kb, *rpc_slot, raw);
                                                        }
                                                        prefetched_reused += 1;
                                                    }
                                                }
                                            }
                                        }
                                        tokio::task::yield_now().await;
                                    }
                                }
                                {
                                    let pre_extra_len = sub_keys.len();
                                    {
                                        let st_ro = store_cur.read();
                                        extend_universe_svm_extra_keys(&staged_snap, &st_ro, &mut sub_keys);
                                        if pumpswap_enabled {
                                            for pk in derive_pumpswap_fee_accounts(
                                                Some(&staged_snap),
                                                &st_ro,
                                                &payer_pk,
                                                &wsol_mint,
                                                &usdc_mint,
                                            ) {
                                                if !sub_keys.contains(&pk) {
                                                    sub_keys.push(pk);
                                                }
                                            }
                                        }
                                    }
                                    if sub_keys.len() > pre_extra_len {
                                        for chunk in sub_keys[pre_extra_len..].chunks(256) {
                                            {
                                                let mut st = store_cur.write();
                                                for pk in chunk {
                                                    st.track(pk.to_bytes());
                                                }
                                            }
                                            tokio::task::yield_now().await;
                                        }
                                    }
                                }
                                // Atomic `GraphCurator` epoch transition (`#E3`):
                                // 1) track & hydrate all staged accounts BEFORE touching existing `AccountStore` keys,
                                // 2) publish new `bin_watch_arc` and `PoolUniverse`,
                                // 3) wait 5ms so any in-flight `< 2.3ms` `fra-brain-rt` solve on the old snapshot finishes,
                                // 4) ONLY THEN prune stale tracked accounts and replace the Geyser watch list!
                                let (mut hydrated, mut absent) = hydrate_missing_accounts_into_store(
                                    &http_hydr,
                                    &rpc_for_cur,
                                    fb_rpc_for_cur.as_deref(),
                                    &store_cur,
                                    &sub_keys,
                                    Some(&staged_snap),
                                )
                                .await;
                                // Discover any remaining CPMM/CLMM observation & DLMM oracle accounts from newly hydrated pools.
                                let prev_len = sub_keys.len();
                                {
                                    let st_ro = store_cur.read();
                                    extend_universe_svm_extra_keys(&staged_snap, &st_ro, &mut sub_keys);
                                }
                                if sub_keys.len() > prev_len {
                                    let newly_discovered: Vec<Pubkey> = sub_keys[prev_len..].to_vec();
                                    for chunk in newly_discovered.chunks(256) {
                                        {
                                            let mut st = store_cur.write();
                                            let mut f_dyn = full_bin_scope_cur.write();
                                            for pk in chunk {
                                                let kb = pk.to_bytes();
                                                st.track(kb);
                                                f_dyn.insert(kb);
                                            }
                                        }
                                        tokio::task::yield_now().await;
                                    }
                                    let (h2, a2) = hydrate_missing_accounts_into_store(
                                        &http_hydr,
                                        &rpc_for_cur,
                                        fb_rpc_for_cur.as_deref(),
                                        &store_cur,
                                        &newly_discovered,
                                        Some(&staged_snap),
                                    )
                                    .await;
                                    hydrated += h2;
                                    absent += a2;
                                }
                                let active_bytes: HashSet<[u8; 32]> =
                                    sub_keys.iter().map(|pk| pk.to_bytes()).collect();
                                let promotable_cnt = {
                                    let st = store_cur.read();
                                    sub_keys
                                        .iter()
                                        .filter(|pk| st.is_hydrated_and_promotable(&pk.to_bytes()))
                                        .count()
                                };
                                cur_prom_cnt.store(promotable_cnt as u64, Ordering::Relaxed);
                                cur_tot_cnt.store(sub_keys.len() as u64, Ordering::Relaxed);
                                *bin_watch_cur.write() =
                                    build_strict_pool_and_vault_watch_set(&staged_snap);
                                uni_cur.store(Arc::clone(&staged_snap));
                                {
                                    // Proactively queue top uncached shared/pool/auxiliary/TickArray keys for ALT warming.
                                    let warm_set: FxHashSet<String> = alt_cur
                                        .load()
                                        .tables
                                        .iter()
                                        .flat_map(|t| t.entries.iter().map(|(a, _)| a.clone()))
                                        .collect();
                                    let candidates = {
                                        let st_ro = store_cur.read();
                                        collect_prioritized_alt_keys(
                                            &staged_snap,
                                            &kamino_cur,
                                            &wsol_mint,
                                            &usdc_mint,
                                            &payer_pk,
                                            Some(&st_ro),
                                            Some(&freq_cur),
                                            ALT_MAX_ADDRESSES,
                                        )
                                    };
                                    let uncached: Vec<Pubkey> = candidates
                                        .into_iter()
                                        .filter(|pk| !warm_set.contains(&pk.to_string()))
                                        .collect();
                                    if !uncached.is_empty() {
                                        let _ = alt_miss_cur.try_send(uncached);
                                    }
                                }
                                tokio::time::sleep(Duration::from_millis(5)).await;
                                {
                                    store_cur.write().retain_tracked(&active_bytes);
                                    *full_bin_scope_cur.write() =
                                        active_bytes.iter().copied().collect();
                                }
                                if let Ok(mut gl) = geyser_live_cur.write() {
                                    if gl.len() > 32_768 {
                                        gl.retain(|pk, _| {
                                            staged_snap.pool_index_by_pk.contains_key(pk)
                                        });
                                        if gl.len() > 32_768 {
                                            gl.clear();
                                        }
                                    }
                                }
                                let replace_list: Vec<String> =
                                    sub_keys.iter().map(ToString::to_string).collect();
                                let _ = rep_watch_tx.send(replace_list).await;
                                let _ = GraphCurator::export_universe_snapshot_json(
                                    &staged_snap,
                                    Path::new("logs/b2b_universe_snapshot.json"),
                                );
                                let alt_snap = alt_cur.load();
                                let warm_tables = alt_snap
                                    .tables
                                    .iter()
                                    .filter(|t| t.warm_prefix_len(cur_slot) > 0)
                                    .count() as u32;
                                let warming_tables =
                                    (alt_snap.tables.len() as u32).saturating_sub(warm_tables);
                                tel_cur.try_record(TelemetryEvent::UniverseCurated {
                                    epoch_id: rep.epoch_id,
                                    slot: cur_slot,
                                    watched_pools: rep.curated_pools as u32,
                                    warm_alts: warm_tables,
                                    warming_alts: warming_tables,
                                });
                                let (
                                    mut v4_cnt,
                                    mut cpmm_cnt,
                                    mut clmm_cnt,
                                    mut orca_cnt,
                                    mut dlmm_cnt,
                                    mut ps_cnt,
                                ) = (0usize, 0usize, 0usize, 0usize, 0usize, 0usize);
                                for p in &staged_snap.pools {
                                    match p.dex {
                                        ExecutableDex::RaydiumV4 => v4_cnt += 1,
                                        ExecutableDex::RaydiumCpmm => cpmm_cnt += 1,
                                        ExecutableDex::RaydiumClmm => clmm_cnt += 1,
                                        ExecutableDex::OrcaWhirlpool => orca_cnt += 1,
                                        ExecutableDex::MeteoraDlmm => dlmm_cnt += 1,
                                        ExecutableDex::PumpSwap => ps_cnt += 1,
                                        _ => {}
                                    }
                                }
                                let geyser_disc_cnt =
                                    geyser_live_cur.read().map(|g| g.len()).unwrap_or(0);
                                info!(
                                    "[CURATOR] Epoch {} | Raw={} | Pools={} (v4={}, cpmm={}, clmm={}, orca={}, dlmm={}, ps={}) | GeyserDiscovered={} | Mints={} | PrewarmedArrays={} | PrefetchReused={} | RpcHydrated={} | Absent={} | Promotable={}/{} | Rej(tvl={}, quote={}, band={}, vel={}, org={}, fee={}, toxic={} [t22_shield={}, one_way={}, no_two_way={}], single={})",
                                    rep.epoch_id,
                                    rep.total_raw_pools,
                                    rep.curated_pools,
                                    v4_cnt,
                                    cpmm_cnt,
                                    clmm_cnt,
                                    orca_cnt,
                                    dlmm_cnt,
                                    ps_cnt,
                                    geyser_disc_cnt,
                                    rep.curated_mints,
                                    rep.prewarmed_alt_arrays,
                                    prefetched_reused,
                                    hydrated,
                                    absent,
                                    promotable_cnt,
                                    sub_keys.len(),
                                    rep.rejected_tvl,
                                    rep.rejected_quote_reserve,
                                    rep.rejected_active_band_depth,
                                    rep.rejected_velocity,
                                    rep.rejected_organic_quality,
                                    rep.rejected_fee_ceiling,
                                    rep.rejected_toxic_or_honeypot,
                                    rep.rejected_t22_shield,
                                    rep.rejected_honeypot_one_way,
                                    rep.rejected_no_two_way,
                                    rep.rejected_single_pool_topology,
                                );
                                if rep.epoch_id == 1 {
                                    fast_boot_followup_at = Some(
                                        tokio::time::Instant::now() + Duration::from_secs(25),
                                    );
                                    info!(
                                        "[CURATOR] Scheduled fast-boot follow-up Epoch 2 in +25s for full Stage-1C mint expansion"
                                    );
                                } else if freeze_after_warmup && rep.epoch_id >= 2 {
                                    info!(
                                        epoch = rep.epoch_id,
                                        pools = rep.curated_pools,
                                        mints = rep.curated_mints,
                                        "[CURATOR] freeze_after_warmup=true — freezing PoolUniverse & Geyser subscription after Epoch 2 warm-up"
                                    );
                                    break;
                                } else {
                                    ticker.reset();
                                }
                            }
                            Err(e) => {
                                warn!(
                                    "[CURATOR] Curation cycle skipped: {}",
                                    arb_config::redact_url(&e.to_string())
                                );
                            }
                        }
                    }
            }
        }));
    }

    // 5. Outbound OFA Dual-Mode Transport + Geyser `AccountStore` Differential Consumer
    let ofa_pair = build_ofa_transport(&config.b2b.ofa, payer_pk, dry_run)?;
    let ofa_mode_lower = config.b2b.ofa.broadcast_mode.trim().to_ascii_lowercase();
    if !dry_run
        && config.b2b.ofa.enabled
        && config.b2b.ofa.is_kolibrio()
        && !config.b2b.ofa.backrun_only
        && matches!(ofa_mode_lower.as_str(), "jito" | "tips_rebate")
        && jito_tip_pubkeys.is_empty()
    {
        bail!(
            "b2b.ofa.broadcast_mode='{}' requires non-empty network.jito_tip_accounts",
            config.b2b.ofa.broadcast_mode
        );
    }
    let solver_cfg = build_solver_config_int(&config);
    let relay_tipping_active = solver_cfg.relay_tip_min_protocol_lamports > 0;
    let jitodontfront_enabled = config.execution.jitodontfront_enabled;
    let effective_rate_limit_ms = config.execution.bundle_rate_limit_ms.max(25);
    let jito_floor_ms = if jito_auth_uuid_from_env().is_some() {
        150
    } else {
        1_050
    };
    let jito_min_interval_ms = config.execution.jito_bundle_min_interval_ms.max(jito_floor_ms);
    let ofa_backrun_only = config.b2b.ofa.enabled && config.b2b.ofa.backrun_only;
    let jito_direct_enabled = !dry_run
        && !ofa_backrun_only
        && config.execution.jito_bundle_enabled
        && !jito_eu_endpoints.is_empty()
        && !jito_tip_pubkeys.is_empty()
        && jito_http_client.is_some();
    let has_revert_protected_relay = (config.b2b.ofa.enabled
        && config.b2b.ofa.is_kolibrio()
        && (config.b2b.ofa.backrun_only
            || matches!(
                ofa_mode_lower.as_str(),
                "jito" | "tips_rebate" | "subsidy" | "backrun_only"
            )))
        || (!ofa_backrun_only
            && config.execution.jito_bundle_enabled
            && !jito_url.is_empty()
            && !jito_tip_pubkeys.is_empty());
    let simulate_before_send =
        if !dry_run && !config.execution.simulate_before_send && !has_revert_protected_relay {
            warn!(
                "[SIM-GATE SAFETY] simulate_before_send=false overridden to TRUE because no revert-protected relay (Jito / Kolibrio jito|tips_rebate|subsidy|backrun_only) is armed"
            );
            true
        } else {
            config.execution.simulate_before_send
        };
    const MAX_CONCURRENT_HTTP_SUBMITS: usize = 12;
    const MAX_CONCURRENT_GEYSER_PRESIMS: usize = 8;
    const GEYSER_BR_PRIORITY_YIELD_MS: u64 = 0;
    const GEYSER_BR_MAX_PRESIM_US: u64 = 3_500;
    let br_http_interval_ms = config.blockrazor.min_send_interval_ms();
    let mut br_client_opt: Option<BlockrazorClient> = None;
    let mut br_tip_pubkeys: Vec<Pubkey> = Vec::new();
    if !dry_run && config.blockrazor.enabled {
        let br_http = reqwest::Client::builder()
            .tcp_nodelay(true)
            .pool_idle_timeout(Duration::from_secs(90))
            .timeout(Duration::from_millis(800))
            .build()
            .context("failed to build BlockRazor HTTP client")?;
        let br = BlockrazorClient::new(&br_http, &config.blockrazor)
            .context("invalid [blockrazor] configuration")?;
        match br.get_tip_accounts().await {
            Ok(tips) => {
                br_tip_pubkeys = tips
                    .iter()
                    .filter_map(|s| Pubkey::from_str(s).ok())
                    .collect();
                if br_tip_pubkeys.is_empty() {
                    warn!("[BLOCKRAZOR] Disabled: /getTipAccounts returned 0 valid pubkeys");
                } else {
                    info!(
                        mode = %config.blockrazor.mode,
                        endpoint = %arb_config::redact_url(&config.blockrazor.endpoint),
                        tip_accounts = br_tip_pubkeys.len(),
                        "[BLOCKRAZOR] Armed Frankfurt SWQoS channel"
                    );
                    let br_keep = br.clone();
                    let mut s_br = shutdown_rx.clone();
                    tokio::spawn(async move {
                        let mut tick = tokio::time::interval(Duration::from_secs(30));
                        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
                        loop {
                            tokio::select! {
                                biased;
                                _ = s_br.changed() => {
                                    if *s_br.borrow() { break; }
                                }
                                _ = tick.tick() => {
                                    if let Err(e) = br_keep.health().await {
                                        debug!(
                                            "[BLOCKRAZOR] Keep-alive /health ping failed: {}",
                                            arb_config::redact_url(&e.to_string())
                                        );
                                    }
                                }
                            }
                        }
                    });
                    br_client_opt = Some(br);
                }
            }
            Err(e) => {
                warn!(
                    "[BLOCKRAZOR] Disabled at boot (/getTipAccounts failed): {}",
                    arb_config::redact_url(&e.to_string())
                );
            }
        }
    }
    // Rail 3: ERPC SWQoS QUIC (autonomous persistent Frankfurt connection on `exec_rt`, ICMP probe on `io_rt`).
    let mut swqos_rail: Option<Arc<ErpcSwqosRail>> = None;
    if !dry_run && config.erpc_swqos.enabled {
        let sw_cfg_boot = config.erpc_swqos.clone();
        let probe_h = io_handle.clone();
        let conn_res = match exec_handle
            .spawn(async move {
                ErpcSwqosRail::connect_with_probe_handle(&sw_cfg_boot, Some(probe_h)).await
            })
            .await
        {
            Ok(r) => r,
            Err(e) => Err(format!("exec_rt join: {e}")),
        };
        match conn_res {
            Ok(rail) => {
                let conns = rail.connection_summaries();
                info!(
                    region = %config.erpc_swqos.region,
                    identity = %rail.identity_pubkey(),
                    connections = conns.len(),
                    max_rps = config.erpc_swqos.max_rps.min(arb_config::ERPC_SWQOS_MAX_RPS),
                    send_on_shred = config.erpc_swqos.send_on_shred,
                    tip_enabled = config.erpc_swqos.tip_enabled,
                    "[ERPC SWQOS] Armed autonomous persistent QUIC rail"
                );
                for (r, addr, hs, rtt) in conns {
                    info!(
                        region = %r,
                        endpoint = %addr,
                        handshake = ?hs,
                        rtt = ?rtt,
                        "[ERPC SWQOS] Active QUIC endpoint"
                    );
                }
                swqos_rail = Some(Arc::new(rail));
            }
            Err(e) => warn!("[ERPC SWQOS] Disabled at boot: {e}"),
        }
    }
    validate_live_outbound_rails(
        dry_run,
        ofa_pair.is_some(),
        jito_direct_enabled,
        br_client_opt.is_some(),
        swqos_rail.is_some(),
    )?;
    let swqos_interval_ms = swqos_rail
        .as_ref()
        .map(|_| swqos_interval_ms_from_cfg(&config.erpc_swqos));
    let swqos_on_shred = config.erpc_swqos.send_on_shred;
    let swqos_tip_enabled = config.erpc_swqos.tip_enabled;
    let swqos_min_tip_lamports = if swqos_tip_enabled {
        config
            .erpc_swqos
            .min_tip_lamports
            .max(arb_config::ERPC_SWQOS_MIN_TIP_LAMPORTS)
    } else {
        0
    };
    let swqos_tip_cursor = Arc::new(AtomicUsize::new(0));
    let br_min_interval_ms = br_http_interval_ms;
    let shred_br_interval_ms = br_http_interval_ms;
    let br_tip_pubkeys: Arc<Vec<Pubkey>> = Arc::new(br_tip_pubkeys);
    let br_tip_cursor = Arc::new(AtomicUsize::new(0));
    let last_br_dispatch_ms = Arc::new(AtomicU64::new(0));
    let geyser_br_dispatch_ms = Arc::clone(&last_br_dispatch_ms);
    let last_swqos_dispatch_ms = Arc::new(AtomicU64::new(0));
    let shred_br_priority_active = Arc::new(AtomicUsize::new(0));
    let shred_swqos_priority_active = Arc::new(AtomicUsize::new(0));
    let http_submits_inflight = Arc::new(AtomicUsize::new(0));
    let geyser_presim_inflight = Arc::new(AtomicUsize::new(0));
    struct SubmitInflightGuard(Arc<AtomicUsize>);
    impl Drop for SubmitInflightGuard {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::AcqRel);
        }
    }

    let fallback_ofa_mode = if config.b2b.ofa.enabled && config.b2b.ofa.backrun_only {
        OfaSubmissionConfig::BackrunOnlySignal {
            rev_recv_address: payer_pk,
        }
    } else {
        OfaSubmissionConfig::FullAtomicCapture {
            rev_recv_address: payer_pk,
            priority_micro_lamports: config.b2b.ofa.priority_micro_lamports,
        }
    };
    let (exact_meta_tx, mut exact_meta_rx) = mpsc::channel::<ExactAccountUpdate>(262_144);
    let exact_drops = Arc::new(AtomicU64::new(0));
    let io_handle = tokio::runtime::Handle::current();
    let exec_handle_brain = exec_handle.clone();
    let brain_rt_enabled = config.rt.enabled;
    let brain_cpu = config.rt.brain_cpu;
    let brain_prio = config.rt.brain_priority;
    let brain_prefault = config.rt.prefault_stack_bytes;
    let tx_v1_egress_enabled = config.execution.tx_v1_egress_enabled;
    let brain_thread = {
        let store_ing = Arc::clone(&exact_store);
        let drops_ing = Arc::clone(&exact_drops);
        let uni_ing = Arc::clone(&shared_universe);
        let dirty_ing = Arc::clone(&dirty_set);
        let alts_ing = Arc::clone(&warm_alt_cache);
        let kamino_ing = Arc::clone(&kamino_reserves);
        let payer_ing = Arc::clone(&payer);
        let alt_miss_ing = alt_miss_tx.clone();
        let tel_ing = telemetry.clone();
        let rec_ing = reconcile_tx.clone();
        let ofa_ing = ofa_pair.clone();
        let risk_ing = Arc::clone(&risk_mgr);
        let inflight_ing = Arc::clone(&inflight_txs);
        let http_submits_ing = Arc::clone(&http_submits_inflight);
        let geyser_presim_inflight_ing = Arc::clone(&geyser_presim_inflight);
        let tip_floor_ing = Arc::clone(&jito_tip_floor_lamports);
        let tip_cursor_ing = Arc::clone(&jito_tip_cursor);
        let tip_pks_ing = jito_tip_pubkeys.clone();
        let jito_tip_strs_ing = Arc::clone(&jito_tip_strs);
        let jito_http_ing = jito_http_client.clone();
        let jito_pool_ing = Arc::clone(&jito_eu_endpoints);
        let br_cl_ing = br_client_opt.clone();
        let br_tips_ing = Arc::clone(&br_tip_pubkeys);
        let br_cursor_ing = Arc::clone(&br_tip_cursor);
        let last_br_ing = Arc::clone(&last_br_dispatch_ms);
        let geyser_br_ing = Arc::clone(&geyser_br_dispatch_ms);
        let last_swqos_ing = Arc::clone(&last_swqos_dispatch_ms);
        let swqos_ing = swqos_rail.clone();
        let swqos_tip_cursor_ing = Arc::clone(&swqos_tip_cursor);
        let shred_br_prio_ing = Arc::clone(&shred_br_priority_active);
        let shred_swqos_prio_ing = Arc::clone(&shred_swqos_priority_active);
        let shred_q_ing = Arc::clone(&shred_preblock_queued);
        let br_sent_shred_ing = Arc::clone(&br_sent_shred_total);
        let br_sent_geyser_ing = Arc::clone(&br_sent_geyser_total);
        let swqos_sent_shred_ing = Arc::clone(&swqos_sent_shred_total);
        let swqos_sent_geyser_ing = Arc::clone(&swqos_sent_geyser_total);
        let atas_ing = Arc::clone(&known_open_atas);
        let last_disp_ing = Arc::clone(&last_dispatch_ms);
        let wal_lamports_ing = Arc::clone(&wallet_lamports);
        let wal_lamports_slot_ing = Arc::clone(&wallet_lamports_slot);
        let own_wsol_enabled = config.execution.own_wsol_enabled;
        let own_wsol_bal_ing = Arc::clone(&own_wsol_balance_raw);
        let payer_pk_b58_ing = payer_pk_b58.clone();
        let payer_wsol_ata_b58_ing = payer_wsol_ata_b58.clone();
        let inram_svm_ing = inram_svm.clone();
        let leader_tracker_ing = config
            .execution
            .leader_schedule_enabled
            .then(|| Arc::clone(&leader_tracker));
        let inram_sim_ok_ing = Arc::clone(&inram_sim_ok_total);
        let inram_sim_rej_ing = Arc::clone(&inram_sim_rej_total);
        let inram_sim_fb_ing = Arc::clone(&inram_sim_fb_total);
        let jito_leader_skips_ing = Arc::clone(&jito_leader_skips_total);
        let sim_http_ing = sim_http_client.clone();
        let rpc_url_ing = rpc_url.clone();
        let geyser_upd_ing = Arc::clone(&geyser_updates_total);
        let geyser_tx_batches_ing = Arc::clone(&geyser_tx_batches_total);
        let geyser_tx_multi_ing = Arc::clone(&geyser_tx_multi_acct_total);
        let mint_eval_ing = Arc::clone(&mint_evals_total);
        let shadow_sim_ing = Arc::clone(&shadow_sims_total);
        let onchain_sim_pass_ing = Arc::clone(&onchain_sim_pass_total);
        let onchain_sim_fail_ing = Arc::clone(&onchain_sim_fail_total);
        let live_cands_ing = Arc::clone(&live_cands_total);
        let simgate_pass_ing = Arc::clone(&simgate_pass_total);
        let simgate_abort_ing = Arc::clone(&simgate_abort_total);
        let simgate_stale_ing = Arc::clone(&simgate_stale_abort_total);
        let geyser_presim_ok_ing = Arc::clone(&geyser_presim_ok_total);
        let geyser_presim_slow_ing = Arc::clone(&geyser_presim_slow_total);
        let geyser_presim_rej_ing = Arc::clone(&geyser_presim_rejected_total);
        let geyser_br_yield_ing = Arc::clone(&geyser_br_yielded_total);
        let geyser_stale_jito_ing = Arc::clone(&geyser_stale_jito_fallback_total);
        let shred_dec_ing = Arc::clone(&shred_decode_ok_total);
        let shred_overlay_filtered_ing = Arc::clone(&shred_overlay_filtered_total);
        let shred_dirty_collided_ing = Arc::clone(&shred_dirty_collided_total);
        let shred_dec_direct_ing = Arc::clone(&shred_dec_direct_total);
        let shred_dec_jup_ing = Arc::clone(&shred_dec_jup_total);
        let shred_dec_pumpapp_ing = Arc::clone(&shred_dec_pumpapp_total);
        let shred_dec_dflow_ing = Arc::clone(&shred_dec_dflow_total);
        let shred_dec_okx_ing = Arc::clone(&shred_dec_okx_total);
        let shred_dec_titan_ing = Arc::clone(&shred_dec_titan_total);
        let shred_gate_ing = Arc::clone(&shred_gate_skip_total);
        let shred_cands_ing = Arc::clone(&shred_preblock_cands_total);
        let shred_rej_min_gross_ing = Arc::clone(&shred_rej_min_gross_total);
        let shred_rej_ev_ing = Arc::clone(&shred_rej_ev_total);
        let shred_rej_p90_ing = Arc::clone(&shred_rej_p90_total);
        let shred_rej_tx_size_ing = Arc::clone(&shred_rej_tx_size_total);
        let shred_rej_overlay_none_ing = Arc::clone(&shred_rej_overlay_none_total);
        let shred_top_rej_gross_ing = Arc::clone(&shred_top_rej_gross_lamports);
        let ofa_sent_ing = Arc::clone(&ofa_sent_total);
        let ofa_err_ing = Arc::clone(&ofa_err_total);
        let dry_sim_inflight_ing = Arc::clone(&dry_sim_inflight);
        let backfill_tx_ing = backfill_tx.clone();
        let in_flight_bf_ing = Arc::clone(&in_flight_backfill);
        let session_pnl_ing = Arc::clone(&session_realized_pnl_lamports);
        let session_rec_cred_ing = Arc::clone(&session_recoverable_credits_lamports);
        let preboot_rec_rent_ing = Arc::clone(&preboot_reclaimed_rent_lamports);
        let alt_rent_ing = Arc::clone(&alt_rent_spent_lamports);
        let alt_inflight_ing = Arc::clone(&alt_provisioning_inflight);
        let slot_tx_packed_ing = Arc::clone(&slot_tx_packed);
        let route_cooldown_ing = Arc::clone(&route_cooldown_map);
        let shred_mint_cooldown_ing = Arc::clone(&shred_mint_cooldown_map);
        let session_loss_alerted_ing = Arc::clone(&session_loss_alerted);
        let risk_halt_alerted_ing = Arc::clone(&risk_halt_alerted);
        let leader_geo_skips_ing = Arc::clone(&leader_geo_skips_total);
        let swqos_cfg_enabled = config.erpc_swqos.enabled;
        let min_gross_profit_lamports = config.execution.min_gross_profit_lamports;
        let min_gross_profit_own_wsol_lamports =
            config.execution.min_gross_profit_own_wsol_lamports;
        let geyser_send_enabled = config.execution.geyser_send_enabled;
        let geyser_swqos_max_prio_lamports = config.execution.geyser_swqos_max_prio_lamports;
        let geyser_jito_only_gross_lamports = config.execution.geyser_jito_only_gross_lamports;
        let shred_swqos_max_prio_lamports = config.execution.shred_swqos_max_prio_lamports;
        let shred_swqos_tier2_max_prio_lamports =
            config.execution.shred_swqos_tier2_max_prio_lamports;
        let shred_tier2_min_gross_lamports = config.execution.shred_tier2_min_gross_lamports;
        let jito_min_gross_lamports = config.execution.jito_min_gross_lamports;
        let jito_option_b_prio_lamports = config.execution.jito_option_b_prio_lamports;
        let jito_bundle_only = config.execution.jito_bundle_only;
        let cand_freq_ing = Arc::clone(&cand_freq);
        let win_rate_ing = Arc::clone(&pool_win_rate);
        let jito_tip_share_bps: u64 =
            ((config.fees.tip_profit_share_pct * 100.0).round() as u64).clamp(4_500, 6_500);
        let br_zero_revert_fast = config.blockrazor.revert_protection
            && config.blockrazor.mode.eq_ignore_ascii_case("sandwichMitigation");
        let whale_trap_gross_lamports = config.execution.whale_trap_gross_lamports;
        let whale_trap_max_prio_lamports = config.execution.whale_trap_max_prio_lamports;
        let max_inflight_tx_per_slot = config.execution.max_inflight_tx_per_slot;
        let route_cooldown_slots = config.execution.route_cooldown_slots;
        let fail_closed_on_unknown_rtt = config.execution.fail_closed_on_unknown_rtt;
        let max_leader_rtt_ms = config.execution.max_leader_rtt_ms;
        let enforce_next_leader_on_last_slot = config.execution.enforce_next_leader_on_last_slot;
        let max_outbound_cu_limit = config.execution.max_outbound_cu_limit;
        let max_session_loss_lamports = config.risk.max_session_loss_lamports;
        let fee_oracle_ing = Arc::clone(&fee_oracle);
        let mut s_rx = shutdown_rx.clone();
        let mut preblock_rx_closed = !shred_input_enabled;
        let mut last_dry_inram_ms: u64 = 0;
        let mut brain_builder = std::thread::Builder::new().name("fra-brain-rt".to_string());
        if brain_rt_enabled && brain_prefault > 0 {
            let clamped = brain_prefault.min(arb_rt::MAX_PREFAULT_STACK_BYTES);
            brain_builder =
                brain_builder.stack_size(clamped.saturating_add(arb_rt::STACK_HEADROOM_BYTES));
        }
        brain_builder
            .spawn(move || {
                if brain_rt_enabled {
                    let _ = arb_rt::pin_thread_to_cpu(brain_cpu);
                    if brain_prefault > 0 {
                        arb_rt::prefault_stack(brain_prefault);
                    }
                    let _ = arb_rt::set_sched_fifo(brain_prio);
                    info!(
                        "[RT] Dedicated OS thread fra-brain-rt active on CPU {} (SCHED_FIFO {})",
                        brain_cpu,
                        brain_prio.clamp(1, 99)
                    );
                }
                let Ok(brain_rt) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                else {
                    error!("[RT] Failed to build fra-brain-rt local event loop");
                    return;
                };
                brain_rt.block_on(async move {
                    enum BrainWake {
                        Geyser(ExactAccountUpdate),
                        GeyserFlush,
                        Shred(PreBlockShredEvent),
                    }
                    let mut touched_mints: Vec<Pubkey> = Vec::with_capacity(32);
                    let mut geyser_coalescer = GeyserTxCoalescer::new();
                    let mut last_eval_slot_by_mint: HashMap<Pubkey, (u64, u64)> = HashMap::new();
                    let mut pair_slot_dedup: FxHashMap<[u16; 4], u64> = FxHashMap::default();
                    let mut persistent_pool_cache = PersistentPoolStateCache::new();
                    let mut static_alt_cache = CachedStaticAltSnapshot::new();
                    let mut pending_geyser_meta: Option<(u64, u64)> = None;
                    let mut pending_geyser_mints: Vec<Pubkey> = Vec::with_capacity(32);
                    let mut seen_shred_sigs: std::collections::VecDeque<[u8; 64]> =
                        std::collections::VecDeque::with_capacity(4_096);
                    let mut seen_shred_sig_set: HashSet<[u8; 64]> = HashSet::with_capacity(4_096);
                    loop {
                        let flush_deadline = geyser_coalescer.next_flush_deadline();
                        let wake = if pending_geyser_meta.is_some()
                            && shred_q_ing.load(Ordering::Acquire) == 0
                        {
                            BrainWake::GeyserFlush
                        } else {
                            tokio::select! {
                                biased;
                                _ = s_rx.changed() => {
                                    if *s_rx.borrow() { break; }
                                    continue;
                                }
                                maybe_shred = preblock_rx.recv(), if !preblock_rx_closed => {
                                    match maybe_shred {
                                        Some(item) => BrainWake::Shred(item),
                                        None => {
                                            preblock_rx_closed = true;
                                            continue;
                                        }
                                    }
                                }
                                maybe_first = exact_meta_rx.recv() => {
                                    let Some(item) = maybe_first else { break; };
                                    BrainWake::Geyser(item)
                                }
                                _ = async {
                                    if let Some(dl) = flush_deadline {
                                        tokio::time::sleep_until(tokio::time::Instant::from_std(dl)).await;
                                    }
                                }, if flush_deadline.is_some() => {
                                    BrainWake::GeyserFlush
                                }
                            }
                        };

                        let (snap, batch_slot, batch_max_wv) = match wake {
                            BrainWake::Geyser(first) => {
                                touched_mints.clear();
                                let snap = uni_ing.load();
                                persistent_pool_cache.sync_universe(&snap);
                                let Some((bs, bw)) = drain_and_commit_geyser_updates(
                                    Some(first),
                                    &mut exact_meta_rx,
                                    &mut geyser_coalescer,
                                    &drops_ing,
                                    &store_ing,
                                    &dirty_ing,
                                    &snap,
                                    &geyser_upd_ing,
                                    &geyser_tx_batches_ing,
                                    &geyser_tx_multi_ing,
                                    &mut touched_mints,
                                    &payer_pk_b58_ing,
                                    &wal_lamports_ing,
                                    &wal_lamports_slot_ing,
                                    &payer_wsol_ata_b58_ing,
                                    &own_wsol_bal_ing,
                                    Some(&backfill_tx_ing),
                                    &in_flight_bf_ing,
                                    false,
                                    511,
                                    Some(&mut persistent_pool_cache),
                                ) else {
                                    continue;
                                };
                                if touched_mints.is_empty() {
                                    if let Some(ref lt) = leader_tracker_ing {
                                        lt.observe_slot(bs);
                                    }
                                    continue;
                                }
                                if let Some(ref lt) = leader_tracker_ing {
                                    lt.observe_slot(bs);
                                }
                                (snap, bs, bw)
                            }
                            BrainWake::GeyserFlush => {
                                touched_mints.clear();
                                let snap = uni_ing.load();
                                persistent_pool_cache.sync_universe(&snap);
                                let drained = drain_and_commit_geyser_updates(
                                    None,
                                    &mut exact_meta_rx,
                                    &mut geyser_coalescer,
                                    &drops_ing,
                                    &store_ing,
                                    &dirty_ing,
                                    &snap,
                                    &geyser_upd_ing,
                                    &geyser_tx_batches_ing,
                                    &geyser_tx_multi_ing,
                                    &mut touched_mints,
                                    &payer_pk_b58_ing,
                                    &wal_lamports_ing,
                                    &wal_lamports_slot_ing,
                                    &payer_wsol_ata_b58_ing,
                                    &own_wsol_bal_ing,
                                    Some(&backfill_tx_ing),
                                    &in_flight_bf_ing,
                                    false,
                                    511,
                                    Some(&mut persistent_pool_cache),
                                );
                                let merged = match (pending_geyser_meta.take(), drained) {
                                    (Some((s1, w1)), Some((s2, w2))) => Some((s1.max(s2), w1.max(w2))),
                                    (a, b) => a.or(b),
                                };
                                for pm in pending_geyser_mints.drain(..) {
                                    if !touched_mints.contains(&pm) {
                                        touched_mints.push(pm);
                                    }
                                }
                                let Some((bs, bw)) = merged else {
                                    continue;
                                };
                                if touched_mints.is_empty() {
                                    if let Some(ref lt) = leader_tracker_ing {
                                        lt.observe_slot(bs);
                                    }
                                    continue;
                                }
                                if let Some(ref lt) = leader_tracker_ing {
                                    lt.observe_slot(bs);
                                }
                                (snap, bs, bw)
                            }
                            BrainWake::Shred(PreBlockShredEvent::UndecodedDirty {
                                slot: dirty_slot,
                                tx_sig8: dirty_sig8,
                                writable_watched,
                            }) => {
                                let st_ro = store_ing.read();
                                mark_shred_dirty_guarded(
                                    &dirty_ing,
                                    &st_ro,
                                    &writable_watched,
                                    dirty_slot,
                                    dirty_sig8,
                                );
                                continue;
                            }
                            BrainWake::Shred(PreBlockShredEvent::DecodedSwap {
                                slot: shred_slot,
                                universe_epoch_id,
                                tx_sig8: shred_sig8_u64,
                                tx_sig_full: shred_sig_opt,
                                decoded_batch,
                                writable_watched,
                                decode_source,
                                fec_set_index: _shred_fec_set_index,
                                max_shred_index: _shred_max_shred_index,
                                reference_tick,
                                last_in_slot,
                            }) => {
                                let decoded_ok = decode_source.is_some();
                                let _shred_queue_guard =
                                    ActiveCountGuard::new_already_counted(Arc::clone(&shred_q_ing));
                                touched_mints.clear();
                                let snap = uni_ing.load();
                                persistent_pool_cache.sync_universe(&snap);
                                // Guard against stale universe epoch IDs across hot-reloads.
                                let epoch_ok = snap.epoch_id == universe_epoch_id;
                                // Drain ONLY completed coalesced Geyser transactions BEFORE Shred evaluation
                                // so `AccountStore` advances cleanly without partial-transaction state tearing.
                                let drained_meta = drain_and_commit_geyser_updates(
                                    None,
                                    &mut exact_meta_rx,
                                    &mut geyser_coalescer,
                                    &drops_ing,
                                    &store_ing,
                                    &dirty_ing,
                                    &snap,
                                    &geyser_upd_ing,
                                    &geyser_tx_batches_ing,
                                    &geyser_tx_multi_ing,
                                    &mut touched_mints,
                                    &payer_pk_b58_ing,
                                    &wal_lamports_ing,
                                    &wal_lamports_slot_ing,
                                    &payer_wsol_ata_b58_ing,
                                    &own_wsol_bal_ing,
                                    Some(&backfill_tx_ing),
                                    &in_flight_bf_ing,
                                    false,
                                    64,
                                    Some(&mut persistent_pool_cache),
                                );
                                if let Some(ref lt) = leader_tracker_ing {
                                    lt.observe_slot(shred_slot);
                                }
                                let shred_outbound_armed = dry_run
                                    || ofa_ing.is_some()
                                    || jito_direct_enabled
                                    || (br_cl_ing.is_some() && !br_tips_ing.is_empty())
                                    || (swqos_ing.is_some() && swqos_on_shred);
                                if shred_outbound_armed {
                                    let ofa_client_opt = ofa_ing.as_ref().map(|(c, _)| c);
                                    let ofa_mode = ofa_ing
                                        .as_ref()
                                        .map(|(_, m)| *m)
                                        .unwrap_or(fallback_ofa_mode);
                                    let gate_ok = if dry_run {
                                        true
                                    } else {
                                        let rec_credits = session_rec_cred_ing
                                            .load(Ordering::Relaxed)
                                            .saturating_add(alt_rent_ing.load(Ordering::Relaxed));
                                        let loss_hit = session_equity_loss_limit_reached(
                                            &session_pnl_ing,
                                            effective_initial_equity_lamports(
                                                initial_equity_lamports,
                                                preboot_rec_rent_ing.load(Ordering::Relaxed),
                                            ),
                                            wal_lamports_ing.load(Ordering::Relaxed),
                                            own_wsol_bal_ing.load(Ordering::Relaxed),
                                            rec_credits,
                                            inflight_ing
                                                .load(Ordering::Relaxed)
                                                .saturating_add(alt_inflight_ing.load(Ordering::Acquire)),
                                            max_session_loss_lamports,
                                        );
                                        if loss_hit
                                            && !session_loss_alerted_ing
                                                .swap(true, Ordering::AcqRel)
                                        {
                                            error!("[RISK] max_session_loss_lamports reached; blocking ShredStream/Geyser live dispatch");
                                        }
                                        let rm_ok = risk_ing
                                            .lock()
                                            .map(|rm| rm.can_trade().0)
                                            .unwrap_or(false);
                                        if !rm_ok
                                            && !risk_halt_alerted_ing
                                                .swap(true, Ordering::AcqRel)
                                        {
                                            error!("[RISK] RiskManager halted trading; blocking live dispatch");
                                        }
                                        let risk_ok = !loss_hit && rm_ok;
                                        let now_ms = now_mono_ms();
                                        let br_ready = br_cl_ing.is_some()
                                            && !br_tips_ing.is_empty()
                                            && now_ms.saturating_sub(
                                                last_br_ing.load(Ordering::Relaxed),
                                            ) >= shred_br_interval_ms;
                                        let swqos_ready = swqos_on_shred
                                            && swqos_ing.is_some()
                                            && swqos_interval_ms.is_some_and(|iv| {
                                                now_ms.saturating_sub(
                                                    last_swqos_ing.load(Ordering::Relaxed),
                                                ) >= iv
                                            });
                                        let ofa_ready = (ofa_client_opt.is_some()
                                            || jito_direct_enabled)
                                            && now_ms.saturating_sub(
                                                last_disp_ing.load(Ordering::Relaxed),
                                            ) >= effective_rate_limit_ms;
                                        risk_ok
                                            && http_submits_ing.load(Ordering::Relaxed)
                                                < MAX_CONCURRENT_HTTP_SUBMITS
                                            && (br_ready || swqos_ready || ofa_ready)
                                    };
                                    if !gate_ok || !epoch_ok {
                                        shred_gate_ing.fetch_add(1, Ordering::Relaxed);
                                    } else {
                                        let _shred_sig8: Option<[u8; 8]> =
                                            shred_sig_opt.and_then(|s| s[..8].try_into().ok());
                                        let (cur_slot, already_applied_in_store) = {
                                            let st = store_ing.read();
                                            let cs = st.watermark_slot().max(st.max_slot());
                                            let applied = shred_slot <= cs
                                                && writable_watched.iter().any(|k| {
                                                    st.last_write_slot(k).is_some_and(|s| s > shred_slot)
                                                        || shred_sig8_u64.is_some_and(|s8| {
                                                            st.has_applied_tx(k, shred_slot, s8)
                                                        })
                                                });
                                            (cs, applied)
                                        };
                                        if shred_slot < cur_slot || already_applied_in_store {
                                            shred_gate_ing.fetch_add(1, Ordering::Relaxed);
                                        } else if shred_sig_opt
                                            .is_some_and(|s| seen_shred_sig_set.contains(&s))
                                        {
                                            shred_gate_ing.fetch_add(1, Ordering::Relaxed);
                                        } else if let Some(bh_bytes) = global_confirmed_blockhash_cache()
                                            .load_fresh_with_ttl(cur_slot, 90, 45_000)
                                        {
                                            if let Some(shred_sig) = shred_sig_opt {
                                                if seen_shred_sigs.len() >= 4_096 {
                                                    if let Some(old) = seen_shred_sigs.pop_front() {
                                                        seen_shred_sig_set.remove(&old);
                                                    }
                                                }
                                                if seen_shred_sig_set.insert(shred_sig) {
                                                    seen_shred_sigs.push_back(shred_sig);
                                                }
                                            }
                                            if let Some(src_kind) = decode_source {
                                                shred_dec_ing.fetch_add(1, Ordering::Relaxed);
                                                match src_kind {
                                                    ClientSwapSource::Direct6Dex => {
                                                        shred_dec_direct_ing.fetch_add(1, Ordering::Relaxed);
                                                    }
                                                    ClientSwapSource::JupiterV6 => {
                                                        shred_dec_jup_ing.fetch_add(1, Ordering::Relaxed);
                                                    }
                                                    ClientSwapSource::PumpApp => {
                                                        shred_dec_pumpapp_ing.fetch_add(1, Ordering::Relaxed);
                                                    }
                                                    ClientSwapSource::DFlow => {
                                                        shred_dec_dflow_ing.fetch_add(1, Ordering::Relaxed);
                                                    }
                                                    ClientSwapSource::Okx => {
                                                        shred_dec_okx_ing.fetch_add(1, Ordering::Relaxed);
                                                    }
                                                    ClientSwapSource::Titan => {
                                                        shred_dec_titan_ing.fetch_add(1, Ordering::Relaxed);
                                                    }
                                                }
                                            }
                                            let t0 = Instant::now();
                                            let bh = Hash::new_from_array(bh_bytes);
                                            let trigger = EvalTrigger::PreBlockDecodedSwap {
                                                batch: &decoded_batch,
                                                policy: B2bBidPolicy::SelfOriginatingOfa(ofa_mode),
                                            };
                                            let mut eval_cfg = solver_cfg;
                                            sync_live_own_wsol_into_solver_cfg(
                                                &mut eval_cfg,
                                                own_wsol_enabled,
                                                own_wsol_bal_ing.load(Ordering::Relaxed),
                                            );
                                            let mut swqos_cfg_shred = pick_swqos_build_config(
                                                if dry_run {
                                                    swqos_cfg_enabled && swqos_on_shred
                                                } else {
                                                    shredstream_live_send
                                                        && swqos_on_shred
                                                        && swqos_ing.is_some()
                                                },
                                                swqos_tip_enabled,
                                                swqos_min_tip_lamports,
                                                &swqos_tip_cursor_ing,
                                            );
                                            let tip_pk_opt = if relay_tipping_active {
                                                // Do not let Jito's market tip floor discard `< jito_tip_floor`
                                                // opportunities when autonomous 0-tip ERPC SWQoS is armed.
                                                eval_cfg.relay_tip_floor_lamports =
                                                    effective_solver_relay_tip_floor(
                                                        tip_floor_ing.load(Ordering::Relaxed),
                                                        swqos_cfg_shred.is_some(),
                                                    );
                                                if tip_pks_ing.is_empty() {
                                                    None
                                                } else {
                                                    let idx = tip_cursor_ing
                                                        .fetch_add(1, Ordering::Relaxed)
                                                        % tip_pks_ing.len();
                                                    Some(tip_pks_ing[idx])
                                                }
                                            } else {
                                                None
                                            };
                                            let _shred_prio_guard = if !dry_run
                                                && shredstream_live_send
                                                && br_cl_ing.is_some()
                                                && !br_tips_ing.is_empty()
                                            {
                                                Some(ActiveCountGuard::new(Arc::clone(
                                                    &shred_br_prio_ing,
                                                )))
                                            } else {
                                                None
                                            };
                                            let _shred_swqos_guard = if !dry_run
                                                && shredstream_live_send
                                                && swqos_on_shred
                                                && swqos_ing.is_some()
                                            {
                                                Some(ActiveCountGuard::new(Arc::clone(
                                                    &shred_swqos_prio_ing,
                                                )))
                                            } else {
                                                None
                                            };
                                            let br_tip_opt = if !dry_run && shredstream_live_send {
                                                pick_blockrazor_tip_account(
                                                    br_cl_ing.as_ref(),
                                                    &br_tips_ing,
                                                    &br_cursor_ing,
                                                )
                                            } else {
                                                None
                                            };
                                            if !has_intra_slot_shred_lock(shred_slot, &writable_watched) {
                                            let reference_tick_poh_ms = reference_tick
                                                .map(|t| (u64::from(t).saturating_mul(slot_duration_ms)) / 64)
                                                .unwrap_or(0);
                                            let shred_elapsed_ms = global_slot_elapsed_ms(shred_slot)
                                                .max(reference_tick_poh_ms);
                                            let shred_tail_guard_ms = if preblock_skip_window_ms >= slot_duration_ms {
                                                80
                                            } else {
                                                preblock_skip_window_ms
                                            };
                                            if !dry_run
                                                && shred_tail_guard_ms > 0
                                                && shred_elapsed_ms > slot_duration_ms.saturating_sub(shred_tail_guard_ms)
                                            {
                                                shred_gate_ing.fetch_add(1, Ordering::Relaxed);
                                            } else {
                                            let mut shred_touched_pools = [0u16; 16];
                                            let mut shred_touched_len = 0usize;
                                            let mut shred_touched_pks: arb_b2b_engine::smallvec::SmallVec<[Pubkey; 16]> =
                                                arb_b2b_engine::smallvec::SmallVec::new();
                                            for leg in &decoded_batch.legs {
                                                if shred_touched_len < shred_touched_pools.len()
                                                    && !shred_touched_pools[..shred_touched_len]
                                                        .contains(&leg.pool_id)
                                                {
                                                    shred_touched_pools[shred_touched_len] =
                                                        leg.pool_id;
                                                    shred_touched_len += 1;
                                                    if let Some(m) = snap.pools.get(usize::from(leg.pool_id)) {
                                                        shred_touched_pks.push(m.pool_pk);
                                                        cand_freq_ing.record_pool_hit(m.pool_pk);
                                                    }
                                                }
                                            }
                                            let f3_winsor_micro = fee_oracle_ing
                                                .try_read()
                                                .map(|o| {
                                                    o.winsorized_p90_micro_per_cu_for_pools_in_epoch(
                                                        snap.epoch_id,
                                                        shred_slot,
                                                        &shred_touched_pools[..shred_touched_len],
                                                    )
                                                })
                                                .unwrap_or(0);
                                            let shred_leader_meta = leader_tracker_ing
                                                .as_deref()
                                                .and_then(|t| {
                                                    t.arrival_leader_client_meta(
                                                        shred_slot,
                                                        shred_elapsed_ms,
                                                        slot_duration_ms,
                                                    )
                                                });
                                            let shred_block_engine_ok = leader_tracker_ing
                                                .as_deref()
                                                .and_then(|t| {
                                                    t.is_block_engine_capable_slot(
                                                        shred_slot,
                                                        shred_elapsed_ms,
                                                        slot_duration_ms,
                                                    )
                                                })
                                                == Some(true);
                                            let shred_jito_confirmed = leader_tracker_ing
                                                .as_deref()
                                                .and_then(|t| t.is_jito_arrival_slot(shred_slot, shred_elapsed_ms, slot_duration_ms))
                                                == Some(true);
                                            let shred_jito_ready = jito_direct_enabled
                                                && now_mono_ms().saturating_sub(last_disp_ing.load(Ordering::Relaxed))
                                                    >= effective_rate_limit_ms
                                                && any_jito_endpoint_available(&jito_pool_ing, jito_min_interval_ms);
                                            let shred_br_policy: Option<(u64, u64)> = if br_zero_revert_fast {
                                                Some((2u64, BLOCKRAZOR_MAX_PRIORITY_FEE_LAMPORTS))
                                            } else {
                                                leader_tracker_ing
                                                    .as_deref()
                                                    .map_or(Some(2u64), |t| {
                                                        t.arrival_leader_br_ev_k(shred_slot, shred_elapsed_ms, slot_duration_ms, true)
                                                    })
                                                    .map(|k_geo| {
                                                        if shred_jito_confirmed && shred_jito_ready {
                                                            (k_geo.max(5), BLOCKRAZOR_CANNIBAL_GUARD_MAX_PRIO_LAMPORTS)
                                                        } else {
                                                            (k_geo, BLOCKRAZOR_MAX_PRIORITY_FEE_LAMPORTS)
                                                        }
                                                    })
                                            };
                                            let global_prio_cap = if solver_cfg.max_priority_fee_lamports > 0 {
                                                solver_cfg.max_priority_fee_lamports
                                            } else {
                                                BLOCKRAZOR_MAX_PRIORITY_FEE_LAMPORTS
                                            };
                                            let eff_shred_swqos_cap = if shred_swqos_max_prio_lamports > 0 {
                                                shred_swqos_max_prio_lamports.min(global_prio_cap)
                                            } else {
                                                global_prio_cap
                                            };
                                            let shred_swqos_policy: Option<(u64, u64)> = if last_in_slot {
                                                None // Skip All-Pay SWQoS on final shred of slot.
                                            } else {
                                                match leader_tracker_ing.as_deref() {
                                                    Some(t) => t
                                                        .arrival_leader_swqos_stage2a_policy(
                                                            shred_slot,
                                                            shred_elapsed_ms,
                                                            true,
                                                            fail_closed_on_unknown_rtt,
                                                            max_leader_rtt_ms,
                                                            enforce_next_leader_on_last_slot,
                                                        )
                                                        .map(|k_bps| (k_bps, eff_shred_swqos_cap)),
                                                    None if fail_closed_on_unknown_rtt => None,
                                                    None => Some((10_000u64, eff_shred_swqos_cap)),
                                                }
                                            };
                                            if swqos_cfg_shred.is_some() && shred_swqos_policy.is_none() {
                                                leader_geo_skips_ing.fetch_add(1, Ordering::Relaxed);
                                            }
                                            let shred_inram_router_ready = inram_svm_ing
                                                .as_ref()
                                                .is_some_and(|s| {
                                                    is_inram_svm_ready_for_router(
                                                        s,
                                                        router_program_id_opt,
                                                    )
                                                });
                                            if let Some(ref mut sc) = swqos_cfg_shred {
                                                let (emp_win_bps, emp_samples) =
                                                    win_rate_ing.query_for_pools(&shred_touched_pks, true);
                                                sc.policy_override = Some(shred_swqos_policy);
                                                sc.max_priority_fee_lamports = Some(eff_shred_swqos_cap);
                                                sc.local_pool_p90_micro_per_cu =
                                                    (f3_winsor_micro > 0).then_some(f3_winsor_micro);
                                                sc.leader_block_engine_ok = shred_block_engine_ok;
                                                sc.leader_client_kind = shred_leader_meta
                                                    .map(|m| m.kind)
                                                    .unwrap_or(LeaderClientKind::Unknown);
                                                sc.tx_v1_egress_enabled = tx_v1_egress_enabled;
                                                sc.empirical_win_rate_bps = emp_win_bps;
                                                sc.empirical_sample_count = emp_samples;
                                                sc.inram_svm_cu_recalibration = shred_inram_router_ready;
                                            }
                                            let shred_inram_ready = !dry_run
                                                && shredstream_live_send
                                                && shred_inram_router_ready;
                                            let shred_stage2b_policy = Stage2aExecutionPolicy {
                                                min_gross_profit_lamports,
                                                min_gross_profit_own_wsol_lamports,
                                                whale_trap_gross_lamports,
                                                whale_trap_max_prio_lamports,
                                                defer_swqos_sign: shred_inram_ready,
                                                shred_option_b_bidding: true,
                                                shred_tier2_max_prio_lamports: shred_swqos_tier2_max_prio_lamports,
                                                shred_tier2_min_gross_lamports,
                                                jito_min_gross_lamports,
                                                jito_option_b_prio_lamports,
                                                jito_tip_share_bps,
                                            };
                                            let skip_on_geo = should_skip_shred_solver_on_geo(
                                                swqos_cfg_shred.is_some(),
                                                shred_swqos_policy.is_some(),
                                                tip_pk_opt.is_some(),
                                                br_tip_opt.is_some() && shred_br_policy.is_some(),
                                            );
                                            let mut solve_prof = ShredSolveProfile {
                                                capture_rejected_gross: dry_run,
                                                ..Default::default()
                                            };
                                            let dual_opt = if skip_on_geo {
                                                None
                                            } else {
                                                let t_lock = Instant::now();
                                                let st_ro = store_ing.read();
                                                solve_prof.lock_wait_us = t_lock.elapsed().as_micros() as u64;
                                                clamp_eval_cfg_to_live_kamino_vaults(
                                                    &mut eval_cfg,
                                                    &st_ro,
                                                    &kamino_ing,
                                                );
                                                let alt_guard = alts_ing.load();
                                                let d_opt = solve_and_build_v0_multi_rail_stage2a_with_profile_and_cache(
                                                    &trigger,
                                                    &snap,
                                                    &st_ro,
                                                    &dirty_ing,
                                                    &alt_guard,
                                                    &[],
                                                    bh,
                                                    &kamino_ing,
                                                    &payer_ing,
                                                    &wsol_mint,
                                                    &usdc_mint,
                                                    &eval_cfg,
                                                    max_slot_lag,
                                                    array_radius,
                                                    Some(&alt_miss_ing),
                                                    tip_pk_opt,
                                                    br_tip_opt,
                                                    jitodontfront_enabled,
                                                    Some(shred_br_policy),
                                                    swqos_cfg_shred,
                                                    router_program_id_opt,
                                                    shred_stage2b_policy,
                                                    Some(&shred_dirty_collided_ing),
                                                    Some(&shred_overlay_filtered_ing),
                                                    Some(&mut solve_prof),
                                                    &mut persistent_pool_cache.states,
                                                );
                                                if d_opt.is_none() {
                                                    match solve_prof.reject_reason {
                                                        ShredRejectReason::OverlayNone => {
                                                            shred_rej_overlay_none_ing.fetch_add(1, Ordering::Relaxed);
                                                        }
                                                        ShredRejectReason::MinGross => {
                                                            shred_rej_min_gross_ing.fetch_add(1, Ordering::Relaxed);
                                                        }
                                                        ShredRejectReason::EvGate => {
                                                            shred_rej_ev_ing.fetch_add(1, Ordering::Relaxed);
                                                        }
                                                        ShredRejectReason::P90Floor => {
                                                            shred_rej_p90_ing.fetch_add(1, Ordering::Relaxed);
                                                        }
                                                        ShredRejectReason::TxSize => {
                                                            shred_rej_tx_size_ing.fetch_add(1, Ordering::Relaxed);
                                                        }
                                                        ShredRejectReason::None
                                                        | ShredRejectReason::NoPositiveSpot
                                                        | ShredRejectReason::CompileOther => {}
                                                    }
                                                    if solve_prof.rejected_gross_lamports > 0 {
                                                        let prev_top = shred_top_rej_gross_ing
                                                            .fetch_max(solve_prof.rejected_gross_lamports, Ordering::Relaxed);
                                                        if dry_run {
                                                            static DRY_REJ_LOGS: AtomicU64 = AtomicU64::new(0);
                                                            let is_new_high = solve_prof.rejected_gross_lamports > prev_top;
                                                            let n_log = DRY_REJ_LOGS.fetch_add(1, Ordering::Relaxed) + 1;
                                                            if is_new_high
                                                                || n_log <= 20
                                                                || (solve_prof.rejected_gross_lamports >= 10_000 && n_log % 10 == 0)
                                                            {
                                                                info!(
                                                                    shred_slot,
                                                                    reason = solve_prof.reject_reason.as_str(),
                                                                    rejected_gross_lamports = solve_prof.rejected_gross_lamports,
                                                                    session_top_rej_gross = solve_prof.rejected_gross_lamports.max(prev_top),
                                                                    p90_floor_lamports = solve_prof.rejected_p90_floor_lamports,
                                                                    ev_max_prio_lamports = solve_prof.rejected_ev_max_prio_lamports,
                                                                    f3_winsor_micro,
                                                                    candidates_cnt = solve_prof.candidates_cnt,
                                                                    routes_checked = solve_prof.routes_checked,
                                                                    "[SHRED REJ DRYRUN] Rejected pre-block spread"
                                                                );
                                                            }
                                                        }
                                                    }
                                                }
                                                let p_tot = solve_prof.lock_wait_us
                                                    + solve_prof.overlay_us
                                                    + solve_prof.fx_us
                                                    + solve_prof.route_scan_hydrate_us
                                                    + solve_prof.opt_borrow_us
                                                    + solve_prof.v0_build_sign_us;
                                                static PROF_CALLS: AtomicU64 = AtomicU64::new(0);
                                                let n_p = PROF_CALLS.fetch_add(1, Ordering::Relaxed) + 1;
                                                if n_p <= 15 || n_p % 50 == 0 || p_tot >= 1_500 {
                                                    info!(
                                                        shred_slot,
                                                        has_opp = d_opt.is_some(),
                                                        reject_reason = solve_prof.reject_reason.as_str(),
                                                        rejected_gross_lamports = solve_prof.rejected_gross_lamports,
                                                        lock_wait_us = solve_prof.lock_wait_us,
                                                        overlay_us = solve_prof.overlay_us,
                                                        fx_us = solve_prof.fx_us,
                                                        route_scan_us = solve_prof.route_scan_hydrate_us,
                                                        opt_borrow_us = solve_prof.opt_borrow_us,
                                                        v0_build_us = solve_prof.v0_build_sign_us,
                                                        routes_checked = solve_prof.routes_checked,
                                                        hydrated_misses = solve_prof.hydrated_misses,
                                                        candidates_cnt = solve_prof.candidates_cnt,
                                                        "[SHRED PROFILE]"
                                                    );
                                                }
                                                d_opt
                                            };
                                            if let Some(mut dual) = dual_opt {
                                                let t_vic = Instant::now();
                                                let victim_bundle_opt = if inram_svm_ing
                                                    .as_ref()
                                                    .is_some_and(|s| {
                                                        is_inram_svm_ready_for_router(
                                                            s,
                                                            router_program_id_opt,
                                                        )
                                                    }) {
                                                    let st_ro = store_ing.read();
                                                    let alt_guard = alts_ing.load();
                                                    let active_alts = alt_guard
                                                        .active_lookup_accounts_at_slot(shred_slot);
                                                    build_synthetic_preblock_victim_v0_from_batch(
                                                        &decoded_batch,
                                                        SYNTH_PREBLOCK_VICTIM_PK,
                                                        &snap,
                                                        &st_ro,
                                                        &active_alts,
                                                        &wsol_mint,
                                                        bh,
                                                        max_slot_lag,
                                                        array_radius,
                                                    )
                                                } else {
                                                    None
                                                };
                                                solve_prof.victim_build_us = t_vic.elapsed().as_micros() as u64;
                                                if !decoded_ok {
                                                    shred_dec_ing.fetch_add(1, Ordering::Relaxed);
                                                }
                                                let solve_us =
                                                    u64::try_from(t0.elapsed().as_micros())
                                                        .unwrap_or(u64::MAX);
                                                let meta_info_opt = dual
                                                    .tx_swqos
                                                    .as_ref()
                                                    .or(dual.tx_br.as_ref())
                                                    .or(dual.tx_jito.as_ref())
                                                    .map(|primary_ref| {
                                                        let route =
                                                            format_route_label(&snap, primary_ref);
                                                        let route_pair_key = (
                                                            primary_ref
                                                                .opportunity
                                                                .legs
                                                                .first()
                                                                .map_or(0, |l| l.pool_id),
                                                            primary_ref
                                                                .opportunity
                                                                .legs
                                                                .last()
                                                                .map_or(0, |l| l.pool_id),
                                                        );
                                                        let target_mint_opt = route_target_mint(
                                                            &primary_ref.opportunity,
                                                            &wsol_mint,
                                                            &usdc_mint,
                                                        );
                                                        (
                                                            route,
                                                            route_pair_key,
                                                            target_mint_opt,
                                                            primary_ref.clone(),
                                                        )
                                                    });
                                                if let Some((
                                                    route,
                                                    route_pair_key,
                                                    target_mint_opt,
                                                    dry_primary,
                                                )) = meta_info_opt
                                                {
                                                    let mut pair_sig = [u16::MAX; 4];
                                                    for (i, leg) in dry_primary.opportunity.legs.iter().take(4).enumerate() {
                                                        pair_sig[i] = leg.pool_id;
                                                    }
                                                    pair_sig.sort_unstable();
                                                    let already_dispatched_pair_slot = (dry_run || shredstream_live_send)
                                                        && pair_slot_dedup
                                                            .get(&pair_sig)
                                                            .copied()
                                                            .is_some_and(|prev| prev == shred_slot);
                                                    if already_dispatched_pair_slot {
                                                        shred_gate_ing.fetch_add(1, Ordering::Relaxed);
                                                    } else {
                                                    shred_cands_ing.fetch_add(1, Ordering::Relaxed);
                                                    if !dry_run && shredstream_live_send {
                                                        if !shred_inram_ready {
                                                            dual.tx_swqos = None;
                                                            dual.tx_swqos_vtx = None;
                                                        }
                                                        let cur_wal =
                                                            wal_lamports_ing.load(Ordering::Relaxed);
                                                        if shred_inram_ready && swqos_on_shred {
                                                            if let Some(sim) = inram_svm_ing.as_ref()
                                                            {
                                                                if let Some(ref mut sw_p) =
                                                                    dual.tx_swqos
                                                                {
                                                                    let cow_out = match victim_bundle_opt
                                                                    {
                                                                        Some((
                                                                            ref victim_vtx,
                                                                            ref overrides,
                                                                        )) => {
                                                                            let st_guard =
                                                                                store_ing.read();
                                                                            let alt_tables = alts_ing
                                                                                .load()
                                                                                .active_lookup_accounts_at_slot(
                                                                                    shred_slot,
                                                                                );
                                                                            let our_res = if let Some(
                                                                                ref sw_vtx,
                                                                            ) =
                                                                                dual.tx_swqos_vtx
                                                                            {
                                                                                Some(sim.simulate_v0_with_preblock_victim_from_store(
                                                                                    victim_vtx,
                                                                                    overrides,
                                                                                    sw_vtx,
                                                                                    &st_guard,
                                                                                    &alt_tables,
                                                                                    SIM_MEASURE_CU_CAP,
                                                                                    cur_wal,
                                                                                ))
                                                                            } else {
                                                                                bincode::deserialize::<VersionedTransaction>(&sw_p.raw_tx_bytes)
                                                                                    .ok()
                                                                                    .map(|our_vtx| {
                                                                                        sim.simulate_v0_with_preblock_victim_from_store(
                                                                                            victim_vtx,
                                                                                            overrides,
                                                                                            &our_vtx,
                                                                                            &st_guard,
                                                                                            &alt_tables,
                                                                                            SIM_MEASURE_CU_CAP,
                                                                                            cur_wal,
                                                                                        )
                                                                                    })
                                                                            };
                                                                            our_res.unwrap_or(InRamSvmOutcome::IncompleteState {
                                                                                reason: "failed bincode deserialization of tx_swqos".to_string(),
                                                                                missing_keys: Vec::new(),
                                                                                sim_us: 0,
                                                                            })
                                                                        }
                                                                        None => InRamSvmOutcome::IncompleteState {
                                                                            reason: "synthetic preblock victim unavailable".to_string(),
                                                                            missing_keys: Vec::new(),
                                                                            sim_us: 0,
                                                                        },
                                                                    };
                                                                    let mut keep_swqos = false;
                                                                    match cow_out {
                                                                        InRamSvmOutcome::Ok {
                                                                            units_consumed,
                                                                            sim_us,
                                                                        } => {
                                                                            let (
                                                                                est_mainnet_cu,
                                                                                raw_outbound_cu_limit,
                                                                            ) = project_mainnet_cu_limit(
                                                                                units_consumed,
                                                                                dual.legacy_spl_cu_counts,
                                                                                sim.uses_legacy_bundled_tokenkeg(),
                                                                            );
                                                                            // Replace old flat 225k floor with calibrated mode floors.
                                                                            let outbound_cu_limit = if !sw_p.opportunity.use_own_wsol {
                                                                                let is_cp = matches!(
                                                                                    sw_p.opportunity.complexity,
                                                                                    arb_b2b_engine::RouteComplexityClass::TwoHopCpmmOnly
                                                                                );
                                                                                if is_cp {
                                                                                    raw_outbound_cu_limit.max(145_000)
                                                                                } else {
                                                                                    raw_outbound_cu_limit.saturating_add(5_000).max(150_000)
                                                                                }
                                                                            } else {
                                                                                raw_outbound_cu_limit
                                                                            };
                                                                            if max_outbound_cu_limit
                                                                                > 0
                                                                                && outbound_cu_limit
                                                                                    > u64::from(
                                                                                        max_outbound_cu_limit,
                                                                                    )
                                                                            {
                                                                                inram_sim_rej_ing
                                                                                    .fetch_add(
                                                                                        1,
                                                                                        Ordering::Relaxed,
                                                                                    );
                                                                                simgate_abort_ing
                                                                                    .fetch_add(
                                                                                        1,
                                                                                        Ordering::Relaxed,
                                                                                    );
                                                                                warn!(
                                                                                    slot = shred_slot,
                                                                                    litesvm_cu = units_consumed,
                                                                                    est_mainnet_cu,
                                                                                    outbound_cu_limit,
                                                                                    max_outbound_cu_limit,
                                                                                    %route,
                                                                                    "[SHRED INRAM-SVM CU-CAP] Projected outbound_cu_limit exceeds max_outbound_cu_limit; dropping tx_swqos"
                                                                                );
                                                                            } else if let Some(
                                                                                reconciled_prio_budget,
                                                                            ) = reconcile_post_sim_swqos_prio_budget(
                                                                                dual.swqos_pricing,
                                                                                outbound_cu_limit as u32,
                                                                                (f3_winsor_micro > 0).then_some(f3_winsor_micro),
                                                                            ) {
                                                                                if let Some(
                                                                                    ref mut sw_vtx,
                                                                                ) =
                                                                                    dual.tx_swqos_vtx
                                                                                {
                                                                                    if recalibrate_and_sign_payload(
                                                                                        sw_p,
                                                                                        sw_vtx,
                                                                                        outbound_cu_limit as u32,
                                                                                        reconciled_prio_budget,
                                                                                        &payer_ing,
                                                                                    ) {
                                                                                        inram_sim_ok_ing.fetch_add(1, Ordering::Relaxed);
                                                                                        keep_swqos = true;
                                                                                        info!(
                                                                                            slot = shred_slot,
                                                                                            %route,
                                                                                            litesvm_cu = units_consumed,
                                                                                            outbound_cu_limit = sw_p.opportunity.calibrated_cu_limit,
                                                                                            prio_budget_lamports = reconciled_prio_budget,
                                                                                            priority_micro_lamports = sw_p.opportunity.priority_micro_lamports,
                                                                                            expected_net_raw = sw_p.opportunity.net_profit_raw,
                                                                                            solve_us,
                                                                                            sim_us,
                                                                                            sig = %sw_p.signature_b58,
                                                                                            "[SHRED INRAM-SVM OK] CoW pre-sim passed & CU-recalibrated in RAM; firing tx_swqos"
                                                                                        );
                                                                                    }
                                                                                }
                                                                            } else {
                                                                                inram_sim_rej_ing.fetch_add(1, Ordering::Relaxed);
                                                                                simgate_abort_ing.fetch_add(1, Ordering::Relaxed);
                                                                                shred_rej_p90_ing.fetch_add(1, Ordering::Relaxed);
                                                                                warn!(
                                                                                    slot = shred_slot,
                                                                                    outbound_cu_limit,
                                                                                    f3_winsor_micro,
                                                                                    %route,
                                                                                    "[SHRED INRAM-SVM P90-RECONCILE] Exact post-sim p90_floor exceeds EV/cap; dropping tx_swqos"
                                                                                );
                                                                            }
                                                                        }
                                                                        InRamSvmOutcome::RuntimeError {
                                                                            err,
                                                                            sim_us,
                                                                        } => {
                                                                            inram_sim_rej_ing
                                                                                .fetch_add(
                                                                                    1,
                                                                                    Ordering::Relaxed,
                                                                                );
                                                                            simgate_abort_ing
                                                                                .fetch_add(
                                                                                    1,
                                                                                    Ordering::Relaxed,
                                                                                );
                                                                            warn!(
                                                                                slot = shred_slot,
                                                                                sim_us,
                                                                                %route,
                                                                                solve_us,
                                                                                sig = %sw_p.signature_b58,
                                                                                "[SHRED INRAM-SVM GATE] Reverted in CoW RAM (<1ms); 0 lamports burned: {}",
                                                                                err
                                                                            );
                                                                        }
                                                                        InRamSvmOutcome::IncompleteState {
                                                                            reason,
                                                                            missing_keys,
                                                                            sim_us,
                                                                        } => {
                                                                            if !missing_keys
                                                                                .is_empty()
                                                                            {
                                                                                let st_ro =
                                                                                    store_ing
                                                                                        .read();
                                                                                enqueue_backfill_keys(
                                                                                    Some(
                                                                                        &backfill_tx_ing,
                                                                                    ),
                                                                                    &in_flight_bf_ing,
                                                                                    &st_ro,
                                                                                    &missing_keys,
                                                                                );
                                                                            }
                                                                            inram_sim_fb_ing
                                                                                .fetch_add(
                                                                                    1,
                                                                                    Ordering::Relaxed,
                                                                                );
                                                                            debug!(
                                                                                slot = shred_slot,
                                                                                sim_us,
                                                                                missing_cnt = missing_keys.len(),
                                                                                %route,
                                                                                reason = %reason,
                                                                                "[SHRED INRAM-SVM INCOMPLETE] Blocked unvalidated All-Pay Shred tx_swqos & queued backfill"
                                                                            );
                                                                        }
                                                                    }
                                                                    if !keep_swqos {
                                                                        dual.tx_swqos = None;
                                                                        dual.tx_swqos_vtx = None;
                                                                    }
                                                                }
                                                            }
                                                        }
                                                        let in_cooldown = route_cooldown_slots > 0
                                                            && route_cooldown_ing
                                                                .read()
                                                                .get(&route_pair_key)
                                                                .is_some_and(|&prev| {
                                                                    shred_slot
                                                                        < prev.saturating_add(
                                                                            route_cooldown_slots,
                                                                        )
                                                                });
                                                        let can_fund = |p: &SignedV0Payload| -> Option<(Vec<Pubkey>, u64)> {
                                                            let out_atas = collect_non_wsol_output_atas(
                                                                &snap, p, &payer_pk, &wsol_mint, eval_cfg.inline_close_wsol_ata,
                                                            );
                                                            let rent_needed = estimate_uncached_ata_rent_lamports(
                                                                &snap, p, &payer_pk, &wsol_mint, &atas_ing, eval_cfg.inline_close_wsol_ata,
                                                            );
                                                            let min_needed = required_native_sol_lamports(
                                                                min_sol_lamports,
                                                                rent_needed,
                                                                &p.opportunity,
                                                                &wsol_mint,
                                                                eval_cfg.inline_close_wsol_ata,
                                                            );
                                                            (cur_wal >= min_needed).then_some((out_atas, min_needed))
                                                        };

                                                        // Co-send SWQoS (EU Tier-1/Tier-2) and Jito `bundleOnly` (`G >= jito_min_gross_lamports`):
                                                        let mut shred_rail_sent = false;
                                                        let mut jito_rail_sent = false;
                                                        if !in_cooldown && swqos_on_shred {
                                                            if let (Some(tx_swqos), Some(ref rail), Some(swqos_iv)) =
                                                                (dual.tx_swqos, &swqos_ing, swqos_interval_ms)
                                                            {
                                                                if let Some((out_atas, _)) = can_fund(&tx_swqos) {
                                                                    if !slot_tx_budget_exhausted(
                                                                        &slot_tx_packed_ing,
                                                                        shred_slot,
                                                                        max_inflight_tx_per_slot,
                                                                    ) && try_claim_jito_interval(&last_swqos_ing, swqos_iv)
                                                                        && try_claim_slot_tx_budget(
                                                                            &slot_tx_packed_ing,
                                                                            shred_slot,
                                                                            max_inflight_tx_per_slot,
                                                                        )
                                                                    {
                                                                        shred_rail_sent = true;
                                                                        let rail_cl = Arc::clone(rail);
                                                                        let tel_cl = tel_ing.clone();
                                                                        let rec_cl = rec_ing.clone();
                                                                        let infl_cl = Arc::clone(&inflight_ing);
                                                                        let swqos_task_guard = ActiveCountGuard::new(
                                                                            Arc::clone(&shred_swqos_prio_ing),
                                                                        );
                                                                        let ofa_s_cl = Arc::clone(&ofa_sent_ing);
                                                                        let ofa_e_cl = Arc::clone(&ofa_err_ing);
                                                                        let swqos_sent_shred_cl = Arc::clone(&swqos_sent_shred_ing);
                                                                        let sim_cl = sim_http_ing.clone();
                                                                        let rpc_cl = rpc_url_ing.clone();
                                                                        let route_lbl = route.clone();
                                                                        let diag_cl = io_handle.clone();
                                                                        exec_handle_brain.spawn(async move {
                                                                            let _swqos_guard = swqos_task_guard;
                                                                            submit_erpc_swqos_and_record(
                                                                                rail_cl,
                                                                                diag_cl,
                                                                                tel_cl,
                                                                                rec_cl,
                                                                                infl_cl,
                                                                                ofa_s_cl,
                                                                                ofa_e_cl,
                                                                                Some(swqos_sent_shred_cl),
                                                                                sim_cl,
                                                                                rpc_cl,
                                                                                tx_swqos,
                                                                                "SHRED",
                                                                                route_lbl,
                                                                                shred_slot,
                                                                                solve_us,
                                                                                wsol_mint,
                                                                                out_atas,
                                                                            )
                                                                            .await;
                                                                        });
                                                                    }
                                                                }
                                                            }
                                                        }

                                                        if !shred_rail_sent && !in_cooldown {
                                                            if let (Some(tx_br), Some(ref br_cl)) =
                                                                (dual.tx_br, &br_cl_ing)
                                                            {
                                                                if let Some((out_atas, _)) = can_fund(&tx_br) {
                                                                    if !slot_tx_budget_exhausted(
                                                                        &slot_tx_packed_ing,
                                                                        shred_slot,
                                                                        max_inflight_tx_per_slot,
                                                                    ) && try_claim_jito_interval(&last_br_ing, shred_br_interval_ms)
                                                                        && try_claim_slot_tx_budget(
                                                                            &slot_tx_packed_ing,
                                                                            shred_slot,
                                                                            max_inflight_tx_per_slot,
                                                                        )
                                                                    {
                                                                        shred_rail_sent = true;
                                                                        let br_cl = br_cl.clone();
                                                                        let tel_cl = tel_ing.clone();
                                                                        let rec_cl = rec_ing.clone();
                                                                        let infl_cl = Arc::clone(&inflight_ing);
                                                                        http_submits_ing.fetch_add(1, Ordering::AcqRel);
                                                                        let http_guard = SubmitInflightGuard(Arc::clone(&http_submits_ing));
                                                                        let br_prio_task_guard = ActiveCountGuard::new(
                                                                            Arc::clone(&shred_br_prio_ing),
                                                                        );
                                                                        let ofa_s_cl = Arc::clone(&ofa_sent_ing);
                                                                        let ofa_e_cl = Arc::clone(&ofa_err_ing);
                                                                        let br_sent_shred_cl = Arc::clone(&br_sent_shred_ing);
                                                                        let sim_cl = sim_http_ing.clone();
                                                                        let rpc_cl = rpc_url_ing.clone();
                                                                        let route_lbl = route.clone();
                                                                        io_handle.spawn(async move {
                                                                            let _http_guard = http_guard;
                                                                            let _prio_guard = br_prio_task_guard;
                                                                            submit_blockrazor_and_record(
                                                                                &br_cl,
                                                                                &tel_cl,
                                                                                &rec_cl,
                                                                                &infl_cl,
                                                                                &ofa_s_cl,
                                                                                &ofa_e_cl,
                                                                                Some(&br_sent_shred_cl),
                                                                                sim_cl,
                                                                                rpc_cl,
                                                                                &tx_br,
                                                                                "SHRED",
                                                                                route_lbl,
                                                                                shred_slot,
                                                                                solve_us,
                                                                                wsol_mint,
                                                                                out_atas,
                                                                            )
                                                                            .await;
                                                                        });
                                                                    }
                                                                }
                                                            }
                                                        }

                                                        if (jito_bundle_only || !shred_rail_sent) && !in_cooldown {
                                                            if let Some(tx_jito) = dual.tx_jito {
                                                                if let Some((out_atas, _)) = can_fund(&tx_jito) {
                                                                    let jito_or_kol_armed = jito_direct_enabled
                                                                        || (ofa_client_opt.is_some()
                                                                            && OFA_LIVE_BUNDLE_SAFE.load(Ordering::Acquire));
                                                                    let jito_slot_ok = !(jito_direct_enabled
                                                                        && tx_jito.opportunity.relay_tip_lamports >= 1_000
                                                                        && leader_tracker_ing
                                                                            .as_deref()
                                                                            .and_then(|t| {
                                                                                t.is_jito_arrival_slot(
                                                                                    shred_slot,
                                                                                    shred_elapsed_ms,
                                                                                    slot_duration_ms,
                                                                                )
                                                                            })
                                                                            == Some(false));
                                                                    let slot_budget_ok = jito_bundle_only
                                                                        || (!slot_tx_budget_exhausted(
                                                                            &slot_tx_packed_ing,
                                                                            shred_slot,
                                                                            max_inflight_tx_per_slot,
                                                                        ) && try_claim_slot_tx_budget(
                                                                            &slot_tx_packed_ing,
                                                                            shred_slot,
                                                                            max_inflight_tx_per_slot,
                                                                        ));
                                                                    if !jito_slot_ok {
                                                                        jito_leader_skips_ing.fetch_add(1, Ordering::Relaxed);
                                                                    } else if jito_or_kol_armed
                                                                        && try_claim_jito_interval(&last_disp_ing, effective_rate_limit_ms)
                                                                        && slot_budget_ok
                                                                    {
                                                                        jito_rail_sent = true;
                                                                        let cl_opt = ofa_client_opt.map(Arc::clone);
                                                                        let tel_cl = tel_ing.clone();
                                                                        let rec_cl = rec_ing.clone();
                                                                        let infl_cl = Arc::clone(&inflight_ing);
                                                                        http_submits_ing.fetch_add(1, Ordering::AcqRel);
                                                                        let http_guard = SubmitInflightGuard(Arc::clone(&http_submits_ing));
                                                                        let ofa_s_cl = Arc::clone(&ofa_sent_ing);
                                                                        let ofa_e_cl = Arc::clone(&ofa_err_ing);
                                                                        let jito_http_opt = jito_http_ing.clone();
                                                                        let jito_pool_cl = Arc::clone(&jito_pool_ing);
                                                                        let jito_tips_cl = Arc::clone(&jito_tip_strs_ing);
                                                                        let leader_tracker_cl = leader_tracker_ing.clone();
                                                                        let jito_skips_cl = Arc::clone(&jito_leader_skips_ing);
                                                                        let sim_cl = sim_http_ing.clone();
                                                                        let rpc_cl = rpc_url_ing.clone();
                                                                        let route_lbl = route.clone();
                                                                        io_handle.spawn(async move {
                                                                            let _http_guard = http_guard;
                                                                            submit_jito_and_kolibrio_and_record(
                                                                                cl_opt.as_deref(),
                                                                                jito_http_opt.as_ref(),
                                                                                &jito_pool_cl,
                                                                                &jito_tips_cl,
                                                                                jito_direct_enabled,
                                                                                jito_bundle_only,
                                                                                jito_min_interval_ms,
                                                                                leader_tracker_cl.as_deref(),
                                                                                &jito_skips_cl,
                                                                                &tel_cl,
                                                                                &rec_cl,
                                                                                &infl_cl,
                                                                                &ofa_s_cl,
                                                                                &ofa_e_cl,
                                                                                sim_cl,
                                                                                rpc_cl,
                                                                                &tx_jito,
                                                                                "SHRED",
                                                                                route_lbl,
                                                                                shred_slot,
                                                                                solve_us,
                                                                                wsol_mint,
                                                                                out_atas,
                                                                            )
                                                                            .await;
                                                                        });
                                                                    }
                                                                }
                                                            }
                                                        }

                                                        if shred_rail_sent || jito_rail_sent {
                                                            let lock_keys = traded_pool_and_vault_keys(&snap, &dry_primary);
                                                            record_intra_slot_shred_locks(shred_slot, &lock_keys);
                                                            if pair_slot_dedup.len() > 2_048 {
                                                                pair_slot_dedup.clear();
                                                            }
                                                            pair_slot_dedup.insert(pair_sig, shred_slot);
                                                            record_dispatch_cooldowns(
                                                                &route_cooldown_ing,
                                                                Some(&shred_mint_cooldown_ing),
                                                                route_pair_key,
                                                                target_mint_opt,
                                                                shred_slot,
                                                                route_cooldown_slots,
                                                            );
                                                        }
                                                    } else {
                                                        shadow_sim_ing.fetch_add(1, Ordering::Relaxed);
                                                        arb_metrics::record_cycle(
                                                            dry_primary.opportunity.legs.len() as u8,
                                                        );
                                                        arb_metrics::record_latency(
                                                            solve_us as f64 / 1_000.0,
                                                        );
                                                        let client_sig_b58 = shred_sig_opt
                                                            .map(|s| bs58::encode(s).into_string())
                                                            .unwrap_or_default();
                                                        let realistic_p2_alt = {
                                                            let st_ro = store_ing.read();
                                                            static_alt_cache.get_or_build(
                                                                &snap,
                                                                &kamino_ing,
                                                                &wsol_mint,
                                                                &usdc_mint,
                                                                &payer_pk,
                                                                Some(&st_ro),
                                                                &cand_freq_ing,
                                                            )
                                                        };
                                                        let active_alts_snap = alts_ing
                                                            .load()
                                                            .active_lookup_accounts_at_slot(shred_slot);
                                                        let realistic_tx_bytes_opt = estimate_realistic_v0_tx_bytes(
                                                            &dry_primary.raw_tx_bytes,
                                                            &active_alts_snap,
                                                            &realistic_p2_alt,
                                                        );
                                                        let realistic_tx_bytes = realistic_tx_bytes_opt
                                                            .unwrap_or(dry_primary.raw_tx_bytes.len());
                                                        let fits_own_wsol_055 =
                                                            dry_primary.opportunity.borrow_mint == wsol_mint
                                                                && dry_primary.opportunity.flash_borrow_raw <= 55_000_000;
                                                        let pred_vaults = {
                                                            let st_ro = store_ing.read();
                                                            compute_predicted_post_swap_vaults_from_batch(
                                                                &decoded_batch,
                                                                &snap,
                                                                &st_ro,
                                                                max_slot_lag,
                                                                array_radius,
                                                            )
                                                            .into_iter()
                                                            .map(|(pk, pre, post)| format!("{}={}:{}", pk, pre, post))
                                                            .collect::<Vec<_>>()
                                                            .join(",")
                                                        };
                                                        let is_v1_wire =
                                                            dry_primary.raw_tx_bytes.first() == Some(&0x81);
                                                        let v1_frame_ok = is_v1_wire
                                                            && verify_v1_wire_frame(
                                                                &dry_primary.raw_tx_bytes,
                                                            )
                                                            .is_ok();
                                                        info!(
                                                            shred_slot,
                                                            %route,
                                                            client_sig = %client_sig_b58,
                                                            victim_built = victim_bundle_opt.is_some(),
                                                            borrow_raw = dry_primary.opportunity.flash_borrow_raw,
                                                            gross_raw = dry_primary.opportunity.gross_profit_raw,
                                                            expected_net_raw = dry_primary.opportunity.net_profit_raw,
                                                            prio_budget_lamports = dual.swqos_prio_budget_lamports,
                                                            own_wsol = dry_primary.opportunity.use_own_wsol,
                                                            fits_own_wsol_055,
                                                            tx_v1 = is_v1_wire,
                                                            v1_frame_ok,
                                                            wire_bytes = dry_primary.raw_tx_bytes.len(),
                                                            tx_v0_realistic_bytes = realistic_tx_bytes,
                                                            fits_1232 = realistic_tx_bytes <= MAX_TX_SIZE,
                                                            pred_vaults = %pred_vaults,
                                                            solve_us,
                                                            lock_wait_us = solve_prof.lock_wait_us,
                                                            overlay_us = solve_prof.overlay_us,
                                                            fx_us = solve_prof.fx_us,
                                                            route_scan_us = solve_prof.route_scan_hydrate_us,
                                                            opt_borrow_us = solve_prof.opt_borrow_us,
                                                            v0_build_us = solve_prof.v0_build_sign_us,
                                                            victim_build_us = solve_prof.victim_build_us,
                                                            routes_checked = solve_prof.routes_checked,
                                                            hydrated_misses = solve_prof.hydrated_misses,
                                                            candidates_cnt = solve_prof.candidates_cnt,
                                                            sig = %dry_primary.signature_b58,
                                                            "[SHRED PRE-BLOCK SHADOW] Solved 0-ULP pre-block backrun (0 HTTP sent)"
                                                        );
                                                        let dry_out_atas = collect_non_wsol_output_atas(
                                                            &snap, &dry_primary, &payer_pk, &wsol_mint, eval_cfg.inline_close_wsol_ata,
                                                        );
                                                        record_dispatch_and_maybe_queue_reconcile(
                                                            &tel_ing,
                                                            None,
                                                            None,
                                                            "shred_shadow",
                                                            true,
                                                            &dry_primary,
                                                            solve_us,
                                                            wsol_mint,
                                                            dry_out_atas,
                                                        );
                                                        let dry_sim_vtx = if dual.tx_swqos.is_some() {
                                                            dual.tx_swqos_vtx.as_ref()
                                                        } else if dual.tx_br.is_some() {
                                                            dual.tx_br_vtx.as_ref()
                                                        } else {
                                                            dual.tx_jito_vtx.as_ref()
                                                        };
                                                        let (_, dry_verdict) = run_dry_run_inram_svm_check(
                                                            inram_svm_ing.as_ref(),
                                                            &store_ing,
                                                            &alts_ing,
                                                            &dry_primary,
                                                            dry_sim_vtx,
                                                            dual.legacy_spl_cu_counts,
                                                            &route,
                                                            "SHRED",
                                                            shred_slot,
                                                            &mut last_dry_inram_ms,
                                                            &inram_sim_ok_ing,
                                                            &inram_sim_rej_ing,
                                                            &inram_sim_fb_ing,
                                                            Some(&backfill_tx_ing),
                                                            &in_flight_bf_ing,
                                                            victim_bundle_opt.as_ref(),
                                                            realistic_tx_bytes_opt,
                                                            &client_sig_b58,
                                                        );
                                                        if let DryInramVerdict::Ok {
                                                            outbound_cu_limit: dry_raw_cu,
                                                            ..
                                                        } = dry_verdict
                                                        {
                                                            if dual.tx_swqos.is_some() {
                                                                let dry_eff_cu = if !dry_primary.opportunity.use_own_wsol {
                                                                    let is_cp = matches!(
                                                                        dry_primary.opportunity.complexity,
                                                                        arb_b2b_engine::RouteComplexityClass::TwoHopCpmmOnly
                                                                    );
                                                                    if is_cp {
                                                                        dry_raw_cu.max(145_000)
                                                                    } else {
                                                                        dry_raw_cu.saturating_add(5_000).max(150_000)
                                                                    }
                                                                } else {
                                                                    dry_raw_cu
                                                                };
                                                                match reconcile_post_sim_swqos_prio_budget(
                                                                    dual.swqos_pricing,
                                                                    dry_eff_cu as u32,
                                                                    (f3_winsor_micro > 0).then_some(f3_winsor_micro),
                                                                ) {
                                                                    Some(rec_prio) if rec_prio != dual.swqos_prio_budget_lamports => {
                                                                        info!(
                                                                            slot = shred_slot,
                                                                            %route,
                                                                            pre_sim_prio = dual.swqos_prio_budget_lamports,
                                                                            post_sim_prio = rec_prio,
                                                                            outbound_cu_limit = dry_eff_cu,
                                                                            f3_winsor_micro,
                                                                            "[SHRED DRYRUN P90-RECONCILE] Post-LiteSVM CU reconciliation adjusted SWQoS priority budget"
                                                                        );
                                                                    }
                                                                    Some(_) => {}
                                                                    None => {
                                                                        shred_rej_p90_ing.fetch_add(1, Ordering::Relaxed);
                                                                        info!(
                                                                            slot = shred_slot,
                                                                            %route,
                                                                            outbound_cu_limit = dry_eff_cu,
                                                                            f3_winsor_micro,
                                                                            "[SHRED DRYRUN P90-RECONCILE] Exact post-LiteSVM p90_floor would exceed EV/cap in live mode"
                                                                        );
                                                                    }
                                                                }
                                                            }
                                                        }
                                                        if matches!(
                                                            dry_verdict,
                                                            DryInramVerdict::Ok { .. } | DryInramVerdict::Skipped
                                                        ) {
                                                            if pair_slot_dedup.len() > 2_048 {
                                                                pair_slot_dedup.clear();
                                                            }
                                                            pair_slot_dedup.insert(pair_sig, shred_slot);
                                                        }
                                                    }
                                                }
                                                }
                                            }
                                            }
                                            }
                                        }
                                    }
                                }
                                // Mark ShredDirtySet strictly AFTER PreBlockClientSwap evaluation (incl. geo short-circuit)!
                                {
                                    let st_ro = store_ing.read();
                                    mark_shred_dirty_guarded(
                                        &dirty_ing,
                                        &st_ro,
                                        &writable_watched,
                                        shred_slot,
                                        shred_sig8_u64,
                                    );
                                }
                                let merged_meta = match (pending_geyser_meta.take(), drained_meta) {
                                    (Some((s1, w1)), Some((s2, w2))) => Some((s1.max(s2), w1.max(w2))),
                                    (a, b) => a.or(b),
                                };
                                for pm in pending_geyser_mints.drain(..) {
                                    if !touched_mints.contains(&pm) {
                                        touched_mints.push(pm);
                                    }
                                }
                                let Some((bs, bw)) = merged_meta else {
                                    continue;
                                };
                                if touched_mints.is_empty() {
                                    continue;
                                }
                                // If more Shreds are still queued behind this one, defer Geyser eval
                                // to `BrainWake::GeyserFlush` so Shreds drain first with zero dropped mints.
                                if shred_q_ing.load(Ordering::Acquire) > 1 {
                                    pending_geyser_meta = Some((bs, bw));
                                    pending_geyser_mints.extend(touched_mints.drain(..));
                                    continue;
                                }
                                (snap, bs, bw)
                            }
                        };

                        // Differential Outbound OFA Dual/Multi-Rail Evaluation
                        let geyser_outbound_armed = geyser_send_enabled
                            && (dry_run
                                || ofa_ing.is_some()
                                || jito_direct_enabled
                                || (br_cl_ing.is_some() && !br_tips_ing.is_empty())
                                || swqos_ing.is_some());
                        if geyser_outbound_armed {
                            let ofa_client_opt = ofa_ing.as_ref().map(|(c, _)| c);
                            let ofa_mode = ofa_ing
                                .as_ref()
                                .map(|(_, m)| *m)
                                .unwrap_or(fallback_ofa_mode);
                            touched_mints.sort_unstable();
                            touched_mints.dedup();
                            if last_eval_slot_by_mint.len() > 4_096 {
                                last_eval_slot_by_mint.clear();
                            }
                            for mint in touched_mints.iter().copied() {
                                if last_eval_slot_by_mint.get(&mint).copied()
                                    == Some((batch_slot, batch_max_wv))
                                {
                                    continue;
                                }
                                if !dry_run
                                    && shred_mint_in_cooldown(
                                        &shred_mint_cooldown_ing,
                                        &mint,
                                        batch_slot,
                                        route_cooldown_slots,
                                    )
                                {
                                    continue;
                                }

                                if !dry_run {
                                    let rec_credits = session_rec_cred_ing
                                        .load(Ordering::Relaxed)
                                        .saturating_add(alt_rent_ing.load(Ordering::Relaxed));
                                    if session_equity_loss_limit_reached(
                                        &session_pnl_ing,
                                        effective_initial_equity_lamports(
                                            initial_equity_lamports,
                                            preboot_rec_rent_ing.load(Ordering::Relaxed),
                                        ),
                                        wal_lamports_ing.load(Ordering::Relaxed),
                                        own_wsol_bal_ing.load(Ordering::Relaxed),
                                        rec_credits,
                                        inflight_ing
                                            .load(Ordering::Relaxed)
                                            .saturating_add(alt_inflight_ing.load(Ordering::Acquire)),
                                        max_session_loss_lamports,
                                    ) {
                                        if !session_loss_alerted_ing.swap(true, Ordering::AcqRel) {
                                            error!("[RISK] max_session_loss_lamports reached; blocking Geyser live dispatch");
                                        }
                                        continue;
                                    }
                                    if let Ok(rm) = risk_ing.lock() {
                                        let (allowed, reason) = rm.can_trade();
                                        if !allowed {
                                            if !risk_halt_alerted_ing.swap(true, Ordering::AcqRel) {
                                                error!(reason, "[RISK] RiskManager halted trading; blocking Geyser live dispatch");
                                            }
                                            continue;
                                        }
                                    }
                                    if http_submits_ing.load(Ordering::Relaxed)
                                        >= MAX_CONCURRENT_HTTP_SUBMITS
                                        || geyser_presim_inflight_ing.load(Ordering::Relaxed)
                                            >= MAX_CONCURRENT_GEYSER_PRESIMS
                                    {
                                        continue;
                                    }
                                    let now_ms = now_mono_ms();
                                    let br_ready_for_geyser =
                                        shred_br_prio_ing.load(Ordering::Acquire) == 0
                                            && shred_q_ing.load(Ordering::Acquire) == 0
                                            && br_cl_ing.is_some()
                                            && !br_tips_ing.is_empty()
                                            && now_ms.saturating_sub(
                                                geyser_br_ing.load(Ordering::Relaxed),
                                            ) >= br_min_interval_ms
                                                .saturating_add(GEYSER_BR_PRIORITY_YIELD_MS);
                                    let swqos_ready_for_geyser = swqos_ing.is_some()
                                        && !slot_tx_budget_exhausted(
                                            &slot_tx_packed_ing,
                                            batch_slot,
                                            max_inflight_tx_per_slot,
                                        )
                                        && (!swqos_on_shred
                                            || (shred_swqos_prio_ing.load(Ordering::Acquire) == 0
                                                && shred_q_ing.load(Ordering::Acquire) == 0))
                                        && swqos_interval_ms.is_some_and(|iv| {
                                            now_ms.saturating_sub(
                                                last_swqos_ing.load(Ordering::Relaxed),
                                            ) >= iv
                                        });
                                    let ofa_ready = (ofa_client_opt.is_some()
                                        || jito_direct_enabled)
                                        && now_ms
                                            .saturating_sub(last_disp_ing.load(Ordering::Relaxed))
                                            >= effective_rate_limit_ms;
                                    if !br_ready_for_geyser && !swqos_ready_for_geyser && !ofa_ready {
                                        continue;
                                    }
                                }

                                let t0 = Instant::now();
                                let Some(bh_bytes) = global_confirmed_blockhash_cache()
                                    .load_fresh_with_ttl(batch_slot, 90, 45_000)
                                else {
                                    continue;
                                };
                                last_eval_slot_by_mint.insert(mint, (batch_slot, batch_max_wv));
                                let bh = Hash::new_from_array(bh_bytes);
                                let trigger = EvalTrigger::MintUpdated {
                                    mint,
                                    policy: B2bBidPolicy::SelfOriginatingOfa(ofa_mode),
                                };
                                mint_eval_ing.fetch_add(1, Ordering::Relaxed);
                                let mut eval_cfg = solver_cfg;
                                sync_live_own_wsol_into_solver_cfg(
                                    &mut eval_cfg,
                                    own_wsol_enabled,
                                    own_wsol_bal_ing.load(Ordering::Relaxed),
                                );
                                let swqos_build_enabled = if dry_run {
                                    swqos_cfg_enabled
                                } else {
                                    swqos_ing.is_some()
                                };
                                let mut swqos_cfg_geyser = pick_swqos_build_config(
                                    swqos_build_enabled,
                                    swqos_tip_enabled,
                                    swqos_min_tip_lamports,
                                    &swqos_tip_cursor_ing,
                                );
                                let tip_pk_opt = if relay_tipping_active {
                                    // Do not let Jito's market tip floor discard `< jito_tip_floor`
                                    // opportunities when autonomous 0-tip ERPC SWQoS is armed.
                                    eval_cfg.relay_tip_floor_lamports =
                                        effective_solver_relay_tip_floor(
                                            tip_floor_ing.load(Ordering::Relaxed),
                                            swqos_cfg_geyser.is_some(),
                                        );
                                    if tip_pks_ing.is_empty() {
                                        None
                                    } else {
                                        let idx = tip_cursor_ing.fetch_add(1, Ordering::Relaxed)
                                            % tip_pks_ing.len();
                                        Some(tip_pks_ing[idx])
                                    }
                                } else {
                                    None
                                };
                                let br_tip_opt = if !dry_run {
                                    pick_blockrazor_tip_account(
                                        br_cl_ing.as_ref(),
                                        &br_tips_ing,
                                        &br_cursor_ing,
                                    )
                                } else {
                                    None
                                };
                                let geyser_elapsed_ms = global_slot_elapsed_ms(batch_slot);
                                cand_freq_ing.record_mint_pool_hits(&snap, &mint);
                                let geyser_jito_confirmed = leader_tracker_ing
                                    .as_deref()
                                    .and_then(|t| t.is_jito_arrival_slot(batch_slot, geyser_elapsed_ms, slot_duration_ms))
                                    == Some(true);
                                let geyser_jito_ready = jito_direct_enabled
                                    && now_mono_ms().saturating_sub(last_disp_ing.load(Ordering::Relaxed))
                                        >= effective_rate_limit_ms
                                    && any_jito_endpoint_available(&jito_pool_ing, jito_min_interval_ms);
                                let geyser_br_policy: Option<(u64, u64)> = if br_zero_revert_fast {
                                    Some((2u64, BLOCKRAZOR_MAX_PRIORITY_FEE_LAMPORTS))
                                } else {
                                    leader_tracker_ing
                                        .as_deref()
                                        .map_or(Some(3u64), |t| {
                                            t.arrival_leader_br_ev_k(batch_slot, geyser_elapsed_ms, slot_duration_ms, false)
                                        })
                                        .map(|k_geo| {
                                            let eff_k = if geyser_jito_confirmed && geyser_jito_ready {
                                                k_geo.max(4)
                                            } else {
                                                k_geo
                                            };
                                            (eff_k, BLOCKRAZOR_GEYSER_MAX_PRIORITY_FEE_LAMPORTS)
                                        })
                                };
                                let global_prio_cap = if solver_cfg.max_priority_fee_lamports > 0 {
                                    solver_cfg.max_priority_fee_lamports
                                } else {
                                    BLOCKRAZOR_MAX_PRIORITY_FEE_LAMPORTS
                                };
                                let eff_geyser_swqos_cap = if geyser_swqos_max_prio_lamports > 0 {
                                    geyser_swqos_max_prio_lamports.min(global_prio_cap)
                                } else {
                                    BLOCKRAZOR_GEYSER_MAX_PRIORITY_FEE_LAMPORTS.min(global_prio_cap)
                                };
                                let geyser_swqos_policy: Option<(u64, u64)> =
                                    match leader_tracker_ing.as_deref() {
                                        Some(t) => t
                                            .arrival_leader_swqos_stage2a_policy(
                                                batch_slot,
                                                geyser_elapsed_ms,
                                                false,
                                                fail_closed_on_unknown_rtt,
                                                max_leader_rtt_ms,
                                                enforce_next_leader_on_last_slot,
                                            )
                                            .map(|k_bps| (k_bps, eff_geyser_swqos_cap)),
                                        None if fail_closed_on_unknown_rtt => None,
                                        None => Some((3u64, eff_geyser_swqos_cap)),
                                    };
                                if swqos_cfg_geyser.is_some() && geyser_swqos_policy.is_none() {
                                    leader_geo_skips_ing.fetch_add(1, Ordering::Relaxed);
                                    if tip_pk_opt.is_none() && br_tip_opt.is_none() {
                                        continue;
                                    }
                                }
                                let mut geyser_p90_micro_opt: Option<u64> = None;
                                if let Some(ref mut sc) = swqos_cfg_geyser {
                                    sc.policy_override = Some(geyser_swqos_policy);
                                    sc.max_priority_fee_lamports = Some(eff_geyser_swqos_cap);
                                    let geyser_touched_pools: &[u16] =
                                        if mint == wsol_mint || mint == usdc_mint {
                                            snap.bridge_pool_ids.as_slice()
                                        } else {
                                            snap.pools_by_mint
                                                .get(&mint)
                                                .map(|v| v.as_slice())
                                                .unwrap_or(&[])
                                        };
                                    let geyser_touched_pks: arb_b2b_engine::smallvec::SmallVec<[Pubkey; 16]> =
                                        geyser_touched_pools
                                            .iter()
                                            .take(16)
                                            .filter_map(|&pid| snap.pools.get(usize::from(pid)).map(|m| m.pool_pk))
                                            .collect();
                                    let (emp_win_bps, emp_samples) =
                                        win_rate_ing.query_for_pools(&geyser_touched_pks, false);
                                    let f_p90_micro_g = fee_oracle_ing
                                        .try_read()
                                        .map(|o| {
                                            o.winsorized_p90_micro_per_cu_for_pools_in_epoch(
                                                snap.epoch_id,
                                                batch_slot,
                                                geyser_touched_pools,
                                            )
                                        })
                                        .unwrap_or(0);
                                    let geyser_leader_meta = leader_tracker_ing
                                        .as_deref()
                                        .and_then(|t| {
                                            t.arrival_leader_client_meta(
                                                batch_slot,
                                                geyser_elapsed_ms,
                                                slot_duration_ms,
                                            )
                                        });
                                    let geyser_block_engine_ok = leader_tracker_ing
                                        .as_deref()
                                        .and_then(|t| {
                                            t.is_block_engine_capable_slot(
                                                batch_slot,
                                                geyser_elapsed_ms,
                                                slot_duration_ms,
                                            )
                                        })
                                        == Some(true);
                                    geyser_p90_micro_opt = (f_p90_micro_g > 0).then_some(f_p90_micro_g);
                                    sc.local_pool_p90_micro_per_cu = geyser_p90_micro_opt;
                                    sc.leader_block_engine_ok = geyser_block_engine_ok;
                                    sc.leader_client_kind = geyser_leader_meta
                                        .map(|m| m.kind)
                                        .unwrap_or(LeaderClientKind::Unknown);
                                    sc.tx_v1_egress_enabled = tx_v1_egress_enabled;
                                    sc.empirical_win_rate_bps = emp_win_bps;
                                    sc.empirical_sample_count = emp_samples;
                                    sc.inram_svm_cu_recalibration = inram_svm_ing
                                        .as_ref()
                                        .is_some_and(|s| {
                                            is_inram_svm_ready_for_router(s, router_program_id_opt)
                                        });
                                }
                                let stage2a_policy = Stage2aExecutionPolicy {
                                    min_gross_profit_lamports,
                                    min_gross_profit_own_wsol_lamports,
                                    whale_trap_gross_lamports,
                                    whale_trap_max_prio_lamports,
                                    defer_swqos_sign: !dry_run && inram_svm_ing.is_some(),
                                    ..Default::default()
                                };
                                let dual_opt = {
                                    let st_ro = store_ing.read();
                                    clamp_eval_cfg_to_live_kamino_vaults(
                                        &mut eval_cfg,
                                        &st_ro,
                                        &kamino_ing,
                                    );
                                    let alt_guard = alts_ing.load();
                                    solve_and_build_v0_multi_rail_stage2a(
                                        &trigger,
                                        &snap,
                                        &st_ro,
                                        &dirty_ing,
                                        &alt_guard,
                                        &[],
                                        bh,
                                        &kamino_ing,
                                        &payer_ing,
                                        &wsol_mint,
                                        &usdc_mint,
                                        &eval_cfg,
                                        max_slot_lag,
                                        array_radius,
                                        Some(&alt_miss_ing),
                                        tip_pk_opt,
                                        br_tip_opt,
                                        jitodontfront_enabled,
                                        Some(geyser_br_policy),
                                        swqos_cfg_geyser,
                                        router_program_id_opt,
                                        stage2a_policy,
                                    )
                                };
                                if let Some(mut dual) = dual_opt {
                                    let (primary_ref, primary_is_swqos) =
                                        if dry_run && swqos_cfg_enabled {
                                            if let Some(sw) = dual.tx_swqos.as_ref() {
                                                (sw, true)
                                            } else if let Some(j) = dual.tx_jito.as_ref() {
                                                (j, false)
                                            } else if let Some(b) = dual.tx_br.as_ref() {
                                                (b, false)
                                            } else {
                                                continue;
                                            }
                                        } else if let Some(j) = dual.tx_jito.as_ref() {
                                            (j, false)
                                        } else if let Some(b) = dual.tx_br.as_ref() {
                                            (b, false)
                                        } else if let Some(sw) = dual.tx_swqos.as_ref() {
                                            (sw, true)
                                        } else {
                                            continue;
                                        };
                                    cand_freq_ing.record_route_hit(&snap, &primary_ref.opportunity);
                                    let solve_us =
                                        u64::try_from(t0.elapsed().as_micros()).unwrap_or(u64::MAX);
                                    let route = format_route_label(&snap, primary_ref);
                                    if dry_run {
                                        let mut signed = primary_ref.clone();
                                        let mut dry_vtx_opt = if primary_is_swqos {
                                            dual.tx_swqos_vtx.clone()
                                        } else if dual.tx_jito.is_some() {
                                            dual.tx_jito_vtx.clone()
                                        } else {
                                            dual.tx_br_vtx.clone()
                                        };
                                        let (dry_inram_cal, _) = run_dry_run_inram_svm_check(
                                            inram_svm_ing.as_ref(),
                                            &store_ing,
                                            &alts_ing,
                                            &signed,
                                            dry_vtx_opt.as_ref(),
                                            dual.legacy_spl_cu_counts,
                                            &route,
                                            "GEYSER",
                                            signed.opportunity.detect_slot,
                                            &mut last_dry_inram_ms,
                                            &inram_sim_ok_ing,
                                            &inram_sim_rej_ing,
                                            &inram_sim_fb_ing,
                                            Some(&backfill_tx_ing),
                                            &in_flight_bf_ing,
                                            None,
                                            None,
                                            "",
                                        );
                                        if let (Some((_, _, proj_cu)), Some(ref mut dry_vtx)) =
                                            (dry_inram_cal, dry_vtx_opt.as_mut())
                                        {
                                            if max_outbound_cu_limit == 0
                                                || proj_cu <= u64::from(max_outbound_cu_limit)
                                            {
                                                let dry_prio_budget = if primary_is_swqos {
                                                    dual.swqos_prio_budget_lamports
                                                } else {
                                                    (u128::from(
                                                        signed.opportunity.calibrated_cu_limit,
                                                    ) * u128::from(
                                                        signed.opportunity.priority_micro_lamports,
                                                    ))
                                                    .div_ceil(1_000_000)
                                                        as u64
                                                };
                                                let _ = recalibrate_and_sign_payload(
                                                    &mut signed,
                                                    dry_vtx,
                                                    proj_cu as u32,
                                                    dry_prio_budget,
                                                    &payer_ing,
                                                );
                                            }
                                        }
                                        let out_atas = collect_non_wsol_output_atas(
                                            &snap, &signed, &payer_pk, &wsol_mint, eval_cfg.inline_close_wsol_ata,
                                        );
                                        record_dispatch_and_maybe_queue_reconcile(
                                            &tel_ing,
                                            None,
                                            None,
                                            ofa_client_opt
                                                .map(|c| c.channel_name())
                                                .unwrap_or("dry_run"),
                                            false,
                                            &signed,
                                            solve_us,
                                            wsol_mint,
                                            out_atas,
                                        );
                                        let wire_res = match ofa_client_opt {
                                            Some(ofa_client) => {
                                                ofa_client.prepare_wire_request(&signed, &ofa_mode).map(|_| ())
                                            }
                                            None => Ok(()),
                                        };
                                        if let Err(e) = wire_res {
                                            warn!(
                                                "[OFA DRY-RUN] Wire validation error: {}",
                                                arb_config::redact_url(&e.to_string())
                                            );
                                        } else {
                                            shadow_sim_ing.fetch_add(1, Ordering::Relaxed);
                                            arb_metrics::record_cycle(
                                                signed.opportunity.legs.len() as u8,
                                            );
                                            arb_metrics::record_latency(solve_us as f64 / 1_000.0);
                                            info!(
                                                slot = signed.opportunity.detect_slot,
                                                %route,
                                                borrow_raw = signed.opportunity.flash_borrow_raw,
                                                gross_raw = signed.opportunity.gross_profit_raw,
                                                net_raw = signed.opportunity.net_profit_raw,
                                                cu_limit = signed.opportunity.calibrated_cu_limit,
                                                priority_micro_lamports = signed.opportunity.priority_micro_lamports,
                                                wire_bytes = signed.raw_tx_bytes.len(),
                                                solve_us,
                                                sig = %signed.signature_b58,
                                                "[SHADOW SIM] Solved 0-ULP V0 + Stage-2A wire payload (DRY-RUN, 0 SOL spent, 0 HTTP sent)"
                                            );
                                            if simulate_in_dry_run
                                                && dry_sim_inflight_ing.load(Ordering::Relaxed) < 4
                                                && !tx_uses_shadow_alt(&signed.raw_tx_bytes)
                                            {
                                                let sim_b64_opt = if wal_lamports_ing
                                                    .load(Ordering::Relaxed)
                                                    >= min_sol_lamports
                                                    && wal_lamports_ing.load(Ordering::Relaxed) > 0
                                                {
                                                    if signed.raw_tx_bytes.first() == Some(&0x81) {
                                                        Some(resolve_v1_rpc_sim_base64(
                                                            &signed.raw_tx_bytes,
                                                            dry_vtx_opt.as_ref(),
                                                        ))
                                                    } else {
                                                        Some(signed.base64_tx.clone())
                                                    }
                                                } else if let Some(sim_pk) = sim_payer_override {
                                                    if signed.raw_tx_bytes.first() == Some(&0x81) {
                                                        dry_vtx_opt
                                                            .as_ref()
                                                            .and_then(|v| bincode::serialize(v).ok())
                                                            .filter(|b| b.len() <= MAX_TX_SIZE)
                                                            .and_then(|b| {
                                                                let mut twin_payload =
                                                                    signed.clone();
                                                                twin_payload.raw_tx_bytes = b;
                                                                rewrite_signed_v0_for_sim_payer(
                                                                    &twin_payload,
                                                                    payer_pk,
                                                                    sim_pk,
                                                                )
                                                            })
                                                            .or_else(|| {
                                                                Some(B64.encode(&signed.raw_tx_bytes))
                                                            })
                                                    } else {
                                                        rewrite_signed_v0_for_sim_payer(
                                                            &signed, payer_pk, sim_pk,
                                                        )
                                                    }
                                                } else {
                                                    None
                                                };
                                                if let Some(sim_b64) = sim_b64_opt {
                                                    struct SimInflightGuard(Arc<AtomicU64>);
                                                    impl Drop for SimInflightGuard {
                                                        fn drop(&mut self) {
                                                            self.0.fetch_sub(1, Ordering::Relaxed);
                                                        }
                                                    }
                                                    dry_sim_inflight_ing
                                                        .fetch_add(1, Ordering::Relaxed);
                                                    let infl_guard = SimInflightGuard(Arc::clone(
                                                        &dry_sim_inflight_ing,
                                                    ));
                                                    let sim_cl = sim_http_ing.clone();
                                                    let rpc_cl = rpc_url_ing.clone();
                                                    let pass_cl = Arc::clone(&onchain_sim_pass_ing);
                                                    let fail_cl = Arc::clone(&onchain_sim_fail_ing);
                                                    let detect_slot = signed.opportunity.detect_slot;
                                                    let cu_limit =
                                                        signed.opportunity.calibrated_cu_limit;
                                                    let net_raw = signed.opportunity.net_profit_raw;
                                                    let route_lbl = route.clone();
                                                    let inram_meta = dry_inram_cal;
                                                    // Dispatch async HTTP simulation onto off-brain Tokio I/O workers.
                                                    io_handle.spawn(async move {
                                                        let _guard = infl_guard;
                                                        let sim_res = tokio::time::timeout(
                                                            Duration::from_secs(3),
                                                            simulate_v0_rpc_opts(
                                                                &sim_cl,
                                                                &rpc_cl,
                                                                &sim_b64,
                                                                cu_limit,
                                                                true,
                                                                Some(detect_slot),
                                                                3,
                                                                18,
                                                            ),
                                                        )
                                                        .await;
                                                        match sim_res {
                                                            Ok(Ok(units)) => {
                                                                pass_cl
                                                                    .fetch_add(1, Ordering::Relaxed);
                                                                let headroom_bps = if units > 0 {
                                                                    ((u128::from(cu_limit).saturating_sub(u128::from(units))) * 10_000 / u128::from(units)) as u64
                                                                } else {
                                                                    0
                                                                };
                                                                info!(
                                                                    slot = detect_slot,
                                                                    route = %route_lbl,
                                                                    rpc_units_consumed = units,
                                                                    outbound_cu_limit = cu_limit,
                                                                    headroom_bps,
                                                                    litesvm_cu = inram_meta.map(|m| m.0),
                                                                    est_mainnet_cu = inram_meta.map(|m| m.1),
                                                                    net_raw,
                                                                    "[SHADOW ON-CHAIN SIM PASS] Mainnet SVM simulateTransaction succeeded (0 SOL spent)"
                                                                );
                                                            }
                                                            Ok(Err(e)) => {
                                                                fail_cl
                                                                    .fetch_add(1, Ordering::Relaxed);
                                                                info!(
                                                                    slot = detect_slot,
                                                                    route = %route_lbl,
                                                                    outbound_cu_limit = cu_limit,
                                                                    litesvm_cu = inram_meta.map(|m| m.0),
                                                                    net_raw,
                                                                    "[SHADOW ON-CHAIN SIM REJECT] Mainnet SVM simulateTransaction result: {}",
                                                                    arb_config::redact_url(&e.to_string())
                                                                );
                                                            }
                                                            Err(_) => {
                                                                fail_cl
                                                                    .fetch_add(1, Ordering::Relaxed);
                                                                info!(
                                                                    slot = detect_slot,
                                                                    route = %route_lbl,
                                                                    net_raw,
                                                                    "[SHADOW ON-CHAIN SIM REJECT] Mainnet SVM simulateTransaction result: RPC timeout (>3s)"
                                                                );
                                                            }
                                                        }
                                                    });
                                                } else {
                                                    warn!(
                                                        "[SHADOW ON-CHAIN SIM] sim_b64 compilation returned None (slot={}, wire_bytes={})",
                                                        signed.opportunity.detect_slot,
                                                        signed.raw_tx_bytes.len()
                                                    );
                                                }
                                            }
                                        }
                                    } else {
                                        let jito_presim_required =
                                            simulate_before_send && !has_revert_protected_relay;
                                        let mut jito_dispatched = false;
                                        let detect_slot = primary_ref.opportunity.detect_slot;
                                        let route_pair_key = (
                                            primary_ref.opportunity.legs.first().map_or(0, |l| l.pool_id),
                                            primary_ref.opportunity.legs.last().map_or(0, |l| l.pool_id),
                                        );
                                        if route_cooldown_slots > 0
                                            && route_cooldown_ing.read().get(&route_pair_key).is_some_and(
                                                |&prev_slot| {
                                                    detect_slot
                                                        < prev_slot.saturating_add(route_cooldown_slots)
                                                },
                                            )
                                        {
                                            debug!(
                                                slot = detect_slot,
                                                ?route_pair_key,
                                                "[COOLDOWN] Skipping route pair within route_cooldown_slots"
                                            );
                                            continue;
                                        }
                                        observe_slot_first_seen(detect_slot);
                                        let leg_cnt = primary_ref.opportunity.legs.len() as u8;
                                        live_cands_ing.fetch_add(1, Ordering::Relaxed);
                                        arb_metrics::record_cycle(leg_cnt);
                                        arb_metrics::record_latency(solve_us as f64 / 1_000.0);
                                        let cur_wal = wal_lamports_ing.load(Ordering::Relaxed);
                                        let opp_gross_l = gross_lamports_for_opp(
                                            &primary_ref.opportunity,
                                            &wsol_mint,
                                            &eval_cfg,
                                        );
                                        let jito_or_br_only = geyser_jito_only_gross_lamports > 0
                                            && opp_gross_l >= geyser_jito_only_gross_lamports;
                                        if jito_or_br_only {
                                            dual.tx_swqos = None;
                                            dual.tx_swqos_vtx = None;
                                        }
                                        let yield_to_shred_swqos = swqos_on_shred
                                            && (shred_q_ing.load(Ordering::Acquire) > 0
                                                || shred_swqos_prio_ing.load(Ordering::Acquire)
                                                    > 0);
                                        let now_sw_ms = now_mono_ms();
                                        let rail_is_funded = |p: &SignedV0Payload| -> bool {
                                            let rent_needed = estimate_uncached_ata_rent_lamports(
                                                &snap, p, &payer_pk, &wsol_mint, &atas_ing, eval_cfg.inline_close_wsol_ata,
                                            );
                                            cur_wal
                                                >= required_native_sol_lamports(
                                                    min_sol_lamports,
                                                    rent_needed,
                                                    &p.opportunity,
                                                    &wsol_mint,
                                                    eval_cfg.inline_close_wsol_ata,
                                                )
                                        };
                                        let swqos_prechecks_ok = !jito_or_br_only
                                            && swqos_ing.is_some()
                                            && !yield_to_shred_swqos
                                            && !slot_tx_budget_exhausted(
                                                &slot_tx_packed_ing,
                                                detect_slot,
                                                max_inflight_tx_per_slot,
                                            )
                                            && swqos_interval_ms.is_some_and(|iv| {
                                                now_sw_ms.saturating_sub(
                                                    last_swqos_ing.load(Ordering::Relaxed),
                                                ) >= iv
                                            })
                                            && geyser_presim_inflight_ing.load(Ordering::Relaxed)
                                                < MAX_CONCURRENT_GEYSER_PRESIMS
                                            && dual.tx_swqos.as_ref().is_some_and(&rail_is_funded);
                                        let exclusive_zero_revert_mode =
                                            jito_or_br_only || dual.tx_swqos.is_none();
                                        static LAST_SYNCED_ABS_GEN: AtomicU64 = AtomicU64::new(0);
                                        let mut geyser_inram_passed_units_jito: Option<(u64, u64)> = None;
                                        let mut geyser_inram_passed_units_br: Option<(u64, u64)> = None;
                                        let mut geyser_inram_passed_units_swqos: Option<(u64, u64)> = None;
                                        let geyser_inram_attempted_br = false;
                                        let mut geyser_inram_attempted_swqos = false;
                                        if swqos_prechecks_ok {
                                            if let Some(ref sim) = inram_svm_ing {
                                                let cur_gen = RPC_CONFIRMED_ABSENT_GEN.load(Ordering::Acquire);
                                                if cur_gen != LAST_SYNCED_ABS_GEN.load(Ordering::Relaxed) {
                                                    sim.sync_verified_absent_set(&global_rpc_confirmed_absent_pks().read());
                                                    LAST_SYNCED_ABS_GEN.store(cur_gen, Ordering::Relaxed);
                                                }
                                                if is_inram_svm_ready_for_router(
                                                    sim,
                                                    router_program_id_opt,
                                                ) {
                                                    let target_kind: Option<(bool, bool)> = if dual
                                                        .tx_swqos
                                                        .as_ref()
                                                        .is_some_and(&rail_is_funded)
                                                    {
                                                        geyser_inram_attempted_swqos = true;
                                                        Some((true, false))
                                                    } else {
                                                        None
                                                    };
                                                if let Some((target_is_swqos, target_is_br)) = target_kind {
                                                    let (pre_out, target_sig_b58) = {
                                                        let st_guard = store_ing.read();
                                                        let alt_tables = alts_ing
                                                            .load()
                                                            .active_lookup_accounts_at_slot(detect_slot);
                                                        if target_is_swqos {
                                                            let sig_lbl = dual
                                                                .tx_swqos
                                                                .as_ref()
                                                                .map(|p| p.signature_b58.clone())
                                                                .unwrap_or_default();
                                                            let out = if let Some(ref vtx) = dual.tx_swqos_vtx {
                                                                sim.simulate_v0_from_store_with_payer_lamports(
                                                                    vtx,
                                                                    &st_guard,
                                                                    &alt_tables,
                                                                    SIM_MEASURE_CU_CAP,
                                                                    cur_wal,
                                                                )
                                                            } else {
                                                                let sw = dual.tx_swqos.as_ref().unwrap();
                                                                sim.simulate_v0_bytes_from_store_with_payer_lamports(
                                                                    &sw.raw_tx_bytes,
                                                                    &st_guard,
                                                                    &alt_tables,
                                                                    SIM_MEASURE_CU_CAP,
                                                                    cur_wal,
                                                                )
                                                            };
                                                            (out, sig_lbl)
                                                        } else if target_is_br {
                                                            let br = dual.tx_br.as_ref().unwrap();
                                                            let out = if let Some(ref vtx) = dual.tx_br_vtx {
                                                                sim.simulate_v0_from_store_with_payer_lamports(
                                                                    vtx,
                                                                    &st_guard,
                                                                    &alt_tables,
                                                                    SIM_MEASURE_CU_CAP,
                                                                    cur_wal,
                                                                )
                                                            } else {
                                                                sim.simulate_v0_bytes_from_store_with_payer_lamports(
                                                                    &br.raw_tx_bytes,
                                                                    &st_guard,
                                                                    &alt_tables,
                                                                    SIM_MEASURE_CU_CAP,
                                                                    cur_wal,
                                                                )
                                                            };
                                                            (out, br.signature_b58.clone())
                                                        } else {
                                                            let jito = dual.tx_jito.as_ref().unwrap();
                                                            let out = if let Some(ref vtx) = dual.tx_jito_vtx {
                                                                sim.simulate_v0_from_store_with_payer_lamports(
                                                                    vtx,
                                                                    &st_guard,
                                                                    &alt_tables,
                                                                    SIM_MEASURE_CU_CAP,
                                                                    cur_wal,
                                                                )
                                                            } else {
                                                                sim.simulate_v0_bytes_from_store_with_payer_lamports(
                                                                    &jito.raw_tx_bytes,
                                                                    &st_guard,
                                                                    &alt_tables,
                                                                    SIM_MEASURE_CU_CAP,
                                                                    cur_wal,
                                                                )
                                                            };
                                                            (out, jito.signature_b58.clone())
                                                        }
                                                    };
                                                    match pre_out {
                                                        InRamSvmOutcome::Ok { units_consumed, sim_us } => {
                                                            let (est_mainnet_cu, outbound_cu_limit) =
                                                                project_mainnet_cu_limit(
                                                                    units_consumed,
                                                                    dual.legacy_spl_cu_counts,
                                                                    sim.uses_legacy_bundled_tokenkeg(),
                                                                );
                                                            if max_outbound_cu_limit > 0
                                                                && outbound_cu_limit
                                                                    > u64::from(max_outbound_cu_limit)
                                                            {
                                                                inram_sim_rej_ing.fetch_add(1, Ordering::Relaxed);
                                                                simgate_abort_ing.fetch_add(1, Ordering::Relaxed);
                                                                geyser_presim_rej_ing.fetch_add(1, Ordering::Relaxed);
                                                                tel_ing.record_solve_us(solve_us);
                                                                warn!(
                                                                    slot = detect_slot,
                                                                    litesvm_cu = units_consumed,
                                                                    est_mainnet_cu,
                                                                    outbound_cu_limit,
                                                                    max_outbound_cu_limit,
                                                                    %route,
                                                                    "[GEYSER INRAM-SVM CU-CAP] Projected outbound_cu_limit exceeds max_outbound_cu_limit; dropping TX"
                                                                );
                                                                continue;
                                                            }
                                                            if target_is_swqos {
                                                                let Some(reconciled_prio_g) =
                                                                    reconcile_post_sim_swqos_prio_budget(
                                                                        dual.swqos_pricing,
                                                                        outbound_cu_limit as u32,
                                                                        geyser_p90_micro_opt,
                                                                    )
                                                                else {
                                                                    inram_sim_rej_ing.fetch_add(1, Ordering::Relaxed);
                                                                    simgate_abort_ing.fetch_add(1, Ordering::Relaxed);
                                                                    geyser_presim_rej_ing.fetch_add(1, Ordering::Relaxed);
                                                                    tel_ing.record_solve_us(solve_us);
                                                                    warn!(
                                                                        slot = detect_slot,
                                                                        outbound_cu_limit,
                                                                        p90_micro = geyser_p90_micro_opt.unwrap_or(0),
                                                                        %route,
                                                                        "[GEYSER INRAM-SVM P90-RECONCILE] Exact post-sim p90_floor exceeds EV/cap; dropping TX"
                                                                    );
                                                                    continue;
                                                                };
                                                                if let (Some(ref mut sw_p), Some(ref mut sw_vtx)) =
                                                                    (dual.tx_swqos.as_mut(), dual.tx_swqos_vtx.as_mut())
                                                                {
                                                                    if !recalibrate_and_sign_payload(
                                                                        sw_p,
                                                                        sw_vtx,
                                                                        outbound_cu_limit as u32,
                                                                        reconciled_prio_g,
                                                                        &payer_ing,
                                                                    ) {
                                                                        inram_sim_rej_ing.fetch_add(1, Ordering::Relaxed);
                                                                        simgate_abort_ing.fetch_add(1, Ordering::Relaxed);
                                                                        geyser_presim_rej_ing.fetch_add(1, Ordering::Relaxed);
                                                                        tel_ing.record_solve_us(solve_us);
                                                                        continue;
                                                                    }
                                                                }
                                                                inram_sim_ok_ing.fetch_add(1, Ordering::Relaxed);
                                                                geyser_inram_passed_units_swqos =
                                                                    Some((units_consumed, sim_us));
                                                            } else if target_is_br {
                                                                inram_sim_ok_ing.fetch_add(1, Ordering::Relaxed);
                                                                geyser_inram_passed_units_br =
                                                                    Some((units_consumed, sim_us));
                                                            } else {
                                                                inram_sim_ok_ing.fetch_add(1, Ordering::Relaxed);
                                                                geyser_inram_passed_units_jito =
                                                                    Some((units_consumed, sim_us));
                                                            }
                                                        }
                                                        InRamSvmOutcome::RuntimeError { err, sim_us } => {
                                                            inram_sim_rej_ing.fetch_add(1, Ordering::Relaxed);
                                                            simgate_abort_ing.fetch_add(1, Ordering::Relaxed);
                                                            geyser_presim_rej_ing.fetch_add(1, Ordering::Relaxed);
                                                            tel_ing.record_solve_us(solve_us);
                                                            warn!(
                                                                slot = detect_slot,
                                                                sim_us,
                                                                %route,
                                                                solve_us,
                                                                sig = %target_sig_b58,
                                                                "[GEYSER INRAM-SVM GATE] Reverted in RAM (<0.5ms); preserved Jito & BlockRazor/SWQoS tokens: {}",
                                                                err
                                                            );
                                                            continue;
                                                        }
                                                        InRamSvmOutcome::IncompleteState {
                                                            reason,
                                                            missing_keys,
                                                            sim_us,
                                                        } => {
                                                            if !missing_keys.is_empty() {
                                                                let st_ro = store_ing.read();
                                                                enqueue_backfill_keys(
                                                                    Some(&backfill_tx_ing),
                                                                    &in_flight_bf_ing,
                                                                    &st_ro,
                                                                    &missing_keys,
                                                                );
                                                            }
                                                            inram_sim_fb_ing.fetch_add(1, Ordering::Relaxed);
                                                            info!(
                                                                slot = detect_slot,
                                                                sim_us,
                                                                missing_cnt = missing_keys.len(),
                                                                reason = %reason,
                                                                sig = %target_sig_b58,
                                                                "[GEYSER INRAM-SVM INCOMPLETE] Queued backfill; firing 0-risk tx_jito; tx_br/tx_swqos fall back to 0-retry RPC sim"
                                                            );
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                        }

                                        let mut geyser_br_sent = false;
                                        if exclusive_zero_revert_mode {
                                            // Priority Zero-Revert-Cost Rail 2 (`tx_br` BlockRazor sandwichMitigation) before Jito!
                                            if let (Some(tx_br), Some(ref br_cl)) =
                                                (dual.tx_br.take(), &br_cl_ing)
                                            {
                                                if br_zero_revert_fast {
                                                    let out_atas = collect_non_wsol_output_atas(
                                                        &snap, &tx_br, &payer_pk, &wsol_mint, eval_cfg.inline_close_wsol_ata,
                                                    );
                                                    let rent_needed = estimate_uncached_ata_rent_lamports(
                                                        &snap, &tx_br, &payer_pk, &wsol_mint, &atas_ing, eval_cfg.inline_close_wsol_ata,
                                                    );
                                                    let min_needed_sol = required_native_sol_lamports(
                                                        min_sol_lamports,
                                                        rent_needed,
                                                        &tx_br.opportunity,
                                                        &wsol_mint,
                                                        eval_cfg.inline_close_wsol_ata,
                                                    );
                                                    if cur_wal >= min_needed_sol
                                                        && shred_q_ing.load(Ordering::Acquire) == 0
                                                        && shred_br_prio_ing.load(Ordering::Acquire) == 0
                                                        && !slot_tx_budget_exhausted(
                                                            &slot_tx_packed_ing,
                                                            detect_slot,
                                                            max_inflight_tx_per_slot,
                                                        )
                                                        && try_claim_blockrazor_for_geyser(
                                                            &geyser_br_ing,
                                                            &shred_br_prio_ing,
                                                            &shred_q_ing,
                                                            br_min_interval_ms,
                                                            GEYSER_BR_PRIORITY_YIELD_MS,
                                                        )
                                                        && try_claim_slot_tx_budget(
                                                            &slot_tx_packed_ing,
                                                            detect_slot,
                                                            max_inflight_tx_per_slot,
                                                        )
                                                    {
                                                        geyser_br_sent = true;
                                                        record_dispatch_cooldowns(
                                                            &route_cooldown_ing,
                                                            None,
                                                            route_pair_key,
                                                            None,
                                                            detect_slot,
                                                            route_cooldown_slots,
                                                        );
                                                        let br_cl = br_cl.clone();
                                                        let tel_cl = tel_ing.clone();
                                                        let rec_cl = rec_ing.clone();
                                                        let infl_cl = Arc::clone(&inflight_ing);
                                                        http_submits_ing.fetch_add(1, Ordering::AcqRel);
                                                        let http_guard = SubmitInflightGuard(Arc::clone(&http_submits_ing));
                                                        let ofa_sent_cl = Arc::clone(&ofa_sent_ing);
                                                        let ofa_err_cl = Arc::clone(&ofa_err_ing);
                                                        let br_sent_geyser_cl = Arc::clone(&br_sent_geyser_ing);
                                                        let sim_cl = sim_http_ing.clone();
                                                        let rpc_cl = rpc_url_ing.clone();
                                                        let route_lbl = route.clone();
                                                        io_handle.spawn(async move {
                                                            let _http_guard = http_guard;
                                                            submit_blockrazor_and_record(
                                                                &br_cl,
                                                                &tel_cl,
                                                                &rec_cl,
                                                                &infl_cl,
                                                                &ofa_sent_cl,
                                                                &ofa_err_cl,
                                                                Some(&br_sent_geyser_cl),
                                                                sim_cl,
                                                                rpc_cl,
                                                                &tx_br,
                                                                "GEYSER",
                                                                route_lbl,
                                                                detect_slot,
                                                                solve_us,
                                                                wsol_mint,
                                                                out_atas,
                                                            )
                                                            .await;
                                                        });
                                                    } else {
                                                        dual.tx_br = Some(tx_br);
                                                    }
                                                } else {
                                                    dual.tx_br = Some(tx_br);
                                                }
                                            }
                                        }

                                        // Rail 1 (`tx_jito`): fire IMMEDIATELY at 0 ms ONLY in zero-revert mode & never concurrently with `tx_br`/`tx_swqos`.
                                        if let Some(tx_jito) = dual.tx_jito.filter(|_| exclusive_zero_revert_mode && !geyser_br_sent) {
                                            let out_atas = collect_non_wsol_output_atas(
                                                &snap, &tx_jito, &payer_pk, &wsol_mint, eval_cfg.inline_close_wsol_ata,
                                            );
                                            let rent_needed = estimate_uncached_ata_rent_lamports(
                                                &snap, &tx_jito, &payer_pk, &wsol_mint, &atas_ing, eval_cfg.inline_close_wsol_ata,
                                            );
                                            let min_needed_sol = required_native_sol_lamports(
                                                min_sol_lamports,
                                                rent_needed,
                                                &tx_jito.opportunity,
                                                &wsol_mint,
                                                eval_cfg.inline_close_wsol_ata,
                                            );
                                            if cur_wal < min_needed_sol {
                                                warn!(
                                                    "[WALLET] Skipping live Jito TX: {} lamports < required {} (min_hub {} + rent {})",
                                                    cur_wal, min_needed_sol, min_sol_lamports, rent_needed
                                                );
                                                io_handle.spawn(simulate_v0_post_send_diag(
                                                    sim_http_ing.clone(),
                                                    rpc_url_ing.clone(),
                                                    tx_jito.base64_tx.clone(),
                                                    tx_jito.signature_b58.clone(),
                                                    "GEYSER-DIAG",
                                                    route.clone(),
                                                    detect_slot,
                                                    tx_jito.opportunity.calibrated_cu_limit,
                                                    tx_jito.opportunity.relay_tip_lamports,
                                                    tx_jito.opportunity.net_profit_raw,
                                                ));
                                            } else {
                                                let jito_or_kol_armed = jito_direct_enabled
                                                    || (ofa_client_opt.is_some()
                                                        && OFA_LIVE_BUNDLE_SAFE
                                                            .load(Ordering::Acquire));
                                                let jito_slot_ok = !(jito_direct_enabled
                                                    && tx_jito.opportunity.relay_tip_lamports >= 1_000
                                                    && leader_tracker_ing
                                                        .as_deref()
                                                        .and_then(|t| {
                                                            t.is_jito_arrival_slot(
                                                                batch_slot,
                                                                geyser_elapsed_ms,
                                                                slot_duration_ms,
                                                            )
                                                        })
                                                        == Some(false));
                                                if !jito_slot_ok {
                                                    jito_leader_skips_ing
                                                        .fetch_add(1, Ordering::Relaxed);
                                                } else if jito_or_kol_armed
                                                    && !slot_tx_budget_exhausted(
                                                        &slot_tx_packed_ing,
                                                        detect_slot,
                                                        max_inflight_tx_per_slot,
                                                    )
                                                    && try_claim_jito_interval(
                                                        &last_disp_ing,
                                                        effective_rate_limit_ms,
                                                    )
                                                    && try_claim_slot_tx_budget(
                                                        &slot_tx_packed_ing,
                                                        detect_slot,
                                                        max_inflight_tx_per_slot,
                                                    )
                                                {
                                                    record_dispatch_cooldowns(
                                                        &route_cooldown_ing,
                                                        None,
                                                        route_pair_key,
                                                        None,
                                                        detect_slot,
                                                        route_cooldown_slots,
                                                    );
                                                    let client_cl = ofa_client_opt.map(Arc::clone);
                                                    let jito_http_opt = jito_http_ing.clone();
                                                    let jito_pool_cl = Arc::clone(&jito_pool_ing);
                                                    let jito_tips_cl = Arc::clone(&jito_tip_strs_ing);
                                                    let leader_tracker_cl = leader_tracker_ing.clone();
                                                    let jito_skips_cl =
                                                        Arc::clone(&jito_leader_skips_ing);
                                                    let tel_cl = tel_ing.clone();
                                                    let rec_cl = rec_ing.clone();
                                                    let infl_cl = Arc::clone(&inflight_ing);
                                                    let ofa_sent_cl = Arc::clone(&ofa_sent_ing);
                                                    let ofa_err_cl = Arc::clone(&ofa_err_ing);
                                                    let sim_cl = sim_http_ing.clone();
                                                    let rpc_cl = rpc_url_ing.clone();
                                                    let route_lbl = route.clone();
                                                    let jito_pre_units = geyser_inram_passed_units_jito;
                                                    let sg_pass_jito = Arc::clone(&simgate_pass_ing);
                                                    let sg_abort_jito = Arc::clone(&simgate_abort_ing);
                                                    let sg_stale_jito = Arc::clone(&simgate_stale_ing);
                                                    jito_dispatched = true;
                                                    http_submits_ing.fetch_add(1, Ordering::AcqRel);
                                                    let http_guard = SubmitInflightGuard(Arc::clone(
                                                        &http_submits_ing,
                                                    ));
                                                    io_handle.spawn(async move {
                                                        let _http_guard = http_guard;
                                                        if jito_presim_required && jito_pre_units.is_none() {
                                                            let sim_t0 = Instant::now();
                                                            match simulate_v0_rpc(
                                                                &sim_cl,
                                                                &rpc_cl,
                                                                &tx_jito.base64_tx,
                                                                tx_jito.opportunity.calibrated_cu_limit,
                                                                Some(detect_slot),
                                                                simgate_retry_ms,
                                                            )
                                                            .await
                                                            {
                                                                Ok(_) => {
                                                                    let sim_us = u64::try_from(sim_t0.elapsed().as_micros()).unwrap_or(u64::MAX);
                                                                    if sim_us > GEYSER_BR_MAX_PRESIM_US {
                                                                        return;
                                                                    }
                                                                    sg_pass_jito.fetch_add(1, Ordering::Relaxed);
                                                                }
                                                                Err(SimGateFailure::StaleRpcMinContextSlot { .. }) => {
                                                                    sg_stale_jito.fetch_add(1, Ordering::Relaxed);
                                                                    return;
                                                                }
                                                                Err(SimGateFailure::Other(_)) => {
                                                                    sg_abort_jito.fetch_add(1, Ordering::Relaxed);
                                                                    tel_cl.record_solve_us(solve_us);
                                                                    return;
                                                                }
                                                            }
                                                        }
                                                        submit_jito_and_kolibrio_and_record(
                                                            client_cl.as_deref(),
                                                            jito_http_opt.as_ref(),
                                                            &jito_pool_cl,
                                                            &jito_tips_cl,
                                                            jito_direct_enabled,
                                                            jito_bundle_only,
                                                            jito_min_interval_ms,
                                                            leader_tracker_cl.as_deref(),
                                                            &jito_skips_cl,
                                                            &tel_cl,
                                                            &rec_cl,
                                                            &infl_cl,
                                                            &ofa_sent_cl,
                                                            &ofa_err_cl,
                                                            sim_cl,
                                                            rpc_cl,
                                                            &tx_jito,
                                                            "GEYSER",
                                                            route_lbl,
                                                            detect_slot,
                                                            solve_us,
                                                            wsol_mint,
                                                            out_atas,
                                                        )
                                                        .await;
                                                    });
                                                }
                                            }
                                        }

                                        // Rail 2 (`tx_br`): conditional parallel/fallback dispatch ONLY in exclusive zero-revert mode when not already dispatched.
                                        if let (Some(tx_br), Some(ref br_cl)) =
                                            (dual.tx_br.filter(|_| exclusive_zero_revert_mode && !jito_dispatched && !geyser_br_sent), &br_cl_ing)
                                        {
                                            let out_atas = collect_non_wsol_output_atas(
                                                &snap, &tx_br, &payer_pk, &wsol_mint, eval_cfg.inline_close_wsol_ata,
                                            );
                                            let rent_needed = estimate_uncached_ata_rent_lamports(
                                                &snap, &tx_br, &payer_pk, &wsol_mint, &atas_ing, eval_cfg.inline_close_wsol_ata,
                                            );
                                            let min_needed_sol = required_native_sol_lamports(
                                                min_sol_lamports,
                                                rent_needed,
                                                &tx_br.opportunity,
                                                &wsol_mint,
                                                eval_cfg.inline_close_wsol_ata,
                                            );
                                            if cur_wal >= min_needed_sol {
                                                if shred_q_ing.load(Ordering::Acquire) > 0
                                                    || shred_br_prio_ing.load(Ordering::Acquire) > 0
                                                {
                                                    geyser_br_yield_ing
                                                        .fetch_add(1, Ordering::Relaxed);
                                                } else if now_mono_ms().saturating_sub(
                                                    geyser_br_ing.load(Ordering::Relaxed),
                                                ) >= br_min_interval_ms
                                                    && geyser_presim_inflight_ing
                                                        .load(Ordering::Relaxed)
                                                        < MAX_CONCURRENT_GEYSER_PRESIMS
                                                {
                                                    geyser_presim_inflight_ing
                                                        .fetch_add(1, Ordering::AcqRel);
                                                    let presim_guard = SubmitInflightGuard(
                                                        Arc::clone(&geyser_presim_inflight_ing),
                                                    );
                                                    let br_cl = br_cl.clone();
                                                    let tel_cl = tel_ing.clone();
                                                    let rec_cl = rec_ing.clone();
                                                    let infl_cl = Arc::clone(&inflight_ing);
                                                    let last_br_cl = Arc::clone(&geyser_br_ing);
                                                    let shred_br_prio_cl =
                                                        Arc::clone(&shred_br_prio_ing);
                                                    let shred_q_cl = Arc::clone(&shred_q_ing);
                                                    let br_sent_geyser_cl =
                                                        Arc::clone(&br_sent_geyser_ing);
                                                    let geyser_presim_ok_cl =
                                                        Arc::clone(&geyser_presim_ok_ing);
                                                    let geyser_presim_slow_cl =
                                                        Arc::clone(&geyser_presim_slow_ing);
                                                    let geyser_presim_rej_cl =
                                                        Arc::clone(&geyser_presim_rej_ing);
                                                    let geyser_br_yield_cl =
                                                        Arc::clone(&geyser_br_yield_ing);
                                                    let geyser_stale_jito_cl =
                                                        Arc::clone(&geyser_stale_jito_ing);
                                                    let sg_pass_cl = Arc::clone(&simgate_pass_ing);
                                                    let sg_abort_cl =
                                                        Arc::clone(&simgate_abort_ing);
                                                    let sg_stale_cl =
                                                        Arc::clone(&simgate_stale_ing);
                                                    let ofa_sent_cl = Arc::clone(&ofa_sent_ing);
                                                    let ofa_err_cl = Arc::clone(&ofa_err_ing);
                                                    let inram_cl = inram_svm_ing.clone();
                                                    let store_cl = Arc::clone(&store_ing);
                                                    let alts_cl = Arc::clone(&alts_ing);
                                                    let inram_ok_cl =
                                                        Arc::clone(&inram_sim_ok_ing);
                                                    let inram_rej_cl =
                                                        Arc::clone(&inram_sim_rej_ing);
                                                    let inram_fb_cl =
                                                        Arc::clone(&inram_sim_fb_ing);
                                                    let sim_cl = sim_http_ing.clone();
                                                    let rpc_cl = rpc_url_ing.clone();
                                                    let route_lbl = route.clone();
                                                    let borrow_raw = tx_br.opportunity.flash_borrow_raw;
                                                    let exp_net_raw = tx_br.opportunity.net_profit_raw;
                                                    let cu_limit =
                                                        tx_br.opportunity.calibrated_cu_limit;
                                                    let wire_bytes = tx_br.raw_tx_bytes.len();
                                                    let pre_validated = geyser_inram_passed_units_br;
                                                    let already_tried_inram = geyser_inram_attempted_br;
                                                    let slot_packed_br_cl = Arc::clone(&slot_tx_packed_ing);
                                                    let cooldown_br_cl = Arc::clone(&route_cooldown_ing);
                                                    io_handle.spawn(async move {
                                                        let _presim_guard = presim_guard;
                                                        if let Some((units_consumed, sim_us)) = pre_validated {
                                                            geyser_presim_ok_cl.fetch_add(1, Ordering::Relaxed);
                                                            sg_pass_cl.fetch_add(1, Ordering::Relaxed);
                                                            if slot_tx_budget_exhausted(
                                                                &slot_packed_br_cl,
                                                                detect_slot,
                                                                max_inflight_tx_per_slot,
                                                            ) || !try_claim_blockrazor_for_geyser(
                                                                &last_br_cl,
                                                                &shred_br_prio_cl,
                                                                &shred_q_cl,
                                                                br_min_interval_ms,
                                                                GEYSER_BR_PRIORITY_YIELD_MS,
                                                            ) || !try_claim_slot_tx_budget(
                                                                &slot_packed_br_cl,
                                                                detect_slot,
                                                                max_inflight_tx_per_slot,
                                                            ) {
                                                                geyser_br_yield_cl.fetch_add(1, Ordering::Relaxed);
                                                                return;
                                                            }
                                                            record_dispatch_cooldowns(
                                                                &cooldown_br_cl,
                                                                None,
                                                                route_pair_key,
                                                                None,
                                                                detect_slot,
                                                                route_cooldown_slots,
                                                            );
                                                            info!(
                                                                slot = detect_slot,
                                                                route = %route_lbl,
                                                                units_consumed,
                                                                cu_limit,
                                                                tip_lamports = tx_br.opportunity.relay_tip_lamports,
                                                                expected_net_raw = exp_net_raw,
                                                                solve_us,
                                                                sim_us,
                                                                sig = %tx_br.signature_b58,
                                                                "[GEYSER INRAM-SVM OK] Pre-validated in RAM (<0.5ms); firing tx_br"
                                                            );
                                                            submit_blockrazor_and_record(
                                                                &br_cl,
                                                                &tel_cl,
                                                                &rec_cl,
                                                                &infl_cl,
                                                                &ofa_sent_cl,
                                                                &ofa_err_cl,
                                                                Some(&br_sent_geyser_cl),
                                                                sim_cl,
                                                                rpc_cl,
                                                                &tx_br,
                                                                "GEYSER",
                                                                route_lbl,
                                                                detect_slot,
                                                                solve_us,
                                                                wsol_mint,
                                                                out_atas,
                                                            )
                                                            .await;
                                                            return;
                                                        }
                                                        if let Some(ref sim) = inram_cl {
                                                            if !already_tried_inram
                                                                && is_inram_svm_ready_for_router(
                                                                    sim,
                                                                    router_program_id_opt,
                                                                )
                                                            {
                                                                let inram_out = {
                                                                    let st_guard = store_cl.read();
                                                                    let alt_tables = alts_cl
                                                                        .load()
                                                                        .active_lookup_accounts_at_slot(
                                                                            detect_slot,
                                                                        );
                                                                    sim.simulate_v0_bytes_from_store_with_payer_lamports(
                                                                        &tx_br.raw_tx_bytes,
                                                                        &st_guard,
                                                                        &alt_tables,
                                                                        u64::from(cu_limit),
                                                                        cur_wal,
                                                                    )
                                                                };
                                                                match inram_out {
                                                                    InRamSvmOutcome::Ok {
                                                                        units_consumed,
                                                                        sim_us,
                                                                    } => {
                                                                        inram_ok_cl.fetch_add(
                                                                            1,
                                                                            Ordering::Relaxed,
                                                                        );
                                                                        geyser_presim_ok_cl
                                                                            .fetch_add(
                                                                                1,
                                                                                Ordering::Relaxed,
                                                                            );
                                                                        sg_pass_cl.fetch_add(
                                                                            1,
                                                                            Ordering::Relaxed,
                                                                        );
                                                                        if !try_claim_blockrazor_for_geyser(
                                                                            &last_br_cl,
                                                                            &shred_br_prio_cl,
                                                                            &shred_q_cl,
                                                                            br_min_interval_ms,
                                                                            GEYSER_BR_PRIORITY_YIELD_MS,
                                                                        ) {
                                                                            geyser_br_yield_cl
                                                                                .fetch_add(
                                                                                    1,
                                                                                    Ordering::Relaxed,
                                                                                );
                                                                            return;
                                                                        }
                                                                        info!(
                                                                            slot = detect_slot,
                                                                            route = %route_lbl,
                                                                            units_consumed,
                                                                            cu_limit,
                                                                            tip_lamports = tx_br.opportunity.relay_tip_lamports,
                                                                            expected_net_raw = exp_net_raw,
                                                                            solve_us,
                                                                            sim_us,
                                                                            sig = %tx_br.signature_b58,
                                                                            "[GEYSER INRAM-SVM OK] LiteSVM pre-sim passed in RAM (<1ms); firing tx_br"
                                                                        );
                                                                        submit_blockrazor_and_record(
                                                                            &br_cl,
                                                                            &tel_cl,
                                                                            &rec_cl,
                                                                            &infl_cl,
                                                                            &ofa_sent_cl,
                                                                            &ofa_err_cl,
                                                                            Some(&br_sent_geyser_cl),
                                                                            sim_cl,
                                                                            rpc_cl,
                                                                            &tx_br,
                                                                            "GEYSER",
                                                                            route_lbl,
                                                                            detect_slot,
                                                                            solve_us,
                                                                            wsol_mint,
                                                                            out_atas,
                                                                        )
                                                                        .await;
                                                                        return;
                                                                    }
                                                                    InRamSvmOutcome::RuntimeError {
                                                                        err,
                                                                        sim_us,
                                                                    } => {
                                                                        inram_rej_cl.fetch_add(
                                                                            1,
                                                                            Ordering::Relaxed,
                                                                        );
                                                                        sg_abort_cl.fetch_add(
                                                                            1,
                                                                            Ordering::Relaxed,
                                                                        );
                                                                        geyser_presim_rej_cl
                                                                            .fetch_add(
                                                                                1,
                                                                                Ordering::Relaxed,
                                                                            );
                                                                        if !jito_dispatched {
                                                                            tel_cl.record_solve_us(
                                                                                solve_us,
                                                                            );
                                                                        }
                                                                        warn!(
                                                                            slot = detect_slot,
                                                                            sim_us,
                                                                            route = %route_lbl,
                                                                            borrow_raw,
                                                                            expected_net_raw = exp_net_raw,
                                                                            wire_bytes,
                                                                            solve_us,
                                                                            sig = %tx_br.signature_b58,
                                                                            "[GEYSER INRAM-SVM REJECT] LiteSVM pre-sim reverted (0 HTTP / 0 L): {}",
                                                                            err
                                                                        );
                                                                        return;
                                                                    }
                                                                    InRamSvmOutcome::IncompleteState {
                                                                        reason,
                                                                        missing_keys: _,
                                                                        sim_us,
                                                                    } => {
                                                                        inram_fb_cl.fetch_add(
                                                                            1,
                                                                            Ordering::Relaxed,
                                                                        );
                                                                        debug!(
                                                                            slot = detect_slot,
                                                                            sim_us,
                                                                            reason = %reason,
                                                                            sig = %tx_br.signature_b58,
                                                                            "[GEYSER INRAM-SVM FALLBACK] Incomplete RAM state -> falling back to 0-retry RPC sim"
                                                                        );
                                                                    }
                                                                }
                                                            }
                                                        }
                                                        if br_zero_revert_fast {
                                                            if slot_tx_budget_exhausted(
                                                                &slot_packed_br_cl,
                                                                detect_slot,
                                                                max_inflight_tx_per_slot,
                                                            ) || !try_claim_blockrazor_for_geyser(
                                                                &last_br_cl,
                                                                &shred_br_prio_cl,
                                                                &shred_q_cl,
                                                                br_min_interval_ms,
                                                                GEYSER_BR_PRIORITY_YIELD_MS,
                                                            ) || !try_claim_slot_tx_budget(
                                                                &slot_packed_br_cl,
                                                                detect_slot,
                                                                max_inflight_tx_per_slot,
                                                            ) {
                                                                geyser_br_yield_cl.fetch_add(1, Ordering::Relaxed);
                                                                return;
                                                            }
                                                            record_dispatch_cooldowns(
                                                                &cooldown_br_cl,
                                                                None,
                                                                route_pair_key,
                                                                None,
                                                                detect_slot,
                                                                route_cooldown_slots,
                                                            );
                                                            submit_blockrazor_and_record(
                                                                &br_cl,
                                                                &tel_cl,
                                                                &rec_cl,
                                                                &infl_cl,
                                                                &ofa_sent_cl,
                                                                &ofa_err_cl,
                                                                Some(&br_sent_geyser_cl),
                                                                sim_cl,
                                                                rpc_cl,
                                                                &tx_br,
                                                                "GEYSER",
                                                                route_lbl,
                                                                detect_slot,
                                                                solve_us,
                                                                wsol_mint,
                                                                out_atas,
                                                            )
                                                            .await;
                                                            return;
                                                        }
                                                        let sim_t0 = Instant::now();
                                                        match simulate_v0_rpc(
                                                            &sim_cl,
                                                            &rpc_cl,
                                                            &tx_br.base64_tx,
                                                            cu_limit,
                                                            Some(detect_slot),
                                                            simgate_retry_ms,
                                                        )
                                                        .await
                                                        {
                                                            Ok(units) => {
                                                                let sim_us = u64::try_from(
                                                                    sim_t0.elapsed().as_micros(),
                                                                )
                                                                .unwrap_or(u64::MAX);
                                                                if sim_us > GEYSER_BR_MAX_PRESIM_US {
                                                                    geyser_presim_slow_cl
                                                                        .fetch_add(1, Ordering::Relaxed);
                                                                    info!(
                                                                        slot = detect_slot,
                                                                        route = %route_lbl,
                                                                        units_consumed = units,
                                                                        cu_limit,
                                                                        sim_us,
                                                                        solve_us,
                                                                        sig = %tx_br.signature_b58,
                                                                        "[GEYSER PRE-SIM SLOW] >3.5ms local pre-sim; skipping tx_br (tx_jito already fired at 0ms)"
                                                                    );
                                                                    return;
                                                                }
                                                                geyser_presim_ok_cl
                                                                    .fetch_add(1, Ordering::Relaxed);
                                                                sg_pass_cl
                                                                    .fetch_add(1, Ordering::Relaxed);
                                                                if slot_tx_budget_exhausted(
                                                                    &slot_packed_br_cl,
                                                                    detect_slot,
                                                                    max_inflight_tx_per_slot,
                                                                ) || !try_claim_blockrazor_for_geyser(
                                                                    &last_br_cl,
                                                                    &shred_br_prio_cl,
                                                                    &shred_q_cl,
                                                                    br_min_interval_ms,
                                                                    GEYSER_BR_PRIORITY_YIELD_MS,
                                                                ) || !try_claim_slot_tx_budget(
                                                                    &slot_packed_br_cl,
                                                                    detect_slot,
                                                                    max_inflight_tx_per_slot,
                                                                ) {
                                                                    geyser_br_yield_cl
                                                                        .fetch_add(1, Ordering::Relaxed);
                                                                    debug!(
                                                                        slot = detect_slot,
                                                                        sig = %tx_br.signature_b58,
                                                                        "[BLOCKRAZOR YIELD] Geyser yielded BlockRazor token to ShredStream"
                                                                    );
                                                                    return;
                                                                }
                                                                record_dispatch_cooldowns(
                                                                    &cooldown_br_cl,
                                                                    None,
                                                                    route_pair_key,
                                                                    None,
                                                                    detect_slot,
                                                                    route_cooldown_slots,
                                                                );
                                                                info!(
                                                                    slot = detect_slot,
                                                                    route = %route_lbl,
                                                                    units_consumed = units,
                                                                    cu_limit,
                                                                    tip_lamports = tx_br.opportunity.relay_tip_lamports,
                                                                    expected_net_raw = exp_net_raw,
                                                                    solve_us,
                                                                    sim_us,
                                                                    sig = %tx_br.signature_b58,
                                                                    "[GEYSER PRE-SIM OK] Local 0-retry pre-sim passed <= 3.5ms; firing tx_br"
                                                                );
                                                                submit_blockrazor_and_record(
                                                                    &br_cl,
                                                                    &tel_cl,
                                                                    &rec_cl,
                                                                    &infl_cl,
                                                                    &ofa_sent_cl,
                                                                    &ofa_err_cl,
                                                                    Some(&br_sent_geyser_cl),
                                                                    sim_cl,
                                                                    rpc_cl,
                                                                    &tx_br,
                                                                    "GEYSER",
                                                                    route_lbl,
                                                                    detect_slot,
                                                                    solve_us,
                                                                    wsol_mint,
                                                                    out_atas,
                                                                )
                                                                .await;
                                                            }
                                                            Err(SimGateFailure::StaleRpcMinContextSlot {
                                                                detect_slot,
                                                                rpc_context_slot,
                                                            }) => {
                                                                let sim_us = u64::try_from(
                                                                    sim_t0.elapsed().as_micros(),
                                                                )
                                                                .unwrap_or(u64::MAX);
                                                                sg_stale_cl
                                                                    .fetch_add(1, Ordering::Relaxed);
                                                                geyser_stale_jito_cl
                                                                    .fetch_add(1, Ordering::Relaxed);
                                                                debug!(
                                                                    slot = detect_slot,
                                                                    rpc_context_slot = ?rpc_context_slot,
                                                                    sim_us,
                                                                    route = %route_lbl,
                                                                    borrow_raw,
                                                                    expected_net_raw = exp_net_raw,
                                                                    sig = %tx_br.signature_b58,
                                                                    "[GEYSER STALE-RPC] -32016 at 0-retry; skipping tx_br (tx_jito already fired at 0ms)"
                                                                );
                                                            }
                                                            Err(SimGateFailure::Other(e)) => {
                                                                let sim_us = u64::try_from(
                                                                    sim_t0.elapsed().as_micros(),
                                                                )
                                                                .unwrap_or(u64::MAX);
                                                                sg_abort_cl
                                                                    .fetch_add(1, Ordering::Relaxed);
                                                                geyser_presim_rej_cl
                                                                    .fetch_add(1, Ordering::Relaxed);
                                                                if !jito_dispatched {
                                                                    tel_cl.record_solve_us(solve_us);
                                                                }
                                                                warn!(
                                                                    slot = detect_slot,
                                                                    sim_us,
                                                                    route = %route_lbl,
                                                                    borrow_raw,
                                                                    expected_net_raw = exp_net_raw,
                                                                    wire_bytes,
                                                                    solve_us,
                                                                    sig = %tx_br.signature_b58,
                                                                    "[OFA SIM-GATE ABORT] Pre-send tx_br simulation failed: {}",
                                                                    arb_config::redact_url(&e.to_string())
                                                                );
                                                            }
                                                        }
                                                    });
                                                }
                                            }
                                        }

                                        // Rail 3 (`tx_swqos`): autonomous 0-tip staked QUIC (50 RPS) after pre-sim.
                                        if let (Some(mut tx_swqos), Some(ref rail), Some(swqos_iv)) =
                                            (dual.tx_swqos, &swqos_ing, swqos_interval_ms)
                                        {
                                            let mut swqos_vtx_opt = dual.tx_swqos_vtx;
                                            let swqos_pricing_g = dual.swqos_pricing;
                                            let legacy_spl_cu_counts = dual.legacy_spl_cu_counts;
                                            let out_atas = collect_non_wsol_output_atas(
                                                &snap, &tx_swqos, &payer_pk, &wsol_mint, eval_cfg.inline_close_wsol_ata,
                                            );
                                            let rent_needed = estimate_uncached_ata_rent_lamports(
                                                &snap, &tx_swqos, &payer_pk, &wsol_mint, &atas_ing, eval_cfg.inline_close_wsol_ata,
                                            );
                                            let min_needed_sol = required_native_sol_lamports(
                                                min_sol_lamports,
                                                rent_needed,
                                                &tx_swqos.opportunity,
                                                &wsol_mint,
                                                eval_cfg.inline_close_wsol_ata,
                                            );
                                            let yield_to_shred = swqos_on_shred
                                                && (shred_q_ing.load(Ordering::Acquire) > 0
                                                    || shred_swqos_prio_ing.load(Ordering::Acquire)
                                                        > 0);
                                            if cur_wal >= min_needed_sol
                                                && !yield_to_shred
                                                && !slot_tx_budget_exhausted(
                                                    &slot_tx_packed_ing,
                                                    detect_slot,
                                                    max_inflight_tx_per_slot,
                                                )
                                                && now_mono_ms().saturating_sub(
                                                    last_swqos_ing.load(Ordering::Relaxed),
                                                ) >= swqos_iv
                                                && geyser_presim_inflight_ing
                                                    .load(Ordering::Relaxed)
                                                    < MAX_CONCURRENT_GEYSER_PRESIMS
                                            {
                                                geyser_presim_inflight_ing
                                                    .fetch_add(1, Ordering::AcqRel);
                                                let presim_guard = SubmitInflightGuard(
                                                    Arc::clone(&geyser_presim_inflight_ing),
                                                );
                                                let rail_cl = Arc::clone(rail);
                                                let tel_cl = tel_ing.clone();
                                                let rec_cl = rec_ing.clone();
                                                let infl_cl = Arc::clone(&inflight_ing);
                                                let last_swqos_cl = Arc::clone(&last_swqos_ing);
                                                let shred_swqos_prio_cl =
                                                    Arc::clone(&shred_swqos_prio_ing);
                                                let shred_q_cl = Arc::clone(&shred_q_ing);
                                                let swqos_sent_geyser_cl =
                                                    Arc::clone(&swqos_sent_geyser_ing);
                                                let geyser_presim_ok_cl =
                                                    Arc::clone(&geyser_presim_ok_ing);
                                                let sg_pass_cl = Arc::clone(&simgate_pass_ing);
                                                let ofa_sent_cl = Arc::clone(&ofa_sent_ing);
                                                let ofa_err_cl = Arc::clone(&ofa_err_ing);
                                                let slot_packed_cl = Arc::clone(&slot_tx_packed_ing);
                                                let cooldown_cl = Arc::clone(&route_cooldown_ing);
                                                let sim_cl = sim_http_ing.clone();
                                                let rpc_cl = rpc_url_ing.clone();
                                                let route_lbl = route.clone();
                                                let exp_net_raw =
                                                    tx_swqos.opportunity.net_profit_raw;
                                                let pre_validated =
                                                    geyser_inram_passed_units_swqos;
                                                let diag_cl = io_handle.clone();
                                                if let Some((units_consumed, sim_us)) = pre_validated {
                                                    // Path 1 (pre-validated on fra-brain-rt): dispatch DIRECTLY onto fra-exec-rt (FIFO 85),
                                                    // eliminating any SCHED_OTHER (io_handle) hop!
                                                    exec_handle_brain.spawn(async move {
                                                        let _presim_guard = presim_guard;
                                                        geyser_presim_ok_cl
                                                            .fetch_add(1, Ordering::Relaxed);
                                                        sg_pass_cl.fetch_add(1, Ordering::Relaxed);
                                                        if swqos_on_shred
                                                            && (shred_swqos_prio_cl
                                                                .load(Ordering::Acquire)
                                                                > 0
                                                                || shred_q_cl.load(Ordering::Acquire)
                                                                    > 0)
                                                        {
                                                            return;
                                                        }
                                                        if route_cooldown_slots > 0
                                                            && cooldown_cl
                                                                .read()
                                                                .get(&route_pair_key)
                                                                .is_some_and(|&prev_slot| {
                                                                    detect_slot
                                                                        < prev_slot.saturating_add(
                                                                            route_cooldown_slots,
                                                                        )
                                                                })
                                                        {
                                                            return;
                                                        }
                                                        if !try_claim_jito_interval(
                                                            &last_swqos_cl,
                                                            swqos_iv,
                                                        ) {
                                                            return;
                                                        }
                                                        if !try_claim_slot_tx_budget(
                                                            &slot_packed_cl,
                                                            detect_slot,
                                                            max_inflight_tx_per_slot,
                                                        ) {
                                                            return;
                                                        }
                                                        if route_cooldown_slots > 0 {
                                                            let mut cg = cooldown_cl.write();
                                                            if cg.len() > 8_192 {
                                                                cg.clear();
                                                            }
                                                            cg.insert(route_pair_key, detect_slot);
                                                        }
                                                        let log_route = route_lbl.clone();
                                                        let log_cu = tx_swqos.opportunity.calibrated_cu_limit;
                                                        let log_prio = tx_swqos.opportunity.priority_micro_lamports;
                                                        let log_tip = tx_swqos.opportunity.relay_tip_lamports;
                                                        let log_sig = tx_swqos.signature_b58.clone();
                                                        let diag_log = diag_cl.clone();
                                                        submit_erpc_swqos_and_record(
                                                            rail_cl,
                                                            diag_cl,
                                                            tel_cl,
                                                            rec_cl,
                                                            infl_cl,
                                                            ofa_sent_cl,
                                                            ofa_err_cl,
                                                            Some(swqos_sent_geyser_cl),
                                                            sim_cl,
                                                            rpc_cl,
                                                            tx_swqos,
                                                            "GEYSER",
                                                            route_lbl,
                                                            detect_slot,
                                                            solve_us,
                                                            wsol_mint,
                                                            out_atas,
                                                        )
                                                        .await;
                                                        diag_log.spawn(async move {
                                                            info!(
                                                                slot = detect_slot,
                                                                route = %log_route,
                                                                litesvm_cu = units_consumed,
                                                                outbound_cu_limit = log_cu,
                                                                priority_micro_lamports = log_prio,
                                                                tip_lamports = log_tip,
                                                                expected_net_raw = exp_net_raw,
                                                                solve_us,
                                                                sim_us,
                                                                sig = %log_sig,
                                                                "[GEYSER INRAM-SVM OK] Pre-validated & CU-recalibrated in RAM (<0.5ms); firing tx_swqos"
                                                            );
                                                        });
                                                    });
                                                } else {
                                                let geyser_presim_slow_cl =
                                                    Arc::clone(&geyser_presim_slow_ing);
                                                let geyser_presim_rej_cl =
                                                    Arc::clone(&geyser_presim_rej_ing);
                                                let sg_abort_cl = Arc::clone(&simgate_abort_ing);
                                                let sg_stale_cl = Arc::clone(&simgate_stale_ing);
                                                let inram_cl = inram_svm_ing.clone();
                                                let store_cl = Arc::clone(&store_ing);
                                                let alts_cl = Arc::clone(&alts_ing);
                                                let inram_ok_cl = Arc::clone(&inram_sim_ok_ing);
                                                let inram_rej_cl = Arc::clone(&inram_sim_rej_ing);
                                                let inram_fb_cl = Arc::clone(&inram_sim_fb_ing);
                                                let payer_cl = Arc::clone(&payer_ing);
                                                let bf_tx_cl = backfill_tx_ing.clone();
                                                let infl_bf_cl = Arc::clone(&in_flight_bf_ing);
                                                let borrow_raw =
                                                    tx_swqos.opportunity.flash_borrow_raw;
                                                let wire_bytes = tx_swqos.raw_tx_bytes.len();
                                                let already_tried_inram =
                                                    geyser_inram_attempted_swqos;
                                                let exec_cl = exec_handle_brain.clone();
                                                io_handle.spawn(async move {
                                                    let _presim_guard = presim_guard;
                                                    let claim_swqos = || -> bool {
                                                        if swqos_on_shred
                                                            && (shred_swqos_prio_cl
                                                                .load(Ordering::Acquire)
                                                                > 0
                                                                || shred_q_cl.load(Ordering::Acquire)
                                                                    > 0)
                                                        {
                                                            return false;
                                                        }
                                                        if route_cooldown_slots > 0
                                                            && cooldown_cl
                                                                .read()
                                                                .get(&route_pair_key)
                                                                .is_some_and(|&prev_slot| {
                                                                    detect_slot
                                                                        < prev_slot.saturating_add(
                                                                            route_cooldown_slots,
                                                                        )
                                                                })
                                                        {
                                                            return false;
                                                        }
                                                        if !try_claim_jito_interval(
                                                            &last_swqos_cl,
                                                            swqos_iv,
                                                        ) {
                                                            return false;
                                                        }
                                                        if !try_claim_slot_tx_budget(
                                                            &slot_packed_cl,
                                                            detect_slot,
                                                            max_inflight_tx_per_slot,
                                                        ) {
                                                            return false;
                                                        }
                                                        if route_cooldown_slots > 0 {
                                                            let mut cg = cooldown_cl.write();
                                                            if cg.len() > 8_192 {
                                                                cg.clear();
                                                            }
                                                            cg.insert(route_pair_key, detect_slot);
                                                        }
                                                        true
                                                    };
                                                    if let Some(ref sim) = inram_cl {
                                                        if !already_tried_inram
                                                            && is_inram_svm_ready_for_router(
                                                                sim,
                                                                router_program_id_opt,
                                                            )
                                                        {
                                                            let inram_out = {
                                                                let st_guard = store_cl.read();
                                                                let alt_tables = alts_cl
                                                                    .load()
                                                                    .active_lookup_accounts_at_slot(
                                                                        detect_slot,
                                                                    );
                                                                if let Some(ref vtx) = swqos_vtx_opt {
                                                                    sim.simulate_v0_from_store_with_payer_lamports(
                                                                        vtx,
                                                                        &st_guard,
                                                                        &alt_tables,
                                                                        SIM_MEASURE_CU_CAP,
                                                                        cur_wal,
                                                                    )
                                                                } else {
                                                                    sim.simulate_v0_bytes_from_store_with_payer_lamports(
                                                                        &tx_swqos.raw_tx_bytes,
                                                                        &st_guard,
                                                                        &alt_tables,
                                                                        SIM_MEASURE_CU_CAP,
                                                                        cur_wal,
                                                                    )
                                                                }
                                                            };
                                                            match inram_out {
                                                                InRamSvmOutcome::Ok {
                                                                    units_consumed,
                                                                    sim_us,
                                                                } => {
                                                                    let (_, outbound_cu_limit) =
                                                                        project_mainnet_cu_limit(
                                                                            units_consumed,
                                                                            legacy_spl_cu_counts,
                                                                            sim.uses_legacy_bundled_tokenkeg(),
                                                                        );
                                                                    if max_outbound_cu_limit > 0
                                                                        && outbound_cu_limit
                                                                            > u64::from(
                                                                                max_outbound_cu_limit,
                                                                            )
                                                                    {
                                                                        inram_rej_cl.fetch_add(
                                                                            1,
                                                                            Ordering::Relaxed,
                                                                        );
                                                                        sg_abort_cl.fetch_add(
                                                                            1,
                                                                            Ordering::Relaxed,
                                                                        );
                                                                        geyser_presim_rej_cl
                                                                            .fetch_add(
                                                                                1,
                                                                                Ordering::Relaxed,
                                                                            );
                                                                        return;
                                                                    }
                                                                    let Some(reconciled_prio_g) =
                                                                        reconcile_post_sim_swqos_prio_budget(
                                                                            swqos_pricing_g,
                                                                            outbound_cu_limit as u32,
                                                                            geyser_p90_micro_opt,
                                                                        )
                                                                    else {
                                                                        inram_rej_cl.fetch_add(1, Ordering::Relaxed);
                                                                        sg_abort_cl.fetch_add(1, Ordering::Relaxed);
                                                                        geyser_presim_rej_cl.fetch_add(1, Ordering::Relaxed);
                                                                        return;
                                                                    };
                                                                    if let Some(ref mut sw_vtx) =
                                                                        swqos_vtx_opt
                                                                    {
                                                                        if !recalibrate_and_sign_payload(
                                                                            &mut tx_swqos,
                                                                            sw_vtx,
                                                                            outbound_cu_limit as u32,
                                                                            reconciled_prio_g,
                                                                            &payer_cl,
                                                                        ) {
                                                                            return;
                                                                        }
                                                                    }
                                                                    inram_ok_cl.fetch_add(
                                                                        1,
                                                                        Ordering::Relaxed,
                                                                    );
                                                                    geyser_presim_ok_cl.fetch_add(
                                                                        1,
                                                                        Ordering::Relaxed,
                                                                    );
                                                                    sg_pass_cl.fetch_add(
                                                                        1,
                                                                        Ordering::Relaxed,
                                                                    );
                                                                    if !claim_swqos() {
                                                                        return;
                                                                    }
                                                                    info!(
                                                                        slot = detect_slot,
                                                                        route = %route_lbl,
                                                                        litesvm_cu = units_consumed,
                                                                        outbound_cu_limit = tx_swqos.opportunity.calibrated_cu_limit,
                                                                        priority_micro_lamports = tx_swqos.opportunity.priority_micro_lamports,
                                                                        tip_lamports = tx_swqos.opportunity.relay_tip_lamports,
                                                                        expected_net_raw = exp_net_raw,
                                                                        solve_us,
                                                                        sim_us,
                                                                        sig = %tx_swqos.signature_b58,
                                                                        "[GEYSER INRAM-SVM OK] LiteSVM pre-sim passed & CU-recalibrated in RAM (<1ms); firing tx_swqos"
                                                                    );
                                                                    let _ = exec_cl
                                                                        .spawn(async move {
                                                                            submit_erpc_swqos_and_record(
                                                                                rail_cl,
                                                                                diag_cl,
                                                                                tel_cl,
                                                                                rec_cl,
                                                                                infl_cl,
                                                                                ofa_sent_cl,
                                                                                ofa_err_cl,
                                                                                Some(swqos_sent_geyser_cl),
                                                                                sim_cl,
                                                                                rpc_cl,
                                                                                tx_swqos,
                                                                                "GEYSER",
                                                                                route_lbl,
                                                                                detect_slot,
                                                                                solve_us,
                                                                                wsol_mint,
                                                                                out_atas,
                                                                            )
                                                                            .await;
                                                                        })
                                                                        .await;
                                                                    return;
                                                                }
                                                                InRamSvmOutcome::RuntimeError {
                                                                    err,
                                                                    sim_us,
                                                                } => {
                                                                    inram_rej_cl.fetch_add(
                                                                        1,
                                                                        Ordering::Relaxed,
                                                                    );
                                                                    sg_abort_cl.fetch_add(
                                                                        1,
                                                                        Ordering::Relaxed,
                                                                    );
                                                                    geyser_presim_rej_cl.fetch_add(
                                                                        1,
                                                                        Ordering::Relaxed,
                                                                    );
                                                                    if !jito_dispatched {
                                                                        tel_cl.record_solve_us(solve_us);
                                                                    }
                                                                    warn!(
                                                                        slot = detect_slot,
                                                                        sim_us,
                                                                        route = %route_lbl,
                                                                        borrow_raw,
                                                                        expected_net_raw = exp_net_raw,
                                                                        wire_bytes,
                                                                        solve_us,
                                                                        sig = %tx_swqos.signature_b58,
                                                                        "[GEYSER INRAM-SVM REJECT] tx_swqos LiteSVM pre-sim reverted: {}",
                                                                        err
                                                                    );
                                                                    return;
                                                                }
                                                                InRamSvmOutcome::IncompleteState {
                                                                    reason,
                                                                    missing_keys,
                                                                    sim_us,
                                                                } => {
                                                                    if !missing_keys.is_empty() {
                                                                        let st_ro = store_cl.read();
                                                                        enqueue_backfill_keys(
                                                                            Some(&bf_tx_cl),
                                                                            &infl_bf_cl,
                                                                            &st_ro,
                                                                            &missing_keys,
                                                                        );
                                                                    }
                                                                    inram_fb_cl.fetch_add(
                                                                        1,
                                                                        Ordering::Relaxed,
                                                                    );
                                                                    debug!(
                                                                        slot = detect_slot,
                                                                        sim_us,
                                                                        missing_cnt = missing_keys.len(),
                                                                        reason = %reason,
                                                                        sig = %tx_swqos.signature_b58,
                                                                        "[GEYSER INRAM-SVM FALLBACK] tx_swqos falling back to 0-retry RPC sim"
                                                                    );
                                                                }
                                                            }
                                                        }
                                                    }
                                                    let rpc_sim_b64 = if tx_swqos.raw_tx_bytes.first() == Some(&0x81) {
                                                        resolve_v1_rpc_sim_base64(
                                                            &tx_swqos.raw_tx_bytes,
                                                            swqos_vtx_opt.as_ref(),
                                                        )
                                                    } else if tx_swqos.base64_tx.is_empty() {
                                                        B64.encode(&tx_swqos.raw_tx_bytes)
                                                    } else {
                                                        tx_swqos.base64_tx.clone()
                                                    };
                                                    let sim_t0 = Instant::now();
                                                    match simulate_v0_rpc(
                                                        &sim_cl,
                                                        &rpc_cl,
                                                        &rpc_sim_b64,
                                                        SIM_MEASURE_CU_CAP as u32,
                                                        Some(detect_slot),
                                                        simgate_retry_ms,
                                                    )
                                                    .await
                                                    {
                                                        Ok(units) => {
                                                            let sim_us = u64::try_from(
                                                                sim_t0.elapsed().as_micros(),
                                                            )
                                                            .unwrap_or(u64::MAX);
                                                            if sim_us > GEYSER_BR_MAX_PRESIM_US {
                                                                geyser_presim_slow_cl
                                                                    .fetch_add(1, Ordering::Relaxed);
                                                                debug!(
                                                                    sim_us,
                                                                    max_us = GEYSER_BR_MAX_PRESIM_US,
                                                                    "[SWQOS SIM-GATE] Dropped HTTP fallback exceeding 3.5 ms latency cap"
                                                                );
                                                                return;
                                                            }
                                                            let rpc_outbound_cu = ((u128::from(units) * 11_000).div_ceil(10_000) as u64).max(95_000);
                                                            if max_outbound_cu_limit > 0
                                                                && rpc_outbound_cu > u64::from(max_outbound_cu_limit)
                                                            {
                                                                sg_abort_cl.fetch_add(1, Ordering::Relaxed);
                                                                geyser_presim_rej_cl.fetch_add(1, Ordering::Relaxed);
                                                                return;
                                                            }
                                                            let Some(reconciled_prio_rpc) =
                                                                reconcile_post_sim_swqos_prio_budget(
                                                                    swqos_pricing_g,
                                                                    rpc_outbound_cu as u32,
                                                                    geyser_p90_micro_opt,
                                                                )
                                                            else {
                                                                sg_abort_cl.fetch_add(1, Ordering::Relaxed);
                                                                geyser_presim_rej_cl.fetch_add(1, Ordering::Relaxed);
                                                                return;
                                                            };
                                                            if let Some(ref mut sw_vtx) = swqos_vtx_opt {
                                                                if !recalibrate_and_sign_payload(
                                                                    &mut tx_swqos,
                                                                    sw_vtx,
                                                                    rpc_outbound_cu as u32,
                                                                    reconciled_prio_rpc,
                                                                    &payer_cl,
                                                                ) {
                                                                    return;
                                                                }
                                                            }
                                                            geyser_presim_ok_cl
                                                                .fetch_add(1, Ordering::Relaxed);
                                                            sg_pass_cl
                                                                .fetch_add(1, Ordering::Relaxed);
                                                            if !claim_swqos() {
                                                                return;
                                                            }
                                                            info!(
                                                                slot = detect_slot,
                                                                route = %route_lbl,
                                                                units_consumed = units,
                                                                cu_limit = tx_swqos.opportunity.calibrated_cu_limit,
                                                                tip_lamports = tx_swqos.opportunity.relay_tip_lamports,
                                                                expected_net_raw = exp_net_raw,
                                                                solve_us,
                                                                sim_us,
                                                                sig = %tx_swqos.signature_b58,
                                                                "[GEYSER PRE-SIM OK] Local 0-retry pre-sim passed <= 3.5ms; firing tx_swqos"
                                                            );
                                                            let _ = exec_cl
                                                                .spawn(async move {
                                                                    submit_erpc_swqos_and_record(
                                                                        rail_cl,
                                                                        diag_cl,
                                                                        tel_cl,
                                                                        rec_cl,
                                                                        infl_cl,
                                                                        ofa_sent_cl,
                                                                        ofa_err_cl,
                                                                        Some(swqos_sent_geyser_cl),
                                                                        sim_cl,
                                                                        rpc_cl,
                                                                        tx_swqos,
                                                                        "GEYSER",
                                                                        route_lbl,
                                                                        detect_slot,
                                                                        solve_us,
                                                                        wsol_mint,
                                                                        out_atas,
                                                                    )
                                                                    .await;
                                                                })
                                                                .await;
                                                        }
                                                        Err(SimGateFailure::StaleRpcMinContextSlot {
                                                            ..
                                                        }) => {
                                                            sg_stale_cl
                                                                .fetch_add(1, Ordering::Relaxed);
                                                        }
                                                        Err(SimGateFailure::Other(e)) => {
                                                            sg_abort_cl
                                                                .fetch_add(1, Ordering::Relaxed);
                                                            geyser_presim_rej_cl
                                                                .fetch_add(1, Ordering::Relaxed);
                                                            if !jito_dispatched {
                                                                tel_cl.record_solve_us(solve_us);
                                                            }
                                                            warn!(
                                                                slot = detect_slot,
                                                                route = %route_lbl,
                                                                borrow_raw,
                                                                expected_net_raw = exp_net_raw,
                                                                wire_bytes,
                                                                solve_us,
                                                                sig = %tx_swqos.signature_b58,
                                                                "[OFA SIM-GATE ABORT] Pre-send tx_swqos simulation failed: {}",
                                                                arb_config::redact_url(&e.to_string())
                                                            );
                                                        }
                                                    }
                                                });
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                });
            })
            .context("failed to spawn dedicated fra-brain-rt hot-path OS thread")?
    };

    // Spawn Yellowstone / ERPC Geyser stream feeding `exact_meta_tx` (strictly configured DEXs)
    {
        let exact_tracked = Some(exact_store.read().shared_tracked_set());
        let (vault_data_tx, mut vault_data_rx) = mpsc::channel::<(String, Vec<u8>)>(1_024);
        let (ys_tx, mut ys_rx) = mpsc::channel::<PoolUpdate>(1_024);
        let mut s_drain = shutdown_rx.clone();
        bg_tasks.push(tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = s_drain.changed() => {
                        if *s_drain.borrow() { break; }
                    }
                    maybe_v = vault_data_rx.recv() => {
                        if maybe_v.is_none() { break; }
                    }
                    maybe_u = ys_rx.recv() => {
                        if maybe_u.is_none() { break; }
                    }
                }
            }
        }));

        let mut exact_owners: Vec<String> = enabled_dexes
            .iter()
            .filter_map(|d| match d {
                ExecutableDex::RaydiumV4 => Some(arb_quote_exact::pda::RAYDIUM_V4.to_string()),
                ExecutableDex::RaydiumCpmm => Some(arb_quote_exact::pda::RAYDIUM_CPMM.to_string()),
                ExecutableDex::RaydiumClmm => Some(arb_quote_exact::pda::RAYDIUM_CLMM.to_string()),
                ExecutableDex::OrcaWhirlpool => Some(arb_quote_exact::pda::WHIRLPOOL.to_string()),
                ExecutableDex::MeteoraDlmm => Some(arb_quote_exact::pda::METEORA_DLMM.to_string()),
                ExecutableDex::PumpSwap => Some(PUMPSWAP_PROGRAM_STR.to_string()),
                _ => None,
            })
            .collect();
        if exact_owners.is_empty() {
            exact_owners = vec![
                arb_quote_exact::pda::RAYDIUM_V4.to_string(),
                arb_quote_exact::pda::RAYDIUM_CPMM.to_string(),
                arb_quote_exact::pda::RAYDIUM_CLMM.to_string(),
                arb_quote_exact::pda::WHIRLPOOL.to_string(),
                arb_quote_exact::pda::METEORA_DLMM.to_string(),
            ];
        }
        let vault_feed = Arc::new(TokioMutex::new(VaultFeed {
            watch: Arc::clone(&watch_arc),
            data_tx: vault_data_tx,
            new_vaults_rx,
            exact_tx: None,
            exact_owners,
            exact_tracked,
            exact_drops,
        }));
        let enabled_dexes_disc = enabled_dexes.clone();
        let geyser_live_disc = Arc::clone(&geyser_live_pools);
        let wsol_disc = wsol_mint;
        let usdc_disc = usdc_mint;
        let mut s_disc = shutdown_rx.clone();
        bg_tasks.push(tokio::spawn(async move {
            const MAX_GEYSER_DISCOVERED: usize = 32_768;
            loop {
                tokio::select! {
                    _ = s_disc.changed() => {
                        if *s_disc.borrow() { break; }
                    }
                    maybe_evt = discovery_rx.recv() => {
                        let Some((pk_b, owner_b, raw_data)) = maybe_evt else { break; };
                        let pool_pk = Pubkey::new_from_array(pk_b);
                        let now_unix = SystemTime::now()
                            .duration_since(UNIX_EPOCH)
                            .unwrap_or_default()
                            .as_secs();
                        if raw_data.is_empty() {
                            if let Ok(mut guard) = geyser_live_disc.write() {
                                if let Some(entry) = guard.get_mut(&pool_pk) {
                                    entry.observed_updates = entry.observed_updates.saturating_add(1);
                                    entry.last_seen_unix = now_unix;
                                }
                            }
                            continue;
                        }
                        let owner_str = Pubkey::new_from_array(owner_b).to_string();
                        let Some(dex) = ExecutableDex::from_program_id_str(&owner_str)
                            .filter(|d| enabled_dexes_disc.contains(d))
                        else {
                            continue;
                        };
                        let Some((ma, mb, ..)) = decode_onchain_pool_topology(dex, &raw_data) else {
                            continue;
                        };
                        let a_hub = ma == wsol_disc || ma == usdc_disc;
                        let b_hub = mb == wsol_disc || mb == usdc_disc;
                        if a_hub == b_hub {
                            continue;
                        }
                        let ma_str = ma.to_string();
                        let mb_str = mb.to_string();
                        if let Ok(mut guard) = geyser_live_disc.write() {
                            if guard.len() >= MAX_GEYSER_DISCOVERED && !guard.contains_key(&pool_pk) {
                                guard.retain(|_, v| now_unix.saturating_sub(v.last_seen_unix) <= 1_800);
                            }
                            if guard.len() < MAX_GEYSER_DISCOVERED || guard.contains_key(&pool_pk) {
                                guard
                                    .entry(pool_pk)
                                    .and_modify(|e| {
                                        e.observed_updates = e.observed_updates.saturating_add(1);
                                        e.last_seen_unix = now_unix;
                                    })
                                    .or_insert(GeyserDiscoveredPoolHint {
                                        pool_pk,
                                        dex,
                                        mint_a: ma_str,
                                        mint_b: mb_str,
                                        observed_updates: 1,
                                        last_seen_unix: now_unix,
                                    });
                            }
                        }
                    }
                }
            }
        }));
        let exact_control = Arc::new(TokioMutex::new(ExactFeedControl {
            exact_meta_tx: Some(exact_meta_tx),
            replace_watch_rx: Some(replace_watch_rx),
            discovery_tx: Some(discovery_tx),
        }));

        let mut ys_cfg = config.yellowstone.clone();
        if config.erpc.enabled && !config.erpc.grpc_endpoint.is_empty() {
            ys_cfg.endpoint = config.erpc.grpc_endpoint.clone();
            ys_cfg.x_token = config.erpc.resolve_api_key();
        }
        ys_cfg.allowed_dexes = config.scanner.dexes.clone();
        // Leave `ys_cfg.pool_accounts` empty when unconfigured so Dedicated Full gRPC streams
        // 100% of enabled DEX programs via `owner` filter at 0 ms (while `watch_arc` streams
        // `SysvarClock`, `GlobalConfig`, `FeeConfig`, Kamino vaults, Mints, and SPL vaults).
        validate_endpoint_url("geyser_endpoint", &ys_cfg.endpoint, &["http", "https"])?;
        let store_geys = Arc::clone(&exact_store);
        let mut s_rx = shutdown_rx.clone();
        bg_tasks.push(tokio::spawn(async move {
            while !*s_rx.borrow() {
                tokio::select! {
                    _ = s_rx.changed() => {
                        if *s_rx.borrow() { break; }
                    }
                    res = run_yellowstone_stream_with_control(
                        &ys_cfg,
                        ys_tx.clone(),
                        Some(Arc::clone(&vault_feed)),
                        Some(Arc::clone(&exact_control)),
                    ) => {
                        if let Err(e) = res {
                            warn!("[GEYSER] Stream disconnected: {} — resetting watermark & reconnecting in 1s", arb_config::redact_url(&e.to_string()));
                        } else {
                            warn!("[GEYSER] Stream exited — resetting watermark & reconnecting in 1s");
                        }
                        {
                            let mut st = store_geys.write();
                            st.reset_watermark();
                            GEYSER_RESET_GEN.fetch_add(1, Ordering::Release);
                        }
                        tokio::select! {
                            _ = s_rx.changed() => {
                                if *s_rx.borrow() { break; }
                            }
                            _ = tokio::time::sleep(Duration::from_secs(1)) => {}
                        }
                    }
                }
            }
        }));
    }

    // 6. Background `alt_miss_rx` ALT Extension Worker (`S+1` warmup enforced by `WarmAltSnapshot`;
    //    strictly skips all on-chain ALT creation/extension transactions when `dry_run = true`!)
    {
        let tel_alt = telemetry.clone();
        let store_alt = Arc::clone(&exact_store);
        let uni_alt = Arc::clone(&shared_universe);
        let freq_alt = Arc::clone(&cand_freq);
        let kamino_alt = kamino_reserves.clone();
        let alt_mgr_cl = Arc::clone(&alt_mgr);
        let warm_alt_cl = Arc::clone(&warm_alt_cache);
        let rpc_alt = Arc::clone(&rpc_client);
        let payer_alt = Arc::clone(&payer);
        let alt_miss_cnt = Arc::clone(&alt_misses_total);
        let alt_rent_cl = Arc::clone(&alt_rent_spent_lamports);
        let alt_inflight_cl = Arc::clone(&alt_provisioning_inflight);
        let wal_alt = Arc::clone(&wallet_lamports);
        let wal_slot_alt = Arc::clone(&wallet_lamports_slot);
        let session_pnl_alt = Arc::clone(&session_realized_pnl_lamports);
        let allow_shadow_alt_injection = !simulate_in_dry_run
            || (inram_svm.is_some() && config.execution.alt_table_pubkeys.is_empty());
        let effective_reserve_sol = config
            .execution
            .min_alt_extend_balance_sol
            .max(0.06)
            .max(config.risk.min_hub_balance_sol.max(0.0));
        let reserve_lamports = (effective_reserve_sol * 1_000_000_000.0).round() as u64;
        // Stage-1 Dry-Run parity: cap virtual `0x5A` shadow ALTs to 1 table (<= 256 keys) when
        // `simulate_in_dry_run=true` so dry-run compression matches exact Stage-2A 0.25 SOL reality.
        let max_shadow_alts: usize = if simulate_in_dry_run {
            1
        } else {
            MAX_MANAGED_ALTS
        };
        let mut s_rx = shutdown_rx.clone();

        bg_tasks.push(tokio::spawn(async move {
            let mut backoff_secs: u64 = 15;
            let mut shadow_alt_tables: Vec<Vec<Pubkey>> = vec![Vec::new()];
            let mut shadow_last_log_keys: usize = 0;
            let shadow_alt_pk = |idx: usize| -> Pubkey {
                let mut bytes = [0x5Au8; 32];
                bytes[31] = 0x5Au8.wrapping_add(idx as u8);
                Pubkey::new_from_array(bytes)
            };
            loop {
                tokio::select! {
                    _ = s_rx.changed() => {
                        if *s_rx.borrow() { break; }
                    }
                    maybe_missing = alt_miss_rx.recv() => {
                        let Some(missing) = maybe_missing else { break; };
                        alt_miss_cnt.fetch_add(1, Ordering::Relaxed);
                        let cur_slot = store_alt.read().max_slot();
                        let uni_snap_alt = uni_alt.load();
                        let ranked_missing =
                            freq_alt.rank_missing_keys_by_frequency(&uni_snap_alt, missing);
                        tel_alt.try_record(TelemetryEvent::AltExtensionQueued {
                            slot: cur_slot,
                            missing_keys_count: ranked_missing.len() as u32,
                        });

                        // Stage-1 Dry-Run Guard: NEVER submit on-chain CreateLookupTable / ExtendLookupTable TXs!
                        if dry_run {
                            let mut changed_tables: Vec<usize> = Vec::new();
                            for pk in ranked_missing {
                                if pk == payer_alt.pubkey()
                                    || shadow_alt_tables.iter().any(|t| t.contains(&pk))
                                {
                                    continue;
                                }
                                if shadow_alt_tables
                                    .last()
                                    .is_some_and(|t| t.len() >= ALT_MAX_ADDRESSES)
                                {
                                    if shadow_alt_tables.len() >= max_shadow_alts {
                                        continue;
                                    }
                                    shadow_alt_tables.push(Vec::new());
                                }
                                let t_idx = shadow_alt_tables.len().saturating_sub(1);
                                shadow_alt_tables[t_idx].push(pk);
                                if !changed_tables.contains(&t_idx) {
                                    changed_tables.push(t_idx);
                                }
                            }
                            if !changed_tables.is_empty() {
                                let total_keys: usize =
                                    shadow_alt_tables.iter().map(Vec::len).sum();
                                if !allow_shadow_alt_injection {
                                    if total_keys >= shadow_last_log_keys + 32
                                        || shadow_last_log_keys == 0
                                    {
                                        shadow_last_log_keys = total_keys;
                                        info!(
                                            "[ALT SHADOW] Tracked {} >1232B keys (skipping virtual 0x5A ALT injection because simulate_in_dry_run=true)",
                                            total_keys
                                        );
                                    }
                                } else {
                                    let act_slot = cur_slot.saturating_add(1);
                                    let mut next_snap = (**warm_alt_cl.load()).clone();
                                    for t_idx in changed_tables {
                                        next_snap = next_snap.merge_extended_table(
                                            solana_sdk::address_lookup_table::AddressLookupTableAccount {
                                                key: shadow_alt_pk(t_idx),
                                                addresses: shadow_alt_tables[t_idx].clone(),
                                            },
                                            act_slot,
                                        );
                                    }
                                    warm_alt_cl.publish(next_snap);
                                    if total_keys >= shadow_last_log_keys + 32
                                        || shadow_last_log_keys == 0
                                    {
                                        shadow_last_log_keys = total_keys;
                                        info!(
                                            "[ALT SHADOW] Virtual dry-run ALTs warmed: tables={} total_keys={} (usable from slot {}; 0 on-chain TX)",
                                            shadow_alt_tables.len(),
                                            total_keys,
                                            act_slot
                                        );
                                    }
                                }
                            }
                            continue;
                        }

                        // Step 1: Close any previously deactivated ALTs past Solana's >= 513-slot cooldown.
                        let ready_to_close = {
                            let guard = alt_mgr_cl.lock().await;
                            guard.ready_to_close_tables(cur_slot)
                        };
                        for d_rec in ready_to_close {
                            let pre_table_lamports = if let Ok(pk) = d_rec.table_pubkey.parse::<Pubkey>() {
                                rpc_alt.get_account(&pk).await.map(|a| a.lamports).unwrap_or(0)
                            } else {
                                0
                            };
                            match arb_executor::alt_manager::real::close_alt_on_chain(
                                &rpc_alt,
                                &payer_alt,
                                &payer_alt.pubkey(),
                                &d_rec.table_pubkey,
                            )
                            .await
                            {
                                Ok(()) => {
                                    let remaining_deact = {
                                        let mut guard = alt_mgr_cl.lock().await;
                                        guard.complete_close(&d_rec.table_pubkey);
                                        guard.deactivating_records().to_vec()
                                    };
                                    if let Err(e) = AltManager::save_deactivating_alts(
                                        Path::new(DEFAULT_ALT_DEACTIVATING_PATH),
                                        &remaining_deact,
                                    ) {
                                        warn!("[ALT] Failed persisting {}: {}", DEFAULT_ALT_DEACTIVATING_PATH, e);
                                    }
                                    apply_alt_table_rent_delta(
                                        pre_table_lamports,
                                        0,
                                        arb_b2b_engine::exact_int_solver::BASE_SIGNATURE_FEE_LAMPORTS,
                                        &alt_rent_cl,
                                        &session_pnl_alt,
                                    );
                                    if let Ok(fresh_bal) = rpc_alt.get_balance(&payer_alt.pubkey()).await {
                                        let slot_w = store_alt.read().watermark_slot().max(cur_slot);
                                        update_native_wal_monotonic(&wal_alt, &wal_slot_alt, slot_w, fresh_bal);
                                    }
                                }
                                Err(e) => {
                                    warn!(
                                        "[ALT] close_alt_on_chain deferred for {} (cooldown slot {}): {}",
                                        d_rec.table_pubkey,
                                        d_rec.deactivated_at_slot.saturating_add(ALT_DEACTIVATION_COOLDOWN_SLOTS),
                                        arb_config::redact_url(&e.to_string())
                                    );
                                }
                            }
                        }

                        let auth_str = payer_alt.pubkey().to_string();
                        let (mut active_rec_opt, new_keys, mut needs_new_table, mut owned_count) = {
                            let guard = alt_mgr_cl.lock().await;
                            let cached = guard.all_cached_addresses();
                            let mut deduped = Vec::new();
                            let mut seen = HashSet::new();
                            for pk in ranked_missing {
                                if pk == payer_alt.pubkey() {
                                    continue;
                                }
                                let pk_s = pk.to_string();
                                if !cached.contains(&pk_s) && seen.insert(pk) {
                                    deduped.push(pk);
                                }
                            }
                            let owned = guard
                                .all_records()
                                .iter()
                                .filter(|r| r.authority == auth_str)
                                .count();
                            let active = guard.get(&auth_str).cloned();
                            let needs_new = active.is_none() || !guard.has_room(&auth_str, 1);
                            (active, deduped, needs_new, owned)
                        };

                        if new_keys.is_empty() {
                            continue;
                        }

                        let mut target_keys: Vec<Pubkey> = if needs_new_table {
                            new_keys.iter().copied().take(ALT_MAX_ADDRESSES).collect()
                        } else if let Some(ref rec) = active_rec_opt {
                            let room = ALT_MAX_ADDRESSES.saturating_sub(rec.len);
                            if room == 0 {
                                continue;
                            }
                            new_keys.iter().copied().take(room).collect()
                        } else {
                            continue;
                        };
                        if target_keys.is_empty() {
                            continue;
                        }

                        let cur_bal_lamports = match rpc_alt.get_balance(&payer_alt.pubkey()).await {
                            Ok(bal) => bal,
                            Err(e) => {
                                warn!(
                                    "[ALT] Balance check failed before ALT extension: {}",
                                    arb_config::redact_url(&e.to_string())
                                );
                                tokio::time::sleep(Duration::from_secs(backoff_secs)).await;
                                backoff_secs = (backoff_secs * 2).min(60);
                                continue;
                            }
                        };

                        let Some((affordable_keys, mut required_lamports)) =
                            plan_affordable_alt_batch(
                                cur_bal_lamports,
                                reserve_lamports,
                                needs_new_table,
                                target_keys.len(),
                            )
                        else {
                            let full_req = reserve_lamports.saturating_add(
                                estimate_alt_provisioning_cost_lamports(
                                    needs_new_table,
                                    target_keys.len(),
                                ),
                            );
                            warn!(
                                "[ALT] Skipping on-chain ALT extension ({} candidate keys, new_table={}): balance {} lamports cannot safely fund batch above reserve {} lamports (full req {} lamports)",
                                target_keys.len(),
                                needs_new_table,
                                cur_bal_lamports,
                                reserve_lamports,
                                full_req
                            );
                            continue;
                        };
                        if affordable_keys < target_keys.len() {
                            info!(
                                "[ALT] Budgeting on-chain ALT extension: truncating {} -> {} highest-priority keys to stay above {} lamports reserve (balance={})",
                                target_keys.len(),
                                affordable_keys,
                                reserve_lamports,
                                cur_bal_lamports
                            );
                            target_keys.truncate(affordable_keys);
                        }

                        // Step 2: Rotate coldest table only when saturated (`owned_count >= MAX_MANAGED_ALTS`)
                        // AND funded to immediately create the replacement (`cur_bal >= required`).
                        // Never deactivate an existing ALT when underfunded (deactivation does not reclaim
                        // rent for >= 513 slots and would destroy active ALTs without replacement).
                        if needs_new_table
                            && AltManager::should_rotate_alt_before_create(
                                owned_count,
                                MAX_MANAGED_ALTS,
                                cur_bal_lamports,
                                required_lamports,
                            )
                        {
                            let hot_key_strs: HashSet<String> = {
                                let st_ro = store_alt.read();
                                collect_prioritized_alt_keys(
                                    &uni_snap_alt,
                                    &kamino_alt,
                                    &wsol_mint,
                                    &usdc_mint,
                                    &payer_alt.pubkey(),
                                    Some(&st_ro),
                                    Some(&freq_alt),
                                    ALT_MAX_ADDRESSES,
                                )
                                .into_iter()
                                .map(|pk| pk.to_string())
                                .collect()
                            };
                            let rotation_prep = {
                                let mut guard = alt_mgr_cl.lock().await;
                                if let Some(cold_rec) =
                                    guard.pick_rotation_candidate(&auth_str, &hot_key_strs)
                                {
                                    let cold_pk = cold_rec.table_pubkey.clone();
                                    if let Some(evicted) =
                                        guard.begin_rotation(&auth_str, &cold_pk, cur_slot)
                                    {
                                        // Strictly evict from WarmAltSnapshot BEFORE DeactivateLookupTable!
                                        let next_snap =
                                            warm_alt_cl.load().without_table(&cold_pk);
                                        warm_alt_cl.publish(next_snap);
                                        let owned_pks: Vec<String> = guard
                                            .all_records()
                                            .iter()
                                            .filter(|r| r.authority == auth_str)
                                            .map(|r| r.table_pubkey.clone())
                                            .collect();
                                        let deact_list = guard.deactivating_records().to_vec();
                                        Some((evicted, owned_pks, deact_list))
                                    } else {
                                        None
                                    }
                                } else {
                                    None
                                }
                            };

                            if let Some((evicted_rec, owned_pks, deact_list)) = rotation_prep {
                                let cold_pk = evicted_rec.table_pubkey.clone();
                                if let Err(e) = AltManager::save_table_pubkeys(
                                    Path::new(DEFAULT_ALT_PERSIST_PATH),
                                    &owned_pks,
                                ) {
                                    warn!("[ALT] Failed persisting {}: {}", DEFAULT_ALT_PERSIST_PATH, e);
                                }
                                if let Err(e) = AltManager::save_deactivating_alts(
                                    Path::new(DEFAULT_ALT_DEACTIVATING_PATH),
                                    &deact_list,
                                ) {
                                    warn!("[ALT] Failed persisting {}: {}", DEFAULT_ALT_DEACTIVATING_PATH, e);
                                }
                                match arb_executor::alt_manager::real::deactivate_alt_on_chain(
                                    &rpc_alt,
                                    &payer_alt,
                                    &cold_pk,
                                )
                                .await
                                {
                                    Ok(deact_slot) => {
                                        let eff_deact_slot = deact_slot.max(cur_slot);
                                        let (updated_deact, new_owned_cnt, new_active) = {
                                            let mut guard = alt_mgr_cl.lock().await;
                                            // Refresh exact on-chain deactivation slot if higher.
                                            let _ = guard.update_deactivated_slot(
                                                &cold_pk,
                                                eff_deact_slot,
                                            );
                                            let cnt = guard
                                                .all_records()
                                                .iter()
                                                .filter(|r| r.authority == auth_str)
                                                .count();
                                            let act = guard.get(&auth_str).cloned();
                                            (guard.deactivating_records().to_vec(), cnt, act)
                                        };
                                        let _ = AltManager::save_deactivating_alts(
                                            Path::new(DEFAULT_ALT_DEACTIVATING_PATH),
                                            &updated_deact,
                                        );
                                        apply_alt_table_rent_delta(
                                            0,
                                            0,
                                            arb_b2b_engine::exact_int_solver::BASE_SIGNATURE_FEE_LAMPORTS,
                                            &alt_rent_cl,
                                            &session_pnl_alt,
                                        );
                                        owned_count = new_owned_cnt;
                                        active_rec_opt = new_active;
                                        needs_new_table = active_rec_opt.is_none()
                                            || active_rec_opt
                                                .as_ref()
                                                .is_some_and(|r| r.len >= ALT_MAX_ADDRESSES);
                                        info!(
                                            table = %cold_pk,
                                            deact_slot = eff_deact_slot,
                                            close_after_slot = eff_deact_slot.saturating_add(ALT_DEACTIVATION_COOLDOWN_SLOTS),
                                            "[ALT ROTATE] Evicted cold ALT from WarmAltSnapshot and submitted DeactivateLookupTable"
                                        );
                                    }
                                    Err(e) => {
                                        warn!(
                                            "[ALT ROTATE] DeactivateLookupTable failed for {} (rolling back): {}",
                                            cold_pk,
                                            arb_config::redact_url(&e.to_string())
                                        );
                                        let (rb_owned, rb_deact) = {
                                            let mut guard = alt_mgr_cl.lock().await;
                                            guard.rollback_rotation(evicted_rec);
                                            warm_alt_cl.publish(WarmAltSnapshot::from_alt_manager(&guard));
                                            let owned_pks: Vec<String> = guard
                                                .all_records()
                                                .iter()
                                                .filter(|r| r.authority == auth_str)
                                                .map(|r| r.table_pubkey.clone())
                                                .collect();
                                            (owned_pks, guard.deactivating_records().to_vec())
                                        };
                                        let _ = AltManager::save_table_pubkeys(
                                            Path::new(DEFAULT_ALT_PERSIST_PATH),
                                            &rb_owned,
                                        );
                                        let _ = AltManager::save_deactivating_alts(
                                            Path::new(DEFAULT_ALT_DEACTIVATING_PATH),
                                            &rb_deact,
                                        );
                                    }
                                }
                            }
                            if needs_new_table && owned_count >= MAX_MANAGED_ALTS {
                                warn!(
                                    "[ALT] Reached MAX_MANAGED_ALTS ({}) owned tables — skipping new ALT creation",
                                    MAX_MANAGED_ALTS
                                );
                                continue;
                            }
                            if !needs_new_table {
                                if let Some(ref rec) = active_rec_opt {
                                    let room = ALT_MAX_ADDRESSES.saturating_sub(rec.len);
                                    target_keys = new_keys.into_iter().take(room).collect();
                                    if let Some((aff, req)) = plan_affordable_alt_batch(
                                        cur_bal_lamports,
                                        reserve_lamports,
                                        false,
                                        target_keys.len(),
                                    ) {
                                        target_keys.truncate(aff);
                                        required_lamports = req;
                                    } else {
                                        target_keys.clear();
                                    }
                                }
                            }
                        }

                        if target_keys.is_empty() {
                            continue;
                        }
                        if cur_bal_lamports < required_lamports {
                            warn!(
                                "[ALT] Skipping on-chain ALT extension ({} keys): balance {} lamports < required {} lamports",
                                target_keys.len(),
                                cur_bal_lamports,
                                required_lamports
                            );
                            continue;
                        }

                        let base_record = if needs_new_table {
                            let _alt_create_guard = AltInflightGuard::new(&alt_inflight_cl);
                            match arb_executor::alt_manager::real::create_new_alt_with_pending_path(
                                &rpc_alt,
                                &payer_alt,
                                Some(Path::new(DEFAULT_ALT_PENDING_PATH)),
                            ).await {
                                Ok(fresh) => {
                                    let _ = AltManager::remove_pending_alt(
                                        Path::new(DEFAULT_ALT_PENDING_PATH),
                                        &fresh.table_pubkey,
                                    );
                                    let owned_pks: Vec<String> = {
                                        let mut guard = alt_mgr_cl.lock().await;
                                        guard.insert(fresh.clone());
                                        if let Some(acct) = build_alt_account_from_record(&fresh) {
                                            let next_snap = warm_alt_cl
                                                .load()
                                                .merge_extended_table(acct, fresh.created_at_slot.saturating_add(1));
                                            warm_alt_cl.publish(next_snap);
                                        } else {
                                            warm_alt_cl.publish(WarmAltSnapshot::from_alt_manager(&guard));
                                        }
                                        guard
                                            .all_records()
                                            .iter()
                                            .filter(|r| r.authority == auth_str)
                                            .map(|r| r.table_pubkey.clone())
                                            .collect()
                                    };
                                    if let Err(e) = AltManager::save_table_pubkeys(
                                        Path::new(DEFAULT_ALT_PERSIST_PATH),
                                        &owned_pks,
                                    ) {
                                        warn!("[ALT] Failed persisting {}: {}", DEFAULT_ALT_PERSIST_PATH, e);
                                    }
                                    let table_lamports = if let Ok(pk) = fresh.table_pubkey.parse::<Pubkey>() {
                                        rpc_alt.get_account(&pk).await.map(|a| a.lamports).unwrap_or(0)
                                    } else {
                                        0
                                    };
                                    apply_alt_table_rent_delta(
                                        0,
                                        table_lamports,
                                        ALT_TX_FEE_LAMPORTS,
                                        &alt_rent_cl,
                                        &session_pnl_alt,
                                    );
                                    if let Ok(fresh_bal) = rpc_alt.get_balance(&payer_alt.pubkey()).await {
                                        let slot_w = store_alt.read().watermark_slot().max(fresh.created_at_slot);
                                        update_native_wal_monotonic(&wal_alt, &wal_slot_alt, slot_w, fresh_bal);
                                    }
                                    drop(_alt_create_guard);
                                    tokio::time::sleep(Duration::from_millis(500)).await;
                                    fresh
                                }
                                Err(e) => {
                                    drop(_alt_create_guard);
                                    warn!(
                                        "[ALT] create_new_alt failed (backoff {}s): {}",
                                        backoff_secs,
                                        arb_config::redact_url(&e.to_string())
                                    );
                                    tokio::time::sleep(Duration::from_secs(backoff_secs)).await;
                                    backoff_secs = (backoff_secs * 2).min(60);
                                    continue;
                                }
                            }
                        } else {
                            match active_rec_opt {
                                Some(rec) => rec,
                                None => continue,
                            }
                        };

                        let target_table_pk = base_record.table_pubkey.clone();
                        let mut running_rec = base_record;
                        let mut batch_pre_lamports = if let Ok(pk) = target_table_pk.parse::<Pubkey>() {
                            rpc_alt.get_account(&pk).await.map(|a| a.lamports).unwrap_or(0)
                        } else {
                            0
                        };
                        let mut extend_err: Option<String> = None;
                        // Extend in single-TX wire-safe batches (<=24 keys) while reconciling
                        // `alt_rent_spent_lamports` per batch under `AltInflightGuard` so Geyser
                        // balance updates can never outrun rent accounting and trip MTM stop-loss.
                        for chunk in target_keys.chunks(EXTEND_WIRE_SAFE_BATCH) {
                            let _alt_ext_guard = AltInflightGuard::new(&alt_inflight_cl);
                            match arb_executor::alt_manager::real::extend_alt_on_chain(
                                &rpc_alt,
                                &payer_alt,
                                &running_rec,
                                chunk,
                            )
                            .await
                            {
                                Ok(extended) => {
                                    running_rec = extended;
                                    let batch_post_lamports = if let Ok(pk) = target_table_pk.parse::<Pubkey>() {
                                        rpc_alt.get_account(&pk).await.map(|a| a.lamports).unwrap_or(batch_pre_lamports)
                                    } else {
                                        batch_pre_lamports
                                    };
                                    apply_alt_table_rent_delta(
                                        batch_pre_lamports,
                                        batch_post_lamports,
                                        ALT_TX_FEE_LAMPORTS,
                                        &alt_rent_cl,
                                        &session_pnl_alt,
                                    );
                                    batch_pre_lamports = batch_post_lamports;
                                    if let Ok(fresh_bal) = rpc_alt.get_balance(&payer_alt.pubkey()).await {
                                        let slot_w = store_alt.read().watermark_slot().max(cur_slot);
                                        update_native_wal_monotonic(&wal_alt, &wal_slot_alt, slot_w, fresh_bal);
                                    }
                                }
                                Err(e) => {
                                    let batch_post_lamports = if let Ok(pk) = target_table_pk.parse::<Pubkey>() {
                                        rpc_alt.get_account(&pk).await.map(|a| a.lamports).unwrap_or(batch_pre_lamports)
                                    } else {
                                        batch_pre_lamports
                                    };
                                    apply_alt_table_rent_delta(
                                        batch_pre_lamports,
                                        batch_post_lamports,
                                        ALT_TX_FEE_LAMPORTS,
                                        &alt_rent_cl,
                                        &session_pnl_alt,
                                    );
                                    if let Ok(fresh_bal) = rpc_alt.get_balance(&payer_alt.pubkey()).await {
                                        let slot_w = store_alt.read().watermark_slot().max(cur_slot);
                                        update_native_wal_monotonic(&wal_alt, &wal_slot_alt, slot_w, fresh_bal);
                                    }
                                    extend_err = Some(e.to_string());
                                    break;
                                }
                            }
                        }

                        if let Some(err_str) = extend_err {
                            warn!(
                                "[ALT] extend_alt_on_chain error on {} (re-hydrating partial state, backoff {}s): {}",
                                target_table_pk,
                                backoff_secs,
                                arb_config::redact_url(&err_str)
                            );
                            if let Ok(v_rec) = arb_executor::alt_manager::real::hydrate_alt_from_chain(
                                &rpc_alt,
                                &target_table_pk,
                                &payer_alt.pubkey(),
                            )
                            .await
                            {
                                let act_slot = v_rec.created_at_slot.saturating_add(1);
                                let mut guard = alt_mgr_cl.lock().await;
                                guard.insert(v_rec.clone());
                                if let Some(acct) = build_alt_account_from_record(&v_rec) {
                                    let next_snap =
                                        warm_alt_cl.load().merge_extended_table(acct, act_slot);
                                    warm_alt_cl.publish(next_snap);
                                }
                            }
                            tokio::time::sleep(Duration::from_secs(backoff_secs)).await;
                            backoff_secs = (backoff_secs * 2).min(60);
                        } else {
                            let verified = arb_executor::alt_manager::real::hydrate_alt_from_chain(
                                &rpc_alt,
                                &target_table_pk,
                                &payer_alt.pubkey(),
                            )
                            .await;
                            match verified {
                                Ok(v_rec) => {
                                    let act_slot = v_rec.created_at_slot.saturating_add(1);
                                    let mut guard = alt_mgr_cl.lock().await;
                                    guard.insert(v_rec.clone());
                                    if let Some(acct) = build_alt_account_from_record(&v_rec) {
                                        let next_snap =
                                            warm_alt_cl.load().merge_extended_table(acct, act_slot);
                                        warm_alt_cl.publish(next_snap);
                                    } else {
                                        warm_alt_cl.publish(WarmAltSnapshot::from_alt_manager(&guard));
                                    }
                                }
                                Err(_) => {
                                    let fallback_slot = cur_slot.saturating_add(2);
                                    let mut guard = alt_mgr_cl.lock().await;
                                    guard.insert(running_rec.clone());
                                    if let Some(acct) = build_alt_account_from_record(&running_rec) {
                                        let next_snap = warm_alt_cl
                                            .load()
                                            .merge_extended_table(acct, fallback_slot);
                                        warm_alt_cl.publish(next_snap);
                                    } else {
                                        warm_alt_cl.publish(WarmAltSnapshot::from_alt_manager(&guard));
                                    }
                                }
                            }
                            backoff_secs = 15;
                        }
                    }
                }
            }
        }));
    }

    // 7. Inbound B2B WebSocket Supervisors (`Kolibrio`, `FLOWRA 200ms OOA`, `Frankfurt 80/20 Senders`)
    let fallback_revshare = if config.b2b.revshare_default_recipient.trim().is_empty() {
        payer_pk
    } else {
        Pubkey::from_str(config.b2b.revshare_default_recipient.trim())?
    };
    let ws_sessions = build_ws_session_configs(
        &config.b2b.ws_partners,
        fallback_revshare,
        DEFAULT_CALIBRATED_REBATE_BPS,
    )?;
    for ws_cfg in ws_sessions {
        let uni_ws = Arc::clone(&shared_universe);
        let uni_ws_sent = Arc::clone(&shared_universe);
        let store_ws = Arc::clone(&exact_store);
        let dirty_ws = Arc::clone(&dirty_set);
        let alts_ws = Arc::clone(&warm_alt_cache);
        let kamino_ws = Arc::clone(&kamino_reserves);
        let payer_ws = Arc::clone(&payer);
        let alt_miss_ws = alt_miss_tx.clone();
        let tel_ws = telemetry.clone();
        let tel_ws_sent = telemetry.clone();
        let rec_ws_sent = reconcile_tx.clone();
        let risk_ws = Arc::clone(&risk_mgr);
        let infl_ws = Arc::clone(&inflight_txs);
        let infl_ws_sent = Arc::clone(&inflight_txs);
        let slot_tx_packed_ws = Arc::clone(&slot_tx_packed);
        let max_inflight_tx_per_slot = config.execution.max_inflight_tx_per_slot;
        let http_submits_ws = Arc::clone(&http_submits_inflight);
        let atas_ws = Arc::clone(&known_open_atas);
        let last_d_ws = Arc::clone(&last_dispatch_ms);
        let last_d_ws_sent = Arc::clone(&last_dispatch_ms);
        let wal_l_ws = Arc::clone(&wallet_lamports);
        let own_wsol_ws = Arc::clone(&own_wsol_balance_raw);
        let own_wsol_enabled_ws = config.execution.own_wsol_enabled;
        let calt_ws = Arc::clone(&client_alt_cache);
        let calt_req_ws = client_alt_req_tx.clone();
        let calt_refresh_ws = client_alt_refresh_tx.clone();
        let session_pnl_ws = Arc::clone(&session_realized_pnl_lamports);
        let session_rec_cred_ws = Arc::clone(&session_recoverable_credits_lamports);
        let preboot_rec_rent_ws = Arc::clone(&preboot_reclaimed_rent_lamports);
        let alt_rent_ws = Arc::clone(&alt_rent_spent_lamports);
        let alt_inflight_ws = Arc::clone(&alt_provisioning_inflight);
        let max_session_loss_ws = config.risk.max_session_loss_lamports;
        let inline_close_ws_sent =
            solver_cfg.inline_close_wsol_ata && !config.execution.own_wsol_enabled;
        let s_rx = shutdown_rx.clone();
        let chan_label = ws_cfg.partner.label();

        bg_tasks.push(tokio::spawn(async move {
            arb_ofa_b2b::run_b2b_websocket_supervisor_with_hooks(
                ws_cfg,
                dry_run,
                s_rx,
                move |order| {
                if !dry_run {
                    let rec_credits = session_rec_cred_ws
                        .load(Ordering::Relaxed)
                        .saturating_add(alt_rent_ws.load(Ordering::Relaxed));
                    if session_equity_loss_limit_reached(
                        &session_pnl_ws,
                        effective_initial_equity_lamports(
                            initial_equity_lamports,
                            preboot_rec_rent_ws.load(Ordering::Relaxed),
                        ),
                        wal_l_ws.load(Ordering::Relaxed),
                        own_wsol_ws.load(Ordering::Relaxed),
                        rec_credits,
                        infl_ws
                            .load(Ordering::Relaxed)
                            .saturating_add(alt_inflight_ws.load(Ordering::Acquire)),
                        max_session_loss_ws,
                    ) {
                        debug!(partner = chan_label, "[RISK] Stage-2A max_session_loss_lamports reached; blocking B2B WS reply");
                        return None;
                    }
                    if let Ok(rm) = risk_ws.lock() {
                        let (allowed, reason) = rm.can_trade();
                        if !allowed {
                            debug!(reason, partner = chan_label, "[RISK] Blocking B2B WS reply");
                            return None;
                        }
                    }
                    if http_submits_ws.load(Ordering::Relaxed) >= MAX_CONCURRENT_HTTP_SUBMITS {
                        return None;
                    }
                    let prev_ms = last_d_ws.load(Ordering::Relaxed);
                    if now_mono_ms().saturating_sub(prev_ms) < effective_rate_limit_ms {
                        return None;
                    }
                }
                let t0 = Instant::now();
                let snap = uni_ws.load();
                let st_ro = store_ws.read();
                let cur_slot = st_ro.watermark_slot().max(st_ro.max_slot());
                let bh_bytes = global_confirmed_blockhash_cache()
                    .load_fresh_with_ttl(cur_slot, 90, 45_000)?;
                let bh = Hash::new_from_array(bh_bytes);
                let alt_guard = alts_ws.load();
                let v0_alts = extract_v0_alt_table_keys(&order.client_tx_bytes);
                let matched_client_alts: Vec<AddressLookupTableAccount> = if v0_alts.is_empty() {
                    Vec::new()
                } else {
                    let calt_ro = calt_ws.read();
                    let mut list = Vec::with_capacity(v0_alts.len());
                    for tbl_pk in &v0_alts {
                        if let Some(acc) = calt_ro.get(tbl_pk) {
                            if v0_tx_needs_alt_extension_refresh(
                                &order.client_tx_bytes,
                                tbl_pk,
                                acc.addresses.len(),
                            ) {
                                let _ = calt_refresh_ws.try_send(*tbl_pk);
                            }
                            list.push((**acc).clone());
                        } else {
                            let _ = calt_req_ws.try_send(*tbl_pk);
                        }
                    }
                    list
                };
                let trigger = EvalTrigger::PreBlockClientSwap {
                    client_tx_bytes: &order.client_tx_bytes,
                    policy: order.policy,
                };
                let mut solver_cfg = solver_cfg.clone();
                sync_live_own_wsol_into_solver_cfg(
                    &mut solver_cfg,
                    own_wsol_enabled_ws,
                    own_wsol_ws.load(Ordering::Relaxed),
                );
                clamp_eval_cfg_to_live_kamino_vaults(&mut solver_cfg, &st_ro, &kamino_ws);
                let signed = solve_and_build_v0_with_relay_and_router_with_client_alts(
                    &trigger,
                    &snap,
                    &st_ro,
                    &dirty_ws,
                    &alt_guard,
                    &matched_client_alts,
                    bh,
                    &kamino_ws,
                    &payer_ws,
                    &wsol_mint,
                    &usdc_mint,
                    &solver_cfg,
                    max_slot_lag,
                    array_radius,
                    Some(&alt_miss_ws),
                    None,
                    false,
                    router_program_id_opt,
                )?;
                if signed.raw_tx_bytes.len() > MAX_TX_SIZE {
                    warn!(
                        "[B2B-WS] Dropping oversized V0 reply ({} B > {} B)",
                        signed.raw_tx_bytes.len(),
                        MAX_TX_SIZE
                    );
                    return None;
                }
                let out_atas = collect_non_wsol_output_atas(
                    &snap,
                    &signed,
                    &payer_pk,
                    &wsol_mint,
                    solver_cfg.inline_close_wsol_ata,
                );
                let solve_us = u64::try_from(t0.elapsed().as_micros()).unwrap_or(u64::MAX);
                if dry_run {
                    record_dispatch_and_maybe_queue_reconcile(
                        &tel_ws,
                        None,
                        None,
                        chan_label,
                        false,
                        &signed,
                        solve_us,
                        wsol_mint,
                        out_atas,
                    );
                    // Stage-1 Shadow Guard: validate outbound JSON-RPC reply structure in-memory
                    // and return `None` so ZERO live transaction reply frames cross the WebSocket!
                    if let Err(e) = prepare_outbound_b2b_reply(order, &signed, true) {
                        warn!(
                            "[B2B-WS DRY-RUN] Reply wire validation failed on {}: {}",
                            chan_label,
                            arb_config::redact_url(&e.to_string())
                        );
                    }
                    None
                } else {
                    let rent_needed = estimate_uncached_ata_rent_lamports(
                        &snap,
                        &signed,
                        &payer_pk,
                        &wsol_mint,
                        &atas_ws,
                        solver_cfg.inline_close_wsol_ata,
                    );
                    let cur_wal = wal_l_ws.load(Ordering::Relaxed);
                    let min_needed_sol = required_native_sol_lamports(
                        min_sol_lamports,
                        rent_needed,
                        &signed.opportunity,
                        &wsol_mint,
                        solver_cfg.inline_close_wsol_ata,
                    );
                    if cur_wal < min_needed_sol {
                        return None;
                    }
                    if slot_tx_budget_exhausted(
                        &slot_tx_packed_ws,
                        signed.opportunity.detect_slot,
                        max_inflight_tx_per_slot,
                    ) || !try_claim_slot_tx_budget(
                        &slot_tx_packed_ws,
                        signed.opportunity.detect_slot,
                        max_inflight_tx_per_slot,
                    ) {
                        return None;
                    }
                    Some(signed)
                }
            },
            move |_order, signed| {
                if dry_run {
                    return;
                }
                last_d_ws_sent.store(now_mono_ms(), Ordering::Relaxed);
                let snap_s = uni_ws_sent.load();
                let out_atas = collect_non_wsol_output_atas(
                    &snap_s,
                    signed,
                    &payer_pk,
                    &wsol_mint,
                    inline_close_ws_sent,
                );
                record_dispatch_and_maybe_queue_reconcile(
                    &tel_ws_sent,
                    Some(&rec_ws_sent),
                    Some(&infl_ws_sent),
                    chan_label,
                    false,
                    signed,
                    0,
                    wsol_mint,
                    out_atas,
                );
            })
            .await;
        }));
    }

    // 8. Off-Core Honest On-Chain Signature Reconciler + RiskManager Persistence
    {
        let rpc_rec = Arc::clone(&rpc_client);
        let http_rec = reconcile_http_client.clone();
        let rpc_url_rec = rpc_url.clone();
        let failover_url_rec = failover_rpc_url.clone();
        let failover_guard_rec = Arc::clone(&reconcile_failover_guard);
        let tel_rec = telemetry.clone();
        let store_rec = Arc::clone(&exact_store);
        let uni_rec = Arc::clone(&shared_universe);
        let win_rate_rec = Arc::clone(&pool_win_rate);
        let risk_rec = Arc::clone(&risk_mgr);
        let risk_path_rec = risk_state_path.clone();
        let infl_rec = Arc::clone(&inflight_txs);
        let wal_l_rec = Arc::clone(&wallet_lamports);
        let wal_slot_rec = Arc::clone(&wallet_lamports_slot);
        let atas_rec = Arc::clone(&known_open_atas);
        let landed_jito_rec = Arc::clone(&landed_jito_total);
        let landed_br_rec = Arc::clone(&landed_br_total);
        let landed_swqos_rec = Arc::clone(&landed_swqos_total);
        let reverted_jito_rec = Arc::clone(&reverted_jito_total);
        let reverted_br_rec = Arc::clone(&reverted_br_total);
        let reverted_swqos_rec = Arc::clone(&reverted_swqos_total);
        let session_pnl_rec = Arc::clone(&session_realized_pnl_lamports);
        let session_rec_cred_rec = Arc::clone(&session_recoverable_credits_lamports);
        let session_gross_rec = Arc::clone(&session_gross_captured_lamports);
        let session_tx_cost_rec = Arc::clone(&session_tx_cost_spent_lamports);
        let max_session_loss_rec = config.risk.max_session_loss_lamports;
        let payer_rec = payer_pk;
        let mut s_rx = shutdown_rx.clone();
        bg_tasks.push(tokio::spawn(async move {
            let mut inflight: HashMap<Signature, DispatchedPending> = HashMap::new();
            let mut inflight_fifo: std::collections::VecDeque<Signature> =
                std::collections::VecDeque::new();
            let mut landed_opp_groups: FxHashSet<(u64, u64)> = FxHashSet::default();
            let mut landed_opp_fifo: std::collections::VecDeque<(u64, u64)> =
                std::collections::VecDeque::with_capacity(256);
            let mut ticker = tokio::time::interval(Duration::from_secs(1));
            let mut last_rec_err_log_ms: u64 = 0;
            loop {
                tokio::select! {
                    _ = s_rx.changed() => {
                        if *s_rx.borrow() { break; }
                    }
                    Some(item) = reconcile_rx.recv() => {
                        if !dry_run {
                            let sig = item.sig;
                            if inflight.insert(sig, item).is_none() {
                                inflight_fifo.push_back(sig);
                            }
                        }
                    }
                    _ = ticker.tick() => {
                        if dry_run || inflight.is_empty() {
                            continue;
                        }
                        let mut sigs: Vec<Signature> = Vec::with_capacity(inflight.len().min(128));
                        while sigs.len() < 128 {
                            let Some(sig) = inflight_fifo.pop_front() else {
                                break;
                            };
                            if inflight.contains_key(&sig) {
                                sigs.push(sig);
                            }
                        }
                        if sigs.is_empty() {
                            continue;
                        }
                        match rpc_rec.get_signature_statuses(&sigs).await {
                            Err(e) => {
                                for sig in sigs {
                                    if inflight.contains_key(&sig) {
                                        inflight_fifo.push_back(sig);
                                    }
                                }
                                let now_ms = now_mono_ms();
                                if now_ms.saturating_sub(last_rec_err_log_ms) >= 10_000 {
                                    last_rec_err_log_ms = now_ms;
                                    warn!(
                                        pending = inflight.len(),
                                        err = %arb_config::redact_url(&e.to_string()),
                                        "[RECONCILER] get_signature_statuses RPC error"
                                    );
                                }
                            }
                            Ok(resp) => {
                            let resp_len = resp.value.len();
                            for sig in sigs.iter().skip(resp_len).copied() {
                                if inflight.contains_key(&sig) {
                                    inflight_fifo.push_back(sig);
                                }
                            }
                            let mut settled_ok = Vec::new();
                            let mut settled_err = Vec::new();
                            for (sig, status_opt) in sigs.into_iter().zip(resp.value.into_iter()) {
                                let Some(st) = status_opt else {
                                    if inflight.contains_key(&sig) {
                                        inflight_fifo.push_back(sig);
                                    }
                                    continue;
                                };
                                // Settle ONLY on Confirmed / Finalized (skip still-unsettled Processed)
                                let is_confirmed_or_finalized = st
                                    .confirmation_status
                                    .as_ref()
                                    .is_some_and(|cs| {
                                        let s = format!("{:?}", cs);
                                        s == "Confirmed" || s == "Finalized"
                                    });
                                if !is_confirmed_or_finalized {
                                    if inflight.contains_key(&sig) {
                                        inflight_fifo.push_back(sig);
                                    }
                                    continue;
                                }
                                let Some(item) = inflight.remove(&sig) else {
                                    continue;
                                };
                                if st.err.is_some() {
                                    settled_err.push((sig, st, item));
                                } else {
                                    settled_ok.push((sig, st, item));
                                }
                            }
                            for (sig, st, mut item) in settled_ok {
                                    let tx_res_opt = fetch_confirmed_tx_json(
                                        &http_rec,
                                        &rpc_url_rec,
                                        &failover_url_rec,
                                        &failover_guard_rec,
                                        &item.sig_b58,
                                    )
                                    .await;
                                    let cur_slot_for_retry = store_rec.read().max_slot();
                                    if should_requeue_missing_confirmed_tx(
                                        tx_res_opt.is_some(),
                                        item.get_tx_retries,
                                        item.slot,
                                        cur_slot_for_retry,
                                    ) {
                                        item.get_tx_retries = item.get_tx_retries.saturating_add(1);
                                        debug!(
                                            slot = st.slot,
                                            retries = item.get_tx_retries,
                                            sig = %item.sig_b58,
                                            "[RECONCILER] getTransaction returned null for Confirmed TX; re-queuing"
                                        );
                                        if inflight.insert(sig, item).is_none() {
                                            inflight_fifo.push_back(sig);
                                        }
                                        continue;
                                    }
                                    if landed_opp_groups.insert(item.opp_group_key) {
                                        if landed_opp_fifo.len() >= 256 {
                                            if let Some(old_key) = landed_opp_fifo.pop_front() {
                                                landed_opp_groups.remove(&old_key);
                                            }
                                        }
                                        landed_opp_fifo.push_back(item.opp_group_key);
                                    }
                                    infl_rec.fetch_sub(1, Ordering::Relaxed);
                                    let prev_wal = wal_l_rec.load(Ordering::Relaxed);
                                    let newly_opened_atas: Vec<Pubkey> = if item.out_atas.is_empty() {
                                        Vec::new()
                                    } else if let Ok(open) = atas_rec.read() {
                                        item.out_atas
                                            .iter()
                                            .copied()
                                            .filter(|pk| !open.contains(pk))
                                            .collect()
                                    } else {
                                        item.out_atas.clone()
                                    };
                                    let mut known_rent_pks: Vec<String> = newly_opened_atas
                                        .iter()
                                        .map(ToString::to_string)
                                        .collect();
                                    known_rent_pks.push(
                                        arb_executor::dex_cpi::pumpswap::real::user_volume_accumulator_pda(
                                            &payer_rec,
                                        )
                                        .to_string(),
                                    );
                                    let payer_b58_rec = payer_rec.to_string();
                                    let bal_opt = tx_res_opt.as_ref().and_then(|res| {
                                        parse_confirmed_balance_rent_and_post_lamports(
                                            res,
                                            &payer_b58_rec,
                                            &known_rent_pks,
                                        )
                                    });
                                    let wsol_token_delta = reconcile_wsol_token_delta(
                                        tx_res_opt.as_ref(),
                                        &payer_b58_rec,
                                        item.is_wsol,
                                    );
                                    let usdc_delta_opt = if item.is_wsol {
                                        None
                                    } else {
                                        tx_res_opt.as_ref().and_then(|res| {
                                            parse_payer_token_delta_raw(
                                                res,
                                                &payer_b58_rec,
                                                USDC_MINT,
                                            )
                                        })
                                    };
                                    let (realized_wsol, created_rent, trading_pnl, new_wal) =
                                        if let Some((delta, rent, post_payer_lamports)) = bal_opt {
                                            let nw = update_native_wal_monotonic(
                                                &wal_l_rec,
                                                &wal_slot_rec,
                                                st.slot,
                                                post_payer_lamports,
                                            );
                                            (
                                                delta,
                                                rent,
                                                delta
                                                    .saturating_add(rent as i64)
                                                    .saturating_add(wsol_token_delta),
                                                nw,
                                            )
                                        } else if let Ok(bal) = rpc_rec.get_balance(&payer_rec).await
                                        {
                                            let delta =
                                                (bal as i64).saturating_sub(prev_wal as i64);
                                            let est_rent = (newly_opened_atas.len() as u64)
                                                .saturating_mul(ATA_RENT_LAMPORTS);
                                            let nw = update_native_wal_monotonic(
                                                &wal_l_rec,
                                                &wal_slot_rec,
                                                st.slot,
                                                bal,
                                            );
                                            (
                                                delta,
                                                est_rent,
                                                delta
                                                    .saturating_add(est_rent as i64)
                                                    .saturating_add(wsol_token_delta),
                                                nw,
                                            )
                                        } else {
                                            // Do NOT credit speculative expected_net_raw when both getTransaction and get_balance fail.
                                            let est: i64 = 0;
                                            (est, 0, est, prev_wal)
                                        };
                                    if !item.out_atas.is_empty() {
                                        if let Ok(mut open) = atas_rec.write() {
                                            for pk in &item.out_atas {
                                                open.insert(*pk);
                                            }
                                        }
                                    }
                                    let total_pnl_lamports = risk_pnl_lamports_with_fx(
                                        trading_pnl,
                                        item.is_wsol,
                                        usdc_delta_opt,
                                        item.lamports_per_1m_usdc,
                                    );
                                    session_pnl_rec
                                        .fetch_add(total_pnl_lamports, Ordering::AcqRel);
                                    let non_wsol_fx_credit =
                                        if !item.is_wsol && total_pnl_lamports > trading_pnl {
                                            (total_pnl_lamports - trading_pnl) as u64
                                        } else {
                                            0
                                        };
                                    let rec_cred_add =
                                        created_rent.saturating_add(non_wsol_fx_credit);
                                    if rec_cred_add > 0 {
                                        session_rec_cred_rec
                                            .fetch_add(rec_cred_add, Ordering::Relaxed);
                                    }
                                    let tx_cost_lamports = item.fee_lamports.max(5_000);
                                    session_tx_cost_rec
                                        .fetch_add(tx_cost_lamports, Ordering::Relaxed);
                                    let gross_captured_lamports = total_pnl_lamports
                                        .saturating_add(tx_cost_lamports as i64)
                                        .max(0) as u64;
                                    if gross_captured_lamports > 0 {
                                        session_gross_rec
                                            .fetch_add(gross_captured_lamports, Ordering::Relaxed);
                                    }
                                    let snap_to_save = risk_rec.lock().ok().map(|mut rm| {
                                        rm.record_cycle_lamports(total_pnl_lamports, new_wal);
                                        rm.record_revert_outcome(false);
                                        rm.snapshot()
                                    });
                                    if let Some(snap) = snap_to_save {
                                        let _ = RiskManager::save_snapshot(&snap, &risk_path_rec);
                                    }
                                    arb_metrics::METRICS.record_tx_confirmed(false);
                                    arb_metrics::record_profit(total_pnl_lamports);
                                    if item.is_swqos {
                                        landed_swqos_rec.fetch_add(1, Ordering::Relaxed);
                                    } else if item.is_blockrazor {
                                        landed_br_rec.fetch_add(1, Ordering::Relaxed);
                                    } else {
                                        landed_jito_rec.fetch_add(1, Ordering::Relaxed);
                                    }
                                    let rail = if item.is_swqos {
                                        "erpc_swqos"
                                    } else if item.is_blockrazor {
                                        "blockrazor"
                                    } else {
                                        "jito_kolibrio"
                                    };
                                    info!(
                                        slot = st.slot,
                                        rail,
                                        sig = %item.sig_b58,
                                        use_own_wsol = item.use_own_wsol,
                                        realized_net_lamports = realized_wsol,
                                        created_rent_lamports = created_rent,
                                        wsol_token_delta_lamports = wsol_token_delta,
                                        trading_pnl_lamports = trading_pnl,
                                        total_pnl_lamports,
                                        expected_net_raw = item.expected_net_raw,
                                        wallet_lamports = new_wal,
                                        "[OFA LANDED ON-CHAIN] Confirmed TX settled PnL"
                                    );
                                    tel_rec.try_record(TelemetryEvent::ExecutionReconciled {
                                        signature_b58: item.sig_b58,
                                        landed: true,
                                        reverted: false,
                                        landed_slot: Some(st.slot),
                                        realized_net_wsol_lamports: trading_pnl,
                                        realized_net_usdc_micro: if item.is_wsol {
                                            0
                                        } else {
                                            usdc_delta_opt.unwrap_or(0)
                                        },
                                        realized_rebate_lamports: item.rebate_lamports,
                                    });
                                    {
                                        let uni_snap_r = uni_rec.load();
                                        for &pid in &item.leg_pool_ids {
                                            if let Some(m) = uni_snap_r.pools.get(usize::from(pid)) {
                                                win_rate_rec.record_landed(
                                                    m.pool_pk,
                                                    item.is_shred_source,
                                                    true,
                                                );
                                            }
                                        }
                                    }
                            }
                            for (sig, st, mut item) in settled_err {
                                let has_active_sibling = inflight
                                    .values()
                                    .any(|other| other.opp_group_key == item.opp_group_key);
                                if should_defer_reverted_sibling_for_settlement(
                                    item.opp_group_key,
                                    item.get_tx_retries,
                                    has_active_sibling,
                                ) {
                                    item.get_tx_retries = item.get_tx_retries.saturating_add(1);
                                    if inflight.insert(sig, item).is_none() {
                                        inflight_fifo.push_back(sig);
                                    }
                                    continue;
                                }
                                infl_rec.fetch_sub(1, Ordering::Relaxed);
                                let loss_lamports = item.fee_lamports.max(5_000) as i64;
                                let estimated_wal = wal_l_rec
                                    .load(Ordering::Relaxed)
                                    .saturating_sub(loss_lamports as u64);
                                let new_wal = match rpc_rec.get_balance(&payer_rec).await {
                                    Ok(bal) => update_native_wal_monotonic(
                                        &wal_l_rec,
                                        &wal_slot_rec,
                                        st.slot,
                                        bal,
                                    ),
                                    Err(_) => estimated_wal,
                                };
                                let penalize_risk = should_penalize_risk_on_revert(
                                    item.opp_group_key,
                                    &landed_opp_groups,
                                );
                                session_tx_cost_rec
                                    .fetch_add(loss_lamports as u64, Ordering::Relaxed);
                                let cur_sess_pnl = session_pnl_rec
                                    .fetch_sub(loss_lamports, Ordering::AcqRel)
                                    .saturating_sub(loss_lamports);
                                if max_session_loss_rec > 0
                                    && cur_sess_pnl
                                        <= -(max_session_loss_rec.min(i64::MAX as u64) as i64)
                                {
                                    warn!(
                                        session_pnl_lamports = cur_sess_pnl,
                                        max_session_loss_lamports = max_session_loss_rec,
                                        "[RISK] Stage-2A max_session_loss_lamports hard stop reached — blocking further live dispatches"
                                    );
                                }
                                let snap_to_save = risk_rec.lock().ok().map(|mut rm| {
                                    apply_reconciled_revert_to_risk(
                                        &mut rm,
                                        loss_lamports as u64,
                                        new_wal,
                                        penalize_risk,
                                    );
                                    rm.snapshot()
                                });
                                if let Some(snap) = snap_to_save {
                                    let _ = RiskManager::save_snapshot(&snap, &risk_path_rec);
                                }
                                arb_metrics::METRICS.record_tx_confirmed(penalize_risk);
                                arb_metrics::record_profit(-loss_lamports);
                                if item.is_swqos {
                                    reverted_swqos_rec.fetch_add(1, Ordering::Relaxed);
                                } else if item.is_blockrazor {
                                    reverted_br_rec.fetch_add(1, Ordering::Relaxed);
                                } else {
                                    reverted_jito_rec.fetch_add(1, Ordering::Relaxed);
                                }
                                let rail = if item.is_swqos {
                                    "erpc_swqos"
                                } else if item.is_blockrazor {
                                    "blockrazor"
                                } else {
                                    "jito_kolibrio"
                                };
                                if penalize_risk {
                                    warn!(
                                        slot = st.slot,
                                        rail,
                                        sig = %item.sig_b58,
                                        fee_loss_lamports = loss_lamports,
                                        wallet_lamports = new_wal,
                                        err = ?st.err,
                                        "[OFA REVERTED ON-CHAIN] Confirmed TX reverted"
                                    );
                                } else {
                                    info!(
                                        slot = st.slot,
                                        rail,
                                        sig = %item.sig_b58,
                                        opp_slot = item.opp_group_key.0,
                                        opp_id = item.opp_group_key.1,
                                        fee_loss_lamports = loss_lamports,
                                        wallet_lamports = new_wal,
                                        "[RECONCILE SIBLING COLLISION] Multi-rail sibling TX reverted after winning sibling landed; exempting RiskManager streak"
                                    );
                                }
                                tel_rec.try_record(TelemetryEvent::ExecutionReconciled {
                                    signature_b58: item.sig_b58,
                                    landed: false,
                                    reverted: true,
                                    landed_slot: Some(st.slot),
                                    realized_net_wsol_lamports: -loss_lamports,
                                    realized_net_usdc_micro: 0,
                                    realized_rebate_lamports: 0,
                                });
                                if penalize_risk {
                                    let uni_snap_r = uni_rec.load();
                                    for &pid in &item.leg_pool_ids {
                                        if let Some(m) = uni_snap_r.pools.get(usize::from(pid)) {
                                            win_rate_rec.record_landed(
                                                m.pool_pk,
                                                item.is_shred_source,
                                                false,
                                            );
                                        }
                                    }
                                }
                            }
                            }
                        }
                        let cur_slot = store_rec.read().max_slot();
                        let expired_sigs: Vec<Signature> = inflight
                            .iter()
                            .filter_map(|(&s, it)| {
                                let slot_expired = cur_slot > 150 && it.slot + 150 < cur_slot;
                                let wall_expired =
                                    it.dispatched_at.elapsed() >= Duration::from_secs(65);
                                (slot_expired || wall_expired).then_some(s)
                            })
                            .collect();
                        for s in expired_sigs {
                            if let Some(it) = inflight.remove(&s) {
                                infl_rec.fetch_sub(1, Ordering::Relaxed);
                                info!(
                                    detect_slot = it.slot,
                                    cur_slot,
                                    elapsed_ms = it.dispatched_at.elapsed().as_millis() as u64,
                                    sig = %it.sig_b58,
                                    "[OFA EXPIRED] Unlanded TX exceeded 150-slot / 65s monotonic TTL"
                                );
                                tel_rec.try_record(TelemetryEvent::ExecutionReconciled {
                                    signature_b58: it.sig_b58,
                                    landed: false,
                                    reverted: false,
                                    landed_slot: None,
                                    realized_net_wsol_lamports: 0,
                                    realized_net_usdc_micro: 0,
                                    realized_rebate_lamports: 0,
                                });
                                {
                                    let uni_snap_r = uni_rec.load();
                                    for &pid in &it.leg_pool_ids {
                                        if let Some(m) = uni_snap_r.pools.get(usize::from(pid)) {
                                            win_rate_rec.record_expired(
                                                m.pool_pk,
                                                it.is_shred_source,
                                            );
                                        }
                                    }
                                }
                            }
                        }
                        if inflight.is_empty() {
                            inflight_fifo.clear();
                        }
                    }
                }
            }
        }));
    }

    let mut signals = ShutdownSignals::install();
    let kill_switch_path = config.execution.kill_switch_path.clone();
    let mut kill_switch_ticker = tokio::time::interval(Duration::from_secs(1));
    let tui_secs = config.b2b.monitor.tui_refresh_secs.max(5);
    let mut tui_ticker = tokio::time::interval(Duration::from_secs(tui_secs));

    loop {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {
                info!("[SHUTDOWN] SIGINT (Ctrl-C) received — stopping Frankfurt B2B Engine cleanly");
                let _ = shutdown_tx.send(true);
                break;
            }
            _ = signals.recv_sigterm() => {
                info!("[SHUTDOWN] SIGTERM (systemctl stop) received — stopping Frankfurt B2B Engine cleanly");
                let _ = shutdown_tx.send(true);
                break;
            }
            _ = kill_switch_ticker.tick() => {
                if !kill_switch_path.is_empty() && Path::new(&kill_switch_path).exists() {
                    warn!(
                        "[KILL_SWITCH] {} detected at runtime — stopping Frankfurt B2B Engine cleanly",
                        kill_switch_path
                    );
                    let _ = shutdown_tx.send(true);
                    break;
                }
            }
            _ = tui_ticker.tick() => {
                let mut snap = telemetry.snapshot();
                let live_slot = {
                    let g = exact_store.read();
                    g.watermark_slot().max(g.max_slot())
                };
                snap.slot = snap.slot.max(live_slot);
                snap.warm_alts = snap.warm_alts.max(warm_alt_cache.load().tables.len() as u64);
                let frame = render_hft_tui_frame(&snap);
                info!("\n{}", frame);
                let eff_lag = AccountStore::effective_live_max_lag(max_slot_lag);
                let uni_snap = shared_universe.load();
                let routes_total: usize = uni_snap.routes_by_mint.values().map(|v| v.len()).sum();
                let bh_ok = global_confirmed_blockhash_cache()
                    .load_fresh_with_ttl(live_slot, 90, 45_000)
                    .is_some();
                let (clock_ok, ready_pools, total_pools) = {
                    let st = exact_store.read();
                    let clock_ts =
                        arb_b2b_engine::blackbox_v0::read_passive_sysvar_clock_ts_at_slot(
                            &st,
                            live_slot,
                            eff_lag,
                        );
                    let ready = uni_snap
                        .pools
                        .iter()
                        .filter(|m| {
                            st.get_at_slot(&m.pool_pk.to_bytes(), live_slot, eff_lag)
                                .is_some()
                        })
                        .count();
                    (clock_ts.is_some(), ready, uni_snap.pools.len())
                };
                let mode_lbl = if dry_run { "STAGE-1-SHADOW" } else { "STAGE-2-LIVE" };
                let client_alts_cached =
                    u64::try_from(client_alt_cache.read().len()).unwrap_or(u64::MAX);
                let gross_cap_l = session_gross_captured_lamports.load(Ordering::Relaxed);
                let tx_cost_l = session_tx_cost_spent_lamports.load(Ordering::Relaxed);
                let pf_x100 = compute_profit_factor_x100(gross_cap_l, tx_cost_l);
                info!(
                    "[STREAM PULSE] mode={} geyser_updates={} mint_evals={} cands={} simgate_pass={} simgate_abort={} simgate_stale_abort={} inram_sim_ok={} inram_sim_rej={} inram_sim_fb={} jito_leader_skips={} leader_geo_skips={} session_pnl_lamports={} gross_captured_lamports={} tx_cost_spent_lamports={} pf_x100={} own_wsol_lamports={} br_sent_shred={} br_sent_geyser={} swqos_sent_shred={} swqos_sent_geyser={} geyser_presim_ok={} geyser_presim_slow={} geyser_presim_rejected={} geyser_br_yielded={} geyser_stale_jito={} geyser_tx_batches={} geyser_tx_multi={} ofa_sent={} ofa_err={} landed={} landed_jito={} landed_br={} landed_swqos={} reverted={} reverted_jito={} reverted_br={} reverted_swqos={} expired={} net_pnl_lamports={} alt_rent_lamports={} wallet_lamports={} shadow_sims={} onchain_sim_pass={} onchain_sim_fail={} alt_misses={} warm_alts={} client_alts={} shred_alt_hits={} shred_alt_misses={} shred_v0_pool_hits={} shred_bad_batches={} shred_txs={} shred_pool={} shred_dec={} shred_overlay_filtered={} shred_dirty_collided={} shred_ch_drop={} shred_dec_direct={} shred_dec_jup={} shred_dec_pumpapp={} shred_dec_dflow={} shred_dec_okx={} shred_dec_titan={} shred_gate_skip={} shred_cands={} shred_rej_min_gross={} shred_rej_ev={} shred_rej_p90={} shred_rej_tx_size={} shred_rej_overlay_none={} shred_top_rej_gross={} promotable={}/{} ready_pools={}/{} routes={} clock_ok={} bh_ok={}",
                    mode_lbl,
                    geyser_updates_total.load(Ordering::Relaxed),
                    mint_evals_total.load(Ordering::Relaxed),
                    live_cands_total.load(Ordering::Relaxed),
                    simgate_pass_total.load(Ordering::Relaxed),
                    simgate_abort_total.load(Ordering::Relaxed),
                    simgate_stale_abort_total.load(Ordering::Relaxed),
                    inram_sim_ok_total.load(Ordering::Relaxed),
                    inram_sim_rej_total.load(Ordering::Relaxed),
                    inram_sim_fb_total.load(Ordering::Relaxed),
                    jito_leader_skips_total.load(Ordering::Relaxed),
                    leader_geo_skips_total.load(Ordering::Relaxed),
                    session_realized_pnl_lamports.load(Ordering::Relaxed),
                    gross_cap_l,
                    tx_cost_l,
                    pf_x100,
                    own_wsol_balance_raw.load(Ordering::Relaxed),
                    br_sent_shred_total.load(Ordering::Relaxed),
                    br_sent_geyser_total.load(Ordering::Relaxed),
                    swqos_sent_shred_total.load(Ordering::Relaxed),
                    swqos_sent_geyser_total.load(Ordering::Relaxed),
                    geyser_presim_ok_total.load(Ordering::Relaxed),
                    geyser_presim_slow_total.load(Ordering::Relaxed),
                    geyser_presim_rejected_total.load(Ordering::Relaxed),
                    geyser_br_yielded_total.load(Ordering::Relaxed),
                    geyser_stale_jito_fallback_total.load(Ordering::Relaxed),
                    geyser_tx_batches_total.load(Ordering::Relaxed),
                    geyser_tx_multi_acct_total.load(Ordering::Relaxed),
                    ofa_sent_total.load(Ordering::Relaxed),
                    ofa_err_total.load(Ordering::Relaxed),
                    snap.reconciled_landed,
                    landed_jito_total.load(Ordering::Relaxed),
                    landed_br_total.load(Ordering::Relaxed),
                    landed_swqos_total.load(Ordering::Relaxed),
                    snap.reconciled_reverted,
                    reverted_jito_total.load(Ordering::Relaxed),
                    reverted_br_total.load(Ordering::Relaxed),
                    reverted_swqos_total.load(Ordering::Relaxed),
                    snap.reconciled_expired,
                    snap.cumulative_net_wsol_lamports,
                    alt_rent_spent_lamports.load(Ordering::Relaxed),
                    wallet_lamports.load(Ordering::Relaxed),
                    shadow_sims_total.load(Ordering::Relaxed),
                    onchain_sim_pass_total.load(Ordering::Relaxed),
                    onchain_sim_fail_total.load(Ordering::Relaxed),
                    alt_misses_total.load(Ordering::Relaxed),
                    snap.warm_alts,
                    client_alts_cached,
                    client_alt_hits_total.load(Ordering::Relaxed),
                    client_alt_misses_total.load(Ordering::Relaxed),
                    shred_v0_pool_hits_total.load(Ordering::Relaxed),
                    shred_bad_batches_total.load(Ordering::Relaxed),
                    shred_watched_txs_total.load(Ordering::Relaxed),
                    shred_touches_pool_total.load(Ordering::Relaxed),
                    shred_decode_ok_total.load(Ordering::Relaxed),
                    shred_overlay_filtered_total.load(Ordering::Relaxed),
                    shred_dirty_collided_total.load(Ordering::Relaxed),
                    shred_ch_drop_total.load(Ordering::Relaxed),
                    shred_dec_direct_total.load(Ordering::Relaxed),
                    shred_dec_jup_total.load(Ordering::Relaxed),
                    shred_dec_pumpapp_total.load(Ordering::Relaxed),
                    shred_dec_dflow_total.load(Ordering::Relaxed),
                    shred_dec_okx_total.load(Ordering::Relaxed),
                    shred_dec_titan_total.load(Ordering::Relaxed),
                    shred_gate_skip_total.load(Ordering::Relaxed),
                    shred_preblock_cands_total.load(Ordering::Relaxed),
                    shred_rej_min_gross_total.load(Ordering::Relaxed),
                    shred_rej_ev_total.load(Ordering::Relaxed),
                    shred_rej_p90_total.load(Ordering::Relaxed),
                    shred_rej_tx_size_total.load(Ordering::Relaxed),
                    shred_rej_overlay_none_total.load(Ordering::Relaxed),
                    shred_top_rej_gross_lamports.load(Ordering::Relaxed),
                    curated_promotable.load(Ordering::Relaxed),
                    curated_total.load(Ordering::Relaxed),
                    ready_pools,
                    total_pools,
                    routes_total,
                    clock_ok,
                    bh_ok
                );
                if udp_shreds_enabled {
                    info!(
                        "[SHRED-UDP PULSE] rx={} src_rej={} parse_rej={} oow={} dedup={} sig_ok={} sig_unsched={} sig_rej={} fec_rec={} fec_fail={} batches={} seg_drop={} ch_drop={} rcvbuf={}",
                        udp_shred_stats.rx_packets.load(Ordering::Relaxed),
                        udp_shred_stats.source_rejected.load(Ordering::Relaxed),
                        udp_shred_stats.parse_rejected.load(Ordering::Relaxed),
                        udp_shred_stats.out_of_window.load(Ordering::Relaxed),
                        udp_shred_stats.dedup_dropped.load(Ordering::Relaxed),
                        udp_shred_stats.sig_verified_fec.load(Ordering::Relaxed),
                        udp_shred_stats.sig_unscheduled.load(Ordering::Relaxed),
                        udp_shred_stats.sig_rejected.load(Ordering::Relaxed),
                        udp_shred_stats.fec_recovered_shreds.load(Ordering::Relaxed),
                        udp_shred_stats.fec_recover_failed.load(Ordering::Relaxed),
                        udp_shred_stats.batches_emitted.load(Ordering::Relaxed),
                        udp_shred_stats.segments_invalid_dropped.load(Ordering::Relaxed),
                        udp_shred_stats.channel_dropped.load(Ordering::Relaxed),
                        udp_shred_stats.kernel_rcvbuf_bytes.load(Ordering::Relaxed),
                    );
                }
            }
        }
    }

    // Drain background tasks (releasing all cloned `TelemetryHandle` senders) within a bounded 3s grace window
    let abort_handles: Vec<tokio::task::AbortHandle> =
        bg_tasks.iter().map(JoinHandle::abort_handle).collect();
    let join_all = async move {
        for handle in bg_tasks {
            let _ = handle.await;
        }
    };
    if tokio::time::timeout(Duration::from_secs(3), join_all)
        .await
        .is_err()
    {
        for ah in abort_handles {
            ah.abort();
        }
        // Yield briefly so aborted tasks drop their local `TelemetryHandle` clones
        tokio::task::yield_now().await;
    }

    let final_frame = render_hft_tui_frame(&telemetry.snapshot());
    info!("[SHUTDOWN] Final Telemetry Snapshot:\n{}", final_frame);

    drop(telemetry);
    if let Some(shred_dec_t) = shred_dec_thread {
        match tokio::task::spawn_blocking(move || shred_dec_t.join()).await {
            Ok(Ok(())) => {
                info!("[SHUTDOWN] Dedicated fra-shred-dec ingress thread joined cleanly");
            }
            Ok(Err(_)) => {
                warn!("[SHUTDOWN] Dedicated fra-shred-dec ingress thread panicked during shutdown");
            }
            Err(e) => {
                warn!("[SHUTDOWN] Failed awaiting fra-shred-dec join: {}", e);
            }
        }
    }
    match tokio::task::spawn_blocking(move || brain_thread.join()).await {
        Ok(Ok(())) => {
            info!("[SHUTDOWN] Dedicated fra-brain-rt hot-path thread joined cleanly");
        }
        Ok(Err(_)) => {
            warn!("[SHUTDOWN] Dedicated fra-brain-rt hot-path thread panicked during shutdown");
        }
        Err(e) => {
            warn!("[SHUTDOWN] Failed awaiting fra-brain-rt join: {}", e);
        }
    }
    if let Some(rail_close) = swqos_rail.clone() {
        let _ = exec_handle
            .spawn(async move {
                rail_close.close().await;
            })
            .await;
    }
    match tokio::task::spawn_blocking(move || telemetry_thread.join()).await {
        Ok(Ok(())) => {
            info!("[SHUTDOWN] Dedicated arb-monitor WAL/SQLite OS thread flushed and joined cleanly");
        }
        Ok(Err(_)) => {
            warn!("[SHUTDOWN] Dedicated arb-monitor WAL/SQLite OS thread panicked during shutdown");
        }
        Err(e) => {
            warn!("[SHUTDOWN] Failed awaiting arb-monitor OS thread join: {}", e);
        }
    }
    Ok(())
}

fn record_dispatch_and_maybe_queue_reconcile(
    telemetry: &TelemetryHandle,
    reconcile_tx: Option<&mpsc::Sender<DispatchedPending>>,
    inflight_txs: Option<&AtomicUsize>,
    channel: &str,
    is_shred_source: bool,
    signed: &SignedV0Payload,
    solve_us: u64,
    wsol_mint: Pubkey,
    out_atas: Vec<Pubkey>,
) {
    let now_ms = now_unix_ms();
    let is_wsol = signed.opportunity.borrow_mint == wsol_mint;
    telemetry.try_record(TelemetryEvent::V0Dispatched {
        timestamp_unix_ms: now_ms,
        slot: signed.opportunity.detect_slot,
        channel: channel.to_string(),
        signature_b58: signed.signature_b58.clone(),
        borrow_mint_b58: signed.opportunity.borrow_mint.to_string(),
        is_wsol_borrow: is_wsol,
        flash_borrow_raw: signed.opportunity.flash_borrow_raw,
        kamino_fee_raw: signed.opportunity.kamino_fee_raw,
        partner_rebate_lamports: signed.opportunity.partner_rebate_lamports,
        expected_net_profit_raw: signed.opportunity.net_profit_raw,
        solve_and_build_us: solve_us,
        wire_bytes: signed.raw_tx_bytes.len() as u16,
        complexity: signed.opportunity.complexity,
    });
    if let Some(tx) = reconcile_tx {
        if let Ok(sig) = Signature::from_str(&signed.signature_b58) {
            match tx.try_send(DispatchedPending {
                sig,
                sig_b58: signed.signature_b58.clone(),
                slot: signed.opportunity.detect_slot,
                dispatched_at: Instant::now(),
                opp_group_key: (
                    signed.opportunity.detect_slot,
                    signed.opportunity.opportunity_id,
                ),
                is_wsol,
                use_own_wsol: signed.opportunity.use_own_wsol && is_wsol,
                is_blockrazor: channel == "blockrazor_swqos",
                is_swqos: channel == "erpc_swqos",
                is_shred_source,
                leg_pool_ids: signed.opportunity.legs.iter().map(|l| l.pool_id).collect(),
                expected_net_raw: signed.opportunity.net_profit_raw,
                rebate_lamports: signed.opportunity.partner_rebate_lamports,
                fee_lamports: signed.opportunity.base_tx_fee_lamports,
                lamports_per_1m_usdc:
                    arb_b2b_engine::blackbox_v0::latest_live_lamports_per_1m_usdc(),
                get_tx_retries: 0,
                out_atas,
            }) {
                Ok(()) => {
                    if let Some(infl) = inflight_txs {
                        infl.fetch_add(1, Ordering::Relaxed);
                    }
                }
                Err(e) => {
                    warn!(
                        sig = %signed.signature_b58,
                        %channel,
                        err = %e,
                        "[RECONCILE QUEUE FULL/CLOSED] Skipped inflight_txs increment on dropped reconcile enqueue"
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_parser_supports_default_run_help_and_check_only_modes() {
        assert_eq!(
            parse_cli_args(vec!["frankfurt_b2b_engine".into()]).unwrap(),
            CliMode::Run {
                config_path: "config.toml".into()
            }
        );
        assert_eq!(
            parse_cli_args(vec![
                "frankfurt_b2b_engine".into(),
                "config.kolibrio.frankfurt.example.toml".into()
            ])
            .unwrap(),
            CliMode::Run {
                config_path: "config.kolibrio.frankfurt.example.toml".into()
            }
        );
        assert_eq!(
            parse_cli_args(vec!["frankfurt_b2b_engine".into(), "--check-only".into()]).unwrap(),
            CliMode::CheckOnly {
                config_path: "config.toml".into()
            }
        );
        assert_eq!(
            parse_cli_args(vec![
                "frankfurt_b2b_engine".into(),
                "--check-only".into(),
                "config.kolibrio.frankfurt.example.toml".into()
            ])
            .unwrap(),
            CliMode::CheckOnly {
                config_path: "config.kolibrio.frankfurt.example.toml".into()
            }
        );
        assert_eq!(
            parse_cli_args(vec![
                "frankfurt_b2b_engine".into(),
                "config.kolibrio.frankfurt.example.toml".into(),
                "--check-only".into()
            ])
            .unwrap(),
            CliMode::CheckOnly {
                config_path: "config.kolibrio.frankfurt.example.toml".into()
            }
        );
        assert_eq!(
            parse_cli_args(vec![
                "frankfurt_b2b_engine".into(),
                "--check-swqos".into(),
                "config.kolibrio.frankfurt.live_025sol.example.toml".into()
            ])
            .unwrap(),
            CliMode::CheckSwqos {
                config_path: "config.kolibrio.frankfurt.live_025sol.example.toml".into()
            }
        );
        assert!(parse_cli_args(vec![
            "frankfurt_b2b_engine".into(),
            "--check-only".into(),
            "--check-swqos".into()
        ])
        .is_err());
        assert_eq!(
            parse_cli_args(vec!["frankfurt_b2b_engine".into(), "--help".into()]).unwrap(),
            CliMode::Help
        );
        assert!(parse_cli_args(vec!["frankfurt_b2b_engine".into(), "--bogus".into()]).is_err());
    }

    #[test]
    fn url_validator_accepts_env_placeholders_and_rejects_bad_schemes() {
        assert!(validate_endpoint_url(
            "erpc.rpc_endpoint",
            "https://edge.erpc.global?api-key={ERPC_EDGE_KEY}",
            &["http", "https"]
        )
        .is_ok());
        assert!(validate_endpoint_url(
            "b2b.ofa.endpoint_url",
            "https://fra-sol-rpc.kolibr.io/",
            &["http", "https"]
        )
        .is_ok());
        assert!(validate_endpoint_url(
            "b2b.ws_partners[0].ws_url",
            "wss://fra-sol-rpc.kolibr.io/ws",
            &["ws", "wss"]
        )
        .is_ok());
        assert!(validate_endpoint_url(
            "b2b.ws_partners[0].ws_url",
            "https://fra-sol-rpc.kolibr.io/ws",
            &["ws", "wss"]
        )
        .is_err());
        assert!(validate_endpoint_url("bad", "not-a-url", &["http", "https"]).is_err());
    }

    #[test]
    fn config_to_ws_and_ofa_wiring_validates_all_dialects_dry_run_and_helius_guard() {
        let fallback = Pubkey::new_unique();
        let partners = vec![
            B2bWsPartnerConfig {
                kind: "kolibrio".into(),
                ws_url: "wss://fra-sol-rpc.kolibr.io/ws".into(),
                ..B2bWsPartnerConfig::default()
            },
            B2bWsPartnerConfig {
                kind: "flowra".into(),
                ws_url: "wss://ooa.flowra.io/ws".into(),
                auth_bearer: "tok".into(),
                flowra_max_rebate_bps: 9_200,
                ..B2bWsPartnerConfig::default()
            },
        ];
        let built =
            build_ws_session_configs(&partners, fallback, DEFAULT_CALIBRATED_REBATE_BPS).unwrap();
        assert_eq!(built.len(), 2);
        assert_eq!(built[0].partner, B2bPartnerKind::KolibrioSealedWs);
        assert_eq!(built[1].partner, B2bPartnerKind::FlowraVisibleOoaWs);

        let bad_helius = B2bOfaConfig {
            enabled: true,
            provider: "helius".into(),
            endpoint_url: "https://fra-sender.helius-rpc.com/fast".into(),
            backrun_only: true,
            priority_micro_lamports: 1_000,
            timeout_ms: 200,
            ..B2bOfaConfig::default()
        };
        assert!(build_ofa_transport(&bad_helius, fallback, true).is_err());

        let good_kolibrio = B2bOfaConfig {
            provider: "kolibrio".into(),
            endpoint_url: "https://fra-sol-rpc.kolibr.io/".into(),
            ..bad_helius
        };
        let (transport, _mode) = build_ofa_transport(&good_kolibrio, fallback, true)
            .unwrap()
            .expect("enabled kolibrio OFA transport");
        assert!(transport.is_dry_run());
        assert_eq!(transport.endpoint_url(), "https://fra-sol-rpc.kolibr.io/");

        let (live_transport, _) = build_ofa_transport(&good_kolibrio, fallback, false)
            .unwrap()
            .expect("enabled live kolibrio OFA transport");
        assert!(!live_transport.is_dry_run());
    }

    #[test]
    fn shipped_kolibrio_frankfurt_example_toml_passes_check_only() {
        let cfg_path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("config.kolibrio.frankfurt.example.toml");
        let cfg = AppConfig::load(&cfg_path)
            .expect("config.kolibrio.frankfurt.example.toml must parse via AppConfig::load");
        assert!(
            cfg.execution.dry_run,
            "shipped Frankfurt Kolibrio template must default to Stage-1 dry_run = true"
        );
        assert!(cfg.b2b.enabled);
        assert!(cfg.b2b.ofa.enabled);
        assert!(cfg.b2b.ofa.is_kolibrio());
        run_check_only(cfg_path.to_str().expect("valid UTF-8 path"))
            .expect("--check-only must succeed with zero network calls");
    }

    #[test]
    fn v37_solver_cfg_uses_dedicated_borrow_caps_and_usdc_floor() {
        let cfg_path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("config.kolibrio.frankfurt.example.toml");
        let mut cfg = AppConfig::load(&cfg_path).unwrap();
        let defaults = SolverConfigInt::default();

        // Legacy behaviour when the dedicated fields are unset.
        cfg.b2b.max_borrow_wsol = 0.0;
        cfg.b2b.max_borrow_usdc = 0.0;
        cfg.b2b.min_net_profit_usdc = 0.0;
        cfg.brain.budget_sol = 50.0;
        cfg.scanner.sol_usd_price = 150.0;
        let legacy = build_solver_config_int(&cfg);
        assert_eq!(legacy.max_borrow_wsol_raw, 50_000_000_000);
        assert_eq!(legacy.max_borrow_usdc_raw, defaults.max_borrow_usdc_raw);
        assert_eq!(legacy.min_net_profit_usdc_raw, defaults.min_net_profit_usdc_raw);

        // Dedicated caps are independent of `budget_sol` and of each other.
        for usdc in [100_000.0f64, 300_000.0, 500_000.0, 2_000_000.0] {
            cfg.b2b.max_borrow_usdc = usdc;
            cfg.b2b.max_borrow_wsol = 2_000.0;
            cfg.b2b.min_net_profit_usdc = 0.25;
            let s = build_solver_config_int(&cfg);
            assert_eq!(s.max_borrow_usdc_raw, (usdc as u64) * 1_000_000);
            assert_eq!(s.max_borrow_wsol_raw, 2_000_000_000_000);
            assert_eq!(s.min_net_profit_usdc_raw, 250_000);
        }

        // A cap below the old 35k default is honoured (a cap must be able to lower risk).
        cfg.b2b.max_borrow_usdc = 10_000.0;
        assert_eq!(build_solver_config_int(&cfg).max_borrow_usdc_raw, 10_000_000_000);

        // Non-finite or negative values fall back to the legacy derivation.
        cfg.b2b.max_borrow_usdc = f64::NAN;
        cfg.b2b.max_borrow_wsol = -5.0;
        cfg.b2b.min_net_profit_usdc = f64::INFINITY;
        let bad = build_solver_config_int(&cfg);
        assert_eq!(bad.max_borrow_usdc_raw, legacy.max_borrow_usdc_raw);
        assert_eq!(bad.max_borrow_wsol_raw, legacy.max_borrow_wsol_raw);
        assert_eq!(bad.min_net_profit_usdc_raw, legacy.min_net_profit_usdc_raw);
    }

    #[test]
    fn v37_configured_2m_usdc_cap_is_still_clamped_by_live_kamino_vault() {
        let cfg_path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("config.kolibrio.frankfurt.example.toml");
        let mut cfg = AppConfig::load(&cfg_path).unwrap();
        cfg.b2b.max_borrow_usdc = 2_000_000.0;
        let s = build_solver_config_int(&cfg);
        assert_eq!(s.max_borrow_usdc_raw, 2_000_000_000_000);
        // 800k USDC really available in the vault => 99.5% of it, not the configured 2M.
        assert_eq!(
            clamp_borrow_cap_to_vault(s.max_borrow_usdc_raw, 800_000_000_000, 0),
            796_000_000_000
        );
        // Deep vault => the configured cap binds.
        assert_eq!(
            clamp_borrow_cap_to_vault(s.max_borrow_usdc_raw, 50_000_000_000_000, 0),
            2_000_000_000_000
        );
        // Drained vault => fail closed.
        assert_eq!(clamp_borrow_cap_to_vault(s.max_borrow_usdc_raw, 0, 0), 0);
    }

    #[test]
    fn v37_shipped_frankfurt_example_carries_v37_universe_flashloan_and_rails() {
        let cfg_path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("config.kolibrio.frankfurt.example.toml");
        let cfg = AppConfig::load(&cfg_path).unwrap();
        assert_eq!(cfg.b2b.max_curated_pools, 8_000);
        assert!(cfg.b2b.allow_usdc_borrow);
        assert_eq!(cfg.b2b.max_borrow_usdc, 500_000.0);
        assert_eq!(cfg.b2b.max_borrow_wsol, 2_000.0);
        assert!(cfg.b2b.min_net_profit_usdc > 0.0);
        assert_eq!(cfg.fees.max_tip_lamports, 500_000_000);
        assert_eq!(cfg.blockrazor.max_tps, 3);
        assert_eq!(cfg.blockrazor.min_send_interval_ms(), 334);
        assert!(cfg.erpc.leader_slots_enabled);
        assert_eq!(cfg.erpc.edge_rpc_endpoint, "");
        // The QUIC rail ships disabled: it needs the operator's registered identity keypair.
        assert!(!cfg.erpc_swqos.enabled);
        assert!(!cfg.erpc_swqos.tip_enabled);
        assert_eq!(
            cfg.erpc_swqos.min_tip_lamports,
            arb_config::ERPC_SWQOS_MIN_TIP_LAMPORTS
        );
        assert_eq!(cfg.erpc_swqos.region, "frankfurt");
        assert!(cfg.erpc_swqos.validate().is_ok());
        // Check --check-only succeeds on the shipped Frankfurt example config.
        assert!(run_check_only(cfg_path.to_str().unwrap()).is_ok());
        let s = build_solver_config_int(&cfg);
        assert!(s.allow_usdc_borrow);
        assert_eq!(s.max_borrow_usdc_raw, 500_000_000_000);
        assert_eq!(s.max_borrow_wsol_raw, 2_000_000_000_000);
        // Six end-to-end venues only.
        assert_eq!(cfg.scanner.dexes.len(), 6);
    }

    #[test]
    fn v37_decoupled_swqos_and_blockrazor_pacing_and_tip_builder() {
        let mut swqos_cfg = arb_config::ErpcSwqosConfig::default();
        assert_eq!(swqos_interval_ms_from_cfg(&swqos_cfg), 20);
        swqos_cfg.max_rps = 10;
        assert_eq!(swqos_interval_ms_from_cfg(&swqos_cfg), 100);
        swqos_cfg.max_rps = 500;
        assert_eq!(swqos_interval_ms_from_cfg(&swqos_cfg), 20);

        // Disabled -> None; enabled with tip_enabled=false -> 0 tip, no tip_account.
        let cursor = AtomicUsize::new(0);
        assert!(pick_swqos_build_config(false, false, 1_000_000, &cursor).is_none());
        let zero_tip = pick_swqos_build_config(true, false, 1_000_000, &cursor).unwrap();
        assert!(zero_tip.enabled);
        assert_eq!(zero_tip.tip_account, None);
        assert_eq!(zero_tip.min_tip_lamports, 0);

        // Enabled with tip_enabled=true -> rotates TIP_RECIPIENTS with >= 1_000_000 L.
        let t1 = pick_swqos_build_config(true, true, 1_000_000, &cursor).unwrap();
        let t2 = pick_swqos_build_config(true, true, 1_000_000, &cursor).unwrap();
        assert!(t1.tip_account.is_some());
        assert!(t2.tip_account.is_some());
        assert_ne!(t1.tip_account, t2.tip_account);
        assert_eq!(t1.min_tip_lamports, 1_000_000);

        // Independent pacing: 20 ms QUIC vs 334 ms BlockRazor do not block each other.
        let last_br = AtomicU64::new(0);
        let last_sw = AtomicU64::new(0);
        assert!(try_claim_jito_interval(&last_br, 334));
        assert!(try_claim_jito_interval(&last_sw, 20));
        assert!(!try_claim_jito_interval(&last_br, 334));
        assert!(!try_claim_jito_interval(&last_sw, 20));
        let now = now_mono_ms();
        last_sw.store(now.saturating_sub(25), Ordering::Relaxed);
        last_br.store(now.saturating_sub(25), Ordering::Relaxed);
        assert!(try_claim_jito_interval(&last_sw, 20));
        assert!(!try_claim_jito_interval(&last_br, 334));

        // Autonomous SWQoS unblocks opportunities below Jito's live tip floor.
        assert_eq!(effective_solver_relay_tip_floor(80_000, false), 80_000);
        assert_eq!(effective_solver_relay_tip_floor(80_000, true), 0);
    }

    #[test]
    fn effective_dry_run_and_solver_cfg_enforce_dual_gate_and_fee_config() {
        let cfg_path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("config.kolibrio.frankfurt.example.toml");
        let mut cfg = AppConfig::load(&cfg_path).unwrap();
        assert!(effective_dry_run(&cfg));
        cfg.execution.dry_run = false;
        cfg.execution.live_enabled = false;
        assert!(effective_dry_run(&cfg));
        cfg.execution.live_enabled = true;
        assert!(!effective_dry_run(&cfg));

        let s_cfg = build_solver_config_int(&cfg);
        assert_eq!(s_cfg.min_net_profit_wsol_raw, 25_000);
        assert_eq!(s_cfg.kamino_fee_ppm, 10);
        assert!(s_cfg.allow_usdc_borrow);
        assert_eq!(s_cfg.max_cu_limit, 600_000);
        assert_eq!(s_cfg.max_priority_fee_lamports, 50_000);
        assert_eq!(s_cfg.max_borrow_wsol_raw, 2_000_000_000_000);
        assert_eq!(s_cfg.inter_leg_safety_ppm, 0);
        assert_eq!(s_cfg.adaptive_inter_leg_safety_max_ppm, 1_200);
        assert_eq!(
            transport_kolibrio_delay_zero_check(&cfg.b2b.ofa, cfg.execution.dry_run),
            Some(0)
        );
    }

    fn transport_kolibrio_delay_zero_check(ofa: &B2bOfaConfig, dry_run: bool) -> Option<u64> {
        let (tr, _) = build_ofa_transport(ofa, Pubkey::new_unique(), dry_run).ok()??;
        tr.kolibrio_options().delay_ms
    }

    #[test]
    fn push_touched_mints_resolves_vault_and_array_keys_in_universe() {
        let wsol = Pubkey::from_str(SOL_MINT).unwrap();
        let usdc = Pubkey::from_str(USDC_MINT).unwrap();
        let meme = Pubkey::new_unique();
        let tok_prog = Pubkey::new_unique();
        let pool_pk = Pubkey::new_unique();
        let vault_a = Pubkey::new_unique();
        let arr_0 = Pubkey::new_unique();
        let uni = PoolUniverse::from_curated_pools(
            1,
            100,
            vec![arb_b2b_engine::CuratedPoolMeta {
                pool_pk,
                pool_b58: pool_pk.to_string(),
                dex: arb_b2b_engine::ExecutableDex::PumpSwap,
                program_id: arb_b2b_engine::ExecutableDex::PumpSwap
                    .program_id_str()
                    .parse()
                    .unwrap(),
                token_a_mint: meme,
                token_b_mint: wsol,
                token_a_program: tok_prog,
                token_b_program: tok_prog,
                decimals_a: 6,
                decimals_b: 9,
                vault_a: Some(vault_a),
                vault_b: None,
                amm_config: None,
                prewarmed_arrays: vec![arr_0],
                base_fee_ppm: 3_000,
                empirical_leg_cu_p99: 48_000,
                mev_score_scaled: 1,
            }],
            wsol,
            usdc,
            DEFAULT_CALIBRATED_REBATE_BPS,
        );
        let mut out = Vec::new();
        push_touched_mints(&uni, &vault_a.to_string(), &mut out);
        push_touched_mints(&uni, &arr_0.to_string(), &mut out);
        assert_eq!(out, vec![meme, meme]);
    }

    #[test]
    fn rewrite_signed_v0_for_sim_payer_preserves_wire_size_and_remaps_all_atas() {
        use solana_sdk::instruction::{AccountMeta, Instruction};
        use solana_sdk::message::{v0, VersionedMessage};
        use solana_sdk::transaction::VersionedTransaction;

        let ata_prog = Pubkey::from_str_const(ATA_PROGRAM_STR);
        let spl_prog = Pubkey::from_str_const(SPL_TOKEN_PROGRAM_STR);
        let t22_prog = Pubkey::from_str_const(TOKEN_2022_PROGRAM_STR);
        let derive_ata = |owner: &Pubkey, tok_prog: &Pubkey, mint: &Pubkey| -> Pubkey {
            Pubkey::find_program_address(
                &[owner.as_ref(), tok_prog.as_ref(), mint.as_ref()],
                &ata_prog,
            )
            .0
        };

        let real_kp = solana_sdk::signature::Keypair::new();
        let real_payer = real_kp.pubkey();
        let sim_payer = Pubkey::new_unique();
        let wsol = Pubkey::from_str_const(SOL_MINT);
        let usdc = Pubkey::from_str_const(USDC_MINT);
        let meme_t22 = Pubkey::new_unique();
        let prog_dummy = Pubkey::new_unique();

        let real_wsol_ata = derive_ata(&real_payer, &spl_prog, &wsol);
        let real_usdc_ata = derive_ata(&real_payer, &spl_prog, &usdc);
        let real_meme_t22_ata = derive_ata(&real_payer, &t22_prog, &meme_t22);

        let sim_wsol_ata = derive_ata(&sim_payer, &spl_prog, &wsol);
        let sim_usdc_ata = derive_ata(&sim_payer, &spl_prog, &usdc);
        let sim_meme_t22_ata = derive_ata(&sim_payer, &t22_prog, &meme_t22);

        let ix = Instruction {
            program_id: prog_dummy,
            accounts: vec![
                AccountMeta::new(real_payer, true),
                AccountMeta::new(real_wsol_ata, false),
                AccountMeta::new(real_usdc_ata, false),
                AccountMeta::new(real_meme_t22_ata, false),
                AccountMeta::new_readonly(wsol, false),
            ],
            data: vec![1, 2, 3],
        };
        let msg = v0::Message::try_compile(&real_payer, &[ix], &[], Hash::new_unique()).unwrap();
        let vtx = VersionedTransaction::try_new(VersionedMessage::V0(msg), &[&real_kp]).unwrap();
        let raw_tx_bytes = bincode::serialize(&vtx).unwrap();
        let opp = arb_b2b_engine::ArbOpportunity {
            opportunity_id: 1,
            detect_slot: 479_000_000,
            borrow_mint: wsol,
            flash_borrow_raw: 1_000_000_000,
            kamino_fee_raw: 10_000,
            expected_out_raw: 1_001_000_000,
            gross_profit_raw: 990_000,
            base_tx_fee_lamports: 5_000,
            partner_rebate_lamports: 0,
            relay_tip_lamports: 0,
            net_profit_raw: 984_000,
            calibrated_cu_limit: 200_000,
            priority_micro_lamports: 1_000,
            use_own_wsol: false,
            complexity: arb_b2b_engine::RouteComplexityClass::ThreeHopMixedDlmm,
            legs: [
                arb_b2b_engine::ResolvedLegInt {
                    pool_id: 0,
                    a_to_b: true,
                    input_mint: wsol,
                    output_mint: usdc,
                    amount_in_raw: 1_000_000_000,
                    expected_out_raw: 150_000_000,
                    min_out_raw: 149_000_000,
                },
                arb_b2b_engine::ResolvedLegInt {
                    pool_id: 1,
                    a_to_b: true,
                    input_mint: usdc,
                    output_mint: meme_t22,
                    amount_in_raw: 150_000_000,
                    expected_out_raw: 500_000_000,
                    min_out_raw: 499_000_000,
                },
                arb_b2b_engine::ResolvedLegInt {
                    pool_id: 2,
                    a_to_b: false,
                    input_mint: meme_t22,
                    output_mint: wsol,
                    amount_in_raw: 500_000_000,
                    expected_out_raw: 1_001_000_000,
                    min_out_raw: 1_000_989_000,
                },
            ]
            .into_iter()
            .collect(),
        };
        let payload = SignedV0Payload {
            raw_tx_bytes: raw_tx_bytes.clone(),
            base64_tx: B64.encode(&raw_tx_bytes),
            signature_b58: vtx.signatures[0].to_string(),
            opportunity: opp,
        };

        let rewritten_b64 = rewrite_signed_v0_for_sim_payer(&payload, real_payer, sim_payer)
            .expect("rewrite_signed_v0_for_sim_payer must succeed");
        let rewritten_raw = B64.decode(rewritten_b64).unwrap();
        assert_eq!(rewritten_raw.len(), raw_tx_bytes.len());

        let rewritten_vtx: VersionedTransaction = bincode::deserialize(&rewritten_raw).unwrap();
        assert_eq!(rewritten_vtx.signatures, vec![Signature::default()]);
        let VersionedMessage::V0(rewritten_msg) = rewritten_vtx.message else {
            panic!("expected V0 message");
        };
        assert_eq!(rewritten_msg.account_keys[0], sim_payer);
        assert!(rewritten_msg.account_keys.contains(&sim_wsol_ata));
        assert!(rewritten_msg.account_keys.contains(&sim_usdc_ata));
        assert!(rewritten_msg.account_keys.contains(&sim_meme_t22_ata));
        assert!(!rewritten_msg.account_keys.contains(&real_payer));
        assert!(!rewritten_msg.account_keys.contains(&real_wsol_ata));
        assert!(!rewritten_msg.account_keys.contains(&real_usdc_ata));
        assert!(!rewritten_msg.account_keys.contains(&real_meme_t22_ata));
    }

    #[test]
    fn min_context_slot_detector_and_solver_cascade_wiring() {
        let agave_err = serde_json::json!({
            "code": -32016,
            "message": "Minimum context slot has not been reached",
            "data": { "contextSlot": 479288570u64 }
        });
        assert_eq!(
            parse_min_context_slot_not_reached(&agave_err),
            Some(Some(479_288_570))
        );

        let erpc_wrapped = serde_json::json!({
            "code": -32000,
            "message": "upstream rpc error",
            "data": { "erpcCode": "ERPC_UPSTREAM_ERROR", "contextSlot": 479288569u64 }
        });
        assert_eq!(
            parse_min_context_slot_not_reached(&erpc_wrapped),
            Some(Some(479_288_569))
        );

        let erpc_generic_upstream = serde_json::json!({
            "code": -32000,
            "message": "upstream rpc error",
            "data": { "erpcCode": "ERPC_UPSTREAM_ERROR" }
        });
        assert_eq!(
            parse_min_context_slot_not_reached(&erpc_generic_upstream),
            None,
            "generic ERPC upstream errors without contextSlot or MinContextSlot text must not be classified as stale slot"
        );

        let other_err = serde_json::json!({
            "code": -32002,
            "message": "Transaction simulation failed"
        });
        assert_eq!(parse_min_context_slot_not_reached(&other_err), None);

        let mut cfg: AppConfig = toml::from_str(include_str!("../../config.toml")).unwrap();
        cfg.execution.inter_leg_safety_bps = 1.25;
        cfg.execution.inter_leg_atomic_guard = 3;
        let solver_cfg = build_solver_config_int(&cfg);
        assert_eq!(solver_cfg.inter_leg_safety_ppm, 125);
        assert_eq!(solver_cfg.inter_leg_atomic_guard, 3);
        assert!(!solver_cfg.pinocchio_router_enabled);

        cfg.execution.pinocchio_router_enabled = true;
        let router_cfg = build_solver_config_int(&cfg);
        assert_eq!(router_cfg.inter_leg_safety_ppm, 0);
        assert_eq!(router_cfg.adaptive_inter_leg_safety_max_ppm, 0);
        assert_eq!(router_cfg.inter_leg_atomic_guard, 0);
        assert!(router_cfg.pinocchio_router_enabled);
    }

    #[test]
    fn parse_confirmed_balance_and_rent_neutralizes_ata_rent_without_masking_tips_or_losses() {
        let payer = Pubkey::new_unique().to_string();
        let ata_new = Pubkey::new_unique().to_string();
        let jito_tip = Pubkey::new_unique().to_string();

        // Winning swap (+150k lamports profit) that ALSO pays SIMD-0437 1_488_440 ATA rent -> raw delta = -1_338_440.
        let win_with_ata = serde_json::json!({
            "transaction": {
                "message": {
                    "accountKeys": [payer, ata_new, jito_tip]
                }
            },
            "meta": {
                "preBalances":  [200_000_000i64, 0i64, 1_000_000i64],
                "postBalances": [198_661_560i64, 1_488_440i64, 1_150_000i64],
                "postTokenBalances": [
                    { "accountIndex": 1, "owner": payer, "mint": Pubkey::new_unique().to_string() }
                ]
            }
        });
        let (raw_delta, created_rent) =
            parse_confirmed_balance_and_rent_lamports(&win_with_ata, &payer, &[]).unwrap();
        assert_eq!(raw_delta, -1_338_440);
        assert_eq!(created_rent, ATA_RENT_LAMPORTS);
        let trading_pnl = raw_delta + created_rent as i64;
        assert_eq!(trading_pnl, 150_000);

        // Ensure 10 consecutive winning trades opening new ATAs do NOT trip RiskManager!
        let mut rm = arb_gate::RiskManager::new(0.20, 0.08, 5, 15_000);
        rm.set_hard_circuit_breaker(true);
        let mut wal: u64 = 200_000_000;
        for _ in 0..10 {
            wal = wal.saturating_sub(raw_delta.unsigned_abs());
            rm.record_cycle(trading_pnl as f64 / 1e9, wal as f64 / 1e9);
            assert!(
                rm.can_trade().0,
                "recoverable ATA rent must never trigger CIRCUIT_BREAKER_TRIPPED"
            );
        }

        // Genuine net loss on TX WITHOUT ATA/PDA rent creation must remain strictly negative!
        let true_loss = serde_json::json!({
            "transaction": {
                "message": {
                    "accountKeys": [payer, jito_tip]
                }
            },
            "meta": {
                "preBalances":  [200_000_000i64, 0i64],
                "postBalances": [199_900_000i64, 100_000i64]
            }
        });
        let (loss_raw, loss_rent) =
            parse_confirmed_balance_and_rent_lamports(&true_loss, &payer, &[]).unwrap();
        assert_eq!(loss_raw, -100_000);
        assert_eq!(loss_rent, 0);
        assert_eq!(loss_raw + loss_rent as i64, -100_000);

        // Newly created cold WSOL ATA holding 1_488_440 rent + 500_000 wrapped SOL profit:
        // `created_rent` MUST subtract WSOL raw amount (500_000) to avoid 2x profit double-count!
        let cold_wsol_tx = serde_json::json!({
            "transaction": {
                "message": {
                    "accountKeys": [payer, ata_new]
                }
            },
            "meta": {
                "preBalances":  [200_000_000i64, 0i64],
                "postBalances": [198_006_560i64, 1_988_440i64],
                "postTokenBalances": [
                    {
                        "accountIndex": 1,
                        "owner": payer,
                        "mint": SOL_MINT,
                        "uiTokenAmount": { "amount": "500000", "decimals": 9 }
                    }
                ]
            }
        });
        let (cold_raw, cold_rent) =
            parse_confirmed_balance_and_rent_lamports(&cold_wsol_tx, &payer, &[]).unwrap();
        assert_eq!(cold_raw, -1_993_440);
        assert_eq!(cold_rent, 1_488_440);
        let cold_wsol_delta = reconcile_wsol_token_delta(Some(&cold_wsol_tx), &payer, true);
        assert_eq!(cold_wsol_delta, 500_000);
        assert_eq!(cold_raw + cold_rent as i64 + cold_wsol_delta, -5_000); // exact -5k base fee only!
    }

    #[test]
    fn geyser_tx_coalescer_groups_same_txn_sig_and_prevents_tearing() {
        let mut coalescer = GeyserTxCoalescer::new();
        let t0 = Instant::now();
        let sig_a = [0xAA; 8];
        let sig_b = [0xBB; 8];

        let upd = |pk: &str, slot: u64, wv: u64, sig: Option<[u8; 8]>| ExactAccountUpdate {
            pubkey: pk.to_string(),
            slot,
            write_version: wv,
            txn_sig: sig,
            owner: [0u8; 32],
            lamports: 0,
            data: vec![wv as u8],
        };

        // Interleaved arrivals within the quiet window (`t0` and `t0 + 200 us`).
        coalescer.push(upd("PoolA", 500, 10, Some(sig_a)), t0);
        coalescer.push(upd("PoolB", 500, 11, Some(sig_b)), t0 + Duration::from_micros(100));
        coalescer.push(upd("VaultA", 500, 12, Some(sig_a)), t0 + Duration::from_micros(200));
        coalescer.push(upd("VaultB", 500, 13, Some(sig_b)), t0 + Duration::from_micros(200));
        coalescer.push(upd("BinArrayA", 500, 14, Some(sig_a)), t0 + Duration::from_micros(200));

        // Before quiet window expires, nothing is flushed (no torn partial tx commit).
        let (early, early_tx, early_multi) =
            coalescer.drain_ready(t0 + Duration::from_micros(200), false);
        assert!(early.is_empty());
        assert_eq!(early_tx, 0);
        assert_eq!(early_multi, 0);
        assert!(coalescer.next_flush_deadline().is_some());

        // Past quiet window (`t0 + 1100 us`), both full transactions flush in `(slot, min_wv)` order.
        let (ready, tx_batches, multi_batches) =
            coalescer.drain_ready(t0 + Duration::from_micros(1_100), false);
        assert_eq!(tx_batches, 2);
        assert_eq!(multi_batches, 2);
        let keys: Vec<&str> = ready.iter().map(|u| u.pubkey.as_str()).collect();
        assert_eq!(keys, vec!["PoolA", "VaultA", "BinArrayA", "PoolB", "VaultB"]);

        // Advancing slot immediately flushes the prior slot tx at `0 us` quiet wait.
        let t1 = t0 + Duration::from_millis(5);
        coalescer.push(upd("PriorPool", 500, 20, Some(sig_a)), t1);
        coalescer.push(upd("NextPool", 501, 21, Some(sig_b)), t1);
        let (slot_flush, batches, _) = coalescer.drain_ready(t1, false);
        assert_eq!(batches, 1);
        assert_eq!(slot_flush.len(), 1);
        assert_eq!(slot_flush[0].pubkey, "PriorPool");
    }

    #[test]
    fn blockrazor_rate_limiter_prioritizes_shred_over_geyser() {
        let now = now_mono_ms();
        let last_br = AtomicU64::new(now.saturating_sub(340));
        let shred_active = AtomicUsize::new(0);
        let shred_queued = AtomicUsize::new(0);

        // When Shred queue & active are idle, Geyser claims at >= 334 ms with ZERO preventive yield delay.
        assert!(try_claim_blockrazor_for_geyser(
            &last_br,
            &shred_active,
            &shred_queued,
            334,
            0
        ));
        assert!(!try_claim_jito_interval(&last_br, 334));

        // Even well past +334 ms, queued OR active ShredStream strictly blocks Geyser.
        last_br.store(now_mono_ms().saturating_sub(1_000), Ordering::Relaxed);
        shred_queued.store(1, Ordering::Release);
        assert!(!try_claim_blockrazor_for_geyser(
            &last_br,
            &shred_active,
            &shred_queued,
            334,
            0
        ));
        shred_queued.store(0, Ordering::Release);
        shred_active.store(1, Ordering::Release);
        assert!(!try_claim_blockrazor_for_geyser(
            &last_br,
            &shred_active,
            &shred_queued,
            334,
            0
        ));

        // Shred always claims cleanly at >= 334 ms once idle.
        shred_active.store(0, Ordering::Release);
        assert!(try_claim_jito_interval(&last_br, 334));
    }

    #[test]
    fn v37_risk_pnl_uses_realized_usdc_delta_not_quote() {
        assert_eq!(risk_pnl_lamports(-70_000, true, Some(50_000_000)), -70_000);
        // 50 USDC realized: 50e6 * 6.667 - 70_000 lamports of fees.
        assert_eq!(risk_pnl_lamports(-70_000, false, Some(50_000_000)), 333_280_000);
        // Landed below quote with a realized USDC loss: the loss is booked.
        assert_eq!(risk_pnl_lamports(-70_000, false, Some(-3_000_000)), -20_071_000);
        // Unknown delta stays conservative.
        assert_eq!(risk_pnl_lamports(-70_000, false, None), -70_000);
        let tx = serde_json::json!({"meta": {
            "preTokenBalances": [
                {"owner": "P", "mint": "U", "uiTokenAmount": {"amount": "1000"}},
                {"owner": "X", "mint": "U", "uiTokenAmount": {"amount": "9"}}
            ],
            "postTokenBalances": [
                {"owner": "P", "mint": "U", "uiTokenAmount": {"amount": "1750"}},
                {"owner": "P", "mint": "W", "uiTokenAmount": {"amount": "5"}}
            ]
        }});
        assert_eq!(parse_payer_token_delta_raw(&tx, "P", "U"), Some(750));
        assert_eq!(parse_payer_token_delta_raw(&serde_json::json!({}), "P", "U"), None);
        // No token-balance data at all -> unknown, never a silent 0.
        assert_eq!(parse_payer_token_delta_raw(&serde_json::json!({"meta": {}}), "P", "U"), None);
        assert_eq!(
            parse_payer_token_delta_raw(
                &serde_json::json!({"meta": {"preTokenBalances": null, "postTokenBalances": null}}),
                "P",
                "U"
            ),
            None
        );
        // Cold ATA created in-TX: only the post side exists -> full post amount is the delta.
        let cold = serde_json::json!({"meta": {"postTokenBalances": [
            {"owner": "P", "mint": "U", "uiTokenAmount": {"amount": "1750"}}
        ]}});
        assert_eq!(parse_payer_token_delta_raw(&cold, "P", "U"), Some(1750));
        // Corrupt (non-array, non-null) side -> unknown.
        let corrupt = serde_json::json!({"meta": {"preTokenBalances": "x", "postTokenBalances": []}});
        assert_eq!(parse_payer_token_delta_raw(&corrupt, "P", "U"), None);
    }

    #[test]
    fn v36_clamp_eval_cfg_to_live_kamino_vaults_clamps_and_fails_closed() {
        let payer = Pubkey::new_unique();
        let kamino = kamino_flash::real::build_reserve_pair_for_payer(
            &payer,
            &arb_config::KaminoConfig::default(),
        )
        .expect("kamino reserves");
        let wsol_v = arb_quote_exact::pda::from_b58(&kamino.wsol.reserve_source_liquidity).unwrap();
        let usdc_v = arb_quote_exact::pda::from_b58(&kamino.usdc.reserve_source_liquidity).unwrap();

        let mk_spl = |amt: u64| {
            let mut d = vec![0u8; 165];
            d[64..72].copy_from_slice(&amt.to_le_bytes());
            d[108] = 1; // Initialized
            d
        };

        // 1. Live vaults clamp to 99.5%.
        let mut store = AccountStore::new();
        store.upsert(wsol_v, 100, &mk_spl(1_000_000_000_000)); // 1,000 SOL
        store.upsert(usdc_v, 100, &mk_spl(2_000_000_000_000)); // 2,000,000 USDC
        let mut cfg = SolverConfigInt {
            max_borrow_wsol_raw: 10_000_000_000_000,
            max_borrow_usdc_raw: 5_000_000_000_000,
            own_wsol_balance_raw: 0,
            ..SolverConfigInt::default()
        };
        clamp_eval_cfg_to_live_kamino_vaults(&mut cfg, &store, &kamino);
        assert_eq!(cfg.max_borrow_wsol_raw, 995_000_000_000);
        assert_eq!(cfg.max_borrow_usdc_raw, 1_990_000_000_000);

        // 2. Drained Kamino vaults fail-closed (0), while preserving Own-WSOL inventory on WSOL.
        store.upsert(wsol_v, 101, &mk_spl(0));
        store.upsert(usdc_v, 101, &mk_spl(0));
        let mut cfg_drained = SolverConfigInt {
            max_borrow_wsol_raw: 10_000_000_000_000,
            max_borrow_usdc_raw: 5_000_000_000_000,
            own_wsol_balance_raw: 5_000_000_000, // 5 SOL Own-WSOL
            ..SolverConfigInt::default()
        };
        clamp_eval_cfg_to_live_kamino_vaults(&mut cfg_drained, &store, &kamino);
        assert_eq!(cfg_drained.max_borrow_wsol_raw, 5_000_000_000);
        assert_eq!(cfg_drained.max_borrow_usdc_raw, 0);

        let mut cfg_zero_own = SolverConfigInt {
            max_borrow_wsol_raw: 10_000_000_000_000,
            own_wsol_balance_raw: 0,
            ..SolverConfigInt::default()
        };
        clamp_eval_cfg_to_live_kamino_vaults(&mut cfg_zero_own, &store, &kamino);
        assert_eq!(cfg_zero_own.max_borrow_wsol_raw, 0);
    }

    #[test]
    fn extract_first_tx_sig_supports_v0_and_simd0385_v1() {
        let mut legacy = vec![1u8];
        let expected_v0 = [0x42u8; 64];
        legacy.extend_from_slice(&expected_v0);
        legacy.extend_from_slice(&[0u8; 32]);
        assert_eq!(extract_first_tx_sig(&legacy), Some(expected_v0));

        // SIMD-0385 V1: 0x81, n_sigs=2, n_ro_s=0, n_ro_u=0, cfg_mask=0, 32B lifetime, n_ixs=0, n_addr=0, then 2x64B sigs
        let mut v1 = vec![0x81, 2, 0, 0, 0, 0, 0, 0];
        v1.extend_from_slice(&[0u8; 32]); // lifetime
        v1.push(0); // n_ixs
        v1.push(0); // n_addr
        let sig1 = [0x11u8; 64];
        let sig2 = [0x22u8; 64];
        v1.extend_from_slice(&sig1);
        v1.extend_from_slice(&sig2);
        assert_eq!(extract_first_tx_sig(&v1), Some(sig1));

        assert_eq!(extract_first_tx_sig(&[0x81, 0, 0, 0]), None);
    }

    #[test]
    fn native_sol_guard_and_live_fx_pnl_cover_own_wsol_and_usdc() {
        let wsol = Pubkey::new_unique();
        let usdc = Pubkey::new_unique();
        let opp_kamino_wsol = ArbOpportunity {
            opportunity_id: 1,
            detect_slot: 100,
            borrow_mint: wsol,
            flash_borrow_raw: 1_000_000,
            kamino_fee_raw: 10,
            expected_out_raw: 1_200_000,
            gross_profit_raw: 200_000,
            base_tx_fee_lamports: 15_000,
            partner_rebate_lamports: 80_000,
            relay_tip_lamports: 50_000,
            net_profit_raw: 54_990,
            calibrated_cu_limit: 200_000,
            priority_micro_lamports: 0,
            use_own_wsol: false,
            complexity: arb_b2b_engine::RouteComplexityClass::TwoHopCpmmOnly,
            legs: Default::default(),
        };
        assert_eq!(
            required_native_sol_lamports(100_000, 2_039_280, &opp_kamino_wsol, &wsol, true),
            2_139_280
        );
        assert_eq!(
            required_native_sol_lamports(100_000, 2_039_280, &opp_kamino_wsol, &wsol, false),
            2_139_280 + 50_000 + 15_000 + 80_000
        );

        let mut opp_own_wsol = opp_kamino_wsol.clone();
        opp_own_wsol.use_own_wsol = true;
        assert_eq!(
            required_native_sol_lamports(100_000, 0, &opp_own_wsol, &wsol, false),
            100_000 + 50_000 + 15_000 + 80_000
        );

        let mut opp_kamino_usdc = opp_kamino_wsol;
        opp_kamino_usdc.borrow_mint = usdc;
        assert_eq!(
            required_native_sol_lamports(100_000, 0, &opp_kamino_usdc, &wsol, true),
            100_000 + 50_000 + 15_000 + 80_000
        );

        // Live FX: $200/SOL => 5_000_000 lamports per 1M micro-USDC; +2_000_000 micro-USDC = +10_000_000 lamports
        assert_eq!(
            risk_pnl_lamports_with_fx(-50_000, false, Some(2_000_000), 5_000_000),
            9_950_000
        );
    }

    #[test]
    fn shred_quic_cadence_monotonic_wal_and_get_tx_retry_gates() {
        // Fix #1: BlockRazor HTTP (334 ms) and SWQoS QUIC (20 ms) pace independently.
        let sw_cfg = arb_config::ErpcSwqosConfig::default();
        assert_eq!(swqos_interval_ms_from_cfg(&sw_cfg), 20);
        let br_cfg = arb_config::BlockrazorConfig {
            max_tps: 3,
            ..arb_config::BlockrazorConfig::default()
        };
        assert_eq!(br_cfg.min_send_interval_ms(), 334);

        // Fix #3: Monotonic postBalances[0] never double-subtracts delta when Geyser already updated wal.
        let wal = AtomicU64::new(1_000_000_000);
        let wal_slot = AtomicU64::new(500);
        // Same slot confirmation stores exact postBalances[0] (not prev - delta!).
        assert_eq!(update_native_wal_monotonic(&wal, &wal_slot, 500, 999_800_000), 999_800_000);
        // Earlier slot confirmation cannot overwrite a newer Geyser slot balance.
        assert_eq!(update_native_wal_monotonic(&wal, &wal_slot, 501, 999_700_000), 999_700_000);
        assert_eq!(update_native_wal_monotonic(&wal, &wal_slot, 500, 1_234_567_890), 999_700_000);

        // Fix #4: Confirmed TX with null getTransaction retries up to 5 times inside 150-slot TTL.
        assert!(should_requeue_missing_confirmed_tx(false, 0, 500, 505));
        assert!(should_requeue_missing_confirmed_tx(false, 4, 500, 650));
        assert!(!should_requeue_missing_confirmed_tx(false, 5, 500, 505));
        assert!(!should_requeue_missing_confirmed_tx(true, 0, 500, 505));
        assert!(!should_requeue_missing_confirmed_tx(false, 0, 500, 651));
    }

    #[test]
    fn lot6_red_closed_wsol_ata_resets_own_wsol_bal_to_zero() {
        let own_wsol = AtomicU64::new(5_000_000_000);
        let mut ata_data = vec![0u8; 165];
        ata_data[64..72].copy_from_slice(&2_500_000_000u64.to_le_bytes());
        update_own_wsol_ata_balance(&own_wsol, 2_039_280, &ata_data);
        assert_eq!(own_wsol.load(Ordering::Relaxed), 2_500_000_000);

        // Closed / reclaimed WSOL ATA delivers `lamports = 0` & empty data: must zero out!
        update_own_wsol_ata_balance(&own_wsol, 0, &[]);
        assert_eq!(
            own_wsol.load(Ordering::Relaxed),
            0,
            "closed WSOL ATA update must reset own_wsol_bal to 0"
        );
    }

    #[test]
    fn lot6_red_extend_universe_svm_extra_keys_includes_observation_and_oracle_accounts() {
        let wsol: Pubkey = SOL_MINT.parse().unwrap();
        let usdc: Pubkey = USDC_MINT.parse().unwrap();
        let meme = Pubkey::new_unique();
        let tok_prog: Pubkey = SPL_TOKEN_PROGRAM_STR.parse().unwrap();

        let cpmm_pool = Pubkey::new_unique();
        let clmm_pool = Pubkey::new_unique();
        let dlmm_pool = Pubkey::new_unique();
        let cpmm_obs = Pubkey::new_unique();
        let clmm_obs = Pubkey::new_unique();
        let dlmm_oracle = Pubkey::new_unique();
        let cfg_pk = Pubkey::new_unique();

        let mut cpmm_raw = vec![0u8; 637];
        cpmm_raw[8..40].copy_from_slice(&cfg_pk.to_bytes());
        cpmm_raw[296..328].copy_from_slice(&cpmm_obs.to_bytes());

        let mut clmm_raw = vec![0u8; 1544];
        clmm_raw[9..41].copy_from_slice(&cfg_pk.to_bytes());
        clmm_raw[201..233].copy_from_slice(&clmm_obs.to_bytes());

        let mut dlmm_raw = vec![0u8; 904];
        dlmm_raw[552..584].copy_from_slice(&dlmm_oracle.to_bytes());

        let mut store = AccountStore::new();
        for (pk, bytes) in [
            (cpmm_pool, cpmm_raw),
            (clmm_pool, clmm_raw),
            (dlmm_pool, dlmm_raw),
        ] {
            store.track(pk.to_bytes());
            store.upsert_from_rpc(pk.to_bytes(), 100, &bytes);
        }

        let uni = PoolUniverse::from_curated_pools(
            1,
            100,
            vec![
                arb_b2b_engine::CuratedPoolMeta {
                    pool_pk: cpmm_pool,
                    pool_b58: cpmm_pool.to_string(),
                    dex: ExecutableDex::RaydiumCpmm,
                    program_id: ExecutableDex::RaydiumCpmm.program_id_str().parse().unwrap(),
                    token_a_mint: wsol,
                    token_b_mint: meme,
                    token_a_program: tok_prog,
                    token_b_program: tok_prog,
                    decimals_a: 9,
                    decimals_b: 6,
                    vault_a: Some(Pubkey::new_unique()),
                    vault_b: Some(Pubkey::new_unique()),
                    amm_config: Some(cfg_pk),
                    prewarmed_arrays: Vec::new(),
                    base_fee_ppm: 2500,
                    empirical_leg_cu_p99: 42_000,
                    mev_score_scaled: 1,
                },
                arb_b2b_engine::CuratedPoolMeta {
                    pool_pk: clmm_pool,
                    pool_b58: clmm_pool.to_string(),
                    dex: ExecutableDex::RaydiumClmm,
                    program_id: ExecutableDex::RaydiumClmm.program_id_str().parse().unwrap(),
                    token_a_mint: meme,
                    token_b_mint: wsol,
                    token_a_program: tok_prog,
                    token_b_program: tok_prog,
                    decimals_a: 6,
                    decimals_b: 9,
                    vault_a: Some(Pubkey::new_unique()),
                    vault_b: Some(Pubkey::new_unique()),
                    amm_config: Some(cfg_pk),
                    prewarmed_arrays: Vec::new(),
                    base_fee_ppm: 2500,
                    empirical_leg_cu_p99: 66_000,
                    mev_score_scaled: 1,
                },
                arb_b2b_engine::CuratedPoolMeta {
                    pool_pk: dlmm_pool,
                    pool_b58: dlmm_pool.to_string(),
                    dex: ExecutableDex::MeteoraDlmm,
                    program_id: ExecutableDex::MeteoraDlmm.program_id_str().parse().unwrap(),
                    token_a_mint: meme,
                    token_b_mint: wsol,
                    token_a_program: tok_prog,
                    token_b_program: tok_prog,
                    decimals_a: 6,
                    decimals_b: 9,
                    vault_a: Some(Pubkey::new_unique()),
                    vault_b: Some(Pubkey::new_unique()),
                    amm_config: None,
                    prewarmed_arrays: Vec::new(),
                    base_fee_ppm: 1000,
                    empirical_leg_cu_p99: 75_000,
                    mev_score_scaled: 1,
                },
            ],
            wsol,
            usdc,
            DEFAULT_CALIBRATED_REBATE_BPS,
        );
        let mut sub_keys = uni.all_subscribed_account_pubkeys();
        extend_universe_svm_extra_keys(&uni, &store, &mut sub_keys);
        assert!(sub_keys.contains(&cpmm_obs), "missing CPMM observationState");
        assert!(sub_keys.contains(&clmm_obs), "missing CLMM observationKey");
        assert!(sub_keys.contains(&dlmm_oracle), "missing DLMM oracle");
    }

    #[test]
    fn lot6_red_stream_scope_includes_seeded_atas_and_pumpswap_boot_keys_without_polluting_dynamic_watch() {
        let mut store = AccountStore::with_max_slot_lag(2);
        let init_pk = Pubkey::new_unique();
        let seeded_ata = Pubkey::new_unique();
        let ps_fee_vault = Pubkey::new_unique();
        let mut boot_static = HashSet::from([init_pk.to_string()]);
        store.track(init_pk.to_bytes());
        let watch_dyn = Arc::new(std::sync::RwLock::new(boot_static.clone()));
        let full_scope = Arc::new(PlRwLock::new(FxHashSet::default()));
        store.set_stream_scope(Some(StreamScope {
            static_keys: boot_static.clone(),
            dynamic: Arc::clone(&watch_dyn),
        }));
        store.set_binary_dynamic_scope(Some(Arc::clone(&full_scope)));

        apply_boot_static_keys_scope(
            &mut store,
            &mut boot_static,
            &watch_dyn,
            &full_scope,
            &[seeded_ata, ps_fee_vault],
        );

        assert!(
            full_scope.read().contains(&seeded_ata.to_bytes())
                && full_scope.read().contains(&ps_fee_vault.to_bytes()),
            "AccountStore binary dynamic scope must include seeded ATAs & PumpSwap fee keys"
        );
        assert!(
            boot_static.contains(&seeded_ata.to_string()),
            "boot_static must retain seeded ATAs"
        );
    }

    #[test]
    fn lot6_red_solver_cfg_wires_priority_fee_own_wsol_and_preserves_wsol_ata_when_own_wsol_active() {
        let cfg_path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("config.kolibrio.frankfurt.example.toml");
        let mut cfg = AppConfig::load(&cfg_path).unwrap();
        cfg.execution.own_wsol_enabled = true;
        cfg.execution.inline_close_wsol_ata = true;
        cfg.fees.priority_fee_micro_lamports = 25_000;

        let mut s = build_solver_config_int(&cfg);
        assert_eq!(s.default_cu_price_micro_lamports, 25_000);
        assert!(
            !s.inline_close_wsol_ata,
            "inline_close_wsol_ata must be disabled when own_wsol_enabled is true"
        );

        s.inline_close_wsol_ata = true;
        sync_live_own_wsol_into_solver_cfg(&mut s, false, 500_000_000);
        assert_eq!(s.own_wsol_balance_raw, 0);
        assert!(s.inline_close_wsol_ata);

        sync_live_own_wsol_into_solver_cfg(&mut s, true, 500_000_000);
        assert_eq!(s.own_wsol_balance_raw, 500_000_000);
        assert!(
            !s.inline_close_wsol_ata,
            "active Own-WSOL must force inline_close_wsol_ata = false to protect persistent WSOL ATA"
        );
    }

    #[test]
    fn lot6_red_kolibrio_delay_ms_zero_for_atomic_and_none_for_backrun_only() {
        let mut ofa_cfg = B2bOfaConfig::default();
        ofa_cfg.enabled = true;
        ofa_cfg.provider = "kolibrio".into();
        ofa_cfg.endpoint_url = "https://fra-sol-rpc.kolibr.io/".into();
        ofa_cfg.backrun_only = true;
        ofa_cfg.broadcast_mode = "backrun_only".into();
        ofa_cfg.delay_ms = None;

        let (tr, _) = build_ofa_transport(&ofa_cfg, Pubkey::new_unique(), true)
            .expect("valid ofa cfg")
            .expect("transport present");
        assert_eq!(
            tr.kolibrio_options().delay_ms,
            None,
            "backrun_only mode must not force delay_ms=0"
        );
    }

    #[test]
    fn lot6_red_reconciler_sibling_opp_group_exempts_multi_rail_self_collision() {
        let mut landed = FxHashSet::default();
        landed.insert((480_000_000u64, 7u64));
        assert!(
            !should_penalize_risk_on_revert((480_000_000, 7), &landed),
            "losing sibling TX from already-landed opp_group_key must not trip RiskManager"
        );
        assert!(
            should_penalize_risk_on_revert((480_000_001, 8), &landed),
            "unrelated reverted TX without a landed sibling must still penalize RiskManager"
        );
    }

    #[test]
    fn lot6_red_check_only_rejects_missing_router_elf_in_live_stage2_and_reports_zero_simgate_retry() {
        let cfg_path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("config.kolibrio.frankfurt.example.toml");
        let mut cfg = AppConfig::load(&cfg_path).unwrap();
        assert_eq!(effective_simgate_retry_ms(&cfg), 0);

        cfg.execution.dry_run = false;
        cfg.execution.live_enabled = true;
        cfg.execution.pinocchio_router_enabled = true;
        cfg.execution.pinocchio_router_program_id = Pubkey::new_unique().to_string();
        cfg.execution.in_ram_svm_sim_enabled = true;
        cfg.execution.pinocchio_router_elf_path = "/nonexistent/arb_pinocchio_router.so".into();
        assert!(
            validate_live_router_prereqs(&cfg, false).is_err(),
            "missing router ELF in live Stage-2 must fail validation"
        );
    }

    #[test]
    fn lot6_red_swqos_submit_records_prometheus_swqos_counter_and_inram_boot_ready_starts_false() {
        let sim = init_inram_svm_for_startup(true).expect("inram svm enabled");
        assert!(
            !sim.is_boot_ready(),
            "InRamSvmSimulator must start with boot_ready = false until ELFs finish loading"
        );
        let before = arb_metrics::METRICS.tx_submitted_swqos.load(Ordering::Relaxed);
        arb_metrics::METRICS.record_tx_submitted(arb_metrics::RelayType::Swqos);
        assert_eq!(
            arb_metrics::METRICS.tx_submitted_swqos.load(Ordering::Relaxed),
            before + 1
        );
        assert!(arb_metrics::METRICS
            .export_prometheus()
            .contains("arb_tx_submitted_total{relay=\"swqos\"}"));
    }

    #[test]
    fn live_025sol_frankfurt_profile_parses_and_arms_swqos_zero_tip_and_budget_guards() {
        let cfg_path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("config.kolibrio.frankfurt.live_025sol.example.toml");
        let cfg = AppConfig::load(&cfg_path)
            .expect("config.kolibrio.frankfurt.live_025sol.example.toml must load");
        assert!(cfg.execution.dry_run);
        assert!(cfg.execution.simulate_in_dry_run);
        assert!(cfg.execution.own_wsol_enabled);
        assert!(!cfg.execution.inline_close_wsol_ata);
        assert!(
            cfg.execution.min_alt_extend_balance_sol >= 0.075
                && cfg.execution.min_alt_extend_balance_sol <= 0.080,
            "0.25 SOL profile reserve must allow 1 full 256-key ALT while keeping >= 0.075 SOL liquid"
        );
        assert_eq!(cfg.risk.min_hub_balance_sol, 0.030);
        assert_eq!(cfg.risk.max_daily_loss_sol, 0.015);
        assert_eq!(cfg.risk.max_session_loss_lamports, 3_000_000);
        assert_eq!(cfg.fees.max_priority_fee_lamports, 300_000);
        assert_eq!(cfg.execution.min_gross_profit_lamports, 160_000);
        assert_eq!(cfg.execution.whale_trap_gross_lamports, 5_000_000);
        assert_eq!(cfg.execution.whale_trap_max_prio_lamports, 0);
        assert_eq!(cfg.execution.max_inflight_tx_per_slot, 1);
        assert!(cfg.execution.fail_closed_on_unknown_rtt);
        assert_eq!(cfg.execution.max_leader_rtt_ms, 25);
        assert!(cfg.execution.enforce_next_leader_on_last_slot);
        assert!(!cfg.execution.jito_bundle_enabled);
        assert!(!cfg.execution.jito_bundle_only);
        assert_eq!(cfg.execution.jito_min_gross_lamports, 0);
        assert!(cfg.network.jito_block_engine_url.is_empty());
        assert!(cfg.network.jito_tip_accounts.is_empty());
        assert!(cfg.b2b.freeze_after_warmup);
        assert!(!cfg.blockrazor.enabled);
        assert!(!cfg.b2b.ofa.enabled);
        assert!(cfg.erpc_swqos.enabled);
        assert!(!cfg.erpc_swqos.tip_enabled);
        assert_eq!(cfg.erpc_swqos.max_rps, 50);
        assert_eq!(cfg.erpc_swqos.region, "frankfurt");
        assert_eq!(
            cfg.b2b.ofa.rev_recv_address,
            "5EH6qM4b3mqW2WnagpakTj4YJgyVUCKiJFqr6GoDY6Fe"
        );
        assert_eq!(cfg.scanner.dexes.len(), 5);
        assert!(!cfg.scanner.dexes.iter().any(|d| d == "meteora_dlmm"));
        run_check_only(cfg_path.to_str().expect("utf8 path"))
            .expect("0.25 SOL profile must pass --check-only");
        assert_eq!(cfg.rt.brain_cpu, 1);
        assert_eq!(cfg.rt.network_cpu, 2);
        assert_eq!(cfg.rt.execution_cpu, 3);
    }

    #[test]
    fn reconciler_defers_colliding_sibling_and_books_collateral_fee_loss() {
        let k = (480_000_000u64, 7u64);
        assert!(should_defer_reverted_sibling_for_settlement(k, 0, true));
        assert!(should_defer_reverted_sibling_for_settlement(k, 1, true));
        assert!(!should_defer_reverted_sibling_for_settlement(k, 2, true));
        assert!(!should_defer_reverted_sibling_for_settlement(k, 0, false));

        let mut rm = RiskManager::new(0.25, 0.030, 5, 10_000);
        rm.set_max_daily_loss(0.025);
        rm.set_max_revert_rate_pct(20.0);

        // Exempted sibling collision (penalize_risk = false) MUST still deduct SOL fee loss
        // without tripping consecutive_failures or revert rate.
        apply_reconciled_revert_to_risk(&mut rm, 25_000_000, 225_000_000, false);
        assert_eq!(rm.cycles_executed(), 0);
        assert_eq!(rm.snapshot().total_submitted_cycles, 0);
        assert!(!rm.is_circuit_breaker_tripped());
        assert_eq!(rm.can_trade(), (false, "MAX_DAILY_LOSS_REACHED"));
    }

    #[test]
    fn shadow_alt_detection_matches_0x5a_prefix_only() {
        use solana_sdk::{
            hash::Hash,
            message::{v0::MessageAddressTableLookup, v0::Message as V0Msg, VersionedMessage},
            transaction::VersionedTransaction,
        };
        let mut bytes = [0x5Au8; 32];
        bytes[31] = 0x5B;
        let shadow_pk = Pubkey::new_from_array(bytes);
        let real_pk = Pubkey::new_unique();
        assert!(is_shadow_alt_pk(&shadow_pk));
        assert!(!is_shadow_alt_pk(&real_pk));

        let build_tx_bytes = |alt_key: Pubkey| -> Vec<u8> {
            let mut msg = V0Msg::default();
            msg.recent_blockhash = Hash::new_unique();
            msg.address_table_lookups.push(MessageAddressTableLookup {
                account_key: alt_key,
                writable_indexes: vec![0],
                readonly_indexes: vec![],
            });
            let tx = VersionedTransaction {
                signatures: vec![],
                message: VersionedMessage::V0(msg),
            };
            bincode::serialize(&tx).expect("serialize v0 tx")
        };

        assert!(tx_uses_shadow_alt(&build_tx_bytes(shadow_pk)));
        assert!(!tx_uses_shadow_alt(&build_tx_bytes(real_pk)));
        assert!(!tx_uses_shadow_alt(&[]));
    }

    #[test]
    fn stage2a_slot_budget_and_session_loss_guards_enforce_atomic_limits() {
        assert_eq!(effective_exact_max_slot_lag(0), 2);
        assert_eq!(effective_exact_max_slot_lag(1), 1);
        assert_eq!(effective_exact_max_slot_lag(3), 3);

        let packed = AtomicU64::new(0);
        assert!(!slot_tx_budget_exhausted(&packed, 482_303_267, 1));
        assert!(try_claim_slot_tx_budget(&packed, 482_303_267, 1));
        assert!(slot_tx_budget_exhausted(&packed, 482_303_267, 1));
        assert!(!try_claim_slot_tx_budget(&packed, 482_303_267, 1));
        // Next slot resets budget cleanly
        assert!(!slot_tx_budget_exhausted(&packed, 482_303_268, 1));
        assert!(try_claim_slot_tx_budget(&packed, 482_303_268, 1));

        let sess_pnl = AtomicI64::new(0);
        assert!(!session_loss_limit_reached(&sess_pnl, 3_000_000));
        sess_pnl.store(-2_999_999, Ordering::Release);
        assert!(!session_loss_limit_reached(&sess_pnl, 3_000_000));
        sess_pnl.store(-3_000_000, Ordering::Release);
        assert!(session_loss_limit_reached(&sess_pnl, 3_000_000));
        // Positive gain offsets prior loss
        sess_pnl.fetch_add(500_000, Ordering::AcqRel);
        assert!(!session_loss_limit_reached(&sess_pnl, 3_000_000));

        // Live mark-to-market equity guard `(SOL_t + WSOL_t + recoverable_credits) - (SOL_0 + WSOL_0)`
        let clean_pnl = AtomicI64::new(0);
        let init_eq = 136_121_817u64 + 44_245_525u64; // 180_367_342 L
        // 1. Mid-flight TX (`inflight_txs == 1`) does not false-trip before reconciliation
        assert!(!session_equity_loss_limit_reached(
            &clean_pnl,
            init_eq,
            132_000_000,
            44_245_525,
            0,
            1,
            3_000_000,
        ));
        // 2. Settled idle state (`inflight_txs == 0`) with -3M L on-chain drawdown trips immediately
        assert!(session_equity_loss_limit_reached(
            &clean_pnl,
            init_eq,
            133_121_817,
            44_245_525,
            0,
            0,
            3_000_000,
        ));
        // 3. Recoverable ATA rent (2,039,280 L) + WSOL profit (+500k L) keeps equity above threshold
        assert!(!session_equity_loss_limit_reached(
            &clean_pnl,
            init_eq,
            136_121_817 - 2_039_280 - 155_000,
            44_245_525 + 500_000,
            2_039_280,
            0,
            3_000_000,
        ));

        // Profit Factor x100 (`PF > 1.20` => `pf_x100 > 120`)
        assert_eq!(compute_profit_factor_x100(0, 0), 0);
        assert_eq!(compute_profit_factor_x100(500_000, 310_000), 161);

        // Kamino Flash-Loan WSOL trade (`use_own_wsol == false`, `is_wsol == true`) with
        // `inline_close_wsol_ata == false`: profit (+500_000 L) stays in WSOL ATA while
        // native SOL pays `-155_000 L` fee. Reconciler MUST credit `+500_000 - 155_000 = +345_000 L`.
        let payer_b58 = "6PggV6bvGdenWzEk4C98P68MNYQzLp125pJcwBMNcuTN";
        let kamino_wsol_tx = serde_json::json!({
            "transaction": {
                "message": {
                    "accountKeys": [
                        payer_b58,
                        "HvaNp3Ho1JEe3yamBviuKo8EcoJ42WZfZ7R68EJNztMT"
                    ]
                }
            },
            "meta": {
                "preBalances": [136_121_817u64, 2_039_280u64],
                "postBalances": [135_966_817u64, 2_039_280u64],
                "preTokenBalances": [{
                    "accountIndex": 1,
                    "mint": SOL_MINT,
                    "owner": payer_b58,
                    "uiTokenAmount": { "amount": "44245525", "decimals": 9 }
                }],
                "postTokenBalances": [{
                    "accountIndex": 1,
                    "mint": SOL_MINT,
                    "owner": payer_b58,
                    "uiTokenAmount": { "amount": "44745525", "decimals": 9 }
                }]
            }
        });
        let (sol_delta, rent, _) =
            parse_confirmed_balance_rent_and_post_lamports(&kamino_wsol_tx, payer_b58, &[])
                .expect("valid tx meta");
        let wsol_delta = reconcile_wsol_token_delta(Some(&kamino_wsol_tx), payer_b58, true);
        assert_eq!(sol_delta, -155_000);
        assert_eq!(rent, 0);
        assert_eq!(wsol_delta, 500_000);
        assert_eq!(sol_delta + rent as i64 + wsol_delta, 345_000);
    }

    #[test]
    fn jito_unauthenticated_ip_limiter_enforces_single_frankfurt_target_and_1100ms_cadence() {
        let pool = build_jito_eu_endpoints("https://frankfurt.mainnet.block-engine.jito.wtf");
        assert!(pool.len() >= 2);
        let global_last = AtomicU64::new(0);

        // Unauthenticated (`has_auth_uuid = false`): forces max_targets=1 on primary Frankfurt
        // regardless of reserve_frankfurt_for_vip or max_targets=2, and blocks second hit inside 1100 ms.
        let t1 = claim_jito_endpoints_with_auth(&pool, 900, 2, true, false, &global_last);
        assert_eq!(t1, vec!["https://frankfurt.mainnet.block-engine.jito.wtf"]);
        assert!(
            claim_jito_endpoints_with_auth(&pool, 900, 2, true, false, &global_last).is_empty(),
            "second unauth bundle within 1100 ms IP-global cadence must be blocked"
        );
        assert!(
            !any_jito_endpoint_available_with_auth(&pool, 900, false, &global_last),
            "IP-global cooldown must report unavailable immediately after unauth claim"
        );

        // Authenticated (`has_auth_uuid = true`): permits per-endpoint multi-target fanout.
        let t_auth = claim_jito_endpoints_with_auth(&pool, 200, 2, false, true, &global_last);
        assert_eq!(t_auth.len(), 2);
    }

    #[test]
    fn alt_rent_table_delta_is_immune_to_concurrent_geyser_wallet_updates() {
        let alt_rent = AtomicU64::new(0);
        let session_pnl = AtomicI64::new(0);
        let wal = AtomicU64::new(135_000_000);
        let wal_slot = AtomicU64::new(500);

        // Concurrent Geyser arrival drops payer SOL before ALT extends; measuring ALT account's
        // own lamports delta (0 -> 3_296_000 L) remains 100% exact and deducts tx gas cleanly.
        let _ = update_native_wal_monotonic(&wal, &wal_slot, 501, 134_700_000);
        let added = apply_alt_table_rent_delta(
            0,
            3_296_000,
            arb_b2b_engine::exact_int_solver::BASE_SIGNATURE_FEE_LAMPORTS,
            &alt_rent,
            &session_pnl,
        );
        assert_eq!(added, 3_296_000);
        assert_eq!(alt_rent.load(Ordering::Relaxed), 3_296_000);
        assert_eq!(
            session_pnl.load(Ordering::Relaxed),
            -(arb_b2b_engine::exact_int_solver::BASE_SIGNATURE_FEE_LAMPORTS as i64)
        );
        // Stale older slot from ALT worker cannot regress slot-501 wallet balance.
        assert_eq!(
            update_native_wal_monotonic(&wal, &wal_slot, 500, 134_995_000),
            134_700_000
        );
    }

    #[test]
    fn lot_0c_late_shred_guard_geo_skip_and_realistic_v0_alt_size() {
        let mut store = AccountStore::new();
        let pk_b = [0x77u8; 32];
        let pk = Pubkey::new_from_array(pk_b);
        let sig_a = [0x11u8; 8];
        let sig_a_u64 = u64::from_le_bytes(sig_a);
        let sig_b_u64 = u64::from_le_bytes([0x22u8; 8]);
        store.upsert_with_meta(pk_b, 900, 1, Some(sig_a), &[1u8; 8]);
        let dirty = ShredDirtySet::new();

        // Late shred for (900, sig_a) already applied in Geyser MUST be ignored!
        mark_shred_dirty_guarded(&dirty, &store, &[pk_b], 900, Some(sig_a_u64));
        assert!(!dirty.is_dirty_checked(
            &pk_b,
            900,
            store.last_write_slot(&pk_b),
            |s, sg| store.has_applied_tx(&pk_b, s, sg),
        ));

        // Fresh unseen shred (900, sig_b) MUST be marked dirty!
        mark_shred_dirty_guarded(&dirty, &store, &[pk_b], 900, Some(sig_b_u64));
        assert!(dirty.is_dirty_checked(
            &pk_b,
            900,
            store.last_write_slot(&pk_b),
            |s, sg| store.has_applied_tx(&pk_b, s, sg),
        ));

        // Geo skip predicate short-circuits only when no rail is armed; dirty mark still runs before continue.
        assert!(should_skip_shred_solver_on_geo(true, false, false, false));
        assert!(!should_skip_shred_solver_on_geo(true, true, false, false));
        assert!(!should_skip_shred_solver_on_geo(true, false, true, false));
        assert!(!should_skip_shred_solver_on_geo(true, false, false, true));

        // Realistic V0 ALT size estimator compresses keys present in realistic_alt and keeps missing keys inline.
        let payer = Pubkey::new_unique();
        let prog = Pubkey::new_unique();
        let a1 = Pubkey::new_unique();
        let a2 = Pubkey::new_unique();
        let ix = solana_sdk::instruction::Instruction {
            program_id: prog,
            accounts: vec![
                solana_sdk::instruction::AccountMeta::new(a1, false),
                solana_sdk::instruction::AccountMeta::new_readonly(a2, false),
            ],
            data: vec![1, 2, 3, 4],
        };
        let shadow_alt = AddressLookupTableAccount {
            key: Pubkey::new_from_array([0x5Au8; 32]),
            addresses: vec![prog, a1, a2],
        };
        let empty_alt = AddressLookupTableAccount {
            key: Pubkey::new_from_array([0x96u8; 32]),
            addresses: vec![],
        };
        let msg = solana_sdk::message::v0::Message::try_compile(
            &payer,
            &[ix],
            &[shadow_alt.clone()],
            Hash::new_unique(),
        )
        .expect("compile v0 msg");
        let vtx = solana_sdk::transaction::VersionedTransaction {
            signatures: vec![solana_sdk::signature::Signature::default()],
            message: solana_sdk::message::VersionedMessage::V0(msg),
        };
        let raw = bincode::serialize(&vtx).expect("serialize vtx");
        let compressed_sz =
            estimate_realistic_v0_tx_bytes(&raw, &[shadow_alt.clone()], &shadow_alt)
                .expect("size with full alt");
        let inline_sz =
            estimate_realistic_v0_tx_bytes(&raw, &[shadow_alt], &empty_alt)
                .expect("size with empty alt");
        assert!(inline_sz > compressed_sz);
        assert!(pk != payer);
    }

    #[test]
    fn persistent_pool_state_cache_invalidates_exact_pool_clock_and_unknown_dex_owner() {
        use arb_b2b_engine::CuratedPoolMeta;
        let pool_pk = Pubkey::new_unique();
        let va = Pubkey::new_unique();
        let vb = Pubkey::new_unique();
        let arr0 = Pubkey::new_unique();
        let meta = CuratedPoolMeta {
            pool_pk,
            pool_b58: pool_pk.to_string(),
            dex: ExecutableDex::RaydiumClmm,
            program_id: Pubkey::from_str(arb_quote_exact::pda::RAYDIUM_CLMM).unwrap(),
            token_a_mint: Pubkey::new_unique(),
            token_b_mint: Pubkey::new_unique(),
            token_a_program: Pubkey::from_str(SPL_TOKEN_PROGRAM_STR).unwrap(),
            token_b_program: Pubkey::from_str(SPL_TOKEN_PROGRAM_STR).unwrap(),
            decimals_a: 9,
            decimals_b: 6,
            vault_a: Some(va),
            vault_b: Some(vb),
            amm_config: None,
            prewarmed_arrays: vec![arr0],
            base_fee_ppm: 2500,
            empirical_leg_cu_p99: 100_000,
            mev_score_scaled: 1,
        };
        let uni = PoolUniverse::from_curated_pools(1, 100, vec![meta], Pubkey::new_unique(), Pubkey::new_unique(), DEFAULT_CALIBRATED_REBATE_BPS);
        let mut cache = PersistentPoolStateCache::new();
        cache.sync_universe(&uni);

        // Prewarmed tick array invalidates exact pool_id=0 only.
        cache.states.insert(0, PoolStateEnum::Unready);
        cache.states.insert(1, PoolStateEnum::Unready);
        cache.invalidate_update(&arr0.to_string(), &arr0.to_bytes(), &[0u8; 32], &[]);
        assert!(!cache.states.contains_key(&0));
        assert!(cache.states.contains_key(&1));

        // Unknown account owned by RaydiumCLMM falls back to clearing all RaydiumCLMM pools (pool 0)
        // while leaving unrelated owner states intact.
        cache.states.insert(0, PoolStateEnum::Unready);
        cache.states.insert(99, PoolStateEnum::Unready);
        let clmm_owner = arb_quote_exact::pda::from_b58(arb_quote_exact::pda::RAYDIUM_CLMM).unwrap();
        let unknown_pk = Pubkey::new_unique();
        cache.invalidate_update(&unknown_pk.to_string(), &unknown_pk.to_bytes(), &clmm_owner, &[]);
        assert!(!cache.states.contains_key(&0));
        assert!(cache.states.contains_key(&99));

        // SysvarClock update surgically clears clock-sensitive pools (CLMM = pool 0) only.
        cache.states.insert(0, PoolStateEnum::Unready);
        cache.states.insert(99, PoolStateEnum::Unready);
        let clk_b = arb_quote_exact::pda::from_b58(SYSVAR_CLOCK_B58).unwrap();
        cache.invalidate_update(SYSVAR_CLOCK_B58, &clk_b, &[0u8; 32], &[]);
        assert!(!cache.states.contains_key(&0));
        assert!(cache.states.contains_key(&99));

        // Unrelated non-DEX account does NOT evict cached state.
        cache.states.insert(0, PoolStateEnum::Unready);
        let unrelated = Pubkey::new_unique();
        cache.invalidate_update(&unrelated.to_string(), &unrelated.to_bytes(), &[9u8; 32], &[]);
        assert!(cache.states.contains_key(&0));
    }

    #[test]
    fn extract_parent_pool_from_array_bytes_matches_all_six_anchor_layouts() {
        let pool_pk = [0xABu8; 32];

        // Raydium CLMM TickArrayState: disc[0..8], pool_id[8..40]
        let mut clmm_ta = vec![0u8; 10_240];
        clmm_ta[..8].copy_from_slice(&[192, 155, 85, 205, 49, 249, 129, 42]);
        clmm_ta[8..40].copy_from_slice(&pool_pk);
        assert_eq!(extract_parent_pool_from_array_bytes(&clmm_ta), Some(pool_pk));

        // Raydium CLMM BitmapExtension: disc[0..8], pool_id[8..40]
        let mut clmm_ext = vec![0u8; 1_832];
        clmm_ext[..8].copy_from_slice(&[60, 150, 36, 219, 97, 128, 139, 153]);
        clmm_ext[8..40].copy_from_slice(&pool_pk);
        assert_eq!(extract_parent_pool_from_array_bytes(&clmm_ext), Some(pool_pk));

        // Orca Whirlpool FixedTickArray (9988 B): whirlpool[9956..9988], NOT [12..44]!
        let mut whirl_fixed = vec![0u8; 9_988];
        whirl_fixed[..8].copy_from_slice(&[69, 97, 189, 190, 110, 7, 66, 187]);
        whirl_fixed[12..44].copy_from_slice(&[0x11u8; 32]); // tick #0 noise
        whirl_fixed[9_956..9_988].copy_from_slice(&pool_pk);
        assert_eq!(extract_parent_pool_from_array_bytes(&whirl_fixed), Some(pool_pk));
        assert_eq!(extract_parent_pool_from_array_bytes(&whirl_fixed[..500]), None);

        // Orca Whirlpool DynamicTickArray: disc[0..8], start_tick[8..12], whirlpool[12..44]
        let mut whirl_dyn = vec![0u8; 148];
        whirl_dyn[..8].copy_from_slice(&[17, 216, 246, 142, 225, 199, 218, 56]);
        whirl_dyn[12..44].copy_from_slice(&pool_pk);
        assert_eq!(extract_parent_pool_from_array_bytes(&whirl_dyn), Some(pool_pk));

        // Meteora DLMM BinArray: disc[0..8], ..., lb_pair[24..56]
        let mut dlmm_bin = vec![0u8; 10_136];
        dlmm_bin[..8].copy_from_slice(&[92, 142, 92, 220, 5, 148, 70, 181]);
        dlmm_bin[24..56].copy_from_slice(&pool_pk);
        assert_eq!(extract_parent_pool_from_array_bytes(&dlmm_bin), Some(pool_pk));

        // Meteora DLMM BitmapExtension: disc[0..8], lb_pair[8..40]
        let mut dlmm_ext = vec![0u8; 1_576];
        dlmm_ext[..8].copy_from_slice(&[80, 111, 124, 113, 55, 237, 18, 5]);
        dlmm_ext[8..40].copy_from_slice(&pool_pk);
        assert_eq!(extract_parent_pool_from_array_bytes(&dlmm_ext), Some(pool_pk));
    }

    #[test]
    fn extract_tx_priority_fee_and_micro_per_cu_handles_v1_v0_legacy_and_anti_poisoning() {
        // 1. v1 (0x81) with mask = 0x0F, 1 address, priority_fee = 77_777 L, cu_limit = 150_000 -> 518_513 µL/CU.
        let mut v1 = vec![0u8; 42 + 32 + 16 + 64];
        v1[0] = 0x81;
        v1[1] = 1;
        v1[4..8].copy_from_slice(&0x0Fu32.to_le_bytes());
        v1[40] = 0;
        v1[41] = 1;
        v1[74..82].copy_from_slice(&77_777u64.to_le_bytes());
        v1[82..86].copy_from_slice(&150_000u32.to_le_bytes());
        assert_eq!(
            extract_tx_priority_fee_and_micro_per_cu(&v1),
            Some((77_777, 518_513))
        );

        // v1 with cu_limit < 1_000 (anti-poisoning guard) -> None!
        let mut v1_tiny_cu = v1.clone();
        v1_tiny_cu[82..86].copy_from_slice(&999u32.to_le_bytes());
        assert_eq!(extract_tx_priority_fee_and_micro_per_cu(&v1_tiny_cu), None);
        v1_tiny_cu[82..86].copy_from_slice(&0u32.to_le_bytes());
        assert_eq!(extract_tx_priority_fee_and_micro_per_cu(&v1_tiny_cu), None);

        // v1 with reserved mask bit (> 0x1F) -> None!
        let mut v1_bad_mask = v1.clone();
        v1_bad_mask[4..8].copy_from_slice(&0x2Fu32.to_le_bytes());
        assert_eq!(extract_tx_priority_fee_and_micro_per_cu(&v1_bad_mask), None);

        // v1 with missing priority_fee bits (mask & 0b11 != 0b11) -> None!
        let mut v1_no_fee = v1.clone();
        v1_no_fee[4..8].copy_from_slice(&0x0Cu32.to_le_bytes());
        assert_eq!(extract_tx_priority_fee_and_micro_per_cu(&v1_no_fee), None);

        // 2. v0 with explicit SetComputeUnitLimit(150_000) + SetComputeUnitPrice(100_000 µL/CU) => (15_000, 100_000).
        let payer = Keypair::new();
        let bh = Hash::new_unique();
        let ixs = vec![
            solana_sdk::compute_budget::ComputeBudgetInstruction::set_compute_unit_limit(150_000),
            solana_sdk::compute_budget::ComputeBudgetInstruction::set_compute_unit_price(100_000),
        ];
        let v0_msg = solana_sdk::message::v0::Message::try_compile(&payer.pubkey(), &ixs, &[], bh).unwrap();
        let v0_tx = solana_sdk::transaction::VersionedTransaction::try_new(
            solana_sdk::message::VersionedMessage::V0(v0_msg),
            &[&payer],
        )
        .unwrap();
        let v0_bytes = bincode::serialize(&v0_tx).unwrap();
        assert_eq!(
            extract_tx_priority_fee_and_micro_per_cu(&v0_bytes),
            Some((15_000, 100_000))
        );

        // v0 without explicit SetComputeUnitLimit -> exact SIMD-0170 default:
        // 1 ComputeBudget builtin (3_000) + 1 non-builtin DEX program (200_000) = 203_000 CU!
        let fake_dex = Pubkey::new_unique();
        let simd_ixs = vec![
            solana_sdk::compute_budget::ComputeBudgetInstruction::set_compute_unit_price(50_000),
            solana_sdk::instruction::Instruction {
                program_id: fake_dex,
                accounts: vec![],
                data: vec![1, 2, 3],
            },
        ];
        let simd_msg = solana_sdk::message::v0::Message::try_compile(&payer.pubkey(), &simd_ixs, &[], bh).unwrap();
        let simd_tx = solana_sdk::transaction::VersionedTransaction::try_new(
            solana_sdk::message::VersionedMessage::V0(simd_msg),
            &[&payer],
        )
        .unwrap();
        let simd_bytes = bincode::serialize(&simd_tx).unwrap();
        assert_eq!(
            extract_tx_priority_fee_and_micro_per_cu(&simd_bytes),
            Some((10_150, 50_000))
        );

        // v0 with cu_limit < 1_000 dropped!
        let tiny_ixs = vec![
            solana_sdk::compute_budget::ComputeBudgetInstruction::set_compute_unit_limit(500),
            solana_sdk::compute_budget::ComputeBudgetInstruction::set_compute_unit_price(1_000_000),
        ];
        let tiny_msg = solana_sdk::message::v0::Message::try_compile(&payer.pubkey(), &tiny_ixs, &[], bh).unwrap();
        let tiny_tx = solana_sdk::transaction::VersionedTransaction::try_new(
            solana_sdk::message::VersionedMessage::V0(tiny_msg),
            &[&payer],
        )
        .unwrap();
        assert_eq!(
            extract_tx_priority_fee_and_micro_per_cu(&bincode::serialize(&tiny_tx).unwrap()),
            None
        );

        // 3. Legacy tx with same ComputeBudget instructions.
        let leg_msg = solana_sdk::message::Message::new(&ixs, Some(&payer.pubkey()));
        let leg_tx = solana_sdk::transaction::VersionedTransaction::try_new(
            solana_sdk::message::VersionedMessage::Legacy(leg_msg),
            &[&payer],
        )
        .unwrap();
        let leg_bytes = bincode::serialize(&leg_tx).unwrap();
        assert_eq!(
            extract_tx_priority_fee_and_micro_per_cu(&leg_bytes),
            Some((15_000, 100_000))
        );

        // 4. v1 (0x81) with mask = 0x03 (priority_fee present, cu_limit omitted -> SIMD-0170 over ix headers):
        //    2 addrs: [payer, fake_dex], 1 ix invoking fake_dex -> 200_000 CU default; fee = 20_000 L -> 100_000 µL/CU.
        let mut v1_no_cu = vec![0u8; 42 + 2 * 32 + 8 + 4 + 64];
        v1_no_cu[0] = 0x81;
        v1_no_cu[1] = 1;
        v1_no_cu[4..8].copy_from_slice(&0x03u32.to_le_bytes());
        v1_no_cu[40] = 1; // n_ixs
        v1_no_cu[41] = 2; // n_addr
        v1_no_cu[42 + 32..42 + 64].copy_from_slice(fake_dex.as_ref());
        let cfg_off = 42 + 2 * 32;
        v1_no_cu[cfg_off..cfg_off + 8].copy_from_slice(&20_000u64.to_le_bytes());
        v1_no_cu[cfg_off + 8] = 1; // prog_idx = 1 (fake_dex)
        assert_eq!(
            extract_tx_priority_fee_and_micro_per_cu(&v1_no_cu),
            Some((20_000, 100_000))
        );

        // 5. v1 with n_sigs = 0 or truncated frame -> None!
        let mut v1_zero_sig = v1.clone();
        v1_zero_sig[1] = 0;
        assert_eq!(extract_tx_priority_fee_and_micro_per_cu(&v1_zero_sig), None);
        assert_eq!(
            extract_tx_priority_fee_and_micro_per_cu(&v1[..v1.len() - 10]),
            None
        );

        // 6. v0 with SetLoadedAccountsDataSizeLimit + SetComputeUnitPrice (omitting SetComputeUnitLimit) + DEX:
        //    2 ComputeBudget builtins (6_000) + 1 non-builtin DEX (200_000) = 206_000 CU!
        let simd_loaded_ixs = vec![
            solana_sdk::compute_budget::ComputeBudgetInstruction::set_loaded_accounts_data_size_limit(512 * 1024),
            solana_sdk::compute_budget::ComputeBudgetInstruction::set_compute_unit_price(50_000),
            solana_sdk::instruction::Instruction {
                program_id: fake_dex,
                accounts: vec![],
                data: vec![7],
            },
        ];
        let simd_loaded_msg =
            solana_sdk::message::v0::Message::try_compile(&payer.pubkey(), &simd_loaded_ixs, &[], bh)
                .unwrap();
        let simd_loaded_tx = solana_sdk::transaction::VersionedTransaction::try_new(
            solana_sdk::message::VersionedMessage::V0(simd_loaded_msg),
            &[&payer],
        )
        .unwrap();
        assert_eq!(
            extract_tx_priority_fee_and_micro_per_cu(&bincode::serialize(&simd_loaded_tx).unwrap()),
            Some((10_300, 50_000))
        );

        // 7. Unknown future version byte (0x82 after signatures) -> None!
        let mut unknown_ver = v0_bytes.clone();
        unknown_ver[1 + 64] = 0x82;
        assert_eq!(extract_tx_priority_fee_and_micro_per_cu(&unknown_ver), None);
    }

    #[test]
    fn pool_fee_oracle_isolates_pools_winsorizes_spikes_and_evicts_ttl() {
        let mut oracle = PoolFeeOracle::new(32);
        // Pool 7 gets 10 calm 20_000 µL/CU samples + 1 spoofed outlier (10_000_000): p90 stays 20_000.
        for slot in 100..110 {
            oracle.record_sample_for_pools(slot, &[7], 20_000);
        }
        oracle.record_sample_for_pools(110, &[7], 10_000_000);
        assert_eq!(oracle.winsorized_p90_micro_per_cu_for_pools(115, &[7]), 20_000);
        // With 2 more 10_000_000 spikes (13 total, idx 10 hits spike), winsorization caps to 3x median (60_000).
        oracle.record_sample_for_pools(111, &[7], 10_000_000);
        oracle.record_sample_for_pools(112, &[7], 10_000_000);
        // Pool 99 gets hot contention at 400_000 µL/CU.
        for slot in 100..110 {
            oracle.record_sample_for_pools(slot, &[99], 400_000);
        }

        // Zero cross-pool pollution: querying Pool 7 ignores Pool 99 and winsorizes its own outliers to 3x median (60_000).
        assert_eq!(oracle.winsorized_p90_micro_per_cu_for_pools(115, &[7]), 60_000);
        assert_eq!(oracle.winsorized_p90_micro_per_cu_for_pools(115, &[99]), 400_000);
        // Unseen Pool 5 returns 0 (never polluted by Pool 7 or Pool 99).
        assert_eq!(oracle.winsorized_p90_micro_per_cu_for_pools(115, &[5]), 0);
        // Multi-pool query returns max across queried pools.
        assert_eq!(oracle.winsorized_p90_micro_per_cu_for_pools(115, &[7, 99]), 400_000);
        // TTL eviction (> 64 slots old -> 0).
        assert_eq!(oracle.winsorized_p90_micro_per_cu_for_pools(200, &[7, 99]), 0);
        // Cross-epoch read guard: even BEFORE sync_epoch(2) runs on write, reading epoch 2 returns 0!
        oracle.sync_epoch(1);
        oracle.record_sample_for_pools(205, &[7], 50_000);
        assert_eq!(
            oracle.winsorized_p90_micro_per_cu_for_pools_in_epoch(1, 205, &[7]),
            50_000
        );
        assert_eq!(
            oracle.winsorized_p90_micro_per_cu_for_pools_in_epoch(2, 205, &[7]),
            0
        );
        // Epoch rollover clears stale pool_id mappings.
        oracle.sync_epoch(2);
        assert_eq!(oracle.winsorized_p90_micro_per_cu_for_pools(205, &[7]), 0);
    }

    #[test]
    fn resolve_v1_rpc_sim_base64_falls_back_to_0x81_when_v0_twin_exceeds_1232() {
        let payer = Pubkey::new_unique();
        let bh = Hash::new_unique();
        let fake_v1_raw = vec![0x81u8, 1, 0, 0, 0x0F, 0, 0, 0, 0xAA, 0xBB];

        // Small v0 twin (<= 1_232 B) -> uses unsigned v0 twin base64.
        let small_ix = solana_sdk::system_instruction::transfer(&payer, &Pubkey::new_unique(), 1);
        let small_msg = solana_sdk::message::v0::Message::try_compile(&payer, &[small_ix], &[], bh).unwrap();
        let small_vtx = VersionedTransaction {
            signatures: vec![Signature::default()],
            message: solana_sdk::message::VersionedMessage::V0(small_msg),
        };
        let b64_small = resolve_v1_rpc_sim_base64(&fake_v1_raw, Some(&small_vtx));
        assert_ne!(b64_small, B64.encode(&fake_v1_raw));
        assert!(B64.decode(&b64_small).unwrap().len() <= MAX_TX_SIZE);

        // Oversized v0 twin (> 1_232 B) -> falls back cleanly to B64.encode(&raw_v1) (`0x81`).
        let many_metas: Vec<solana_sdk::instruction::AccountMeta> = (0..45)
            .map(|_| solana_sdk::instruction::AccountMeta::new_readonly(Pubkey::new_unique(), false))
            .collect();
        let big_ix = solana_sdk::instruction::Instruction {
            program_id: Pubkey::new_unique(),
            accounts: many_metas,
            data: vec![1, 2, 3, 4],
        };
        let big_msg = solana_sdk::message::v0::Message::try_compile(&payer, &[big_ix], &[], bh).unwrap();
        let big_vtx = VersionedTransaction {
            signatures: vec![Signature::default()],
            message: solana_sdk::message::VersionedMessage::V0(big_msg),
        };
        assert!(bincode::serialize(&big_vtx).unwrap().len() > MAX_TX_SIZE);
        let b64_big = resolve_v1_rpc_sim_base64(&fake_v1_raw, Some(&big_vtx));
        assert_eq!(b64_big, B64.encode(&fake_v1_raw));
    }

    #[test]
    fn live_fx_gross_lamports_and_persistent_wsol_ata_rent_cover_all_modes() {
        let wsol: Pubkey = SOL_MINT.parse().unwrap();
        let usdc: Pubkey = USDC_MINT.parse().unwrap();
        let meme = Pubkey::new_unique();
        let spl_tok: Pubkey = SPL_TOKEN_PROGRAM_STR.parse().unwrap();
        let v4_prog: Pubkey = ExecutableDex::RaydiumV4.program_id_str().parse().unwrap();
        let payer = Pubkey::new_unique();
        let payer_wsol_ata = derive_ata_pubkey(&payer, &spl_tok, &wsol);
        let payer_usdc_ata = derive_ata_pubkey(&payer, &spl_tok, &usdc);
        let payer_meme_ata = derive_ata_pubkey(&payer, &spl_tok, &meme);

        let mk_pool = |ta: Pubkey, tb: Pubkey| arb_b2b_engine::types::CuratedPoolMeta {
            pool_pk: Pubkey::new_unique(),
            pool_b58: String::new(),
            dex: ExecutableDex::RaydiumV4,
            program_id: v4_prog,
            token_a_mint: ta,
            token_b_mint: tb,
            token_a_program: spl_tok,
            token_b_program: spl_tok,
            decimals_a: 9,
            decimals_b: 6,
            vault_a: None,
            vault_b: None,
            amm_config: None,
            prewarmed_arrays: Vec::new(),
            base_fee_ppm: 2_500,
            empirical_leg_cu_p99: 36_000,
            mev_score_scaled: 1,
        };
        let uni = PoolUniverse::from_curated_pools(
            1,
            100,
            vec![mk_pool(wsol, meme), mk_pool(usdc, wsol)],
            wsol,
            usdc,
            DEFAULT_CALIBRATED_REBATE_BPS,
        );

        let cfg = SolverConfigInt::default();
        let mk_signed = |borrow_mint: Pubkey,
                         use_own_wsol: bool,
                         legs: Vec<(u16, Pubkey, Pubkey)>,
                         gross_raw: u64| {
            let mut leg_vec = arb_b2b_engine::smallvec::SmallVec::new();
            for (pid, im, om) in legs {
                leg_vec.push(arb_b2b_engine::types::ResolvedLegInt {
                    pool_id: pid,
                    a_to_b: true,
                    input_mint: im,
                    output_mint: om,
                    amount_in_raw: 1_000_000,
                    expected_out_raw: 1_000_000,
                    min_out_raw: 1_000_000,
                });
            }
            SignedV0Payload {
                raw_tx_bytes: Vec::new(),
                base64_tx: String::new(),
                signature_b58: String::new(),
                opportunity: ArbOpportunity {
                    opportunity_id: 1,
                    detect_slot: 100,
                    borrow_mint,
                    flash_borrow_raw: 500_000_000_000,
                    kamino_fee_raw: 5_000_000,
                    expected_out_raw: 500_100_000_000,
                    gross_profit_raw: gross_raw,
                    base_tx_fee_lamports: 5_000,
                    partner_rebate_lamports: 0,
                    relay_tip_lamports: 0,
                    net_profit_raw: 94_000_000,
                    calibrated_cu_limit: 200_000,
                    priority_micro_lamports: 1_000,
                    use_own_wsol,
                    complexity: arb_b2b_engine::RouteComplexityClass::TwoHopCpmmOnly,
                    legs: leg_vec,
                },
            }
        };

        // 1. Live FX conversion on 500k USDC flash loan (+100 USDC = 100_000_000 micro-USDC gross):
        let usdc_signed = mk_signed(
            usdc,
            false,
            vec![(1, usdc, wsol), (1, wsol, usdc)],
            100_000_000,
        );
        // At $80/SOL (12_500_000 L per 1M micro-USDC), 100 USDC = 1.25 SOL = 1_250_000_000 L.
        assert_eq!(
            gross_lamports_for_opp_with_fx(&usdc_signed.opportunity, &wsol, &cfg, 12_500_000),
            1_250_000_000
        );
        // At $250/SOL (4_000_000 L per 1M micro-USDC), 100 USDC = 0.40 SOL = 400_000_000 L.
        assert_eq!(
            gross_lamports_for_opp_with_fx(&usdc_signed.opportunity, &wsol, &cfg, 4_000_000),
            400_000_000
        );
        // Fallback when live FX == 0 uses SolverConfigInt ratio.
        assert_eq!(
            gross_lamports_for_opp_with_fx(&usdc_signed.opportunity, &wsol, &cfg, 0),
            ((100_000_000u128 * u128::from(cfg.usdc_to_lamports_num))
                / u128::from(cfg.usdc_to_lamports_den)) as u64
        );

        // 2. Cold USDC -> WSOL -> USDC cycle: BOTH USDC and WSOL ATAs remain open post-TX!
        let open_atas = StdRwLock::new(HashSet::new());
        assert_eq!(
            estimate_uncached_ata_rent_lamports(&uni, &usdc_signed, &payer, &wsol, &open_atas, true),
            2 * ATA_RENT_LAMPORTS
        );
        let usdc_out_atas = collect_non_wsol_output_atas(&uni, &usdc_signed, &payer, &wsol, true);
        assert!(usdc_out_atas.contains(&payer_wsol_ata));
        assert!(usdc_out_atas.contains(&payer_usdc_ata));

        // 3. 2,000 WSOL Kamino cycle:
        //    - inline_close_wsol_ata = true  -> WSOL ATA closed at TX end (only MEME ATA rent).
        //    - inline_close_wsol_ata = false -> cold WSOL ATA stays open (MEME + WSOL ATA rent);
        //      once WSOL ATA is seeded in open_atas, only MEME ATA rent is charged.
        //    - use_own_wsol = true           -> WSOL ATA already open (only MEME ATA rent).
        let wsol_kamino = mk_signed(wsol, false, vec![(0, wsol, meme), (0, meme, wsol)], 200_000);
        assert_eq!(
            estimate_uncached_ata_rent_lamports(&uni, &wsol_kamino, &payer, &wsol, &open_atas, true),
            ATA_RENT_LAMPORTS
        );
        assert_eq!(
            collect_non_wsol_output_atas(&uni, &wsol_kamino, &payer, &wsol, true),
            vec![payer_meme_ata]
        );
        assert_eq!(
            estimate_uncached_ata_rent_lamports(&uni, &wsol_kamino, &payer, &wsol, &open_atas, false),
            2 * ATA_RENT_LAMPORTS
        );
        assert_eq!(
            collect_non_wsol_output_atas(&uni, &wsol_kamino, &payer, &wsol, false),
            vec![payer_meme_ata, payer_wsol_ata]
        );
        open_atas.write().unwrap().insert(payer_wsol_ata);
        assert_eq!(
            estimate_uncached_ata_rent_lamports(&uni, &wsol_kamino, &payer, &wsol, &open_atas, false),
            ATA_RENT_LAMPORTS
        );

        let wsol_own = mk_signed(wsol, true, vec![(0, wsol, meme), (0, meme, wsol)], 200_000);
        open_atas.write().unwrap().clear();
        assert_eq!(
            estimate_uncached_ata_rent_lamports(&uni, &wsol_own, &payer, &wsol, &open_atas, false),
            ATA_RENT_LAMPORTS
        );
    }

    #[test]
    fn hygiene_e2_reclaim_prunes_open_atas_invalidates_store_and_conserves_session_equity() {
        let wsol: Pubkey = SOL_MINT.parse().unwrap();
        let spl_tok: Pubkey = SPL_TOKEN_PROGRAM_STR.parse().unwrap();
        let v4_prog: Pubkey = ExecutableDex::RaydiumV4.program_id_str().parse().unwrap();
        let payer = Pubkey::new_unique();
        let meme = Pubkey::new_unique();
        let payer_meme_ata = derive_ata_pubkey(&payer, &spl_tok, &meme);

        let pool = arb_b2b_engine::types::CuratedPoolMeta {
            pool_pk: Pubkey::new_unique(),
            pool_b58: String::new(),
            dex: ExecutableDex::RaydiumV4,
            program_id: v4_prog,
            token_a_mint: wsol,
            token_b_mint: meme,
            token_a_program: spl_tok,
            token_b_program: spl_tok,
            decimals_a: 9,
            decimals_b: 6,
            vault_a: None,
            vault_b: None,
            amm_config: None,
            prewarmed_arrays: Vec::new(),
            base_fee_ppm: 2_500,
            empirical_leg_cu_p99: 36_000,
            mev_score_scaled: 1,
        };
        let uni = PoolUniverse::from_curated_pools(
            1,
            200,
            vec![pool],
            wsol,
            USDC_MINT.parse().unwrap(),
            DEFAULT_CALIBRATED_REBATE_BPS,
        );
        let mut legs = arb_b2b_engine::smallvec::SmallVec::new();
        legs.push(arb_b2b_engine::types::ResolvedLegInt {
            pool_id: 0,
            a_to_b: true,
            input_mint: wsol,
            output_mint: meme,
            amount_in_raw: 1_000_000,
            expected_out_raw: 1_000_000,
            min_out_raw: 1_000_000,
        });
        legs.push(arb_b2b_engine::types::ResolvedLegInt {
            pool_id: 0,
            a_to_b: false,
            input_mint: meme,
            output_mint: wsol,
            amount_in_raw: 1_000_000,
            expected_out_raw: 1_000_000,
            min_out_raw: 1_000_000,
        });
        let signed = SignedV0Payload {
            raw_tx_bytes: Vec::new(),
            base64_tx: String::new(),
            signature_b58: String::new(),
            opportunity: ArbOpportunity {
                opportunity_id: 1,
                detect_slot: 200,
                borrow_mint: wsol,
                flash_borrow_raw: 2_000_000_000_000,
                kamino_fee_raw: 20_000_000,
                expected_out_raw: 2_000_020_500_000,
                gross_profit_raw: 500_000,
                base_tx_fee_lamports: 5_000,
                partner_rebate_lamports: 0,
                relay_tip_lamports: 0,
                net_profit_raw: 495_000,
                calibrated_cu_limit: 200_000,
                priority_micro_lamports: 1_000,
                use_own_wsol: false,
                complexity: arb_b2b_engine::RouteComplexityClass::TwoHopCpmmOnly,
                legs,
            },
        };

        // Boot state: `SOL_0 = 200M`, `WSOL_0 = 50M` (`initial_equity = 250M`), plus one
        // pre-boot dust ATA (`payer_meme_ata`, `ATA_RENT_LAMPORTS`) seeded into `known_open_atas`
        // and tracked initialized in `AccountStore`.
        let initial_equity: u64 = 250_000_000;
        let mut cur_sol: u64 = 200_000_000;
        let cur_wsol: u64 = 50_000_000;
        let max_loss: u64 = 3_000_000;

        let mut seeded = HashSet::new();
        seeded.insert(payer_meme_ata);
        let preboot_open = StdMutex::new(seeded.clone());
        let known_open = StdRwLock::new(seeded);
        let preboot_reclaimed = AtomicU64::new(0);
        // Simulate +2_000_000 L of USDC `non_wsol_fx_credit` already in `session_recoverable_credits`:
        let session_rec_cred = AtomicU64::new(2_000_000);
        cur_sol -= 200_000; // gas spent earning that USDC credit
        let session_pnl = AtomicI64::new(1_800_000);

        let mut init_st = AccountStore::new();
        init_st.track(payer_meme_ata.to_bytes());
        let mut spl_data = vec![0u8; 165];
        spl_data[108] = 1; // AccountState::Initialized
        init_st.upsert(payer_meme_ata.to_bytes(), 200, &spl_data);
        let store = PlRwLock::new(init_st);

        // Before #E2 reap: `payer_meme_ata` is open -> 0 uncached rent.
        assert_eq!(
            estimate_uncached_ata_rent_lamports(&uni, &signed, &payer, &wsol, &known_open, true),
            0
        );

        // Step 1: #E2 reaps pre-boot `payer_meme_ata` (1 tx -> 5_000 L fee).
        cur_sol = cur_sol + ATA_RENT_LAMPORTS - 5_000;
        apply_reclaimed_ata_hygiene(
            &[(payer_meme_ata, ATA_RENT_LAMPORTS)],
            5_000,
            &known_open,
            &preboot_open,
            Some(&store),
            &session_rec_cred,
            &preboot_reclaimed,
            &session_pnl,
        );
        // Must evict from `known_open`, invalidate `AccountStore` (`len == 0`), preserve USDC
        // `session_rec_cred`, and lift `effective_initial_equity` so pre-boot rent NEVER masks losses!
        assert!(!known_open.read().unwrap().contains(&payer_meme_ata));
        assert_eq!(
            estimate_uncached_ata_rent_lamports(&uni, &signed, &payer, &wsol, &known_open, true),
            ATA_RENT_LAMPORTS
        );
        assert_eq!(
            store.read().get(&payer_meme_ata.to_bytes()).map(|d| d.len()),
            Some(0),
            "reaped tracked ATA must immediately read closed (0 bytes) in AccountStore"
        );
        assert_eq!(session_rec_cred.load(Ordering::Relaxed), 2_000_000);
        assert_eq!(preboot_reclaimed.load(Ordering::Relaxed), ATA_RENT_LAMPORTS);

        // Verify a 3_100_000 L equity drop STILL trips `session_equity_loss_limit_reached`
        // (cannot be masked by the +1_488_440 L pre-boot rent reclaim!):
        let sim_pnl_zero = AtomicI64::new(0);
        let eff_init_1 = effective_initial_equity_lamports(
            initial_equity,
            preboot_reclaimed.load(Ordering::Relaxed),
        );
        assert!(session_equity_loss_limit_reached(
            &sim_pnl_zero,
            eff_init_1,
            cur_sol - 4_900_000, // net equity 3.105M below boot
            cur_wsol,
            session_rec_cred.load(Ordering::Relaxed),
            0,
            max_loss,
        ));

        // Step 2: Subsequent trade re-creates `payer_meme_ata` during this session:
        cur_sol -= ATA_RENT_LAMPORTS;
        known_open.write().unwrap().insert(payer_meme_ata);
        session_rec_cred.fetch_add(ATA_RENT_LAMPORTS, Ordering::Relaxed);
        store.write().upsert(payer_meme_ata.to_bytes(), 205, &spl_data);

        // Step 3: #E2 reaps `payer_meme_ata` a SECOND time (now session-created -> deducts from `session_rec_cred`):
        cur_sol = cur_sol + ATA_RENT_LAMPORTS - 5_000;
        apply_reclaimed_ata_hygiene(
            &[(payer_meme_ata, ATA_RENT_LAMPORTS)],
            5_000,
            &known_open,
            &preboot_open,
            Some(&store),
            &session_rec_cred,
            &preboot_reclaimed,
            &session_pnl,
        );
        assert!(!known_open.read().unwrap().contains(&payer_meme_ata));
        assert_eq!(session_rec_cred.load(Ordering::Relaxed), 2_000_000);
        assert_eq!(preboot_reclaimed.load(Ordering::Relaxed), ATA_RENT_LAMPORTS);

        // Exact 0-ULP conservation: `(cur_sol + cur_wsol + session_rec_cred) - eff_init == session_pnl`!
        let eff_init_2 = effective_initial_equity_lamports(
            initial_equity,
            preboot_reclaimed.load(Ordering::Relaxed),
        );
        let cur_eq_2 = cur_sol + cur_wsol + session_rec_cred.load(Ordering::Relaxed);
        assert_eq!(
            cur_eq_2 as i64 - eff_init_2 as i64,
            session_pnl.load(Ordering::Relaxed),
            "multi-cycle pre-boot + session ATA reap/re-open must conserve equity to 0 lamports"
        );
    }

    #[test]
    fn p0_1_plan_affordable_alt_batch_fits_full_256_on_025sol_and_blocks_fragmented_second_table() {
        // Exact 0.25 SOL post-deploy (~83.06M) + Own-WSOL (46.49M) + USDC ATA (1.49M) = 118.96M L.
        let post_boot_bal: u64 = 118_962_440;
        let reserve_075: u64 = 75_000_000;

        // 1) Full 256-key ALT fits cleanly under 0.075 SOL reserve (leaves 76.29M L liquid).
        let (k1, req1) = plan_affordable_alt_batch(post_boot_bal, reserve_075, true, 256)
            .expect("1 full 256-key ALT must be affordable on 0.25 SOL wallet");
        assert_eq!(k1, 256);
        assert_eq!(req1, reserve_075 + 42_670_080);
        assert!(post_boot_bal >= req1);
        let after_first = post_boot_bal - (req1 - reserve_075);
        assert_eq!(after_first, 76_292_360);

        // 2) Second table immediately after first is blocked (budget 1.29M L -> 0 keys).
        assert_eq!(
            plan_affordable_alt_batch(after_first, reserve_075, true, 256),
            None
        );

        // 3) Tight surplus (78M L -> 3M L above 75M reserve -> only 12 keys < 24) blocked by anti-fragmentation!
        assert_eq!(
            plan_affordable_alt_batch(78_000_000, reserve_075, true, 256),
            None
        );

        // 4) Extending an EXISTING table with 3M L surplus still allows top-18 priority keys (0 new table rent).
        let (ext_k, ext_req) = plan_affordable_alt_batch(78_000_000, reserve_075, false, 64)
            .expect("existing ALT extension should truncate to affordable prefix");
        assert_eq!(ext_k, 18);
        assert!(ext_req <= 78_000_000);

        // 5) Partial new table (>= 24 keys affordable, e.g. 95M L balance) truncates cleanly to affordable prefix.
        let (part_k, part_req) = plan_affordable_alt_batch(95_000_000, reserve_075, true, 256)
            .expect("95M L balance should fund partial new ALT >= 24 keys");
        assert!((100..256).contains(&part_k));
        assert!(part_req <= 95_000_000);
    }

    #[test]
    fn p0_2_failover_rpc_never_duplicates_primary_edge_url() {
        let cfg_path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("config.kolibrio.frankfurt.live_025sol.example.toml");
        let mut cfg = AppConfig::load(&cfg_path).expect("load 0.25 SOL profile");
        cfg.erpc.enabled = true;
        cfg.erpc.rpc_endpoint = "https://edge.erpc.global?api-key=secret123".into();
        cfg.erpc.edge_rpc_endpoint = String::new();
        cfg.network.rpc_url = "https://api.mainnet-beta.solana.com".into();

        // When primary IS Edge with the same ERPC_EDGE_KEY, failover MUST NOT return primary!
        let fb_same = resolve_failover_rpc_url_with_edge_key(
            &cfg,
            "https://edge.erpc.global?api-key=secret123",
            Some("secret123"),
        );
        assert_eq!(fb_same, "https://api.mainnet-beta.solana.com");
        assert_ne!(fb_same, "https://edge.erpc.global?api-key=secret123");

        // When primary is Unlimited RPC node, failover picks Edge via ERPC_EDGE_KEY.
        let fb_unlim = resolve_failover_rpc_url_with_edge_key(
            &cfg,
            "http://127.0.0.1:8899",
            Some("secret123"),
        );
        assert_eq!(fb_unlim, "https://edge.erpc.global?api-key=secret123");

        // Trailing-slash normalization on explicit edge_rpc_endpoint == primary.
        cfg.erpc.edge_rpc_endpoint = "https://edge.erpc.global?api-key=secret123/".into();
        let fb_slash = resolve_failover_rpc_url_with_edge_key(
            &cfg,
            "https://edge.erpc.global?api-key=secret123",
            Some("secret123"),
        );
        assert_eq!(fb_slash, "https://api.mainnet-beta.solana.com");
    }

    #[test]
    fn p0_3_e8_wsol_reserve_preserves_own_wsol_while_healthy_and_rescues_in_survival() {
        let min_hub = 30_000_000; // 0.030 SOL
        let boot_own_wsol = 45_000_000; // 0.045 SOL

        // Healthy native balance (>= 0.030 SOL): protects full 0.045 SOL Own-WSOL fast-path capital.
        assert_eq!(
            compute_e8_wsol_reserve_lamports(true, boot_own_wsol, 40_000_000, min_hub),
            45_000_000
        );
        // Large Own-WSOL balance is capped at 0.10 SOL protection so excess arb profits can rebalance.
        assert_eq!(
            compute_e8_wsol_reserve_lamports(true, 500_000_000, 40_000_000, min_hub),
            100_000_000
        );
        // Survival mode (native < 0.030 SOL): drops reserve to 0.005 SOL to rescue gas & prevent shutdown.
        assert_eq!(
            compute_e8_wsol_reserve_lamports(true, boot_own_wsol, 29_999_999, min_hub),
            5_000_000
        );
        // Own-WSOL disabled: always 0.005 SOL dust floor.
        assert_eq!(
            compute_e8_wsol_reserve_lamports(false, boot_own_wsol, 40_000_000, min_hub),
            5_000_000
        );
    }

    #[test]
    fn p0_4_live_boot_parity_gates_env_rails_and_router_inram_readiness() {
        // 1) Live outbound rails guard: 0 rails in live fails closed, dry_run passes, >=1 rail passes.
        assert!(validate_live_outbound_rails(true, false, false, false, false).is_ok());
        assert!(validate_live_outbound_rails(false, false, false, false, false).is_err());
        assert!(validate_live_outbound_rails(false, false, false, false, true).is_ok());

        // 2) Live env key parity: unset env var fails closed in live, warns in dry_run.
        let cfg_path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("config.kolibrio.frankfurt.live_025sol.example.toml");
        let mut cfg = AppConfig::load(&cfg_path).expect("load 0.25 SOL profile");
        cfg.erpc.enabled = true;
        cfg.erpc.api_key = String::new();
        cfg.erpc.api_key_env = "NONEXISTENT_P0_4_ERPC_KEY_TEST".into();
        cfg.b2b.enabled = false;
        let dry_warns = validate_live_env_keys(&cfg, true).expect("dry_run must warn, not fail");
        assert_eq!(dry_warns.len(), 1);
        assert!(validate_live_env_keys(&cfg, false).is_err());

        // 3) Router ELF readiness gate: even if boot_ready=true and another ELF is loaded,
        // `is_inram_svm_ready_for_router` must return false when `router_pk` is NOT loaded.
        let sim = init_inram_svm_for_startup(true).expect("sim");
        let missing_router_pk = Pubkey::new_unique();
        assert!(!is_inram_svm_ready_for_router(&sim, None));
        assert!(!is_inram_svm_ready_for_router(&sim, Some(missing_router_pk)));
        sim.set_boot_ready(true);
        // loaded_program_count() == 0 -> still false
        assert!(!is_inram_svm_ready_for_router(&sim, None));
        assert!(!is_inram_svm_ready_for_router(&sim, Some(missing_router_pk)));
    }

    #[test]
    fn alt_inflight_guard_blocks_phantom_mtm_drawdown_while_preserving_reconciled_stoploss() {
        let alt_inflight = AtomicUsize::new(0);
        let init_eq = 166_399_089u64 + 44_245_525u64;
        let max_loss = 3_000_000u64;
        let clean_pnl = AtomicI64::new(-10_000);

        // Simulate Canary #1 t=13s: Geyser observes -14.4M L native debit while ALT extend TX is in-flight
        // before `alt_rent_spent_lamports` has been incremented.
        {
            let _g = AltInflightGuard::new(&alt_inflight);
            assert_eq!(alt_inflight.load(Ordering::Acquire), 1);
            // MTM check must NOT falsely trip while ALT TX is in-flight:
            assert!(!session_equity_loss_limit_reached(
                &clean_pnl,
                init_eq,
                152_001_489,
                44_245_525,
                473_800,
                alt_inflight.load(Ordering::Acquire),
                max_loss,
            ));
            // Reconciled PnL stop-loss MUST STILL trip immediately even while ALT TX is in-flight:
            let real_loss_pnl = AtomicI64::new(-3_000_000);
            assert!(session_equity_loss_limit_reached(
                &real_loss_pnl,
                init_eq,
                152_001_489,
                44_245_525,
                473_800,
                alt_inflight.load(Ordering::Acquire),
                max_loss,
            ));
        }
        // Guard dropped -> counter back to 0; once batch rent is credited, settled equity stays healthy.
        assert_eq!(alt_inflight.load(Ordering::Acquire), 0);
        assert!(!session_equity_loss_limit_reached(
            &clean_pnl,
            init_eq,
            152_001_489,
            44_245_525,
            14_397_600,
            alt_inflight.load(Ordering::Acquire),
            max_loss,
        ));
    }
}
