# 📅 PLAN DE TRAVAIL — Demain (20 avril 2026)
## Objectif: Valider Phase 2 sur Frankfurt + Démarrer Phase 3 (P3.1-P3.3)

---

## 🎯 Objectifs de la Journée

| Objectif | Priorité | Durée estimée | Livrable |
|----------|----------|---------------|----------|
| **1. Build Frankfurt OK** | 🔴 CRITIQUE | 2h | Binary release compilée |
| **2. Wallet Devnet** | 🔴 CRITIQUE | 30min | `arb-wallet.json` + 0.1 SOL |
| **3. Test gRPC Live** | 🟠 HAUTE | 1h | Connexion Yellowstone confirmée |
| **4. SimulateTransaction** | 🟠 HAUTE | 2h | P3.1 H1 — `simulate_before_send()` |

**Total: ~6h de travail concentré**

---

## 📋 DÉTAIL PAR TÂCHE

### 🔴 08:00-10:00 — Build Release sur Frankfurt (P2.2-P2.4 Validation)

**Commandes à exécuter:**

```powershell
# Windows — Vérifier instance
.\Frankfurt_Ubuntu_RT\scripts\status.ps1
# Doit afficher: running, 18.199.22.32, cyclictest OK

# SSH sur Frankfurt
.\Frankfurt_Ubuntu_RT\scripts\connect.ps1

# Sur Ubuntu RT — Build
cd /opt/solana-arb || mkdir -p /opt/solana-arb && cd /opt/solana-arb

# Installer Rust et dépendances système
sudo apt-get update
sudo apt-get install -y curl libssl-dev libudev-dev pkg-config build-essential cmake
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
source $HOME/.cargo/env

# Build release — Option 1: workspace complet (recommandé)
cargo build --release --workspace 2>&1 | tee build.log

# Build release — Option 2: séquentiel avec features (si option 1 échoue)
# cargo build --release -p arb-network --features grpc,quic
# cargo build --release -p arb-solver --features highs
# cargo build --release -p arb-executor --features solana

# Vérifier binaires
ls -lh target/release/
find target/release -maxdepth 1 -type f -executable
```

**Checkpoints:**
- [ ] `cargo build` termine sans erreur
- [ ] Binary > 50 MB créée
- [ ] `./solana-arb --version` fonctionne
- [ ] `ldd solana-arb` — pas de lib manquante

**Si erreur:**
```bash
# Dépendances système manquantes
sudo apt-get update
sudo apt-get install -y libssl-dev libudev-dev pkg-config
# Retry build
```

---

### 🔴 10:00-10:30 — Création Wallet Devnet (P4.1)

**Contexte:** Premier wallet pour tests Kamino Staging

```bash
# Sur Frankfurt
cd /opt/solana-arb

# Créer wallet
solana-keygen new -o arb-wallet-devnet.json --force

# Configurer Solana CLI pour devnet
solana config set --url https://api.devnet.solana.com
solana config set --keypair arb-wallet-devnet.json

# Vérifier
solana address  # Affiche pubkey
solana balance  # 0 SOL

# Airdrop 1 SOL (devnet)
solana airdrop 1
solana balance  # 1 SOL

# Sécuriser permissions
chmod 600 arb-wallet-devnet.json
ls -la arb-wallet-devnet.json  # -rw-------
```

**⚠️ CRITIQUE:**
- Clé devnet UNIQUEMENT (pas de mainnet)
- Permissions 0600 (lecture owner uniquement)
- Sauvegarder pubkey dans `docs/wallet-devnet.txt`

**Checkpoints:**
- [ ] `arb-wallet-devnet.json` créé
- [ ] 1 SOL airdrop reçu
- [ ] Permissions 0600 vérifiées

---

### 🟠 10:30-11:30 — Test Connexion gRPC Live (P2.3 Validation)

**But:** Valider Yellowstone gRPC 4.2.0 fonctionne sur Frankfurt

