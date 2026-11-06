# RUNBOOK — solana-arb operations (pause / resume)

> **State: ACTIVE 2026-11-06 (evening).** Resumed — direct-CPI execution
> proven on fork, market-truth replay running. This is the operations
> runbook to stop the project cleanly and resume it later without
> re-discovering anything.
> Read it top to bottom on resume; §3 (kill procedure) is the first and
> last thing you run on the server, every session.
>
> Canonical overview: `README.md` · engineering internals:
> `docs/ARCHITECTURE.md` · work log: `STATUS.md` · fork PoC evidence:
> `docs/SURFPOOL_POC.md` · decision gates: `docs/VIABILITY.md` ·
> calibration procedure: `calibration/OPTUNA_PLAYBOOK.md`.

---

## 1. Project state snapshot (2026-11-06, ACTIVE)

|||
|---|---|
| Code | `main` @ `9972469` — GitHub authoritative, server in sync |
| Host | `185.191.119.28` (ubuntu) — repo `/home/ubuntu/solana-arb` |
| Processes | **Surfpool fork UP** (`systemd-run`, `127.0.0.1:8899`, upstream = eRPC edge) · holdout replay `--exact` running in background |
| Secrets | `/home/ubuntu/secrets.env` (600) : `ERPC_API_KEY`, `ERPC_EDGE_KEY`, `BLOCKRAZOR_API_KEY`, `SUBSTREAMS_API_TOKEN` — never commit |
| Wallet | `Exxw4d1vMsWAd7wqBPVZkfP3PnWv68m23cqXysaWhcEB` — keypair `/home/ubuntu/poc_kp.json` (PoC/fork ops) |
| Execution | **OKX router dead → `dex_cpi/` direct CPI, 5 venues proven on fork**; full flash cycle landed `5ZMiTZtFJ…` (synthetic edge) — `STATUS.md` |
| Model | `arb_pareto` t#23 locked (`calibration/VERDICT.txt`), params `~/optuna/WINNER_params.json` |
| Last milestone | Fork PoC COMPLETE: borrow→2 real CPI swaps→repay→tip atomic cycle + min_return revert proven (Raydium `SlippageExceeded 0x1e`) |
| Open question | **Market truth**: does a real executable edge exist → replay `--exact` on holdout tape (`~/replay_holdout_exact.json`) |

Verify running processes:

```bash
ssh -i ~/.ssh/fra_server ubuntu@185.191.119.28 \
  'ps aux | grep -E "surfpool|bin/replay|solana-arb" | grep -v grep'
```

---

## 2. Secrets inventory (names only — never values, never commit)

All secrets live in `/home/ubuntu/secrets.env` (mode `600`) on the host;
configs carry `{ENV_VAR}` placeholders expanded at boot. Nothing below is
in git and nothing should ever be.

| Variable | Consumed by | Endpoint |
|---|---|---|
| `ERPC_API_KEY` | Yellowstone Geyser gRPC (market data) | `grpc-fra1-1.erpc.global` |
| `ERPC_EDGE_KEY` | Edge JSON-RPC — `?api-key=` query param | `edge.erpc.global` |
| `BLOCKRAZOR_API_KEY` | `apikey` header on submit | `frankfurt.solana.blockrazor.io` |
| `SOLANA_KEYPAIR` | Payer/signer — **file**, not env | `/etc/solana-arb/keypair.json` |
| `RESTIC_REPOSITORY` | eRPC off-site backup backend | `rest:https://user-api.erpc.global/v3/storage/restic/` |
| `RESTIC_PASSWORD` | restic repo encryption key (generated, in `restic.env`) | — |

The keypair signs real transactions for wallet `Exxw4d…WhcEB` holding
~0.12 real SOL — treat it as a hot wallet with real funds, however small.

**Restic credentials** live in `/home/ubuntu/restic.env` (mode `600`),
containing the full `RESTIC_REPOSITORY` URL (access-key-id + secret
embedded) and a generated `RESTIC_PASSWORD`. Both are required to read
the backup — losing them loses it. The same file is itself included in
the backup snapshot. **Do not commit it** — see §4b for the encrypted
recovery option.

---

## 4b. Off-site backup — eRPC restic storage (10 GB)

Restic binary: `/home/ubuntu/bin/restic` (v0.18.0, static). Repo
already initialized — **verified** `restic check` = no errors.

**Snapshots (2026-11-06, ~3.84 GiB total):**
- `c5d460ee` — data: `substreams/` tapes, `optuna/` (optuna_arb.db),
  `logs/`, `secrets.env`, `restic.env`, `solana-arb/` source incl.
  `decimals_store.tsv`, release binary `target/release/solana-arb`.
  **`target/` excluded** (rebuildable).
