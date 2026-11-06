import json,urllib.request,time,base64
mints=[l.strip() for l in open('/home/ubuntu/substreams/mints.txt') if l.strip()]
KNOWN={'So11111111111111111111111111111111111111112':9,'EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v':6,'Es9vMFrzaCERmJfrF4H2FYD4KCoNkY11McCe8BenwNYB':6}
out=dict(KNOWN)
RPC='https://api.mainnet-beta.solana.com'
def rpc(method,params):
    req=urllib.request.Request(RPC,data=json.dumps({'jsonrpc':'2.0','id':1,'method':method,'params':params}).encode(),headers={'Content-Type':'application/json'})
    for try_ in range(4):
        try:
            with urllib.request.urlopen(req,timeout=30) as r:
                return json.loads(r.read())
        except Exception as e:
            time.sleep(2*(try_+1))
    return None
B=80; fail=0
for i in range(0,len(mints),B):
    batch=mints[i:i+B]
    r=rpc('getMultipleAccounts',[batch,{'encoding':'base64'}])
    if not r or 'result' not in r:
        fail+=len(batch); print('RPC fail batch',i); continue
    for addr,acc in zip(batch,r['result']['value']):
        if acc and acc.get('data'):
            raw=base64.b64decode(acc['data'][0])
            if len(raw)>=82:
                out[addr]=raw[44]
    if i%400==0: print(f'{i}/{len(mints)} resolved={len(out)}')
    time.sleep(0.35)
json.dump(out,open('/home/ubuntu/substreams/decimals.json','w'))
print('decimals.json:',len(out),'resolved,',len(mints)-len(out)+len(KNOWN),'unresolved')
