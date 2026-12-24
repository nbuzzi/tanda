#!/usr/bin/env bash
# job_behind2.sh OLD NEW: behind.py without the part `lost`, which has run
set -uo pipefail; P=$PWD/target/pure; bad=0; cd review; export CONTROL=$P/tanda-$1 ONLY_PART='stuck behind silent shared progress many big unreadable'
for c in $2 $1; do echo "#### behind on $c"; TANDA_BIN=$P/tanda-$c timeout -k 5 900 python3 behind.py 200 2>&1 | cut -c1-1500; r=$?; echo "== behind on $c ended with $r"; [ $r = 0 ] || bad=1; done; exit $bad
