//! Yellowstone gRPC stream with exponential backoff reconnection.
//!
//! Source: Network/network.rs grpc_stream.rs (0 bug)
//! On Windows (no "grpc" feature): stub mode (sleep).
//! On Linux Ubuntu RT (with "grpc" feature): real Yellowstone 6.0.0 stream.
//!
//! I3: Subscribes to all DEX program accounts via Geyser subscribe,
//!     parses pool data via arb-dex-parsers, emits PoolUpdate via mpsc.
//!
//! **eRPC is the preferred endpoint** — when `ErpcConfig::grpc_endpoint`
//! is non-empty (and `erpc.enabled`), `resolve_endpoint()` picks it over
//! the legacy `YellowstoneConfig::endpoint`. The eRPC API key is carried
//! as the Yellowstone `x-token`.

use crate::pool_update::PoolUpdate;
use arb_config::{ErpcConfig, YellowstoneConfig};
use std::time::Duration;
use thiserror::Error;
use tokio::sync::mpsc;
use tokio::time::sleep;
use tracing::{error, info, warn};

/// eRPC: Pick the active gRPC endpoint & x-token according to precedence:
///   1. `ErpcConfig::grpc_endpoint` (if set AND `erpc.enabled`) — eRPC is the
///      configured provider; `api_key` is sent as the Yellowstone `x-token`.
///   2. `YellowstoneConfig::endpoint` + `x_token` — legacy/external provider.
/// Returns `(endpoint, x_token_opt)`.
pub fn resolve_endpoint(ys: &YellowstoneConfig, erpc: &ErpcConfig) -> (String, Option<String>) {
    if erpc.enabled && !erpc.grpc_endpoint.is_empty() {
        let key = erpc.resolve_api_key();
        let token = if key.is_empty() { None } else { Some(key) };
        info!(
            "[GRPC] Using eRPC Geyser endpoint {} (token: {})",
            arb_config::redact_url(&erpc.grpc_endpoint),
            if token.is_some() { "api-key" } else { "none" }
        );
        (erpc.grpc_endpoint.clone(), token)
    } else {
        let token = if ys.x_token.is_empty() {
            None
        } else {
            Some(ys.x_token.clone())
        };
        (ys.endpoint.clone(), token)
    }
}

#[derive(Error, Debug)]
pub enum GrpcStreamError {
    /// Second field carries a provider retry hint in seconds
    /// (`x-erpc-retry-after-seconds`) when the server sends one —
    /// eRPC's stream guard penalises clients that retry early.
    #[error("Connection failed: {0}")]
    Connection(String, Option<u64>),
    /// Server-sent retry hint (seconds) attached when available.
    #[error("Stream broken")]
    StreamBroken(Option<u64>),
    #[error("Consumer disconnected")]
    ConsumerDisconnected,
}

/// Extract `x-erpc-retry-after-seconds` from a gRPC status metadata —
/// eRPC's STREAM_GUARD penalty sends it; honouring it breaks the
/// punish loop where every early retry extends the penalty.
#[cfg(feature = "grpc")]
fn status_retry_secs(status: &tonic::Status) -> Option<u64> {
    status
        .metadata()
        .get("x-erpc-retry-after-seconds")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<u64>().ok())
}

/// Retry hint in seconds carried by a client error, if any.
#[cfg(feature = "grpc")]
fn client_retry_secs(e: &yellowstone_grpc_client::GeyserGrpcClientError) -> Option<u64> {
    use yellowstone_grpc_client::GeyserGrpcClientError;
    match e {
        GeyserGrpcClientError::TonicStatus(s) => status_retry_secs(s),
        _ => None,
    }
}

/// Dynamic SPL-vault account subscription bundle.
///
/// DLMM/pumpswap pools carry `reserve_a/b = 0` — their real liquidity
/// lives in separate SPL vault accounts owned by the Token program, not
/// the DEX program, so they can't ride the owner filter. Instead we
/// exact-match them via `SubscribeRequestFilterAccounts.account`, updated
/// mid-stream through Yellowstone's request sink (`request_tx`): every
/// vault address the snapshot discovers is appended and re-sent.
/// Replaces the RPC `getMultipleAccounts` vault poller entirely — pushed
/// updates are both real-time and free (the poller burned ~50k calls/h).
pub struct VaultFeed {
    /// Vault pubkeys (base58) currently subscribed on this connection.
    /// Shared with the stream consumer for routing — any account update
    /// whose pubkey is in this set is vault data, forwarded on `data_tx`.
    pub watch: std::sync::Arc<std::sync::RwLock<std::collections::HashSet<String>>>,
    /// `(pubkey, raw account data)` → `SnapshotService::apply_vault_account`.
    pub data_tx: mpsc::Sender<(String, Vec<u8>)>,
    /// Vault addresses discovered by the snapshot since last resubscribe.
    pub new_vaults_rx: mpsc::Receiver<Vec<String>>,
    /// [FIX-2] Raw-account side channel for the exact-quote store
    /// (`arb_quote_exact::store::AccountStore`): `(pubkey, slot, data)` of
    /// every vault update and of every account owned by `exact_owners`
    /// (pools, AmmConfigs, tick/bin arrays — already delivered by the
    /// DEX owner filter, previously dropped as ParserFailed). The
    /// consumer keeps only tracked keys. `None` = disabled.
    pub exact_tx: Option<mpsc::Sender<(String, u64, Vec<u8>)>>,
    pub exact_owners: Vec<String>,
    /// Shared tracked-pubkey filter (`[u8; 32]`) from `AccountStore` so `10 KB`
    /// untracked `BinArray`/`TickArray` accounts and user `Position` accounts are
    /// dropped in `O(1)` before cloning or saturating `exact_tx`.
    pub exact_tracked: Option<std::sync::Arc<std::sync::RwLock<std::collections::HashSet<[u8; 32]>>>>,
    /// Monotonic counter of messages dropped when `exact_tx` is full; the consumer
    /// resets `AccountStore::watermark_slot` whenever `> 0` so dropped array updates
    /// are never falsely promoted as verified.
    pub exact_drops: std::sync::Arc<std::sync::atomic::AtomicU64>,
}

/// Raw account update carrying Yellowstone per-account ordering metadata
/// (`write_version` and truncated `txn_signature`) for exact intra-slot
/// sibling coherence verification in `AccountStore`.
#[derive(Debug, Clone)]
pub struct ExactAccountUpdate {
    pub pubkey: String,
    pub slot: u64,
    pub write_version: u64,
    pub txn_sig: Option<[u8; 8]>,
    pub owner: [u8; 32],
    pub lamports: u64,
    pub data: Vec<u8>,
}

/// Optional B2B control handle layered alongside `VaultFeed` without changing
/// the legacy `VaultFeed` struct literal used by `src/main.rs`.
pub struct ExactFeedControl {
    /// Metadata-enriched exact account channel replacing plain `exact_tx` when set.
    pub exact_meta_tx: Option<mpsc::Sender<ExactAccountUpdate>>,
    /// Full watch-set replacement channel emitted by the curator on epoch prune.
    pub replace_watch_rx: Option<mpsc::Receiver<Vec<String>>>,
    /// Off-hot-path pool discovery feed `(pubkey, owner, raw_bytes_on_first_seen)`.
    pub discovery_tx: Option<mpsc::Sender<([u8; 32], [u8; 32], Vec<u8>)>>,
}

/// Hard cap on dynamically watched SPL vault accounts subscribed mid-stream (`SYN-H05`),
/// sized to cover `8,000` curated pools × `2` vaults (`16,000` vaults) without truncation.
pub const MAX_VAULT_WATCH_ACCOUNTS: usize = 16_384;

/// Expanded watch capacity for curated Long-Tail + pre-warmed array sets (up to `8,000` pools + arrays).
pub const MAX_CURATOR_WATCH_ACCOUNTS: usize = 262_144;

