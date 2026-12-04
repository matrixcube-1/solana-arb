//! Snapshot Service — Transforms PoolUpdates into PoolReserves for the graph builder.
//!
//! G1: PoolUpdate (gRPC raw) → PoolReserves (graph-ready)
//! Manages token registry (mint → index, symbol) and non-blocking drain.

use crate::PoolReserves;
use arb_network::PoolUpdate;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

/// Live market snapshot built from accumulated pool updates.
pub struct MarketSnapshot {
    pub tokens: Vec<String>,
    pub mints: Vec<String>,
    pub pools: HashMap<String, Vec<PoolReserves>>,
    pub sol_price_usd: f64,
    pub timestamp_ms: i64,
    pub slot: u64,
}

/// Service that accumulates PoolUpdates and produces MarketSnapshots.
pub struct SnapshotService {
    tokens: Vec<String>,
    mints: Vec<String>,
    mint_to_idx: HashMap<String, usize>,
    pools: HashMap<String, Vec<PoolReserves>>,
    /// [AUDIT #10] pool_address → (pair bucket key, index inside the
    /// bucket vec). `get_pool_reserves` was O(total pools) via
    /// `pools.values().flat_map(..).find(..)` — called once per candidate
    /// cycle in the hot loop (~800 pools × N cycles × 5 ticks/s). The
    /// index is maintained in `apply_update` so lookup is O(1).
    pool_index: HashMap<String, (String, usize)>,
    max_tokens: usize,
    sol_price_usd: f64,
    last_slot: u64,
    /// mint → decimals, populated from RPC `getAccountInfo` fetches
    /// resolved by the caller (`take_pending_decimals` /
    /// `set_decimals`). Registry mints resolve via
    /// `arb_config::tokens::decimals_for_mint` without RPC.
    decimals_cache: HashMap<String, u8>,
    /// Mints seen on pool updates whose decimals are not yet known.
    /// Drained by the caller, which fetches them via RPC in the
    /// background and reports back through `set_decimals`.
    decimals_pending: HashSet<String>,
    /// Fetch attempts per pending mint — capped so a broken RPC or a
    /// non-mint account can't loop forever (see `mark_decimals_failed`).
    decimals_retries: HashMap<String, u8>,
    /// [AUDIT B5] Balances of SPL vault accounts. Meteora DLMM-style
    /// pools carry `reserve_a/b = 0` in the pool account — the real
    /// liquidity lives in `vault_a`/`vault_b` token accounts streamed
    /// separately. Without this bridge those updates were dropped by
    /// `is_valid()` and DLMM liquidity never entered the graph.
    vault_tracker: arb_network::VaultTracker,
    /// pool_address → stashed update for pools waiting on vault
    /// balances. Materialised through the normal apply path once both
    /// vaults report non-zero balances.
    pending_vault_pools: HashMap<String, PoolUpdate>,
    /// vault_address → pool addresses that draw reserves from it —
    /// routes incoming vault balances to live or pending pools.
    vault_to_pools: HashMap<String, HashSet<String>>,
    /// [V4-FIX] Per-pool amounts subtracted from raw vault balances
    /// before they become swap reserves (Raydium V4 `need_take_pnl_*`).
    /// Absent / `(0, 0)` for every other vault-reserved pool.
    vault_deductions: HashMap<String, (u64, u64)>,
    /// Vault addresses seen on updates but not yet announced to the
    /// subscription layer; drained via `drain_new_vault_addrs`.
    new_vault_addrs: Vec<String>,
    /// [AUDIT 2026-11-03] Addresses that became tracked since the last
    /// drain — newly indexed pools and newly registered vaults. Feeds
    /// the pre-block account filter incrementally: pools/vaults are
    /// append-only, so this queue is the exact watch-set delta and
    /// removes the O(n) clear+rebuild (which also left an empty-watch
    /// window where in-flight touches were missed).
    watch_dirty: Vec<String>,
    /// [AUDIT #2] pool_address → (array start_tick_index → initialized
    /// ticks). The authoritative tick store: each streamed tick-array
    /// account owns a fixed index range, so re-updates replace *their*
    /// array — including ticks that were de-initialized. Also serves
    /// as the stash for arrays that arrive before their pool account.
    /// Flattened into `PoolReserves.clmm_tick_data.ticks` on write.
    tick_arrays: HashMap<String, HashMap<i32, Vec<(i32, i128)>>>,
    /// [AUDIT 2026-11-02] pool_address → Instant of the last confirmed
    /// reserves write (Geyser apply_update or vault re-price). Compared
    /// against `preblock_touched` to tell "pool swapped but already
    /// re-confirmed" (fresh) from "swap still in flight" (stale).
    confirmed_at: HashMap<String, Instant>,
    /// [AUDIT 2026-11-02] pool_address → Instant of the latest pre-block
    /// touch observed on the pre-block feed (directly, or through one of
    /// its vault accounts). Bounded by `PREBLOCK_TOUCH_CAP`.
    preblock_touched: HashMap<String, Instant>,
    /// [AUDIT 2026-11-03] pool_address → Instant of the last write to
    /// **price-relevant** data: any `apply_update` (account fields —
    /// the CLMM price/tick source), plus vault-balance repricing for
    /// reserve-priced pools (CP/DLMM — vault updates do NOT refresh
    /// `sqrt_price`/`liquidity`/ticks on `ConcentratedLiq`). Drives the
    /// stale-pool TTL filter at graph-build time.
    price_updated_at: HashMap<String, Instant>,
    /// [`SYN-H09`] pool_address → latest on-chain `slot` observed on `apply_update`
    /// (or vault materialization). Kept alongside `price_updated_at` so callers
    /// can enforce cycle-level slot-vintage coherence without breaking
    /// `PoolReserves` struct-literal initializers in downstream crates/tests.
    last_updated_slot: HashMap<String, u64>,
    /// [`SYN-M06`] Optional USD-liquidity pre-filter for RPC decimals lookups
    /// (`0.0` = disabled by default for unit-test back-compat). When `> 0.0`,
    /// unknown mints on pools below the measurable anchor-side USD floor are
    /// not queued for RPC `getMultipleAccounts`.
    decimals_min_liquidity_usd: f64,
    /// [AUDIT-FIX DEC-PERSIST 2026-11-06] On-disk decimals store path.
    /// Mint decimals are immutable, so RPC-resolved values are persisted
    /// and reloaded on boot — eliminates the per-restart re-fetch storm
    /// (~420 credits/mint on the priced edge endpoint).
    decimals_store_path: Option<std::path::PathBuf>,
    /// Set when `set_decimals` records a new value; cleared on flush.
    decimals_store_dirty: bool,
    /// [AUDIT-4 P1.1b] `amm_config` account key → real `trade_fee_rate`
    /// (1e-6 units) as streamed from Raydium AmmConfig accounts.
    /// Overrides the heuristic `fee_rate` on every pool referencing the
    /// config; pools inserted later pick the cached value up at ingest.
    amm_config_fees: HashMap<String, u32>,
    /// When `true`, valuation-only venues (`pumpswap`, `meteora_pools`) are
    /// ignored before vault registration or token-slot allocation so memecoin
    /// churn cannot starve Geyser's 4096-vault watch cap or `max_tokens`.
    /// Defaults to `false` for unit/integration back-compat.
    exclude_valuation_only_vaults: bool,
    /// When `true`, dynamic uncurated tokens are admitted into `tokens` ONLY
    /// once seen across >= 2 distinct pools (preventing degree-1 leaves from
    /// exhausting `max_tokens`), and new allocations require atomic slot headroom.
    require_min_degree_two: bool,
    curated_mints: HashSet<String>,
    mint_seen_pools: HashMap<String, HashSet<String>>,
    last_leaf_eviction_at: Instant,
}

impl SnapshotService {
    pub fn new(max_tokens: usize) -> Self {
        let mut s = Self {
            tokens: Vec::with_capacity(max_tokens),
            mints: Vec::with_capacity(max_tokens),
            mint_to_idx: HashMap::with_capacity(max_tokens),
            pools: HashMap::with_capacity(max_tokens * 2),
            pool_index: HashMap::with_capacity(max_tokens * 2),
            max_tokens,
            sol_price_usd: 0.0,
            last_slot: 0,
            decimals_cache: HashMap::with_capacity(128),
            decimals_pending: HashSet::with_capacity(128),
            decimals_retries: HashMap::with_capacity(128),
            vault_tracker: arb_network::VaultTracker::new(),
            pending_vault_pools: HashMap::with_capacity(64),
            vault_to_pools: HashMap::with_capacity(128),
            vault_deductions: HashMap::with_capacity(128),
            new_vault_addrs: Vec::with_capacity(64),
            watch_dirty: Vec::with_capacity(128),
            tick_arrays: HashMap::with_capacity(64),
            confirmed_at: HashMap::with_capacity(1024),
            preblock_touched: HashMap::with_capacity(1024),
            price_updated_at: HashMap::with_capacity(1024),
            last_updated_slot: HashMap::with_capacity(1024),
            decimals_min_liquidity_usd: 0.0,
            decimals_store_path: None,
            decimals_store_dirty: false,
            amm_config_fees: HashMap::with_capacity(64),
            exclude_valuation_only_vaults: false,
            require_min_degree_two: false,
            curated_mints: HashSet::from([
                arb_config::SOL_MINT.to_string(),
                arb_config::USDC_MINT.to_string(),
            ]),
            mint_seen_pools: HashMap::with_capacity(1024),
            last_leaf_eviction_at: Instant::now() - Duration::from_secs(60),
        };
        // Hub SOL always index 0
        s.get_or_create_index(arb_config::SOL_MINT, "SOL");
        // USDC always index 1
        s.get_or_create_index(arb_config::USDC_MINT, "USDC");
        s
    }

    /// Configure whether valuation-only venues (`pumpswap`, `meteora_pools`)
    /// are excluded before vault subscription and token-index allocation.
    pub fn set_exclude_valuation_only_vaults(&mut self, exclude: bool) {
        self.exclude_valuation_only_vaults = exclude;
    }

    /// Enable degree >= 2 topological admission for dynamic tokens (prevents
    /// degree-1 leaves from saturating `max_tokens` in FIFO order).
    pub fn set_require_min_degree_two(&mut self, req: bool) {
        self.require_min_degree_two = req;
    }

    fn record_mint_seen_pool(&mut self, mint: &str, pool_address: &str) {
        if self.mint_seen_pools.contains_key(mint) || self.mint_seen_pools.len() < 4096 {
            let entry = self.mint_seen_pools.entry(mint.to_string()).or_default();
            if entry.len() < 8 {
                entry.insert(pool_address.to_string());
            }
        }
    }

    fn mint_is_admissible(&self, mint: &str) -> bool {
        self.mint_to_idx.contains_key(mint)
            || self.curated_mints.contains(mint)
            || self
                .mint_seen_pools
                .get(mint)
                .map_or(false, |pools| pools.len() >= 2)
    }

    fn evict_low_degree_tokens(&mut self) -> usize {
        self.last_leaf_eviction_at = Instant::now();
        let mut live_pool_counts: HashMap<String, usize> = HashMap::new();
        for list in self.pools.values() {
            for p in list {
                *live_pool_counts.entry(p.token_a_mint.clone()).or_default() += 1;
                *live_pool_counts.entry(p.token_b_mint.clone()).or_default() += 1;
            }
        }
        let mut evicted: HashSet<String> = HashSet::new();
        for m in &self.mints {
            if m == arb_config::SOL_MINT
                || m == arb_config::USDC_MINT
                || self.curated_mints.contains(m)
            {
                continue;
            }
            if live_pool_counts.get(m).copied().unwrap_or(0) <= 1
                && self.mint_seen_pools.get(m).map_or(0, |s| s.len()) < 2
            {
                evicted.insert(m.clone());
            }
        }
        if evicted.is_empty() {
            return 0;
        }
        let mut removed_pools: Vec<String> = Vec::new();
        for list in self.pools.values_mut() {
            list.retain(|p| {
                let drop =
                    evicted.contains(&p.token_a_mint) || evicted.contains(&p.token_b_mint);
                if drop {
                    removed_pools.push(p.pool_address.clone());
                }
                !drop
            });
        }
        self.pools.retain(|_, list| !list.is_empty());
        for addr in &removed_pools {
            self.pool_index.remove(addr);
            self.pending_vault_pools.remove(addr);
            self.tick_arrays.remove(addr);
            self.confirmed_at.remove(addr);
            self.preblock_touched.remove(addr);
            self.price_updated_at.remove(addr);
            self.last_updated_slot.remove(addr);
        }
        self.pool_index.clear();
        for (key, list) in &self.pools {
            for (i, p) in list.iter().enumerate() {
                self.pool_index
                    .insert(p.pool_address.clone(), (key.clone(), i));
            }
        }
        let mut keep_mints = Vec::with_capacity(self.mints.len());
        let mut keep_tokens = Vec::with_capacity(self.tokens.len());
        for (idx, m) in self.mints.iter().enumerate() {
            if !evicted.contains(m) {
                keep_mints.push(m.clone());
                keep_tokens.push(self.tokens[idx].clone());
            }
        }
        self.mints = keep_mints;
        self.tokens = keep_tokens;
        self.mint_to_idx.clear();
        for (idx, m) in self.mints.iter().enumerate() {
            self.mint_to_idx.insert(m.clone(), idx);
        }
        evicted.len()
    }

