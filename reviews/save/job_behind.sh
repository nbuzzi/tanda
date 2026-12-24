#!/usr/bin/env bash
# job_behind.sh OLD MIDDLE NEW: behind.py on OLD (has to show findings 1 to 4) and NEW, split.py overlapped on MIDDLE (has to show the doubt) and NEW
set -uo pipefail; P=$PWD/target/pure; bad=0; O=$1 M=$2 N=$3
for c in "$@"; do [ -x $P/tanda-$c ] || bash review/build-old.sh $c || exit 1; done
sha256sum $(for c in "$@"; do echo $P/tanda-$c; done) | cut -c1-20,65-; cd review; export CONTROL=$P/tanda-$O
part() { echo "#### $1 on $2"; TANDA_BIN=$P/tanda-$2 timeout -k 5 $3 python3 ${@:4} 2>&1 | cut -c1-1500; r=$?; echo "== $1 on $2 ended with $r"; [ $r = 0 ] || bad=1; }
part behind $N 600 behind.py 200; part behind $O 600 behind.py 200; part overlapped $N 400 split.py overlapped; part overlapped $M 400 split.py overlapped; exit $bad
