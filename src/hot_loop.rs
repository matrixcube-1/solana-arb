//! Hot loop — extracted from `main` (#22).
//!
//! `main` owns process boot (config load, RT init, keypair, gRPC stream
//! spawn). Everything the per-tick loop needs is bundled
//! in [`HotLoopCtx`]; [`run`] is the byte-identical former `loop {}` body.

use anyhow::Result;
use arb_config::AppConfig;
use arb_graph::pipeline;
use arb_graph::snapshot::SnapshotService;
use arb_network::PoolUpdate;
#[cfg(feature = "solana")]
use solana_sdk::signature::Signer;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use tracing::{error, info, warn};

/// eRPC Edge credit budget enforcement tier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CreditGuardVerdict {
    Normal,
    SoftThrottle,
    HardStop,
}

/// Evaluate cumulative estimated eRPC Edge credits against `max_credits`
/// (`0` = unlimited). Trips `SoftThrottle` at 80% and `HardStop` at 100%.
pub(crate) fn evaluate_credit_guard(used_credits: u64, max_credits: u64) -> CreditGuardVerdict {
    if max_credits == 0 {
        return CreditGuardVerdict::Normal;
    }
    if used_credits >= max_credits {
        return CreditGuardVerdict::HardStop;
    }
    let soft_threshold = (max_credits.saturating_mul(4) / 5).max(1);
    if used_credits >= soft_threshold {
        CreditGuardVerdict::SoftThrottle
    } else {
        CreditGuardVerdict::Normal
    }
}

#[derive(Debug)]
enum DecimalsWorkerMsg {
    Resolved(Vec<arb_network::ResolvedMintInfo>),
    TransportErr(Vec<String>),
}

/// Minimum BlockRazor protocol tip (`100_000` lamports = `0.0001` SOL).
const BLOCKRAZOR_MIN_TIP_SOL: f64 = 0.000_100;
const BLOCKRAZOR_MIN_TIP_LAMPORTS: u64 = 100_000;
/// Minimum Jito Block Engine protocol tip (`1_000` lamports = `0.000001` SOL).
const JITO_PROTOCOL_MIN_TIP_SOL: f64 = 0.000_001;

/// Warmup bursts and steady-state cooldowns for background `getMultipleAccounts`
/// calls (`[DECIMALS]` and `[EXACT]`). Each `getMultipleAccounts` call carries a
/// flat ~420 eRPC Edge credit cost regardless of key count (1..=100), so pacing
/// combined steady-state calls to <= 24/h guarantees:
///   (3600/300 + 3600/300) * 24 * 420 = 241,920 est. credits/day (< 270k target).
const DECIMALS_WARMUP_BURST: u64 = 2;
const DECIMALS_WARMUP_INTERVAL_SECS: u64 = 10;
const DECIMALS_STEADY_INTERVAL_SECS: u64 = 900;

const EXACT_FETCH_WARMUP_BURST: u64 = 12;
const EXACT_FETCH_WARMUP_INTERVAL_SECS: u64 = 5;
const EXACT_FETCH_STEADY_INTERVAL_SECS: u64 = 180;
const EXACT_FETCH_URGENT_INTERVAL_SECS: u64 = 5;
const EXACT_FETCH_URGENT_MAX_PER_HOUR: u64 = 30;
const EXACT_FETCH_BATCH_SIZE: usize = 100;
const EXACT_FETCH_PACK_TARGET_KEYS: usize = 80;
const EXACT_FETCH_WARMUP_MAX_WAIT_SECS: u64 = 25;
const EXACT_PENDING_KEYS_CAP: usize = 600;

pub(crate) fn merge_priority_exact_keys(
    pending: &mut Vec<String>,
    hot_want: Vec<String>,
    cap: usize,
) {
    if cap == 0 {
        pending.clear();
        return;
    }
    let total = hot_want.len().saturating_add(pending.len()).min(cap);
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::with_capacity(total);
    let mut merged: Vec<String> = Vec::with_capacity(total);
    for k in hot_want.into_iter().chain(std::mem::take(pending)) {
        if merged.len() >= cap {
            break;
        }
        if seen.insert(k.clone()) {
            merged.push(k);
        }
    }
    *pending = merged;
}

fn should_dispatch_paced_rpc(
    elapsed: Duration,
    dispatches_done: u64,
    warmup_burst: u64,
    warmup_interval: Duration,
    steady_interval: Duration,
) -> bool {
    let min_interval = if dispatches_done < warmup_burst {
        warmup_interval
    } else {
        steady_interval
    };
    elapsed >= min_interval
}

fn should_dispatch_urgent_cold_start(
    elapsed: Duration,
    urgent_dispatches_in_window: u64,
    min_interval_secs: u64,
    max_per_hour: u64,
) -> bool {
    urgent_dispatches_in_window < max_per_hour && elapsed >= Duration::from_secs(min_interval_secs)
}

pub(crate) fn prune_exact_pending_keys(
    pending: &mut Vec<String>,
    store: &arb_quote_exact::store::AccountStore,
    inflight: &std::collections::HashSet<String>,
) {
    pending.retain(|k| {
        if inflight.contains(k) {
            return false;
        }
        match arb_quote_exact::pda::from_b58(k) {
            Some(pk) => !store.contains_or_absent(&pk),
            None => false,
        }
    });
}

fn should_dispatch_exact_paced(
    elapsed: Duration,
    pending_len: usize,
    dispatches_done: u64,
) -> bool {
    if pending_len == 0 {
        return false;
    }
    if dispatches_done < EXACT_FETCH_WARMUP_BURST {
        (pending_len >= EXACT_FETCH_PACK_TARGET_KEYS
            && elapsed >= Duration::from_secs(EXACT_FETCH_WARMUP_INTERVAL_SECS))
            || elapsed >= Duration::from_secs(EXACT_FETCH_WARMUP_MAX_WAIT_SECS)
    } else {
        elapsed >= Duration::from_secs(EXACT_FETCH_STEADY_INTERVAL_SECS)
    }
}

struct InflightKeysGuard {
    keys: Vec<String>,
    inflight: std::sync::Arc<std::sync::Mutex<std::collections::HashSet<String>>>,
    flag: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl Drop for InflightKeysGuard {
    fn drop(&mut self) {
        if let Ok(mut set) = self.inflight.lock() {
            for k in &self.keys {
                set.remove(k);
            }
        }
        self.flag.store(false, std::sync::atomic::Ordering::Release);
    }
}

#[allow(clippy::too_many_arguments)]
fn spawn_exact_fetch_batch(
    batch: Vec<String>,
    followup_pools: Vec<(arb_quote_exact::store::Venue, arb_quote_exact::pda::Pubkey)>,
    exact_radius: i32,
    store: std::sync::Arc<std::sync::RwLock<arb_quote_exact::store::AccountStore>>,
    flag: std::sync::Arc<std::sync::atomic::AtomicBool>,
    inflight_keys: std::sync::Arc<std::sync::Mutex<std::collections::HashSet<String>>>,
    client: reqwest::Client,
    backoff_until: std::sync::Arc<std::sync::atomic::AtomicU64>,
    fail_streak: std::sync::Arc<std::sync::atomic::AtomicU32>,
    fee_tx: mpsc::Sender<(String, u32)>,
    url: String,
) {
    if let Ok(mut set) = inflight_keys.lock() {
        for k in &batch {
            set.insert(k.clone());
        }
    }
    tokio::spawn(async move {
        let mut _guard = InflightKeysGuard {
            keys: batch.clone(),
            inflight: inflight_keys.clone(),
            flag,
        };
        let ingest_accts = |slot: u64, accts: Vec<(String, Option<Vec<u8>>)>| {
            if let Ok(mut st) = store.write() {
                for (k, d) in accts {
                    let Some(key) = arb_quote_exact::pda::from_b58(&k) else { continue };
                    match d {
                        Some(d) => {
                            if let Some(ppm) =
                                arb_dex_parsers::parse_amm_config_fee_ppm(
                                    arb_dex_parsers::RAYDIUM_CPMM_PROGRAM,
                                    &d,
                                )
                                .or_else(|| {
                                    arb_dex_parsers::parse_amm_config_fee_ppm(
                                        arb_dex_parsers::RAYDIUM_CLMM_PROGRAM,
                                        &d,
                                    )
                                })
                            {
                                let _ = fee_tx.try_send((k, ppm));
                            }
                            st.upsert_from_rpc(key, slot, &d);
                        }
                        None => st.mark_absent(key),
                    }
                }
            }
        };
        match arb_network::fetch_accounts_with_nulls(&client, &url, &batch).await {
            Some((slot, accts)) => {
                fail_streak.store(0, std::sync::atomic::Ordering::Relaxed);
                ingest_accts(slot, accts);
                // 2-stage chained cold-start hydration: immediately fetch newly derived
                // AmmConfig / vault / tick-array dependencies on the same warm HTTP/2 socket
                // (~25 ms) instead of waiting 5–25 s for the next paced dispatch.
                if !followup_pools.is_empty() {
                    let mut round2: Vec<String> = Vec::new();
                    let mut seen_r2 = std::collections::HashSet::new();
                    if let Ok(mut st) = store.write() {
                        for &(v, pk) in &followup_pools {
                            for dep in st.wanted_keys_with_bitmap_depth(
                                v,
                                &pk,
                                if v == arb_quote_exact::store::Venue::MeteoraDlmm {
                                    exact_radius.max(6)
                                } else {
                                    exact_radius
                                },
                                if v == arb_quote_exact::store::Venue::MeteoraDlmm {
                                    arb_quote_exact::MAX_TX_ARRAYS + 5
                                } else {
                                    arb_quote_exact::MAX_TX_ARRAYS
                                },
                            ) {
                                if round2.len() >= EXACT_FETCH_BATCH_SIZE {
                                    break;
                                }
                                let s = arb_quote_exact::pda::b58(&dep);
                                if seen_r2.insert(s.clone()) {
                                    round2.push(s);
                                }
                            }
                            if round2.len() >= EXACT_FETCH_BATCH_SIZE {
                                break;
                            }
                        }
                    }
                    if let Ok(mut set) = inflight_keys.lock() {
                        round2.retain(|k| set.insert(k.clone()));
                    }
                    if !round2.is_empty() {
                        _guard.keys.extend(round2.iter().cloned());
                        info!(
                            "[EXACT] chained cold-start round-2 follow-up ({} dep keys)",
                            round2.len()
                        );
                        if let Some((slot2, accts2)) =
                            arb_network::fetch_accounts_with_nulls(&client, &url, &round2).await
                        {
                            ingest_accts(slot2, accts2);
                        }
                    }
                }
            }
            None => {
                let streak = fail_streak.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let wait_ms = (2000u64 << streak.min(4)).min(30_000);
                backoff_until.store(
                    epoch_ms_now().saturating_add(wait_ms),
                    std::sync::atomic::Ordering::Relaxed,
                );
                warn!(
                    "[EXACT] getMultipleAccounts failed ({} keys) — backing off {}ms",
                    batch.len(),
                    wait_ms
                );
            }
        }
    });
}

/// Returns `Some((wire_size, static_accts))` when the already-loaded ALT table slice
/// fits the V0 transaction under `max_tx_size` and `max_accounts_per_tx` without
/// needing an on-chain extension.
#[cfg(feature = "solana")]
pub(crate) fn existing_alt_fits_v0(
    payer: &solana_sdk::pubkey::Pubkey,
    ixs: &[solana_sdk::instruction::Instruction],
    existing_alts: &[solana_sdk::address_lookup_table::AddressLookupTableAccount],
    max_tx_size: usize,
    max_accounts_per_tx: usize,
) -> Option<(usize, usize)> {
    let msg = solana_sdk::message::v0::Message::try_compile(
        payer,
        ixs,
        existing_alts,
        solana_sdk::hash::Hash::default(),
    )
    .ok()?;
    let wire_size = arb_executor::exact_v0_message_size(&msg);
    let static_accts = msg.account_keys.len();
    if wire_size <= max_tx_size && (max_accounts_per_tx == 0 || static_accts <= max_accounts_per_tx) {
        Some((wire_size, static_accts))
    } else {
        None
    }
}

/// Exact pre-trade native SOL solvency requirement matching on-chain V0 instruction sequence:
/// 1. Peak intra-TX debit BEFORE `CloseWsolAta`: `tx_fee + (new_atas + inline_close_wsol) * ata_rent`
/// 2. Post-TX floor AFTER `CloseWsolAta` + `Tip`: `min_hub + new_atas * ata_rent + tx_fee`
///    (when `inline_close_wsol_ata == true`, `CloseWsolAta` unwraps `gross >= tx_fee + tip + min_profit`
///    into `payer` native SOL BEFORE the `SystemTransfer(tip)` instruction executes, and on revert
///    both `CreateIdempotent` and `Tip` roll back!).
pub(crate) fn compute_required_liquid_lamports(
    min_hub_lamports: u64,
    new_atas_needed: usize,
    inline_close_wsol_ata: bool,
    ata_rent_lamports: u64,
    tx_fee_lamports: u64,
    dynamic_tip_lamports: u64,
) -> u64 {
    let peak_intra_tx = tx_fee_lamports.saturating_add(
        ((new_atas_needed + usize::from(inline_close_wsol_ata)) as u64)
            .saturating_mul(ata_rent_lamports),
    );
    let post_tx_floor = min_hub_lamports
        .saturating_add((new_atas_needed as u64).saturating_mul(ata_rent_lamports))
        .saturating_add(tx_fee_lamports)
        .saturating_add(if inline_close_wsol_ata {
            0
        } else {
            dynamic_tip_lamports
        });
    peak_intra_tx.max(post_tx_floor)
}

/// Pure settlement classification for landed transactions so transient
/// `Processed` -> `getTransaction(confirmed)` indexing lag never orphans
/// winning arbitrage PnL or skips wSOL unwrap.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum SettlementAction {
    RequeueForMeta,
    FinalizeRealized(f64),
    FinalizeRevertFallbackFee(f64),
    FinalizeExpiredUnknown,
}

#[cfg_attr(not(any(feature = "solana", test)), allow(dead_code))]
pub(crate) fn classify_settlement_attempt(
    failed: bool,
    expired: bool,
    has_payer: bool,
    realized: Result<f64, &str>,
    base_tx_fee_sol: f64,
) -> SettlementAction {
    match realized {
        Ok(delta) => SettlementAction::FinalizeRealized(delta),
        Err(_) if failed => SettlementAction::FinalizeRevertFallbackFee(-base_tx_fee_sol),
        Err(_) if has_payer && !expired => SettlementAction::RequeueForMeta,
        Err(_) => SettlementAction::FinalizeExpiredUnknown,
    }
}

#[inline]
fn epoch_ms_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// [AUDIT-4 P0.4] Outcome of a cycle's dispatch attempt — drives
/// whether its pools may be claimed and whether it counts as executed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DispatchOutcome {
    /// Dry-run branch completed its pipeline.
    DryRunCompleted,
    /// A relay send succeeded (incl. ambiguous BlockRazor outcome, which
    /// may have landed — treated as submitted to prevent double-send).
    SubmittedOk,
    /// A relay send was actually attempted and errored. Ambiguous — the
    /// TX may exist on the wire — so pools stay claimed to prevent a
    /// double execution, but nothing provably executed.
    SubmitErrAfterDispatch,
    /// Nothing reached any relay beyond a provable BlockRazor rejection
    /// (fallback sim failed / no fallback TX compiled) — no claim, no
    /// count; the runner-up gets its shot. These paths `continue` before
    /// the outcome is computed, so the variant is only built in tests.
    #[allow(dead_code)]
    NotDispatched,
}

/// [AUDIT-4 P0.4] What the loop may record for a dispatch outcome.
/// `claim_pools` = `gate_passed_this_tick += 1` + `claimed_pools.insert`
/// + `pool_tracker.mark_many_used`. `count_executed` = `total_executed`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DispatchAccounting {
    claim_pools: bool,
    count_executed: bool,
}

fn dispatch_accounting(o: DispatchOutcome) -> DispatchAccounting {
    match o {
        DispatchOutcome::DryRunCompleted | DispatchOutcome::SubmittedOk => DispatchAccounting {
            claim_pools: true,
            count_executed: true,
        },
        DispatchOutcome::SubmitErrAfterDispatch => DispatchAccounting {
            claim_pools: true,
            count_executed: false,
        },
        DispatchOutcome::NotDispatched => DispatchAccounting {
            claim_pools: false,
            count_executed: false,
        },
    }
}

/// [AUDIT-4 P2.1] Derive ALT candidates from the actually compiled
/// instructions: the order-stable union of all account metas that are
/// neither signers nor used as any instruction's program id. Invoked
/// program ids cannot be loaded from ALTs (they must stay static keys in
/// the message); every other non-signer meta — AmmConfig, observation
/// state, oracle, tick/bin arrays, mints, token programs passed as
/// accounts, the new ATA accounts — is a valid candidate.
#[cfg(feature = "solana")]
fn alt_candidates_from_ixs(
    ixs: &[solana_sdk::instruction::Instruction],
    excluded: &std::collections::HashSet<solana_sdk::pubkey::Pubkey>,
) -> Vec<solana_sdk::pubkey::Pubkey> {
    use solana_sdk::pubkey::Pubkey;
    use std::collections::HashSet;
    let program_ids: HashSet<Pubkey> = ixs.iter().map(|ix| ix.program_id).collect();
    // Signers (e.g., `payer` also passed readonly as `owner` in CreateIdempotent ATA)
    // must always remain static keys, never consuming ALT slots.
    let signers: HashSet<Pubkey> = ixs
        .iter()
        .flat_map(|ix| ix.accounts.iter().filter(|m| m.is_signer).map(|m| m.pubkey))
        .collect();
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for ix in ixs {
        for meta in &ix.accounts {
            if meta.is_signer
                || signers.contains(&meta.pubkey)
                || program_ids.contains(&meta.pubkey)
                || excluded.contains(&meta.pubkey)
            {
                continue;
            }
            if seen.insert(meta.pubkey) {
                out.push(meta.pubkey);
            }
        }
    }
    out
}

/// Boot-time resources consumed by the per-tick hot loop.
pub struct HotLoopCtx {
    pub config: AppConfig,
    pub kp_path: String,
    pub ys_rx: mpsc::Receiver<PoolUpdate>,
    pub snapshot_svc: SnapshotService,
    pub risk: arb_gate::RiskManager,
    pub amm_gate: arb_gate::PreTradeChecker,
    pub http_client: reqwest::Client,
    pub tip_floor: arb_network::TipFloor,
    /// BlockRazor submission backend (`None` when `[blockrazor]` disabled
    /// or the config failed validation at boot).
    pub blockrazor: Option<arb_network::BlockrazorClient>,
    /// Tip accounts fetched from `/getTipAccounts` at boot (and retried in
    /// the background if boot failed). Empty => Jito tip list applies.
    pub blockrazor_tip_accounts: std::sync::Arc<std::sync::RwLock<Vec<String>>>,
    pub last_grpc_event_ms: std::sync::Arc<std::sync::atomic::AtomicI64>,
    /// Vault addresses discovered by the snapshot — forwarded to the
    /// Geyser stream's dynamic resubscribe (replaces the RPC poller).
    pub new_vaults_tx: Option<mpsc::Sender<Vec<String>>>,
    /// SPL vault balances pushed by the Geyser vault subscription —
    /// `(pubkey, raw account data)` → `apply_vault_account`.
    pub vault_data_rx: Option<mpsc::Receiver<(String, Vec<u8>)>>,
    pub flash_router: arb_executor::FlashloanRouter,
    pub kamino_static: Option<std::sync::Arc<arb_executor::KaminoFlashAccounts>>,
    #[cfg(feature = "solana")]
    pub alt_manager: std::sync::Arc<tokio::sync::RwLock<arb_executor::AltManager>>,
    #[cfg(feature = "solana")]
    pub rpc_client_arc: std::sync::Arc<solana_client::nonblocking::rpc_client::RpcClient>,
    #[cfg(feature = "solana")]
    pub keypair_arc: Option<std::sync::Arc<solana_sdk::signer::keypair::Keypair>>,
    /// [FIX-2] Raw-account store for bit-exact quotes (`None` =
    /// `execution.exact_quotes = false`). Fed live by the Geyser side
    /// channel (main.rs) and on demand by the per-tick fetch below.
    pub exact_store: Option<std::sync::Arc<std::sync::RwLock<arb_quote_exact::store::AccountStore>>>,
}