    fn ensure_pair_admissible_and_headroom(&mut self, mint_a: &str, mint_b: &str) -> bool {
        if !self.require_min_degree_two {
            return true;
        }
        if !self.mint_is_admissible(mint_a) || !self.mint_is_admissible(mint_b) {
            return false;
        }
        let needed = usize::from(!self.mint_to_idx.contains_key(mint_a))
            + usize::from(!self.mint_to_idx.contains_key(mint_b) && mint_b != mint_a);
        if self.tokens.len() + needed <= self.max_tokens {
            return true;
        }
        if self.last_leaf_eviction_at.elapsed() >= Duration::from_secs(30) {
            self.evict_low_degree_tokens();
        }
        self.tokens.len() + needed <= self.max_tokens
    }

    /// Evict a deactivated, paused, or zero-liquidity pool from live routing.
    pub fn evict_pool(&mut self, pool_address: &str) {
        self.pending_vault_pools.remove(pool_address);
        self.remove_live_pool(pool_address);
    }

    /// Pre-seed curated classic SPL tokens from `arb_config::tokens::all_tokens()`
    /// (excluding known Token-2022 mints and capping at `max_tokens / 2` so dynamic
    /// discovery retains headroom) so Geyser memecoin bursts cannot evict core
    /// BlueChip / LST / Hub liquidity pairs before their first update arrives.
    pub fn seed_curated_spl_tokens(&mut self) -> usize {
        let cap = (self.max_tokens / 2).max(2);
        let mut seeded = 0usize;
        for entry in arb_config::tokens::all_tokens() {
            if self.tokens.len() >= cap {
                break;
            }
            if matches!(
                entry.mint,
                "2b1kV6DkPAnxd5ixfnxCpjxmKwqjjaYmCZfHsFu24GXo"
                    | "2zMMhcVQEXDtdE6vsFS7S7D5oUodfJHE8vd1gnBouauv"
                    | "CKfatsPMUf8SkiURsDXs7eK6GWb4Jsd6UDbs7twMCWxo"
                    | "2u1tszSeqZ3qBWF3uNGPFc8TzMk2tdiwknnRMWGWjGWH"
                    | "HeLp6NuQkmYB4pYWo2zYs22mESHXPQYzXbB8n4V98jwC"
            ) {
                continue;
            }
            let before = self.tokens.len();
            if self.get_or_create_index(entry.mint, entry.symbol).is_some() {
                self.curated_mints.insert(entry.mint.to_string());
                self.decimals_cache.insert(entry.mint.to_string(), entry.decimals);
                if self.tokens.len() > before {
                    seeded += 1;
                }
            }
        }
        seeded
    }

    pub fn set_sol_price(&mut self, price: f64) {
        self.sol_price_usd = price;
        // [AUDIT-FIX LIQ] Re-evaluate every known pool's measurable USD
        // depth — pools ingested before the price landed carry 0.
        for pool_list in self.pools.values_mut() {
            for p in pool_list.iter_mut() {
                p.liquidity_usd = pool_liquidity_usd(
                    &p.token_a_mint, &p.token_b_mint,
                    p.reserve_a, p.reserve_b, price,
                );
            }
        }
    }

    /// Get or create a token index. Returns None if max_tokens reached.
    pub fn get_or_create_index(&mut self, mint: &str, symbol: &str) -> Option<usize> {
        if let Some(&idx) = self.mint_to_idx.get(mint) {
            return Some(idx);
        }
        if self.tokens.len() >= self.max_tokens {
            return None;
        }
        let idx = self.tokens.len();
        self.tokens.push(symbol.to_string());
        self.mints.push(mint.to_string());
        self.mint_to_idx.insert(mint.to_string(), idx);
        Some(idx)
    }

    /// Drain all pending PoolUpdates from the receiver (non-blocking).
    pub fn drain_updates(&mut self, receiver: &tokio::sync::mpsc::Receiver<PoolUpdate>) {
        // Non-blocking drain via try_recv
        // Note: mpsc::Receiver requires &mut self, so caller must own it.
        // In practice, we use a pattern where main loop calls drain then build.
        // The actual drain happens in the main loop; here we accept pre-drained updates.
        let _ = receiver; // Placeholder — see apply_update below
    }

    /// [AUDIT-4 P1.1b] AmmConfig-fee envelope: record `fee_ppm` for
    /// `config_key` and override `fee_rate` on every known pool whose
    /// `amm_config` matches. Pools inserted later pick the cached value
    /// at ingest — the parser's heuristic (CPMM 25 bps / CLMM
    /// tick_spacing table) only applies while the config is unknown.
    pub fn apply_amm_config_fee(&mut self, config_key: &str, fee_ppm: u32) {
        self.amm_config_fees.insert(config_key.to_string(), fee_ppm);
        let fee_rate = fee_ppm as f64 / 1e6;
        for pool_list in self.pools.values_mut() {
            for p in pool_list.iter_mut() {
                if p.amm_config.as_deref() == Some(config_key) {
                    p.fee_rate = fee_rate;
                }
            }
        }
    }

    /// Apply a single PoolUpdate to the internal state.
    pub fn apply_update(&mut self, update: &PoolUpdate) {
        // Tombstone envelope emitted when an active pool transitions to a
        // paused, deactivated, or zero-liquidity state on-chain.
        if update.dex == "pool-evict" {
            if update.slot > self.last_slot {
                self.last_slot = update.slot;
            }
            self.evict_pool(&update.pool_address);
            return;
        }
        // [AUDIT-4 P1.1b] AmmConfig-fee envelope: `pool_address` is the
        // config account key — route before validity checks.
        if let Some(ppm) = update.amm_config_fee_ppm {
            self.apply_amm_config_fee(&update.pool_address, ppm);
            return;
        }
        // When configured at boot (default when `pumpswap` is omitted from
        // `scanner.dexes`), drop valuation-only venues before vault registration
        // or token-index allocation so memecoin churn cannot exhaust the 4096
        // Geyser vault watch set or `max_tokens`.
        if self.exclude_valuation_only_vaults && crate::is_valuation_only_dex(&update.dex) {
            if update.slot > self.last_slot {
                self.last_slot = update.slot;
            }
            return;
        }
        if !update.is_valid() {
            // [AUDIT #2] Tick-array envelope: the gRPC stream forwards
            // a parsed tick-array account as a PoolUpdate addressed to
            // the *owning* pool (reserves are 0 by construction and
            // `clmm_tick_data.ticks` is the payload). Attach — or stash
            // when the pool account hasn't landed yet.
            if let Some(td) = &update.clmm_tick_data {
                if !td.ticks.is_empty() {
                    // `array_start` names the array authoritatively;
                    // fall back to the payload's own minimum when the
                    // stream couldn't recover the header field.
                    let start = td.array_start.unwrap_or_else(|| {
                        td.ticks.iter().map(|(i, _)| *i).min().unwrap_or(0)
                    });
                    self.set_clmm_ticks(&update.pool_address, start, &td.ticks);
                    return;
                }
            }
            // [AUDIT B5] A pool that fails validity *only* because its
            // reserves live in separate vault accounts (DLMM: pool
            // account carries 0/0) is stashed — it materialises as soon
            // as both vaults stream a non-zero balance. The balances may
            // already be cached if vault accounts updated first.
            if let (Some(va), Some(vb)) = (&update.vault_a, &update.vault_b) {
                self.record_mint_seen_pool(&update.token_a_mint, &update.pool_address);
                self.record_mint_seen_pool(&update.token_b_mint, &update.pool_address);
                if !self.ensure_pair_admissible_and_headroom(
                    &update.token_a_mint,
                    &update.token_b_mint,
                ) {
                    if update.slot > self.last_slot {
                        self.last_slot = update.slot;
                    }
                    return;
                }
                self.register_vault_pool(update, va, vb);
                self.try_materialize_vault_pool(&update.pool_address);
            }
            return;
        }

        self.record_mint_seen_pool(&update.token_a_mint, &update.pool_address);
        self.record_mint_seen_pool(&update.token_b_mint, &update.pool_address);
        if !self.ensure_pair_admissible_and_headroom(&update.token_a_mint, &update.token_b_mint) {
            if update.slot > self.last_slot {
                self.last_slot = update.slot;
            }
            return;
        }

        // Ensure both tokens are registered
        let sym_a = abbreviate_mint(&update.token_a_mint);
        let sym_b = abbreviate_mint(&update.token_b_mint);
        let idx_a = self.get_or_create_index(&update.token_a_mint, &sym_a);
        let idx_b = self.get_or_create_index(&update.token_b_mint, &sym_b);
        // [AUDIT-4 P2.4a] max_tokens cap: a pool whose mints can't be
        // indexed must not enter `self.pools` either — it would grow the
        // tracked-pool set (and every downstream iterator) past the cap.
        if idx_a.is_none() || idx_b.is_none() {
            if update.slot > self.last_slot {
                self.last_slot = update.slot;
            }
            return;
        }

        // Update slot tracking
        if update.slot > self.last_slot {
            self.last_slot = update.slot;
        }

        // Build pool key (sorted pair for dedup)
        let key = if update.token_a_mint < update.token_b_mint {
            format!("{}_{}", update.token_a_mint, update.token_b_mint)
        } else {
            format!("{}_{}", update.token_b_mint, update.token_a_mint)
        };

        let pool_math = match update.pool_type {
            1 => crate::PoolMathType::ConcentratedLiq,
            2 => crate::PoolMathType::BinLiquidity,
            _ => crate::PoolMathType::ConstantProduct,
        };

        // [AUDIT] Normalise reserves to human units: on-chain values are
        // base units (lamports for SOL, 1e-6 for USDC, …) whose scale is
        // per-mint. Without normalisation `depth` mixed units across
        // tokens — live logs showed depth=4e12 labelled "SOL" while it
        // was raw units of some arbitrary-mint pool. Both mints must be
        // known for the ratio to be meaningful, so we normalise only
        // when both decimals resolve; otherwise the pool stays raw and
        // `set_decimals` fixes it once the RPC fetch lands.
        let dec_a = self.resolve_decimals(&update.token_a_mint);
        let dec_b = self.resolve_decimals(&update.token_b_mint);
        let normalized = matches!(dec_a, Some(_)) && matches!(dec_b, Some(_));
        // [`SYN-M06`] C1 Decimals Fetch Scoping:
        // 1. Never enqueue RPC decimals lookups for non-routable valuation-only
        //    venues (`pumpswap`, `meteora_pools`) — memecoin launch churn on
        //    PumpSwap would burn RPC credits on un-executable pools.
        // 2. When `decimals_min_liquidity_usd > 0.0` (configured at runtime),
        //    evaluate anchor-side USD liquidity using already-known hub decimals
        //    (`SOL`=9, `USDC`=6) and skip sub-floor / un-anchored dust pools.
        let should_queue_decimals = !crate::is_valuation_only_dex(&update.dex) && {
            if self.decimals_min_liquidity_usd <= 0.0 {
                true
            } else {
                let prelim_ra = dec_a.map_or(0.0, |d| update.reserve_a as f64 / 10f64.powi(d as i32));
                let prelim_rb = dec_b.map_or(0.0, |d| update.reserve_b as f64 / 10f64.powi(d as i32));
                let prelim_usd = pool_liquidity_usd(
                    &update.token_a_mint,
                    &update.token_b_mint,
                    prelim_ra,
                    prelim_rb,
                    self.sol_price_usd,
                );
                prelim_usd >= self.decimals_min_liquidity_usd
            }
        };
        if should_queue_decimals {
            if dec_a.is_none() {
                self.queue_decimals(&update.token_a_mint);
            }
            if dec_b.is_none() {
                self.queue_decimals(&update.token_b_mint);
            }
        }
        let (reserve_a, reserve_b) = if normalized {
            (
                update.reserve_a as f64 / 10f64.powi(dec_a.unwrap() as i32),
                update.reserve_b as f64 / 10f64.powi(dec_b.unwrap() as i32),
            )
        } else {
            (update.reserve_a as f64, update.reserve_b as f64)
        };

        let reserves = PoolReserves {
            pool_address: update.pool_address.clone(),
            dex: update.dex.clone(),
            token_a_mint: update.token_a_mint.clone(),
            token_b_mint: update.token_b_mint.clone(),
            reserve_a,
            reserve_b,
            reserves_normalized: normalized,
            // [AUDIT-4 P1.1b] A known AmmConfig trade_fee_rate overrides
            // the parser's heuristic fee (CPMM 25 bps / CLMM tick table).
            fee_rate: update
                .amm_config
                .as_ref()
                .and_then(|k| self.amm_config_fees.get(k).copied())
                .map(|ppm| ppm as f64 / 1e6)
                .unwrap_or(update.fee_rate),
            liquidity_usd: pool_liquidity_usd(
                &update.token_a_mint, &update.token_b_mint,
                reserve_a, reserve_b, self.sol_price_usd,
            ),
            pool_math,
            sqrt_price_x64: update.sqrt_price_x64,
            liquidity: update.liquidity,
            // JX/M2c-hot-loop: persist program/vaults so callers can
            // build a `PoolInfo` later without re-parsing the account.
            pool_program: update.pool_program.clone(),
            vault_a: update.vault_a.clone(),
            vault_b: update.vault_b.clone(),
            clmm_tick_data: update.clmm_tick_data.clone(),
            decimals_a: dec_a,
            decimals_b: dec_b,
            active_id: update.active_id,
            bin_step: update.bin_step,
            amm_config: update.amm_config.clone(),
        };

        // Replace or insert pool (keep latest per pool_address within same pair)
        let pool_list = self.pools.entry(key.clone()).or_default();
        if let Some(pos) = pool_list.iter().position(|p| p.pool_address == reserves.pool_address) {
            pool_list[pos] = reserves;
            self.pool_index
                .insert(pool_list[pos].pool_address.clone(), (key, pos));
        } else {
            let pos = pool_list.len();
            self.pool_index
                .insert(reserves.pool_address.clone(), (key, pos));
            // First time this pool is indexed → announce to the
            // incremental watch feed (pre-block filter).
            self.watch_dirty.push(reserves.pool_address.clone());
            pool_list.push(reserves);
        }
        self.confirmed_at
            .insert(update.pool_address.clone(), Instant::now());
        // [AUDIT 2026-11-03] account fields are the CLMM price source
        // and the CP reserve source — every pool_account update is
        // price-relevant regardless of pool_math.
        self.price_updated_at
            .insert(update.pool_address.clone(), Instant::now());
        self.last_updated_slot
            .entry(update.pool_address.clone())
            .and_modify(|s| *s = (*s).max(update.slot))
            .or_insert(update.slot);

        // [AUDIT #2] Tick ranges that arrived before this pool's own
        // update can now be flattened in (they sit in `tick_arrays`).
        self.flush_ticks(&update.pool_address);
    }

