#!/usr/bin/env python3
"""Find the real wSOL reserve in Kamino Main Market via RPC getProgramAccounts
with memcmp filters. Read-only, ~5s.

Filters:
  - owner = KLend program
  - dataSize = 8624 (Kamino Reserve size, confirmed empirically)
  - offset 32 (lending_market) == 7u3HeHxY... (main market)
  - offset 128 (liquidity.mint_pubkey) == wSOL (So11...112)

Validated offsets from scan:
  offset 32..64  : lending_market
  offset 128..160: liquidity.mint_pubkey
  offset 160..192: liquidity.supply_vault
  offset 192..224: liquidity.fee_vault
"""
import json, base64, urllib.request, sys

RPC = "https://api.mainnet-beta.solana.com"
KLEND = "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD"
MAIN_MARKET = "7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF"
WSOL = "So11111111111111111111111111111111111111112"

ALPH = b'123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz'
def b58(b: bytes) -> str:
    n = int.from_bytes(b, 'big'); out = bytearray()
    while n > 0: n, r = divmod(n, 58); out.append(ALPH[r])
    pad = len(b) - len(b.lstrip(b'\x00'))
    return '1' * pad + out[::-1].decode()

def rpc(method, params):
    req = json.dumps({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}).encode()
    r = urllib.request.urlopen(urllib.request.Request(
        RPC, data=req, headers={"Content-Type": "application/json"}), timeout=20)
    return json.loads(r.read())

# memcmp filter: base58 encoded bytes that must match at given offset
params = [
    KLEND,
    {
        "encoding": "base64",
        "commitment": "confirmed",
        "filters": [
            {"dataSize": 8624},
            {"memcmp": {"offset": 32,  "bytes": MAIN_MARKET}},
            {"memcmp": {"offset": 128, "bytes": WSOL}},
        ],
    },
]

print(f"RPC: getProgramAccounts on {KLEND}")
print(f"  filter: dataSize=8624, market={MAIN_MARKET}, mint=wSOL")
res = rpc("getProgramAccounts", params)
if "error" in res:
    print("RPC error:", res["error"], file=sys.stderr); sys.exit(1)

accs = res["result"]
print(f"Found {len(accs)} reserve(s):")
for a in accs:
    addr = a["pubkey"]
    raw = base64.b64decode(a["account"]["data"][0])
    mint   = b58(raw[128:160])
    supply = b58(raw[160:192])
    fee    = b58(raw[192:224])
    print(f"\n  reserve       : {addr}")
    print(f"  mint          : {mint}  (wSOL ✅)" if mint == WSOL else f"  mint          : {mint}  (MISMATCH!)")
    print(f"  supply_vault  : {supply}")
    print(f"  fee_vault     : {fee}")

if len(accs) == 1:
    print("\nOK — unique wSOL reserve found in Main Market.")
elif len(accs) == 0:
    print("\nNo wSOL reserve found — market may not have one, or offsets wrong.", file=sys.stderr); sys.exit(1)
else:
    print(f"\n{len(accs)} wSOL reserves found — pick the one with largest supply.")