/// Per-tick arbitrage loop: drain updates → snapshot → graph → tropical
/// scan → MILP selection → gate check → execute/dry-run → record. Runs
/// until the kill-switch file appears (`break`) or a fatal error
/// propagates via `?`.
#[cfg_attr(not(feature = "solana"), allow(unused_variables))]
pub async fn run(ctx: &mut HotLoopCtx) -> Result<()> {
    let HotLoopCtx {
        ref config,
        ref kp_path,
        ref http_client,
        ref tip_floor,
        ref blockrazor,
        ref blockrazor_tip_accounts,
        ref last_grpc_event_ms,
        ref new_vaults_tx,
        ref mut vault_data_rx,
        ref kamino_static,
        ref amm_gate,
        ref mut snapshot_svc,
        ref mut risk,
        ref mut ys_rx,
        ref mut flash_router,
        ref exact_store,
        ..
    } = *ctx;
    #[cfg(feature = "solana")]
    let alt_manager = &ctx.alt_manager;
    #[cfg(feature = "solana")]
    let rpc_client_arc = &ctx.rpc_client_arc;
    #[cfg(feature = "solana")]
    let keypair_arc = &ctx.keypair_arc;
    let interval = std::time::Duration::from_millis(config.scanner.poll_interval_ms);
    // Tip floor refresh: the boot-time fetch goes stale within minutes
    // during fee-market swings. A background task re-fetches every 60 s
    // into a shared cell — doing the HTTP fetch inline would stall this
    // tick for the full request timeout. Failure keeps the last floor
    // (a stale floor is better than no floor).
    let tip_floor_shared = std::sync::Arc::new(std::sync::Mutex::new(tip_floor.clone()));
    {
        let floor_cell = tip_floor_shared.clone();
        let client = http_client.clone();
        tokio::spawn(async move {
            let mut iv = tokio::time::interval(std::time::Duration::from_secs(60));
            iv.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                iv.tick().await;
                match arb_network::fetch_tip_floor(&client).await {
                    Ok(f) => {
                        if let Ok(mut g) = floor_cell.lock() {
                            *g = f;
                        }
                    }
                    Err(e) => warn!(
                        "[TIP] refresh failed (keeping last floor): {}",
                        redact_rpc_str(&e.to_string())
                    ),
                }
            }
        });
    }
    let mut tick_count = 0u64;
    // [FIX-2] one on-demand exact-state fetch in flight at a time, plus
    // exponential backoff across transport/429/401 failures so cold-start
    // `getMultipleAccounts` never hammers Edge 5x/sec.
    let exact_fetch_inflight = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let exact_inflight_keys: std::sync::Arc<
        std::sync::Mutex<std::collections::HashSet<String>>,
    > = std::sync::Arc::new(std::sync::Mutex::new(std::collections::HashSet::with_capacity(
        128,
    )));
    let exact_fetch_backoff_until_ms = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let exact_fetch_fail_streak = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
    let credit_guard_hard_flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let mut credit_soft_throttled = false;
    let mut credit_soft_warned = false;
    let mut credit_hard_warned = false;
    // Vault addresses that failed to reach the Geyser resubscribe
    // channel (full during a stream outage) — retried every tick so an
    // announced-once vault is never lost.
    let mut deferred_vaults: Vec<String> = Vec::new();
    let mut deferred_vaults_warned = false;
    // Geyser vault-feed observability: applied vs unparsed account
    // payloads, logged every 512 successful applies.
    let mut vault_updates_applied: u64 = 0;
    let mut vault_updates_unparsed: u64 = 0;
    let mut vault_log_next: u64 = 512;
    let mut total_candidates = 0u64;
    let mut total_executed = 0u64;
    let mut last_bundle_sent_ms: i64 = 0; // F5 FIX: rate limit tracking (dry_run)
    let mut last_br_sent_ms: i64 = 0;
    let mut last_jito_sent_ms: i64 = 0;

    // [AUDIT-FIX E] Submitted-but-unsettled signatures. PnL is credited
    // ONLY after the tx lands and its on-chain balance delta is read
    // back — never on submission acceptance alone.
    #[cfg(feature = "solana")]
    let mut pending_txs: Vec<arb_executor::confirmation::real::PendingTx> = Vec::new();
    #[cfg(feature = "solana")]
    let mut pending_journal: std::collections::HashMap<
        String,
        crate::capture_journal::CaptureJournalEntry,
    > = std::collections::HashMap::new();
    #[cfg(feature = "solana")]
    let journal_lock = std::sync::Arc::new(std::sync::Mutex::new(()));

    // [F6 REVERT-GATE] Rolling window of the last 20 LANDED outcomes
    // (true = reverted). `config.risk.max_revert_rate_pct` halts new
    // submissions once ≥10 samples exist and the rate is exceeded —
    // a bleed costs real lamports on every landed revert.
    #[allow(unused_mut)]
    let mut revert_window: std::collections::VecDeque<bool> =
        std::collections::VecDeque::with_capacity(21);

    // [H8 FIX] Cross-tick pool-overlap dedup — the machinery existed
    // (cycle_dedup.rs, filter_non_overlapping_cycles) but was never
    // called outside tests: with max_simultaneous_cycles > 1, two
    // selected cycles could share a pool, submit together, and the
    // second reverts on reserves the first already consumed — paying
    // base fee + tip for a guaranteed failure.
    //   pool_tracker  : pools used by recently-submitted in-flight cycles (2 s)
    //   claimed_pools : pools reserved this tick (per-iteration reset)
    let mut pool_tracker = arb_graph::RecentPoolTracker::new(2, 512);
    let mut tip_rotation_cursor: usize = 0;

    // [JX/M4 KILL_SWITCH 2026-04-26] Operator-controlled graceful shutdown.
    // Touch `/opt/solana-arb/stop.txt` (or whatever path is configured) to
    // stop the main loop at the next tick boundary. The bot exits cleanly:
    // it stops emitting new TX, lets in-flight cycles complete, drops Jito
    // bundles, releases the QUIC sockets, and leaves CPU 1 free. Designed
    // for production fire drills (PnL goes negative, oracle stale, etc.).
    let kill_switch_path = std::path::PathBuf::from(&config.execution.kill_switch_path);
    if !config.execution.kill_switch_path.is_empty() && kill_switch_path.exists() {
        info!(
            "[KILL_SWITCH] {} already present before hot-loop start — exiting cleanly",
            kill_switch_path.display()
        );
        snapshot_svc.flush_decimals_store();
        save_risk_state(risk, &config.risk.state_path);
        return Ok(());
    }

    // [`SYN-M11`] Graceful SIGINT / Ctrl+C (and SIGTERM on Unix) listener so
    // `pkill` / Ctrl+C exits the loop cleanly and drains in-flight `pending_txs`.
    let (shutdown_tx, mut shutdown_rx) = tokio::sync::watch::channel(false);
    {
        let tx = shutdown_tx.clone();
        tokio::spawn(async move {
            #[cfg(unix)]
            {
                let mut sigterm =
                    tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
                        .ok();
                tokio::select! {
                    _ = tokio::signal::ctrl_c() => {
                        info!("[SHUTDOWN] SIGINT / Ctrl+C received — initiating graceful drain");
                    }
                    _ = async {
                        match sigterm.as_mut() {
                            Some(s) => { s.recv().await; }
                            None => std::future::pending::<()>().await,
                        }
                    } => {
                        info!("[SHUTDOWN] SIGTERM received — initiating graceful drain");
                    }
                }
            }
            #[cfg(not(unix))]
            {
                if tokio::signal::ctrl_c().await.is_ok() {
                    info!("[SHUTDOWN] Ctrl+C received — initiating graceful drain");
                }
            }
            let _ = tx.send(true);
        });
    }

    // [`SYN-H04`] Background async blockhash (every 15 s, live only) and optional
    // slot-leader schedule cache. Skipping background `getLatestBlockhash` in
    // `dry_run = true` and keeping `poll_slot_leaders = false` by default prevents
    // ~85k credits/hour of idle Edge JSON-RPC burn during shadow monitoring.
    #[cfg(feature = "solana")]
    let blockhash_cache: std::sync::Arc<
        std::sync::RwLock<Option<(solana_sdk::hash::Hash, Instant)>>,
    > = std::sync::Arc::new(std::sync::RwLock::new(None));
    // On-chain `SysvarClock.unix_timestamp - host_unix_ts` offset (in seconds) so
    // Meteora DLMM time-dependent `VariableParameters` decay (`Item 5`) matches the
    // Solana cluster clock instead of drifting 1–3 s ahead on host UTC wall-clock.
    let clock_skew_secs = std::sync::Arc::new(std::sync::atomic::AtomicI64::new(0));
    #[cfg(feature = "solana")]
    if !config.execution.dry_run || config.execution.simulate_in_dry_run {
        if let Ok(onchain_ts) =
            fetch_sysvar_clock_unix_ts_http2(http_client, &config.effective_rpc_url()).await
        {
            let host_ts = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(onchain_ts);
            let skew = onchain_ts.saturating_sub(host_ts);
            clock_skew_secs.store(skew, std::sync::atomic::Ordering::Relaxed);
            info!(
                "[CLOCK] Boot-synced Solana SysvarClock: onchain_ts={} host_ts={} skew={}s",
                onchain_ts, host_ts, skew
            );
        }
    }
    let latest_svc_slot = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let leader_cache: std::sync::Arc<std::sync::RwLock<Option<(u64, Vec<String>)>>> =
        std::sync::Arc::new(std::sync::RwLock::new(None));
    let jito_validators: std::sync::Arc<std::sync::RwLock<std::collections::HashSet<String>>> =
        std::sync::Arc::new(std::sync::RwLock::new(std::collections::HashSet::new()));
    #[cfg(feature = "solana")]
    if !config.execution.dry_run && config.execution.jito_bundle_enabled {
        match fetch_jito_validators_http2(http_client).await {
            Ok(set) => {
                info!(
                    "[JITO] Hydrated {} active Jito validators from Kobe API",
                    set.len()
                );
                if let Ok(mut g) = jito_validators.write() {
                    *g = set;
                }
            }
            Err(e) => warn!(
                "[JITO] Initial Kobe validator list fetch failed (will retry in background): {}",
                redact_rpc_str(&e)
            ),
        }
    }
    #[cfg(feature = "solana")]
    if !config.execution.dry_run || config.erpc.poll_slot_leaders {
        let bh_cell = std::sync::Arc::clone(&blockhash_cache);
        let skew_cell = std::sync::Arc::clone(&clock_skew_secs);
        let ldr_cell = std::sync::Arc::clone(&leader_cache);
        let jito_vals_cell = std::sync::Arc::clone(&jito_validators);
        let slot_bg = std::sync::Arc::clone(&latest_svc_slot);
        let rpc_bg = std::sync::Arc::clone(rpc_client_arc);
        let http_bg = http_client.clone();
        let rpc_url_bg = config.effective_rpc_url();
        let guard_bg = std::sync::Arc::clone(&credit_guard_hard_flag);
        let fetch_bh = !config.execution.dry_run;
        let fetch_leaders =
            config.erpc.poll_slot_leaders || (!config.execution.dry_run && config.execution.jito_bundle_enabled);
        let fetch_jito_vals = !config.execution.dry_run && config.execution.jito_bundle_enabled;
        let mut shutdown_bg = shutdown_rx.clone();
        tokio::spawn(async move {
            let mut iv = tokio::time::interval(Duration::from_secs(15));
            iv.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            let mut leader_ticks: u64 = 0;
            loop {
                tokio::select! {
                    _ = shutdown_bg.changed() => {
                        if *shutdown_bg.borrow() {
                            break;
                        }
                    }
                    _ = iv.tick() => {
                        if guard_bg.load(std::sync::atomic::Ordering::Relaxed) {
                            continue;
                        }
                        if fetch_bh {
                            match fetch_blockhash_http2(&http_bg, &rpc_url_bg).await {
                                Ok(h) => {
                                    if let Ok(mut g) = bh_cell.write() {
                                        *g = Some((h, Instant::now()));
                                    }
                                }
                                Err(e) => {
                                    tracing::debug!(
                                        "[BLOCKHASH] background HTTP/2 refresh failed: {}",
                                        redact_rpc_str(&e)
                                    );
                                }
                            }
                            if let Ok(onchain_ts) =
                                fetch_sysvar_clock_unix_ts_http2(&http_bg, &rpc_url_bg).await
                            {
                                let host_ts = std::time::SystemTime::now()
                                    .duration_since(std::time::UNIX_EPOCH)
                                    .map(|d| d.as_secs() as i64)
                                    .unwrap_or(onchain_ts);
                                skew_cell.store(
                                    onchain_ts.saturating_sub(host_ts),
                                    std::sync::atomic::Ordering::Relaxed,
                                );
                            }
                        }
                        if fetch_leaders {
                            leader_ticks = leader_ticks.saturating_add(1);
                            let mut cur_slot = slot_bg.load(std::sync::atomic::Ordering::Relaxed);
                            if cur_slot == 0 {
                                arb_metrics::count_rpc(arb_metrics::RpcMethod::Other);
                                if let Ok(s) = rpc_bg.get_slot().await {
                                    cur_slot = s;
                                }
                            }
                            if cur_slot > 0 {
                                let need_refresh = lookup_cached_slot_leader(&ldr_cell, cur_slot + 16) == "?"
                                    || lookup_cached_slot_leader(&ldr_cell, cur_slot) == "?";
                                if need_refresh {
                                    arb_metrics::count_rpc(arb_metrics::RpcMethod::Other);
                                    if let Ok(leaders) = rpc_bg.get_slot_leaders(cur_slot, 64).await {
                                        let mapped: Vec<String> =
                                            leaders.into_iter().map(|p| p.to_string()).collect();
                                        if let Ok(mut g) = ldr_cell.write() {
                                            *g = Some((cur_slot, mapped));
                                        }
                                    }
                                }
                            }
                        }
                        if fetch_jito_vals
                            && (leader_ticks % 20 == 0
                                || jito_vals_cell.read().map(|s| s.is_empty()).unwrap_or(false))
                        {
                            if let Ok(set) = fetch_jito_validators_http2(&http_bg).await {
                                if let Ok(mut g) = jito_vals_cell.write() {
                                    *g = set;
                                }
                            }
                        }
                    }
                }
            }
        });
    }

    // [`SYN-H02`] Runtime mint classification caches for Direct-CPI Token-2022 /
    // transfer-fee fail-closed gating. Classic 82-byte `Tokenkeg` SPL mints are
    // cached positive; Token-2022 or extension mints are cached rejected.
    #[cfg_attr(not(feature = "solana"), allow(unused_mut, unused_variables))]
    let mut verified_classic_spl_mints: std::collections::HashSet<String> =
        arb_config::tokens::all_tokens()
            .into_iter()
            .filter(|t| !is_known_token2022_or_transfer_fee_mint(t.mint))
            .map(|t| t.mint.to_string())
            .collect();
    let mut rejected_token2022_mints: std::collections::HashSet<String> =
        std::collections::HashSet::new();
    let mut queued_mint_verify: std::collections::HashSet<String> =
        std::collections::HashSet::new();
    // Batch-verify all persisted mints in `decimals_store.tsv` ONCE at boot over HTTP/2
    // so the hot loop NEVER stalls 50–108 ms on per-mint `rpc_client_arc.get_account`.
    #[cfg(feature = "solana")]
    if !config.execution.dry_run && !config.execution.decimals_store_path.is_empty() {
        if let Ok(raw_tsv) = std::fs::read_to_string(&config.execution.decimals_store_path) {
            let mut boot_mints: Vec<String> = Vec::new();
            let mut seen_boot = std::collections::HashSet::new();
            for line in raw_tsv.lines() {
                let mut parts = line.split_whitespace();
                if parts.next() == Some("R") {
                    if let Some(m) = parts.next() {
                        if !verified_classic_spl_mints.contains(m)
                            && !is_known_token2022_or_transfer_fee_mint(m)
                            && seen_boot.insert(m.to_string())
                        {
                            boot_mints.push(m.to_string());
                        }
                    }
                }
            }
            if !boot_mints.is_empty() {
                let rpc_url_boot = config.effective_rpc_url();
                let mut ok_cnt = 0usize;
                let mut t22_cnt = 0usize;
                for chunk in boot_mints.chunks(arb_network::MINTS_PER_RPC_BATCH) {
                    if let Some(infos) =
                        arb_network::try_fetch_mint_info(http_client, &rpc_url_boot, chunk).await
                    {
                        for info in infos {
                            match info.is_classic_spl_82b {
                                Some(true) => {
                                    verified_classic_spl_mints.insert(info.mint);
                                    ok_cnt += 1;
                                }
                                Some(false) => {
                                    rejected_token2022_mints.insert(info.mint);
                                    t22_cnt += 1;
                                }
                                None => {}
                            }
                        }
                    }
                }
                info!(
                    "[TOKEN-2022] boot pre-verified {} classic SPL / {} non-classic mints from {}",
                    ok_cnt, t22_cnt, config.execution.decimals_store_path
                );
            }
        }
    }

    // Side-channel carrying cold-start `AmmConfig` fee rates (including CPMM
    // `creator_fee_rate`) discovered by `exact_fetch` back to `SnapshotService`.
    let (amm_cfg_fee_tx, mut amm_cfg_fee_rx) = mpsc::channel::<(String, u32)>(64);

    // [AUDIT] Decimals oracle worker: `apply_update` queues mints whose
    // decimals are unknown (non-registry); this background task batches
    // `getMultipleAccounts` RPC calls off the hot path and the results
    // are applied to the snapshot on the next tick — reserves then
    // switch from raw base units to human units, and mint owner/length
    // pre-populates the classic-SPL vs Token-2022 caches asynchronously.
    let (dec_req_tx, mut dec_req_rx) = mpsc::channel::<Vec<String>>(8);
    let (dec_res_tx, mut dec_res_rx) = mpsc::channel::<DecimalsWorkerMsg>(8);
    {
        let client = http_client.clone();
        let rpc_url = config.effective_rpc_url();
        tokio::spawn(async move {
            let mut backoff_ms: u64 = 2000;
            while let Some(mints) = dec_req_rx.recv().await {
                for chunk in mints.chunks(arb_network::MINTS_PER_RPC_BATCH) {
                    match arb_network::try_fetch_mint_info(&client, &rpc_url, chunk).await {
                        Some(res) => {
                            backoff_ms = 2000;
                            if dec_res_tx.send(DecimalsWorkerMsg::Resolved(res)).await.is_err() {
                                return;
                            }
                            tokio::time::sleep(Duration::from_millis(200)).await;
                        }
                        None => {
                            warn!(
                                "[DECIMALS] getMultipleAccounts transport/RPC error ({} mints) — backing off {}ms",
                                chunk.len(),
                                backoff_ms
                            );
                            if dec_res_tx
                                .send(DecimalsWorkerMsg::TransportErr(chunk.to_vec()))
                                .await
                                .is_err()
                            {
                                return;
                            }
                            tokio::time::sleep(Duration::from_millis(backoff_ms)).await;
                            backoff_ms = (backoff_ms * 2).min(30_000);
                        }
                    }
                }
            }
        });
    }

    // [AUDIT B5] Vault-balance poller (LEGACY fallback): DLMM/pumpswap
    // pools keep reserves in SPL vault accounts the pool-owner gRPC
    // filter can't see. The dynamic Geyser vault subscription now pushes
    // these balances for free; this poller only runs when
    // `erpc.vault_rpc_poller = true` (provider without mid-stream request
    // update support). It burned ~50k getMultipleAccounts calls/h —
    // keep it off unless the subscription path is unavailable.
    let (vault_req_tx, mut vault_req_rx) = mpsc::channel::<Vec<String>>(8);
    let (vault_res_tx, mut vault_res_rx) = mpsc::channel::<Vec<(String, Vec<u8>)>>(8);
    if config.erpc.vault_rpc_poller {
        let client = http_client.clone();
        let rpc_url = config.effective_rpc_url();
        tokio::spawn(async move {
            let mut known: std::collections::HashSet<String> = Default::default();
            let mut interval = tokio::time::interval(Duration::from_millis(1500));
            loop {
                while let Ok(batch) = vault_req_rx.try_recv() {
                    known.extend(batch);
                }
                if vault_req_rx.is_closed() {
                    return;
                }
                if !known.is_empty() {
                    let addrs: Vec<String> = known.iter().cloned().collect();
                    let mut out = Vec::with_capacity(addrs.len());
                    for chunk in addrs.chunks(arb_network::MINTS_PER_RPC_BATCH) {
                        out.extend(
                            arb_network::fetch_account_datas(&client, &rpc_url, chunk).await,
                        );
                    }
                    if !out.is_empty() && vault_res_tx.send(out).await.is_err() {
                        return;
                    }
                }
                interval.tick().await;
            }
        });
    }

    // [AUDIT-FIX DEC-PERSIST] First tick flushes any store merge, then
    // every 30 s while dirty.
    let mut last_dec_store_flush = Instant::now() - Duration::from_secs(31);

    // [RPC-METER] Provider-billed call accounting: drains the
    // per-method counters every 60 s so the log line reads calls/min
    // directly — the burn source (stream vs JSON-RPC vs settle path)
    // is visible at a glance instead of only on the eRPC dashboard.
    let mut last_rpc_meter = Instant::now() - Duration::from_secs(60);
    let mut last_dec_dispatch =
        Instant::now() - Duration::from_secs(DECIMALS_WARMUP_INTERVAL_SECS);
    let mut dec_dispatches: u64 = 0;
    let mut last_exact_fetch_dispatch =
        Instant::now() - Duration::from_secs(EXACT_FETCH_WARMUP_INTERVAL_SECS);
    let mut exact_fetch_dispatches: u64 = 0;
    let mut exact_pending_keys: Vec<String> = Vec::new();
    let mut urgent_exact_window_start = Instant::now();
    let mut urgent_exact_dispatches: u64 = 0;

    // [CHANTIER 2/3/4] Runtime ATA budget, HTTP/2 [SIM] cooldown, and wall-clock gates.
    let mut open_intermediate_ata_mints: std::collections::HashSet<String> =
        std::collections::HashSet::new();
    #[cfg_attr(not(feature = "solana"), allow(unused_mut))]
    let mut live_ata_rent_lamports: u64 = 1_488_440;
    #[cfg(feature = "solana")]
    if !config.execution.dry_run {
        match fetch_rent_exemption_165_http2(http_client, &config.effective_rpc_url()).await {
            Ok(rent) if rent > 0 => {
                live_ata_rent_lamports = rent;
                info!("[ATA-GUARD] live 165B SPL ATA rent={} lamports", live_ata_rent_lamports);
            }
            Ok(_) => {}
            Err(e) => warn!(
                "[ATA-GUARD] live ATA rent query fallback={} ({})",
                live_ata_rent_lamports,
                redact_rpc_str(&e)
            ),
        }
        if let Some(kp) = keypair_arc.as_ref() {
            if let Ok(wsol_pk) = config.hub.sol_mint.parse::<solana_sdk::pubkey::Pubkey>() {
                match arb_executor::confirmation::real::fetch_open_intermediate_atas(
                    rpc_client_arc,
                    &kp.pubkey(),
                    &wsol_pk,
                )
                .await
                {
                    Ok(discovered) => {
                        open_intermediate_ata_mints
                            .extend(discovered.into_iter().map(|(_, mint, _, _)| mint.to_string()));
                        info!(
                            "[ATA-GUARD] initial open non-wSOL intermediate ATAs={} (max={})",
                            open_intermediate_ata_mints.len(),
                            config.execution.max_open_intermediate_atas
                        );
                    }
                    Err(e) => warn!("[ATA-GUARD] initial ATA discovery skipped: {}", redact_rpc_str(&e)),
                }
            }
        }
    }
    let ata_reclaim_inflight = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let ata_reclaim_refresh: std::sync::Arc<
        std::sync::Mutex<Option<std::collections::HashSet<String>>>,
    > = std::sync::Arc::new(std::sync::Mutex::new(None));
    let alt_extend_inflight = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let alt_balance_refresh: std::sync::Arc<std::sync::Mutex<Option<f64>>> =
        std::sync::Arc::new(std::sync::Mutex::new(None));
    let mut last_ata_reclaim_at = Instant::now();
    let mut failed_sim_cooldown: std::collections::HashMap<String, (Option<u64>, Instant)> =
        std::collections::HashMap::with_capacity(128);
    let mut last_settle_check = Instant::now() - Duration::from_millis(250);
    let full_scan_interval = Duration::from_millis(
        config
            .scanner
            .poll_interval_ms
            .saturating_mul(config.execution.full_scan_every.max(1)),
    );
    let mut last_full_scan_at = Instant::now() - full_scan_interval;
    let mut force_initial_full_scan = true;
    let mut last_status_log = Instant::now();
    let mut last_lmax_warn = Instant::now() - Duration::from_secs(30);
    let mut last_watchdog_warn = Instant::now() - Duration::from_secs(30);
    let mut pending_first_update: Option<PoolUpdate> = None;

    loop {
        let t0 = Instant::now();
        tick_count += 1;

        // [JX/M4 KILL_SWITCH] Check operator stop flag at every tick boundary.
        // Cheap (one stat()) — runs only every poll_interval_ms (200 ms by
        // default) so it costs ~5 stat()/s on the housekeeping core.
        if (!config.execution.kill_switch_path.is_empty() && kill_switch_path.exists())
            || *shutdown_rx.borrow()
        {
            info!(
                "[SHUTDOWN] Graceful stop triggered (kill_switch={}, sig={}) after tick {}",
                kill_switch_path.exists(),
                *shutdown_rx.borrow(),
                tick_count
            );
            snapshot_svc.flush_decimals_store();
            break;
        }

        if last_rpc_meter.elapsed() >= Duration::from_secs(60) {
            info!("[RPC-METER] last 60s: {}", arb_metrics::rpc_report());
            last_rpc_meter = Instant::now();
        }

        let used_credits = arb_metrics::estimated_rpc_credits();
        let credit_verdict = evaluate_credit_guard(used_credits, config.erpc.max_rpc_credits);
        match credit_verdict {
            CreditGuardVerdict::SoftThrottle => {
                credit_soft_throttled = true;
                if !credit_soft_warned {
                    warn!(
                        "[CREDIT-GUARD] Soft eRPC credit threshold reached ({}/{}) — pausing cold-start exact_fetch & decimals RPCs; warm pools continue on 0-credit Geyser stream",
                        used_credits, config.erpc.max_rpc_credits
                    );
                    credit_soft_warned = true;
                }
            }
            CreditGuardVerdict::HardStop => {
                credit_soft_throttled = true;
                credit_guard_hard_flag.store(true, std::sync::atomic::Ordering::Relaxed);
                if config.execution.dry_run {
                    warn!(
                        "[CREDIT-GUARD] Hard eRPC credit budget reached ({}/{}) in dry_run — flushing stores and stopping cleanly to protect remaining eRPC tokens",
                        used_credits, config.erpc.max_rpc_credits
                    );
                    snapshot_svc.flush_decimals_store();
                    break;
                } else if !credit_hard_warned {
                    error!(
                        "[CREDIT-GUARD] Hard eRPC credit budget reached ({}/{}) in live mode — all background RPCs halted and new submissions paused after in-flight settlement",
                        used_credits, config.erpc.max_rpc_credits
                    );
                    credit_hard_warned = true;
                }
            }
            CreditGuardVerdict::Normal => {}
        }

        let jito_available = !config.network.jito_block_engine_url.is_empty()
            && !config.network.jito_tip_accounts.is_empty();
        let br_has_tip_wallets = blockrazor.is_some()
            && blockrazor_tip_accounts
                .read()
                .map(|v| !v.is_empty())
                .unwrap_or(false);
        // Item 2 + Item 3: When Jito `bundleOnly=true` is configured alongside BlockRazor,
        // micro-arbs (`0.00002 – 0.00020 SOL`) route directly to Jito (`cu_price = 0`,
        // `tx_fee = base_tx_fee_sol`), so `[SIZE]` models the Jito base fee & floor to
        // admit the full micro-arb band instead of censoring `< 0.0001 SOL` trades!
        let tx_fee_lamports = if jito_available || !br_has_tip_wallets {
            arb_executor::compute_tx_fee_lamports(config.fees.base_tx_fee_sol, 0, 0)
        } else {
            arb_executor::compute_tx_fee_lamports(
                config.fees.base_tx_fee_sol,
                250_000.min(config.execution.compute_unit_limit),
                arb_executor::effective_cu_price_micro_lamports(
                    config.fees.priority_fee_micro_lamports,
                    false,
                ),
            )
        };
        let tx_fee_sol = tx_fee_lamports as f64 / 1_000_000_000.0;

        // Sync any completed background ATA dust reclamation or async ALT balance refresh without blocking.
        if let Ok(mut guard) = ata_reclaim_refresh.lock() {
            if let Some(refreshed) = guard.take() {
                open_intermediate_ata_mints = refreshed;
            }
        }
        if let Ok(mut guard) = alt_balance_refresh.lock() {
            if let Some(onchain_sol) = guard.take() {
                info!(
                    "[RISK] async post-ALT on-chain hub balance refreshed: {:.6} SOL (was {:.6})",
                    onchain_sol,
                    risk.balance()
                );
                risk.set_hub_balance(onchain_sol);
                save_risk_state(risk, &config.risk.state_path);
            }
        }
        #[cfg(feature = "solana")]
        if !config.execution.dry_run
            && !credit_soft_throttled
            && !open_intermediate_ata_mints.is_empty()
            && last_ata_reclaim_at.elapsed() >= Duration::from_secs(300)
            && !ata_reclaim_inflight.swap(true, std::sync::atomic::Ordering::AcqRel)
        {
            if let (Some(kp), Ok(wsol_pk)) = (
                keypair_arc.clone(),
                config.hub.sol_mint.parse::<solana_sdk::pubkey::Pubkey>(),
            ) {
                last_ata_reclaim_at = Instant::now();
                let rpc_reclaim = rpc_client_arc.clone();
                let refresh_cell = ata_reclaim_refresh.clone();
                let flag = ata_reclaim_inflight.clone();
                tokio::spawn(async move {
                    match arb_executor::confirmation::real::reclaim_dust_intermediate_atas(
                        &rpc_reclaim,
                        &kp,
                        &wsol_pk,
                        5_000,
                    )
                    .await
                    {
                        Ok((closed, reclaimed)) if closed > 0 => {
                            info!(
                                "[ATA-RECLAIM] closed {} dust intermediate ATA(s), reclaimed {} lamports",
                                closed, reclaimed
                            );
                            if let Ok(remaining) =
                                arb_executor::confirmation::real::fetch_open_intermediate_atas(
                                    &rpc_reclaim,
                                    &kp.pubkey(),
                                    &wsol_pk,
                                )
                                .await
                            {
                                let set: std::collections::HashSet<String> = remaining
                                    .into_iter()
                                    .map(|(_, mint, _, _)| mint.to_string())
                                    .collect();
                                if let Ok(mut g) = refresh_cell.lock() {
                                    *g = Some(set);
                                }
                            }
                        }
                        Ok(_) => {}
                        Err(e) => warn!("[ATA-RECLAIM] failed: {}", redact_rpc_str(&e)),
                    }
                    flag.store(false, std::sync::atomic::Ordering::Release);
                });
            } else {
                ata_reclaim_inflight.store(false, std::sync::atomic::Ordering::Release);
            }
        }

        // [AUDIT-FIX E] Settle submitted txs against the cluster (wall-clock >= 250 ms).
        #[cfg(feature = "solana")]
        if !pending_txs.is_empty()
            && !config.execution.dry_run
            && last_settle_check.elapsed() >= Duration::from_millis(250)
        {
            last_settle_check = Instant::now();
            let payer_pk = keypair_arc.as_ref().map(|k| k.pubkey());
            let mut known_tip_wallets = config.network.jito_tip_accounts.clone();
            if let Ok(br_tips) = blockrazor_tip_accounts.read() {
                known_tip_wallets.extend(br_tips.iter().cloned());
            }
            settle_pending_txs_once(
                &mut pending_txs,
                &mut pending_journal,
                &config.execution.capture_journal_path,
                &journal_lock,
                http_client,
                &config.effective_rpc_url(),
                &known_tip_wallets,
                &rpc_client_arc,
                payer_pk.as_ref(),
                keypair_arc.as_deref(),
                config.risk.min_hub_balance_sol,
                &mut revert_window,
                risk,
                tx_fee_sol,
                &config.risk.state_path,
            )
            .await;
        }

        // 5a. Drain Yellowstone updates (event-woken + non-blocking coalesce) + cold-start AmmConfig fees
        let mut updates_this_tick = 0u32;
        if let Some(first_update) = pending_first_update.take() {
            snapshot_svc.apply_update(&first_update);
            updates_this_tick += 1;
        }
        while let Ok(update) = ys_rx.try_recv() {
            snapshot_svc.apply_update(&update);
            updates_this_tick += 1;
        }
        while let Ok((cfg_key, ppm)) = amm_cfg_fee_rx.try_recv() {
            snapshot_svc.apply_amm_config_fee(&cfg_key, ppm);
        }
        // NOTE: `AccountStore` watermark is advanced exclusively by the `exact_rx`
        // consumer in `src/main.rs` AFTER draining `exact_tx` (and reset if any
        // `exact_tx` update dropped), so `ys_rx` never promotes undrained `BinArray` /
        // `TickArray` accounts ahead of `exact_rx`.
        let _ = updates_this_tick;
        if matches!(credit_verdict, CreditGuardVerdict::HardStop) {
            if let Some(rx) = vault_data_rx {
                while rx.try_recv().is_ok() {}
            }
            pending_first_update = wait_for_geyser_or_fallback(interval, ys_rx, &mut shutdown_rx).await;
            continue;
        }

        // Decimals oracle: capped to 1 single getMultipleAccounts batch per
        // paced window (`DECIMALS_WARMUP_BURST` bursts at 10s, then 1 batch / 300s)
        // so bursts pack up to 100 mints/call and stay under daily credit budget.
        if !credit_soft_throttled
            && !dec_req_tx.is_closed()
            && snapshot_svc.pending_decimals_len() > 0
            && should_dispatch_paced_rpc(
                last_dec_dispatch.elapsed(),
                dec_dispatches,
                DECIMALS_WARMUP_BURST,
                Duration::from_secs(DECIMALS_WARMUP_INTERVAL_SECS),
                Duration::from_secs(DECIMALS_STEADY_INTERVAL_SECS),
            )
        {
            let mut pending = snapshot_svc.take_pending_decimals();
            if !pending.is_empty() {
                let overflow = if pending.len() > arb_network::MINTS_PER_RPC_BATCH {
                    pending.split_off(arb_network::MINTS_PER_RPC_BATCH)
                } else {
                    Vec::new()
                };
                let batch_len = pending.len();
                let overflow_len = overflow.len();
                if !overflow.is_empty() {
                    snapshot_svc.requeue_decimals(overflow);
                }
                if let Err(e) = dec_req_tx.try_send(pending) {
                    snapshot_svc.requeue_decimals(e.into_inner());
                } else {
                    dec_dispatches += 1;
                    last_dec_dispatch = Instant::now();
                    info!(
                        "[DECIMALS] dispatching batch #{} ({} mints, {} deferred)",
                        dec_dispatches, batch_len, overflow_len
                    );
                }
            }
        }
        while let Ok(msg) = dec_res_rx.try_recv() {
            match msg {
                DecimalsWorkerMsg::Resolved(results) => {
                    for info in results {
                        match info.decimals {
                            Some(d) => {
                                queued_mint_verify.remove(&info.mint);
                                snapshot_svc.set_decimals(&info.mint, d);
                                match info.is_classic_spl_82b {
                                    Some(true) => {
                                        verified_classic_spl_mints.insert(info.mint);
                                    }
                                    Some(false) => {
                                        rejected_token2022_mints.insert(info.mint);
                                    }
                                    None => {}
                                }
                            }
                            None => {
                                if snapshot_svc.mark_decimals_failed(&info.mint) {
                                    warn!(
                                        "[DECIMALS] mint {} permanently unresolved \
                                         after {} RPC attempts — its pools keep raw \
                                         base-unit reserves for this session",
                                        info.mint,
                                        SnapshotService::MAX_DECIMALS_RETRIES
                                    );
                                }
                            }
                        }
                    }
                }
                DecimalsWorkerMsg::TransportErr(failed_mints) => {
                    snapshot_svc.requeue_decimals(failed_mints);
                }
            }
        }
        // [AUDIT-FIX DEC-PERSIST] Flush resolved decimals to disk at most
        // every 30 s — keeps the store warm without write-churn during
        // discovery bursts.
        if last_dec_store_flush.elapsed() >= Duration::from_secs(30) {
            snapshot_svc.flush_decimals_store();
            last_dec_store_flush = Instant::now();
        }

        // Vault reserves: newly-discovered addresses go to the Geyser
        // subscription (preferred, free) or the legacy RPC poller when
        // `vault_rpc_poller` is enabled. Landed balances materialise
        // pending DLMM/pumpswap pools and re-price live ones.
        // `drain_new_vault_addrs` announces each vault ONCE — a full
        // channel would drop them forever (pool stuck pending), so
        // failed sends park in `deferred_vaults` and retry next tick.
        let mut vaults = snapshot_svc.drain_new_vault_addrs();
        if !deferred_vaults.is_empty() {
            let mut merged = std::mem::take(&mut deferred_vaults);
            merged.append(&mut vaults);
            vaults = merged;
            deferred_vaults_warned = false;
        }
        if !vaults.is_empty() {
            if let Some(tx) = new_vaults_tx {
                if tx.try_send(vaults.clone()).is_err() {
                    const DEFERRED_VAULT_CAP: usize = 8192;
                    if !deferred_vaults_warned {
                        warn!(
                            "[VAULT] resubscribe channel full — deferring \
                             {} vault address(es) for next tick",
                            vaults.len()
                        );
                        deferred_vaults_warned = true;
                    }
                    let room = DEFERRED_VAULT_CAP.saturating_sub(deferred_vaults.len());
                    deferred_vaults.extend(vaults.iter().take(room).cloned());
                }
            }
            if config.erpc.vault_rpc_poller && !vault_req_tx.is_closed() {
                let _ = vault_req_tx.try_send(vaults);
            }
        }
        // Balances arrive from the Geyser vault subscription…
        let mut vault_updates_this_tick: u32 = 0;
        if let Some(rx) = vault_data_rx {
            while let Ok((addr, bytes)) = rx.try_recv() {
                if snapshot_svc.apply_vault_account(&addr, &bytes) {
                    vault_updates_applied += 1;
                    vault_updates_this_tick += 1;
                } else {
                    vault_updates_unparsed += 1;
                }
            }
            if vault_updates_applied >= vault_log_next {
                info!(
                    "[VAULT] Geyser vault feed: {} balances applied ({} unparsed)",
                    vault_updates_applied, vault_updates_unparsed
                );
                vault_log_next = vault_updates_applied + 512;
            }
        }
        // …or (fallback path only) from the RPC poller.
        while let Ok(datas) = vault_res_rx.try_recv() {
            for (addr, bytes) in datas {
                if snapshot_svc.apply_vault_account(&addr, &bytes) {
                    vault_updates_this_tick += 1;
                }
            }
        }

        // Tip floor snapshot for this tick — the refresh task owns writes.
        let tip_floor = tip_floor_shared
            .lock()
            .map(|g| g.clone())
            .unwrap_or_else(|_| tip_floor.clone());

        // [AUDIT-FIX A1] Model tip floor = the REAL floor the tip oracle
        // will charge this tick: max(live Jito p75, static jito_tip_sol).
        // Passing bare jito_tip_sol let the share-branch encoding
        // overstate net whenever the real floor bound at q* (overstatement
        // bounded by floor_real − jito_tip_sol).
        // Replay keeps the static proxy — no live floor exists on tape.
        // Item 2: Dual-floor tip model. When Jito `bundleOnly=true` is available,
        // `[SIZE]` uses `jito_tip_sol` (floored at Jito's 1_000-lamport protocol min)
        // so opportunities in `0.00002 – 0.001 SOL` are sized and admitted; trades whose
        // dynamic tip reaches `>= 100_000` lamports automatically route via BlockRazor SWQoS,
        // while micro-arbs (`< 100_000` lamports) route directly via Jito `bundleOnly=true`.
        let channel_min_tip_sol = if jito_available {
            config.fees.jito_tip_sol.max(JITO_PROTOCOL_MIN_TIP_SOL)
        } else if br_has_tip_wallets {
            config.fees.jito_tip_sol.max(BLOCKRAZOR_MIN_TIP_SOL)
        } else {
            config.fees.jito_tip_sol
        };
        let effective_floor_sol = channel_min_tip_sol;

        if updates_this_tick > 0 {
            let now_ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            last_grpc_event_ms.store(now_ms, std::sync::atomic::Ordering::Relaxed);
        } else {
            // [JX/M5 PROD 2026-04-27] M4 fix: stale-stream warning. If
            // we've gone >30 s without a single PoolUpdate AND the watcher
            // has reported the stream is up (last_grpc_event_ms > 0), the
            // stream is stalled. Log a warning every ~30 s tick so the
            // operator notices.
            let now_ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            let last_ms = last_grpc_event_ms.load(std::sync::atomic::Ordering::Relaxed);
            if last_ms > 0
                && now_ms - last_ms > 30_000
                && last_watchdog_warn.elapsed() >= Duration::from_secs(30)
            {
                last_watchdog_warn = Instant::now();
                warn!(
                    "[WATCHDOG] No PoolUpdate received for {} s — stream may be stalled",
                    (now_ms - last_ms) / 1000
                );
            }
        }

        // 5b. Check snapshot size (M6 FIX: use ref accessors, no clone)
        if snapshot_svc.mints_ref().len() < config.brain.l_min + 1 {
            pending_first_update = wait_for_geyser_or_fallback(interval, ys_rx, &mut shutdown_rx).await;
            continue;
        }

        // 5c. Build W matrix (M6 FIX: direct ref, no snapshot clone)
        let hub_indices = vec![0, 1]; // W4 FIX: SOL=0 + USDC=1 as hubs (more synthetic routes)
                                      // [AUDIT 2026-11-03] Stale-pool TTL: pools whose price-relevant
                                      // data is older than the configured window are excluded at
                                      // edge-build — stale prices produce phantom top_k candidates.
        let price_fresh = (config.execution.stale_pool_ttl_ms > 0).then(|| {
            (
                snapshot_svc.price_updated_at_ref(),
                std::time::Duration::from_millis(config.execution.stale_pool_ttl_ms),
            )
        });
        let hot_window = std::time::Duration::from_millis(config.execution.hot_window_ms);
        let hot_pool_cap = config.execution.hot_pool_cap;

        let full_scan = force_initial_full_scan || last_full_scan_at.elapsed() >= full_scan_interval;
        if updates_this_tick == 0 && vault_updates_this_tick == 0 && !full_scan {
            pending_first_update = wait_for_geyser_or_fallback(interval, ys_rx, &mut shutdown_rx).await;
            continue;
        }
        if full_scan {
            force_initial_full_scan = false;
            last_full_scan_at = Instant::now();
        }
        let mut scoped_mints: Vec<String> = Vec::new();
        let mut scoped_pools: std::collections::HashMap<String, Vec<arb_graph::PoolReserves>> =
            std::collections::HashMap::new();
        let (mints_view, pools_view): (
            &[String],
            &std::collections::HashMap<String, Vec<arb_graph::PoolReserves>>,
        ) = if full_scan {
            (snapshot_svc.mints_ref(), snapshot_svc.pools_ref())
        } else {
            let now = std::time::Instant::now();
            let mut hot: Vec<(&String, &std::time::Instant)> = snapshot_svc
                .price_updated_at_ref()
                .iter()
                .filter(|(_, t)| now.duration_since(**t) <= hot_window)
                .collect();
            hot.sort_by(|a, b| b.1.cmp(a.1));
            let hot_addrs: std::collections::HashSet<&str> = hot
                .iter()
                .take(hot_pool_cap)
                .map(|(a, _)| a.as_str())
                .collect();
            if hot_addrs.is_empty() {
                pending_first_update = wait_for_geyser_or_fallback(interval, ys_rx, &mut shutdown_rx).await;
                continue;
            }
            let mut hot_mints: std::collections::HashSet<&str> = std::collections::HashSet::new();
            for pool in snapshot_svc.pools_ref().values().flatten() {
                if hot_addrs.contains(pool.pool_address.as_str()) {
                    hot_mints.insert(pool.token_a_mint.as_str());
                    hot_mints.insert(pool.token_b_mint.as_str());
                }
            }
            for (key, plist) in snapshot_svc.pools_ref() {
                let sel: Vec<arb_graph::PoolReserves> = plist
                    .iter()
                    .filter(|p| {
                        hot_mints.contains(p.token_a_mint.as_str())
                            || hot_mints.contains(p.token_b_mint.as_str())
                    })
                    .cloned()
                    .collect();
                if !sel.is_empty() {
                    scoped_pools.insert(key.clone(), sel);
                }
            }
            let mut seen = std::collections::HashSet::new();
            let usdc_mint = if config.hub.usdc_mint.is_empty() {
                arb_config::USDC_MINT
            } else {
                config.hub.usdc_mint.as_str()
            };
            scoped_mints.push(config.hub.sol_mint.clone());
            scoped_mints.push(usdc_mint.to_string());
            seen.insert(config.hub.sol_mint.clone());
            seen.insert(usdc_mint.to_string());
            for p in scoped_pools.values().flatten() {
                // [AUDIT-4 P2.4b] `scoped_mints` feeds index-addressed
                // graph vectors sized by `max_tokens` — never grow it
                // past the cap (extra mints just don't enter the scope).
                if scoped_mints.len() >= config.scanner.max_tokens {
                    break;
                }
                if seen.insert(p.token_a_mint.clone()) {
                    scoped_mints.push(p.token_a_mint.clone());
                }
                if scoped_mints.len() >= config.scanner.max_tokens {
                    break;
                }
                if seen.insert(p.token_b_mint.clone()) {
                    scoped_mints.push(p.token_b_mint.clone());
                }
            }
            (&scoped_mints, &scoped_pools)
        };

        // [`SYN-H01` + W4] Build W matrix with routable-priority compression so
        // valuation-only venues (`pumpswap`) never eclipse executable pools,
        // unmask `"raydium_cpmm"` end-to-end, and honor `scanner.dexes` allowlist
        // when configured (still gated by `is_routable_dex` fail-closed).
        let is_routable = |dex: &str| {
            arb_graph::is_routable_dex(dex)
                && (config.scanner.dexes.is_empty()
                    || config.scanner.dexes.iter().any(|d| d == dex))
        };
        let graph = arb_graph::build_log_matrix_from_pools_routable(
            mints_view,
            pools_view,
            config.brain.reference_trade_sol,
            &hub_indices,
            config.synth_penalty_log(),
            config.brain.mlofi_k,
            price_fresh,
            config.scanner.min_pool_liquidity_usd,
            is_routable,
        );

        let mut edge_pool: std::collections::HashMap<(u32, u32), u32> =
            std::collections::HashMap::with_capacity(graph.edge_info.len());
        let mut pool_ids: std::collections::HashMap<&str, u32> = std::collections::HashMap::new();
        for (&(u, v), ei) in &graph.edge_info {
            if ei.edge_type == 1 && is_routable(&ei.dex) {
                let next = pool_ids.len() as u32;
                let id = *pool_ids.entry(ei.pool_ref.as_str()).or_insert(next);
                edge_pool.insert((u as u32, v as u32), id);
            }
        }
        // Fail-closed hub anchor: if the SOL mint is absent from this
        // view, no executable SOL→…→SOL cycle exists in it — skip the
        // oracle rather than anchoring DFS on an unrelated mint.
        let Some(hub_idx) = mints_view.iter().position(|m| m == &config.hub.sol_mint) else {
            arb_metrics::record_latency(t0.elapsed().as_secs_f64() * 1000.0);
            pending_first_update = wait_for_geyser_or_fallback(interval, ys_rx, &mut shutdown_rx).await;
            continue;
        };
        let mut candidates: Vec<arb_tropical::CycleCandidate> = Vec::new();
        let oracle_budget: u64 = if full_scan { 20_000_000 } else { 4_000_000 };
        let l_max_eff = config
            .brain
            .l_max
            .min(pipeline::cu_max_swaps(config.execution.compute_unit_limit));
        if l_max_eff < config.brain.l_min && last_lmax_warn.elapsed() >= Duration::from_secs(30) {
            last_lmax_warn = Instant::now();
            tracing::warn!(
                "[BRAIN] l_max capped to {} by compute_unit_limit={} < l_min={} — no cycle can execute",
                l_max_eff,
                config.execution.compute_unit_limit,
                config.brain.l_min
            );
        }
        let oracle_top_k = {
            let k = config.brain.top_k_for_solver.max(16);
            if config.brain.max_candidates > 0 {
                k.min(config.brain.max_candidates)
            } else {
                k
            }
        };
        for hub in [hub_idx as u32] {
            let res = arb_tropical::oracle::find_simple_cycles(
                &graph.w,
                &edge_pool,
                graph.n,
                hub as usize,
                config.brain.l_min,
                l_max_eff,
                oracle_top_k,
                config.profit_threshold_log(),
                oracle_budget,
            );
            if res.truncated {
                tracing::warn!(
                    "[BRAIN] oracle expansion budget hit ({} kept, full_scan={})",
                    res.cycles.len(),
                    full_scan
                );
            }
            for c in res.cycles {
                candidates.push(arb_tropical::CycleCandidate {
                    hub,
                    length: (c.nodes.len() - 1) as u8,
                    log_profit: c.log_profit,
                    roi_pct: (c.log_profit.exp() - 1.0) * 100.0,
                    path: c.nodes,
                });
            }
        }
        let scan_ms = t0.elapsed().as_secs_f64() * 1000.0;
        total_candidates += candidates.len() as u64;

        // P5.4 (2026-04-28): single-fetch_add per tick — records every
        // candidate Tropical produced at this length. Zero ops when
        // `candidates` is empty (guarded inside `record_cycles_detected`).
        {
            let mut per_l = [0u64; 9];
            for c in &candidates {
                if (c.length as usize) < per_l.len() {
                    per_l[c.length as usize] += 1;
                }
            }
            for (l, cnt) in per_l.iter().enumerate().skip(1) {
                if *cnt > 0 {
                    arb_metrics::record_cycles(l as u8, *cnt);
                }
            }
        }

        if candidates.is_empty() {
            arb_metrics::record_latency(t0.elapsed().as_secs_f64() * 1000.0);
            pending_first_update = wait_for_geyser_or_fallback(interval, ys_rx, &mut shutdown_rx).await;
            continue;
        }

        // [SLOT-LAG] Per candidate batch: report the newest Geyser slot
        // stamped into the snapshot plus its scheduled leader from the
        // non-blocking async cache (`0` HTTP RTT / `0` hot-path stalls).
        {
            let svc_slot = snapshot_svc.last_slot();
            latest_svc_slot.store(svc_slot, std::sync::atomic::Ordering::Relaxed);
            let leader = lookup_cached_slot_leader(&leader_cache, svc_slot);
            info!(
                "[SLOT] svc_slot={} leader={} scan={:.1}ms",
                svc_slot, leader, scan_ms
            );
        }

        info!(
            "[BRAIN] oracle: {} candidates (best={:+.4}%) [{:.1}ms]",
            candidates.len(),
            candidates[0].roi_pct,
            scan_ms
        );

        // 5f. Convert to solver inputs. `sol_log_prices[i]` = the graph's
        // best log-rate i→SOL so per-edge depth can be expressed in SOL
        // (see pipeline::candidates_to_solver_inputs doc). The SOL mint
        // is seeded at index 0; we still look it up by config in case
        // the seeding order ever changes.
        // [AUDIT] Index into the SCOPED mint vector — on hot ticks the
        // graph is built on a subset, so graph.n/matrix indices are
        // subset-local (SOL is seeded at 0 by construction).
        let sol_idx = mints_view
            .iter()
            .position(|m| m == &config.hub.sol_mint)
            .unwrap_or(0);
        let sol_log_prices: Vec<f64> = (0..graph.n)
            .map(|i| graph.w[i * graph.n + sol_idx])
            .collect();
        let solver_inputs = pipeline::candidates_to_solver_inputs(
            &candidates,
            &graph.edge_info,
            &graph.edge_types,
            graph.n,
            config.fees.default_pool_fee_rate,
            tx_fee_sol,
            effective_floor_sol, // [A1] real floor, not bare jito_tip_sol
            config.brain.top_k_for_solver,
            config.fees.kamino_flash_fee_bps / 10_000.0, // W1 FIX: from config
            &sol_log_prices,
            config.execution.compute_unit_limit,
            config.fees.tip_profit_share_pct / 100.0, // [TIP-SHARE] same value as execution
        );

        // [JX/M4-DBG] Trace cycle drops between tropical scan and MILP solver.
        // candidates_to_solver_inputs filters out cycles with alpha<=0 or
        // missing edge.reserve_in (F18). If `solver_inputs.len() == 0` while
        // `candidates.len() > 0`, the snapshot service hasn't hydrated reserves
        // yet (cold-start) — see crates/arb-graph/src/pipeline.rs:119-122.
        info!(
            "[BRAIN] solver_inputs={} (filtered from {} candidates)",
            solver_inputs.len(),
            candidates.len()
        );

        if solver_inputs.is_empty() {
            pending_first_update = wait_for_geyser_or_fallback(interval, ys_rx, &mut shutdown_rx).await;
            continue;
        }

        // [JX/M4-DBG] Dump first candidate's MILP inputs for root-cause analysis.
        // Expected after hotfix: alpha ≤ 1.0, gamma ≤ 0.004, depth > 0.
        // If depth < 1e-6 → solver post-filter `q_optimal < 1e-6` will drop it
        // even if MILP picks z=1 (see crates/arb-solver/src/lib.rs:138).
        if let Some(c0) = solver_inputs.first() {
            let net_rate = c0.alpha - c0.beta;
            let q_max = c0.depth.min(config.brain.budget_sol);
            let expected_pnl = net_rate * q_max - c0.gamma;
            info!(
                "[BRAIN] DBG cycle[0] alpha={:.6} beta={:.6} gamma={:.6} depth={:.6e} q_max={:.6e} expected_pnl={:+.6}",
                c0.alpha, c0.beta, c0.gamma, c0.depth, q_max, expected_pnl
            );
        }

        // 5g. MILP solve — P3.7-bis + W4 wired: enforce absolute deadline and
        // HiGHS `mip_rel_gap` from config. `config.solver.mip_time_limit` is in
        // seconds (HiGHS native); convert to ms for `solve_mip_with_timeout_and_gap`.
        // On timeout → tropical top-1 fallback so we never miss a slot.
        let effective_min_profit_sol = (config.fees.min_profit_margin_lamports as f64
            / 1_000_000_000.0)
            .max(config.solver.min_profit_threshold_solver);
        let result = arb_solver::solve_mip_with_timeout_and_gap(
            &solver_inputs,
            config.brain.budget_sol,
            config.brain.max_simultaneous_cycles,
            effective_min_profit_sol,
            config.solver.latency_budget_ms,
            config.solver.mip_time_limit * 1000.0,
            config.solver.mip_rel_gap,
        );

        // [JX/M4-DBG] Trace MILP outcome. status="optimal" means HiGHS converged,
        // "timeout_fallback" means tropical top-1 was used, "infeasible" means
        // no candidate passes constraints (budget/min_profit/max_simul).
        info!(
            "[BRAIN] MILP status={} cycles_selected={} time={:.1}ms",
            result.status,
            result.cycles.len(),
            result.time_ms
        );

        // [AUDIT 2026-11-02] "optimal + 0 selected" also fires when a
        // *constraint* silently zeroes every z — observed live: C8
        // latency_budget_ms=5 vs pipeline per-cycle floor of ~80ms kept
        // the bot selecting nothing for hours. If at least one candidate
        // is individually profitable under C1/C2, the empty selection is
        // a config/constraint problem, not "nothing profitable" — warn
        // with the binding suspects so it can't go unnoticed again.
        if result.status == "optimal" && result.cycles.is_empty() {
            let budget = config.brain.budget_sol;
            let min_profit = config.solver.min_profit_threshold_solver;
            let (min_lat, profitable) =
                solver_inputs
                    .iter()
                    .fold((f64::INFINITY, false), |(ml, pf), c| {
                        let pnl = (c.alpha - c.beta) * c.depth.min(budget) - c.gamma - min_profit;
                        (ml.min(c.latency_ms), pf || pnl > 0.0)
                    });
            if profitable {
                warn!(
                    "[SOLVER] optimal but 0 selected with ≥1 profitable candidate — \
                     check constraints: latency_budget_ms={} vs min cycle latency {:.0}ms, \
                     max_simul={}, min_profit={}",
                    config.solver.latency_budget_ms,
                    min_lat,
                    config.brain.max_simultaneous_cycles,
                    min_profit
                );
            }
        }

        // [JX/M5 PROD 2026-04-27] M3 fix: hoist RouteMapper construction
        // OUT of the per-cycle loop. The mint set is stable for all cycles
        // selected within a single tick (snapshot doesn't mutate during
        // brain processing). Building one mapper per tick instead of one
        // per cycle saves 320 kB/cycle alloc churn on 200 mints.
        // [`SYN-F01` FIX] Build `RouteMapper` from `mints_view` (NOT global
        // `snapshot_svc.mints_ref()`): on 149/150 scoped hot-window ticks,
        // `expanded_path` indices address `scoped_mints`. Using global `mints_ref`
        // previously resolved every intermediate token (`idx >= 2`) to the wrong mint!
        let route_mapper = arb_executor::RouteMapper::new(mints_view.to_vec());

        // 5g-bis. [B1+B2 FIX] Post-selection resize + runner-up list.
        // The MILP objective is linear in q, so it always proposes
        // q = min(depth, budget) — the max-slippage size the gate then
        // rejects (BLOCKERS §B1). Re-size every latency-feasible solver
        // input on its pool curve (argmax of the concave
        // out(q) − (1+β)q), rank by resized net PnL, and walk that list
        // through the gates so a rejected argmax falls through to the
        // runner-ups instead of ending the tick (BLOCKERS §B2).
        let latency_ok: Vec<arb_solver::CycleInput> = solver_inputs
            .iter()
            .filter(|c| {
                config.solver.latency_budget_ms <= 0.0
                    || c.latency_ms <= config.solver.latency_budget_ms
            })
            .cloned()
            .collect();
        let cost_model = arb_graph::sizing::CostModel {
            beta: config.fees.kamino_flash_fee_bps / 10_000.0,
            budget: config.brain.budget_sol,
            base_fee: tx_fee_sol,
            tip_floor: effective_floor_sol,
            tip_share: config.fees.tip_profit_share_pct / 100.0,
            min_profit: effective_min_profit_sol,
        };
        // [FIX-2] Bit-exact quoters. Track every pool on a candidate path
        // (+ its AmmConfig / tick / bin arrays) in the raw-account store;
        // anything not yet held is fetched in the background (Geyser
        // only streams *changes*), so a pool first seen this tick is
        // exactly quoted from the next tick on. Until then its legs use
        // the f64 model (DLMM legs stay UNSIZABLE_DLMM).
        let exact_radius = config.execution.exact_array_radius.max(1);
        let max_exact_cands = config.brain.top_k_for_solver.min(32).max(16);
        if let Some(store) = exact_store.as_ref() {
            let mut want: Vec<String> = Vec::new();
            let mut unscoped: Vec<String> = Vec::new();
            if let Ok(mut st) = store.write() {
                let mut seen = std::collections::HashSet::new();
                for c in latency_ok.iter().take(max_exact_cands) {
                    let expanded = arb_graph::expand_synthetic_path(&c.path, &graph.edge_info);
                    for w in expanded.windows(2) {
                        let Some(ei) = graph.edge_info.get(&(w[0] as usize, w[1] as usize)) else { continue };
                        if !seen.insert(ei.pool_ref.clone()) {
                            continue;
                        }
                        let Some(p) = snapshot_svc.get_pool_reserves(&ei.pool_ref) else { continue };
                        let (Some(v), Some(k)) = (
                            arb_quote_exact::store::Venue::from_dex(&p.dex),
                            arb_quote_exact::pda::from_b58(&p.pool_address),
                        ) else {
                            continue;
                        };
                        want.extend(
                            st.wanted_keys_with_bitmap_depth(
                                v,
                                &k,
                                if v == arb_quote_exact::store::Venue::MeteoraDlmm {
                                    exact_radius.max(6)
                                } else {
                                    exact_radius
                                },
                                if v == arb_quote_exact::store::Venue::MeteoraDlmm {
                                    arb_quote_exact::MAX_TX_ARRAYS + 5
                                } else {
                                    arb_quote_exact::MAX_TX_ARRAYS
                                },
                            )
                            .iter()
                            .map(arb_quote_exact::pda::b58),
                        );
                    }
                }
                // [AUDIT-4 P0.2] Allowlist mode (`StreamScope` set): keys
                // `wanted_keys` just tracked are NOT streamed until they
                // join the exact-account filter — push every scoped-out
                // tracked key through the resubscribe channel so it joins
                // `watch` (and thus `vault_accounts`). No-op in owner mode.
                unscoped = st.unscoped_tracked_b58();
            }
            if !unscoped.is_empty() {
                if let Some(tx) = new_vaults_tx {
                    // A full channel drops this batch — the keys stay
                    // unscoped so next tick's pass re-sends them.
                    let _ = tx.try_send(unscoped);
                }
            }
            merge_priority_exact_keys(&mut exact_pending_keys, want, EXACT_PENDING_KEYS_CAP);
            if let Ok(st) = store.read() {
                if let Ok(inflight) = exact_inflight_keys.lock() {
                    prune_exact_pending_keys(&mut exact_pending_keys, &st, &inflight);
                }
            }
            let now_ms_u64 = epoch_ms_now();
            if should_dispatch_exact_paced(
                last_exact_fetch_dispatch.elapsed(),
                exact_pending_keys.len(),
                exact_fetch_dispatches,
            ) && !credit_soft_throttled
                && now_ms_u64 >= exact_fetch_backoff_until_ms.load(std::sync::atomic::Ordering::Relaxed)
                && !exact_fetch_inflight.swap(true, std::sync::atomic::Ordering::AcqRel)
            {
                let split_at = exact_pending_keys.len().min(EXACT_FETCH_BATCH_SIZE);
                let remaining = exact_pending_keys.split_off(split_at);
                let batch = std::mem::replace(&mut exact_pending_keys, remaining);
                exact_fetch_dispatches += 1;
                last_exact_fetch_dispatch = Instant::now();
                info!(
                    "[EXACT] dispatching priority batch #{} ({} keys, {} deferred)",
                    exact_fetch_dispatches,
                    batch.len(),
                    exact_pending_keys.len()
                );
                spawn_exact_fetch_batch(
                    batch,
                    Vec::new(),
                    exact_radius,
                    store.clone(),
                    exact_fetch_inflight.clone(),
                    exact_inflight_keys.clone(),
                    http_client.clone(),
                    exact_fetch_backoff_until_ms.clone(),
                    exact_fetch_fail_streak.clone(),
                    amm_cfg_fee_tx.clone(),
                    config.effective_rpc_url(),
                );
            }
        }
        let host_now_ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let fallback_now_ts = host_now_ts.saturating_add(
            clock_skew_secs.load(std::sync::atomic::Ordering::Relaxed),
        );
        // Prefer the exact live on-chain `SysvarClock.unix_timestamp` (`raw[32..40]`)
        // streamed every 400ms slot via Geyser into `exact_store` (`0` clock skew on
        // DLMM `filter_period` / `decay_period` boundaries).
        let now_ts = exact_store
            .as_ref()
            .and_then(|store| {
                let clock_pk =
                    arb_quote_exact::pda::from_b58("SysvarC1ock11111111111111111111111111111111")?;
                let st = store.read().ok()?;
                let raw = st.get(&clock_pk)?;
                (raw.len() >= 40)
                    .then(|| i64::from_le_bytes(raw[32..40].try_into().unwrap()))
                    .filter(|&ts| ts > 0)
            })
            .unwrap_or(fallback_now_ts);
        // One build per pool per tick: caches `(Arc<ExactPool>, raw_pool_bytes, write_slot)`
        // so `[SIZE]` and `[COMPILE]` operate on a 100% slot-atomic snapshot!
        let exact_cache: std::cell::RefCell<
            std::collections::HashMap<
                String,
                Option<(std::sync::Arc<arb_quote_exact::ExactPool>, Vec<u8>, u64)>,
            >,
        > = Default::default();
        let exact_pools_ok = std::cell::Cell::new(0u32);
        let exact_pools_slot_err = std::cell::Cell::new(0u32);
        let exact_pools_missing_arr = std::cell::Cell::new(0u32);
        let exact_pools_other_err = std::cell::Cell::new(0u32);
        let exact_of = |p: &arb_graph::PoolReserves| -> Option<std::sync::Arc<arb_quote_exact::ExactPool>> {
            if let Some(hit) = exact_cache.borrow().get(&p.pool_address) {
                return hit.as_ref().map(|(ep, _, _)| ep.clone());
            }
            let built = (|| {
                let store = exact_store.as_ref()?;
                let venue = arb_quote_exact::store::Venue::from_dex(&p.dex)?;
                let key = arb_quote_exact::pda::from_b58(&p.pool_address)?;
                let st = store.read().ok()?;
                let slot = st.max_slot();
                let max_lag = arb_quote_exact::store::AccountStore::effective_max_lag(
                    config.execution.exact_max_slot_lag,
                );
                let raw_pool = st.get_at_slot(&key, slot, max_lag)?.to_vec();
                let wr_slot = st.last_write_slot_of(&key).unwrap_or(slot);
                match st.build_at_slot_bounded_ro(
                    venue,
                    &key,
                    exact_radius,
                    now_ts,
                    slot,
                    max_lag,
                    arb_quote_exact::MAX_TX_ARRAYS,
                ) {
                    Ok(pool) => {
                        exact_pools_ok.set(exact_pools_ok.get().saturating_add(1));
                        Some((std::sync::Arc::new(pool), raw_pool, wr_slot))
                    }
                    Err(arb_quote_exact::QuoteError::SlotMismatch { .. }) => {
                        exact_pools_slot_err.set(exact_pools_slot_err.get().saturating_add(1));
                        None
                    }
                    Err(arb_quote_exact::QuoteError::MissingArrays) => {
                        exact_pools_missing_arr.set(exact_pools_missing_arr.get().saturating_add(1));
                        None
                    }
                    Err(_) => {
                        exact_pools_other_err.set(exact_pools_other_err.get().saturating_add(1));
                        None
                    }
                }
            })();
            let ret = built.as_ref().map(|(ep, _, _)| ep.clone());
            exact_cache.borrow_mut().insert(p.pool_address.clone(), built);
            ret
        };
        // Align portfolio cardinality `max_simul` with physical intra-tick bundle
        // dispatch capacity: when `bundle_rate_limit_ms > 0` (e.g. BlockRazor 334 ms
        // 3-TPS plan floor or Jito 200 ms), `hot_loop` can dispatch at most 1 TX per
        // tick, so `tick_max_simul = 1` selects the exact single-cycle global optimum
        // in O(M) (< 1 µs); when `bundle_rate_limit_ms == 0`, full multi-cycle 0-1
        // Set-Packing Clique optimization (`max_simultaneous_cycles`) activates.
        let tick_max_simul = if config
            .execution
            .effective_bundle_rate_limit_ms(config.blockrazor.enabled)
            > 0
        {
            1
        } else {
            config.brain.max_simultaneous_cycles.max(1)
        };
        let cascade_guard = arb_graph::sizing::CascadeGuard::from_bps(
            config.execution.inter_leg_safety_bps,
            config.execution.inter_leg_atomic_guard,
        );
        let t_detect_to_size_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let size_t0 = Instant::now();
        let attempt_plan = arb_graph::sizing::plan_attempts_exact_portfolio_with_options(
            &result.cycles,
            &latency_ok,
            mints_view,
            &graph.edge_info,
            Some(&graph.edge_alternatives),
            |a| snapshot_svc.get_pool_reserves(a),
            exact_of,
            &cost_model,
            arb_solver::sizing::DEFAULT_MAX_ATTEMPTS_PER_TICK,
            tick_max_simul,
            config.solver.latency_budget_ms,
            config.solver.mip_time_limit * 1_000.0,
            config.solver.mip_rel_gap,
            cascade_guard,
        );
        let t_size_ms = size_t0.elapsed().as_secs_f64() * 1000.0;
        info!(
            "[SIZE] attempts={} exact={} portfolio={:?}({}) (milp_selected={:?}) unsizable={} unprofitable_at_q*={} top={} exact_pools={}/{}/{}/{} [{:.2}ms]",
            attempt_plan.attempts.len(),
            attempt_plan.exact_ids.len(),
            attempt_plan.portfolio_ids,
            attempt_plan.portfolio_status,
            attempt_plan.milp_ids,
            attempt_plan.unsizable.len(),
            attempt_plan.unprofitable,
            attempt_plan
                .attempts
                .first()
                .map(|c| format!("id={} q*={:.6} pnl={:+.6}", c.id, c.quantity_sol, c.pnl_net_sol))
                .unwrap_or_else(|| "-".into()),
            exact_pools_ok.get(),
            exact_pools_slot_err.get(),
            exact_pools_missing_arr.get(),
            exact_pools_other_err.get(),
            t_size_ms,
        );
        let cold_start_cycles: Vec<&arb_solver::SelectedCycle> = attempt_plan
            .attempts
            .iter()
            .filter(|c| !attempt_plan.exact_ids.contains(&c.id))
            .collect();
        if !cold_start_cycles.is_empty() && !credit_soft_throttled {
            if let Some(store) = exact_store.as_ref() {
                let mut urgent_want: Vec<String> = Vec::new();
                let mut urgent_pools: Vec<(arb_quote_exact::store::Venue, arb_quote_exact::pda::Pubkey)> = Vec::new();
                let mut urgent_unscoped: Vec<String> = Vec::new();
                if let Ok(mut st) = store.write() {
                    let mut seen = std::collections::HashSet::new();
                    for c in &cold_start_cycles {
                        let expanded = arb_graph::expand_synthetic_path(&c.path, &graph.edge_info);
                        for w in expanded.windows(2) {
                            let Some(ei) = graph.edge_info.get(&(w[0] as usize, w[1] as usize)) else {
                                continue;
                            };
                            if !seen.insert(ei.pool_ref.clone()) {
                                continue;
                            }
                            let Some(p) = snapshot_svc.get_pool_reserves(&ei.pool_ref) else {
                                continue;
                            };
                            let (Some(v), Some(k)) = (
                                arb_quote_exact::store::Venue::from_dex(&p.dex),
                                arb_quote_exact::pda::from_b58(&p.pool_address),
                            ) else {
                                continue;
                            };
                            urgent_pools.push((v, k));
                            urgent_want.extend(
                                st.wanted_keys_with_bitmap_depth(
                                    v,
                                    &k,
                                    if v == arb_quote_exact::store::Venue::MeteoraDlmm {
                                        exact_radius.max(6)
                                    } else {
                                        exact_radius
                                    },
                                    if v == arb_quote_exact::store::Venue::MeteoraDlmm {
                                        arb_quote_exact::MAX_TX_ARRAYS + 5
                                    } else {
                                        arb_quote_exact::MAX_TX_ARRAYS
                                    },
                                )
                                .iter()
                                .map(arb_quote_exact::pda::b58),
                            );
                        }
                    }
                    urgent_unscoped = st.unscoped_tracked_b58();
                }
                if !urgent_unscoped.is_empty() {
                    if let Some(tx) = new_vaults_tx {
                        let _ = tx.try_send(urgent_unscoped);
                    }
                }
                if !urgent_want.is_empty() {
                    let urgent_count = urgent_want.len();
                    merge_priority_exact_keys(&mut exact_pending_keys, urgent_want, EXACT_PENDING_KEYS_CAP);
                    if let Ok(st) = store.read() {
                        if let Ok(inflight) = exact_inflight_keys.lock() {
                            prune_exact_pending_keys(&mut exact_pending_keys, &st, &inflight);
                        }
                    }
                    if urgent_exact_window_start.elapsed() >= Duration::from_secs(3600) {
                        urgent_exact_window_start = Instant::now();
                        urgent_exact_dispatches = 0;
                    }
                    if !exact_pending_keys.is_empty()
                        && should_dispatch_urgent_cold_start(
                            last_exact_fetch_dispatch.elapsed(),
                            urgent_exact_dispatches,
                            EXACT_FETCH_URGENT_INTERVAL_SECS,
                            EXACT_FETCH_URGENT_MAX_PER_HOUR,
                        )
                        && epoch_ms_now()
                            >= exact_fetch_backoff_until_ms.load(std::sync::atomic::Ordering::Relaxed)
                        && !exact_fetch_inflight.swap(true, std::sync::atomic::Ordering::AcqRel)
                    {
                        let split_at = exact_pending_keys.len().min(EXACT_FETCH_BATCH_SIZE);
                        let remaining = exact_pending_keys.split_off(split_at);
                        let batch = std::mem::replace(&mut exact_pending_keys, remaining);
                        urgent_exact_dispatches += 1;
                        last_exact_fetch_dispatch = Instant::now();
                        info!(
                            "[EXACT] urgent cold-start batch (cold_cycles={}, urgent_keys={}, total_batch={}, deferred={}, hourly={}/{})",
                            cold_start_cycles.len(),
                            urgent_count,
                            batch.len(),
                            exact_pending_keys.len(),
                            urgent_exact_dispatches,
                            EXACT_FETCH_URGENT_MAX_PER_HOUR,
                        );
                        spawn_exact_fetch_batch(
                            batch,
                            urgent_pools,
                            exact_radius,
                            store.clone(),
                            exact_fetch_inflight.clone(),
                            exact_inflight_keys.clone(),
                            http_client.clone(),
                            exact_fetch_backoff_until_ms.clone(),
                            exact_fetch_fail_streak.clone(),
                            amm_cfg_fee_tx.clone(),
                            config.effective_rpc_url(),
                        );
                    }
                }
            }
        }
        // At most `max_simultaneous_cycles` candidates may clear the
        // gate per tick (the MILP's C3 cap, now enforced on the walk).
        let mut gate_passed_this_tick: usize = 0;

        // 5h. For each candidate (resized, PnL-desc): gate → execute
        // [H8] Intra-tick claim set — reset each scan tick.
        let mut claimed_pools: std::collections::HashSet<String> = std::collections::HashSet::new();
        for selected in &attempt_plan.attempts {
            if gate_passed_this_tick >= config.brain.max_simultaneous_cycles {
                break;
            }
            if !config.execution.dry_run
                && config.execution.exact_quotes
                && config.execution.skip_cold_start_cycles
                && !attempt_plan.exact_ids.contains(&selected.id)
            {
                continue;
            }
            info!(
                "[JX/M2c] HOT_LOOP_ENTER cycle_id={} qty_sol={:.6} pnl_sol={:.6} path_len={}",
                selected.id,
                selected.quantity_sol,
                selected.pnl_net_sol,
                selected.path.len()
            );
            // Risk check
            let (can_trade, reason) = risk.can_trade();
            if !can_trade {
                warn!("[RISK] Blocked: {}", reason);
                break;
            }

            // [F6 REVERT-GATE] Rolling revert-rate ceiling. Previously the
            // TOML key was silently dropped — no protection existed at all.
            // Once ≥10 landed TXs are on record, a rate above the ceiling
            // stops every submission this tick: keep paying 5k lamports per
            // guaranteed revert is pure bleed.
            if config.risk.max_revert_rate_pct < 100.0 && revert_window.len() >= 10 {
                let reverts = revert_window.iter().filter(|&&b| b).count();
                let rate = reverts as f64 / revert_window.len() as f64 * 100.0;
                if rate > config.risk.max_revert_rate_pct {
                    warn!(
                        "[REVERT-GATE] {}/{} landed TXs reverted ({:.0}% > {:.0}% ceiling) — halting submissions",
                        reverts,
                        revert_window.len(),
                        rate,
                        config.risk.max_revert_rate_pct
                    );
                    break;
                }
            }

            // F16 FIX: Pre-trade gate — subset of checks (no book data in this pipeline)
            // [JX/M5 PROD 2026-04-27] M5 fix: amm_gate is now hoisted outside
            // the hot loop (see boot section). Per-cycle construction was a
            // P1 perf smell flagged by audit ROUND 1.
            // [JX/M4 FIX 2026-04-26] FlashloanRouter mode: our capital risk is
            // gas+tip (≈ 0.001 SOL ≈ $0.15), NOT the borrowed quantity. The
            // default INSUFFICIENT_MARGIN check (notional/portfolio > 0.5) was
            // rejecting every flashloan candidate because
            // `borrowed_qty (10 SOL) / our_balance (10 SOL) = 100%` → reject.
            // In flashloan mode, our portfolio remains untouched until repay;
            // the only risk is the gas + tip we lose on revert. Pass actual
            // risk capital to the gate. Observed live 2026-04-26 21:42 on
            // Frankfurt localnet: 276 cycles HOT_LOOP_ENTER → 276 NOGO before
            // this fix, expected ≈ 100% pass after.
            //
            // [F5 FIX] Hoist the real tip computation BEFORE the risk gate:
            // the live floor (Jito p75, refreshed every 60 s) can far exceed
            // the static jito_tip_sol (~40 µSOL) the old estimate used —
            // undercounting worst-case outlay by 10×+ in congestion.
            // flash_risk_sol is now the true revert cost.
            let min_tip_lamports =
                (channel_min_tip_sol.max(0.0) * 1_000_000_000.0).round() as u64;
            let share_tip_sol = selected.pnl_gross_sol.max(0.0)
                * (config.fees.tip_profit_share_pct.clamp(0.0, 95.0) / 100.0);
            let adaptive_floor_sol = if tip_floor.p50_sol.is_finite()
                && selected.pnl_gross_sol >= tip_floor.p50_sol * 3.0
            {
                effective_floor_sol.max(tip_floor.p50_sol)
            } else {
                effective_floor_sol
            };
            let uncapped_tip = ((share_tip_sol.max(adaptive_floor_sol) * 1_000_000_000.0).round()
                as u64)
                .max(min_tip_lamports);
            let dynamic_tip = if config.fees.max_tip_lamports > 0 {
                uncapped_tip.min(config.fees.max_tip_lamports)
            } else {
                uncapped_tip
            };
            if dynamic_tip < min_tip_lamports {
                warn!(
                    "[TIP] cycle {} skipped: max_tip_lamports={} < channel min_tip={}",
                    selected.id, config.fees.max_tip_lamports, min_tip_lamports
                );
                continue;
            }
            let tip_sol = dynamic_tip as f64 / 1_000_000_000.0;
            let mut real_net_sol = selected.pnl_gross_sol - tip_sol - tx_fee_sol;
            if !(real_net_sol > 0.0) || real_net_sol < cost_model.min_profit {
                warn!(
                    "[TIP] cycle skipped: net {:.6} SOL (gross {:.6} - tip {:.6} - tx_fee {:.6}) < min_profit {:.6}",
                    real_net_sol,
                    selected.pnl_gross_sol,
                    tip_sol,
                    tx_fee_sol,
                    cost_model.min_profit
                );
                continue;
            }
            let flash_risk_sol = tip_sol + tx_fee_sol * 10.0;
            // [AUDIT #6] Real measured depth for the AMM slippage gate:
            // the binding leg's input-side reserve, in the same units as
            // `selected.quantity_sol` (both derive from `reserve_in`, so
            // the ratio quantity/depth is a true utilisation fraction).
            // `CycleInput.id` is the pre-filter enumerate index, so we
            // must `find`, not index. Missing entry → 0.0 → the gate
            // fails safe with UNKNOWN_POOL_DEPTH.
            let cycle_depth = solver_inputs
                .iter()
                .find(|c| c.id == selected.id)
                .map(|c| c.depth)
                .unwrap_or(0.0);
            // [AUDIT H4] SOL→USD for the USD-denominated gates: use the
            // operator-set `sol_usd_price` (scanner config), falling back
            // to the previous 150.0 constant when unset (0.0 = unknown).
            let sol_usd = if config.scanner.sol_usd_price > 0.0 {
                config.scanner.sol_usd_price
            } else {
                150.0
            };
            // [FIX-2] Exactly-quoted cycle: the gate judges the exact net
            // PnL at q* (curve impact included) instead of the
            // impact_k·√(q/depth) proxy (kept behind
            // `execution.legacy_sqrt_slippage_gate`, and for cycles
            // without exact quotes).
            let exact_pnl = attempt_plan.exact_ids.contains(&selected.id).then(|| arb_gate::ExactPnl {
                pnl_net_sol: real_net_sol,
                min_profit_sol: cost_model.min_profit,
            });
            let gate_result = amm_gate.check_exact(
                selected.quantity_sol,
                flash_risk_sol * sol_usd, // notional_usd = risk capital, not borrowed
                0.0,
                risk.balance() * sol_usd,
                1.0,       // best_price (AMM: mid price)
                1.0,       // exec_price (AMM: same, slippage is in math layer)
                Some(&[]), // empty book = skip book checks with min_levels=0
                0,
                cycle_depth,
                exact_pnl,
            );
            if !gate_result.passed {
                // [B2] NOGO no longer ends the tick: fall through to the
                // next resized candidate.
                warn!(
                    "[GATE] NOGO: {} (cycle {} q*={:.6}) — trying runner-up",
                    gate_result.reject_code, selected.id, selected.quantity_sol
                );
                continue;
            }
            // [`SYN-M04`] `gate_passed_this_tick` and `pool_tracker.mark_many_used`
            // are intentionally deferred until AFTER downstream staleness, Token-2022,
            // account-limit, TX compile, and pre-send simulation checks succeed, so
            // a cycle dropped post-gate never starves B2 runner-ups or poisons hub pools.

            // F5 FIX: Rate limit — max 1 bundle/sec for Jito
            let now_ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as i64;
            // [JX/M5 PROD 2026-04-27] M2 fix: configurable rate limit.
            // Was hardcoded to 1000 ms (1 bundle/sec). Default 200 ms (5/sec)
            // for HFT, but `config.execution.bundle_rate_limit_ms = 0`
            // disables the gate entirely.
            // BlockRazor's 3 TPS plan floor applies automatically when it
            // is the executor (see ExecutionConfig::effective_*).
            // Dual-channel rate limit: BlockRazor enforces 3 TPS (334 ms) while Jito
            // allows `bundle_rate_limit_ms` (e.g. 150–200 ms). Only skip early here if
            // dry_run is throttled OR both live channels are currently inside cooldown.
            let br_interval_ms = arb_config::BLOCKRAZOR_MIN_SEND_INTERVAL_MS as i64;
            let jito_interval_ms = if config.execution.jito_bundle_enabled {
                config.execution.jito_bundle_min_interval_ms.max(1_000) as i64
            } else {
                config.execution.bundle_rate_limit_ms as i64
            };
            let br_rate_ok = blockrazor.is_some()
                && br_has_tip_wallets
                && (now_ms - last_br_sent_ms >= br_interval_ms);
            let jito_rate_ok = jito_available
                && (jito_interval_ms <= 0 || now_ms - last_jito_sent_ms >= jito_interval_ms);
            if config.execution.dry_run {
                let dry_rl = config.execution.bundle_rate_limit_ms as i64;
                if dry_rl > 0 && now_ms - last_bundle_sent_ms < dry_rl {
                    continue;
                }
            } else if config.execution.live_enabled && !br_rate_ok && !jito_rate_ok {
                continue;
            }

            // F6 FIX: Verify wallet has enough for gas + tip.
            // [AUDIT-FIX] use the REAL dynamic tip (computed before the
            // risk gate above) — under congestion the floor far exceeds
            // the static jito_tip_sol and this check lied 10x+.
            let min_balance_for_tx = tip_sol + tx_fee_sol * 10.0;
            if risk.balance() < min_balance_for_tx {
                warn!(
                    "[BALANCE] Insufficient for gas+tip: {:.6} < {:.6}",
                    risk.balance(),
                    min_balance_for_tx
                );
                break;
            }

            // [JX/M5 PROD 2026-04-27 PHASE H — G1 fix] Expand synthetic edges
            // (`edge_type == 2`, built via SOL/USDC hub) into their two direct
            // hops *before* route mapping and pool resolution. Without this,
            // the synthetic edge's `pool_ref == "addrA|addrB"` triggers
            // `partial PoolInfo (0/N legs)` for every cycle that goes through a
            // hub — and on the G' soak that was 100 % of cycles, so
            // `real TX compiled` stayed at 0 for 7h11. After expansion every
            // consecutive pair (i, j) in the path corresponds to a direct
            // pool that `SnapshotService::get_pool_reserves` can resolve.
            let expanded_path = arb_graph::expand_synthetic_path(&selected.path, &graph.edge_info);
            if expanded_path.len() != selected.path.len() {
                // [JX/M5 PROD 2026-04-27 PHASE H — H-3] Promoted to info so
                // the operator can verify in the live log that the expansion
                // is firing (and how aggressively). Drop to debug once the
                // expansion has been steady-state for a full session.
                info!(
                    "[G1] expanded path: {} → {} hops (cycle_id={})",
                    selected.path.len(),
                    expanded_path.len(),
                    selected.id,
                );
            }

            // [JX/M5 PROD 2026-04-27 PHASE H — G1 fix, defensive]
            // The graph builder has a known incoherence: when a synthetic
            // edge `(i, j)` is upgraded a second time (e.g. via USDC after
            // already being created via SOL), the new path is sometimes
            // longer than `MAX_PASSES` levels of expansion can unroll —
            // we have observed pool_refs with 3 hops glued by `|`, which
            // breaks the snapshot lookup. Until the builder is rewritten
            // (Phase H follow-up), skip any cycle whose expanded path
            // still contains an `edge_type == 2` edge so the downstream
            // compile only ever sees direct-pool legs.
            let still_synth = (0..expanded_path.len().saturating_sub(1)).any(|i| {
                let from = expanded_path[i] as usize;
                let to = expanded_path[i + 1] as usize;
                graph
                    .edge_info
                    .get(&(from, to))
                    .map(|ei| ei.edge_type == 2)
                    .unwrap_or(false)
            });
            // [H8 FIX] Extract the REAL pools of the expanded path (a synth
            // leg carries "poolA|poolB" — both underlying pools must count),
            // then reject the cycle if any pool was already claimed this
            // tick or is still in the cross-tick recent window.
            let leg_pool_override = selected
                .leg_pools
                .as_ref()
                .filter(|lp| lp.len() == expanded_path.len().saturating_sub(1));
            let mut cycle_pools: Vec<String> = Vec::with_capacity(expanded_path.len());
            for i in 0..expanded_path.len().saturating_sub(1) {
                if let Some(lp) = leg_pool_override {
                    for part in lp[i].split('|').filter(|s| !s.is_empty()) {
                        cycle_pools.push(part.to_string());
                    }
                } else {
                    let key = (expanded_path[i] as usize, expanded_path[i + 1] as usize);
                    if let Some(ei) = graph.edge_info.get(&key) {
                        if ei.edge_type == 2 {
                            for part in ei.pool_ref.split('|') {
                                cycle_pools.push(part.to_string());
                            }
                        } else {
                            cycle_pools.push(ei.pool_ref.clone());
                        }
                    }
                }
            }
            let ordered_leg_pools = cycle_pools.clone();
            cycle_pools.sort();
            cycle_pools.dedup();
            if let Some(conflict) = cycle_pools
                .iter()
                .find(|p| claimed_pools.contains(*p) || pool_tracker.is_recent(p))
            {
                warn!(
                    "[H8] skip cycle {}: pool {} overlaps an already-claimed cycle",
                    selected.id, conflict
                );
                continue;
            }

            if still_synth {
                warn!(
                    "[G1] skip cycle {}: synthetic residue after expansion ({} → {} hops)",
                    selected.id,
                    selected.path.len(),
                    expanded_path.len(),
                );
                continue;
            }

            let preblock_win =
                std::time::Duration::from_millis(config.execution.preblock_skip_window_ms);
            if preblock_win > std::time::Duration::ZERO {
                let stale_legs = (0..expanded_path.len().saturating_sub(1))
                    .filter(|&i| {
                        let pool_ref = if let Some(lp) = leg_pool_override {
                            Some(lp[i].as_str())
                        } else {
                            graph
                                .edge_info
                                .get(&(expanded_path[i] as usize, expanded_path[i + 1] as usize))
                                .map(|ei| ei.pool_ref.as_str())
                        };
                        pool_ref
                            .map(|p| snapshot_svc.preblock_stale(p, preblock_win))
                            .unwrap_or(false)
                    })
                    .count();
                if stale_legs > 0 {
                    info!(
                        "[PREBLOCK] skip cycle {}: {} stale leg(s) touched within {}ms window",
                        selected.id, stale_legs, config.execution.preblock_skip_window_ms,
                    );
                    continue;
                }
            }

            let mut cycle_max_slot: Option<u64> = None;
            {
                let mut leg_ver_slots: Vec<Option<u64>> = Vec::with_capacity(cycle_pools.len());
                let mut leg_write_slots: Vec<Option<u64>> = Vec::with_capacity(cycle_pools.len());
                let wm_slot = if let Some(store) = exact_store.as_ref() {
                    if let Ok(st) = store.read() {
                        let wm = st.max_slot().max(snapshot_svc.last_slot());
                        for p_addr in &cycle_pools {
                            let snap_slot = snapshot_svc.pool_last_updated_slot(p_addr);
                            let pk = arb_quote_exact::pda::from_b58(p_addr);
                            let ver = pk.and_then(|k| st.verified_slot_of(&k)).or(snap_slot);
                            let wr = match (pk.and_then(|k| st.last_write_slot_of(&k)), snap_slot) {
                                (Some(a), Some(b)) => Some(a.max(b)),
                                (Some(a), None) => Some(a),
                                (None, Some(b)) => Some(b),
                                (None, None) => None,
                            };
                            if let Some(s) = wr {
                                cycle_max_slot = Some(cycle_max_slot.map_or(s, |cur| cur.max(s)));
                            }
                            leg_ver_slots.push(ver);
                            leg_write_slots.push(wr);
                        }
                        wm
                    } else {
                        snapshot_svc.last_slot()
                    }
                } else {
                    for p_addr in &cycle_pools {
                        let s = snapshot_svc.pool_last_updated_slot(p_addr);
                        if let Some(sv) = s {
                            cycle_max_slot = Some(cycle_max_slot.map_or(sv, |cur| cur.max(sv)));
                        }
                        leg_ver_slots.push(s);
                        leg_write_slots.push(s);
                    }
                    snapshot_svc.last_slot()
                };
                if config.execution.exact_max_slot_lag > 0 && wm_slot > 0 {
                    if let Err(code) = arb_graph::check_cycle_joint_freshness(
                        &leg_ver_slots,
                        &leg_write_slots,
                        wm_slot,
                        config.execution.exact_max_slot_lag,
                    ) {
                        warn!(
                            "[FRESHNESS] NOGO: {} (cycle {} wm_slot={}) — trying runner-up",
                            code, selected.id, wm_slot
                        );
                        continue;
                    }
                }
            }

            // Route mapping — reuse the per-tick mapper built from `mints_view`
            let swap_pairs = match route_mapper.swap_pairs(&expanded_path) {
                Ok(p) => p,
                Err(e) => {
                    warn!("[ROUTE] Failed: {}", e);
                    continue;
                }
            };

            // [`SYN-H02`] Fail-closed Token-2022 / transfer-fee mint gate on Direct-CPI legs:
            // `derive_ata_real` and Direct-CPI builders assume classic 82-byte `Tokenkeg` SPL
            // mints with 0 transfer fee. Reject known Token-2022 / transfer-fee mints before
            // building or submitting any TX.
            if let Some(bad_mint) = swap_pairs
                .iter()
                .flat_map(|(a, b)| [a.as_str(), b.as_str()])
                .find(|m| {
                    is_known_token2022_or_transfer_fee_mint(m)
                        || rejected_token2022_mints.contains(*m)
                })
            {
                warn!(
                    "[TOKEN-2022] skip cycle {}: mint {} is Token-2022 / transfer-fee enabled (unsupported on Direct-CPI)",
                    selected.id, bad_mint
                );
                continue;
            }
            #[cfg(feature = "solana")]
            if !config.execution.dry_run {
                let mut unverified_batch: Vec<String> = Vec::new();
                let mut has_unverified_or_t22 = false;
                for (in_m, out_m) in &swap_pairs {
                    for m in [in_m.as_str(), out_m.as_str()] {
                        if verified_classic_spl_mints.contains(m) {
                            continue;
                        }
                        if rejected_token2022_mints.contains(m) {
                            has_unverified_or_t22 = true;
                            break;
                        }
                        has_unverified_or_t22 = true;
                        if queued_mint_verify.insert(m.to_string()) {
                            unverified_batch.push(m.to_string());
                        }
                    }
                }
                if !unverified_batch.is_empty() {
                    let _ = dec_req_tx.try_send(unverified_batch);
                }
                if has_unverified_or_t22 {
                    continue;
                }
            }

            // [AUDIT-FIX C] Per-leg DEX from graph edges — the plan must
            // encode each leg with its real router DexType, not the legacy
            // blanket "RaydiumSwap". An edge-info miss or a router-
            // unsupported DEX (e.g. PumpSwap — no DexType variant) fails
            // the cycle closed here instead of compiling garbage accounts.
            let mut leg_dex_types: Vec<String> = Vec::with_capacity(swap_pairs.len());
            let mut cycle_raw_dexes: Vec<String> = Vec::with_capacity(swap_pairs.len());
            let mut dex_resolvable = true;
            for i in 0..expanded_path.len().saturating_sub(1) {
                let dex_str = if let Some(lp) = leg_pool_override {
                    snapshot_svc
                        .get_pool_reserves(&lp[i])
                        .map(|p| p.dex.clone())
                } else {
                    let key = (expanded_path[i] as usize, expanded_path[i + 1] as usize);
                    graph.edge_info.get(&key).map(|e| e.dex.clone())
                };
                match dex_str
                    .as_deref()
                    .and_then(arb_executor::canonical_plan_dex_name)
                {
                    Some(name) => {
                        if let Some(raw_d) = dex_str {
                            cycle_raw_dexes.push(raw_d);
                        }
                        leg_dex_types.push(name.to_string());
                    }
                    None => {
                        warn!(
                            "[ROUTE] leg {}/{} dex='{}' has no router mapping — cycle skipped",
                            i,
                            swap_pairs.len(),
                            dex_str.as_deref().unwrap_or("<edge-miss>"),
                        );
                        dex_resolvable = false;
                        break;
                    }
                }
            }
            if !dex_resolvable {
                continue;
            }

            // TX plan — use dynamic tip (W8 FIX)
            // BlockRazor: when enabled and `/getTipAccounts` returned wallets
            // at boot, the tip SystemTransfer MUST target a BlockRazor tip
            // account — that's what buys priority inclusion on their path.
            // Otherwise we keep the existing Jito tip-accounts rotation.
            // [QUANT AUDIT F-1.7a] Enforce WSOL flash-loan anchoring: Kamino borrows
            // and repays WSOL, and `min_return` guards the closing leg's WSOL output.
            // Reject any cycle whose first input or final output mint is not WSOL.
            if swap_pairs.first().map(|(m, _)| m.as_str()) != Some(arb_executor::solana_tx::WSOL_MINT)
                || swap_pairs.last().map(|(_, m)| m.as_str()) != Some(arb_executor::solana_tx::WSOL_MINT)
            {
                warn!(
                    "[ANCHOR] skip cycle {}: non-wSOL anchor ({:?} -> {:?}) unsupported by wSOL flashloan",
                    selected.id,
                    swap_pairs.first().map(|(m, _)| m.as_str()),
                    swap_pairs.last().map(|(_, m)| m.as_str()),
                );
                continue;
            }
            let borrow_lamports = selected
                .leg_amounts_raw
                .as_ref()
                .and_then(|v| v.first().copied())
                .unwrap_or_else(|| {
                    (selected.quantity_sol.max(0.0) * 1_000_000_000.0).round() as u64
                });
            let has_observe_only_dex = !config.execution.observe_only_dexes.is_empty()
                && cycle_raw_dexes.iter().any(|d| {
                    config
                        .execution
                        .observe_only_dexes
                        .iter()
                        .any(|obs| obs == d)
                });
            let is_observe_only = !config.execution.live_enabled || has_observe_only_dex;

            // [ATA-GUARD] Cap open intermediate non-wSOL ATAs & compute tight CU before channel selection.
            let mut cycle_intermediate_mints: Vec<String> = Vec::new();
            for (in_m, out_m) in &swap_pairs {
                for m in [in_m, out_m] {
                    if m != arb_executor::solana_tx::WSOL_MINT
                        && !cycle_intermediate_mints.contains(m)
                    {
                        cycle_intermediate_mints.push(m.clone());
                    }
                }
            }
            let new_atas_needed = cycle_intermediate_mints
                .iter()
                .filter(|m| !open_intermediate_ata_mints.contains(*m))
                .count();
            if open_intermediate_ata_mints.len() + new_atas_needed
                > config.execution.max_open_intermediate_atas
            {
                warn!(
                    "[ATA-GUARD] skip cycle {}: open({}) + new({}) > max_open_intermediate_atas={}",
                    selected.id,
                    open_intermediate_ata_mints.len(),
                    new_atas_needed,
                    config.execution.max_open_intermediate_atas,
                );
                continue;
            }

            // Task 4 & Task 5: Calibrated per-cycle CU fallback + dynamic non-bundle CU price
            // + Jito validator slot-leader routing + pre-send HTTP `[SIM]` skip on live Jito bundles.
            let est_tight_cu_limit = arb_executor::estimate_tight_cu_limit(
                &leg_dex_types,
                cycle_intermediate_mints.len(),
                new_atas_needed,
                config.execution.inline_close_wsol_ata,
                config.execution.compute_unit_limit,
            );
            let gross_lamports = (selected.pnl_gross_sol.max(0.0) * 1_000_000_000.0).round() as u64;
            let non_bundle_cu_price_micro = arb_executor::compute_non_bundle_cu_price_micro_lamports(
                gross_lamports,
                est_tight_cu_limit,
                config.fees.priority_fee_micro_lamports,
                config.fees.priority_fee_profit_share_pct,
                config.fees.max_priority_fee_lamports,
                false,
            );
            let br_tx_fee_lamports = arb_executor::compute_tx_fee_lamports(
                config.fees.base_tx_fee_sol,
                est_tight_cu_limit,
                non_bundle_cu_price_micro,
            );
            let jito_tx_fee_lamports = arb_executor::compute_tx_fee_lamports(
                config.fees.base_tx_fee_sol,
                est_tight_cu_limit,
                0,
            );
            let br_net_sol =
                selected.pnl_gross_sol - tip_sol - (br_tx_fee_lamports as f64 / 1_000_000_000.0);

            let target_exec_slot = snapshot_svc
                .last_slot()
                .max(cycle_max_slot.unwrap_or(0))
                .saturating_add(1);
            let target_leader = lookup_cached_slot_leader(&leader_cache, target_exec_slot);
            let target_is_jito_leader = jito_validators
                .read()
                .map(|s| (s.is_empty() && config.execution.dry_run) || s.contains(&target_leader))
                .unwrap_or(false);

            let use_blockrazor_primary = if config.execution.dry_run || is_observe_only {
                blockrazor.is_some()
                    && br_has_tip_wallets
                    && dynamic_tip >= BLOCKRAZOR_MIN_TIP_LAMPORTS
                    && br_net_sol >= cost_model.min_profit
            } else {
                br_rate_ok
                    && dynamic_tip >= BLOCKRAZOR_MIN_TIP_LAMPORTS
                    && br_net_sol >= cost_model.min_profit
            };
            let use_jito_bundle = !use_blockrazor_primary
                && config.execution.jito_bundle_enabled
                && jito_available
                && dynamic_tip >= 1_000
                && target_is_jito_leader;

            if !config.execution.dry_run && !is_observe_only && !use_blockrazor_primary {
                if !target_is_jito_leader {
                    info!(
                        "[JITO-LEADER] skip cycle {}: target_slot={} leader={} is not an active Jito validator (tip={} < 100k BR floor)",
                        selected.id, target_exec_slot, target_leader, dynamic_tip
                    );
                    continue;
                }
                if !use_jito_bundle || !jito_rate_ok {
                    continue;
                }
            }

            let is_bundle_path = use_jito_bundle;
            let need_http_sim = !config.execution.dry_run
                && (is_observe_only
                    || use_blockrazor_primary
                    || (config.execution.simulate_before_send && !use_jito_bundle));

            // When HTTP `[SIM]` runs, probe with generous CU (`>= 600k`) so multi-bin swaps
            // never fail `ProgramFailedToComplete`, then re-sign with `ceil(sim_cu * 1.10)`.
            let mut cycle_cu_limit = if need_http_sim {
                config.execution.compute_unit_limit.max(600_000)
            } else {
                est_tight_cu_limit
            };
            let mut cycle_cu_price_micro = if is_bundle_path {
                0u64
            } else if need_http_sim {
                arb_executor::compute_non_bundle_cu_price_micro_lamports(
                    gross_lamports,
                    cycle_cu_limit,
                    1_000,
                    config.fees.priority_fee_profit_share_pct,
                    config.fees.max_priority_fee_lamports,
                    false,
                )
            } else {
                non_bundle_cu_price_micro
            };
            let cycle_tx_fee_lamports = if is_bundle_path {
                jito_tx_fee_lamports
            } else {
                arb_executor::compute_tx_fee_lamports(
                    config.fees.base_tx_fee_sol,
                    cycle_cu_limit,
                    cycle_cu_price_micro,
                )
                .max(br_tx_fee_lamports)
            };
            real_net_sol =
                selected.pnl_gross_sol - tip_sol - (cycle_tx_fee_lamports as f64 / 1_000_000_000.0);
            if !(real_net_sol > 0.0) || real_net_sol < cost_model.min_profit {
                warn!(
                    "[TIP] cycle skipped on chosen channel (br={} bundle={}): net {:.6} SOL < min_profit {:.6}",
                    use_blockrazor_primary,
                    is_bundle_path,
                    real_net_sol,
                    cost_model.min_profit
                );
                continue;
            }

            let cur_tip_slot = tip_rotation_cursor;
            tip_rotation_cursor = tip_rotation_cursor.wrapping_add(1);
            let tip_account_owned: Option<String> = if use_blockrazor_primary {
                blockrazor_tip_accounts
                    .read()
                    .ok()
                    .filter(|v| !v.is_empty())
                    .map(|v| v[cur_tip_slot % v.len()].clone())
            } else {
                None
            };
            let tip_account: &str = match &tip_account_owned {
                Some(s) => s.as_str(),
                None => match config
                    .network
                    .jito_tip_accounts
                    .get(cur_tip_slot % config.network.jito_tip_accounts.len().max(1))
                {
                    Some(t) => t.as_str(),
                    None => {
                        warn!("[TIP] no tip account configured — cycle skipped");
                        continue;
                    }
                },
            };

            let (flash_provider_name, flash_fee_bps) = match flash_router.pick(borrow_lamports) {
                Some(p) => {
                    let name = p.name().to_string();
                    let bps = if name == arb_executor::KAMINO_PROVIDER_NAME {
                        config.fees.kamino_flash_fee_bps
                    } else {
                        p.fee_bps()
                    };
                    (name, bps)
                }
                None => {
                    warn!(
                        "[FLASH] Router returned no eligible provider for {} lamports — skipping cycle fail-closed",
                        borrow_lamports
                    );
                    continue;
                }
            };

            let native_lamports = (risk.balance().max(0.0) * 1_000_000_000.0).floor() as u64;
            let min_hub_lamports =
                (config.risk.min_hub_balance_sol.max(0.0) * 1_000_000_000.0).ceil() as u64;
            let required_liquid_lamports = compute_required_liquid_lamports(
                min_hub_lamports,
                new_atas_needed,
                config.execution.inline_close_wsol_ata,
                live_ata_rent_lamports,
                cycle_tx_fee_lamports,
                dynamic_tip,
            );
            if native_lamports < required_liquid_lamports {
                warn!(
                    "[ATA-GUARD] skip cycle {}: native={} < required={} (min_hub={} new_atas={} ata_rent={} fee={} tip={})",
                    selected.id,
                    native_lamports,
                    required_liquid_lamports,
                    min_hub_lamports,
                    new_atas_needed,
                    live_ata_rent_lamports,
                    cycle_tx_fee_lamports,
                    dynamic_tip,
                );
                continue;
            }

            let min_gross_surplus_lamports = arb_executor::compute_min_last_leg_surplus_lamports(
                cycle_tx_fee_lamports,
                dynamic_tip,
                cost_model.min_profit,
            );
            let tx_plan = match arb_executor::build_tx_plan_for_provider_with_guards(
                &swap_pairs,
                &leg_dex_types,
                borrow_lamports,
                dynamic_tip,
                tip_account,
                cycle_cu_limit,
                &flash_provider_name,
                flash_fee_bps,
                arb_executor::solana_tx::WSOL_MINT,
                cycle_cu_price_micro,
                min_gross_surplus_lamports,
                selected.leg_amounts_raw.as_deref(),
                true,
                config.execution.inline_close_wsol_ata,
            ) {
                Ok(plan) => plan,
                Err(e) => {
                    warn!("[TX] Build failed: {}", e);
                    continue;
                }
            };

            // J1-M (2026-04-24): ALT pre-flight observability. Once the plan
            // crosses the `ALT_USEFUL_THRESHOLD` (32 accounts) or its plain
            // serialized size would exceed `MAX_TX_SIZE` (1232 B), we log a
            // single warn line per cycle so operations can track how often
            // we're bumping into the limit *before* J1-E wires real ALTs.
            // Pure observability — no behavior change.
            let ix_accounts = arb_executor::estimate_unique_accounts(&tx_plan);
            let ix_data_bytes = arb_executor::estimate_ix_data(&tx_plan);
            if arb_executor::should_use_alt(ix_accounts, ix_data_bytes) {
                let est_size = arb_executor::estimate_tx_size_no_alt(ix_accounts, ix_data_bytes);
                warn!(
                    "[ALT] tx_plan would benefit from an ALT: {} unique accounts, \
                     {} ix data bytes, estimated no-ALT size = {} B (MAX = {} B, \
                     threshold = {} accounts). Switch to ALT pending J1-E.",
                    ix_accounts,
                    ix_data_bytes,
                    est_size,
                    arb_executor::MAX_TX_SIZE,
                    arb_executor::alt_manager::ALT_USEFUL_THRESHOLD,
                );
            }

            // ── JX/M2c-hot-loop (2026-04-26) ─────────────────────────
            // Under `--features solana`, attempt the real on-chain TX
            // compilation pipeline:
            //
            //   selected.path + edge_info → pool addresses
            //   pool addresses + snapshot → PoolInfo[]
            //   resolve_cycle_accounts(...) → ResolvedAccounts
            //   extract_swap_bundles_from_plan(plan, &resolved)
            //         → (Vec<SwapLeg>, Vec<DexRouterSwapAccounts>)
            //   SignContext { kamino_static, swap_legs, swap_accts, .. }
            //   compile_and_sign_real(plan, kp, rpc, &ctx) → SignedTxResult
            //
            // Runs in **observation mode** (logs only, no `continue`/
            // `break`) so the existing dry_run / submit branches below
            // remain bit-identical to pre-JX/M2c-hot-loop. A `None`
            // anywhere in the resolution chain falls back to the stub
            // path silently — the hot loop is therefore safe to enable
            // by default under `--features solana`.
            //
            // Default features: this whole block is compiled out;
            // behaviour is unchanged.
            // [AUDIT-FIX A] The real compile result is hoisted out of the
            // solana-feature block so the live branch below can submit the
            // REAL signed tx. Before this, the signed bytes were only
            // logged and the submit path re-invoked the deprecated
            // `compile_and_sign` facade — which returns Err under the
            // solana feature (and a fake stub tx without it).
            // [H8] All pre-compile gates passed — reserve this cycle's
            // pools for the rest of the tick and for ~30 s cross-tick.
            #[allow(unused_mut)]
            let mut real_signed: Option<arb_executor::SignedTxResult> = None;
            #[allow(unused_mut)]
            let mut alt_candidate_count: Option<usize> = None;
            #[allow(unused_mut)]
            let mut dry_synthetic_alt_used = false;
            #[allow(unused_mut)]
            let mut dry_exact_no_alt_size: Option<usize> = None;
            #[allow(unused_mut)]
            let mut dry_exact_with_alt_size: Option<usize> = None;
            #[allow(unused_mut)]
            let mut real_signed_fallback: Option<arb_executor::SignedTxResult> = None;
            #[cfg(feature = "solana")]
            let mut forensic_bundle: Option<(
                Vec<arb_executor::SwapLeg>,
                Vec<arb_executor::DexRouterSwapAccounts>,
                Vec<solana_sdk::instruction::Instruction>,
            )> = None;
            #[cfg(feature = "solana")]
            let mut resign_context: Option<(
                solana_sdk::hash::Hash,
                Vec<solana_sdk::address_lookup_table::AddressLookupTableAccount>,
            )> = None;

            let mut t_compile_us: u128 = 0;
            let mut t_sim_ms: f64 = 0.0;
            let sim_cooldown_key = cycle_pools.join(",");
            if need_http_sim
                && should_skip_failed_sim(
                    failed_sim_cooldown.get(&sim_cooldown_key),
                    cycle_max_slot,
                    Instant::now(),
                )
            {
                continue;
            }

            #[cfg(feature = "solana")]
            if let Some(ref kamino_arc) = kamino_static {
                let mut pool_infos: Vec<arb_executor::PoolInfo> =
                    Vec::with_capacity(swap_pairs.len());
                let mut dlmm_margin1_by_leg: Vec<Option<Vec<i32>>> =
                    Vec::with_capacity(swap_pairs.len());
                let mut all_resolved = true;
                // [JX/M5 PROD 2026-04-27 PHASE H — G1 fix] Walk the **expanded**
                // path so each consecutive pair is a direct edge. The legacy
                // `selected.path` walk would hit synthetic edges with concat
                // pool_refs and always fall back to the stub (see comment block
                // at the call site of `expand_synthetic_path`).
                for i in 0..expanded_path.len().saturating_sub(1) {
                    let from = expanded_path[i] as usize;
                    let to = expanded_path[i + 1] as usize;
                    let (pool_ref, edge_type) = if let Some(lp) = leg_pool_override {
                        (lp[i].clone(), 1u8)
                    } else {
                        match graph.edge_info.get(&(from, to)) {
                            Some(ei) => (ei.pool_ref.clone(), ei.edge_type),
                            None => {
                                warn!(
                                    "[G1-DIAG] edge_info miss: cycle_id={} leg_idx={}/{} from={} to={} expanded_len={}",
                                    selected.id,
                                    i,
                                    expanded_path.len().saturating_sub(1),
                                    from,
                                    to,
                                    expanded_path.len(),
                                );
                                all_resolved = false;
                                break;
                            }
                        }
                    };
                    match snapshot_svc.get_pool_reserves(&pool_ref) {
                        Some(pr) => {
                            // [JX/M5 PROD 2026-04-27 PHASE H — H-2b fix]
                            // Some PoolReserves have `vault_a` or `vault_b`
                            // == None (DEX parser hasn't surfaced the vaults
                            // yet, or pool is a stub). `pool_info_from_pool_data`
                            // turns these into empty strings, which the
                            // downstream `Pubkey::from_str("")` interprets as
                            // `Invalid pubkey:` and crashes the message
                            // compile. Skip such cycles defensively until the
                            // snapshot layer always provides both vaults.
                            if pr.vault_a.is_none() || pr.vault_b.is_none() {
                                warn!(
                                    "[G1-DIAG] empty vaults: cycle_id={} leg_idx={}/{} pool_ref='{}' vault_a_present={} vault_b_present={}",
                                    selected.id,
                                    i,
                                    expanded_path.len().saturating_sub(1),
                                    pool_ref,
                                    pr.vault_a.is_some(),
                                    pr.vault_b.is_some(),
                                );
                                all_resolved = false;
                                break;
                            }
                            let mut pi = arb_executor::pool_info_from_pool_data(
                                &pr.pool_address,
                                &pr.pool_program,
                                pr.vault_a.as_deref(),
                                pr.vault_b.as_deref(),
                                &pr.dex,
                                &pr.token_a_mint,
                                &pr.token_b_mint,
                            );
                            let pool_key = arb_quote_exact::pda::from_b58(&pr.pool_address);
                            let cached_exact = exact_cache
                                .borrow()
                                .get(&pr.pool_address)
                                .and_then(|o| o.clone());
                            // Pre-compile Geyser race guard: if `AccountStore` already ingested a
                            // newer write slot for this pool during `[SIZE]`, `selected.leg_amounts_raw`
                            // is stale — skip immediately instead of hitting a guaranteed 6003/6036 revert.
                            if let (Some((_, _, sized_wr)), Some(pk)) = (&cached_exact, pool_key) {
                                let cur_wr = exact_store
                                    .as_ref()
                                    .and_then(|st| st.read().ok()?.last_write_slot_of(&pk));
                                if let Some(cw) = cur_wr {
                                    if cw > *sized_wr {
                                        info!(
                                            "[RACE-GUARD] skip cycle {}: pool {} mutated slot {} -> {} during [SIZE]",
                                            selected.id, pr.pool_address, sized_wr, cw
                                        );
                                        all_resolved = false;
                                        break;
                                    }
                                }
                            }
                            let raw = cached_exact
                                .as_ref()
                                .map(|(_, b, _)| b.clone())
                                .or_else(|| {
                                    pool_key.and_then(|k| {
                                        exact_store.as_ref()?.read().ok()?.get(&k).map(|d| d.to_vec())
                                    })
                                });
                            match raw {
                                Some(d) => {
                                    if pool_data_uses_token_2022(&pr.dex, &d) {
                                        warn!(
                                            "[TOKEN-2022] skip cycle {}: pool {} uses Token-2022 program in PoolState",
                                            selected.id, pool_ref
                                        );
                                        all_resolved = false;
                                        break;
                                    }
                                    pi.pool_data = d;
                                    pi.strict_initialized_arrays = true;
                                }
                                None => {
                                    warn!(
                                        "[DEX-CPI] no raw pool data: cycle_id={} leg_idx={} pool_ref='{}' — leg unresolved",
                                        selected.id, i, pool_ref,
                                    );
                                    all_resolved = false;
                                    break;
                                }
                            }
                            let mut margin1_arrays: Option<Vec<i32>> = None;
                            if pi.pool_program == arb_executor::dex_cpi::raydium_clmm::CLMM_PROGRAM {
                                if let Ok(sdk_pk) = pr.pool_address.parse() {
                                    let ext = arb_executor::dex_cpi::raydium_clmm::real::bitmap_extension_pda(&sdk_pk);
                                    let ext_key = arb_quote_exact::pda::from_b58(&ext.to_string());
                                    let exists = ext_key
                                        .map(|k| {
                                            exact_store
                                                .as_ref()
                                                .and_then(|st| st.read().ok().map(|st| st.get(&k).is_some()))
                                                .unwrap_or(false)
                                        })
                                        .unwrap_or(false);
                                    if exists {
                                        pi.clmm_bitmap_ext = Some(ext.to_string());
                                    }
                                }
                            } else if pi.pool_program == arb_executor::dex_cpi::meteora_dlmm::DLMM_PROGRAM {
                                if let Ok(sdk_pk) = pr.pool_address.parse() {
                                    let ext = arb_executor::dex_cpi::meteora_dlmm::real::bitmap_extension_pda(&sdk_pk);
                                    let ext_key = arb_quote_exact::pda::from_b58(&ext.to_string());
                                    let exists = ext_key.map(|k| {
                                        exact_store
                                            .as_ref()
                                            .and_then(|st| st.read().ok().map(|st| st.get(&k).is_some()))
                                            .unwrap_or(false)
                                    }).unwrap_or(false);
                                    if exists {
                                        pi.dlmm_bitmap_ext = Some(ext.to_string());
                                    }
                                }
                                // Task 1: Pass ALL `BinArray`s traversed by the local quote + up to 5 margin
                                // `BinArray`s in swap direction (with +1/+2 margin fallback if V0 > 1232B)
                                // so even extreme `va=250k` 3-5 array snapbacks never hit `3005`.
                                if let Some((ref ep, _, _)) = cached_exact {
                                    let leg_amt_in = selected
                                        .leg_amounts_raw
                                        .as_ref()
                                        .and_then(|v| v.get(i).copied())
                                        .unwrap_or(borrow_lamports);
                                    let swap_for_y = swap_pairs
                                        .get(i)
                                        .map(|(in_m, _)| in_m == &pr.token_a_mint)
                                        .unwrap_or(true);
                                    if let Some(Ok((_, arr5))) =
                                        ep.dlmm_resolve_swap_bin_arrays(leg_amt_in, swap_for_y, 5)
                                    {
                                        if let Some(Ok((_, arr1))) =
                                            ep.dlmm_resolve_swap_bin_arrays(leg_amt_in, swap_for_y, 1)
                                        {
                                            if arr1.len() < arr5.len() {
                                                margin1_arrays = Some(arr1);
                                            }
                                        }
                                        pi.dlmm_bin_arrays = arr5;
                                    }
                                }
                            }
                            dlmm_margin1_by_leg.push(margin1_arrays);
                            pool_infos.push(pi);
                        }
                        None => {
                            warn!(
                                "[G1-DIAG] snapshot miss: cycle_id={} leg_idx={}/{} from={} to={} edge_type={} pool_ref='{}'",
                                selected.id,
                                i,
                                expanded_path.len().saturating_sub(1),
                                from,
                                to,
                                edge_type,
                                pool_ref,
                            );
                            all_resolved = false;
                            break;
                        }
                    }
                }

                if all_resolved && pool_infos.len() == swap_pairs.len() {
                    // Re-derive PoolInfo bundle into ResolvedAccounts.
                    // We pass the kamino_static fields directly so the
                    // resolver does not re-derive PDAs.
                    let resolved = arb_executor::resolve_cycle_accounts(
                        &kamino_arc.user_authority,
                        &kamino_arc.reserve_liquidity_mint,
                        &kamino_arc.reserve,
                        &kamino_arc.reserve_source_liquidity,
                        &kamino_arc.reserve_liquidity_fee_receiver,
                        &swap_pairs,
                        &pool_infos,
                        tip_account,
                    );

                    match resolved.and_then(|r| {
                        arb_executor::extract_swap_bundles_from_plan(&tx_plan, &r)
                            .map(|(legs, accts)| (r, legs, accts))
                    }) {
                        Ok((resolved, swap_legs, mut swap_accts)) => {
                            use solana_sdk::address_lookup_table::AddressLookupTableAccount;
                            use solana_sdk::message::v0;
                            use solana_sdk::pubkey::Pubkey;
                            use std::collections::HashSet;

                            let fallback_kp_owned = if keypair_arc.is_none() && !kp_path.is_empty() {
                                solana_sdk::signer::keypair::read_keypair_file(kp_path)
                                    .map_err(|e| format!("keypair load: {e}"))
                                    .ok()
                            } else {
                                None
                            };
                            let kp_opt = keypair_arc.as_deref().or(fallback_kp_owned.as_ref());
                            let Some(kp_ref) = kp_opt else {
                                warn!("[JX/M2c-DRY] compile skipped: no valid keypair loaded");
                                continue;
                            };
                            let payer_pk = kp_ref.pubkey();
                            let payer_str = payer_pk.to_string();

                            let compile_t0 = Instant::now();
                            // Compile Direct-CPI instructions ONCE up front for both dry_run & live
                            // so lock counts, ALT candidates, and exact V0 wire bytes are 100% real.
                            let mut ixs = match arb_executor::tx_compiler::real::plan_to_instructions(
                                &tx_plan,
                                &resolved.kamino,
                                None,
                                &swap_legs,
                                &swap_accts,
                                tip_account,
                                &payer_pk,
                            ) {
                                Ok(v) => v,
                                Err(e) => {
                                    warn!(
                                        "[JX/M2c-DRY] plan_to_instructions failed: {}",
                                        redact_rpc_str(&e.to_string())
                                    );
                                    continue;
                                }
                            };

                            // Exact Agave cluster account-lock cap (`static + ALT-loaded <= 64`)
                            // before any on-chain ALT write (fixes P2-05 / V3-F06 false rejections).
                            let exact_locks = arb_executor::exact_ixs_account_locks(&payer_pk, &ixs);
                            if exact_locks > arb_executor::MAX_TX_ACCOUNT_LOCKS {
                                warn!(
                                    "[H-5] skip cycle {}: {} exact account locks > {}-key cluster cap (TooManyAccountLocks)",
                                    selected.id,
                                    exact_locks,
                                    arb_executor::MAX_TX_ACCOUNT_LOCKS,
                                );
                                continue;
                            }

                            // Exclude signers, invoked programs, Instructions Sysvar, and ALL tip recipients
                            // so Jito/BlockRazor tip transfers always remain inline in static `account_keys`.
                            let mut excluded_static_pks: HashSet<Pubkey> = HashSet::new();
                            excluded_static_pks.insert(solana_sdk::sysvar::instructions::id());
                            if let Ok(tpk) = tip_account.parse::<Pubkey>() {
                                excluded_static_pks.insert(tpk);
                            }
                            for t in &config.network.jito_tip_accounts {
                                if let Ok(tpk) = t.parse::<Pubkey>() {
                                    excluded_static_pks.insert(tpk);
                                }
                            }
                            if let Ok(br_tips) = blockrazor_tip_accounts.read() {
                                for t in br_tips.iter() {
                                    if let Ok(tpk) = t.parse::<Pubkey>() {
                                        excluded_static_pks.insert(tpk);
                                    }
                                }
                            }
                            let candidates = alt_candidates_from_ixs(&ixs, &excluded_static_pks);
                            alt_candidate_count = Some(candidates.len());

                            let (exact_no_alt_size, exact_no_alt_static) =
                                match v0::Message::try_compile(
                                    &payer_pk,
                                    &ixs,
                                    &[],
                                    solana_sdk::hash::Hash::default(),
                                ) {
                                    Ok(msg) => (
                                        arb_executor::exact_v0_message_size(&msg),
                                        msg.account_keys.len(),
                                    ),
                                    Err(e) => {
                                        warn!(
                                            "[JX/M2c-DRY] no-ALT v0 probe failed: {}",
                                            redact_rpc_str(&e.to_string())
                                        );
                                        continue;
                                    }
                                };
                            dry_exact_no_alt_size = Some(exact_no_alt_size);

                            let use_alt = exact_no_alt_size > arb_executor::MAX_TX_SIZE
                                || (config.execution.max_accounts_per_tx > 0
                                    && exact_no_alt_static > config.execution.max_accounts_per_tx)
                                || exact_locks >= arb_executor::alt_manager::ALT_USEFUL_THRESHOLD;

                            let alts_vec: Vec<AddressLookupTableAccount> = if use_alt
                                && config.execution.dry_run
                            {
                                let cand_set: HashSet<Pubkey> =
                                    candidates.iter().copied().collect();
                                let cached_all = {
                                    let mgr = alt_manager.read().await;
                                    let all = mgr.all_lookup_accounts();
                                    let covered: HashSet<Pubkey> = all
                                        .iter()
                                        .flat_map(|a| a.addresses.iter().copied())
                                        .collect();
                                    cand_set.iter().all(|pk| covered.contains(pk)).then_some(all)
                                };
                                match cached_all {
                                    Some(accts) if !accts.is_empty() => accts,
                                    _ => {
                                        dry_synthetic_alt_used = true;
                                        vec![AddressLookupTableAccount {
                                            key: Pubkey::from([0xA1u8; 32]),
                                            addresses: candidates.clone(),
                                        }]
                                    }
                                }
                            } else if use_alt {
                                let (all_lookup_accts, to_extend, has_room, has_existing): (
                                    Vec<AddressLookupTableAccount>,
                                    Vec<Pubkey>,
                                    bool,
                                    bool,
                                ) = {
                                    let mgr = alt_manager.read().await;
                                    let accts = mgr.all_lookup_accounts();
                                    let cached = mgr.all_cached_addresses();
                                    let diff: Vec<Pubkey> = candidates
                                        .iter()
                                        .filter(|pk| !cached.contains(&pk.to_string()))
                                        .copied()
                                        .collect();
                                    let room = mgr.has_room(&payer_str, diff.len());
                                    let has_active = mgr.get(&payer_str).is_some();
                                    (accts, diff, room, has_active)
                                };
                                if let Some((v0_size, static_accts)) = existing_alt_fits_v0(
                                    &payer_pk,
                                    &ixs,
                                    &all_lookup_accts,
                                    arb_executor::MAX_TX_SIZE,
                                    config.execution.max_accounts_per_tx,
                                ) {
                                    info!(
                                        "[JX/M3] Multi-ALT fast-path hit: tables={} v0_size={}B static_accts={} missing_cands={} (0ms / 0 SOL)",
                                        all_lookup_accts.len(),
                                        v0_size,
                                        static_accts,
                                        to_extend.len(),
                                    );
                                    all_lookup_accts
                                } else {
                                    // Task 1: If +2 DLMM margin bin_arrays pushed V0 past 1232B before ALT
                                    // compression, step down to +1 margin bin_array (keeping ALL traversed
                                    // bin_arrays + 1 margin!) so TX fits <= 1232B immediately.
                                    let mut trimmed_fits = None;
                                    if dlmm_margin1_by_leg.iter().any(|m| m.is_some()) {
                                        for (leg_i, m1_opt) in dlmm_margin1_by_leg.iter().enumerate() {
                                            if let Some(ref m1) = m1_opt {
                                                if let Some(acct) = swap_accts.get_mut(leg_i) {
                                                    acct.dlmm_bin_arrays = m1.clone();
                                                }
                                            }
                                        }
                                        if let Ok(trimmed_ixs) =
                                            arb_executor::tx_compiler::real::plan_to_instructions(
                                                &tx_plan,
                                                &resolved.kamino,
                                                None,
                                                &swap_legs,
                                                &swap_accts,
                                                tip_account,
                                                &payer_pk,
                                            )
                                        {
                                            if let Some((v0_s, st_a)) = existing_alt_fits_v0(
                                                &payer_pk,
                                                &trimmed_ixs,
                                                &all_lookup_accts,
                                                arb_executor::MAX_TX_SIZE,
                                                config.execution.max_accounts_per_tx,
                                            ) {
                                                ixs = trimmed_ixs;
                                                trimmed_fits = Some((v0_s, st_a));
                                            }
                                        }
                                    }
                                    if let Some((v0_size, static_accts)) = trimmed_fits {
                                        info!(
                                            "[JX/M3] Multi-ALT fast-path hit (+1 DLMM margin trim): tables={} v0_size={}B static_accts={}",
                                            all_lookup_accts.len(),
                                            v0_size,
                                            static_accts,
                                        );
                                        all_lookup_accts
                                    } else {
                                    // NEVER block the HFT hot loop on `ExtendLookupTable` (~800ms + 1 warmup slot).
                                    // Immediately fall through (`continue;`) to try the next runner-up in this tick,
                                    // and optionally spawn an off-hot-path background ALT extension ONLY when liquid
                                    // SOL strictly exceeds `min_alt_extend_balance_sol`.
                                    let needs_new_table = !has_existing || !has_room;
                                    let extend_vec: Vec<Pubkey> = if has_room {
                                        to_extend.clone()
                                    } else {
                                        candidates.clone()
                                    };
                                    let est_alt_cost_sol =
                                        arb_executor::estimate_alt_provisioning_cost_sol(
                                            needs_new_table,
                                            extend_vec.len(),
                                        );
                                    let min_floor = config
                                        .execution
                                        .min_alt_extend_balance_sol
                                        .max(config.risk.min_hub_balance_sol);
                                    if !config.execution.dry_run
                                        && !extend_vec.is_empty()
                                        && risk.balance() - est_alt_cost_sol >= min_floor
                                        && !alt_extend_inflight
                                            .swap(true, std::sync::atomic::Ordering::AcqRel)
                                    {
                                        if let Some(kp_bg) = keypair_arc.clone() {
                                            let rpc_bg = rpc_client_arc.clone();
                                            let mgr_arc = alt_manager.clone();
                                            let bal_cell = alt_balance_refresh.clone();
                                            let flag_bg = alt_extend_inflight.clone();
                                            let sidecar =
                                                crate::alt_state_sidecar_path(&config.risk.state_path);
                                            let hub_mint_str = config.hub.sol_mint.clone();
                                            tokio::spawn(async move {
                                                let snap = { mgr_arc.read().await.clone() };
                                                match arb_executor::alt_manager::real::ensure_alt_or_create(
                                                    &rpc_bg,
                                                    &snap,
                                                    &kp_bg,
                                                    &extend_vec,
                                                )
                                                .await
                                                {
                                                    Ok(updated) => {
                                                        let all_pks: Vec<String> = {
                                                            let mut w = mgr_arc.write().await;
                                                            w.insert(updated.clone());
                                                            w.all_records()
                                                                .iter()
                                                                .map(|r| r.table_pubkey.clone())
                                                                .collect()
                                                        };
                                                        let _ = arb_executor::AltManager::save_table_pubkeys(
                                                            &sidecar,
                                                            &all_pks,
                                                        );
                                                        if let Ok(wsol_pk) =
                                                            hub_mint_str.parse::<Pubkey>()
                                                        {
                                                            if let Ok(onchain) = arb_executor::confirmation::real::fetch_hub_balance_sol(
                                                                &rpc_bg,
                                                                &kp_bg.pubkey(),
                                                                &wsol_pk,
                                                            )
                                                            .await
                                                            {
                                                                if let Ok(mut g) = bal_cell.lock() {
                                                                    *g = Some(onchain);
                                                                }
                                                            }
                                                        }
                                                        info!(
                                                            "[JX/M3] async ALT extended off-hot-path (table={}, len={}, total_tables={})",
                                                            updated.table_pubkey,
                                                            updated.len,
                                                            all_pks.len(),
                                                        );
                                                    }
                                                    Err(e) => warn!(
                                                        "[JX/M3] async ALT extend failed: {}",
                                                        redact_rpc_str(&e.to_string())
                                                    ),
                                                }
                                                flag_bg.store(
                                                    false,
                                                    std::sync::atomic::Ordering::Release,
                                                );
                                            });
                                        } else {
                                            alt_extend_inflight
                                                .store(false, std::sync::atomic::Ordering::Release);
                                        }
                                    } else {
                                        warn!(
                                            "[JX/M3] skip cycle {}: multi-ALT ({} tables) still > 1232B (missing={} addrs, bal={:.5} SOL vs alt_floor={:.5}) — trying runner-up",
                                            selected.id,
                                            all_lookup_accts.len(),
                                            to_extend.len(),
                                            risk.balance(),
                                            min_floor,
                                        );
                                    }
                                    continue;
                                    }
                                }
                            } else {
                                tracing::debug!(
                                    "[JX/M3] no-alt path: locks={} exact_no_alt={}B",
                                    exact_locks,
                                    exact_no_alt_size,
                                );
                                Vec::new()
                            };

                            let recent_blockhash = if config.execution.dry_run {
                                solana_sdk::hash::Hash::default()
                            } else {
                                match get_cached_or_fresh_blockhash(
                                    &blockhash_cache,
                                    http_client,
                                    &config.effective_rpc_url(),
                                )
                                .await
                                {
                                    Ok(h) => h,
                                    Err(e) => {
                                        warn!(
                                            "[JX/M2c-DRY] blockhash fetch failed: {}",
                                            redact_rpc_str(&e)
                                        );
                                        continue;
                                    }
                                }
                            };

                            forensic_bundle = Some((swap_legs.clone(), swap_accts.clone(), ixs.clone()));
                            resign_context = Some((recent_blockhash, alts_vec.clone()));
                            match arb_executor::tx_compiler::real::compile_sign_encode_with_blockhash_and_alts(
                                ixs,
                                kp_ref,
                                recent_blockhash,
                                &alts_vec,
                            ) {
                                Ok(r) => {
                                    t_compile_us = compile_t0.elapsed().as_micros();
                                    dry_exact_with_alt_size = Some(r.tx_size_bytes);
                                    if config.execution.max_accounts_per_tx > 0
                                        && r.num_accounts > config.execution.max_accounts_per_tx
                                    {
                                        warn!(
                                            "[ACCOUNTS] skip cycle {}: {} static explicit accounts > max_accounts_per_tx={} (total locks={}, alts={})",
                                            selected.id,
                                            r.num_accounts,
                                            config.execution.max_accounts_per_tx,
                                            exact_locks,
                                            alts_vec.len(),
                                        );
                                        continue;
                                    }
                                    info!(
                                        "[JX/M2c-DRY] real TX compiled: {} bytes, {} ixs, static_accts={}, locks={}, sig={} (alts={})",
                                        r.tx_size_bytes,
                                        r.num_instructions,
                                        r.num_accounts,
                                        exact_locks,
                                        &r.signature[..r.signature.len().min(16)],
                                        alts_vec.len(),
                                    );
                                    real_signed = Some(r);

                                    if tip_account_owned.is_some()
                                        && !config.network.jito_tip_accounts.is_empty()
                                    {
                                        let fb_tip = &config.network.jito_tip_accounts[cur_tip_slot
                                            % config.network.jito_tip_accounts.len()];
                                        let fb_surplus =
                                            arb_executor::compute_min_last_leg_surplus_lamports(
                                                jito_tx_fee_lamports,
                                                dynamic_tip,
                                                cost_model.min_profit,
                                            );
                                        if let Ok(tx_plan_fb) =
                                            arb_executor::build_tx_plan_for_provider_with_guards(
                                                &swap_pairs,
                                                &leg_dex_types,
                                                borrow_lamports,
                                                dynamic_tip,
                                                fb_tip,
                                                cycle_cu_limit,
                                                &flash_provider_name,
                                                flash_fee_bps,
                                                arb_executor::solana_tx::WSOL_MINT,
                                                0, // Jito `bundleOnly=true` path uses CU price = 0
                                                fb_surplus,
                                                selected.leg_amounts_raw.as_deref(),
                                                true,
                                                config.execution.inline_close_wsol_ata,
                                            )
                                        {
                                            let ctx_fb = arb_executor::tx_compiler::real::SignContext {
                                                kamino_accounts: &resolved.kamino,
                                                solend_accounts: None,
                                                swap_legs: &swap_legs,
                                                swap_accts: &swap_accts,
                                                jito_tip_account: fb_tip,
                                                alts: &alts_vec,
                                            };
                                            match arb_executor::tx_compiler::real::compile_and_sign_real_with_blockhash(
                                                &tx_plan_fb,
                                                kp_ref,
                                                recent_blockhash,
                                                &ctx_fb,
                                            ) {
                                                Ok(rfb) => real_signed_fallback = Some(rfb),
                                                Err(e) => warn!(
                                                    "[F1] fallback-tip compile failed ({}): Jito fallback will use primary-tipped TX",
                                                    redact_rpc_str(&e.to_string())
                                                ),
                                            }
                                        }
                                    }
                                }
                                Err(e) => {
                                    warn!(
                                        "[JX/M2c-DRY] compile_sign_encode failed: {}",
                                        redact_rpc_str(&e.to_string())
                                    );
                                    if !config.execution.dry_run {
                                        continue;
                                    }
                                }
                            }
                        }
                        Err(e) => warn!(
                            "[JX/M2c-DRY] resolve/extract failed: {}",
                            redact_rpc_str(&e.to_string())
                        ),
                    }
                } else {
                    warn!(
                        "[JX/M2c-DRY] partial PoolInfo resolution ({}/{} legs); \
                         skipping real compile",
                        pool_infos.len(),
                        swap_pairs.len(),
                    );
                }
            }

            // [AUDIT-4 P0.4] `total_executed` is only incremented when the
            // dispatch accounting says the cycle provably executed.
            let count_this_cycle: bool;
            if config.execution.dry_run {
                let dry_no_alt = dry_exact_no_alt_size.unwrap_or_else(|| {
                    arb_executor::estimate_tx_size_no_alt(ix_accounts, ix_data_bytes)
                });
                let alt_coverable =
                    alt_candidate_count.unwrap_or_else(|| ix_accounts.saturating_sub(4));
                let dry_with_alt = dry_exact_with_alt_size.unwrap_or_else(|| {
                    arb_executor::estimate_tx_size_with_alt(
                        ix_accounts,
                        alt_coverable,
                        ix_data_bytes,
                    )
                });
                info!(
                    "[DRY] L={} | q={:.4} SOL | pnl={:+.6} SOL | gross={:+.6} SOL | ixs={} | accounts={} | \
                     flash_fee={} lamports | tip={} lamports | tx_fee={} lamports (cu_limit={} cu_price={}) | \
                     tx_size: no_alt={}B with_alt={}B max={}B fits_no_alt={} fits_with_alt={}",
                    selected.path.len().saturating_sub(1),
                    selected.quantity_sol,
                    real_net_sol,
                    selected.pnl_gross_sol,
                    tx_plan.instructions.len(),
                    ix_accounts,
                    tx_plan.flash_repay_amount - tx_plan.flash_borrow_amount,
                    dynamic_tip,
                    cycle_tx_fee_lamports,
                    cycle_cu_limit,
                    cycle_cu_price_micro,
                    dry_no_alt,
                    dry_with_alt,
                    arb_executor::MAX_TX_SIZE,
                    dry_no_alt <= arb_executor::MAX_TX_SIZE,
                    dry_with_alt <= arb_executor::MAX_TX_SIZE,
                );
                #[cfg(feature = "solana")]
                if config.execution.simulate_in_dry_run {
                    if let Some(ref r) = real_signed {
                        if dry_synthetic_alt_used
                            && dry_exact_no_alt_size.unwrap_or(usize::MAX)
                                > arb_executor::MAX_TX_SIZE
                        {
                            info!(
                                "[DRY-SIM] skipped RPC sim for synthetic-ALT dry-run TX ({} B -> {} B with ALT; no on-chain ALT in dry_run)",
                                dry_no_alt, r.tx_size_bytes
                            );
                        } else {
                            match simulate_signed_b64_http2(
                                http_client,
                                &config.effective_rpc_url(),
                                &r.base64_tx,
                                cycle_max_slot,
                                true,
                            )
                            .await
                            {
                                Ok(m) => info!(
                                    "[DRY-SIM] PASS sig={} ({} B) t_compile_us={} t_sim_ms={:.2} cu={:?}",
                                    &r.signature[..r.signature.len().min(16)],
                                    r.tx_size_bytes,
                                    t_compile_us,
                                    m.sim_ms,
                                    m.units_consumed,
                                ),
                                Err(e) => warn!(
                                    "[DRY-SIM] REVERT sig={}: {}",
                                    &r.signature[..r.signature.len().min(16)],
                                    redact_rpc_str(&e)
                                ),
                            }
                        }
                    }
                }
                // [`SYN-M04`] Claim pools intra-tick (`claimed_pools`) in dry-run,
                // without locking out hub pools across future ticks (`pool_tracker`
                // is reserved for real wire dispatches).
                let acct = dispatch_accounting(DispatchOutcome::DryRunCompleted);
                if acct.claim_pools {
                    gate_passed_this_tick += 1;
                    for p in &cycle_pools {
                        claimed_pools.insert(p.clone());
                    }
                }
                count_this_cycle = acct.count_executed;
                risk.record_simulated(real_net_sol);
                last_bundle_sent_ms = now_ms;
            } else {
                match real_signed {
                    Some(mut result) => {
                        let planned_channel = if is_observe_only {
                            if use_blockrazor_primary {
                                "observe-blockrazor"
                            } else if is_bundle_path {
                                "observe-jito_bundle"
                            } else {
                                "observe-non_bundle"
                            }
                        } else if use_blockrazor_primary {
                            "blockrazor"
                        } else if use_jito_bundle {
                            "jito_bundle"
                        } else {
                            "jito"
                        };
                        info!(
                            "[TX] Compiled: {} bytes, {} ixs, cu_limit={}, cu_price={}, tip={}, channel={}, sig={}",
                            result.tx_size_bytes,
                            result.num_instructions,
                            cycle_cu_limit,
                            cycle_cu_price_micro,
                            dynamic_tip,
                            planned_channel,
                            &result.signature[..result.signature.len().min(16)]
                        );
                        let opp_id = crate::capture_journal::next_opportunity_id(selected.id);
                        let detect_slot_val =
                            cycle_max_slot.unwrap_or_else(|| snapshot_svc.last_slot());
                        let cycle_mints_expanded: Vec<String> = expanded_path
                            .iter()
                            .filter_map(|&idx| mints_view.get(idx as usize).cloned())
                            .collect();
                        let mut sim_cu_used: Option<u64> = None;
                        #[cfg(feature = "solana")]
                        if need_http_sim {
                            match simulate_signed_b64_http2(
                                http_client,
                                &config.effective_rpc_url(),
                                &result.base64_tx,
                                cycle_max_slot,
                                false,
                            )
                            .await
                            {
                                Ok(m) => {
                                    t_sim_ms = m.sim_ms;
                                    sim_cu_used = m.units_consumed;
                                    if let Some(sim_cu) = m.units_consumed {
                                        let tight_cu = arb_executor::compute_sim_calibrated_cu_limit(
                                            sim_cu,
                                            config.execution.compute_unit_limit,
                                        );
                                        let tight_cu_price = if is_bundle_path {
                                            0u64
                                        } else {
                                            let raw_p = arb_executor::compute_non_bundle_cu_price_micro_lamports(
                                                gross_lamports,
                                                tight_cu,
                                                config.fees.priority_fee_micro_lamports,
                                                config.fees.priority_fee_profit_share_pct,
                                                config.fees.max_priority_fee_lamports,
                                                false,
                                            );
                                            let base_only = arb_executor::compute_tx_fee_lamports(
                                                config.fees.base_tx_fee_sol,
                                                0,
                                                0,
                                            );
                                            let max_prio =
                                                cycle_tx_fee_lamports.saturating_sub(base_only);
                                            let capped_micro = (max_prio as u128 * 1_000_000)
                                                / (tight_cu.max(1) as u128);
                                            (raw_p as u128).min(capped_micro) as u64
                                        };
                                        if let (Some((_, _, ref f_ixs)), Some((bh, ref alts))) =
                                            (&forensic_bundle, &resign_context)
                                        {
                                            let fallback_kp_resign = if keypair_arc.is_none()
                                                && !kp_path.is_empty()
                                            {
                                                solana_sdk::signer::keypair::read_keypair_file(kp_path).ok()
                                            } else {
                                                None
                                            };
                                            if let Some(kp_resign) =
                                                keypair_arc.as_deref().or(fallback_kp_resign.as_ref())
                                            {
                                                let mut resign_ixs = f_ixs.clone();
                                                let cb_prog = solana_sdk::compute_budget::id();
                                                for ix in &mut resign_ixs {
                                                    if ix.program_id == cb_prog {
                                                        if ix.data.first() == Some(&2) {
                                                            *ix = solana_sdk::compute_budget::ComputeBudgetInstruction::set_compute_unit_limit(tight_cu);
                                                        } else if ix.data.first() == Some(&3) {
                                                            *ix = solana_sdk::compute_budget::ComputeBudgetInstruction::set_compute_unit_price(tight_cu_price);
                                                        }
                                                    }
                                                }
                                                let resign_t0 = Instant::now();
                                                if let Ok(re_signed) = arb_executor::tx_compiler::real::compile_sign_encode_with_blockhash_and_alts(
                                                    resign_ixs,
                                                    kp_resign,
                                                    *bh,
                                                    alts,
                                                ) {
                                                    t_compile_us += resign_t0.elapsed().as_micros();
                                                    result = re_signed;
                                                    cycle_cu_limit = tight_cu;
                                                    cycle_cu_price_micro = tight_cu_price;
                                                    let final_fee = arb_executor::compute_tx_fee_lamports(
                                                        config.fees.base_tx_fee_sol,
                                                        cycle_cu_limit,
                                                        cycle_cu_price_micro,
                                                    );
                                                    real_net_sol = selected.pnl_gross_sol
                                                        - tip_sol
                                                        - (final_fee as f64 / 1_000_000_000.0);
                                                }
                                            }
                                        }
                                    }
                                    info!(
                                        "[SIM] PASS cycle={} slot={:?} cu_used={:?} cu_limit={} cu_price={} channel={} t_compile_us={} t_sim_ms={:.2} retry={}",
                                        selected.id,
                                        cycle_max_slot,
                                        sim_cu_used,
                                        cycle_cu_limit,
                                        cycle_cu_price_micro,
                                        planned_channel,
                                        t_compile_us,
                                        t_sim_ms,
                                        m.retried_min_context,
                                    );
                                }
                                Err(e) => {
                                    let sim_fail_ms = t0.elapsed().as_secs_f64() * 1000.0;
                                    if failed_sim_cooldown.len() >= 512 {
                                        failed_sim_cooldown.clear();
                                    }
                                    failed_sim_cooldown
                                        .insert(sim_cooldown_key.clone(), (cycle_max_slot, Instant::now()));
                                    if let Some((ref f_legs, ref f_accts, ref f_ixs)) = forensic_bundle {
                                        dump_forensic_sim_failure(
                                            selected.id,
                                            &cycle_raw_dexes,
                                            &redact_rpc_str(&e),
                                            cycle_max_slot,
                                            now_ts,
                                            exact_radius,
                                            exact_store.as_deref(),
                                            f_legs,
                                            f_accts,
                                            f_ixs,
                                        );
                                    }
                                    let redacted_err = redact_rpc_str(&e);
                                    let err_code = crate::capture_journal::extract_error_code(&redacted_err);
                                    let mut known_tips = config.network.jito_tip_accounts.clone();
                                    if let Ok(br_tips) = blockrazor_tip_accounts.read() {
                                        known_tips.extend(br_tips.iter().cloned());
                                    }
                                    let own_payer_str = keypair_arc
                                        .as_ref()
                                        .map(|k| solana_sdk::signer::Signer::pubkey(k.as_ref()).to_string())
                                        .unwrap_or_default();
                                    let fail_entry = crate::capture_journal::CaptureJournalEntry {
                                        id: opp_id,
                                        ts_ms: epoch_ms_now(),
                                        detect_slot: detect_slot_val,
                                        cycle: cycle_mints_expanded,
                                        pools: ordered_leg_pools.clone(),
                                        dexes: cycle_raw_dexes.clone(),
                                        size_sol: selected.quantity_sol,
                                        gross_sol: selected.pnl_gross_sol,
                                        expected_pnl_sol: real_net_sol,
                                        realized_pnl_sol: None,
                                        tip_lamports: dynamic_tip,
                                        cu_limit: cycle_cu_limit,
                                        cu_price_micro_lamports: cycle_cu_price_micro,
                                        cu_used: None,
                                        sim_result: "fail".to_string(),
                                        channel: planned_channel.to_string(),
                                        sig_or_bundle_id: result.signature.clone(),
                                        tx_signature: result.signature.clone(),
                                        sent: false,
                                        landed_slot: None,
                                        success: false,
                                        outcome: "sim_fail".to_string(),
                                        error_code: Some(err_code),
                                        latencies_ms: crate::capture_journal::CaptureLatenciesMs {
                                            detect_to_size_ms: t_detect_to_size_ms,
                                            size_ms: t_size_ms,
                                            compile_ms: t_compile_us as f64 / 1000.0,
                                            sim_ms: t_sim_ms,
                                            send_ms: 0.0,
                                            total_ms: sim_fail_ms,
                                        },
                                        competitor: None,
                                    };
                                    crate::capture_journal::spawn_competitor_lookup_and_append(
                                        config.execution.capture_journal_path.clone(),
                                        journal_lock.clone(),
                                        fail_entry,
                                        http_client.clone(),
                                        config.effective_rpc_url(),
                                        known_tips,
                                        own_payer_str,
                                        false,
                                    );
                                    warn!(
                                        "[SIM]{} pre-send check failed ({}) — cycle skipped, trying runner-up",
                                        if is_observe_only { " [OBS]" } else { "" },
                                        redacted_err
                                    );
                                    continue;
                                }
                            }
                        }

                        // Observation gate (`!config.execution.live_enabled || has_observe_only_dex`):
                        // Full exact quote + Multi-ALT V0 compile + Mainnet `simulateTransaction` +
                        // `SIM * 1.10` CU re-sign just ran; record journal + Sim PnL without broadcasting!
                        if is_observe_only {
                            if failed_sim_cooldown.len() >= 512 {
                                failed_sim_cooldown.clear();
                            }
                            failed_sim_cooldown
                                .insert(sim_cooldown_key.clone(), (cycle_max_slot, Instant::now()));
                            for p in &cycle_pools {
                                claimed_pools.insert(p.clone());
                            }
                            info!(
                                "[OBS-DEX] PASS cycle={} dexes={:?} q={:.6} SOL expected_pnl={:+.6} SOL gross={:+.6} SOL \
                                 v0_bytes={} cu_used={:?} cu_limit={} cu_price={} tip={} channel={} t_compile_us={} t_sim_ms={:.2} — observation mode (not broadcast)",
                                selected.id,
                                cycle_raw_dexes,
                                selected.quantity_sol,
                                real_net_sol,
                                selected.pnl_gross_sol,
                                result.tx_size_bytes,
                                sim_cu_used,
                                cycle_cu_limit,
                                cycle_cu_price_micro,
                                dynamic_tip,
                                planned_channel,
                                t_compile_us,
                                t_sim_ms,
                            );
                            #[cfg(feature = "solana")]
                            {
                                let obs_entry = crate::capture_journal::CaptureJournalEntry {
                                    id: opp_id,
                                    ts_ms: epoch_ms_now(),
                                    detect_slot: detect_slot_val,
                                    cycle: cycle_mints_expanded,
                                    pools: ordered_leg_pools.clone(),
                                    dexes: cycle_raw_dexes.clone(),
                                    size_sol: selected.quantity_sol,
                                    gross_sol: selected.pnl_gross_sol,
                                    expected_pnl_sol: real_net_sol,
                                    realized_pnl_sol: None,
                                    tip_lamports: dynamic_tip,
                                    cu_limit: cycle_cu_limit,
                                    cu_price_micro_lamports: cycle_cu_price_micro,
                                    cu_used: sim_cu_used,
                                    sim_result: "pass".to_string(),
                                    channel: planned_channel.to_string(),
                                    sig_or_bundle_id: result.signature.clone(),
                                    tx_signature: result.signature.clone(),
                                    sent: false,
                                    landed_slot: None,
                                    success: true,
                                    outcome: "observe_sim_pass".to_string(),
                                    error_code: None,
                                    latencies_ms: crate::capture_journal::CaptureLatenciesMs {
                                        detect_to_size_ms: t_detect_to_size_ms,
                                        size_ms: t_size_ms,
                                        compile_ms: t_compile_us as f64 / 1000.0,
                                        sim_ms: t_sim_ms,
                                        send_ms: 0.0,
                                        total_ms: t0.elapsed().as_secs_f64() * 1000.0,
                                    },
                                    competitor: None,
                                };
                                crate::capture_journal::append_journal_entry(
                                    &config.execution.capture_journal_path,
                                    &journal_lock,
                                    &obs_entry,
                                );
                            }
                            risk.record_simulated(real_net_sol);
                            continue;
                        }

                        let send_t0 = Instant::now();
                        // [AUDIT-4 P0.4] Pools are claimed and the cycle
                        // counted ONLY after the dispatch outcome is known —
                        // see `dispatch_accounting` below the submit match.
                        let (submit_outcome, via, submitted_sig): (Result<String, String>, &str, String) =
                            if let Some(br) = blockrazor.as_ref().filter(|_| use_blockrazor_primary) {
                                match br.send_transaction(&result.base64_tx).await {
                                    Ok(sig) => (Ok(sig), "blockrazor", result.signature.clone()),
                                    Err(e) if !is_blockrazor_definitely_not_accepted(&e) => {
                                        warn!(
                                            "[BLOCKRAZOR] ambiguous submit outcome ({}) — NOT falling back to Jito \
                                             (prevents double-execution); tracking primary signature {} for settlement",
                                            redact_rpc_str(&e.to_string()),
                                            result.signature
                                        );
                                        (
                                            Ok(result.signature.clone()),
                                            "blockrazor-ambiguous",
                                            result.signature.clone(),
                                        )
                                    }
                                    Err(e) => {
                                        // Primary TX was provably NOT accepted by BlockRazor;
                                        // fall back to Jito `sendBundle` ONLY if target slot leader
                                        // is a Jito validator and Jito bundle rate limit is ready.
                                        let can_fb_jito = config.execution.jito_bundle_enabled
                                            && jito_available
                                            && target_is_jito_leader
                                            && jito_rate_ok;
                                        let jito_fb_tx = can_fb_jito
                                            .then(|| {
                                                real_signed_fallback
                                                    .as_ref()
                                                    .or_else(|| tip_account_owned.is_none().then_some(&result))
                                            })
                                            .flatten();
                                        match jito_fb_tx {
                                            Some(rfb) => {
                                                warn!(
                                                    "[BLOCKRAZOR] submit rejected ({}) — falling back to Jito sendBundle",
                                                    redact_rpc_str(&e.to_string())
                                                );
                                                (
                                                    arb_network::submit_bundle(
                                                        http_client,
                                                        &config.network.jito_block_engine_url,
                                                        &config.network.jito_tip_accounts,
                                                        &rfb.base64_tx,
                                                        cur_tip_slot,
                                                    )
                                                    .await
                                                    .map_err(|je| redact_rpc_str(&je.to_string())),
                                                    "jito_bundle",
                                                    rfb.signature.clone(),
                                                )
                                            }
                                            None => {
                                                warn!(
                                                    "[BLOCKRAZOR] submit rejected ({}) and Jito bundle fallback unavailable — aborting fallback",
                                                    redact_rpc_str(&e.to_string())
                                                );
                                                continue;
                                            }
                                        }
                                    }
                                }
                            } else if use_jito_bundle {
                                (
                                    arb_network::submit_bundle(
                                        http_client,
                                        &config.network.jito_block_engine_url,
                                        &config.network.jito_tip_accounts,
                                        &result.base64_tx,
                                        cur_tip_slot,
                                    )
                                    .await
                                    .map_err(|e| redact_rpc_str(&e.to_string())),
                                    "jito_bundle",
                                    result.signature.clone(),
                                )
                            } else {
                                (
                                    submit_via_legacy(
                                        http_client,
                                        &config.network.jito_block_engine_url,
                                        &result.base64_tx,
                                    )
                                    .await,
                                    "jito",
                                    result.signature.clone(),
                                )
                            };

                        // [AUDIT-4 P0.4] Now that the dispatch outcome is
                        // known, apply the accounting: `Ok` (incl. the
                        // ambiguous BlockRazor path) = submitted → claim +
                        // count; `Err` = a relay send was attempted and
                        // failed → claim (anti double-execution) but no
                        // `total_executed`. `NotDispatched` paths already
                        // `continue`d above.
                        let outcome = match &submit_outcome {
                            Ok(_) => DispatchOutcome::SubmittedOk,
                            Err(_) => DispatchOutcome::SubmitErrAfterDispatch,
                        };
                        let acct = dispatch_accounting(outcome);
                        if acct.claim_pools {
                            gate_passed_this_tick += 1;
                            for p in &cycle_pools {
                                claimed_pools.insert(p.clone());
                            }
                            pool_tracker.mark_many_used(cycle_pools.clone());
                        }
                        count_this_cycle = acct.count_executed;

                        let t_send_ms = send_t0.elapsed().as_secs_f64() * 1000.0;
                        let total_exec_ms = t0.elapsed().as_secs_f64() * 1000.0;
                        match submit_outcome {
                            Ok(sig) => {
                                for m in &cycle_intermediate_mints {
                                    open_intermediate_ata_mints.insert(m.clone());
                                }
                                let relay_type = if via.starts_with("blockrazor") {
                                    arb_metrics::RelayType::Blockrazor
                                } else {
                                    arb_metrics::RelayType::Jito
                                };
                                arb_metrics::record_tx(relay_type, false, false);
                                info!(
                                    "[EXEC] ✓ TX submitted via {}: {} — awaiting confirmation \
                                     (expected_pnl={:+.6} gross={:+.6} cu_limit={} cu_price={} tip={} t_compile_us={} t_sim_ms={:.2} t_send_ms={:.2})",
                                    via, sig, real_net_sol, selected.pnl_gross_sol, cycle_cu_limit, cycle_cu_price_micro, dynamic_tip, t_compile_us, t_sim_ms, t_send_ms
                                );
                                #[cfg(feature = "solana")]
                                {
                                    let track_sig = if sig
                                        .parse::<solana_sdk::signature::Signature>()
                                        .is_ok()
                                    {
                                        sig.clone()
                                    } else {
                                        info!(
                                            "[CONFIRM] tracking {} bundle_id={} via tx signature {}",
                                            via, sig, submitted_sig
                                        );
                                        submitted_sig.clone()
                                    };
                                    let pending_entry = crate::capture_journal::CaptureJournalEntry {
                                        id: opp_id,
                                        ts_ms: epoch_ms_now(),
                                        detect_slot: detect_slot_val,
                                        cycle: cycle_mints_expanded,
                                        pools: ordered_leg_pools.clone(),
                                        dexes: cycle_raw_dexes.clone(),
                                        size_sol: selected.quantity_sol,
                                        gross_sol: selected.pnl_gross_sol,
                                        expected_pnl_sol: real_net_sol,
                                        realized_pnl_sol: None,
                                        tip_lamports: dynamic_tip,
                                        cu_limit: cycle_cu_limit,
                                        cu_price_micro_lamports: cycle_cu_price_micro,
                                        cu_used: sim_cu_used,
                                        sim_result: if need_http_sim {
                                            "pass".to_string()
                                        } else {
                                            "skipped_bundle".to_string()
                                        },
                                        channel: via.to_string(),
                                        sig_or_bundle_id: sig.clone(),
                                        tx_signature: track_sig.clone(),
                                        sent: true,
                                        landed_slot: None,
                                        success: false,
                                        outcome: "submitted_pending".to_string(),
                                        error_code: None,
                                        latencies_ms: crate::capture_journal::CaptureLatenciesMs {
                                            detect_to_size_ms: t_detect_to_size_ms,
                                            size_ms: t_size_ms,
                                            compile_ms: t_compile_us as f64 / 1000.0,
                                            sim_ms: t_sim_ms,
                                            send_ms: t_send_ms,
                                            total_ms: total_exec_ms,
                                        },
                                        competitor: None,
                                    };
                                    pending_journal.insert(track_sig.clone(), pending_entry);
                                    match arb_executor::confirmation::real::PendingTx::new(
                                        &track_sig,
                                        real_net_sol,
                                    ) {
                                        Some(p) => pending_txs.push(p),
                                        None => warn!(
                                            "[CONFIRM] unparseable signature '{}' — cannot settle; \
                                             not recorded",
                                            track_sig
                                        ),
                                    }
                                }
                                last_bundle_sent_ms = now_ms;
                                if via.starts_with("blockrazor") {
                                    last_br_sent_ms = now_ms;
                                } else {
                                    last_jito_sent_ms = now_ms;
                                }
                            }
                            Err(e) => {
                                let redacted_err = redact_rpc_str(&e);
                                if via == "jito_bundle" {
                                    last_jito_sent_ms = now_ms;
                                } else if via.starts_with("blockrazor") {
                                    last_br_sent_ms = now_ms;
                                }
                                #[cfg(feature = "solana")]
                                {
                                    let rej_entry = crate::capture_journal::CaptureJournalEntry {
                                        id: opp_id,
                                        ts_ms: epoch_ms_now(),
                                        detect_slot: detect_slot_val,
                                        cycle: cycle_mints_expanded,
                                        pools: ordered_leg_pools.clone(),
                                        dexes: cycle_raw_dexes.clone(),
                                        size_sol: selected.quantity_sol,
                                        gross_sol: selected.pnl_gross_sol,
                                        expected_pnl_sol: real_net_sol,
                                        realized_pnl_sol: Some(0.0),
                                        tip_lamports: dynamic_tip,
                                        cu_limit: cycle_cu_limit,
                                        cu_price_micro_lamports: cycle_cu_price_micro,
                                        cu_used: sim_cu_used,
                                        sim_result: if need_http_sim {
                                            "pass".to_string()
                                        } else {
                                            "skipped_bundle".to_string()
                                        },
                                        channel: via.to_string(),
                                        sig_or_bundle_id: submitted_sig.clone(),
                                        tx_signature: submitted_sig,
                                        sent: false,
                                        landed_slot: None,
                                        success: false,
                                        outcome: "submit_rejected".to_string(),
                                        error_code: Some(redacted_err.clone()),
                                        latencies_ms: crate::capture_journal::CaptureLatenciesMs {
                                            detect_to_size_ms: t_detect_to_size_ms,
                                            size_ms: t_size_ms,
                                            compile_ms: t_compile_us as f64 / 1000.0,
                                            sim_ms: t_sim_ms,
                                            send_ms: t_send_ms,
                                            total_ms: total_exec_ms,
                                        },
                                        competitor: None,
                                    };
                                    crate::capture_journal::append_journal_entry(
                                        &config.execution.capture_journal_path,
                                        &journal_lock,
                                        &rej_entry,
                                    );
                                }
                                warn!(
                                    "[EXEC] ✗ TX submission rejected via {} (no cost, no record): {}",
                                    via, redacted_err
                                );
                            }
                        }
                    }
                    None => {
                        warn!(
                            "[TX] cycle {} not submitted: no real signed TX available \
                             (unresolved pools or compile failed) — trying runner-up",
                            selected.id
                        );
                        continue;
                    }
                }
            }

            if count_this_cycle {
                total_executed += 1;
            }
        }

        // 5i. Status log (wall-clock >= 20 s)
        if last_status_log.elapsed() >= Duration::from_secs(20) {
            last_status_log = Instant::now();
            info!(
                "\n[STATUS] ── tick {} ──\n  Tokens:     {}\n  Pools:      {}\n  Candidates: {}\n  Executed:   {}\n  PnL:        {:+.6} SOL\n  Sim PnL:    {:+.6} SOL ({} cycles)\n  Balance:    {:.4} SOL\n  Win rate:   {:.1}%",
                tick_count,
                snapshot_svc.token_count(),
                snapshot_svc.pool_count(),
                total_candidates,
                total_executed,
                risk.total_pnl(),
                risk.sim_pnl(),
                risk.sim_cycles(),
                risk.balance(),
                risk.win_rate_pct(),
            );
        }

        // P5.4 (2026-04-28): record full-tick processing latency (excludes
        // sleep). Pairs with the `arb_metrics::record_latency` call inside
        // the empty-candidate early return so the dashboard sees every
        // active tick, regardless of whether it reached the solver.
        arb_metrics::record_latency(t0.elapsed().as_secs_f64() * 1000.0);
        pending_first_update = wait_for_geyser_or_fallback(interval, ys_rx, &mut shutdown_rx).await;
    }

    // [`SYN-M11`] Drain in-flight `pending_txs` on graceful shutdown (kill-switch
    // or SIGINT/SIGTERM) before persisting final `RiskManager` state so landed
    // PnL / revert fees from the final ticks are never orphaned.
    #[cfg(feature = "solana")]
    if !pending_txs.is_empty() && !config.execution.dry_run {
        let shutdown_tx_fee_sol = arb_executor::compute_tx_fee_lamports(
            config.fees.base_tx_fee_sol,
            config.execution.compute_unit_limit,
            config.fees.priority_fee_micro_lamports,
        ) as f64
            / 1_000_000_000.0;
        info!(
            "[SHUTDOWN] Draining {} in-flight transaction(s) before exit...",
            pending_txs.len()
        );
        let payer_pk = keypair_arc.as_ref().map(|k| k.pubkey());
        let mut known_tip_wallets = config.network.jito_tip_accounts.clone();
        if let Ok(br_tips) = blockrazor_tip_accounts.read() {
            known_tip_wallets.extend(br_tips.iter().cloned());
        }
        let drain_deadline = Instant::now() + Duration::from_secs(5);
        while !pending_txs.is_empty() && Instant::now() < drain_deadline {
            settle_pending_txs_once(
                &mut pending_txs,
                &mut pending_journal,
                &config.execution.capture_journal_path,
                &journal_lock,
                http_client,
                &config.effective_rpc_url(),
                &known_tip_wallets,
                &rpc_client_arc,
                payer_pk.as_ref(),
                keypair_arc.as_deref(),
                config.risk.min_hub_balance_sol,
                &mut revert_window,
                risk,
                shutdown_tx_fee_sol,
                &config.risk.state_path,
            )
            .await;
            if pending_txs.is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        if !pending_txs.is_empty() {
            warn!(
                "[SHUTDOWN] {} pending tx(s) still unsettled after 5s drain window",
                pending_txs.len()
            );
        }
    }

    snapshot_svc.flush_decimals_store();
    save_risk_state(risk, &config.risk.state_path);
    Ok(())
}

