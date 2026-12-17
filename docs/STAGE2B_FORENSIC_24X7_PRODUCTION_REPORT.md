# Rapport Forensique & Architectural (`/systematic-debugging`) — Stage-2B Mainnet & Readiness Production 24/7/365

> [!IMPORTANT]
> **Verdict Exécutif — Prêt Go-Production Live 24/7/365 Sans Arrêt : `76 %` (dont `93 %` sur le cœur mécanique, mathématique, on-chain et sécurité du capital)**
> Le moteur d'exécution on-chain (routeur sBPF Pinocchio `4q6eo6obkc5Xe7z5rDihukd8YDrKugsZCvTWJ9vNbcsp`, quoters entiers 0-ULP 6 DEX, flash loan Kamino, fast-path Own-WSOL, `LiteSVM` in-RAM calibré à `+0.71 %..+0.77 %`, filtre Fail-Closed et réconciliateur V1 SIMD-0385 à `0` lamport d'écart) est **validé en conditions réelles Mainnet** avec **`98.76 %`** du capital de test rapatrié (`+0.246908854` SOL sur `5EH6qM4b...`). Ce qui empêche encore le passage à **`100 %` Go-Production 24/7/365 rentable (`PnL > 0`)** n'est plus un bug on-chain, mais **5 énigmes précises d'ingestion pré-bloc ShredStream, de transport QUIC Anycast et d'hygiène démon longue durée**, toutes isolées ligne par ligne ci-dessous.

---

## 1. Synthèse Financière & Bilan Comparatif des 4 Sessions Live Mainnet

### 1.1 Réconciliation On-Chain Complète (`UNEXPLAINED_DELTA = 0 L`)

L'intégralité des mouvements sur l'enveloppe de test de **`0.250000000` SOL (`250 000 000` L)** déposée sur `6PggV6bvGdenWzEk4C98P68MNYQzLp125pJcwBMNcuTN` a été vérifiée et rapatriée à 100 % sur le cold wallet `5EH6qM4b3mqW2WnagpakTj4YJgyVUCKiJFqr6GoDY6Fe` avant extinction du serveur Linux `82.24.88.9` :

| Poste Financier On-Chain | Montant exact (Lamports) | Montant (SOL) | Statut final |
|---|---:|---:|---|
| Dotation initiale de test (`6PggV6...`) | `250 000 000` L | `0.250000000` SOL | Clôturé (`0` L restant) |
| Solde initial cold wallet (`5EH6qM4b...`) | `32 326 263` L | `0.032326263` SOL | Référence avant test |
| Solde final cold wallet (`5EH6qM4b...`) | `279 235 117` L | `0.279235117` SOL | Confirmé finalisé on-chain |
| **Capital net rapatrié (`+98.76 %`)** | **`+246 908 854` L** | **`+0.246908854` SOL** | **Zéro perte de principal** |
| Comptes auxiliaires (`HvaNp3...`, `HrYFbw...`, `8x8yCG...`) | `0` L | `0.000000000` SOL | Tous fermés (`None`) |
| **Coût R&D total (déploiement, ALT, 4 runs Live, sweeps)** | **`-3 091 146` L** | **`-0.003091146` SOL** | **~`0.45 \$` tout compris** |

Sur la dernière session **Stage-2B Live (~10 min, CP1 + CP2/CP3)**, la réconciliation des `23` soumissions (`12` transactions `ERPC SWQOS` confirmées on-chain + `11` bundles Jito publics expirés) donne un écart exact de **`0` lamport** (`176 199 832 -> 174 972 904` L, soit **`-1 226 928` L** consommés uniquement en base fees et priority fees).

### 1.2 Vue Comparative des 4 Sessions sur Francfort (`82.24.88.9`)

| Indicateur Clé | Canary #1 (`4 min`) | Stage-2A Live (`5 min`) | Stage-2B Dry-Run (`3 min`) | Stage-2B CP1 (`4 min`) | Stage-2B CP2/3 (`6.5 min`) |
|---|---:|---:|---:|---:|---:|
| Fenêtre slots | `482303196..283` | `482348975..583` | `4824105xx` | `482413156..882` | `482416616..8417` |
| `geyser_updates` | — | `88 059` | `61 932` | `101 102` | `149 118` |
| `ready_pools` | ~`1 500` | `1 926 / 1 926` | `1 942 / 1 942` | `1 961 / 1 961` | `1 939 / 1 939` |
| `simgate_stale_abort` (`IncompleteState`) | `5 / 12` (`41.7 %`) | **`0`** | **`0`** | **`0`** | **`0`** |
| `alt_misses` (notre ALT V0) | — | `3` | `1` | **`0`** | **`0`** |
| `leader_geo_skips` (Fail-Closed) | `0` (Fail-Open) | `3 324` | `1 586` | `3 457` | `4 613` |
| QUIC `handshake` / `rtt` | — | `65.03 ms` / `44.81 ms` | — (Dry-Run) | **`4.39 ms` / `1.08 ms`** | **`77.49 ms` / `71.93 ms`** |
| `shred_v0_pool_hits` -> `shred_dec` -> `shred_cands` | `0 -> 0 -> 0` | `0 -> 0 -> 0` | `3 529 -> 195 -> 0` | `6 192 -> 101 -> 0` | `3 901 -> 193 -> 0` |
| Tirs `SWQoS` confirmés (`+0` / `+1` / `+2..3`) | `6` (`1 / 2 / 3`) | `4` (`2 / 2 / 0`) | `0` (`0 SOL`) | `5` (`3 / 2 / 0`) | `7` (`4 / 3 / 0`) |
| Fuites `kolibrio_ofa` sur TPU | `0` | `2` (`-13 000` L) | `0` | `0` (coupé) | `0` (coupé) |
| Erreurs Pinocchio inattendues | `0` | `1` (`0x300` 3-hop) | — | `0` (`0x301`/`0x300`) | `0` (`0x301`/`0x300`) |
| PnL / Frais de session | `-208 385` L | `-851 360` L | `0` L (`1` RPC pass) | `-237 895` L | `-989 033` L |

> [!NOTE]
> **Progrès massif validé par les chiffres** : l'ensemble des problèmes de stale state (`IncompleteState`: `41.7 % -> 0 %`), de faux rejets CU (`LiteSVM` vs RPC Mainnet : `+24 % -> +0.71 %..+0.77 %`), d'atterrissages tardifs hors Europe (`+2/+3 slots -> 0 %`), et de fuites Kolibrio (`2 -> 0`) a été **complètement éliminé** dans le code.

---

## 2. Audit Forensique Complet des Logs Stage-2B

### 2.1 Chronique Exacte des 12 Tirs `ERPC SWQOS` Confirmés On-Chain

Données extraites directement de `stage2b_live_10m.log` (PID `414746` pour CP1 puis PID `415532` pour CP2/CP3) :

| # | Slot Détecté -> Atterri (`Delta`) | Route 6 DEX | Capital (`Kamino` / `Own-WSOL`) | Net Estimé (`L`) | `solve_us` / `sim_us` / `quic_us` | `litesvm_cu` -> `cu_limit` (`µL/CU`) | Coût (`L`) & Verdict On-Chain | Signature (début) |
|---:|:---:|---|---:|---:|:---:|---:|---:|---|
| 1 | `482413156 -> 157` (`+1`) | `MeteoraDlmm(ACqACw) -> MeteoraDlmm(8rbPab)` | Kamino `382.1M` | `494 977` | `889 / 2186 / 10 µs` | `163 863 -> 180 250` (`249 653`) | `-50 000` L — `Custom(769)` (`0x301`) | `3ucu3XuNGf...` |
| 2 | `482413160 -> 161` (`+1`) | `MeteoraDlmm(ACqACw) -> PumpSwap(BUMh6Y)` | Kamino `363.2M` | `410 092` | `860 / 1418 / 6 µs` | `178 297 -> 196 127` (`229 443`) | `-50 000` L — `Custom(769)` (`0x301`) | `5hWBU2j5yR...` |
| 3 | `482413317 -> 317` (**`+0`**) | `MeteoraDlmm(8rbPab) -> PumpSwap(BUMh6Y)` | Kamino `440.6M` | `607 875` | `1141 / 1450 / 7 µs` | `193 408 -> 212 749` (`211 516`) | `-50 000` L — `Custom(769)` (`0x301`) | `3sohQ1VcJe...` |
| 4 | `482413662 -> 662` (**`+0`**) | `RaydiumV4(73C74G) -> OrcaWhirlpool(G7Z3j8)` | **Own-WSOL** `44.2M` | `728 311` | `1682 / 690 / 6 µs` | **`83 150 -> 95 000`** (`473 684`) | `-50 000` L — `Custom(768)` (`0x300`) | `2teqw1NF1h...` |
| 5 | `482413882 -> 882` (**`+0`**) | `RaydiumClmm(8sLbNZ) -> Orca(82vnbM) -> Orca(AHTTzw)` | **Own-WSOL 3-hop** `18.7M` | `48 580` | `2158 / 1203 / 9 µs` | `162 922 -> 179 215` (`183 550`) | `-37 895` L — `Custom(768)` (`0x300`) | `3i7eY6nWgq...` |
| 6 | `482416616 -> 616` (**`+0`**) | `PumpSwap(HptCNk) -> MeteoraDlmm(5Bk5Ah)` | Kamino `542.5M` | `2 579 382` | `468 / 2510 / 6 µs` | `191 231 -> 210 355` (`689 310`) | `-150 000` L — `Custom(769)` + **`COOLDOWN_ACTIVE`** | `5RDLujw4GW...` |
| 7 | `482416853 -> 853` (**`+0`**) | `PumpSwap(BUMh6Y) -> MeteoraDlmm(8rbPab)` | **Own-WSOL** `38.0M` | `107 388` | `811 / 1069 / 6 µs` | `129 187 -> 142 106` (`591 340`) | `-89 033` L — `Custom(768)` (`0x300`) | `4RNDgyXNJF...` |
| **8** | `482417352 -> 353` (`+1`) | `PumpSwap(BUMh6Y) -> MeteoraDlmm(ACqACw)` | Kamino `1.954B` | **`1 584 217`** | `635 / 2019 / 6 µs` | `191 148 -> 210 263` (`689 612`) | **`POST-SEND SIM OK` (`192 617` CU)** à `+65.3 ms` mais glisse en `353` (`-150 000` L) | `242Hv7ajWC...` |
| 9 | `482417704 -> 704` (**`+0`**) | `MeteoraDlmm(7o3bfX) -> MeteoraDlmm(FMpqPD)` | Kamino `1.908B` | `1 769 057` | `839 / 1191 / 7 µs` | `157 421 -> 173 164` (`837 356`) | `-150 000` L — `Custom(769)` (`0x301`) | `B8LymbwMiG...` |
| 10 | `482417768 -> 769` (`+1`) | `MeteoraDlmm(ACqACw) -> PumpSwap(BUMh6Y)` | Kamino `1.007B` | `1 343 781` | `496 / 1332 / 6 µs` | `178 300 -> 196 130` (`739 305`) | `-150 000` L — `Custom(769)` (`0x301`) | `4q6WiKpD1o...` |
| 11 | `482417844 -> 845` (`+1`) | `MeteoraDlmm(8rbPab) -> PumpSwap(BUMh6Y)` | Kamino `392.7M` | `1 672 939` | `401 / 1402 / 7 µs` | `193 436 -> 212 780` (`681 455`) | `-150 000` L — `Custom(769)` (`0x301`) | `2heGR6H1dJ...` |
| 12 | `482418417 -> 417` (**`+0`**) | `PumpSwap(HptCNk) -> MeteoraDlmm(5Bk5Ah)` | Kamino `392.9M` | `1 456 385` | `246 / 1364 / 6 µs` | `191 637 -> 210 801` (`687 852`) | `AlreadyProcessed` dès `+125 ms` (`-150 000` L) | `42dNqTdQw9...` |

