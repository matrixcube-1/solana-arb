# SOLANA DEX ARBITRAGE — Architecture Modulaire Complète

## Sources Analysées

| Source | Localisation | Lignes | Qualité |
|--------|-------------|--------|---------|
| V1 - Skeleton | `Implémentation en Rust.rs` L1-1050 | ~1050 | ❌ todo!() partout |
| V2A - quantum_solana | `Implémentation en Rust.rs` L1330-1630 | ~300 | ❌ Math fausse |
| V2B - golden-road v2.0 | `Implémentation en Rust.rs` L1637-4900 | ~3260 | ⚠️ API HiGHS inventée |
| V2C - SolanaArbitrageConfig | `Implémentation en Rust.rs` L4937-5845 | ~900 | ❌ Syntax errors |
| V2D - Flash Loan MILP | `Implémentation en Rust.rs` L5900-6265 | ~365 | ❌ Rust invalide |
| V3 - Production RT+YS | `Implémentation en Rust.rs` L6268-9100 | ~2830 | ⚠️ 4 bugs critiques |
| V3-DEX Parsers | `Implémentation en Rust.rs` L10035-13071 | ~3036 | ✅ Excellent |
| Formule Math | `Quanti Arbitrage DEX/Formule math/` | 628 | ✅ Meilleure math |
| Network | `Quanti Arbitrage DEX/Network/` | 766 | ✅ Zéro bug |

---

## Arbre des Modules — Vision Finale

