#!/usr/bin/env python3
"""Gate T1 smoke test & offline contract verifier for OKX Pallas (dex-solana-binary).

Python 3 standard library ONLY. Zero raw secrets.

Verified Pallas Contract:
  - Ops & Metrics API (`METRICS_PORT`, default `http://127.0.0.1:9100`):
      GET /health  -> 200 OK
      GET /ready   -> 200 OK (ready) | 503 (warming)
      GET /status  -> 200 OK
  - Business API (`PORT`, default `http://127.0.0.1:8080`):
      POST /swap-instruction (NO /quote endpoint exists!)
      Request JSON:
        fromTokenAddress (str, base58 32-byte mint)
        toTokenAddress   (str, base58 32-byte mint)
        amount           (str, decimal u64; "18446744073709551615" with executionMode=="maxIn")
        userWalletAddress(str, base58 32-byte pubkey, required)
        slippagePercent  (str, percentage e.g. "0.5" = 50 bps)
        enableCyclicArbitrage (bool; MUST be True when fromTokenAddress == toTokenAddress)
        executionMode    ("singleTx" | "tokenLedger" | "maxIn")
        useOkxSa         (bool)
      Response JSON envelope:
        {"code": "0", "msg": "", "data": {
            "routerResult": {"fromTokenAmount": "...", "toTokenAmount": "...", "dexRouterList": [...]},
            "instructionLists": [{"programId": "...", "accounts": [{"pubkey": "...", "isSigner": bool, "isWritable": bool}], "data": "..."}],
            "addressLookupTableAddresses": [...],
            "contextSlot": <int>
        }}
  - Fail-closed rejection if dead OKX V1 router `6m2CDdhRgxpH4WjvdzxAYbGxwdGUz5MziiL5jek2kBma`
    appears anywhere in `instructionLists`.
"""

from __future__ import annotations

import argparse
import http.server
import json
import os
import re
import sys
import threading
import urllib.error
import urllib.parse
import urllib.request
from dataclasses import dataclass
from typing import Any, Callable

# --- Verified Mainnet Constants ---
WSOL_MINT = "So11111111111111111111111111111111111111112"
USDC_MINT = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v"
JUP_MINT = "JUPyiwrYJFskUPiHa7hkeR8VUtAeFoSYbKedZNsDvCN"

# Known non-mint program IDs / dead routers that MUST be rejected (fail closed)
JUPITER_V6_PROGRAM_ID = "JUP6LkbZbjS1jKKwapdHNy74zcZ3tLUZoi5QNyVTaV4"
DEAD_OKX_V1_ROUTER_PROGRAM = "6m2CDdhRgxpH4WjvdzxAYbGxwdGUz5MziiL5jek2kBma"
DEAD_ROUTER_PROGRAMS = frozenset({DEAD_OKX_V1_ROUTER_PROGRAM})
NON_MINT_PROGRAM_IDS = frozenset({JUPITER_V6_PROGRAM_ID, DEAD_OKX_V1_ROUTER_PROGRAM})

# Active OKX router example program ID used ONLY in offline --self-test mocks
MOCK_ACTIVE_OKX_ROUTER_PROGRAM = "proVF4pMXVaYqmy4NjniPh4pqKNfMmsihgd4wdkCX3u"

U64_MAX = (1 << 64) - 1
U64_MAX_STR = "18446744073709551615"
VALID_EXECUTION_MODES = frozenset({"singleTx", "tokenLedger", "maxIn"})
FORBIDDEN_JUPITER_FIELDS = frozenset(
    {
        "inputMint",
        "outputMint",
        "input_mint",
        "output_mint",
        "slippageBps",
        "slippage_bps",
        "allowed_pools",
        "allowedPools",
    }
)
FORBIDDEN_HOSTS = frozenset({"104.238.181.77"})

_B58_ALPHABET = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz"
_B58_MAP = {ch: idx for idx, ch in enumerate(_B58_ALPHABET)}

# Credential scrubbing patterns (URL query params, headers, key=value pairs, basic auth)
_BASIC_AUTH_RE = re.compile(r"(://[^:/@\s]+:)([^@\s]+)(@)")
_SECRET_KV_RE = re.compile(
    r"(?i)\b("
    r"api[-_]?key|apikey|x[-_]?api[-_]?key|"
    r"access[-_]?token|auth[-_]?token|x[-_]?token|token|"
    r"secret[-_]?key|secret|passphrase|password"
    r")"
    r"(\s*[=:]\s*[\"']?)"
    r"([^\"'&\s,;)\]}]+)"
)


class PallasSmokeError(RuntimeError):
    """Base fail-closed error for Gate T1 validation."""


class SchemaValidationError(PallasSmokeError):
    """Raised when request or response schema violates verified Pallas spec."""


class ReadinessWarmingError(PallasSmokeError):
    """Raised when Pallas /ready returns HTTP 503 (warming up)."""


class EnvelopeCodeError(PallasSmokeError):
    """Raised when Pallas envelope returns code != '0'."""


