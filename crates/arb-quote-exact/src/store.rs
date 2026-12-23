//! Live raw-account store feeding the exact quoters.
//!
//! The detection snapshot (`arb-graph::PoolReserves`) keeps only f64
//! reserves / active tick; exact quotes need the raw pool account, both
//! vault balances, the fee config (`AmmConfig`) and the tick / bin arrays
//! around the current price. This store keeps those bytes keyed by
//! pubkey, newest slot wins.
//!
//! Feeding (see `arb-network::grpc_stream` / `src/main.rs`):
//! * Geyser updates of DEX-program-owned accounts (pools, tick arrays,
//!   bin arrays, configs — all ride the existing owner filter) and of
//!   subscribed vaults → [`AccountStore::upsert`];
//! * a refresh task fetches [`AccountStore::wanted_keys`] over
//!   `getMultipleAccounts` (Geyser only streams *changes*: a quiet
//!   AmmConfig or tick array would otherwise never arrive), and records
//!   null results with [`AccountStore::mark_absent`] (an uninitialised
//!   Orca array is provably empty; unknown ≠ empty, so unknown fails
//!   closed with `MissingArrays`).

use crate::bytes::key_at;
use crate::pda::{self, Pubkey};
use crate::{cp, dlmm, pumpswap, raydium_clmm, spl_token_amount, whirlpool, ExactPool, QuoteError};
use rustc_hash::{FxHashMap, FxHashSet};
use smallvec::SmallVec;
use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};

static NEXT_ACCOUNT_STORE_INSTANCE_ID: AtomicU64 = AtomicU64::new(1);

/// Arrays fetched / considered on each side of the current one.
pub const DEFAULT_ARRAY_RADIUS: i32 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Venue {
    RaydiumV4,
    RaydiumCpmm,
    RaydiumClmm,
    Whirlpool,
    MeteoraDlmm,
}

