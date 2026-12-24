#!/usr/bin/env bash
# job.sh STEP...: one turn on the laboratory. Its own folder is target-verify-x64; valgrind is the one of the review.
TOP="$(cd "$(dirname "$0")/.."; pwd)"; V=$TOP/target-verify-x64; S=$V/src; O=$V/out; mkdir -p $S $O $V/data
export CARGO_BUILD_JOBS=2 CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_TARGET_DIR=$V VALGRIND_LIB=$TOP/x64work/vg/usr/libexec/valgrind
VG="$TOP/x64work/vg/usr/bin/valgrind --tool=callgrind --smc-check=all-non-file"
ALL="fib int_loop mandelbrot nbody sort_ints map_keys join_text word_freq csv_group json_rewrite"
sum() { echo "$1 $(grep -h '^summary:\|^totals:' $2 | head -1 | tr -dc 0-9) $(md5sum < $3 | cut -c1-8)"; }
build() {
  cd $TOP; cp -r --parents Cargo.toml Cargo.lock crates bench docs SPEC.md GUIDE.md README.md CHANGELOG.md review-x64 review-verify-x64 $S/; mkdir -p $S/site/src; cp -r site/src/. $S/site/src/
  cd $S; cargo build --release -p tanda-cli 2>&1 | tail -3 && cp $V/release/tanda $V/tanda
  (cd review-x64/tool && cargo build --release 2>&1 | tail -3; cp $V/release/look $V/look)
  (cd bench/speed/rust && cargo build --release 2>&1 | tail -3; mkdir -p $V/rust; for p in $ALL; do cp $V/release/$p $V/rust/; done); ls $V/rust
  python3 -c "
import sys,pathlib; sys.path.insert(0,'bench/speed'); import run; run.make_inputs(pathlib.Path('$V/data'))"; ls $V/data
}
count() { cd $V/data; for p in $ALL; do [ -f $O/$p.hot ] && continue; f=$S/bench/speed/tanda/$p.tanda; $V/look $f $V/$p
  $VG --callgrind-out-file=$V/vm.cg $V/tanda --seconds 3000 $f > $V/vm.o 2>/dev/null; sum "$p interpreter" $V/vm.cg $V/vm.o
  $VG --dump-instr=yes --callgrind-out-file=$V/n.cg $V/tanda --seconds 3000 --native $f > $V/n.o 2>/dev/null; sum "$p native" $V/n.cg $V/n.o
  $VG --callgrind-out-file=$V/r.cg $V/rust/$p > $V/r.o 2>/dev/null; sum "$p rust" $V/r.cg $V/r.o
  python3 $S/review-x64/hot.py $V/n.cg $V/$p 14 > $O/$p.hot 2>&1; done; rm -f $V/*.cg; }
same() { cd $S/review-verify-x64; for f in *.tanda; do $V/tanda --all $f > $V/a 2>&1; a=$?; $V/tanda --all --native $f > $V/b 2>&1; b=$?; echo "$f $a $b $(wc -l < $V/a) lines"; cmp $V/a $V/b && echo same; tail -3 $V/a; done; }
borders() { cd $S; python3 review-x64/borders.py $V/tanda | cut -c1-200; }
deep() { cd $V; for n in 500 4000 17000; do python3 $S/review-x64/big.py deep $n > d.tanda; for k in "" --native; do timeout 300 ./tanda --seconds 250 $k d.tanda > d.o 2>&1; echo "$n [$k] exit $? $(tail -2 d.o | cut -c1-160 | tr '\n' '|')"; done; done; }
idea() { # each alone, on a fresh copy of what it changes
  for i in $*; do [ -f $O/idea-$i ] && continue; rm -rf $V/try; mkdir $V/try; cp -r $S/. $V/try/; w=$i; [ $i = joins ] && w="texts joins"
    python3 - $V/try $w <<P || continue
import re,sys; t=open("$S/review-x64/try.py").read().replace('assert "x64work" in str(root.resolve())','assert "target-verify-x64" in str(root.resolve())'); exec(t)
P
    python3 $S/review-verify-x64/fix.py $V/try $w || continue
    (cd $V/try; cargo build --release -p tanda-cli 2>&1 | grep -A12 '^error'); cmp -s $V/release/tanda $V/tanda && { echo "$i: nothing new was built"; continue; }; cp $V/release/tanda $V/tanda-$i
    cd $V/data; for p in map_keys word_freq join_text csv_group json_rewrite sort_ints; do $VG --callgrind-out-file=$V/i.cg $V/tanda-$i --seconds 3000 --native $S/bench/speed/tanda/$p.tanda > $V/i.o 2>/dev/null; sum "$i $p" $V/i.cg $V/i.o; done | tee $O/idea-$i
    $V/tanda-$i --native $S/review-verify-x64/maperr.tanda 2>&1 | md5sum; $V/tanda $S/review-verify-x64/maperr.tanda 2>&1 | md5sum; done; }
grow() { cd $V; for n in 1000 2000 4000; do python3 $S/review-x64/big.py live $n > l.tanda; $VG --callgrind-out-file=l.cg ./look l.tanda 2>/dev/null; echo "live $n $(grep -h '^summary:\|^totals:' l.cg | head -1)"; python3 $S/review-x64/hot.py l.cg none 12 2>/dev/null | head -14; done; }
[ -x $V/tanda ] || build > $O/build.txt 2>&1; tail -20 $O/build.txt
for s in "$@"; do echo "== $s $(date +%T)"; ${s//:/ } 2>&1 | tee -a $O/$(echo $s | tr ': ' '--').txt; done; date +%T
