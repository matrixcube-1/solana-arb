# v3.7 — pool universe, flashloan ceilings, inclusion rails

Scope: the six venues already wired end to end (Raydium V4 / CPMM / CLMM, Orca Whirlpool,
Meteora DLMM, PumpSwap). No new DEX, no new router decoder, no Durable Nonce.

## Test design (written before each production change)

| Lot | Behaviour proved | Test |
|---|---|---|
| Universe | Stage 1C keeps 600 mints, PumpSwap-priority first | `arb-graph-curator::v37_rank_expand_mints_caps_at_max_and_puts_pumpswap_priority_first` |
| Universe | 12 WSOL/USDC bridge pools curated | `arb-graph-curator` bridge test |
| Universe | 256 routes per mint keep every 2-hop pair of a 16-pool mint | `arb-b2b-engine::v37_route_cap_256_keeps_every_two_hop_pair_of_a_16_pool_mint` |
| Flashloan | Net after Kamino fee, signature fee, priority fee and tip at 100k / 300k / 500k / 2M USDC; threshold above achievable net rejects | `arb-b2b-engine::v37_usdc_flashloan_net_covers_all_fees_at_100k_300k_500k_2m` |
| Flashloan | TOML `max_borrow_wsol`, `max_borrow_usdc`, `min_net_profit_usdc` parse; `0` keeps legacy | `arb-config::v37_b2b_borrow_caps_and_usdc_floor_parse_from_toml_and_default_to_zero` |
| Flashloan | Dedicated caps reach the solver; invalid values fall back | `frankfurt_b2b_engine::v37_solver_cfg_uses_dedicated_borrow_caps_and_usdc_floor` |
| Flashloan | A 2M cap is still clamped to 99.5% of the live vault; drained vault = 0 | `frankfurt_b2b_engine::v37_configured_2m_usdc_cap_is_still_clamped_by_live_kamino_vault` |
| BlockRazor | `max_tps` 3 -> 334 ms, 25 -> 40 ms, clamped | `arb-config::v37_blockrazor_send_interval_follows_max_tps` |
| Leaders | `getLeaderSlots`: string slots, Frankfurt probe, `icmpReplied = false` = unknown | `arb-network::v37_parse_erpc_leader_slots_reads_string_slots_and_guards_icmp_replied` |
| Leaders | ERPC latency overrides the TCP probe only when replied | `arb-network::v37_erpc_rtts_override_tcp_probe_only_when_icmp_replied` |
| QUIC | Config defaults, fail-closed validation, never above 50 RPS | `arb-config::v37_erpc_swqos_config_defaults_and_fail_closed_validation` |
| QUIC | Region mapping, wire pre-check, connect fails closed without identity | `arb-network::erpc_swqos::tests::v37_*` |
| QUIC | Per-provider pacing of the mirrored `tx_br` | `frankfurt_b2b_engine::v37_tx_br_rail_plan_never_exceeds_either_provider_rate` |
| Config | Shipped Frankfurt example carries the v3.7 values and still passes `--check-only` | `frankfurt_b2b_engine::v37_shipped_frankfurt_example_carries_v37_universe_flashloan_and_rails` |
| Cleanup | Closed OKX V1 router no longer in the ShredStream filter | `arb-network::dex_program_filter_and_touches_work` |

## Not covered by tests (needs the Frankfurt server)

- Live QUIC handshake and delivery with the registered identity keypair.
- Live `getLeaderSlots` response from the ERPC edge endpoint.
- Real Kamino vault liquidity and route depth at 500k–2M USDC.
- Measured `landed_slot - detect_slot`.