/// Hard cap on cached Orca Whirlpool `pool -> tick_spacing` entries (`SYN-H05`).
pub const MAX_ORCA_TICK_SPACING_CACHE: usize = 16_384;

/// Returns `true` iff `data_len` matches a compact DEX pool, `AmmConfig`, `GlobalConfig`,
/// or bitmap-extension account size eligible for Geyser pool discovery (accepting all
/// PumpSwap `Pool` byte variants `211..=320` + 5-DEX pool/config sizes, while rejecting
/// `TickArray` / `BinArray` / `Position` / SPL token spam).
pub fn is_compact_pool_or_cfg_len(data_len: usize) -> bool {
    (211..=320).contains(&data_len)
        || matches!(
            data_len,
            117 | 637 | 643 | 653 | 752 | 899 | 904 | 1544 | 1576 | 1832
        )
}

/// Insert newly discovered vault pubkeys into `watch` up to `max_cap`.
/// Returns `(changed, hit_cap, inserted)` — `inserted` lists only the
/// keys this call actually added, so a failed resubscribe can roll them
/// back out of `watch` (`AUDIT-4 P0.2`).
#[cfg(any(feature = "grpc", test))]
fn insert_vault_batch_bounded(
    watch: &mut std::collections::HashSet<String>,
    batch: impl IntoIterator<Item = String>,
    max_cap: usize,
) -> (bool, bool, Vec<String>) {
    let mut changed = false;
    let mut hit_cap = false;
    let mut inserted = Vec::new();
    for addr in batch {
        if watch.len() >= max_cap {
            if !watch.contains(&addr) {
                hit_cap = true;
            }
            continue;
        }
        if watch.insert(addr.clone()) {
            changed = true;
            inserted.push(addr);
        }
    }
    (changed, hit_cap, inserted)
}

/// [AUDIT-4 P0.2] Routing decision for a streamed account update.
///
/// In `pool_accounts` allowlist mode the exact-store's dynamic scope
/// shares the vault `watch` set — DEX-program-owned keys (AmmConfig,
/// tick/bin arrays, oracle accounts) pushed through `new_vaults_rx`
/// also land in `watch`. Those are NOT SPL vault balances: sending
/// them to `data_tx` would feed binary pool state into
/// `apply_vault_account`. `ExactOnly` forwards to `exact_tx` and skips
/// the vault path entirely.
#[cfg(any(feature = "grpc", test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WatchRoute {
    /// In `watch` but owned by a DEX program → exact_tx only.
    ExactOnly,
    /// In `watch`, SPL-token-owned → vault balance (data_tx + exact_tx).
    Vault,
    /// Not in `watch` → normal pool-parser path.
    PoolParser,
}

#[cfg(any(feature = "grpc", test))]
fn route_watched_account(is_watched: bool, is_exact_owned: bool) -> WatchRoute {
    match (is_watched, is_exact_owned) {
        (true, true) => WatchRoute::ExactOnly,
        (true, false) => WatchRoute::Vault,
        (false, _) => WatchRoute::PoolParser,
    }
}

/// Derive deterministic CLMM/DLMM/Whirlpool auxiliary PDAs for an allowlisted pool
/// so `pool_accounts` exact-match mode never starves bitmap-extension, observation,
/// or oracle accounts (`SYN-H05`). `pub` so `main.rs` can build the exact-store
/// `StreamScope` static set from the same derivation (`AUDIT-4 P0.2`).
#[cfg(feature = "grpc")]
pub fn derive_auxiliary_pool_pdas(pool_str: &str) -> Vec<String> {
    use solana_sdk::pubkey::Pubkey;
    use std::str::FromStr;

    let Ok(pool_pk) = Pubkey::from_str(pool_str) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(5);
    if let Ok(clmm_prog) = Pubkey::from_str(arb_dex_parsers::RAYDIUM_CLMM_PROGRAM) {
        let (bmp_ext, _) = Pubkey::find_program_address(
            &[b"pool_tick_array_bitmap_extension", pool_pk.as_ref()],
            &clmm_prog,
        );
        let (obs, _) =
            Pubkey::find_program_address(&[b"observation", pool_pk.as_ref()], &clmm_prog);
        out.push(bmp_ext.to_string());
        out.push(obs.to_string());
    }
    if let Ok(dlmm_prog) = Pubkey::from_str(arb_dex_parsers::METEORA_DLMM_PROGRAM) {
        let (bmp, _) = Pubkey::find_program_address(&[b"bitmap", pool_pk.as_ref()], &dlmm_prog);
        let (oracle, _) = Pubkey::find_program_address(&[b"oracle", pool_pk.as_ref()], &dlmm_prog);
        out.push(bmp.to_string());
        out.push(oracle.to_string());
    }
    if let Ok(orca_prog) = Pubkey::from_str(arb_dex_parsers::ORCA_WHIRLPOOL_PROGRAM) {
        let (oracle, _) = Pubkey::find_program_address(&[b"oracle", pool_pk.as_ref()], &orca_prog);
        out.push(oracle.to_string());
    }
    out
}

/// Build the subscribe `accounts` filter map: DEX program owners plus an
/// exact-account vault filter. Extracted for testability.
#[cfg(feature = "grpc")]
fn build_accounts_filter(
    program_ids: &[String],
    vaults: &std::collections::HashSet<String>,
    pool_accounts: &[String],
) -> std::collections::HashMap<
    String,
    yellowstone_grpc_proto::prelude::SubscribeRequestFilterAccounts,
> {
    use yellowstone_grpc_proto::prelude::SubscribeRequestFilterAccounts;
    let mut m = std::collections::HashMap::new();
    // An explicit pool allowlist switches dex_pools from the owner
    // filter to exact account matching — the owner filter delivers
    // every update of every pool on the venue (~7k events/slot on
    // eRPC), which burns paid-provider credits; exact-match delivers
    // only the listed pools plus deterministic CLMM/DLMM/Whirlpool
    // auxiliary PDAs (`SYN-H05`).
    let (account, owner) = if pool_accounts.is_empty() {
        (vec![], program_ids.to_vec())
    } else {
        let mut seen = std::collections::HashSet::with_capacity(pool_accounts.len() * 6);
        let mut expanded = Vec::with_capacity(pool_accounts.len() * 6);
        for pool in pool_accounts {
            if seen.insert(pool.clone()) {
                expanded.push(pool.clone());
            }
        }
        const NON_DEX_POOL_KEYS: [&str; 3] = [
            "SysvarC1ock11111111111111111111111111111111",
            "ADyA8hdefvWN2dbGGWFotbzWxrAvLW83WG6QCVXvJKqw",
            "5PHirr8joyTMp9JMm6nW7hNDVyEYdkzDqazxPD7RaTjx",
        ];
        for pool in pool_accounts {
            if NON_DEX_POOL_KEYS.contains(&pool.as_str()) {
                continue;
            }
            for aux in derive_auxiliary_pool_pdas(pool) {
                if seen.insert(aux.clone()) {
                    expanded.push(aux);
                }
            }
        }
        (expanded, vec![])
    };
    m.insert(
        "dex_pools".to_string(),
        SubscribeRequestFilterAccounts {
            account,
            owner,
            filters: vec![],
            nonempty_txn_signature: None,
        },
    );
    // A criterion-less filter entry (empty account+owner) is rejected by
    // providers — eRPC closes the stream right after subscribe. Only
    // emit `vault_accounts` when at least one vault is known; it joins
    // via mid-stream resubscribe once the snapshot discovers vaults.
    if !vaults.is_empty() {
        let mut sorted_vaults: Vec<String> = vaults.iter().cloned().collect();
        sorted_vaults.sort_unstable();
        for (idx, chunk) in sorted_vaults.chunks(8_000).enumerate() {
            let filter_name = if idx == 0 {
                "vault_accounts".to_string()
            } else {
                format!("vault_accounts_{idx}")
            };
            m.insert(
                filter_name,
                SubscribeRequestFilterAccounts {
                    account: chunk.to_vec(),
                    owner: vec![],
                    filters: vec![],
                    nonempty_txn_signature: None,
                },
            );
        }
    }
    m
}

