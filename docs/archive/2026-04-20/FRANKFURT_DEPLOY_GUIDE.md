# ⚠️ OBSOLÈTE — Remplacé par Frankfurt Ubuntu RT

> **Ce guide est obsolète.** L'instance Frankfurt utilise maintenant **Ubuntu 24.04 LTS RT** (pas RHEL).
>
> **Documentation active :** `Frankfurt_Ubuntu_RT/README.md`
>
> **Instance :** `i-0ecf43c3ededd255e` @ `18.199.22.32`
>
> **Kernel :** `6.8.1-1047-realtime` PREEMPT_RT

---

# ~~Frankfurt RHEL RT Deployment Guide~~ (OBSOLÈTE)
## ~~Instance: r7i.xlarge | Région: eu-central-1~~

Ce guide était destiné au déploiement RHEL 9.3. L'architecture actuelle utilise Ubuntu RT avec une configuration HFT déjà optimisée (cyclictest 3µs, ping Jito 0.815ms).

**Voir :** `Frankfurt_Ubuntu_RT/`
- `README.md` — Documentation complète instance
- `ACCESS.md` — Guide accès SSH
- `scripts/` — Scripts PowerShell (status, connect, start, stop)

---

## 📋 Prérequis

### 1. Instance AWS
```bash
# Type: r7i.xlarge
# Region: eu-central-1
# AMI: RHEL 9.3 (ami-xxxxxxxx) or Rocky Linux 9
# Storage: 100GB gp3 (minimum)
# Security Group: Ports 22 (SSH), 9090 (metrics), 8080 (health)
```

### 2. Connexion SSH
```powershell
# Depuis Windows PowerShell
ssh -i "qaoa-tokyo-key.pem" ec2-user@<FRANKFURT_IP>
```

### 3. Fichiers Locaux à Transférer
```
C:\Workspace\solana-arb\
├── deploy_frankfurt.sh          → /opt/solana-arb/
├── config_frankfurt_rt.toml     → /opt/solana-arb/
├── Cargo.toml & crates/         → /opt/solana-arb/
└── src/                         → /opt/solana-arb/
```

---

## 🚀 Étapes de Déploiement

### ÉTAPE 1: Lancer l'instance Frankfurt

```bash
# Via AWS CLI (à exécuter sur votre machine locale avec AWS CLI configuré)
aws ec2 run-instances \
  --image-id ami-0abcdef1234567890 \
  --instance-type r7i.xlarge \
  --region eu-central-1 \
  --key-name qaoa-key \
  --security-group-ids sg-xxxxxxxxx \
  --subnet-id subnet-xxxxxxxxx \
  --block-device-mappings "DeviceName=/dev/sda1,Ebs={VolumeSize=100,VolumeType=gp3}" \
  --tag-specifications 'ResourceType=instance,Tags=[{Key=Name,Value=solana-arb-frankfurt}]'
```

**Note**: Utilisez l'AMI RHEL 9 appropriée pour eu-central-1.

---

### ÉTAPE 2: Transférer le Code

```powershell
# Depuis Windows (PowerShell)
# 1. Créer archive du code
Compress-Archive -Path "C:\Workspace\solana-arb\*" -DestinationPath "C:\Workspace\solana-arb-deploy.zip"

# 2. Transférer vers Frankfurt
scp -i "C:\Users\mlade\OneDrive\Desktop\General Arbitrage File\Qaoa_Quantium_v5_BS\access\keys\qaoa-tokyo-key.pem" `
    "C:\Workspace\solana-arb-deploy.zip" `
    ec2-user@<FRANKFURT_IP>:/home/ec2-user/

# 3. Se connecter et extraire
ssh -i "qaoa-tokyo-key.pem" ec2-user@<FRANKFURT_IP>
unzip solana-arb-deploy.zip -d /tmp/solana-arb
sudo mkdir -p /opt/solana-arb
sudo cp -r /tmp/solana-arb/* /opt/solana-arb/
sudo chown -R ec2-user:ec2-user /opt/solana-arb
```

---

### ÉTAPE 3: Exécuter le Script de Déploiement

```bash
# Sur l'instance Frankfurt (via SSH)
cd /opt/solana-arb
chmod +x deploy_frankfurt.sh
./deploy_frankfurt.sh
```

**Ce script installe:**
- Rust toolchain
- Dépendances système
- Configuration sysctl low-latency
- Compilation avec features `solana,grpc,quic`
- Service systemd

---

### ÉTAPE 4: Configuration Kernel RT

```bash
# Vérifier GRUB a été mis à jour
sudo grubby --info=DEFAULT

# Doit afficher: isolcpus=1-3 nohz_full=1-3 rcu_nocbs=1-3 irqaffinity=0

# Redémarrer pour appliquer
sudo reboot

# Après redémarrage, vérifier
ssh -i key.pem ec2-user@<FRANKFURT_IP>
cat /proc/cmdline | grep isolcpus
# Résultat attendu: isolcpus=1-3

# Vérifier CPUs isolés
cat /sys/devices/system/cpu/isolated
# Résultat: 1-3
```

---

### ÉTAPE 5: Configuration Application

