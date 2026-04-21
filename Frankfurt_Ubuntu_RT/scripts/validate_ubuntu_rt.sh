#!/bin/bash
# validate_ubuntu_rt.sh — Validation Ubuntu RT Low Latency
# À exécuter APRÈS reboot post-deploy
# Résultat: PASS/FAIL + score %

set -uo pipefail

PASS=0
FAIL=0
WARN=0

LOG_FILE="/var/log/rt_validation_$(date +%Y%m%d_%H%M%S).log"
exec > >(tee -a "$LOG_FILE") 2>&1

echo "=========================================="
echo "🔍 VALIDATION UBUNTU RT — $(date)"
echo "=========================================="
echo "Log: $LOG_FILE"
echo ""

# ============================================================================
# TEST 1: Kernel PREEMPT_RT
# ============================================================================
echo "[TEST 1] Kernel PREEMPT_RT..."
KERNEL=$(uname -r)
KVER=$(uname -v)
echo "   Kernel: $KERNEL"
echo "   Version: $KVER"

if echo "$KERNEL $KVER" | grep -qi "realtime\|rt\|PREEMPT_RT"; then
    echo "✓ PASS: Kernel Real-Time actif"
    ((PASS++))
else
    echo "✗ FAIL: Kernel non-RT détecté"
    ((FAIL++))
fi
echo ""

# ============================================================================
# TEST 2: CPUs Isolés
# ============================================================================
echo "[TEST 2] CPU Isolation..."
ISOLATED=$(cat /sys/devices/system/cpu/isolated 2>/dev/null || echo "none")
if [ "$ISOLATED" = "1-3" ]; then
    echo "✓ PASS: CPUs isolés = $ISOLATED"
    ((PASS++))
else
    echo "✗ FAIL: CPUs isolés = $ISOLATED (attendu: 1-3)"
    ((FAIL++))
fi

CMDLINE=$(cat /proc/cmdline)
if echo "$CMDLINE" | grep -q "isolcpus=1-3"; then
    echo "✓ PASS: isolcpus=1-3 dans cmdline"
    ((PASS++))
else
    echo "✗ FAIL: isolcpus manquant dans cmdline"
    ((FAIL++))
fi

if echo "$CMDLINE" | grep -q "nohz_full=1-3"; then
    echo "✓ PASS: nohz_full=1-3 dans cmdline"
    ((PASS++))
else
    echo "✗ FAIL: nohz_full manquant dans cmdline"
    ((FAIL++))
fi

if echo "$CMDLINE" | grep -q "rcu_nocbs=1-3"; then
    echo "✓ PASS: rcu_nocbs=1-3 dans cmdline"
    ((PASS++))
else
    echo "✗ FAIL: rcu_nocbs manquant dans cmdline"
    ((FAIL++))
fi
echo ""

# ============================================================================
# TEST 3: Sysctl Low Latency
# ============================================================================
echo "[TEST 3] Configuration Sysctl..."

SYSCTL_CHECKS=(
    "kernel.sched_rt_runtime_us:-1"
    "vm.swappiness:0"
    "kernel.numa_balancing:0"
    "net.ipv4.tcp_low_latency:1"
    "net.core.busy_poll:50"
)

for check in "${SYSCTL_CHECKS[@]}"; do
    IFS=':' read -r param expected <<< "$check"
    actual=$(sysctl -n "$param" 2>/dev/null || echo "N/A")
    if [ "$actual" = "$expected" ]; then
        echo "✓ PASS: $param = $actual"
        ((PASS++))
    else
        echo "✗ FAIL: $param = $actual (attendu: $expected)"
        ((FAIL++))
    fi
done
echo ""

# ============================================================================
# TEST 4: Latence Interruption (cyclictest)
# ============================================================================
echo "[TEST 4] Latence Interruption (cyclictest 30s sur CPU 1 isolé)..."

