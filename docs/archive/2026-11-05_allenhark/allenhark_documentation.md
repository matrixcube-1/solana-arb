# AllenHark Infrastructure Documentation

> **Source**: https://allenhark.com/docs  
> **Date d'extraction**: 20 Avril 2026  
> **Documentation complète**: gRPC Streaming, AllenHark Relay, Slipstream, ShredStream, UDP Fragment Handling

---

# Table des matières

1. [RPC Access](#1-rpc-access)
2. [gRPC Streaming](#2-grpc-streaming)
3. [Solana gRPC Streaming API](#3-solana-grpc-streaming-api)
4. [AllenHark Relay](#4-allenhark-relay)
5. [Slipstream](#5-slipstream)
6. [AllenHark Shreds (ShredStream)](#6-allenhark-shreds-shredstream)
7. [UDP Fragment Handling](#7-udp-fragment-handling)

---

# 1. RPC Access

AllenHark fournit des endpoints Solana RPC standard optimisés pour haute performance.

## Connection

Connexion via **IP Whitelisting** (pas de clés API requises). Une fois votre IP serveur whitelistée, accès direct à l'endpoint.

### Endpoints

```
http://[IP_ADDRESS]:[PORT]
ws://[IP_ADDRESS]:[PORT]
```

### Exemple Node.js (@solana/web3.js)

```javascript
import { Connection } from '@solana/web3.js';

const connection = new Connection(
  'http://[IP_ADDRESS]:[PORT]',
  'confirmed'
);

const version = await connection.getVersion();
console.log('Connection established:', version);
```

### Exemple Rust (solana-client)

```rust
use solana_client::rpc_client::RpcClient;

let rpc_url = "http://[IP_ADDRESS]:[PORT]";
let client = RpcClient::new(rpc_url.to_string());

let version = client.get_version().unwrap();
println!("Connection established: {:?}", version);
```

### Exemple cURL

```bash
curl http://[IP_ADDRESS]:[PORT] \
  -X POST \
  -H "Content-Type: application/json" \
  -d '{
    "jsonrpc": "2.0",
    "id": 1,
    "method": "getHealth"
  }'
```

---

# 2. gRPC Streaming

Streaming temps réel de comptes et transactions via gRPC haute performance. Propulsé par des plugins Geyser personnalisés.

## Features

- **Sub-millisecond Latency**: Plus rapide que WebSocket
- **Account Streaming**: Mises à jour de comptes en temps réel
- **Transaction Streaming**: Données de transactions pré-confirmation
- **Block Streaming**: Données de blocs complètes à la production
- **Filtered Streams**: Souscription à des comptes/programmes spécifiques

## Endpoint

Connexion via **IP Whitelisting** (pas de clés API requises).

```
http://[IP_ADDRESS]:[PORT]
```

## Proto Definition

Fichier proto Solana Geyser standard nécessaire:

```bash
# Télécharger le proto
curl -o geyser.proto https://raw.githubusercontent.com/rpcpool/yellowstone-grpc/master/yellowstone-grpc-proto/proto/geyser.proto
```

[Lien vers le proto standard](https://github.com/rpcpool/yellowstone-grpc/blob/master/yellowstone-grpc-proto/proto/geyser.proto)

## Installation

### Node.js

```bash
npm install @grpc/grpc-js @grpc/proto-loader
```

### Rust

```toml
[dependencies]
tonic = "0.10"
prost = "0.12"
tokio = { version = "1.0", features = ["full"] }
yellowstone-grpc-proto = "1.4.0"
```

## Usage Node.js

```javascript
const grpc = require('@grpc/grpc-js');
const protoLoader = require('@grpc/proto-loader');

// Load the protobuf definition
const packageDefinition = protoLoader.loadSync('geyser.proto', {
  keepCase: true,
  longs: String,
  enums: String,
  defaults: true,
  oneofs: true
});
const proto = grpc.loadPackageDefinition(packageDefinition).geyser;

// Create client (Note: insecure credentials since traffic is direct to IP)
const client = new proto.Geyser('[IP_ADDRESS]:[PORT]', grpc.credentials.createInsecure());

// Metadata (Not needed if IP is whitelisted)
const metadata = new grpc.Metadata();

// Create stream
const stream = client.subscribe(metadata);

stream.on('data', (data) => {
  console.log('Update received:', data);
});

stream.on('error', (error) => {
  console.error('Stream error:', error);
});

// Send subscription request
const request = {
  accounts: {
    'client': {
      account: [],
      owner: [],
      filters: []
    }
  },
  slots: {},
  transactions: {},
  blocks: {},
  blocksMeta: {},
  commitment: 'processed',
  entry: {}
};

stream.write(request);
```

## Usage Rust

```rust
use yellowstone_grpc_proto::geyser::geyser_client::GeyserClient;
use yellowstone_grpc_proto::geyser::{SubscribeRequest, SubscribeRequestFilterAccounts};
use tonic::transport::{Channel, ClientTlsConfig};
use tonic::Request;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
  // Note: Use http for whitelisted connections
  let endpoint = Channel::from_static("http://[IP_ADDRESS]:[PORT]");

  let channel = endpoint.connect().await?;
  let mut client = GeyserClient::new(channel);

  let request = SubscribeRequest {
    accounts: [("client".to_string(), SubscribeRequestFilterAccounts {
      account: vec![],
      owner: vec![],
      filters: vec![],
    })].into_iter().collect(),
    slots: Default::default(),
    transactions: Default::default(),
    blocks: Default::default(),
    blocks_meta: Default::default(),
    commitment: Some(1), // Processed
    entry: Default::default(),
  };

  let mut stream = client.subscribe(std::iter::once(request)).await?.into_inner();

  while let Some(message) = stream.message().await? {
    println!("Update received: {:?}", message);
  }

  Ok(())
}
```

## Performance Tips

1. **Use Filters**: Réduisez la bande passante avec des filtres spécifiques
2. **Batch Processing**: Traitez les mises à jour par lots
3. **Connection Pooling**: Plusieurs streams pour débit élevé
4. **Backpressure Handling**: Implémentez le contrôle de flux

## Error Handling

```javascript
stream.on('error', (error) => {
  console.error('Stream error:', error);
  // Implement reconnection logic
});

stream.on('end', () => {
  console.log('Stream ended, reconnecting...');
  // Reconnect
});
```

---

# 3. Solana gRPC Streaming API

API de streaming Solana haute performance propulsée par le plugin Yellowstone Geyser. Stream temps réel des mises à jour de comptes, transactions, blocs et notifications de slots directement depuis le validateur avec latence sub-millisecond — significativement plus rapide que WebSocket ou les alternatives basées sur polling.

## Pourquoi gRPC plutôt que WebSocket?

**gRPC est le protocole préféré pour:**
- Bots HFT (High Frequency Trading)
- Searchers MEV
- Systèmes d'arbitrage
- Snipers
- Analytics temps réel
- Toute application où la latence est critique

## Getting Started

### 1. Obtenir votre Endpoint

Rejoindre le [Discord AllenHark](https://discord.gg/JpzS72MAKG) pour demander l'accès gRPC. Votre IP serveur sera whitelistée pour connexion directe — pas de clés API nécessaires.

### 2. Installer les Dépendances

#### Node.js

```bash
npm install @grpc/grpc-js @grpc/proto-loader
```

#### Rust

```toml
[dependencies]
yellowstone-grpc-client = "6.0.0"
yellowstone-grpc-proto = "6.0.0"
tokio = { version = "1.0", features = ["full"] }
tonic = "0.12"
futures = "0.3"
```

### 3. Obtenir le fichier Proto

```bash
curl -o geyser.proto https://raw.githubusercontent.com/rpcpool/yellowstone-grpc/master/yellowstone-grpc-proto/proto/geyser.proto
```

### 4. Connecter et Souscrire

#### Node.js

```javascript
const grpc = require('@grpc/grpc-js');
const protoLoader = require('@grpc/proto-loader');

const packageDef = protoLoader.loadSync('geyser.proto', {
  keepCase: true, longs: String, enums: String, defaults: true, oneofs: true
});
const proto = grpc.loadPackageDefinition(packageDef).geyser;
const client = new proto.Geyser('[IP_ADDRESS]:[PORT]', grpc.credentials.createInsecure());

const stream = client.subscribe(new grpc.Metadata());

stream.on('data', (update) => {
  if (update.account) {
    console.log('Account update:', update.account.account.pubkey);
  } else if (update.transaction) {
    console.log('Transaction:', update.transaction.transaction.signature);
  } else if (update.slot) {
    console.log('Slot:', update.slot.slot);
  }
});

stream.on('error', (err) => {
  console.error('Stream error:', err.message);
  // Implement reconnection logic here
});

// Subscribe to all slot updates and Raydium program accounts
stream.write({
  accounts: {
    raydium: {
      account: [],
      owner: ['675kPX9MHTjS2zt1qfr1NYHuzeLXfQM9H24wFSUt1Mp8'],
      filters: []
    }
  },
  slots: { slots: {} },
  transactions: {},
  blocks: {},
  blocksMeta: {},
  commitment: 1, // Processed
  entry: {},
  accountsDataSlice: [],
  ping: null
});
```

#### Rust

```rust
use yellowstone_grpc_client::GeyserGrpcClient;
use yellowstone_grpc_proto::prelude::*;
use std::collections::HashMap;
use futures::StreamExt;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
  let mut client = GeyserGrpcClient::build_from_uri("http://[IP_ADDRESS]:[PORT]")
    .connect()
    .await?;

  // Subscribe to Raydium program accounts and all slots
  let mut accounts = HashMap::new();
  accounts.insert("raydium".to_string(), SubscribeRequestFilterAccounts {
    account: vec![],
    owner: vec!["675kPX9MHTjS2zt1qfr1NYHuzeLXfQM9H24wFSUt1Mp8".to_string()],
    filters: vec![],
    nonempty_txn_signature: None,
  });

  let mut slots = HashMap::new();
  slots.insert("slots".to_string(), SubscribeRequestFilterSlots {
    filter_by_commitment: None,
    interleave_updates: None,
  });

  let request = SubscribeRequest {
    accounts,
    slots,
    transactions: HashMap::new(),
    blocks: HashMap::new(),
    blocks_meta: HashMap::new(),
    commitment: Some(CommitmentLevel::Processed as i32),
    entry: HashMap::new(),
    accounts_data_slice: vec![],
    ping: None,
    from_slot: None,
    transactions_status: HashMap::new(),
  };

  let (_, mut stream) = client.subscribe_with_request(Some(request)).await?;

  while let Some(msg) = stream.next().await {
    match msg?.update_oneof {
      Some(UpdateOneof::Account(account)) => {
        println!("Account update: {:?}", account);
      }
      Some(UpdateOneof::Slot(slot)) => {
        println!("Slot: {}", slot.slot);
      }
      _ => {}
    }
  }

  Ok(())
}
```

## Référence API

### Méthodes Unary (Request/Response)

- `GetLatestBlockhash`
- `GetBlockHeight`
- `GetSlot`
- `GetBlock`
- `GetTransaction`
- `GetVersion`
- `GetGenesisHash`
- `GetFeeForMessage`
- `IsBlockhashValid`
- `Subscribe`

### Filtres de Souscription

- **Accounts**: Souscription aux mises à jour de comptes
- **Transactions**: Souscription aux transactions
- **TransactionStatus**: Souscription aux statuts de transaction
- **Blocks**: Souscription aux blocs complets
- **BlockMeta**: Souscription aux métadonnées de blocs
- **Slots**: Souscription aux notifications de slots
- **Entries**: Souscription aux entrées
- **Programs**: Souscription aux programmes

## Patterns Communs

### Monitorer un Pool DEX (ex: Raydium AMM)

```javascript
stream.write({
  accounts: {
    pool: {
      account: ['POOL_ACCOUNT_PUBKEY'],
      owner: [],
      filters: []
    }
  },
  slots: {},
  transactions: {},
  blocks: {},
  blocksMeta: {},
  commitment: 1,
  entry: {}
});
```

### Tracker toutes les Transactions d'un Programme

```javascript
stream.write({
  accounts: {},
  slots: {},
  transactions: {
    pumpfun: {
      vote: false,
      failed: false,
      account_include: ['6EF8rrecthR5Dkzon8Nwu78hRvfCKubJ14M5uBEwF6P'],
      account_exclude: [],
      account_required: []
    }
  },
  blocks: {},
  blocksMeta: {},
  commitment: 1,
  entry: {}
});
```

### Watch Multiple Wallets

```javascript
stream.write({
  accounts: {
    wallets: {
      account: [
        'WALLET_PUBKEY_1',
        'WALLET_PUBKEY_2',
        'WALLET_PUBKEY_3'
      ],
      owner: [],
      filters: []
    }
  },
  slots: {},
  transactions: {},
  blocks: {},
  blocksMeta: {},
  commitment: 1,
  entry: {}
});
```

## Performance Tips

1. **Utilisez les filtres serveur**: Ne souscrivez qu'aux comptes et programmes nécessaires
2. **Traitement asynchrone**: Utilisez des worker threads ou canaux async
3. **Implémentez la reconnexion**: Les streams gRPC peuvent se déconnecter
4. **Utilisez processed commitment**: Pour la plus faible latence
5. **Batch state updates**: Si vous recevez beaucoup de mises à jour par seconde

## Error Handling et Reconnexion

```javascript
function connectWithRetry() {
  const stream = client.subscribe(new grpc.Metadata());

  stream.on('data', handleUpdate);

  stream.on('error', (err) => {
    console.error('Stream error:', err.message);
    setTimeout(connectWithRetry, 1000); // Reconnect after 1 second
  });

  stream.on('end', () => {
    console.log('Stream ended, reconnecting...');
    setTimeout(connectWithRetry, 1000);
  });

  // Send subscription request
  stream.write(subscriptionRequest);
}

connectWithRetry();
```

---

# 4. AllenHark Relay

Relay Solana ultra-faible latence conçu pour les traders, market makers et systèmes automatisés nécessitant un dispatch sub-millisecond.

**Architecture**: Le client soumet une transaction Solana pré-signée à AllenHark Relay, qui la délivre immédiatement via un pipeline optimisé et leader-aware.

## Modes de Soumission

### A) QUIC (Recommandé — 0.1ms possible)

- Connexion persistante, orientation connexion, surcharge extrêmement faible
- **0-RTT Connection Resumption**: Reconnexion instantanée pour clients récurrents
- **Connection Multiplexing**: Plusieurs streams sur une seule connexion
- **No Head-of-Line Blocking**: Traitement indépendant des streams
- **Built-in TLS 1.3**: Chiffré par défaut
- **Réduction de latence 50-80%** comparé à HTTP/2

### B) HTTPS Standard

- Intégration la plus simple, mais typiquement 15–25ms de latence

## Endpoints Relay

- **QUIC Domain**: relay.allenhark.com
- **HTTPS Domain**: relay.allenhark.com
- **IP**: 84.32.98.153
- **Région**: Frankfurt, Germany
- **Port QUIC**: 4433

> **IMPORTANT**: AllenHark Relay est actuellement hébergé dans la région Frankfurt.
> - **QUIC Protocol**: Fonctionne efficacement depuis n'importe quel emplacement mondial
> - **HTTPS/REST**: Recommandé uniquement si vos services sont aussi à Frankfurt. Pour tous les autres régions, utilisez QUIC pour des performances optimales.

## Authentification API

AllenHark Relay utilise l'authentification par clé API pour toutes les requêtes.

### Option 1: Header Authentication (Recommandé)

```javascript
const response = await fetch("https://relay.allenhark.com/v1/sendTx", {
  method: "POST",
  headers: {
    "Content-Type": "application/json",
    "x-api-key": "YOUR_API_KEY"
  },
  body: JSON.stringify({
    tx: "BASE64_ENCODED_TRANSACTION",
    simulate: false
  })
});
```

### Option 2: Query Parameter Authentication

```javascript
const response = await fetch("https://relay.allenhark.com/v1/sendTx?api-key=YOUR_API_KEY", {
  method: "POST",
  headers: {
    "Content-Type": "application/json"
  },
  body: JSON.stringify({
    tx: "BASE64_ENCODED_TRANSACTION",
    simulate: false
  })
});
```

### Rate Limits

- **Default**: 100 requêtes par seconde par clé API
- **Custom Limits**: Contactez AllenHark pour des limites plus élevées
- Les limites sont appliquées par clé API, pas par IP

## Tip Wallets

Pour assurer un traitement prioritaire, chaque transaction doit inclure un tip vers l'un des tip wallets AllenHark.

### Tip Wallets Disponibles (Sélection aléatoire)

```javascript
const TIP_WALLETS = [
  "hark1zxc5Rz3K8Kquz79WPWFEgNCFeJnsMJ16f22uNP",
  "harkm2BTWxZuszoNpZnfe84jRbQTg6KGHaQBmWzDGQQ",
  "hark4CwtTnN2y9FaxjcFBAJdJqQrpouu5pgEixfqdEz",
  "harkoJfnM6dxrJydx5eVmDVwAgwC94KbhuxF69UbXwP",
  "hark6hUDUTekc1DGxWdJcuyDZwf6pJdCxd4SXAVtta6",
  "harkoTvFpKSrEQduYrNHXCurARVT19Ud3BnFhVxabos",
  "harkEpXoJv5qVzHaN7HSuUAd6PHjyMcFMcDYBMDJCEQ",
  "harkyXDdZSoJGyCxa24t2QXx1poPyp8YfghbtpzGSzK",
  "harkR2YJ4Dpt4UDJTcBirjnSPBhNpQFcoFkNpCkVqNk",
  "harkRBygM8pHYe4K8eBjfxyEX19oJn3LepFjvNbLbyi",
  "harkYFxB6DuUFNwDLvA5CQ66KpfRvFgUoVypMagNcmd",
];

// Select a random tip wallet for each transaction
const tipWallet = TIP_WALLETS[Math.floor(Math.random() * TIP_WALLETS.length)];
```

### Rust Example

```rust
const TIP_WALLETS: [&str; 11] = [
  "hark1zxc5Rz3K8Kquz79WPWFEgNCFeJnsMJ16f22uNP",
  "harkm2BTWxZuszoNpZnfe84jRbQTg6KGHaQBmWzDGQQ",
  "hark4CwtTnN2y9FaxjcFBAJdJqQrpouu5pgEixfqdEz",
  "harkoJfnM6dxrJydx5eVmDVwAgwC94KbhuxF69UbXwP",
  "hark6hUDUTekc1DGxWdJcuyDZwf6pJdCxd4SXAVtta6",
  "harkoTvFpKSrEQduYrNHXCurARVT19Ud3BnFhVxabos",
  "harkEpXoJv5qVzHaN7HSuUAd6PHjyMcFMcDYBMDJCEQ",
  "harkyXDdZSoJGyCxa24t2QXx1poPyp8YfghbtpzGSzK",
  "harkR2YJ4Dpt4UDJTcBirjnSPBhNpQFcoFkNpCkVqNk",
  "harkRBygM8pHYe4K8eBjfxyEX19oJn3LepFjvNbLbyi",
  "harkYFxB6DuUFNwDLvA5CQ66KpfRvFgUoVypMagNcmd",
];

// Select a random tip wallet
let tip_wallet = TIP_WALLETS[rand::random::<usize>() % TIP_WALLETS.len()];
```

### Montant Minimum de Tip

- **Minimum**: 0.001 SOL (1,000,000 lamports)
- **Recommandé pendant congestion**: 0.002–0.005 SOL

Les transactions sans tip valide vers un wallet AllenHark seront rejetées avec le code d'erreur `tip_missing`.

## Envoi via QUIC (Recommandé)

QUIC fournit une latence ultra-faible grâce à:
- **0-RTT Connection Resumption**: Reconnexion instantanée
- **Connection Multiplexing**: Plusieurs streams sur une connexion
- **No Head-of-Line Blocking**: Traitement indépendant des streams
- **Built-in TLS 1.3**: Chiffré par défaut
- **50-80% Latency Reduction** comparé à HTTP/2

### QUIC Endpoint

```
relay.allenhark.com:4433
```

### TLS Requirements

QUIC nécessite des certificats TLS valides. Pour production:

```
# Clients should use system root certificates for verification
```

Pour développement avec certificats auto-signés:

```bash
# Generate self-signed certificate (development only)
openssl req -x509 -newkey rsa:4096 -nodes \
  -keyout key.pem -out cert.pem -days 365 \
  -subj "/CN=localhost"
```

> **WARNING**: Les certificats auto-signés nécessitent de désactiver la vérification du certificat dans votre client (non recommandé pour production).

### Stream Protocol

Chaque transaction utilise un stream QUIC bidirectionnel:

1. **Client envoie le header API key**:
   ```
   api-key: YOUR_API_KEY\n
   ```

2. **Client envoie le payload JSON**:
   ```json
   {"tx": "BASE64_TRANSACTION", "simulate": false}
   ```

3. **Client ferme le côté write** (signale la fin de la requête)

4. **Serveur répond**:
   ```json
   {
     "status": "accepted",
     "request_id": "550e8400-e29b-41d4-a716-446655440000"
   }
   ```

### Rust Example (Quinn)

```rust
use quinn::{ClientConfig, Endpoint};
use rustls::RootCertStore;
use std::sync::Arc;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
  // Configure TLS with system root certificates
  let mut roots = RootCertStore::empty();
  roots.add_trust_anchors(webpki_roots::TLS_SERVER_ROOTS.iter().map(|ta| {
    rustls::OwnedTrustAnchor::from_subject_spki_name_constraints(
      ta.subject,
      ta.spki,
      ta.name_constraints,
    )
  }));

  let client_config = ClientConfig::with_root_certificates(roots);

  // Create endpoint
  let mut endpoint = Endpoint::client("0.0.0.0:0".parse()?)?;
  endpoint.set_default_client_config(client_config);

  // Connect to relay
  let conn = endpoint
    .connect("relay.allenhark.com:4433".parse()?, "relay.allenhark.com")?
    .await?;

  // Open bidirectional stream
  let (mut send, mut recv) = conn.open_bi().await?;

  // Send API key
  send.write_all(b"api-key: YOUR_API_KEY\n").await?;

  // Send transaction
  let payload = serde_json::json!({
    "tx": "BASE64_TRANSACTION",
    "simulate": false
  });
  send.write_all(&serde_json::to_vec(&payload)?).await?;
  send.finish().await?;

  // Read response
  let response = recv.read_to_end(4096).await?;
  let result: serde_json::Value = serde_json::from_slice(&response)?;
  println!("Response: {}", result);

  Ok(())
}
```

### Python Example (aioquic)

```python
import asyncio
import json
from aioquic.asyncio import connect
from aioquic.quic.configuration import QuicConfiguration

async def send_transaction(api_key: str, tx_base64: str):
  configuration = QuicConfiguration(is_client=True)
  configuration.verify_mode = True

  async with connect(
    "relay.allenhark.com",
    4433,
    configuration=configuration,
  ) as client:
    # Open stream
    stream_id = client._quic.get_next_available_stream_id()

    # Send API key
    client._quic.send_stream_data(
      stream_id,
      f"api-key: {api_key}\n".encode()
    )

    # Send transaction
    payload = json.dumps({
      "tx": tx_base64,
      "simulate": False
    })
    client._quic.send_stream_data(stream_id, payload.encode(), end_stream=True)

    # Read response
    response_data = await client._quic.receive_stream_data(stream_id)
    response = json.loads(response_data.decode())
    print("Response:", response)

asyncio.run(send_transaction("YOUR_API_KEY", "BASE64_TX"))
```

### Node.js Note

Le support QUIC Node.js est expérimental. Utilisez Rust pour l'intégration QUIC ou l'endpoint HTTPS pour les applications Node.js.

## Envoi via HTTPS

Chemin d'intégration plus simple utilisant l'API REST standard.

### Endpoints

```
POST https://relay.allenhark.com/v1/sendTx
```

### Request Format

```json
{
  "tx": "BASE64_ENCODED_TRANSACTION",
  "simulate": false
}
```

> **IMPORTANT**: Le paramètre `simulate` doit être `false`. Les requêtes de simulation sont rejetées pour prévenir l'abus.

### Node.js Example (fetch)

```javascript
const response = await fetch("https://relay.allenhark.com/v1/sendTx", {
  method: "POST",
  headers: {
    "Content-Type": "application/json",
    "x-api-key": "YOUR_API_KEY"
  },
  body: JSON.stringify({
    tx: "BASE64_ENCODED_TRANSACTION",
    simulate: false
  })
});

const data = await response.json();
console.log("Response:", data);
```

### Rust Example (reqwest)

```rust
use reqwest::Client;
use serde_json::json;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
  let client = Client::new();

  let res = client.post("https://relay.allenhark.com/v1/sendTx")
    .header("x-api-key", "YOUR_API_KEY")
    .json(&json!({
      "tx": "BASE64_ENCODED_TRANSACTION",
      "simulate": false
    }))
    .send()
    .await?;

  let response_text = res.text().await?;
  println!("Response: {}", response_text);
  Ok(())
}
```

## Keep-Alive Best Practices

### QUIC Keep-Alive

Paramètres recommandés:
- **Keep-alive ping**: toutes les 3 secondes
- **Timeout**: 10–15 secondes

Bénéfices:
- Pas de coût de reconnexion
- Dispatch prévisible à 0.1ms
- Stabilité de session pour bots haute fréquence

```javascript
const client = new QuicClient("relay.allenhark.com:4433", {
  keepAlive: true,
  keepAliveInterval: 3000,
  keepAliveTimeout: 15000,
});
```

### HTTPS Keep-Alive

Si vous utilisez Axios:

```javascript
import axios from "axios";
import https from "https";

const agent = new https.Agent({ keepAlive: true });

const api = axios.create({
  baseURL: "https://relay.allenhark.com",
  httpsAgent: agent,
});
```

Cela réduit les handshakes TLS répétés mais ne peut pas égaler les performances QUIC.

## Format de Réponse

### Success Response

```json
{
  "status": "accepted",
  "request_id": "550e8400-e29b-41d4-a716-446655440000"
}
```

Le relay retourne des données de réponse minimales pour une latence ultra-faible. La signature de transaction peut être récupérée depuis votre payload de transaction.

### Error Responses

Codes d'erreur:
- `tip_missing` - Transaction doit inclure un tip vers un wallet AllenHark
- `tip_insufficient` - Tip insuffisant
- `simulate_forbidden` - Simulation interdite
- `invalid_api_key` - Clé API invalide
- `rate_limit_exceeded` - Limite de rate dépassée
- `invalid_transaction` - Transaction invalide

### Error Response Format

```json
{
  "status": "error",
  "code": "tip_missing",
  "message": "Transaction must include tip to AllenHark wallet"
}
```

## Performance Metrics

### Throughput

- **QUIC**: Jusqu'à 10,000 tx/s par connexion
- **HTTPS**: Jusqu'à 1,000 tx/s par connexion

## Co-Location pour vraies performances 0.1ms

Pour la latence absolument la plus faible, AllenHark encourage les clients à co-localiser leurs bots ou trading engines.

### Bénéfices Co-location

- Lien direct, privé, ultra-rapide vers le relay
- Vrai dispatch sub-millisecond des transactions
- Exécution leader-aware
- Throughput garanti
- Accès aux lanes QUIC privées
- Support d'ingénierie prioritaire

### Locations Co-location

- **Frankfurt**: TeraSwitch

## Monitoring

### Ping Service

Pour vérifier la connectivité vers le relay:

```bash
curl https://relay.allenhark.com/ping
```

Réponse: `pong`

## Best Practices

1. **Utilisez QUIC pour Production**: Toujours utiliser QUIC pour les systèmes de trading production
2. **Implémentez Retry Logic**: Gérez les erreurs réseau avec backoff exponentiel
3. **Monitor Tip Amounts**: Augmentez les tips pendant la congestion réseau
4. **Keep Connections Alive**: Maintenez des connexions persistantes pour meilleures performances
5. **Co-locate si Possible**: Pour vrai 0.1ms, co-localisez votre infrastructure
6. **Test on Devnet First**: Toujours tester l'intégration sur devnet avant mainnet

---

# 5. Slipstream

Relay Solana sender-agnostic avec leader-proximity-aware, avec SDK clients production-ready en Rust, TypeScript et Python.

## Qu'est-ce que Slipstream?

Slipstream est une couche de routage intelligente qui sélectionne automatiquement le sender optimal pour vos transactions basé sur la proximité leader en temps réel. Au lieu d'être verrouillé sur un seul provider, Slipstream route dynamiquement via le sender le plus proche du slot leader actuel.

Le SDK se connecte via auto-discovery — il probe les régions disponibles, les classe par latence, et se connecte en utilisant une chaîne de fallback de protocoles (QUIC → gRPC → WebSocket → HTTP).

## Protocoles & Ports

Chaîne de fallback automatique: **QUIC → gRPC → WebSocket → HTTP**

## Installation

### Rust SDK

```toml
[dependencies]
allenhark-slipstream = "0.3"
tokio = { version = "1", features = ["full"] }
```

### TypeScript SDK

```bash
npm install @allenhark/slipstream
```

### Python SDK

```bash
pip install AllenHarkSlipstream
```

## Quick Example

### Rust SDK

```rust
use allenhark_slipstream::{Config, SlipstreamClient};

let config = Config::builder()
  .api_key("sk_live_...")
  .build()?;

let client = SlipstreamClient::connect(config).await?;

let result = client.submit_transaction(&tx_bytes).await?;
println!("Signature: {:?}", result.signature);
println!("Status: {:?}", result.status);
```

### TypeScript SDK

```typescript
import { SlipstreamClient, configBuilder } from "@allenhark/slipstream";

const config = configBuilder()
  .apiKey("sk_live_...")
  .build();

const client = await SlipstreamClient.connect(config);

const result = await client.submitTransaction(txBytes);
console.log("Signature:", result.signature);
console.log("Status:", result.status);
```

### Python SDK

```python
from allenhark_slipstream import SlipstreamClient, config_builder

config = config_builder().api_key("sk_live_...").build()
client = await SlipstreamClient.connect(config)

result = await client.submit_transaction(tx_bytes)
print(f"Signature: {result.signature}")
print(f"Status: {result.status}")
```

## Features

- **Leader Proximity Routing** — Route automatiquement vers le sender le plus proche du leader actuel
- **Multi-Protocol** — QUIC, gRPC, WebSocket, HTTP avec chaîne de fallback automatique
- **Atomic Bundles** — Soumettre des bundles de 2-5 transactions (5 tokens / 0.00025 SOL par bundle)
- **Real-Time Streams** — Leader hints, tip instructions, priority fees, blockhash, slot notifications
- **Token Billing** — 1 token = 0.00005 SOL (50,000 lamports), pay-per-use
- **Dynamic Regions** — Auto-discovered via service de découverte, régions changent à mesure que l'infrastructure scale
- **RPC Proxy** — Méthodes RPC Solana proxied + simulation transaction/bundle
- **Webhooks** — Notifications d'événements transaction/bundle/billing avec vérification HMAC-SHA256
- **TPU Submission** — UDP direct vers validator TPU pour scénarios fire-and-forget (0.0001 SOL)

## Next Steps

- [Quick Start](https://allenhark.com/docs/infrastructure/slipstream/quickstart) — Premier test en 5 minutes
- [Configuration](https://allenhark.com/docs/infrastructure/slipstream/configuration) — Clés API, préférences protocole, timeouts
- [Transactions](https://allenhark.com/docs/infrastructure/slipstream/transactions) — Soumettre transactions individuelles
- [Bundles](https://allenhark.com/docs/infrastructure/slipstream/bundles) — Bundles multi-transactions atomiques
- [Real-Time Streams](https://allenhark.com/docs/infrastructure/slipstream/streams) — Souscrire aux feeds temps réel
- [Multi-Region](https://allenhark.com/docs/infrastructure/slipstream/multi-region) — Découverte régions dynamique et failover
- [Billing & Tokens](https://allenhark.com/docs/infrastructure/slipstream/billing) — Système de tokens et tiers de prix

---

# 6. AllenHark Shreds (ShredStream)

Accès direct aux shreds Solana, permettant aux développeurs et traders d'ingérer des données de blocs brutes en temps réel. Construisez des systèmes de trading haute fréquence et plateformes d'analytics avec vitesse maximale.

## Key Features

### Direct Shreds Streaming

Recevez des données de blocs Solana brutes en temps réel à mesure qu'elles sont produites.

### Low Latency

Optimisé pour le trading haute fréquence et l'analytics temps réel.

### Flexible Delivery

Accès via souscription standard ou livraison UDP pour ingestion ultra-rapide.

### Reliable & Secure

Connexions entièrement SSL-sécurisées et conformes.

### Easy Integration

Compatible avec plateformes d'analytics, bots de trading et systèmes de monitoring.

## Qu'est-ce que les Shreds Solana?

### L'Anatomie d'un Bloc Solana

Contrairement à d'autres blockchains qui propagent des blocs complets, Solana décompose les blocs en plus petits packets appelés Shreds:

1. Les transactions entrent dans le Leader
2. Le Leader les organise en Entries
3. Les Entries sont décomposées en Shreds (packets de taille MTU, typiquement ~1200 bytes)
4. Les Shreds sont diffusés sur le réseau via UDP

### Le Protocole Turbine

Solana utilise un protocole appelé Turbine pour propager ces shreds. Imaginez une structure arborescente:
- Le Leader envoie les shreds à une couche root de validateurs
- Ces validateurs re-transmettent à la couche suivante
- Cela permet au réseau de propager des données à des milliers de nœuds en millisecondes

### Pourquoi les Traders se Soucient des Shreds

Parce que les Shreds sont envoyés à mesure qu'ils sont créés (streaming), vous n'avez pas à attendre que le bloc complet soit terminé pour voir ce qu'il contient.

- **Standard RPC**: Attend que le bloc complet soit "frozen" et processé
- **Shred Listener**: Reçoit les packets bruts instantanément via UDP

En écoutant les Shreds, vous pouvez voir une transaction **0.02ms** après sa création, comparé à **500ms+** avec RPC standard. Dans le monde du trading crypto, c'est une éternité.

## Qui est AllenHark Shreds Pour?

### Traders & Market Makers

Accès instantané aux données de slots et transactions pour rester en avance dans les marchés à faible latence.

### Searchers & MEV Bots

Ingérez des données de blocs brutes pour capturer l'arbitrage et trades profitables plus vite que les compétiteurs.

### Memecoin Sniper Bots

Stream les mises à jour de programme de nouveaux tokens dès qu'elles sont produites pour sniper les opportunités.

### Wallets

Fournissez aux utilisateurs des alertes de transaction temps réel et logs d'activité.

### Analytics Platforms

Analysez l'activité blockchain Solana avec précision et en temps réel en utilisant des données shred brutes.

## Modes de Livraison

Deux modes de livraison disponibles:

1. **Shared gRPC**: Pour monitoring général
2. **Direct UDP**: Pour HFT et workloads sensibles à la latence

## Pricing Plans

### Shared gRPC
- $10/jour
- $59/semaine
- $199/mois

### Direct UDP
- $199/mois
- 5 SOL pour cluster dédié

### Plans Test
- 1 jour: $5
- 1 semaine: $15

## FAQ

### Q: Que sont les Shreds?

R: Les Shreds sont les blocs de données Solana brutes qui constituent les transactions et mises à jour de comptes. Accéder aux shreds vous permet d'ingérer des données blockchain au stade le plus précoce possible.

### Q: Ai-je besoin de logiciel spécial pour utiliser Shreds?

R: Vous pouvez vous connecter en utilisant des outils de réseau Solana standard qui supportent le streaming de shreds bruts. Notre documentation fournit des instructions d'intégration.

### Q: Les Shreds sont-ils inclus avec les plans RPC ou gRPC?

R: Non, Shreds est un service séparé en raison des exigences élevées de bande passante et de traitement.

### Q: Comment obtenir l'accès à AllenHark Shreds?

R: Achetez un plan Shreds directement dans la console AllenHark — les credentials sont émis instantanément.

### Q: Puis-je tester Shreds avant de souscrire?

R: Oui! Nous offrons des plans test de 1 jour ($5) et 1 semaine ($15) pour essayer le service.

## Comment Accéder aux Shreds

Accéder aux shreds bruts nécessite de se connecter à la couche Turbine ou d'utiliser un provider spécialisé comme AllenHark. Nous gérons le réseau complexe et le décodage, vous donnant un stream propre de données.

## Get Started

1. Connectez-vous à la [console AllenHark](https://allenhark.com/console)
2. Choisissez un plan Shreds — Shared gRPC ou Direct UDP
3. Copiez votre endpoint streaming depuis le dashboard
4. Commencez à ingérer des blocs Solana bruts en temps réel

---

# 7. UDP Fragment Handling

## ShredStream UDP Fragment Handling

Les shreds Solana sont transmis via UDP en packets de ~1200 bytes (taille MTU). Le traitement de ces fragments UDP nécessite une gestion particulière:

### Caractéristiques UDP Shreds

- **Taille Packet**: ~1200 bytes (MTU standard)
- **Protocole**: UDP (fire-and-forget)
- **Ordre**: Non garanti — les fragments peuvent arriver dans le désordre
- **Perte**: Certains packets peuvent être perdus (gestion requise)

### Gestion des Fragments

1. **Reassembly**: Les shreds doivent être réassemblés à partir des packets UDP
2. **Dédoublonnage**: Détection et suppression des shreds dupliqués
3. **Correction d'erreur**: Gestion des packets perdus ou corrompus
4. **Ordering**: Réordonnancement des fragments arrivés dans le désordre

### Implémentation Optimale

Pour une performance HFT maximale:

- **Buffer circulaire**: Utilisez des buffers circulaires lock-free pour ingestion
- **Batch processing**: Traitez les shreds par lots pour réduire la surcharge CPU
- **Zero-copy**: Évitez les copies de données inutiles
- **Kernel bypass**: Considérez DPDK ou technologies similaires pour latence ultra-faible

---

# Support

- **Discord**: [discord.gg/JpzS72MAKG](https://discord.gg/JpzS72MAKG)
- **Website**: [allenhark.com](https://allenhark.com)
- **Documentation**: [allenhark.com/docs](https://allenhark.com/docs)
- **Console**: [allenhark.com/console](https://allenhark.com/console)

---

*Documentation extraite de allenhark.com — 20 Avril 2026*
