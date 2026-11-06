"""Collect mainnet fixtures for exact-quote validation.

For each pool: snapshot pool + vaults + config + tick/bin arrays in ONE
getMultipleAccounts call (one consistent slot S), then find the first
later transaction that swaps on that pool whose vault *pre*-balances equal
the snapshot balances — that proves the swap executed against exactly the
snapshotted state. Records (amount_in, amount_out, direction, exact_in).
"""
import sys, json, time, base64, hashlib, struct, os
import base58
from solders.pubkey import Pubkey
import rpc

V4="675kPX9MHTjS2zt1qfr1NYHuzeLXfQM9H24wFSUt1Mp8"
CPMM="CPMMoo8L3F4NbTegBCKVNunggL7H1ZpdTHKxQB5qKP1C"
CLMM="CAMMCzo5YL8w4VFF8KVHrK22GGUsp5VTaW7grrKgrWqK"
WHIRL="whirLbMiicVdio4qvUfM5KAg6Ct8VwpYzGff3uctyCc"
DLMM="LBUZKhRxPF3XUpBCjp4YzTKgLccjZhTSDM9YuVaPwxo"

def disc(name): return hashlib.sha256(f"global:{name}".encode()).digest()[:8]
def pk(b): return base58.b58encode(bytes(b)).decode()
def pda(seeds, prog): return str(Pubkey.find_program_address(seeds, Pubkey.from_string(prog))[0])
def i32(d,o): return struct.unpack_from("<i",d,o)[0]
def u16(d,o): return struct.unpack_from("<H",d,o)[0]