    /// Record one array's authoritative ticks for a pool and refresh
    /// the flattened `clmm_tick_data.ticks` when the pool exists. Data
    /// stashed for unseen pools is picked up by `flush_ticks` when the
    /// pool's account update lands.
    fn set_clmm_ticks(&mut self, pool_address: &str, start: i32, ticks: &[(i32, i128)]) {
        self.tick_arrays
            .entry(pool_address.to_string())
            .or_default()
            .insert(start, ticks.to_vec());
        self.flush_ticks(pool_address);
    }

    /// Rebuild `clmm_tick_data.ticks` from every array recorded for the
    /// pool — dedup by index so overlapping array edges stay unique.
    fn flush_ticks(&mut self, pool_address: &str) {
        let Some(flat) = self.tick_arrays.get(pool_address).map(|m| {
            let mut v: Vec<(i32, i128)> =
                m.values().flatten().copied().collect();
            v.sort_unstable_by_key(|(i, _)| *i);
            v.dedup_by_key(|(i, _)| *i);
            v
        }) else {
            return;
        };
        let Some((key, pos)) = self.pool_index.get(pool_address).cloned() else {
            return;
        };
        if let Some(pool) = self.pools.get_mut(&key).and_then(|l| l.get_mut(pos)) {
            pool.clmm_tick_data
                .get_or_insert_with(|| arb_dex_parsers::ClmmTickData {
                    tick_spacing: 0,
                    ticks: Vec::new(),
                    array_start: None,
                })
                .ticks = flat;
        }
    }

    // ── Vault reserves (B5) ────────────────────────────────────────
    // DLMM-style pools keep liquidity in separate SPL vault accounts;
    // the pool account itself carries reserve_a/b = 0. The stream
    // delivers vault balances independently — stash the pool, index the
    // vault→pool edges, and materialise once both balances land.

    /// Stash a vault-reserved pool update and index its vaults.
    /// Newly seen vault addresses are queued for the subscription layer.
    fn register_vault_pool(&mut self, update: &PoolUpdate, va: &str, vb: &str) {
        let new = self
            .vault_tracker
            .register_vaults(&[(va.to_string(), vb.to_string())]);
        // Vault accounts are watched by the pre-block filter too — a
        // swap touching a vault moves the pool's reserves.
        self.watch_dirty.extend(new.iter().cloned());
        self.new_vault_addrs.extend(new);
        self.vault_to_pools
            .entry(va.to_string())
            .or_default()
            .insert(update.pool_address.clone());
        self.vault_to_pools
            .entry(vb.to_string())
            .or_default()
            .insert(update.pool_address.clone());
        if update.vault_deduct == (0, 0) {
            self.vault_deductions.remove(&update.pool_address);
        } else {
            self.vault_deductions
                .insert(update.pool_address.clone(), update.vault_deduct);
        }
        self.pending_vault_pools
            .insert(update.pool_address.clone(), update.clone());
    }

    /// [V4-FIX] Raw vault balances → swap reserves for one pool:
    /// `vault − deduct`, saturating (Raydium V4 `need_take_pnl_*`).
    fn vault_reserves(&self, pool_address: &str, va: &str, vb: &str) -> Option<(u64, u64)> {
        let (ra, rb) = self.vault_tracker.get_reserves(va, vb)?;
        let (da, db) = self
            .vault_deductions
            .get(pool_address)
            .copied()
            .unwrap_or((0, 0));
        Some((ra.saturating_sub(da), rb.saturating_sub(db)))
    }

    /// [AUDIT-4 P2.4c] Remove a live (materialized) pool entirely:
    /// bucket entry, `pool_index`, vault reverse-mapping, and every
    /// freshness/tick side-table so nothing references it again. Graph
    /// edges are derived from `pools` at build time, so they go with it.
    /// No-op when the address is not live (pending pools stay pending).
    fn remove_live_pool(&mut self, pool_address: &str) {
        let Some((key, pos)) = self.pool_index.remove(pool_address) else {
            return;
        };
        let Some(list) = self.pools.get_mut(&key) else {
            return;
        };
        let removed = list.remove(pos);
        // Reindex the rest of the bucket — positions shifted.
        for (i, p) in list.iter().enumerate() {
            self.pool_index
                .insert(p.pool_address.clone(), (key.clone(), i));
        }
        // The `vault_to_pools` and `vault_deductions` mappings are intentionally
        // KEPT alongside `pending_vault_pools`, so a later vault refill (or a
        // transient PnL-deduction zero) re-materialises the pool with its V4
        // `need_take_pnl_*` deductions still intact instead of resetting to 0.
        // Remove from live tracking so dead pools stop counting toward degree >= 2.
        for mint in [&removed.token_a_mint, &removed.token_b_mint] {
            if let Some(set) = self.mint_seen_pools.get_mut(mint) {
                set.remove(pool_address);
            }
        }
        self.tick_arrays.remove(pool_address);
        self.confirmed_at.remove(pool_address);
        self.preblock_touched.remove(pool_address);
        self.price_updated_at.remove(pool_address);
        self.last_updated_slot.remove(pool_address);
    }

    /// Materialise a pending vault pool once both balances are known.
    /// The stashed update gets its reserves injected, then flows through
    /// the normal apply path (validity + decimals normalisation).
    fn try_materialize_vault_pool(&mut self, pool_address: &str) {
        let Some(update) = self.pending_vault_pools.get(pool_address) else {
            return;
        };
        let (Some(va), Some(vb)) = (update.vault_a.clone(), update.vault_b.clone()) else {
            return;
        };
        let Some((ra, rb)) = self.vault_reserves(pool_address, &va, &vb) else {
            // [AUDIT-4 P2.4c] `vault_reserves` is also None when a
            // STREAMED balance is zero — a live pool whose vault drained
            // must be removed, not left routable on stale reserves.
            // (Only when BOTH vaults have streamed at least once —
            // registered-but-never-reported vaults stay pending-only.)
            let both_reported = self
                .vault_tracker
                .reserve_pair_oldest_update(&va, &vb)
                .is_some();
            let side_drained = self.vault_tracker.get_balance(&va) == Some(0)
                || self.vault_tracker.get_balance(&vb) == Some(0);
            if both_reported && side_drained {
                self.remove_live_pool(pool_address);
            }
            return;
        };
        // [AUDIT-4 P2.4c] A side that nets to zero after the PnL
        // deduction would re-enter apply_update as invalid (→ re-stash →
        // recursion) — keep it pending. But if the pool is ALREADY live
        // (materialized earlier, then its vaults drained), its stale
        // reserves stay routable — remove it entirely instead.
        if ra == 0 || rb == 0 {
            self.remove_live_pool(pool_address);
            return;
        }
        let Some(mut materialized) = self.pending_vault_pools.remove(pool_address) else {
            return;
        };
        materialized.reserve_a = ra;
        materialized.reserve_b = rb;
        self.apply_update(&materialized);
        // [AUDIT-FIX VAULT-FRESHNESS] apply_update stamps `now`, but the
        // true data age for a vault-reserved pool is the older of the
        // two vault balances — restore the honest timestamp.
        if let Some(oldest) =
            self.vault_tracker.reserve_pair_oldest_update(&va, &vb)
        {
            self.price_updated_at.insert(pool_address.to_string(), oldest);
        }
    }

    /// Entry point for a streamed SPL vault account: parse the balance,
    /// update the tracker, then refresh every pool that draws reserves
    /// from this vault — materialising pending pools and re-pricing
    /// live ones (vault balances are the freshest DLMM reserve truth).
    /// Returns true when the account parsed as an SPL token account.
    pub fn apply_vault_account(&mut self, pubkey: &str, data: &[u8]) -> bool {
        let Some(balance) = arb_dex_parsers::spl_token::parse_balance(data) else {
            return false;
        };
        self.vault_tracker.update_balance(pubkey, balance);
        let Some(pools) = self.vault_to_pools.get(pubkey) else {
            return true; // tracked balance but no pool references it (yet)
        };
        let pool_addrs: Vec<String> = pools.iter().cloned().collect();
        for pool_addr in pool_addrs {
            if self.pending_vault_pools.contains_key(&pool_addr) {
                self.try_materialize_vault_pool(&pool_addr);
                continue;
            }
            // Live pool — re-read both vault balances and patch reserves.
            let Some((key, pos)) = self.pool_index.get(&pool_addr).cloned() else {
                continue;
            };
            let Some(pool) = self.pools.get(&key).and_then(|l| l.get(pos)) else {
                continue;
            };
            let (Some(va), Some(vb)) = (pool.vault_a.clone(), pool.vault_b.clone()) else {
                continue;
            };
            // [V4-FIX] Apply the pool's PnL deduction (V4) on live reprice.
            // If either vault (or net balance after deduction) drains to 0,
            // stash the pool descriptor back into `pending_vault_pools` and
            // evict the stale live pool immediately instead of leaving zeroed
            // vaults routable on old reserves.
            let drained = match self.vault_reserves(&pool_addr, &va, &vb) {
                Some((ra, rb)) if ra > 0 && rb > 0 => None,
                Some(_) => Some(true),
                None => Some(
                    self.vault_tracker.get_balance(&va) == Some(0)
                        || self.vault_tracker.get_balance(&vb) == Some(0),
                ),
            };
            if let Some(is_drained) = drained {
                if is_drained {
                    if !self.pending_vault_pools.contains_key(&pool_addr) {
                        let slot = self.last_updated_slot.get(&pool_addr).copied().unwrap_or(self.last_slot);
                        let deduct = self.vault_deductions.get(&pool_addr).copied().unwrap_or((0, 0));
                        let pt = match pool.pool_math {
                            crate::PoolMathType::ConcentratedLiq => 1,
                            crate::PoolMathType::BinLiquidity => 2,
                            crate::PoolMathType::ConstantProduct => 0,
                        };
                        let stashed = PoolUpdate {
                            pool_address: pool.pool_address.clone(),
                            dex: pool.dex.clone(),
                            token_a_mint: pool.token_a_mint.clone(),
                            token_b_mint: pool.token_b_mint.clone(),
                            reserve_a: 0,
                            reserve_b: 0,
                            fee_rate: pool.fee_rate,
                            slot,
                            timestamp_ms: 0,
                            sqrt_price_x64: pool.sqrt_price_x64,
                            liquidity: pool.liquidity,
                            pool_type: pt,
                            pool_program: pool.pool_program.clone(),
                            vault_a: pool.vault_a.clone(),
                            vault_b: pool.vault_b.clone(),
                            clmm_tick_data: pool.clmm_tick_data.clone(),
                            active_id: pool.active_id,
                            bin_step: pool.bin_step,
                            vault_deduct: deduct,
                            amm_config: pool.amm_config.clone(),
                            amm_config_fee_ppm: None,
                        };
                        self.pending_vault_pools.insert(pool_addr.clone(), stashed);
                    }
                    self.remove_live_pool(&pool_addr);
                }
                continue;
            }
            let Some((ra, rb)) = self.vault_reserves(&pool_addr, &va, &vb) else {
                continue;
            };
            let normalized = pool.reserves_normalized;
            // [AUDIT-FIX LIQ] Mints + price captured before the mutable
            // borrow so USD depth can be re-evaluated on reprice.
            let (ta_mint, tb_mint) = (pool.token_a_mint.clone(), pool.token_b_mint.clone());
            let sol_usd = self.sol_price_usd;
            // [AUDIT 2026-11-03] Vault balances only reprice pools whose
            // edge math reads reserves (CP / DLMM-bin). ConcentratedLiq
            // prices from sqrt_price/liquidity/ticks — account fields a
            // vault update does not refresh — so it must NOT bump the
            // freshness timestamp or stale CLMM pricing looks alive.
            let reserve_priced =
                !matches!(pool.pool_math, crate::PoolMathType::ConcentratedLiq);
            let (dec_a, dec_b) = if normalized {
                (
                    self.resolve_decimals(&pool.token_a_mint),
                    self.resolve_decimals(&pool.token_b_mint),
                )
            } else {
                (None, None)
            };
            if let Some(pool) = self.pools.get_mut(&key).and_then(|l| l.get_mut(pos)) {
                if let (Some(da), Some(db)) = (dec_a, dec_b) {
                    pool.reserve_a = ra as f64 / 10f64.powi(da as i32);
                    pool.reserve_b = rb as f64 / 10f64.powi(db as i32);
                    pool.decimals_a = Some(da);
                    pool.decimals_b = Some(db);
                } else {
                    pool.reserve_a = ra as f64;
                    pool.reserve_b = rb as f64;
                }
                // [AUDIT-FIX LIQ] Vault repricing changes reserves →
                // re-evaluate measurable USD depth.
                pool.liquidity_usd = pool_liquidity_usd(
                    &ta_mint, &tb_mint, pool.reserve_a, pool.reserve_b, sol_usd,
                );
                self.confirmed_at.insert(pool_addr.clone(), Instant::now());
                if reserve_priced {
                    if self.last_slot > 0 {
                        self.last_updated_slot
                            .entry(pool_addr.clone())
                            .and_modify(|s| *s = (*s).max(self.last_slot))
                            .or_insert(self.last_slot);
                    }
                    // [AUDIT-FIX VAULT-FRESHNESS] The pool's freshness is
                    // the OLDER of its two vault timestamps — a single
                    // vault update must not mark stale paired liquidity
                    // fresh. Missing side → no timestamp (stays stale).
                    if let Some(oldest) =
                        self.vault_tracker.reserve_pair_oldest_update(&va, &vb)
                    {
                        self.price_updated_at.insert(pool_addr.clone(), oldest);
                    }
                }
            }
        }
        true
    }

