# MILESTONE — 6 novembre 2026 : exécution par CPI directe, preuve complète sur fork

> **Audience : reprise après pause longue.** Ce document est le compte-rendu
> complet de la session : ce qui a été découvert, construit, prouvé — et ce
> qui reste en suspens au moment de l'écriture. Chaque claim porte sa
> preuve (signature de transaction, sortie de test, ou log).

---

## 1. Ce que cette session a établi — en une phrase

**Le chemin d'exécution a été entièrement remplacé et prouvé on-chain** : le
routeur OKX (le « swap » du pipeline) était un cadavre ; il a été remplacé
par des CPI directes dans chaque programme DEX — les 5 venues swappent
réellement sur le fork, et un cycle flash-loan complet (borrow → 2 swaps →
repay → tip) a landé de façon atomique et profitable sous edge contrôlé.

---

## 2. La découverte pivot : le routeur OKX est mort

Toute la couche `dex_router_cpi` (CPI → `6m2CDdhRgxpH4WjvdzxAYbGxwdGUz5MziiL5jek2kBma`,
routeur OKX Anchor) reposait sur une hypothèse jamais testée on-chain.
Preuve de mort, obtenue sur le fork Surfpool + mainnet :

1. **0 activité depuis ~4 mois** : dernière TX touchant le programme ≈ slot
   436,8 M vs slot courant 466,2 M (~29 M slots).
2. **Programdata fermé** : le compte bytecode (`2tqccyq8…`) n'existe plus
   sur `api.mainnet-beta` — le programme n'a plus de code exécutable.
3. **Test décisif** : une *vraie* instruction `swap` mainnet rejouée
   byte-pour-byte sur le fork produit le même résultat que la nôtre —
   **2 CUs, succès vide, zéro CPI**. Ce n'était jamais notre format.

Conséquence : le swap était un no-op silencieux — les emprunts Kamino
fonctionnaient, le repay échouait faute de fonds swappés, rollback total.
Exactement ce que le PoC devait révéler avant de brûler des frais en canary.

## 3. Ce qui a été construit : `crates/arb-executor/src/dex_cpi/`

Module de CPI directe par venue — chaque builder dérive/résout les comptes
spécifiques au programme depuis les bytes bruts du pool (`pool_data`),
oriente selon input/output mints, et prend `amount_in` + `min_out`
explicites. Un dispatcher (`dex_cpi::real::swap_ix`) choisit la venue par
`pool_program` (le `DexType` est lossy : V4 et CPMM partagent un discriminant
de parsing) et **fail-closed** sur : venue inconnue, `pool_data` absent,
`amount_in == 0` (la convention cascade « utilise tout le solde » du router
est morte avec lui).

| Venue | Programme | Ix / encodage | Accounts | Sig fork |
|---|---|---|---|---|
| Raydium CPMM | `CPMMoo8L…` | `swap_base_input`, disc Anchor | 13 | `3YPQoSDW…` |
| Raydium V4 | `675kPX9M…` | `SwapBaseInV2`, **tag `0x10`, 17 B** | **8** (post-OpenBook) | `53SZHFrH…` |
| Orca Whirlpool | `whirLbMi…` | `swap` Anchor | 11 + 3 tick arrays + oracle PDA | `2tj9wb5cg…` |
| Raydium CLMM | `CAMMCzo5…` | `swap` Anchor | **9 fixes** + remaining `[tick_array, bitmap_ext, …]` | `45vJRE6t…` |
| Meteora DLMM | `LBUZKhRx…` | `swap2` (`414b3f4c…`) | 16 fixes + 3 bin arrays | `2w7t8Qmj…` |

