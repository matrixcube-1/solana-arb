# AH15 — AllenHark Co-Location (TeraSwitch Frankfurt)

> Source: <https://allenhark.com/docs> §4 "Co-Location pour vraies
> performances 0.1 ms"

## Context

For the absolute lowest-latency submission path, AllenHark publishes a
co-location offering inside the **same TeraSwitch Frankfurt facility**
that hosts the Relay. In that mode, your bot reaches the relay over a
private, high-grade cross-connect rather than the public internet.

## Expected gains vs current setup

| Metric | Public internet (AWS r7i.xlarge) | TeraSwitch co-lo |
|---|---|---|
| Bot → relay RTT | **~0.1 ms** QUIC (best case) | **sub-100 µs** guaranteed |
| Jitter | ~0.01 ms typical, 10 ms AWS Nitro spikes | bounded (private lane) |
| Throughput | shared 100/1000 Mbps | dedicated 10 Gbps |
| HFT lane priority | none | yes (`Access aux lanes QUIC privées`) |
| Support | community | priority engineering |

## Trigger criteria

Only migrate once **all of the following** hold:

1. Phase P2.5 AllenHark Conformity ✅ (AH1–AH12 green).
2. 7 consecutive days of positive PnL via AWS Frankfurt (Gate G6).
3. Average winning tip ≥ 0.002 SOL — i.e. enough margin to afford the
   higher fixed costs of co-location.
4. Capital dedicated to the system ≥ 5 SOL.

Do **not** migrate earlier: AWS Frankfurt + QUIC is already sub-millisecond
— the incremental edge only matters once we are saturating opportunities.

## Migration checklist

1. Open a ticket via the AllenHark Discord with the subject
   `co-location request — Frankfurt`.
2. Request a cross-connect spec + monthly quote from TeraSwitch.
3. Provision a bare-metal box (recommended: AMD EPYC 9354P, 32 cores,
   NVMe, ECC) — Ubuntu 24.04 with the same PREEMPT_RT kernel we use today.
4. Mirror the Ansible/Terraform bootstrap from `Frankfurt_Ubuntu_RT/`
   scripts to reach parity with the AWS instance.
5. Update `config_frankfurt.toml`:
   - `allenhark.relay_ip` stays the same (same address inside the PoP).
   - `allenhark.prefer_ip_direct = true` (mandatory in co-lo).
   - `allenhark.keepalive_interval_ms = 3000` (unchanged).
   - `allenhark.idle_timeout_ms = 10000` (tighter; we never go idle on the
     private lane).
6. Dry-run 24 h on the new box before shifting traffic away from AWS.

## Non-goals for now

- We do **not** co-locate yet. AWS Frankfurt + QUIC + AllenHark gives us
  ≤ 0.8 ms RTT and is sufficient to validate the thesis.
- Co-location doubles/triples infra cost; break even only after the
  system ships ≥ 0.1 SOL/day net PnL.
