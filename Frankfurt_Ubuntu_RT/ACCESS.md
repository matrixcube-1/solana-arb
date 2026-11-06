# ACCESS.md — Tous les accès & credentials Frankfurt HFT

> **⚠️ SUPERSEDED 2026-11-05** — Infrastructure obsolète : l'instance AWS
> `i-0ecf43c3ededd255e` / EIP `18.199.22.32` / clé `frankfurt-rt-key.pem`
> décrites ici sont **retirées**. Accès production actuel :
> `ssh -i ~/.ssh/fra_server ubuntu@82.24.88.202`. Ce fichier reste comme
> référence des procédures AWS (les secrets actuels ne vivent pas dans git).
>
> **🔒 CONFIDENTIEL** — Ce fichier contient toutes les informations d'accès.
> Les dossiers `keys/` et `credentials/` ont des permissions NTFS restreintes (user `mlade` only).
> **Ne JAMAIS commit dans un repo Git public.**

---

## 1. Accès SSH à l'instance

### Méthode rapide (PowerShell helper)

```powershell
cd C:\Workspace\solana-arb\Frankfurt_Ubuntu_RT\scripts
.\connect.ps1
```

### Méthode manuelle

```powershell
ssh -i "C:\Workspace\solana-arb\Frankfurt_Ubuntu_RT\keys\frankfurt-rt-key.pem" ubuntu@18.199.22.32
```

### Paramètres SSH

| Champ | Valeur |
|---|---|
| **Host** | `18.199.22.32` (Elastic IP stable) |
| **User** | `ubuntu` |
| **Port** | `22` |
| **Key (private)** | `keys/frankfurt-rt-key.pem` (RSA 2048) |
| **Key (public)** | `keys/frankfurt-rt-key.pub` |
| **authorized_keys** sur instance | `credentials/home/ubuntu/.ssh/authorized_keys` |
| **sudo** | `ubuntu` est dans le group sudo (NOPASSWD via cloud-init default) |

### Fingerprints SSH du serveur (pour StrictHostKeyChecking)

```
ED25519  SHA256:XyygZXcPxfnOdXh9xfJrttkUjnSfY2OAzT934rSkv50
RSA      SHA256:oh/B3LmHje5eR8X4ZTg7dNOOJ9B8rvtIHuC0kDlRiOk
ECDSA    SHA256:T02/+fX6WpNXLY7GgedZaU0nMSNX552Eg
```

Clés publiques serveur : `credentials/etc/ssh/ssh_host_ed25519_key.pub` & `ssh_host_rsa_key.pub`

---

## 2. Accès AWS CLI

| Champ | Valeur |
|---|---|
| **AWS Account** | `937451647942` (root) |
| **AWS User** | root (⚠️ il est RECOMMANDÉ de créer un user IAM dédié) |
| **Default Region** | `eu-central-1` |
| **AWS CLI profile** | default (vérifier `aws configure list`) |

### Commandes d'accès rapide

```powershell
# Config AWS CLI (si pas déjà fait)
aws configure
# AWS Access Key ID     : <votre clé>
# AWS Secret Access Key : <votre secret>
# Default region name   : eu-central-1
# Default output format : json

# Vérifier l'identité
aws sts get-caller-identity

# Lister l'instance
aws ec2 describe-instances --instance-ids i-0ecf43c3ededd255e --region eu-central-1
```

### Identifiants AWS complets

| Ressource | ID |
|---|---|
| **Instance ID** | `i-0ecf43c3ededd255e` |
| **Instance Type** | `r7i.xlarge` (HT OFF, CoreCount=2, ThreadsPerCore=1) |
| **Region** | `eu-central-1` (Frankfurt) |
| **AZ** | `eu-central-1b` |
| **VPC** | par défaut |
| **Subnet** | `subnet-0f2d83e5e0b7ecc31` |
| **Security Group** | `sg-0685bf2fd34a92b44` |
| **Key Pair AWS** | `frankfurt-rt-key` |
| **Elastic IP** | `18.199.22.32` |
| **EIP Allocation ID** | `eipalloc-0e9579e668a7b94e4` |
| **Placement Group** | `frankfurt-hft-cpg` |
| **PG ID** | `pg-01a3d4b0adeb2a875` |
| **AMI base** | `ami-018f28221ffaa9b3b` (Ubuntu 24.04 Canonical) |
| **AMI initial tuned** | `ami-0c99fe5eb7c5bee37` |
| **AMI final backup** | `ami-0d0e657a77f82d754` (disaster recovery) |
| **Root Volume** | EBS gp3 30 GB |