Ce tableau révèle immédiatement **deux faits techniques majeurs** :
1. **Précision chirurgicale de notre chaîne sBPF + `LiteSVM`** :
   - Sur le tir #4 (`Own-WSOL` `RaydiumV4 -> OrcaWhirlpool`), le coût de calcul est tombé à **`83 150` CU** (`821` octets), permettant d'atteindre `473 684 µL/CU` pour seulement `50 000` L de dépense !
   - Sur le tir #8 (`482417352`), le RPC Mainnet à `+65.3 ms` après l'envoi confirme **`POST-SEND SIM OK`** avec **`192 617` CU** réels contre `191 148` CU estimés par `LiteSVM` en RAM (**`+0.77 %`** d'écart, largement absorbé par notre marge `+10 %` à `210 263` CU).
2. **Preuve directe des deux goulots de latence** :
   - Sur le tir #8, l'opportunité de **`+1 584 217` L** était **encore valide et ouverte dans le bloc `482417352` après que nous ayons tiré**, mais notre paquet QUIC est arrivé trop tard et n'a atterri qu'au slot `482417353` (`+1 slot`) à cause du saut de RTT à `71.93 ms` en CP2 !
   - Sur les tirs atterris à `+0 slot` (`#3`, `#4`, `#6`, `#7`, `#9`, `#12`), notre transaction arrive dans le **dernier quart du bloc** (`tx[322/323]`, `tx[629/644]`, `tx[520/682]`, `tx[264/275]`, `tx[360/398]` vérifiés dans les blocs Stage-2A/2B) parce que le signal provient de **Geyser (`+40..80 ms` de latence post-exécution)** au lieu de **ShredStream (`shred_cands = 0`)**.

### 2.2 Les 11 Tirs Jito Publics Sans UUID (`[OFA SENT]`) & Opportunités Manquées

Sur les `11` soumissions `[OFA SENT]` de Stage-2B (`provider_id = None`, `kol_ok = false`, `jito_ok = true`, sans `JITO_AUTH_UUID`), **`11 / 11` ont expiré silencieusement (`0` L dépensé)**, y compris une dislocation majeure détectée au slot **`482417702`** :
- Route `RaydiumV4(7Xawhb) -> RaydiumClmm(3nMFwZ)`, emprunt `14.1428 SOL`, **`expected_net_raw = 11 576 733` L + `tip = 65 601 060` L = `~77.18M` L brut (`0.0772 SOL` en un seul trade !)** (`sig = 5tQSmtU7...`).
- Comme le leader du slot `482417702` avait un `RTT > 12 ms` depuis Francfort, notre filtre géographique Fail-Closed a protégé le SOL liquide en désactivant `tx_swqos`, et a orienté le tir uniquement vers `tx_jito` (`tip = 85 %` à coût de revert nul) — mais le relais public Jito non authentifié n'a pas routé le bundle.

---

## 3. Déroulement Chronologique Interne du Binaire (`µs` par `µs`)

Voici ce que fait exactement `frankfurt_b2b_engine` dans le temps, de l'initialisation OS jusqu'au règlement sur la blockchain :

```mermaid
sequenceDiagram
    autonumber
    participant L as "Leader Solana (Slot N)"
    participant SH as "ShredStream gRPC (fra6-1)"
    participant GE as "Yellowstone Geyser (fra1-1)"
    participant IO as "Workers I/O Tokio"
    participant RT as "fra-brain-rt (CPU 1 SCHED_FIFO 90)"
    participant SVM as "InRamSvmSimulator (LiteSVM)"
    participant QUIC as "ErpcSwqosRail QUIC (64.130.57.62)"

    Note over RT,SVM: Boot : mlockall + ELFs Mainnet (Router + SPL + 6 DEX + Kamino) + 1945 pools + prober RTT
    L->>SH: Diffuse FEC shreds (T0 + 8..20 ms)
    L->>GE: Replay Bank Fullnode (T0 + 40..75 ms)
    SH->>IO: Entry { slot, entries } (Legacy / V0 / V1 0x81)
    IO->>IO: client_alt_map (99.3% hits) + client_tx_decoder
    alt Decode OK (seulement 2.9% aujourd'hui)
        IO->>RT: PreBlockShredSwap (canal prioritaire biased)
    else Decode None (97.1% wrappers / aux)
        IO->>IO: Marque pool dirty dans ShredDirtySet (bug!)
    end
    GE->>IO: AccountUpdate (owner + vaults + write_version + sig8)
    IO->>RT: GeyserTxCoalescer (quiet 250 us / max 750 us)
    RT->>RT: Drain atomique AccountStore + verification RiskManager / Leader RTT
    RT->>RT: Solveur entier 0-ULP + Own-WSOL/Kamino + construction V0 (med 766 us)
    RT->>SVM: Simulation RAM sous SIM_MEASURE_CU_CAP = 400k CU (690..2510 us)
    SVM-->>RT: litesvm_cu -> projection outbound_cu_limit (+10%) + compute micro_lamports/CU
    RT->>RT: recalibrate_and_sign_v0_payload (~45 us, 1 signature Ed25519)
    RT->>QUIC: ErpcSwqosRail::send (handoff 6..10 us)
    QUIC->>L: TPU QUIC Leader (1..2 ms si POP FRA, 36+ ms si detour!)
    L-->>L: Ordonnancement PrioGraph + Pinocchio router.rs (chainage dynamique + guards 0x300/0x301)
```

### Détail Phase par Phase dans le Code Source

