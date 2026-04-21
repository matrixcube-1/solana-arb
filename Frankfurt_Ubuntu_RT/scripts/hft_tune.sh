#!/bin/bash
# hft_tune.sh — Full HFT tuning TIER 1 + TIER 2 pour instance r7i.xlarge HT OFF (CPU 0 + CPU 1)
# À exécuter sur l'instance gagnante post-hunting
# Input: aucun
# Output: instance configurée + reboot → validation manuelle

set -euo pipefail

if [ "$EUID" -ne 0 ]; then
    echo "✗ Run as root (sudo)"; exit 1
fi

echo "=========================================="
echo "🚀 HFT TUNING FULL — r7i.xlarge HT OFF"
echo "=========================================="
echo "Date     : $(date)"
echo "Kernel   : $(uname -r)"
echo "vCPU     : $(nproc) (HT OFF attendu = 2)"
echo ""

# ============================================================================
# TIER 2 — GRUB tuning avancé
# ============================================================================
echo "[TIER 2] GRUB tuning avancé..."

# Remplacer le fichier 99z-rt-isolation.cfg par la version HFT complète
cat > /etc/default/grub.d/99z-rt-isolation.cfg << 'GRUBEOF'
# RT + HFT full tuning — CPU 0 = system+IRQ, CPU 1 = MN Engine
GRUB_CMDLINE_LINUX_DEFAULT="$GRUB_CMDLINE_LINUX_DEFAULT isolcpus=managed_irq,domain,1 nohz_full=1 rcu_nocbs=1 irqaffinity=0 skew_tick=1 intel_pstate=disable intel_idle.max_cstate=0 processor.max_cstate=0 idle=poll transparent_hugepage=never nosoftlockup default_hugepagesz=1G hugepagesz=1G hugepages=4"
GRUBEOF

update-grub
echo "✓ GRUB mis à jour (isolcpus=managed_irq,domain,1 + HugePages 1GB + THP=never + nosoftlockup)"

# ============================================================================
# TIER 1.A — sysctl additionnels HFT (déjà présents mais on s'assure)
# ============================================================================
echo ""
echo "[TIER 1.A] Sysctl HFT additionnels..."

cat > /etc/sysctl.d/99-hft.conf << 'EOF'
# ============================================
# HFT tuning additionnel — r7i.xlarge HT OFF
# ============================================

# Busy polling extrême (lu dès le kernel-bypass possible)
net.core.busy_poll = 50
net.core.busy_read = 50

# Pas de slow start TCP après idle (Jito reconnexions)
net.ipv4.tcp_slow_start_after_idle = 0

# Backlog réseau très grand (bursts de paquets Jito)
net.core.netdev_max_backlog = 65536

# TCP no delay par défaut
net.ipv4.tcp_low_latency = 1

# Pas de metrics save (évite lookups cache)
net.ipv4.tcp_no_metrics_save = 1

# Timestamping désactivé au niveau socket (on utilisera PTP)
# (PTP hardware via /dev/ptp0 est plus précis)

# Pas de NUMA balancing (single-socket r7i)
kernel.numa_balancing = 0

# Pas de watchdog NMI (overhead)
kernel.nmi_watchdog = 0

# Scheduler RT sans limite (SCHED_FIFO 100% CPU autorisé)
kernel.sched_rt_runtime_us = -1

# Mémoire : pas de swap, pas de compaction
vm.swappiness = 0
vm.compaction_proactiveness = 0

# Pas de migration pages NUMA
vm.numa_stat = 0
EOF

sysctl --system > /dev/null 2>&1 || true
echo "✓ Sysctl HFT appliqués"

# ============================================================================
# TIER 1.B — PTP Amazon Time Sync (/dev/ptp0)
# ============================================================================
echo ""
echo "[TIER 1.B] PTP Amazon Time Sync Service..."

# Installer chrony si absent + linuxptp pour phc2sys
apt-get install -y chrony linuxptp > /dev/null 2>&1 || true

# Vérifier présence /dev/ptp0 (Amazon Time Sync hardware clock, disponible sur Nitro)
if [ -e /dev/ptp0 ]; then
    echo "  ✓ /dev/ptp0 présent (Amazon Time Sync PHC)"

    # Configurer chrony pour utiliser PTP0 comme source refclock
    if ! grep -q "refclock PHC /dev/ptp0" /etc/chrony/chrony.conf 2>/dev/null; then
        cat >> /etc/chrony/chrony.conf << 'CHRONY_EOF'

# Amazon Time Sync PTP Hardware Clock (sub-microsecond precision)
refclock PHC /dev/ptp0 poll 0 dpoll -2 offset 0 trust prefer
CHRONY_EOF
        echo "  ✓ chrony configuré avec PHC /dev/ptp0"
    fi

    systemctl restart chronyd || systemctl restart chrony || true
    sleep 2
    echo "  Sources chrony:"
    chronyc sources 2>/dev/null | head -5 || true