- `892401f8` — `/etc/solana-arb/keypair.json` (hot wallet, now empty).
- `71d25937` — new-host pack: `.cargo/` toolchain+registry,
  `optuna_env` venv, `.ssh/authorized_keys`, `bin/`, `.local/`,
  dotfiles + `.bash_history`, `/tmp/arb_poc*.log` forensic logs.

```bash
source /home/ubuntu/restic.env      # never echo this file
~/bin/restic snapshots              # list
~/bin/restic backup /home/ubuntu/substreams /home/ubuntu/optuna \
  /home/ubuntu/logs /home/ubuntu/secrets.env /home/ubuntu/restic.env \
  /home/ubuntu/solana-arb --exclude=target   # incremental, ~2 min
~/bin/restic check                  # integrity (metadata)
# restore on a cold host: restic restore c5d460ee --target /restore
```

10 GB quota: ~3.6 GiB used → room for ~20+ incremental snapshots.
Prune policy when approaching quota: `restic forget --keep-last 5 --prune`.

### Cold-host bootstrap (old server destroyed 2026-11-06)

Provision: Ubuntu 24.04 x86_64, `rustup` + `build-essential cmake
pkg-config libssl-dev`, Python 3.12+, git. Then:

```bash
# 1. restic binary + credentials (from restic.env.gpg or operator copy)
mkdir -p ~/bin && curl -sL -o /tmp/r.bz2 \
  https://github.com/restic/restic/releases/download/v0.18.0/restic_0.18.0_linux_amd64.bz2 \
  && bunzip2 -c /tmp/r.bz2 > ~/bin/restic && chmod +x ~/bin/restic
gpg -d restic.env.gpg > ~/restic.env && chmod 600 ~/restic.env && source ~/restic.env

# 2. restore data → recreates /home/ubuntu/{substreams,optuna,logs,
#    secrets.env,restic.env,solana-arb} + /etc/solana-arb/keypair.json
#    + toolchain/venv/dotfiles/forensic-logs (3rd snapshot)
~/bin/restic restore c5d460ee --target /
~/bin/restic restore 892401f8 --target /
~/bin/restic restore 71d25937 --target /
chmod 600 ~/secrets.env ~/restic.env

# 3. code + build (snapshot already carries a working binary)
git clone <this repo> ~/solana-arb && cd ~/solana-arb
cargo build --release --features solana   # flag REQUIRED (§5.3)
```

**Restoring credentials**: the restic access key is the single point of
failure for this backup. Three recovery paths exist:
1. `/home/ubuntu/restic.env` (mode 600) — host copy
2. Inside snapshot `c5d460ee` itself — needs the keys to open (circular)
3. **`restic.env.gpg` committed in this repo** — AES256, decrypt with:
   `gpg -d restic.env.gpg > /home/ubuntu/restic.env && chmod 600 /home/ubuntu/restic.env`
   using the operator-held passphrase (32-char, shown once 2026-11-06 —
   stored by the operator in the password manager).
**Never commit the plaintext `restic.env`** — only the `.gpg`.

---

## 3. Kill procedure — do FIRST on resume, LAST before leaving

```bash
pkill -f 'solana-arb/target'
pkill -f fork_shim
pkill -f 'bin/replay'
systemctl stop surfpool-fork 2>/dev/null || pkill -f surfpool
pkill -f 'optuna\|replay_driver\|chain_'
# then verify — count MUST be 0:
ps aux | grep -E 'solana-arb|surfpool|optuna|fork_shim|replay' | grep -v grep | wc -l
```

> ⚠️ **An orphaned bot once burned edge credits all night.** `pkill` is
> not enough — the verify step is mandatory, every time, no exceptions.
> If the count is not 0, kill by PID and re-verify.

---

## 4. Credit management (eRPC edge)

- **`getMultipleAccounts` = 420 credits/call** — the most expensive call
  in the system. Anything that batch-fetches accounts (decimals oracle,
  fork lazy-fetch, vault poller fallback) burns budget fast.
- **`decimals_store.tsv`** (bot cwd on the server) persists resolved
  mint→decimals mappings across boots (commit `bc08013`). **Back it up
  before wiping the workspace** — without it every boot re-fetches the
  whole mint universe through the edge at 420 credits/call.
- **Budget rule:** check the eRPC dashboard **daily** during any campaign
  (PoC, calibration, live). An unexplained `401` is probably **quota
  exhaustion, not key rotation** — check the dashboard before touching
  keys. See `docs/2026-11-06_INCIDENT_REPORT.md` for the 29M-credit
  incident anatomy.

---

## 5. Resume checklist (ordered)

