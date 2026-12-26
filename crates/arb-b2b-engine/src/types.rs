//! Zero-latency contracts (`0 ns` lock-free seams, `0` floating-point types) connecting
//! Module A (`arb-graph-curator`), Module B (`0-ULP` differential solver), and Module C
//! (`Kamino V0 <= 1232 B` & `arb-ofa-b2b` gateway).

use arb_quote_exact::pumpswap::PumpSwapPool;
use arb_quote_exact::ExactPool;
use arc_swap::ArcSwap;
use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};
use smallvec::SmallVec;
use solana_sdk::pubkey::Pubkey;
use std::sync::Arc;

/// Compact executable DEX identifier (1 byte, `Copy`, zero heap overhead).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ExecutableDex {
    RaydiumV4 = 0,
    RaydiumCpmm = 1,
    RaydiumClmm = 2,
    OrcaWhirlpool = 3,
    MeteoraDlmm = 4,
    PumpSwap = 5,
    MeteoraDammV2 = 6,
    MeteoraDynamic = 7,
}

impl ExecutableDex {
    pub const fn program_id_str(self) -> &'static str {
        match self {
            Self::RaydiumV4 => "675kPX9MHTjS2zt1qfr1NYHuzeLXfQM9H24wFSUt1Mp8",
            Self::RaydiumCpmm => "CPMMoo8L3F4NbTegBCKVNunggL7H1ZpdTHKxQB5qKP1C",
            Self::RaydiumClmm => "CAMMCzo5YL8w4VFF8KVHrK22GGUsp5VTaW7grrKgrWqK",
            Self::OrcaWhirlpool => "whirLbMiicVdio4qvUfM5KAg6Ct8VwpYzGff3uctyCc",
            Self::MeteoraDlmm => "LBUZKhRxPF3XUpBCjp4YzTKgLccjZhTSDM9YuVaPwxo",
            Self::PumpSwap => "pAMMBay6oceH9fJKBRHGP5D4bD4sWpmSwMn52FMfXEA",
            Self::MeteoraDammV2 => "cpamdpZCGKUy5JxQXB4dcpGPiikHawvSWAd6mEn1sGG",
            Self::MeteoraDynamic => "Eo7WjKq67rjJQSZxS6z3YkapzY3eMj6Xy8X5EQVn5UaB",
        }
    }

    pub fn from_program_id_str(prog: &str) -> Option<Self> {
        Some(match prog {
            "675kPX9MHTjS2zt1qfr1NYHuzeLXfQM9H24wFSUt1Mp8" => Self::RaydiumV4,
            "CPMMoo8L3F4NbTegBCKVNunggL7H1ZpdTHKxQB5qKP1C" => Self::RaydiumCpmm,
            "CAMMCzo5YL8w4VFF8KVHrK22GGUsp5VTaW7grrKgrWqK" => Self::RaydiumClmm,
            "whirLbMiicVdio4qvUfM5KAg6Ct8VwpYzGff3uctyCc" => Self::OrcaWhirlpool,
            "LBUZKhRxPF3XUpBCjp4YzTKgLccjZhTSDM9YuVaPwxo" => Self::MeteoraDlmm,
            "pAMMBay6oceH9fJKBRHGP5D4bD4sWpmSwMn52FMfXEA" => Self::PumpSwap,
            "cpamdpZCGKUy5JxQXB4dcpGPiikHawvSWAd6mEn1sGG" => Self::MeteoraDammV2,
            "Eo7WjKq67rjJQSZxS6z3YkapzY3eMj6Xy8X5EQVn5UaB" => Self::MeteoraDynamic,
            _ => return None,
        })
    }

    pub const fn is_constant_product(self) -> bool {
        matches!(
            self,
            Self::RaydiumV4 | Self::RaydiumCpmm | Self::PumpSwap | Self::MeteoraDynamic
        )
    }

    /// `true` strictly for the 6 venues with certified `0-ULP` integer quoters AND Direct-CPI builders.
    pub const fn is_quoter_and_cpi_ready(self) -> bool {
        matches!(
            self,
            Self::RaydiumV4
                | Self::RaydiumCpmm
                | Self::RaydiumClmm
                | Self::OrcaWhirlpool
                | Self::MeteoraDlmm
                | Self::PumpSwap
        )
    }

    pub const fn default_leg_cu_p99(self) -> u32 {
        match self {
            Self::RaydiumV4 => 36_000,
            Self::RaydiumCpmm => 44_000,
            Self::PumpSwap => 60_000,
            Self::RaydiumClmm => 66_000,
            Self::OrcaWhirlpool => 60_000,
            Self::MeteoraDlmm => 95_000,
            Self::MeteoraDammV2 => 60_000,
            Self::MeteoraDynamic => 50_000,
        }
    }
}

