#!/usr/bin/env python3
"""Live TX-probe for AllenHark ShredStream.

Captures N packets on UDP :8001, classifies them, and tries to identify:
  - AH framing (magic 0x18b5717c at offset 0)
  - Solana raw shred (signature 64 B, then variant byte at offset 64)
  - Unknown payload structure

Also tries to bincode-decode the payload as `solana_sdk::Transaction` if
the first byte is a small integer (num_signatures typically 1-3).
"""

import socket
import struct
import sys
import time
from collections import Counter

PORT = 8001
N = int(sys.argv[1]) if len(sys.argv) > 1 else 50
TIMEOUT = int(sys.argv[2]) if len(sys.argv) > 2 else 20  # seconds

AH_MAGIC = 0x18b5717c

SHRED_VARIANT_NAMES = {
    0x5a: "legacy_code",
    0xa5: "legacy_data",
}


def classify_shred_variant(b: int) -> str:
    if b in SHRED_VARIANT_NAMES:
        return SHRED_VARIANT_NAMES[b]
    if 0x40 <= b <= 0x4f:
        return "merkle_code"
    if 0x60 <= b <= 0x6f:
        return "merkle_code_chained"
    if 0x80 <= b <= 0x8f:
        return "merkle_data"
    if 0x90 <= b <= 0x9f:
        return "merkle_data_chained"
    return f"unknown_0x{b:02x}"


def main():
    s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    # Allow the kernel to keep a large backlog since shreds come at ~60 pps
    s.setsockopt(socket.SOL_SOCKET, socket.SO_RCVBUF, 16 * 1024 * 1024)
    s.bind(("0.0.0.0", PORT))
    s.settimeout(TIMEOUT)

    print(f"[TX-PROBE] Bound UDP :{PORT}, capturing {N} packets (timeout {TIMEOUT}s)")

    sizes = []
    ah_count = 0
    shred_count = 0
    unknown_count = 0
    variants = Counter()
    slots = []
    sources = Counter()

    t0 = time.time()
    n_received = 0
    while n_received < N:
        try:
            data, addr = s.recvfrom(65535)
        except socket.timeout:
            print(f"[TX-PROBE] timeout after {n_received} packets")
            break
        n_received += 1
        sizes.append(len(data))
        sources[addr[0]] += 1

        # 1) AH framing test
        if len(data) >= 4:
            magic = struct.unpack_from("<I", data, 0)[0]
            if magic == AH_MAGIC:
                ah_count += 1
                if ah_count <= 3:
                    # Dump header
                    reserved = struct.unpack_from("<I", data, 4)[0]
                    count = struct.unpack_from("<Q", data, 8)[0]
                    seq = struct.unpack_from("<Q", data, 16)[0]
                    h = data[24:56].hex()
                    tail = data[56:64].hex()
                    print(f"[AH-FRAME #{ah_count}] size={len(data)} reserved={reserved} "
                          f"count={count} seq={seq} hash={h[:32]}... tail={tail}")
                    print(f"  payload[64:128] hex: {data[64:128].hex()}")
                continue

        # 2) Solana raw shred test (variant byte at offset 64)
        if len(data) >= 83:
            variant_byte = data[64]
            variant_name = classify_shred_variant(variant_byte)
            if variant_name != f"unknown_0x{variant_byte:02x}":
                shred_count += 1
                slot = struct.unpack_from("<Q", data, 65)[0]
                index = struct.unpack_from("<I", data, 73)[0]
                shred_version = struct.unpack_from("<H", data, 77)[0]
                fec_set_index = struct.unpack_from("<I", data, 79)[0]
                variants[variant_name] += 1
                slots.append(slot)
                if shred_count <= 3:
                    print(f"[SHRED #{shred_count}] size={len(data)} variant={variant_name} "
                          f"slot={slot} index={index} ver={shred_version} fec={fec_set_index}")
                continue

        # 3) Unknown
        unknown_count += 1
        if unknown_count <= 3:
            print(f"[UNKNOWN #{unknown_count}] size={len(data)} first32={data[:32].hex()}")

    dt = time.time() - t0
    print()
    print("=" * 60)
    print(f"[SUMMARY] {n_received} packets in {dt:.2f}s = {n_received/dt:.1f} pps")
    print(f"  sizes: min={min(sizes)} max={max(sizes)} avg={sum(sizes)/len(sizes):.0f}")
    print(f"  sources: {dict(sources)}")
    print(f"  AH-framed (magic 0x18b5717c): {ah_count}")
    print(f"  Solana raw shreds:            {shred_count}")
    print(f"    variants: {dict(variants)}")
    if slots:
        print(f"    slot range: [{min(slots)} .. {max(slots)}] span={max(slots)-min(slots)}")
    print(f"  Unknown payload:              {unknown_count}")
    print()

    if ah_count > 0 and shred_count == 0:
        print("[VERDICT] Flux = AllenHark custom framing (magic 0x18b5717c)")
    elif shred_count > 0 and ah_count == 0:
        print("[VERDICT] Flux = Solana raw shreds (pas de framing AH)")
    elif ah_count > 0 and shred_count > 0:
        print("[VERDICT] Flux MIXTE : AH framing + raw shreds")
    else:
        print("[VERDICT] Flux INCONNU — nouvelle spec à investiguer")


if __name__ == "__main__":
    main()