/// [`SYN-F08`] Self-contained secret scrubber for RPC URLs and `reqwest` /
/// `solana_client` error strings. Masks query/header credentials (`api-key=`,
/// `api_key=`, `apikey=`, `token=`, `x-token=`, `access_token=`, `key=`,
/// `secret=`, `password=`), URL basic-auth userinfo (`scheme://user:pass@`),
/// and `ak_...` / `server_...` bearer prefixes to `<REDACTED>`.
pub(crate) fn redact_rpc_str(input: &str) -> String {
    const KEYS: &[&str] = &[
        "api-key=",
        "api_key=",
        "apikey=",
        "x-token=",
        "access_token=",
        "token=",
        "secret=",
        "password=",
        "key=",
    ];
    let is_delim = |c: char| {
        c.is_whitespace()
            || matches!(
                c,
                '&' | '#' | '\'' | '"' | ')' | ']' | '}' | '>' | ',' | ';'
            )
    };

    // Pass 1: scrub `scheme://user:pass@host`
    let mut s = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(pos) = rest.find("://") {
        let after_scheme = pos + 3;
        s.push_str(&rest[..after_scheme]);
        let tail = &rest[after_scheme..];
        let authority_end = tail
            .find(|c: char| c == '/' || c == '?' || c == '#' || is_delim(c))
            .unwrap_or(tail.len());
        let authority = &tail[..authority_end];
        if let Some(at_idx) = authority.rfind('@') {
            s.push_str("<REDACTED>@");
            s.push_str(&authority[at_idx + 1..]);
            rest = &tail[authority_end..];
        } else {
            rest = tail;
        }
    }
    s.push_str(rest);

    // Pass 2: case-insensitive query/param value scrubbing
    let mut current = s;
    for &pat in KEYS {
        let mut out = String::with_capacity(current.len());
        let lower = current.to_ascii_lowercase();
        let mut cursor = 0usize;
        while let Some(rel) = lower[cursor..].find(pat) {
            let match_start = cursor + rel;
            // Ensure boundary before `key=` / `token=` so words like `monkey=` or `api-key=` don't false-match
            let boundary_ok = match_start == 0 || {
                let prev = current[..match_start].chars().next_back().unwrap_or(' ');
                !prev.is_ascii_alphanumeric() && prev != '-' && prev != '_'
            };
            let val_start = match_start + pat.len();
            if !boundary_ok || current[val_start..].starts_with("<REDACTED>") {
                out.push_str(&current[cursor..val_start]);
                cursor = val_start;
                continue;
            }
            out.push_str(&current[cursor..val_start]);
            let val_tail = &current[val_start..];
            let val_len = val_tail.find(is_delim).unwrap_or(val_tail.len());
            out.push_str("<REDACTED>");
            cursor = val_start + val_len;
        }
        out.push_str(&current[cursor..]);
        current = out;
    }

    // Pass 3: scrub standalone `ak_<token>` / `server_<token>` prefixes
    for prefix in ["ak_", "server_"] {
        let mut out = String::with_capacity(current.len());
        let mut cursor = 0usize;
        while let Some(rel) = current[cursor..].find(prefix) {
            let start = cursor + rel;
            let boundary_ok = start == 0 || {
                let prev = current[..start].chars().next_back().unwrap_or(' ');
                !prev.is_ascii_alphanumeric() && prev != '_'
            };
            let after = start + prefix.len();
            let tok_len = current[after..]
                .find(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-')
                .unwrap_or(current.len() - after);
            if boundary_ok && tok_len >= 8 {
                out.push_str(&current[cursor..start]);
                out.push_str("<REDACTED>");
                cursor = after + tok_len;
            } else {
                out.push_str(&current[cursor..after]);
                cursor = after;
            }
        }
        out.push_str(&current[cursor..]);
        current = out;
    }

    current
}

/// [`SYN-H02`] Static denylist of known Token-2022 / transfer-fee / transfer-hook
/// mints that must fail closed on classic SPL Direct-CPI routes until Token-2022
/// ATA derivation + `TransferFeeConfig` netting are wired end-to-end.
pub(crate) fn is_known_token2022_or_transfer_fee_mint(mint: &str) -> bool {
    matches!(
        mint,
        "2b1kV6DkPAnxd5ixfnxCpjxmKwqjjaYmCZfHsFu24GXo" // PYUSD (Token-2022 + TransferFeeConfig)
            | "2zMMhcVQEXDtdE6vsFS7S7D5oUodfJHE8vd1gnBouauv" // PENGU (Token-2022)
            | "CKfatsPMUf8SkiURsDXs7eK6GWb4Jsd6UDbs7twMCWxo" // BERN (Token-2022 transfer fee)
            | "2u1tszSeqZ3qBWF3uNGPFc8TzMk2tdiwknnRMWGWjGWH" // USDG (Token-2022)
            | "HeLp6NuQkmYB4pYWo2zYs22mESHXPQYzXbB8n4V98jwC" // AI16Z (Token-2022)
    )
}

/// [`SYN-H02`] Inspect raw pool bytes for embedded Token-2022 token-program IDs
/// (e.g. Raydium CPMM `token_0_program` @232 and `token_1_program` @264).
#[cfg_attr(not(feature = "solana"), allow(dead_code))]
pub(crate) fn pool_data_uses_token_2022(dex: &str, pool_data: &[u8]) -> bool {
    const TOKEN_2022_BYTES: [u8; 32] = [
        6, 221, 246, 225, 238, 117, 143, 222, 24, 66, 93, 188, 228, 108, 205, 218, 182, 26, 252,
        77, 131, 185, 13, 39, 254, 189, 249, 40, 216, 161, 139, 252,
    ];
    if dex == "raydium_cpmm" && pool_data.len() >= 296 {
        return pool_data[232..264] == TOKEN_2022_BYTES
            || pool_data[264..296] == TOKEN_2022_BYTES;
    }
    false
}

/// O(1) non-blocking lookup against the background-refreshed 64-slot leader
/// schedule cache (`"?"` on cold/stale cache miss).
fn lookup_cached_slot_leader(
    cache: &std::sync::RwLock<Option<(u64, Vec<String>)>>,
    slot: u64,
) -> String {
    if let Ok(guard) = cache.read() {
        if let Some((base_slot, ref leaders)) = *guard {
            if slot >= base_slot {
                if let Some(leader) = leaders.get((slot - base_slot) as usize) {
                    return leader.clone();
                }
            }
        }
    }
    "?".to_string()
}

/// [`SYN-H04`] Return a cached recent blockhash (< 20 s old) without blocking
/// the Tokio worker, falling back to an async `get_latest_blockhash` fetch
/// when the cache is cold or stale (never holding a lock across `.await`).
#[cfg(feature = "solana")]
async fn fetch_blockhash_http2(
    client: &reqwest::Client,
    rpc_url: &str,
) -> Result<solana_sdk::hash::Hash, String> {
    arb_metrics::count_rpc(arb_metrics::RpcMethod::GetLatestBlockhash);
    let payload = serde_json::json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "getLatestBlockhash",
        "params": [{ "commitment": "confirmed" }]
    });
    let resp = client
        .post(rpc_url)
        .json(&payload)
        .send()
        .await
        .map_err(|e| format!("getLatestBlockhash http2: {}", redact_rpc_str(&e.to_string())))?;
    let val: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| format!("getLatestBlockhash json: {}", redact_rpc_str(&e.to_string())))?;
    if let Some(err) = val.get("error") {
        return Err(format!("getLatestBlockhash rpc err: {}", redact_rpc_str(&err.to_string())));
    }
    let bh_str = val
        .pointer("/result/value/blockhash")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "getLatestBlockhash missing result.value.blockhash".to_string())?;
    bh_str
        .parse::<solana_sdk::hash::Hash>()
        .map_err(|e| format!("getLatestBlockhash parse: {e}"))
}

