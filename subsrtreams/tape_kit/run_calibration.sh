#!/bin/bash
# Orchestrateur : attend les 5 chunks -> merge -> sanity -> TPE puis Random.
cd ~/substreams
LOG=~/substreams/calibration.log
echo "[calib] waiting for extraction... $(date -u +%H:%M:%S)" >> $LOG
while true; do
  done0=$(grep -c 'ALL DONE' ~/substreams/extract0.log 2>/dev/null)
  done1=$(grep -c 'ALL DONE' ~/substreams/extract1.log 2>/dev/null)
  if [ "$done0" -ge 1 ] && [ "$done1" -ge 1 ]; then break; fi
  # dead-session detector: no tmux and not done = abort
  if ! tmux has-session -t extract0 2>/dev/null && [ "$done0" -lt 1 ]; then
    echo '[calib] ABORT: extract0 dead without ALL DONE' >> $LOG; exit 1
  fi
  if ! tmux has-session -t extract1 2>/dev/null && [ "$done1" -lt 1 ]; then
    echo '[calib] ABORT: extract1 dead without ALL DONE' >> $LOG; exit 1
  fi
  sleep 120
done
echo "[calib] extraction done $(date -u +%H:%M:%S) — merging" >> $LOG
python3 merge.py tape_merged.jsonl.gz tape_0.jsonl.gz tape_1.jsonl.gz tape_2.jsonl.gz tape_3.jsonl.gz tape_4.jsonl.gz >> $LOG 2>&1
echo "[calib] merged — smoke replay" >> $LOG
~/solana-arb/target/release/replay --tape tape_merged.jsonl.gz --config ~/solana-arb/config_live5.toml --decimals decimals.json --out /tmp/calib_smoke.jsonl --eval_start 463010000 --eval_end 463015000 --eval_every 2 >> $LOG 2>&1
tail -1 /tmp/calib_smoke.jsonl >> $LOG
echo "[calib] launching TPE 100 $(date -u +%H:%M:%S)" >> $LOG
TAPE=/home/ubuntu/substreams/tape_merged.jsonl.gz ~/optuna_env/bin/python ~/optuna/optuna_arb.py run 100 >> $LOG 2>&1
echo "[calib] TPE done — parallel trio (random50 + gp40 + pareto60) $(date -u +%H:%M:%S)" >> $LOG
export TAPE=/home/ubuntu/substreams/tape_merged.jsonl.gz
~/optuna_env/bin/python ~/optuna/optuna_arb.py random 50 >> ~/optuna/random.log 2>&1 &
~/optuna_env/bin/python ~/optuna/optuna_arb.py gp 40 >> ~/optuna/gp.log 2>&1 &
~/optuna_env/bin/python ~/optuna/optuna_arb.py pareto 60 >> ~/optuna/pareto.log 2>&1 &
wait
echo "[calib] trio done — robustness top-5 $(date -u +%H:%M:%S)" >> $LOG
~/optuna_env/bin/python ~/optuna/optuna_arb.py robust arb_tpe 5 >> $LOG 2>&1
echo "[calib] ALL DONE $(date -u +%H:%M:%S)" >> $LOG
