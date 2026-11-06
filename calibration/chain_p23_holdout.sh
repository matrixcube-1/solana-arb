#!/bin/bash
# Quand t24hold.summary apparait -> lance le holdout p23 (profil HFT)
while [ ! -s /tmp/t24hold.summary ]; do sleep 60; done
echo "[p23] t24 holdout done 22:38:40" >> /home/ubuntu/optuna/chain.log
/home/ubuntu/solana-arb/target/release/replay --tape /home/ubuntu/substreams/tape_merged.jsonl.gz --config /home/ubuntu/solana-arb/config_live5.toml --decimals /home/ubuntu/substreams/decimals.json --params /tmp/p23params.json --out /tmp/p23hold.jsonl --eval_start 463040000 --eval_end 463060000 --eval_every 1 --hot_window_ms 1524 --hot_pool_cap 398 --full_scan_every 133 2>/tmp/p23hold.err
tail -1 /tmp/p23hold.jsonl > /tmp/p23hold.summary
echo "[p23] holdout done 22:38:40" >> /home/ubuntu/optuna/chain.log
