#!/bin/bash
# v2: attend extract0 ALL DONE + tape_3b complet, pré-merge tape_3,
# valide les last-blocks de chaque chunk AVANT le merge global (fail-closed).
cd ~/substreams
LOG=~/substreams/calibration.log
E=463060000
last_block() { zcat "$1" 2>/dev/null | tail -1 | grep -oE '@block":[0-9]+' | grep -oE '[0-9]+' | head -1; }
echo "[calib2] waiting extract0 ALL DONE + tape_3b ... $(date -u +%H:%M:%S)" >> $LOG
while true; do
  d0=$(grep -c 'ALL DONE' extract0.log 2>/dev/null); [ -z "$d0" ] && d0=0
  r3=$(last_block tape_3b.jsonl.gz); [ -z "$r3" ] && r3=0
  if ! tmux has-session -t repair3 2>/dev/null && [ "$r3" -lt $((E-200)) ]; then
    echo "[calib2] ABORT: repair3 dead, tape_3b last=$r3" >> $LOG; exit 1
  fi
  if ! tmux has-session -t extract0 2>/dev/null && [ "$d0" -lt 1 ]; then
    echo '[calib2] ABORT: extract0 dead without ALL DONE' >> $LOG; exit 1
  fi
  [ "$d0" -ge 1 ] && [ "$r3" -ge $((E-200)) ] && break
  sleep 120
done
echo "[calib2] merging tape_3 + tape_3b $(date -u +%H:%M:%S)" >> $LOG
python3 merge.py tape_3_full.jsonl.gz tape_3.jsonl.gz tape_3b.jsonl.gz >> $LOG 2>&1 || { echo '[calib2] ABORT merge tape_3' >> $LOG; exit 1; }
mv tape_3_full.jsonl.gz tape_3.jsonl.gz
bad=''
for i in 0 1 2 3 4; do
  lb=$(last_block tape_$i.jsonl.gz); [ -z "$lb" ] && lb=0
  [ "$lb" -lt $((E-200)) ] && bad="$bad chunk_$i($lb)"
done
if [ -n "$bad" ]; then echo "[calib2] ABORT truncated:$bad" >> $LOG; exit 1; fi
echo "[calib2] all chunks validated — global merge $(date -u +%H:%M:%S)" >> $LOG
python3 merge.py tape_merged.jsonl.gz tape_0.jsonl.gz tape_1.jsonl.gz tape_2.jsonl.gz tape_3.jsonl.gz tape_4.jsonl.gz >> $LOG 2>&1 || { echo '[calib2] ABORT merge' >> $LOG; exit 1; }
echo '[calib2] merged — smoke replay' >> $LOG
~/solana-arb/target/release/replay --tape tape_merged.jsonl.gz --config ~/solana-arb/config_live5.toml --decimals decimals.json --out /tmp/calib_smoke.jsonl --eval_start 463010000 --eval_end 463015000 --eval_every 2 >> $LOG 2>&1 || { echo '[calib2] ABORT smoke' >> $LOG; exit 1; }
tail -1 /tmp/calib_smoke.jsonl >> $LOG
echo "[calib2] launching TPE 100 $(date -u +%H:%M:%S)" >> $LOG
export TAPE=/home/ubuntu/substreams/tape_merged.jsonl.gz
~/optuna_env/bin/python ~/optuna/optuna_arb.py run 100 >> $LOG 2>&1 || { echo '[calib2] ABORT tpe' >> $LOG; exit 1; }
echo "[calib2] TPE done — trio $(date -u +%H:%M:%S)" >> $LOG
~/optuna_env/bin/python ~/optuna/optuna_arb.py random 50 >> ~/optuna/random.log 2>&1 &
~/optuna_env/bin/python ~/optuna/optuna_arb.py gp 40 >> ~/optuna/gp.log 2>&1 &
~/optuna_env/bin/python ~/optuna/optuna_arb.py pareto 60 >> ~/optuna/pareto.log 2>&1 &
wait
echo "[calib2] trio done — robustness top-5 $(date -u +%H:%M:%S)" >> $LOG
~/optuna_env/bin/python ~/optuna/optuna_arb.py robust arb_tpe 5 >> $LOG 2>&1
echo "[calib2] ALL DONE $(date -u +%H:%M:%S)" >> $LOG
