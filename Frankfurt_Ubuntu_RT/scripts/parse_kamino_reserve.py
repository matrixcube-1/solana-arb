#!/usr/bin/env python3
"""Parse a Kamino Reserve account to extract dependent addresses.

Layout (Kamino klend v2, from state/reserve.rs):
  8..16   : version u64
  16..40  : last_update (24 B)
  40..72  : lending_market  Pubkey
  72..104 : farm_collateral Pubkey
  104..136: farm_debt       Pubkey
  136..168: liquidity.mint_pubkey  <-- wSOL expected
  168..200: liquidity.supply_vault <-- target
  200..232: liquidity.fee_vault    <-- target
"""
import json, base64, subprocess, sys

RESERVE = sys.argv[1] if len(sys.argv) > 1 else "Fqjbo3L4NAyzPcy6swv1XXLm1c7tUTKWMDkjCo9mfSDq"
EXPECTED_MARKET = "7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF"
EXPECTED_WSOL   = "So11111111111111111111111111111111111111112"
RPC = "https://api.mainnet-beta.solana.com"

ALPH = b'123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz'
def b58(b: bytes) -> str:
    n = int.from_bytes(b, 'big')
    out = bytearray()
    while n > 0:
        n, r = divmod(n, 58)
        out.append(ALPH[r])
    pad = len(b) - len(b.lstrip(b'\x00'))
    return ('1' * pad + out[::-1].decode())

out = subprocess.check_output(
    ['solana', '--url', RPC, 'account', RESERVE, '--output', 'json-compact'],
    text=True
)
acc = json.loads(out)
data_b64 = acc['account']['data'][0]
raw = base64.b64decode(data_b64)
print(f"RESERVE         : {RESERVE}")
print(f"Data length     : {len(raw)} bytes")
print(f"Discriminator   : {raw[:8].hex()}")
print(f"Version         : {int.from_bytes(raw[8:16],'little')}")
lm = b58(raw[40:72])
mint = b58(raw[136:168])
supply = b58(raw[168:200])
fee = b58(raw[200:232])
print(f"lending_market  : {lm}  ({'OK' if lm == EXPECTED_MARKET else 'MISMATCH!'})")
print(f"mint_pubkey     : {mint}  ({'OK (wSOL)' if mint == EXPECTED_WSOL else 'NOT wSOL'})")
print(f"supply_vault    : {supply}")
print(f"fee_vault       : {fee}")

if lm != EXPECTED_MARKET:
    print("FATAL: lending_market mismatch — offsets probably wrong. ABORT.", file=sys.stderr)
    sys.exit(1)
print("\nOK — offsets validated via lending_market cross-check.")