```bash
# Éditer la configuration
sudo nano /opt/solana-arb/config_frankfurt_rt.toml

# ⚠️ IMPORTANT: Modifier ces valeurs
[general]
dry_run = true  # Commencer avec true!

[network]
jito_endpoint = "https://frankfurt.mainnet.block-engine.jito.wtf"
allenhark_api_key = "VOTRE_CLE_API"  # Remplacer

[security]
keypair_path = "/etc/solana-arb/keypair.json"

# Copier le keypair
sudo mkdir -p /etc/solana-arb
sudo cp /chemin/vers/votre/keypair.json /etc/solana-arb/
sudo chmod 600 /etc/solana-arb/keypair.json
```

---

### ÉTAPE 6: Tests de Validation

```bash
# 1. Test compilation
cd /opt/solana-arb
cargo test --release --features solana,grpc,quic

# 2. Test latence CPU
sudo dnf install -y stress-ng
taskset -c 1-3 stress-ng --cpu 3 --cpu-load 50 --timeout 60 &

# 3. Vérifier service systemd
sudo systemctl status solana-arb

# 4. Logs en temps réel
sudo journalctl -u solana-arb -f

# 5. Test métriques Prometheus
curl http://localhost:9090/metrics
```

---

### ÉTAPE 7: Lancement Production (Dry-Run)

```bash
# Démarrer le service (dry_run = true)
sudo systemctl start solana-arb

# Surveiller 24h
sudo journalctl -u solana-arb -f

# Métriques
curl http://localhost:9090/metrics | grep arb_cycles_detected_total
curl http://localhost:9090/metrics | grep arb_tx_submitted_total
```

**Après 24h de dry-run sans erreur:**
```bash
# Éditer config pour passer en live
sudo nano /opt/solana-arb/config_frankfurt_rt.toml
# dry_run = false

# Redémarrer
sudo systemctl restart solana-arb
```

---

## 📊 Monitoring

### Prometheus Metrics
```
http://<FRANKFURT_IP>:9090/metrics
```

Métriques clés:
- `arb_cycles_detected_total` (par L3-L8)
- `arb_tx_submitted_total` (Jito/AllenHark)
- `arb_pnl_lamports`
- `arb_tick_latency_us`

### Health Check
```
http://<FRANKFURT_IP>:8080/health
```

### Logs
```bash
# Logs temps réel
sudo journalctl -u solana-arb -f

# Logs historiques
sudo journalctl -u solana-arb --since "24 hours ago"
```

---

## 🐛 Dépannage

### Problème: Compilation échoue
```bash
# Vérifier Rust
rustc --version  # Doit être 1.75+

# Vérifier dépendances
sudo dnf install -y clang llvm libudev-devel

# Nettoyer et rebuild
cargo clean
cargo build --release --features solana,grpc,quic 2>&1 | tee build.log
```

### Problème: Service ne démarre pas
```bash
# Vérifier logs
sudo journalctl -u solana-arb --no-pager

# Vérifier permissions
ls -la /opt/solana-arb/target/release/solana-arb
ls -la /etc/solana-arb/keypair.json

# Test manuel
cd /opt/solana-arb
./target/release/solana-arb --config config_frankfurt_rt.toml --dry-run
```

### Problème: Latence élevée
```bash
# Vérifier CPUs isolés
cat /proc/cmdline
cat /sys/devices/system/cpu/isolated

# Vérifier nohz_full
dmesg | grep -i "dyntick"

# Test latence cyclictest
sudo dnf install -y rt-tests
taskset -c 1 cyclictest -p 99 -m -n -D 60
# Résultat: MAX < 50µs acceptable
```

---

## 💰 Optimisation Coûts

### Spot Instance (si acceptable)
```bash
# r7i.xlarge Spot = ~$45/mois (-70%)
# Risque: Interruption possible avec 2min notice
```

### Auto-Stop (heures non-trading)
```bash
# Cron pour arrêter instance 23h-06h UTC
0 23 * * * aws ec2 stop-instances --instance-ids i-xxxx --region eu-central-1
0 6 * * * aws ec2 start-instances --instance-ids i-xxxx --region eu-central-1
```

---

## ✅ Checklist Pré-Live

- [ ] Instance r7i.xlarge lancée (Frankfurt)
- [ ] Code déployé (/opt/solana-arb)
- [ ] Kernel RT configuré (isolcpus=1-3)
- [ ] Compilation réussie (--features solana,grpc,quic)
- [ ] Config validée (API keys, keypair path)
- [ ] Service systemd actif
- [ ] Métriques Prometheus accessibles
- [ ] 24h dry-run sans erreur
- [ ] Budget AWS $150 configuré
- [ ] **dry_run = false** pour live trading

---

## 📞 Support

**En cas de problème:**
1. Logs: `sudo journalctl -u solana-arb -n 100`
2. Build log: `cat /opt/solana-arb/build.log`
3. Config: `cat /opt/solana-arb/config_frankfurt_rt.toml | grep -v key`

**AWS CLI (local):**
```bash
aws ec2 describe-instances --region eu-central-1
aws budgets describe-budgets --region us-east-1
```

---

**Date**: 2026-04-19  
**Phase**: RHEL RT Deployment  
**Next**: 24h dry-run → Live trading
