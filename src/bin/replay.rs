//! arb-replay — offline historical tape driver.
//!
//! Feeds a Substreams `filtered_accounts` JSONL tape (one JSON object per
//! block: `{"@block":N,"@data":{"accounts":[{"address","owner","data","deleted"?}]}}`)
//! through the SAME pipeline as the live hot loop: `parse_account` /
//! tick-array envelope → `SnapshotService` → `build_log_matrix_from_pools`
//! → simple-cycle DFS oracle → `candidates_to_solver_inputs` → MILP →
//! synthetic-expansion + pre-block freshness gate. Output: metrics JSONL.
//!
//! Virtual clock (no wall-clock dependence, replay is time-compressed):
//!   block X occupies [X*400, X*400+400) virtual ms
//!   shred-equivalent touch at +200 ms, Geyser-equivalent confirm at +500 ms,
//!   evaluation at +300 ms — i.e. an eval sees confirmed state through the
//!   previous block and in-flight touches of the current block, matching
//!   the live pipeline (Geyser ≈ half-slot lag, shreds ahead).
//!
//! The freshness gate is re-implemented driver-side on the virtual clock
//! (same semantics as SnapshotService::preblock_stale: touched within
//! window AND confirmed_at <= touched_at → stale, fail-closed on equal).
//! Instant-based internals of the snapshot are NOT used for gating.

use anyhow::{Context, Result};
use arb_config::AppConfig;
use arb_dex_parsers::{parse_account, PoolType};
use arb_graph::pipeline;
use arb_graph::snapshot::SnapshotService;
use arb_network::PoolUpdate;
use flate2::read::GzDecoder;
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

const SLOT_MS: u64 = arb_config::DEFAULT_SLOT_DURATION_MS;
const TOUCH_MS: u64 = 200;
const EVAL_MS: u64 = 300;
const CONFIRM_MS: u64 = 500;
/// [`SYN-H10`] Default Unix epoch anchor (seconds) for historical Substreams
/// tapes (`2025-11 / 2026` epoch baseline), replacing the broken virtual-ms
/// `block * 400 + 500` (~year 7877) value that erased 100% of Meteora DLMM
/// dynamic surge fees.
const DEFAULT_ANCHOR_UNIX_TS: i64 = 1_762_000_000;
const SPL_TOKEN_PROGRAM: &str = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA";
const SPL_TOKEN_2022: &str = "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb";

#[derive(Deserialize)]
struct TapeAcct {
    address: String,
    owner: String,
    #[serde(default)]
    data: String,
    #[serde(default)]
    deleted: bool,
}
#[derive(Deserialize)]
struct TapeData {
    accounts: Vec<TapeAcct>,
}
#[derive(Deserialize)]
struct TapeLine {
    #[serde(rename = "@block")]
    block: u64,
    #[serde(rename = "@data")]
    data: TapeData,
}

#[derive(Default)]
struct Stats {
    blocks: u64,
    evals: u64,
    pool_updates: u64,
    vault_updates: u64,
    tick_updates: u64,
    parse_drops: u64,
    candidates: u64,
    solver_inputs: u64,
    selected: u64,
    gated_stale: u64,
    gated_synth: u64,
    executed_model: u64,
    pnl_sum: f64,
    // [B1+B2] Resized + gated + runner-up walk (parallel to the legacy
    // `executed_model` / `pnl_sum`, which keep the MILP's q = min(depth,
    // budget) and run NO slippage gate — kept for comparability).
    resize_attempts: u64,
    resize_unsizable: u64,
    resize_unprofitable: u64,
    resize_gate_rejects: u64,
    resize_accepted: u64,
    resize_accepted_runner_up: u64,
    resize_rescued: u64,
    resize_pnl_sum: f64,
    dedup_unmutated_skips: u64,
    scan_ms_sum: f64,
    scan_ms_max: f64,
    exact_attempts: u64,
    exact_unsizable: u64,
    exact_unprofitable: u64,
    exact_gate_rejects: u64,
    exact_accepted: u64,
    exact_rescued: u64,
    exact_pnl_sum: f64,
    exact_slot_mismatches: u64,
    exact_dedup_unmutated_skips: u64,
    /// [`SYN-H11`] Consecutive eval-slot persistence histogram buckets:
    /// `[len_1, len_2, len_3_4, len_5_9, len_10_plus]`.
    persistence_buckets: [u64; 5],
}

#[derive(Clone, Copy)]
struct EvalModelOpts {
    first_slot: u64,
    anchor_unix_ts: i64,
    survival_discount: f64,
    landing_rate: f64,
    revert_cost_lamports: u64,
    mutation_dedup: bool,
}

impl EvalModelOpts {
    /// [`SYN-H10`] Unix timestamp at `block` (`anchor + (block - first_block) * 400 / 1000`).
    #[inline]
    fn unix_ts_at_block(&self, block: u64) -> i64 {
        self.anchor_unix_ts
            + ((block.saturating_sub(self.first_slot) * SLOT_MS) / 1000) as i64
    }

    /// [`SYN-H12`] Contest / landing / revert-cost expectation discount:
    /// `E[PnL] = p_land * (p_survive * raw_pnl - (1 - p_survive) * revert_cost_sol)`.
    /// With default `(1.0, 1.0, 0)`, equals `raw_pnl` bit-for-bit.
    #[inline]
    fn expected_pnl(&self, raw_pnl_sol: f64) -> f64 {
        let p_land = self.landing_rate.clamp(0.0, 1.0);
        let p_surv = self.survival_discount.clamp(0.0, 1.0);
        let rev_sol = self.revert_cost_lamports as f64 / 1_000_000_000.0;
        p_land * (p_surv * raw_pnl_sol - (1.0 - p_surv) * rev_sol)
    }
}

fn record_persistence_streak(buckets: &mut [u64; 5], streak: u64) {
    match streak {
        0 => {}
        1 => buckets[0] += 1,
        2 => buckets[1] += 1,
        3..=4 => buckets[2] += 1,
        5..=9 => buckets[3] += 1,
        _ => buckets[4] += 1,
    }
}

