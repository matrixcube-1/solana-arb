import sys, json, gzip, collections
ALPHA='123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz'
def b58d(s):
    n=0
    for c in s: n=n*58+ALPHA.index(c)
    b=n.to_bytes((n.bit_length()+7)//8,'big') if n else b''
    return b'\x00'*(len(s)-len(s.lstrip('1')))+b
def b58e(b):
    n=int.from_bytes(b,'big'); s=''
    while n: n,r=divmod(n,58); s=ALPHA[r]+s
    return '1'*(len(b)-len(b.lstrip(b'\x00')))+s
# (owner_prefix -> {pool_sizes, array_sizes, vault_offsets})
CFG={
 'whirLbMiicVdio4qvUfM5KAg6Ct8VwpYzGff3uctyCc': ([653],[9988],(133,213)),
 'CAMMCzo5YL8w4VFF8KVHrK22GGUsp5VTaW7grrKgrWqK': ([1544],[4483,10240],(137,169)),
 'LBUZKhRxPF3XUpBCjp4YzTKgLccjZhTSDM9YuVaPwxo': ([904],[10136,8120],(152,184)),
 'CPMMoo8L3F4NbTegBCKVNunggL7H1ZpdTHKxQB5qKP1C': ([637],[],(72,104)),
 '675kPX9MHTjS2zt1qfr1NYHuzeLXfQM9H24wFSUt1Mp8': ([752],[],(336,368)),
 'Eo7WjKq67rjJQSZxS6z3YkapzY3eMj6Xy8X5EQVn5UaB': ([],[],None),
}
pools={}; arrays=set(); unknown=collections.Counter(); pool_state={}
with gzip.open('/home/ubuntu/substreams/discovery.jsonl.gz','rt') as f:
    for l in f:
        if not l.startswith('{'): continue
        try: d=json.loads(l)
        except: continue
        for a in d.get('@data',{}).get('accounts',[]):
            raw=b58d(a['data']) if a.get('data') else b''
            cfg=CFG.get(a['owner'])
            if cfg is None: continue
            szs,arrs,vo=cfg
            ln=len(raw)
            if ln in szs:
                pools[a['address']]=a['owner']
                pool_state[a['address']]=(a['owner'],raw)
            elif ln in arrs:
                arrays.add(a['address'])
            else:
                unknown[(a['owner'][:8],ln)]+=1
vaults=set(); mints=set()
for addr,(owner,raw) in pool_state.items():
    vo=CFG[owner][2]
    if vo and len(raw)>max(vo)+32:
        vaults.add(b58e(raw[vo[0]:vo[0]+32])); vaults.add(b58e(raw[vo[1]:vo[1]+32]))
print('pools',len(pools),'arrays',len(arrays),'vaults',len(vaults))
print('unknown top:',unknown.most_common(12))
watch=sorted(set(pools)|arrays|vaults)
open('/home/ubuntu/substreams/watchset.txt','w').write('\n'.join(watch))
import json as j
j.dump({'pools':pools,'arrays':sorted(arrays),'vaults':sorted(vaults)},open('/home/ubuntu/substreams/watchset.json','w'))
print('watchset',len(watch))
