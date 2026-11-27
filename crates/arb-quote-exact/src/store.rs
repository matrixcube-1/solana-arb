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
use crate::{cp, dlmm, raydium_clmm, spl_token_amount, whirlpool, ExactPool, QuoteError};
use std::collections::{HashMap, HashSet};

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
    /// Slot at which the account's on-chain bytes last mutated (or RPC snapshot slot).
    last_write_slot: u64,
    /// Highest slot through which the account's held bytes are verified current.
    /// For `tracked` Geyser-subscribed accounts, [`AccountStore::advance_watermark`]
    /// advances `verified_slot` with the unbroken stream watermark even when the
    /// account (e.g. static `AmmConfig` or quiet tick/bin array) has not mutated.
    verified_slot: u64,
    data: Vec<u8>,
}

#[derive(Debug, Default)]
pub struct AccountStore {
    accounts: HashMap<Pubkey, AccountEntry>,
    absent: HashSet<Pubkey>,
    /// Keys the live feed may write (pools in play + their deps); the
    /// Geyser owner filter streams *every* program account, most of
    /// which we never quote.
    tracked: HashSet<Pubkey>,
    max_slot: u64,
    watermark_slot: u64,
    pda_cache: HashMap<(Venue, Pubkey, i64), Pubkey>,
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
}