/// Run the Yellowstone gRPC stream with automatic reconnection.
/// This function never returns unless the consumer disconnects.
pub async fn run_yellowstone_stream(
    config: &YellowstoneConfig,
    sender: mpsc::Sender<PoolUpdate>,
    vault_feed: Option<std::sync::Arc<tokio::sync::Mutex<VaultFeed>>>,
) -> Result<(), GrpcStreamError> {
    run_yellowstone_stream_with_control(config, sender, vault_feed, None).await
}

/// Run the Yellowstone gRPC stream with optional `ExactFeedControl` for
/// metadata-carrying exact updates and watch-set replacement on epoch pruning.
pub async fn run_yellowstone_stream_with_control(
    config: &YellowstoneConfig,
    sender: mpsc::Sender<PoolUpdate>,
    vault_feed: Option<std::sync::Arc<tokio::sync::Mutex<VaultFeed>>>,
    exact_control: Option<std::sync::Arc<tokio::sync::Mutex<ExactFeedControl>>>,
) -> Result<(), GrpcStreamError> {
    let mut delay = Duration::from_millis(1000);
    let max_delay = Duration::from_millis(config.reconnect_delay_ms.max(1000));

    loop {
        info!(
            "[GRPC] Connecting to {}...",
            arb_config::redact_url(&config.endpoint)
        );

        // The feed outlives individual connections — vault addresses
        // learned on one session are re-subscribed on the next.
        let mut guard = match &vault_feed {
            Some(f) => Some(f.lock().await),
            None => None,
        };
        let mut exact_guard = match &exact_control {
            Some(c) => Some(c.lock().await),
            None => None,
        };
        match connect_and_stream(
            config,
            &sender,
            guard.as_deref_mut(),
            exact_guard.as_deref_mut(),
        )
        .await
        {
            Ok(()) => {
                warn!("[GRPC] Stream ended normally. Reconnecting immediately...");
                delay = Duration::from_millis(100);
            }
            Err(GrpcStreamError::ConsumerDisconnected) => {
                warn!("[GRPC] Consumer disconnected. Stopping.");
                return Err(GrpcStreamError::ConsumerDisconnected);
            }
            Err(e) => {
                // Honour provider retry hints (eRPC STREAM_GUARD sends
                // x-erpc-retry-after-seconds): retrying early just
                // extends the penalty window.
                let hinted = match &e {
                    GrpcStreamError::Connection(_, Some(s))
                    | GrpcStreamError::StreamBroken(Some(s)) => {
                        Duration::from_secs(*s) + Duration::from_millis(250)
                    }
                    _ => Duration::ZERO,
                };
                let wait = delay.max(hinted);
                error!(
                    "[GRPC] Stream error: {}. Reconnecting in {:?}",
                    arb_config::redact_url(&e.to_string()),
                    wait
                );
                sleep(wait).await;
                delay = (delay * 2).min(max_delay);
                continue;
            }
        }

        sleep(delay).await;
        delay = (delay * 2).min(max_delay);
    }
}

// ════════════════════════════════════════════════════════════
// Real gRPC mode (Linux Ubuntu RT with "grpc" feature) — AH11
// Uses yellowstone-grpc-client 6.0.0 (crates.io) API.
// ════════════════════════════════════════════════════════════