#[cfg(feature = "solana")]
async fn fetch_sysvar_clock_unix_ts_http2(
    client: &reqwest::Client,
    rpc_url: &str,
) -> Result<i64, String> {
    use base64::Engine as _;
    arb_metrics::count_rpc(arb_metrics::RpcMethod::Other);
    let payload = serde_json::json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "getAccountInfo",
        "params": [
            "SysvarC1ock11111111111111111111111111111111",
            { "encoding": "base64", "commitment": "processed" }
        ]
    });
    let resp = client
        .post(rpc_url)
        .json(&payload)
        .send()
        .await
        .map_err(|e| format!("SysvarClock http2: {}", redact_rpc_str(&e.to_string())))?;
    let val: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| format!("SysvarClock json: {}", redact_rpc_str(&e.to_string())))?;
    if let Some(err) = val.get("error") {
        return Err(format!("SysvarClock rpc err: {}", redact_rpc_str(&err.to_string())));
    }
    let b64 = val
        .pointer("/result/value/data/0")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "SysvarClock missing data[0]".to_string())?;
    let raw = base64::engine::general_purpose::STANDARD
        .decode(b64)
        .map_err(|e| format!("SysvarClock b64: {e}"))?;
    if raw.len() < 40 {
        return Err(format!("SysvarClock short data len={}", raw.len()));
    }
    let ts_bytes: [u8; 8] = raw[32..40]
        .try_into()
        .map_err(|_| "SysvarClock slice".to_string())?;
    Ok(i64::from_le_bytes(ts_bytes))
}

