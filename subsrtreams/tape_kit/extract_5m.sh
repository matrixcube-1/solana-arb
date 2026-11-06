#!/bin/bash
# Extraction 5M slots (~23-25 j) — fenêtres de 500k, 5 chunks en parallele,
# retry x3, resume au grain fenetre (un f_*.done marque chaque pas).
# Usage: extract_5m.sh <start_slot> <end_slot>   ex: extract_5m.sh 458000000 463000000
cd ~/substreams
export SUBSTREAMS_API_KEY="${SUBSTREAMS_API_KEY:?set in environment}"
S=${1:-458000000}; E=${2:-463000000}; W=500000
mkdir -p ~/substreams/tape_5m
for ((w=S; w<E; w+=W)); do
  we=$((w+W)); [ $we -gt $E ] && we=$E
  for i in 0 1 2 3 4; do
    f=~/substreams/tape_5m/w${w}_c$i
    [ -f "$f.done" ] && continue
    ( for try in 1 2 3; do
        substreams run -e accounts.mainnet.sol.streamingfast.io:443 \
          chunk_$i.yaml filtered_accounts -s $w -t $we \
          --limit-processed-blocks $((W+20000)) -o jsonl 2>"$f.err" \
          | gzip > "$f.jsonl.gz"
        if grep -q "Completed successfully" "$f.err"; then touch "$f.done"; break; fi
        echo "[5m] w$w c$i retry $try $(date -u +%H:%M:%S)" >> ~/substreams/extract_5m.log
        sleep 30
      done ) &
  done
  wait
  echo "[5m] window $w-$we done $(date -u +%H:%M:%S)" >> ~/substreams/extract_5m.log
done
echo "[5m] ALL DONE $(date -u +%H:%M:%S)" >> ~/substreams/extract_5m.log