/// Immutable pool metadata curated off-hot-path by Module A (`arb-graph-curator`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CuratedPoolMeta {
    pub pool_pk: Pubkey,
    pub pool_b58: String,
    pub dex: ExecutableDex,
    pub program_id: Pubkey,
    pub token_a_mint: Pubkey,
    pub token_b_mint: Pubkey,
    pub token_a_program: Pubkey,
    pub token_b_program: Pubkey,
    pub decimals_a: u8,
    pub decimals_b: u8,
    pub vault_a: Option<Pubkey>,
    pub vault_b: Option<Pubkey>,
    pub amm_config: Option<Pubkey>,
    /// TickArrays / BinArrays pre-derived across the 1h OHLC volatility band.
    pub prewarmed_arrays: Vec<Pubkey>,
    /// Base swap fee in parts per million (`1 bps = 100 ppm`, `0.25% = 2_500 ppm`).
    pub base_fee_ppm: u32,
    /// Empirical `compute_units_consumed` p95/p99 from The Graph (`svm-dex`).
    pub empirical_leg_cu_p99: u32,
    /// Integer-scaled MEV opportunity ranking score computed in warm loop.
    pub mev_score_scaled: u64,
}

/// Route complexity class used for dynamic rebate calibration (The Graph Capability #2).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RouteComplexityClass {
    TwoHopCpmmOnly = 0,
    TwoHopConcentrated = 1,
    ThreeHopMixedDlmm = 2,
    WhaleDislocation = 3,
}

/// One directed step in a pre-indexed cyclic route.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrecomputedLeg {
    pub pool_id: u16,
    pub a_to_b: bool,
    pub input_mint: Pubkey,
    pub output_mint: Pubkey,
}

/// Pre-assembled 2-hop or 3-hop closed cycle starting and ending in `borrow_mint` (`WSOL` or `USDC`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrecomputedRoute {
    pub borrow_mint: Pubkey,
    pub complexity: RouteComplexityClass,
    pub legs: SmallVec<[PrecomputedLeg; 4]>,
}

/// Default calibrated rebate schedule in bps (`1/10_000` of gross profit):
/// - `TwoHopCpmmOnly`: `8_800` bps (`88%`)
/// - `TwoHopConcentrated`: `8_300` bps (`83%`)
/// - `ThreeHopMixedDlmm`: `7_600` bps (`76%` — high retention on 0-ULP multi-hop DLMM!)
/// - `WhaleDislocation`: `8_000` bps (`80%` — Kamino flash-loan capital moat)
pub const DEFAULT_CALIBRATED_REBATE_BPS: [u16; 4] = [8_800, 8_300, 7_600, 8_000];

/// Lock-free curated pool universe published by Module A via `ArcSwap<PoolUniverse>`.
#[derive(Debug, Clone, Default)]
pub struct PoolUniverse {
    pub epoch_id: u64,
    pub generated_at_slot: u64,
    pub pools: Vec<CuratedPoolMeta>,
    pub pool_index_by_pk: FxHashMap<Pubkey, u16>,
    pub pools_by_mint: FxHashMap<Pubkey, SmallVec<[u16; 8]>>,
    pub routes_by_mint: FxHashMap<Pubkey, Arc<[PrecomputedRoute]>>,
    pub account_to_mints: FxHashMap<Pubkey, SmallVec<[Pubkey; 2]>>,
    pub bridge_pool_ids: SmallVec<[u16; 16]>,
    pub calibrated_rebate_bps: [u16; 4],
}

/// Upper bound on precomputed cycles per mint (2-hop pairs first, then 3-hop).
pub const MAX_ROUTES_PER_MINT: usize = 256;

