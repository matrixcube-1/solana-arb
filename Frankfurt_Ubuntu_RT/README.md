# Frankfurt Ubuntu RT — Instance HFT Production

> **⚠️ SUPERSEDED 2026-11-05** — L'instance AWS documentée ici
> (`i-0ecf43c3ededd255e`, EIP `18.199.22.32`) est **retirée**. Hôte de
> production actuel : `82.24.88.202` (Ubuntu, clé `~/.ssh/fra_server`,
> repo `/home/ubuntu/solana-arb`). Conservé comme référence de tuning
> RT kernel.

**Backup complet + documentation de l'instance AWS Frankfurt optimisée HFT pour MN Engine (Solana arbitrage).**

Date du snapshot : **2026-04-19**
Version config : **v1.0 (post-hunting, full tuning)**

---

## 1. Informations instance

| Champ | Valeur |
|---|---|
| **Instance ID** | `i-0ecf43c3ededd255e` |
| **Type** | `r7i.xlarge` |
| **CPU** | `CoreCount=2, ThreadsPerCore=1` (Hyper-Threading **OFF**) |
| **Région** | `eu-central-1` (Frankfurt) |
| **AZ** | `eu-central-1b` |
| **Placement Group** | `frankfurt-hft-cpg` (cluster strategy, `pg-01a3d4b0adeb2a875`) |
| **Elastic IP** | `18.199.22.32` (AllocationId `eipalloc-0e9579e668a7b94e4`) |
| **Private IP** | `172.31.x.x` (VPC default) |
| **Security Group** | `sg-0685bf2fd34a92b44` |
| **Subnet** | `subnet-0f2d83e5e0b7ecc31` |
| **Key pair** | `frankfurt-rt-key` (clé locale : `keys/frankfurt-rt-key.pem`) |
| **AMI source** | `ami-0c99fe5eb7c5bee37` (Ubuntu 24.04 RT + MN Engine bootstrap) |
| **AMI backup final** | `ami-0d0e657a77f82d754` (snapshot post-tuning) |
| **Root volume** | EBS gp3 30 GB |
| **Stop Protection** | **Activée** (`DisableApiStop=true`) |
| **Termination Protection** | **Activée** (`DisableApiTermination=true`) |

### Accès SSH

```powershell
$key = "C:\Workspace\solana-arb\Frankfurt_Ubuntu_RT\keys\frankfurt-rt-key.pem"
ssh -i $key ubuntu@18.199.22.32
```

---

## 2. Stack logicielle

| Composant | Version |
|---|---|
| **OS** | Ubuntu 24.04 LTS |
| **Kernel** | `6.8.1-1047-realtime` **PREEMPT_RT** |
| **Python** | 3.12.3 |
| **Ubuntu Pro** | attached + `realtime-kernel` enabled |
| **Timekeeping** | `chrony` + PHC `/dev/ptp0` (Amazon Time Sync, offset +22 ns) |

---

## 3. Tuning HFT appliqué

### 3.1 — GRUB cmdline (`/etc/default/grub.d/99z-rt-isolation.cfg`)

```
isolcpus=managed_irq,domain,1
nohz_full=1
rcu_nocbs=1
irqaffinity=0
skew_tick=1
intel_pstate=disable
intel_idle.max_cstate=0
processor.max_cstate=0
idle=poll
transparent_hugepage=never
nosoftlockup
default_hugepagesz=1G hugepagesz=1G hugepages=4
```

- **CPU 0** : système + toutes les IRQ
- **CPU 1** : isolé pour MN Engine (SCHED_FIFO 99)
- **HugePages** : 4 × 1 GB (4 GB réservés)

### 3.2 — Sysctl (`/etc/sysctl.d/99-hft.conf`, `99-low-latency.conf`)

- `net.core.busy_poll=50` + `busy_read=50`
- `net.ipv4.tcp_low_latency=1`
- `net.ipv4.tcp_slow_start_after_idle=0`
- `net.core.netdev_max_backlog=65536`
- `kernel.sched_rt_runtime_us=-1`
- `kernel.nmi_watchdog=0`
- `vm.swappiness=0`
- `vm.compaction_proactiveness=0`
- `kernel.numa_balancing=0`

### 3.3 — Services systemd