impl Venue {
    /// `PoolReserves::dex` / parser `dex_name` → venue.
    pub fn from_dex(dex: &str) -> Option<Self> {
        Some(match dex {
            "raydium_v4" => Venue::RaydiumV4,
            "raydium_cpmm" => Venue::RaydiumCpmm,
            "raydium_clmm" => Venue::RaydiumClmm,
            "orca_whirlpool" => Venue::Whirlpool,
            "meteora_dlmm" => Venue::MeteoraDlmm,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone)]
struct AccountEntry {
    /// Monotonic per-store mutation sequence number incremented on every byte/header write.
    mutation_seq: u64,
    /// Slot at which the account's on-chain bytes last mutated (or RPC snapshot slot).
    last_write_slot: u64,
    /// Yellowstone Geyser intra-slot write ordering counter (`0` on RPC/legacy writes).
    write_version: u64,
    /// First 8 bytes of the Geyser transaction signature (`None` on RPC/legacy writes).
    /// Enables exact cross-account atomic coherence checks across `(vault_a, vault_b)` and `lb_pair`.
    last_txn_sig: Option<[u8; 8]>,
    /// Fixed zero-alloc circular ring of 8-byte Geyser tx sig prefixes applied in `last_write_slot`.
    /// Prevents ABA false positives when Geyser applies `sig_A -> sig_B` inside one slot.
    slot_txn_sigs: [u64; 16],
    slot_txn_sig_cursor: u8,
    slot_txn_sig_len: u8,
    /// Highest slot through which the account's held bytes are verified current.
    /// For `tracked` Geyser-subscribed accounts, [`AccountStore::advance_watermark`]
    /// advances `verified_slot` with the unbroken stream watermark even when the
    /// account (e.g. static `AmmConfig` or quiet tick/bin array) has not mutated.
    verified_slot: u64,
    /// Program owner pubkey bytes (`[0u8; 32]` when populated by legacy byte-only callers).
    owner: [u8; 32],
    /// Account lamport balance (`0` when populated by legacy byte-only callers).
    lamports: u64,
    data: Vec<u8>,
}

/// [AUDIT-4 P0.2] Subscription coverage of the live stream when the
/// DEX owner filter is replaced by a `pool_accounts` exact-match
/// allowlist. `static_keys` are the accounts the allowlist itself
/// subscribes (listed pools + derived auxiliary PDAs); `dynamic` is
/// shared with the stream's watch set so mid-stream resubscribes are
/// reflected immediately. `None` (default) = owner-filter mode, where
/// every program account is streamed and every tracked key is covered.
#[derive(Debug, Clone)]
pub struct StreamScope {
    pub static_keys: HashSet<String>,
    pub dynamic: std::sync::Arc<std::sync::RwLock<HashSet<String>>>,
}

impl StreamScope {
    /// `key` is a base58 pubkey. A poisoned `dynamic` lock is treated
    /// as an empty set — coverage is only claimed for `static_keys`.
    pub fn contains(&self, key: &str) -> bool {
        self.static_keys.contains(key)
            || self
                .dynamic
                .read()
                .map(|g| g.contains(key))
                .unwrap_or(false)
    }
}

#[derive(Debug)]
pub struct AccountStore {
    instance_id: u64,
    next_mutation_seq: u64,
    accounts: FxHashMap<Pubkey, AccountEntry>,
    absent: FxHashSet<Pubkey>,
    /// Keys the live feed may write (pools in play + their deps); the
    /// Geyser owner filter streams *every* program account, most of
    /// which we never quote.
    tracked: FxHashSet<Pubkey>,
    /// Watermark slot at which each key entered `tracked` (`0` before stream starts).
    /// Prevents `advance_watermark` from promoting a lagging pre-track snapshot
    /// across mutations that occurred before the key was tracked.
    tracked_since: FxHashMap<Pubkey, u64>,
    /// Shared mirror of `tracked` so Geyser `grpc_stream` can filter 10 KB
    /// `BinArray`/`TickArray` accounts in `O(1)` before cloning or saturating `exact_tx`.
    shared_tracked: std::sync::Arc<std::sync::RwLock<HashSet<Pubkey>>>,
    /// Cached base58 encoding of every key in `tracked` (computed once on first insert
    /// to eliminate `O(|tracked|)` big-int base58 conversions on every tick & slot).
    tracked_b58: FxHashMap<Pubkey, String>,
    max_slot: u64,
    watermark_slot: u64,
    pda_cache: parking_lot::RwLock<FxHashMap<(Venue, Pubkey, i64), Pubkey>>,
    ext_pda_cache: parking_lot::RwLock<FxHashMap<(Venue, Pubkey), Option<Pubkey>>>,
    /// Pre-decoded binary pubkeys for `stream_scope.static_keys` (`O(1)` lookup without Base58).
    scoped_static_pks: FxHashSet<Pubkey>,
    /// Optional binary mirror of dynamic allowlist keys (`O(1)` `[u8; 32]` lookup).
    scoped_dynamic_pks: Option<std::sync::Arc<parking_lot::RwLock<FxHashSet<Pubkey>>>>,
    /// [issue #5 / SYN-M07] Configured maximum slot lag for [`build`].
    ///
    /// Convention reconciliation (`SYN-M07`):
    /// * On `AccountStore::max_slot_lag` / `ExecutionConfig::exact_max_slot_lag`,
    ///   `0` means **slot-lag check disabled** (mapped to `u64::MAX` by [`build`]
    ///   and [`Self::effective_max_lag`], preserving `Default::default()` back-compat).
    /// * On explicit low-level [`get_at_slot`] / [`build_at_slot`] calls, the
    ///   `max_lag` parameter is the literal numerical slot tolerance: `0` requires
    ///   `verified_slot >= requested && last_write_slot <= requested` (strict
    ///   0-slot lag), while `u64::MAX` disables the check. Callers forwarding a
    ///   TOML config value (`0 = disabled`) to `build_at_slot` MUST pass
    ///   `AccountStore::effective_max_lag(cfg_lag)`.
    /// * Recommended production value: `2` (≈ 800 ms window on 400 ms slots).
    max_slot_lag: u64,
    /// Minimum bitmap depth (arrays per side beyond `±radius`) verified by
    /// [`Self::check_clmm_whirlpool_arrays_not_torn`].
    bitmap_depth: usize,
    /// [AUDIT-4 P0.2] `Some` when the stream uses a `pool_accounts`
    /// allowlist: watermark promotion is limited to scoped keys.
    stream_scope: Option<StreamScope>,
}

impl Default for AccountStore {
    fn default() -> Self {
        Self {
            instance_id: NEXT_ACCOUNT_STORE_INSTANCE_ID.fetch_add(1, AtomicOrdering::Relaxed),
            next_mutation_seq: 0,
            accounts: FxHashMap::default(),
            absent: FxHashSet::default(),
            tracked: FxHashSet::default(),
            tracked_since: FxHashMap::default(),
            shared_tracked: std::sync::Arc::default(),
            tracked_b58: FxHashMap::default(),
            max_slot: 0,
            watermark_slot: 0,
            pda_cache: parking_lot::RwLock::default(),
            ext_pda_cache: parking_lot::RwLock::default(),
            scoped_static_pks: FxHashSet::default(),
            scoped_dynamic_pks: None,
            max_slot_lag: 0,
            bitmap_depth: 0,
            stream_scope: None,
        }
    }
}

impl AccountStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// Unique process-wide identifier for this `AccountStore` instance (`>= 1`).
    #[inline]
    pub fn instance_id(&self) -> u64 {
        self.instance_id
    }

    /// Map a config-level `exact_max_slot_lag` (`0 = disabled`) into the
    /// explicit `max_lag` window expected by [`Self::get_at_slot`] and
    /// [`Self::build_at_slot`] (`u64::MAX = disabled`).
    #[inline]
    pub fn effective_max_lag(config_lag: u64) -> u64 {
        if config_lag == 0 {
            u64::MAX
        } else {
            config_lag
        }
    }

    /// Conservative live trading lag bound when config sets `max_slot_lag = 0`.
    pub const DEFAULT_LIVE_MAX_SLOT_LAG: u64 = 4;

    /// Bounded live-trading helper: never silently maps `0 -> u64::MAX` on production hot paths.
    #[inline]
    pub fn effective_live_max_lag(config_lag: u64) -> u64 {
        if config_lag == 0 {
            Self::DEFAULT_LIVE_MAX_SLOT_LAG
        } else {
            config_lag
        }
    }

    /// [issue #5] Construct with a specific `max_slot_lag`. See the
    /// field doc for the semantics. Production callers should use
    /// `with_max_slot_lag(2)`.
    pub fn with_max_slot_lag(max_slot_lag: u64) -> Self {
        Self {
            max_slot_lag,
            ..Self::default()
        }
    }

    /// [issue #5] Update `max_slot_lag` post-construction (e.g. when
    /// the config is reloaded at runtime).
    pub fn set_max_slot_lag(&mut self, lag: u64) {
        self.max_slot_lag = lag;
    }

    pub fn max_slot_lag(&self) -> u64 {
        self.max_slot_lag
    }

    pub fn set_bitmap_depth(&mut self, depth: usize) {
        self.bitmap_depth = depth;
    }

    pub fn bitmap_depth(&self) -> usize {
        self.bitmap_depth
    }

    pub fn len(&self) -> usize {
        self.accounts.len()
    }
    pub fn is_empty(&self) -> bool {
        self.accounts.is_empty()
    }

    pub fn track(&mut self, key: Pubkey) {
        if self.tracked.insert(key) {
            self.tracked_since.insert(key, self.watermark_slot);
            if let Ok(mut w) = self.shared_tracked.write() {
                w.insert(key);
            }
            self.tracked_b58.insert(key, pda::b58(&key));
        }
    }
    pub fn shared_tracked_set(&self) -> std::sync::Arc<std::sync::RwLock<HashSet<Pubkey>>> {
        self.shared_tracked.clone()
    }
    pub fn is_tracked(&self, key: &Pubkey) -> bool {
        self.tracked.contains(key)
    }

    /// True if `key` is already known absent OR holds bytes whose `verified_slot >= tracked_since`.
    /// Prevents permanent lockout when an initial RPC fetch lagged `watermark_slot` by > 2 slots.
    pub fn is_hydrated_and_promotable(&self, key: &Pubkey) -> bool {
        if self.absent.contains(key) {
            return true;
        }
        let Some(entry) = self.accounts.get(key) else {
            return false;
        };
        let since = self.tracked_since.get(key).copied().unwrap_or(0);
        entry.verified_slot >= since
    }

    /// Prune evicted keys from `tracked`, `tracked_since`, `tracked_b58`, `shared_tracked`,
    /// `accounts`, `absent`, `pda_cache`, and `ext_pda_cache` so cross-epoch memory stays bounded.
    pub fn retain_tracked(&mut self, active: &HashSet<Pubkey>) {
        self.tracked.retain(|k| active.contains(k));
        self.tracked_since.retain(|k, _| active.contains(k));
        self.tracked_b58.retain(|k, _| active.contains(k));
        self.accounts.retain(|k, _| active.contains(k));
        self.absent.retain(|k| active.contains(k));
        self.pda_cache.write().retain(|(_, pool, _), _| active.contains(pool));
        self.ext_pda_cache.write().retain(|(_, pool), _| active.contains(pool));
        if let Ok(mut w) = self.shared_tracked.write() {
            w.retain(|k| active.contains(k));
        }
    }
    /// Highest slot seen in any update or watermark advance (≈ current slot for quoting).
    pub fn max_slot(&self) -> u64 {
        self.max_slot
    }
    /// Current Geyser/tape stream watermark slot set via [`Self::advance_watermark`].
    pub fn watermark_slot(&self) -> u64 {
        self.watermark_slot
    }

    /// Last slot at which `pk` was written to this store (`None` if not tracked/cached).
    #[inline]
    pub fn last_write_slot(&self, pk: &Pubkey) -> Option<u64> {
        self.accounts.get(pk).map(|e| e.last_write_slot)
    }

    /// Last `(last_write_slot, last_txn_sig)` at which `pk` was written to this store.
    #[inline]
    pub fn last_write_meta(&self, pk: &Pubkey) -> Option<(u64, Option<[u8; 8]>)> {
        self.accounts
            .get(pk)
            .map(|e| (e.last_write_slot, e.last_txn_sig))
    }

    /// `true` if `pk` has already observed transaction `(slot, sig8)` in Geyser (or advanced past `slot`).
    #[inline]
    pub fn has_applied_tx(&self, pk: &Pubkey, slot: u64, sig8: u64) -> bool {
        self.accounts.get(pk).is_some_and(|e| {
            if e.last_write_slot > slot {
                true
            } else if e.last_write_slot == slot {
                let n = (e.slot_txn_sig_len as usize).min(16);
                e.slot_txn_sigs[..n].contains(&sig8)
            } else {
                false
            }
        })
    }

    /// [AUDIT-4 P0.2] Declare which accounts the live stream actually
    /// subscribes when running in `pool_accounts` allowlist mode. `None`
    /// (default) restores owner-mode promotion. `dynamic` MUST be the
    /// same set the stream's watch list uses so resubscribed keys gain
    /// promotion the moment they are covered.
    pub fn set_stream_scope(&mut self, scope: Option<StreamScope>) {
        if self.stream_scope.is_none() && scope.is_some() {
            for key in &self.tracked {
                if let Some(entry) = self.accounts.get_mut(key) {
                    if entry.last_write_slot <= self.watermark_slot
                        && entry.verified_slot < self.watermark_slot
                    {
                        entry.verified_slot = self.watermark_slot;
                    }
                }
            }
        }
        self.scoped_static_pks = scope
            .as_ref()
            .map(|sc| {
                sc.static_keys
                    .iter()
                    .filter_map(|s| pda::from_b58(s))
                    .collect()
            })
            .unwrap_or_default();
        self.stream_scope = scope;
    }

    pub fn set_binary_dynamic_scope(
        &mut self,
        set: Option<std::sync::Arc<parking_lot::RwLock<FxHashSet<Pubkey>>>>,
    ) {
        self.scoped_dynamic_pks = set;
    }

    pub fn stream_scope(&self) -> Option<&StreamScope> {
        self.stream_scope.as_ref()
    }

    #[inline]
    fn effective_verified_slot(&self, key: &Pubkey, entry: &AccountEntry) -> u64 {
        if self.tracked.contains(key)
            && entry.last_write_slot <= self.watermark_slot
            && entry.verified_slot >= self.tracked_since.get(key).copied().unwrap_or(0)
        {
            let in_scope = match self.stream_scope.as_ref() {
                None => true,
                Some(scope) => {
                    self.scoped_static_pks.contains(key)
                        || self
                            .scoped_dynamic_pks
                            .as_ref()
                            .is_some_and(|bin_dyn| bin_dyn.read().contains(key))
                        || self
                            .tracked_b58
                            .get(key)
                            .is_some_and(|s| scope.contains(s))
                }
            };
            if in_scope {
                return entry.verified_slot.max(self.watermark_slot);
            }
        }
        entry.verified_slot
    }

    /// Tracked keys (base58) not covered by the stream scope — empty
    /// when no scope is set (owner mode streams every program account).
    /// Callers push these through the mid-stream resubscribe channel.
    pub fn unscoped_tracked_b58(&self) -> Vec<String> {
        let Some(scope) = self.stream_scope.as_ref() else {
            return Vec::new();
        };
        let dyn_guard = scope.dynamic.read().ok();
        self.tracked
            .iter()
            .filter_map(|k| {
                let s = self.tracked_b58.get(k)?;
                let covered = scope.static_keys.contains(s)
                    || dyn_guard.as_ref().is_some_and(|g| g.contains(s));
                (!covered).then(|| s.clone())
            })
            .collect()
    }

    /// [`SYN-F04`] Advance the unbroken Geyser stream watermark to `slot`.
    ///
    /// Both owner mode (`stream_scope.is_none()`) and allowlist mode (`stream_scope.is_some()`)
    /// evaluate watermark promotion lazily in `O(1)` via [`Self::effective_verified_slot`],
    /// avoiding an `O(|tracked|)` write-lock scan across `10,000+` accounts per Geyser batch.
    pub fn advance_watermark(&mut self, slot: u64) {
        self.watermark_slot = self.watermark_slot.max(slot);
        self.max_slot = self.max_slot.max(slot);
    }

    /// Reset `verified_slot` back to `last_write_slot` for every held account
    /// (e.g. across a Geyser stream disconnect/reconnect gap where mutations may
    /// have been missed while disconnected).
    pub fn reset_watermark(&mut self) {
        self.watermark_slot = 0;
        self.absent.clear();
        for entry in self.accounts.values_mut() {
            entry.verified_slot = entry.last_write_slot;
        }
        for (&k, since) in self.tracked_since.iter_mut() {
            if let Some(e) = self.accounts.get(&k) {
                *since = e.verified_slot;
            }
        }
    }

    /// Opportunistically cache & track free Geyser stream updates up to `max_entries`
    /// so active pools, vaults, and tick/bin arrays hydrate in 0 RPC credits.
    /// Already-tracked or already-held keys always update regardless of `max_entries`.
    pub fn upsert_from_stream(&mut self, key: &str, slot: u64, data: &[u8], max_entries: usize) -> bool {
        let Some(k) = pda::from_b58(key) else {
            return false;
        };
        if self.tracked.contains(&k) || self.accounts.contains_key(&k) {
            self.upsert(k, slot, data);
            return true;
        }
        if self.accounts.len() < max_entries {
            self.track(k);
            self.upsert(k, slot, data);
            return true;
        }
        false
    }

    /// Selective Geyser stream upsert: always updates already-tracked/held accounts,
    /// and opportunistically caches compact root pool/config accounts (`<= 2048 B`)
    /// up to `max_pool_entries` WITHOUT polluting the store with 10 KB untracked
    /// `BinArray`/`TickArray` or user `Position` accounts.
    pub fn upsert_pool_or_tracked(
        &mut self,
        key: &str,
        slot: u64,
        data: &[u8],
        max_pool_entries: usize,
    ) -> bool {
        let Some(k) = pda::from_b58(key) else {
            return false;
        };
        if self.tracked.contains(&k) || self.accounts.contains_key(&k) {
            self.upsert(k, slot, data);
            return true;
        }
        if data.len() <= 2048 && self.accounts.len() < max_pool_entries {
            self.track(k);
            self.upsert(k, slot, data);
            return true;
        }
        false
    }

    /// Selective Geyser stream upsert with exact `write_version` and optional transaction signature
    /// prefix for cross-account atomic coherence checks.
    pub fn upsert_pool_or_tracked_with_meta(
        &mut self,
        key: &str,
        slot: u64,
        write_version: u64,
        txn_sig_prefix: Option<[u8; 8]>,
        data: &[u8],
        max_pool_entries: usize,
    ) -> bool {
        let Some(k) = pda::from_b58(key) else {
            return false;
        };
        if self.tracked.contains(&k) || self.accounts.contains_key(&k) {
            self.upsert_with_meta(k, slot, write_version, txn_sig_prefix, data);
            return true;
        }
        if data.len() <= 2048 && self.accounts.len() < max_pool_entries {
            self.track(k);
            self.upsert_with_meta(k, slot, write_version, txn_sig_prefix, data);
            return true;
        }
        false
    }

    /// Selective Geyser stream upsert with full `(owner, lamports, data)` metadata
    /// alongside `(slot, write_version, txn_sig_prefix)` for in-RAM SVM fidelity.
    #[allow(clippy::too_many_arguments)]
    pub fn upsert_pool_or_tracked_with_full_meta(
        &mut self,
        key: &str,
        slot: u64,
        write_version: u64,
        txn_sig_prefix: Option<[u8; 8]>,
        owner: [u8; 32],
        lamports: u64,
        data: &[u8],
        max_pool_entries: usize,
    ) -> bool {
        let Some(k) = pda::from_b58(key) else {
            return false;
        };
        if self.tracked.contains(&k) || self.accounts.contains_key(&k) {
            self.upsert_with_full_meta(k, slot, write_version, txn_sig_prefix, owner, lamports, data);
            return true;
        }
        if data.len() <= 2048 && self.accounts.len() < max_pool_entries {
            self.track(k);
            self.upsert_with_full_meta(k, slot, write_version, txn_sig_prefix, owner, lamports, data);
            return true;
        }
        false
    }

    /// Live-feed entry point with full `(owner, lamports, data)` metadata:
    /// updates ONLY accounts already tracked in `AccountStore` (curated pools, vaults,
    /// configs, sysvars, wallet, WSOL ATA, PumpSwap extras), dropping uncurated DEX noise.
    #[allow(clippy::too_many_arguments)]
    pub fn upsert_if_tracked_with_full_meta(
        &mut self,
        key: &str,
        slot: u64,
        write_version: u64,
        txn_sig_prefix: Option<[u8; 8]>,
        owner: [u8; 32],
        lamports: u64,
        data: &[u8],
    ) -> bool {
        let Some(k) = pda::from_b58(key) else {
            return false;
        };
        if self.tracked.contains(&k) || self.accounts.contains_key(&k) {
            self.upsert_with_full_meta(k, slot, write_version, txn_sig_prefix, owner, lamports, data);
            return true;
        }
        false
    }

    /// Ingest a `processed` RPC `getMultipleAccounts` snapshot without pushing
    /// `self.max_slot` ahead of the live Geyser `watermark_slot` (preventing false
    /// `SlotMismatch` rejections on sibling accounts when an HTTP RPC node leads Geyser
    /// by 1 slot, while never clamping stored `last_write_slot` to stale past slots).
    pub fn upsert_from_rpc(&mut self, key: Pubkey, rpc_slot: u64, data: &[u8]) {
        self.upsert_from_rpc_inner(key, rpc_slot, None, data);
    }

    /// Ingest a `processed` RPC snapshot along with its `owner` and `lamports` metadata
    /// so the in-RAM SVM simulator has complete Solana account headers.
    pub fn upsert_from_rpc_with_meta(
        &mut self,
        key: Pubkey,
        rpc_slot: u64,
        owner: [u8; 32],
        lamports: u64,
        data: &[u8],
    ) {
        self.upsert_from_rpc_inner(key, rpc_slot, Some((owner, lamports)), data);
    }

    fn upsert_from_rpc_inner(
        &mut self,
        key: Pubkey,
        rpc_slot: u64,
        svm_meta: Option<([u8; 32], u64)>,
        data: &[u8],
    ) {
        self.absent.remove(&key);
        if self.max_slot == 0 {
            self.max_slot = rpc_slot;
        }
        self.next_mutation_seq = self.next_mutation_seq.wrapping_add(1);
        let seq = self.next_mutation_seq;
        match self.accounts.get_mut(&key) {
            Some(entry) if entry.last_write_slot < rpc_slot => {
                entry.mutation_seq = seq;
                entry.last_write_slot = rpc_slot;
                entry.write_version = 0;
                entry.last_txn_sig = None;
                entry.slot_txn_sig_cursor = 0;
                entry.slot_txn_sig_len = 0;
                entry.verified_slot = entry.verified_slot.max(rpc_slot);
                if let Some((owner, lamports)) = svm_meta {
                    entry.owner = owner;
                    entry.lamports = lamports;
                }
                entry.data.clear();
                entry.data.extend_from_slice(data);
            }
            Some(entry) => {
                // Backfill missing SVM header if a legacy byte-only write arrived earlier at this slot.
                if entry.owner == [0u8; 32] {
                    if let Some((owner, lamports)) = svm_meta {
                        entry.mutation_seq = seq;
                        entry.owner = owner;
                        entry.lamports = lamports;
                    }
                }
            }
            None => {
                let (owner, lamports) = svm_meta.unwrap_or(([0u8; 32], 0));
                self.accounts.insert(
                    key,
                    AccountEntry {
                        mutation_seq: seq,
                        last_write_slot: rpc_slot,
                        write_version: 0,
                        last_txn_sig: None,
                        slot_txn_sigs: [0u64; 16],
                        slot_txn_sig_cursor: 0,
                        slot_txn_sig_len: 0,
                        verified_slot: rpc_slot,
                        owner,
                        lamports,
                        data: data.to_vec(),
                    },
                );
            }
        }
        if let Some(since) = self.tracked_since.get_mut(&key) {
            // Only anchor a `processed` RPC snapshot when within 2 slots of BOTH `watermark_slot`
            // and `*since`, preventing stale >2-slot snapshots from bypassing pre-track checks.
            let near_watermark =
                self.watermark_slot == 0 || rpc_slot.saturating_add(2) >= self.watermark_slot;
            if near_watermark && rpc_slot.saturating_add(1) >= *since {
                *since = (*since).min(rpc_slot);
            }
        }
    }

    /// Live-feed entry point: upsert only tracked keys.
    pub fn upsert_if_tracked(&mut self, key: &str, slot: u64, data: &[u8]) -> bool {
        match pda::from_b58(key) {
            Some(k) if self.tracked.contains(&k) => {
                self.upsert(k, slot, data);
                true
            }
            _ => false,
        }
    }

    /// Insert / replace `key`'s data respecting `(slot, write_version)` ordering.
    pub fn upsert_with_meta(
        &mut self,
        key: Pubkey,
        slot: u64,
        write_version: u64,
        txn_sig_prefix: Option<[u8; 8]>,
        data: &[u8],
    ) {
        self.upsert_with_meta_inner(key, slot, write_version, txn_sig_prefix, None, data);
    }

    /// Insert / replace `key`'s full account state `(owner, lamports, data)` respecting
    /// `(slot, write_version)` ordering.
    #[allow(clippy::too_many_arguments)]
    pub fn upsert_with_full_meta(
        &mut self,
        key: Pubkey,
        slot: u64,
        write_version: u64,
        txn_sig_prefix: Option<[u8; 8]>,
        owner: [u8; 32],
        lamports: u64,
        data: &[u8],
    ) {
        self.upsert_with_meta_inner(
            key,
            slot,
            write_version,
            txn_sig_prefix,
            Some((owner, lamports)),
            data,
        );
    }

    fn upsert_with_meta_inner(
        &mut self,
        key: Pubkey,
        slot: u64,
        write_version: u64,
        txn_sig_prefix: Option<[u8; 8]>,
        svm_meta: Option<([u8; 32], u64)>,
        data: &[u8],
    ) {
        self.absent.remove(&key);
        self.max_slot = self.max_slot.max(slot);
        self.next_mutation_seq = self.next_mutation_seq.wrapping_add(1);
        let seq = self.next_mutation_seq;
        match self.accounts.get_mut(&key) {
            Some(entry)
                if slot > entry.last_write_slot
                    || (slot == entry.last_write_slot
                        && write_version >= entry.write_version) =>
            {
                if slot > entry.last_write_slot {
                    entry.slot_txn_sig_cursor = 0;
                    entry.slot_txn_sig_len = 0;
                }
                if let Some(sig_b) = txn_sig_prefix {
                    let s = u64::from_le_bytes(sig_b);
                    let n = (entry.slot_txn_sig_len as usize).min(16);
                    if !entry.slot_txn_sigs[..n].contains(&s) {
                        let cur = (entry.slot_txn_sig_cursor as usize) & 15;
                        entry.slot_txn_sigs[cur] = s;
                        entry.slot_txn_sig_cursor = ((cur + 1) & 15) as u8;
                        if entry.slot_txn_sig_len < 16 {
                            entry.slot_txn_sig_len += 1;
                        }
                    }
                }
                entry.mutation_seq = seq;
                entry.last_write_slot = slot;
                entry.write_version = write_version;
                entry.last_txn_sig = txn_sig_prefix;
                entry.verified_slot = entry.verified_slot.max(slot);
                if let Some((owner, lamports)) = svm_meta {
                    entry.owner = owner;
                    entry.lamports = lamports;
                }
                entry.data.clear();
                entry.data.extend_from_slice(data);
            }
            Some(_) => {}
            None => {
                let (owner, lamports) = svm_meta.unwrap_or(([0u8; 32], 0));
                let mut slot_txn_sigs = [0u64; 16];
                let (slot_txn_sig_cursor, slot_txn_sig_len) = if let Some(sig_b) = txn_sig_prefix {
                    slot_txn_sigs[0] = u64::from_le_bytes(sig_b);
                    (1u8, 1u8)
                } else {
                    (0u8, 0u8)
                };
                self.accounts.insert(
                    key,
                    AccountEntry {
                        mutation_seq: seq,
                        last_write_slot: slot,
                        write_version,
                        last_txn_sig: txn_sig_prefix,
                        slot_txn_sigs,
                        slot_txn_sig_cursor,
                        slot_txn_sig_len,
                        verified_slot: slot,
                        owner,
                        lamports,
                        data: data.to_vec(),
                    },
                );
            }
        }
    }

    /// Insert / replace `key`'s data unless we already hold a newer write slot.
    pub fn upsert(&mut self, key: Pubkey, slot: u64, data: &[u8]) {
        self.upsert_with_meta(key, slot, 0, None, data);
    }

    pub fn upsert_b58(&mut self, key: &str, slot: u64, data: &[u8]) -> bool {
        match pda::from_b58(key) {
            Some(k) => {
                self.upsert(k, slot, data);
                true
            }
            None => false,
        }
    }

    pub fn contains_or_absent(&self, key: &Pubkey) -> bool {
        self.accounts.contains_key(key) || self.absent.contains(key)
    }

    /// `getMultipleAccounts` returned null: the account does not exist.
    pub fn mark_absent(&mut self, key: Pubkey) {
        if !self.accounts.contains_key(&key) {
            self.absent.insert(key);
        }
    }

    pub fn get(&self, key: &Pubkey) -> Option<&[u8]> {
        self.accounts.get(key).map(|e| e.data.as_slice())
    }

    /// Zero-copy read of `(owner, lamports, data)` for feeding an in-RAM SVM simulator.
    pub fn get_account_for_svm(&self, key: &Pubkey) -> Option<([u8; 32], u64, &[u8])> {
        self.accounts
            .get(key)
            .map(|e| (e.owner, e.lamports, e.data.as_slice()))
    }

    /// Zero-copy read of `(mutation_seq, owner, lamports, data)` for differential in-RAM SVM sync.
    #[inline]
    pub fn get_account_for_svm_stamped(&self, key: &Pubkey) -> Option<(u64, [u8; 32], u64, &[u8])> {
        self.accounts
            .get(key)
            .map(|e| (e.mutation_seq, e.owner, e.lamports, e.data.as_slice()))
    }

    /// [issue #5 / SYN-F04] Slot-pinned read: returns the bytes for `key` ONLY
    /// when:
    /// 1. `last_write_slot <= requested` (never mix future mutations into a
    ///    past slot pin), AND
    /// 2. `verified_slot >= requested.saturating_sub(max_lag)` (either the
    ///    account mutated recently OR an unbroken Geyser subscription watermark
    ///    verified it at `>= requested - max_lag`).
    ///
    /// When `max_lag == u64::MAX` the slot check is disabled (`build()` back-compat).
    /// When `max_lag == 0` strict zero-lag coherence at `requested` is required.
    pub fn get_at_slot(&self, key: &Pubkey, requested: u64, max_lag: u64) -> Option<&[u8]> {
        let entry = self.accounts.get(key)?;
        if max_lag == u64::MAX {
            return Some(entry.data.as_slice());
        }
        if entry.last_write_slot > requested {
            return None; // future state — pin refused
        }
        let lower = requested.saturating_sub(max_lag);
        if self.effective_verified_slot(key, entry) < lower {
            return None; // too stale / unverified — pin refused
        }
        Some(entry.data.as_slice())
    }

    /// Slot of the last on-chain write for `key` (`None` if not held).
    pub fn slot_of(&self, key: &Pubkey) -> Option<u64> {
        self.accounts.get(key).map(|e| e.last_write_slot)
    }

    /// Explicit alias for [`Self::slot_of`]: slot of last mutation/snapshot write.
    pub fn last_write_slot_of(&self, key: &Pubkey) -> Option<u64> {
        self.accounts.get(key).map(|e| e.last_write_slot)
    }

    /// Highest slot at which `key`'s held bytes have been verified current
    /// (via direct write or [`Self::advance_watermark`] on tracked accounts).
    pub fn verified_slot_of(&self, key: &Pubkey) -> Option<u64> {
        self.accounts
            .get(key)
            .map(|e| self.effective_verified_slot(key, e))
    }

    /// Offending slot reported in [`QuoteError::SlotMismatch`] when `get_at_slot`
    /// rejects `key` at `requested`.
    fn diagnostic_slot_of(&self, key: &Pubkey, requested: u64) -> u64 {
        match self.accounts.get(key) {
            Some(e) if e.last_write_slot > requested => e.last_write_slot,
            Some(e) => self.effective_verified_slot(key, e),
            None => 0,
        }
    }

    fn compute_array_key(venue: Venue, pool: &Pubkey, idx: i64) -> Option<Pubkey> {
        match venue {
            Venue::RaydiumClmm => pda::clmm_tick_array(pool, i32::try_from(idx).ok()?),
            Venue::Whirlpool => pda::whirlpool_tick_array(pool, i32::try_from(idx).ok()?),
            Venue::MeteoraDlmm => pda::dlmm_bin_array(pool, idx),
            _ => None,
        }
    }

    const MAX_PDA_CACHE_ENTRIES: usize = 65_536;
    const MAX_EXT_PDA_CACHE_ENTRIES: usize = 32_768;

    #[inline]
    fn array_key_ro(&self, venue: Venue, pool: &Pubkey, idx: i64) -> Option<Pubkey> {
        if let Some(k) = self.pda_cache.read().get(&(venue, *pool, idx)).copied() {
            return Some(k);
        }
        let k = Self::compute_array_key(venue, pool, idx)?;
        {
            let mut cache = self.pda_cache.write();
            if cache.len() >= Self::MAX_PDA_CACHE_ENTRIES {
                cache.clear();
            }
            cache.insert((venue, *pool, idx), k);
        }
        Some(k)
    }

    #[inline]
    fn array_key(&mut self, venue: Venue, pool: &Pubkey, idx: i64) -> Option<Pubkey> {
        self.array_key_ro(venue, pool, idx)
    }

    #[inline]
    fn bitmap_ext_ro(&self, venue: Venue, pool: &Pubkey) -> Option<Pubkey> {
        if let Some(cached) = self.ext_pda_cache.read().get(&(venue, *pool)).copied() {
            return cached;
        }
        let computed = match venue {
            Venue::RaydiumClmm => pda::clmm_bitmap_extension(pool),
            Venue::MeteoraDlmm => pda::dlmm_bitmap_extension(pool),
            _ => None,
        };
        {
            let mut cache = self.ext_pda_cache.write();
            if cache.len() >= Self::MAX_EXT_PDA_CACHE_ENTRIES {
                cache.clear();
            }
            cache.insert((venue, *pool), computed);
        }
        computed
    }

    /// [AUDIT-4 P2.2 + F-06] Up to `max_per_side` nearest initialized array
    /// indices strictly below and strictly above `cur_idx` in a 16×u64
    /// in-account bitmap (bit p ↔ array index `p − 512`; CLMM tick arrays
    /// and DLMM bin arrays share the convention). Fetching `MAX_TX_ARRAYS`
    /// (`3`) per side prevents a single in-radius array from shadowing the
    /// 2nd and 3rd initialized arrays beyond `±radius`.
    fn bitmap_array_indices_per_side(
        bitmap: &[u64; 16],
        cur_idx: i64,
        max_per_side: usize,
    ) -> (Vec<i64>, Vec<i64>) {
        let mut below: Vec<i64> = Vec::new();
        let mut above: Vec<i64> = Vec::new();
        for (w_i, w) in bitmap.iter().enumerate() {
            let mut bits = *w;
            while bits != 0 {
                let bit = bits.trailing_zeros() as i64;
                let idx = (w_i as i64) * 64 + bit - 512;
                if idx < cur_idx {
                    below.push(idx);
                } else if idx > cur_idx && above.len() < max_per_side {
                    above.push(idx);
                }
                bits &= bits - 1;
            }
        }
        // `below` was collected in ascending order; keep the `max_per_side` closest to `cur_idx`.
        if below.len() > max_per_side {
            below.drain(..below.len() - max_per_side);
        }
        below.reverse();
        (below, above)
    }

    fn clmm_bitmap_array_indices_per_side_with_ext(
        bitmap: &[u64; 16],
        ext: Option<&raydium_clmm::ClmmBitmapExtension>,
        cur_idx: i64,
        max_per_side: usize,
    ) -> (Vec<i64>, Vec<i64>) {
        let Some(ext) = ext else {
            return Self::bitmap_array_indices_per_side(bitmap, cur_idx, max_per_side);
        };
        let mut below: Vec<i64> = Vec::new();
        let mut above: Vec<i64> = Vec::new();

        // 1. Negative extension: slots -7680..-513 (seg 13 down to 0)
        for seg in (0..raydium_clmm::EXTENSION_TICKARRAY_BITMAP_SIZE).rev() {
            let seg_base = -(512 + (seg as i64 + 1) * 512);
            for (w_i, w) in ext.negative_tick_array_bitmap[seg].iter().enumerate() {
                let mut bits = *w;
                while bits != 0 {
                    let bit = bits.trailing_zeros() as i64;
                    let idx = seg_base + (w_i as i64) * 64 + bit;
                    if idx < cur_idx {
                        below.push(idx);
                    } else if idx > cur_idx && above.len() < max_per_side {
                        above.push(idx);
                    }
                    bits &= bits - 1;
                }
            }
        }

        // 2. Default bitmap: slots -512..511
        for (w_i, w) in bitmap.iter().enumerate() {
            let mut bits = *w;
            while bits != 0 {
                let bit = bits.trailing_zeros() as i64;
                let idx = (w_i as i64) * 64 + bit - 512;
                if idx < cur_idx {
                    below.push(idx);
                } else if idx > cur_idx && above.len() < max_per_side {
                    above.push(idx);
                }
                bits &= bits - 1;
            }
        }

        // 3. Positive extension: slots 512..7679 (seg 0 up to 13)
        for seg in 0..raydium_clmm::EXTENSION_TICKARRAY_BITMAP_SIZE {
            if above.len() >= max_per_side && cur_idx < 512 + (seg as i64) * 512 {
                break;
            }
            let seg_base = 512 + (seg as i64) * 512;
            for (w_i, w) in ext.positive_tick_array_bitmap[seg].iter().enumerate() {
                let mut bits = *w;
                while bits != 0 {
                    let bit = bits.trailing_zeros() as i64;
                    let idx = seg_base + (w_i as i64) * 64 + bit;
                    if idx < cur_idx {
                        below.push(idx);
                    } else if idx > cur_idx && above.len() < max_per_side {
                        above.push(idx);
                    }
                    bits &= bits - 1;
                }
            }
        }

        if below.len() > max_per_side {
            below.drain(..below.len() - max_per_side);
        }
        below.reverse();
        (below, above)
    }

    fn dlmm_bitmap_array_indices_per_side_with_ext(
        bitmap: &[u64; 16],
        ext: Option<&dlmm::BinArrayBitmapExtension>,
        cur_idx: i64,
        max_per_side: usize,
    ) -> (Vec<i64>, Vec<i64>) {
        let Some(ext) = ext else {
            return Self::bitmap_array_indices_per_side(bitmap, cur_idx, max_per_side);
        };
        let mut below: Vec<i64> = Vec::new();
        let mut above: Vec<i64> = Vec::new();

        // 1. Negative extension: slots -6656..-513 (seg 11 down to 0, word 7 down to 0, bit 63 down to 0 -> ascending idx).
        for seg in (0..dlmm::EXTENSION_BINARRAY_BITMAP_SIZE).rev() {
            for w_i in (0..8).rev() {
                let mut bits = ext.negative_bin_array_bitmap[seg][w_i];
                while bits != 0 {
                    let hi_bit = 63 - bits.leading_zeros() as i64;
                    bits &= !(1u64 << hi_bit);
                    let rel = (seg as i64) * 512 + (w_i as i64) * 64 + hi_bit;
                    let idx = -512i64 - 1 - rel;
                    if idx < cur_idx {
                        below.push(idx);
                    } else if idx > cur_idx && above.len() < max_per_side {
                        above.push(idx);
                    }
                }
            }
        }

        // 2. Default bitmap: slots -512..511.
        for (w_i, w) in bitmap.iter().enumerate() {
            let mut bits = *w;
            while bits != 0 {
                let bit = bits.trailing_zeros() as i64;
                let idx = (w_i as i64) * 64 + bit - 512;
                if idx < cur_idx {
                    below.push(idx);
                } else if idx > cur_idx && above.len() < max_per_side {
                    above.push(idx);
                }
                bits &= bits - 1;
            }
        }

        // 3. Positive extension: slots 512..6655.
        for seg in 0..dlmm::EXTENSION_BINARRAY_BITMAP_SIZE {
            if above.len() >= max_per_side && cur_idx < 512 + (seg as i64) * 512 {
                break;
            }
            let seg_base = 512i64 + (seg as i64) * 512;
            for (w_i, w) in ext.positive_bin_array_bitmap[seg].iter().enumerate() {
                let mut bits = *w;
                while bits != 0 {
                    let bit = bits.trailing_zeros() as i64;
                    let idx = seg_base + (w_i as i64) * 64 + bit;
                    if idx < cur_idx {
                        below.push(idx);
                    } else if idx > cur_idx && above.len() < max_per_side {
                        above.push(idx);
                    }
                    bits &= bits - 1;
                }
            }
        }

        if below.len() > max_per_side {
            below.drain(..below.len() - max_per_side);
        }
        below.reverse();
        (below, above)
    }

    /// Array identifiers (CLMM/Orca start tick, DLMM array index) within
    /// `radius` arrays of the current price (+ 1 nearest out-of-radius bitmap
    /// array per side for offline fixture back-compat).
    fn array_ids(&self, venue: Venue, pool_data: &[u8], radius: i32) -> Option<Vec<i64>> {
        self.array_ids_with_depth(venue, pool_data, radius, 1)
    }

    /// Array identifiers within `radius` plus up to `bitmap_per_side` nearest
    /// initialized non-contiguous arrays on each side from the in-account bitmap.
    fn array_ids_with_depth(
        &self,
        venue: Venue,
        pool_data: &[u8],
        radius: i32,
        bitmap_per_side: usize,
    ) -> Option<Vec<i64>> {
        self.array_ids_with_depth_for_pool(venue, None, pool_data, radius, bitmap_per_side)
    }

    fn array_ids_with_depth_for_pool(
        &self,
        venue: Venue,
        pool: Option<&Pubkey>,
        pool_data: &[u8],
        radius: i32,
        bitmap_per_side: usize,
    ) -> Option<Vec<i64>> {
        /// Read the 16×u64 bitmap words at `off`; short accounts decode
        /// to all-zeros (fail-closed to the plain ±radius behaviour).
        fn bitmap_words(d: &[u8], off: usize) -> [u64; 16] {
            let mut bm = [0u64; 16];
            for (i, w) in bm.iter_mut().enumerate() {
                *w = crate::bytes::u64_at(d, off + 8 * i).unwrap_or(0);
            }
            bm
        }

        let mut whirlpool_bounds: Option<(i64, i64)> = None;
        let (cur, step) = match venue {
            Venue::RaydiumClmm => {
                let ts = crate::bytes::u16_at(pool_data, raydium_clmm::off::TICK_SPACING)?;
                let t = crate::bytes::i32_at(pool_data, raydium_clmm::off::TICK_CURRENT)?;
                (
                    i64::from(raydium_clmm::ClmmPool::array_start_index(t, ts)),
                    i64::from(raydium_clmm::TICK_ARRAY_SIZE) * i64::from(ts),
                )
            }
            Venue::Whirlpool => {
                let ts = crate::bytes::u16_at(pool_data, whirlpool::off::TICK_SPACING)?;
                let t = crate::bytes::i32_at(pool_data, whirlpool::off::TICK_CURRENT)?;
                let (lo_b, hi_b) = whirlpool::WhirlpoolPool::valid_array_start_bounds(ts);
                whirlpool_bounds = Some((i64::from(lo_b), i64::from(hi_b)));
                (
                    i64::from(whirlpool::WhirlpoolPool::array_start_index(t, ts)),
                    i64::from(whirlpool::TICKS_PER_ARRAY) * i64::from(ts),
                )
            }
            Venue::MeteoraDlmm => {
                let a = crate::bytes::i32_at(pool_data, dlmm::off::ACTIVE_ID)?;
                (i64::from(dlmm::bin_id_to_bin_array_index(a)), 1)
            }
            _ => return Some(vec![]),
        };
        if step == 0 {
            return None;
        }
        let mut ids: Vec<i64> = (-radius..=radius)
            .map(|k| cur + i64::from(k) * step)
            .filter(|idx| {
                whirlpool_bounds.map_or(true, |(lo, hi)| *idx >= lo && *idx <= hi)
            })
            .collect();
        // [AUDIT-4 P2.2 + F-06] Beyond the contiguous ±radius, also subscribe up
        // to `MAX_TX_ARRAYS` (`3`) nearest initialized arrays on each side found
        // in the in-account bitmap so Direct-CPI's 3-array bitmap traversal never
        // misses the 2nd or 3rd non-contiguous array.
        let extras: Vec<i64> = if bitmap_per_side == 0 {
            Vec::new()
        } else {
            match venue {
                Venue::RaydiumClmm => {
                    let bm = bitmap_words(pool_data, raydium_clmm::off::TICK_ARRAY_BITMAP);
                    let parsed_ext = pool
                        .and_then(|p| self.bitmap_ext_ro(Venue::RaydiumClmm, p))
                        .and_then(|ext_pk| self.get(&ext_pk))
                        .and_then(|b| raydium_clmm::parse_bitmap_extension(b).ok());
                    let (lo, hi) = Self::clmm_bitmap_array_indices_per_side_with_ext(
                        &bm,
                        parsed_ext.as_ref(),
                        cur / step,
                        bitmap_per_side,
                    );
                    lo.into_iter().chain(hi).map(|i| i * step).collect()
                }
                Venue::MeteoraDlmm => {
                    let bm = bitmap_words(pool_data, dlmm::off::BIN_ARRAY_BITMAP);
                    let parsed_ext = pool
                        .and_then(|p| self.bitmap_ext_ro(Venue::MeteoraDlmm, p))
                        .and_then(|ext_pk| self.get(&ext_pk))
                        .and_then(|b| dlmm::parse_bitmap_extension(b).ok());
                    let (lo, hi) = Self::dlmm_bitmap_array_indices_per_side_with_ext(
                        &bm,
                        parsed_ext.as_ref(),
                        cur,
                        bitmap_per_side,
                    );
                    lo.into_iter().chain(hi).collect()
                }
                _ => Vec::new(),
            }
        };
        for e in extras {
            if !ids.contains(&e) {
                ids.push(e);
            }
        }
        Some(ids)
    }

    /// Static (non-array) dependencies: vaults, fee config, bitmap ext.
    fn static_deps(venue: Venue, pool: &Pubkey, d: &[u8]) -> Vec<Pubkey> {
        let k = |o| key_at(d, o);
        let v: Vec<Option<Pubkey>> = match venue {
            Venue::RaydiumV4 => vec![k(cp::V4_OFF_COIN_VAULT), k(cp::V4_OFF_PC_VAULT)],
            Venue::RaydiumCpmm => vec![k(cp::CPMM_OFF_AMM_CONFIG), k(cp::CPMM_OFF_VAULT_0), k(cp::CPMM_OFF_VAULT_1)],
            // concentrated venues price from pool state + arrays only
            Venue::RaydiumClmm => vec![k(raydium_clmm::off::AMM_CONFIG), pda::clmm_bitmap_extension(pool)],
            Venue::Whirlpool => vec![],
            Venue::MeteoraDlmm => vec![pda::dlmm_bitmap_extension(pool)],
        };
        v.into_iter().flatten().collect()
    }

    /// Keys still needed to quote `pool` (neither held nor known absent).
    /// Returns just the pool key until the pool account itself is held.
    /// Every dependency (held or not) is marked tracked so the live feed
    /// keeps it fresh.
    pub fn wanted_keys(&mut self, venue: Venue, pool: &Pubkey, radius: i32) -> Vec<Pubkey> {
        self.wanted_keys_with_bitmap_depth(venue, pool, radius, 1)
    }

    /// Live-engine variant of [`Self::wanted_keys`] subscribing up to
    /// `bitmap_per_side` (e.g. [`crate::MAX_TX_ARRAYS`] = `3`) non-contiguous
    /// initialized bitmap arrays on each side of the active price.
    pub fn wanted_keys_with_bitmap_depth(
        &mut self,
        venue: Venue,
        pool: &Pubkey,
        radius: i32,
        bitmap_per_side: usize,
    ) -> Vec<Pubkey> {
        self.track(*pool);
        if self.absent.contains(pool) {
            return Vec::new();
        }
        let Some(d) = self.get(pool).map(<[u8]>::to_vec) else {
            return vec![*pool];
        };
        let mut keys = Self::static_deps(venue, pool, &d);
        for id in self
            .array_ids_with_depth_for_pool(venue, Some(pool), &d, radius, bitmap_per_side)
            .unwrap_or_default()
        {
            if let Some(k) = self.array_key(venue, pool, id) {
                keys.push(k);
            }
        }
        for k in &keys {
            self.track(*k);
        }
        keys.retain(|k| !self.accounts.contains_key(k) && !self.absent.contains(k));
        keys
    }

    /// Legacy non-slot-pinned vault read. Kept for back-compat with
    /// callers that don't yet use [`build_at_slot`]; the production path
    /// goes through [`vault_at_slot`] instead.
    #[allow(dead_code)]
    fn vault(&self, d: &[u8], off: usize) -> Result<u64, QuoteError> {
        let k = key_at(d, off).ok_or(QuoteError::BadAccount("vault key"))?;
        self.get(&k).and_then(spl_token_amount).ok_or(QuoteError::BadAccount("vault not in store"))
    }

    /// [issue #5] Slot-pinned vault read. Same as [`vault`] but with the
    /// slot admissibility check from [`get_at_slot`]. Returns
    /// `SlotMismatch` with the offending key's stored slot when the pin
    /// is refused, so the caller can log/metric which dependency went
    /// stale or jumped ahead.
    fn vault_at_slot(
        &self,
        d: &[u8],
        off: usize,
        requested: u64,
        max_lag: u64,
    ) -> Result<u64, QuoteError> {
        let k = key_at(d, off).ok_or(QuoteError::BadAccount("vault key"))?;
        let bytes = self
            .get_at_slot(&k, requested, max_lag)
            .ok_or_else(|| QuoteError::SlotMismatch {
                stored: self.diagnostic_slot_of(&k, requested),
                requested,
            })?;
        spl_token_amount(bytes).ok_or(QuoteError::BadAccount("vault not in store"))
    }

    /// Build the exact quoter for `pool` from held accounts. `now_ts` /
    /// `now_slot` approximate the landing block (open-time checks, DLMM
    /// volatility decay).
    ///
    /// [issue #5 / SYN-M07] Back-compat entry point: pins to `now_slot` with
    /// [`Self::effective_max_lag`]`(self.max_slot_lag)`. When `max_slot_lag = 0`
    /// (the `Default`) the slot check is disabled (`u64::MAX`).
    pub fn build(
        &mut self,
        venue: Venue,
        pool: &Pubkey,
        radius: i32,
        now_ts: i64,
        now_slot: u64,
    ) -> Result<ExactPool, QuoteError> {
        let lag = Self::effective_max_lag(self.max_slot_lag);
        self.build_at_slot(venue, pool, radius, now_ts, now_slot, lag)
    }

    /// [`SYN-F05`] Slot-pinned build with an explicit `max_arrays` traversal
    /// budget (`tx_array_budget`, typically [`crate::MAX_TX_ARRAYS`] = `3` for
    /// Direct-CPI execution so sizing never selects a quantity walking into a
    /// 4th array not carried by the transaction).
    #[allow(clippy::too_many_arguments)]
    pub fn build_at_slot_bounded(
        &mut self,
        venue: Venue,
        pool: &Pubkey,
        radius: i32,
        now_ts: i64,
        now_slot: u64,
        max_lag: u64,
        max_arrays: usize,
    ) -> Result<ExactPool, QuoteError> {
        self.build_at_slot_bounded_ro(venue, pool, radius, now_ts, now_slot, max_lag, max_arrays)
    }

    /// Lock-contention-free (`&self`) variant of [`Self::build_at_slot_bounded`]
    /// so the hot sizing loop holds a shared `RwLock::read()` instead of taking
    /// an exclusive write lock on every candidate pool.
    #[allow(clippy::too_many_arguments)]
    pub fn build_at_slot_bounded_ro(
        &self,
        venue: Venue,
        pool: &Pubkey,
        radius: i32,
        now_ts: i64,
        now_slot: u64,
        max_lag: u64,
        max_arrays: usize,
    ) -> Result<ExactPool, QuoteError> {
        self.build_at_slot_inner_ro(venue, pool, radius, now_ts, now_slot, max_lag, Some(max_arrays))
            .map(|p| p.with_max_arrays(max_arrays))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn build_at_slot(
        &mut self,
        venue: Venue,
        pool: &Pubkey,
        radius: i32,
        now_ts: i64,
        now_slot: u64,
        max_lag: u64,
    ) -> Result<ExactPool, QuoteError> {
        self.build_at_slot_ro(venue, pool, radius, now_ts, now_slot, max_lag)
    }

    fn check_sibling_pair_coherent(
        &self,
        k1: &Pubkey,
        k2: &Pubkey,
        requested: u64,
        max_lag: u64,
    ) -> Result<(), QuoteError> {
        if max_lag == u64::MAX {
            return Ok(());
        }
        let (Some(e1), Some(e2)) = (self.accounts.get(k1), self.accounts.get(k2)) else {
            return Ok(());
        };
        if e1.last_write_slot != e2.last_write_slot
            || (e1.last_txn_sig.is_some()
                && e2.last_txn_sig.is_some()
                && e1.last_txn_sig != e2.last_txn_sig)
        {
            return Err(QuoteError::SlotMismatch {
                stored: e1.last_write_slot.min(e2.last_write_slot),
                requested,
            });
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn check_clmm_whirlpool_arrays_not_torn(
        &self,
        venue: Venue,
        pool: &Pubkey,
        pool_data: &[u8],
        radius: i32,
        bitmap_depth: usize,
        now_slot: u64,
        max_lag: u64,
    ) -> Result<(), QuoteError> {
        if max_lag == u64::MAX {
            return Ok(());
        }
        let Some(pool_entry) = self.accounts.get(pool) else {
            return Ok(());
        };
        let eff_depth = bitmap_depth.max(self.bitmap_depth).max(1);
        for id in self
            .array_ids_with_depth_for_pool(venue, Some(pool), pool_data, radius, eff_depth)
            .unwrap_or_default()
        {
            let Some(k) = self.array_key_ro(venue, pool, id) else {
                continue;
            };
            let Some(ae) = self.accounts.get(&k) else {
                continue;
            };
            let torn_future_slot = ae.last_write_slot > pool_entry.last_write_slot;
            let torn_same_slot_diff_tx = pool_entry.last_txn_sig.is_some()
                && ae.last_write_slot == pool_entry.last_write_slot
                && ae.last_txn_sig.is_some()
                && ae.last_txn_sig != pool_entry.last_txn_sig;
            if torn_future_slot || torn_same_slot_diff_tx {
                return Err(QuoteError::SlotMismatch {
                    stored: ae.last_write_slot,
                    requested: now_slot,
                });
            }
        }
        Ok(())
    }

    /// Reject V4/CPMM reads if `pool` mutated at a newer slot than either vault
    /// or mutated in the same slot under a different transaction signature.
    fn check_pool_not_ahead_or_torn(
        &self,
        pool: &Pubkey,
        va: &Pubkey,
        vb: &Pubkey,
        now_slot: u64,
        max_lag: u64,
    ) -> Result<(), QuoteError> {
        if max_lag == u64::MAX {
            return Ok(());
        }
        let (Some(pe), Some(ae), Some(be)) = (
            self.accounts.get(pool),
            self.accounts.get(va),
            self.accounts.get(vb),
        ) else {
            return Ok(());
        };
        let ahead = pe.last_write_slot > ae.last_write_slot || pe.last_write_slot > be.last_write_slot;
        let diff_a = pe.last_write_slot == ae.last_write_slot
            && pe.last_txn_sig.is_some()
            && ae.last_txn_sig.is_some()
            && pe.last_txn_sig != ae.last_txn_sig;
        let diff_b = pe.last_write_slot == be.last_write_slot
            && pe.last_txn_sig.is_some()
            && be.last_txn_sig.is_some()
            && pe.last_txn_sig != be.last_txn_sig;
        if ahead || diff_a || diff_b {
            return Err(QuoteError::SlotMismatch {
                stored: pe.last_write_slot,
                requested: now_slot,
            });
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn build_at_slot_ro(
        &self,
        venue: Venue,
        pool: &Pubkey,
        radius: i32,
        now_ts: i64,
        now_slot: u64,
        max_lag: u64,
    ) -> Result<ExactPool, QuoteError> {
        self.build_at_slot_inner_ro(venue, pool, radius, now_ts, now_slot, max_lag, None)
    }

    #[allow(clippy::too_many_arguments)]
    fn build_at_slot_inner_ro(
        &self,
        venue: Venue,
        pool: &Pubkey,
        radius: i32,
        now_ts: i64,
        now_slot: u64,
        max_lag: u64,
        max_arrays_hint: Option<usize>,
    ) -> Result<ExactPool, QuoteError> {
        let d = self
            .get_at_slot(pool, now_slot, max_lag)
            .ok_or_else(|| QuoteError::SlotMismatch {
                stored: self.diagnostic_slot_of(pool, now_slot),
                requested: now_slot,
            })?;
        let now = (now_ts > 0).then(|| now_ts as u64);
        match venue {
            Venue::RaydiumV4 => {
                let va = key_at(d, cp::V4_OFF_COIN_VAULT).ok_or(QuoteError::BadAccount("v4 coin_vault"))?;
                let vb = key_at(d, cp::V4_OFF_PC_VAULT).ok_or(QuoteError::BadAccount("v4 pc_vault"))?;
                self.check_sibling_pair_coherent(&va, &vb, now_slot, max_lag)?;
                self.check_pool_not_ahead_or_torn(pool, &va, &vb, now_slot, max_lag)?;
                let mut p = cp::V4Pool::from_accounts(
                    d,
                    self.vault_at_slot(d, cp::V4_OFF_COIN_VAULT, now_slot, max_lag)?,
                    self.vault_at_slot(d, cp::V4_OFF_PC_VAULT, now_slot, max_lag)?,
                )?;
                p.now = now;
                Ok(ExactPool::RaydiumV4(p))
            }
            Venue::RaydiumCpmm => {
                let va = key_at(d, cp::CPMM_OFF_VAULT_0).ok_or(QuoteError::BadAccount("cpmm v0"))?;
                let vb = key_at(d, cp::CPMM_OFF_VAULT_1).ok_or(QuoteError::BadAccount("cpmm v1"))?;
                self.check_sibling_pair_coherent(&va, &vb, now_slot, max_lag)?;
                self.check_pool_not_ahead_or_torn(pool, &va, &vb, now_slot, max_lag)?;
                let ck = key_at(d, cp::CPMM_OFF_AMM_CONFIG).ok_or(QuoteError::BadAccount("cpmm"))?;
                let cfg = self
                    .get_at_slot(&ck, now_slot, max_lag)
                    .ok_or_else(|| QuoteError::SlotMismatch {
                        stored: self.diagnostic_slot_of(&ck, now_slot),
                        requested: now_slot,
                    })?;
                let mut p = cp::CpmmPool::from_accounts(
                    d,
                    cfg,
                    self.vault_at_slot(d, cp::CPMM_OFF_VAULT_0, now_slot, max_lag)?,
                    self.vault_at_slot(d, cp::CPMM_OFF_VAULT_1, now_slot, max_lag)?,
                )?;
                p.now = now;
                Ok(ExactPool::RaydiumCpmm(p))
            }
            Venue::RaydiumClmm => {
                let clmm_depth = max_arrays_hint
                    .unwrap_or(crate::MAX_TX_ARRAYS)
                    .max(self.bitmap_depth)
                    .max(1);
                self.check_clmm_whirlpool_arrays_not_torn(
                    venue,
                    pool,
                    d,
                    radius,
                    clmm_depth,
                    now_slot,
                    max_lag,
                )?;
                let ck = key_at(d, raydium_clmm::off::AMM_CONFIG).ok_or(QuoteError::BadAccount("clmm"))?;
                let cfg = self
                    .get_at_slot(&ck, now_slot, max_lag)
                    .ok_or_else(|| QuoteError::SlotMismatch {
                        stored: self.diagnostic_slot_of(&ck, now_slot),
                        requested: now_slot,
                    })?;
                let ext_key = self.bitmap_ext_ro(Venue::RaydiumClmm, pool);
                let has_ext = !ext_key.is_some_and(|k| self.absent.contains(&k));
                let parsed_ext = ext_key
                    .and_then(|k| self.get_at_slot(&k, now_slot, max_lag))
                    .and_then(|b| raydium_clmm::parse_bitmap_extension(b).ok());
                let refs = self.arrays_slices_at_slot_ro_with_depth_for_pool(
                    venue,
                    pool,
                    d,
                    radius,
                    clmm_depth,
                    now_slot,
                    max_lag,
                );
                if refs.is_empty() {
                    return Err(QuoteError::MissingArrays);
                }
                let mut p = raydium_clmm::ClmmPool::from_accounts(d, cfg, &refs)?
                    .with_bitmap_extension(parsed_ext)
                    .with_has_bitmap_extension(has_ext);
                p.now = now;
                Ok(ExactPool::RaydiumClmm(p))
            }
            Venue::Whirlpool => {
                self.check_clmm_whirlpool_arrays_not_torn(
                    venue,
                    pool,
                    d,
                    radius,
                    self.bitmap_depth.max(1),
                    now_slot,
                    max_lag,
                )?;
                let mut empty: SmallVec<[i32; 8]> = SmallVec::new();
                for id in self.array_ids(venue, d, radius).unwrap_or_default() {
                    if let Some(k) = self.array_key_ro(venue, pool, id) {
                        if self.absent.contains(&k) {
                            empty.push(id as i32);
                        }
                    }
                }
                let refs = self.arrays_slices_at_slot_ro(venue, pool, d, radius, now_slot, max_lag);
                if refs.is_empty() && empty.is_empty() {
                    return Err(QuoteError::MissingArrays);
                }
                Ok(ExactPool::Whirlpool(whirlpool::WhirlpoolPool::from_accounts(
                    d, &refs, &empty,
                )?))
            }
            Venue::MeteoraDlmm => {
                let ext_key = self.bitmap_ext_ro(Venue::MeteoraDlmm, pool);
                let has_ext = match ext_key {
                    Some(k) => !self.absent.contains(&k),
                    None => true,
                };
                if max_lag != u64::MAX {
                    if let (Some(pool_entry), Some(ek)) = (self.accounts.get(pool), ext_key) {
                        if let Some(ee) = self.accounts.get(&ek) {
                            let torn_future = ee.last_write_slot > pool_entry.last_write_slot;
                            let torn_diff_sig = pool_entry.last_txn_sig.is_some()
                                && ee.last_write_slot == pool_entry.last_write_slot
                                && ee.last_txn_sig.is_some()
                                && ee.last_txn_sig != pool_entry.last_txn_sig;
                            if torn_future || torn_diff_sig {
                                return Err(QuoteError::SlotMismatch {
                                    stored: ee.last_write_slot,
                                    requested: now_slot,
                                });
                            }
                        }
                    }
                }
                let parsed_ext = ext_key
                    .and_then(|k| self.get_at_slot(&k, now_slot, max_lag))
                    .and_then(|b| dlmm::parse_bitmap_extension(b).ok());
                let (dlmm_radius, dlmm_depth) = match max_arrays_hint {
                    Some(ma) if ma <= 4 => (radius.max((ma + 1) as i32), ma + 2),
                    _ => (radius.max(6), crate::MAX_TX_ARRAYS + 5),
                };
                let array_ids = self
                    .array_ids_with_depth_for_pool(venue, Some(pool), d, dlmm_radius, dlmm_depth)
                    .unwrap_or_default();
                let refs = self.arrays_slices_at_slot_ro_with_depth_for_pool(
                    venue,
                    pool,
                    d,
                    dlmm_radius,
                    dlmm_depth,
                    now_slot,
                    max_lag,
                );
                if refs.is_empty() {
                    return Err(QuoteError::MissingArrays);
                }
                if max_lag != u64::MAX {
                    if let (Some(pool_entry), Some(active_id)) = (
                        self.accounts.get(pool),
                        crate::bytes::i32_at(d, dlmm::off::ACTIVE_ID),
                    ) {
                        for &id in &array_ids {
                            let Some(k) = self.array_key_ro(venue, pool, id) else {
                                continue;
                            };
                            let Some(ae) = self.accounts.get(&k) else {
                                continue;
                            };
                            let torn_future_slot = ae.last_write_slot > pool_entry.last_write_slot;
                            let torn_same_slot_diff_tx = pool_entry.last_txn_sig.is_some()
                                && ae.last_write_slot == pool_entry.last_write_slot
                                && ae.last_txn_sig.is_some()
                                && ae.last_txn_sig != pool_entry.last_txn_sig;
                            if torn_future_slot || torn_same_slot_diff_tx {
                                return Err(QuoteError::SlotMismatch {
                                    stored: ae.last_write_slot,
                                    requested: now_slot,
                                });
                            }
                        }
                        let active_arr_idx = i64::from(dlmm::bin_id_to_bin_array_index(active_id));
                        if let Some(active_arr_pk) =
                            self.array_key_ro(venue, pool, active_arr_idx)
                        {
                            let entry_matches_pool = |ae: &AccountEntry| -> bool {
                                if pool_entry.last_txn_sig.is_some() {
                                    ae.last_write_slot == pool_entry.last_write_slot
                                        && ae.last_txn_sig == pool_entry.last_txn_sig
                                } else {
                                    ae.last_write_slot == pool_entry.last_write_slot
                                }
                            };
                            let active_ok =
                                self.accounts.get(&active_arr_pk).is_some_and(entry_matches_pool);
                            let other_arr_matched = !active_ok
                                && array_ids
                                    .iter()
                                    .filter(|&&id| id != active_arr_idx)
                                    .filter_map(|&id| self.array_key_ro(venue, pool, id))
                                    .any(|k| self.accounts.get(&k).is_some_and(entry_matches_pool));
                            let active_not_torn =
                                self.accounts.get(&active_arr_pk).is_some_and(|ae| {
                                    ae.last_write_slot < pool_entry.last_write_slot
                                        || (ae.last_write_slot == pool_entry.last_write_slot
                                            && (pool_entry.last_txn_sig.is_none()
                                                || ae.last_txn_sig == pool_entry.last_txn_sig))
                                });
                            let arr_ok = active_ok || (other_arr_matched && active_not_torn);
                            if !arr_ok {
                                return Err(QuoteError::SlotMismatch {
                                    stored: self
                                        .accounts
                                        .get(&active_arr_pk)
                                        .map(|ae| ae.last_write_slot)
                                        .unwrap_or(0),
                                    requested: now_slot,
                                });
                            }
                        }
                    }
                }
                Ok(ExactPool::MeteoraDlmm(
                    dlmm::DlmmPool::from_accounts(d, &refs, has_ext, now_ts, now_slot)?
                        .with_bitmap_extension(parsed_ext),
                ))
            }
        }
    }

    /// Track & return missing dependencies (`base_vault`, `quote_vault`, `base_mint`,
    /// `GlobalConfig`, `FeeConfig`) required to build a `0-ULP` [`pumpswap::PumpSwapPool`] from this store.
    pub fn wanted_pumpswap_keys(&mut self, pool: &Pubkey) -> Vec<Pubkey> {
        self.track(*pool);
        if self.absent.contains(pool) {
            return Vec::new();
        }
        let Some(d) = self.get(pool).map(<[u8]>::to_vec) else {
            return vec![*pool];
        };
        let mut keys: Vec<Pubkey> = [
            key_at(&d, pumpswap::OFF_BASE_VAULT),
            key_at(&d, pumpswap::OFF_QUOTE_VAULT),
            key_at(&d, pumpswap::OFF_BASE_MINT),
            pda::from_b58(pumpswap::PUMPSWAP_GLOBAL_CONFIG_STR),
            pda::from_b58(pumpswap::PUMPSWAP_FEE_CONFIG_STR),
        ]
        .into_iter()
        .flatten()
        .collect();
        for k in &keys {
            self.track(*k);
        }
        keys.retain(|k| !self.accounts.contains_key(k) && !self.absent.contains(k));
        keys
    }

    /// Lock-contention-free (`&self`) slot-pinned `0-ULP` [`pumpswap::PumpSwapPool`] builder.
    pub fn build_pumpswap_at_slot_ro(
        &self,
        pool: &Pubkey,
        now_slot: u64,
        max_lag: u64,
    ) -> Result<pumpswap::PumpSwapPool, QuoteError> {
        let d = self
            .get_at_slot(pool, now_slot, max_lag)
            .ok_or_else(|| QuoteError::SlotMismatch {
                stored: self.diagnostic_slot_of(pool, now_slot),
                requested: now_slot,
            })?;
        let base_pk =
            key_at(d, pumpswap::OFF_BASE_VAULT).ok_or(QuoteError::BadAccount("pumpswap bv"))?;
        let quote_pk =
            key_at(d, pumpswap::OFF_QUOTE_VAULT).ok_or(QuoteError::BadAccount("pumpswap qv"))?;
        let quote_fee_sweep = max_lag != u64::MAX
            && matches!(
                (
                    self.accounts.get(pool),
                    self.accounts.get(&base_pk),
                    self.accounts.get(&quote_pk),
                ),
                (Some(pe), Some(be), Some(qe))
                    if pe.last_write_slot == qe.last_write_slot
                        && pe.last_txn_sig.is_some()
                        && pe.last_txn_sig == qe.last_txn_sig
                        && be.last_write_slot < qe.last_write_slot
            );
        if !quote_fee_sweep {
            self.check_sibling_pair_coherent(&base_pk, &quote_pk, now_slot, max_lag)?;
            if max_lag != u64::MAX {
                if let (Some(pe), Some(be), Some(qe)) = (
                    self.accounts.get(pool),
                    self.accounts.get(&base_pk),
                    self.accounts.get(&quote_pk),
                ) {
                    let is_v2_virtual = d.len() >= pumpswap::OFF_VIRTUAL_QUOTE_RESERVES + 16;
                    let slot_mismatch = if is_v2_virtual {
                        pe.last_write_slot != be.last_write_slot
                            || pe.last_write_slot != qe.last_write_slot
                    } else {
                        pe.last_write_slot > be.last_write_slot
                            || pe.last_write_slot > qe.last_write_slot
                    };
                    let same_slot_diff_b = pe.last_write_slot == be.last_write_slot
                        && pe.last_txn_sig.is_some()
                        && be.last_txn_sig.is_some()
                        && pe.last_txn_sig != be.last_txn_sig;
                    let same_slot_diff_q = pe.last_write_slot == qe.last_write_slot
                        && pe.last_txn_sig.is_some()
                        && qe.last_txn_sig.is_some()
                        && pe.last_txn_sig != qe.last_txn_sig;
                    if slot_mismatch || same_slot_diff_b || same_slot_diff_q {
                        return Err(QuoteError::SlotMismatch {
                            stored: pe.last_write_slot,
                            requested: now_slot,
                        });
                    }
                }
            }
        }
        let base_v = self.vault_at_slot(d, pumpswap::OFF_BASE_VAULT, now_slot, max_lag)?;
        let quote_v = self.vault_at_slot(d, pumpswap::OFF_QUOTE_VAULT, now_slot, max_lag)?;
        let gcfg_pk = pda::from_b58(pumpswap::PUMPSWAP_GLOBAL_CONFIG_STR)
            .ok_or(QuoteError::BadAccount("pumpswap gcfg key"))?;
        let gcfg = if max_lag == u64::MAX {
            self.get_at_slot(&gcfg_pk, now_slot, u64::MAX)
        } else {
            Some(
                self.get_at_slot(&gcfg_pk, now_slot, max_lag)
                    .ok_or_else(|| QuoteError::SlotMismatch {
                        stored: self.diagnostic_slot_of(&gcfg_pk, now_slot),
                        requested: now_slot,
                    })?,
            )
        };
        let fcfg = pda::from_b58(pumpswap::PUMPSWAP_FEE_CONFIG_STR)
            .and_then(|pk| self.get_at_slot(&pk, now_slot, max_lag));
        let base_mint_supply = key_at(d, pumpswap::OFF_BASE_MINT)
            .and_then(|pk| self.get_at_slot(&pk, now_slot, max_lag))
            .and_then(|m| crate::bytes::u64_at(m, 36));
        if max_lag != u64::MAX && (fcfg.is_none() || base_mint_supply.is_none()) {
            return Err(QuoteError::BadAccount("pumpswap fee_cfg or base_mint missing"));
        }
        pumpswap::PumpSwapPool::from_accounts_with_fee_config(
            d,
            gcfg,
            fcfg,
            base_mint_supply,
            base_v,
            quote_v,
        )
    }

    /// Legacy non-slot-pinned arrays reader. Kept for back-compat with
    /// callers that don't yet use [`build_at_slot`]; the production path
    /// goes through [`arrays_at_slot`] instead.
    #[allow(dead_code)]
    fn arrays(&mut self, venue: Venue, pool: &Pubkey, d: &[u8], radius: i32) -> Vec<Vec<u8>> {
        let mut out = vec![];
        for id in self.array_ids(venue, d, radius).unwrap_or_default() {
            if let Some(k) = self.array_key(venue, pool, id) {
                if let Some(a) = self.get(&k) {
                    out.push(a.to_vec());
                }
            }
        }
        out
    }

    /// Zero-copy slot-pinned array slices borrowed directly from `self.accounts`.
    #[allow(dead_code)]
    fn arrays_slices_at_slot_ro<'a>(
        &'a self,
        venue: Venue,
        pool: &Pubkey,
        d: &[u8],
        radius: i32,
        now_slot: u64,
        max_lag: u64,
    ) -> SmallVec<[&'a [u8]; 16]> {
        let depth = if venue == Venue::MeteoraDlmm {
            crate::MAX_TX_ARRAYS + 5
        } else {
            crate::MAX_TX_ARRAYS
        };
        self.arrays_slices_at_slot_ro_with_depth(venue, pool, d, radius, depth, now_slot, max_lag)
    }

    #[allow(clippy::too_many_arguments)]
    fn arrays_slices_at_slot_ro_with_depth<'a>(
        &'a self,
        venue: Venue,
        pool: &Pubkey,
        d: &[u8],
        radius: i32,
        bitmap_depth: usize,
        now_slot: u64,
        max_lag: u64,
    ) -> SmallVec<[&'a [u8]; 16]> {
        self.arrays_slices_at_slot_ro_with_depth_for_pool(
            venue,
            pool,
            d,
            radius,
            bitmap_depth,
            now_slot,
            max_lag,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn arrays_slices_at_slot_ro_with_depth_for_pool<'a>(
        &'a self,
        venue: Venue,
        pool: &Pubkey,
        d: &[u8],
        radius: i32,
        bitmap_depth: usize,
        now_slot: u64,
        max_lag: u64,
    ) -> SmallVec<[&'a [u8]; 16]> {
        let mut out = SmallVec::new();
        if let Some(ids) = self.array_ids_with_depth_for_pool(venue, Some(pool), d, radius, bitmap_depth) {
            for id in ids {
                if let Some(k) = self.array_key_ro(venue, pool, id) {
                    if let Some(a) = self.get_at_slot(&k, now_slot, max_lag) {
                        out.push(a);
                    }
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Helper: a unique 32-byte key from a single byte tag.
    fn key(tag: u8) -> Pubkey {
        let mut k = [0u8; 32];
        k[0] = tag;
        k
    }

    /// Helper: set one bit in a 16×u64 bitmap at array index `idx`
    /// (bit p ↔ array index p − 512) inside pool data at `off`.
    fn set_bitmap_bit(d: &mut [u8], off: usize, idx: i64) {
        let p = idx + 512;
        let word = (p / 64) as usize;
        let bit = p % 64;
        let cur = crate::bytes::u64_at(d, off + 8 * word).unwrap_or(0) | (1u64 << bit);
        d[off + 8 * word..off + 8 * word + 8].copy_from_slice(&cur.to_le_bytes());
    }

    /// [AUDIT-4 P2.2] CLMM: a tick array initialized far outside the
    /// contiguous ±radius still appears in `wanted_keys` via the
    /// in-account `tick_array_bitmap`.
    #[test]
    fn wanted_keys_includes_far_bitmap_array_clmm() {
        let mut store = AccountStore::new();
        let pool = key(50);
        let mut d = vec![0u8; raydium_clmm::POOL_LEN];
        d[raydium_clmm::off::TICK_SPACING..raydium_clmm::off::TICK_SPACING + 2]
            .copy_from_slice(&1u16.to_le_bytes()); // tick_spacing = 1 → step 60
        // Only array index 400 initialized → start tick 400 * 60.
        set_bitmap_bit(&mut d, raydium_clmm::off::TICK_ARRAY_BITMAP, 400);
        store.upsert(pool, 1, &d);
        let keys = store.wanted_keys(Venue::RaydiumClmm, &pool, 1);
        let far = pda::clmm_tick_array(&pool, 400 * 60).unwrap();
        assert!(keys.contains(&far), "far bitmap array must be wanted");
        // Near-side radius arrays still wanted.
        assert!(keys.contains(&pda::clmm_tick_array(&pool, 0).unwrap()));
    }

    /// [AUDIT-4 P2.2] DLMM: nearest initialized bin array on EACH side of
    /// the current index is added even when outside ±radius.
    #[test]
    fn wanted_keys_includes_far_bitmap_arrays_dlmm() {
        let mut store = AccountStore::new();
        let pool = key(51);
        let mut d = vec![0u8; dlmm::LB_PAIR_LEN];
        // active_id = 0 → current bin array index 0.
        set_bitmap_bit(&mut d, dlmm::off::BIN_ARRAY_BITMAP, 100); // above
        set_bitmap_bit(&mut d, dlmm::off::BIN_ARRAY_BITMAP, -212); // below
        store.upsert(pool, 1, &d);
        let keys = store.wanted_keys(Venue::MeteoraDlmm, &pool, 1);
        assert!(keys.contains(&pda::dlmm_bin_array(&pool, 100).unwrap()));
        assert!(keys.contains(&pda::dlmm_bin_array(&pool, -212).unwrap()));
    }

    /// [AUDIT-4 P2.2] An empty bitmap adds nothing beyond ±radius.
    #[test]
    fn wanted_keys_empty_bitmap_unchanged() {
        let mut store = AccountStore::new();
        let pool = key(52);
        let d = vec![0u8; dlmm::LB_PAIR_LEN];
        store.upsert(pool, 1, &d);
        let keys = store.wanted_keys(Venue::MeteoraDlmm, &pool, 1);
        assert!(keys.contains(&pda::dlmm_bin_array(&pool, -1).unwrap()));
        assert!(keys.contains(&pda::dlmm_bin_array(&pool, 0).unwrap()));
        assert!(keys.contains(&pda::dlmm_bin_array(&pool, 1).unwrap()));
        assert!(!keys.contains(&pda::dlmm_bin_array(&pool, 100).unwrap()));
    }

    /// [issue #5] `get_at_slot` admits a key whose stored slot is in
    /// `[requested - max_lag, requested]`. At lag = 2, slot 100 admits
    /// slots 98, 99, 100 — but rejects 97 (too stale) and 101 (future).
    #[test]
    fn get_at_slot_admits_within_lag_window() {
        let mut store = AccountStore::new();
        let k = key(1);
        store.upsert(k, 98, &[1, 2, 3]);
        assert!(store.get_at_slot(&k, 100, 2).is_some());
        assert!(store.get_at_slot(&k, 99, 2).is_some());
        assert!(store.get_at_slot(&k, 98, 2).is_some());
        // 97 < 100 - 2 = 98 → too stale, rejected.
        assert!(store.get_at_slot(&k, 97, 2).is_none());
        // Future slot (101 > 100) — pin refused.
        assert!(store.get_at_slot(&k, 101, 2).is_none());
    }

    /// [issue #5] `max_lag = u64::MAX` disables the slot check — any
    /// stored slot is admissible at any requested slot. This is the
    /// back-compat path used by `build()` when `max_slot_lag = 0`.
    #[test]
    fn get_at_slot_disabled_when_max_lag_is_max() {
        let mut store = AccountStore::new();
        let k = key(2);
        store.upsert(k, 0, &[1]);
        // Past is admissible at any distance when max_lag = u64::MAX.
        assert!(store.get_at_slot(&k, 1_000_000, u64::MAX).is_some());
        assert!(store.get_at_slot(&k, 0, u64::MAX).is_some());
    }

    /// [issue #5] `max_lag = 0` requires the stored slot to equal the
    /// requested slot exactly. Almost never achievable in practice —
    /// effectively disables the store. Documented behaviour.
    #[test]
    fn get_at_slot_strict_when_max_lag_is_zero() {
        let mut store = AccountStore::new();
        let k = key(3);
        store.upsert(k, 100, &[1]);
        assert!(store.get_at_slot(&k, 100, 0).is_some());
        assert!(store.get_at_slot(&k, 99, 0).is_none());
        assert!(store.get_at_slot(&k, 101, 0).is_none());
    }

    /// [issue #5] `slot_of` returns the stored slot for a held key, or
    /// `None` for an absent key. Used by `build_at_slot` to surface the
    /// offending key's stored slot in `QuoteError::SlotMismatch`.
    #[test]
    fn slot_of_returns_stored_slot_or_none() {
        let mut store = AccountStore::new();
        let k = key(4);
        assert!(store.slot_of(&k).is_none());
        store.upsert(k, 42, &[1]);
        assert_eq!(store.slot_of(&k), Some(42));
    }

    /// [issue #5] `build_at_slot` fails closed with `SlotMismatch` when
    /// the pool itself is outside the lag window. We use a RaydiumV4
    /// venue + a synthetic pool account whose stored slot is stale.
    /// The pool bytes are deliberately garbage — the slot check fires
    /// BEFORE the layout decode, so we never reach V4Pool::from_accounts.
    #[test]
    fn build_at_slot_rejects_stale_pool() {
        let mut store = AccountStore::with_max_slot_lag(2);
        let pool = key(5);
        // Insert the pool at slot 50 — way outside the [98, 100] window.
        store.upsert(pool, 50, &[0u8; 200]);
        let err = store
            .build_at_slot(Venue::RaydiumV4, &pool, 1, 0, 100, 2)
            .unwrap_err();
        match err {
            QuoteError::SlotMismatch { stored, requested } => {
                assert_eq!(stored, 50);
                assert_eq!(requested, 100);
            }
            other => panic!("expected SlotMismatch, got {:?}", other),
        }
    }

    /// [issue #5] `with_max_slot_lag` constructs a store with the
    /// specified lag. `Default::default()` keeps lag = 0 (back-compat).
    #[test]
    fn with_max_slot_lag_sets_the_field() {
        let s = AccountStore::with_max_slot_lag(2);
        assert_eq!(s.max_slot_lag(), 2);
        let s2 = AccountStore::default();
        assert_eq!(s2.max_slot_lag(), 0);
        assert_eq!(AccountStore::effective_max_lag(0), u64::MAX);
        assert_eq!(AccountStore::effective_max_lag(2), 2);
    }

    #[test]
    fn watermark_keeps_tracked_static_deps_alive_while_untracked_fail_closed() {
        let mut store = AccountStore::with_max_slot_lag(2);
        let tracked_cfg = key(10);
        let untracked_stale = key(11);
        store.track(tracked_cfg);
        store.upsert(tracked_cfg, 50, &[7, 8, 9]);
        store.upsert(untracked_stale, 50, &[1, 2, 3]);

        // Without watermark advance, both fail at slot 100 (50 < 98).
        assert!(store.get_at_slot(&tracked_cfg, 100, 2).is_none());
        assert!(store.get_at_slot(&untracked_stale, 100, 2).is_none());

        // Advancing Geyser stream watermark to slot 100 promotes verified_slot
        // on tracked_cfg ONLY; last_write_slot remains 50 for honest mutation age.
        store.advance_watermark(100);
        assert_eq!(store.last_write_slot_of(&tracked_cfg), Some(50));
        assert_eq!(store.verified_slot_of(&tracked_cfg), Some(100));
        assert_eq!(store.verified_slot_of(&untracked_stale), Some(50));
        assert_eq!(store.get_at_slot(&tracked_cfg, 100, 2), Some(&[7, 8, 9][..]));
        assert!(store.get_at_slot(&untracked_stale, 100, 2).is_none());

        // Future-slot pin (49 < last_write_slot 50) still fails closed!
        assert!(store.get_at_slot(&tracked_cfg, 49, 2).is_none());

        // Stream reconnect resets watermark back to last_write_slot.
        store.reset_watermark();
        assert!(store.get_at_slot(&tracked_cfg, 100, 2).is_none());
    }

    /// [AUDIT-4 P0.2] In `pool_accounts` allowlist mode the owner filter
    /// is dropped — AmmConfig / tick / bin arrays are only streamed when
    /// explicitly subscribed. A `StreamScope` must therefore restrict
    /// `advance_watermark` promotion to keys the subscription actually
    /// covers (static ∪ dynamic); out-of-scope tracked keys stay stale
    /// instead of looking fresh.
    #[test]
    fn stream_scope_limits_watermark_promotion() {
        use std::sync::{Arc, RwLock};
        let mut store = AccountStore::with_max_slot_lag(2);
        let static_key = key(20);
        let out_of_scope = key(21);
        let dyn_key = key(22);
        for k in [static_key, out_of_scope, dyn_key] {
            store.track(k);
            store.upsert(k, 50, &[9]);
        }

        let dynamic: Arc<RwLock<std::collections::HashSet<String>>> =
            Arc::new(RwLock::new(std::collections::HashSet::new()));
        store.set_stream_scope(Some(StreamScope {
            static_keys: [pda::b58(&static_key)].into_iter().collect(),
            dynamic: dynamic.clone(),
        }));

        store.advance_watermark(100);
        assert_eq!(store.verified_slot_of(&static_key), Some(100));
        assert_eq!(store.verified_slot_of(&out_of_scope), Some(50));
        assert_eq!(store.verified_slot_of(&dyn_key), Some(50));

        // A key joining the dynamic set (mid-stream resubscribe) is
        // promoted immediately, and removing it stops promotion (fail-closed).
        dynamic.write().unwrap().insert(pda::b58(&dyn_key));
        store.advance_watermark(200);
        assert_eq!(store.verified_slot_of(&dyn_key), Some(200));
        assert_eq!(store.verified_slot_of(&out_of_scope), Some(50));

        dynamic.write().unwrap().remove(&pda::b58(&dyn_key));
        assert_eq!(store.verified_slot_of(&dyn_key), Some(50));
    }

    /// [AUDIT-4 P0.2] No scope set → legacy owner-mode behaviour is
    /// unchanged: every tracked key is promoted.
    #[test]
    fn no_stream_scope_keeps_legacy_watermark_behaviour() {
        let mut store = AccountStore::with_max_slot_lag(2);
        let k = key(30);
        store.track(k);
        store.upsert(k, 50, &[9]);
        store.advance_watermark(100);
        assert_eq!(store.verified_slot_of(&k), Some(100));
    }

    #[test]
    fn upsert_from_stream_tracks_and_caps_cleanly() {
        let mut store = AccountStore::with_max_slot_lag(2);
        let k1 = key(41);
        let k2 = key(42);
        let k3 = key(43);
        let s1 = pda::b58(&k1);
        let s2 = pda::b58(&k2);
        let s3 = pda::b58(&k3);

        assert!(store.upsert_from_stream(&s1, 10, &[1], 2));
        assert!(store.upsert_from_stream(&s2, 10, &[2], 2));
        assert!(store.is_tracked(&k1) && store.is_tracked(&k2));
        // Cap reached -> new unseen key rejected
        assert!(!store.upsert_from_stream(&s3, 10, &[3], 2));
        assert!(!store.is_tracked(&k3));
        // Already-held key continues updating even at cap
        assert!(store.upsert_from_stream(&s1, 11, &[1, 9], 2));
        assert_eq!(store.get(&k1), Some(&[1, 9][..]));

        // O(1) watermark promotion & reset fail-closed
        store.advance_watermark(50);
        assert_eq!(store.verified_slot_of(&k1), Some(50));
        assert_eq!(store.get_at_slot(&k1, 50, 2), Some(&[1, 9][..]));
        store.reset_watermark();
        assert_eq!(store.verified_slot_of(&k1), Some(11));
        assert!(store.get_at_slot(&k1, 50, 2).is_none());
    }

    #[test]
    fn build_at_slot_fails_closed_with_missing_arrays_when_unhydrated() {
        // CLMM with pool + AmmConfig present but 0 TickArrays -> MissingArrays
        let mut store = AccountStore::with_max_slot_lag(2);
        let pool = key(60);
        let cfg = key(61);
        let mut d_clmm = vec![0u8; raydium_clmm::POOL_LEN];
        d_clmm[..8].copy_from_slice(&[247, 237, 227, 245, 215, 195, 222, 70]);
        d_clmm[raydium_clmm::off::AMM_CONFIG..raydium_clmm::off::AMM_CONFIG + 32]
            .copy_from_slice(&cfg);
        d_clmm[raydium_clmm::off::TICK_SPACING..raydium_clmm::off::TICK_SPACING + 2]
            .copy_from_slice(&1u16.to_le_bytes());
        store.upsert(pool, 100, &d_clmm);
        store.upsert(cfg, 100, &[0u8; 64]);
        let err = store
            .build_at_slot(Venue::RaydiumClmm, &pool, 1, 0, 100, 2)
            .unwrap_err();
        assert_eq!(err, QuoteError::MissingArrays);

        // Whirlpool with pool present but 0 arrays and 0 absent -> MissingArrays
        let wpool = key(62);
        let mut d_whirl = vec![0u8; whirlpool::WHIRLPOOL_LEN];
        d_whirl[..8].copy_from_slice(&[63, 149, 209, 12, 225, 128, 99, 9]);
        d_whirl[whirlpool::off::TICK_SPACING..whirlpool::off::TICK_SPACING + 2]
            .copy_from_slice(&64u16.to_le_bytes());
        store.upsert(wpool, 100, &d_whirl);
        let err_w = store
            .build_at_slot(Venue::Whirlpool, &wpool, 1, 0, 100, 2)
            .unwrap_err();
        assert_eq!(err_w, QuoteError::MissingArrays);

        // DLMM with pool present but 0 BinArrays -> MissingArrays
        let dpool = key(63);
        let mut d_dlmm = vec![0u8; dlmm::LB_PAIR_LEN];
        d_dlmm[..8].copy_from_slice(&[33, 11, 49, 98, 181, 101, 177, 13]);
        store.upsert(dpool, 100, &d_dlmm);
        let err_d = store
            .build_at_slot(Venue::MeteoraDlmm, &dpool, 1, 0, 100, 2)
            .unwrap_err();
        assert_eq!(err_d, QuoteError::MissingArrays);
    }

    #[test]
    fn tracked_since_prevents_false_watermark_promotion_on_lagging_fetch() {
        let mut store = AccountStore::with_max_slot_lag(2);
        store.advance_watermark(1_000);
        let late_arr = key(99);
        store.track(late_arr);
        assert!(store.shared_tracked_set().read().unwrap().contains(&late_arr));

        // Stale snapshot from slot 990 (10 slots before `track()` at 1_000) must NOT
        // be promoted to 1_000 by `effective_verified_slot`:
        store.upsert_from_rpc(late_arr, 990, &[1u8; 32]);
        assert!(store.get_at_slot(&late_arr, 1_000, 2).is_none());

        // Fresh processed RPC snapshot at slot 999 (within 1 slot of 1_000) anchors
        // cleanly and promotes with subsequent watermarks (1_005):
        store.upsert_from_rpc(late_arr, 999, &[2u8; 32]);
        store.advance_watermark(1_005);
        assert_eq!(store.get_at_slot(&late_arr, 1_005, 2), Some(&[2u8; 32][..]));
    }

    #[test]
    fn intra_slot_sibling_mismatch_rejected_and_matching_sig_accepted() {
        let mut store = AccountStore::with_max_slot_lag(2);
        let pool = key(70);
        let vx = key(71);
        let vy = key(72);
        let mut d_dlmm = vec![0u8; dlmm::LB_PAIR_LEN];
        d_dlmm[..8].copy_from_slice(&[33, 11, 49, 98, 181, 101, 177, 13]);
        d_dlmm[dlmm::off::TOKEN_MINT_X_PROGRAM_FLAG] = 0;
        d_dlmm[dlmm::off::TOKEN_MINT_Y_PROGRAM_FLAG] = 0;
        d_dlmm[dlmm::off::BIN_STEP..dlmm::off::BIN_STEP + 2].copy_from_slice(&10u16.to_le_bytes());
        d_dlmm[dlmm::off::RESERVE_X..dlmm::off::RESERVE_X + 32].copy_from_slice(&vx);
        d_dlmm[dlmm::off::RESERVE_Y..dlmm::off::RESERVE_Y + 32].copy_from_slice(&vy);
        let mut bin_arr = vec![0u8; dlmm::BIN_ARRAY_LEN];
        bin_arr[..8].copy_from_slice(&[92, 142, 92, 220, 5, 148, 70, 181]);
        let arr0_pk = pda::dlmm_bin_array(&pool, 0).expect("dlmm bin_array pda");

        let sig_a = Some([1u8; 8]);
        let sig_b = Some([2u8; 8]);
        // Pool and vaults updated at slot 200 under sig_a, but active bin_array updated under sig_b at same slot 200 -> torn!
        store.upsert_with_meta(pool, 200, 10, sig_a, &d_dlmm);
        store.upsert_with_meta(vx, 200, 11, sig_a, &[1u8; 72]);
        store.upsert_with_meta(vy, 200, 12, sig_a, &[1u8; 72]);
        store.upsert_with_meta(arr0_pk, 200, 13, sig_b, &bin_arr);
        assert!(matches!(
            store.build_at_slot(Venue::MeteoraDlmm, &pool, 0, 0, 200, 2),
            Err(QuoteError::SlotMismatch { .. })
        ));

        // Once active bin_array arrives under matching sig_a (or strictly newer slot 201), build succeeds:
        store.upsert_with_meta(arr0_pk, 200, 14, sig_a, &bin_arr);
        assert!(store.build_at_slot(Venue::MeteoraDlmm, &pool, 0, 0, 200, 2).is_ok());
    }

    #[test]
    fn upsert_from_rpc_preserves_exact_slot_and_pumpswap_global_cfg_fails_closed() {
        let mut store = AccountStore::with_max_slot_lag(2);
        let k = key(75);
        store.track(k);
        store.advance_watermark(500);
        // Far lagging RPC snapshot (slot 400 << watermark 500) preserves rpc_slot=400 and does NOT drop watermark
        store.upsert_from_rpc(k, 400, &[9u8; 8]);
        assert_eq!(store.slot_of(&k), Some(400));
        assert_eq!(store.watermark_slot(), 500);

        // PumpSwap missing/stale GlobalConfig fails closed under finite max_lag
        let pool = key(76);
        let va = key(77);
        let vb = key(78);
        let mut ps = vec![0u8; 300];
        ps[..8].copy_from_slice(&crate::pumpswap::POOL_DISC);
        ps[crate::pumpswap::OFF_LP_SUPPLY..crate::pumpswap::OFF_LP_SUPPLY + 8]
            .copy_from_slice(&1_000u64.to_le_bytes());
        ps[crate::pumpswap::OFF_BASE_MINT..crate::pumpswap::OFF_BASE_MINT + 32].copy_from_slice(&[1u8; 32]);
        ps[crate::pumpswap::OFF_QUOTE_MINT..crate::pumpswap::OFF_QUOTE_MINT + 32].copy_from_slice(&[2u8; 32]);
        ps[crate::pumpswap::OFF_BASE_VAULT..crate::pumpswap::OFF_BASE_VAULT + 32].copy_from_slice(&va);
        ps[crate::pumpswap::OFF_QUOTE_VAULT..crate::pumpswap::OFF_QUOTE_VAULT + 32].copy_from_slice(&vb);
        store.upsert(pool, 500, &ps);
        store.upsert(va, 500, &[0u8; 72]);
        store.upsert(vb, 500, &[0u8; 72]);
        assert!(matches!(
            store.build_pumpswap_at_slot_ro(&pool, 500, 2),
            Err(QuoteError::SlotMismatch { .. })
        ));
    }

    #[test]
    fn rpc_lag_behind_tracked_since_recovers_on_rehydrate_and_promotes() {
        let mut store = AccountStore::with_max_slot_lag(2);
        store.advance_watermark(100);
        let k = key(88);
        store.track(k);

        // Initial RPC fetch lags watermark/tracked_since=100 -> must NOT promote at 105
        store.upsert_from_rpc(k, 98, &[1u8; 8]);
        assert!(!store.is_hydrated_and_promotable(&k));
        store.advance_watermark(105);
        assert!(store.get_at_slot(&k, 105, 2).is_none());

        // Re-hydrating after RPC slot catches up past tracked_since unlocks promotion
        store.upsert_from_rpc(k, 106, &[1u8; 8]);
        assert!(store.is_hydrated_and_promotable(&k));
        store.advance_watermark(110);
        assert_eq!(store.get_at_slot(&k, 110, 2), Some(&[1u8; 8][..]));
    }

    #[test]
    fn reset_watermark_clears_absent_and_whirlpool_rejects_torn_future_tick_array() {
        let mut store = AccountStore::with_max_slot_lag(2);
        let missing = key(91);
        store.mark_absent(missing);
        assert!(store.contains_or_absent(&missing));
        store.reset_watermark();
        assert!(!store.contains_or_absent(&missing));

        let wpool = key(92);
        let mut d_whirl = vec![0u8; whirlpool::WHIRLPOOL_LEN];
        d_whirl[..8].copy_from_slice(&[63, 149, 209, 12, 225, 128, 99, 9]);
        d_whirl[whirlpool::off::TICK_SPACING..whirlpool::off::TICK_SPACING + 2]
            .copy_from_slice(&64u16.to_le_bytes());
        d_whirl[whirlpool::off::FEE_TIER_INDEX_SEED..whirlpool::off::FEE_TIER_INDEX_SEED + 2]
            .copy_from_slice(&64u16.to_le_bytes());
        let ta0_pk = pda::whirlpool_tick_array(&wpool, 0).expect("whirlpool tick array");
        let mut ta0 = vec![0u8; 9988];
        ta0[..8].copy_from_slice(&[69, 97, 189, 190, 110, 7, 66, 187]);

        let sig_a = Some([0xAAu8; 8]);
        let sig_b = Some([0xBBu8; 8]);
        // Pool at slot 300, tick_array older at slot 299 -> valid (small swap didn't cross a tick):
        store.upsert_with_meta(wpool, 300, 5, sig_a, &d_whirl);
        store.upsert_with_meta(ta0_pk, 299, 4, sig_a, &ta0);
        store.advance_watermark(300);
        assert!(store.build_at_slot(Venue::Whirlpool, &wpool, 0, 0, 300, 2).is_ok());

        // Tick array updated in SAME slot 300 under DIFFERENT tx_sig -> torn!
        store.upsert_with_meta(ta0_pk, 300, 6, sig_b, &ta0);
        assert!(matches!(
            store.build_at_slot(Venue::Whirlpool, &wpool, 0, 0, 300, 2),
            Err(QuoteError::SlotMismatch { .. })
        ));

        // Tick array mutated at slot 301 ahead of pool still at slot 300 -> torn!
        store.upsert_with_meta(ta0_pk, 301, 7, sig_b, &ta0);
        store.advance_watermark(301);
        assert!(matches!(
            store.build_at_slot(Venue::Whirlpool, &wpool, 0, 0, 301, 2),
            Err(QuoteError::SlotMismatch { .. })
        ));
    }

    #[test]
    fn dlmm_and_pumpswap_reject_torn_future_and_rpc_mismatched_siblings() {
        let mut store = AccountStore::with_max_slot_lag(2);

        // 1. MeteoraDlmm: BinArray at slot 201 ahead of LbPair at slot 200 MUST be rejected!
        let dpool = key(101);
        let dvx = key(102);
        let dvy = key(103);
        let mut d_dlmm = vec![0u8; dlmm::LB_PAIR_LEN];
        d_dlmm[..8].copy_from_slice(&[33, 11, 49, 98, 181, 101, 177, 13]);
        d_dlmm[dlmm::off::TOKEN_MINT_X_PROGRAM_FLAG] = 0;
        d_dlmm[dlmm::off::TOKEN_MINT_Y_PROGRAM_FLAG] = 0;
        d_dlmm[dlmm::off::BIN_STEP..dlmm::off::BIN_STEP + 2].copy_from_slice(&10u16.to_le_bytes());
        d_dlmm[dlmm::off::RESERVE_X..dlmm::off::RESERVE_X + 32].copy_from_slice(&dvx);
        d_dlmm[dlmm::off::RESERVE_Y..dlmm::off::RESERVE_Y + 32].copy_from_slice(&dvy);
        let mut bin_arr = vec![0u8; dlmm::BIN_ARRAY_LEN];
        bin_arr[..8].copy_from_slice(&[92, 142, 92, 220, 5, 148, 70, 181]);
        let arr0_pk = pda::dlmm_bin_array(&dpool, 0).expect("dlmm bin_array pda");

        store.upsert_with_meta(dpool, 200, 1, Some([1u8; 8]), &d_dlmm);
        store.upsert_with_meta(dvx, 200, 2, Some([1u8; 8]), &[1u8; 72]);
        store.upsert_with_meta(dvy, 200, 3, Some([1u8; 8]), &[1u8; 72]);
        store.upsert_with_meta(arr0_pk, 201, 4, Some([2u8; 8]), &bin_arr);
        assert!(matches!(
            store.build_at_slot(Venue::MeteoraDlmm, &dpool, 0, 0, 201, 2),
            Err(QuoteError::SlotMismatch { .. })
        ));

        // 2. MeteoraDlmm: stale active BinArray at slot 199 with Geyser LbPair at slot 200 MUST be rejected!
        let dpool2 = key(110);
        let dvx2 = key(111);
        let dvy2 = key(112);
        let mut d_dlmm2 = vec![0u8; dlmm::LB_PAIR_LEN];
        d_dlmm2[..8].copy_from_slice(&[33, 11, 49, 98, 181, 101, 177, 13]);
        d_dlmm2[dlmm::off::TOKEN_MINT_X_PROGRAM_FLAG] = 0;
        d_dlmm2[dlmm::off::TOKEN_MINT_Y_PROGRAM_FLAG] = 0;
        d_dlmm2[dlmm::off::BIN_STEP..dlmm::off::BIN_STEP + 2].copy_from_slice(&10u16.to_le_bytes());
        d_dlmm2[dlmm::off::RESERVE_X..dlmm::off::RESERVE_X + 32].copy_from_slice(&dvx2);
        d_dlmm2[dlmm::off::RESERVE_Y..dlmm::off::RESERVE_Y + 32].copy_from_slice(&dvy2);
        let arr0_pk2 = pda::dlmm_bin_array(&dpool2, 0).expect("dlmm bin_array2 pda");
        store.upsert_with_meta(dpool2, 200, 10, Some([3u8; 8]), &d_dlmm2);
        store.upsert_with_meta(dvx2, 200, 11, Some([3u8; 8]), &[1u8; 72]);
        store.upsert_with_meta(dvy2, 200, 12, Some([3u8; 8]), &[1u8; 72]);
        store.upsert_with_meta(arr0_pk2, 199, 9, Some([4u8; 8]), &bin_arr);
        assert!(matches!(
            store.build_at_slot(Venue::MeteoraDlmm, &dpool2, 0, 0, 200, 2),
            Err(QuoteError::SlotMismatch { .. })
        ));

        // 3. RPC-hydrated sibling vaults (`last_txn_sig == None`) at mismatched slots MUST be rejected!
        let k1 = key(104);
        let k2 = key(105);
        store.upsert_from_rpc(k1, 300, &[0u8; 72]);
        store.upsert_from_rpc(k2, 305, &[0u8; 72]);
        assert!(matches!(
            store.check_sibling_pair_coherent(&k1, &k2, 305, 2),
            Err(QuoteError::SlotMismatch { .. })
        ));
        store.upsert_from_rpc(k1, 305, &[0u8; 72]);
        assert!(store.check_sibling_pair_coherent(&k1, &k2, 305, 2).is_ok());

        // 4. PumpSwap V2 (len=301 with virtual_quote_reserves): ANY slot mismatch between pool & vaults rejected!
        //    PumpSwap V1 (len=211): older pool (400) vs newer vaults (401) accepted while future pool (401) vs older vaults (400) rejected.
        let ppool = key(106);
        let pva = key(107);
        let pvb = key(108);
        let base_mint = key(109);
        let mut ps = vec![0u8; 301];
        ps[..8].copy_from_slice(&crate::pumpswap::POOL_DISC);
        ps[crate::pumpswap::OFF_LP_SUPPLY..crate::pumpswap::OFF_LP_SUPPLY + 8]
            .copy_from_slice(&1_000u64.to_le_bytes());
        ps[crate::pumpswap::OFF_BASE_MINT..crate::pumpswap::OFF_BASE_MINT + 32]
            .copy_from_slice(&base_mint);
        ps[crate::pumpswap::OFF_QUOTE_MINT..crate::pumpswap::OFF_QUOTE_MINT + 32]
            .copy_from_slice(&[2u8; 32]);
        ps[crate::pumpswap::OFF_BASE_VAULT..crate::pumpswap::OFF_BASE_VAULT + 32]
            .copy_from_slice(&pva);
        ps[crate::pumpswap::OFF_QUOTE_VAULT..crate::pumpswap::OFF_QUOTE_VAULT + 32]
            .copy_from_slice(&pvb);

        let gcfg_pk = pda::from_b58(crate::pumpswap::PUMPSWAP_GLOBAL_CONFIG_STR).unwrap();
        let fcfg_pk = pda::from_b58(crate::pumpswap::PUMPSWAP_FEE_CONFIG_STR).unwrap();
        let mut gcfg = vec![0u8; 64];
        gcfg[8..40].copy_from_slice(&[7u8; 32]);
        gcfg[40..48].copy_from_slice(&20u64.to_le_bytes());
        let mut fcfg = vec![0u8; 160];
        fcfg[..8].copy_from_slice(&crate::pumpswap::FEE_CONFIG_DISC);
        let mut mint_bytes = vec![0u8; 82];
        mint_bytes[36..44].copy_from_slice(&1_000_000_000_000u64.to_le_bytes());

        let mut spl_tok = vec![0u8; 72];
        spl_tok[64..72].copy_from_slice(&5_000_000_000u64.to_le_bytes());

        store.upsert(gcfg_pk, 401, &gcfg);
        store.upsert(fcfg_pk, 401, &fcfg);
        store.upsert(base_mint, 401, &mint_bytes);
        store.upsert_with_meta(ppool, 401, 2, Some([9u8; 8]), &ps);
        store.upsert_with_meta(pva, 400, 1, Some([8u8; 8]), &spl_tok);
        store.upsert_with_meta(pvb, 400, 1, Some([8u8; 8]), &spl_tok);
        assert!(matches!(
            store.build_pumpswap_at_slot_ro(&ppool, 401, 2),
            Err(QuoteError::SlotMismatch { .. })
        ));

        let ppool2 = key(113);
        let pva2 = key(114);
        let pvb2 = key(115);
        let mut ps2 = ps.clone();
        ps2[crate::pumpswap::OFF_BASE_VAULT..crate::pumpswap::OFF_BASE_VAULT + 32]
            .copy_from_slice(&pva2);
        ps2[crate::pumpswap::OFF_QUOTE_VAULT..crate::pumpswap::OFF_QUOTE_VAULT + 32]
            .copy_from_slice(&pvb2);
        store.upsert_with_meta(ppool2, 400, 1, Some([8u8; 8]), &ps2);
        store.upsert_with_meta(pva2, 401, 3, Some([0xA1u8; 8]), &spl_tok);
        store.upsert_with_meta(pvb2, 401, 4, Some([0xA1u8; 8]), &spl_tok);
        assert!(matches!(
            store.build_pumpswap_at_slot_ro(&ppool2, 401, 2),
            Err(QuoteError::SlotMismatch { .. })
        ));

        // Synchronized V2 pool + vaults in the same slot + tx_sig passes cleanly.
        store.upsert_with_meta(ppool2, 401, 5, Some([0xA1u8; 8]), &ps2);
        assert!(store.build_pumpswap_at_slot_ro(&ppool2, 401, 2).is_ok());

        // Legacy V1 pool (len = MIN_POOL_LEN = 211, no virtual_quote_reserves) still accepts older pool (400) vs newer vaults (401).
        let ppool_v1 = key(116);
        let pva_v1 = key(117);
        let pvb_v1 = key(118);
        let mut ps_v1 = vec![0u8; crate::pumpswap::MIN_POOL_LEN];
        ps_v1.copy_from_slice(&ps[..crate::pumpswap::MIN_POOL_LEN]);
        ps_v1[crate::pumpswap::OFF_BASE_VAULT..crate::pumpswap::OFF_BASE_VAULT + 32]
            .copy_from_slice(&pva_v1);
        ps_v1[crate::pumpswap::OFF_QUOTE_VAULT..crate::pumpswap::OFF_QUOTE_VAULT + 32]
            .copy_from_slice(&pvb_v1);
        store.upsert_with_meta(ppool_v1, 400, 1, Some([8u8; 8]), &ps_v1);
        store.upsert_with_meta(pva_v1, 401, 6, Some([0xB1u8; 8]), &spl_tok);
        store.upsert_with_meta(pvb_v1, 401, 7, Some([0xB1u8; 8]), &spl_tok);
        assert!(store.build_pumpswap_at_slot_ro(&ppool_v1, 401, 2).is_ok());
    }

    #[test]
    fn svm_metadata_roundtrip_preserves_owner_and_lamports() {
        let mut store = AccountStore::new();
        let pk = key(201);
        let owner = [0x42u8; 32];
        store.upsert_from_rpc_with_meta(pk, 100, owner, 2_039_280, &[1, 2, 3]);
        assert_eq!(
            store.get_account_for_svm(&pk),
            Some((owner, 2_039_280, [1u8, 2, 3].as_slice()))
        );

        let owner2 = [0x77u8; 32];
        store.upsert_with_full_meta(pk, 101, 4, Some([0xAB; 8]), owner2, 5_000_000, &[9, 8]);
        assert_eq!(
            store.get_account_for_svm(&pk),
            Some((owner2, 5_000_000, [9u8, 8].as_slice()))
        );
    }

    #[test]
    fn clmm_wanted_keys_and_torn_check_cover_extension_and_bitmap_depth() {
        let mut store = AccountStore::with_max_slot_lag(2);
        store.set_bitmap_depth(3);
        assert_eq!(store.bitmap_depth(), 3);

        let pool = key(210);
        let cfg_pk = key(211);
        let mut pool_d = vec![0u8; raydium_clmm::POOL_LEN];
        pool_d[..8].copy_from_slice(&[247, 237, 227, 245, 215, 195, 222, 70]);
        pool_d[raydium_clmm::off::AMM_CONFIG..raydium_clmm::off::AMM_CONFIG + 32]
            .copy_from_slice(&cfg_pk);
        pool_d[raydium_clmm::off::TICK_SPACING..raydium_clmm::off::TICK_SPACING + 2]
            .copy_from_slice(&1u16.to_le_bytes()); // stride = 60
        pool_d[raydium_clmm::off::LIQUIDITY..raydium_clmm::off::LIQUIDITY + 16]
            .copy_from_slice(&1_000_000u128.to_le_bytes());
        pool_d[raydium_clmm::off::SQRT_PRICE..raydium_clmm::off::SQRT_PRICE + 16]
            .copy_from_slice(&(1u128 << 64).to_le_bytes());

        let mut cfg_d = vec![0u8; 64];
        cfg_d[..8].copy_from_slice(&[218, 244, 33, 104, 203, 203, 43, 111]);
        cfg_d[raydium_clmm::off::CFG_TICK_SPACING..raydium_clmm::off::CFG_TICK_SPACING + 2]
            .copy_from_slice(&1u16.to_le_bytes());
        cfg_d[raydium_clmm::off::CFG_TRADE_FEE_RATE..raydium_clmm::off::CFG_TRADE_FEE_RATE + 4]
            .copy_from_slice(&2_500u32.to_le_bytes());

        // Set 3 arrays above cur=0 in default bitmap: slots 100, 200, 300, plus 1 in extension: slot 600.
        set_bitmap_bit(&mut pool_d, raydium_clmm::off::TICK_ARRAY_BITMAP, 100);
        set_bitmap_bit(&mut pool_d, raydium_clmm::off::TICK_ARRAY_BITMAP, 200);
        set_bitmap_bit(&mut pool_d, raydium_clmm::off::TICK_ARRAY_BITMAP, 300);

        let mut ext_d = vec![0u8; raydium_clmm::TICK_ARRAY_BITMAP_EXT_LEN];
        // slot 600 => rel = 600 - 512 = 88 => seg 0, word 1, bit 24
        let byte_off = 40 + (88 / 64) * 8;
        let w = 1u64 << (88 % 64);
        ext_d[byte_off..byte_off + 8].copy_from_slice(&w.to_le_bytes());
        let ext_pk = pda::clmm_bitmap_extension(&pool).unwrap();

        store.upsert(pool, 100, &pool_d);
        store.upsert(cfg_pk, 100, &cfg_d);
        store.upsert(ext_pk, 100, &ext_d);

        // With depth=4, both default bitmap slots (100, 200, 300) and extension slot (600) are wanted!
        let wanted = store.wanted_keys_with_bitmap_depth(Venue::RaydiumClmm, &pool, 1, 4);
        assert!(wanted.contains(&pda::clmm_tick_array(&pool, 600 * 60).unwrap()));

        // Insert a valid tick array at slot 0 and a torn future tick array at the 3rd bitmap slot (300).
        let mut ta0 = vec![0u8; raydium_clmm::TICK_ARRAY_LEN];
        ta0[..8].copy_from_slice(&[192, 155, 85, 205, 49, 249, 129, 42]);
        let mut ta300 = ta0.clone();
        ta300[40..44].copy_from_slice(&(300i32 * 60).to_le_bytes());
        store.upsert(pda::clmm_tick_array(&pool, 0).unwrap(), 100, &ta0);
        store.upsert(pda::clmm_tick_array(&pool, 300 * 60).unwrap(), 101, &ta300);

        // Torn 3rd bitmap array (slot 101 > pool slot 100) must be caught by check_clmm_whirlpool_arrays_not_torn!
        assert!(matches!(
            store.build_at_slot_ro(Venue::RaydiumClmm, &pool, 1, 0, 101, 2),
            Err(QuoteError::SlotMismatch { stored: 101, requested: 101 })
        ));
    }

    #[test]
    fn lot3_red_stream_scope_union_promotes_static_configs_and_arrays() {
        let mut store = AccountStore::with_max_slot_lag(2);
        let pool = key(220);
        let va = key(221);
        let vb = key(222);
        let cfg = key(223);
        let ta0 = key(224);

        let full_scope: HashSet<String> = [pool, va, vb, cfg, ta0]
            .iter()
            .map(|k| bs58::encode(k).into_string())
            .collect();
        let dyn_scope = std::sync::Arc::new(parking_lot::RwLock::new(
            [pool, va, vb].into_iter().collect::<rustc_hash::FxHashSet<[u8; 32]>>(),
        ));
        store.set_stream_scope(Some(StreamScope {
            static_keys: HashSet::new(),
            dynamic: std::sync::Arc::new(std::sync::RwLock::new(full_scope)),
        }));
        store.set_binary_dynamic_scope(Some(dyn_scope));

        store.track(pool);
        store.track(va);
        store.track(vb);
        store.track(cfg);
        store.track(ta0);
        store.upsert_from_rpc(pool, 100, &[1u8; 8]);
        store.upsert_from_rpc(va, 100, &[2u8; 8]);
        store.upsert_from_rpc(vb, 100, &[3u8; 8]);
        store.upsert_from_rpc(cfg, 100, &[4u8; 8]);
        store.upsert_from_rpc(ta0, 100, &[5u8; 8]);

        // Advance watermark to slot 105 (> 100 + max_lag 2) on a pool swap without cfg/ta0 mutating.
        store.upsert_with_meta(pool, 105, 1, Some([9u8; 8]), &[1u8; 8]);
        store.advance_watermark(105);
        assert!(
            store.get_at_slot(&cfg, 105, 2).is_some(),
            "cfg in full stream_scope must be watermark-promoted even when absent from binary_dynamic_scope"
        );
        assert!(
            store.get_at_slot(&ta0, 105, 2).is_some(),
            "ta0 in full stream_scope must be watermark-promoted even when absent from binary_dynamic_scope"
        );
    }

    #[test]
    fn lot3_red_dlmm_extension_bitmap_loaded_in_store_and_torn_checked() {
        let mut store = AccountStore::with_max_slot_lag(2);
        let pool = key(230);
        let vx = key(231);
        let vy = key(232);
        let ext_pk = pda::dlmm_bitmap_extension(&pool).unwrap();
        let arr511_pk = pda::dlmm_bin_array(&pool, 511).unwrap();
        let arr520_pk = pda::dlmm_bin_array(&pool, 520).unwrap();

        let mut d_pool = vec![0u8; dlmm::LB_PAIR_LEN];
        d_pool[..8].copy_from_slice(&[33, 11, 49, 98, 181, 101, 177, 13]);
        d_pool[dlmm::off::ACTIVE_ID..dlmm::off::ACTIVE_ID + 4]
            .copy_from_slice(&(511i32 * 70 + 1).to_le_bytes());
        d_pool[dlmm::off::BIN_STEP..dlmm::off::BIN_STEP + 2].copy_from_slice(&10u16.to_le_bytes());
        d_pool[dlmm::off::RESERVE_X..dlmm::off::RESERVE_X + 32].copy_from_slice(&vx);
        d_pool[dlmm::off::RESERVE_Y..dlmm::off::RESERVE_Y + 32].copy_from_slice(&vy);

        // Set bit 520 in DLMM BinArrayBitmapExtension: rel = 520 - 512 = 8 -> seg 0, word 0, bit 8.
        let mut ext_d = vec![0u8; dlmm::BIN_ARRAY_BITMAP_EXT_LEN];
        ext_d[..8].copy_from_slice(&[80, 111, 124, 113, 55, 237, 18, 5]);
        ext_d[40..48].copy_from_slice(&(1u64 << 8).to_le_bytes());

        let mut arr511 = vec![0u8; dlmm::BIN_ARRAY_LEN];
        arr511[..8].copy_from_slice(&[92, 142, 92, 220, 5, 148, 70, 181]);
        arr511[8..16].copy_from_slice(&511i64.to_le_bytes());
        let mut arr520 = vec![0u8; dlmm::BIN_ARRAY_LEN];
        arr520[..8].copy_from_slice(&[92, 142, 92, 220, 5, 148, 70, 181]);
        arr520[8..16].copy_from_slice(&520i64.to_le_bytes());

        store.upsert(pool, 100, &d_pool);
        store.upsert(vx, 100, &[1u8; 72]);
        store.upsert(vy, 100, &[1u8; 72]);
        store.upsert(ext_pk, 100, &ext_d);
        store.upsert(arr511_pk, 100, &arr511);
        store.upsert(arr520_pk, 100, &arr520);

        let wanted = store.wanted_keys_with_bitmap_depth(Venue::MeteoraDlmm, &pool, 1, 4);
        assert!(wanted.contains(&arr520_pk) || store.accounts.contains_key(&arr520_pk));
        let built = store
            .build_at_slot_ro(Venue::MeteoraDlmm, &pool, 1, 0, 100, 2)
            .expect("dlmm builds");
        match built {
            ExactPool::MeteoraDlmm(dp) => {
                assert!(
                    dp.bin_arrays.contains_key(&520),
                    "extension BinArray(520) must be loaded into DlmmPool"
                );
            }
            _ => panic!("wrong variant"),
        }
    }

    #[test]
    fn lot3_red_clmm_absent_bitmap_extension_yields_insufficient_liquidity() {
        let mut store = AccountStore::with_max_slot_lag(2);
        let pool = key(240);
        let cfg_pk = key(241);
        let ext_pk = pda::clmm_bitmap_extension(&pool).unwrap();
        let ta0_pk = pda::clmm_tick_array(&pool, 0).unwrap();

        let mut pool_d = vec![0u8; raydium_clmm::POOL_LEN];
        pool_d[..8].copy_from_slice(&[247, 237, 227, 245, 215, 195, 222, 70]);
        pool_d[raydium_clmm::off::AMM_CONFIG..raydium_clmm::off::AMM_CONFIG + 32]
            .copy_from_slice(&cfg_pk);
        pool_d[raydium_clmm::off::TICK_SPACING..raydium_clmm::off::TICK_SPACING + 2]
            .copy_from_slice(&1u16.to_le_bytes());
        pool_d[raydium_clmm::off::LIQUIDITY..raydium_clmm::off::LIQUIDITY + 16]
            .copy_from_slice(&1_000_000u128.to_le_bytes());
        pool_d[raydium_clmm::off::SQRT_PRICE..raydium_clmm::off::SQRT_PRICE + 16]
            .copy_from_slice(&(1u128 << 64).to_le_bytes());
        set_bitmap_bit(&mut pool_d, raydium_clmm::off::TICK_ARRAY_BITMAP, 0);

        let mut cfg_d = vec![0u8; 64];
        cfg_d[..8].copy_from_slice(&[218, 244, 33, 104, 203, 203, 43, 111]);
        cfg_d[raydium_clmm::off::CFG_TICK_SPACING..raydium_clmm::off::CFG_TICK_SPACING + 2]
            .copy_from_slice(&1u16.to_le_bytes());
        cfg_d[raydium_clmm::off::CFG_TRADE_FEE_RATE..raydium_clmm::off::CFG_TRADE_FEE_RATE + 4]
            .copy_from_slice(&2_500u32.to_le_bytes());

        let mut ta0 = vec![0u8; raydium_clmm::TICK_ARRAY_LEN];
        ta0[..8].copy_from_slice(&[192, 155, 85, 205, 49, 249, 129, 42]);

        store.upsert(pool, 100, &pool_d);
        store.upsert(cfg_pk, 100, &cfg_d);
        store.upsert(ta0_pk, 100, &ta0);
        store.mark_absent(ext_pk);

        let clmm = store
            .build_at_slot_ro(Venue::RaydiumClmm, &pool, 1, 0, 100, 2)
            .expect("clmm builds with absent ext");
        // Trade large enough to exhaust initialized array 0 and search beyond default bitmap.
        let res = clmm.quote_exact_in_bounded(10_000_000_000, true, 6);
        assert!(
            matches!(res, Err(QuoteError::InsufficientLiquidity)),
            "absent CLMM extension must yield InsufficientLiquidity, got {res:?}"
        );
    }

    #[test]
    fn lot3_red_anti_tearing_cpmm_pool_ahead_dlmm_non_active_lp_and_pumpswap_fee_sweep() {
        let mut store = AccountStore::with_max_slot_lag(2);

        // (a) Raydium CPMM: pool mutated at slot 101 while vaults are still at slot 100 -> must reject!
        let cpool = key(242);
        let cva = key(243);
        let cvb = key(244);
        let ccfg = key(245);
        let mut cpmm_d = vec![0u8; 637];
        cpmm_d[..8].copy_from_slice(&[247, 237, 227, 245, 215, 195, 222, 70]);
        cpmm_d[8..40].copy_from_slice(&ccfg);
        cpmm_d[cp::CPMM_OFF_VAULT_0..cp::CPMM_OFF_VAULT_0 + 32].copy_from_slice(&cva);
        cpmm_d[cp::CPMM_OFF_VAULT_1..cp::CPMM_OFF_VAULT_1 + 32].copy_from_slice(&cvb);
        let mut cfg_b = vec![0u8; 116];
        cfg_b[..8].copy_from_slice(&[218, 244, 33, 104, 203, 203, 43, 111]);
        let mut spl_v = vec![0u8; 72];
        spl_v[64..72].copy_from_slice(&5_000_000_000u64.to_le_bytes());

        store.upsert_with_meta(ccfg, 100, 1, None, &cfg_b);
        store.upsert_with_meta(cva, 100, 2, Some([1u8; 8]), &spl_v);
        store.upsert_with_meta(cvb, 100, 3, Some([1u8; 8]), &spl_v);
        store.upsert_with_meta(cpool, 101, 4, Some([2u8; 8]), &cpmm_d);
        assert!(
            matches!(
                store.build_at_slot_ro(Venue::RaydiumCpmm, &cpool, 1, 0, 101, 2),
                Err(QuoteError::SlotMismatch { .. })
            ),
            "CPMM pool ahead of vaults must reject as torn"
        );

        // (b) Meteora DLMM: LP updates LbPair + non-active BinArray(2) at slot 105 while active BinArray(0) stays at 100 -> allowed!
        let dpool = key(246);
        let dvx = key(247);
        let dvy = key(248);
        let mut d_dlmm = vec![0u8; dlmm::LB_PAIR_LEN];
        d_dlmm[..8].copy_from_slice(&[33, 11, 49, 98, 181, 101, 177, 13]);
        d_dlmm[dlmm::off::BIN_STEP..dlmm::off::BIN_STEP + 2].copy_from_slice(&10u16.to_le_bytes());
        d_dlmm[dlmm::off::RESERVE_X..dlmm::off::RESERVE_X + 32].copy_from_slice(&dvx);
        d_dlmm[dlmm::off::RESERVE_Y..dlmm::off::RESERVE_Y + 32].copy_from_slice(&dvy);
        let mut arr0 = vec![0u8; dlmm::BIN_ARRAY_LEN];
        arr0[..8].copy_from_slice(&[92, 142, 92, 220, 5, 148, 70, 181]);
        let mut arr2 = arr0.clone();
        arr2[8..16].copy_from_slice(&2i64.to_le_bytes());
        let arr0_pk = pda::dlmm_bin_array(&dpool, 0).unwrap();
        let arr2_pk = pda::dlmm_bin_array(&dpool, 2).unwrap();
        store.upsert_with_meta(arr0_pk, 100, 1, Some([0x11; 8]), &arr0);
        store.upsert_with_meta(dpool, 105, 2, Some([0x22; 8]), &d_dlmm);
        store.upsert_with_meta(dvx, 105, 3, Some([0x22; 8]), &spl_v);
        store.upsert_with_meta(dvy, 105, 4, Some([0x22; 8]), &spl_v);
        store.upsert_with_meta(arr2_pk, 105, 5, Some([0x22; 8]), &arr2);
        assert!(
            store.build_at_slot_ro(Venue::MeteoraDlmm, &dpool, 2, 0, 105, 2).is_ok(),
            "DLMM LP TX updating LbPair + BinArray(2) should not falsely lock out active BinArray(0)"
        );

        // (c) PumpSwap v2 fee sweep: Pool + quote_vault updated together at (105, sig_fee) while base_vault stays at 100 -> allowed!
        let ppool = key(249);
        let pva = key(250);
        let pvb = key(251);
        let base_mint = key(252);
        let mut ps = vec![0u8; 301];
        ps[..8].copy_from_slice(&crate::pumpswap::POOL_DISC);
        ps[crate::pumpswap::OFF_LP_SUPPLY..crate::pumpswap::OFF_LP_SUPPLY + 8]
            .copy_from_slice(&1_000u64.to_le_bytes());
        ps[crate::pumpswap::OFF_BASE_MINT..crate::pumpswap::OFF_BASE_MINT + 32]
            .copy_from_slice(&base_mint);
        ps[crate::pumpswap::OFF_QUOTE_MINT..crate::pumpswap::OFF_QUOTE_MINT + 32]
            .copy_from_slice(&[2u8; 32]);
        ps[crate::pumpswap::OFF_BASE_VAULT..crate::pumpswap::OFF_BASE_VAULT + 32]
            .copy_from_slice(&pva);
        ps[crate::pumpswap::OFF_QUOTE_VAULT..crate::pumpswap::OFF_QUOTE_VAULT + 32]
            .copy_from_slice(&pvb);
        let gcfg_pk = pda::from_b58(crate::pumpswap::PUMPSWAP_GLOBAL_CONFIG_STR).unwrap();
        let fcfg_pk = pda::from_b58(crate::pumpswap::PUMPSWAP_FEE_CONFIG_STR).unwrap();
        let mut gcfg = vec![0u8; 64];
        gcfg[8..40].copy_from_slice(&[7u8; 32]);
        gcfg[40..48].copy_from_slice(&20u64.to_le_bytes());
        let mut fcfg = vec![0u8; 160];
        fcfg[..8].copy_from_slice(&crate::pumpswap::FEE_CONFIG_DISC);
        let mut mint_bytes = vec![0u8; 82];
        mint_bytes[36..44].copy_from_slice(&1_000_000_000_000u64.to_le_bytes());
        store.upsert(gcfg_pk, 105, &gcfg);
        store.upsert(fcfg_pk, 105, &fcfg);
        store.upsert(base_mint, 105, &mint_bytes);
        store.track(pva);
        store.advance_watermark(105);
        store.upsert_with_meta(pva, 100, 1, Some([0x10; 8]), &spl_v);
        store.upsert_with_meta(pvb, 105, 2, Some([0x33; 8]), &spl_v);
        store.upsert_with_meta(ppool, 105, 3, Some([0x33; 8]), &ps);
        assert!(
            store.build_pumpswap_at_slot_ro(&ppool, 105, 2).is_ok(),
            "PumpSwap fee sweep updating pool + quote_vault together must be accepted"
        );
    }

    #[test]
    fn slot_txn_sig_ring_prevents_aba_and_resets_on_next_slot() {
        let mut store = AccountStore::new();
        let pk: Pubkey = [0x42u8; 32];
        let sig_a = [1u8, 2, 3, 4, 5, 6, 7, 8];
        let sig_b = [9u8, 8, 7, 6, 5, 4, 3, 2];
        let a_u64 = u64::from_le_bytes(sig_a);
        let b_u64 = u64::from_le_bytes(sig_b);
        store.upsert_with_meta(pk, 500, 1, Some(sig_a), &[1u8; 8]);
        store.upsert_with_meta(pk, 500, 2, Some(sig_b), &[2u8; 8]);
        // Both sig_A and sig_B remain recognized inside slot 500 (anti-ABA).
        assert!(store.has_applied_tx(&pk, 500, a_u64));
        assert!(store.has_applied_tx(&pk, 500, b_u64));
        assert!(!store.has_applied_tx(&pk, 500, 0xDEAD_BEEF));
        // Earlier slot is trivially already applied.
        assert!(store.has_applied_tx(&pk, 499, 0xDEAD_BEEF));
        // Next slot resets ring to slot 501 signatures while treating slot 500 as applied.
        let sig_c = [0xAA; 8];
        store.upsert_with_meta(pk, 501, 1, Some(sig_c), &[3u8; 8]);
        assert!(store.has_applied_tx(&pk, 500, 0xDEAD_BEEF));
        assert!(store.has_applied_tx(&pk, 501, u64::from_le_bytes(sig_c)));
        assert!(!store.has_applied_tx(&pk, 501, a_u64));
    }
}