### Règles Security Group (`sg-0685bf2fd34a92b44`)

```powershell
aws ec2 describe-security-groups --group-ids sg-0685bf2fd34a92b44 --region eu-central-1
```

Vérifier au minimum :
- Inbound : port 22 (SSH) depuis ton IP
- Outbound : all traffic (pour Jito/Solana)

---

## 3. Ubuntu Pro (Realtime Kernel)

| Champ | Valeur |
|---|---|
| **Account** | `mladen.zunic@outlook.com` |
| **Subscription** | Ubuntu Pro — free personal subscription |
| **Service enabled** | `realtime-kernel` (PREEMPT_RT) |
| **Other enabled** | `esm-apps`, `esm-infra` |
| **Pro token** | à récupérer sur https://ubuntu.com/pro/dashboard (lié à ton compte) |

### Commandes Pro

```bash
# Sur l'instance
sudo pro status          # statut général
sudo pro status --all    # tous les services
sudo pro api u.pro.status.v1  # machine-readable
sudo pro detach          # détache (si besoin de réattacher avec autre token)
sudo pro attach <TOKEN>  # réattache
```

⚠️ **Le Pro attachment est persistant** — stop/start ne casse pas l'attachement. Si tu redéploies from scratch, il faut un nouveau token depuis https://ubuntu.com/pro/dashboard.

---

## 4. Credentials applicatives (MN Engine)

### Localisation sur instance
```
/opt/mn-engine/.env       # variables d'env (API keys)
/opt/mn-engine/config.py  # config Python
```

### Localisation backup local
```
credentials/opt/mn-engine/.env       # copie sécurisée (NTFS perms restreintes)
credentials/opt/mn-engine/config.py
```

### Pour voir le contenu
```powershell
notepad "C:\Workspace\solana-arb\Frankfurt_Ubuntu_RT\credentials\opt\mn-engine\.env"
```

⚠️ Ces fichiers contiennent probablement des clés API Solana/Jito/exchanges. **Ne pas commit en Git**.

### Archive complète MN Engine
```
backup/mn-engine-files.tar.gz  (44 MB)
```

Contient : tous les `.py`, `.json`, `.jsonl`, datasets Optuna, logs.

---

## 5. Hostname & metadata instance

| Champ | Valeur |
|---|---|
| **Hostname** | `ip-172-31-35-33` |
| **Machine ID** | `ec2c01b42fe30beb744fc532b177e2c2` |
| **OS** | Ubuntu 24.04.4 LTS |
| **Kernel** | Linux `6.8.1-1047-realtime` |
| **Architecture** | x86-64 |
| **Virtualization** | amazon (Nitro) |

---

## 6. Scripts helpers (dossier `scripts/`)

| Script | Usage | Action |
|---|---|---|
| `connect.ps1` | `.\connect.ps1` | SSH direct vers l'instance |
| `status.ps1` | `.\status.ps1` | Status AWS + health live (kernel, isolated CPU, mn-engine, ping Jito) |
| `stop.ps1` | `.\stop.ps1` | Arrêt propre (désactive/réactive stop-protection) |
| `start.ps1` | `.\start.ps1` | Démarrage + réassociation EIP + wait healthy |
| `deploy_ubuntu_rt.sh` | bash sur instance neuve | Bootstrap Ubuntu → RT kernel + MN Engine |
| `hft_tune.sh` | bash sur instance neuve | TIER 1+2 full HFT tuning |
| `validate_ubuntu_rt.sh` | bash post-deploy | Checks validation |
| `99z-rt-isolation.cfg` | fichier GRUB fragment | Injection via hft_tune.sh |

