#!/usr/bin/env python3
"""Scan every 8-byte-aligned 32-byte window of the Kamino Reserve account,
flag matches against known Kamino pubkeys to pinpoint the real struct offsets.
Read-only RPC, zero side-effect."""
import json, base64, subprocess

RESERVE = "Fqjbo3L4NAyzPcy6swv1XXLm1c7tUTKWMDkjCo9mfSDq"
RPC = "https://api.mainnet-beta.solana.com"

ALPH = b'123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz'
def b58(b: bytes) -> str:
    n = int.from_bytes(b, 'big')
    out = bytearray()
    while n > 0:
        n, r = divmod(n, 58); out.append(ALPH[r])
    pad = len(b) - len(b.lstrip(b'\x00'))
    return '1' * pad + out[::-1].decode()

out = subprocess.check_output(
    ['solana', '--url', RPC, 'account', RESERVE, '--output', 'json-compact'],
    text=True
)
raw = base64.b64decode(json.loads(out)['account']['data'][0])
print(f"len={len(raw)}  disc={raw[:8].hex()}  version={int.from_bytes(raw[8:16],'little')}")

KNOWN = {
    "7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF": "MAIN_MARKET",
    "So11111111111111111111111111111111111111112": "wSOL",
    "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD": "KLEND_PROGRAM",
    "Fqjbo3L4NAyzPcy6swv1XXLm1c7tUTKWMDkjCo9mfSDq": "SELF_RESERVE",
    "11111111111111111111111111111111": "SYSTEM_PROGRAM",
    "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA": "TOKEN_PROGRAM",
}

for off in range(8, min(400, len(raw) - 32), 8):
    pk = b58(raw[off:off + 32])
    if pk in KNOWN:
        print(f"  offset {off:3d}: {pk}  <== {KNOWN[pk]}")

# Also dump non-zero 32-byte pubkey-like windows in the header area
print("\n-- All offsets 8..300 where the 32-byte slice looks like a pubkey (not all-zero) --")
for off in range(8, 300, 8):
    sl = raw[off:off + 32]
    if sl == b'\x00' * 32:
        continue
    pk = b58(sl)
    tag = KNOWN.get(pk, "")
    print(f"  off {off:3d}: {pk}  {tag}")