class DeadRouterProgramError(PallasSmokeError):
    """Raised when closed OKX V1 router program 6m2CDdhR... is emitted."""


def redact(text: str) -> str:
    """Mask api-key=, apikey=, token=, secret=, passphrase=, and basic-auth credentials."""
    if not text:
        return text
    scrubbed = _BASIC_AUTH_RE.sub(r"\1<REDACTED>\3", str(text))
    scrubbed = _SECRET_KV_RE.sub(r"\1\2<REDACTED>", scrubbed)
    return scrubbed


def encode_base58(raw: bytes) -> str:
    """Encode raw bytes to Solana Base58."""
    leading_zeros = 0
    for b in raw:
        if b == 0:
            leading_zeros += 1
        else:
            break
    num = int.from_bytes(raw, "big")
    chars: list[str] = []
    while num > 0:
        num, rem = divmod(num, 58)
        chars.append(_B58_ALPHABET[rem])
    return ("1" * leading_zeros) + "".join(reversed(chars))


def validate_solana_pubkey(addr: Any, field_name: str) -> str:
    """Validate that `addr` is a canonical Base58-encoded 32-byte Solana pubkey."""
    if not isinstance(addr, str) or not addr:
        raise SchemaValidationError(f"{field_name} must be a non-empty base58 string")
    leading_ones = 0
    for ch in addr:
        if ch == "1":
            leading_ones += 1
        else:
            break
    num = 0
    for ch in addr:
        idx = _B58_MAP.get(ch)
        if idx is None:
            raise SchemaValidationError(
                f"{field_name} contains invalid base58 char {ch!r}: {redact(addr)}"
            )
        num = num * 58 + idx
    body = b"" if num == 0 else num.to_bytes((num.bit_length() + 7) // 8, "big")
    raw = (b"\x00" * leading_ones) + body
    if len(raw) != 32:
        raise SchemaValidationError(
            f"{field_name} must decode to exactly 32 bytes (got {len(raw)}): {redact(addr)}"
        )
    return addr


def assert_allowed_url(url: str) -> None:
    """Refuse forbidden hosts (104.238.181.77) and invalid URL schemes."""
    parsed = urllib.parse.urlparse(url)
    if parsed.scheme not in ("http", "https"):
        raise PallasSmokeError(f"Unsupported URL scheme in {redact(url)}")
    host = (parsed.hostname or "").strip().lower()
    if not host:
        raise PallasSmokeError(f"Missing hostname in {redact(url)}")
    if host in FORBIDDEN_HOSTS:
        raise PallasSmokeError(f"Refusing to contact forbidden host {host}")


def build_swap_instruction_request(
    *,
    from_token: str,
    to_token: str,
    amount: str,
    user_wallet: str,
    slippage_percent: str = "0.5",
    enable_cyclic_arbitrage: bool = False,
    execution_mode: str = "singleTx",
    use_okx_sa: bool = False,
    dex_ids: str | None = None,
    direct_route: bool | None = None,
) -> dict[str, Any]:
    """Construct and strictly validate a Pallas POST /swap-instruction payload."""
    payload: dict[str, Any] = {
        "fromTokenAddress": from_token,
        "toTokenAddress": to_token,
        "amount": amount,
        "userWalletAddress": user_wallet,
        "slippagePercent": slippage_percent,
        "enableCyclicArbitrage": enable_cyclic_arbitrage,
        "executionMode": execution_mode,
        "useOkxSa": use_okx_sa,
    }
    if dex_ids is not None:
        payload["dexIds"] = dex_ids
    if direct_route is not None:
        payload["directRoute"] = direct_route
    validate_swap_instruction_request(payload)
    return payload


def validate_swap_instruction_request(payload: Any) -> None:
    """Validate outbound/inbound POST /swap-instruction JSON against okx/dex-solana-binary."""
    if not isinstance(payload, dict):
        raise SchemaValidationError("Request payload must be a JSON object")

    bad_fields = FORBIDDEN_JUPITER_FIELDS.intersection(payload.keys())
    if bad_fields:
        raise SchemaValidationError(
            f"Forbidden Jupiter-style fields present (ANNEXE errata A2-P03): {sorted(bad_fields)}"
        )

    from_mint = validate_solana_pubkey(payload.get("fromTokenAddress"), "fromTokenAddress")
    to_mint = validate_solana_pubkey(payload.get("toTokenAddress"), "toTokenAddress")
    if from_mint in NON_MINT_PROGRAM_IDS:
        raise SchemaValidationError(
            f"fromTokenAddress {from_mint} is a program ID, not an SPL token mint (use {JUP_MINT} for JUP)"
        )
    if to_mint in NON_MINT_PROGRAM_IDS:
        raise SchemaValidationError(
            f"toTokenAddress {to_mint} is a program ID, not an SPL token mint (use {JUP_MINT} for JUP)"
        )

    validate_solana_pubkey(payload.get("userWalletAddress"), "userWalletAddress")

    amount = payload.get("amount")
    if type(amount) is not str or not amount.isascii() or not amount.isdecimal():
        raise SchemaValidationError(
            f"amount must be a decimal string (got {type(amount).__name__}: {amount!r})"
        )
    amount_int = int(amount)
    if amount_int <= 0 or amount_int > U64_MAX:
        raise SchemaValidationError(f"amount out of u64 range 1..={U64_MAX}: {amount}")

    slippage = payload.get("slippagePercent")
    if type(slippage) is not str or not slippage.strip():
        raise SchemaValidationError(
            f"slippagePercent must be a percentage string like '0.5' (got {type(slippage).__name__})"
        )
    try:
        slip_val = float(slippage)
    except ValueError as exc:
        raise SchemaValidationError(f"slippagePercent is not a valid decimal string: {slippage!r}") from exc
    if not (0.0 < slip_val <= 50.0):
        raise SchemaValidationError(f"slippagePercent must be in (0, 50]: {slippage!r}")

    cyclic = payload.get("enableCyclicArbitrage")
    if type(cyclic) is not bool:
        raise SchemaValidationError("enableCyclicArbitrage must be a boolean")
    if from_mint == to_mint and not cyclic:
        raise SchemaValidationError(
            "enableCyclicArbitrage must be True when fromTokenAddress == toTokenAddress"
        )

    exec_mode = payload.get("executionMode")
    if type(exec_mode) is not str or exec_mode not in VALID_EXECUTION_MODES:
        raise SchemaValidationError(
            f"executionMode must be one of {sorted(VALID_EXECUTION_MODES)} (got {exec_mode!r})"
        )

    use_sa = payload.get("useOkxSa")
    if type(use_sa) is not bool:
        raise SchemaValidationError("useOkxSa must be a boolean")

    if "dexIds" in payload and type(payload["dexIds"]) is not str:
        raise SchemaValidationError("dexIds must be a comma-separated string when provided")
    if "directRoute" in payload and type(payload["directRoute"]) is not bool:
        raise SchemaValidationError("directRoute must be a boolean when provided")


@dataclass(frozen=True)
class ParsedSwapInstructionResult:
    from_token_amount: int
    to_token_amount: int
    context_slot: int
    router_program_ids: tuple[str, ...]
    instruction_count: int
    alt_count: int


def validate_swap_instruction_response(body: Any) -> ParsedSwapInstructionResult:
    """Validate Pallas POST /swap-instruction response envelope (fail closed)."""
    if not isinstance(body, dict):
        raise SchemaValidationError("Response envelope must be a JSON object")

    if "instructions" in body or "outAmount" in body:
        raise SchemaValidationError(
            "Invalid top-level Jupiter fields ('instructions'/'outAmount'); expected Pallas {code,msg,data} envelope"
        )

    code = body.get("code")
    msg = redact(str(body.get("msg", "")))
    if code != "0":
        raise EnvelopeCodeError(f"Pallas returned non-zero envelope code={code!r} msg={msg!r}")

    data = body.get("data")
    if not isinstance(data, dict):
        raise SchemaValidationError("Response data field must be a JSON object when code == '0'")

    router_result = data.get("routerResult")
    if not isinstance(router_result, dict):
        raise SchemaValidationError("Missing data.routerResult object")

    raw_from_amt = router_result.get("fromTokenAmount")
    raw_to_amt = router_result.get("toTokenAmount")
    if type(raw_from_amt) is not str or not raw_from_amt.isascii() or not raw_from_amt.isdecimal():
        raise SchemaValidationError(f"data.routerResult.fromTokenAmount invalid: {raw_from_amt!r}")
    if type(raw_to_amt) is not str or not raw_to_amt.isascii() or not raw_to_amt.isdecimal():
        raise SchemaValidationError(f"data.routerResult.toTokenAmount invalid: {raw_to_amt!r}")

    from_amt = int(raw_from_amt)
    to_amt = int(raw_to_amt)
    if to_amt <= 0:
        raise SchemaValidationError(f"Parsed toTokenAmount must be > 0 (got {to_amt})")

    context_slot = data.get("contextSlot")
    if type(context_slot) is not int or context_slot <= 0:
        raise SchemaValidationError(
            f"data.contextSlot must be a positive integer (got {context_slot!r})"
        )

    alts = data.get("addressLookupTableAddresses")
    if not isinstance(alts, list) or any(type(a) is not str for a in alts):
        raise SchemaValidationError("data.addressLookupTableAddresses must be a list of strings")
    for idx, alt_addr in enumerate(alts):
        validate_solana_pubkey(alt_addr, f"addressLookupTableAddresses[{idx}]")

    ix_list = data.get("instructionLists")
    if not isinstance(ix_list, list) or len(ix_list) == 0:
        raise SchemaValidationError("data.instructionLists must be a non-empty list")

    program_ids: list[str] = []
    for idx, ix in enumerate(ix_list):
        if not isinstance(ix, dict):
            raise SchemaValidationError(f"instructionLists[{idx}] must be an object")
        prog_id = validate_solana_pubkey(ix.get("programId"), f"instructionLists[{idx}].programId")
        if prog_id in DEAD_ROUTER_PROGRAMS:
            raise DeadRouterProgramError(
                f"FAIL-CLOSED: instructionLists[{idx}].programId is dead OKX V1 router {prog_id} "
                "(programdata closed on mainnet)!"
            )
        program_ids.append(prog_id)

        accounts = ix.get("accounts")
        if not isinstance(accounts, list) or len(accounts) == 0:
            raise SchemaValidationError(f"instructionLists[{idx}].accounts must be a non-empty list")
        for acc_idx, acc in enumerate(accounts):
            if not isinstance(acc, dict):
                raise SchemaValidationError(
                    f"instructionLists[{idx}].accounts[{acc_idx}] must be an object"
                )
            validate_solana_pubkey(
                acc.get("pubkey"), f"instructionLists[{idx}].accounts[{acc_idx}].pubkey"
            )
            if type(acc.get("isSigner")) is not bool or type(acc.get("isWritable")) is not bool:
                raise SchemaValidationError(
                    f"instructionLists[{idx}].accounts[{acc_idx}] requires bool isSigner/isWritable"
                )

        ix_data = ix.get("data")
        if type(ix_data) is str:
            if not ix_data:
                raise SchemaValidationError(f"instructionLists[{idx}].data string must be non-empty")
        elif isinstance(ix_data, list):
            if not ix_data or any(type(b) is not int or not (0 <= b <= 255) for b in ix_data):
                raise SchemaValidationError(
                    f"instructionLists[{idx}].data byte list must be non-empty u8 values"
                )
        else:
            raise SchemaValidationError(
                f"instructionLists[{idx}].data must be base64/encoded string or u8 list"
            )

    # Preserve order while deduplicating program IDs
    unique_programs = tuple(dict.fromkeys(program_ids))
    return ParsedSwapInstructionResult(
        from_token_amount=from_amt,
        to_token_amount=to_amt,
        context_slot=context_slot,
        router_program_ids=unique_programs,
        instruction_count=len(ix_list),
        alt_count=len(alts),
    )


def _http_json_request(
    method: str,
    url: str,
    payload: dict[str, Any] | None = None,
    timeout: float = 5.0,
) -> tuple[int, str]:
    """Perform HTTP request bypassing proxy on loopback, with redacted errors."""
    assert_allowed_url(url)
    parsed = urllib.parse.urlparse(url)
    is_loopback = (parsed.hostname or "").lower() in ("127.0.0.1", "localhost", "::1")
    opener = (
        urllib.request.build_opener(urllib.request.ProxyHandler({}))
        if is_loopback
        else urllib.request.build_opener()
    )

    body_bytes: bytes | None = None
    headers = {"Accept": "application/json"}
    if payload is not None:
        body_bytes = json.dumps(payload).encode("utf-8")
        headers["Content-Type"] = "application/json"

    req = urllib.request.Request(url, data=body_bytes, headers=headers, method=method)
    try:
        with opener.open(req, timeout=timeout) as resp:
            status = resp.getcode()
            text = resp.read().decode("utf-8", errors="replace")
            return status, text
    except urllib.error.HTTPError as exc:
        err_body = ""
        try:
            err_body = exc.read().decode("utf-8", errors="replace")
        except Exception:
            err_body = ""
        return exc.code, err_body
    except Exception as exc:
        raise PallasSmokeError(
            f"HTTP {method} {redact(url)} failed: {redact(str(exc))}"
        ) from exc


@dataclass(frozen=True)
class SmokeSummary:
    ops_url: str
    api_url: str
    sol_usdc: ParsedSwapInstructionResult
    cyclic_max_in: ParsedSwapInstructionResult


def run_smoke_suite(
    *,
    api_url: str,
    ops_url: str,
    user_wallet: str,
    sol_amount_lamports: str = "200000000",
    slippage_percent: str = "0.5",
    timeout: float = 5.0,
    quiet: bool = False,
) -> SmokeSummary:
    """Execute full Gate T1 HTTP smoke check against Ops (:9100) + Business (:8080)."""
    api_base = api_url.rstrip("/")
    ops_base = ops_url.rstrip("/")
    assert_allowed_url(api_base)
    assert_allowed_url(ops_base)
    validate_solana_pubkey(user_wallet, "userWalletAddress")

    # 1. GET :9100/health
    h_code, h_body = _http_json_request("GET", f"{ops_base}/health", timeout=timeout)
    if h_code != 200:
        raise PallasSmokeError(
            f"Ops GET /health failed with HTTP {h_code}: {redact(h_body[:200])}"
        )

    # 2. GET :9100/ready
    r_code, r_body = _http_json_request("GET", f"{ops_base}/ready", timeout=timeout)
    if r_code == 503:
        raise ReadinessWarmingError(
            f"Ops GET /ready returned HTTP 503 (Pallas warming up): {redact(r_body[:200])}"
        )
    if r_code != 200:
        raise PallasSmokeError(
            f"Ops GET /ready failed with HTTP {r_code}: {redact(r_body[:200])}"
        )

    # 3. POST :8080/swap-instruction (Standard SOL -> USDC singleTx)
    req_sol_usdc = build_swap_instruction_request(
        from_token=WSOL_MINT,
        to_token=USDC_MINT,
        amount=sol_amount_lamports,
        user_wallet=user_wallet,
        slippage_percent=slippage_percent,
        enable_cyclic_arbitrage=False,
        execution_mode="singleTx",
        use_okx_sa=False,
    )
    s1_code, s1_text = _http_json_request(
        "POST", f"{api_base}/swap-instruction", payload=req_sol_usdc, timeout=timeout
    )
    if s1_code != 200:
        raise PallasSmokeError(
            f"POST /swap-instruction (SOL->USDC) failed HTTP {s1_code}: {redact(s1_text[:240])}"
        )
    try:
        s1_json = json.loads(s1_text)
    except json.JSONDecodeError as exc:
        raise SchemaValidationError(
            f"POST /swap-instruction (SOL->USDC) returned non-JSON: {redact(s1_text[:160])}"
        ) from exc
    res_sol_usdc = validate_swap_instruction_response(s1_json)

    # 4. POST :8080/swap-instruction (Cyclic SOL -> SOL maxIn with u64::MAX string)
    req_cyclic = build_swap_instruction_request(
        from_token=WSOL_MINT,
        to_token=WSOL_MINT,
        amount=U64_MAX_STR,
        user_wallet=user_wallet,
        slippage_percent=slippage_percent,
        enable_cyclic_arbitrage=True,
        execution_mode="maxIn",
        use_okx_sa=False,
    )
    s2_code, s2_text = _http_json_request(
        "POST", f"{api_base}/swap-instruction", payload=req_cyclic, timeout=timeout
    )
    if s2_code != 200:
        raise PallasSmokeError(
            f"POST /swap-instruction (cyclic SOL->SOL maxIn) failed HTTP {s2_code}: {redact(s2_text[:240])}"
        )
    try:
        s2_json = json.loads(s2_text)
    except json.JSONDecodeError as exc:
        raise SchemaValidationError(
            f"POST /swap-instruction (cyclic SOL->SOL maxIn) non-JSON: {redact(s2_text[:160])}"
        ) from exc
    res_cyclic = validate_swap_instruction_response(s2_json)

    summary = SmokeSummary(
        ops_url=redact(ops_base),
        api_url=redact(api_base),
        sol_usdc=res_sol_usdc,
        cyclic_max_in=res_cyclic,
    )

    if not quiet:
        all_progs = sorted(
            set(res_sol_usdc.router_program_ids).union(res_cyclic.router_program_ids)
        )
        print(
            redact(
                f"[Gate T1 PASS] ops={ops_base} api={api_base} "
                f"contextSlot={res_sol_usdc.context_slot} "
                f"sol_usdc_out={res_sol_usdc.to_token_amount} "
                f"cyclic_maxIn_out={res_cyclic.to_token_amount} "
                f"routerProgramIds={all_progs}"
            )
        )
        print(
            "[Gate T1 NEXT] Before ANY live tx: verify each routerProgramId is executable "
            "(programdata open) on mainnet RPC AND pass simulateTransaction!"
        )
    return summary


# ==============================================================================
# Offline In-Process Mock Servers & Self-Test Suite (--self-test)
# ==============================================================================


class _MockState:
    def __init__(self) -> None:
        self.ready_status: int = 200
        self.envelope_code: str = "0"
        self.envelope_msg: str = ""
        self.router_program_id: str = MOCK_ACTIVE_OKX_ROUTER_PROGRAM
        self.context_slot: int = 325_000_123


class _SilentThreadingHTTPServer(http.server.ThreadingHTTPServer):
    daemon_threads = True
    allow_reuse_address = True


def _make_ops_handler(state: _MockState) -> type[http.server.BaseHTTPRequestHandler]:
    class OpsHandler(http.server.BaseHTTPRequestHandler):
        def log_message(self, fmt: str, *args: Any) -> None:
            return

        def do_GET(self) -> None:
            if self.path == "/health":
                self._send_json(200, {"status": "ok"})
            elif self.path == "/ready":
                if state.ready_status == 200:
                    self._send_json(200, {"status": "ready", "contextSlot": state.context_slot})
                else:
                    self._send_json(
                        state.ready_status, {"status": "warming", "syncedPools": 0}
                    )
            elif self.path == "/status":
                self._send_json(
                    200,
                    {
                        "status": "ready" if state.ready_status == 200 else "warming",
                        "contextSlot": state.context_slot,
                        "indexedPools": 4812,
                    },
                )
            else:
                self._send_json(404, {"error": "not_found_on_ops_port"})

        def _send_json(self, status: int, obj: dict[str, Any]) -> None:
            raw = json.dumps(obj).encode("utf-8")
            self.send_response(status)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(raw)))
            self.end_headers()
            self.wfile.write(raw)

    return OpsHandler


