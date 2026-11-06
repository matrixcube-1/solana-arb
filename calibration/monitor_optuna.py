#!/usr/bin/env python3
"""Surveillance Optuna : poll la base SQLite toutes les 60 s, écrit un
palier JSON dans progress.log chaque +10 trials complétés (arb_tpe puis
arb_random)."""
import json, os, time, optuna
from optuna.trial import TrialState

DB = 'sqlite:////home/ubuntu/optuna/optuna_arb.db'
LOG = '/home/ubuntu/optuna/progress.log'
STATUS = '/home/ubuntu/optuna/status.json'
TOTALS = {'arb_tpe': 100, 'arb_random': 50, 'arb_gp': 40, 'arb_pareto': 60}

def report(study_name, last_mark):
    try:
        st = optuna.load_study(study_name=study_name, storage=DB)
    except Exception:
        return last_mark
    done = [t for t in st.trials if t.state == TrialState.COMPLETE]
    mark = len(done) // 10 * 10
    if mark <= last_mark:
        return last_mark
    best = st.best_trial if done else None
    rec = {
        'study': study_name, 'completed': len(done),
        'best_value': best.value if best else None,
        'best_params': best.params if best else None,
        'best_attrs': best.user_attrs if best else None,
        'ts': time.strftime('%H:%M:%S'),
    }
    with open(LOG, 'a') as f:
        f.write(json.dumps(rec) + '\n')
    return mark

marks = {k: 0 for k in TOTALS}
while not os.path.exists('/home/ubuntu/optuna/optuna_arb.db'):
    time.sleep(60)
while True:
    for name in marks:
        marks[name] = report(name, marks[name])
    time.sleep(60)
