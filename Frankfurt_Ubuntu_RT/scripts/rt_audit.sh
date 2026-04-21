#!/bin/bash
# Deep RT/HFT audit for Frankfurt Ubuntu RT instance
set +e

echo "================= 1. HARDWARE / CPU ================="
echo "--- instance / EC2 type ---"
curl -s http://169.254.169.254/latest/meta-data/instance-type 2>/dev/null; echo
echo "--- CPU model / topology ---"
lscpu | grep -E 'Model name|Socket|Core|Thread|CPU\(s\)|NUMA|MHz|L1|L2|L3|Vulnerability|Flags' | head -25
echo "--- NUMA ---"
numactl --hardware 2>/dev/null || echo "(numactl missing)"
echo "--- DMI / board ---"
sudo dmidecode -s system-product-name 2>/dev/null
sudo dmidecode -s processor-version 2>/dev/null

echo "================= 2. KERNEL RT ================="
uname -a
echo "--- PREEMPT_RT markers ---"
cat /sys/kernel/realtime 2>/dev/null || echo "(no /sys/kernel/realtime)"
grep -E 'PREEMPT|RT' /boot/config-$(uname -r) 2>/dev/null | grep -E '^CONFIG_PREEMPT|^CONFIG_RT|^CONFIG_NO_HZ' | head -15
echo "--- boot cmdline ---"
cat /proc/cmdline

echo "================= 3. CPU ISOLATION / SCHED ================="
echo "--- isolated cpus ---"
cat /sys/devices/system/cpu/isolated 2>/dev/null
echo "--- nohz_full ---"
cat /sys/devices/system/cpu/nohz_full 2>/dev/null
echo "--- rcu_nocbs ---"
cat /sys/kernel/rcu_expedited 2>/dev/null
echo "--- CPU governor ---"
for c in /sys/devices/system/cpu/cpu*/cpufreq/scaling_governor; do echo "$c: $(cat $c)"; done | head -8
echo "--- current freq (MHz) ---"
grep -E 'cpu MHz' /proc/cpuinfo | awk '{s+=$4; n++} END {print "avg="s/n"  n="n}'
echo "--- c-states ---"
for s in /sys/devices/system/cpu/cpu0/cpuidle/state*/disable; do echo "$s: $(cat $s)"; done 2>/dev/null
echo "--- turbo ---"
cat /sys/devices/system/cpu/intel_pstate/no_turbo 2>/dev/null

echo "================= 4. INTERRUPTS / IRQ AFFINITY ================="
echo "--- IRQ distribution (top 5) ---"
cat /proc/interrupts | awk 'NR==1 || /eth|ens|enp|NVMe/' | head -20
echo "--- IRQ CPU-affinity (interesting ones) ---"
for f in /proc/irq/*/smp_affinity_list; do
  irq=$(echo $f | awk -F/ '{print $4}')
  n=$(cat /proc/irq/$irq/actions 2>/dev/null)
  if echo "$n" | grep -qE 'eth|ens|enp|nvme|virtio'; then
    echo "IRQ $irq ($n): cpus=$(cat $f)"
  fi
done | head -20

echo "================= 5. NIC TUNING ================="
NIC=$(ip -o -4 route show to default | awk '{print $5}')
echo "--- Primary NIC: $NIC ---"
ethtool -i $NIC 2>/dev/null | head -5
echo "--- ring buffers ---"
ethtool -g $NIC 2>/dev/null
echo "--- coalesce ---"
ethtool -c $NIC 2>/dev/null | head -15
echo "--- offloads ---"
ethtool -k $NIC 2>/dev/null | grep -E 'tcp-segmentation|generic-segmentation|receive-offload|busy'
echo "--- queues ---"
ls /sys/class/net/$NIC/queues/ 2>/dev/null
echo "--- RPS ---"
for q in /sys/class/net/$NIC/queues/rx-*/rps_cpus; do echo "$q: $(cat $q)"; done

echo "================= 6. NETWORK STACK ================="
sysctl -a 2>/dev/null | grep -E 'net.core.(rmem|wmem|netdev|busy)|net.ipv4.tcp_(congestion|low_latency|no_metrics|fastopen|notsent|rmem|wmem|mtu_probing|slow_start_after_idle|timestamps)' | sort

echo "================= 7. MEMORY / HUGEPAGES ================="
grep -E 'Huge|Mem' /proc/meminfo | head -10
cat /sys/kernel/mm/transparent_hugepage/enabled 2>/dev/null

echo "================= 8. ALLENHARK LATENCY (RELAY IP) ================="
echo "--- TCP/QUIC reachability 84.32.98.153:4433 ---"
for i in 1 2 3 4 5; do
  nc -zvw 2 84.32.98.153 4433 2>&1 | head -1
done
echo "--- ICMP ping relay (x10) ---"
ping -c 10 -i 0.2 -W 1 84.32.98.153 2>/dev/null | tail -4
echo "--- ICMP ping relay.allenhark.com (x10) ---"
ping -c 10 -i 0.2 -W 1 relay.allenhark.com 2>/dev/null | tail -4
echo "--- DNS resolution ---"
dig +short relay.allenhark.com 2>/dev/null
echo "--- traceroute (first 5 hops) ---"
traceroute -n -q 1 -w 1 -m 8 84.32.98.153 2>/dev/null | head -10

echo "================= 9. JITTER / LATENCY TEST ================="
echo "--- cyclictest (5s, if installed) ---"
if command -v cyclictest >/dev/null; then
  sudo cyclictest -D 5 -p 99 -i 200 -n -q -m 2>&1 | tail -6
else
  echo "(cyclictest not installed)"
fi

echo "================= 10. BUILD ARTIFACT ================="
ls -la /opt/solana-arb/target/debug/solana-arb 2>/dev/null | head -2
ls -la /opt/solana-arb/target/release/solana-arb 2>/dev/null | head -2
file /opt/solana-arb/target/debug/solana-arb 2>/dev/null

echo "================= END ================="
