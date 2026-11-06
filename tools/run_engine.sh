#!/bin/bash
cd ~/solana-arb
LOG=~/logs/soak_$(date +%Y%m%d_%H%M).log
mkdir -p ~/logs
tmux kill-session -t engine 2>/dev/null
tmux new-session -d -s engine "bash -lc 'source ~/secrets.env; RUST_LOG=info ~/solana-arb/target/release/solana-arb config_live5.toml 2>&1 | tee $LOG'"
echo "engine started, log: $LOG"
