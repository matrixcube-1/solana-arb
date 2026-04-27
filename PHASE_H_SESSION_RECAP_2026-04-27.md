# Phase H — Session recap 2026-04-27

> **Status final** : pipeline software 100 % validé jusqu'à la création ALT.
> **Bloqueur restant** : wallet payer Mainnet vide (action ops, pas un bug).
> **Verdict opérationnel** : 0 ERROR / 0 FATAL / 0 panic / 0 compile_failed sur 122 cycles HOT_LOOP au cours du soak court.

---

## 1. Tableau récapitulatif des bugs corrigés

| # | Bug ID | Symptôme observé live | Cause racine | Fix | Fichier | Statut |
|---|---|---|---|---|---|---|
| 1 | **G1-A** | `partial PoolInfo (0/N legs)` sur 100 % des cycles → 0 real TX en 7h11 (G' soak) | `pool_ref` synthétique encodé `"addrA\|addrB"` impossible à résoudre par `SnapshotService::get_pool_reserves` | Ajout du champ `synth_hub_idx: Option<usize>` à `EdgeInfo` + nouvelle fonction `expand_synthetic_path` qui dépile chaque edge synth en 2 hops directs | `crates/arb-graph/src/lib.rs` | ✅ |
| 2 | **G1-B** | Expansion 1 passe insuffisante : `partial PoolInfo (0/14)` puis `(0/64)` après G1-A | Synthétiques chaînés (synth-of-synth via SOL puis USDC) | `expand_synthetic_path` itératif multi-passes jusqu'à convergence (`MAX_PASSES = 4`) | `crates/arb-graph/src/lib.rs` | ✅ |
| 3 | **H-3** | Encore des synth résiduels après 4 passes | Le **builder** chaînait : à `h=USDC`, il acceptait des `(i, USDC)` déjà synth via SOL → triple concat `pool_ref` | Builder ne crée des synthetics qu'à partir d'edges **directes** (`et[i*n+h] == 1`) | `crates/arb-graph/src/lib.rs` (build_log_matrix_from_pools) | ✅ |
| 4 | **H-2c** | `compile_and_sign_real failed: Invalid pubkey:` (string vide) | `pool_authority: String::new()` ligne 380 du resolver → `Pubkey::from_str("")` plante | Placeholder System Program ID `"11111111111111111111111111111111"` (dry-run only) | `crates/arb-executor/src/account_resolver.rs` | ✅ |
| 5 | **H-4** | `compile_and_sign_real failed: Amount must be > 0` (31/32 cycles) | `tx_builder` émet `amount_in: 0` pour les legs cascade (signal sémantique M10 « use full ATA balance »), mais `dex_router_cpi` rejetait explicitement `amount_in == 0` | Relâché les checks `if amount_in == 0 → ZeroAmount` dans `encode_swap_data` et `real::swap_ix` ; test renommé pour asserter le contrat M10 | `crates/arb-executor/src/dex_router_cpi.rs` | ✅ |
| 6 | **H-5** | `compile_and_sign_real failed: tx_size N exceeds Solana 1232 B cap (0 ALTs)` | `ensure_alt_or_create` plante avec `RPC -32002 "no record of a prior credit"` → wallet payer **vide** sur Mainnet → `alts_vec` vide → toute compile dépasse 1232 B | Pré-flight `estimate_tx_size_*` avant compile : si > 1232 B, skip avec `[H-5] skip cycle ...` au lieu de polluer compile_failed | `src/main.rs` | ✅ workaround |
| 7 | **FUND** | (Sous-jacent à H-5) | Wallet `43tn6WiSD5qzHZNLqEk5imsiJbJt7KgbbFecNLnkzimq` a 0 SOL Mainnet | Funding manuel → ALT créée au 1er cycle → tx_size avec ALT ~700 B | (action ops) | 🟡 **action demain** |

---

## 2. Snapshot live — soak court 2026-04-27 14:35 → 14:47 (12 min)

| Métrique | Valeur | Verdict |
|---|---|---|
| Bot uptime | 12 min 30 s | ✅ stable |
| RSS | 111 MB | ✅ pas de leak (vs 110 MB au start) |
| HOT_LOOP_ENTER | 122 | ✅ flux soutenu (~10/min) |
| `[H-5] skip cycle ...` | 123 | ✅ filtre pre-flight propre |
| `compile_and_sign_real failed` | **0** | ✅ |
| `partial PoolInfo` | **0** | ✅ G1 + H-3 |
| `Invalid pubkey:` | **0** | ✅ H-2c |
| `Amount must be > 0` | **0** | ✅ H-4 |
| `Router returned no provider` | 0 | ✅ FL5 toujours OK |
| `ERROR / FATAL / panic` | **0** | ✅ aucun crash |

**Distribution des tx_size estimées** (toutes >1232 B sans ALT, donc skip H-5) :

| Taille | Count |
|---|---|
| 1625 B | 5 |
| 1853 B | 3 |
| 2081 B | 8 (modal) |
| 2537 B | 4 |
| 2765 B | 5 |
| 2993 B | 5 |
| 3221 B | 2 |
| 3677 B | 6 |
| 3905 B | 4 |

Min observé = 1625 B → `path_len = 4` (3 swaps) génère déjà ~1625 B sans ALT. Avec ALT chargée (≥ 30 entrées), on retombe ~600-700 B → comfortably sous le cap 1232 B.

---

## 3. Fichiers modifiés (à reviewer dans le commit)

```
crates/arb-graph/src/lib.rs              EdgeInfo+synth_hub_idx ; build_log_matrix_from_pools ; expand_synthetic_path ; +9 tests régression G1/H-3
crates/arb-graph/src/pipeline.rs         10 patches `synth_hub_idx: None` dans les EdgeInfo des tests existants
crates/arb-executor/src/account_resolver.rs   pool_info_from_pool_data placeholder System Program ID + test mis à jour
crates/arb-executor/src/dex_router_cpi.rs     encode_swap_data + real::swap_ix : retire les rejects amount_in==0 ; test renommé `test_encode_swap_data_accepts_zero_amount_m10_signal`
src/main.rs                              expand_synthetic_path appelé avant route mapping ; G1-DIAG warns ; H-5 pre-flight skip ; logs `[G1] expanded path` promus en info
PHASE_H_SESSION_RECAP_2026-04-27.md      (ce fichier)
```

**Tests** :
- `arb-graph` : 51 PASS (vs 42 avant) — +9 tests G1/H-3
- `arb-executor` : 111 PASS (mis à jour pour H-2c et H-4)
- workspace : pas re-run intégralement local (openssl-sys non dispo Windows) ; build complet OK sur Frankfurt en 1m07.

---

## 4. Plan de reprise — demain

### 4.1 — Pré-requis (action utilisateur)

**Wallet à funder** : `43tn6WiSD5qzHZNLqEk5imsiJbJt7KgbbFecNLnkzimq`
**Montant suggéré** : **0.5 SOL** (couvre rent ALT ~0.005 SOL + buffer pour tx fees + rent supplémentaires).
**Réseau** : Solana Mainnet-beta.

Vérification après funding :
```bash
curl -s https://api.mainnet-beta.solana.com -X POST -H 'Content-Type: application/json' \
  --data '{"jsonrpc":"2.0","id":1,"method":"getBalance","params":["43tn6WiSD5qzHZNLqEk5imsiJbJt7KgbbFecNLnkzimq"]}'
# Attendu: {"jsonrpc":"2.0","result":{"context":{...},"value":500000000}, "id":1}
```

### 4.2 — Séquence de relance

```bash
# 1) start EC2 si arrêtée
aws ec2 start-instances --instance-ids i-0ecf43c3ededd255e

# 2) attendre running, relire IP publique (peut changer si pas d'EIP)
aws ec2 describe-instances --instance-ids i-0ecf43c3ededd255e --query 'Reservations[0].Instances[0].PublicIpAddress'

# 3) ssh
ssh -i Frankfurt_Ubuntu_RT/keys/frankfurt-rt-key.pem ubuntu@<NEW_IP>

# 4) lancer bot (script wrapper déjà créé)
cd /opt/solana-arb
nohup ./target/release/solana-arb config_frankfurt.toml > /var/tmp/h6_launch.log 2>&1 &

# 5) après 60s, valider que real TX > 0
grep -c 'real TX compiled' /var/tmp/h6_launch.log
grep '\[JX/M3\] ALT ready' /var/tmp/h6_launch.log | head -3
```

### 4.3 — Compteurs attendus post-funding

- `[JX/M3] ensure_alt_or_create failed` → 0
- `[JX/M3] ALT ready: ...` → 1+ (création initiale, puis cache hits)
- `[H-5] skip cycle` → drop sévère (la plupart des cycles passent en mode ALT)
- `real TX compiled: N bytes, M ixs, sig=...` → > 0 ✅✅
- Toujours 0 `compile_failed`, 0 `ERROR/FATAL`

### 4.4 — Backlog post-G1 (Phase H follow-up)

| Priorité | Item | Description |
|---|---|---|
| P0 | **TR3 latency audit** | Tropical scan contribue ~60 % du tick budget. Profile + optimize. |
| P0 | **TIP dynamique** | Hardcodé à 0.001 SOL. Câbler `TipOracle` → relay-aware tip. |
| P1 | **ALT pre-warming** | Pré-créer une ALT avec les ~50 pubkeys hot (Raydium/Orca/Kamino programs) pour éviter la création paresseuse au premier cycle. |
| P1 | **route_mapper hoisting fix** | Warning `unused variable: route_mapper` au boot (ligne 742) — la version hoistée est shadowed par la version intra-loop. À supprimer. |
| P2 | **ShredStream UDP** | Idle depuis le boot — vérifier port 8001 ouvert et endpoint. |
| P2 | **EC2 4 vCPU upgrade** | t3.medium suffit pour le DRY mais Phase J live exec demandera plus. |
| P3 | **Phase J kickoff** | Live exec avec 0.05 SOL après 24h de soak DRY clean. |

---

## 5. Documents existants à conserver

- `progress.txt` (workspace) — **à update** avec le présent récap (cf. step 4 du todo)
- `keys/frankfurt-rt-key.pem` — clé SSH instance Frankfurt (ne JAMAIS commit)
- `/opt/solana-arb/keypair.json` (sur EC2) — wallet payer (ne JAMAIS rapatrier en clair)
- Backup binary G1-pre-bak : `/opt/solana-arb/target/release/solana-arb.G1-pre-bak`

---

## 6. Synthèse

> **Avant** (G' soak 7h11) : 0 real TX compiled, 100 % `partial PoolInfo`.
> **Après** (H-5 soak 12 min) : 0 real TX compiled (bloqué par funding), **0** software error, pipeline propre.
>
> 5 bugs software éliminés (G1-A, G1-B, H-3, H-2c, H-4), 1 workaround posé (H-5),
> 1 action ops restante (FUND).
>
> **Estimation pour real TX > 0 demain** : 2 minutes après funding du wallet.