if command -v cyclictest &> /dev/null; then
    taskset -c 1 cyclictest -p 99 -m -n -D 30 -q -h 100 > /tmp/cyclic_result.txt 2>&1 &
    PID=$!
    echo -n "   Test en cours"
    for i in {1..30}; do
        sleep 1
        echo -n "."
    done
    echo ""
    wait $PID 2>/dev/null || true

    if [ -f /tmp/cyclic_result.txt ]; then
        MIN=$(grep "Min:" /tmp/cyclic_result.txt | awk '{print $2}' || echo "N/A")
        AVG=$(grep "Avg:" /tmp/cyclic_result.txt | awk '{print $2}' || echo "N/A")
        MAX=$(grep "Max:" /tmp/cyclic_result.txt | awk '{print $2}' || echo "N/A")

        echo "   Min: ${MIN}µs  |  Avg: ${AVG}µs  |  Max: ${MAX}µs"

        if [ "$MAX" != "N/A" ] && [ "$MAX" -lt 50 ]; then
            echo "✓ PASS: Latence max < 50µs (excellent)"
            ((PASS++))
        elif [ "$MAX" != "N/A" ] && [ "$MAX" -lt 100 ]; then
            echo "⚠ WARN: Latence max ${MAX}µs (acceptable, <100µs)"
            ((WARN++))
        else
            echo "✗ FAIL: Latence max ${MAX}µs (>100µs)"
            ((FAIL++))
        fi
    else
        echo "✗ FAIL: Pas de résultat cyclictest"
        ((FAIL++))
    fi
else
    echo "⚠ SKIP: cyclictest non installé"
    ((WARN++))
fi
echo ""

# ============================================================================
# TEST 5: Stress + Latence
# ============================================================================
echo "[TEST 5] Stress Test + Latence..."

if command -v stress-ng &> /dev/null && command -v cyclictest &> /dev/null; then
    taskset -c 0 stress-ng --cpu 1 --cpu-load 100 --timeout 10s &>/dev/null &
    STRESS_PID=$!
    sleep 2

    taskset -c 1 cyclictest -p 99 -m -n -D 5 -q -h 100 > /tmp/cyclic_stress.txt 2>&1 || true
    kill $STRESS_PID 2>/dev/null || true

    MAX_STRESS=$(grep "Max:" /tmp/cyclic_stress.txt | awk '{print $2}' || echo "N/A")
    echo "   Latence max sous stress: ${MAX_STRESS}µs"

    if [ "$MAX_STRESS" != "N/A" ] && [ "$MAX_STRESS" -lt 100 ]; then
        echo "✓ PASS: Latence stable sous stress"
        ((PASS++))
    else
        echo "⚠ WARN: Latence dégradée sous stress (${MAX_STRESS}µs)"
        ((WARN++))
    fi
else
    echo "⚠ SKIP: stress-ng ou cyclictest absent"
    ((WARN++))
fi
echo ""

# ============================================================================
# TEST 6: Mémoire
# ============================================================================
echo "[TEST 6] Configuration Mémoire..."
MEM_TOTAL=$(free -g | grep Mem | awk '{print $2}')
SWAPPINESS=$(sysctl -n vm.swappiness)

echo "   RAM totale: ${MEM_TOTAL}GB  |  Swappiness: $SWAPPINESS"

if [ "$MEM_TOTAL" -ge 30 ]; then
    echo "✓ PASS: RAM suffisante"
    ((PASS++))
else
    echo "⚠ WARN: RAM faible (${MEM_TOTAL}GB)"
    ((WARN++))
fi

if [ "$SWAPPINESS" -eq 0 ]; then
    echo "✓ PASS: Swap désactivé"
    ((PASS++))
else
    echo "✗ FAIL: swappiness=$SWAPPINESS"
    ((FAIL++))
fi
echo ""

# ============================================================================
# TEST 7: Réseau Low Latency — Jito Frankfurt
# ============================================================================
echo "[TEST 7] Réseau Low Latency..."
JITO_LAT=$(ping -c 5 frankfurt.mainnet.block-engine.jito.wtf 2>/dev/null | tail -1 | awk -F'/' '{print $5}' || echo "N/A")
if [ "$JITO_LAT" != "N/A" ]; then
    echo "   Latence Jito Frankfurt: ${JITO_LAT}ms"
    if (( $(echo "$JITO_LAT < 10" | bc -l 2>/dev/null || echo "0") )); then
        echo "✓ PASS: Latence réseau excellente (<10ms)"
        ((PASS++))
    else
        echo "⚠ WARN: Latence réseau ${JITO_LAT}ms"
        ((WARN++))
    fi