| Service | Rôle | État |
|---|---|---|
| `mn-engine.service` | Application MN Engine — `CPUAffinity=1`, `CPUSchedulingPolicy=fifo` priority 99, `LimitMEMLOCK=infinity`, `LimitRTPRIO=99`, `OOMScoreAdjust=-1000`, `IOSchedulingClass=realtime` | enabled |
| `pin-irqs.service` | Pin toutes les IRQs → CPU 0 au boot (`/usr/local/sbin/pin_irqs_cpu0.sh`) | enabled |
| `cpu-performance.service` | Force `scaling_governor=performance` | enabled |
| `chrony.service` | Sync temps PTP `/dev/ptp0` + NTP fallback | enabled |

### 3.4 — Services masqués (jitter sources éliminées)

- `snapd.service`, `snapd.socket`, `snapd.seeded.service`
- `apt-daily.service/timer`, `apt-daily-upgrade.service/timer`
- `motd-news.service/timer`
- `fwupd-refresh.service/timer`
- `ua-timer.service/timer`
- `plocate-updatedb.service/timer`
- `update-notifier-download.timer`, `update-notifier-motd.timer`
- `unattended-upgrades.service`
- `irqbalance.service`

### 3.5 — Limits (`/etc/security/limits.d/99-hft.conf`)

```
ubuntu soft rtprio 99
ubuntu hard rtprio 99
ubuntu soft memlock unlimited
ubuntu hard memlock unlimited
ubuntu soft nice -20
ubuntu hard nice -20
ubuntu soft nofile 1048576
ubuntu hard nofile 1048576
```

---

## 4. Performance mesurée (19/04/2026)

### cyclictest CPU 1 isolé, priorité 99, MLOCKALL, 60 s

| Metric | Valeur |
|---|---|
| **Min** | 3 µs |
| **Avg** | 3 µs |
| **P99.999** | < 100 µs (6 overflows / 599 406 samples) |
| **Max typique** | 13-20 µs |
| **Max outlier** | 10 ms toutes les 10 s (AWS Nitro housekeeping, plafond virtualisation) |

### Réseau (ping 50 × 0.1 s)

| Cible | RTT avg | mdev | Max |
|---|---|---|---|
| `frankfurt.mainnet.block-engine.jito.wtf` | **0.815 ms** | 0.010 | 0.844 |
| `mainnet.block-engine.jito.wtf` | 1.084 ms | 0.011 | — |

### EC2 Hunting (sélection du meilleur parmi 5 candidats)

Résultats détaillés : `docs/hunt_results.csv`

Winner : instance `i-0ecf43c3ededd255e` (**-29% latence** vs pire candidat, jitter 0.01 ms).

---

## 5. Persistance au stop/start

**L'instance peut être arrêtée et redémarrée sans perte de config.** Tous les fichiers sont sur le volume EBS persistant :

- `/etc/default/grub` + `/etc/default/grub.d/` → **persistants** ✅
- `/etc/sysctl.d/` → **persistants** ✅
- `/etc/security/limits.d/` → **persistants** ✅
- `/etc/systemd/system/*.service` → **persistants** ✅
- `/opt/mn-engine/` → **persistant** ✅
- Services tous `enabled` → **redémarrent au boot** ✅
- **Elastic IP** `18.199.22.32` → **stable** ✅
- **Placement Group** `frankfurt-hft-cpg` → **conservé** ✅

### ⚠️ IMPORTANT — Comportement stop/start

Un stop + start peut déplacer l'instance sur un autre serveur physique dans le même AZ/CPG. Conséquences possibles :

1. **Latence réseau** peut varier légèrement (± qq dizaines de µs) — le ping 0.815 ms vers Jito pourrait remonter
2. **Hardware CPU identique** garanti (r7i = Sapphire Rapids) mais le slot précis peut changer
3. **Tout le tuning logiciel reste identique** (EBS persistant)

Si un changement de spine réseau dégrade la latence, il suffit de **relancer le EC2 Hunting** (voir `scripts/hft_tune.sh` + process décrit dans `docs/METHODOLOGIE_HUNTING.md` si créé).

### Commandes stop/start

```powershell
# Stop (requiert désactivation temporaire de stop protection)
aws ec2 modify-instance-attribute --instance-id i-0ecf43c3ededd255e --region eu-central-1 --no-disable-api-stop
aws ec2 stop-instances --instance-ids i-0ecf43c3ededd255e --region eu-central-1
# Puis réactiver :
aws ec2 modify-instance-attribute --instance-id i-0ecf43c3ededd255e --region eu-central-1 --disable-api-stop

# Start
aws ec2 start-instances --instance-ids i-0ecf43c3ededd255e --region eu-central-1
aws ec2 wait instance-status-ok --instance-ids i-0ecf43c3ededd255e --region eu-central-1
```