impl PoolUniverse {
    /// Build a fully indexed `PoolUniverse` (including 2-hop & 3-hop `WSOL`/`USDC` routes
    /// per Long-Tail mint) from a curated list of pools.
    pub fn from_curated_pools(
        epoch_id: u64,
        generated_at_slot: u64,
        pools: Vec<CuratedPoolMeta>,
        wsol_mint: Pubkey,
        usdc_mint: Pubkey,
        calibrated_rebate_bps: [u16; 4],
    ) -> Self {
        let mut pool_index_by_pk = FxHashMap::default();
        let mut pools_by_mint: FxHashMap<Pubkey, SmallVec<[u16; 8]>> = FxHashMap::default();
        let mut account_to_mints: FxHashMap<Pubkey, SmallVec<[Pubkey; 2]>> = FxHashMap::default();

        let mut register_acct_mint = |acct: Pubkey, mint: Pubkey| {
            let entry = account_to_mints.entry(acct).or_default();
            if !entry.contains(&mint) {
                entry.push(mint);
            }
        };

        for (idx, meta) in pools.iter().enumerate() {
            let Ok(pid) = u16::try_from(idx) else {
                break;
            };
            if !meta.dex.is_quoter_and_cpi_ready() {
                continue;
            }
            pool_index_by_pk.insert(meta.pool_pk, pid);
            pools_by_mint.entry(meta.token_a_mint).or_default().push(pid);
            if meta.token_b_mint != meta.token_a_mint {
                pools_by_mint.entry(meta.token_b_mint).or_default().push(pid);
            }

            let a_is_wsol = meta.token_a_mint == wsol_mint;
            let b_is_wsol = meta.token_b_mint == wsol_mint;
            let a_is_usdc = meta.token_a_mint == usdc_mint;
            let b_is_usdc = meta.token_b_mint == usdc_mint;
            let a_is_hub = a_is_wsol || a_is_usdc;
            let b_is_hub = b_is_wsol || b_is_usdc;
            let trigger_mint = match (a_is_hub, b_is_hub) {
                (true, false) => Some(meta.token_b_mint),
                (false, true) => Some(meta.token_a_mint),
                (true, true) if (a_is_wsol && b_is_usdc) || (a_is_usdc && b_is_wsol) => {
                    Some(wsol_mint)
                }
                _ => None,
            };
            if let Some(t_mint) = trigger_mint {
                register_acct_mint(meta.pool_pk, t_mint);
                if let Some(va) = meta.vault_a {
                    register_acct_mint(va, t_mint);
                }
                if let Some(vb) = meta.vault_b {
                    register_acct_mint(vb, t_mint);
                }
                for &arr_pk in &meta.prewarmed_arrays {
                    register_acct_mint(arr_pk, t_mint);
                }
            }
        }

        // Pre-index oriented 2-hop (`Hub -> Mint -> Hub`) and 3-hop (`Hub1 -> Mint -> Hub2 -> Hub1`)
        // cycles for every non-hub Mint so hot-path lookup is a single `O(1)` slice scan.
        let bridge_hub_pools: Vec<u16> = pools
            .iter()
            .enumerate()
            .filter_map(|(idx, p)| {
                if !p.dex.is_quoter_and_cpi_ready() {
                    return None;
                }
                let is_wsol_usdc = (p.token_a_mint == wsol_mint && p.token_b_mint == usdc_mint)
                    || (p.token_a_mint == usdc_mint && p.token_b_mint == wsol_mint);
                is_wsol_usdc.then_some(idx as u16)
            })
            .collect();

        const MAX_THREE_HOP_FWD_WSOL: usize = 40;
        const MAX_THREE_HOP_REV_WSOL: usize = 40;
        const RESERVE_USDC_TWO_HOP: usize = 32;
        const RESERVE_THREE_HOP_FWD_WSOL: usize = 24;
        const RESERVE_THREE_HOP_REV_WSOL: usize = 24;
        const RESERVE_THREE_HOP_FWD_USDC: usize = 24;
        let mut routes_by_mint: FxHashMap<Pubkey, Arc<[PrecomputedRoute]>> = FxHashMap::default();
        for (&mint, pool_ids) in &pools_by_mint {
            if mint == wsol_mint || mint == usdc_mint || pool_ids.len() < 2 {
                continue;
            }
            let mut routes: Vec<PrecomputedRoute> = Vec::new();

            let append_two_hop_for_hub =
                |hub: Pubkey, max_added: usize, routes: &mut Vec<PrecomputedRoute>| {
                    let mut added = 0usize;
                    for &p_buy in pool_ids.iter() {
                        let meta_buy = &pools[usize::from(p_buy)];
                        let buy_a_to_b =
                            if meta_buy.token_a_mint == hub && meta_buy.token_b_mint == mint {
                                true
                            } else if meta_buy.token_b_mint == hub && meta_buy.token_a_mint == mint
                            {
                                false
                            } else {
                                continue;
                            };
                        for &p_sell in pool_ids.iter() {
                            if p_sell == p_buy {
                                continue;
                            }
                            if added >= max_added || routes.len() >= MAX_ROUTES_PER_MINT {
                                return;
                            }
                            let meta_sell = &pools[usize::from(p_sell)];
                            let sell_a_to_b =
                                if meta_sell.token_a_mint == mint && meta_sell.token_b_mint == hub {
                                    true
                                } else if meta_sell.token_b_mint == mint
                                    && meta_sell.token_a_mint == hub
                                {
                                    false
                                } else {
                                    continue;
                                };
                            let complexity = if meta_buy.dex.is_constant_product()
                                && meta_sell.dex.is_constant_product()
                            {
                                RouteComplexityClass::TwoHopCpmmOnly
                            } else {
                                RouteComplexityClass::TwoHopConcentrated
                            };
                            let mut legs = SmallVec::new();
                            legs.push(PrecomputedLeg {
                                pool_id: p_buy,
                                a_to_b: buy_a_to_b,
                                input_mint: hub,
                                output_mint: mint,
                            });
                            legs.push(PrecomputedLeg {
                                pool_id: p_sell,
                                a_to_b: sell_a_to_b,
                                input_mint: mint,
                                output_mint: hub,
                            });
                            routes.push(PrecomputedRoute {
                                borrow_mint: hub,
                                complexity,
                                legs,
                            });
                            added += 1;
                        }
                    }
                };

            let append_three_hop_fwd =
                |hub_start: Pubkey,
                 hub_mid: Pubkey,
                 max_added: usize,
                 routes: &mut Vec<PrecomputedRoute>| {
                    let mut added = 0usize;
                    for &p_leg1 in pool_ids.iter() {
                        let m1 = &pools[usize::from(p_leg1)];
                        let l1_ab = if m1.token_a_mint == hub_start && m1.token_b_mint == mint {
                            true
                        } else if m1.token_b_mint == hub_start && m1.token_a_mint == mint {
                            false
                        } else {
                            continue;
                        };
                        for &p_leg2 in pool_ids.iter() {
                            if p_leg2 == p_leg1 {
                                continue;
                            }
                            let m2 = &pools[usize::from(p_leg2)];
                            let l2_ab = if m2.token_a_mint == mint && m2.token_b_mint == hub_mid {
                                true
                            } else if m2.token_b_mint == mint && m2.token_a_mint == hub_mid {
                                false
                            } else {
                                continue;
                            };
                            for &p_bridge in &bridge_hub_pools {
                                if added >= max_added || routes.len() >= MAX_ROUTES_PER_MINT {
                                    return;
                                }
                                let mb = &pools[usize::from(p_bridge)];
                                let lb_ab =
                                    if mb.token_a_mint == hub_mid && mb.token_b_mint == hub_start {
                                        true
                                    } else if mb.token_b_mint == hub_mid
                                        && mb.token_a_mint == hub_start
                                    {
                                        false
                                    } else {
                                        continue;
                                    };
                                let mut legs = SmallVec::new();
                                legs.push(PrecomputedLeg {
                                    pool_id: p_leg1,
                                    a_to_b: l1_ab,
                                    input_mint: hub_start,
                                    output_mint: mint,
                                });
                                legs.push(PrecomputedLeg {
                                    pool_id: p_leg2,
                                    a_to_b: l2_ab,
                                    input_mint: mint,
                                    output_mint: hub_mid,
                                });
                                legs.push(PrecomputedLeg {
                                    pool_id: p_bridge,
                                    a_to_b: lb_ab,
                                    input_mint: hub_mid,
                                    output_mint: hub_start,
                                });
                                routes.push(PrecomputedRoute {
                                    borrow_mint: hub_start,
                                    complexity: RouteComplexityClass::ThreeHopMixedDlmm,
                                    legs,
                                });
                                added += 1;
                            }
                        }
                    }
                };

            let append_three_hop_rev_wsol = |max_added: usize, routes: &mut Vec<PrecomputedRoute>| {
                let mut added = 0usize;
                for &p_bridge in &bridge_hub_pools {
                    let mb = &pools[usize::from(p_bridge)];
                    let b_wsol_to_usdc =
                        if mb.token_a_mint == wsol_mint && mb.token_b_mint == usdc_mint {
                            true
                        } else if mb.token_b_mint == wsol_mint && mb.token_a_mint == usdc_mint {
                            false
                        } else {
                            continue;
                        };
                    for &p_usdc in pool_ids.iter() {
                        let mu = &pools[usize::from(p_usdc)];
                        let u_usdc_to_mint =
                            if mu.token_a_mint == usdc_mint && mu.token_b_mint == mint {
                                true
                            } else if mu.token_b_mint == usdc_mint && mu.token_a_mint == mint {
                                false
                            } else {
                                continue;
                            };
                        for &p_wsol in pool_ids.iter() {
                            if p_wsol == p_usdc {
                                continue;
                            }
                            if added >= max_added || routes.len() >= MAX_ROUTES_PER_MINT {
                                return;
                            }
                            let mw = &pools[usize::from(p_wsol)];
                            let w_mint_to_wsol =
                                if mw.token_a_mint == mint && mw.token_b_mint == wsol_mint {
                                    true
                                } else if mw.token_b_mint == mint && mw.token_a_mint == wsol_mint {
                                    false
                                } else {
                                    continue;
                                };
                            let mut legs = SmallVec::new();
                            legs.push(PrecomputedLeg {
                                pool_id: p_bridge,
                                a_to_b: b_wsol_to_usdc,
                                input_mint: wsol_mint,
                                output_mint: usdc_mint,
                            });
                            legs.push(PrecomputedLeg {
                                pool_id: p_usdc,
                                a_to_b: u_usdc_to_mint,
                                input_mint: usdc_mint,
                                output_mint: mint,
                            });
                            legs.push(PrecomputedLeg {
                                pool_id: p_wsol,
                                a_to_b: w_mint_to_wsol,
                                input_mint: mint,
                                output_mint: wsol_mint,
                            });
                            routes.push(PrecomputedRoute {
                                borrow_mint: wsol_mint,
                                complexity: RouteComplexityClass::ThreeHopMixedDlmm,
                                legs,
                            });
                            added += 1;
                        }
                    }
                }
            };

            // Demand-proportional slot reservation within `MAX_ROUTES_PER_MINT = 256` (pure `usize`,
            // zero floats): WSOL-only mints keep all 256 slots (`reserve == 0`), while dense dual-hub
            // tokens (`>= 14` WSOL pools + USDC pools) preserve dedicated slices for USDC 2-hop
            // (`<= 32`) and 3-hop WSOL/USDC bridge cycles (`<= 24` each) instead of clipping them out.
            let mut wsol_pool_cnt = 0usize;
            let mut usdc_pool_cnt = 0usize;
            for &pid in pool_ids.iter() {
                let m = &pools[usize::from(pid)];
                if (m.token_a_mint == wsol_mint && m.token_b_mint == mint)
                    || (m.token_b_mint == wsol_mint && m.token_a_mint == mint)
                {
                    wsol_pool_cnt += 1;
                } else if (m.token_a_mint == usdc_mint && m.token_b_mint == mint)
                    || (m.token_b_mint == usdc_mint && m.token_a_mint == mint)
                {
                    usdc_pool_cnt += 1;
                }
            }
            let potential_usdc_2hop =
                usdc_pool_cnt.saturating_mul(usdc_pool_cnt.saturating_sub(1));
            let potential_3hop_each = wsol_pool_cnt
                .saturating_mul(usdc_pool_cnt)
                .saturating_mul(bridge_hub_pools.len());
            let reserve_usdc_2hop = potential_usdc_2hop.min(RESERVE_USDC_TWO_HOP);
            let reserve_3hop_fwd_wsol = potential_3hop_each.min(RESERVE_THREE_HOP_FWD_WSOL);
            let reserve_3hop_rev_wsol = potential_3hop_each.min(RESERVE_THREE_HOP_REV_WSOL);
            let reserve_3hop_fwd_usdc = potential_3hop_each.min(RESERVE_THREE_HOP_FWD_USDC);

            let wsol_2hop_cap = MAX_ROUTES_PER_MINT.saturating_sub(
                reserve_3hop_fwd_wsol + reserve_3hop_rev_wsol + reserve_usdc_2hop + reserve_3hop_fwd_usdc,
            );
            append_two_hop_for_hub(wsol_mint, wsol_2hop_cap, &mut routes);

            let fwd_wsol_cap = MAX_THREE_HOP_FWD_WSOL.min(MAX_ROUTES_PER_MINT.saturating_sub(
                routes.len() + reserve_3hop_rev_wsol + reserve_usdc_2hop + reserve_3hop_fwd_usdc,
            ));
            append_three_hop_fwd(wsol_mint, usdc_mint, fwd_wsol_cap, &mut routes);

            let rev_wsol_cap = MAX_THREE_HOP_REV_WSOL.min(
                MAX_ROUTES_PER_MINT
                    .saturating_sub(routes.len() + reserve_usdc_2hop + reserve_3hop_fwd_usdc),
            );
            append_three_hop_rev_wsol(rev_wsol_cap, &mut routes);

            let usdc_2hop_cap =
                MAX_ROUTES_PER_MINT.saturating_sub(routes.len() + reserve_3hop_fwd_usdc);
            append_two_hop_for_hub(usdc_mint, usdc_2hop_cap, &mut routes);

            let fwd_usdc_cap = MAX_ROUTES_PER_MINT.saturating_sub(routes.len());
            append_three_hop_fwd(usdc_mint, wsol_mint, fwd_usdc_cap, &mut routes);

            if !routes.is_empty() {
                routes_by_mint.insert(mint, routes.into());
            }
        }

        // Direct 2-hop `WSOL -> USDC (bridge i) -> WSOL (bridge j)` cycles for Solana's deepest pair.
        if bridge_hub_pools.len() >= 2 {
            let mut wsol_usdc_routes: Vec<PrecomputedRoute> = Vec::new();
            'wsol_usdc_loop: for &p_buy in &bridge_hub_pools {
                let mb = &pools[usize::from(p_buy)];
                let buy_a_to_b = if mb.token_a_mint == wsol_mint && mb.token_b_mint == usdc_mint {
                    true
                } else if mb.token_b_mint == wsol_mint && mb.token_a_mint == usdc_mint {
                    false
                } else {
                    continue;
                };
                for &p_sell in &bridge_hub_pools {
                    if p_sell == p_buy {
                        continue;
                    }
                    if wsol_usdc_routes.len() >= MAX_ROUTES_PER_MINT {
                        break 'wsol_usdc_loop;
                    }
                    let ms = &pools[usize::from(p_sell)];
                    let sell_a_to_b =
                        if ms.token_a_mint == usdc_mint && ms.token_b_mint == wsol_mint {
                            true
                        } else if ms.token_b_mint == usdc_mint && ms.token_a_mint == wsol_mint {
                            false
                        } else {
                            continue;
                        };
                    let complexity = if mb.dex.is_constant_product() && ms.dex.is_constant_product()
                    {
                        RouteComplexityClass::TwoHopCpmmOnly
                    } else {
                        RouteComplexityClass::TwoHopConcentrated
                    };
                    let mut legs = SmallVec::new();
                    legs.push(PrecomputedLeg {
                        pool_id: p_buy,
                        a_to_b: buy_a_to_b,
                        input_mint: wsol_mint,
                        output_mint: usdc_mint,
                    });
                    legs.push(PrecomputedLeg {
                        pool_id: p_sell,
                        a_to_b: sell_a_to_b,
                        input_mint: usdc_mint,
                        output_mint: wsol_mint,
                    });
                    wsol_usdc_routes.push(PrecomputedRoute {
                        borrow_mint: wsol_mint,
                        complexity,
                        legs,
                    });
                }
            }
            if !wsol_usdc_routes.is_empty() {
                routes_by_mint.insert(wsol_mint, wsol_usdc_routes.into());
            }

            let mut usdc_wsol_routes: Vec<PrecomputedRoute> = Vec::new();
            'usdc_wsol_loop: for &p_buy in &bridge_hub_pools {
                let mb = &pools[usize::from(p_buy)];
                let buy_a_to_b = if mb.token_a_mint == usdc_mint && mb.token_b_mint == wsol_mint {
                    true
                } else if mb.token_b_mint == usdc_mint && mb.token_a_mint == wsol_mint {
                    false
                } else {
                    continue;
                };
                for &p_sell in &bridge_hub_pools {
                    if p_sell == p_buy {
                        continue;
                    }
                    if usdc_wsol_routes.len() >= MAX_ROUTES_PER_MINT {
                        break 'usdc_wsol_loop;
                    }
                    let ms = &pools[usize::from(p_sell)];
                    let sell_a_to_b =
                        if ms.token_a_mint == wsol_mint && ms.token_b_mint == usdc_mint {
                            true
                        } else if ms.token_b_mint == wsol_mint && ms.token_a_mint == usdc_mint {
                            false
                        } else {
                            continue;
                        };
                    let complexity = if mb.dex.is_constant_product() && ms.dex.is_constant_product()
                    {
                        RouteComplexityClass::TwoHopCpmmOnly
                    } else {
                        RouteComplexityClass::TwoHopConcentrated
                    };
                    let mut legs = SmallVec::new();
                    legs.push(PrecomputedLeg {
                        pool_id: p_buy,
                        a_to_b: buy_a_to_b,
                        input_mint: usdc_mint,
                        output_mint: wsol_mint,
                    });
                    legs.push(PrecomputedLeg {
                        pool_id: p_sell,
                        a_to_b: sell_a_to_b,
                        input_mint: wsol_mint,
                        output_mint: usdc_mint,
                    });
                    usdc_wsol_routes.push(PrecomputedRoute {
                        borrow_mint: usdc_mint,
                        complexity,
                        legs,
                    });
                }
            }
            if !usdc_wsol_routes.is_empty() {
                routes_by_mint.insert(usdc_mint, usdc_wsol_routes.into());
            }
        }

        Self {
            epoch_id,
            generated_at_slot,
            pools,
            pool_index_by_pk,
            pools_by_mint,
            routes_by_mint,
            account_to_mints,
            bridge_pool_ids: bridge_hub_pools.into(),
            calibrated_rebate_bps,
        }
    }

    #[inline]
    pub fn mints_for_account(&self, pk: &Pubkey) -> &[Pubkey] {
        self.account_to_mints.get(pk).map_or(&[], SmallVec::as_slice)
    }

    /// All Pubkeys (pools + vaults + configs + prewarmed arrays + `SysvarClock` + PumpSwap
    /// global/fee configs + CLMM/DLMM bitmap extensions) to subscribe in Geyser allowlist mode.
    pub fn all_subscribed_account_pubkeys(&self) -> Vec<Pubkey> {
        let mut out = Vec::with_capacity(self.pools.len() * 6 + 8);
        for global_str in [
            "SysvarC1ock11111111111111111111111111111111",
            "ADyA8hdefvWN2dbGGWFotbzWxrAvLW83WG6QCVXvJKqw",
            "5PHirr8joyTMp9JMm6nW7hNDVyEYdkzDqazxPD7RaTjx",
        ] {
            if let Ok(pk) = global_str.parse::<Pubkey>() {
                out.push(pk);
            }
        }
        for p in &self.pools {
            out.push(p.pool_pk);
            if let Some(va) = p.vault_a {
                out.push(va);
            }
            if let Some(vb) = p.vault_b {
                out.push(vb);
            }
            if let Some(cfg) = p.amm_config {
                out.push(cfg);
            }
            match p.dex {
                ExecutableDex::RaydiumClmm => {
                    let (ext, _) = Pubkey::find_program_address(
                        &[b"pool_tick_array_bitmap_extension", p.pool_pk.as_ref()],
                        &p.program_id,
                    );
                    out.push(ext);
                }
                ExecutableDex::MeteoraDlmm => {
                    let (ext, _) = Pubkey::find_program_address(
                        &[b"bitmap", p.pool_pk.as_ref()],
                        &p.program_id,
                    );
                    out.push(ext);
                }
                ExecutableDex::PumpSwap => {
                    const WSOL_MINT: Pubkey =
                        Pubkey::from_str_const("So11111111111111111111111111111111111111112");
                    const USDC_MINT: Pubkey =
                        Pubkey::from_str_const("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v");
                    out.push(p.token_a_mint);
                    if p.token_b_mint != WSOL_MINT && p.token_b_mint != USDC_MINT {
                        out.push(p.token_b_mint);
                    }
                }
                _ => {}
            }
            out.extend_from_slice(&p.prewarmed_arrays);
        }
        out.sort_unstable();
        out.dedup();
        out
    }
}

