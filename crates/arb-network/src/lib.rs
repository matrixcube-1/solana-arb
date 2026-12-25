//! arb-network — Network layer: gRPC stream, HTTP client, Pallas client, TX submission.
//!
//! Architecture:
//!   grpc_stream     ──▶ mpsc::Sender<PoolUpdate>         (eRPC / Yellowstone gRPC)
//!   http_client     ──▶ quote OKX / Jupiter               (router aggregation)
//!   pallas          ──▶ OKX Pallas (:8080 / :9100)        (self-hosted swap-instruction + Rayon X)
//!   blockrazor      ──▶ BlockRazor sendTransaction        (primary submit path)
//!   jito_submitter  ──▶ Jito bundle / sendTransaction     (fallback path)
//!   tip_oracle      ──▶ Jito tip floor + tip selection

pub mod blockrazor;
#[cfg(feature = "swqos")]
pub mod erpc_swqos;
pub mod grpc_stream;
pub mod http_client;
pub mod jito_submitter;
pub mod mint_decimals;
pub mod pallas;
pub mod pool_update;
pub mod shred_dirty;
pub mod shred_entries;
pub mod shreds_udp;
pub mod shredstream_grpc;
pub mod leader_schedule;
pub mod tip_oracle;
pub mod vault_tracker;

pub use blockrazor::{BlockrazorClient, BlockrazorError};
#[cfg(feature = "swqos")]
pub use erpc_swqos::{
    erpc_tip_recipient_bytes, precheck_signed_tx, swqos_region_from_str, ErpcSwqosRail,
};
pub use leader_schedule::{
    extract_routable_cluster_node_addrs, parse_erpc_leader_slots, parse_leader_client_meta,
    run_erpc_leader_slots_poller, run_leader_schedule_poller,
    run_leader_schedule_poller_with_fallback, ErpcLeaderSlot, LeaderClientKind, LeaderClientMeta,
    LeaderGeoFallback, LeaderScheduleSnapshot, LeaderScheduleTracker, DEFAULT_JITO_VALIDATORS_URL,
};
pub use grpc_stream::{
    run_yellowstone_stream, run_yellowstone_stream_with_control, ExactAccountUpdate,
    ExactFeedControl, VaultFeed,
};
pub use http_client::{build_router_client, fetch_router_quote};
pub use jito_submitter::{
    get_bundle_status, get_inflight_bundle_status, get_inflight_bundle_status_with_auth,
    parse_bundle_status, parse_inflight_bundle_status, send_transaction, submit_bundle,
    submit_bundle_with_auth, JitoSubmitError,
};
pub use mint_decimals::{
    fetch_account_datas, fetch_accounts_with_nulls, fetch_mint_decimals, spl_mint_decimals,
    spl_mint_decimals_checked, try_fetch_mint_decimals, try_fetch_mint_info, ResolvedMintInfo,
    MINTS_PER_RPC_BATCH,
};
pub use pallas::{
    bps_to_slippage_percent, compute_fee_diff_bps, validate_slot_coherence, ExecutionMode,
    PallasAccountMetaJson, PallasClient, PallasEnvelope, PallasError, PallasInstructionJson,
    PallasStatus, RouterResult, SwapInstructionData, SwapInstructionRequest, SwapTxData,
    MAX_IN_AMOUNT_STR,
};
pub use pool_update::PoolUpdate;
pub use shred_dirty::{
    extract_tx_writable_static_keys, global_blockhash_cache, global_confirmed_blockhash_cache,
    global_slot_elapsed_ms, observe_slot_first_seen_global, read_compact_u16, BlockhashStamp,
    LockFreeBlockhashCache, ShredDirtySet, SHRED_DIRTY_BUCKETS,
};
pub use shred_entries::{
    decode_probe_offset, decode_tx_account_keys, dex_program_filter, for_each_shred_tx,
    ShredTxSlice,
};
pub use shreds_udp::{
    parse_merkle_shred, rs_recover_data_shards, run_udp_shreds_receiver, ShredUdpAssembler,
    ShredUdpConfig, ShredUdpRecoveryMode, ShredUdpStats,
};
pub use shredstream_grpc::{run_shredstream_with_shutdown, ShredBatch};
pub use tip_oracle::{
    calculate_dynamic_tip, fetch_tip_floor, select_random_tip_account,
    select_random_tip_account_owned, TipFloor,
};
pub use vault_tracker::VaultTracker;