fn parse_args() -> Result<HashMap<String, String>> {
    let mut m = HashMap::new();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if let Some(k) = a.strip_prefix("--") {
            // [issue #1] Support boolean flags: `--exact` (no value) is
            // equivalent to `--exact true`. The next token is treated as
            // the value ONLY when it does not itself start with `--`.
            if i + 1 < args.len() && !args[i + 1].starts_with("--") {
                m.insert(k.to_string(), args[i + 1].clone());
                i += 2;
            } else {
                m.insert(k.to_string(), "true".to_string());
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    Ok(m)
}

fn open_tape(path: &str) -> Result<Box<dyn BufRead>> {
    let f = std::fs::File::open(path).with_context(|| format!("open {}", path))?;
    if path.ends_with(".gz") {
        Ok(Box::new(BufReader::with_capacity(
            1 << 22,
            GzDecoder::new(f),
        )))
    } else {
        Ok(Box::new(BufReader::with_capacity(1 << 22, f)))
    }
}

/// JSON params overlay on AppConfig + driver params.
fn overlay(cfg: &mut AppConfig, p: &serde_json::Value) {
    let f = |v: &serde_json::Value, k: &str| v.get(k).and_then(|x| x.as_f64());
    if let Some(v) = f(p, "l_min") {
        cfg.brain.l_min = v as usize;
    }
    if let Some(v) = f(p, "l_max") {
        cfg.brain.l_max = v as usize;
    } else if let Some(span) = f(p, "l_span") {
        // Optuna parameterizes `l_max = l_min + l_span` (WINNER_params.json).
        cfg.brain.l_max = cfg.brain.l_min.saturating_add(span.max(0.0).round() as usize);
    }
    if let Some(v) = f(p, "top_k_for_solver") {
        cfg.brain.top_k_for_solver = v as usize;
    }
    if let Some(v) = f(p, "budget_sol") {
        cfg.brain.budget_sol = v;
    }
    if let Some(v) = f(p, "max_simultaneous_cycles") {
        cfg.brain.max_simultaneous_cycles = v as usize;
    }
    if let Some(v) = f(p, "reference_trade_sol") {
        cfg.brain.reference_trade_sol = v;
    }
    if let Some(v) = f(p, "mlofi_k") {
        cfg.brain.mlofi_k = v;
    }
    if let Some(v) = f(p, "min_profit_threshold_pct") {
        cfg.brain.min_profit_threshold_pct = v;
    }
    if let Some(v) = f(p, "stale_pool_ttl_ms") {
        cfg.execution.stale_pool_ttl_ms = v as u64;
    }
    if let Some(v) = f(p, "preblock_skip_window_ms") {
        cfg.execution.preblock_skip_window_ms = v as u64;
    }
    if let Some(v) = f(p, "latency_budget_ms") {
        cfg.solver.latency_budget_ms = v;
    }
    if let Some(v) = f(p, "min_profit_threshold_solver") {
        cfg.solver.min_profit_threshold_solver = v;
    }
    if let Some(v) = f(p, "mip_time_limit") {
        cfg.solver.mip_time_limit = v;
    }
    if let Some(v) = f(p, "mip_rel_gap") {
        cfg.solver.mip_rel_gap = v;
    }
    if let Some(v) = f(p, "max_candidates") {
        cfg.brain.max_candidates = v as usize;
    }
    if let Some(v) = f(p, "synth_penalty_bps") {
        cfg.brain.synth_penalty_bps = v;
    }
    if let Some(v) = f(p, "max_slippage_bps") {
        cfg.execution.max_slippage_bps = v as u16;
    }
    if let Some(v) = f(p, "hot_window_ms") {
        cfg.execution.hot_window_ms = v as u64;
    }
    if let Some(v) = f(p, "hot_pool_cap") {
        cfg.execution.hot_pool_cap = v as usize;
    }
    if let Some(v) = f(p, "full_scan_every") {
        cfg.execution.full_scan_every = v as u64;
    }
    if let Some(v) = f(p, "exact_max_slot_lag") {
        cfg.execution.exact_max_slot_lag = v as u64;
    }
    if let Some(v) = f(p, "exact_array_radius") {
        cfg.execution.exact_array_radius = v as i32;
    }
    if let Some(v) = f(p, "min_pool_liquidity_usd") {
        cfg.scanner.min_pool_liquidity_usd = v;
    }
    if let Some(v) = f(p, "sol_usd_price") {
        cfg.scanner.sol_usd_price = v;
    }
    if let Some(v) = f(p, "tip_profit_share_pct") {
        cfg.fees.tip_profit_share_pct = v;
    }
}

fn pool_update_from_parsed(
    parsed: arb_dex_parsers::ParsedPool,
    owner: &str,
    slot: u64,
    vms: u64,
) -> PoolUpdate {
    let pool_type_u8 = match parsed.pool_type {
        PoolType::ConstantProduct => 0u8,
        PoolType::ConcentratedLiq => 1u8,
        PoolType::BinLiquidity => 2u8,
    };
    PoolUpdate {
        pool_address: parsed.pool_address,
        dex: parsed.dex_name.to_string(),
        token_a_mint: parsed.token_a_mint,
        token_b_mint: parsed.token_b_mint,
        reserve_a: parsed.reserve_a,
        reserve_b: parsed.reserve_b,
        fee_rate: parsed.fee_ppm as f64 / 1e6,
        slot,
        timestamp_ms: vms as i64,
        sqrt_price_x64: parsed.sqrt_price_x64,
        liquidity: parsed.liquidity,
        pool_type: pool_type_u8,
        pool_program: owner.to_string(),
        vault_a: parsed.vault_a,
        vault_b: parsed.vault_b,
        clmm_tick_data: parsed.clmm_tick_data,
        active_id: parsed.active_id,
        bin_step: parsed.bin_step,
        vault_deduct: parsed.vault_deduct,
        amm_config: parsed.amm_config.clone(),
        amm_config_fee_ppm: None,
    }
}

fn tick_envelope(
    pool: String,
    start: i32,
    ticks: Vec<(i32, i128)>,
    owner: &str,
    slot: u64,
    vms: u64,
) -> PoolUpdate {
    PoolUpdate {
        pool_address: pool,
        amm_config: None,
        amm_config_fee_ppm: None,
        dex: "tick-array".to_string(),
        token_a_mint: String::new(),
        token_b_mint: String::new(),
        reserve_a: 0,
        reserve_b: 0,
        fee_rate: 0.0,
        slot,
        timestamp_ms: vms as i64,
        sqrt_price_x64: None,
        liquidity: None,
        pool_type: 0,
        pool_program: owner.to_string(),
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
    }
}

struct DriveState {
    svc: SnapshotService,
    touched_ms: HashMap<String, u64>,
    confirmed_ms: HashMap<String, u64>,
    last_price_ms: HashMap<String, u64>,
    vault_pools: HashMap<String, Vec<String>>,
    /// [issue #4] parent Whirlpool → tick_spacing, resolved from pool
    /// accounts on the tape so Orca tick indices are real
    /// (`start + i*spacing`), not slot positions.
    orca_tick_spacing: HashMap<String, i32>,
    /// [`SYN-H12`] Latest block at which a pool (or its vaults / tick arrays)
    /// mutated on the tape.
    last_pool_mutation_block: HashMap<String, u64>,
    /// [`SYN-H12`] Cross-block deduplication: maps canonical directed cycle
    /// `legs_pools` to the `max(last_pool_mutation_block)` epoch at which the
    /// cycle was already accepted, preventing re-execution of resting pools.
    resize_executed_epoch: HashMap<Vec<String>, u64>,
    exact_executed_epoch: HashMap<Vec<String>, u64>,
    /// [`SYN-H11`] Active consecutive-eval streak counts keyed by canonical
    /// cycle signature for `slot_persistence_histogram`.
    active_streaks: HashMap<Vec<String>, u64>,
    stats: Stats,
    exact_store: Option<Arc<RwLock<arb_quote_exact::store::AccountStore>>>,
}

impl DriveState {
    /// Apply one block's confirmed changes at virtual time `block*400+500`
    /// (Geyser-equivalent). Touches for this block were already marked by
    /// `mark_touches` at +200.
    fn apply_block(&mut self, block: u64, accts: &mut Vec<TapeAcct>) {
        let confirm_t = block * SLOT_MS + CONFIRM_MS;
        // [issue #1] Pre-extract the exact_store handle so we don't
        // borrow `self` mutably while upserting into it inside the loop.
        let exact_store = self.exact_store.clone();
        for a in accts.drain(..) {
            if a.deleted {
                continue;
            }
            let raw = match bs58::decode(&a.data).into_vec() {
                Ok(v) => v,
                Err(_) => {
                    self.stats.parse_drops += 1;
                    continue;
                }
            };
            // [issue #1] Feed every parsed account (DEX program account,
            // tick array, vault) into the bit-exact store. The store's
            // `upsert` is keyed by Pubkey and newest-slot-wins, so the
            // tape's per-block snapshot builds the same state the live
            // Geyser feed would have produced at that slot.
            if let Some(store) = exact_store.as_ref() {
                if let Ok(mut st) = store.write() {
                    if let Some(pk) = arb_quote_exact::pda::from_b58(&a.address) {
                        st.track(pk);
                        st.upsert(pk, block, &raw);
                    }
                }
            }
            if a.owner == SPL_TOKEN_PROGRAM || a.owner == SPL_TOKEN_2022 {
                if raw.len() >= 165 && self.svc.apply_vault_account(&a.address, &raw) {
                    self.stats.vault_updates += 1;
                    if let Some(ps) = self.vault_pools.get(&a.address) {
                        for p in ps.clone() {
                            self.confirmed_ms.insert(p.clone(), confirm_t);
                            self.last_price_ms.insert(p.clone(), confirm_t);
                            self.last_pool_mutation_block.insert(p, block);
                        }
                    }
                }
                continue;
            }
            if a.owner == arb_dex_parsers::ORCA_WHIRLPOOL_PROGRAM {
                if let Some(ts) =
                    arb_dex_parsers::tick_array::whirlpool_tick_spacing(&raw)
                {
                    self.orca_tick_spacing.insert(a.address.clone(), ts);
                }
            }
            let tick_spacing = if a.owner == arb_dex_parsers::ORCA_WHIRLPOOL_PROGRAM {
                arb_dex_parsers::tick_array::orca_tick_array_pool(&raw)
                    .and_then(|p| self.orca_tick_spacing.get(&p).copied())
            } else {
                None
            };
            if let Some((pool, start, ticks)) =
                arb_dex_parsers::tick_array::try_parse_tick_array(&a.owner, &raw, tick_spacing)
            {
                self.last_pool_mutation_block.insert(pool.clone(), block);
                let u = tick_envelope(pool, start, ticks, &a.owner, block, confirm_t);
                self.svc.apply_update(&u);
                self.stats.tick_updates += 1;
                continue;
            }
            if let Some(ppm) = arb_dex_parsers::parse_amm_config_fee_ppm(&a.owner, &raw) {
                self.svc.apply_amm_config_fee(&a.address, ppm);
                continue;
            }
            if let Some(parsed) = parse_account(&a.owner, &a.address, &raw, block) {
                if let Some(v) = &parsed.vault_a {
                    self.vault_pools
                        .entry(v.clone())
                        .or_default()
                        .push(parsed.pool_address.clone());
                }
                if let Some(v) = &parsed.vault_b {
                    self.vault_pools
                        .entry(v.clone())
                        .or_default()
                        .push(parsed.pool_address.clone());
                }
                let pool_addr = parsed.pool_address.clone();
                let u = pool_update_from_parsed(parsed, &a.owner, block, confirm_t);
                self.svc.apply_update(&u);
                self.stats.pool_updates += 1;
                self.confirmed_ms.insert(pool_addr.clone(), confirm_t);
                self.last_price_ms.insert(pool_addr.clone(), confirm_t);
                self.last_pool_mutation_block.insert(pool_addr, block);
            } else {
                self.stats.parse_drops += 1;
            }
        }
        // [`SYN-F04`] Advance watchset watermark so static `AmmConfig` and quiet
        // tick/bin arrays on the tape remain verified at `block` without `SlotMismatch`.
        if let Some(store) = exact_store.as_ref() {
            if let Ok(mut st) = store.write() {
                st.advance_watermark(block);
            }
        }
        self.stats.blocks += 1;
    }

    /// Shred-equivalent touches for a block: pool addresses + every pool
    /// whose tracked vault changed (a vault tx is what mutates reserves).
    fn mark_touches(&mut self, block: u64, accts: &[TapeAcct]) {
        let touch_t = block * SLOT_MS + TOUCH_MS;
        for a in accts {
            if a.deleted {
                continue;
            }
            self.touched_ms.insert(a.address.clone(), touch_t);
            if let Some(ps) = self.vault_pools.get(&a.address) {
                for p in ps.clone() {
                    self.touched_ms.insert(p, touch_t);
                }
            }
        }
    }
}

/// Staleness check identical to `SnapshotService::preblock_stale` but on
/// the virtual slot clock: touched within `window` AND no confirm strictly
/// after the touch → stale. Fail-closed on equality (t >= c → stale).
fn stale(
    pool: &str,
    t_eval: u64,
    window_ms: u64,
    touched: &HashMap<String, u64>,
    confirmed: &HashMap<String, u64>,
) -> bool {
    if window_ms == 0 {
        return false;
    }
    let Some(&t) = touched.get(pool) else { return false };
    if t_eval.saturating_sub(t) > window_ms {
        return false;
    }
    match confirmed.get(pool) {
        Some(&c) => t >= c,
        None => true,
    }
}

#[derive(Deserialize)]
struct AmmConfigSeedEntry {
    owner: String,
    data_b64: String,
}

/// Preload static Raydium CLMM/CPMM `AmmConfig` accounts so delta-only
/// Substreams tapes can quote CPMM & CLMM pools with `--exact` without
/// failing `SlotMismatch` on unmutated config PDAs.
fn preload_amm_configs(ds: &mut DriveState, path: &std::path::Path) -> Result<usize> {
    use base64::Engine;
    let raw_json = std::fs::read_to_string(path)
        .with_context(|| format!("read amm_configs {}", path.display()))?;
    let map: HashMap<String, AmmConfigSeedEntry> = serde_json::from_str(&raw_json)
        .with_context(|| format!("parse amm_configs {}", path.display()))?;
    let mut loaded = 0usize;
    for (addr, entry) in map {
        let raw = base64::engine::general_purpose::STANDARD
            .decode(&entry.data_b64)
            .with_context(|| format!("decode amm_config base64 {}", addr))?;
        if let Some(ppm) = arb_dex_parsers::parse_amm_config_fee_ppm(&entry.owner, &raw) {
            ds.svc.apply_amm_config_fee(&addr, ppm);
        }
        if let Some(store) = ds.exact_store.as_ref() {
            if let Some(pk) = arb_quote_exact::pda::from_b58(&addr) {
                if let Ok(mut st) = store.write() {
                    st.track(pk);
                    st.upsert(pk, 0, &raw);
                }
            }
        }
        loaded += 1;
    }
    Ok(loaded)
}

fn cfg_genesis(path: &str) -> Result<u64> {
    let mut r = open_tape(path)?;
    let mut buf = String::new();
    r.read_line(&mut buf)?;
    let tl: serde_json::Value = serde_json::from_str(&buf)?;
    Ok(tl["@block"].as_u64().unwrap_or(0))
}

fn main() -> Result<()> {
    let args = parse_args()?;
    let tape_path = args.get("tape").context("--tape required")?.clone();
    let config_path = args.get("config").context("--config required")?.clone();
    let out_path = args.get("out").context("--out required")?.clone();
    let warmup_slots: u64 = arg_u64(&args, "warmup_slots", 0)?;
    let eval_start_arg: u64 = arg_u64(&args, "eval_start", 0)?;
    let eval_end_arg: u64 = arg_u64(&args, "eval_end", u64::MAX)?;
    let eval_every: u64 = arg_u64(&args, "eval_every", 1)?.max(1);
    let oracle_budget_full: u64 = arg_u64(&args, "oracle_budget_full", 20_000_000)?;
    let oracle_budget_scoped: u64 = arg_u64(&args, "oracle_budget_scoped", 4_000_000)?;

    let mut cfg = AppConfig::load(std::path::Path::new(&config_path))?;
    if let Some(pp) = args.get("params") {
        let p: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(pp)?)?;
        overlay(&mut cfg, &p);
    }
    // [W4 FIX] Respect TOML / `--params` hot-window settings unless explicitly
    // overridden on the CLI, and clamp `full_scan_every` to >= 1 (avoids `% 0`).
    let hot_window_ms: u64 = arg_u64(&args, "hot_window_ms", cfg.execution.hot_window_ms)?;
    let hot_pool_cap: usize =
        arg_u64(&args, "hot_pool_cap", cfg.execution.hot_pool_cap as u64)? as usize;
    let full_scan_every: u64 =
        arg_u64(&args, "full_scan_every", cfg.execution.full_scan_every)?.max(1);

    let first_slot = cfg_genesis(&tape_path)?;
    let anchor_unix_ts: i64 = arg_i64_any(&args, &["anchor-unix-ts", "anchor_unix_ts"], DEFAULT_ANCHOR_UNIX_TS)?;
    let survival_discount: f64 = arg_f64_any(&args, &["survival-discount", "survival_discount"], 1.0)?;
    let landing_rate: f64 = arg_f64_any(&args, &["landing-rate", "landing_rate"], 1.0)?;
    let revert_cost_lamports: u64 =
        arg_u64_any(&args, &["revert-cost-lamports", "revert_cost_lamports"], 0)?;
    let mutation_dedup =
        !args.contains_key("no-mutation-dedup") && !args.contains_key("no_mutation_dedup");
    let model_opts = EvalModelOpts {
        first_slot,
        anchor_unix_ts,
        survival_discount,
        landing_rate,
        revert_cost_lamports,
        mutation_dedup,
    };

    let eval_start = if eval_start_arg > 0 {
        eval_start_arg
    } else {
        first_slot + warmup_slots
    };
    let eval_end = eval_end_arg;
    // Overwrite exact_max_slot_lag if passed explicitly on CLI (useful for sparse delta tapes).
    if let Some(lag) = args
        .get("exact-max-slot-lag")
        .or_else(|| args.get("exact_max_slot_lag"))
    {
        cfg.execution.exact_max_slot_lag = lag
            .parse()
            .with_context(|| format!("--exact-max-slot-lag parse '{}'", lag))?;
    }
    let exact_enabled = args.contains_key("exact");
    let exact_store: Option<Arc<RwLock<arb_quote_exact::store::AccountStore>>> = if exact_enabled {
        Some(Arc::new(RwLock::new(
            arb_quote_exact::store::AccountStore::with_max_slot_lag(cfg.execution.exact_max_slot_lag),
        )))
    } else {
        None
    };
    if exact_enabled {
        eprintln!(
            "[replay] --exact enabled: bit-exact store active (max_slot_lag = {}, max_tx_arrays = {})",
            cfg.execution.exact_max_slot_lag,
            arb_quote_exact::MAX_TX_ARRAYS
        );
    }
    let mut ds = DriveState {
        svc: SnapshotService::new(cfg.scanner.max_tokens),
        touched_ms: HashMap::new(),
        confirmed_ms: HashMap::new(),
        last_price_ms: HashMap::new(),
        vault_pools: HashMap::new(),
        orca_tick_spacing: HashMap::new(),
        last_pool_mutation_block: HashMap::new(),
        resize_executed_epoch: HashMap::new(),
        exact_executed_epoch: HashMap::new(),
        active_streaks: HashMap::new(),
        stats: Stats::default(),
        exact_store,
    };
    ds.svc.set_sol_price(cfg.scanner.sol_usd_price);

    // Decimals preload (decimals.json = {mint: dec})
    if let Some(dp) = args.get("decimals") {
        let m: HashMap<String, u8> = serde_json::from_str(&std::fs::read_to_string(dp)?)?;
        for (mint, dec) in &m {
            ds.svc.set_decimals(mint, *dec);
        }
        eprintln!("[replay] decimals preloaded: {}", m.len());
    }

    // AmmConfig preload (--amm-configs <path>, or auto <decimals_dir>/amm_configs.json)
    if !args.contains_key("no-amm-configs") && !args.contains_key("no_amm_configs") {
        let explicit = args
            .get("amm-configs")
            .or_else(|| args.get("amm_configs"))
            .map(std::path::PathBuf::from);
        let auto_path = explicit.or_else(|| {
            args.get("decimals").and_then(|dp| {
                let candidate = std::path::Path::new(dp).parent()?.join("amm_configs.json");
                candidate.exists().then_some(candidate)
            })
        });
        if let Some(ap) = auto_path {
            let n = preload_amm_configs(&mut ds, &ap)?;
            eprintln!("[replay] amm_configs preloaded: {} ({})", n, ap.display());
        }
    }

    let out = std::fs::File::create(&out_path)?;
    let mut w = BufWriter::new(out);

    eprintln!(
        "[replay] first_slot={} warmup={} eval_every={}",
        first_slot, warmup_slots, eval_every
    );

    let reader = open_tape(&tape_path)?;
    let mut pending: Vec<TapeAcct> = Vec::new();
    let mut cur_block: Option<u64> = None;

    for line in reader.lines() {
        let line = line?;
        if !line.starts_with('{') {
            continue;
        }
        let tl: TapeLine = match serde_json::from_str(&line) {
            Ok(v) => v,
            Err(_) => continue,
        };
        if cur_block != Some(tl.block) {
            if let Some(b) = cur_block {
                // Shred-equivalent touches of block b are visible mid-slot,
                // before the eval at +300 — mark them, evaluate, then apply
                // the confirmed changes at +500.
                ds.mark_touches(b, &pending);
                eval_block(
                    b,
                    &mut ds,
                    &cfg,
                    &mut w,
                    eval_start,
                    eval_end,
                    eval_every,
                    hot_window_ms,
                    hot_pool_cap,
                    full_scan_every,
                    oracle_budget_full,
                    oracle_budget_scoped,
                    &model_opts,
                )?;
                ds.apply_block(b, &mut pending);
                if b >= eval_end {
                    break;
                }
            }
            cur_block = Some(tl.block);
            pending.clear();
        }
        pending.extend(tl.data.accounts);
    }
    if let Some(b) = cur_block {
        ds.mark_touches(b, &pending);
        eval_block(
            b,
            &mut ds,
            &cfg,
            &mut w,
            eval_start,
            eval_end,
            eval_every,
            hot_window_ms,
            hot_pool_cap,
            full_scan_every,
            oracle_budget_full,
            oracle_budget_scoped,
            &model_opts,
        )?;
        ds.apply_block(b, &mut pending);
    }

    // Flush any still-active cycle persistence streaks at end of eval window.
    for (_, streak) in ds.active_streaks.drain() {
        record_persistence_streak(&mut ds.stats.persistence_buckets, streak);
    }

    let s = &ds.stats;
    let summary = serde_json::json!({
        "type": "summary",
        "blocks": s.blocks,
        "evals": s.evals,
        "pool_updates": s.pool_updates,
        "vault_updates": s.vault_updates,
        "tick_updates": s.tick_updates,
        "parse_drops": s.parse_drops,
        "candidates": s.candidates,
        "solver_inputs": s.solver_inputs,
        "selected": s.selected,
        "gated_stale": s.gated_stale,
        "gated_synth": s.gated_synth,
        "executed_model": s.executed_model,
        "pnl_sum": s.pnl_sum,
        "resize_attempts": s.resize_attempts,
        "resize_unsizable": s.resize_unsizable,
        "resize_unprofitable": s.resize_unprofitable,
        "resize_gate_rejects": s.resize_gate_rejects,
        "resize_accepted": s.resize_accepted,
        "resize_accepted_runner_up": s.resize_accepted_runner_up,
        "resize_rescued": s.resize_rescued,
        "resize_pnl_sum": s.resize_pnl_sum,
        "dedup_unmutated_skips": s.dedup_unmutated_skips,
        "exact_attempts": s.exact_attempts,
        "exact_unsizable": s.exact_unsizable,
        "exact_unprofitable": s.exact_unprofitable,
        "exact_gate_rejects": s.exact_gate_rejects,
        "exact_accepted": s.exact_accepted,
        "exact_rescued": s.exact_rescued,
        "exact_pnl_sum": s.exact_pnl_sum,
        "exact_slot_mismatches": s.exact_slot_mismatches,
        "exact_dedup_unmutated_skips": s.exact_dedup_unmutated_skips,
        "slot_persistence_histogram": {
            "1": s.persistence_buckets[0],
            "2": s.persistence_buckets[1],
            "3_4": s.persistence_buckets[2],
            "5_9": s.persistence_buckets[3],
            "10_plus": s.persistence_buckets[4],
        },
        "survival_discount": model_opts.survival_discount,
        "landing_rate": model_opts.landing_rate,
        "revert_cost_lamports": model_opts.revert_cost_lamports,
        "scan_ms_avg": if s.evals > 0 { s.scan_ms_sum / s.evals as f64 } else { 0.0 },
        "scan_ms_max": s.scan_ms_max,
    });
    writeln!(w, "{}", summary)?;
    w.flush()?;
    eprintln!("[replay] DONE {}", summary);
    Ok(())
}

fn arg_u64(args: &HashMap<String, String>, k: &str, dflt: u64) -> Result<u64> {
    args.get(k)
        .map(|s| s.parse().with_context(|| format!("--{} parse", k)))
        .unwrap_or(Ok(dflt))
}

fn arg_u64_any(args: &HashMap<String, String>, keys: &[&str], dflt: u64) -> Result<u64> {
    for &k in keys {
        if let Some(s) = args.get(k) {
            return s.parse().with_context(|| format!("--{} parse", k));
        }
    }
    Ok(dflt)
}

fn arg_i64_any(args: &HashMap<String, String>, keys: &[&str], dflt: i64) -> Result<i64> {
    for &k in keys {
        if let Some(s) = args.get(k) {
            return s.parse().with_context(|| format!("--{} parse", k));
        }
    }
    Ok(dflt)
}

fn arg_f64_any(args: &HashMap<String, String>, keys: &[&str], dflt: f64) -> Result<f64> {
    for &k in keys {
        if let Some(s) = args.get(k) {
            return s.parse().with_context(|| format!("--{} parse", k));
        }
    }
    Ok(dflt)
}

#[cfg(test)]
mod tests {
    //! Parity with `SnapshotService::preblock_stale` (snapshot.rs tests):
    //! never touched → fresh; touched, no confirm → stale; confirm strictly
    //! after touch → fresh; confirm == touch → stale (fail-closed);
    //! touch outside window → fresh.
    use super::*;

    fn maps(
        touched: &[(&str, u64)],
        confirmed: &[(&str, u64)],
    ) -> (HashMap<String, u64>, HashMap<String, u64>) {
        (
            touched.iter().map(|(k, v)| (k.to_string(), *v)).collect(),
            confirmed.iter().map(|(k, v)| (k.to_string(), *v)).collect(),
        )
    }

    #[test]
    fn never_touched_is_fresh() {
        let (t, c) = maps(&[], &[]);
        assert!(!stale("p", 10_000, 800, &t, &c));
    }

    #[test]
    fn touched_unconfirmed_is_stale() {
        let (t, c) = maps(&[("p", 9_500)], &[]);
        assert!(stale("p", 10_000, 800, &t, &c));
    }

    #[test]
    fn confirm_after_touch_clears() {
        let (t, c) = maps(&[("p", 9_500)], &[("p", 9_800)]);
        assert!(!stale("p", 10_000, 800, &t, &c));
    }

    #[test]
    fn equal_touch_confirm_fails_closed() {
        let (t, c) = maps(&[("p", 9_500)], &[("p", 9_500)]);
        assert!(stale("p", 10_000, 800, &t, &c));
    }

    #[test]
    fn touch_outside_window_is_fresh() {
        let (t, c) = maps(&[("p", 9_000)], &[]);
        assert!(!stale("p", 10_000, 800, &t, &c));
    }

    #[test]
    fn zero_window_disables() {
        let (t, c) = maps(&[("p", 10_000)], &[]);
        assert!(!stale("p", 10_000, 0, &t, &c));
    }

    #[test]
    fn unix_ts_anchor_and_contest_discount_math() {
        let opts = EvalModelOpts {
            first_slot: 463_000_000,
            anchor_unix_ts: DEFAULT_ANCHOR_UNIX_TS,
            survival_discount: 0.5,
            landing_rate: 0.8,
            revert_cost_lamports: 100_000, // 0.0001 SOL
            mutation_dedup: true,
        };
        assert_eq!(opts.unix_ts_at_block(463_000_000), 1_762_000_000);
        // 10 slots later = +4 seconds
        assert_eq!(opts.unix_ts_at_block(463_000_010), 1_762_000_004);
        // Expected PnL: 0.8 * (0.5 * 0.01 - 0.5 * 0.0001) = 0.8 * 0.00495 = 0.00396
        let ep = opts.expected_pnl(0.01);
        assert!((ep - 0.00396).abs() < 1e-12, "ep={ep}");
    }

    #[test]
    fn overlay_applies_hot_window_and_mip_rel_gap() {
        let mut cfg: AppConfig = toml::from_str(include_str!("../../config.toml")).unwrap();
        let p = serde_json::json!({
            "mip_rel_gap": 0.025,
            "max_candidates": 90,
            "synth_penalty_bps": 4.0,
            "max_slippage_bps": 75,
            "hot_window_ms": 1524,
            "hot_pool_cap": 398,
            "full_scan_every": 133,
            "exact_max_slot_lag": 3,
            "exact_array_radius": 2
        });
        overlay(&mut cfg, &p);
        assert!((cfg.solver.mip_rel_gap - 0.025).abs() < 1e-12);
        assert_eq!(cfg.brain.max_candidates, 90);
        assert!((cfg.brain.synth_penalty_bps - 4.0).abs() < 1e-12);
        assert_eq!(cfg.execution.max_slippage_bps, 75);
        assert_eq!(cfg.execution.hot_window_ms, 1524);
        assert_eq!(cfg.execution.hot_pool_cap, 398);
        assert_eq!(cfg.execution.full_scan_every, 133);
        assert_eq!(cfg.execution.exact_max_slot_lag, 3);
        assert_eq!(cfg.execution.exact_array_radius, 2);
    }

    #[test]
    fn overlay_derives_l_max_from_l_span_in_winner_params() {
        let mut cfg: AppConfig = toml::from_str(include_str!("../../config.toml")).unwrap();
        let winner: serde_json::Value =
            serde_json::from_str(include_str!("../../calibration/WINNER_params.json")).unwrap();
        let params = winner.get("params").unwrap_or(&winner);
        overlay(&mut cfg, params);
        assert_eq!(cfg.brain.l_min, 3);
        assert_eq!(cfg.brain.l_max, 4);
    }

    #[test]
    fn amm_config_preload_enables_exact_cpmm_and_clmm_across_watermark() {
        use base64::Engine;
        let path = std::path::Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/subsrtreams/tape_kit/amm_configs.json"
        ));
        let mut ds = DriveState {
            svc: SnapshotService::new(64),
            touched_ms: HashMap::new(),
            confirmed_ms: HashMap::new(),
            last_price_ms: HashMap::new(),
            vault_pools: HashMap::new(),
            orca_tick_spacing: HashMap::new(),
            last_pool_mutation_block: HashMap::new(),
            resize_executed_epoch: HashMap::new(),
            exact_executed_epoch: HashMap::new(),
            active_streaks: HashMap::new(),
            stats: Stats::default(),
            exact_store: Some(Arc::new(RwLock::new(
                arb_quote_exact::store::AccountStore::with_max_slot_lag(2),
            ))),
        };
        let n = preload_amm_configs(&mut ds, path).expect("amm_configs.json must load cleanly");
        assert!(n >= 40, "expected >=40 mainnet AmmConfigs, got {n}");

        // Sample CPMM index-0 AmmConfig (D4FPEruKEHrG5TenZ2mpDGEfu1iUvTiqBxvpU8HLBvC2):
        // after advance_watermark(463_005_000) it must be readable at lag=2 without SlotMismatch.
        let cfg_pk = arb_quote_exact::pda::from_b58("D4FPEruKEHrG5TenZ2mpDGEfu1iUvTiqBxvpU8HLBvC2").unwrap();
        let store = ds.exact_store.as_ref().unwrap();
        {
            let mut st = store.write().unwrap();
            st.advance_watermark(463_005_000);
            let bytes = st.get_at_slot(&cfg_pk, 463_005_000, 2);
            assert!(bytes.is_some(), "preloaded AmmConfig must stay verified across watermark");
        }
        // Also verify SnapshotService fee override from raw amm_configs.json entry.
        let raw_json = std::fs::read_to_string(path).unwrap();
        let map: HashMap<String, AmmConfigSeedEntry> = serde_json::from_str(&raw_json).unwrap();
        let entry = &map["D4FPEruKEHrG5TenZ2mpDGEfu1iUvTiqBxvpU8HLBvC2"];
        let decoded = base64::engine::general_purpose::STANDARD.decode(&entry.data_b64).unwrap();
        let ppm = arb_dex_parsers::parse_amm_config_fee_ppm(&entry.owner, &decoded).unwrap();
        assert_eq!(ppm, 2500);
    }
}