    /// Vault addresses discovered since the last drain — the gRPC layer
    /// subscribes to these so DLMM reserves start flowing.
    pub fn drain_new_vault_addrs(&mut self) -> Vec<String> {
        std::mem::take(&mut self.new_vault_addrs)
    }

    /// Addresses that became tracked since last drain — the exact
    /// incremental delta for the pre-block watch filter (pools and
    /// vaults are append-only).
    pub fn drain_watch_dirty_addrs(&mut self) -> Vec<String> {
        std::mem::take(&mut self.watch_dirty)
    }

    /// Every account whose mutation can move a tracked pool's price:
    /// live pool addresses plus all known vault accounts (pending or
    /// materialised). The pre-block feed decodes these to base58 →
    /// raw 32-byte keys for its pre-block transaction filter.
    pub fn tracked_addresses(&self) -> Vec<String> {
        self.pool_index
            .keys()
            .chain(self.vault_to_pools.keys())
            .cloned()
            .collect()
    }

    // ── Pre-block staleness ────────────────────────────────────────

    /// Upper bound on tracked pre-block touches. Beyond it the oldest
    /// entries are pruned — touches older than any sane skip window are
    /// useless anyway, and the map must never grow without bound.
    pub const PREBLOCK_TOUCH_CAP: usize = 8192;
    /// Retention used when pruning — comfortably above the configured
    /// skip window (≤ a few seconds), touches past it can never fire.
    const PREBLOCK_TOUCH_RETENTION: Duration = Duration::from_secs(30);

    /// Record pre-block touches observed on the pre-block feed. `addrs`
    /// are base58 accounts from `tracked_addresses()` — a *vault*
    /// address marks every pool drawing reserves from it (a vault tx
    /// is what actually mutates a DLMM pool's reserves).
    pub fn mark_preblock_touched(&mut self, addrs: impl Iterator<Item = String>) {
        if self.preblock_touched.len() >= Self::PREBLOCK_TOUCH_CAP {
            self.preblock_touched
                .retain(|_, t| t.elapsed() < Self::PREBLOCK_TOUCH_RETENTION);
            if self.preblock_touched.len() >= Self::PREBLOCK_TOUCH_CAP {
                // Retention alone didn't relieve the pressure — a flood
                // of *fresh* touches. Hard bound: keep the newest half,
                // drop the oldest (the newest signal is what the gate
                // acts on; an old entry that survived a flood is the
                // least valuable).
                let mut by_age: Vec<(String, Instant)> =
                    self.preblock_touched.drain().collect();
                by_age.sort_unstable_by_key(|(_, t)| *t);
                for (k, t) in by_age.drain(Self::PREBLOCK_TOUCH_CAP / 2..) {
                    self.preblock_touched.insert(k, t);
                }
            }
        }
        let now = Instant::now();
        for addr in addrs {
            if self.pool_index.contains_key(&addr) {
                self.preblock_touched.insert(addr.clone(), now);
            }
            if let Some(pools) = self.vault_to_pools.get(&addr) {
                for p in pools.clone() {
                    self.preblock_touched.insert(p, now);
                }
            }
        }
    }

    /// True when `pool_addr` was touched pre-block within `window`
    /// and no confirmed reserves write has landed since — i.e. the
    /// snapshot may still be pricing the *pre-swap* state. `window`
    /// of zero disables the check.
    pub fn preblock_stale(&self, pool_addr: &str, window: Duration) -> bool {
        if window.is_zero() {
            return false;
        }
        let Some(&touch) = self.preblock_touched.get(pool_addr) else {
            return false;
        };
        if touch.elapsed() > window {
            return false;
        }
        match self.confirmed_at.get(pool_addr) {
            // Fail closed on same-tick ambiguity (>= rather than >):
            // if we cannot order touch vs. confirmation, assume stale.
            Some(&c) => touch >= c,
            None => true,
        }
    }

    /// Size of the pre-block touch map (diagnostics/tests).
    pub fn preblock_touched_len(&self) -> usize {
        self.preblock_touched.len()
    }

    /// Shared vault-balance handle (diagnostics / subscription layer).
    pub fn vault_tracker(&self) -> &arb_network::VaultTracker {
        &self.vault_tracker
    }

    // ── Decimals oracle ────────────────────────────────────────────
    // On-chain reserves arrive in base units; every mint's `decimals`
    // is needed to compare them. Resolution order: RPC-fetched cache →
    // static registry (`arb_config::tokens`) → pending fetch queue.

    /// Max RPC fetch attempts per mint before it's marked failed —
    /// a broken RPC endpoint or a non-mint account must not re-queue
    /// a fetch on every pool update forever.
    pub const MAX_DECIMALS_RETRIES: u8 = 3;

    fn resolve_decimals(&self, mint: &str) -> Option<u8> {
        self.decimals_cache
            .get(mint)
            .copied()
            .or_else(|| arb_config::tokens::decimals_for_mint(mint))
    }

    fn queue_decimals(&mut self, mint: &str) {
        let retries = self.decimals_retries.get(mint).copied().unwrap_or(0);
        if retries < Self::MAX_DECIMALS_RETRIES {
            self.decimals_pending.insert(mint.to_string());
        }
    }

    /// Number of mints currently awaiting RPC decimals resolution.
    pub fn pending_decimals_len(&self) -> usize {
        self.decimals_pending.len()
    }

    /// Drain the list of mints whose decimals need an RPC fetch.
    /// The caller issues `getAccountInfo`/`getMultipleAccounts` in the
    /// background and reports results via `set_decimals` /
    /// `mark_decimals_failed`.
    pub fn take_pending_decimals(&mut self) -> Vec<String> {
        std::mem::take(&mut self.decimals_pending)
            .into_iter()
            .collect()
    }

    /// Push mints back onto the pending queue — used when the fetch
    /// channel was momentarily full (retry cap still applies via
    /// `queue_decimals`).
    pub fn requeue_decimals(&mut self, mints: impl IntoIterator<Item = String>) {
        for m in mints {
            self.queue_decimals(&m);
        }
    }

    /// Record a fetched decimals value: caches it and re-normalises any
    /// pools that were ingested raw because this mint was unknown.
    /// `resolve_decimals` now sees it on the next `apply_update` too.
    /// [AUDIT-FIX DEC-PERSIST] Attach a persistent decimals store
    /// (line format `R <mint> <decimals>`). Missing or partially corrupt
    /// files are tolerated — worst case an unfetched mint re-fetches once.
    /// Failures are deliberately NOT persisted: a transport outage must
    /// never become a permanent blacklist.
    pub fn attach_decimals_store(&mut self, path: &std::path::Path) {
        if let Ok(contents) = std::fs::read_to_string(path) {
            for line in contents.lines() {
                let mut it = line.split_whitespace();
                if let (Some("R"), Some(mint), Some(dec)) =
                    (it.next(), it.next(), it.next())
                {
                    if let Ok(d) = dec.parse::<u8>() {
                        self.decimals_cache.insert(mint.to_string(), d);
                    }
                }
            }
        }
        self.decimals_store_path = Some(path.to_path_buf());
    }

    /// Number of decimals values held in the resolved cache (registry
    /// mints not included) — surfaced in the boot log.
    pub fn decimals_cache_len(&self) -> usize {
        self.decimals_cache.len()
    }

    /// [`SYN-M06`] Configure minimum measurable USD liquidity required before
    /// `apply_update` enqueues unknown mints for RPC decimals lookup (`0.0` = disabled).
    pub fn set_decimals_min_liquidity_usd(&mut self, min_usd: f64) {
        self.decimals_min_liquidity_usd = min_usd.max(0.0);
    }

    /// Persist resolved decimals when anything changed since last flush.
    /// Atomic write (tmp + rename, removing existing destination on Windows first
    /// per [`SYN-M05`]): a crash mid-write can't corrupt the previous store, and
    /// filesystem failures re-arm `decimals_store_dirty` instead of being swallowed.
    pub fn flush_decimals_store(&mut self) {
        if !self.decimals_store_dirty {
            return;
        }
        self.decimals_store_dirty = false;
        let Some(path) = self.decimals_store_path.clone() else {
            return;
        };
        let mut body = String::with_capacity(self.decimals_cache.len() * 52);
        for (mint, dec) in &self.decimals_cache {
            body.push_str("R ");
            body.push_str(mint);
            body.push(' ');
            body.push_str(&dec.to_string());
            body.push('\n');
        }
        let tmp = path.with_extension("tmp");
        if let Err(e) = std::fs::write(&tmp, &body) {
            eprintln!("[DECIMALS] failed to write {}: {}", tmp.display(), e);
            self.decimals_store_dirty = true;
            return;
        }
        // [`SYN-M05`] Windows `MoveFileExW` (`std::fs::rename` prior to POSIX-replace
        // semantics on older volumes / OneDrive-locked targets) fails when `path`
        // already exists — remove existing target first, matching `RiskManager::save_state`.
        #[cfg(windows)]
        if path.exists() {
            if let Err(e) = std::fs::remove_file(&path) {
                eprintln!(
                    "[DECIMALS] failed to remove existing {} before rename: {}",
                    path.display(),
                    e
                );
                self.decimals_store_dirty = true;
                return;
            }
        }
        if let Err(e) = std::fs::rename(&tmp, &path) {
            eprintln!(
                "[DECIMALS] failed to rename {} -> {}: {}",
                tmp.display(),
                path.display(),
                e
            );
            self.decimals_store_dirty = true;
        }
    }

    pub fn set_decimals(&mut self, mint: &str, decimals: u8) {
        self.decimals_cache.insert(mint.to_string(), decimals);
        self.decimals_pending.remove(mint);
        self.decimals_retries.remove(mint);
        self.decimals_store_dirty = true;
        let sol_usd = self.sol_price_usd;
        for pool_list in self.pools.values_mut() {
            for p in pool_list.iter_mut() {
                if p.reserves_normalized
                    || (p.token_a_mint != mint && p.token_b_mint != mint)
                {
                    continue;
                }
                // Inline field access — resolve_decimals(&self) would
                // collide with the pools iter_mut borrow.
                let dec_a = self
                    .decimals_cache
                    .get(&p.token_a_mint)
                    .copied()
                    .or_else(|| arb_config::tokens::decimals_for_mint(&p.token_a_mint));
                let dec_b = self
                    .decimals_cache
                    .get(&p.token_b_mint)
                    .copied()
                    .or_else(|| arb_config::tokens::decimals_for_mint(&p.token_b_mint));
                if let (Some(da), Some(db)) = (dec_a, dec_b) {
                    // Fields still hold raw base units — divide through.
                    p.reserve_a /= 10f64.powi(da as i32);
                    p.reserve_b /= 10f64.powi(db as i32);
                    p.reserves_normalized = true;
                    p.decimals_a = Some(da);
                    p.decimals_b = Some(db);
                    // [AUDIT-FIX LIQ] Reserves just changed scale —
                    // re-evaluate measurable USD depth.
                    p.liquidity_usd = pool_liquidity_usd(
                        &p.token_a_mint, &p.token_b_mint,
                        p.reserve_a, p.reserve_b, sol_usd,
                    );
                }
            }
        }
    }

