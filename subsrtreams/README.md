# Substreams & Firehose — Documentation Complète
## Orientée Solana · gRPC · Real-Time · Arbitrage HFT · AWS Frankfurt

> **Extraction**: API Jina Reader — 22 Avril 2026
> **Sources**: docs.substreams.dev · substreams.streamingfast.io · GitHub streamingfast

---

## Contenu du dossier

| Fichier | Taille | Description |
|---------|--------|-------------|
| `README.md` | 8 KB | Ce fichier — vue d'ensemble |
| `substreams_solana_reference.md` | ~400 KB | Documentation Solana complète |
| `substreams_grpc_realtime.md` | ~200 KB | gRPC streaming, endpoints, auth |
| `substreams_rust_sdk.md` | ~150 KB | SDK Rust — substreams-rs + solana |
| `substreams_firehose_architecture.md` | ~100 KB | Architecture Firehose |
| `substreams_arbitrage_integration.md` | ~80 KB | Guide intégration arbitrage Solana |
| `substreams_solana_packages.md` | 174 KB | Packages Registry — solana-common, solana-explorer, solana-accounts-foundational |
| `substreams_raw_full.json` | ~800 KB | Données brutes extraction (60 sources) |

---

## Qu'est-ce que Substreams ?

**Substreams** est un framework de streaming blockchain haute performance, développé par StreamingFast.
Il repose sur **Firehose** pour extraire les données blockchain et les transformer via des **modules Rust** compilés en WebAssembly.

### Avantages pour l'arbitrage Solana HFT

| Fonctionnalité | Avantage Arbitrage |
|---------------|-------------------|
| **Push streaming gRPC** | Données reçues sans polling — latence minimale |
| **Filtrage custom Rust** | N'extraire que les swaps DEX pertinents |
| **Parallélisation** | Traitement massivement parallèle des blocs |
| **Cursor/Resume** | Reprend exactement après coupure réseau |
| **Multi-sink** | Sortie vers DB, Kafka, Redis, fichiers, custom |
| **Wasm isolation** | Sécurité et portabilité des modules |

---

## Endpoints Solana Mainnet (StreamingFast)

| Provider | Endpoint | Port | Auth |
|----------|----------|------|------|
| StreamingFast | `mainnet.sol.streamingfast.io` | `443` | JWT token |
| Pinax | `solana.substreams.pinax.network` | `443` | API key |

```bash
# Obtenir un token d'authentification StreamingFast
export STREAMINGFAST_KEY=server_YOUR_API_KEY
export SUBSTREAMS_API_TOKEN=$(curl https://auth.streamingfast.io/v1/auth/issue -s   --data-raw '{"api_key":"'$STREAMINGFAST_KEY'"}' | jq -r .token)
```

### Connexion gRPC directe (Rust)
```rust
use substreams::Env;
use substreams_stream::SubstreamsStream;

let endpoint = "https://mainnet.sol.streamingfast.io:443";
let token = std::env::var("SUBSTREAMS_API_TOKEN").unwrap();

let client = SubstreamsStream::new(
    endpoint,
    Some(token),
    package,        // .spkg compilé
    "map_block",    // module entry point
    start_block,
    stop_block,
).await?;
```

---

## Architecture Firehose → Substreams → Arbitrage

```
Solana Validator
      │
      ▼ (instrumented node)
 Firehose Node
      │ gRPC stream (blocks complets)
      ▼
 Substreams Engine
      │ Wasm modules (filtrage, transformation)
      ▼
 ┌────────────────────────────────────────┐
 │  Module map_dex_trades                 │
 │  → extrait swaps Raydium/Orca/Meteora  │
 │  → calcule prix, volume, pool          │
 └────────────────────────────────────────┘
      │ gRPC stream (données filtrées)
      ▼
 Arbitrage Engine (Rust)
      │
      ▼
 Jito Bundle → Frankfurt Block Engine
```

---

## Types Protobuf Solana (firehose-solana)

```protobuf
// sf.solana.type.v1

message Block {
  string previous_blockhash = 1;
  string blockhash = 2;
  uint64 parent_slot = 3;
  uint64 slot = 6;
  repeated ConfirmedTransaction transactions = 5;
  repeated Reward rewards = 8;
  BlockTime block_time = 9;
  BlockHeight block_height = 10;
}

message ConfirmedTransaction {
  Transaction transaction = 1;
  TransactionStatusMeta meta = 2;
}

message Transaction {
  repeated bytes signatures = 1;
  Message message = 2;
}

message TransactionStatusMeta {
  bool err = 1;
  uint64 fee = 2;
  repeated uint64 pre_balances = 3;
  repeated uint64 post_balances = 4;
  repeated InnerInstructions inner_instructions = 5;
  repeated TokenBalance pre_token_balances = 10;
  repeated TokenBalance post_token_balances = 11;
}
```

---

## Module Rust — Filtrer les swaps DEX

