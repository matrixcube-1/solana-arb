# SESSION HANDOFF — Solana DEX Arbitrage Bot

**Copier-coller au début de la prochaine session :**

> Nous travaillons sur le bot d'arbitrage Solana DEX dans `C:\Workspace\solana-arb\`. **364 tests PASS**, 11 crates Rust + main.rs, Phase 1 ✅ (P1.1-P1.7) et Phase 2 ✅ (P2.1-P2.4) TERMINÉES. Instance Frankfurt Ubuntu RT RUNNING (i-0ecf43c3ededd255e @ 18.199.22.32). **Build:** `cargo build --release --workspace` sur l'instance (prérequis: Rust + libssl-dev + libudev-dev). Features: `grpc/quic` (arb-network), `highs` (arb-solver), `solana` (arb-executor). Prochain : build, wallet devnet, test gRPC live, devnet, mainnet.

---

## ÉTAT : 364 tests PASS, 0 failure, clippy 0 errors | Phase 1 ✅ & Phase 2 ✅ COMPLÈTES

### Workspace : `C:\Workspace\solana-arb\` (41 fichiers .rs)

```
Crate            Tests  Contenu
arb-config         12   AppConfig + 64 tokens (6 tiers T1-T5) + constantes vérifiées
arb-metrics         9   Prometheus metrics crate (cycles, TX, PnL, latence)
arb-math           20   CPMM F1-F4 + SlippageModel F17-F22 + VWAP + fee clamp F11/F20
arb-graph          21   W matrix F6-F9 + Snapshot G1 + Pipeline G2-G3 (flash fee F3)
arb-tropical        6   Max-plus W²..W⁸, L=3..8, rayon parallel, path reconstruct
arb-solver          7   MILP C1-C8 via good_lp (minilp Windows / highs Linux)
arb-network        14   gRPC stub/real + HTTP + Jito sendBundle/sendTransaction + tip_oracle
arb-gate           16   9 pre-trade checks (AMM-mode F16) + RiskManager (F4 breakeven)
arb-executor       47   RouteMapper + TxBuilder + Keypair + ProductionTxPlan
                        + I1 kamino_flash (borrow/repay IX)
                        + I2 dex_router_cpi (SwapArgs Borsh, Anchor discriminator)
                        + I4 tx_compiler (Keypair, blockhash, V0 compile, sign, base64)
arb-dex-parsers    26   Raydium V4/CLMM/CPMM, Orca, Meteora DLMM/Pools, PumpSwap, SPL Token (7 parsers)
arb-rt              4   RHEL RT (Linux) / no-op (Windows)
main.rs             —   Orchestrateur bout-en-bout (gate F16, rate limit F5, balance F6)
Tests:
  integration.rs        23   Pipeline wiring inter-modules
  pre_deploy_audit.rs   34   Architecture + config + sécurité
  production_readiness.rs 37 Dual-region + program IDs + relay + tip
  trading_flow_audit.rs  26  Prix, volume, frais, cycles, slippage, profit E2E
  flaw_verification.rs   19  Chaque fix F1-F20 vérifié individuellement
Configs:
  config.toml            Default (dry_run=true)
  config_tokyo.toml      Tokyo RHEL RT (Jito primary, AllenHark disabled)
  config_frankfurt.toml  Frankfurt RHEL RT (AllenHark QUIC primary + Jito backup)
Docs:
  STATUS.md              364 tests, Phase 1 & 2 complètes, prêt pour Frankfurt
  ETAT_COMPLET.md        Architecture complète + ce qui manque (B1-B5, H1-H8)
  Frankfurt_Ubuntu_RT/   Instance AWS prête (i-0ecf43c3ededd255e, 18.199.22.32)
  NO_DEGRADATION_REPORT.md   Validation no-degradation Phase 2
```

---

## 13 FAILLES CORRIGÉES