/// Lock-free `ArcSwap` handle shared between Module A (`GraphCurator`) and Module B (`solve_and_build_v0`).
pub type SharedPoolUniverse = Arc<ArcSwap<PoolUniverse>>;

pub fn new_shared_pool_universe() -> SharedPoolUniverse {
    Arc::new(ArcSwap::from_pointee(PoolUniverse::default()))
}

/// Unified `0-ULP` in-memory pool state (zero `f64`).
#[derive(Debug, Clone)]
pub enum PoolStateEnum {
    Core(Arc<ExactPool>),
    PumpSwap(PumpSwapPool),
    Unready,
}

/// Exact integer leg quantities resolved at `q*`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResolvedLegInt {
    pub pool_id: u16,
    pub a_to_b: bool,
    pub input_mint: Pubkey,
    pub output_mint: Pubkey,
    pub amount_in_raw: u64,
    pub expected_out_raw: u64,
    pub min_out_raw: u64,
}

/// Pure-integer (`0-ULP`, `0` float) resolved arbitrage / backrun opportunity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArbOpportunity {
    pub opportunity_id: u64,
    pub detect_slot: u64,
    pub borrow_mint: Pubkey,
    pub flash_borrow_raw: u64,
    pub kamino_fee_raw: u64,
    pub expected_out_raw: u64,
    pub gross_profit_raw: u64,
    pub base_tx_fee_lamports: u64,
    pub partner_rebate_lamports: u64,
    pub relay_tip_lamports: u64,
    pub net_profit_raw: u64,
    pub calibrated_cu_limit: u32,
    pub priority_micro_lamports: u64,
    pub use_own_wsol: bool,
    pub complexity: RouteComplexityClass,
    pub legs: SmallVec<[ResolvedLegInt; 4]>,
}

