//! arb-network — Network layer: gRPC stream, HTTP client, TX submission.
//!
//! Source: Network/network.rs (0 bug, audité)
//! Architecture:
//!   grpc_stream     ──▶ mpsc::Sender<PoolUpdate>         (Yellowstone / AllenHark gRPC)
//!   http_client     ──▶ quote OKX / Jupiter               (router aggregation)
//!   jito_submitter  ──▶ Jito bundle / sendTransaction     (fallback path)
//!   allenhark_quic  ──▶ 0.1 ms QUIC relay (AH1-AH10)      (primary HFT path)
//!   allenhark_https ──▶ HTTPS relay fallback (AH13 leg)
//!   slipstream      ──▶ multi-protocol fallback chain (AH13)
//!   shredstream     ──▶ UDP pre-block shred listener (AH14/AH16)
//!   rate_limiter    ──▶ lock-free token-bucket (AH6)

pub mod pool_update;
pub mod grpc_stream;
pub mod http_client;
pub mod jito_submitter;
pub mod tip_oracle;
pub mod vault_tracker;

// AH6 — lock-free client rate limiter (always compiled: no heavy deps).
pub mod rate_limiter;

// AH13 — HTTPS fallback leg (always compiled; uses reqwest already in deps).
pub mod allenhark_https;

// AH13 — Slipstream multi-protocol chain (QUIC → gRPC → HTTPS). Always
// compiled; QUIC leg is dynamically enabled only when `quic` feature is on.
pub mod slipstream;
pub mod blockrazor;
pub mod mint_decimals;

// AH14 + AH16 — ShredStream UDP listener with fragment reassembly.
// Always compiled (no external deps beyond tokio::net::UdpSocket).
pub mod shredstream;

// AH14b — Lightweight Solana shred header parser (no solana-ledger dep).
// Splits AllenHark-batched UDP datagrams into per-shred slices and
// extracts slot/index/variant for routing.
pub mod shred_decoder;
pub mod shred_entries;
pub mod shredstream_grpc;

// P1.4 / AH1-AH10: AllenHark Relay QUIC client — requires --features quic.
#[cfg(feature = "quic")]
pub mod allenhark_quic;

pub use pool_update::PoolUpdate;
pub use grpc_stream::{run_yellowstone_stream, VaultFeed};
pub use http_client::{build_router_client, fetch_router_quote};
pub use jito_submitter::{submit_bundle, send_transaction, JitoSubmitError};
pub use tip_oracle::{
    TipFloor, fetch_tip_floor, calculate_dynamic_tip,
    select_random_tip_account, select_random_tip_account_owned,
    select_random_allenhark_tip, default_allenhark_tip_wallets,
};
pub use vault_tracker::VaultTracker;
pub use rate_limiter::TokenBucket;

pub use allenhark_https::{AllenHarkHttpsClient, AllenHarkHttpsError};
pub use slipstream::{SlipstreamClient, SlipstreamResult, SlipstreamError, Leg};
pub use blockrazor::{BlockrazorClient, BlockrazorError};
pub use mint_decimals::{fetch_account_datas, fetch_mint_decimals, spl_mint_decimals, spl_mint_decimals_checked, MINTS_PER_RPC_BATCH};
pub use shred_entries::{
    account_from_base58, decode_probe_offset, decode_tx_account_keys,
    decode_tx_account_keys_probe, dex_program_filter, tx_touched_accounts,
    tx_touches, AccountFilter,
};
#[cfg(feature = "grpc")]
pub use shredstream_grpc::{run_shredstream, ShredBatch};
pub use shredstream::{ShredStreamListener, ShredEvent, ShredStreamError};
pub use shred_decoder::{
    decode_datagram, classify_variant, ShredHeader, DatagramDecode,
    AhFramingHeader, AH_FRAMING_MAGIC, AH_FRAMING_HEADER_LEN,
    SHRED_HEADER_LEN, SHRED_SIZE_CANDIDATES,
};

// AH1-AH10: Export AllenHark QUIC types when feature enabled.
#[cfg(feature = "quic")]
pub use allenhark_quic::{
    AllenHarkQuicClient, AllenHarkErrorCode, QuicRelayError,
};