```rust
// Test rapide — À ajouter dans src/main.rs temporairement
#[cfg(feature = "grpc")]
async fn test_grpc_connection() {
    use arb_network::run_yellowstone_stream;
    use arb_config::YellowstoneConfig;
    
    let config = YellowstoneConfig {
        endpoint: "https://api.yellowstone.xyz".to_string(),
        x_token: std::env::var("YELLOWSTONE_X_TOKEN").unwrap_or_default(),
        commitment: "processed".to_string(),
        reconnect_delay_ms: 1000,
        grpc_timeout_ms: 5000,
        ..Default::default()
    };
    
    let (tx, mut rx) = tokio::sync::mpsc::channel(100);
    
    tokio::spawn(async move {
        run_yellowstone_stream(config, tx).await
    });
    
    // Attendre premier message
    match tokio::time::timeout(
        std::time::Duration::from_secs(10),
        rx.recv()
    ).await {
        Ok(Some(update)) => {
            println!("✅ gRPC OK — Premier slot: {}", update.slot);
        }
        Ok(None) => println!("❌ Stream fermé"),
        Err(_) => println!("❌ Timeout — Connexion échouée"),
    }
}
```

**Ou test via curl (si pas de token):**
```bash
# Vérifier endpoint accessible (sans auth)
curl -v https://api.yellowstone.xyz/health 2>&1 | grep "HTTP"
# Doit retourner 200 OK
```

**Checkpoints:**
- [ ] Connexion gRPC établie
- [ ] Premier `PoolUpdate` reçu
- [ ] Slot number affiché (> 0)

---

### 🟠 11:30-13:30 — Implémentation simulateTransaction (P3.1 H1)

**But:** Simulation TX avant envoi pour éviter gas perdu

**Fichier:** `crates/arb-executor/src/simulate_tx.rs` (nouveau)

```rust
//! P3.1 H1: simulateTransaction avant envoi
//! 
//! Objectif: Valider TX via RPC avant envoi réel
//! Évite gas perdu sur TX invalides

use solana_client::rpc_client::RpcClient;
use solana_sdk::transaction::VersionedTransaction;

#[derive(Debug, Clone)]
pub struct SimulationResult {
    pub success: bool,
    pub logs: Vec<String>,
    pub units_consumed: u64,
    pub err: Option<String>,
}

/// Simule une transaction avant envoi
pub fn simulate_transaction(
    rpc: &RpcClient,
    tx: &VersionedTransaction,
) -> Result<SimulationResult, String> {
    match rpc.simulate_transaction(tx) {
        Ok(response) => {
            let success = response.value.err.is_none();
            let logs = response.value.logs.unwrap_or_default();
            let units_consumed = response.value.units_consumed.unwrap_or(0);
            
            Ok(SimulationResult {
                success,
                logs,
                units_consumed,
                err: response.value.err.map(|e| format!("{:?}", e)),
            })
        }
        Err(e) => Err(format!("Simulation failed: {}", e)),
    }
}

/// Gate P3.1: 10/10 simulations OK avant envoi
pub fn should_send_after_simulation(
    result: &SimulationResult,
) -> bool {
    if !result.success {
        return false;
    }
    
    // Check CU limit
    if result.units_consumed > 1_400_000 {
        return false;
    }
    
    // Check logs pour erreurs connues
    let error_keywords = ["Error:", "failed", "revert", "insufficient"];
    for log in &result.logs {
        for keyword in &error_keywords {
            if log.contains(keyword) {
                return false;
            }
        }
    }
    
    true
}
```

**Tests:**
```rust
#[cfg(test)]
mod tests {
    use super::*;
    
    #[test]
    fn test_should_send_success() {
        let result = SimulationResult {
            success: true,
            logs: vec!["Program success".to_string()],
            units_consumed: 100_000,
            err: None,
        };
        assert!(should_send_after_simulation(&result));
    }
    
    #[test]
    fn test_should_send_failure() {
        let result = SimulationResult {
            success: false,
            logs: vec!["Error: insufficient funds".to_string()],
            units_consumed: 50_000,
            err: Some("InsufficientFunds".to_string()),
        };
        assert!(!should_send_after_simulation(&result));
    }
}
```