1. **Initialisation Temps Réel & Pré-chargement sBPF (`T_boot`)** :
   - [frankfurt_b2b_engine.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/src/bin/frankfurt_b2b_engine.rs) épingle le thread critique `fra-brain-rt` sur CPU dédié avec ordonnancement `SCHED_FIFO 90` et verrouillage mémoire `mlockall`.
   - `LiteSVM` charge l'ELF réel du routeur Pinocchio (`15 984` octets), les `3` programmes SPL / Token-2022 / ATA Mainnet (`uses_legacy_bundled_tokenkeg = false`), et les `8` ELFs Mainnet des 6 DEX + Kamino.
   - `GraphCurator` découvre et hydrate ~`1 945` pools (`~18 250` routes 2-hop/3-hop, `~27 700` comptes avec PDAs adjacents `±3` `TickArray` / `BinArray`).
   - [leader_schedule.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/crates/arb-network/src/leader_schedule.rs) interroge `getClusterNodes` + `getSlotLeaders` pour sonder en TCP depuis Francfort les IPs `tpuQuic` / `gossip` des validateurs actifs, et [erpc_swqos.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/crates/arb-network/src/erpc_swqos.rs#L61-L88) ouvre l'unique connexion QUIC persistante `ErpcSwqosRail`.

2. **Voie Rapide Pré-Bloc `ShredStream` (`T_leader + 8..20 ms`)** :
   - [shredstream_grpc.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/crates/arb-network/src/shredstream_grpc.rs#L94-L144) reçoit les messages `Entry { slot, entries }` de `/shredstream.ShredstreamProxy/SubscribeEntries`.
   - Le worker Shred dans [frankfurt_b2b_engine.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/src/bin/frankfurt_b2b_engine.rs#L5285-L5439) déroule chaque transaction (Legacy, V0 `0x80`, Agave 4.2 SIMD-0385 V1 `0x81`), résout ses tables V0 via `client_alt_cache` (`13 526` ALTs persistés dans `/var/lib/solana-arb/client_alts.tsv`), puis appelle `decode_client_swap_bytes_with_alts` ([client_tx_decoder.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/crates/arb-b2b-engine/src/client_tx_decoder.rs#L76-L96)).

3. **Voie Post-Exécution `Yellowstone Geyser` (`T_leader + 40..80 ms`)** :
   - [grpc_stream.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/crates/arb-network/src/grpc_stream.rs) filtre les comptes `Processed` en binaire `[u8; 32]` sans conversion Base58 sur les gros tableaux.
   - `GeyserTxCoalescer` ([frankfurt_b2b_engine.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/src/bin/frankfurt_b2b_engine.rs#L693-L709)) regroupe les mises à jour atomiques partageant `(slot, sig8)` avec une fenêtre de calme de `250 µs` (max `750 µs`) pour empêcher tout état déchiré entre un pool et ses deux vaults.
   - [store.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/crates/arb-quote-exact/src/store.rs#L342-L395) met à jour `AccountStore` avec ordre `(slot, write_version)` et promeut en `O(1)` via `advance_watermark` + `effective_verified_slot`.

4. **Boucle Temps-Réel `fra-brain-rt` (`+246 à +2 158 µs` solve)** :
   - Le `tokio::select!` (`biased` en faveur de `Shred`) draine les transactions Geyser complètes ([frankfurt_b2b_engine.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/src/bin/frankfurt_b2b_engine.rs#L6261-L6280)), évalue `arrival_leader_swqos_stage2a_policy` (avec `max_leader_rtt_ms = 12`, `fail_closed_on_unknown_rtt = true` et garde `slot % 4 == 3` vers `leader(slot + 1)`), puis lance `solve_and_build_v0_multi_rail_stage2a` ([blackbox_v0.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/crates/arb-b2b-engine/src/blackbox_v0.rs#L490-L650)).
   - Sur le chemin Geyser Live ([frankfurt_b2b_engine.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/src/bin/frankfurt_b2b_engine.rs#L7459-L7593)), `InRamSvmSimulator` simule sous `SIM_MEASURE_CU_CAP = 400 000` CU (`690..2 510 µs`), projette `outbound_cu_limit = ceil(est_mainnet_cu * 1.10)`, recalcule $\lfloor (F_{\text{prio}} \cdot 10^6) / CU_{\text{limit}} \rfloor$ et signe en Ed25519 via `recalibrate_and_sign_v0_payload`.

5. **Expédition QUIC & Exécution On-Chain Pinocchio** :
   - `ErpcSwqosRail::send` ([erpc_swqos.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/crates/arb-network/src/erpc_swqos.rs#L121-L128)) pousse les octets vers `quinn` en **`6 à 10 µs`** sans retry.
   - Sur le validateur, [router.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/crates/arb-pinocchio-router/src/router.rs#L236-L279) lit `before = read_token_amount(out_ata)`, exécute le CPI DEX pour le montant exact `cur_in`, mesure le delta réel `delta = after - before`, réinjecte `cur_in = delta` dans la jambe suivante, vérifie le remboursement Kamino (`0x301` = `769`) et le profit minimum (`0x300` = `768`). Aucun slippage statique inter-jambes ne casse la route.

---

## 4. Les 5 Énigmes & Problèmes Actuels Résolus (`/systematic-debugging`)

Conformément à la discipline `/systematic-debugging`, chaque symptôme observé dans les logs est remonté jusqu'à sa cause racine exacte dans le code.

### Énigme #1 — Pourquoi `10 093` touches Shred V0 sur nos pools ne donnent que `294` décodés (`2.9 %`) et `0` candidat (`shred_cands = 0`) ?

- **Symptôme observé** : Sur les `10 min` de Stage-2B, ShredStream voit **`10 093` transactions V0** touchant nos pools curés (`6 192` en CP1 + `3 901` en CP2/3), mais `shred_dec` n'en retient que **`294` (`2.9 %`)** et **`shred_cands = 0`**, pendant que Geyser détecte `30` gros spreads rentables juste après exécution.
- **Cause Racine A (Rejet strict de tout programme auxiliaire ou wrapper CPI)** :
  Dans [client_tx_decoder.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/crates/arb-b2b-engine/src/client_tx_decoder.rs#L37-L61) et [client_tx_decoder.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/crates/arb-b2b-engine/src/client_tx_decoder.rs#L250-L275), `scan_wire_ixs_for_client_swap` applique **deux verrous cumulatifs** :
  1. Toute instruction qui ne contient pas directement un pool curé doit appartenir à la liste fermée de `9` programmes de `is_benign_aux_program` (`System`, `ComputeBudget`, `SPL Token`, `Token-2022`, `ATA`, `Memo v1/v2`, `Lighthouse`, `ALT`), sinon `return None;` immédiat (`L252`). Or sur Mainnet, presque tous les bots/terminaux retail à fort impact (Photon, Axiom, BullX, Trojan, GMGN, Maestro, bots de fees/tips) ajoutent une instruction de prélèvement de frais ou enveloppent le swap `PumpSwap` / `MeteoraDlmm` / `RaydiumV4` via un routeur/wrapper CPI (`prog_pk != meta.program_id`) !
  2. Seuls les micro-swaps directs "nus" sans instruction tierce (`2.9 %`) passent ce filtre — et ils tombent presque tous sous `min_gross_profit_lamports = 160 000` L !
- **Cause Racine B (Auto-empoisonnement du `ShredDirtySet` sur nos propres 97.1 % de rejets)** :
  Dans [frankfurt_b2b_engine.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/src/bin/frankfurt_b2b_engine.rs#L5406-L5410), dès que `touches_any_pool && can_predecode_cleanly && pre_decoded.is_none()`, le worker Shred écrit `dirty_shred.mark_write_locked(k, batch.slot)` sur le pool et ses vaults ! Puis dans [blackbox_v0.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/crates/arb-b2b-engine/src/blackbox_v0.rs#L612-L622), si jamais une autre transaction Shred touche une contre-partie saine, ce verrou bloque la route (`collided = true`).
- **Cause Racine C (Décalage `detect_slot` / `max_slot_lag = 1` lors d'un réveil Shred précoce)** :
  Dans [blackbox_v0.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/crates/arb-b2b-engine/src/blackbox_v0.rs#L501), `PreBlockClientSwap` fixe `detect_slot = exact_store.watermark_slot().max(exact_store.max_slot())`. Si le premier shred d'un nouveau slot `S` arrive alors que Geyser est encore à `S - 1`, si la désynchronisation d'un compte peu actif ou d'une extension ALT dépasse le seuil autorisé (`> max_slot_lag`), la route est rejetée en `PoolStateEnum::Unready`.
- **Solution Chirurgicale (Strictement dans le cadre 6 DEX)** :
  1. **Immédiat (`client_tx_decoder.rs`)** : Dans `scan_wire_ixs_for_client_swap`, ne plus renvoyer `None` lorsqu'une instruction annexe appelle un programme tiers inconnu si elle **n'écrit sur aucun pool/vault connu dans `PoolUniverse`** et qu'un **unique swap sur nos 6 DEX** est proprement décodé. Supprimer `dirty_shred.mark_write_locked` lorsque la raison est uniquement `pre_decoded.is_none()` sur une instruction tierce de frais/tip.
  2. **Déverrouillage Universel (Replay Client Spéculatif `LiteSVM` en RAM sur nos 6 DEX)** : Lorsque `touches_any_pool == true` et que toutes les ALTs V0 du client sont en cache (`99.3 %` des cas vérifiés en live), exécuter la transaction client dans un clone léger de `InRamSvmSimulator` (`~400–700 µs`), lire les octets post-swap **uniquement des comptes de pools et vaults appartenant à nos 6 DEX**, injecter ce `PoolStateEnum` virtuel directement comme `overlay` dans `solve_and_build_v0_multi_rail_stage2a`, et construire notre backrun 6-DEX pur. Aucun décodeur spécifique par terminal Telegram/Web ou wrapper CPI n'est alors nécessaire.

---

### Énigme #2 — Le Chemin Live `BrainWake::Shred` contourne `InRamSvmSimulator` et la Recalibration CU Étage 2

- **Symptôme / Découverte Code** : Dès que l'Énigme #1 sera débloquée, des transactions ShredStream partiront en Live sur `erpc_swqos`. Or, une comparaison ligne par ligne entre la branche Geyser et la branche Shred montre une divergence critique !
- **Cause Racine (`frankfurt_b2b_engine.rs`)** :
  - Sur `BrainWake::Geyser` ([frankfurt_b2b_engine.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/src/bin/frankfurt_b2b_engine.rs#L7459-L7593)), avant d'appeler `submit_erpc_swqos_and_record`, le moteur exécute `InRamSvmSimulator` sous `400 000` CU, rejette les reverts en RAM (`0` SOL perdu) et appelle `recalibrate_and_sign_v0_payload` pour serrer `cu_limit` à `+10 %` et maximiser `priority_micro_lamports`.
  - Sur `BrainWake::Shred` en mode Live ([frankfurt_b2b_engine.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/src/bin/frankfurt_b2b_engine.rs#L6528-L6705)), `shred_stage2b_policy` fixe `defer_swqos_sign: false` (`L6533`) et passe directement à `submit_erpc_swqos_and_record` (`L6682`) **sans passer par `InRamSvmSimulator`** (qui n'est appelé en Shred que dans la branche `dry_run` à `L6862` !).
- **Solution Chirurgicale** :
  Câbler `defer_swqos_sign: true` dans `shred_stage2b_policy` et appliquer la boucle séquentielle `[tx_client_shred (si non appliqué) -> notre tx_swqos]` dans `InRamSvmSimulator` + `recalibrate_and_sign_v0_payload` avant l'envoi QUIC. Cela protège le budget All-Pay contre les transactions clients qui revertent elles-mêmes en pré-bloc et resserre le `cu_limit` pour gagner `+20..35 %` de `µL/CU` dans le `PrioGraph`.

---

### Énigme #3 — L'Anomalie RTT `71.93 ms` sur l'Endpoint QUIC ERPC `64.130.57.62:11809` & la Taxe Latence Geyser

- **Symptôme observé** :
  Les logs de boot sur le **même serveur `82.24.88.9`** et la **même IP `64.130.57.62:11809`** montrent une variance de RTT réseau de **x66** :
  - Stage-2A (`21:10:49 UTC`) : `handshake = 65.033 ms`, **`rtt = 44.815 ms`**
  - Stage-2B `--check-swqos` & CP1 (`01:00:39 UTC`) : `handshake = 4.393 ms`, **`rtt = 1.084 ms`** (POP Francfort local)
  - Stage-2B CP2 (`01:12:51 UTC`) : `handshake = 77.486 ms`, **`rtt = 71.931 ms`** (détour transatlantique / Anycast !)
- **Preuve On-Chain de l'Impact (Tir #8, slot `482417352`)** :
  Sur le tir #8 (`242Hv7ajWC...`), la simulation RPC locale à Francfort lancée en parallèle après l'envoi (`+65.3 ms`) répond **`POST-SEND SIM OK`** sur `sim_slot = 482417352` pour `+1 584 217` L de profit net. L'opportunité existait encore dans le bloc `482417352`, mais les **`~36 ms` aller simple** du tunnel QUIC à `71.93 ms` de RTT ont fait arriver le paquet au slot `482417353` (`+1 slot`), causant `-150 000` L en `0x301` !
- **Cause Racine (`erpc_swqos.rs` + `shredstream_grpc.rs`)** :
  1. [erpc_swqos.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/crates/arb-network/src/erpc_swqos.rs#L61-L108) mesure `(handshake, rtt)` via `connection_summaries()` pour l'afficher au log, **mais n'impose aucun seuil bloquant `max_swqos_rtt_ms`**. Si l'Anycast BGP ERPC bascule sur un nœud distant (`44.8 ms` ou `71.9 ms`), le moteur continue de brûler des tirs All-Pay à `150 000` L avec un désavantage de `+35 ms`.
  2. Le flux Shreds passe actuellement par gRPC TLS/HTTP2 (`https://shreds-fra6-1.erpc.global` dans [shredstream_grpc.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/crates/arb-network/src/shredstream_grpc.rs#L64-L89)), plus lent de `3 à 8 ms` que des paquets bruts UDP (`Raw Shreds UDP Forwarding`).
- **Solution Chirurgicale** :
  1. Ajouter dans [erpc_swqos.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/crates/arb-network/src/erpc_swqos.rs) un **watchdog RTT continu** (ex. `max_swqos_rtt_ms = 5.0` ms) : suspendre l'envoi SWQoS All-Pay dès que `c.rtt > 5 ms`, et fermer/rouvrir proprement la session QUIC dans la limite ERPC (`8` nouvelles connexions/min) ou basculer sur un endpoint régional vérifié `< 2 ms`.
  2. Migrer la réception Shreds vers **ERPC Raw Shreds UDP Forwarding** (socket UDP Linux direct + reconstruction FEC locale en RAM) afin de supprimer la sérialisation gRPC/HTTP2/TLS intermédiaire.

---

### Énigme #4 — Asymétrie All-Pay (`68 %` de Leaders Hors-Francfort), Coût CU `CreateIdempotent` & Persistance `COOLDOWN_ACTIVE`

- **Symptômes observés** :
  1. `leader_geo_skips = 8 070` sur `10 min` (~`68 %` des slots ont un leader avec `RTT > 12 ms`). Sans `JITO_AUTH_UUID`, `11 / 11` soumissions `tx_jito` publiques ont expiré (dont le spread de `77.18M` L brut au slot `482417702`), tout en consommant du CPU de double construction (`solve_us` jusqu'à `4 251 µs` sur `482418393`).
  2. Au tout début de CP2 (`01:13:20.360Z`), dès le premier revert `5RDLujw4GW...`, le log déclenche immédiatement **`ERROR [RISK] RiskManager halted trading; blocking Geyser live dispatch reason="COOLDOWN_ACTIVE"`** pendant `15 s` !
  3. Sur un memecoin sans ATA pré-existant, le routeur inclut `CreateIdempotent` (`~26 500` CU de plus, `193 400` CU vs `83 150` CU sans ATA sur le tir #4), diluant $P_{\text{CU}} = \lfloor F_{\text{prio}} \cdot 10^6 / CU_{\text{limit}} \rfloor$ dans le `PrioGraph`.
- **Causes Racines** :
  1. Lors du redémarrage CP1 -> CP2, `risk_state_kolibrio_fra.json` conservait les `5` reverts précédents (`consecutive_failures`), déclenchant `cooldown_remaining_ms = 14 999` dès le 1er revert de CP2.
  2. `jito_direct_enabled` restait actif sans UUID, fabriquant `11` transactions `tx_jito` inutiles et armant inutilement `route_cooldown_slots`.
- **Solutions Chirurgicales** :
  1. Couper automatiquement `tx_jito` quand `JITO_AUTH_UUID` est absent ; dès qu'un accès bundle 0-revert authentifié (Jito UUID / relais 0-revert) est raccordé, activer ce rail uniquement sur les `68 %` de slots `RTT > 12 ms` et les méga-spreads `> 5M` L.
  2. Maintenir un **cache tournant `LRU 64` d'ATAs** sur les top tokens curés à fort volume (`GraphCurator`), récupérables en rent (`2 039 280` L/ATA) à l'éviction, pour faire descendre les tirs Own-WSOL de `170k–210k` CU vers **`83k–115k` CU** (+`75 %` à `+100 %` de `priority_micro_lamports` à coût identique !).
  3. Réinitialiser `consecutive_failures` et `cooldown_remaining_ms` à chaque démarrage volontaire tout en préservant les compteurs de perte nette.

---

### Énigme #5 — Les 4 Verrous d'Exploitation Autonome `24/7/365` Sans Intervention Humaine

L'audit du code hors-session montre 4 points de dégradation silencieuse sur un run continu de plusieurs semaines/mois :

| Point de Blocage `24/7/365` | Preuve Exacte dans le Code / Archives | Risque Réel à `J+7 .. J+365` | Solution à Implémenter |
|---|---|---|---|
| **1. `client_alts.tsv` réécrit en entier** | [frankfurt_b2b_engine.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/src/bin/frankfurt_b2b_engine.rs#L5023-L5152) : la RAM est bornée par FIFO (`MAX_CLIENT_ALTS = 32_768`, `client_alts=13526` dans le log), mais chaque lot de 64 ALTs ou extension clone **toute la table** et réécrit l'intégralité du TSV sur disque via `std::fs::write` ; l'éviction FIFO évince des ALTs chaudes de boot. | Jusqu'à `32 768` tables clonées et réécrites en bloc, pics d'I/O périodiques, lenteur au boot (`read_to_string`) et hausse des `shred_alt_misses` par éviction FIFO d'ALTs actives. | Remplacer par une vraie LRU `32 768` + journal append-only incrémental + compaction atomique quotidienne hors-thread. |
| **2. Absence de rollover UTC dans `RiskManager`** | `risk_state_kolibrio_fra.json` (`242` octets) ne contient **aucun champ `utc_day`** : `{"total_pnl_sol": -0.001226928, ..., "circuit_breaker_tripped": false}`. | `max_daily_loss_sol` cumule indéfiniment les pertes sur toute la durée de vie du démon : après un cumul négatif ponctuel, le bot reste figé définitivement malgré une reprise des opportunités. | Ajouter `utc_day = unix_ts / 86_400` avec reset de la perte journalière à `00:00 UTC` + un garde-fou global `max_drawdown_from_peak_sol` (High-Water-Mark). |
| **3. Croissance non bornée des journaux WAL / SQL** | `trades_b2b_wal.jsonl` (`283 Ko` en `10 min`) + `trades_b2b_sqlite.sql` (`155 Ko` en `10 min`) sont en append-only continu. | Sur 365 jours (`~40–80 Go` cumulés selon volume), saturation du disque NVMe du VPS. | Rotation quotidienne automatique avec compression `zstd` et rétention glissante 30 jours. |
| **4. Trésorerie & Auto-Sweep vers Cold Wallet** | Pas de rééquilibrage automatique entre `Own-WSOL`, SOL natif gaz (`6PggV6...`) et coffre froid (`5EH6qM4b...`). | À sec de SOL gaz après des semaines de profits en WSOL, ou exposition inutile d'un solde important sur un serveur chaud. | Boucle de trésorerie off-core : unwrap partiel auto si SOL natif `< 0.10` SOL, et transfert excédentaire auto vers `5EH6qM4b...` au-delà d'un plafond configurable. |

---

## 5. Méthodologie Conceptualisée de Chasse aux Bugs Cachés dans le Binaire (`Audit Invariantiel à 6 Vecteurs`)

Les bugs les plus coûteux en HFT sur Solana ne provoquent ni panic Rust, ni erreur de compilation, ni crash système : ils prennent la forme de **masquages silencieux entre étages**, de **dilutions de priorité dans le scheduler du validateur**, de **dérives d'horloge intra-seconde** ou de **fuites lentes sur des runs `24/7/365`**. Pour les détecter systématiquement avant tout déploiement Linux, nous conceptualisons un protocole d'audit déterministe en **6 Vecteurs orthogonaux** applicable directement sur des snapshots `AccountStore` + flux `Shred` / `Geyser` capturés.

```mermaid
flowchart TD
    B["Binaire & Etat Capture (AccountStore + Logs WAL)"] --> V1["V1 : Parite Tripartite (Quoter 0-ULP / LiteSVM / Pinocchio)"]
    B --> V2["V2 : Matrice Payoff & Fuites Irrecuperables (Sunk Costs)"]
    B --> V3["V3 : Modele de Cout Reel Validateur (Agave CostModel)"]
    B --> V4["V4 : Masquage Croise Inter-Etages (E1 -> E2 -> E3)"]
    B --> V5["V5 : Topologie Temps & Horloges Monotones (Bout en Bout)"]
    B --> V6["V6 : Invariants de Vieillissement 24/7/365 (RAM / Disque / Rent / f64)"]
    V1 --> R["Harnais Hors-Ligne (arb-invariant-hunter / --audit-invariants)"]
    V2 --> R
    V3 --> R
    V4 --> R
    V5 --> R
    V6 --> R
    R --> G["Corrections #H1..#H7 & Nouvelles Formules F1..F6"]
```

### Protocole Opérationnel des 6 Vecteurs d'Audit

| Vecteur | Question d'Audit Posée au Code | Invariant Testé Automatiquement | Classe de Bugs Débusquée |
|---|---|---|---|
| **V1 — Parité Tripartite** | Les 3 cerveaux (`Quoter 0-ULP` vs `InRamSvmSimulator` vs `Pinocchio router.rs`) voient-ils exactement la même physique SVM ? | $\Delta \text{out} = 0\text{ ULP}$ et $\text{Clock}_{\text{SVM}} = \text{Clock}_{\text{Store}}$ à chaque slot | Gel d'horloge `SysvarClock`, désaccord de frais ou d'arrays `CLMM`/`DLMM` |
| **V2 — Conservation Comptable** | Sur les `4` issues on-chain (`Plein`, `Partiel`, `Revert 0x300/0x301`, `Expiré`), chaque lamport d'équité est-il conservé ? | $\Delta E = \Delta \text{SOL} + \Delta \text{WSOL} + \Delta \text{Rent\_Récupérable}$ | Fuites `CreateIdempotent` de rent, désalignements `min_out_raw` vs frais |
| **V3 — Modèle de Coût Agave** | Optimisons-nous l'équation exacte utilisée par `PrioGraph` dans `anza-xyz/agave` plutôt qu'un proxy naïf ? | Maximisation stricte de `priority / cost` au sens `CostModel` | Omission de `SetLoadedAccountsDataSizeLimit`, inflation de `WRITE_LOCK_UNITS` |
| **V4 — Masquage Croisé (`Gate Shadowing`)** | Un filtre amont $E_1$ jette-t-il une variante $B$ en pensant qu'une variante $A$ va passer, avant que $E_2$ ne rejette $A$ ? | Pour tout couple `(A, B)`, si `B` est éligible à la sortie, `E_1` ne doit jamais forcer `A` avant `E_2` | Élimination silencieuse d'arbitrages `Own-WSOL` rentables par un candidat Kamino rejeté ensuite |
| **V5 — Topologie Temps Complète** | Chaque saut réseau réel entre le validateur leader et notre exécution est-il sommé dans $T_{\text{marge}}$ ? | $\sum_{\text{sauts}} \Delta t_i + T_{\text{compute}} \le T_{\text{slot\_restant}}$ sans angle mort | Tunnel QUIC Anycast dégradé (`71.9 ms`) non compté dans `leader_schedule.rs` |
| **V6 — Vieillissement `24/7/365`** | Qu'est-ce qui diverge arithmétiquement, sature la RAM/NVMe ou fige le bot après `10 000+` cycles / `365` jours ? | Zéro croissance non bornée, zéro `f64` dans les soldes, zéro blocage définitif sur profit | Dérive `f64`, blocage sur `revert_pct` en All-Pay, réécriture complète `client_alts.tsv` |

> [!TIP]
> **Implémentation du Harnais Interne (`--audit-invariants`)** : ces 6 vérifications peuvent être regroupées en un module de tests différentiels hors-ligne alimenté par les snapshots binaires (`AccountStore` + `trades_b2b_wal.jsonl`), exécutable sur Linux avant tout Go-Live pour bloquer toute régression silencieuse.

---

## 6. Les 7 Bugs Cachés & Mauvaises Formulations Inédits Découverts dans le Binaire (`#H1` à `#H7`)

L'application directe de l'Audit Invariantiel à 6 Vecteurs au code source actuel révèle **7 défauts cachés** jamais encore identifiés dans les bilans précédents :

### `#H1` (Vecteur V4) — Destruction Silencieuse d'Opportunités `Own-WSOL` par Masquage Croisé (`exact_int_solver.rs` vs `blackbox_v0.rs`)

- **Preuve exacte** : Dans [exact_int_solver.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/crates/arb-b2b-engine/src/exact_int_solver.rs#L1045-L1086), `optimize_route_exact_int_impl` compare `kamino_cand` et `own_cand` **en amont**, sans connaître les planchers différenciés Stage-2B de [blackbox_v0.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/crates/arb-b2b-engine/src/blackbox_v0.rs#L2688-L2695) (`min_gross_profit_lamports = 160 000` L pour Kamino contre `min_gross_profit_own_wsol_lamports = 110 000` L pour Own-WSOL).
- **Mécanisme du bug caché** : Dès que `k.net_profit_raw >= o.net_profit_raw + max(25_000, 35 %)`, le solveur jette `own_cand` et renvoie uniquement `k` (`use_own_wsol = false`). Conséquence immédiate sur un cas réel : si `k` génère `152 000` L bruts et `o` génère `112 000` L bruts (`152 000 >= 112 000 + 39 200`), `exact_int_solver` écarte `o`, puis [blackbox_v0.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/crates/arb-b2b-engine/src/blackbox_v0.rs#L2693) rejette `k` car `152 000 < 160 000` ! Un arbitrage `Own-WSOL` parfaitement valide à `~83k` CU est **détruit en silence**. Pire : même au-dessus de `160k` L, sous un plafond `F_max = 145 000` L, `Own-WSOL` à `95k` CU obtient plus du **double** de priorité `PrioGraph` par CU qu'un flash-loan Kamino à `210k` CU, sans contention sur le write-lock global Kamino.

### `#H2` (Vecteur V3) — Dilution Fantôme de `-14 %` du Score `PrioGraph` Agave par Omission de `SetLoadedAccountsDataSizeLimit`

- **Preuve exacte** : Dans [blackbox_v0.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/crates/arb-b2b-engine/src/blackbox_v0.rs#L1066-L1073) et [blackbox_v0.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/crates/arb-b2b-engine/src/blackbox_v0.rs#L2404-L2420), nos transactions V0 n'émettent que `SetComputeUnitLimit` (`ix[0]`) et `SetComputeUnitPrice` (`ix[1]`), jamais `SetLoadedAccountsDataSizeLimit` (`discriminant = 4`).
- **Preuve Agave (`anza-xyz/agave`)** : Dans le `CostModel` réel d'Agave (`cost_model.rs`), toute transaction sans `SetLoadedAccountsDataSizeLimit` se voit facturer par défaut `MAX_LOADED_ACCOUNTS_DATA_SIZE_BYTES = 64 MiB`, soit $2\,048 \text{ pages de 32 Kio} \times 8 = 16\,384\text{ Cost Units}$ ajoutés au dénominateur de `calculate_priority_and_cost`. Sur un tir `Own-WSOL` léger à `95 000` CU (tir #4 = `83 150` CU) dont les comptes réels pèsent `< 128 Kio` (`32` Cost Units), ce défaut fantôme gonfle le dénominateur de `100 000` à `~116 350` et **ampute notre score d'ordonnancement `PrioGraph` d'environ `-14.1 %`** gratuitement ! Injecter `SetLoadedAccountsDataSizeLimit` (`5` octets) restitue **`+16.4 %`** de priorité sans payer `1` lamport de plus.

### `#H3` (Vecteur V1) — Gel Intra-Seconde de `Clock.slot` dans `InRamSvmSimulator` (`arb-svm-sim`)

- **Preuve exacte** : Dans [lib.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/crates/arb-svm-sim/src/lib.rs#L665-L667) et [lib.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/crates/arb-svm-sim/src/lib.rs#L796-L804), le cache différentiel `last_clock` ne compare que `(clk.unix_timestamp, clk.epoch)` (`L798`) et ignore `CLOCK_SYSVAR_ID` dans la boucle de synchronisation (`L665`).
- **Mécanisme du bug caché** : Comme `unix_timestamp` (en secondes entières) reste identique pendant `2 à 3` slots Solana consécutifs (`400 ms`), `InRamSvmSimulator` n'appelle pas `set_sysvar(&clk)` tant que la seconde Unix n'a pas changé ! Ainsi, `2` simulations sur `3` s'exécutent dans `LiteSVM` avec un `Clock.slot` figé en retard d'un à deux slots, pouvant provoquer des échecs ou dérives sur tout programme vérifiant `Clock.slot` (fraîcheur `last_update` Kamino, fenêtres `activation_point` en slots sur Meteora DLMM, oracles). *Correctif* : sérialiser les `40` octets de `Clock` via `svm.set_account(CLOCK_SYSVAR_ID, ...)` uniquement lorsque `(clk.slot, clk.unix_timestamp)` change (`< 1 µs`, sans cloner `AccountsDb` comme `set_sysvar`).

### `#H4` (Vecteurs V2 & V6) — Fuite de SOL Liquide (`2 039 280` L/token) dans les ATAs Intermédiaires Non Fermées & Désalignement `tx_jito` WSOL

- **Preuves exactes** :
  1. Lorsqu'un arbitrage crée une nouvelle ATA intermédiaire via `CreateIdempotent` ([blackbox_v0.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/crates/arb-b2b-engine/src/blackbox_v0.rs#L1120-L1136)) et réussit on-chain, [router.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/crates/arb-pinocchio-router/src/router.rs#L249-L257) revend `100 %` du `delta` vers la jambe suivante, laissant l'ATA intermédiaire à solde `0` token. Or l'étape 6 ([blackbox_v0.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/crates/arb-b2b-engine/src/blackbox_v0.rs#L1520-L1532)) ne ferme que `borrow_ata` (Kamino WSOL), jamais les ATAs memecoins intermédiaires ! De plus, en mode All-Pay SWQoS (`L2907-2917`), `onchain_req_floor` abaisse `min_gross_delta` à `1` lamport : un trade partiellement front-run gagnant `+400` L bruts va valider `CreateIdempotent` et **bloquer `2 039 280` L (`0.00204 SOL`) de gaz liquide** dans une ATA vide — soit `0.204 SOL` immobilisés tous les `100` nouveaux memecoins en `24/7` !
  2. Dans la variante `tx_jito` sur `WSOL` ([blackbox_v0.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/crates/arb-b2b-engine/src/blackbox_v0.rs#L2708-L2717)), contrairement au chemin `USDC` (`apply_jito_usdc_cost_guard`, `L2263-2306`), `o.net_profit_raw` et `last_leg.min_out_raw` ne sont pas recalculés après la réduction massive du `SetComputeUnitPrice` (`<= 1 500` L) opérée par `compute_dual_rail_fee_split`.

### `#H5` (Vecteur V5) — Angle Mort du Segment `VPS <-> Relais QUIC` dans l'Équation `T_marge`

- **Preuve exacte** : Dans [leader_schedule.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/crates/arb-network/src/leader_schedule.rs#L451-L473), la décision d'envoi SWQoS calcule `total_inflight_ms = slot_elapsed_ms + eff_rtt_us.div_ceil(2_000) + pipeline_ms`, supposant un transport direct entre le VPS et le leader (`eff_rtt_us / 2`) et une latence relais fixe nulle dans `pipeline_ms`. Lorsque le tunnel `ErpcSwqosRail` bascule à `rtt = 71.93 ms` (Stage-2B CP2), le trajet `VPS -> Relais -> POP` ajoute `~36 ms` non modélisés, falsifiant `T_marge` et faisant glisser des tirs pourtant autorisés sur `slot + 1` (prouvé par le tir #8 au slot `482417352`).

### `#H6` (Vecteur V6) — Coupe-Circuit `max_revert_rate_pct` Toxique en All-Pay & Dérive `f64` dans `RiskManager`

- **Preuve exacte** : Dans [risk_manager.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/crates/arb-gate/src/risk_manager.rs#L6-L38) et [risk_manager.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/crates/arb-gate/src/risk_manager.rs#L101-L113), `record_revert_outcome` verrouille définitivement `circuit_breaker_tripped = true` dès que `reverted_cycles / total_submitted_cycles > max_revert_rate_pct` (après `10` TX). En régime All-Pay HFT (où un win-rate sain de `30 à 45 %` avec `65 %` de reverts `0x301` génère un Profit Factor très supérieur à `2.0`), un plafond de revert brut coupe un bot pourtant **très rentable** ! De plus, `total_pnl_sol: f64` cumule des erreurs binaires d'arrondi déjà visibles dans `risk_state_kolibrio_fra.json` (`-0.0012269279999999997`).

### `#H7` (Vecteurs V2 & V3) — Fonction d'Enchère `compute_ev_prio_cap` Aveugle au Prix Local de Clairance par Pool

- **Preuve exacte** : [blackbox_v0.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/crates/arb-b2b-engine/src/blackbox_v0.rs#L109-L118) applique un ratio fixe $\beta = 1 / (1 + k)$ du surplus (`46.5 %` en Tier 1). Or sur une enchère All-Pay `PrioGraph`, la probabilité de victoire $\hat{p}(S_{\text{Agave}})$ dépend de la **distribution locale des frais des bots concurrents sur cette paire de pools**, pas d'un pourcentage universel de $G$. Payer `46.5 %` sur un pool calme gaspille `3x` trop de frais ; payer `150k` L sur un pool où les bots Shred paient déjà `500k` L est une perte certaine (`Zone Morte`).

---

## 7. État de l'Art GitHub & Les 6 Nouvelles Formules Mathématiques à Créer (`F1` à `F6`)

### 7.1 Briques Open-Source Solana Vérifiées sur GitHub à Exploiter

| Dépôt GitHub de Référence | Mécanisme Exact Vérifié | Application Directe dans `solana-arb` (Strict 6 DEX) |
|---|---|---|
| **`anza-xyz/agave`** (`cost-model/src/cost_model.rs` & `scheduler_controller.rs`) | `calculate_priority_and_cost` classe le `PrioGraph` sur `(reward * 10^6) / (cost + 1)` où `cost` inclut `WRITE_LOCK_UNITS = 300`, `signature_cost`, `programs_execution_cost` et `loaded_accounts_data_size_cost` (`8` unités par tranche de `32 KiB`, **`64 MiB` = `16 384` CU par défaut**). | Ajouter `SetLoadedAccountsDataSizeLimit` (`ix` de `5` octets calibrée sur la taille réelle des comptes du cycle) -> **`+14 à +16 %` de rang `PrioGraph` gratuit** sur tous les tirs `Own-WSOL`. |
| **`LiteSVM/litesvm`** (`SimulatedTransactionInfo::post_accounts`) | Rejouer une TX **tierce** directement dans `AccountStore` échoue à `100 %` si un wrapper/ATA retail manque (`#E1`), mais cloner une **couche Copy-on-Write (`CoW`)** temporaire permet de simuler **notre propre `tx_swqos`** sur l'état muté par la TX client sans toucher au cache permanent. | Décoder/simuler la TX client via `simulate_virtual_post_client_swap_with_constraints` (`0-ULP` sur nos 6 DEX), projeter ses comptes pools/vaults/arrays dans une vue `CoW` isolée, puis valider et calibrer **notre `tx_swqos`** dans `InRamSvmSimulator` (`0` compte tiers envoyé au backfill Geyser). |
| **`jito-labs/shredstream-proxy`** & **`solana-ledger::shred`** | Réception UDP `SO_RCVBUF` élargi (`socket2` / `recvmmsg`), regroupement par `(slot, fec_set_index)` et récupération Reed-Solomon FEC dès que les `data + coding shreds` atteignent le seuil (~`0.8 ms` p50). | Remplacer le transport gRPC TLS `SubscribeEntries` par **ERPC Raw Shreds UDP Forwarding** pour économiser `3 à 8 ms` critiques à Francfort. |

### 7.2 Les 6 Nouvelles Formules Entières Exactes (`F1` à `F6`) à Implémenter

#### Formule `F1` — Score Exact du Scheduler Agave (`PrioGraph`) & Prix CU Optimal
Au lieu d'optimiser `F_prio / CU_limit`, optimiser le vrai ratio `S_Agave` issu d'`anza-xyz/agave` :

$$\text{Cost}_{\text{Agave}} = 720 N_{\text{sig}} + 300 N_{\text{write}} + C_{\text{ix}} + \text{CU}_{\text{limit}} + 8 \left\lceil \frac{D_{\text{loaded}}}{32\,768} \right\rceil$$

$$S_{\text{Agave}}(F_{\text{prio}}) = \left\lfloor \frac{(F_{\text{prio}} + 2\,500 N_{\text{sig}}) \cdot 10^6}{\text{Cost}_{\text{Agave}} + 1} \right\rfloor, \qquad D_{\text{loaded}} = \left\lceil \frac{\sum_{a \in \text{Accounts}} |a|}{32\,768} \right\rceil \cdot 32\,768$$

#### Formule `F2` — Arbitrage Conjoint `Own-WSOL` vs `Kamino` par Espérance de Gain (`Fix #H1`)
Ne sélectionner le mode $m \in \{\text{Own-WSOL}, \text{Kamino}\}$ qu'**après** application des seuils Stage-2B ($G_m \ge G_{\min, m}$) et projection du rang $S_{\text{Agave}, m}$ :

$$m^* = \arg\max_{\substack{m \in \{\text{Own}, \text{Kamino}\} \\ G_m \ge G_{\min, m}}} \Big( \hat{p}_m\!\big(S_{\text{Agave}, m}\big) \cdot G_m - C_{\text{tx}, m} - \rho_{\text{lock}, m} \Big)$$

où $\rho_{\text{lock}, \text{Kamino}} > 0$ modélise la pénalité de contention sur le write-lock global de la réserve Kamino, et $\rho_{\text{lock}, \text{Own}} = 0$.

#### Formule `F3` — Oracle Local des Frais Concurrents sur ShredStream (`0-RPC`), Zone Morte & Anti-Spoofing (`Fix #H7` + `#E6`)
Sur chaque transaction ShredStream externe valide ($\text{fee\_payer} \neq \text{payer\_pk}$, $40\,000 \le \text{CU}_{\text{limit}} \le 1\,400\,000$, et verrou `writable` vérifié sur `pool_pk` + vault), lire en `< 80 ns` ses instructions `ComputeBudget` pour alimenter en RAM le quantile glissant Winsorisé $S_{p85, P}$ (borné à $\le 3 \times \text{médiane}_P$ contre les attaques par spoofing `#E6`). Fixer l'enchère minimale $F_{\text{bid}}$ pour dépasser $S_{p85, P}$ d'une marge $\delta \in [0.10, 0.20]$ :

$$F_{\text{bid}} = \left\lceil \frac{(1 + \delta) \cdot S_{p85, P} \cdot (\text{Cost}_{\text{Agave}} + 1)}{10^6} \right\rceil - 2\,500 N_{\text{sig}}$$

Appliquer immédiatement la règle de **Zone Morte (No-Shoot, 0 L perdu)** si le marché local dépasse notre plafond rentable :

$$F_{\text{bid}} > \min\!\big(F_{\max},\; \lfloor \alpha \cdot \hat{p}_c \cdot G \rfloor - F_{\text{base}}\big) \implies \text{ANNULER LE TIR}$$

#### Formule `F4` — Estimateur Bayésien Oublieux du Win-Rate $\hat{p}_c$ (`Beta-Bernoulli` $\lambda = 0.96$)
Maintenir un taux de victoire empirique séparé par classe $c = (\text{Shred}|\text{Geyser},\; \text{Own}|\text{Kamino},\; \text{Tier RTT})$ initialisé avec un prior prudent $(\alpha_0, \beta_0)$ :

$$\alpha_c^{(t)} = \lambda \alpha_c^{(t-1)} + \mathbb{I}_{\text{win}}, \qquad \beta_c^{(t)} = \lambda \beta_c^{(t-1)} + \mathbb{I}_{\text{revert}}, \qquad \hat{p}_c = \frac{\alpha_c^{(t)}}{\alpha_c^{(t)} + \beta_c^{(t)}}$$

Si $\hat{p}_c \le C_{\text{tx}} / G$, l'espérance de gain All-Pay $E[\text{PnL}] = \hat{p}_c \cdot G - C_{\text{tx}}$ est négative et le tir est bloqué avant signature.

#### Formule `F5` — Marge d'Arrivée Complète Intégrant le Tunnel QUIC (`Fix #H5`)
Remplacer l'estimation incomplète de `leader_schedule.rs` par la chaîne physique complète mesurée en direct :

$$T_{\text{arrivée}} = T_{\text{slot\_elapsed}} + T_{\text{solve+sim}} + \frac{\text{RTT}_{\text{VPS}\leftrightarrow\text{SWQoS}}}{2} + \frac{\text{RTT}_{\text{SWQoS}\leftrightarrow\text{Leader}}}{2} + \sigma_{\text{jitter}} \le T_{\text{cutoff}}(\text{slot} \bmod 4)$$

avec coupe-circuit immédiat de `ErpcSwqosRail` dès que $\text{RTT}_{\text{VPS}\leftrightarrow\text{SWQoS}} > 5\text{ ms}$.

#### Formule `F6` — Plancher `Rent-Safe` Sans Revert Inline (`Fix #H4` + `#E2`) & Disjoncteur `24/7` par Profit Factor (`Fix #H6`)
1. Pour éviter le revert fatal `TokenError::NonNativeHasBalance (0x6)` sur poussière ou `Token-2022` (`#E2`), ne **jamais** insérer de `CloseAccount` memecoin inline dans le hot-path : conserver un cache actif **`LRU 64` Warm ATAs** (`-26 500` CU/trade) purgé hors chemin critique toutes les `60 s` par un **`Zero-Balance ATA Reaper`** (`amount == 0 && withheld == 0`, lots de `20`), et exiger un plancher d'amortissement minimal $\Delta_{\text{cold}} = 25\,000\text{ L}$ sur toute ATA hors cache :
   $$\Delta_{\min}^{\text{SWQoS}} = F_{\text{kamino}} + F_{\text{rebate}} + F_{\text{tip\_swqos}} + \Delta_{\text{cold}} \cdot \mathbb{I}_{\text{cold}}, \qquad \Delta_{\min}^{\text{Jito}} = F_{\text{kamino}} + F_{\text{base}} + F_{\text{prio}} + F_{\text{tip\_jito}} + \pi_{\min}$$
2. Remplacer la métrique `total_pnl_sol: f64` et `max_revert_rate_pct` par des compteurs exacts `i64` en lamports avec **Profit Factor glissant** sur $N = 50$ tirs et **Drawdown depuis High-Water-Mark** + rollover `utc_day = floor(t_unix / 86400)` :
   $$\text{PF}_{50} = \frac{\sum_{i=1}^{50} G_i^+}{\sum_{i=1}^{50} C_{\text{tx}, i}} < 0.85 \quad \lor \quad \text{DD}_t = \max_{s \le t} E_s - E_t \ge L_{\text{max\_dd}} \implies \text{PAUSE / COOLDOWN}$$

---

## 8. Évaluation Honnête « Prêt Go-Production 24/7/365 » (`76 %` Global / `93 %` Mécanique) & Feuille de Route vers `100 %`

### 8.1 Grille de Notation Pondérée par Pilier

| Pilier d'Évaluation | Poids | Score | Verdict Factuel |
|---|---:|---:|---|
| **1. Cœur Mathématique 0-ULP, Quoters 6 DEX, Routeur Pinocchio & Garde du Capital** | `30 %` | **`96 / 100`** | Zéro erreur arithmétique sur les quoters/router, `0x300`/`0x301` inviolables, `98.76 %` du capital préservé (`+` correctifs `#H1`, `#H4`, `#E2` identifiés). |
| **2. Infrastructure Basse-Latence Linux (`SCHED_FIFO 90`, `AccountStore`, `LiteSVM`, Réconciliateur V1)** | `25 %` | **`90 / 100`** | `solve_us` médian `766 µs`, `0` `IncompleteState`, `0` `alt_misses`, écart CU `+0.71..+0.77 %`, bootstrap Ubuntu 24.04 (`+` correctifs `#H2`, `#H3`, `#E3` identifiés). |
| **3. Capture Pré-Bloc `+0 Slot` & Rentabilité Nette (`PnL > 0`)** | `30 %` | **`54 / 100`** | **Point bloquant principal** : `shred_cands = 0` (`97.1 %` rejetés par `client_tx_decoder`), gate `InRamSvmSimulator` absente en Shred Live (`CoW Overlay` `#E1` requis), pas de watchdog QUIC RTT `< 5 ms`, `68 %` de slots non monétisés sans UUID 0-revert, enchère aveugle `#H7`. |
| **4. Hygiène & Autonomie Démon `24/7/365` Sans Arrêt** | `15 %` | **`72 / 100`** | Rollover UTC et PF glissant `i64` manquants (`#H6`), recyclage anneau `MAX_MANAGED_ALTS` (`#E5`), `Zero-Balance ATA Reaper` (`#E2`), Balancer `WSOL -> SOL` (`#E8`) et rotation `zstd` à implémenter. |
| **SCORE GLOBAL PONDÉRÉ — PRODUCTION 24/7/365 RENTABLE** | **`100 %`** | **`76 %`** | *Mécanique & Sécurité (Piliers 1+2) = **`93 %`** ; Prêt pour profit continu autonome 24/7/365 = **`76 %`**.* |

### 8.2 Feuille de Route Séquentielle Complète vers `100 %` (`76 % -> 100 %`)

```mermaid
flowchart LR
    S0["Etat Actuel : 76 % (93 % Mecanique / 54 % Capture)"] -->|"Etape 1 (+11 %) : Decoder 2-Tier + CoW LiteSVM #E1 + Curation Atomique #E3 + #H1/#H3"| S1["87 % : +0 Slot Shred Debloque"]
    S1 -->|"Etape 2 (+5 %) : Watchdog QUIC #H5 + Raw UDP + #H2 DataSize + F1/F3/F4 #E6"| S2["92 % : Latence < 2 ms & PrioGraph Optimal"]
    S2 -->|"Etape 3 (+4 %) : Mono-Rail Exclusif #E7 + Coupure Jito Sans UUID + Relais 0-Revert"| S3["96 % : Capture 100 % Slots Mondiaux"]
    S3 -->|"Etape 4 (+4 %) : #H6 PF/UTC + Anneau ALT #E5 + Reaper ATA #E2 + Balancer #E8"| S4["100 % : Production Autonome 24/7/365"]
```

| Étape | Gain | Chantier Technique Complet (Strict 6 DEX + Fixes `#H1..#H7` + Escalades `#E1..#E8`) | Critère Mesurable de Passage |
|---:|---:|---|---|
| **Étape 1** | `76 % -> 87 %` (`+11 %`) | Débloquer `BrainWake::Shred` sans empoisonner `AccountStore` : décodeur **Tier A** souple + vue **CoW Overlay Tier B (`#E1`)** sur `InRamSvmSimulator` pour simuler uniquement **notre `tx_swqos`** ([client_tx_decoder.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/crates/arb-b2b-engine/src/client_tx_decoder.rs)), correction `flush_alt_batch` + `shred_bad_batches` (`#E4`), séquence curation atomique `Swap -> Drain 5 ms -> Retain` + éviction `orca_tick_spacing` (`#E3`), `#H1` (`F2`), et `#H3` (`Clock.slot` exact dans [lib.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/crates/arb-svm-sim/src/lib.rs#L796-L804)). | `shred_cands > 0` en Dry-Run, `0` compte tiers dans `AccountStore`, `0` zombie post-curation, tirs Shred `< 15 ms` après leader. |
| **Étape 2** | `87 % -> 92 %` (`+5 %`) | Injecter `#H2` (`SetLoadedAccountsDataSizeLimit` + score `F1`), watchdog dur `max_swqos_rtt_ms = 5.0` dans [erpc_swqos.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/crates/arb-network/src/erpc_swqos.rs) et équation `F5` (`#H5`) dans [leader_schedule.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/crates/arb-network/src/leader_schedule.rs#L451-L473), activer **ERPC Raw Shreds UDP Forwarding**, oracle de frais anti-spoofing `F3` (`#H7` + `#E6`), estimateur Bayésien `F4` et cache `LRU 64` ATAs. | `0` session à `rtt > 5 ms`, `0` auto-enchère `F3`, CU moyen `Own-WSOL <= 105 000` CU, premier `LANDED` net positif (`PF > 1.2`). |
| **Étape 3** | `92 % -> 96 %` (`+4 %`) | Appliquer le routage mono-rail exclusif par slot (`#E7`), couper `tx_jito` sans `JITO_AUTH_UUID`, corriger `tx_jito` WSOL (`#H4.2`), raccorder un relais bundle `0-revert` authentifié sur les `68 %` de slots non-UE / dislocations `> 5M` L, supprimer `expected_net_raw` du réconciliateur et ajouter la resync SOL/WSOL `30 s` (`#E7`). | `0` collision inter-rails sur un même slot, `0` dérive comptable, monétisation des `68 %` de slots mondiaux à `0` SOL de coût d'échec. |
| **Étape 4** | `96 % -> 100 %` (`+4 %`) | Déployer les automates `24/7/365` : **`Zero-Balance ATA Reaper`** hors chemin critique (`#E2`) + garde `F6`, **Anneau Rotatif d'ALTs** (`Deactivate -> 515 slots -> Close`, `#E5`), **`Treasury & Inventory Balancer` WSOL/SOL + auto-sweep `5EH6qM4b...` (`#E8`)**, comptabilité `i64` lamports + `utc_day` + `PF_50` / `Drawdown HWM` (`#H6`) dans [risk_manager.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/crates/arb-gate/src/risk_manager.rs), et rotation `zstd` WAL/SQL. | Run continu vérifié `> 72 h` avec `0` saturation ALT (`MAX_MANAGED_ALTS`), `0` famine SOL natif, `0` revert `0x6`, et auto-sweep vers `5EH6qM4b...`. |

---

## 9. Audit par Conception & par Escalade Étage par Étage jusqu'au `24/7/365` Sans Bug et PnL Actif (`#E1` à `#E8`)

### 9.1 Méthode d'Audit par Escalade & Chaîne Fermée des 10 Étages

Un binaire HFT qui passe ses tests unitaires à `t = 0` peut tout de même échouer en production continue pour deux raisons distinctes :
1. **Escalade inter-étages (Effet de Second Ordre)** : un correctif conçu localement sur l'Étage $k$ (par exemple exécuter `LiteSVM` sur les TX ShredStream brutes ou fermer une ATA inline en fin de V0) provoque une défaillance en chaîne sur l'Étage $k+1$ ou $k-1$.
2. **Escalade temporelle (`t + 180 s` -> `t + 48 h` -> `t + 365 j`)** : un plafond fixe sans recyclage (`MAX_MANAGED_ALTS = 8`), un cache qui cesse d'accepter de nouveaux pools (`orca_tick_spacing` à `16 384`), ou une asymétrie de trésorerie (profits encaissés en WSOL alors que les frais brûlent du SOL natif) finit mathématiquement par bloquer un bot pourtant rentable.

Le diagramme ci-dessous modélise les **10 Étages fermés** de bout en bout et situe exactement les **`8` vulnérabilités d'escalade (`#E1` à `#E8`)** découvertes par relecture directe du code source :

```mermaid
flowchart TD
    E1["E1 Ingestion ShredStream UDP / Geyser (#E4 bad_batches)"] --> E2["E2 Client ALT Cache & Decodeur 6 DEX (#E1 #E4)"]
    E2 --> E3["E3 GraphCurator 180s & AccountStore (#E1 #E3)"]
    E3 --> E4["E4 Solveur 0-ULP & Enchere F1..F4 (#H1 #H7 #E6)"]
    E4 --> E5["E5 Vue CoW LiteSVM & Calibration CU (#H2 #H3 #E1)"]
    E5 --> E6["E6 Builder V0, Pinocchio & Anneau ALT (#H4 #E2 #E5)"]
    E6 --> E7["E7 Routeur Geographique F5 & Mono-Rail (#H5 #E7)"]
    E7 --> E8["E8 Execution On-Chain Mainnet 6 DEX (#E2)"]
    E8 --> E9["E9 Reconciliateur Verite Terrain & Risk i64 (#H6 #E7)"]
    E9 --> E10["E10 Reaper ATA 60s, Balancer WSOL/SOL & Sweep 5EH6qM4b (#E2 #E8)"]
    E10 -.->|"Recapitalise Native SOL & Recycle ALTs/ATAs"| E6
    E9 -.->|"Retroaction Bayésienne p_hat (F4) & PF_50"| E4
```

### 9.2 Les 8 Bugs de Conception & d'Escalade Inter-Étages Détectés (`#E1` à `#E8`)

#### `#E1` (Escalade Étages `2 -> 5 -> 3`, Critique) — Pourquoi le Replay Direct `LiteSVM` d'une TX ShredStream Brute Échoue à `100 %` et Empoisonne le Backfill Geyser

- **Preuves exactes dans le code** :
  1. Dans [lib.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/crates/arb-svm-sim/src/lib.rs#L605-L611), `InRamSvmSimulator` vérifie `if !is_builtin_or_sysvar(&pid) && !loaded_progs.contains(&pid)` et retourne `IncompleteState("unloaded program ...")`. Or le moteur ne charge que `11` ELFs (nos `6` DEX + Kamino + router + `3` programmes SPL, [frankfurt_b2b_engine.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/src/bin/frankfurt_b2b_engine.rs#L4913-L4922)). Tout wrapper tiers ShredStream (Photon, Axiom, BullX, Trojan, routeurs privés) déclenche un rejet immédiat.
  2. Même sur un swap direct 6 DEX, [lib.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/crates/arb-svm-sim/src/lib.rs#L769-L793) collecte toutes les clés absentes d'`AccountStore` (wallet de l'utilisateur retail, ses ATAs sources/destination, comptes de frais de parrainage) dans `missing_keys` et renvoie `IncompleteState`. Si un appelant passe ces `missing_keys` à `enqueue_backfill_keys` ([frankfurt_b2b_engine.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/src/bin/frankfurt_b2b_engine.rs#L4762-L4773)), `st.track` et `nv_tx_bf` abonnent **des milliers de wallets retail aléatoires sur Geyser**, saturant le quota `262 144` comptes !
  3. Côté décodeur statique, [client_tx_decoder.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/crates/arb-b2b-engine/src/client_tx_decoder.rs#L251-L255) rejette toute TX contenant une instruction auxiliaire hors liste blanche, et `infer_direction_from_user_atas` ([client_tx_decoder.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/crates/arb-b2b-engine/src/client_tx_decoder.rs#L492-L561)) exige pour `RaydiumV4` (`L703`) et `MeteoraDlmm` (`L828`) que les comptes utilisateurs soient strictement les ATAs canoniques ou initialisés dans la même TX — rejetant la quasi-totalité des bots/smart-wallets à comptes PDA non canoniques.
- **Conception sans faille (Architecture 2-Tier CoW Overlay)** :
  - **Tier A (Décodeur élargi `< 15 µs`)** : tolérer dans `scan_wire_ixs_for_client_swap` les programmes auxiliaires dont aucun compte `writable` ne touche une clé de `PoolUniverse` ; inférer le sens sur `MeteoraDlmm` et `RaydiumV4` via l'enregistrement `AccountStore` du compte token utilisateur (`offset 0..32 = mint`, dès que présent) en complément des ATAs canoniques.
  - **Tier B (Vue CoW temporaire pour notre propre TX)** : ne **jamais** simuler une TX retail tierce avec `enqueue_backfill_keys`. Calculer l'état post-swap `0-ULP` via `simulate_virtual_post_client_swap_with_constraints` ([client_tx_decoder.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/crates/arb-b2b-engine/src/client_tx_decoder.rs#L895-L1055)) pour les 6 DEX (et supporter un mini-replay **mono-instruction synthétique** sur compte hub synthétique lorsque la direction brute est extraite d'un wrapper connu), puis injecter ces octets pools/vaults/arrays dans une **surcouche `CoW` éphémère** devant `InRamSvmSimulator` afin de valider **notre propre `tx_swqos`** (dont `100 %` des comptes appartiennent à notre bot et aux pools curés).

#### `#E2` (Escalade Étages `6 -> 8`, Critique) — Piège du Revert `TokenError::NonNativeHasBalance (0x6)` sur `CloseAccount` Memecoin Inline

- **Preuves exactes dans le code** :
  - Dans [router.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/crates/arb-pinocchio-router/src/router.rs#L244-L257), le routeur lit `before = read_token_amount(out_ata)`, exécute le swap, calcule `delta = after - before`, et transmet exactement `cur_in = delta` à la jambe suivante. Si `out_ata` préexistait avec `>= 1` unité brute de poussière (airdrop non sollicité, arrondi résiduel, transfert antérieur), le solde final après la jambe `1` vaut `before > 0`.
  - Dans [token2022_shield.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/crates/arb-graph-curator/src/token2022_shield.rs#L134-L177), les mints `Token-2022` avec extension `TransferFeeConfig` à `0 bps` sont admis ; or `Token-2022` interdit `CloseAccount` tant que des `WithheldAmount` ou certaines extensions d'état persistent.
  - Conséquence directe si l'on ajoutait un `CloseAccount` memecoin inline dans [blackbox_v0.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/crates/arb-b2b-engine/src/blackbox_v0.rs#L1520-L1532) : un arbitrage pourtant gagnant reverterait en `0x6` (`NonNativeHasBalance`) et brûlerait `100 %` du Priority Fee All-Pay sur SWQoS !
- **Conception sans faille (`LRU 64` + `Off-Core Zero-Balance ATA Reaper`)** :
  - Conserver **`0` `CloseAccount` memecoin inline** sur le chemin critique V0.
  - Maintenir un cache chaud **`LRU 64`** d'ATAs actives (`-26 500` CU économisés par trade -> `+18 %` sur `S_Agave`).
  - Exécuter toutes les `60 s` dans une tâche de fond **`Zero-Balance ATA Reaper`** : inspecter par lots `getMultipleAccounts` les ATAs évincées du `LRU 64`, vérifier strictement `amount == 0` (et `withheld_amount == 0` sur `Token-2022`), et fermer jusqu'à `20` ATAs par transaction batch (`5 000` L de frais pour **`+40 785 600` L** récupérés, soit `+0.0408 SOL` net/batch) avec zéro risque de revert sur nos tirs d'arbitrage.

#### `#E3` (Escalade Étage `3`, Critique `24/7`) — Course Critique `retain_tracked` (`1..4 s`) Ré-Abonnant des Zombies & Gel d'`orca_tick_spacing` après `16 384` Pools

- **Preuves exactes dans le code** :
  - Dans [frankfurt_b2b_engine.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/src/bin/frankfurt_b2b_engine.rs#L5639-L5712), `GraphCurator` appelle `store_cur.write().retain_tracked(&active_bytes)` à **`L5639`**, puis lance `rep_watch_tx.send`, attend `50 ms`, exécute `hydrate_missing_accounts_into_store` (`1..4 s` de RPC), et ne publie `uni_cur.store(Arc::clone(&staged_snap))` qu'à **`L5712`**. Pendant toute cette fenêtre de `1..4 s`, le thread temps réel `fra-brain-rt` continue de lire l'**ancien** `shared_universe` alors que ses pools sortants viennent d'être supprimés d'`AccountStore` — provoquant des échecs `IncompleteState` qui rappellent `enqueue_backfill_keys` et réinjectent les comptes pourtant élagués dans `AccountStore` et `full_bin_scope_arc` !
  - Dans [grpc_stream.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/crates/arb-network/src/grpc_stream.rs#L825-L835), `orca_tick_spacing` est borné à `MAX_ORCA_TICK_SPACING_CACHE = 16_384` sans aucune éviction (`else if !orca_cache_cap_warned { warn!(...); }`). En `24/7/365`, dès que `16 384` pools Whirlpool ont été observés au fil des semaines, **tout nouveau pool Orca créé ensuite est définitivement ignoré** par `orca_tick_spacing` !
  - Dans [frankfurt_b2b_engine.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/src/bin/frankfurt_b2b_engine.rs#L4812-L4813), vérifier l'élagage périodique de `geyser_live_pools` sur l'horizon annuel pour empêcher toute dérive mémoire.
- **Conception sans faille** :
  - Inverser strictement l'ordre dans `GraphCurator` : `1. Track + Hydrater staged_snap dans AccountStore -> 2. Publier bin_watch_arc & uni_cur.store(staged_snap) -> 3. Attendre 5 ms (fin de tout solve < 2.3 ms sur l'ancien snapshot) -> 4. Appeler retain_tracked(&active_bytes) et replace_watch_tx`.
  - Remplacer `orca_tick_spacing` (et `geyser_live_pools`) par une table **LRU / élaguée par époque** (`32 768` entrées max avec éviction des pools absents du dernier snapshot `GraphCurator`).

#### `#E4` (Escalade Étage `2`, Majeur `24/7`) — Bannissement d'ALTs dans `flush_alt_batch`, Fuite `last_refresh_ms` & Cécité `shred_bad_batches`

- **Preuves exactes dans le code** :
  - Dans [frankfurt_b2b_engine.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/src/bin/frankfurt_b2b_engine.rs#L5088-L5159), `flush_alt_batch` appelle `rpc_calt.get_multiple_accounts(&batch)` pour jusqu'à `100` `client_alts` manquantes. Tant qu'au moins **une** ALT du lot répond (`!parsed.is_empty()` à `L5101`), la branche `else` (`L5154`) qui retire les clés échouées de `seen_attempted` ne s'exécute **jamais** ! Toutes les autres ALTs du lot dont le RPC était en retard d'un slot (`acct_opt == None`, typique d'une TX ShredStream toute neuve) restent marquées dans `seen_attempted` et sont **bannies à vie** jusqu'à l'overflow `MAX_CLIENT_ALTS * 2`.
  - À `L5064` et `L5113-5120`, lorsque `evict_order.pop_front()` évince une vieille ALT, `last_refresh_ms.remove(&oldest)` n'est jamais appelé -> croissance lente sans borne de `last_refresh_ms` sur `365` jours.
  - Dans [shred_entries.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/crates/arb-network/src/shred_entries.rs#L189-L254), toute erreur sur une transaction d'un `Vec<Entry>` interrompt la boucle `for_each_shred_tx` sur le reste du batch ; or le compteur `bad_batches` reste purement local (`frankfurt_b2b_engine.rs:5263`) sans être exposé dans `[STREAM PULSE]`.
- **Conception sans faille** : Retirer individuellement de `seen_attempted` chaque clé dont `acct_opt` ou le parsing est `None` (avec un court cooldown de `500 ms`), nettoyer `last_refresh_ms.remove(&oldest)` à chaque éviction LRU, et exporter `shred_bad_batches` dans `[STREAM PULSE]` pour alerter immédiatement en cas d'évolution du format binaire Agave.

#### `#E5` (Escalade Étage `6`, Bloquant `> 48 h`) — Saturation Irréversible de `MAX_MANAGED_ALTS = 8` Sans Recyclage On-Chain

- **Preuves exactes dans le code** :
  - [frankfurt_b2b_engine.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/src/bin/frankfurt_b2b_engine.rs#L165) fixe `MAX_MANAGED_ALTS = 8`, et [frankfurt_b2b_engine.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/src/bin/frankfurt_b2b_engine.rs#L9139-L9145) bloque toute création de table (`owned_count >= MAX_MANAGED_ALTS`) dès que `8 x 256 = 2 048` adresses cumulées ont été indexées (`~466 410 240` L = **`0.4664 SOL`** de rent immobilisé d'après les tarifs exacts d'[alt_manager.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/crates/arb-executor/src/alt_manager.rs#L220-L223)).
  - En production `24/7` sur les memecoins PumpSwap / Raydium / Meteora, `2 048` nouveaux comptes pools/vaults sont atteints en `24 à 48 h`. Sans recyclage, le bot ne peut plus compresser aucune nouvelle route (`> 1232` B -> rejet silencieux).
- **Conception sans faille (Anneau Rotatif de Recyclage d'ALTs)** :
  - Limiter à `4` tables actives (`1 024` adresses max = `~0.233 SOL` max) et implémenter un cycle de vie à `4` états dans `AltManager` hors chemin critique : `Active` -> `Retiring` (dès que `> 80 %` des clés d'une ancienne table sont absentes du `PoolUniverse` courant, exclue des nouveaux builds) -> `DeactivateLookupTable` -> attente `>= 515` slots (constante protocole Solana ~`3.5 min`) -> `CloseLookupTable`, récupérant intégralement `58 296 960` L (`0.0583 SOL`) par table vers `payer_pk` en boucle infinie sur `365` jours.

#### `#E6` (Escalade Étage `4`, Critique PnL) — Spirale d'Auto-Enchère & Spoofing sur l'Oracle de Contention `F3`

- **Preuves exactes & scénario d'escalade** :
  - Lors de notre premier jet de `F3`, la mesure des instructions `ComputeBudget` sur ShredStream ([frankfurt_b2b_engine.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/src/bin/frankfurt_b2b_engine.rs#L5279-L5360)) ne filtrait ni l'émetteur ni la validité des verrous.
  - **Double dérive mathématique** : (1) nos propres `tx_swqos` signées par `payer_pk` reviennent dans ShredStream : si `F3` enregistre nos propres frais et mise `1.15 * S_{p85}`, le bot entre en **boucle de rétroaction positive contre lui-même** et converge vers `F_max` ; (2) un attaquant envoyant une TX bidon à `SetComputeUnitLimit = 1 000` CU et `SetComputeUnitPrice = 10 000 000` micro-L (ou verrou `readonly`) polluerait $S_{p85, P}$ et déclencherait une fausse `Zone Morte`.
- **Conception sans faille** : Filtrer strictement `fee_payer != payer_pk`, `40_000 <= CU_limit <= 1_400_000`, présence d'au moins un verrou **`writable`** sur `pool_pk` et `(vault_a || vault_b)`, et borner chaque échantillon à $\le 3 \times \text{médiane}_P$ (Winsorisation intégrée dans la Formule `F3` révisée).

#### `#E7` (Escalade Étages `7 -> 9`, Majeur Fiabilité) — Collision Inter-Rails sur `slot_tx_packed` & Dérive `expected_net_raw` sous Micro-Coupure RPC

- **Preuves exactes dans le code** :
  - Dans [frankfurt_b2b_engine.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/src/bin/frankfurt_b2b_engine.rs#L8451-L8457), `try_claim_slot_tx_budget` consomme l'unique jeton du slot dès qu'un rail (ex. `tx_jito` sans UUID ou `tx_br`) passe devant, bloquant potentiellement `tx_swqos` — ou générant des `Sibling Collisions` lorsqu'un signal Shred puis Geyser touchent des slots adjacents.
  - Dans le réconciliateur ([frankfurt_b2b_engine.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/src/bin/frankfurt_b2b_engine.rs#L9798-L9815)), si `getTransaction` et `get_balance` échouent simultanément sur une transaction confirmée, le code crédite le profit **théorique** `item.expected_net_raw` dans `session_realized_pnl_lamports` et `wallet_lamports` ! Sous une micro-coupure RPC, un trade ayant partiellement glissé pourrait faussement gonfler le solde estimé.
  - Note positive vérifiée à `L10018-10047` : la purge `150-slot TTL` décrémente correctement `infl_rec` (`inflight_txs`) sans fuite de compteur.
- **Conception sans faille** : (1) Routage **mono-rail exclusif par slot** (Europe RTT `<= 12 ms` et spread `< 5M` L -> `tx_swqos` uniquement ; hors Europe ou dislocation `> 5M` L -> relais bundle `0-revert` authentifié uniquement) ; (2) Supprimer le crédit spéculatif `expected_net_raw` à `L9798` (maintenir en attente jusqu'à lecture RPC valide) et ajouter une **resynchronisation vérité terrain `SOL + WSOL` toutes les `30 s`** directement sur les deux comptes `payer_pk` et `own_wsol_ata`.

#### `#E8` (Escalade Étage `10`, Critique Continuité `24/7`) — Famine de SOL Natif face aux Profits Accumulés en WSOL

- **Preuves exactes dans le code** :
  - [router.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/crates/arb-pinocchio-router/src/router.rs#L270-L285) laisse tous les gains nets `Own-WSOL` sur `own_wsol_ata` (`SPL Token WSOL`), tandis que [frankfurt_b2b_engine.rs](file:///C:/Users/EVROSIS/OneDrive/Desktop/solana-arb/src/bin/frankfurt_b2b_engine.rs#L8344-L8357) déduit l'intégralité des frais réseau (`5 000` L base + Priority Fees + rent) du solde **SOL natif** `cur_wal >= min_needed_sol`.
  - **Paradoxe `24/7` garanti** : plus le bot gagne en mode `Own-WSOL`, plus `own_wsol_ata` grossit tandis que `payer_pk` se vide jusqu'à passer sous `min_needed_sol` (`0.085 SOL`) et **paralyser complètement un bot pourtant en plein profit** !
- **Conception sans faille (`Treasury & Inventory Balancer` + Auto-Sweep Cold Wallet)** :
  - Tâche hors chemin critique toutes les `5 min` (déclenchée uniquement lorsque `inflight_txs == 0`) :
    1. **Refuel SOL natif** : si `native_sol < 0.12 SOL` et `own_wsol > target_wsol_floor`, transférer l'excédent WSOL vers une **ATA WSOL éphémère dédiée** et exécuter `CloseAccount` sur cette ATA éphémère (sans jamais fermer `own_wsol_ata` ni couper `fra-brain-rt`) pour recharger instantanément `payer_pk` à `0.25 SOL`.
    2. **Capitalisation puis Auto-Sweep** : conserver les profits dans `own_wsol_ata` jusqu'au plafond configuré `target_wsol_cap` (accroît la capacité de tir sans Kamino), puis transférer automatiquement `50 %` de tout excédent au-dessus de `(target_sol + target_wsol_cap)` vers `5EH6qM4b3mqW2WnagpakTj4YJgyVUCKiJFqr6GoDY6Fe`.

### 9.3 Matrice Maîtresse de Certification `24/7/365` (Les 10 Étages Verrouillés)

| Étage | Composant(s) Rust Clé(s) | Bugs Verrouillés | Invariant Garanti `24/7/365` | Métrique Watchdog Continue |
|---:|---|---|---|---|
| **E1** | `shredstream_grpc.rs`, `shred_entries.rs`, `grpc_stream.rs` | `#E4` | Zéro perte silencieuse ; latence ingestion `< 2 ms` via Raw UDP | `shred_bad_batches == 0`, delta slot `< 15 ms` |
| **E2** | `client_tx_decoder.rs`, `frankfurt_b2b_engine.rs` (`client_alt`) | `#E1`, `#E4` | Décodage souple `6 DEX` ; `seen_attempted` & `last_refresh_ms` bornés | `shred_dec / shred_pool > 70 %`, `shred_cands > 0` |
| **E3** | `GraphCurator`, `AccountStore`, `grpc_stream.rs` | `#E3`, `#E1` | Curation atomique sans zombie ; `orca_tick_spacing` LRU borné | `simgate_stale_abort == 0`, RAM stable `< 4 Go` |
| **E4** | `exact_int_solver.rs`, `blackbox_v0.rs` (`F1..F4`) | `#H1`, `#H7`, `#E6` | Enchère `S_Agave` anti-spoof ; `E[PnL] > 0` avant signature | `PF_50 >= 1.25`, `0` tir en Zone Morte |
| **E5** | `arb-svm-sim/src/lib.rs`, `frankfurt_b2b_engine.rs` | `#H2`, `#H3`, `#E1` | `Clock.slot` exact + `CoW Overlay` sur **notre** `tx_swqos` | Écart CU `< 2 %`, `0` compte tiers en backfill |
| **E6** | `blackbox_v0.rs`, `alt_manager.rs`, `arb-pinocchio-router` | `#H2`, `#H4`, `#E2`, `#E5` | `<= 1232 B`, `<= 64` locks, `SetLoadedAccountsDataSizeLimit`, anneau ALT | `alt_misses == 0`, tables actives `<= 4` |
| **E7** | `leader_schedule.rs`, `erpc_swqos.rs` | `#H5`, `#E7` | Watchdog `RTT_QUIC <= 5 ms`, mono-rail exclusif, Fail-Closed UE | `0` tir `+2/+3 slots`, `0` collision inter-rails |
| **E8** | Programme sBPF `4q6eo6...` (Pinocchio `6 DEX`) | `#E2` | Chaînage dynamique, garde `0x300`/`0x301`, zéro `CloseAccount` memecoin | `0` revert inattendu hors course `0x300/0x301` |
| **E9** | Réconciliateur `reconcile_rx`, `risk_manager.rs` | `#H6`, `#E7` | Comptabilité `i64` lamports, rollover `utc_day`, resync `30 s` SOL/WSOL | Écart comptable `== 0 L` |
| **E10** | `ATA Reaper (60 s)` + `Treasury Balancer (5 min)` + `zstd` | `#E2`, `#E8`, `#H6` | `0` fuite rent ATA/ALT, `SOL natif >= 0.12`, sweep `5EH6qM4b...` | Frais de rent récupérés `100 %`, disque stable |