#[allow(clippy::too_many_arguments)]
fn eval_block(
    block: u64,
    ds: &mut DriveState,
    cfg: &AppConfig,
    w: &mut impl Write,
    eval_start: u64,
    eval_end: u64,
    eval_every: u64,
    hot_window_ms: u64,
    hot_pool_cap: usize,
    full_scan_every: u64,
    oracle_budget_full: u64,
    oracle_budget_scoped: u64,
    model_opts: &EvalModelOpts,
) -> Result<()> {
    if block < eval_start || block > eval_end || block % eval_every != 0 {
        return Ok(());
    }
    ds.stats.evals += 1;
    let t_eval = block * SLOT_MS + EVAL_MS;
    let t0 = Instant::now();

    if ds.svc.mints_ref().len() < cfg.brain.l_min + 1 {
        return Ok(());
    }

    // price_fresh adapter: map virtual ages to synthetic Instants so the
    // library's elapsed()-based TTL check sees virtual-time ages.
    let now = Instant::now();
    let fresh_map: HashMap<String, Instant> = ds
        .last_price_ms
        .iter()
        .map(|(p, &t)| {
            (
                p.clone(),
                now - Duration::from_millis(t_eval.saturating_sub(t)),
            )
        })
        .collect();
    let price_fresh = (cfg.execution.stale_pool_ttl_ms > 0).then(|| {
        (
            &fresh_map,
            Duration::from_millis(cfg.execution.stale_pool_ttl_ms),
        )
    });

    // Hot-window scoping (virtual time) — same shape as hot_loop.
    let full_scan = ds.stats.evals % full_scan_every == 0;
    let mut scoped_mints: Vec<String> = Vec::new();
    let mut scoped_pools: HashMap<String, Vec<arb_graph::PoolReserves>> = HashMap::new();
    let (mints_view, pools_view): (&[String], &HashMap<String, Vec<arb_graph::PoolReserves>>) =
        if full_scan {
            (ds.svc.mints_ref(), ds.svc.pools_ref())
        } else {
            let mut hot: Vec<(&String, u64)> = ds
                .last_price_ms
                .iter()
                .filter(|(_, t)| t_eval.saturating_sub(**t) <= hot_window_ms)
                .map(|(a, t)| (a, *t))
                .collect();
            hot.sort_by(|a, b| b.1.cmp(&a.1));
            let hot_addrs: HashSet<&str> = hot
                .iter()
                .take(hot_pool_cap)
                .map(|(a, _)| a.as_str())
                .collect();
            if hot_addrs.is_empty() {
                return Ok(());
            }
            let mut hot_mints: HashSet<&str> = HashSet::new();
            for pool in ds.svc.pools_ref().values().flatten() {
                if hot_addrs.contains(pool.pool_address.as_str()) {
                    hot_mints.insert(pool.token_a_mint.as_str());
                    hot_mints.insert(pool.token_b_mint.as_str());
                }
            }
            for (key, plist) in ds.svc.pools_ref() {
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
            let usdc_mint = if cfg.hub.usdc_mint.is_empty() {
                arb_config::USDC_MINT
            } else {
                cfg.hub.usdc_mint.as_str()
            };
            scoped_mints.push(cfg.hub.sol_mint.clone());
            scoped_mints.push(usdc_mint.to_string());
            let mut seen: HashSet<String> = scoped_mints.iter().cloned().collect();
            for p in scoped_pools.values().flatten() {
                if seen.insert(p.token_a_mint.clone()) {
                    scoped_mints.push(p.token_a_mint.clone());
                }
                if seen.insert(p.token_b_mint.clone()) {
                    scoped_mints.push(p.token_b_mint.clone());
                }
            }
            (&scoped_mints, &scoped_pools)
        };

    let hub_indices = vec![0usize, 1];
    // [`SYN-H01` + W4] Non-eclipsing routable graph compression, unmasked
    // `"raydium_cpmm"`, and `scanner.dexes` allowlist parity with `hot_loop.rs`.
    let is_routable = |dex: &str| {
        arb_graph::is_routable_dex(dex)
            && (cfg.scanner.dexes.is_empty() || cfg.scanner.dexes.iter().any(|d| d == dex))
    };
    let graph = arb_graph::build_log_matrix_from_pools_routable(
        mints_view,
        pools_view,
        cfg.brain.reference_trade_sol,
        &hub_indices,
        cfg.synth_penalty_log(),
        cfg.brain.mlofi_k,
        price_fresh,
        cfg.scanner.min_pool_liquidity_usd,
        is_routable,
    );

    let mut edge_pool: HashMap<(u32, u32), u32> = HashMap::new();
    let mut pool_ids: HashMap<&str, u32> = HashMap::new();
    for (&(u, v), ei) in &graph.edge_info {
        if ei.edge_type == 1 && is_routable(&ei.dex) {
            let next = pool_ids.len() as u32;
            let id = *pool_ids.entry(ei.pool_ref.as_str()).or_insert(next);
            edge_pool.insert((u as u32, v as u32), id);
        }
    }
    let Some(hub_idx) = mints_view.iter().position(|m| m == &cfg.hub.sol_mint) else {
        return Ok(());
    };
    let oracle_budget = if full_scan {
        oracle_budget_full
    } else {
        oracle_budget_scoped
    };
    // [LMAX-CU FIX] Same cap as hot_loop: cycles longer than what fits in
    // compute_unit_limit are guaranteed-dead and pollute the top-k.
    let l_max_eff = cfg
        .brain
        .l_max
        .min(pipeline::cu_max_swaps(cfg.execution.compute_unit_limit));
    if l_max_eff < cfg.brain.l_min {
        tracing::warn!(
            "[REPLAY] l_max capped to {} by compute_unit_limit={} < l_min={} — config dead",
            l_max_eff,
            cfg.execution.compute_unit_limit,
            cfg.brain.l_min
        );
    }
    let oracle_top_k = {
        let k = cfg.brain.top_k_for_solver.max(16);
        if cfg.brain.max_candidates > 0 {
            k.min(cfg.brain.max_candidates)
        } else {
            k
        }
    };
    let res = arb_tropical::oracle::find_simple_cycles(
        &graph.w,
        &edge_pool,
        graph.n,
        hub_idx,
        cfg.brain.l_min,
        l_max_eff,
        oracle_top_k,
        cfg.profit_threshold_log(),
        oracle_budget,
    );
    let mut candidates = Vec::new();
    for c in res.cycles {
        candidates.push(arb_tropical::CycleCandidate {
            hub: hub_idx as u32,
            length: (c.nodes.len() - 1) as u8,
            log_profit: c.log_profit,
            roi_pct: (c.log_profit.exp() - 1.0) * 100.0,
            path: c.nodes,
        });
    }
    ds.stats.candidates += candidates.len() as u64;

    if candidates.is_empty() {
        return Ok(());
    }

    let sol_idx = mints_view
        .iter()
        .position(|m| m == &cfg.hub.sol_mint)
        .unwrap_or(0);
    let sol_log_prices: Vec<f64> = (0..graph.n).map(|i| graph.w[i * graph.n + sol_idx]).collect();
    let tx_fee_lamports = arb_executor::compute_tx_fee_lamports(
        cfg.fees.base_tx_fee_sol,
        cfg.execution.compute_unit_limit,
        cfg.fees.priority_fee_micro_lamports,
    );
    let tx_fee_sol = tx_fee_lamports as f64 / 1_000_000_000.0;
    let min_tip_lamports = (cfg.fees.jito_tip_sol.max(0.0) * 1_000_000_000.0).round() as u64;
    let replay_tip_floor = arb_network::TipFloor {
        p75_sol: cfg.fees.jito_tip_sol,
        ..arb_network::TipFloor::default()
    };
    let solver_inputs = pipeline::candidates_to_solver_inputs(
        &candidates,
        &graph.edge_info,
        &graph.edge_types,
        graph.n,
        cfg.fees.default_pool_fee_rate,
        tx_fee_sol,
        cfg.fees.jito_tip_sol,
        cfg.brain.top_k_for_solver,
        cfg.fees.kamino_flash_fee_bps / 10_000.0,
        &sol_log_prices,
        cfg.execution.compute_unit_limit,
        cfg.fees.tip_profit_share_pct / 100.0, // [TIP-SHARE] same value as execution
    );
    ds.stats.solver_inputs += solver_inputs.len() as u64;
    if solver_inputs.is_empty() {
        return Ok(());
    }

    let result = arb_solver::solve_mip_with_timeout_and_gap(
        &solver_inputs,
        cfg.brain.budget_sol,
        cfg.brain.max_simultaneous_cycles,
        cfg.solver.min_profit_threshold_solver,
        cfg.solver.latency_budget_ms,
        cfg.solver.mip_time_limit * 1000.0,
        cfg.solver.mip_rel_gap,
    );
    ds.stats.selected += result.cycles.len() as u64;

    let preblock_win = cfg.execution.preblock_skip_window_ms;
    // Sensitivity probe: for every selected cycle, stale-leg counts at a
    // fixed grid of windows — reconstructs the full gate trade-off curve
    // post-hoc without re-running the tape.
    const PROBE_WINS: [u64; 5] = [0, 200, 400, 800, 1600];
    let mut exec_rows = Vec::new();
    let mut sel_probe: Vec<serde_json::Value> = Vec::new();
    for sel in &result.cycles {
        let expanded = arb_graph::expand_synthetic_path(&sel.path, &graph.edge_info);
        let still_synth = (0..expanded.len().saturating_sub(1)).any(|i| {
            graph
                .edge_info
                .get(&(expanded[i] as usize, expanded[i + 1] as usize))
                .map(|ei| ei.edge_type == 2)
                .unwrap_or(false)
        });
        if still_synth {
            ds.stats.gated_synth += 1;
            continue;
        }
        let stale_at = |win: u64| {
            (0..expanded.len().saturating_sub(1))
                .filter(|&i| {
                    graph
                        .edge_info
                        .get(&(expanded[i] as usize, expanded[i + 1] as usize))
                        .map(|ei| {
                            stale(
                                &ei.pool_ref,
                                t_eval,
                                win,
                                &ds.touched_ms,
                                &ds.confirmed_ms,
                            )
                        })
                        .unwrap_or(false)
                })
                .count()
        };
        let probe: Vec<u64> = PROBE_WINS.iter().map(|&wn| stale_at(wn) as u64).collect();
        sel_probe.push(serde_json::json!({
            "id": sel.id, "pnl": sel.pnl_net_sol, "qty": sel.quantity_sol,
            "stale_w": probe,
        }));
        if stale_at(preblock_win) > 0 {
            ds.stats.gated_stale += 1;
            continue;
        }
        ds.stats.executed_model += 1;
        ds.stats.pnl_sum += sel.pnl_net_sol;
        exec_rows.push(serde_json::json!({
            "id": sel.id, "qty": sel.quantity_sol, "pnl": sel.pnl_net_sol,
            "legs": expanded.len().saturating_sub(1),
        }));
    }

    // ── [B1+B2] Resize every latency-feasible candidate on its pool
    // curve, rank by resized net PnL, walk the same AMM gate the hot loop
    // uses (src/main.rs `amm_gate`) with runner-up fallthrough.
    let latency_ok: Vec<arb_solver::CycleInput> = solver_inputs
        .iter()
        .filter(|c| cfg.solver.latency_budget_ms <= 0.0 || c.latency_ms <= cfg.solver.latency_budget_ms)
        .cloned()
        .collect();
    let cost = arb_graph::sizing::CostModel {
        beta: cfg.fees.kamino_flash_fee_bps / 10_000.0,
        budget: cfg.brain.budget_sol,
        base_fee: tx_fee_sol,
        tip_floor: cfg.fees.jito_tip_sol, // no live floor on tape (same proxy as legacy path)
        tip_share: cfg.fees.tip_profit_share_pct / 100.0,
        min_profit: cfg.solver.min_profit_threshold_solver,
    };
    let sol_usd = if cfg.scanner.sol_usd_price > 0.0 {
        cfg.scanner.sol_usd_price
    } else {
        150.0
    };
    let plan = {
        let svc = &ds.svc;
        arb_graph::sizing::plan_attempts_portfolio(
            &result.cycles,
            &latency_ok,
            mints_view,
            &graph.edge_info,
            |a| svc.get_pool_reserves(a),
            &cost,
            arb_solver::sizing::DEFAULT_MAX_ATTEMPTS_PER_TICK,
            cfg.brain.max_simultaneous_cycles,
            cfg.solver.latency_budget_ms,
            cfg.solver.mip_time_limit * 1_000.0,
            cfg.solver.mip_rel_gap,
        )
    };
    // Non-exact f64 comparison gate explicitly evaluates the √ slippage proxy
    // (`skip_cold_start_cycles = false`), whereas `--exact` below mirrors live
    // `src/main.rs` (`amm_gate`) with `cfg.execution.{legacy_sqrt_slippage_gate,
    // skip_cold_start_cycles}`.
    let f64_gate = arb_gate::PreTradeChecker {
        min_levels: 0,
        min_wall_usd: 0.0,
        max_slippage_bps: cfg.execution.max_slippage_bps as f64,
        flashloan_mode: true,
        skip_cold_start_cycles: false,
        ..arb_gate::PreTradeChecker::default()
    };
    let exact_gate = arb_gate::PreTradeChecker {
        min_levels: 0,
        min_wall_usd: 0.0,
        max_slippage_bps: cfg.execution.max_slippage_bps as f64,
        flashloan_mode: true,
        legacy_sqrt_slippage_gate: cfg.execution.legacy_sqrt_slippage_gate,
        skip_cold_start_cycles: cfg.execution.skip_cold_start_cycles,
        ..arb_gate::PreTradeChecker::default()
    };
    ds.stats.resize_attempts += plan.attempts.len() as u64;
    ds.stats.resize_unsizable += plan.unsizable.len() as u64;
    ds.stats.resize_unprofitable += plan.unprofitable as u64;
    let mut resized_rows: Vec<serde_json::Value> = Vec::new();
    let mut seen_this_eval: HashSet<Vec<String>> = HashSet::new();
    let mut claimed: HashSet<String> = HashSet::new();
    let mut passed = 0usize;
    for (rank, cand) in plan.attempts.iter().enumerate() {
        if passed >= cfg.brain.max_simultaneous_cycles {
            break;
        }
        let expanded = arb_graph::expand_synthetic_path(&cand.path, &graph.edge_info);
        let legs_pools: Vec<String> = (0..expanded.len().saturating_sub(1))
            .filter_map(|i| {
                graph
                    .edge_info
                    .get(&(expanded[i] as usize, expanded[i + 1] as usize))
                    .map(|ei| ei.pool_ref.clone())
            })
            .collect();
        let depth = solver_inputs
            .iter()
            .find(|c| c.id == cand.id)
            .map(|c| c.depth)
            .unwrap_or(0.0);
        let cur_mut_epoch = legs_pools
            .iter()
            .filter_map(|p| ds.last_pool_mutation_block.get(p).copied())
            .max()
            .unwrap_or(0);
        let dynamic_tip = arb_network::calculate_dynamic_tip(
            cand.pnl_gross_sol.max(0.0),
            cfg.fees.tip_profit_share_pct,
            &replay_tip_floor,
            min_tip_lamports,
        );
        let tip_sol = dynamic_tip as f64 / 1_000_000_000.0;
        let real_net_sol = cand.pnl_gross_sol - tip_sol - tx_fee_sol;
        let tip_gate_ok = real_net_sol > 0.0 && real_net_sol >= cost.min_profit;
        let flash_risk_sol = tip_sol + tx_fee_sol * 10.0;
        let g = f64_gate.check(
            cand.quantity_sol,
            flash_risk_sol * sol_usd,
            0.0,
            cfg.brain.budget_sol.max(1.0) * sol_usd,
            1.0,
            1.0,
            Some(&[]),
            0,
            depth,
        );
        let stale_leg = legs_pools
            .iter()
            .any(|p| stale(p, t_eval, preblock_win, &ds.touched_ms, &ds.confirmed_ms));
        if tip_gate_ok && g.passed && !stale_leg && !legs_pools.is_empty() {
            seen_this_eval.insert(legs_pools.clone());
        }
        let verdict: &str = if legs_pools.iter().any(|p| claimed.contains(p)) {
            "POOL_CLAIMED"
        } else if stale_leg {
            "PREBLOCK_STALE"
        } else if !tip_gate_ok {
            "TIP_EXCEEDS_GROSS"
        } else if !g.passed {
            g.reject_code
        } else if model_opts.mutation_dedup
            && ds.resize_executed_epoch.get(&legs_pools) == Some(&cur_mut_epoch)
        {
            ds.stats.dedup_unmutated_skips += 1;
            "DUPLICATE_UNMUTATED"
        } else {
            "PASSED"
        };
        resized_rows.push(serde_json::json!({
            "rank": rank, "id": cand.id, "q": cand.quantity_sol,
            "pnl_gross": cand.pnl_gross_sol, "pnl": real_net_sol,
            "tip_sol": tip_sol, "tx_fee_sol": tx_fee_sol,
            "milp_pick": plan.milp_ids.contains(&cand.id),
            "portfolio_pick": plan.portfolio_ids.contains(&cand.id),
            "verdict": verdict,
        }));
        if verdict != "PASSED" {
            ds.stats.resize_gate_rejects += 1;
            continue;
        }
        passed += 1;
        ds.resize_executed_epoch.insert(legs_pools.clone(), cur_mut_epoch);
        claimed.extend(legs_pools);
        ds.stats.resize_accepted += 1;
        if rank > 0 {
            ds.stats.resize_accepted_runner_up += 1;
        }
        // [`SYN-H11`] Count cycles rescued by B1 concave resize / B2 runner-up
        // (either not picked by MILP, or un-resized vertex `q_milp` fails gate).
        let q_milp = cost.budget.min(depth);
        let milp_vertex_passes = plan.milp_ids.contains(&cand.id)
            && f64_gate.check(q_milp, 1.0, 0.0, 0.0, 1.0, 1.0, Some(&[]), 0, depth).passed;
        if !milp_vertex_passes {
            ds.stats.resize_rescued += 1;
        }
        ds.stats.resize_pnl_sum += model_opts.expected_pnl(real_net_sol);
    }

    let scan_ms = t0.elapsed().as_secs_f64() * 1000.0;
    ds.stats.scan_ms_sum += scan_ms;
    ds.stats.scan_ms_max = ds.stats.scan_ms_max.max(scan_ms);

    let mut exact_rows: Vec<serde_json::Value> = Vec::new();
    if let Some(store) = ds.exact_store.clone() {
        let exact_radius = cfg.execution.exact_array_radius.max(1);
        let max_lag = arb_quote_exact::store::AccountStore::effective_max_lag(
            cfg.execution.exact_max_slot_lag,
        );
        // [`SYN-H10`] Real Unix epoch seconds (`1_762_000_000 + (block - first_block) * 400 / 1000`).
        let now_ts = model_opts.unix_ts_at_block(block);
        let pin_slot = block;
        let exact_cache: std::cell::RefCell<
            HashMap<String, Option<std::sync::Arc<arb_quote_exact::ExactPool>>>,
        > = Default::default();
        let exact_of = |p: &arb_graph::PoolReserves| -> Option<std::sync::Arc<arb_quote_exact::ExactPool>> {
            if let Some(hit) = exact_cache.borrow().get(&p.pool_address) {
                return hit.clone();
            }
            let built = (|| {
                let venue = arb_quote_exact::store::Venue::from_dex(&p.dex)?;
                let key = arb_quote_exact::pda::from_b58(&p.pool_address)?;
                let mut st = store.write().ok()?;
                let _ = st.wanted_keys(venue, &key, exact_radius);
                st.build_at_slot_bounded(
                    venue,
                    &key,
                    exact_radius,
                    now_ts,
                    pin_slot,
                    max_lag,
                    arb_quote_exact::MAX_TX_ARRAYS,
                )
                .ok()
                .map(std::sync::Arc::new)
            })();
            exact_cache.borrow_mut().insert(p.pool_address.clone(), built.clone());
            built
        };
        let svc_ref = &ds.svc;
        let exact_plan = arb_graph::sizing::plan_attempts_exact_portfolio(
            &result.cycles,
            &latency_ok,
            mints_view,
            &graph.edge_info,
            |a| svc_ref.get_pool_reserves(a),
            exact_of,
            &cost,
            arb_solver::sizing::DEFAULT_MAX_ATTEMPTS_PER_TICK,
            cfg.brain.max_simultaneous_cycles,
            cfg.solver.latency_budget_ms,
            cfg.solver.mip_time_limit * 1_000.0,
            cfg.solver.mip_rel_gap,
        );
        ds.stats.exact_attempts += exact_plan.attempts.len() as u64;
        ds.stats.exact_unsizable += exact_plan.unsizable.len() as u64;
        ds.stats.exact_unprofitable += exact_plan.unprofitable as u64;
        seen_this_eval.clear();
        let mut exact_claimed: HashSet<String> = HashSet::new();
        let mut exact_passed = 0usize;
        for (rank, cand) in exact_plan.attempts.iter().enumerate() {
            if exact_passed >= cfg.brain.max_simultaneous_cycles {
                break;
            }
            let expanded = arb_graph::expand_synthetic_path(&cand.path, &graph.edge_info);
            let legs_pools: Vec<String> = (0..expanded.len().saturating_sub(1))
                .filter_map(|i| {
                    graph
                        .edge_info
                        .get(&(expanded[i] as usize, expanded[i + 1] as usize))
                        .map(|ei| ei.pool_ref.clone())
                })
                .collect();
            let depth = solver_inputs
                .iter()
                .find(|c| c.id == cand.id)
                .map(|c| c.depth)
                .unwrap_or(0.0);
            let cur_mut_epoch = legs_pools
                .iter()
                .filter_map(|p| ds.last_pool_mutation_block.get(p).copied())
                .max()
                .unwrap_or(0);
            let dynamic_tip = arb_network::calculate_dynamic_tip(
                cand.pnl_gross_sol.max(0.0),
                cfg.fees.tip_profit_share_pct,
                &replay_tip_floor,
                min_tip_lamports,
            );
            let tip_sol = dynamic_tip as f64 / 1_000_000_000.0;
            let real_net_sol = cand.pnl_gross_sol - tip_sol - tx_fee_sol;
            let tip_gate_ok = real_net_sol > 0.0 && real_net_sol >= cost.min_profit;
            let flash_risk_sol = tip_sol + tx_fee_sol * 10.0;
            let exact_pnl = exact_plan
                .exact_ids
                .contains(&cand.id)
                .then(|| arb_gate::ExactPnl {
                    pnl_net_sol: real_net_sol,
                    min_profit_sol: cost.min_profit,
                });
            let g = exact_gate.check_exact(
                cand.quantity_sol,
                flash_risk_sol * sol_usd,
                0.0,
                cfg.brain.budget_sol.max(1.0) * sol_usd,
                1.0,
                1.0,
                Some(&[]),
                0,
                depth,
                exact_pnl,
            );
            let stale_leg = legs_pools
                .iter()
                .any(|p| stale(p, t_eval, preblock_win, &ds.touched_ms, &ds.confirmed_ms));
            if tip_gate_ok && g.passed && !stale_leg && !legs_pools.is_empty() {
                seen_this_eval.insert(legs_pools.clone());
            }
            let verdict: &str = if legs_pools.iter().any(|p| exact_claimed.contains(p)) {
                "POOL_CLAIMED"
            } else if stale_leg {
                "PREBLOCK_STALE"
            } else if !tip_gate_ok {
                "TIP_EXCEEDS_GROSS"
            } else if !g.passed {
                g.reject_code
            } else if model_opts.mutation_dedup
                && ds.exact_executed_epoch.get(&legs_pools) == Some(&cur_mut_epoch)
            {
                ds.stats.exact_dedup_unmutated_skips += 1;
                "DUPLICATE_UNMUTATED"
            } else {
                "PASSED"
            };
            exact_rows.push(serde_json::json!({
                "rank": rank, "id": cand.id, "q": cand.quantity_sol,
                "pnl_gross": cand.pnl_gross_sol, "pnl": real_net_sol,
                "tip_sol": tip_sol, "tx_fee_sol": tx_fee_sol,
                "exact": exact_plan.exact_ids.contains(&cand.id),
                "portfolio_pick": exact_plan.portfolio_ids.contains(&cand.id),
                "verdict": verdict,
            }));
            if verdict != "PASSED" {
                ds.stats.exact_gate_rejects += 1;
                if verdict == "COLD_START_NO_EXACT_QUOTE" {
                    ds.stats.exact_slot_mismatches += 1;
                }
                continue;
            }
            exact_passed += 1;
            ds.exact_executed_epoch.insert(legs_pools.clone(), cur_mut_epoch);
            exact_claimed.extend(legs_pools);
            ds.stats.exact_accepted += 1;
            if !exact_plan.milp_ids.contains(&cand.id) || cand.quantity_sol < cost.budget.min(depth) * 0.95 {
                ds.stats.exact_rescued += 1;
            }
            ds.stats.exact_pnl_sum += model_opts.expected_pnl(real_net_sol);
        }
    }

    // Update consecutive eval-slot persistence streaks (`SYN-H11`).
    let prev_keys: Vec<Vec<String>> = ds.active_streaks.keys().cloned().collect();
    for k in prev_keys {
        if !seen_this_eval.contains(&k) {
            if let Some(streak) = ds.active_streaks.remove(&k) {
                record_persistence_streak(&mut ds.stats.persistence_buckets, streak);
            }
        }
    }
    for k in seen_this_eval {
        *ds.active_streaks.entry(k).or_insert(0) += 1;
    }

    let row = serde_json::json!({
        "type": "eval", "slot": block, "pools": ds.svc.pools_ref().len(),
        "mints": ds.svc.mints_ref().len(), "candidates": candidates.len(),
        "best_roi": candidates.first().map(|c| c.roi_pct).unwrap_or(0.0),
        "solver_inputs": solver_inputs.len(), "milp_status": result.status,
        "selected": result.cycles.len(), "executed": exec_rows,
        "sel_probe": sel_probe,
        "resized": resized_rows,
        "unsizable": plan.unsizable.iter().map(|(id, r)| serde_json::json!({"id": id, "why": r})).collect::<Vec<_>>(),
        "full_scan": full_scan, "scan_ms": scan_ms,
        // [issue #1] Bit-exact path (populated only with --exact).
        "exact_resized": exact_rows,
    });
    writeln!(w, "{}", row)?;
    Ok(())
}