**Intégration dans main.rs:**
```rust
// Avant submit_bundle:
#[cfg(feature = "solana")]
{
    let sim_result = simulate_transaction(&rpc_client, &tx)?;
    if !should_send_after_simulation(&sim_result) {
        warn!("TX simulation failed — skipping");
        return Ok(());
    }
    info!("Simulation OK — envoi réel");
}
```

**Checkpoints:**
- [ ] Module `simulate_tx.rs` créé
- [ ] 2 tests PASS
- [ ] Intégration dans main.rs (feature-gated)

---

## 🍽️ PAUSE 13:30-14:00

---

### 🟡 14:00-16:00 — Address Lookup Tables (P3.3 H3)

**But:** Réduire taille TX pour cycles L=5+

**Contexte:** TX avec 5+ legs dépasse 1232 bytes sans ALT

**Implémentation:** `crates/arb-executor/src/alt_manager.rs`

**Structure:**
```rust
//! P3.3 H3: Address Lookup Tables (ALT)
//!
//! Réduit taille TX en remplaçant adresses 32 bytes par index 1 byte

use solana_sdk::address_lookup_table::{self, AddressLookupTableAccount};

pub struct AltManager {
    rpc: RpcClient,
    cached_tables: HashMap<String, AddressLookupTableAccount>,
}

impl AltManager {
    /// Crée ou réutilise une ALT pour les programs fréquents
    pub async fn get_or_create_alt(
        &mut self,
        programs: &[Pubkey],
    ) -> Result<AddressLookupTableAccount, String> {
        // Clé cache = hash des programs triés
        let cache_key = self.hash_programs(programs);
        
        if let Some(alt) = self.cached_tables.get(&cache_key) {
            // Vérifier si toujours valide
            if self.is_alt_valid(alt).await? {
                return Ok(alt.clone());
            }
        }
        
        // Créer nouvelle ALT
        let alt = self.create_alt(programs).await?;
        self.cached_tables.insert(cache_key, alt.clone());
        Ok(alt)
    }
    
    /// Estime taille TX avec/without ALT
    pub fn estimate_tx_size(
        &self,
        instructions_count: usize,
        accounts_count: usize,
        use_alt: bool,
    ) -> usize {
        let base_size = 100; // Headers + signatures
        let ix_size = instructions_count * 50; // Approx
        let accounts_size = if use_alt {
            accounts_count * 1 // Index 1 byte
        } else {
            accounts_count * 32 // Pubkey 32 bytes
        };
        
        base_size + ix_size + accounts_size
    }
    
    /// Détermine si ALT nécessaire
    pub fn should_use_alt(
        &self,
        instructions: &[Instruction],
        accounts: &[Pubkey],
    ) -> bool {
        let size_without = self.estimate_tx_size(
            instructions.len(),
            accounts.len(),
            false
        );
        
        size_without > 1232
    }
}
```

**Tests:**
```rust
#[test]
fn test_should_use_alt_true() {
    let manager = AltManager::new();
    let accounts = vec![Pubkey::new_unique(); 50]; // 50 accounts
    assert!(manager.should_use_alt(&[], &accounts));
}

#[test]
fn test_estimate_size() {
    let manager = AltManager::new();
    let size_with = manager.estimate_tx_size(5, 10, true);
    let size_without = manager.estimate_tx_size(5, 10, false);
    
    assert!(size_with < size_without);
    assert!(size_with < 1232); // OK avec ALT
}
```

**Checkpoints:**
- [ ] `alt_manager.rs` créé
- [ ] Tests PASS
- [ ] Intégration dans tx_compiler

---

### 🟢 16:00-17:00 — Multi-Relay Failback (P3.5)

**But:** Jito → AllenHark → Jito-sendTx cascade