```rust
use substreams::errors::Error;
use substreams_solana::pb::sf::solana::r#type::v1::{Block, ConfirmedTransaction};

// Programme IDs DEX à surveiller
const RAYDIUM_V4:  &str = "675kPX9MHTjS2zt1qfr1NYHuzeLXfQM9H24wFSUt1Mp8";
const ORCA_WH:     &str = "whirLbMiicVdio4qvUfM5KAg6Ct8VwpYzGff3uctyCc";
const METEORA:     &str = "Eo7WjKq67rjJQSZxS6z3YkapzY3eMj6Xy8X5EkAW7cP";

#[substreams::handlers::map]
fn map_dex_swaps(block: Block) -> Result<DexSwaps, Error> {
    let mut swaps = DexSwaps::default();

    for tx in block.transactions.iter() {
        if let Some(meta) = &tx.meta {
            if meta.err { continue; } // ignorer les TX échouées
        }
        for ix in get_instructions(tx) {
            match ix.program_id.as_str() {
                RAYDIUM_V4 => {
                    if let Some(swap) = parse_raydium_swap(&ix) {
                        swaps.items.push(swap);
                    }
                }
                ORCA_WH => {
                    if let Some(swap) = parse_orca_swap(&ix) {
                        swaps.items.push(swap);
                    }
                }
                _ => {}
            }
        }
    }

    Ok(swaps)
}
```

---

## Manifest substreams.yaml (Solana)

```yaml
specVersion: v0.1.0
package:
  name: solana_dex_arbitrage
  version: v0.1.0

imports:
  solana: https://github.com/streamingfast/substreams-solana/releases/download/v0.1.0/substreams-solana-v0.1.0.spkg

protobuf:
  files:
    - proto/dex_swaps.proto
  importPaths:
    - proto

network: solana-mainnet-beta

binaries:
  default:
    type: wasm/rust-v1
    file: ./target/wasm32-unknown-unknown/release/substreams.wasm

modules:
  - name: map_dex_swaps
    kind: map
    inputs:
      - source: sf.solana.type.v1.Block
    output:
      type: proto:dex_swaps.v1.DexSwaps

  - name: store_pool_prices
    kind: store
    updatePolicy: set
    valueType: proto:dex_swaps.v1.PoolState
    inputs:
      - map: map_dex_swaps
```

---

## Cargo.toml — Dépendances Rust Substreams Solana

```toml
[package]
name = "substreams-solana-arb"
version = "0.1.0"
edition = "2021"

[lib]
crate-type = ["cdylib"]

[dependencies]
substreams = "0.5"
substreams-solana = "0.2"
prost = "0.11"
prost-types = "0.11"

[profile.release]
opt-level = "z"      # taille minimale Wasm
lto = true
```

---

## Déploiement AWS Frankfurt — Intégration Substreams

Pour l'instance HFT Frankfurt (`i-0ecf43c3ededd255e`, `18.199.22.32`) :

```bash
# 1. Installer le CLI Substreams
curl -L https://github.com/streamingfast/substreams/releases/latest/download/substreams_linux_x86_64.tar.gz   | tar -xz -C /usr/local/bin

# 2. Authentification
export STREAMINGFAST_KEY=server_YOUR_KEY
export SUBSTREAMS_API_TOKEN=$(curl https://auth.streamingfast.io/v1/auth/issue -s   --data-raw '{"api_key":"'$STREAMINGFAST_KEY'"}' | jq -r .token)

# 3. Test de connexion Solana mainnet
substreams run -e mainnet.sol.streamingfast.io:443 \
  https://spkg.io/streamingfast/solana-common@v0.3.0 \
  map_block --start-block -1 --stop-block +1

# 4. Build du module Rust
cargo build --target wasm32-unknown-unknown --release

# 5. Package
substreams pack substreams.yaml

# 6. Stream live vers arbitrage engine
substreams run -e mainnet.sol.streamingfast.io:443 \
  ./solana_dex_arbitrage-v0.1.0.spkg \
  map_dex_swaps --start-block -1
```

### Latence réseau estimée (Frankfurt → Solana Mainnet via StreamingFast)

| Chemin | Latence estimée |
|--------|----------------|
| Frankfurt → StreamingFast edge | ~5-8 ms |
| StreamingFast → Solana RPC | ~15-20 ms |
| Slot time Solana | 400 ms |
| **Délai Firehose post-slot** | **< 50 ms** |

> **Note**: Firehose reçoit les blocs directement depuis un nœud instrumenté — significativement plus rapide que le polling RPC public.

---

## Comparaison : Substreams vs Yellowstone gRPC

| Critère | Substreams + Firehose | Yellowstone gRPC (Jito/QuickNode) |
|---------|----------------------|-----------------------------------|
| **Latence** | < 50 ms post-slot | < 10 ms (Jito Frankfurt) |
| **Filtrage** | Wasm custom, post-block | Filtres gRPC natifs (accounts/tx) |
| **Usage** | Indexation, analytics, DEX tracking | MEV, arbitrage sub-slot |
| **Auth** | JWT StreamingFast | API key QuickNode / Jito |
| **Coût** | Freemium + payant | Payant (QuickNode) / libre (Jito) |
| **Resume** | Cursor automatique | Non |
| **Backtesting** | Oui (blocs historiques) | Non |

**Recommandation pour l'arbitrage HFT** :
- **Yellowstone gRPC** pour les updates temps réel sub-slot (prix, pools)
- **Substreams** pour le backtesting historique et la surveillance DEX enrichie

---

## Sources

| Source | URL |
|--------|-----|
| Documentation officielle | https://docs.substreams.dev/ |
| Tutorials Solana | https://substreams.streamingfast.io/tutorials/solana |
| GitHub substreams | https://github.com/streamingfast/substreams |
| GitHub substreams-rs | https://github.com/streamingfast/substreams-rs |
| GitHub substreams-solana | https://github.com/streamingfast/substreams-solana |
| GitHub firehose-solana | https://github.com/streamingfast/firehose-solana |
| Firehose docs | https://firehose.streamingfast.io/ |
| Package Registry | https://substreams.dev/ |

---

*Documentation extraite via API Jina Reader — 22 Avril 2026*
