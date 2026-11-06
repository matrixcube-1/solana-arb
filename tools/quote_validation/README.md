# Exact-quote validation fixtures

`collect.py` builds the fixtures replayed by
`crates/arb-quote-exact/tests/mainnet_swaps.rs`:

1. one `getMultipleAccounts` (single slot S) for the pool, both vaults,
   the fee config and the ±4 tick/bin arrays (PDAs) around the price;
2. walk `getSignaturesForAddress(pool)` forward from S and take the first
   transaction whose **vault pre-balances equal the snapshot** — proof
   it executed on exactly the snapshotted state (same-slot reordering is
   rejected by this check);
3. keep it only if it has exactly one swap instruction of the venue
   program on that pool; record the vault deltas (pool-side amounts),
   direction, and the exact-in flag decoded from the instruction data.

```
python -m venv .venv && .venv/bin/pip install solders base58 requests
.venv/bin/python collect.py <venue> <pool> <n_cases> <outdir> <deadline_s>
# venue ∈ raydium_v4 raydium_cpmm raydium_clmm orca_whirlpool meteora_dlmm
# RPC: env RPC_URL (default https://api.mainnet-beta.solana.com)
```

Then copy `<outdir>/*.json` into
`crates/arb-quote-exact/tests/fixtures/mainnet/` and run
`cargo test -p arb-quote-exact -- --nocapture` for the per-venue tally.