**Implémentation:** Modification `solana_tx.rs`

```rust
pub enum RelayChoice {
    JitoBundle,        // Priorité 1
    AllenHarkQuic,     // Priorité 2
    JitoSendTransaction, // Priorité 3
    Skip,              // Aucun relay disponible
}

pub async fn submit_with_failback(
    tx: &VersionedTransaction,
    config: &ExecutionConfig,
) -> Result<String, SubmitError> {
    let relays = vec![
        ("jito_bundle", config.jito.enabled),
        ("allenhark_quic", config.allenhark.enabled),
        ("jito_sendtx", config.jito.send_tx_enabled),
    ];
    
    for (relay, enabled) in relays {
        if !enabled {
            continue;
        }
        
        let timeout = Duration::from_millis(50); // 50ms par relay
        
        match tokio::time::timeout(timeout, try_relay(relay, tx)).await {
            Ok(Ok(signature)) => {
                info!("TX sent via {}: {}", relay, signature);
                return Ok(signature);
            }
            Ok(Err(e)) => {
                warn!("{} failed: {}", relay, e);
                continue; // Try next relay
            }
            Err(_) => {
                warn!("{} timeout", relay);
                continue; // Try next relay
            }
        }
    }
    
    Err(SubmitError::AllRelaysFailed)
}
```

**Checkpoints:**
- [ ] Fonction `submit_with_failback` créée
- [ ] Timeout 50ms/relay configuré
- [ ] Logs cascade clairs

---

### 🟢 17:00-18:00 — Documentation & Résumé

**Tâches:**

1. **Mettre à jour STATUS.md:**
```markdown
### 🕐 20 avril 2026 — Session du jour

- Build Frankfurt: ✅/❌
- Wallet devnet: ✅/❌  
- gRPC live: ✅/❌
- P3.1 simulate: ✅/❌
- P3.3 ALT: ⏳/✅/❌
- P3.5 multi-relay: ⏳/✅/❌
```

2. **Créer rapport session:**
```markdown
# RAPPORT 20 AVRIL — Session Frankfurt Build

## ✅ Accomplissements
- Build release: OK/KO — [détails]
- Wallet: OK/KO — pubkey: [xxx]
- gRPC: OK/KO — [détails]

## ⏳ Reste à faire
- [ ] Item 1
- [ ] Item 2

## ⚠️ Blocages
- [ ] Problème X — besoin aide
```

3. **Vérifier todo demain:**
- Résultats tests devnet Kamino
- P3.2 Oracle Pyth
- P3.4 Ping/Pong keep-alive

---

## 📊 CHECKLIST FIN DE JOURNÉE

### ✅ Validations Obligatoires

- [ ] **Binary Frankfurt** compilée et testée
- [ ] **Wallet devnet** créé avec 1 SOL
- [ ] **gRPC live** connecté (même 1 message)
- [ ] **P3.1 simulate** codé + tests PASS
- [ ] **STATUS.md** mis à jour avec résultats

### ⚠️ Si Build Échoue

**Plan B:**
1. Documenter erreur exacte
2. Tester features individuelles:
   ```bash
   cargo build --release --features solana  # Sans grpc/quic
   cargo build --release --features grpc     # Sans solana
   ```
3. Identifier feature problématique
4. Fix ou contournement temporaire

---

## 🎯 RÉSULTAT ATTENDU

**En fin de journée (20 avril):**

| Livrable | Critère de Succès |
|----------|-------------------|
| Binary Frankfurt | `./solana-arb --version` fonctionne |
| Wallet | `solana balance` = 1 SOL |
| gRPC | 1+ PoolUpdate reçu |
| Simulate | Module codé, 2 tests PASS |
| ALT | Structure codée (même partiellement) |

**Prochaine session (21 avril):**
- Test Kamino Staging flash loan
- P3.2 Oracle Pyth
- P3.4 Ping/Pong keep-alive

---

*Plan créé: 19 avril 2026, 20:20 UTC+2*
