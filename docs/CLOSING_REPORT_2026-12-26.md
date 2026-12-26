# Solana Arb — Rapport de Clôture & Bilan Flash-Loan (2026-12-26)

Clôture propre de la campagne de pré-production / canaris live Francfort Pure-ERPC, avec :
1. Livraison et vérification complète des correctifs structurels **6 DEX + SBPFv3 (`litesvm 0.18.5`) + GeckoTerminal PumpSwap** (`origin/main @ 46821b7`).
2. Liquidation on-chain intégrale (Pinocchio Router v3, 2 ALTs, ATAs WSOL/USDC) et **rapatriement de `0,248788320 SOL` (`99,515 %` des `0,25 SOL`)** vers `5EH6qM4b3mqW2WnagpakTj4YJgyVUCKiJFqr6GoDY6Fe`.
3. Verdict économique et architectural factuel sur l'arbitrage par flash loan sur Solana Mainnet.

> **Invariant sécurité** : aucune adresse IP serveur, mot de passe, clé API ou clé privée ne figure dans ce document ni dans le dépôt.

---

## 1. Chaîne de commits livrés sur `main`

| Commit | Objet |
|---|---|
| `bbeaad7` | Propagation exacte du flux DAG split JUP6 + warm-up LiteSVM au boot (`360–403 µs`) — élimination à 100 % des faux candidats JUP6 |
| `214e7c9` | Correctif pollution ALTs PumpSwap (`235 / 452` slots Token-2022 supprimés), calibration micro-EV+ SWQoS (`tier_min_prio = 5 000 L`, `min_net_profit_usdc = 0.0005`), correctif `leader_schedule` EU (`+5,4 à +8,3 %` de slots) et filtrage curator non-DLMM |
| `02432e7` | Réconciliation post-LiteSVM `p90` fail-closed, parité v0/v1 `net_profit_raw`, décodeur JUP6 hub-bridge 2-step durci, backoff RPC 60 s et compteurs de rejet par gate (`shred_rej_*`, `shred_top_rej_gross`) |
| `7e42905` | Upgrade `crates/arb-svm-sim` de `litesvm 0.6.1` vers **`litesvm 0.18.5` (Agave 4.3.2, sBPF v3 `e_flags=3` & Transaction v1 natifs)**, réactivation du profil **6 DEX (`meteora_dlmm`)** et ajout du flux **GeckoTerminal PumpSwap** (`pages 1..=5`, jusqu'à +100 pools actifs) |
| `46821b7` | Synchronisation `Cargo.lock` complet vérifié SHA-256 pour `--locked` |

### Vérifications Linux Francfort (`46821b7`)
- **Tests unitaires & E2E (`--locked --features solana`)** : **275 / 275 PASS** (`arb-svm-sim` 21/21 incluant le chargement réel de `Meteora DLMM` SBPFv3 `1,77 Mo` et de `Pinocchio Router v3` `14,3 Ko`, `pinocchio_router_sbpf_e2e` v0 & v3, `arb-graph-curator` 18/18, `arb-b2b-engine` 80/80, `arb-network` 107/107, `frankfurt_b2b_engine` 47/47).
- **Audit formel (`chain_audit --z3 --dynamite --strict`)** : **E1..E10 PASS (`P0=0 P1=0 P2=0`)**, **10 / 10 `BOUNDED_PROVEN`**, **42 / 42 mutants Dynamite tués (100,0 %)**.
- **Binaire release** : `0` instruction `vpmadd52`, capabilities RT (`cap_net_admin,cap_ipc_lock,cap_sys_nice=ep`), `--check-only PASS` sur le profil 6-DEX.

---

## 2. Comptabilité on-chain & preuves de rapatriement (`0,25 SOL`)

- **Wallet opérationnel (source)** : `7gypFqAHrMtvHCjmYv7oY1fWrKrtt8koU3iG5cCUaJmh`
- **Compte de destination** : `5EH6qM4b3mqW2WnagpakTj4YJgyVUCKiJFqr6GoDY6Fe`

| Étape | Objet / Compte | Montant (lamports) | Signature Solana Mainnet |
|---|---|---:|---|
| 1 | Désactivation ALT #1 (`E33UNBNztu9XmGdRDCFuoTMpCRTd41YFH4rTmBdm5VEr`, slot `486321145`) | −5 000 | `2uxcZ352X6Bh7SUsfLLuBpeYgoUF5YRMUZgkK3mprXyHftdSKDxKDo2arGctXeai4x1hqvS1Bc2zh8TH1tceLJHR` |
| 2 | Désactivation ALT #2 (`DWXSxF8nu3CW8rpuKEXzcGrrJrk2cLsBkUWZfKVJpJo8`, slot `486321147`) | −5 000 | `pJCLbC2TWSC3vfu3S5rT4YJcApig1xcL4ZUFcautyc8YQiFfVag7YNWVvB3TiNCujcgvnav5vq3Hkq8ZwnQ5Fni` |
| 3 | Clôture `Pinocchio Router v3` (`8aMe8dqx9yaikk6TfJwg26UQxw7HkNNuD8gP3xjMn3Po`) | +37 216 475 (−5 000) | Programme fermé (`ProgramData HNks7aqB…` drainé ; `422 300 L` non récupérables par protocole BPF Loader) |
| 4 | Clôture ATA WSOL (`BHnFZ82WjGoToECqTANPDTPpiGjn2wGHDiwEXPmZPRim`) | +45 000 000 (−5 000) | `2tKdspx5HAN2sm18E7qJXRx8HwCidr65y5nF1ejzLftdVm3kfraw1gti1JRpvMaZCcgsXqGoushubddnTfRc8A13` |
| 5 | Clôture ATA USDC (`8u27xJLUXB3bbTMBMTszvr9vqwxxqp1J1HZBwJwwTHNJ`) | +754 475 (−5 000) | `5BDXMDZXXyTdZF2Zp4LqEQnDYgekevedvxHnTYMfhHSDAV5CGZzLqPdowG2LHCEkadHBtdwyMxHi66HezMszBV6G` |
| 6 | Clôture définitive ALT #1 (après > 512 slots, slot `486322366`) | +21 568 200 (−5 000) | `4XaoDxG5P6aco8gNJsd6pXd47wfgeeuz1cD18roHsxZ5Xgxo8yxFxdd9Xa9jtUCNewfs8i69sCbYYBe2XVMYFJEE` |
| 7 | Clôture définitive ALT #2 (après > 512 slots, slot `486322366`) | +16 624 200 (−5 000) | `58gPnU1QjcrVCPsckCv28sSFnsDVNhRhD8ZxDLH9TJcAm9bd8hyVrUddDoSqZEA7SwwZRkuEwArb1bHyYFZUj4ZY` |
| 8 | **Virement intégral (`ALL`) vers `5EH6qM4b…oDY6Fe`** | **+248 788 320** (−5 000) | **`4eBK2Hb9UwGTS7Xth8bSTNdGJU9NJGzAsPspHi6nijWvW3fGoPThroVdCCQtqt4Taa4itNqUSCNM7FDJu9uqzzjW`** |

### Bilan financier on-chain final
- **Capital initial déposé** : `250 000 000 L` (`0,250000000 SOL`)
- **Capital rapatrié sur `5EH6qM4b3mqW2WnagpakTj4YJgyVUCKiJFqr6GoDY6Fe`** : **`248 788 320 L` (`0,248788320 SOL`, soit `99,515 %`)**
  - Solde destination avant virement : `25 358 873 L` (`0,025358873 SOL`)
  - Solde destination après virement : **`274 147 193 L` (`0,274147193 SOL`)**
- **Coût net total sur toute la campagne** (déploiement Pinocchio v3, 4 canaris live Mainnet, 2 ALTs, ATAs et liquidation complète) : **`1 211 680 L` (`0,001211680 SOL`)**
- **Reliquat sur `7gypFqAHrMtvHCjmYv7oY1fWrKrtt8koU3iG5cCUaJmh`** : **`0 L` (`0,000000000 SOL`)**, `0` compte SPL Token, `0` Token-2022, `0` ALT active, `0` buffer BPF.

---

## 3. Verdict factuel sur l'arbitrage Solana par Flash Loan

1. **Pourquoi le lancement a sorti 0 PnL** : la sonde 1-lamport sur le dry-run 5-DEX (`02432e7`) a mesuré `shred_top_rej_gross = 0 L` sur `4 345` swaps EU valides (`99,28 %` de flux non-retail sur Orca/Raydium matures), car `Meteora DLMM` était coupé et `PumpSwap` bridé à 33 pools (alors que nos scans Mainnet live montrent **PumpSwap = 67,2 %** des hits AMM et **DLMM + DAMM v2** dans la majorité des arbs cycliques).
2. **Handicap structurel du 100 % Flash-Loan Kamino sur les spreads courants** : sur 12 arbs cycliques réels observés on-chain, **12 / 12 utilisaient du capital propre** (`70 765` à `84 359` CU, frais `5 000 L` + tips Jito conditionnels `1 782–2 207 L`). Un flash loan Kamino consomme `185k–225k CU` (**2,0× à 2,6× de pénalité de priorité** sur le PrioGraph Agave à frais égaux) et subit en All-Pay SWQoS 100 % des frais sur chaque course perdue.
3. **Positionnement réel du Flash Loan Kamino** : viable uniquement en **mode hybride** (capital propre Own-WSOL `5–50+ SOL` en `< 100k CU` pour les arbs quotidiens + Flash Loan Kamino déclenché uniquement sur les grosses dislocations `>= 500k L` / emprunts `5–500 SOL`), sur une couverture complète incluant `PumpSwap + Meteora DLMM + Meteora DAMM v2`.
