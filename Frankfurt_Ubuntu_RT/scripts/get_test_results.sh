#!/bin/bash
# Parse test results from test.log
cd /opt/solana-arb

echo "=== TEST SUMMARY ==="
grep -E "^test result:" test.log | tail -30

echo ""
echo "=== TOTAL PASSED ==="
grep -oP '\d+ passed' test.log | awk '{s+=$1} END {print s}'

echo ""
echo "=== TOTAL FAILED ==="
grep -oP '\d+ failed' test.log | awk '{s+=$1} END {print s}'

echo ""
echo "=== TOTAL IGNORED ==="
grep -oP '\d+ ignored' test.log | awk '{s+=$1} END {print s}'

echo ""
echo "=== FINAL STATUS ==="
grep "TESTS_DONE_EXIT_CODE" test.log

echo ""
echo "=== FAILURES (if any) ==="
grep -B 2 "FAILED" test.log | head -30

echo ""
echo "=== CRATES TESTED ==="
grep -oP "Running [^ ]+" test.log | sort -u