1. **Secrets + edge health** — `source /home/ubuntu/secrets.env` exists,
   then `curl "https://edge.erpc.global?api-key=$ERPC_EDGE_KEY"` with a
   `getHealth` body → expect HTTP 200.
2. **Sync code** — `cd /home/ubuntu/solana-arb && git pull` (or apply
   the latest git bundle if HTTPS fetch has no credentials).
3. **Build** — `/home/ubuntu/.cargo/bin/cargo build --release
   --features solana`. The flag is **REQUIRED**: omitting it silently
   turns `compile_and_sign_real` into a stub — the binary boots fine but
   can never produce a signed TX (this exact miss blocked PoC stage 4).
4. **Decimals store** — confirm `decimals_store.tsv` is present in the
   bot cwd (§4). On a wiped/cold host, `cp decimals_store.seed.tsv
   decimals_store.tsv` restores the 249-mint seed committed in git
   (~105K credits of re-fetch avoided).
   **PoC artifacts in git** — `config_poc_fork.toml` (exact fork config),
   `tools/fork_shim.py` (Jito→fork shim with skipPreflight injection) and
   `tools/run_poc.sh` (detached launcher) are committed — reproduction
   needs no archaeology.
5. **Choose the rung** — cheapest proof first, never skip a rung:
   `replay` (offline tape, free) → **fork PoC** (surfpool + shim, §6) →
   **dry-run live** (real Geyser, `[DRY]` logs) → **canary** (real TX,
   tiny size).
6. **Read `docs/VIABILITY.md` decision gates BEFORE spending compute** —
   the gates decide whether the next paid action (fork credits, EPYC
   provision, canary SOL) is justified at all.

---

## 6. Fork PoC procedure

Full detail lives in **`docs/SURFPOOL_POC.md`** (setup, shim, config
deltas, evidence chain, quirks). Operational launch pattern — SSH drops
kill inline launches, so always use a launcher script + `setsid` +
`disown`:

```bash
setsid /home/ubuntu/run_poc.sh > /tmp/arb_poc.log 2>&1 < /dev/null &
disown
```

Never launch `surfpool`, `fork_shim.py`, or the bot directly on an
interactive SSH line — the process dies with the session and, worse, a
half-dead pipeline can leave one component orphaned and billing (§3).

---

## 7. Monitoring

Structured log tags, by pipeline stage:

| Tag | Stage | Healthy signal |
|---|---|---|
| `[VAULT]` | Geyser vault feed (ingestion) | `balances applied`, growing count |
| `[BRAIN]` | oracle / MILP (detection) | candidates/tick, `cycles_selected`, scan ms |
| `[GATE]` | risk gates | `NOGO` + reason — high NOGO rate on phantoms is **correct** |
| `[ALT]` / `[TX]` | compile / simulate / submit | `tx_plan` sizes, simulate `err: null` |
| `[DECIMALS]` | decimals oracle / store | unresolved count trending to 0; store hits |

Telemetry one-liner:

```bash
tail -F /tmp/arb_poc.log | grep -E 'GATE|TX|simulate'
```

---

## 8. Known pitfalls index

Full post-mortem: **`docs/2026-11-06_INCIDENT_REPORT.md`**. Headlines:

- **Synthetic blockhash → `skipPreflight`** — fork `getLatestBlockhash`
  returns `SURFNETxSAFEHASH…`; the shim must inject `skipPreflight=true`
  on `sendTransaction`. **Never** acceptable on mainnet.
- **Fork datasource dies when edge quota empties** — lazy-fetch pulls
  mainnet state at 420 credits/account; a quota-exhausted fork silently
  stops resolving new accounts.
- **Orphan risk** — an unverified `pkill` once left a bot running all
  night; §3 verify step is mandatory.
- **GP sampler needs `torch`** — `GPSampler` fails lazily at fit time;
  install torch before use or don't use it (`OPTUNA_PLAYBOOK.md` §3/P6).
- **Timeout-env ordering** — env vars must precede `timeout` in wrapper
  commands or the child runs unbounded (see incident report).

---

## 9. 5M-block campaign gate

**DO NOT provision the 32-core EPYC box** until `docs/VIABILITY.md` gates
1–3 pass. The 60k-slot campaign locked a model; the 5M campaign is a
paid compute commitment that is only justified once viability is
demonstrated on the fork/live rungs.

When the gates pass, the full procedure — tape slicing, worker sizing,
eval density, storage backend (SQLite→PostgreSQL), monitoring — is
`calibration/OPTUNA_PLAYBOOK.md` §9.

---

*Work log: `STATUS.md` · doc index: `docs/INDEX.md` · last code commit:
`bc08013` (persistent decimals store).*
