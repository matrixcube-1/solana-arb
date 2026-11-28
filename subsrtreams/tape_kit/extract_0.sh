#!/bin/bash
cd ~/substreams
export SUBSTREAMS_API_KEY="${SUBSTREAMS_API_KEY:?set in environment}"
S=463000000; E=463060000
for i in 0 1 4; do
  echo "[extract] chunk_$i start $(date -u +%H:%M:%S)"
  for try in 1 2 3; do
    substreams run -e accounts.mainnet.sol.streamingfast.io:443 chunk_$i.yaml filtered_accounts -s $S -t $E --limit-processed-blocks 70000 -o jsonl 2>extract_$i.err | gzip > tape_$i.jsonl.gz
    last=$(zcat tape_$i.jsonl.gz 2>/dev/null | tail -1 | grep -oE '@block":[0-9]+' | grep -oE '[0-9]+' | head -1)
    if { [ -n "$last" ] && [ "$last" -ge $((E-200)) ]; } || grep -q 'Usage Report' extract_$i.err; then
      echo "[extract] chunk_$i OK last=$last"; break
    fi
    echo "[extract] chunk_$i retry $try last=$last"; sleep 30
  done
done
echo '[extract] ALL DONE'