def _make_api_handler(
    state: _MockState, alt_pubkey: str
) -> type[http.server.BaseHTTPRequestHandler]:
    class ApiHandler(http.server.BaseHTTPRequestHandler):
        def log_message(self, fmt: str, *args: Any) -> None:
            return

        def do_GET(self) -> None:
            # Business API (:8080) does NOT serve /health, /ready, or /quote!
            if self.path == "/program-id-to-label":
                self._send_json(200, {"code": "0", "msg": "", "data": {}})
            else:
                self._send_json(404, {"error": "not_found_on_business_port"})

        def do_POST(self) -> None:
            # Local Pallas has NO /quote endpoint!
            if self.path != "/swap-instruction":
                self._send_json(404, {"error": f"endpoint {self.path} does not exist"})
                return

            length = int(self.headers.get("Content-Length", "0"))
            raw_body = self.rfile.read(length).decode("utf-8", errors="replace")
            try:
                req_json = json.loads(raw_body)
                validate_swap_instruction_request(req_json)
            except Exception as exc:
                self._send_json(400, {"code": "400", "msg": str(exc), "data": None})
                return

            if state.envelope_code != "0":
                self._send_json(
                    200,
                    {
                        "code": state.envelope_code,
                        "msg": state.envelope_msg or "No route available",
                        "data": None,
                    },
                )
                return

            is_cyclic = req_json["fromTokenAddress"] == req_json["toTokenAddress"]
            from_amt = "200000000" if is_cyclic else req_json["amount"]
            to_amt = "200145000" if is_cyclic else "29850123"

            resp = {
                "code": "0",
                "msg": "",
                "data": {
                    "routerResult": {
                        "fromTokenAddress": req_json["fromTokenAddress"],
                        "toTokenAddress": req_json["toTokenAddress"],
                        "fromTokenAmount": from_amt,
                        "toTokenAmount": to_amt,
                        "dexRouterList": [{"dexName": "Raydium CLMM", "percent": "100"}],
                    },
                    "instructionLists": [
                        {
                            "programId": state.router_program_id,
                            "accounts": [
                                {
                                    "pubkey": req_json["userWalletAddress"],
                                    "isSigner": True,
                                    "isWritable": True,
                                },
                                {
                                    "pubkey": req_json["fromTokenAddress"],
                                    "isSigner": False,
                                    "isWritable": False,
                                },
                                {
                                    "pubkey": req_json["toTokenAddress"],
                                    "isSigner": False,
                                    "isWritable": False,
                                },
                            ],
                            # Base64 of swap_tob_v3 8-byte discriminator + minimal mock payload
                            "data": "Dr8s9o7h4J0AAAAAAAAA",
                        }
                    ],
                    "addressLookupTableAddresses": [alt_pubkey],
                    "contextSlot": state.context_slot,
                },
            }
            self._send_json(200, resp)

        def _send_json(self, status: int, obj: dict[str, Any]) -> None:
            raw = json.dumps(obj).encode("utf-8")
            self.send_response(status)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(raw)))
            self.end_headers()
            self.wfile.write(raw)

    return ApiHandler