impl AccountStore {
    pub fn new() -> Self {
        Self::default()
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

    pub fn len(&self) -> usize {
        self.accounts.len()
    }
    pub fn is_empty(&self) -> bool {
        self.accounts.is_empty()
    }

    pub fn track(&mut self, key: Pubkey) {
        self.tracked.insert(key);
    }
    pub fn is_tracked(&self, key: &Pubkey) -> bool {
        self.tracked.contains(key)
    }
    /// Highest slot seen in any update or watermark advance (≈ current slot for quoting).
    pub fn max_slot(&self) -> u64 {
        self.max_slot
    }
    /// Current Geyser/tape stream watermark slot set via [`Self::advance_watermark`].
    pub fn watermark_slot(&self) -> u64 {
        self.watermark_slot
    }

    /// [`SYN-F04`] Advance the unbroken Geyser stream watermark to `slot`.
    ///
    /// Every account in `self.tracked` that is already present in `self.accounts`
    /// with `last_write_slot <= slot` has its `verified_slot` promoted to at least
    /// `slot`: because Geyser streams every mutation for tracked accounts, the
    /// absence of a write through `slot` proves the stored bytes remain current at
    /// `slot` (preventing static `AmmConfig` and quiet tick/bin arrays or vaults
    /// from failing `build_at_slot` 800 ms after initial fetch). Untracked accounts
    /// keep `verified_slot == last_write_slot` and fail closed once stale.
    pub fn advance_watermark(&mut self, slot: u64) {
        self.watermark_slot = self.watermark_slot.max(slot);
        self.max_slot = self.max_slot.max(slot);
        for key in &self.tracked {
            if let Some(entry) = self.accounts.get_mut(key) {
                if entry.last_write_slot <= slot && entry.verified_slot < slot {
                    entry.verified_slot = slot;
                }
            }
        }
    }

    /// Reset `verified_slot` back to `last_write_slot` for every held account
    /// (e.g. across a Geyser stream disconnect/reconnect gap where mutations may
    /// have been missed while disconnected).
    pub fn reset_watermark(&mut self) {
        self.watermark_slot = 0;
        for entry in self.accounts.values_mut() {
            entry.verified_slot = entry.last_write_slot;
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

    /// Insert / replace `key`'s data unless we already hold a newer write slot.
    pub fn upsert(&mut self, key: Pubkey, slot: u64, data: &[u8]) {
        self.absent.remove(&key);
        self.max_slot = self.max_slot.max(slot);
        match self.accounts.get_mut(&key) {
            Some(entry) if entry.last_write_slot <= slot => {
                entry.last_write_slot = slot;
                entry.verified_slot = entry.verified_slot.max(slot);
                entry.data.clear();
                entry.data.extend_from_slice(data);
            }
            Some(_) => {}
            None => {
                self.accounts.insert(
                    key,
                    AccountEntry {
                        last_write_slot: slot,
                        verified_slot: slot,
                        data: data.to_vec(),
                    },
                );
            }
        }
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

    /// `getMultipleAccounts` returned null: the account does not exist.
    pub fn mark_absent(&mut self, key: Pubkey) {
        if !self.accounts.contains_key(&key) {
            self.absent.insert(key);
        }
    }

    pub fn get(&self, key: &Pubkey) -> Option<&[u8]> {
        self.accounts.get(key).map(|e| e.data.as_slice())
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
        if entry.verified_slot < lower {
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
        self.accounts.get(key).map(|e| e.verified_slot)
    }

    /// Offending slot reported in [`QuoteError::SlotMismatch`] when `get_at_slot`
    /// rejects `key` at `requested`.
    fn diagnostic_slot_of(&self, key: &Pubkey, requested: u64) -> u64 {
        match self.accounts.get(key) {
            Some(e) if e.last_write_slot > requested => e.last_write_slot,
            Some(e) => e.verified_slot,
            None => 0,
        }
    }

    fn array_key(&mut self, venue: Venue, pool: &Pubkey, idx: i64) -> Option<Pubkey> {
        if let Some(k) = self.pda_cache.get(&(venue, *pool, idx)) {
            return Some(*k);
        }
        let k = match venue {
            Venue::RaydiumClmm => pda::clmm_tick_array(pool, i32::try_from(idx).ok()?),
            Venue::Whirlpool => pda::whirlpool_tick_array(pool, i32::try_from(idx).ok()?),
            Venue::MeteoraDlmm => pda::dlmm_bin_array(pool, idx),
            _ => None,
        }?;
        self.pda_cache.insert((venue, *pool, idx), k);
        Some(k)
    }

    /// Array identifiers (CLMM/Orca start tick, DLMM array index) within
    /// `radius` arrays of the current price.
    fn array_ids(&self, venue: Venue, pool_data: &[u8], radius: i32) -> Option<Vec<i64>> {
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
        Some((-radius..=radius).map(|k| cur + i64::from(k) * step).collect())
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
        self.tracked.insert(*pool);
        let Some(d) = self.get(pool).map(<[u8]>::to_vec) else {
            return vec![*pool];
        };
        let mut keys = Self::static_deps(venue, pool, &d);
        for id in self.array_ids(venue, &d, radius).unwrap_or_default() {
            if let Some(k) = self.array_key(venue, pool, id) {
                keys.push(k);
            }
        }
        for k in &keys {
            self.tracked.insert(*k);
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
        self.build_at_slot(venue, pool, radius, now_ts, now_slot, max_lag)
            .map(|p| p.with_max_arrays(max_arrays))
    }

    /// [issue #5 / SYN-F04] Slot-pinned build: every dependency (pool, vaults,
    /// AmmConfig, tick/bin arrays) must satisfy `last_write_slot <= now_slot`
    /// and `verified_slot >= now_slot.saturating_sub(max_lag)`. Any key outside
    /// that window fails closed with [`QuoteError::SlotMismatch`].
    ///
    /// Note (`SYN-M07`): here `max_lag` is the literal slot tolerance (`0` =
    /// exact slot equality, `u64::MAX` = disabled). Use
    /// [`Self::effective_max_lag`] when converting a TOML `0 = disabled` value.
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
        let d = self
            .get_at_slot(pool, now_slot, max_lag)
            .ok_or_else(|| QuoteError::SlotMismatch {
                stored: self.diagnostic_slot_of(pool, now_slot),
                requested: now_slot,
            })?
            .to_vec();
        let now = u64::try_from(now_ts).ok();
        match venue {
            Venue::RaydiumV4 => {
                let mut p = cp::V4Pool::from_accounts(
                    &d,
                    self.vault_at_slot(&d, cp::V4_OFF_COIN_VAULT, now_slot, max_lag)?,
                    self.vault_at_slot(&d, cp::V4_OFF_PC_VAULT, now_slot, max_lag)?,
                )?;
                p.now = now;
                Ok(ExactPool::RaydiumV4(p))
            }
            Venue::RaydiumCpmm => {
                let ck = key_at(&d, cp::CPMM_OFF_AMM_CONFIG).ok_or(QuoteError::BadAccount("cpmm"))?;
                let cfg = self
                    .get_at_slot(&ck, now_slot, max_lag)
                    .ok_or_else(|| QuoteError::SlotMismatch {
                        stored: self.diagnostic_slot_of(&ck, now_slot),
                        requested: now_slot,
                    })?;
                let mut p = cp::CpmmPool::from_accounts(
                    &d,
                    cfg,
                    self.vault_at_slot(&d, cp::CPMM_OFF_VAULT_0, now_slot, max_lag)?,
                    self.vault_at_slot(&d, cp::CPMM_OFF_VAULT_1, now_slot, max_lag)?,
                )?;
                p.now = now;
                Ok(ExactPool::RaydiumCpmm(p))
            }
            Venue::RaydiumClmm => {
                let ck = key_at(&d, raydium_clmm::off::AMM_CONFIG).ok_or(QuoteError::BadAccount("clmm"))?;
                let cfg = self
                    .get_at_slot(&ck, now_slot, max_lag)
                    .ok_or_else(|| QuoteError::SlotMismatch {
                        stored: self.diagnostic_slot_of(&ck, now_slot),
                        requested: now_slot,
                    })?
                    .to_vec();
                let arrays = self.arrays_at_slot(venue, pool, &d, radius, now_slot, max_lag);
                let refs: Vec<&[u8]> = arrays.iter().map(Vec::as_slice).collect();
                let mut p = raydium_clmm::ClmmPool::from_accounts(&d, &cfg, &refs)?;
                p.now = now;
                Ok(ExactPool::RaydiumClmm(p))
            }
            Venue::Whirlpool => {
                let mut empty = vec![];
                for id in self.array_ids(venue, &d, radius).unwrap_or_default() {
                    if let Some(k) = self.array_key(venue, pool, id) {
                        if self.absent.contains(&k) {
                            empty.push(id as i32);
                        }
                    }
                }
                let arrays = self.arrays_at_slot(venue, pool, &d, radius, now_slot, max_lag);
                let refs: Vec<&[u8]> = arrays.iter().map(Vec::as_slice).collect();
                Ok(ExactPool::Whirlpool(whirlpool::WhirlpoolPool::from_accounts(
                    &d, &refs, &empty,
                )?))
            }
            Venue::MeteoraDlmm => {
                // Unknown extension state counts as "present" → fail closed
                // when the walk would need it.
                let has_ext = match pda::dlmm_bitmap_extension(pool) {
                    Some(k) => !self.absent.contains(&k),
                    None => true,
                };
                let arrays = self.arrays_at_slot(venue, pool, &d, radius, now_slot, max_lag);
                let refs: Vec<&[u8]> = arrays.iter().map(Vec::as_slice).collect();
                Ok(ExactPool::MeteoraDlmm(dlmm::DlmmPool::from_accounts(
                    &d, &refs, has_ext, now_ts, now_slot,
                )?))
            }
        }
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

    /// [issue #5] Slot-pinned variant of [`arrays`]. Returns the bytes
    /// of every tick/bin array in the requested radius whose stored
    /// slot is admissible at `now_slot`. Arrays outside the lag window
    /// are silently dropped here — the caller's quote will fail with
    /// `MissingArrays` if a needed array is absent, which is the
    /// correct fail-closed behaviour (we do NOT fall back to a
    /// stale array).
    fn arrays_at_slot(
        &mut self,
        venue: Venue,
        pool: &Pubkey,
        d: &[u8],
        radius: i32,
        now_slot: u64,
        max_lag: u64,
    ) -> Vec<Vec<u8>> {
        let mut out = vec![];
        for id in self.array_ids(venue, d, radius).unwrap_or_default() {
            if let Some(k) = self.array_key(venue, pool, id) {
                if let Some(a) = self.get_at_slot(&k, now_slot, max_lag) {
                    out.push(a.to_vec());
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
}
