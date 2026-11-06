#!/bin/bash
# Final chain: waits for [chain] ALL DONE (trio+robust finished), then
#   best params -> holdout (eval_every=1, unique window) -> PedAnova -> report.
LOG=~/optuna/chain.log
P=~/optuna_env/bin/python
echo "[final] armed $(date -u +%H:%M:%S)" >> $LOG
while ! grep -q "ALL DONE" $LOG 2>/dev/null; do sleep 60; done
echo "[final] trio+robust done — best->holdout->importance $(date -u +%H:%M:%S)" >> $LOG
$P ~/optuna/optuna_arb.py best arb_tpe ~/optuna/best_params.json > ~/optuna/best.log 2>&1
$P ~/optuna/optuna_arb.py holdout ~/optuna/best_params.json > ~/optuna/holdout.json 2>&1
$P ~/optuna/optuna_arb.py importance arb_tpe > ~/optuna/importance.json 2>&1
echo "[final] HOLDOUT+PEDANOVA DONE $(date -u +%H:%M:%S)" >> $LOG
# Assemble verdict file
{ echo "=== VERDICT $(date -u +%H:%M:%S) ===";
  echo "--- BEST ---"; cat ~/optuna/best.log | tail -3;
  echo "--- HOLDOUT (eval_every=1, [463040000,463060000]) ---"; cat ~/optuna/holdout.json;
  echo "--- PEDANOVA ---"; cat ~/optuna/importance.json; } > ~/optuna/VERDICT.txt
echo "[final] VERDICT.txt written $(date -u +%H:%M:%S)" >> $LOG