#[cfg(feature = "solana")]
async fn fetch_rent_exemption_165_http2(
    client: &reqwest::Client,
    rpc_url: &str,
) -> Result<u64, String> {
    arb_metrics::count_rpc(arb_metrics::RpcMethod::Other);
    let payload = serde_json::json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "getMinimumBalanceForRentExemption",
        "params": [165]
    });
    let resp = client
        .post(rpc_url)
        .json(&payload)
        .send()
        .await
        .map_err(|e| format!("getMinimumBalanceForRentExemption http2: {}", redact_rpc_str(&e.to_string())))?;
    let val: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| format!("getMinimumBalanceForRentExemption json: {}", redact_rpc_str(&e.to_string())))?;
    if let Some(err) = val.get("error") {
        return Err(format!(
            "getMinimumBalanceForRentExemption rpc err: {}",
            redact_rpc_str(&err.to_string())
        ));
    }
    val.get("result")
        .and_then(|v| v.as_u64())
        .ok_or_else(|| "missing rent exemption result".to_string())
}

#[cfg(feature = "solana")]
async fn get_cached_or_fresh_blockhash(
    cache: &std::sync::RwLock<Option<(solana_sdk::hash::Hash, Instant)>>,
    http_client: &reqwest::Client,
    rpc_url: &str,
) -> Result<solana_sdk::hash::Hash, String> {
    {
        if let Ok(guard) = cache.read() {
            if let Some((hash, fetched_at)) = *guard {
                if fetched_at.elapsed() < Duration::from_secs(20) {
                    return Ok(hash);
                }
            }
        }
    }
    let fresh = fetch_blockhash_http2(http_client, rpc_url).await?;
    if let Ok(mut guard) = cache.write() {
        *guard = Some((fresh, Instant::now()));
    }
    Ok(fresh)
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct SimMetrics {
    pub sim_ms: f64,
    pub units_consumed: Option<u64>,
    pub retried_min_context: bool,
}

#[allow(dead_code)]
pub(crate) fn should_skip_failed_sim(
    entry: Option<&(Option<u64>, Instant)>,
    cycle_max_slot: Option<u64>,
    now: Instant,
) -> bool {
    let Some(&(prev_slot, prev_at)) = entry else {
        return false;
    };
    let elapsed = now.saturating_duration_since(prev_at);
    if elapsed < Duration::from_millis(400) {
        return true;
    }
    cycle_max_slot.is_some() && prev_slot == cycle_max_slot && elapsed < Duration::from_secs(5)
}

#[cfg(feature = "solana")]
async fn simulate_signed_b64_http2(
    client: &reqwest::Client,
    rpc_url: &str,
    base64_tx: &str,
    min_context_slot: Option<u64>,
    replace_recent_blockhash: bool,
) -> Result<SimMetrics, String> {
    let t0 = Instant::now();
    let cfg = serde_json::json!({
        "encoding": "base64",
        "sigVerify": false,
        "replaceRecentBlockhash": replace_recent_blockhash,
        "commitment": "processed"
    });
    let mut retried_min_context = false;
    for attempt in 0..3 {
        let mut req_cfg = cfg.clone();
        // On attempt 0..=1, pin `minContextSlot = cycle_max_slot` when provided.
        // Note: `edge.erpc.global` rewrites upstream Solana `-32016 MinContextSlotNotReached`
        // into `-32000` (`erpcCode: "ERPC_UPSTREAM_ERROR"`). When our 2ms Geyser hot-path
        // outruns the HTTP RPC pool by ~10ms, attempt 1 retries after 10ms with `minContextSlot`,
        // and attempt 2 falls back to `commitment: "processed"` without `minContextSlot`
        // (100% safe because on-chain chained `min_return` guards revert `0x1e` on stale state).
        if attempt < 2 {
            if let Some(slot) = min_context_slot.filter(|&s| s > 0) {
                req_cfg["minContextSlot"] = serde_json::json!(slot);
            }
        }
        let payload = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "simulateTransaction",
            "params": [base64_tx, req_cfg]
        });

        arb_metrics::count_rpc(arb_metrics::RpcMethod::SimulateTransaction);
        let resp = client
            .post(rpc_url)
            .json(&payload)
            .send()
            .await
            .map_err(|e| format!("simulate http2: {}", redact_rpc_str(&e.to_string())))?;
        let val: serde_json::Value = resp
            .json()
            .await
            .map_err(|e| format!("simulate json: {}", redact_rpc_str(&e.to_string())))?;

        if let Some(err_obj) = val.get("error").filter(|v| !v.is_null()) {
            let code = err_obj.get("code").and_then(|c| c.as_i64()).unwrap_or(0);
            if (code == -32016 || code == -32000) && attempt < 2 {
                retried_min_context = true;
                if attempt == 0 {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
                continue;
            }
            return Err(format!(
                "simulate rpc error ({}): {}",
                code,
                redact_rpc_str(&err_obj.to_string())
            ));
        }

        let value = val
            .pointer("/result/value")
            .ok_or_else(|| "simulate missing result.value".to_string())?;
        if let Some(sim_err) = value.get("err").filter(|v| !v.is_null()) {
            let log_tail = value
                .get("logs")
                .and_then(|l| l.as_array())
                .filter(|logs| !logs.is_empty())
                .map(|logs| {
                    let tail: Vec<&str> = logs
                        .iter()
                        .rev()
                        .take(3)
                        .rev()
                        .filter_map(|s| s.as_str())
                        .collect();
                    format!(" logs=[{}]", tail.join(" | "))
                })
                .unwrap_or_default();
            return Err(format!("simulated revert: {sim_err}{log_tail}"));
        }
        let units_consumed = value.get("unitsConsumed").and_then(|u| u.as_u64());
        return Ok(SimMetrics {
            sim_ms: t0.elapsed().as_secs_f64() * 1000.0,
            units_consumed,
            retried_min_context,
        });
    }
    Err("simulate MinContextSlotNotReached after retry".to_string())
}