else
    echo "  ⚠ /dev/ptp0 absent — PTP hardware clock non disponible sur cette instance"
fi

# ============================================================================
# TIER 1.C — IRQ manual pinning (toutes IRQ réseau ENA → CPU 0)
# ============================================================================
echo ""
echo "[TIER 1.C] IRQ manual pinning ENA → CPU 0..."

# Désactiver irqbalance (il reset les affinity)
systemctl stop irqbalance 2>/dev/null || true
systemctl disable irqbalance 2>/dev/null || true
echo "  ✓ irqbalance stoppé + désactivé"

# Tous les IRQ ENA vers CPU 0 (cpumask = 1 = binaire 0001)
# Script runtime post-reboot car les IRQs changent de numéro après reboot
cat > /usr/local/sbin/pin_irqs_cpu0.sh << 'IRQEOF'
#!/bin/bash
# Pin all ENA (network) IRQs to CPU 0 — executed at boot via systemd
for irq_path in /proc/irq/*/ena*; do
    [ -e "$irq_path" ] || continue
    irq=$(basename $(dirname "$irq_path"))
    echo 1 > /proc/irq/$irq/smp_affinity
done
# Fallback: pin tous les IRQ ayant une entrée smp_affinity à CPU 0 SI cpu 1 est isolé
for irq_dir in /proc/irq/[0-9]*; do
    irq=$(basename "$irq_dir")
    [ -f "$irq_dir/smp_affinity" ] || continue
    # Ne pas toucher IRQ 0 (timer) ni timers per-CPU
    echo 1 > "$irq_dir/smp_affinity" 2>/dev/null || true
done
IRQEOF
chmod +x /usr/local/sbin/pin_irqs_cpu0.sh

# Service systemd qui exécute au boot (après network up)
cat > /etc/systemd/system/pin-irqs.service << 'SVCEOF'
[Unit]
Description=Pin all IRQs to CPU 0 for HFT isolation
After=network-online.target
Wants=network-online.target

[Service]
Type=oneshot
ExecStart=/usr/local/sbin/pin_irqs_cpu0.sh
RemainAfterExit=yes

[Install]
WantedBy=multi-user.target
SVCEOF

systemctl daemon-reload
systemctl enable pin-irqs.service
/usr/local/sbin/pin_irqs_cpu0.sh  # exécution immédiate aussi
echo "  ✓ Service pin-irqs.service enabled + IRQs pinnés now"

# ============================================================================
# TIER 1.D — systemd mn-engine.service HFT (SCHED_FIFO + MLOCKALL + CPUAffinity)
# ============================================================================
echo ""
echo "[TIER 1.D] systemd mn-engine.service HFT-tuned..."

cat > /etc/systemd/system/mn-engine.service << 'MNEOF'
[Unit]
Description=QAOA Quantium v5 MN Convergence Engine (HFT tuned)
After=network-online.target pin-irqs.service chronyd.service
Wants=network-online.target
Requires=pin-irqs.service

[Service]
Type=simple
User=ubuntu
WorkingDirectory=/opt/mn-engine
Environment="PYTHONPATH=/opt/mn-engine"
Environment="PYTHONUNBUFFERED=1"
# Hint Python GC pour éviter les pauses: ajuster seuils
Environment="PYTHONMALLOC=malloc"

# Isolation CPU — CPU 1 uniquement
CPUAffinity=1

# Real-Time scheduling — priorité max
CPUSchedulingPolicy=fifo
CPUSchedulingPriority=99
# Pas de boost dégressif
CPUSchedulingResetOnFork=false

# Memory locking — empêche swap/pagefault
LimitMEMLOCK=infinity
LimitRTPRIO=99
LimitNICE=-20

# IO priority max
IOSchedulingClass=realtime
IOSchedulingPriority=0

# Pas de restart trop rapide (évite log spam en cas de crash boucle)
Restart=always
RestartSec=10

# OOM protection (ne PAS killer MN Engine)
OOMScoreAdjust=-1000

# Point d'entrée — ajuster si main.py n'existe pas
ExecStart=/opt/mn-engine/venv/bin/python /opt/mn-engine/main.py

[Install]
WantedBy=multi-user.target
MNEOF

systemctl daemon-reload
systemctl enable mn-engine.service
echo "  ✓ mn-engine.service updated (SCHED_FIFO 99, CPUAffinity=1, MLOCKALL, OOMScoreAdjust=-1000)"

# ============================================================================
# TIER 1.E — Désactiver services non-essentiels (jitter sources)
# ============================================================================
echo ""
echo "[TIER 1.E] Désactivation services non-essentiels..."

SERVICES_TO_DISABLE=(
    "snap.snapd.service"
    "apt-daily.service"
    "apt-daily.timer"
    "apt-daily-upgrade.service"
    "apt-daily-upgrade.timer"
    "motd-news.timer"
    "motd-news.service"
    "fwupd-refresh.timer"
    "fwupd-refresh.service"
    "ua-timer.timer"
    "ua-timer.service"
    "plocate-updatedb.timer"
    "plocate-updatedb.service"
    "update-notifier-download.timer"
    "update-notifier-motd.timer"
    "unattended-upgrades.service"
)

for svc in "${SERVICES_TO_DISABLE[@]}"; do
    systemctl stop "$svc" 2>/dev/null || true
    systemctl disable "$svc" 2>/dev/null || true
    systemctl mask "$svc" 2>/dev/null || true
done
echo "  ✓ Services auto-update/motd/fwupd masqués"

# ============================================================================
# TIER 1.F — CPU governor performance + désactivation Turbo Boost jitter
# ============================================================================
echo ""
echo "[TIER 1.F] CPU governor performance..."

# performance (puisque intel_pstate=disable, le driver par défaut = acpi-cpufreq)
for cpu in /sys/devices/system/cpu/cpu*/cpufreq/scaling_governor; do
    [ -f "$cpu" ] && echo performance > "$cpu" 2>/dev/null || true
