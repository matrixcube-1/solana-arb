#!/bin/bash
cd /home/ubuntu/solana-arb
source /home/ubuntu/secrets.env
export RUST_LOG=info
exec timeout 900 /home/ubuntu/solana-arb/target/release/solana-arb config_poc_fork.toml