    /// A fetch attempt finished without a usable decimals value. After
    /// `MAX_DECIMALS_RETRIES` attempts the mint is dropped from the
    /// pending queue permanently (pools touching it stay raw — the
    /// status quo, no worse than before this oracle existed). Returns
    /// `true` when the mint was *permanently* dropped so the caller can
    /// surface it (a permanently-unresolved mint means those pools'
    /// depth stays in raw base units for the rest of the session).
    pub fn mark_decimals_failed(&mut self, mint: &str) -> bool {
        let r = self.decimals_retries.entry(mint.to_string()).or_insert(0);
        *r += 1;
        if *r < Self::MAX_DECIMALS_RETRIES {
            self.decimals_pending.insert(mint.to_string());
            false
        } else {
            self.decimals_pending.remove(mint);
            true
        }
    }

    /// Build a snapshot from current accumulated state.
    pub fn build_snapshot(&self) -> MarketSnapshot {
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default() // F17 FIX: no panic on clock issues
            .as_millis() as i64;

        MarketSnapshot {
            tokens: self.tokens.clone(),
            mints: self.mints.clone(),
            pools: self.pools.clone(),
            sol_price_usd: self.sol_price_usd,
            timestamp_ms: now_ms,
            slot: self.last_slot,
        }
    }

    pub fn token_count(&self) -> usize {
        self.tokens.len()
    }

    pub fn pool_count(&self) -> usize {
        self.pools.values().map(|v| v.len()).sum()
    }

    /// [AUDIT 2026-11-03] Borrow the per-pool price-freshness map for the
    /// graph-build TTL filter (zero-clone, like `pools_ref`).
    pub fn price_updated_at_ref(&self) -> &HashMap<String, Instant> {
        &self.price_updated_at
    }

    // M6 FIX: Direct reference accessors — avoids cloning pools every 200ms
    pub fn mints_ref(&self) -> &[String] {
        &self.mints
    }

    pub fn pools_ref(&self) -> &HashMap<String, Vec<PoolReserves>> {
        &self.pools
    }

    pub fn last_slot(&self) -> u64 {
        self.last_slot
    }

    /// [`SYN-H09`] Latest on-chain slot recorded for `pool_address`.
    pub fn pool_last_updated_slot(&self, pool_address: &str) -> Option<u64> {
        self.last_updated_slot.get(pool_address).copied()
    }

    /// Borrow the full `pool_address -> last_updated_slot` map.
    pub fn last_updated_slot_ref(&self) -> &HashMap<String, u64> {
        &self.last_updated_slot
    }

    /// JX/M2c-hot-loop: lookup a `PoolReserves` entry by `pool_address`.
    ///
    /// Returns the **first** match across all token-pair buckets, so the
    /// caller does not need to know which bucket key was used during
    /// `apply_update`. Returns `None` when the pool has not yet been
    /// observed, allowing the hot loop to gracefully fall back to the
    /// stub path for that candidate.
    ///
    /// Used by `src/main.rs` to convert a candidate cycle's pool
    /// addresses into the `PoolInfo` slice required by
    /// `account_resolver::resolve_cycle_accounts`.
    ///
    /// [AUDIT #10] O(1) via `pool_index` (was O(total pools) flat_map
    /// scan). Pools are never removed from a bucket, so the stored
    /// position stays valid for the service lifetime.
    pub fn get_pool_reserves(&self, pool_address: &str) -> Option<&PoolReserves> {
        let (key, pos) = self.pool_index.get(pool_address)?;
        self.pools.get(key)?.get(*pos)
    }
}

/// Abbreviate a mint address to a short symbol (first 4 + last 2 chars).
fn abbreviate_mint(mint: &str) -> String {
    if mint.len() <= 8 {
        mint.to_string()
    } else {
        format!("{}..{}", &mint[..4], &mint[mint.len()-2..])
    }
}

