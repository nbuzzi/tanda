#!/usr/bin/env bash
# The last look at loops
cd "$(dirname "$0")/.."; R=$PWD/review; mkdir -p $R/out; export CARGO_PROFILE_DEV_OPT_LEVEL=1 PYTHONIOENCODING=utf8 CARGO_TARGET_DIR=$R/target-tool
S=$SECONDS; say() { echo "=== $1 ($((SECONDS - S)) s)"; }
b() { grep -E "^error|Finished" -A9 | head -70; }
say "build cmp"; (cd review/cmp && cargo build 2>&1 | b); C=$R/target-tool/debug/review-cmp
say "jumps in arguments"; timeout 200 $C 7 1 110 > $R/out/c1.txt 2>&1 & timeout 200 $C 14 100000000 110 > $R/out/c2.txt 2>&1; wait; cat $R/out/c1.txt $R/out/c2.txt | cut -c1-2500
timeout 200 $C 9 300000000 80 > $R/out/c3.txt 2>&1 & timeout 200 $C 60 200000000 80 > $R/out/c4.txt 2>&1; wait; cat $R/out/c3.txt $R/out/c4.txt | cut -c1-2500
say copies; timeout 240 $C copies 2>&1 | cut -c1-330
say "memory of the checker"; (cd review/mem && cargo build 2>&1 | b); timeout 420 python3 review/mem.py $R/target-tool/debug/review-mem 2>&1 | cut -c1-200
say "build tanda"; CARGO_TARGET_DIR=$PWD/target cargo build -p tanda-cli 2>&1 | b; X=$PWD/target/debug/tanda
say params; timeout 300 python3 review/params.py $X 2>&1 | cut -c1-520
say "slow case"; timeout 100 python3 review/two.py $X
say "build tool"; (cd review/tool && cargo build 2>&1 | b); T=$R/target-tool/debug/review-tool
say model; for s in 1 2; do (cd /tmp && python3 $R/model2.py make 12000 $s $R/out/ps$s $R/out/ws$s && timeout 200 $T run $R/out/ps$s > $R/out/ran$s; python3 $R/model2.py compare $R/out/ran$s $R/out/ws$s $R/out/ps$s) > $R/out/model$s.txt 2>&1 & done; wait; cut -c1-1500 $R/out/model?.txt | head -40; rm -f $R/out/ps? $R/out/ws? $R/out/ran?
say repo; timeout 200 $T repo . > $R/out/repo.txt 2>&1; tail -1 $R/out/repo.txt; grep -E -A2 "\[(NOW|OTHER|other hir|other check)" $R/out/repo.txt | cut -c1-600 | head -40
say texts; for s in 11 12; do timeout 150 $T texts 1000000 $s > $R/out/texts$s.txt 2>&1 & done; wait; tail -qn1 $R/out/texts1?.txt; grep -hE -A2 "\[(NOW|OTHER)" $R/out/texts1?.txt | cut -c1-500 | head -60
say mutate; for s in 11 12; do timeout 150 $T mutate 250000 $s . > $R/out/mutate$s.txt 2>&1 & done; wait; tail -qn1 $R/out/mutate1?.txt; grep -hE -A2 "\[(NOW|OTHER)" $R/out/mutate1?.txt | cut -c1-500 | head -60
say labels; timeout 100 $T labels 200000 7 2>&1 | grep RESULT
say time; timeout 200 $T time
say end
