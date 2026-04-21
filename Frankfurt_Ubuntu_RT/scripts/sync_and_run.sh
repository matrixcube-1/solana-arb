#!/bin/bash
exec > /tmp/sync_run.log 2>&1
cp -f /tmp/main.rs /tmp/solana-arb-sync/src/main.rs
cp -f /tmp/shred_decoder.rs /tmp/solana-arb-sync/crates/arb-network/src/shred_decoder.rs
cp -f /tmp/lib.rs /tmp/solana-arb-sync/crates/arb-network/src/lib.rs
bash /tmp/deploy_decoder.sh
echo '====DECODER STATS===='
grep SHRED-DEC /tmp/decoder_deploy.log | tail -10
echo '====TEST RESULTS===='
grep 'test result' /tmp/decoder_deploy.log
echo '====BUILD STATUS===='
grep BUILD_EXIT /tmp/decoder_deploy.log
