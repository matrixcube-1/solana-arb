import re, time, collections, json, sys
LOG='/home/ubuntu/logs/soak_20261105_0013.log'
OUT='/home/ubuntu/logs/live_metrics.log'
sel=collections.Counter(); dry=collections.Counter(); pnl=collections.Counter(); alphas=collections.defaultdict(set)
emitted=set()
with open(LOG) as f:
    f.seek(0,2)
    while True:
        line=f.readline()
        if not line:
            pm=time.strftime('%H:%M',time.gmtime(time.time()-60))
            if pm not in emitted:
                emitted.add(pm)
                rec={'min':pm,'sel':sel.get(pm,0),'dry':dry.get(pm,0),'distinct':len(alphas.get(pm,set())),'pnl_sum':round(sum(pnl.get(pm,[])),4)}
                open(OUT,'a').write(json.dumps(rec)+'\n')
            time.sleep(5); continue
        mt=re.search(r'T(\d{2}:\d{2}):\d{2}',line)
        if not mt: continue
        m=mt.group(1)
        if 'cycles_selected=' in line and 'cycles_selected=0' not in line: sel[m]+=1
        if '[DRY]' in line:
            dry[m]+=1
            p=re.search(r'pnl=\+?(-?[0-9.]+)',line)
            if p: pnl[m].append(float(p.group(1)))
        am=re.search(r'alpha=(-?[0-9.e]+)',line)
        if am: alphas[m].add(round(float(am.group(1)),6))