else
    echo "⚠ SKIP: Ping Jito indisponible"
    ((WARN++))
fi

BUSY_POLL=$(sysctl -n net.core.busy_poll 2>/dev/null || echo "0")
if [ "$BUSY_POLL" -ge 50 ]; then
    echo "✓ PASS: Busy polling activé ($BUSY_POLL)"
    ((PASS++))
else
    echo "✗ FAIL: Busy polling = $BUSY_POLL"
    ((FAIL++))
fi
echo ""

# ============================================================================
# TEST 8: MN Engine Python
# ============================================================================
echo "[TEST 8] MN Engine Python..."
if [ -d "/opt/mn-engine" ]; then
    echo "   ✓ /opt/mn-engine présent"
    ((PASS++))

    if [ -f "/opt/mn-engine/venv/bin/python" ] || [ -f "/opt/mn-engine/venv/bin/python3" ]; then
        PYVER=$(/opt/mn-engine/venv/bin/python --version 2>/dev/null || /opt/mn-engine/venv/bin/python3 --version 2>/dev/null || echo "inconnu")
        echo "   ✓ venv Python présent ($PYVER)"
        ((PASS++))
    else
        echo "   ⚠ venv absent"
        ((WARN++))
    fi

    if [ -f "/opt/mn-engine/main.py" ] || [ -f "/opt/mn-engine/funding_arb_bot.py" ] || [ -f "/opt/mn-engine/convergence_bot.py" ]; then
        echo "   ✓ Script principal trouvé"
        ((PASS++))
    else
        echo "   ⚠ Script principal introuvable"
        ((WARN++))
    fi

    if systemctl is-enabled mn-engine &>/dev/null; then
        echo "   ✓ Service mn-engine enabled"
        ((PASS++))
    else
        echo "   ⚠ Service mn-engine non enabled"
        ((WARN++))
    fi
else
    echo "   ✗ /opt/mn-engine absent"
    ((FAIL++))
fi
echo ""

# ============================================================================
# TEST 9: Ubuntu Pro attaché
# ============================================================================
echo "[TEST 9] Ubuntu Pro status..."
if command -v pro &>/dev/null; then
    if pro status 2>/dev/null | grep -q "attached: yes\|This machine is attached"; then
        echo "✓ PASS: Machine attachée à Ubuntu Pro"
        ((PASS++))
        if pro status | grep -q "realtime-kernel.*enabled"; then
            echo "✓ PASS: realtime-kernel enabled"
            ((PASS++))
        else
            echo "⚠ WARN: realtime-kernel non enabled dans pro status"
            ((WARN++))
        fi
    else
        echo "✗ FAIL: Machine non attachée"
        ((FAIL++))
    fi
else
    echo "⚠ SKIP: pro command absente"
    ((WARN++))
fi
echo ""

# ============================================================================
# RÉSUMÉ
# ============================================================================
echo "=========================================="
echo "📊 RÉSUMÉ VALIDATION UBUNTU RT"
echo "=========================================="
echo "PASS:  $PASS"
echo "WARN:  $WARN"
echo "FAIL:  $FAIL"
echo ""

TOTAL=$((PASS + WARN + FAIL))
if [ "$TOTAL" -eq 0 ]; then
    SCORE=0
else
    SCORE=$((PASS * 100 / TOTAL))
fi

echo "Score: $SCORE%"
echo ""

if [ $FAIL -eq 0 ] && [ $SCORE -ge 80 ]; then
    echo "✅ VALIDATION RÉUSSIE — Instance Ubuntu RT Frankfurt prête"
    exit 0
elif [ $FAIL -le 2 ] && [ $SCORE -ge 70 ]; then
    echo "⚠️  VALIDATION PARTIELLE — Review $LOG_FILE"
    exit 1
else
    echo "✗ VALIDATION ÉCHOUÉE — Review $LOG_FILE"
    exit 2
fi