def plan(venue, pool, pdata, K=4):
    """-> (vault_a, vault_b, extra account keys)"""
    if venue=="raydium_v4":
        return pk(pdata[336:368]), pk(pdata[368:400]), []
    if venue=="raydium_cpmm":
        return pk(pdata[72:104]), pk(pdata[104:136]), [pk(pdata[8:40])]
    if venue=="raydium_clmm":
        ts=u16(pdata,235); tick=i32(pdata,269); n=60*ts
        start=(tick//n)*n
        arrs=[pda([b"tick_array", bytes(Pubkey.from_string(pool)), (start+k*n).to_bytes(4,"big",signed=True)], CLMM) for k in range(-K,K+1)]
        ext=pda([b"pool_tick_array_bitmap_extension", bytes(Pubkey.from_string(pool))], CLMM)
        return pk(pdata[137:169]), pk(pdata[169:201]), [pk(pdata[9:41]), ext]+arrs
    if venue=="orca_whirlpool":
        ts=u16(pdata,41); tick=i32(pdata,81); n=88*ts
        start=(tick//n)*n
        arrs=[pda([b"tick_array", bytes(Pubkey.from_string(pool)), str(start+k*n).encode()], WHIRL) for k in range(-K,K+1)]
        oracle=pda([b"oracle", bytes(Pubkey.from_string(pool))], WHIRL)
        return pk(pdata[133:165]), pk(pdata[213:245]), [oracle]+arrs
    if venue=="meteora_dlmm":
        aid=i32(pdata,76); idx=aid//70
        arrs=[pda([b"bin_array", bytes(Pubkey.from_string(pool)), (idx+k).to_bytes(8,"little",signed=True)], DLMM) for k in range(-K,K+1)]
        ext=pda([b"bitmap", bytes(Pubkey.from_string(pool))], DLMM)
        return pk(pdata[152:184]), pk(pdata[184:216]), [ext]+arrs
    raise ValueError(venue)

PROG={"raydium_v4":V4,"raydium_cpmm":CPMM,"raydium_clmm":CLMM,"orca_whirlpool":WHIRL,"meteora_dlmm":DLMM}

def exact_in_flag(venue, data):
    """True / False / None(unknown → skip)"""
    if venue=="raydium_v4":
        return {9:True,16:True,11:False,17:False}.get(data[0])
    d=data[:8]
    if venue=="raydium_cpmm":
        return {disc("swap_base_input"):True, disc("swap_base_output"):False}.get(d)
    if venue=="raydium_clmm":
        if d in (disc("swap"), disc("swap_v2")) and len(data)>40: return data[40]==1
        return None
    if venue=="orca_whirlpool":
        if d in (disc("swap"), disc("swap_v2")) and len(data)>40: return data[40]==1
        return None
    if venue=="meteora_dlmm":
        if d in (disc("swap"),disc("swap2"),disc("swap_with_price_impact"),disc("swap_with_price_impact2")): return True
        if d in (disc("swap_exact_out"),disc("swap_exact_out2")): return False
        return None

def pool_ixs(tx, prog, pool):
    keys=rpc.tx_keys(tx)
    out=[]
    msg=tx["transaction"]["message"]
    allix=list(msg["instructions"])
    for inner in tx["meta"].get("innerInstructions") or []:
        allix+=inner["instructions"]
    for ix in allix:
        if keys[ix["programIdIndex"]]!=prog: continue
        accs=[keys[i] for i in ix["accounts"]]
        if pool in accs: out.append(base58.b58decode(ix["data"]))
    return out

def balances(tx, which, vaults):
    keys=rpc.tx_keys(tx); res={}
    for b in tx["meta"][which] or []:
        k=keys[b["accountIndex"]]
        if k in vaults: res[k]=int(b["uiTokenAmount"]["amount"])
    return res

def spl_amount(d): return struct.unpack_from("<Q",d,64)[0]

def one_case(venue, pool, wait=6, max_tx=40):
    _, o = rpc.multi([pool])
    va, vb, extra = plan(venue, pool, o[pool]["data"])
    keys=[pool, va, vb]+extra
    slot, accs = rpc.multi(keys)
    if any(accs[k] is None for k in (pool,va,vb)): return None, "missing core account"
    # re-plan with the snapshotted pool (tick may have moved)
    pre={va:spl_amount(accs[va]["data"]), vb:spl_amount(accs[vb]["data"])}
    time.sleep(wait)
    sigs=rpc.call("getSignaturesForAddress",[pool,{"limit":200,"commitment":"confirmed"}])
    later=[s for s in sigs if s["slot"]>slot and not s.get("err")]
    later.sort(key=lambda s:s["slot"])
    if not later: return None, "no later tx"
    first_slot=later[0]["slot"]
    tried=0
    for s in later:
        if tried>=max_tx: break
        tx=rpc.get_tx(s["signature"]); tried+=1
        if not tx: continue
        pb=balances(tx,"preTokenBalances",pre); qb=balances(tx,"postTokenBalances",pre)
        if pb.get(va)!=pre[va] or pb.get(vb)!=pre[vb]:
            continue
        ixs=pool_ixs(tx, PROG[venue], pool)
        if len(ixs)==0:
            continue  # pool only read (e.g. price oracle) — state unchanged
        if len(ixs)!=1:
            return None, f"matched tx has {len(ixs)} pool ixs"
        ex=exact_in_flag(venue, ixs[0])
        da=qb[va]-pb[va]; db=qb[vb]-pb[vb]
        if da>0 and db<0: a_to_b=True; ain=da; aout=-db
        elif db>0 and da<0: a_to_b=False; ain=db; aout=-da
        else: return None, f"not a swap delta {da} {db}"
        case={"venue":venue,"pool":pool,"snapshot_slot":slot,"swap_slot":s["slot"],
              "signature":s["signature"],"block_time":tx.get("blockTime"),
              "a_to_b":a_to_b,"exact_in":ex,"vault_in_delta":ain,"vault_out_delta":aout,
              "ix_data_hex":ixs[0].hex(),
              "vault_a":va,"vault_b":vb,
              "accounts":{k:(None if v is None else {"owner":v["owner"],"data_b64":base64.b64encode(v["data"]).decode()}) for k,v in accs.items()}}
        return case, "ok"
    return None, f"no tx matched pre-state ({tried} tried, first later slot {first_slot})"

if __name__=="__main__":
    venue, pool, n, outdir = sys.argv[1], sys.argv[2], int(sys.argv[3]), sys.argv[4]
    deadline=time.time()+float(sys.argv[5]) if len(sys.argv)>5 else time.time()+1800
    os.makedirs(outdir, exist_ok=True)
    got=0; attempts=0
    while got<n and time.time()<deadline:
        attempts+=1
        try:
            case, why = one_case(venue, pool, wait=float(os.environ.get("QWAIT","6")))
        except Exception as e:
            case, why = None, f"exc {e}"
        print(time.strftime("%H:%M:%S"), venue, pool[:6], why, flush=True)
        if case:
            got+=1
            fn=os.path.join(outdir, f"{venue}_{pool[:8]}_{case['snapshot_slot']}.json")
            json.dump(case, open(fn,"w"))
        time.sleep(2)
    print("DONE", venue, pool, got, "of", attempts, flush=True)
