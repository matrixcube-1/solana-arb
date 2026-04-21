#!/usr/bin/env python3
"""Histogram of byte at offset 64 across 200 UDP packets on :8001."""
import socket
from collections import Counter

s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
s.setsockopt(socket.SOL_SOCKET, socket.SO_RCVBUF, 16 * 1024 * 1024)
s.bind(("0.0.0.0", 8001))
s.settimeout(10)

variants = Counter()
total = 0
for _ in range(200):
    try:
        data, _ = s.recvfrom(65535)
    except socket.timeout:
        break
    total += 1
    if len(data) >= 83:
        variants[data[64]] += 1

print(f"total={total}")
for b, n in sorted(variants.items(), key=lambda x: -x[1]):
    hint = ""
    if b == 0x5a:
        hint = "legacy_code"
    elif b == 0xa5:
        hint = "legacy_data"
    elif 0x40 <= b <= 0x4f:
        hint = "merkle_code"
    elif 0x60 <= b <= 0x6f:
        hint = "merkle_code_chained"
    elif 0x80 <= b <= 0x8f:
        hint = "merkle_data"
    elif 0x90 <= b <= 0x9f:
        hint = "merkle_data_chained"
    print(f"  variant 0x{b:02x} = {n:3d}  {hint}")
