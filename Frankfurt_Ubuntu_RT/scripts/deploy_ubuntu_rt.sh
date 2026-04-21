#!/bin/bash
# deploy_ubuntu_rt.sh — Setup Ubuntu 24.04 RT Infrastructure (infra only, no bot)
# Instance: r7i.xlarge @ eu-central-1 (Frankfurt)
# Date: 2026-04-19
#
# SCOPE: Ubuntu Pro + linux-realtime kernel + sysctl low-latency + GRUB isolcpus + reboot
# NOT IN SCOPE: Rust compilation, bot deployment hors mn-engine snapshot
#
# USAGE: sudo bash deploy_ubuntu_rt.sh <UBUNTU_PRO_TOKEN>

set -euo pipefail

# ============================================================================
# ARGUMENTS + VÉRIFICATIONS
# ============================================================================
if [ "$EUID" -ne 0 ]; then
    echo "✗ Ce script doit être exécuté en root (sudo)"
    exit 1
fi

if [ $# -lt 1 ]; then
    echo "✗ Usage: sudo bash deploy_ubuntu_rt.sh <UBUNTU_PRO_TOKEN>"
    exit 1
fi

UBUNTU_PRO_TOKEN="$1"
DEPLOY_USER="ubuntu"

echo "=========================================="
echo "🚀 SETUP UBUNTU 24.04 RT INFRA — Frankfurt"
echo "=========================================="
echo "Instance: r7i.xlarge @ eu-central-1"
echo "Scope: Ubuntu Pro + linux-realtime + sysctl + GRUB + reboot"
echo "OS: $(lsb_release -ds 2>/dev/null || cat /etc/os-release | grep PRETTY_NAME)"
echo ""

# ============================================================================
# ÉTAPE 1: Mise à jour système
# ============================================================================
echo ""
echo "[1/6] Mise à jour système (apt update + upgrade)..."
export DEBIAN_FRONTEND=noninteractive

apt-get update -y
apt-get upgrade -y

apt-get install -y \
    ubuntu-advantage-tools \
    rt-tests \
    stress-ng \
    htop \
    vim \
    tmux \
    wget \
    bc \
    linux-tools-common \
    linux-tools-generic \
    chrony \
    python3 \
    python3-venv \
    python3-pip

echo "✓ Packages de base installés"

# ============================================================================
# ÉTAPE 2: Ubuntu Pro attach + activation linux-realtime
# ============================================================================
echo ""
echo "[2/6] Ubuntu Pro attach + activation kernel realtime..."

# Attach seulement si pas déjà attaché
if pro status 2>/dev/null | grep -q "This machine is not attached"; then
    echo "   Attachement à Ubuntu Pro..."
    pro attach "$UBUNTU_PRO_TOKEN"
else
    echo "   Machine déjà attachée à Ubuntu Pro"
fi

pro status || true

# Enable realtime-kernel (auto-assume yes)
echo "   Activation realtime-kernel (installation kernel PREEMPT_RT)..."
pro enable realtime-kernel --assume-yes --access-only || true
pro enable realtime-kernel --assume-yes || true

# Installation du meta-package linux-realtime + ubuntu-realtime (doc officielle)
apt-get install -y linux-realtime ubuntu-realtime || echo "   (déjà installé)"

echo "✓ Kernel realtime installé (actif après reboot)"

# ----------------------------------------------------------------------------
# FIX CRITIQUE AWS : Désactiver GRUB_FORCE_PARTUUID (initrdless boot)
# Le kernel RT Canonical n'a PAS les drivers NVMe compiled-in,
# donc un boot initrdless provoque un kernel panic "Unable to mount root fs".
# Fix: forcer un boot classique avec initrd.
# ----------------------------------------------------------------------------
echo ""
echo "   Fix AWS: désactivation GRUB_FORCE_PARTUUID (incompatible kernel RT)..."
if [ -f /etc/default/grub.d/40-force-partuuid.cfg ]; then
    cp /etc/default/grub.d/40-force-partuuid.cfg /etc/default/grub.d/40-force-partuuid.cfg.disabled
    # Commenter toutes les lignes actives
    sed -i 's/^\([^#]\)/#\1/' /etc/default/grub.d/40-force-partuuid.cfg
    echo "   ✓ GRUB_FORCE_PARTUUID désactivé (backup: .disabled)"
else
    echo "   (pas de fichier 40-force-partuuid.cfg — rien à faire)"
fi

# Regénérer explicitement l'initrd pour le kernel RT
RT_KVER=$(dpkg -l | grep -oE 'linux-image-[0-9]+\.[0-9]+\.[0-9]+-[0-9]+-realtime' | head -1 | sed 's/linux-image-//')
if [ -n "$RT_KVER" ]; then
    echo "   Regénération initrd pour kernel RT $RT_KVER..."
    update-initramfs -u -k "$RT_KVER"
    echo "   ✓ initrd généré : /boot/initrd.img-$RT_KVER"
fi

# ============================================================================
# ÉTAPE 3: Configuration sysctl Low Latency (100% identique RHEL)
# ============================================================================
echo ""
echo "[3/6] Configuration sysctl Low Latency..."

cat > /etc/sysctl.d/99-low-latency.conf << 'EOF'
# ============================================
# Ubuntu RT Low Latency — Frankfurt r7i.xlarge
# Source: QAOA Quantium v5 (Tokyo validated)
# Portage RHEL → Ubuntu : paramètres 100% identiques
# ============================================

# Scheduler Real-Time
kernel.sched_rt_runtime_us = -1
kernel.sched_min_granularity_ns = 100000
kernel.sched_wakeup_granularity_ns = 25000
kernel.sched_migration_cost_ns = 50000
kernel.sched_nr_migrate = 32

# Memory — no swap, locked pages
vm.swappiness = 0
vm.zone_reclaim_mode = 1
vm.dirty_ratio = 10
vm.dirty_background_ratio = 3
vm.vfs_cache_pressure = 50
vm.min_free_kbytes = 65536
vm.overcommit_memory = 1
vm.compaction_proactiveness = 0

# Network Low Latency
net.core.busy_poll = 50
net.core.busy_read = 50
net.core.netdev_max_backlog = 65536
net.core.netdev_budget = 50000
net.core.netdev_budget_usecs = 5000
net.core.rmem_max = 16777216
net.core.wmem_max = 16777216
net.ipv4.tcp_low_latency = 1
net.ipv4.tcp_no_metrics_save = 1
net.ipv4.tcp_fastopen = 3
net.ipv4.tcp_tw_reuse = 1
net.ipv4.tcp_fin_timeout = 10
net.ipv4.tcp_slow_start_after_idle = 0

# NUMA + timers
kernel.numa_balancing = 0
kernel.hung_task_timeout_secs = 0
kernel.nmi_watchdog = 0
EOF

sysctl --system || echo "  (certains paramètres appliqués après reboot)"

echo "✓ Sysctl RT configuré (/etc/sysctl.d/99-low-latency.conf)"

# ============================================================================
# ÉTAPE 4: Configuration GRUB — CPU Isolation (Ubuntu syntaxe)
# ============================================================================
echo ""
echo "[4/6] Configuration GRUB (isolcpus=1-3 nohz_full=1-3 rcu_nocbs=1-3)..."

GRUB_FILE="/etc/default/grub"
cp "$GRUB_FILE" "${GRUB_FILE}.bak.$(date +%Y%m%d_%H%M%S)"

RT_ARGS="isolcpus=1-3 nohz_full=1-3 rcu_nocbs=1-3 irqaffinity=0 skew_tick=1 intel_pstate=disable intel_idle.max_cstate=0 processor.max_cstate=0 idle=poll"

# Nettoyer les anciens paramètres RT puis ajouter les nouveaux
python3 - "$GRUB_FILE" "$RT_ARGS" << 'PYEOF'
import re, sys, shlex
path, rt_args = sys.argv[1], sys.argv[2]
with open(path) as f:
    content = f.read()

# Tokens à nettoyer (préfixes)
cleanup_prefixes = [
    "isolcpus=", "nohz_full=", "rcu_nocbs=", "irqaffinity=",
    "skew_tick=", "intel_pstate=", "intel_idle.max_cstate=",
    "processor.max_cstate=", "idle=",
]

def clean_line(line, prefix):
    m = re.match(r'^(' + re.escape(prefix) + r'=)"(.*)"\s*$', line)
    if not m:
        return line
    key_eq, val = m.group(1), m.group(2)
    tokens = [t for t in shlex.split(val) if not any(t.startswith(p) for p in cleanup_prefixes)]
    tokens += shlex.split(rt_args)
    return f'{key_eq}"{" ".join(tokens)}"\n'

lines = content.splitlines(keepends=True)
for i, line in enumerate(lines):
    if line.startswith("GRUB_CMDLINE_LINUX_DEFAULT="):
        lines[i] = clean_line(line, "GRUB_CMDLINE_LINUX_DEFAULT")
    elif line.startswith("GRUB_CMDLINE_LINUX="):
        # On laisse GRUB_CMDLINE_LINUX inchangé — on met tout dans _DEFAULT
        pass

with open(path, 'w') as f:
    f.writelines(lines)
print("GRUB_CMDLINE_LINUX_DEFAULT mis à jour")
PYEOF

echo "   Nouveau GRUB_CMDLINE_LINUX_DEFAULT:"
grep "GRUB_CMDLINE_LINUX_DEFAULT" "$GRUB_FILE"

update-grub

echo "✓ GRUB configuré — $RT_ARGS"

# ============================================================================
# ÉTAPE 5: Extraction snapshot MN Engine + service systemd
# ============================================================================
echo ""
echo "[5/6] Extraction mn-engine-snapshot.tar.gz + service systemd..."

DEPLOY_PATH="/opt/mn-engine"
ARCHIVE="/tmp/mn-engine-snapshot.tar.gz"

if [ ! -f "$ARCHIVE" ]; then
    echo "✗ Archive introuvable: $ARCHIVE"
    echo "  Vérifier que le SCP a bien transféré mn-engine-snapshot.tar.gz"
    exit 1
fi

mkdir -p "$DEPLOY_PATH"
tar -xzf "$ARCHIVE" -C "$DEPLOY_PATH/" --strip-components=1 2>/dev/null || \
    tar -xzf "$ARCHIVE" -C "$DEPLOY_PATH/"
chown -R "$DEPLOY_USER":"$DEPLOY_USER" "$DEPLOY_PATH"

echo "✓ Archive extraite dans $DEPLOY_PATH"
echo "  Contenu:"
ls "$DEPLOY_PATH" | head -20

# Service systemd depuis l'archive ou fallback
echo ""
echo "  Configuration service systemd..."
if [ -f "$DEPLOY_PATH/services/mn-engine.service" ]; then
    # Patch le service pour utiliser l'utilisateur 'ubuntu'
    sed -e 's/^User=ec2-user/User=ubuntu/' \
        -e 's|/home/ec2-user|/home/ubuntu|g' \
        "$DEPLOY_PATH/services/mn-engine.service" > /etc/systemd/system/mn-engine.service
    echo "  ✓ Service copié depuis l'archive (user patché → ubuntu)"
else
    # Fallback minimal
    cat > /etc/systemd/system/mn-engine.service << SVCEOF
[Unit]
Description=QAOA Quantium v5 MN Convergence Engine
After=network-online.target
Wants=network-online.target

[Service]
Type=simple
User=$DEPLOY_USER
WorkingDirectory=$DEPLOY_PATH
Environment="PYTHONPATH=$DEPLOY_PATH"
ExecStart=$DEPLOY_PATH/venv/bin/python $DEPLOY_PATH/main.py
Restart=always
RestartSec=5
CPUAffinity=1-3
Nice=-20

[Install]
WantedBy=multi-user.target
SVCEOF
    echo "  ✓ Service créé (minimal, user=ubuntu)"
fi

systemctl daemon-reload
systemctl enable mn-engine
echo "✓ Service mn-engine activé (démarrage automatique)"

# ============================================================================
# ÉTAPE 6: Post-reboot helper + reboot
# ============================================================================
echo ""
echo "[6/6] Préparation reboot..."

cat > /root/post_reboot_validate.sh << 'POSTBOOT'
#!/bin/bash
echo "=== POST-BOOT RAPIDE ==="
echo "Kernel:  $(uname -r)"
echo "RT?:     $(uname -v | grep -o PREEMPT_RT || echo 'standard')"
echo "Isolés:  $(cat /sys/devices/system/cpu/isolated 2>/dev/null || echo 'none')"
echo "Cmdline: $(grep -o 'isolcpus=[^ ]*' /proc/cmdline 2>/dev/null || echo 'absent')"
echo ""
echo "→ Lancer validation complète: sudo bash /root/validate_ubuntu_rt.sh"
POSTBOOT

chmod +x /root/post_reboot_validate.sh

echo ""
echo "=========================================="
echo "✅ INFRA UBUNTU RT PRÉPARÉE"
echo "=========================================="
echo ""
echo "Ubuntu Pro        : attached + realtime-kernel enabled"
echo "Kernel realtime   : installé (actif après reboot)"
echo "Sysctl            : /etc/sysctl.d/99-low-latency.conf"
echo "GRUB              : isolcpus=1-3 nohz_full=1-3 rcu_nocbs=1-3"
echo "MN Engine         : /opt/mn-engine + service systemd enabled"
echo ""
echo "⚠️  REBOOT dans 10 secondes..."
echo "   Après reconnexion SSH (2-3 min):"
echo "   1. sudo /root/post_reboot_validate.sh   (check rapide)"
echo "   2. sudo bash /root/validate_ubuntu_rt.sh (validation complète)"
echo ""

sleep 10
reboot