#[cfg(feature = "solana")]
#[allow(clippy::too_many_arguments)]
fn dump_forensic_sim_failure(
    cycle_id: usize,
    raw_dexes: &[String],
    sim_error: &str,
    slot_quoted: Option<u64>,
    now_ts_used: i64,
    exact_radius: i32,
    exact_store: Option<&std::sync::RwLock<arb_quote_exact::store::AccountStore>>,
    swap_legs: &[arb_executor::SwapLeg],
    swap_accts: &[arb_executor::DexRouterSwapAccounts],
    ixs: &[solana_sdk::instruction::Instruction],
) {
    use base64::Engine as _;
    use std::io::Write as _;
    static DUMP_COUNT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    if DUMP_COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed) >= 40 {
        return;
    }
    let Some(store_lock) = exact_store else { return };
    let (store_max_slot, store_watermark_slot, legs_json) = {
        let Ok(mut st) = store_lock.write() else { return };
        let max_s = st.max_slot();
        let wm_s = st.watermark_slot();
        let mut out_legs = Vec::with_capacity(swap_legs.len());
        for (i, leg) in swap_legs.iter().enumerate() {
            let dex_str = raw_dexes.get(i).cloned().unwrap_or_default();
            let pool_b64 = swap_accts
                .get(i)
                .map(|a| base64::engine::general_purpose::STANDARD.encode(&a.pool_data))
                .unwrap_or_default();
            let pk_opt = arb_quote_exact::pda::from_b58(&leg.pool_address);
            let wr_slot = pk_opt.and_then(|k| st.last_write_slot_of(&k));
            let ver_slot = pk_opt.and_then(|k| st.verified_slot_of(&k));
            let mut arr_dumps = Vec::new();
            if let (Some(v), Some(pk)) = (arb_quote_exact::store::Venue::from_dex(&dex_str), pk_opt) {
                let _ = st.wanted_keys_with_bitmap_depth(v, &pk, exact_radius, 5);
                // Collect held/absent array keys for this pool
                let mut cand_arrs: Vec<arb_quote_exact::pda::Pubkey> = Vec::new();
                if v == arb_quote_exact::store::Venue::MeteoraDlmm && swap_accts.get(i).is_some_and(|a| a.pool_data.len() >= 80) {
                    let active = i32::from_le_bytes(swap_accts[i].pool_data[76..80].try_into().unwrap());
                    let cur = i64::from(arb_quote_exact::dlmm::bin_id_to_bin_array_index(active));
                    for k in -exact_radius..=exact_radius {
                        if let Some(ak) = arb_quote_exact::pda::dlmm_bin_array(&pk, cur + i64::from(k)) {
                            cand_arrs.push(ak);
                        }
                    }
                    if let Some(ext_k) = arb_quote_exact::pda::dlmm_bitmap_extension(&pk) {
                        cand_arrs.push(ext_k);
                    }
                } else if v == arb_quote_exact::store::Venue::Whirlpool && swap_accts.get(i).is_some_and(|a| a.pool_data.len() >= 85) {
                    let ts = u16::from_le_bytes(swap_accts[i].pool_data[41..43].try_into().unwrap());
                    let tick = i32::from_le_bytes(swap_accts[i].pool_data[81..85].try_into().unwrap());
                    let cur = arb_quote_exact::whirlpool::WhirlpoolPool::array_start_index(tick, ts);
                    let stride = 88i32.saturating_mul(i32::from(ts));
                    for k in -exact_radius..=exact_radius {
                        if let Some(ak) = arb_quote_exact::pda::whirlpool_tick_array(&pk, cur.saturating_add(k.saturating_mul(stride))) {
                            cand_arrs.push(ak);
                        }
                    }
                }
                for ak in cand_arrs {
                    let b58 = arb_quote_exact::pda::b58(&ak);
                    let a_wr = st.last_write_slot_of(&ak);
                    let a_ver = st.verified_slot_of(&ak);
                    let a_b64 = st
                        .get(&ak)
                        .map(|b| base64::engine::general_purpose::STANDARD.encode(b))
                        .unwrap_or_default();
                    arr_dumps.push((b58, a_wr, a_ver, a_b64));
                }
            }
            let matching_ix_accts: Vec<String> = ixs
                .iter()
                .find(|ix| ix.accounts.iter().any(|m| m.pubkey.to_string() == leg.pool_address))
                .map(|ix| ix.accounts.iter().map(|m| m.pubkey.to_string()).collect())
                .unwrap_or_default();
            out_legs.push(serde_json::json!({
                "leg_idx": i,
                "dex": dex_str,
                "pool_address": leg.pool_address,
                "input_mint": leg.input_mint,
                "output_mint": leg.output_mint,
                "amount_in": leg.amount_in,
                "min_return": leg.min_return,
                "store_pool_write_slot": wr_slot,
                "store_pool_verified_slot": ver_slot,
                "store_pool_b64": pool_b64,
                "store_arrays": arr_dumps,
                "ix_accounts": matching_ix_accts,
            }));
        }
        (max_s, wm_s, out_legs)
    };
    let rec = serde_json::json!({
        "ts_utc": format!("{}", epoch_ms_now()),
        "cycle_id": cycle_id,
        "sim_error": sim_error,
        "slot_quoted": slot_quoted,
        "store_max_slot": store_max_slot,
        "store_watermark_slot": store_watermark_slot,
        "now_ts_used": now_ts_used,
        "legs": legs_json,
    });
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open("forensic_sim_failures.jsonl")
    {
        let _ = writeln!(f, "{}", rec);
    }
}