Points de rétro-ingénierie validés contre des TX mainnet réelles (pas
l'IDL seul) : V4 = 8 comptes sans Serum ; CLMM `swap` = 9 comptes fixes
(le layout 13+ est `swap_v2`) ; DLMM `host_fee_in` = le program id DLMM
lui-même (placeholder on-chain), bitmap extension inexistante = même
placeholder ; `__event_authority` PDA = `D1ZN9Wj…`.

## 4. Preuve end-to-end sur le fork

**Cycle complet LANDÉ** — sig `5ZMiTZtFJ2aSdXSw1gBRpYYuYWsq9tNewrsJ3BWFAoaE3mkvPwkCKGaxznFrSQvEYZebVzLjBTWBm8EtSA88gqtL`
(Whirlpool → V4, edge **SYNTHÉTIQUE** = vault wSOL V4 gonflé +5 % via
`surfnet_setAccount`, labellisé comme tel — le mécanisme est ce qui est
prouvé, pas le marché) :

```
Leg0 Whirlpool : 1.000 SOL → 90.207 USDC  (prix réel, non modifié)
Leg1 V4        : 89.0 USDC → 1.0327 SOL   (prix skewé)
Kamino repay   : 1.0009 SOL               (principal + fee 0.09 %)
Profit ATA     : +32.67M lamports wSOL    | Tip 10_000 | Fee 5_000
```

**Les deux épreuves d'honnêteté, toutes deux passées :**
- **Marché honnête** (sans skew) : même cycle → repay rejette
  `insufficient funds` → **rollback atomique total**, seul le fee perdu.
- **`min_return` impossible** : `--min-out 999999999999` → le programme
  Raydium réel rejette `SlippageExceeded` (`custom program error: 0x1e`)
  en simulation — la protection est enforcée par le DEX on-chain.

**Wiring production** : `SelectedCycle.leg_amounts_raw` = chaîne u64 par
leg (re-foldé au sizing exact) → `hot_loop` → `build_tx_plan...` → chaque
`DexRouterSwap` porte son propre montant. `PoolInfo`/`DexRouterSwapAccounts`
portent `pool_data` (bytes depuis `AccountStore`) + `dlmm_bitmap_ext`.

## 5. Résultats chiffrés consolidés

| Métrique | Valeur | Source |
|---|---|---|
| Tests workspace (`--features solana`) | **962 passed / 0 failed** | `cargo test --workspace --no-fail-fast` sur serveur |
| Venues swap-proven sur fork | **5/5** | sigs §3 |
| Cycle flash complet | **landé, atomique** | `5ZMiTZtFJ…` |
| TX size / accounts | 1 184 B / 28 comptes | log poc_fork |
| Révert `min_return` | prouvé (`0x1e` Raydium) | poc_cpmm_swap |
| Edge profit réel mesuré | **inconnu** — replay `--exact` holdout en cours | `~/replay_holdout_exact.json` |

## 6. Ce qui n'est PAS prouvé — honnêteté

- **Viabilité marché** : l'edge du cycle landé est synthétique. La fréquence
  et la taille des edges réels restent **non mesurées** — c'est le replay
  `--exact` sur le holdout `[463040000, 463060000)` qui répond (expérience
  §3.3 de `docs/VIABILITY.md`, verdict A/B en attente).
- **Sizing** : le MILP size toujours à `q = depth` (objectif linéaire) —
  le mur B1. Fix = Task C du `docs/ENGINEER_BRIEFING.md` (resize par
  quotes exactes + runner-up retry).
- **Landing live / win-rate** : jamais mesuré — domaine canary.
- **Token-2022 transfer fees** : non modélisés dans les quotes →
  `min_return` doit rester conservateur sur mints concernés.

## 7. État technique au moment de l'écriture

- `main` @ `db57256`+ — GitHub authoritatif, serveur `185.191.119.28`
  synchronisé (`git reset --hard origin/main` fait — la working copy
  avait des fins de ligne CRLF des scp).
- Fork Surfpool : `systemd-run` unit, `127.0.0.1:8899`, upstream eRPC edge.
- Replay `--exact` holdout : **en cours** (PID dans `ps aux | grep
  release/replay`), sortie `~/replay_holdout_exact.json`, log
  `/tmp/replay_holdout.log` — verdict dans `[replay] DONE …`.
- Restic : snapshot incrémental pris après ce commit (§RUNBOOK 4b).
- Commits de la session : `bda165c` intégration · `76b1c23`/`3f87299`
  CLMM+DLMM · `f030735` tape_kit · `d3c5ca5` purge AllenHark docs ·
  `9972469`/`d4e768f`/`db57256` docs.

## 8. Pour reprendre dans X mois — les 3 premières actions

1. **Lire le verdict du replay** : `cat ~/replay_holdout_exact.json` +
   `grep DONE /tmp/replay_holdout.log` — s'il dit A (edge fantôme) la
   décision stop est déjà argumentée ; s'il dit B, Task C du briefing.
2. `./target/release/poc_cpmm_swap --keypair ~/poc_kp.json --venue <v>
   --pool <p> --amount-in <n>` — re-prouver une venue en 30 s (fork up).
3. `git pull && cargo build --release --features solana` — le flag est
   obligatoire (le stub silencieux a déjà coûté une session).
