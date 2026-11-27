#!/usr/bin/env python3
"""Build Substreams watchset (`watchset.txt` + `watchset.json`) from discovery tape.

[`SYN-H13`] Includes:
  * Pool state accounts across Whirlpool, Raydium CLMM, Meteora DLMM, Raydium CPMM,
    Raydium V4, and PumpSwap.
  * Tick/bin arrays (including variable-length Orca `DynamicTickArray` by 8-byte
    discriminator `[17, 216, 246, 142, 225, 199, 218, 56]`).
  * Vault SPL token accounts extracted from pool state offsets.
  * `AmmConfig` accounts extracted from Raydium CLMM (`@9..41`) and Raydium CPMM
    (`@8..40`) pool bytes (plus any directly streamed `117`B / `236`B config accounts).
  * Derived bitmap-extension PDAs:
      - Raydium CLMM `TickArrayBitmapExtension`: `["pool_tick_array_bitmap_extension", pool]`
      - Meteora DLMM `BinArrayBitmapExtension`: `["bitmap", pool]`
"""
import collections
import gzip
import hashlib
import json
import sys

ALPHA = '123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz'

WHIRLPOOL_PROG = 'whirLbMiicVdio4qvUfM5KAg6Ct8VwpYzGff3uctyCc'
RAYDIUM_CLMM_PROG = 'CAMMCzo5YL8w4VFF8KVHrK22GGUsp5VTaW7grrKgrWqK'
METEORA_DLMM_PROG = 'LBUZKhRxPF3XUpBCjp4YzTKgLccjZhTSDM9YuVaPwxo'
RAYDIUM_CPMM_PROG = 'CPMMoo8L3F4NbTegBCKVNunggL7H1ZpdTHKxQB5qKP1C'
RAYDIUM_V4_PROG = '675kPX9MHTjS2zt1qfr1NYHuzeLXfQM9H24wFSUt1Mp8'
PUMPSWAP_PROG = 'pAMMBay6oceH9fJKBRHGP5D4bD4sWpmSwMn52FMfXEA'
METEORA_POOLS_PROG = 'Eo7WjKq67rjJQSZxS6z3YkapzY3eMj6Xy8X5EQVn5UaB'

ORCA_DYNAMIC_TA_DISC = bytes([17, 216, 246, 142, 225, 199, 218, 56])

# Ed25519 curve constants for pure-Python Solana PDA `on_curve` check
_ED25519_P = (1 << 255) - 19
_ED25519_D = (-121665 * pow(121666, _ED25519_P - 2, _ED25519_P)) % _ED25519_P