#[cfg(feature = "solana")]
async fn fetch_jito_validators_http2(
    client: &reqwest::Client,
) -> Result<std::collections::HashSet<String>, String> {
    let resp = client
        .get("https://kobe.mainnet.jito.network/api/v1/validators")
        .header(reqwest::header::USER_AGENT, "solana-arb/0.1")
        .timeout(Duration::from_secs(5))
        .send()
        .await
        .map_err(|e| format!("kobe validators http: {}", redact_rpc_str(&e.to_string())))?;
    let status = resp.status();
    if !status.is_success() {
        return Err(format!("kobe validators status {status}"));
    }
    let val: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| format!("kobe validators json: {}", redact_rpc_str(&e.to_string())))?;
    let arr = val
        .get("validators")
        .and_then(|v| v.as_array())
        .ok_or_else(|| "kobe validators missing array".to_string())?;
    let mut set = std::collections::HashSet::with_capacity(arr.len());
    for item in arr {
        if item.get("running_jito").and_then(|b| b.as_bool()) == Some(true) {
            if let Some(id) = item.get("identity_account").and_then(|s| s.as_str()) {
                if !id.is_empty() {
                    set.insert(id.to_string());
                }
            }
        }
    }
    if set.is_empty() {
        return Err("kobe validators returned 0 active Jito validators".to_string());
    }
    Ok(set)
}

/// [`SYN-M11`] Single non-blocking settlement sweep over `pending_txs`, shared
/// between the per-tick housekeeping loop and graceful shutdown drain.
#[cfg(feature = "solana")]
#[allow(clippy::too_many_arguments)]
async fn settle_pending_txs_once(
    pending_txs: &mut Vec<arb_executor::confirmation::real::PendingTx>,
    pending_journal: &mut std::collections::HashMap<
        String,
        crate::capture_journal::CaptureJournalEntry,
    >,
    journal_path: &str,
    journal_lock: &std::sync::Arc<std::sync::Mutex<()>>,
    http_client: &reqwest::Client,
    rpc_url: &str,
    known_tip_wallets: &[String],
    rpc_client_arc: &solana_client::nonblocking::rpc_client::RpcClient,
    payer_pk: Option<&solana_sdk::pubkey::Pubkey>,
    payer_kp: Option<&solana_sdk::signer::keypair::Keypair>,
    min_hub_balance_sol: f64,
    revert_window: &mut std::collections::VecDeque<bool>,
    risk: &mut arb_gate::RiskManager,
    base_tx_fee_sol: f64,
    risk_state_path: &str,
) {
    use arb_executor::confirmation::real::{
        fetch_realized_delta_sol, maybe_unwrap_wsol_if_native_low, probe_status_with_slot,
        SigVerdict,
    };
    let own_payer_str = payer_pk.map(|p| p.to_string()).unwrap_or_default();
    let mut still_open: Vec<arb_executor::confirmation::real::PendingTx> =
        Vec::with_capacity(pending_txs.len());
    let mut unwrap_checked = false;
    for tx in pending_txs.drain(..) {
        let (verdict, landed_slot) = probe_status_with_slot(rpc_client_arc, &tx.sig).await;
        match verdict {
            SigVerdict::Pending if !tx.expired() => still_open.push(tx),
            SigVerdict::Pending => {
                warn!(
                    "[CONFIRM] tx {} expired with no status — never landed, \
                     zero cost (expected_pnl={:+.6} was NOT credited)",
                    tx.sig_str, tx.expected_pnl
                );
                if let Some(mut j_entry) = pending_journal.remove(&tx.sig_str) {
                    j_entry.landed_slot = None;
                    j_entry.realized_pnl_sol = Some(0.0);
                    j_entry.success = false;
                    j_entry.outcome = "expired_not_landed".to_string();
                    j_entry.error_code = Some("NotLanded".to_string());
                    crate::capture_journal::spawn_competitor_lookup_and_append(
                        journal_path.to_string(),
                        journal_lock.clone(),
                        j_entry,
                        http_client.clone(),
                        rpc_url.to_string(),
                        known_tip_wallets.to_vec(),
                        own_payer_str.clone(),
                        true,
                    );
                }
            }
            v @ (SigVerdict::ConfirmedOk | SigVerdict::ConfirmedErr(_)) => {
                let failed = matches!(v, SigVerdict::ConfirmedErr(_));
                let err_code_opt = match &v {
                    SigVerdict::ConfirmedErr(s) => {
                        Some(crate::capture_journal::extract_error_code(s))
                    }
                    _ => None,
                };
                let realized = match payer_pk {
                    Some(pk) => {
                        fetch_realized_delta_sol(
                            rpc_client_arc,
                            &tx.sig,
                            pk,
                            arb_config::SOL_MINT,
                        )
                        .await
                    }
                    None => Err("no keypair — cannot attribute delta".into()),
                };
                let action = classify_settlement_attempt(
                    failed,
                    tx.expired(),
                    payer_pk.is_some(),
                    realized.as_ref().copied().map_err(String::as_str),
                    base_tx_fee_sol,
                );
                if matches!(action, SettlementAction::RequeueForMeta) {
                    tracing::debug!(
                        "[CONFIRM] tx {} status ok at Processed before confirmed meta indexed — requeuing",
                        tx.sig_str
                    );
                    still_open.push(tx);
                    continue;
                }
                arb_metrics::METRICS.record_tx_confirmed(failed);
                revert_window.push_back(failed);
                if revert_window.len() > 20 {
                    revert_window.pop_front();
                }
                let mut settled_pnl_opt: Option<f64> = None;
                match action {
                    SettlementAction::FinalizeRealized(delta) => {
                        settled_pnl_opt = Some(delta);
                        info!(
                            "[CONFIRM] tx {} settled at slot {:?}: realized={:+.6} SOL (expected={:+.6})",
                            tx.sig_str, landed_slot, delta, tx.expected_pnl
                        );
                        arb_metrics::record_profit((delta * 1_000_000_000.0).round() as i64);
                        risk.record_cycle(delta, risk.balance() + delta);
                        save_risk_state(risk, risk_state_path);
                    }
                    SettlementAction::FinalizeRevertFallbackFee(loss) => {
                        settled_pnl_opt = Some(loss);
                        let err_msg = realized.err().unwrap_or_default();
                        warn!(
                            "[CONFIRM] tx {} reverted at slot {:?}, meta unread ({}); recording -base_fee {} SOL",
                            tx.sig_str,
                            landed_slot,
                            redact_rpc_str(&err_msg),
                            base_tx_fee_sol
                        );
                        arb_metrics::record_profit((loss * 1_000_000_000.0).round() as i64);
                        risk.record_cycle(loss, risk.balance() + loss);
                        save_risk_state(risk, risk_state_path);
                    }
                    SettlementAction::FinalizeExpiredUnknown => {
                        let err_msg = realized.err().unwrap_or_default();
                        warn!(
                            "[CONFIRM] tx {} confirmed at slot {:?} but meta unread after TTL: {} — realized PnL unknown",
                            tx.sig_str,
                            landed_slot,
                            redact_rpc_str(&err_msg)
                        );
                    }
                    SettlementAction::RequeueForMeta => unreachable!(),
                }
                if let Some(mut j_entry) = pending_journal.remove(&tx.sig_str) {
                    j_entry.landed_slot = landed_slot;
                    j_entry.realized_pnl_sol = settled_pnl_opt;
                    j_entry.success = !failed && settled_pnl_opt.unwrap_or(0.0) > 0.0;
                    j_entry.outcome = if failed {
                        "landed_reverted".to_string()
                    } else {
                        "landed_ok".to_string()
                    };
                    j_entry.error_code = err_code_opt;
                    if failed {
                        crate::capture_journal::spawn_competitor_lookup_and_append(
                            journal_path.to_string(),
                            journal_lock.clone(),
                            j_entry,
                            http_client.clone(),
                            rpc_url.to_string(),
                            known_tip_wallets.to_vec(),
                            own_payer_str.clone(),
                            true,
                        );
                    } else {
                        crate::capture_journal::append_journal_entry(
                            journal_path,
                            journal_lock,
                            &j_entry,
                        );
                    }
                }
                if !failed && !unwrap_checked {
                    unwrap_checked = true;
                    if let Some(kp) = payer_kp {
                        match maybe_unwrap_wsol_if_native_low(
                            rpc_client_arc,
                            kp,
                            min_hub_balance_sol.max(0.15),
                        )
                        .await
                        {
                            Ok(Some(sig)) => info!(
                                "[UNWRAP] Swept accumulated wSOL back to Native SOL: sig={}",
                                sig
                            ),
                            Ok(None) => {}
                            Err(e) => warn!("[UNWRAP] failed: {}", redact_rpc_str(&e)),
                        }
                    }
                }
            }
        }
    }
    *pending_txs = still_open;
}

