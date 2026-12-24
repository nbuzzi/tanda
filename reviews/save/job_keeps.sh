#!/usr/bin/env bash
# job_keeps.sh COMMIT: the small branch from main against main bdd1c26. A program that the checker refuses fails the job.
set -uo pipefail; P=$PWD/target/pure; N=$1; bad=0; echo "#### $N"
for c in bdd1c26 $N; do [ -x $P/tanda-$c ] || bash review/build-old.sh $c || exit 1; done
sha256sum $P/tanda-bdd1c26 $P/tanda-$N | cut -c1-20,65-; export TANDA_BIN=$P/tanda-$N CONTROL=$P/tanda-bdd1c26; cd review
for a in ${PARTS:-again:1 journals:1 rightly:2 race:16 edits:1 price:4}; do timeout -k 5 1500 python3 keeps.py ${a%:*} ${a#*:} 2>&1 | cut -c1-1200; c=$?; echo "== keeps:$a ended with $c"; [ $c = 0 ] || bad=1; done; exit $bad