### Exemple — redémarrer après 24h de stop

```powershell
cd C:\Workspace\solana-arb\Frankfurt_Ubuntu_RT\scripts
.\start.ps1
# Attend que l'instance soit healthy
.\status.ps1
# Vérifie Jito ping < 1ms
.\connect.ps1
# Démarre MN Engine si pas déjà auto : sudo systemctl start mn-engine
```

---

## 7. Réseau externe

### Endpoints Solana / Jito

| Service | URL |
|---|---|
| Jito Frankfurt block-engine | `frankfurt.mainnet.block-engine.jito.wtf` |
| Jito Mainnet block-engine | `mainnet.block-engine.jito.wtf` |
| Solana RPC mainnet | `api.mainnet-beta.solana.com` (défaut, à remplacer par RPC privé en prod) |

### Amazon Time Sync (PTP)
- IP : `169.254.169.123` (link-local, dispo depuis l'instance)
- Interface : `/dev/ptp0` (hardware clock)
- Synchro : via chrony, offset +22 ns mesuré

---

## 8. Procédures d'urgence

### 8.1 Perte accès SSH
Si la clé locale est perdue mais que AWS CLI fonctionne :
```powershell
# Option A : attacher un nouveau key pair via "EC2 Instance Connect" (navigateur)
# Option B : stop instance, détacher EBS, attacher à nouvelle instance, fixer authorized_keys
```

### 8.2 Instance compromise
```powershell
# Terminate immédiat (nécessite désactivation des protections)
aws ec2 modify-instance-attribute --instance-id i-0ecf43c3ededd255e --region eu-central-1 --no-disable-api-stop
aws ec2 modify-instance-attribute --instance-id i-0ecf43c3ededd255e --region eu-central-1 --no-disable-api-termination
aws ec2 terminate-instances --instance-ids i-0ecf43c3ededd255e --region eu-central-1
# Puis restaurer depuis ami-0d0e657a77f82d754
```

### 8.3 Restauration depuis AMI backup
```powershell
aws ec2 run-instances --region eu-central-1 `
  --image-id ami-0d0e657a77f82d754 `
  --instance-type r7i.xlarge `
  --key-name frankfurt-rt-key `
  --security-group-ids sg-0685bf2fd34a92b44 `
  --subnet-id subnet-0f2d83e5e0b7ecc31 `
  --cpu-options CoreCount=2,ThreadsPerCore=1 `
  --placement "GroupName=frankfurt-hft-cpg,AvailabilityZone=eu-central-1b" `
  --query "Instances[0].InstanceId" --output text
# Puis réassocier EIP
aws ec2 associate-address --instance-id <NEW_ID> --allocation-id eipalloc-0e9579e668a7b94e4 --region eu-central-1
```

---

## 9. Permissions NTFS locales

Les dossiers sensibles ont des ACLs restreintes (seul le user `mlade` a accès) :

| Dossier | Permissions |
|---|---|
| `keys/` | `mlade:(OI)(CI)F` (full access, hérité récursif) |
| `credentials/` | `mlade:(OI)(CI)F` |
| autres | héritées du parent |

Vérifier : `icacls "C:\Workspace\solana-arb\Frankfurt_Ubuntu_RT\keys"`

Si un jour les permissions sautent et que SSH refuse la clé :
```powershell
$key = "C:\Workspace\solana-arb\Frankfurt_Ubuntu_RT\keys\frankfurt-rt-key.pem"
icacls $key /inheritance:r
icacls $key /grant:r "${env:USERNAME}:(R)"
```

---

## 10. Contacts & liens

- **Mail compte AWS / Ubuntu Pro** : mladen.zunic@outlook.com
- **Ubuntu Pro dashboard** : https://ubuntu.com/pro/dashboard
- **AWS Console** : https://console.aws.amazon.com/ec2/home?region=eu-central-1#Instances:instanceId=i-0ecf43c3ededd255e
- **Jito docs** : https://docs.jito.wtf/

---

*Dernière mise à jour : 2026-04-19 19:05 par Cascade.*
