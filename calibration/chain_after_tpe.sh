#!/bin/bash
# Attends la fin du TPE puis enchaîne trio → robustness → rapport.
LOG=~/optuna/chain.log
export TAPE=/home/ubuntu/substreams/tape_merged.jsonl.gz
echo "[chain] waiting TPE proc end $(date -u +%H:%M:%S)" >> $LOG
while pgrep -f "optuna_arb.py run" > /dev/null; do sleep 120; done
echo "[chain] TPE done — trio $(date -u +%H:%M:%S)" >> $LOG
~/optuna_env/bin/python ~/optuna/optuna_arb.py random 50 >> ~/optuna/random.log 2>&1 &
~/optuna_env/bin/python ~/optuna/optuna_arb.py gp 40 >> ~/optuna/gp.log 2>&1 &
~/optuna_env/bin/python ~/optuna/optuna_arb.py pareto 60 >> ~/optuna/pareto.log 2>&1 &
wait
echo "[chain] trio done — robustness top-5 $(date -u +%H:%M:%S)" >> $LOG
~/optuna_env/bin/python ~/optuna/optuna_arb.py robust arb_tpe 5 >> $LOG 2>&1
echo "[chain] ALL DONE $(date -u +%H:%M:%S)" >> $LOG
