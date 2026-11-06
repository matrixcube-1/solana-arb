#!/usr/bin/env python3
import optuna, time, os, subprocess, json
from collections import Counter
from datetime import datetime

STUDIES = {'arb_random':'run 50','arb_gp':'run 40','arb_pareto':'run 60'}
DB='/home/ubuntu/optuna/optuna_arb.db'
OUT='/home/ubuntu/optuna/monitor.status'
prev_done={}
last_change=time.time()

def drivers():
    out = subprocess.run(['pgrep','-af','optuna_arb.py'],capture_output=True,text=True).stdout
    return [l for l in out.splitlines() if 'bash -c' not in l and 'monitor' not in l]

while True:
    lines=[f'[mon] {datetime.now():%H:%M:%S}']
    total_new=0
    for name,_ in STUDIES.items():
        try:
            st = optuna.load_study(study_name=name, storage=f'sqlite:///{DB}')
            c = Counter(t.state.name for t in st.trials)
            done = c.get('COMPLETE',0)
            try: best = max(v for t in st.trials if t.state.name=='COMPLETE' for v in (t.values or [-9e9]))
            except ValueError: best = float('nan')
            key = f'{name}_done'
            if done != prev_done.get(key,-1):
                last_change=time.time(); total_new+=1
            prev_done[key]=done
            beststr = f'{best:.2f}' if best==best else '—'
            lines.append(f'  {name}: {dict(c)} best={beststr}')
        except Exception as e:
            lines.append(f'  {name}: ERR {e}')
    # TPE study (fini, pour référence)
    try:
        st = optuna.load_study(study_name='arb_tpe', storage=f'sqlite:///{DB}')
        bt = st.best_trial
        lines.append(f'  arb_tpe(terminé): COMPLETE={sum(1 for t in st.trials if t.state.name=="COMPLETE")} best=t#{bt.number}:{bt.value:.2f}')
    except Exception as e: lines.append(f'  arb_tpe: {e}')
    lines.append('  drivers: '+'; '.join(drivers() or ['AUCUN — trio fini?']))
    stall = (time.time()-last_change)/60
    lines.append(f'  stall_minutes={stall:.1f}')
    # phases aval
    if os.path.exists('/home/ubuntu/optuna/VERDICT.txt'): lines.append('  >>> VERDICT.txt PRÉSENT <<<')
    if os.path.exists('/home/ubuntu/optuna/holdout.log'): lines.append('  holdout.log actif')
    open(OUT,'w').write('\n'.join(lines))
    time.sleep(60)
