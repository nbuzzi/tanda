#!/usr/bin/env bash
# All of part 1 on Linux. Each part writes a file below review/out.
cd "$(dirname "$0")/.."; R=$PWD/review; mkdir -p $R/out; export CARGO_PROFILE_DEV_OPT_LEVEL=1 PYTHONIOENCODING=utf8
S=$SECONDS; say() { echo "=== $1 ($((SECONDS - S)) s)"; }
say "build tool"; (cd review/tool && CARGO_TARGET_DIR=$R/target-tool cargo build 2>&1 | grep -E "^error|^warning: unused|-->|Finished" -A6 | head -60)
T=$R/target-tool/debug/review-tool
say "build tanda"; cargo build -p tanda-cli 2>&1 | tail -2; X=$PWD/target/debug/tanda
if [ -x $T ]; then
  say repo; timeout 300 $T repo . > $R/out/repo.txt 2>&1; tail -1 $R/out/repo.txt
  say texts; for s in 1 2; do timeout 200 $T texts 1500000 $s > $R/out/texts$s.txt 2>&1 & done; wait; tail -qn1 $R/out/texts?.txt
  say plain; for s in 3 4; do timeout 200 $T texts 1500000 $s plain > $R/out/plain$s.txt 2>&1 & done; wait; tail -qn1 $R/out/plain?.txt
  say mutate; for s in 1 2; do timeout 240 $T mutate 400000 $s . > $R/out/mutate$s.txt 2>&1 & done; wait; tail -qn1 $R/out/mutate?.txt
  say labels; timeout 100 $T labels 400000 1 > $R/out/labels.txt 2>&1; grep RESULT $R/out/labels.txt
  say time; timeout 200 $T time > $R/out/time.txt 2>&1; cat $R/out/time.txt
  say model; for s in 1 2; do (cd /tmp && python3 $R/model.py make 15000 $s $R/out/ps$s $R/out/ws$s && timeout 300 $T run $R/out/ps$s > $R/out/ran$s; python3 $R/model.py compare $R/out/ran$s $R/out/ws$s $R/out/ps$s) > $R/out/model$s.txt 2>&1 & done; wait; grep -h RESULT $R/out/model?.txt; rm -f $R/out/ps? $R/out/ws? $R/out/ran?
fi
if [ -z "$TOOL" ] && [ -x $X ]; then
  say cases; python3 review/battery.py $X review/cases.txt > $R/out/cases.txt 2>&1; python3 review/battery.py $X review/broken.txt fix > $R/out/broken.txt 2>&1; wc -l $R/out/cases.txt $R/out/broken.txt
  say memory; timeout 500 python3 review/memory.py $X > $R/out/memory.txt 2>&1; cat $R/out/memory.txt
fi
[ -n "$TOOL" ] && { say extra; bash review/extra.sh; say end; exit; }
say "random programs of the repository"; cargo test -p tanda-vm --test compare --no-run 2>&1 | tail -1
PROGRAMS=60000 SEED=500000 timeout 420 cargo test -p tanda-vm --test compare random -- --nocapture 2>&1 | grep -E "with a value|test result|panicked" 
say end
