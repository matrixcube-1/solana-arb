#!/bin/bash
cd ~/substreams
export SUBSTREAMS_API_KEY="${SUBSTREAMS_API_KEY:?set in environment}"
S=463000000; E=463180000
for i in 0 1 2 3 4; do
  echo "[extract] chunk_$i start $(date -u +%H:%M:%S)"
  for try in 1 2 3; do
    substreams run -e accounts.mainnet.sol.streamingfast.io:443 chunk_$i.yaml filtered_accounts -s $S -t $E --limit-processed-blocks 190000 -o jsonl 2>extract_$i.err | gzip > tape_$i.jsonl.gz
    if grep -q 'Completed successfully' extract_$i.err; then echo "[extract] chunk_$i OK"; break; fi
    echo "[extract] chunk_$i retry $try"; tail -2 extract_$i.err; sleep 20
  done
done
echo '[extract] ALL DONE'
