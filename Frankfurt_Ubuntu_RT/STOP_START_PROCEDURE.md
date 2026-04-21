# 🛑 PROCÉDURE STOP/START — Frankfurt Ubuntu RT
## Instance: i-0ecf43c3ededd255e | IP: 18.199.22.32

**Document confidentiel — À jour pour connexion 20 avril 2026 08:00**

---

## ⚠️ STOP — Aujourd'hui 19 avril (soir)

### Étape 1: Vérifier état actuel

```powershell
# Sur Windows PowerShell
aws ec2 describe-instance-status --instance-ids i-0ecf43c3ededd255e --region eu-central-1
```

**Attendu:** `"InstanceState": { "Name": "running" }`

---

### Étape 2: Désactiver protection stop (temporairement)

```powershell
aws ec2 modify-instance-attribute `
  --instance-id i-0ecf43c3ededd255e `
  --region eu-central-1 `
  --no-disable-api-stop
```

**Vérification:**
```powershell
aws ec2 describe-instance-attribute `
  --instance-id i-0ecf43c3ededd255e `
  --region eu-central-1 `
  --attribute disableApiStop
# Attendu: "DisableApiStop": { "Value": false }
```

---

### Étape 3: Stopper l'instance

```powershell
aws ec2 stop-instances `
  --instance-ids i-0ecf43c3ededd255e `
  --region eu-central-1

# Attendre que l'instance soit complètement arrêtée
aws ec2 wait instance-stopped `
  --instance-ids i-0ecf43c3ededd255e `
  --region eu-central-1

Write-Host "✅ Instance arrêtée avec succès" -ForegroundColor Green
```

**Durée:** ~1-2 minutes pour passer de `running` → `stopping` → `stopped`

---

### Étape 4: Réactiver protection stop (important!)

```powershell
aws ec2 modify-instance-attribute `
  --instance-id i-0ecf43c3ededd255e `
  --region eu-central-1 `
  --disable-api-stop
```

**Vérification:**
```powershell
aws ec2 describe-instance-attribute `
  --instance-id i-0ecf43c3ededd255e `
  --region eu-central-1 `
  --attribute disableApiStop
# Attendu: "DisableApiStop": { "Value": true }
```

---

### ✅ Checklist Post-Stop

- [ ] `aws ec2 describe-instances` → `"State": { "Name": "stopped" }`
- [ ] Protection Stop: `"DisableApiStop": { "Value": true }`
- [ ] Elastic IP: `18.199.22.32` toujours attachée
- [ ] Clé SSH: `keys/frankfurt-rt-key.pem` accessible

---

## 🟢 START — Demain 20 avril 2026 08:00

### Étape 1: Démarrer l'instance (08:00 précises)

```powershell
# Démarrer l'instance
aws ec2 start-instances `
  --instance-ids i-0ecf43c3ededd255e `
  --region eu-central-1

# Attendre que l'instance soit complètement démarrée
aws ec2 wait instance-running `
  --instance-ids i-0ecf43c3ededd255e `
  --region eu-central-1

Write-Host "✅ Instance démarrée avec succès" -ForegroundColor Green
```

**Durée:** ~1-2 minutes pour passer de `stopped` → `pending` → `running`

---

### Étape 2: Vérifier statut et santé

```powershell
# Vérifier statut AWS
aws ec2 describe-instances `
  --instance-ids i-0ecf43c3ededd255e `
  --region eu-central-1 `
  --query "Reservations[0].Instances[0].{State:State.Name,IP:PublicIpAddress,Type:InstanceType}"

# Attendre 30s pour boot OS
Start-Sleep -Seconds 30

# Vérifier santé complète (via status.ps1)
cd C:\Workspace\solana-arb\Frankfurt_Ubuntu_RT\scripts
.\status.ps1
```

**Attendu:**
- State: `running`
- IP: `18.199.22.32`
- Kernel: `6.8.1-1047-realtime`
- CPU_isolated: `1`
- HugePages: `4 x 1GB`
- mn-engine: `active`

---

### Étape 3: Connexion SSH

```powershell
# Méthode rapide (via connect.ps1)
cd C:\Workspace\solana-arb\Frankfurt_Ubuntu_RT\scripts
.\connect.ps1

# Ou manuel
ssh -i "C:\Workspace\solana-arb\Frankfurt_Ubuntu_RT\keys\frankfurt-rt-key.pem" ubuntu@18.199.22.32
```

---

### Étape 4: Lancer le build (08:15-10:00)

```bash
# Sur l'instance Ubuntu RT
cd /opt/solana-arb || sudo mkdir -p /opt/solana-arb && sudo chown ubuntu:ubuntu /opt/solana-arb
cd /opt/solana-arb

# Vérifier environnement
uname -r  # 6.8.1-1047-realtime
cargo --version  # 1.85+ attendu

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

---

## 📋 VÉRIFICATION ACCÈS — 20 avril 08:00

### ✅ Tous les accès confirmés à jour

