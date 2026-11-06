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

#[derive(Debug, Default)]
pub struct AccountStore {
    accounts: HashMap<Pubkey, (u64, Vec<u8>)>,
    absent: HashSet<Pubkey>,
    /// Keys the live feed may write (pools in play + their deps); the
    /// Geyser owner filter streams *every* program account, most of
    /// which we never quote.
    tracked: HashSet<Pubkey>,
    max_slot: u64,
    pda_cache: HashMap<(Venue, Pubkey, i64), Pubkey>,
}

impl AccountStore {
    pub fn new() -> Self {
        Self::default()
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
    /// Highest slot seen in any update (≈ current slot for quoting).
    pub fn max_slot(&self) -> u64 {
        self.max_slot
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

    /// Insert / replace `key`'s data unless we already hold a newer slot.
    pub fn upsert(&mut self, key: Pubkey, slot: u64, data: &[u8]) {
        self.absent.remove(&key);
        self.max_slot = self.max_slot.max(slot);
        match self.accounts.get_mut(&key) {
            Some((s, d)) if *s <= slot => {
                *s = slot;
                d.clear();
                d.extend_from_slice(data);
            }
            Some(_) => {}
            None => {
                self.accounts.insert(key, (slot, data.to_vec()));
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
        self.accounts.get(key).map(|(_, d)| d.as_slice())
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

    fn vault(&self, d: &[u8], off: usize) -> Result<u64, QuoteError> {
        let k = key_at(d, off).ok_or(QuoteError::BadAccount("vault key"))?;
        self.get(&k).and_then(spl_token_amount).ok_or(QuoteError::BadAccount("vault not in store"))
    }

    /// Build the exact quoter for `pool` from held accounts. `now_ts` /
    /// `now_slot` approximate the landing block (open-time checks, DLMM
    /// volatility decay).
    pub fn build(
        &mut self,
        venue: Venue,
        pool: &Pubkey,
        radius: i32,
        now_ts: i64,
        now_slot: u64,
    ) -> Result<ExactPool, QuoteError> {
        let d = self.get(pool).ok_or(QuoteError::BadAccount("pool not in store"))?.to_vec();
        let now = u64::try_from(now_ts).ok();
        match venue {
            Venue::RaydiumV4 => {
                let mut p = cp::V4Pool::from_accounts(
                    &d,
                    self.vault(&d, cp::V4_OFF_COIN_VAULT)?,
                    self.vault(&d, cp::V4_OFF_PC_VAULT)?,
                )?;
                p.now = now;
                Ok(ExactPool::RaydiumV4(p))
            }
            Venue::RaydiumCpmm => {
                let ck = key_at(&d, cp::CPMM_OFF_AMM_CONFIG).ok_or(QuoteError::BadAccount("cpmm"))?;
                let cfg = self.get(&ck).ok_or(QuoteError::BadAccount("cpmm AmmConfig not in store"))?;
                let mut p = cp::CpmmPool::from_accounts(
                    &d,
                    cfg,
                    self.vault(&d, cp::CPMM_OFF_VAULT_0)?,
                    self.vault(&d, cp::CPMM_OFF_VAULT_1)?,
                )?;
                p.now = now;
                Ok(ExactPool::RaydiumCpmm(p))
            }
            Venue::RaydiumClmm => {
                let ck = key_at(&d, raydium_clmm::off::AMM_CONFIG).ok_or(QuoteError::BadAccount("clmm"))?;
                let cfg = self.get(&ck).ok_or(QuoteError::BadAccount("clmm AmmConfig not in store"))?.to_vec();
                let arrays = self.arrays(venue, pool, &d, radius);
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
                let arrays = self.arrays(venue, pool, &d, radius);
                let refs: Vec<&[u8]> = arrays.iter().map(Vec::as_slice).collect();
                Ok(ExactPool::Whirlpool(whirlpool::WhirlpoolPool::from_accounts(&d, &refs, &empty)?))
            }
            Venue::MeteoraDlmm => {
                // Unknown extension state counts as "present" → fail closed
                // when the walk would need it.
                let has_ext = match pda::dlmm_bitmap_extension(pool) {
                    Some(k) => !self.absent.contains(&k),
                    None => true,
                };
                let arrays = self.arrays(venue, pool, &d, radius);
                let refs: Vec<&[u8]> = arrays.iter().map(Vec::as_slice).collect();
                Ok(ExactPool::MeteoraDlmm(dlmm::DlmmPool::from_accounts(&d, &refs, has_ext, now_ts, now_slot)?))
            }
        }
    }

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
}
