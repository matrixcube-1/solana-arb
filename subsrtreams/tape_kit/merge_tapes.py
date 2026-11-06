import gzip, json, heapq, sys
files=[gzip.open(f'/home/ubuntu/substreams/tape_{i}.jsonl.gz','rt') for i in range(5)]
out=gzip.open('/home/ubuntu/substreams/tape_merged.jsonl.gz','wt',compresslevel=4)
def nextline(f):
    for l in f:
        if l.startswith('{'):
            try: return json.loads(l)
            except: continue
    return None
cur=[nextline(f) for f in files]
n=0
while any(c is not None for c in cur):
    mb=min(c['@block'] for c in cur if c is not None)
    accts=[]
    for i,c in enumerate(cur):
        while c is not None and c['@block']==mb:
            accts.extend(c.get('@data',{}).get('accounts',[]))
            c=nextline(files[i])
        cur[i]=c
    out.write(json.dumps({'@block':mb,'@data':{'accounts':accts}},separators=(',',':'))+'\n')
    n+=1
    if n%20000==0: print('merged',n,'blocks',file=sys.stderr)
out.close(); print('DONE',n)
