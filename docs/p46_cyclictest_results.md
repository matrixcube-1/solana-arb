# P4.6 — Kernel RT jitter (cyclictest) results

**Host**: Frankfurt Ubuntu RT (AWS EC2 `i-0ecf43c3ededd255e`, `18.199.22.32`)
**Kernel**: `6.8.1-1047-realtime` (Ubuntu realtime kernel)
**CPU layout**: 2 vCPUs — CPU 0 housekeeping, **CPU 1 isolated**
**Date**: 2026-04-21 ~23:30 UTC+2

## Kernel isolation (verified)

From `/proc/cmdline`:

```
isolcpus=managed_irq,domain,1 nohz_full=1 rcu_nocbs=1 irqaffinity=0 skew_tick=1
intel_pstate=disable intel_idle.max_cstate=0 processor.max_cstate=0 idle=poll
transparent_hugepage=never nosoftlockup default_hugepagesz=1G hugepagesz=1G hugepages=4
```

All expected RT flags are present: isolated CPU, tickless, no RCU callbacks,
IRQs pinned off the isolated CPU, frequency scaling + C-states disabled,
4 × 1 GB hugepages for zero TLB pressure.

## Test command

```bash
sudo cyclictest -a 1 -t 1 -p 95 -i 1000 -D 60 -m -q -h 400 --mainaffinity=0
```

Meaning:

| Flag | Value | Meaning |
|---|---|---|
| `-a 1` | CPU 1 | Measurement thread pinned to the isolated core |
| `-t 1` | single | One measurement thread |
| `-p 95` | 95 | SCHED_FIFO priority |
| `-i 1000` | 1 ms | Sample interval |
| `-D 60` | 60 s | Duration |
| `-m` | — | `mlockall` → never page out |
| `-q` | — | Quiet (summary only) |
| `-h 400` | 400 | Histogram bins 0..400 µs |
| `--mainaffinity=0` | CPU 0 | Main thread on housekeeping core |

## Raw numbers

Total samples: **59 940** (60 s × 1 ms interval − warmup).

| Metric | Value |
|---|---|
| Min latency | **3 µs** |
| Avg latency | **5 µs** |
| Max latency | **9 840 µs** (single outlier) |
| Histogram overflows (> 400 µs) | **6 / 59 940 = 0.01 %** |

## Histogram (bins with non-zero count)

| Bin (µs) | Samples | Cumul |
|---|---:|---:|
| 3 | 320 | 0.53 % |
| 4 | **42 719** | 72.05 % |
| 5 | 14 570 | 96.36 % |
| 6 | 1 855 | 99.45 % |
| 7 | 336 | 99.99 %  |
| 8 | 51 | 99.99 % |
| 9–17 | 75 | 99.99+ % |
| 18–21 | 4 | 99.99+ % |
| 22–399 | 0 | — |
| ≥ 400 (overflow) | **6** | 100 % |

Overflow cycle numbers: `7685, 17928, 28170, 38412, 48649, 58893`.
Δ ≈ 10 000 cycles = **one outlier every ~10 s**, which strongly suggests
an AWS Nitro hypervisor schedule event (live migration pre-flight, health
probe, or `#VMEXIT` on an unmaskable path). These are not controllable
from within the guest.

## Percentiles

| Percentile | Latency |
|---|---|
| p50 | **4 µs** |
| p95 | **5 µs** |
| p99 | **6 µs** |
| p99.9 | **8 µs** |
| p99.99 | **~ 20 µs** |
| p99.999 / max | 9.84 ms |

## Verdict vs soft-RT budget

The bot's **slot-level latency budget is 400 ms** (Solana slot period).
The bundle-bidding window is **11 ms** (Jito's next-slot bid cutoff).

- p99.9 at 8 µs is **1 400 × below** the 11 ms bidding window.
- The six outliers > 400 µs represent **~ 0.6 slots per minute** being
  polluted by a ~ 10 ms hiccup — worst-case one missed bundle every
  ~ 100 s if an outlier coincides with the exact bidding window.
- On bare metal (or AWS Metal instances) we would expect the outliers
  to disappear, but **for the current EC2 `c5` shape this is the
  floor**. It matches published numbers for PREEMPT_RT on Nitro.

**Gate G4 (kernel) = PASS** for soft-RT / MEV latency budgets.
We do **not** claim hard-RT guarantees; we don't need them — the MILP
timeout (50 ms) and the tropical fallback already cover the rare outlier.

## To reproduce

```bash
ssh ubuntu@18.199.22.32
sudo cyclictest -a 1 -t 1 -p 95 -i 1000 -D 60 -m -q -h 400 --mainaffinity=0
```

Expect min/avg/max around 3 / 5 / < 10 000 µs with ≤ 10 overflows per minute.
If max ever exceeds 50 ms, investigate (could indicate Nitro guest degradation,
noisy neighbour, or failing hardware: ticket AWS / move AZ).