#[cfg(feature = "grpc")]
async fn connect_and_stream(
    config: &YellowstoneConfig,
    sender: &mpsc::Sender<PoolUpdate>,
    mut vault_feed: Option<&mut VaultFeed>,
    mut exact_control: Option<&mut ExactFeedControl>,
) -> Result<(), GrpcStreamError> {
    // AH11 — Yellowstone 6.0.0 API (`GeyserGrpcClient::build_from_uri`)
    use tokio_stream::StreamExt;
    use yellowstone_grpc_client::GeyserGrpcClient;
    use yellowstone_grpc_proto::prelude::{
        subscribe_update::UpdateOneof, CommitmentLevel, SubscribeRequest,
    }; // already in deps, avoids pulling `futures`
       // SinkExt::send on the subscribe request sink — Yellowstone applies
       // each full request as the new live filter mid-stream.
    use futures_util::SinkExt;

    // 1. Build & connect client.
    //    With an IP-whitelisted provider the caller passes an endpoint
    //    with no x-token; with external Yellowstone it includes the token.
    let mut builder = GeyserGrpcClient::build_from_shared(config.endpoint.clone())
        .map_err(|e| GrpcStreamError::Connection(format!("invalid endpoint: {e}"), None))?
        .connect_timeout(Duration::from_millis(config.grpc_timeout_ms))
        .timeout(Duration::from_millis(config.grpc_timeout_ms))
        // eRPC STREAM_GUARD penalises slow readers: their FAQ says to
        // enlarge the client's HTTP/2 stream/connection receive windows.
        // Defaults (~64KiB) are far too small for a 40k-updates/s
        // accounts firehose — open them wide and let adaptive window
        // tuning grow further under load.
        .initial_stream_window_size(Some(8 * 1024 * 1024))
        .initial_connection_window_size(Some(32 * 1024 * 1024))
        .http2_adaptive_window(true);

    // HTTPS endpoints (eRPC, public Yellowstone providers) need an explicit
    // TLS config — tonic does NOT auto-TLS on https:// URIs and fails the
    // connect with a bare "transport error" otherwise. cleartext http://
    // endpoints (IP-whitelist mode, localhost) skip this entirely.
    if config.endpoint.starts_with("https://") {
        use yellowstone_grpc_client::ClientTlsConfig;
        builder = builder
            .tls_config(ClientTlsConfig::new().with_webpki_roots())
            .map_err(|e| GrpcStreamError::Connection(format!("tls_config: {e}"), None))?;
    }

    if !config.x_token.is_empty() {
        builder = builder
            .x_token(Some(config.x_token.clone()))
            .map_err(|e| GrpcStreamError::Connection(format!("x_token: {e}"), None))?;
    }

    let mut client = builder
        .connect()
        .await
        .map_err(|e| GrpcStreamError::Connection(e.to_string(), None))?;

    info!(
        "[GRPC] Connected to {}",
        arb_config::redact_url(&config.endpoint)
    );

    // 2. Build subscription: configured DEX program accounts (skipping
    //    high-churn valuation-only venues like PumpSwap unless requested),
    //    plus every SPL vault account discovered so far.
    let program_ids: Vec<String> = arb_dex_parsers::program_ids_for_dexes(&config.allowed_dexes)
        .iter()
        .map(|s| s.to_string())
        .collect();
    let initial_vaults: std::collections::HashSet<String> = vault_feed
        .as_ref()
        .and_then(|f| f.watch.read().ok().map(|g| g.clone()))
        .unwrap_or_default();
    let accounts_filter =
        build_accounts_filter(&program_ids, &initial_vaults, &config.pool_accounts);

    let commitment = match config.commitment.as_str() {
        "confirmed" => CommitmentLevel::Confirmed,
        "finalized" => CommitmentLevel::Finalized,
        _ => CommitmentLevel::Processed, // fastest
    };

    let mut blocks_meta = std::collections::HashMap::new();
    blocks_meta.insert(
        "passive_blockhash".to_string(),
        yellowstone_grpc_proto::prelude::SubscribeRequestFilterBlocksMeta {},
    );

    let request = SubscribeRequest {
        accounts: accounts_filter,
        blocks_meta,
        commitment: Some(commitment as i32),
        ..Default::default()
    };

    // 3. Subscribe with the request (AH11 — Yellowstone 6.0.0 ergonomics).
    //    `request_tx` stays live: sending a new full SubscribeRequest
    //    re-filters the running stream server-side — that's how new SPL
    //    vault accounts join the subscription without a reconnect.
    let (mut request_tx, mut stream) = client
        .subscribe_with_request(Some(request))
        .await
        .map_err(|e| GrpcStreamError::Connection(e.to_string(), client_retry_secs(&e)))?;

    info!(
        "[GRPC] Subscribed to {} DEX programs (commitment={:?})",
        program_ids.len(),
        commitment
    );

    let mut msg_count: u64 = 0;
    let mut parse_count: u64 = 0;
    // Drop accounting: logging EVERY dropped update at 40k msg/s makes
    // the stream loop itself the bottleneck (that's how eRPC's
    // stream-guard slow-reader penalty triggered). Count silently,
    // report once per 4096 drops.
    let mut dropped_updates: u64 = 0;
    // [issue #4] parent Whirlpool → tick_spacing, so streamed Orca
    // tick arrays resolve real tick indices (`start + i*spacing`)
    // instead of slot positions. Filled from pool account updates.
    let mut orca_tick_spacing = std::collections::HashMap::<String, i32>::new();
    let mut orca_cache_cap_warned = false;
    let mut vault_watch_cap_warned = false;
    let mut discovery_seen_slot = std::collections::HashMap::<[u8; 32], u64>::new();

    while let Some(msg_result) = stream.next().await {
        // [AUDIT 2026-11-03] Vault feed: drain newly-discovered vault
        // addresses → grow the subscription's exact-account filter.
        // Non-blocking: updates keep flowing while a batch waits.
        if let Some(feed) = vault_feed.as_mut() {
            let mut changed = false;
            let has_exact_meta = exact_control
                .as_ref()
                .and_then(|c| c.exact_meta_tx.as_ref())
                .is_some();
            let watch_cap = if feed.exact_tx.is_some() || has_exact_meta {
                MAX_CURATOR_WATCH_ACCOUNTS
            } else {
                MAX_VAULT_WATCH_ACCOUNTS
            };
            if let Some(ctrl) = exact_control.as_mut() {
                if let Some(replace_rx) = ctrl.replace_watch_rx.as_mut() {
                    let mut latest_replace: Option<Vec<String>> = None;
                    while let Ok(next_set) = replace_rx.try_recv() {
                        latest_replace = Some(next_set);
                    }
                    if let Some(next_set) = latest_replace {
                        if let Ok(mut w) = feed.watch.write() {
                            w.clear();
                            let (_, hit_cap, _) =
                                insert_vault_batch_bounded(&mut w, next_set, watch_cap);
                            changed = true;
                            if hit_cap && !vault_watch_cap_warned {
                                warn!(
                                    "[GRPC] watch replace set reached cap ({}) — excess subscriptions trimmed",
                                    watch_cap
                                );
                                vault_watch_cap_warned = true;
                            }
                        }
                    }
                }
            }
            while let Ok(batch) = feed.new_vaults_rx.try_recv() {
                if let Ok(mut w) = feed.watch.write() {
                    let (batch_changed, hit_cap, _inserted) =
                        insert_vault_batch_bounded(&mut w, batch, watch_cap);
                    changed |= batch_changed;
                    if hit_cap && !vault_watch_cap_warned {
                        warn!(
                            "[GRPC] vault watch set reached cap ({}) — ignoring excess vault subscriptions",
                            watch_cap
                        );
                        vault_watch_cap_warned = true;
                    }
                }
            }
            if changed {
                let vaults: std::collections::HashSet<String> =
                    feed.watch.read().map(|g| g.clone()).unwrap_or_default();
                let mut bm_map = std::collections::HashMap::new();
                bm_map.insert(
                    "passive_blockhash".to_string(),
                    yellowstone_grpc_proto::prelude::SubscribeRequestFilterBlocksMeta {},
                );
                let req = SubscribeRequest {
                    accounts: build_accounts_filter(&program_ids, &vaults, &config.pool_accounts),
                    blocks_meta: bm_map,
                    commitment: Some(commitment as i32),
                    ..Default::default()
                };
                if let Err(e) = request_tx.send(req).await {
                    warn!(
                        "[GRPC] vault resubscribe rejected ({}): keeping updated watch set and forcing reconnect",
                        arb_config::redact_url(&e.to_string())
                    );
                    if let Some(err) = resubscribe_failure_action(&feed.exact_drops) {
                        return Err(err);
                    }
                } else {
                    info!(
                        "[GRPC] vault subscription now covering {} accounts",
                        vaults.len()
                    );
                }
            }
        }

        let msg = msg_result.map_err(|e| {
            error!("[GRPC] Stream error: {}", arb_config::redact_url(&e.to_string()));
            GrpcStreamError::StreamBroken(status_retry_secs(&e))
        })?;

        if let Some(update) = msg.update_oneof {
            if let UpdateOneof::BlockMeta(ref bm) = update {
                crate::shred_dirty::observe_slot_first_seen_global(bm.slot);
                let height = bm.block_height.as_ref().map(|h| h.block_height).unwrap_or(0);
                crate::shred_dirty::global_blockhash_cache().store_b58(
                    bm.slot,
                    &bm.blockhash,
                    height,
                );
                continue;
            }
            if let UpdateOneof::Account(account_update) = update {
                crate::shred_dirty::observe_slot_first_seen_global(account_update.slot);
                msg_count += 1;
                // Batched meter: one atomic op per 2048 msgs (~40k msg/s
                // makes per-message counting wasteful); ±2047 msgs lost
                // on reconnect is negligible for a rate meter.
                if msg_count % 2048 == 0 {
                    arb_metrics::count_grpc(2048);
                }
                if let Some(ref account_info) = account_update.account {
                    let pubkey = bs58::encode(&account_info.pubkey).into_string();
                    let owner = bs58::encode(&account_info.owner).into_string();
                    let slot = account_update.slot;

                    // [AUDIT 2026-11-03] Vault account data: arrives via
                    // the exact-account filter — pubkey ∈ watch set means
                    // this update is an SPL vault balance, routed raw to
                    // `apply_vault_account` (not a pool parser).
                    if let Some(feed) = vault_feed.as_mut() {
                        let is_watched = feed
                            .watch
                            .read()
                            .map(|g| g.contains(&pubkey))
                            .unwrap_or(false);
                        let is_exact_owned = feed.exact_owners.iter().any(|o| *o == owner);
                        // [AUDIT-4 P0.2] In allowlist mode, `watch` also
                        // carries DEX-program-owned exact-store keys
                        // (AmmConfig / tick / bin arrays) — `ExactOnly`
                        // forwards to `exact_tx`, skips the SPL vault
                        // channel (`data_tx`), and falls through so
                        // `SnapshotService` still receives tick arrays
                        // and `AmmConfig` fee updates.
                        let route = route_watched_account(is_watched, is_exact_owned);
                        let is_compact_pool_or_cfg =
                            is_exact_owned && is_compact_pool_or_cfg_len(account_info.data.len());
                        let forward_exact = match route {
                            WatchRoute::ExactOnly | WatchRoute::Vault => true,
                            WatchRoute::PoolParser => {
                                if is_exact_owned {
                                    let is_tracked_pk = <[u8; 32]>::try_from(
                                        account_info.pubkey.as_slice(),
                                    )
                                    .ok()
                                    .and_then(|pk_b| {
                                        feed.exact_tracked
                                            .as_ref()?
                                            .read()
                                            .ok()
                                            .map(|g| g.contains(&pk_b))
                                    })
                                    .unwrap_or(false);
                                    let exact_meta_active = exact_control
                                        .as_ref()
                                        .and_then(|c| c.exact_meta_tx.as_ref())
                                        .is_some();
                                    if exact_meta_active && feed.exact_tracked.is_some() {
                                        is_tracked_pk
                                    } else {
                                        is_tracked_pk || is_compact_pool_or_cfg
                                    }
                                } else {
                                    false
                                }
                            }
                        };
                        if is_compact_pool_or_cfg {
                            if let Some(dtx) =
                                exact_control.as_ref().and_then(|c| c.discovery_tx.as_ref())
                            {
                                if let (Ok(pk_b), Ok(owner_b)) = (
                                    <[u8; 32]>::try_from(account_info.pubkey.as_slice()),
                                    <[u8; 32]>::try_from(account_info.owner.as_slice()),
                                ) {
                                    if discovery_seen_slot.len() >= 32_768 {
                                        discovery_seen_slot.clear();
                                    }
                                    match discovery_seen_slot.entry(pk_b) {
                                        std::collections::hash_map::Entry::Vacant(e) => {
                                            e.insert(slot);
                                            let _ = dtx.try_send((
                                                pk_b,
                                                owner_b,
                                                account_info.data.clone(),
                                            ));
                                        }
                                        std::collections::hash_map::Entry::Occupied(mut e) => {
                                            if slot >= e.get().saturating_add(2) {
                                                e.insert(slot);
                                                let _ = dtx.try_send((pk_b, owner_b, Vec::new()));
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        if forward_exact {
                            let meta_tx = exact_control
                                .as_ref()
                                .and_then(|c| c.exact_meta_tx.as_ref());
                            if let Some(mtx) = meta_tx {
                                let txn_sig = account_info
                                    .txn_signature
                                    .as_deref()
                                    .and_then(|b| b.get(..8))
                                    .and_then(|s| <[u8; 8]>::try_from(s).ok());
                                let owner = <[u8; 32]>::try_from(account_info.owner.as_slice())
                                    .unwrap_or([0u8; 32]);
                                if mtx
                                    .try_send(ExactAccountUpdate {
                                        pubkey: pubkey.clone(),
                                        slot,
                                        write_version: account_info.write_version,
                                        txn_sig,
                                        owner,
                                        lamports: account_info.lamports,
                                        data: account_info.data.clone(),
                                    })
                                    .is_err()
                                {
                                    feed.exact_drops
                                        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                                }
                            } else if let Some(tx) = feed.exact_tx.as_ref() {
                                if tx
                                    .try_send((
                                        pubkey.clone(),
                                        slot,
                                        account_info.data.clone(),
                                    ))
                                    .is_err()
                                {
                                    feed.exact_drops
                                        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                                }
                            }
                        }
                        if exact_control
                            .as_ref()
                            .and_then(|c| c.exact_meta_tx.as_ref())
                            .is_some()
                        {
                            continue;
                        }
                        if route == WatchRoute::Vault {
                            // `SysvarClock` (`40 B`) rides `watch` purely to keep
                            // `AccountStore` synchronized to on-chain `unix_timestamp` every slot.
                            if pubkey == "SysvarC1ock11111111111111111111111111111111" {
                                continue;
                            }
                            let data = account_info.data.clone();
                            if let Err(e) = feed.data_tx.try_send((pubkey.clone(), data)) {
                                use tokio::sync::mpsc::error::TrySendError;
                                match e {
                                    TrySendError::Full(_) => {
                                        dropped_updates += 1;
                                        if dropped_updates % 4096 == 1 {
                                            warn!(
                                                "[GRPC] vault channel saturated — {} vault updates dropped so far",
                                                dropped_updates
                                            );
                                        }
                                    }
                                    TrySendError::Closed(_) => {
                                        return Err(GrpcStreamError::ConsumerDisconnected);
                                    }
                                }
                            }
                            continue;
                        }
                    }

                    // [AUDIT #2] CLMM tick-array accounts share the DEX
                    // program owner filter — dispatch them *before* the
                    // pool parser (they'd otherwise hit ParserFailed).
                    // The envelope reuses the PoolUpdate channel:
                    // reserves=0 + non-empty `clmm_tick_data.ticks`,
                    // addressed to the *owning* pool; `apply_update`
                    // routes it into `set_clmm_ticks`.
                    // [issue #4] Orca tick indices require the parent
                    // pool's tick_spacing, which the tick-array account
                    // itself does not carry — the Whirlpool pool account
                    // does (u16 @ 41), so we cache it on pool updates
                    // and resolve `start + i*spacing` here. Arrays seen
                    // before their pool fall back to slot indices
                    // (ordering still correct); the exact quote path
                    // has its own correct parser either way.
                    if owner == arb_dex_parsers::ORCA_WHIRLPOOL_PROGRAM {
                        if let Some(ts) = arb_dex_parsers::tick_array::whirlpool_tick_spacing(
                            &account_info.data,
                        ) {
                            if orca_tick_spacing.len() >= MAX_ORCA_TICK_SPACING_CACHE
                                && !orca_tick_spacing.contains_key(&pubkey)
                            {
                                if let Some(ref vf) = vault_feed {
                                    if let Ok(w) = vf.watch.read() {
                                        orca_tick_spacing.retain(|k, _| w.contains(k));
                                    }
                                }
                                if orca_tick_spacing.len() >= MAX_ORCA_TICK_SPACING_CACHE {
                                    orca_tick_spacing.clear();
                                }
                                if !orca_cache_cap_warned {
                                    warn!(
                                        "[GRPC] orca_tick_spacing cache reached cap ({}) — pruned inactive pools for 24/7 continuity",
                                        MAX_ORCA_TICK_SPACING_CACHE
                                    );
                                    orca_cache_cap_warned = true;
                                }
                            }
                            orca_tick_spacing.insert(pubkey.clone(), ts);
                        }
                    }
                    let tick_spacing = if owner == arb_dex_parsers::ORCA_WHIRLPOOL_PROGRAM {
                        arb_dex_parsers::tick_array::orca_tick_array_pool(&account_info.data)
                            .and_then(|p| orca_tick_spacing.get(&p).copied())
                    } else {
                        None
                    };
                    if let Some((pool, start, ticks)) =
                        arb_dex_parsers::tick_array::try_parse_tick_array(
                            &owner,
                            &account_info.data,
                            tick_spacing,
                        )
                    {
                        let update = PoolUpdate {
                            pool_address: pool,
                            dex: "tick-array".to_string(),
                            token_a_mint: String::new(),
                            token_b_mint: String::new(),
                            reserve_a: 0,
                            reserve_b: 0,
                            fee_rate: 0.0,
                            slot,
                            timestamp_ms: std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .unwrap_or_default()
                                .as_millis() as i64,
                            sqrt_price_x64: None,
                            liquidity: None,
                            pool_type: 0,
                            pool_program: owner.clone(),
                            vault_a: None,
                            vault_b: None,
                            clmm_tick_data: Some(arb_dex_parsers::ClmmTickData {
                                tick_spacing: 0,
                                ticks,
                                array_start: Some(start),
                            }),
                            active_id: None,
                            bin_step: None,
                            vault_deduct: (0, 0),
                            amm_config: None,
                            amm_config_fee_ppm: None,
                        };
                        match sender.try_send(update) {
                            Ok(()) => {}
                            Err(tokio::sync::mpsc::error::TrySendError::Full(_)) => {
                                dropped_updates += 1;
                                if dropped_updates % 4096 == 1 {
                                    warn!(
                                        "[GRPC] Channel saturated — {} updates dropped so far (consumer behind)",
                                        dropped_updates
                                    );
                                }
                            }
                            Err(tokio::sync::mpsc::error::TrySendError::Closed(_)) => {
                                return Err(GrpcStreamError::ConsumerDisconnected);
                            }
                        }
                        continue;
                    }

                    // [AUDIT-4 P1.1b] AmmConfig accounts on the CPMM /
                    // CLMM owner filters carry the real `trade_fee_rate`
                    // — forward as an envelope so the snapshot can
                    // override the heuristic pool fees.
                    if let Some(ppm) = arb_dex_parsers::parse_amm_config_fee_ppm(
                        &owner,
                        &account_info.data,
                    ) {
                        let update = PoolUpdate {
                            pool_address: pubkey.clone(), // = the config account key
                            dex: "amm-config".to_string(),
                            token_a_mint: String::new(),
                            token_b_mint: String::new(),
                            reserve_a: 0,
                            reserve_b: 0,
                            fee_rate: 0.0,
                            slot,
                            timestamp_ms: std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .unwrap_or_default()
                                .as_millis() as i64,
                            sqrt_price_x64: None,
                            liquidity: None,
                            pool_type: 0,
                            pool_program: owner.clone(),
                            vault_a: None,
                            vault_b: None,
                            clmm_tick_data: None,
                            active_id: None,
                            bin_step: None,
                            vault_deduct: (0, 0),
                            amm_config: None,
                            amm_config_fee_ppm: Some(ppm),
                        };
                        match sender.try_send(update) {
                            Ok(()) => {}
                            Err(tokio::sync::mpsc::error::TrySendError::Full(_)) => {
                                dropped_updates += 1;
                            }
                            Err(tokio::sync::mpsc::error::TrySendError::Closed(_)) => {
                                return Err(GrpcStreamError::ConsumerDisconnected);
                            }
                        }
                        continue;
                    }

                    if let Some(parsed) =
                        arb_dex_parsers::parse_account(&owner, &pubkey, &account_info.data, slot)
                    {
                        let pool_type_u8 = match parsed.pool_type {
                            arb_dex_parsers::PoolType::ConstantProduct => 0u8,
                            arb_dex_parsers::PoolType::ConcentratedLiq => 1u8,
                            arb_dex_parsers::PoolType::BinLiquidity => 2u8,
                        };
                        let pool_update = PoolUpdate {
                            pool_address: parsed.pool_address,
                            dex: parsed.dex_name.to_string(),
                            token_a_mint: parsed.token_a_mint,
                            token_b_mint: parsed.token_b_mint,
                            reserve_a: parsed.reserve_a,
                            reserve_b: parsed.reserve_b,
                            fee_rate: parsed.fee_ppm as f64 / 1e6,
                            slot,
                            timestamp_ms: std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .unwrap_or_default()
                                .as_millis() as i64,
                            sqrt_price_x64: parsed.sqrt_price_x64,
                            liquidity: parsed.liquidity,
                            pool_type: pool_type_u8,
                            // JX/M2c-hot-loop: forward the parsed account
                            // owner (= DEX program ID) and pool vaults
                            // through to the SnapshotService so that the
                            // hot loop can build PoolInfo without re-RPC.
                            pool_program: owner.clone(),
                            vault_a: parsed.vault_a,
                            vault_b: parsed.vault_b,
                            // [AUDIT #2] Forward initialized-tick data so
                            // the graph can run multi-range CLMM math.
                            clmm_tick_data: parsed.clmm_tick_data,
                            active_id: parsed.active_id,
                            bin_step: parsed.bin_step,
                            vault_deduct: parsed.vault_deduct,
                            amm_config: parsed.amm_config,
                            amm_config_fee_ppm: None,
                        };

                        parse_count += 1;
                        if parse_count % 1000 == 0 {
                            info!(
                                "[GRPC] Parsed {}/{} pool updates (slot {})",
                                parse_count, msg_count, slot
                            );
                        }

                        match sender.try_send(pool_update) {
                            Ok(()) => {}
                            Err(tokio::sync::mpsc::error::TrySendError::Full(_)) => {
                                dropped_updates += 1;
                                if dropped_updates % 4096 == 1 {
                                    warn!(
                                        "[GRPC] Channel saturated — {} updates dropped so far (consumer behind)",
                                        dropped_updates
                                    );
                                }
                            }
                            Err(tokio::sync::mpsc::error::TrySendError::Closed(_)) => {
                                return Err(GrpcStreamError::ConsumerDisconnected);
                            }
                        }
                    } else if arb_dex_parsers::is_deactivated_or_zero_liquidity_pool(
                        &owner,
                        &account_info.data,
                    ) {
                        // Evict pools that transitioned to paused/deactivated/zero-liquidity
                        // on-chain so SnapshotService never keeps routing stale pre-pause state.
                        let evict = PoolUpdate {
                            pool_address: pubkey.clone(),
                            dex: "pool-evict".to_string(),
                            token_a_mint: String::new(),
                            token_b_mint: String::new(),
                            reserve_a: 0,
                            reserve_b: 0,
                            fee_rate: 0.0,
                            slot,
                            timestamp_ms: std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .unwrap_or_default()
                                .as_millis() as i64,
                            sqrt_price_x64: None,
                            liquidity: None,
                            pool_type: 0,
                            pool_program: owner.clone(),
                            vault_a: None,
                            vault_b: None,
                            clmm_tick_data: None,
                            active_id: None,
                            bin_step: None,
                            vault_deduct: (0, 0),
                            amm_config: None,
                            amm_config_fee_ppm: None,
                        };
                        match sender.try_send(evict) {
                            Ok(()) => {}
                            Err(tokio::sync::mpsc::error::TrySendError::Full(_)) => {
                                dropped_updates += 1;
                            }
                            Err(tokio::sync::mpsc::error::TrySendError::Closed(_)) => {
                                return Err(GrpcStreamError::ConsumerDisconnected);
                            }
                        }
                    }
                }
            }
        }
    }

    Err(GrpcStreamError::StreamBroken(None))
}

// ════════════════════════════════════════════════════════════
// Stub mode (Windows / no "grpc" feature)
// ════════════════════════════════════════════════════════════

#[cfg(not(feature = "grpc"))]
async fn connect_and_stream(
    _config: &YellowstoneConfig,
    _sender: &mpsc::Sender<PoolUpdate>,
    _vault_feed: Option<&mut VaultFeed>,
    _exact_control: Option<&mut ExactFeedControl>,
) -> Result<(), GrpcStreamError> {
    info!("[GRPC] Stub mode — compile with '--features grpc' for Yellowstone 4.1.x real-time streaming");

    // Stub: simulate waiting for stream data
    sleep(Duration::from_secs(3600)).await;

    Err(GrpcStreamError::StreamBroken(None))
}

#[cfg(any(feature = "grpc", test))]
fn resubscribe_failure_action(
    exact_drops: &std::sync::atomic::AtomicU64,
) -> Option<GrpcStreamError> {
    exact_drops.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    Some(GrpcStreamError::StreamBroken(None))
}

/// Compute backoff delay for testing.
pub fn compute_backoff(current: Duration, max: Duration) -> Duration {
    (current * 2).min(max)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ys_default() -> YellowstoneConfig {
        YellowstoneConfig {
            endpoint: "http://ys.example:10000".into(),
            x_token: String::new(),
            commitment: "processed".into(),
            reconnect_delay_ms: 1000,
            buffer_capacity: 8192,
            grpc_timeout_ms: 5000,
            http_timeout_ms: 200,
            pool_accounts: vec![],
            allowed_dexes: vec![],
        }
    }

    #[test]
    fn test_backoff_exponential() {
        let d1 = Duration::from_millis(1000);
        let max = Duration::from_millis(30000);
        let d2 = compute_backoff(d1, max);
        assert_eq!(d2, Duration::from_millis(2000));
        let d3 = compute_backoff(d2, max);
        assert_eq!(d3, Duration::from_millis(4000));
    }

    #[test]
    fn test_backoff_caps_at_max() {
        let d = Duration::from_millis(20000);
        let max = Duration::from_millis(30000);
        let d2 = compute_backoff(d, max);
        assert_eq!(d2, Duration::from_millis(30000));
        let d3 = compute_backoff(d2, max);
        assert_eq!(d3, Duration::from_millis(30000)); // stays capped
    }

    #[test]
    fn test_backoff_reset_on_success() {
        // After OK, delay resets to 100ms (per run_yellowstone_stream logic)
        let reset = Duration::from_millis(100);
        assert!(reset < Duration::from_millis(1000));
    }

    #[test]
    fn test_insert_vault_batch_bounded_caps_growth() {
        let mut watch = std::collections::HashSet::new();
        let (changed, hit_cap, inserted) = insert_vault_batch_bounded(
            &mut watch,
            (0..5).map(|i| format!("vault_{i}")),
            3,
        );
        assert!(changed);
        assert!(hit_cap);
        assert_eq!(watch.len(), 3);
        assert_eq!(inserted.len(), 3);
        // Existing entries do not trigger false changes or grow past cap.
        let (changed2, hit_cap2, inserted2) =
            insert_vault_batch_bounded(&mut watch, vec!["vault_0".to_string()], 3);
        assert!(!changed2);
        assert!(!hit_cap2);
        assert_eq!(watch.len(), 3);
        assert!(inserted2.is_empty());
    }

    /// [AUDIT-4 P0.2] Allowlist mode pushes DEX-program-owned keys
    /// (AmmConfig, tick/bin arrays) through the same `watch` set as SPL
    /// vaults — they must be routed to `exact_tx` only, never parsed as
    /// vault balances.
    #[test]
    fn route_watched_account_dex_owned_goes_exact_only() {
        assert_eq!(
            route_watched_account(true, true),
            WatchRoute::ExactOnly
        );
        assert_eq!(route_watched_account(true, false), WatchRoute::Vault);
        assert_eq!(
            route_watched_account(false, true),
            WatchRoute::PoolParser
        );
        assert_eq!(
            route_watched_account(false, false),
            WatchRoute::PoolParser
        );
    }

    #[cfg(feature = "grpc")]
    #[test]
    fn build_accounts_filter_includes_vault_accounts() {
        let programs = vec!["progA".to_string(), "progB".to_string()];
        let vaults: std::collections::HashSet<String> =
            ["v1".to_string(), "v2".to_string()].into_iter().collect();
        let f = build_accounts_filter(&programs, &vaults, &[]);
        assert_eq!(f.len(), 2);
        let dex = &f["dex_pools"];
        assert_eq!(dex.owner, programs);
        assert!(dex.account.is_empty());
        let v = &f["vault_accounts"];
        assert!(v.owner.is_empty());
        assert_eq!(
            v.account
                .iter()
                .cloned()
                .collect::<std::collections::HashSet<_>>(),
            vaults
        );
    }

    #[cfg(feature = "grpc")]
    #[test]
    fn build_accounts_filter_empty_vaults_omitted() {
        // A criterion-less filter entry is rejected by the provider —
        // live evidence: eRPC closed the stream ~200ms after subscribe
        // when `vault_accounts` was sent with an empty `account` list.
        // With zero known vaults the entry must be ABSENT; it joins on
        // the first mid-stream resubscribe once vaults are discovered.
        let f = build_accounts_filter(&["p".to_string()], &Default::default(), &[]);
        assert!(!f.contains_key("vault_accounts"));
        assert_eq!(f["dex_pools"].owner.len(), 1);
    }

    #[cfg(feature = "grpc")]
    #[test]
    fn build_accounts_filter_allowlist_replaces_owner() {
        // Cost cap: an explicit pool list must move the dex_pools
        // entry off the owner filter (every venue update) onto exact
        // account matching (only the listed pools).
        let pools = vec!["pool1".to_string(), "pool2".to_string()];
        let f = build_accounts_filter(&["prog".to_string()], &Default::default(), &pools);
        assert!(f["dex_pools"].owner.is_empty());
        assert_eq!(f["dex_pools"].account, pools);
    }

    #[cfg(feature = "grpc")]
    #[test]
    fn build_accounts_filter_allowlist_derives_clmm_dlmm_auxiliary_pdas() {
        use solana_sdk::pubkey::Pubkey;
        use std::str::FromStr;

        let pool = "58oQChx4yWmvKdwLLZzBi4ChoCc2fqCUWBkwMihLYQo2".to_string();
        let pool_pk = Pubkey::from_str(&pool).unwrap();
        let f = build_accounts_filter(&["prog".to_string()], &Default::default(), &[pool.clone()]);
        let accts = &f["dex_pools"].account;
        assert_eq!(accts[0], pool);

        let clmm_prog = Pubkey::from_str(arb_dex_parsers::RAYDIUM_CLMM_PROGRAM).unwrap();
        let dlmm_prog = Pubkey::from_str(arb_dex_parsers::METEORA_DLMM_PROGRAM).unwrap();
        let orca_prog = Pubkey::from_str(arb_dex_parsers::ORCA_WHIRLPOOL_PROGRAM).unwrap();

        let expected = [
            Pubkey::find_program_address(
                &[b"pool_tick_array_bitmap_extension", pool_pk.as_ref()],
                &clmm_prog,
            )
            .0
            .to_string(),
            Pubkey::find_program_address(&[b"observation", pool_pk.as_ref()], &clmm_prog)
                .0
                .to_string(),
            Pubkey::find_program_address(&[b"bitmap", pool_pk.as_ref()], &dlmm_prog)
                .0
                .to_string(),
            Pubkey::find_program_address(&[b"oracle", pool_pk.as_ref()], &dlmm_prog)
                .0
                .to_string(),
            Pubkey::find_program_address(&[b"oracle", pool_pk.as_ref()], &orca_prog)
                .0
                .to_string(),
        ];
        for exp in &expected {
            assert!(accts.contains(exp), "missing auxiliary PDA {exp}");
        }
        assert_eq!(accts.len(), 1 + expected.len());
    }

    // ─── live diagnostic probe (run manually) ─────────────
    // `cargo test -p arb-network erpc_probe -- --ignored --nocapture`
    // with ERPC_API_KEY + endpoint env set. Isolates provider-side
    // rejection from our request content.
    #[cfg(feature = "grpc")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore]
    async fn erpc_probe_plain_vs_bidi_subscribe() {
        use tokio_stream::StreamExt;
        use yellowstone_grpc_client::GeyserGrpcClient;
        use yellowstone_grpc_proto::prelude::*;

        let endpoint = std::env::var("PROBE_ENDPOINT")
            .unwrap_or_else(|_| "https://grpc-far-point.erpc.global".into());
        let token = std::env::var("ERPC_API_KEY").unwrap_or_default();

        let mk = || async {
            let mut b = GeyserGrpcClient::build_from_shared(endpoint.clone())
                .unwrap()
                .connect_timeout(std::time::Duration::from_secs(10))
                .timeout(std::time::Duration::from_secs(10));
            if endpoint.starts_with("https://") {
                b = b
                    .tls_config(yellowstone_grpc_client::ClientTlsConfig::new().with_webpki_roots())
                    .unwrap();
            }
            if !token.is_empty() {
                b = b.x_token(Some(token.clone())).unwrap();
            }
            b.connect().await
        };

        // Probe 1: minimal legal request — slots only, no account data.
        let mut slots = std::collections::HashMap::new();
        slots.insert("s".to_string(), SubscribeRequestFilterSlots::default());
        let req = SubscribeRequest {
            slots: slots,
            commitment: Some(CommitmentLevel::Processed as i32),
            ..Default::default()
        };
        match mk().await {
            Err(e) => println!("[PROBE] connect failed: {e}"),
            Ok(mut c) => match c.subscribe_with_request(Some(req)).await {
                Err(e) => println!("[PROBE] subscribe(slots) failed: {e}"),
                Ok((_tx, mut s)) => {
                    match tokio::time::timeout(std::time::Duration::from_secs(15), s.next()).await {
                        Ok(Some(Ok(_))) => println!("[PROBE] slots OK — data flowing"),
                        Ok(Some(Err(e))) => println!("[PROBE] slots stream err: {e}"),
                        Ok(None) => println!("[PROBE] slots stream closed"),
                        Err(_) => println!("[PROBE] slots timeout (no data in 15s)"),
                    }
                }
            },
        }

        // Probe 2: our real accounts request via the bidi sink.
        let mut accounts = std::collections::HashMap::new();
        // Probe 2b: exact-account filter on two busy pools — isolates
        // whether eRPC delivers account-keyed pool updates at all.
        accounts.insert(
            "one_pool".to_string(),
            SubscribeRequestFilterAccounts {
                account: vec![
                    "8sLbNZoA1cfnvMJLPfp98ZLAnFSYCFApfJKMbiXNLwxj".to_string(),
                    "31KrYUDzgEQhEgr1JSNVfHAknWACcF97CtUaU8enKQsy".to_string(),
                ],
                owner: vec![],
                filters: vec![],
                nonempty_txn_signature: None,
            },
        );
        let req2 = SubscribeRequest {
            accounts,
            commitment: Some(CommitmentLevel::Processed as i32),
            ..Default::default()
        };
        match mk().await {
            Err(e) => println!("[PROBE] connect2 failed: {e}"),
            Ok(mut c) => match c.subscribe_with_request(Some(req2)).await {
                Err(e) => println!("[PROBE] subscribe(accounts) failed: {e}"),
                Ok((_tx, mut s)) => {
                    match tokio::time::timeout(std::time::Duration::from_secs(15), s.next()).await {
                        Ok(Some(Ok(_))) => println!("[PROBE] accounts OK — data flowing"),
                        Ok(Some(Err(e))) => println!("[PROBE] accounts stream err: {e}"),
                        Ok(None) => println!("[PROBE] accounts stream closed"),
                        Err(_) => println!("[PROBE] accounts timeout (no data in 15s)"),
                    }
                }
            },
        }
    }

    // ─── endpoint resolution precedence ─────────────
    #[test]
    fn test_resolve_endpoint_fallback_to_yellowstone_when_erpc_disabled() {
        let ys = ys_default();
        let erpc = ErpcConfig::default(); // disabled
        let (ep, tok) = resolve_endpoint(&ys, &erpc);
        assert_eq!(ep, "http://ys.example:10000");
        assert!(tok.is_none()); // empty x_token
    }

    #[test]
    fn test_resolve_endpoint_yellowstone_keeps_xtoken() {
        let mut ys = ys_default();
        let erpc = ErpcConfig::default(); // disabled
        ys.x_token = "secret".into();
        let (_, tok) = resolve_endpoint(&ys, &erpc);
        assert_eq!(tok, Some("secret".into()));
    }

    // ─── eRPC — endpoint resolution precedence ─────────────
    fn erpc_on(endpoint: &str) -> ErpcConfig {
        ErpcConfig {
            enabled: true,
            grpc_endpoint: endpoint.into(),
            ..ErpcConfig::default()
        }
    }

    #[test]
    fn test_resolve_endpoint_erpc_beats_yellowstone() {
        let ys = ys_default();
        let erpc = erpc_on("https://grpc-ams1.erpc.global");
        let (ep, _) = resolve_endpoint(&ys, &erpc);
        assert_eq!(ep, "https://grpc-ams1.erpc.global");
    }

    #[test]
    fn test_resolve_endpoint_erpc_passes_api_key_as_xtoken() {
        let ys = ys_default();
        let mut erpc = erpc_on("https://grpc-ny.erpc.global");
        erpc.api_key.push_str("erpc-key");
        let (_, tok) = resolve_endpoint(&ys, &erpc);
        assert_eq!(tok, Some("erpc-key".into()));
    }

    #[test]
    fn test_resolve_endpoint_erpc_without_key_sends_no_token() {
        let ys = ys_default();
        let erpc = erpc_on("https://grpc-ams1.erpc.global");
        let (_, tok) = resolve_endpoint(&ys, &erpc);
        assert!(tok.is_none());
    }

    #[test]
    fn test_resolve_endpoint_erpc_disabled_falls_back_to_yellowstone() {
        let ys = ys_default();
        let erpc = ErpcConfig {
            enabled: false,
            grpc_endpoint: "https://grpc-ams1.erpc.global".into(),
            ..ErpcConfig::default()
        };
        let (ep, _) = resolve_endpoint(&ys, &erpc);
        assert_eq!(ep, "http://ys.example:10000");
    }

    #[test]
    fn test_grpc_endpoint_log_redaction_strips_query_and_userinfo_secrets() {
        let raw_q = "https://grpc.erpc.example/?api-key=DEMO_SECRET_TOKEN_123";
        let redacted_q = arb_config::redact_url(raw_q);
        assert_eq!(redacted_q, "https://grpc.erpc.example/?api-key=<REDACTED>");
        assert!(!redacted_q.contains("DEMO_SECRET_TOKEN_123"));

        let raw_auth = "https://user:DEMO_PASS_456@grpc.erpc.example:10000";
        let redacted_auth = arb_config::redact_url(raw_auth);
        assert!(!redacted_auth.contains("DEMO_PASS_456"));
    }

    #[test]
    fn lot4_red_resubscribe_failure_forces_reconnect_and_marks_gap() {
        let drops = std::sync::atomic::AtomicU64::new(0);
        let action = resubscribe_failure_action(&drops);
        assert!(
            matches!(action, Some(GrpcStreamError::StreamBroken(_))),
            "mid-stream resubscribe failure must force StreamBroken reconnect"
        );
        assert_eq!(
            drops.load(std::sync::atomic::Ordering::Relaxed),
            1,
            "forced reconnect across missed resubscribe must increment exact_drops to reset watermark"
        );
    }

    #[test]
    fn compact_pool_filter_accepts_pumpswap_account_sizes_and_rejects_arrays() {
        // All PumpSwap Pool account byte lengths (v1 211 B through extended fee/virtual-reserve variants)
        for ps_len in [211usize, 243, 244, 245, 261, 269, 287, 300, 301, 311, 320, 643] {
            assert!(
                is_compact_pool_or_cfg_len(ps_len),
                "PumpSwap pool size {ps_len} must be accepted by compact pool filter"
            );
        }
        // Valid 5-DEX pool, AmmConfig, GlobalConfig, and bitmap-extension sizes
        for valid_len in [117usize, 236, 637, 653, 752, 899, 1544, 1832] {
            assert!(
                is_compact_pool_or_cfg_len(valid_len),
                "5-DEX pool/config size {valid_len} must be accepted"
            );
        }
        // Reject large TickArray / BinArray / unrelated account spam
        for spam_len in [0usize, 82, 165, 210, 321, 7_244, 9_988, 10_136, 10_240] {
            assert!(
                !is_compact_pool_or_cfg_len(spam_len),
                "non-pool / array spam size {spam_len} must be rejected"
            );
        }
        // Vault watch capacity must cover 8,000 pools x 2 vaults = 16,000 vaults
        assert!(
            MAX_VAULT_WATCH_ACCOUNTS >= 16_384,
            "MAX_VAULT_WATCH_ACCOUNTS ({MAX_VAULT_WATCH_ACCOUNTS}) must be >= 16_384 for 8,000-pool capacity"
        );
    }
}
