# OKX Pallas (`dex-solana-binary`) — Turnkey Host Deployment & Gate T1 Runbook

Production deployment kit and Gate T1 verification harness for running OKX's local Solana DEX aggregator binary ([`github.com/okx/dex-solana-binary`](https://github.com/okx/dex-solana-binary)) strictly on loopback (`127.0.0.1`) alongside `solana-arb`.

> **Security & Network Invariants**
> - **Zero Raw Secrets in Repo:** Only placeholder templates (`secrets.env.example`, `pallas.env.example`) live in git. Populate real credentials exclusively in `/etc/pallas/secrets.env` (`chmod 600`, `root:root`).
> - **Loopback-Only Binding:** Both HTTP servers bind to `127.0.0.1` (`8080/tcp` and `9100/tcp`), with UFW denying external ingress.
> - **Out-of-Scope Host Guard:** Never contact live Hoolink production server 104.238.181.77 (strictly out-of-scope — DO NOT TOUCH); `install_host.sh`, `healthcheck.sh`, and `t1_smoke_test.py` all fail closed if `104.238.181.77` is configured.

---

## 1. Two-Port Server Architecture (`okx/dex-solana-binary`)

Local Pallas runs **two separate HTTP servers** configured via `PORT` and `METRICS_PORT`:

| Server | Env Var | Default Bind | Endpoints | Purpose |
| :--- | :--- | :--- | :--- | :--- |
| **Business API** | `PORT` | `127.0.0.1:8080` | `POST /swap-instruction`<br>`POST /swap`<br>`GET /program-id-to-label`<br>`POST /evict-pools` *(1..=1000 addrs)* | Route quoting + decomposed CPI/TX instruction generation, venue map, runtime pool denylist eviction. **NO `/quote` endpoint exists!** |
| **Ops & Metrics** | `METRICS_PORT` | `127.0.0.1:9100` | `GET /health`<br>`GET /ready` *(`200` ready / `503` warming)*<br>`GET /status`<br>`GET /metrics` | Process liveness, Yellowstone gRPC + pool cache sync gate, `contextSlot`/pool count status, Prometheus metrics. |

---

## 2. Host Provisioning & Service Startup (Ubuntu)

1. **Run idempotent host installer** (creates system user `pallas`, `/opt/pallas/{bin,data,logs}`, `/etc/pallas`, systemd unit `pallas.service`, and UFW rules):
   ```bash
   sudo PALLAS_BINARY_SRC=/path/to/dex-solana ./install_host.sh
   ```
   *(If `PALLAS_BINARY_SRC` is omitted during initial staging, copy the verified `dex-solana` binary later to `/opt/pallas/bin/dex-solana` with `chmod 0755`.)*

2. **Populate secrets & runtime config** (never commit or echo):
   ```bash
   sudo chmod 600 /etc/pallas/secrets.env
   sudo editor /etc/pallas/secrets.env   # Set OKX_API_KEY, OKX_SECRET_KEY, OKX_PASSPHRASE, ERPC_*
   sudo editor /etc/pallas/pallas.env    # Set regional <ERPC_RPC_HOST> and <ERPC_GRPC_HOST>
   ```

3. **Start daemon & verify readiness**:
   ```bash
   sudo systemctl enable --now pallas.service
   sudo systemctl status pallas.service --no-pager
   /opt/pallas/bin/healthcheck.sh
   ```
   `healthcheck.sh` exits non-zero if `:9100/health`, `:9100/ready` (`503` while pool cache warms up), or `:9100/status` fails, and automatically masks any `api-key=`, `apikey=`, `token=`, or `secret=` substrings before printing.

---

## 3. Verified `POST /swap-instruction` Contract (`127.0.0.1:8080`)

### Request JSON
```json
{
  "fromTokenAddress": "So11111111111111111111111111111111111111112",
  "toTokenAddress": "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v",
  "amount": "200000000",
  "userWalletAddress": "<BASE58_PAYER_PUBKEY>",
  "slippagePercent": "0.5",
  "enableCyclicArbitrage": false,
  "executionMode": "singleTx",
  "useOkxSa": false
}
```

