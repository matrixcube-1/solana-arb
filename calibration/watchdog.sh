#!/bin/bash
# Health watchdog: every 15 min checks the study is still making progress.
# STALL = no new completions twice in a row while driver should be alive.
# FAIL-STORM = >5 new FAILs between checks.
LOG=~/optuna/watchdog.log
P=~/optuna_env/bin/python
last_done=-1; stall_count=0; last_fail=0
while true; do
  sleep 900
  if ! pgrep -f "optuna_arb.py run" > /dev/null; then
    echo "[wd] $(date -u +%H:%M:%S) driver gone — watchdog exits" >> $LOG
    break
  fi
  read done fail <<< $($P - << "PY"
import optuna
st = optuna.load_study(study_name="arb_tpe", storage="sqlite:////home/ubuntu/optuna/optuna_arb.db")
d = sum(1 for t in st.trials if t.state.name == "COMPLETE")
f = sum(1 for t in st.trials if t.state.name == "FAIL")
print(d, f)
PY
)
  workers=$(pgrep -f "replay.*tape" | wc -l)
  if [ "$done" == "$last_done" ]; then stall_count=$((stall_count+1)); else stall_count=0; fi
  last_done=$done
  newfail=$((fail-last_fail)); last_fail=$fail
  msg="[wd] $(date -u +%H:%M:%S) done=$done fail=$fail workers=$workers stall=$stall_count"
  [ $stall_count -ge 2 ] && msg="$msg << STALL"
  [ $newfail -gt 5 ] && msg="$msg << FAIL-STORM(+$newfail)"
  [ $workers -eq 0 ] && msg="$msg << NO-WORKERS"
  echo "$msg" >> $LOG
done