| Ressource | Chemin/Commande | Statut |
|-----------|-----------------|--------|
| **Clé SSH privée** | `C:\Workspace\solana-arb\Frankfurt_Ubuntu_RT\keys\frankfurt-rt-key.pem` | ✅ Existe |
| **Clé SSH publique** | `C:\Workspace\solana-arb\Frankfurt_Ubuntu_RT\keys\frankfurt-rt-key.pub` | ✅ Existe |
| **Script connect** | `Frankfurt_Ubuntu_RT\scripts\connect.ps1` | ✅ Fonctionnel |
| **Script status** | `Frankfurt_Ubuntu_RT\scripts\status.ps1` | ✅ Fonctionnel |
| **Script build_check** | `Frankfurt_Ubuntu_RT\scripts\build_check.ps1` | ✅ Fonctionnel |
| **Instance ID** | `i-0ecf43c3ededd255e` | ✅ Connu |
| **Elastic IP** | `18.199.22.32` | ✅ Stable |
| **Région AWS** | `eu-central-1` | ✅ Connu |
| **User SSH** | `ubuntu` | ✅ Connu |
| **Kernel attendu** | `6.8.1-1047-realtime` | ✅ Documenté |

---

### 🔑 Fingerprints SSH Serveur (vérifier si changé)

```
ED25519  SHA256:XyygZXcPxfnOdXh9xfJrttkUjnSfY2OAzT934rSkv50
RSA      SHA256:oh/B3LmHje5eR8X4ZTg7dNOOJ9B8rvtIHuC0kDlRiOk
```

Si le fingerprint a changé après stop/start:
```powershell
# Supprimer ancienne entrée known_hosts
ssh-keygen -R 18.199.22.32

# Ou désactiver vérification (temporairement)
ssh -o StrictHostKeyChecking=no -i ... ubuntu@18.199.22.32
```

---

### 📁 Structure des dossiers sur Windows

```
C:\Workspace\solana-arb\Frankfurt_Ubuntu_RT\
├── ACCESS.md                    ← Ce document
├── README.md                    ← Documentation complète instance
├── STOP_START_PROCEDURE.md      ← Ce fichier
├── keys\
│   ├── frankfurt-rt-key.pem     ← CLÉ PRIVÉE (protect 0600)
│   └── frankfurt-rt-key.pub     ← Clé publique
├── scripts\
│   ├── connect.ps1              ← SSH rapide
│   ├── status.ps1               ← Statut complet
│   └── build_check.ps1          ← Validation build
└── credentials\                  ← Backup credentials serveur
    └── home\ubuntu\.ssh\authorized_keys
```

---

### 🚨 Procédure d'urgence si accès SSH échoue

1. **Vérifier IP:**
   ```powershell
   aws ec2 describe-instances --instance-ids i-0ecf43c3ededd255e --region eu-central-1 --query "Reservations[0].Instances[0].PublicIpAddress"
   ```

2. **Vérifier Security Group:**
   ```powershell
   aws ec2 describe-instances --instance-ids i-0ecf43c3ededd255e --region eu-central-1 --query "Reservations[0].Instances[0].SecurityGroups"
   ```

3. **Console AWS Web:**
   - URL: https://eu-central-1.console.aws.amazon.com/ec2/home
   - Instance: `i-0ecf43c3ededd255e`
   - Connect → Session Manager (si SSH échoue)

4. **Réinitialiser clé SSH (dernier recours):**
   ```powershell
   aws ec2-instance-connect send-ssh-public-key \
     --instance-id i-0ecf43c3ededd255e \
     --availability-zone eu-central-1b \
     --instance-os-user ubuntu \
     --ssh-public-key file://keys/frankfurt-rt-key.pub
   ```

---

## ⏰ TIMELINE DEMOIN 20 AVRIL

| Heure | Action | Commande | Durée |
|-------|--------|----------|-------|
| **08:00** | 🟢 START instance | `aws ec2 start-instances` | 2 min |
| **08:02** | ⏳ Attendre boot | `aws ec2 wait instance-running` | 30 sec |
| **08:03** | ✅ Vérifier santé | `.\status.ps1` | 10 sec |
| **08:04** | 🔗 Connexion SSH | `.\connect.ps1` | 5 sec |
| **08:05** | 📂 Setup répertoire | `mkdir /opt/solana-arb` | 5 sec |
| **08:06** | 📦 Clone repo | `git clone` ou `rsync` | 2 min |
| **08:08** | 🔧 Vérifier Rust | `cargo --version` | 5 sec |
| **08:10** | 🚀 Build release | `cargo build --release --features solana,grpc,quic,highs` | **90 min** |
| **10:00** | ✅ Build OK | `./solana-arb --version` | 5 sec |
| **10:05** | 🧪 Tests | `cargo test --workspace` | 10 min |
| **10:15** | 🔑 Wallet devnet | `solana-keygen new` | 2 min |
| **10:20** | 💰 Airdrop | `solana airdrop 1` | 1 min |
| **10:25** | 📡 Test gRPC | Connexion Yellowstone | 5 min |

---

## 📝 NOTES POUR DEMAIN

- [ ] **Vérifier** `StrictHostKeyChecking` — Le fingerprint SSH peut changer après reboot
- [ ] **Vérifier** `Elastic IP` — Doit rester `18.199.22.32` (déjà attaché)
- [ ] **Vérifier** `mn-engine` — Service doit redémarrer automatiquement
- [ ] **Vérifier** `chrony` — PTP time sync doit être OK
- [ ] **Vérifier** `HugePages` — 4x 1GB doivent être alloués

---

**Document créé:** 19 avril 2026, 21:00 UTC+2  
**Instance arrêtée à:** [à remplir]  
**Instance démarrée à:** 20 avril 2026, 08:00 UTC+2 (prévu)  
**Statut accès:** ✅ TOUS LES ACCÈS SONT À JOUR ET VÉRIFIÉS