def b58d(s):
    n = 0
    for c in s:
        n = n * 58 + ALPHA.index(c)
    b = n.to_bytes((n.bit_length() + 7) // 8, 'big') if n else b''
    return b'\x00' * (len(s) - len(s.lstrip('1'))) + b


def b58e(b):
    n = int.from_bytes(b, 'big')
    s = ''
    while n:
        n, r = divmod(n, 58)
        s = ALPHA[r] + s
    return '1' * (len(b) - len(b.lstrip(b'\x00'))) + s


def b58d_32(s):
    raw = b58d(s)
    if len(raw) < 32:
        raw = b'\x00' * (32 - len(raw)) + raw
    return raw[:32]


def is_on_ed25519_curve(b32):
    if len(b32) != 32:
        return False
    y = int.from_bytes(b32, 'little') & ((1 << 255) - 1)
    if y >= _ED25519_P:
        return False
    y2 = (y * y) % _ED25519_P
    u = (y2 - 1) % _ED25519_P
    v = (_ED25519_D * y2 + 1) % _ED25519_P
    if v == 0:
        return False
    x2 = (u * pow(v, _ED25519_P - 2, _ED25519_P)) % _ED25519_P
    if x2 == 0:
        return (b32[31] >> 7) == 0
    x = pow(x2, (_ED25519_P + 3) // 8, _ED25519_P)
    if (x * x - x2) % _ED25519_P != 0:
        x = (x * pow(2, (_ED25519_P - 1) // 4, _ED25519_P)) % _ED25519_P
    return (x * x - x2) % _ED25519_P == 0


def find_program_address(seeds, program_b32):
    for bump in range(255, -1, -1):
        h = hashlib.sha256()
        for s in seeds:
            h.update(s)
        h.update(bytes([bump]))
        h.update(program_b32)
        h.update(b'ProgramDerivedAddress')
        digest = h.digest()
        if not is_on_ed25519_curve(digest):
            return digest, bump
    raise RuntimeError('no valid PDA bump')


def derive_clmm_bitmap_ext(pool_b58):
    prog = b58d_32(RAYDIUM_CLMM_PROG)
    pda, _ = find_program_address([b'pool_tick_array_bitmap_extension', b58d_32(pool_b58)], prog)
    return b58e(pda)


def derive_dlmm_bitmap_ext(pool_b58):
    prog = b58d_32(METEORA_DLMM_PROG)
    pda, _ = find_program_address([b'bitmap', b58d_32(pool_b58)], prog)
    return b58e(pda)


# owner -> (pool_sizes, array_sizes, config_sizes, bitmap_ext_sizes, vault_offsets, amm_config_offset)
CFG = {
    WHIRLPOOL_PROG:    ([653],  [9988],        [],    [],     (133, 213), None),
    RAYDIUM_CLMM_PROG: ([1544], [4483, 10240], [117], [1832], (137, 169), 9),
    METEORA_DLMM_PROG: ([904],  [10136, 8120], [],    [1560], (152, 184), None),
    RAYDIUM_CPMM_PROG: ([637],  [],            [236], [],     (72, 104),  8),
    RAYDIUM_V4_PROG:   ([752],  [],            [],    [],     (336, 368), None),
    PUMPSWAP_PROG:     ([211, 300], [],        [],    [],     (139, 171), None),
    METEORA_POOLS_PROG: ([],    [],            [],    [],     None,       None),
}


def extract_pool_deps(pool_state):
    """Extract vaults, AmmConfig pubkeys, and bitmap-extension PDAs from discovered pools."""
    vaults = set()
    configs = set()
    bitmap_exts = set()
    for addr, (owner, raw) in pool_state.items():
        cfg = CFG.get(owner)
        if cfg is None:
            continue
        _, _, _, _, vo, cfg_off = cfg
        if vo and len(raw) >= max(vo) + 32:
            vaults.add(b58e(raw[vo[0]:vo[0] + 32]))
            vaults.add(b58e(raw[vo[1]:vo[1] + 32]))
        if cfg_off is not None and len(raw) >= cfg_off + 32:
            configs.add(b58e(raw[cfg_off:cfg_off + 32]))
        if owner == RAYDIUM_CLMM_PROG:
            bitmap_exts.add(derive_clmm_bitmap_ext(addr))
        elif owner == METEORA_DLMM_PROG:
            bitmap_exts.add(derive_dlmm_bitmap_ext(addr))
    return vaults, configs, bitmap_exts


def build_from_discovery(
    discovery_path='/home/ubuntu/substreams/discovery.jsonl.gz',
    out_txt='/home/ubuntu/substreams/watchset.txt',
    out_json='/home/ubuntu/substreams/watchset.json',
):
    pools = {}
    arrays = set()
    configs = set()
    bitmap_exts = set()
    unknown = collections.Counter()
    pool_state = {}

    with gzip.open(discovery_path, 'rt', encoding='utf-8') as f:
        for l in f:
            if not l.startswith('{'):
                continue
            try:
                d = json.loads(l)
            except Exception:
                continue
            for a in d.get('@data', {}).get('accounts', []):
                raw = b58d(a['data']) if a.get('data') else b''
                owner = a.get('owner', '')
                cfg = CFG.get(owner)
                if cfg is None:
                    continue
                szs, arrs, cfgs, exts, _, _ = cfg
                ln = len(raw)
                if ln in szs:
                    pools[a['address']] = owner
                    pool_state[a['address']] = (owner, raw)
                elif ln in arrs or (owner == WHIRLPOOL_PROG and ln >= 60 and raw[:8] == ORCA_DYNAMIC_TA_DISC):
                    arrays.add(a['address'])
                elif ln in cfgs:
                    configs.add(a['address'])
                elif ln in exts:
                    bitmap_exts.add(a['address'])
                else:
                    unknown[(owner[:8], ln)] += 1

    vaults, derived_configs, derived_exts = extract_pool_deps(pool_state)
    configs |= derived_configs
    bitmap_exts |= derived_exts

    print(
        'pools', len(pools),
        'arrays', len(arrays),
        'vaults', len(vaults),
        'configs', len(configs),
        'bitmap_extensions', len(bitmap_exts),
    )
    print('unknown top:', unknown.most_common(12))
    watch = sorted(set(pools) | arrays | vaults | configs | bitmap_exts)
    with open(out_txt, 'w', encoding='utf-8') as f:
        f.write('\n'.join(watch))
    with open(out_json, 'w', encoding='utf-8') as f:
        json.dump(
            {
                'pools': pools,
                'arrays': sorted(arrays),
                'vaults': sorted(vaults),
                'configs': sorted(configs),
                'bitmap_extensions': sorted(bitmap_exts),
            },
            f,
        )
    print('watchset', len(watch))
    return watch


if __name__ == '__main__':
    disc = sys.argv[1] if len(sys.argv) > 1 else '/home/ubuntu/substreams/discovery.jsonl.gz'
    txt = sys.argv[2] if len(sys.argv) > 2 else '/home/ubuntu/substreams/watchset.txt'
    js = sys.argv[3] if len(sys.argv) > 3 else '/home/ubuntu/substreams/watchset.json'
    build_from_discovery(disc, txt, js)