/// Outbound OFA submission mode (Module C Dual-Mode).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OfaSubmissionConfig {
    FullAtomicCapture {
        rev_recv_address: Pubkey,
        priority_micro_lamports: u64,
    },
    BackrunOnlySignal {
        rev_recv_address: Pubkey,
    },
}

/// Partner bid / revenue-sharing policy (100% integer basis points: `10_000 == 100%`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum B2bBidPolicy {
    /// Kolibrio / Harmonic / FlowBack sealed auction calibrated by `RouteComplexityClass`.
    SealedCalibrated {
        rebate_bps_by_class: [u16; 4],
        revshare_recipient: Pubkey,
    },
    /// FLOWRA 200ms Open Orderflow Auction where rival bids are visible inside the cycle.
    VisibleOutbid {
        current_best_bid_lamports: u64,
        min_increment_lamports: u64,
        max_rebate_bps: u16,
        revshare_recipient: Pubkey,
    },
    /// Frankfurt Tx Senders (Astralane/NextBlock/0slot) & Tier-2 TG bots fixed bilateral split (e.g. 8000 = 80%).
    FixedBilateral {
        partner_rebate_bps: u16,
        revshare_recipient: Pubkey,
    },
    /// Self-originating Long-Tail arbitrage sent privately through an OFA endpoint.
    SelfOriginatingOfa(OfaSubmissionConfig),
}

