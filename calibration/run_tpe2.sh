#!/bin/bash
cd /home/ubuntu/optuna
export TAPE=/home/ubuntu/substreams/tape_merged.jsonl.gz
exec /home/ubuntu/optuna_env/bin/python /home/ubuntu/optuna/optuna_arb.py run 70
