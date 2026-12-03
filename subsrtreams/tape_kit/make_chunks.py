#!/usr/bin/env python3
"""Regenerate chunk_0..4.yaml from tape_kit/watchset.json (authoritative
watch set: pools | arrays | vaults | configs | bitmap_extensions, 5-way split,
same manifest shape as chunk_0.yaml.example). Portable across Linux & Windows."""
import json
import sys
from pathlib import Path

KIT = Path(__file__).resolve().parent
OUT = Path(sys.argv[1]) if len(sys.argv) > 1 else KIT / "chunks"
OUT.mkdir(parents=True, exist_ok=True)

w = json.loads((KIT / "watchset.json").read_text(encoding="utf-8"))
watch = sorted(
    set(w.get("pools", []))
    | set(w.get("arrays", []))
    | set(w.get("vaults", []))
    | set(w.get("configs", []))
    | set(w.get("bitmap_extensions", []))
)
print(
    f"watchset: {len(watch)} (pools={len(w.get('pools', []))} "
    f"arrays={len(w.get('arrays', []))} vaults={len(w.get('vaults', []))} "
    f"configs={len(w.get('configs', []))} bitmap_extensions={len(w.get('bitmap_extensions', []))})"
)

header = """specVersion: v0.1.0
package:
  name: arb_replay
  version: v0.1.0
imports:
  sol: https://spkg.io/streamingfast/solana_accounts_foundational-v0.1.1.spkg
modules:
- name: filtered_accounts
  use: sol:filtered_accounts
params:
"""

N = 5
per = (len(watch) + N - 1) // N
for i in range(N):
    chunk = watch[i * per : (i + 1) * per]
    body = '  filtered_accounts: "' + " || ".join(f"account:{a}" for a in chunk) + '"\n'
    with open(OUT / f"chunk_{i}.yaml", "w", encoding="utf-8", newline="\n") as f:
        f.write(header + body)
    print(f"chunk_{i}.yaml: {len(chunk)} accounts")