/// Best-effort risk-state persist — a write failure must never abort
/// the hot loop, only surface once per call site via WARN.
fn save_risk_state(risk: &arb_gate::RiskManager, path: &str) {
    if path.is_empty() {
        return;
    }
    if let Err(e) = risk.save_state(std::path::Path::new(path)) {
        warn!("[RISK] state persist failed ({}): {}", path, e);
    }
}

async fn wait_for_geyser_or_fallback(
    interval: std::time::Duration,
    ys_rx: &mut mpsc::Receiver<PoolUpdate>,
    shutdown_rx: &mut tokio::sync::watch::Receiver<bool>,
) -> Option<PoolUpdate> {
    if *shutdown_rx.borrow() {
        return None;
    }
    tokio::select! {
        maybe_msg = ys_rx.recv() => {
            if maybe_msg.is_some() {
                // Coalesce sibling slot accounts (4 ms window on colocated Frankfurt gRPC) before scanning.
                tokio::time::sleep(Duration::from_millis(4)).await;
            }
            maybe_msg
        }
        _ = tokio::time::sleep(interval) => None,
        _ = shutdown_rx.changed() => None,
    }
}

/// Returns `true` ONLY when `BlockrazorError` proves the transaction was NOT
/// accepted or broadcast by BlockRazor, making Jito fallback safe against
/// double-execution. Delegates to [`arb_network::BlockrazorError::is_definitely_not_accepted`].
fn is_blockrazor_definitely_not_accepted(err: &arb_network::BlockrazorError) -> bool {
    err.is_definitely_not_accepted()
}

/// Legacy submission path: direct Jito `sendTransaction` with bundleOnly
/// revert protection. Shared by the `[blockrazor] enabled=off` path and
/// by the BlockRazor fallback arm.
async fn submit_via_legacy(
    http_client: &reqwest::Client,
    jito_url: &str,
    base64_tx: &str,
) -> Result<String, String> {
    arb_network::send_transaction(http_client, jito_url, base64_tx, true)
        .await
        .map_err(|e| redact_rpc_str(&e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redact_rpc_str_masks_query_keys_userinfo_and_tokens() {
        let s = "https://rpc.example.invalid/?api-key=DEMO_KEY_01&commitment=processed";
        let r = redact_rpc_str(s);
        assert_eq!(
            r,
            "https://rpc.example.invalid/?api-key=<REDACTED>&commitment=processed"
        );
        assert!(!r.contains("DEMO_KEY_01"));

        let err = "error sending request for url (https://rpc.example.invalid?apikey=DEMO_KEY_99): connection timed out";
        let r2 = redact_rpc_str(err);
        assert!(r2.contains("?apikey=<REDACTED>): connection timed out"), "{r2}");
        assert!(!r2.contains("DEMO_KEY_99"));

        let basic = "rest:https://backup_user:DEMO_PASS@s3.example.invalid/repo";
        let r3 = redact_rpc_str(basic);
        assert!(!r3.contains("DEMO_PASS"), "{r3}");
        assert!(r3.contains("<REDACTED>@s3.example.invalid/repo"), "{r3}");
    }

    #[test]
    fn token2022_pool_and_mint_guards_reject_t22() {
        assert!(is_known_token2022_or_transfer_fee_mint(
            "2b1kV6DkPAnxd5ixfnxCpjxmKwqjjaYmCZfHsFu24GXo"
        ));
        assert!(!is_known_token2022_or_transfer_fee_mint(arb_config::SOL_MINT));

        let mut cpmm_bytes = vec![0u8; 637];
        assert!(!pool_data_uses_token_2022("raydium_cpmm", &cpmm_bytes));
        cpmm_bytes[232..264].copy_from_slice(&[
            6, 221, 246, 225, 238, 117, 143, 222, 24, 66, 93, 188, 228, 108, 205, 218, 182, 26,
            252, 77, 131, 185, 13, 39, 254, 189, 249, 40, 216, 161, 139, 252,
        ]);
        assert!(pool_data_uses_token_2022("raydium_cpmm", &cpmm_bytes));
    }

    #[test]
    fn blockrazor_definite_vs_ambiguous_rejection_classification() {
        assert!(is_blockrazor_definitely_not_accepted(
            &arb_network::BlockrazorError::Config("bad".into())
        ));
        assert!(is_blockrazor_definitely_not_accepted(
            &arb_network::BlockrazorError::NoTipAccounts
        ));
        assert!(is_blockrazor_definitely_not_accepted(
            &arb_network::BlockrazorError::BadResponse {
                status: 400,
                body: "bad request".into()
            }
        ));
        assert!(is_blockrazor_definitely_not_accepted(
            &arb_network::BlockrazorError::BadResponse {
                status: 429,
                body: "rate limited".into()
            }
        ));
        // Ambiguous HTTP statuses & malformed responses MUST return false (no double-send!):
        for status in [408u16, 502, 503, 504] {
            assert!(!is_blockrazor_definitely_not_accepted(
                &arb_network::BlockrazorError::BadResponse {
                    status,
                    body: "gateway timeout".into()
                }
            ));
        }
        assert!(!is_blockrazor_definitely_not_accepted(
            &arb_network::BlockrazorError::Malformed("eof".into())
        ));
    }

    #[test]
    fn bug_class_a_gross_tip_non_inverted_gate_and_min_return_invariants() {
        // End-to-end invariant check for Bug Class A1..A4 at 58.03% tip share:
        let gross_sol = 0.050_000; // 50_000_000 lamports gross above flash repay
        let cu_limit = 800_000u32;
        let cu_price_micro = 5_000u64; // 4_000 lamports priority fee
        let tx_fee_lamports =
            arb_executor::compute_tx_fee_lamports(0.000_005, cu_limit, cu_price_micro);
        assert_eq!(tx_fee_lamports, 9_000);
        let tx_fee_sol = tx_fee_lamports as f64 / 1e9;

        let tip_floor = arb_network::TipFloor::default(); // p75 = 36_000 lamports
        let dynamic_tip = arb_network::calculate_dynamic_tip(
            gross_sol,
            58.03,
            &tip_floor,
            40_000,
        );
        // A2: Tip is 58.03% of GROSS (29_015_000 lamports), NOT 24.35% double-deducted!
        assert_eq!(dynamic_tip, 29_015_000);
        let tip_sol = dynamic_tip as f64 / 1e9;

        // A3: Non-inverted net PnL = gross - tip - tx_fee = +0.020976 SOL > min_profit
        // (note tip_sol = 0.029015 > real_net_sol = 0.020976, so old `tip + base >= net` falsely rejected!)
        let min_profit_sol = 0.000_100;
        let real_net_sol = gross_sol - tip_sol - tx_fee_sol;
        assert!(tip_sol > real_net_sol);
        assert!(real_net_sol > min_profit_sol);
        let sized_net =
            arb_solver::sizing::net_after_costs(gross_sol, tx_fee_sol, tip_floor.p75_sol, 0.5803);
        assert!((real_net_sol - sized_net).abs() < 1e-12);

        // A4: Last-leg wSOL min_return = repay + tx_fee + tip + min_profit
        let borrow = 10_000_000_000u64;
        let surplus = arb_executor::compute_min_last_leg_surplus_lamports(
            tx_fee_lamports,
            dynamic_tip,
            min_profit_sol,
        );
        let pairs = vec![
            (arb_executor::solana_tx::WSOL_MINT.to_string(), "USDC".to_string()),
            ("USDC".to_string(), arb_executor::solana_tx::WSOL_MINT.to_string()),
        ];
        let plan = arb_executor::build_tx_plan_for_provider_with_dex(
            &pairs,
            &[],
            borrow,
            dynamic_tip,
            "TipAcct111111111111111111111111111111111111",
            cu_limit,
            arb_executor::KAMINO_PROVIDER_NAME,
            arb_executor::KAMINO_FEE_BPS,
            arb_executor::solana_tx::WSOL_MINT,
            cu_price_micro,
            surplus,
            Some(&[borrow, 1_500_000_000]),
        )
        .unwrap();
        let expected_out_last = plan.flash_repay_amount + (gross_sol * 1e9).round() as u64;
        let last_min_return = plan
            .instructions
            .iter()
            .filter_map(|ix| match ix {
                arb_executor::TxInstruction::DexRouterSwap { min_return, .. } => Some(*min_return),
                _ => None,
            })
            .last()
            .unwrap();
        assert!(expected_out_last >= last_min_return);
        assert_eq!(
            last_min_return,
            plan.flash_repay_amount + tx_fee_lamports + dynamic_tip + 100_000
        );
    }

    /// [AUDIT-4 P0.4] `dispatch_accounting` is the single source of truth
    /// for when a cycle's pools may be claimed and when it counts as
    /// executed — a relay rejection must never claim pools, and a failed
    /// submit must never count as executed.
    #[test]
    fn dispatch_accounting_matrix() {
        use super::{dispatch_accounting, DispatchOutcome};
        let a = dispatch_accounting(DispatchOutcome::DryRunCompleted);
        assert!(a.claim_pools && a.count_executed);
        let a = dispatch_accounting(DispatchOutcome::SubmittedOk);
        assert!(a.claim_pools && a.count_executed);
        // Relay send attempted but errored: claim (anti double-execution)
        // but do NOT count an execution that provably didn't happen.
        let a = dispatch_accounting(DispatchOutcome::SubmitErrAfterDispatch);
        assert!(a.claim_pools && !a.count_executed);
        let a = dispatch_accounting(DispatchOutcome::NotDispatched);
        assert!(!a.claim_pools && !a.count_executed);
    }

    /// [AUDIT-4 P2.1] ALT candidates: signers and invoked program ids are
    /// excluded; duplicates collapse; a program passed only as an account
    /// meta IS a candidate unless it is also invoked elsewhere in the tx.
    #[test]
    #[cfg(feature = "solana")]
    fn alt_candidates_exclude_signers_and_program_ids() {
        use solana_sdk::instruction::{AccountMeta, Instruction};
        use solana_sdk::pubkey::Pubkey;
        let prog_a = Pubkey::new_unique();
        let prog_b = Pubkey::new_unique();
        let signer = Pubkey::new_unique();
        let plain = Pubkey::new_unique();
        let dup = Pubkey::new_unique();
        let token_program_meta = Pubkey::new_unique(); // meta-only program
        let excluded_tip = Pubkey::new_unique();
        let mut excluded = std::collections::HashSet::new();
        excluded.insert(excluded_tip);
        let ixs = vec![
            Instruction {
                program_id: prog_a,
                accounts: vec![
                    AccountMeta::new(signer, true),
                    AccountMeta::new_readonly(plain, false),
                    AccountMeta::new(dup, false),
                    AccountMeta::new_readonly(token_program_meta, false),
                    AccountMeta::new_readonly(prog_b, false), // prog_b as meta
                    AccountMeta::new(excluded_tip, false),
                ],
                data: vec![],
            },
            Instruction {
                program_id: prog_b, // prog_b invoked here → excluded
                accounts: vec![
                    AccountMeta::new(dup, false), // duplicate
                    AccountMeta::new_readonly(plain, false),
                    AccountMeta::new_readonly(signer, false), // non-signer meta of signer (like ATA owner) → excluded
                ],
                data: vec![],
            },
        ];
        let cands = alt_candidates_from_ixs(&ixs, &excluded);
        assert!(cands.contains(&plain));
        assert!(cands.contains(&dup));
        assert!(cands.contains(&token_program_meta));
        assert!(!cands.contains(&excluded_tip));
        assert!(!cands.contains(&signer));
        assert!(!cands.contains(&prog_a));
        assert!(!cands.contains(&prog_b));
        assert_eq!(cands.len(), 3);
        // Order-stable: first-seen order preserved.
        assert_eq!(cands, vec![plain, dup, token_program_meta]);
    }

    #[test]
    fn leader_cache_lookup_returns_slot_without_blocking() {
        let cache = std::sync::RwLock::new(Some((
            1000u64,
            vec!["LeaderA".to_string(), "LeaderB".to_string()],
        )));
        assert_eq!(lookup_cached_slot_leader(&cache, 1000), "LeaderA");
        assert_eq!(lookup_cached_slot_leader(&cache, 1001), "LeaderB");
        assert_eq!(lookup_cached_slot_leader(&cache, 1002), "?");
        assert_eq!(lookup_cached_slot_leader(&cache, 999), "?");
    }

    #[test]
    fn evaluate_credit_guard_enforces_unlimited_soft_and_hard_thresholds() {
        assert_eq!(evaluate_credit_guard(5_000_000, 0), CreditGuardVerdict::Normal);
        assert_eq!(evaluate_credit_guard(0, 1_000_000), CreditGuardVerdict::Normal);
        assert_eq!(evaluate_credit_guard(799_999, 1_000_000), CreditGuardVerdict::Normal);
        assert_eq!(evaluate_credit_guard(800_000, 1_000_000), CreditGuardVerdict::SoftThrottle);
        assert_eq!(evaluate_credit_guard(999_999, 1_000_000), CreditGuardVerdict::SoftThrottle);
        assert_eq!(evaluate_credit_guard(1_000_000, 1_000_000), CreditGuardVerdict::HardStop);
        assert_eq!(evaluate_credit_guard(1_200_000, 1_000_000), CreditGuardVerdict::HardStop);
    }

    #[test]
    fn settlement_requeues_confirmed_ok_when_meta_not_yet_indexed() {
        // Processed status arrives before getTransaction(confirmed) indexes meta:
        // MUST requeue instead of orphaning PnL + wSOL unwrap!
        assert_eq!(
            classify_settlement_attempt(false, false, true, Err("tx not found"), 0.000_005),
            SettlementAction::RequeueForMeta
        );
        // Once getTransaction(confirmed) returns meta, finalize exact realized delta:
        assert_eq!(
            classify_settlement_attempt(false, false, true, Ok(0.021_500), 0.000_005),
            SettlementAction::FinalizeRealized(0.021_500)
        );
        // Reverted TX with unread meta records -base_tx_fee_sol immediately:
        assert_eq!(
            classify_settlement_attempt(true, false, true, Err("tx not found"), 0.000_005),
            SettlementAction::FinalizeRevertFallbackFee(-0.000_005)
        );
        // Expired TX with unread meta stops polling cleanly:
        assert_eq!(
            classify_settlement_attempt(false, true, true, Err("tx not found"), 0.000_005),
            SettlementAction::FinalizeExpiredUnknown
        );
    }

    #[test]
    fn paced_rpc_allows_warmup_then_enforces_steady_interval() {
        let warmup = Duration::from_secs(8);
        let steady = Duration::from_secs(300);
        // Warmup dispatches (< 3) fire after warmup interval:
        assert!(!should_dispatch_paced_rpc(Duration::from_secs(7), 0, 3, warmup, steady));
        assert!(should_dispatch_paced_rpc(Duration::from_secs(8), 0, 3, warmup, steady));
        assert!(should_dispatch_paced_rpc(Duration::from_secs(8), 2, 3, warmup, steady));
        // Once warmup exhausted (dispatches >= 3), steady interval applies:
        assert!(!should_dispatch_paced_rpc(Duration::from_secs(60), 3, 3, warmup, steady));
        assert!(should_dispatch_paced_rpc(Duration::from_secs(300), 3, 3, warmup, steady));
    }

    #[test]
    fn combined_steady_rpc_ceiling_stays_under_270k_daily_budget() {
        let dec_calls_per_day = 86_400 / DECIMALS_STEADY_INTERVAL_SECS;
        let exact_calls_per_day = 86_400 / EXACT_FETCH_STEADY_INTERVAL_SECS;
        let max_daily_credits = (dec_calls_per_day + exact_calls_per_day) * 420;
        assert!(
            max_daily_credits <= 270_000,
            "steady-state RPC credit ceiling {max_daily_credits}/day exceeds 270k target"
        );
    }

    #[test]
    fn merge_priority_exact_keys_preserves_order_dedups_and_caps() {
        let mut pending = vec!["old_a".into(), "shared".into(), "old_b".into(), "old_c".into()];
        let hot_want = vec!["hot_1".into(), "shared".into(), "hot_2".into(), "hot_1".into()];
        merge_priority_exact_keys(&mut pending, hot_want, 5);
        assert_eq!(pending, vec!["hot_1", "shared", "hot_2", "old_a", "old_b"]);

        merge_priority_exact_keys(&mut pending, vec!["z".into()], 2);
        assert_eq!(pending, vec!["z", "hot_1"]);

        merge_priority_exact_keys(&mut pending, vec!["a".into()], 0);
        assert!(pending.is_empty());
    }

    #[test]
    fn urgent_cold_start_respects_interval_and_hourly_cap() {
        assert!(!should_dispatch_urgent_cold_start(
            Duration::from_secs(4),
            0,
            EXACT_FETCH_URGENT_INTERVAL_SECS,
            EXACT_FETCH_URGENT_MAX_PER_HOUR,
        ));
        assert!(should_dispatch_urgent_cold_start(
            Duration::from_secs(5),
            0,
            EXACT_FETCH_URGENT_INTERVAL_SECS,
            EXACT_FETCH_URGENT_MAX_PER_HOUR,
        ));
        assert!(should_dispatch_urgent_cold_start(
            Duration::from_secs(60),
            29,
            EXACT_FETCH_URGENT_INTERVAL_SECS,
            EXACT_FETCH_URGENT_MAX_PER_HOUR,
        ));
        assert!(!should_dispatch_urgent_cold_start(
            Duration::from_secs(60),
            30,
            EXACT_FETCH_URGENT_INTERVAL_SECS,
            EXACT_FETCH_URGENT_MAX_PER_HOUR,
        ));
    }

    #[cfg(feature = "solana")]
    #[test]
    fn alt_candidates_includes_explicit_clmm_observation_key() {
        use solana_sdk::pubkey::Pubkey;
        use std::collections::HashSet;
        use std::str::FromStr;

        // Real legacy CLMM pool 8sLbNZoA1cfnvMJLPfp98ZLAnFSYCFApfJKMbiXNLwxj
        // whose PoolState[201..233] stores 3MsJXVvievxA... (NOT the PDA caNpYLaj...).
        let pool = Pubkey::from_str("8sLbNZoA1cfnvMJLPfp98ZLAnFSYCFApfJKMbiXNLwxj").unwrap();
        let explicit_obs =
            Pubkey::from_str("3MsJXVvievxAbsM8541sJ1rW1M5x6aQ7G4p1Q7xM1Z1q").unwrap_or_else(|_| Pubkey::new_unique());
        let payer = Pubkey::new_unique();
        let m0 = Pubkey::new_unique();
        let m1 = Pubkey::new_unique();
        let mut pdata = vec![0u8; arb_executor::dex_cpi::raydium_clmm::off::POOL_LEN];
        pdata[9..41].copy_from_slice(Pubkey::new_unique().as_ref());
        pdata[73..105].copy_from_slice(m0.as_ref());
        pdata[105..137].copy_from_slice(m1.as_ref());
        pdata[137..169].copy_from_slice(Pubkey::new_unique().as_ref());
        pdata[169..201].copy_from_slice(Pubkey::new_unique().as_ref());
        pdata[201..233].copy_from_slice(explicit_obs.as_ref());
        pdata[arb_executor::dex_cpi::raydium_clmm::off::TICK_SPACING
            ..arb_executor::dex_cpi::raydium_clmm::off::TICK_SPACING + 2]
            .copy_from_slice(&1u16.to_le_bytes());
        let word8 = arb_executor::dex_cpi::raydium_clmm::off::TICK_ARRAY_BITMAP + 64;
        pdata[word8..word8 + 8].copy_from_slice(&1u64.to_le_bytes());

        let ata_in = Pubkey::new_unique();
        let ata_out = Pubkey::new_unique();
        let ix = arb_executor::dex_cpi::raydium_clmm::real::swap_ix_bounded(
            &pool, &pdata, &payer, &m0, &m1, &ata_in, &ata_out, 10_000, 1, None,
        )
        .unwrap();
        let excluded = HashSet::from([payer]);
        let cands = alt_candidates_from_ixs(&[ix], &excluded);
        assert!(
            cands.contains(&explicit_obs),
            "ALT candidates must include explicit PoolState[201..233] observation_key"
        );
    }

    #[test]
    fn exact_fetch_dedup_pruning_and_warmup_progression() {
        let mut store = arb_quote_exact::store::AccountStore::new();
        let k_held = [1u8; 32];
        let k_absent = [2u8; 32];
        let k_inflight = [3u8; 32];
        let k_needed = [4u8; 32];

        store.upsert(k_held, 100, &[1u8; 8]);
        store.mark_absent(k_absent);

        let inflight =
            std::collections::HashSet::from([arb_quote_exact::pda::b58(&k_inflight)]);
        let mut pending = vec![
            arb_quote_exact::pda::b58(&k_held),
            arb_quote_exact::pda::b58(&k_absent),
            arb_quote_exact::pda::b58(&k_inflight),
            arb_quote_exact::pda::b58(&k_needed),
        ];
        prune_exact_pending_keys(&mut pending, &store, &inflight);
        assert_eq!(pending, vec![arb_quote_exact::pda::b58(&k_needed)]);

        // Warmup requires packing >= 80 keys at short interval, OR flushes on 25s timer.
        assert!(!should_dispatch_exact_paced(
            Duration::from_secs(10),
            12,
            0,
        ));
        assert!(should_dispatch_exact_paced(
            Duration::from_secs(EXACT_FETCH_WARMUP_INTERVAL_SECS),
            EXACT_FETCH_PACK_TARGET_KEYS,
            0,
        ));
        assert!(should_dispatch_exact_paced(
            Duration::from_secs(EXACT_FETCH_WARMUP_MAX_WAIT_SECS),
            1,
            0,
        ));
        // Past warmup burst, steady 180s interval applies even on >= 80 pending keys.
        assert!(!should_dispatch_exact_paced(
            Duration::from_secs(60),
            90,
            EXACT_FETCH_WARMUP_BURST,
        ));
        assert!(should_dispatch_exact_paced(
            Duration::from_secs(EXACT_FETCH_STEADY_INTERVAL_SECS),
            1,
            EXACT_FETCH_WARMUP_BURST,
        ));
    }

    #[test]
    fn failed_sim_cooldown_blocks_duplicate_slot_and_expires() {
        let t0 = Instant::now();
        let entry = (Some(420_000_000), t0);
        // Immediate duplicate within 400ms blocked even on new slot:
        assert!(should_skip_failed_sim(
            Some(&entry),
            Some(420_000_001),
            t0 + Duration::from_millis(100),
        ));
        // Same slot within 5s blocked:
        assert!(should_skip_failed_sim(
            Some(&entry),
            Some(420_000_000),
            t0 + Duration::from_secs(2),
        ));
        // New slot after 400ms allowed:
        assert!(!should_skip_failed_sim(
            Some(&entry),
            Some(420_000_001),
            t0 + Duration::from_millis(500),
        ));
        // Same slot after 5s allowed:
        assert!(!should_skip_failed_sim(
            Some(&entry),
            Some(420_000_000),
            t0 + Duration::from_secs(6),
        ));
    }

    #[test]
    fn task4_and_task5_cu_calibration_cu_price_and_tip_cap_invariants() {
        // 1. SIM * 1.10 rounded up: 192_000 -> 211_200 CU
        let tight_cu = arb_executor::compute_sim_calibrated_cu_limit(192_000, 800_000);
        assert_eq!(tight_cu, 211_200);

        // 2. Bundle path CU price is strictly 0; non-bundle path CU price > 0 and capped
        let bundle_price = arb_executor::compute_non_bundle_cu_price_micro_lamports(
            80_000, tight_cu, 5_000, 5.0, 50_000, true,
        );
        assert_eq!(bundle_price, 0);

        let non_bundle_price = arb_executor::compute_non_bundle_cu_price_micro_lamports(
            80_000, tight_cu, 5_000, 5.0, 50_000, false,
        );
        assert!(non_bundle_price > 0);
        let prio_fee = arb_executor::compute_tx_fee_lamports(0.0, tight_cu, non_bundle_price);
        assert!(prio_fee <= 50_000);
    }

    #[cfg(feature = "solana")]
    #[test]
    fn existing_alt_fits_v0_accepts_partial_coverage_under_limits() {
        use solana_sdk::address_lookup_table::AddressLookupTableAccount;
        use solana_sdk::instruction::{AccountMeta, Instruction};
        use solana_sdk::pubkey::Pubkey;

        let payer = Pubkey::new_unique();
        let prog_a = Pubkey::new_unique();
        let prog_b = Pubkey::new_unique();
        let mut acct_keys = Vec::with_capacity(30);
        for _ in 0..30 {
            acct_keys.push(Pubkey::new_unique());
        }
        // 1 payer + 2 programs + 30 writable accounts = 33 unique accounts.
        let metas_a: Vec<AccountMeta> = acct_keys[..15]
            .iter()
            .map(|pk| AccountMeta::new(*pk, false))
            .collect();
        let metas_b: Vec<AccountMeta> = acct_keys[15..]
            .iter()
            .map(|pk| AccountMeta::new(*pk, false))
            .collect();
        let ixs = vec![
            Instruction::new_with_bytes(prog_a, &[1u8; 64], metas_a),
            Instruction::new_with_bytes(prog_b, &[2u8; 64], metas_b),
        ];

        // No ALT exceeds 1232 B (signatures + 33*32 keys + 800 B data) and 25 static accounts.
        let empty_alt = AddressLookupTableAccount {
            key: Pubkey::new_unique(),
            addresses: Vec::new(),
        };
        assert_eq!(existing_alt_fits_v0(&payer, &ixs, std::slice::from_ref(&empty_alt), 1232, 25), None);

        // Partial ALT covering 20 of 30 writable keys compresses the TX well under 1232 B
        // and keeps static accounts <= 25 (3 + 10 = 13 static accounts).
        let partial_alt = AddressLookupTableAccount {
            key: Pubkey::new_unique(),
            addresses: acct_keys[..20].to_vec(),
        };
        let (wire_size, static_accts) = existing_alt_fits_v0(&payer, &ixs, std::slice::from_ref(&partial_alt), 1232, 25)
            .expect("partial ALT leaving <= 13 static accounts must fit under 1232 B and 25 accts");
        assert!(wire_size <= 1232, "wire_size={wire_size}");
        assert!(static_accts <= 25, "static_accts={static_accts}");

        // Multi-ALT split across TWO distinct lookup tables (`[..10]` + `[10..20]`) also fits!
        let alt_1 = AddressLookupTableAccount {
            key: Pubkey::new_unique(),
            addresses: acct_keys[..10].to_vec(),
        };
        let alt_2 = AddressLookupTableAccount {
            key: Pubkey::new_unique(),
            addresses: acct_keys[10..20].to_vec(),
        };
        let (multi_wire, multi_static) =
            existing_alt_fits_v0(&payer, &ixs, &[alt_1, alt_2], 1232, 0)
                .expect("two-table multi-ALT must compress V0 TX under 1232 B");
        assert!(multi_wire <= 1232, "multi_wire={multi_wire}");
        assert_eq!(multi_static, static_accts);

        // Tighter static account cap or wire size cap fails cleanly.
        assert_eq!(
            existing_alt_fits_v0(&payer, &ixs, std::slice::from_ref(&partial_alt), 1232, static_accts - 1),
            None
        );
        assert_eq!(
            existing_alt_fits_v0(&payer, &ixs, std::slice::from_ref(&partial_alt), wire_size - 1, 25),
            None
        );
    }

    #[test]
    fn required_liquid_lamports_allows_run4_winner_with_inline_wsol_close() {
        // Exact Run 4 18:48:46Z missed winner (+0.006168 SOL):
        // native = 36_232_760 (or current 32_488_880), min_hub = 25_000_000 (or 20_000_000),
        // new_atas = 3, live_ata_rent = 1_488_440, fee = 5_000, dynamic_tip = 3_324_013.
        let req = compute_required_liquid_lamports(
            25_000_000,
            3,
            true,
            1_488_440,
            5_000,
            3_324_013,
        );
        // 25_000_000 + 3 * 1_488_440 + 5_000 = 29_470_320 <= 32_488_880!
        assert_eq!(req, 29_470_320);
        assert!(req <= 32_488_880);

        // When inline_close_wsol_ata == false, dynamic_tip IS required in native SOL up front.
        let req_no_close = compute_required_liquid_lamports(
            25_000_000,
            3,
            false,
            1_488_440,
            5_000,
            3_324_013,
        );
        assert_eq!(req_no_close, 29_470_320 + 3_324_013);
    }
}