- **`amount`**: Must be a **decimal string** (`"200000000"`). On multi-leg cascade Leg 2 (`executionMode: "maxIn"`), pass `"18446744073709551615"` (`u64::MAX`) so the on-chain router sweeps the actual realized token balance from Leg 1.
- **`slippagePercent`**: Percentage decimal string (`"0.5"` = 0.5% = 50 bps; `"0.01"` = 1 bp).
- **`enableCyclicArbitrage`**: Must be `true` whenever `fromTokenAddress == toTokenAddress` (cyclic `SOL -> ... -> SOL`).
- **`useOkxSa`**: When `false`, caller **must** pre-create user ATAs (`CreateIdempotent` with owning SPL Token / Token-2022 program) for intermediate mints.
- **Canonical JUP Mint**: Always use `JUPyiwrYJFskUPiHa7hkeR8VUtAeFoSYbKedZNsDvCN` (never `JUP6LkbZbjS1jKKwapdHNy74zcZ3tLUZoi5QNyVTaV4`, which is the Jupiter v6 Program ID).
- **Consume `instructionLists` Verbatim**: Never hand-encode `swap_tob_v3` (`disc = 0x0ebf2cf68ee1e09d`); always consume `programId`, `accounts`, and `data` directly from `data.instructionLists`.

---

## 4. Mandatory Gate T1 Procedure (Before Any Live Use)

Gate T1 is a strict **fail-closed** readiness gate. Do **not** wire or enable live Pallas execution until all 4 steps pass:

### Step 1 — Offline Harness Self-Test (CI / Pre-Deploy)
Validates request/response schemas, `redact()`, `503` warming handling, `code != "0"` rejection, and fail-closed rejection of closed V1 router `6m2CDdhRgxpH4WjvdzxAYbGxwdGUz5MziiL5jek2kBma` against ephemeral loopback mocks:
```bash
python3 /opt/pallas/bin/t1_smoke_test.py --self-test
```

### Step 2 — Local Daemon HTTP Smoke (`SOL->USDC` + Cyclic `SOL->SOL maxIn`)
```bash
/opt/pallas/bin/healthcheck.sh
python3 /opt/pallas/bin/t1_smoke_test.py --wallet <PAYER_PUBKEY>
```
Confirms `:9100/health` + `:9100/ready` return `200`, both `singleTx` and `maxIn` (`"18446744073709551615"`) envelopes return `code == "0"`, `int(toTokenAmount) > 0`, `contextSlot > 0`, and **zero** instructions reference dead router `6m2CDdhRgxpH4WjvdzxAYbGxwdGUz5MziiL5jek2kBma`.

### Step 3 — Verify `instructionLists[i].programId` Is Executable on Mainnet
Legacy OKX V1 router `6m2CDdhRgxpH4WjvdzxAYbGxwdGUz5MziiL5jek2kBma` had its `programdata` closed on mainnet. For **every** `routerProgramId` reported by Step 2 (e.g. `proVF4pMXVaYqmy4NjniPh4pqKNfMmsihgd4wdkCX3u`), verify on mainnet RPC that the program is `executable: true` AND its upgradeable loader `programdata` account is live and populated:
```bash
solana account <ROUTER_PROGRAM_ID> --url https://<ERPC_RPC_HOST>/?api-key=${ERPC_API_KEY}
```
Confirm `Executable: true` and that `solana program show <ROUTER_PROGRAM_ID>` displays an active `ProgramData Address` with non-zero byte length (not closed).

### Step 4 — Mainnet `simulateTransaction` Gate
Assemble an unsigned V0 transaction from `data.instructionLists` + `data.addressLookupTableAddresses` (respecting `active_from_slot = extend_slot + 1` on newly extended ALTs) and execute `simulateTransaction` with:
- `sigVerify: false`, `replaceRecentBlockhash: true`, `encoding: "base64"`
- `minContextSlot: data.contextSlot`

Require `value.err == null`, `unitsConsumed < compute_unit_limit`, and positive net lamport/token balance verification before setting `execution.dry_run = false`.

---