```
solana-arb-workspace/
│
├── Cargo.toml                          # [workspace]
├── config.toml                         # Configuration runtime
├── proto/geyser.proto                  # Yellowstone gRPC proto
├── build.rs                            # tonic-build pour proto
│
│   ┌─────────────────────────────────────────────────────────────┐
│   │              COUCHE 0 — FONDATIONS (zéro dépendance)       │
│   └─────────────────────────────────────────────────────────────┘
│
├── crates/
│   ├── arb-config/                     # MODULE 01
│   │   ├── Cargo.toml                  # serde, toml
│   │   └── src/
│   │       └── lib.rs                  # AppConfig, toutes les sous-configs
│   │                                   # SOURCE: Network/config.rs + V3/config.rs
│   │                                   # BUGS: 0
│   │
│   ├── arb-math/                       # MODULE 02
│   │   ├── Cargo.toml                  # thiserror (rien d'autre)
│   │   └── src/
│   │       └── lib.rs                  # cp_amount_out, cp_log_rate,
│   │                                   # cp_log_rate_approx, amm_slippage_bps
│   │                                   # NEG_INF constant
│   │                                   # + #[cfg(test)] mod tests
│   │                                   # SOURCE: Formule math/amm_math.rs
│   │                                   # BUGS: 0 — TESTS INCLUS
│   │
│   │   ┌─────────────────────────────────────────────────────────┐
│   │   │           COUCHE 1 — RÉSEAU (dépend de 01)             │
│   │   └─────────────────────────────────────────────────────────┘
│   │
│   ├── arb-network/                    # MODULE 03
│   │   ├── Cargo.toml                  # tonic, reqwest, tokio, prost
│   │   └── src/
│   │       ├── lib.rs                  # pub mod + réexports
│   │       ├── grpc_stream.rs          # Yellowstone gRPC client
│   │       │                           # reconnexion exponentielle
│   │       │                           # TrySendError::Full = drop
│   │       │                           # TrySendError::Closed = stop
│   │       ├── http_client.rs          # Client HTTP2 poolé (OKX/Jupiter)
│   │       ├── jito_submitter.rs       # Bundle submission Jito
│   │       │                           # guard is_empty() avant modulo
│   │       └── pool_update.rs          # struct PoolUpdate
│   │                                   # SOURCE: Network/network.rs
│   │                                   # BUGS: 0
│   │
│   ├── arb-dex-parsers/                # MODULE 04
│   │   ├── Cargo.toml                  # solana-sdk, bs58
│   │   └── src/
│   │       ├── lib.rs                  # trait DexParser + DexRegistry
│   │       │                           # read_pubkey, read_u64, read_u128
│   │       ├── raydium_v4.rs           # 752 bytes layout, fee_num/den
│   │       ├── raydium_clmm.rs         # Concentrated liq, sqrt_price_x64
│   │       ├── raydium_cpmm.rs         # Constant product newer
│   │       ├── orca_whirlpool.rs       # 653 bytes, fee hundredths-of-bip
│   │       ├── meteora_dlmm.rs         # Bin-based, active_id + bin_step
│   │       ├── meteora_pools.rs        # Standard CP pools
│   │       ├── saber.rs               # StableSwap, amp factor
│   │       ├── fluxbeam.rs            # Token-2022 compatible
│   │       └── spl_token.rs           # Vault balance parser (165 bytes)
│   │                                   # SOURCE: V3 lignes 10035-13071
│   │                                   # BUGS: 0
│   │
│   │   ┌─────────────────────────────────────────────────────────┐
│   │   │        COUCHE 2 — CERVEAU (dépend de 01, 02)           │
│   │   └─────────────────────────────────────────────────────────┘
│   │
│   ├── arb-graph/                      # MODULE 05
│   │   ├── Cargo.toml                  # ndarray, arb-math
│   │   └── src/
│   │       └── lib.rs                  # build_log_matrix()
│   │                                   # EdgeInfo {log_rate, dex, pool_ref,
│   │                                   #   edge_type, fee_rate, reserve_in}
│   │                                   # GraphBuildResult {w, edge_types,
│   │                                   #   edge_info, mints, n}
│   │                                   # Direct edges (keep best rate)
│   │                                   # Synthetic edges (guard NEG_INF+1.0)
│   │                                   # SOURCE: Formule math/graph_builder.rs
│   │                                   # BUGS: 0
│   │
│   ├── arb-tropical/                   # MODULE 06
│   │   ├── Cargo.toml                  # ndarray, rayon, arb-math
│   │   └── src/
│   │       └── lib.rs                  # TropicalScanner
│   │                                   #   .scan(w, coins, l_min, l_max)
│   │                                   #   .reconstruct(hub, l)
│   │                                   # tropical_mul(a, b) -> (C, P)
│   │                                   # Cached powers W²..W⁸
│   │                                   # Parent matrices for path rebuild
│   │                                   # CycleCandidate {hub, length, path,
│   │                                   #   log_profit, roi_pct, coins}
│   │                                   # SOURCE: Formule math/tropical_scanner.rs
│   │                                   # BUGS: 1 — DATA RACE dans par_iter
│   │                                   #   FIX: utiliser buffer local par ligne
│   │
│   ├── arb-solver/                     # MODULE 07
│   │   ├── Cargo.toml                  # good_lp = {features=["highs"]}
│   │   └── src/
│   │       └── lib.rs                  # solve_mip(candidates, budget,
│   │                                   #   max_simul, min_profit, lat_budget)
│   │                                   # CycleInput {id, alpha, beta, gamma,
│   │                                   #   depth, latency_ms, path}
│   │                                   # SolverResult {cycles, status, time_ms}
│   │                                   # Contraintes: C1(budget), C2(big-M),
│   │                                   #   C3(max simul), C8(latency)
│   │                                   # SOURCE: Formule math/highs_solver.rs
│   │                                   # BUGS: 0 — API good_lp correcte
│   │
│   │   ┌─────────────────────────────────────────────────────────┐
│   │   │      COUCHE 3 — EXÉCUTION (dépend de 01, 02, 03)      │
│   │   └─────────────────────────────────────────────────────────┘
│   │
│   ├── arb-gate/                       # MODULE 08
│   │   ├── Cargo.toml                  # arb-math, arb-config
│   │   └── src/
│   │       ├── lib.rs                  # pub mod
│   │       ├── pre_trade_gate.rs       # GateVerdict {go, reason, net_pnl}
│   │       │                           # check_cycle(route, pnl, qty, risk)
│   │       │                           # Validations: liquidity, slippage,
│   │       │                           #   freshness, compute units
│   │       └── risk_manager.rs         # RiskManager {balance, pnl,
│   │                                   #   consecutive_failures, cooldown}
│   │                                   #   record_cycle(pnl, new_balance)
│   │                                   #   can_trade() -> bool
│   │                                   #   win_rate_pct() -> f64
│   │                                   # SOURCE: V3/pre_trade_gate.rs +
│   │                                   #   V3/risk_manager.rs
│   │                                   # BUGS: 0
│   │
│   ├── arb-executor/                   # MODULE 09
│   │   ├── Cargo.toml                  # solana-sdk, arb-network, arb-config
│   │   └── src/
│   │       └── lib.rs                  # Executor {keypair, jito_tip, okx_url}
│   │                                   # execute(route_mints, amount, slippage)
│   │                                   #   1. get_router_instructions()
│   │                                   #   2. add compute budget + tip
│   │                                   #   3. compile V0 message
│   │                                   #   4. sign + submit via Jito
│   │                                   # ExecError enum
│   │                                   # SOURCE: Formule math/execution.rs
│   │                                   # BUGS: 2 — router stub + blockhash
│   │
│   │   ┌─────────────────────────────────────────────────────────┐
│   │   │        COUCHE 4 — ORCHESTRATION (dépend de tout)       │
│   │   └─────────────────────────────────────────────────────────┘
│   │
│   └── arb-rt/                         # MODULE 10
│       ├── Cargo.toml                  # libc, nix, num_cpus
│       └── src/
│           └── lib.rs                  # init_rt(config) — mlockall,
│                                       #   prefault stack, disable THP
│                                       # pin_thread_to_cpu(cpu)
│                                       # set_sched_fifo(priority)
│                                       # setup_rt_thread(name, cpu, prio)
│                                       # SOURCE: V3/rt_runtime.rs
│                                       # BUGS: 0 (Linux only)
│
└── src/                                # BIN CRATE — solana-arb
    └── main.rs                         # Cerveau orchestrator
                                        # 1. Load config
                                        # 2. Init RT (optional)
                                        # 3. Bootstrap scanner (DexScreener)
                                        # 4. Start Yellowstone stream
                                        # 5. Main loop:
                                        #    - drain_updates()
                                        #    - build_snapshot()
                                        #    - build_log_matrix()
                                        #    - tropical_scan(L rotating)
                                        #    - solve_mip(candidates)
                                        #    - pre_trade_gate()
                                        #    - execute() or log_nogo()
                                        #    - record_result()
                                        # 6. Status log every N ticks
                                        # SOURCE: Formule math/main.rs + V3/main.rs
```