| Fix | Description | Fichier |
|-----|-------------|---------|
| F1+F2 | PnL réaliste: gamma inclut tip 50% du profit | pipeline.rs:59 |
| F3 | Beta inclut Kamino flash fee 9bps (+0.0009) | pipeline.rs:54 |
| F4 | Breakeven (pnl=0) n'est PAS un failure | risk_manager.rs:56 |
| F5 | Rate limit 1 bundle/sec (Jito) | main.rs:189-196 |
| F6 | Balance check >= tip+gas avant envoi | main.rs:199-203 |
| F7+F17 | unwrap_or_default sur SystemTime (pas de panic) | risk_manager.rs:91, snapshot.rs:125 |
| F11+F20 | fee_rate.clamp(0.0, 0.5) dans TOUTES les fonctions math | amm_math.rs:29,61,75 |
| F16 | Gate AMM-mode (min_levels=0, min_wall=0, empty book bypass) | main.rs:166-186, pre_trade.rs:100-137 |
| F18 | No depth info = exclude cycle (was 0.01 fallback) | pipeline.rs:74 |
| Clippy | Dead code removed (identical if blocks) | solana_tx.rs:178 |

## PROGRAM IDS VÉRIFIÉS

| Programme | ID Mainnet |
|-----------|-----------|
| **Kamino Lend** | `KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD` |
| **Kamino Staging** | `SLendK7ySfcEzyaFqy93gDnD3RtrpXJcnRwb6zFHJSh` |
| **Kamino Market** | `7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF` |
| **DEX Router V1** | `6m2CDdhRgxpH4WjvdzxAYbGxwdGUz5MziiL5jek2kBma` |
| **borrowIxIndex** | 2 (après ix[0] compute_limit + ix[1] compute_price) |

## DÉPLOIEMENT DUAL-REGION

| Région | Jito Endpoint | Shred | AllenHark |
|--------|--------------|-------|-----------|
| **Tokyo** | `tokyo.mainnet.block-engine.jito.wtf` | `202.8.9.160:1002` | disabled |
| **Frankfurt** | `frankfurt.mainnet.block-engine.jito.wtf` | `64.130.50.14:1002` | `relay.allenhark.com:4433` (0.1ms) |

---

## CE QUI RESTE — Par Priorité

### ✅ PHASE A — CODE ÉCRIT (compile Windows stubs, real avec features sur RHEL)
- **I1** ✅ : `kamino_flash.rs` — flash_borrow_ix + flash_repay_ix (11 accounts, discriminator, borrowIxIndex=2)
- **I2** ✅ : `dex_router_cpi.rs` — SwapArgs Borsh, 7 DexTypes, Anchor discriminator, pool accounts
- **I3** ✅ : `grpc_stream.rs` — real Yellowstone gRPC (cfg(feature="grpc")), deps via git on Linux
- **I4** ✅ : `tx_compiler.rs` — Keypair::from_bytes, blockhash, V0 compile, sign, base64
- **DEPLOY** ✅ : `DEPLOY_RHEL.md` — Instructions complètes pour RHEL RT + systemd

**Reste pour RHEL :** `cargo build --release --features "arb-executor/solana,arb-network/grpc"`
(Nécessite yellowstone-grpc-proto/client via git + solana-sdk version alignment)

### 🟡 PHASE B — Pré-live (~3 jours)
- Créer wallet : `solana-keygen new -o arb-wallet.json` + 0.1 SOL
- Test devnet avec Kamino Staging
- `cargo audit` (CVE dependencies)
- `cargo +nightly miri test -p arb-math`

### 🟢 PHASE C — Optimisation
- F8/F14 : Cycle dedup
- I17 : TX simulation avant envoi
- Monitoring Discord/Telegram
- Prometheus metrics
- Token registry 49→500

### 7 FAILLES NON CORRIGÉES (risque accepté)
- F8/F14 : Cycle dedup (risque moyen)
- F9 : W³ gaspillé pour L=5 (mineur, optimisation)
- F10 : CU sans ATA count (partiel)
- F12 : u64 as f64 precision (très rare)
- F13 : Shared pool depth (complexe)
- F15 : Clone perf (optimisation RHEL)
- F19 : Timeout scan (mineur)

---

## COMMANDES DE VÉRIFICATION

```bash
cd C:\Workspace\solana-arb
cargo test --workspace                    # 293 PASS attendus
cargo test --test flaw_verification       # 19 PASS attendus
cargo test --test production_readiness    # 37 PASS attendus
cargo clippy --workspace                  # 0 errors, ~4 style warnings
cargo audit                               # CVE check (premier lancement = lent)
cargo +nightly miri test -p arb-math      # UB check (nightly requis)

# Sur RHEL (avec features):
cargo build --release --features "arb-executor/solana,arb-network/grpc"
```