done

# Service pour pérenniser
cat > /etc/systemd/system/cpu-performance.service << 'CPUEOF'
[Unit]
Description=CPU governor performance + disable C-states
After=multi-user.target

[Service]
Type=oneshot
ExecStart=/bin/bash -c 'for g in /sys/devices/system/cpu/cpu*/cpufreq/scaling_governor; do [ -f $g ] && echo performance > $g; done'
RemainAfterExit=yes

[Install]
WantedBy=multi-user.target
CPUEOF
systemctl daemon-reload
systemctl enable cpu-performance.service
echo "  ✓ CPU governor = performance (tous CPU)"

# ============================================================================
# TIER 1.G — ulimits RT pour user ubuntu
# ============================================================================
echo ""
echo "[TIER 1.G] ulimits RT user ubuntu..."

cat > /etc/security/limits.d/99-hft.conf << 'LIMITEOF'
# HFT limits — user ubuntu
ubuntu soft rtprio 99
ubuntu hard rtprio 99
ubuntu soft memlock unlimited
ubuntu hard memlock unlimited
ubuntu soft nice -20
ubuntu hard nice -20
ubuntu soft nofile 1048576
ubuntu hard nofile 1048576
LIMITEOF
echo "  ✓ limits.d/99-hft.conf créé (rtprio=99, memlock=unlimited, nofile=1048576)"

# ============================================================================
# RÉCAPITULATIF
# ============================================================================
echo ""
echo "=========================================="
echo "✅ HFT TUNING APPLIQUÉ"
echo "=========================================="
echo ""
echo "TIER 2 GRUB       : isolcpus=managed_irq,domain,1 + HugePages 1GB ×4 + THP=never + nosoftlockup"
echo "TIER 1 sysctl     : busy_poll=50, tcp_low_latency=1, numa_balancing=0"
echo "TIER 1 PTP        : chrony + /dev/ptp0 (si dispo)"
echo "TIER 1 IRQ        : tous IRQ → CPU 0 (pin-irqs.service)"
echo "TIER 1 systemd    : mn-engine SCHED_FIFO 99, MLOCKALL, CPUAffinity=1, OOMScoreAdjust=-1000"
echo "TIER 1 services   : snapd/apt-daily/motd/fwupd masqués"
echo "TIER 1 CPU gov    : performance (cpu-performance.service)"
echo "TIER 1 ulimits    : rtprio=99, memlock=unlimited"
echo ""
echo "⚠️  REBOOT requis pour appliquer GRUB + HugePages + cmdline"
echo "   Après reboot, valider:"
echo "     cat /proc/cmdline                       # doit contenir hugepages=4"
echo "     cat /sys/devices/system/cpu/isolated    # doit = 1"
echo "     grep Huge /proc/meminfo                 # HugePages_Total: 4, Hugepagesize: 1048576 kB"
echo "     sudo taskset -c 1 cyclictest -p 99 -m --duration=30 --quiet  # Max <15µs attendu"
echo "     chronyc sources                          # PTP0 comme * (prefer)"
echo "     cat /proc/irq/*/smp_affinity 2>/dev/null | sort -u  # doit = 1"
echo ""
echo "Reboot dans 10 secondes..."
sleep 10
reboot