---

## 6. Procédure de restauration complète (disaster recovery)

### Option A — Restauration depuis l'AMI backup

```powershell
aws ec2 run-instances --region eu-central-1 `
  --image-id ami-0d0e657a77f82d754 `
  --instance-type r7i.xlarge `
  --key-name frankfurt-rt-key `
  --security-group-ids sg-0685bf2fd34a92b44 `
  --subnet-id subnet-0f2d83e5e0b7ecc31 `
  --cpu-options CoreCount=2,ThreadsPerCore=1 `
  --placement "GroupName=frankfurt-hft-cpg,AvailabilityZone=eu-central-1b" `
  --tag-specifications "ResourceType=instance,Tags=[{Key=Name,Value=frankfurt-hft-restore}]"
```

Puis réattacher l'Elastic IP :
```powershell
aws ec2 associate-address --instance-id NEW_INSTANCE_ID --allocation-id eipalloc-0e9579e668a7b94e4 --region eu-central-1
```

### Option B — Redéploiement from scratch

1. Lancer Ubuntu 24.04 LTS `ami-018f28221ffaa9b3b` sur r7i.xlarge HT OFF dans CPG
2. SCP `scripts/deploy_ubuntu_rt.sh` + snapshot MN Engine
3. `sudo bash deploy_ubuntu_rt.sh <UBUNTU_PRO_TOKEN>` → reboot auto
4. SCP `scripts/hft_tune.sh`
5. `sudo bash hft_tune.sh` → reboot auto
6. `sudo bash validate_ubuntu_rt.sh` → validation
7. (optionnel) EC2 Hunting si latence non optimale

### Restauration des configs depuis le backup tarball

```bash
# Sur la nouvelle instance
scp backup/config-backup-20260419.tar.gz ubuntu@NEW_IP:/tmp/
ssh ubuntu@NEW_IP
sudo tar xzf /tmp/config-backup-20260419.tar.gz -C /
sudo update-grub
sudo systemctl daemon-reload
sudo systemctl enable mn-engine pin-irqs cpu-performance chrony
sudo reboot
```

---

## 7. Fixes critiques appliqués (historique)

### Fix 1 — `GRUB_FORCE_PARTUUID` kernel panic NVMe
- **Symptôme** : après `pro enable realtime-kernel`, boot échoue avec "Unable to mount root fs" kernel panic
- **Cause** : kernel Canonical RT n'a PAS les drivers NVMe compiled-in, incompatible avec boot initrdless (`GRUB_FORCE_PARTUUID`)
- **Fix** : commenter `GRUB_FORCE_PARTUUID` dans `/etc/default/grub.d/40-force-partuuid.cfg` + `update-initramfs -u -k 6.8.1-1047-realtime`
- **Appliqué dans** : `scripts/deploy_ubuntu_rt.sh` étape 2

### Fix 2 — `50-cloudimg-settings.cfg` override
- **Symptôme** : après reboot, `/proc/cmdline` ne contient plus `isolcpus` etc.
- **Cause** : AWS cloud-init écrit `/etc/default/grub.d/50-cloudimg-settings.cfg` qui **écrase** `GRUB_CMDLINE_LINUX_DEFAULT` lors du `update-grub` (sourcing alphabétique : 50 > 00)
- **Fix** : créer `/etc/default/grub.d/99z-rt-isolation.cfg` qui sourcé en dernier et append `$GRUB_CMDLINE_LINUX_DEFAULT ...`
- **Appliqué dans** : `scripts/99z-rt-isolation.cfg` + `scripts/hft_tune.sh`

### Fix 3 — ENA Express non supporté
- **Constat** : `r7i.xlarge` ne supporte PAS ENA-SRD (`ena-srd-specification`)
- **Workaround** : N/A. Pour activer, upgrade vers `r7i.2xlarge`+ ou `c7gn`.

---

## 8. Limitations & améliorations futures