## 5. Secret Rotation Procedure

1. Generate replacement credentials in OKX Web3 Portal (`OKX_API_KEY`, `OKX_SECRET_KEY`, `OKX_PASSPHRASE`) and/or eRPC dashboard (`ERPC_API_KEY`, `ERPC_EDGE_KEY`, `ERPC_GRPC_TOKEN`).
2. Update `/etc/pallas/secrets.env` atomically as `root` and verify mode `0600`:
   ```bash
   sudo chmod 600 /etc/pallas/secrets.env
   sudo chown root:root /etc/pallas/secrets.env
   ```
3. Restart Pallas and re-run Gate T1 readiness checks:
   ```bash
   sudo systemctl restart pallas.service
   /opt/pallas/bin/healthcheck.sh
   python3 /opt/pallas/bin/t1_smoke_test.py --wallet <PAYER_PUBKEY>
   ```
4. Revoke the old API keys at the upstream provider only after `/ready` returns `200` and `t1_smoke_test.py` passes.

---

## 6. `ANNEXE_MIGRATION_PALLAS.pdf` Errata (Do NOT Follow PDF Specs)

`ANNEXE_MIGRATION_PALLAS.pdf` contains fatal specification errors verified against `github.com/okx/dex-solana-binary` and `solana-arb`. Always follow this directory's contracts instead:

| Errata ID | `ANNEXE_MIGRATION_PALLAS.pdf` Claim (WRONG) | Verified Ground Truth (CORRECT) |
| :--- | :--- | :--- |
| **`A2-P01`** | Probes `/health`, `/ready`, `/status` on `:8080`. | Ops endpoints live on **`METRICS_PORT` (`127.0.0.1:9100`)**. Port `:8080` returns `404`. |
| **`A2-P02`** | Calls `POST :8080/quote` for candidate screening. | **NO `/quote` endpoint exists** on `dex-solana-binary` (`404`). Use `POST :8080/swap-instruction` for both quote (`routerResult`) and instructions (`instructionLists`). |
| **`A2-P03`** | Sends Jupiter-style fields: `inputMint`/`input_mint`, `outputMint`/`output_mint`, integer `amount: 100000000`, `slippageBps: 50`, `allowed_pools`, omitting `userWalletAddress`. | Fails with `400`. Must send `fromTokenAddress`, `toTokenAddress`, **string** `amount`, required `userWalletAddress`, **string** `slippagePercent`, `enableCyclicArbitrage`, `executionMode`, `useOkxSa`. |
| **`A2-P04`** | Reads top-level `resp["instructions"]` and `resp["outAmount"]`. | Envelope is `{"code":"0","msg":"","data":{"routerResult":{"toTokenAmount":"..."},"instructionLists":[...],"addressLookupTableAddresses":[...],"contextSlot":...}}`. |
| **`A2-P05`** | Configures `JUP6LkbZbjS1jKKwapdHNy74zcZ3tLUZoi5QNyVTaV4` as JUP mint and `MeteoraDLDDUv0...` as MET mint. | `JUP6Lkb...` is the **Jupiter v6 Program ID**; real JUP mint is `JUPyiwrYJFskUPiHa7hkeR8VUtAeFoSYbKedZNsDvCN`. `MeteoraDLDDUv0...` contains `'0'` (invalid base58). |
| **`A2-P06`** | Appends `/sendTransaction` to Blockrazor `endpoint`, calls `GET /tipAccounts`, and rounds SOL `ceil()` before `/ 1e9`. | `BlockrazorClient` appends `/sendTransaction` internally (use host root), uses `GET /getTipAccounts` + `POST /health`, and flashloan fees must `ceil()` in integer lamports. |
| **`A2-P07`** | References non-existent files (`risk_mgr.rs`, `revert.rs`, `alt.rs`, `prom.rs`, etc.) and fake TOML sections (`[quote_exact]`, `[mlofi]`). | Use actual workspace paths (`arb-gate/src/risk_manager.rs`, `arb-executor/src/alt_manager.rs`, `arb-metrics/src/lib.rs`, `arb-config/src/lib.rs`). |