---

## Tableau de Dépendances entre Modules

```
                    ┌──────────┐
                    │ 01-CONFIG│
                    └────┬─────┘
                         │ used by everyone
         ┌───────────────┼───────────────────────┐
         │               │                       │
    ┌────▼────┐    ┌─────▼─────┐           ┌─────▼─────┐
    │02-MATH  │    │03-NETWORK │           │10-RT      │
    │(pure fn)│    │(async I/O)│           │(Linux)    │
    └────┬────┘    └─────┬─────┘           └───────────┘
         │               │
    ┌────┼────┐          │
    │    │    │          │
┌───▼┐ ┌▼──┐ ┌▼───┐     │
│ 05 │ │06 │ │ 07 │     │     04-DEX-PARSERS
│GRAF│ │TRO│ │SOLV│     │     (standalone)
│    │ │PIC│ │ER  │     │
└──┬─┘ └─┬─┘ └──┬─┘     │
   │     │      │       │
   └─────┼──────┘       │
         │              │
    ┌────▼────┐   ┌─────▼─────┐
    │08-GATE  │   │09-EXECUTOR│
    │(validate│   │(Jito+V0TX)│
    └────┬────┘   └─────┬─────┘
         │              │
         └──────┬───────┘
                │
         ┌──────▼──────┐
         │  main.rs    │
         │  CERVEAU    │
         │ (orchestre) │
         └─────────────┘
```

---

## Matrice Croisée : Source → Module

| Module | Meilleure source | Qualité | Bugs | Compile? | Priorité |
|--------|-----------------|---------|------|----------|----------|
| **01-config** | Network/config.rs + V3/config.rs | ✅ | 0 | ✅ Oui | P1 |
| **02-math** | Formule math/amm_math.rs | ✅ | 0 | ✅ Oui + tests | P1 |
| **03-network** | Network/network.rs (entier) | ✅ | 0 | ✅ Oui (stub gRPC) | P2 |
| **04-dex-parsers** | V3 L10035-13071 | ✅ | 0 | ✅ Oui | P2 |
| **05-graph** | Formule math/graph_builder.rs | ✅ | 0 | ✅ Oui | P2 |
| **06-tropical** | Formule math/tropical_scanner.rs | ⚠️ | 1 | ❌ data race | P3 |
| **07-solver** | Formule math/highs_solver.rs | ✅ | 0 | ✅ Oui (good_lp) | P2 |
| **08-gate** | V3/pre_trade + V3/risk_manager | ✅ | 0 | ✅ Oui | P3 |
| **09-executor** | Formule math/execution.rs + Network/jito | ⚠️ | 2 | ⚠️ Stubs | P4 |
| **10-rt** | V3/rt_runtime.rs | ✅ | 0 | ✅ Linux only | P4 |
| **main.rs** | Formule math/main.rs + V3/main.rs | ✅ | 0 | Après tout | P5 |

---

## Ordre de Construction

```
Phase 1 — FONDATIONS (0 dépendances, compilent seuls)
  ├── 01-config     ← fusionner Network/config + V3/config
  ├── 02-math       ← copier Formule math/amm_math.rs tel quel
  └── 04-dex-parsers ← extraire V3 parsers

Phase 2 — COUCHE CALCUL (dépendent de Phase 1)
  ├── 03-network    ← copier Network/network.rs en 4 fichiers
  ├── 05-graph      ← copier Formule math/graph_builder.rs
  ├── 07-solver     ← copier Formule math/highs_solver.rs
  └── 10-rt         ← copier V3/rt_runtime.rs

Phase 3 — COUCHE LOGIQUE (dépendent de Phase 2)
  ├── 06-tropical   ← copier + FIXER data race par_iter
  └── 08-gate       ← extraire V3 gate + risk

Phase 4 — COUCHE EXECUTION
  └── 09-executor   ← fusionner + connecter router réel

Phase 5 — ASSEMBLAGE
  └── main.rs       ← wiring final
```

---

## Bugs à Corriger AVANT Assemblage

| # | Module | Bug | Sévérité | Fix |
|---|--------|-----|----------|-----|
| 1 | 06-tropical | `par_iter` écrit dans `Array2` partagé = data race UB | 🔴 CRITIQUE | Utiliser buffer `Vec<(usize,usize,f64,i32)>` par thread puis merger |
| 2 | 09-executor | `get_router_instructions()` retourne `vec![]` | 🟡 STUB | Implémenter HTTP POST vers Jupiter/OKX |
| 3 | 09-executor | `recent_blockhash = Hash::default()` | 🟡 STUB | Fetch via `RpcClient::get_latest_blockhash()` |

**Total bugs bloquants: 1 seul** (data race tropical). Les 2 autres sont des stubs attendus.