/// [AUDIT-FIX LIQ] Measurable USD depth of a pool: `2×` the USD value
/// of its USD-anchored side (USDC counts at $1, SOL at `sol_usd`).
///
/// A pool with no SOL/USDC side is *unmeasurable* under this oracle and
/// returns `0.0` — a positive `min_pool_liquidity_usd` floor therefore
/// excludes it from graph edges (fail-closed by design: an arb bot
/// should not route size through pools it cannot price).
///
/// `sol_usd = 0.0` (unset) additionally makes SOL-sided pools
/// unmeasurable; USDC-sided pools still price at par.
pub fn pool_liquidity_usd(
    token_a: &str,
    token_b: &str,
    reserve_a: f64,
    reserve_b: f64,
    sol_usd: f64,
) -> f64 {
    // [AUDIT-4 P2.4d] USDT is USD-anchored exactly like USDC ($1).
    if token_a == arb_config::USDC_MINT || token_a == arb_config::USDT_MINT {
        2.0 * reserve_a
    } else if token_b == arb_config::USDC_MINT || token_b == arb_config::USDT_MINT {
        2.0 * reserve_b
    } else if token_a == arb_config::SOL_MINT {
        2.0 * reserve_a * sol_usd
    } else if token_b == arb_config::SOL_MINT {
        2.0 * reserve_b * sol_usd
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_update(pool: &str, dex: &str, mint_a: &str, mint_b: &str, ra: u64, rb: u64) -> PoolUpdate {
        PoolUpdate {
            pool_address: pool.into(),
            dex: dex.into(),
            token_a_mint: mint_a.into(),
            token_b_mint: mint_b.into(),
            reserve_a: ra,
            reserve_b: rb,
            fee_rate: 0.003,
            slot: 100,
            timestamp_ms: 1000,
            sqrt_price_x64: None, liquidity: None, pool_type: 0,
            pool_program: String::new(), vault_a: None, vault_b: None, clmm_tick_data: None,
            active_id: None, bin_step: None,
            vault_deduct: (0, 0),
            amm_config: None,
            amm_config_fee_ppm: None,
        }
    }

    fn make_update_full(
        pool: &str,
        dex: &str,
        mint_a: &str,
        mint_b: &str,
        program: &str,
        va: &str,
        vb: &str,
    ) -> PoolUpdate {
        PoolUpdate {
            pool_address: pool.into(),
            dex: dex.into(),
            token_a_mint: mint_a.into(),
            token_b_mint: mint_b.into(),
            reserve_a: 1000, reserve_b: 5000,
            fee_rate: 0.003,
            slot: 100, timestamp_ms: 1000,
            sqrt_price_x64: None, liquidity: None, pool_type: 0,
            pool_program: program.into(),
            vault_a: Some(va.into()),
            vault_b: Some(vb.into()),
            clmm_tick_data: None,
            active_id: None, bin_step: None,
            vault_deduct: (0, 0),
            amm_config: None,
            amm_config_fee_ppm: None,
        }
    }

    #[test]
    fn test_snapshot_starts_with_hub_tokens() {
        let ss = SnapshotService::new(100);
        assert_eq!(ss.token_count(), 2); // SOL + USDC
        assert_eq!(&ss.mints[0], arb_config::SOL_MINT);
        assert_eq!(&ss.mints[1], arb_config::USDC_MINT);
    }

    #[test]
    fn test_apply_update_registers_tokens() {
        let mut ss = SnapshotService::new(100);
        ss.apply_update(&make_update("p1", "ray", "MINT_A", "MINT_B", 1000, 5000));
        assert_eq!(ss.token_count(), 4); // SOL, USDC, MINT_A, MINT_B
        assert_eq!(ss.pool_count(), 1);
    }

    #[test]
    fn test_apply_update_replaces_same_pool() {
        let mut ss = SnapshotService::new(100);
        ss.apply_update(&make_update("p1", "ray", "A", "B", 1000, 5000));
        ss.apply_update(&make_update("p1", "ray", "A", "B", 2000, 8000));
        assert_eq!(ss.pool_count(), 1); // Same pool_address → replaced
    }

    #[test]
    fn test_apply_update_keeps_different_pools() {
        let mut ss = SnapshotService::new(100);
        ss.apply_update(&make_update("p1", "ray", "A", "B", 1000, 5000));
        ss.apply_update(&make_update("p2", "orca", "A", "B", 2000, 8000));
        assert_eq!(ss.pool_count(), 2); // Different pool_address → both kept
    }

    fn make_tick_envelope(pool: &str, start: i32, ticks: &[(i32, i128)]) -> PoolUpdate {
        PoolUpdate {
            pool_address: pool.into(),
            dex: "tick-array".into(),
            token_a_mint: String::new(),
            token_b_mint: String::new(),
            reserve_a: 0, reserve_b: 0,
            fee_rate: 0.0,
            slot: 100, timestamp_ms: 1000,
            sqrt_price_x64: None, liquidity: None, pool_type: 0,
            pool_program: String::new(), vault_a: None, vault_b: None,
            clmm_tick_data: Some(arb_dex_parsers::ClmmTickData {
                tick_spacing: 0,
                ticks: ticks.to_vec(),
                array_start: Some(start),
            }),
            active_id: None, bin_step: None,
            vault_deduct: (0, 0),
            amm_config: None,
            amm_config_fee_ppm: None,
        }
    }

    #[test]
    fn test_tick_envelope_attaches_to_pool() {
        let mut ss = SnapshotService::new(100);
        let mut u = make_update("pool1", "orca", "A", "B", 1000, 5000);
        u.clmm_tick_data = Some(arb_dex_parsers::ClmmTickData {
            tick_spacing: 8,
            ticks: Vec::new(),
            array_start: None,
        });
        ss.apply_update(&u);
        ss.apply_update(&make_tick_envelope("pool1", -64, &[(0, 100), (8, -50)]));
        let p = ss.get_pool_reserves("pool1").unwrap();
        let td = p.clmm_tick_data.as_ref().unwrap();
        assert_eq!(td.tick_spacing, 8); // pool's own spacing kept
        assert_eq!(td.ticks, vec![(0, 100), (8, -50)]);
    }

    #[test]
    fn test_tick_envelope_merges_per_array() {
        let mut ss = SnapshotService::new(100);
        ss.apply_update(&make_update("pool1", "ray", "A", "B", 1000, 5000));
        // Array starting at 0 and array starting at 60 — disjoint.
        ss.apply_update(&make_tick_envelope("pool1", 0, &[(0, 10), (5, 20)]));
        ss.apply_update(&make_tick_envelope("pool1", 60, &[(60, 30), (70, 40)]));
        let td = ss
            .get_pool_reserves("pool1")
            .unwrap()
            .clmm_tick_data
            .as_ref()
            .unwrap();
        assert_eq!(td.ticks, vec![(0, 10), (5, 20), (60, 30), (70, 40)]);
        // Re-send of array 0 with a shrunken initialized set: stale
        // tick 5 disappears, array 60 untouched.
        ss.apply_update(&make_tick_envelope("pool1", 0, &[(0, 99)]));
        let td = ss
            .get_pool_reserves("pool1")
            .unwrap()
            .clmm_tick_data
            .as_ref()
            .unwrap();
        assert_eq!(td.ticks, vec![(0, 99), (60, 30), (70, 40)]);
    }

    #[test]
    fn test_tick_envelope_stashed_until_pool_lands() {
        let mut ss = SnapshotService::new(100);
        ss.apply_update(&make_tick_envelope("late-pool", 0, &[(0, 7)]));
        assert!(ss.get_pool_reserves("late-pool").is_none());
        ss.apply_update(&make_update("late-pool", "orca", "A", "B", 1, 1));
        let td = ss
            .get_pool_reserves("late-pool")
            .unwrap()
            .clmm_tick_data
            .as_ref()
            .unwrap();
        assert_eq!(td.ticks, vec![(0, 7)]);
    }

    #[test]
    fn test_tracked_addresses_covers_pools_and_vaults() {
        let mut ss = SnapshotService::new(100);
        ss.apply_update(&make_update("p1", "ray", "A", "B", 1000, 5000));
        // Vault-backed pool is stashed pending — its vault addrs must
        // still show up in the watch set for the pre-block filter.
        let mut u = make_update_full("dlmm1", "meteora", "A", "B", "prog", "va1", "vb1");
        u.reserve_a = 0;
        u.reserve_b = 0;
        ss.apply_update(&u);
        let t = ss.tracked_addresses();
        assert!(t.contains(&"p1".to_string()));
        assert!(t.contains(&"va1".to_string()));
        assert!(t.contains(&"vb1".to_string()));
        // Stashed pool not yet in pool_index — appears after vaults land.
        assert!(!t.contains(&"dlmm1".to_string()));
    }

    #[test]
    fn test_max_tokens_enforced() {
        let mut ss = SnapshotService::new(4); // SOL + USDC + 2 more = full
        ss.apply_update(&make_update("p1", "ray", "T1", "T2", 1000, 5000));
        assert_eq!(ss.token_count(), 4); // SOL, USDC, T1, T2
        ss.apply_update(&make_update("p2", "ray", "T3", "T4", 1000, 5000));
        // T3 and T4 should be rejected (max 4 tokens)
        assert_eq!(ss.token_count(), 4);
    }

    #[test]
    fn test_invalid_update_ignored() {
        let mut ss = SnapshotService::new(100);
        let mut bad = make_update("p1", "ray", "A", "B", 0, 5000);
        bad.reserve_a = 0; // invalid
        ss.apply_update(&bad);
        assert_eq!(ss.pool_count(), 0);
    }

    #[test]
    fn test_build_snapshot_contains_all() {
        let mut ss = SnapshotService::new(100);
        ss.set_sol_price(150.0);
        ss.apply_update(&make_update("p1", "ray", "A", "B", 1000, 5000));
        let snap = ss.build_snapshot();
        assert_eq!(snap.tokens.len(), 4);
        assert_eq!(snap.mints.len(), 4);
        assert!(!snap.pools.is_empty());
        assert_eq!(snap.sol_price_usd, 150.0);
    }

    #[test]
    fn test_get_pool_reserves_returns_none_when_unknown() {
        let ss = SnapshotService::new(100);
        assert!(ss.get_pool_reserves("missing_pool_addr").is_none());
    }

    // ── [AUDIT-FIX LIQ] Measurable USD depth ──

    #[test]
    fn test_pool_liquidity_usd_anchors() {
        let sol = arb_config::SOL_MINT;
        let usdc = arb_config::USDC_MINT;
        // USDC counts at $1 — either side, 2× that side's reserve.
        assert_eq!(pool_liquidity_usd(usdc, "X", 500.0, 9.0, 0.0), 1000.0);
        assert_eq!(pool_liquidity_usd("X", usdc, 9.0, 500.0, 0.0), 1000.0);
        // SOL side scales with the operator price.
        assert_eq!(pool_liquidity_usd(sol, "X", 10.0, 9.0, 150.0), 3000.0);
        assert_eq!(pool_liquidity_usd("X", sol, 9.0, 10.0, 150.0), 3000.0);
        // SOL side with unknown price → unmeasurable.
        assert_eq!(pool_liquidity_usd(sol, "X", 10.0, 9.0, 0.0), 0.0);
        // No anchor mint at all → unmeasurable even with a SOL price.
        assert_eq!(pool_liquidity_usd("A", "B", 1e6, 1e6, 150.0), 0.0);
    }

    #[test]
    fn test_apply_update_computes_liquidity_usd() {
        let mut ss = SnapshotService::new(100);
        ss.set_sol_price(150.0);
        // SOL/USDC — USDC anchors at par (preferred over the SOL side):
        // reserve_b = 500 USDC raw → 2×500 = $1000 measured depth.
        let mut u = make_update_full(
            "pool_sol_usdc", "raydium_v4",
            arb_config::SOL_MINT, arb_config::USDC_MINT,
            "prog", "vA", "vB",
        );
        u.reserve_a = 10_000_000_000; // 10 SOL (unused: USDC anchors)
        u.reserve_b = 500_000_000;
        ss.apply_update(&u);
        let p = ss.get_pool_reserves("pool_sol_usdc").expect("pool");
        assert!(p.reserves_normalized, "SOL/USDC normalises at ingest");
        assert_eq!(p.liquidity_usd, 1000.0);
        // SOL side when no USDC: MINT_X unregistered → reserves stay
        // raw (pool can't produce edges until decimals resolve, but
        // the SOL-side path must still price the stored units).
        let mut u2 = make_update_full(
            "pool_sol_x", "raydium_v4", arb_config::SOL_MINT, "MINT_X",
            "prog", "vC", "vD",
        );
        u2.reserve_a = 100; // raw (un-normalised) → 2×100×150 = 30_000
        ss.apply_update(&u2);
        let p2 = ss.get_pool_reserves("pool_sol_x").expect("pool2");
        assert_eq!(p2.liquidity_usd, 30_000.0);
        // No anchor mint at all → unmeasurable even with a SOL price.
        ss.apply_update(&make_update_full(
            "pool_xy", "raydium_v4", "MINT_X", "MINT_Y",
            "prog", "vE", "vF",
        ));
        let p3 = ss.get_pool_reserves("pool_xy").expect("pool3");
        assert_eq!(p3.liquidity_usd, 0.0);
    }

    #[test]
    fn test_set_sol_price_reprices_existing_pools() {
        let mut ss = SnapshotService::new(100);
        // SOL/X pool — unmeasurable while the SOL price is unknown.
        let mut u = make_update_full(
            "pool_sol_x", "raydium_v4", arb_config::SOL_MINT, "MINT_X",
            "prog", "vA", "vB",
        );
        u.reserve_a = 100; // raw units (X unresolved)
        ss.apply_update(&u);
        assert_eq!(
            ss.get_pool_reserves("pool_sol_x").unwrap().liquidity_usd,
            0.0,
            "no SOL price → SOL side unmeasurable"
        );
        ss.set_sol_price(100.0); // lands later → re-evaluates all pools
        assert_eq!(
            ss.get_pool_reserves("pool_sol_x").unwrap().liquidity_usd,
            20_000.0
        );
    }

    #[test]
    fn test_get_pool_reserves_returns_persisted_program_and_vaults() {
        let mut ss = SnapshotService::new(100);
        ss.apply_update(&make_update_full(
            "pool_addr_1", "raydium_v4", "MINT_A", "MINT_B",
            "675kPX9MHTjS2zt1qfr1NYHuzeLXfQM9H24wFSUt1Mp8",
            "vault_A_addr", "vault_B_addr",
        ));
        let pr = ss.get_pool_reserves("pool_addr_1").expect("persisted");
        assert_eq!(pr.pool_program, "675kPX9MHTjS2zt1qfr1NYHuzeLXfQM9H24wFSUt1Mp8");
        assert_eq!(pr.vault_a.as_deref(), Some("vault_A_addr"));
        assert_eq!(pr.vault_b.as_deref(), Some("vault_B_addr"));
    }

    #[test]
    fn test_get_pool_reserves_finds_across_buckets() {
        let mut ss = SnapshotService::new(100);
        ss.apply_update(&make_update_full(
            "pA", "raydium_v4", "M1", "M2", "prog1", "vA", "vB",
        ));
        ss.apply_update(&make_update_full(
            "pB", "orca_whirlpool", "M3", "M4", "prog2", "vC", "vD",
        ));
        // Pools live in two distinct buckets — getter must find both.
        assert_eq!(ss.get_pool_reserves("pA").map(|p| p.dex.as_str()), Some("raydium_v4"));
        assert_eq!(ss.get_pool_reserves("pB").map(|p| p.dex.as_str()), Some("orca_whirlpool"));
    }

    #[test]
    fn test_get_pool_reserves_returns_latest_after_replace() {
        // AUDIT #10: the O(1) index must point at the *updated* entry,
        // not a stale position.
        let mut ss = SnapshotService::new(100);
        ss.apply_update(&make_update("p1", "ray", "A", "B", 1000, 5000));
        ss.apply_update(&make_update("p1", "ray", "A", "B", 2000, 8000));
        let pr = ss.get_pool_reserves("p1").expect("indexed");
        // MINT_A/MINT_B are not registry mints → pool stays raw.
        assert_eq!(pr.reserve_a, 2000.0);
        assert_eq!(pr.reserve_b, 8000.0);
        assert!(!pr.reserves_normalized);
    }

    // ── Decimals oracle ────────────────────────────────────────────

    #[test]
    fn test_registry_pair_normalizes_at_ingest() {
        // SOL/USDC are registry mints (9/6 decimals): a pool with
        // 5_000 lamports & 50_000 µUSDC must store 5e-6 SOL / 0.05 USDC.
        let mut ss = SnapshotService::new(100);
        ss.apply_update(&make_update(
            "p1", "ray",
            arb_config::SOL_MINT, arb_config::USDC_MINT,
            5_000, 50_000,
        ));
        let p = ss.get_pool_reserves("p1").expect("stored");
        assert!(p.reserves_normalized);
        assert!((p.reserve_a - 5e-6).abs() < 1e-12);
        assert!((p.reserve_b - 0.05).abs() < 1e-12);
        // Nothing left to fetch.
        assert!(ss.take_pending_decimals().is_empty());
    }

    #[test]
    fn test_unknown_mint_queues_decimals_and_stays_raw() {
        let mut ss = SnapshotService::new(100);
        ss.apply_update(&make_update("p1", "ray", "FAKE_A", "FAKE_B", 1_000, 2_000));
        let p = ss.get_pool_reserves("p1").expect("stored");
        assert!(!p.reserves_normalized);
        assert_eq!(p.reserve_a, 1_000.0); // raw, untouched
        let mut pending = ss.take_pending_decimals();
        pending.sort();
        assert_eq!(pending, vec!["FAKE_A".to_string(), "FAKE_B".to_string()]);
        // Drained once — a second take is empty (no infinite refetch).
        assert!(ss.take_pending_decimals().is_empty());
    }

    #[test]
    fn test_set_decimals_renormalizes_raw_pools() {
        let mut ss = SnapshotService::new(100);
        ss.apply_update(&make_update("p1", "ray", "NEW_A", "NEW_B", 1_000_000, 2_000));
        assert!(!ss.get_pool_reserves("p1").unwrap().reserves_normalized);
        // Only one side resolved → still raw.
        ss.set_decimals("NEW_A", 6);
        assert!(!ss.get_pool_reserves("p1").unwrap().reserves_normalized);
        ss.set_decimals("NEW_B", 3);
        let p = ss.get_pool_reserves("p1").unwrap();
        assert!(p.reserves_normalized);
        assert_eq!(p.reserve_a, 1.0);   // 1e6 base / 10^6
        assert_eq!(p.reserve_b, 2.0);   // 2e3 base / 10^3
    }

    #[test]
    fn test_mark_failed_retries_then_gives_up() {
        let mut ss = SnapshotService::new(100);
        ss.apply_update(&make_update("p1", "ray", "GONE", "NEW_B", 1, 1));
        let _ = ss.take_pending_decimals(); // first drain
        // Two failures → re-queued each time.
        for _ in 0..2 {
            ss.mark_decimals_failed("GONE");
            assert!(ss.take_pending_decimals().contains(&"GONE".to_string()));
        }
        // Third failure → dropped permanently.
        ss.mark_decimals_failed("GONE");
        assert!(!ss.take_pending_decimals().contains(&"GONE".to_string()));
        ss.mark_decimals_failed("GONE"); // over the cap: still dropped
        assert!(!ss.take_pending_decimals().contains(&"GONE".to_string()));
    }

    #[test]
    fn test_slot_tracking() {
        let mut ss = SnapshotService::new(100);
        let mut u1 = make_update("p1", "ray", "A", "B", 1000, 5000);
        u1.slot = 50;
        ss.apply_update(&u1);
        let mut u2 = make_update("p2", "ray", "C", "D", 2000, 8000);
        u2.slot = 100;
        ss.apply_update(&u2);
        assert_eq!(ss.build_snapshot().slot, 100);
    }

    // ── Vault-reserved pools (B5) ──────────────────────────────────

    fn make_vault_update(pool: &str, va: &str, vb: &str) -> PoolUpdate {
        PoolUpdate {
            pool_address: pool.into(),
            dex: "meteora_dlmm".into(),
            token_a_mint: arb_config::SOL_MINT.into(),
            token_b_mint: arb_config::USDC_MINT.into(),
            reserve_a: 0,
            reserve_b: 0, // DLMM: reserves live in the vault accounts
            fee_rate: 0.003,
            slot: 100,
            timestamp_ms: 1000,
            sqrt_price_x64: None,
            liquidity: None,
            pool_type: 2,
            pool_program: String::new(),
            vault_a: Some(va.into()),
            vault_b: Some(vb.into()),
            clmm_tick_data: None,
            active_id: None, bin_step: None,
            vault_deduct: (0, 0),
            amm_config: None,
            amm_config_fee_ppm: None,
        }
    }

    fn spl_vault_account(balance: u64) -> Vec<u8> {
        let mut d = vec![0u8; 165];
        d[64..72].copy_from_slice(&balance.to_le_bytes());
        d[108] = 1; // initialized
        d
    }

    fn pool_reserves(ss: &SnapshotService, pool: &str) -> Option<(f64, f64)> {
        ss.get_pool_reserves(pool).map(|p| (p.reserve_a, p.reserve_b))
    }

    #[test]
    fn vault_pool_stashed_until_both_balances() {
        let mut ss = SnapshotService::new(100);
        ss.apply_update(&make_vault_update("p_dlmm", "vA", "vB"));
        assert!(pool_reserves(&ss, "p_dlmm").is_none()); // not in graph yet

        // One vault alone is not enough.
        assert!(ss.apply_vault_account("vA", &spl_vault_account(2_000_000_000)));
        assert!(pool_reserves(&ss, "p_dlmm").is_none());

        // Both vaults → materialises; reserves normalised by registry
        // decimals (SOL 9, USDC 6): 2e9 raw → 2.0, 5e7 raw → 50.0.
        assert!(ss.apply_vault_account("vB", &spl_vault_account(50_000_000)));
        let (ra, rb) = pool_reserves(&ss, "p_dlmm").unwrap();
        assert!((ra - 2.0).abs() < 1e-9, "ra={ra}");
        assert!((rb - 50.0).abs() < 1e-9, "rb={rb}");
    }

    #[test]
    fn vault_balances_first_then_pool_materialises_immediately() {
        let mut ss = SnapshotService::new(100);
        ss.apply_vault_account("vA", &spl_vault_account(1_000_000_000));
        ss.apply_vault_account("vB", &spl_vault_account(10_000_000));
        ss.apply_update(&make_vault_update("p_dlmm", "vA", "vB"));
        let (ra, rb) = pool_reserves(&ss, "p_dlmm").unwrap();
        assert!((ra - 1.0).abs() < 1e-9 && (rb - 10.0).abs() < 1e-9);
    }

    #[test]
    fn vault_update_reprices_live_pool() {
        let mut ss = SnapshotService::new(100);
        ss.apply_vault_account("vA", &spl_vault_account(1_000_000_000));
        ss.apply_vault_account("vB", &spl_vault_account(10_000_000));
        ss.apply_update(&make_vault_update("p_dlmm", "vA", "vB"));
        assert_eq!(pool_reserves(&ss, "p_dlmm").unwrap().0, 1.0);
        // Fresh vault balance → live pool re-priced in place.
        ss.apply_vault_account("vA", &spl_vault_account(3_500_000_000));
        assert_eq!(pool_reserves(&ss, "p_dlmm").unwrap().0, 3.5);
    }

    /// [AUDIT-4 P2.4c] A live vault-reserved pool whose vaults net to
    /// zero has no liquidity left — it must be removed, not left
    /// routable on stale reserves.
    #[test]
    fn drained_vault_pool_is_removed() {
        let mut ss = SnapshotService::new(100);
        ss.apply_vault_account("vA", &spl_vault_account(1_000_000_000));
        ss.apply_vault_account("vB", &spl_vault_account(10_000_000));
        ss.apply_update(&make_vault_update("p_dlmm", "vA", "vB"));
        assert!(pool_reserves(&ss, "p_dlmm").is_some());

        // Vault drains → a fresh 0-reserve pool update re-stashes and
        // `try_materialize_vault_pool` sees ra==0 → live pool removed.
        ss.apply_vault_account("vA", &spl_vault_account(0));
        ss.apply_update(&make_vault_update("p_dlmm", "vA", "vB"));
        assert!(
            pool_reserves(&ss, "p_dlmm").is_none(),
            "drained live pool must be removed from the snapshot"
        );
    }

    /// [AUDIT-4 follow-up] The drained pool stays in `pending_vault_pools`
    /// and keeps its `vault_to_pools` mapping, so a later vault refill
    /// alone (no pool re-stream) re-materialises it with fresh reserves.
    #[test]
    fn drained_vault_pool_rematerializes_on_refill() {
        let mut ss = SnapshotService::new(100);
        ss.apply_vault_account("vA", &spl_vault_account(1_000_000_000));
        ss.apply_vault_account("vB", &spl_vault_account(10_000_000));
        ss.apply_update(&make_vault_update("p_dlmm", "vA", "vB"));
        assert!(pool_reserves(&ss, "p_dlmm").is_some());

        ss.apply_vault_account("vA", &spl_vault_account(0));
        ss.apply_update(&make_vault_update("p_dlmm", "vA", "vB"));
        assert!(pool_reserves(&ss, "p_dlmm").is_none());

        // Refill ONLY the vault — no apply_update — the pool must come
        // back with the new reserves.
        assert!(ss.apply_vault_account("vA", &spl_vault_account(2_000_000_000)));
        let reserves = pool_reserves(&ss, "p_dlmm")
            .expect("refilled vault must re-materialise the pool");
        assert_eq!(reserves.0, 2.0); // 2_000_000_000 lamports = 2 SOL
    }

    #[test]
    fn live_pool_vault_only_drain_removes_and_refill_preserves_deduct() {
        let mut ss = SnapshotService::new(100);
        let mut upd = make_vault_update("p_v4", "vA", "vB");
        upd.dex = "raydium_v4".into();
        upd.vault_deduct = (500_000_000, 0); // 0.5 SOL need_take_pnl_coin
        ss.apply_vault_account("vA", &spl_vault_account(2_000_000_000));
        ss.apply_vault_account("vB", &spl_vault_account(10_000_000));
        ss.apply_update(&upd);
        assert_eq!(pool_reserves(&ss, "p_v4").unwrap().0, 1.5);

        // Vault drains to 0 WITHOUT a pool account update → live pool evicted immediately.
        assert!(ss.apply_vault_account("vA", &spl_vault_account(0)));
        assert!(
            pool_reserves(&ss, "p_v4").is_none(),
            "vault-only drain must remove live pool instead of keeping stale reserves"
        );

        // Refill vault without pool re-stream → rematerializes AND preserves 0.5 SOL deduction!
        assert!(ss.apply_vault_account("vA", &spl_vault_account(3_000_000_000)));
        let reserves = pool_reserves(&ss, "p_v4").expect("refill must rematerialize");
        assert_eq!(reserves.0, 2.5, "V4 need_take_pnl deduction must survive drain+refill");
    }

    // ── [AUDIT-4 P1.1b] AmmConfig fee override ───────────────────────

    #[test]
    fn amm_config_fee_overrides_pool_fee_both_orders() {
        // Order 1: pool first (heuristic 25 bps), then config lands.
        let mut ss = SnapshotService::new(100);
        let mut u = make_update("p_cpmm", "raydium_cpmm", "A", "B", 1000, 5000);
        u.amm_config = Some("cfg1".into());
        u.fee_rate = 0.0025;
        ss.apply_update(&u);
        assert_eq!(ss.get_pool_reserves("p_cpmm").unwrap().fee_rate, 0.0025);
        ss.apply_amm_config_fee("cfg1", 10_000); // 1%
        assert_eq!(ss.get_pool_reserves("p_cpmm").unwrap().fee_rate, 0.01);

        // Order 2: config first, pool inserted later picks it up.
        let mut ss2 = SnapshotService::new(100);
        ss2.apply_amm_config_fee("cfg1", 10_000);
        ss2.apply_update(&u);
        assert_eq!(ss2.get_pool_reserves("p_cpmm").unwrap().fee_rate, 0.01);

        // A pool on a different config key is untouched.
        let mut u2 = make_update("p_other", "raydium_cpmm", "A", "B", 1000, 5000);
        u2.amm_config = Some("cfg2".into());
        u2.fee_rate = 0.0025;
        ss2.apply_update(&u2);
        assert_eq!(ss2.get_pool_reserves("p_other").unwrap().fee_rate, 0.0025);
    }

    /// The streamed AmmConfig envelope routes through apply_update.
    #[test]
    fn amm_config_envelope_routes_via_apply_update() {
        let mut ss = SnapshotService::new(100);
        let mut u = make_update("p_cpmm", "raydium_cpmm", "A", "B", 1000, 5000);
        u.amm_config = Some("cfg1".into());
        u.fee_rate = 0.0025;
        ss.apply_update(&u);

        let mut env = make_update("cfg1", "amm-config", "", "", 0, 0);
        env.fee_rate = 0.0;
        env.amm_config_fee_ppm = Some(5_000); // 0.5%
        ss.apply_update(&env);
        assert_eq!(ss.get_pool_reserves("p_cpmm").unwrap().fee_rate, 0.005);
    }

    /// [AUDIT-4 P2.4a] `max_tokens` cap: a pool whose mints can't be
    /// indexed must not enter `self.pools` (SOL+USDC fill the table).
    #[test]
    fn pool_over_token_cap_is_not_inserted() {
        let mut ss = SnapshotService::new(2); // SOL idx0 + USDC idx1 = full
        ss.apply_update(&make_update("p1", "ray", "NEWA", "NEWB", 1000, 5000));
        assert_eq!(ss.pool_count(), 0, "pool over the token cap must not be stored");
        // A pool on already-indexed mints still lands.
        ss.apply_update(&make_update("p2", "ray", arb_config::SOL_MINT, arb_config::USDC_MINT, 1, 1));
        assert_eq!(ss.pool_count(), 1);
    }

    // ── Price freshness (stale-pool TTL, AUDIT 2026-11-03) ────────
    // `price_updated_at` tracks when price-relevant data last changed
    // per pool: account fields for every pool_math, plus vault-balance
    // repricing for CP/DLMM pools (their edge math reads reserves —
    // a vault update IS fresh price data). CLMM pools price from
    // sqrt_price/liquidity/ticks which vault updates do NOT refresh.

    #[test]
    fn price_updated_at_set_on_apply_update() {
        let mut ss = SnapshotService::new(100);
        ss.apply_update(&make_update("p1", "ray", "A", "B", 1000, 5000));
        assert!(ss.price_updated_at_ref().contains_key("p1"));
    }

    #[test]
    fn vault_reprice_refreshes_price_time_for_reserve_math() {
        // pool_type=2 (DLMM/bin) prices from reserve_a/b — a vault
        // balance update is fresh price data.
        let mut ss = SnapshotService::new(100);
        ss.apply_update(&make_vault_update("p_dlmm", "vA", "vB"));
        ss.apply_vault_account("vA", &spl_vault_account(1_000_000_000));
        ss.apply_vault_account("vB", &spl_vault_account(10_000_000));
        assert!(pool_reserves(&ss, "p_dlmm").is_some());
        // Backdate, then reprice via a fresh vault balance.
        ss.price_updated_at.insert(
            "p_dlmm".into(),
            Instant::now() - Duration::from_secs(600),
        );
        ss.apply_vault_account("vA", &spl_vault_account(2_000_000_000));
        let age = ss.price_updated_at_ref()["p_dlmm"].elapsed();
        assert!(age < Duration::from_secs(60), "vault reprice must refresh, age={age:?}");
    }

    #[test]
    fn vault_reprice_does_not_refresh_clmm_price_time() {
        // pool_type=1 (CLMM) prices from sqrt_price/liquidity/ticks —
        // a vault balance does NOT refresh them. The pool stays stale
        // and gets excluded by the freshness TTL.
        let mut upd = make_vault_update("p_clmm", "vC", "vD");
        upd.pool_type = 1;
        let mut ss = SnapshotService::new(100);
        ss.apply_update(&upd);
        ss.apply_vault_account("vC", &spl_vault_account(1_000_000_000));
        ss.apply_vault_account("vD", &spl_vault_account(10_000_000));
        ss.price_updated_at.insert(
            "p_clmm".into(),
            Instant::now() - Duration::from_secs(600),
        );
        ss.apply_vault_account("vC", &spl_vault_account(3_000_000_000));
        let age = ss.price_updated_at_ref()["p_clmm"].elapsed();
        assert!(
            age >= Duration::from_secs(600),
            "CLMM price fields untouched by vault reprice, age={age:?}"
        );
    }

    #[test]
    fn drain_new_vault_addrs_announces_once() {
        let mut ss = SnapshotService::new(100);
        ss.apply_update(&make_vault_update("p_dlmm", "vA", "vB"));
        assert_eq!(ss.drain_new_vault_addrs().len(), 2);
        // Same pool re-updated → already-tracked vaults not re-announced.
        ss.apply_update(&make_vault_update("p_dlmm", "vA", "vB"));
        assert!(ss.drain_new_vault_addrs().is_empty());
    }

    #[test]
    fn non_spl_vault_account_rejected() {
        let mut ss = SnapshotService::new(100);
        assert!(!ss.apply_vault_account("vA", &[0u8; 10]));
        assert!(!ss.apply_vault_account("vA", &[]));
    }

    // ── Pre-block touch (feed → staleness marking) ─────────────────
    const WIN: std::time::Duration = std::time::Duration::from_millis(800);

    #[test]
    fn preblock_touch_marks_pool_stale() {
        let mut ss = SnapshotService::new(100);
        ss.apply_update(&make_update("p1", "ray", "A", "B", 1000, 5000));
        assert!(!ss.preblock_stale("p1", WIN));
        ss.mark_preblock_touched(["p1".to_string()].into_iter());
        assert!(ss.preblock_stale("p1", WIN));
    }

    #[test]
    fn preblock_stale_respects_window() {
        let mut ss = SnapshotService::new(100);
        ss.apply_update(&make_update("p1", "ray", "A", "B", 1000, 5000));
        ss.mark_preblock_touched(["p1".to_string()].into_iter());
        // A zero window means "disabled": even a just-landed touch is
        // outside it, so nothing is reported stale.
        assert!(!ss.preblock_stale("p1", std::time::Duration::ZERO));
    }

    #[test]
    fn preblock_confirmed_refresh_clears_stale() {
        let mut ss = SnapshotService::new(100);
        ss.apply_update(&make_update("p1", "ray", "A", "B", 1000, 5000));
        ss.mark_preblock_touched(["p1".to_string()].into_iter());
        // Geyser catches up: the confirmed write post-dates the touch,
        // so the reserves are already the post-swap truth.
        std::thread::sleep(std::time::Duration::from_millis(30));
        ss.apply_update(&make_update("p1", "ray", "A", "B", 2000, 9000));
        assert!(!ss.preblock_stale("p1", WIN));
    }

    #[test]
    fn preblock_vault_touch_marks_its_pools() {
        let mut ss = SnapshotService::new(100);
        ss.apply_vault_account("vA", &spl_vault_account(1_000_000_000));
        ss.apply_vault_account("vB", &spl_vault_account(10_000_000));
        ss.apply_update(&make_vault_update("p_dlmm", "vA", "vB"));
        assert!(!ss.preblock_stale("p_dlmm", WIN));
        // A tx touching the vault account (not the pool) still moves
        // the pool's reserves — the touch must route through.
        ss.mark_preblock_touched(["vA".to_string()].into_iter());
        assert!(ss.preblock_stale("p_dlmm", WIN));
    }

    #[test]
    fn preblock_untracked_and_unknown_are_noop() {
        let mut ss = SnapshotService::new(100);
        ss.apply_update(&make_update("p1", "ray", "A", "B", 1000, 5000));
        ss.mark_preblock_touched(
            ["random_addr".to_string(), "other".to_string()].into_iter(),
        );
        assert!(!ss.preblock_stale("p1", WIN));
        assert!(!ss.preblock_stale("never_seen", WIN));
        assert_eq!(ss.preblock_touched_len(), 0);
    }

    #[test]
    fn preblock_map_is_bounded() {
        let mut ss = SnapshotService::new(100);
        // Direct inserts past the cap must trigger pruning instead of
        // unbounded growth — entries are Instant-stamped and expire.
        for i in 0..(SnapshotService::PREBLOCK_TOUCH_CAP + 10) {
            ss.preblock_touched
                .insert(format!("pool_{i}"), std::time::Instant::now());
        }
        ss.mark_preblock_touched(["x".to_string()].into_iter());
        assert!(ss.preblock_touched_len() <= SnapshotService::PREBLOCK_TOUCH_CAP);
    }

    // ── Incremental watch-set feed (pre-block filter) ──────────
    // The watch consumer's account filter must grow with tracked
    // addresses WITHOUT a full clear+rebuild every pool-count change —
    // at ~8k entries each rebuild also leaves an empty-watch window
    // where in-flight touches are missed. The dirty queue announces
    // each newly tracked address exactly once.

    #[test]
    fn watch_dirty_enqueues_new_pool_address() {
        let mut ss = SnapshotService::new(100);
        ss.apply_update(&make_update("p1", "ray", "A", "B", 1000, 5000));
        let dirty = ss.drain_watch_dirty_addrs();
        assert_eq!(dirty, vec!["p1".to_string()]);
        // Announce-once: a reserve update on the same pool is not new.
        ss.apply_update(&make_update("p1", "ray", "A", "B", 2000, 9000));
        assert!(ss.drain_watch_dirty_addrs().is_empty());
    }

    #[test]
    fn watch_dirty_enqueues_vault_addresses() {
        let mut ss = SnapshotService::new(100);
        // A vault-reserved pool announces its vault accounts (the
        // accounts a swap actually writes to) even before materialise.
        ss.apply_update(&make_vault_update("p_dlmm", "vA", "vB"));
        let dirty = ss.drain_watch_dirty_addrs();
        assert!(dirty.contains(&"vA".to_string()));
        assert!(dirty.contains(&"vB".to_string()));
        assert!(ss.drain_watch_dirty_addrs().is_empty());
    }

    #[test]
    fn watch_dirty_materialised_pool_enqueues_pool_addr() {
        let mut ss = SnapshotService::new(100);
        // Live order: pool update first (vaults announced), then vault
        // balances land and the pool materialises.
        ss.apply_update(&make_vault_update("p_dlmm", "vA", "vB"));
        let dirty = ss.drain_watch_dirty_addrs();
        assert!(dirty.contains(&"vA".to_string()));
        assert!(dirty.contains(&"vB".to_string()));
        // First vault balance alone can't materialise (needs both).
        ss.apply_vault_account("vA", &spl_vault_account(1_000_000_000));
        assert!(!ss.drain_watch_dirty_addrs().contains(&"p_dlmm".to_string()));
        // Second balance completes the pair → pool indexes → enqueued.
        ss.apply_vault_account("vB", &spl_vault_account(10_000_000));
        assert!(ss.drain_watch_dirty_addrs().contains(&"p_dlmm".to_string()));
        assert!(ss.drain_watch_dirty_addrs().is_empty());
    }

    fn tmp_store(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("decstore-{}-{}", std::process::id(), tag));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("decimals_store.tsv")
    }

    #[test]
    fn decimals_store_roundtrip_survives_restart() {
        let path = tmp_store("rt");
        let mut ss = SnapshotService::new(100);
        ss.attach_decimals_store(&path);
        ss.set_decimals("MINT_A", 6);
        ss.set_decimals("MINT_B", 9);
        ss.flush_decimals_store();
        // Fresh instance = process restart: resolved mints must not re-enter
        // the RPC pending queue.
        let mut ss2 = SnapshotService::new(100);
        ss2.attach_decimals_store(&path);
        ss2.apply_update(&make_update("p1", "ray", "MINT_A", "MINT_C", 1000, 5000));
        let pending = ss2.take_pending_decimals();
        assert!(!pending.contains(&"MINT_A".to_string()));
        assert!(pending.contains(&"MINT_C".to_string()));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn decimals_store_missing_or_corrupt_is_tolerated() {
        let path = tmp_store("corrupt");
        let mut ss = SnapshotService::new(100);
        ss.attach_decimals_store(&path); // absent → fine
        ss.apply_update(&make_update("p0", "ray", "X1", "X2", 1, 1));
        assert_eq!(ss.take_pending_decimals().len(), 2);
        // Corrupt lines skipped, valid lines kept.
        std::fs::write(&path, "R GOOD 6\ngarbage line\nR BAD x\n").unwrap();
        let mut ss2 = SnapshotService::new(100);
        ss2.attach_decimals_store(&path);
        ss2.apply_update(&make_update("p2", "ray", "GOOD", "OTHER", 1, 1));
        let pending = ss2.take_pending_decimals();
        assert!(!pending.contains(&"GOOD".to_string()));
        assert!(pending.contains(&"OTHER".to_string()));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn decimals_store_flush_is_dirty_gated_and_atomic() {
        let path = tmp_store("dirty");
        let mut ss = SnapshotService::new(100);
        ss.attach_decimals_store(&path);
        ss.flush_decimals_store();
        assert!(!path.exists()); // nothing resolved → nothing written
        ss.set_decimals("M", 7);
        ss.flush_decimals_store();
        assert!(path.exists());
        assert!(std::fs::read_to_string(&path).unwrap().contains("R M 7"));
        assert!(!path.with_extension("tmp").exists()); // tmp renamed away
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    // ── [V4-FIX] Raydium V4: reserves = vault − need_take_pnl ────────

    fn make_v4_update(deduct: (u64, u64)) -> PoolUpdate {
        let mut u = make_vault_update("p_v4", "v4Coin", "v4Pc");
        u.dex = "raydium_v4".into();
        u.pool_type = 0;
        u.fee_rate = 0.0025;
        u.vault_deduct = deduct;
        u
    }

    #[test]
    fn v4_pool_subscribes_vaults_and_prices_vault_minus_pnl() {
        let mut ss = SnapshotService::new(100);
        // need_take_pnl: 0.5 SOL, 2 USDC
        ss.apply_update(&make_v4_update((500_000_000, 2_000_000)));
        // Every V4 pool's vaults are handed to the subscription layer.
        let mut subs = ss.drain_new_vault_addrs();
        subs.sort();
        assert_eq!(subs, vec!["v4Coin".to_string(), "v4Pc".to_string()]);
        assert!(pool_reserves(&ss, "p_v4").is_none());

        ss.apply_vault_account("v4Coin", &spl_vault_account(3_000_000_000));
        ss.apply_vault_account("v4Pc", &spl_vault_account(302_000_000));
        let (ra, rb) = pool_reserves(&ss, "p_v4").unwrap();
        assert!((ra - 2.5).abs() < 1e-9, "ra={ra}"); // 3.0 − 0.5
        assert!((rb - 300.0).abs() < 1e-9, "rb={rb}"); // 302 − 2

        // Live vault update reprices with the deduction still applied.
        ss.apply_vault_account("v4Coin", &spl_vault_account(4_500_000_000));
        let (ra, _) = pool_reserves(&ss, "p_v4").unwrap();
        assert!((ra - 4.0).abs() < 1e-9, "ra={ra}");

        // A fresh pool-account update with a new deduction reprices
        // immediately from the cached vault balances.
        ss.apply_update(&make_v4_update((0, 0)));
        let (ra, rb) = pool_reserves(&ss, "p_v4").unwrap();
        assert!((ra - 4.5).abs() < 1e-9 && (rb - 302.0).abs() < 1e-9);
    }

    #[test]
    fn v4_deduction_exceeding_vault_stays_pending_without_recursion() {
        let mut ss = SnapshotService::new(100);
        ss.apply_vault_account("v4Coin", &spl_vault_account(1_000));
        ss.apply_vault_account("v4Pc", &spl_vault_account(1_000));
        ss.apply_update(&make_v4_update((5_000, 0))); // saturates to 0
        assert!(pool_reserves(&ss, "p_v4").is_none());
        // Vault refills → materialises.
        ss.apply_vault_account("v4Coin", &spl_vault_account(1_000_000_000_000));
        assert!(pool_reserves(&ss, "p_v4").is_some());
    }

    #[test]
    fn c1_scoping_skips_pumpswap_and_sub_floor_pools_and_tracks_slot() {
        let mut ss = SnapshotService::new(100);
        ss.set_sol_price(150.0);
        ss.set_decimals_min_liquidity_usd(1_000.0);

        // 1. PumpSwap pool with huge SOL reserve still skips RPC decimals queue (valuation-only).
        let mut u_pump = make_update("p_pump", "pumpswap", arb_config::SOL_MINT, "PUMP_MINT", 50_000_000_000, 1_000_000);
        u_pump.slot = 420;
        ss.apply_update(&u_pump);
        assert!(ss.take_pending_decimals().is_empty());
        assert_eq!(ss.pool_last_updated_slot("p_pump"), Some(420));

        // 2. Routable V4 pool with tiny 0.1 SOL ($30 < $1,000 floor) skips RPC decimals queue.
        let mut u_dust = make_update("p_dust", "raydium_v4", arb_config::SOL_MINT, "DUST_MINT", 100_000_000, 1_000_000);
        u_dust.slot = 421;
        ss.apply_update(&u_dust);
        assert!(ss.take_pending_decimals().is_empty());

        // 3. Routable V4 pool with 10 SOL ($3,000 >= $1,000 floor) queues unknown counter-mint!
        let mut u_good = make_update("p_good", "raydium_v4", arb_config::SOL_MINT, "GOOD_MINT", 10_000_000_000, 1_000_000);
        u_good.slot = 425;
        ss.apply_update(&u_good);
        assert_eq!(ss.take_pending_decimals(), vec!["GOOD_MINT".to_string()]);
        assert_eq!(ss.pool_last_updated_slot("p_good"), Some(425));
    }

    #[test]
    fn decimals_store_atomic_overwrite_succeeds_repeatedly_on_windows() {
        let path = tmp_store("win_overwrite");
        let mut ss = SnapshotService::new(100);
        ss.attach_decimals_store(&path);
        ss.set_decimals("M1", 6);
        ss.flush_decimals_store();
        assert!(std::fs::read_to_string(&path).unwrap().contains("R M1 6"));
        // Second flush overwrites existing file on Windows (`SYN-M05` regression).
        ss.set_decimals("M2", 9);
        ss.flush_decimals_store();
        let contents = std::fs::read_to_string(&path).unwrap();
        assert!(contents.contains("R M1 6") && contents.contains("R M2 9"));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn degree_one_memecoins_cannot_saturate_max_tokens() {
        // max_tokens = 4 (slots: 0=SOL, 1=USDC, plus 2 dynamic slots).
        let mut ss = SnapshotService::new(4);
        ss.set_require_min_degree_two(true);

        // Flood 10 distinct degree-1 memecoins (only 1 pool each vs SOL).
        for i in 0..10 {
            let u = make_update(
                &format!("p_leaf_{i}"),
                "raydium_v4",
                arb_config::SOL_MINT,
                &format!("MEME_{i}"),
                1_000_000,
                1_000_000,
            );
            ss.apply_update(&u);
        }
        assert_eq!(ss.token_count(), 2, "degree-1 leaves must never enter tokens");

        // Second distinct pool for MEME_GOOD promotes it immediately.
        let u1 = make_update(
            "p_good_1",
            "raydium_v4",
            arb_config::SOL_MINT,
            "MEME_GOOD",
            1_000_000,
            1_000_000,
        );
        ss.apply_update(&u1);
        assert_eq!(ss.token_count(), 2);
        let u2 = make_update(
            "p_good_2",
            "orca_whirlpool",
            arb_config::USDC_MINT,
            "MEME_GOOD",
            1_000_000,
            1_000_000,
        );
        ss.apply_update(&u2);
        assert_eq!(ss.token_count(), 3);

        // Atomic headroom check: 1 slot left (`tokens=3/4`), pair needing 2 new dynamic slots is rejected cleanly.
        for pair in [("p_x1", "DYN_A", "DYN_C"), ("p_y1", "DYN_B", "DYN_D")] {
            ss.apply_update(&make_update(
                pair.0,
                "raydium_v4",
                pair.1,
                pair.2,
                1_000_000,
                1_000_000,
            ));
        }
        // Give both DYN_A and DYN_B degree >= 2 via separate pairs not admitting them until paired.
        ss.apply_update(&make_update(
            "p_ab_1",
            "raydium_v4",
            "DYN_A",
            "DYN_B",
            1_000_000,
            1_000_000,
        ));
        // Both DYN_A and DYN_B now seen in 2 pools each, needing 2 slots while only 1 remains -> rejected atomically (zero orphans).
        assert_eq!(ss.token_count(), 3);
    }

}