| Limitation | Workaround | Impact |
|---|---|---|
| Spike 10 ms toutes les 10 s (AWS Nitro housekeeping) | Upgrade `r7i.metal` (bare metal) OU DPDK kernel bypass | P99.99 affecté, P99.999 < 100 µs OK |
| ENA Express (SRD) non dispo sur r7i.xlarge | Upgrade r7i.2xlarge+ / c7gn | Jitter réseau AWS +5-15 µs |
| DPDK non intégré | Refonte module réseau MN Engine | Latence kernel ~10-50 µs non-éliminée |
| Seulement 2 vCPU physiques (HT OFF) | Upgrade r7i.2xlarge (4 cores) si besoin parallélisme MN Engine | Un seul thread métier possible sur CPU 1 |

---

## 9. Arborescence du backup local

```
Frankfurt_Ubuntu_RT/
├── README.md                           # ce fichier
├── backup/
│   ├── config-backup-20260419.tar.gz   # tarball complet (15 KB)
│   ├── mn-engine-files.tar.gz          # snapshot MN Engine (44 MB)
│   ├── etc/
│   │   ├── chrony/chrony.conf          # config PTP /dev/ptp0
│   │   ├── default/grub                # GRUB base
│   │   ├── default/grub.d/
│   │   │   ├── 40-force-partuuid.cfg   # disabled
│   │   │   ├── 50-cloudimg-settings.cfg # AWS cloud-init
│   │   │   ├── 99-realtime.cfg         # Canonical RT
│   │   │   └── 99z-rt-isolation.cfg    # NOTRE FIX (HFT params)
│   │   ├── security/limits.d/99-hft.conf
│   │   ├── sysctl.d/99-hft.conf
│   │   ├── sysctl.d/99-low-latency.conf
│   │   └── systemd/system/
│   │       ├── mn-engine.service       # SCHED_FIFO 99
│   │       ├── pin-irqs.service        # IRQ → CPU 0
│   │       └── cpu-performance.service # governor performance
│   ├── root/
│   │   ├── deploy_ubuntu_rt.sh         # copie sur instance
│   │   ├── hft_tune.sh                 # copie sur instance
│   │   └── validate_ubuntu_rt.sh       # copie sur instance
│   ├── usr/local/sbin/pin_irqs_cpu0.sh # script IRQ pinning
│   └── var/log/
│       ├── deploy.log
│       └── hft_tune.log
├── configs/                            # (réservé futurs exports)
├── docs/
│   └── hunt_results.csv                # résultats EC2 Hunting 5 candidats
├── keys/
│   └── frankfurt-rt-key.pem            # clé SSH privée (protéger !)
└── scripts/
    ├── deploy_ubuntu_rt.sh             # bootstrap Ubuntu → RT kernel + MN Engine
    ├── hft_tune.sh                     # TIER 1+2 full HFT tuning
    ├── 99z-rt-isolation.cfg            # fragment GRUB HFT
    └── validate_ubuntu_rt.sh           # validation post-tuning
```

---

## 10. Check-list opérationnelle

### Avant chaque session trading
- [ ] SSH OK : `ssh -i keys/frankfurt-rt-key.pem ubuntu@18.199.22.32`
- [ ] Kernel RT : `uname -r` → `6.8.1-1047-realtime`
- [ ] CPU isolé : `cat /sys/devices/system/cpu/isolated` → `1`
- [ ] HugePages : `grep Huge /proc/meminfo` → `HugePages_Total: 4, Hugepagesize: 1048576 kB`
- [ ] PTP : `chronyc tracking` → `Reference ID A9FEA97B (169.254.169.123)` stratum 1 ou 2
- [ ] Jito ping : `ping -c 10 frankfurt.mainnet.block-engine.jito.wtf` → avg ~0.8 ms
- [ ] MN Engine : `systemctl status mn-engine`

### Après stop/start
- [ ] EIP toujours attachée : `18.199.22.32`
- [ ] Relancer les checks ci-dessus
- [ ] Si latence Jito > 1.2 ms → envisager EC2 Hunting (le spine réseau peut avoir changé)

---

## 11. Contacts & liens utiles

- **AWS Account** : 937451647942 (root)
- **Ubuntu Pro** : mladen.zunic@outlook.com
- **Jito Frankfurt** : `frankfurt.mainnet.block-engine.jito.wtf`
- **AMI Canonical Ubuntu 24.04** : `ami-018f28221ffaa9b3b`

---

*Dernière mise à jour : 2026-04-19 par Cascade (session déploiement HFT).*