/// Event trigger passed into `solve_and_build_v0`.
#[derive(Debug, Clone)]
pub enum EvalTrigger<'a> {
    /// Differential Geyser `AccountUpdate` on a curated `Mint`.
    MintUpdated {
        mint: Pubkey,
        policy: B2bBidPolicy,
    },
    /// Pre-block client swap received on a B2B WebSocket (Kolibrio / Flowra / Senders / TG Bots).
    PreBlockClientSwap {
        client_tx_bytes: &'a [u8],
        policy: B2bBidPolicy,
    },
    /// Already-decoded pre-block client swap batch (eliminates redundant Shred decode).
    PreBlockDecodedSwap {
        batch: &'a crate::client_tx_decoder::DecodedClientSwapBatch,
        policy: B2bBidPolicy,
    },
}

impl<'a> EvalTrigger<'a> {
    #[inline]
    pub fn policy(&self) -> B2bBidPolicy {
        match self {
            Self::MintUpdated { policy, .. }
            | Self::PreBlockClientSwap { policy, .. }
            | Self::PreBlockDecodedSwap { policy, .. } => *policy,
        }
    }

    #[inline]
    pub fn is_preblock_shred(&self) -> bool {
        matches!(
            self,
            Self::PreBlockClientSwap { .. } | Self::PreBlockDecodedSwap { .. }
        )
    }
}

/// Signed V0 transaction verified `<= 1232` bytes and `<= 64` Agave account locks.
#[derive(Debug, Clone)]
pub struct SignedV0Payload {
    pub raw_tx_bytes: Vec<u8>,
    pub base64_tx: String,
    pub signature_b58: String,
    pub opportunity: ArbOpportunity,
}