def _expect_raises(
    exc_type: type[BaseException], fn: Callable[[], Any], label: str
) -> None:
    try:
        fn()
    except exc_type:
        return
    except Exception as exc:
        raise AssertionError(
            f"[{label}] Expected {exc_type.__name__}, but got {type(exc).__name__}: {exc}"
        ) from exc
    raise AssertionError(f"[{label}] Expected {exc_type.__name__}, but call succeeded")


def run_self_test() -> int:
    """Run offline self-tests against threaded ephemeral-port HTTP mocks."""
    test_wallet = encode_base58(b"\x11" * 32)
    test_alt = encode_base58(b"\x22" * 32)

    # 1. Verify redact() helper masks api-key=, apikey=, token=, secret= values
    sample_secret_str = (
        "https://edge.example.invalid/?api-key=FAKE_KEY_123&apikey=FAKE_KEY_456"
        "&token=FAKE_TOK_789&x-token=FAKE_XTOK_000 header Authorization token: BEARER_XYZ"
    )
    redacted = redact(sample_secret_str)
    for leaked in ("FAKE_KEY_123", "FAKE_KEY_456", "FAKE_TOK_789", "FAKE_XTOK_000", "BEARER_XYZ"):
        assert leaked not in redacted, f"redact() leaked {leaked}: {redacted}"
    assert "api-key=<REDACTED>" in redacted
    assert "apikey=<REDACTED>" in redacted
    assert "token=<REDACTED>" in redacted

    # 2. Verify forbidden host guard refuses 104.238.181.77 offline without network I/O
    _expect_raises(
        PallasSmokeError,
        lambda: assert_allowed_url("http://104.238.181.77:8080/swap-instruction"),
        "forbidden-host-104.238.181.77",
    )

    # 3. Verify request-schema assertions (types, required wallet, cyclic rule, JUP mint vs program ID)
    valid_jup_req = build_swap_instruction_request(
        from_token=WSOL_MINT,
        to_token=JUP_MINT,
        amount="100000000",
        user_wallet=test_wallet,
        slippage_percent="0.5",
    )
    assert valid_jup_req["toTokenAddress"] == JUP_MINT

    # amount must be str, NOT int
    _expect_raises(
        SchemaValidationError,
        lambda: validate_swap_instruction_request(
            {
                "fromTokenAddress": WSOL_MINT,
                "toTokenAddress": USDC_MINT,
                "amount": 200000000,
                "userWalletAddress": test_wallet,
                "slippagePercent": "0.5",
                "enableCyclicArbitrage": False,
                "executionMode": "singleTx",
                "useOkxSa": False,
            }
        ),
        "amount-must-be-str",
    )

    # slippagePercent must be str, NOT float/int
    _expect_raises(
        SchemaValidationError,
        lambda: validate_swap_instruction_request(
            {
                "fromTokenAddress": WSOL_MINT,
                "toTokenAddress": USDC_MINT,
                "amount": "200000000",
                "userWalletAddress": test_wallet,
                "slippagePercent": 0.5,
                "enableCyclicArbitrage": False,
                "executionMode": "singleTx",
                "useOkxSa": False,
            }
        ),
        "slippagePercent-must-be-str",
    )

    # userWalletAddress must be present and non-empty
    _expect_raises(
        SchemaValidationError,
        lambda: validate_swap_instruction_request(
            {
                "fromTokenAddress": WSOL_MINT,
                "toTokenAddress": USDC_MINT,
                "amount": "200000000",
                "slippagePercent": "0.5",
                "enableCyclicArbitrage": False,
                "executionMode": "singleTx",
                "useOkxSa": False,
            }
        ),
        "userWalletAddress-required",
    )

    # enableCyclicArbitrage MUST be True when fromTokenAddress == toTokenAddress
    _expect_raises(
        SchemaValidationError,
        lambda: validate_swap_instruction_request(
            {
                "fromTokenAddress": WSOL_MINT,
                "toTokenAddress": WSOL_MINT,
                "amount": U64_MAX_STR,
                "userWalletAddress": test_wallet,
                "slippagePercent": "0.5",
                "enableCyclicArbitrage": False,
                "executionMode": "maxIn",
                "useOkxSa": False,
            }
        ),
        "cyclic-requires-enableCyclicArbitrage-true",
    )

    # Reject Jupiter v6 program ID used as a token mint (ANNEXE errata A2-P05)
    _expect_raises(
        SchemaValidationError,
        lambda: validate_swap_instruction_request(
            {
                "fromTokenAddress": WSOL_MINT,
                "toTokenAddress": JUPITER_V6_PROGRAM_ID,
                "amount": "100000000",
                "userWalletAddress": test_wallet,
                "slippagePercent": "0.5",
                "enableCyclicArbitrage": False,
                "executionMode": "singleTx",
                "useOkxSa": False,
            }
        ),
        "reject-jupiter-program-id-as-mint",
    )

    # Reject Jupiter-style request keys (ANNEXE errata A2-P03)
    _expect_raises(
        SchemaValidationError,
        lambda: validate_swap_instruction_request(
            {
                "inputMint": WSOL_MINT,
                "outputMint": USDC_MINT,
                "amount": "100000000",
                "userWalletAddress": test_wallet,
                "slippageBps": 50,
            }
        ),
        "reject-jupiter-fields",
    )

    # 4. Spin up two in-process threaded ephemeral-port HTTP servers (Ops + Business API)
    state = _MockState()
    ops_srv = _SilentThreadingHTTPServer(("127.0.0.1", 0), _make_ops_handler(state))
    api_srv = _SilentThreadingHTTPServer(("127.0.0.1", 0), _make_api_handler(state, test_alt))
    ops_thread = threading.Thread(target=ops_srv.serve_forever, name="mock-ops", daemon=True)
    api_thread = threading.Thread(target=api_srv.serve_forever, name="mock-api", daemon=True)
    ops_thread.start()
    api_thread.start()

    try:
        ops_port = ops_srv.server_address[1]
        api_port = api_srv.server_address[1]
        ops_url = f"http://127.0.0.1:{ops_port}"
        api_url = f"http://127.0.0.1:{api_port}"

        # Case A: Two-port split check — /quote and /health on Business port (:8080 mock) return 404
        q_code, _ = _http_json_request("POST", f"{api_url}/quote", payload={})
        assert q_code == 404, f"Expected 404 on non-existent /quote endpoint, got {q_code}"
        wrong_h_code, _ = _http_json_request("GET", f"{api_url}/health")
        assert wrong_h_code == 404, f"Expected 404 for /health on Business API port, got {wrong_h_code}"

        # Case B: Happy-path Gate T1 (SOL->USDC singleTx + cyclic SOL->SOL maxIn)
        summary = run_smoke_suite(
            api_url=api_url,
            ops_url=ops_url,
            user_wallet=test_wallet,
            quiet=True,
        )
        assert summary.sol_usdc.to_token_amount == 29_850_123
        assert summary.cyclic_max_in.to_token_amount == 200_145_000
        assert summary.sol_usdc.context_slot == 325_000_123
        assert summary.sol_usdc.router_program_ids == (MOCK_ACTIVE_OKX_ROUTER_PROGRAM,)

        # Case C: Envelope code != "0" error must fail closed
        state.envelope_code = "82001"
        state.envelope_msg = "Insufficient liquidity"
        _expect_raises(
            EnvelopeCodeError,
            lambda: run_smoke_suite(
                api_url=api_url, ops_url=ops_url, user_wallet=test_wallet, quiet=True
            ),
            "envelope-code-nonzero",
        )
        state.envelope_code = "0"
        state.envelope_msg = ""

        # Case D: 503 warming on /ready must fail closed
        state.ready_status = 503
        _expect_raises(
            ReadinessWarmingError,
            lambda: run_smoke_suite(
                api_url=api_url, ops_url=ops_url, user_wallet=test_wallet, quiet=True
            ),
            "ops-ready-503-warming",
        )
        state.ready_status = 200

        # Case E: Dead OKX V1 router program 6m2CDdhR... must be rejected (fail closed)
        state.router_program_id = DEAD_OKX_V1_ROUTER_PROGRAM
        _expect_raises(
            DeadRouterProgramError,
            lambda: run_smoke_suite(
                api_url=api_url, ops_url=ops_url, user_wallet=test_wallet, quiet=True
            ),
            "dead-router-6m2CDdhR-rejected",
        )
        state.router_program_id = MOCK_ACTIVE_OKX_ROUTER_PROGRAM

        # Case F: Server-side mock also rejects malformed request schema with HTTP 400
        bad_code, _ = _http_json_request(
            "POST",
            f"{api_url}/swap-instruction",
            payload={"fromTokenAddress": WSOL_MINT, "toTokenAddress": USDC_MINT, "amount": 123},
        )
        assert bad_code == 400, f"Expected HTTP 400 on int amount, got {bad_code}"

    finally:
        ops_srv.shutdown()
        api_srv.shutdown()
        ops_srv.server_close()
        api_srv.server_close()
        ops_thread.join(timeout=2.0)
        api_thread.join(timeout=2.0)

    print(
        "[SELF-TEST PASS] 12/12 checks passed offline "
        "(redact, 2-port split, SOL->USDC, cyclic maxIn u64::MAX, code!='0', 503 warming, "
        "dead-router 6m2CDdhR reject, schema & JUP mint assertions)."
    )
    return 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="OKX Pallas (dex-solana-binary) Gate T1 Smoke Test & Offline Verifier"
    )
    parser.add_argument(
        "--self-test",
        action="store_true",
        help="Run offline self-test suite against threaded ephemeral-port HTTP mock servers",
    )
    parser.add_argument(
        "--api-url",
        default=os.environ.get("PALLAS_API_URL", "http://127.0.0.1:8080"),
        help="Pallas Business API base URL (default: http://127.0.0.1:8080)",
    )
    parser.add_argument(
        "--ops-url",
        default=os.environ.get("PALLAS_OPS_URL", "http://127.0.0.1:9100"),
        help="Pallas Ops/Metrics base URL (default: http://127.0.0.1:9100)",
    )
    parser.add_argument(
        "--wallet",
        default=os.environ.get("PALLAS_USER_WALLET", ""),
        help="Base58 payer wallet pubkey for userWalletAddress (defaults to synthetic 32B probe pubkey)",
    )
    parser.add_argument(
        "--amount",
        default="200000000",
        help="Decimal string lamport amount for SOL->USDC smoke leg (default: '200000000' = 0.2 SOL)",
    )
    parser.add_argument(
        "--slippage-percent",
        default="0.5",
        help="Percentage string slippage tolerance (default: '0.5' = 50 bps)",
    )
    parser.add_argument(
        "--timeout",
        type=float,
        default=5.0,
        help="HTTP request timeout in seconds (default: 5.0)",
    )
    args = parser.parse_args(argv)

    if args.self_test:
        return run_self_test()

    wallet = args.wallet.strip() or encode_base58(b"\x09" * 32)
    if not args.wallet.strip():
        print(
            f"[Gate T1 INFO] --wallet not supplied; using synthetic probe pubkey {wallet} "
            "(pass --wallet <PAYER_PUBKEY> when preparing mainnet simulateTransaction)."
        )

    try:
        run_smoke_suite(
            api_url=args.api_url,
            ops_url=args.ops_url,
            user_wallet=wallet,
            sol_amount_lamports=args.amount,
            slippage_percent=args.slippage_percent,
            timeout=args.timeout,
        )
        return 0
    except PallasSmokeError as exc:
        print(f"[Gate T1 FAIL] {redact(str(exc))}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
