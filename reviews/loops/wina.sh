#!/usr/bin/env bash
R=$PWD/review; O=$R/outwin; mkdir -p $O; export PYTHONIOENCODING=utf8 PYTHONUTF8=1
(cd review/tool && CARGO_TARGET_DIR=$R/target-tool cargo build 2>&1 | tail -1); T=$R/target-tool/debug/review-tool.exe
s=$SECONDS; timeout 100 $T repo . > $O/repo.txt 2>&1; echo "repo $?"; tail -1 $O/repo.txt
timeout 100 $T texts 400000 1 > $O/texts1.txt 2>&1 & timeout 100 $T texts 400000 3 plain > $O/plain3.txt 2>&1 & timeout 100 $T mutate 100000 1 . > $O/mutate1.txt 2>&1 & timeout 100 $T labels 100000 1 > $O/labels.txt 2>&1 & wait
for f in texts1 plain3 mutate1 labels; do echo "== $f"; tail -2 $O/$f.txt | cut -c1-700; done
echo "== time"; timeout 60 $T time 2>&1 | tee $O/time.txt
for s in 1 2; do (python review/model.py make 6000 $s $O/ps$s $O/ws$s && timeout 100 $T run $O/ps$s > $O/ran$s; python review/model.py compare $O/ran$s $O/ws$s $O/ps$s) > $O/model$s.txt 2>&1 & done; wait; tail -n 3 $O/model?.txt | cut -c1-600
echo "$SECONDS s"
