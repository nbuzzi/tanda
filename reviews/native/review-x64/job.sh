#!/bin/bash
# Everything that this review runs on the laboratory: job.sh STEP... ; results in x64work/STEP.txt
# Works on a copy of its own (x64work/src), because others change the shared one while this runs.
TOP=${TOP:-$(cd "$(dirname "$0")/.."; pwd)}; W=$TOP/x64work; ROOT=$W/src; mkdir -p $ROOT; cd $ROOT
export CARGO_BUILD_JOBS=2 CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_TARGET_DIR=$TOP/target-x64
export VALGRIND_LIB=$W/vg/usr/libexec/valgrind
VG="$W/vg/usr/bin/valgrind --tool=callgrind --dump-instr=yes --smc-check=all-non-file"
T=$W/tanda; LOOK=$W/look
snap() { cd $TOP; tar -cf - Cargo.toml Cargo.lock rustfmt.toml crates docs bench review-x64 SPEC.md GUIDE.md README.md CHANGELOG.md site/src/content feedback tools 2>/dev/null | tar -xf - -C $ROOT; ls $ROOT; }
build() {
  cargo build --release -p tanda-cli && cp $TOP/target-x64/release/tanda $W/tanda
  cargo test --release -p tanda-x64 -p tanda-ir --no-run
  (cd review-x64/tool && cargo build --release && cp $TOP/target-x64/release/look $W/look)
  (cd bench/speed/rust && cargo build --release && mkdir -p $W/rust && find $TOP/target-x64/release -maxdepth 1 -type f -perm -u+x ! -name tanda ! -name look -exec cp {} $W/rust/ \;)
  ls $W/rust
}
borders() { python3 review-x64/borders.py $T; }
random() { TANDA_MODULES=${MODULES:-300000} cargo test --release -p tanda-x64 -- --nocapture 2>&1 | grep -v Compiling | tail -60; cargo test --release -p tanda-ir 2>&1 | grep "test result"; }
data() { python3 - <<P
import sys; sys.path.insert(0, "bench/speed"); import run, pathlib
d = pathlib.Path("$W/data"); d.mkdir(exist_ok=True); run.make_inputs(d); print(*d.iterdir())
P
}
count() {
  cd $W/data
  for p in ${PROGRAMS:-fib int_loop mandelbrot nbody sort_ints map_keys join_text word_freq csv_group json_rewrite}; do
    f=$ROOT/bench/speed/tanda/$p.tanda
    $LOOK $f $W/$p
    $VG --callgrind-out-file=$W/$p.vm.cg $T --seconds 3000 $f > $W/$p.vm.out 2> $W/$p.vm.err
    $VG --callgrind-out-file=$W/$p.native.cg $T --seconds 3000 --native $f > $W/$p.native.out 2> $W/$p.native.err
    $VG --callgrind-out-file=$W/$p.rust.cg $W/rust/$p > $W/$p.rust.out 2> $W/$p.rust.err
    for k in vm native rust; do echo "$p $k $(grep -h '^summary:\|^totals:' $W/$p.$k.cg | head -1) $(md5sum < $W/$p.$k.out | cut -c1-8)"; done
    python3 $ROOT/review-x64/hot.py $W/$p.native.cg $W/$p 14 > $W/$p.hot.txt 2>&1
    python3 $ROOT/review-x64/hot.py $W/$p.vm.cg $W/none 14 > $W/$p.vmhot.txt 2>&1
    rm -f $W/$p.*.cg
  done
}
native() { # only the machine code, with more blocks
  cd $W/data
  for p in ${PROGRAMS:-fib int_loop mandelbrot nbody sort_ints map_keys join_text word_freq csv_group json_rewrite}; do
    $LOOK $ROOT/bench/speed/tanda/$p.tanda $W/$p
    $VG --callgrind-out-file=$W/$p.native.cg $T --seconds 3000 --native $ROOT/bench/speed/tanda/$p.tanda > /dev/null 2>&1
    python3 $W/hot.py $W/$p.native.cg $W/$p 40 > $W/$p.hot.txt 2>&1
    rm -f $W/$p.native.cg
  done
}
ideas() { # what a change would bring, in a copy
  rm -rf $W/try; mkdir -p $W/try; tar -C $ROOT -cf - --exclude=site . | tar -C $W/try -xf -; mkdir -p $W/try/site; cp -r $ROOT/site/src $W/try/site/ 2>/dev/null
  export VALGRIND_LIB=$W/vg/usr/libexec/valgrind
  for idea in show maps texts joins lists; do
    (python3 $TOP/review-x64/try.py $W/try $idea && cd $W/try && cargo build --release -p tanda-cli 2>&1 | grep -A9 "^error" ; cp $TOP/target-x64/release/tanda $W/tanda-$idea)
    cd $W/data
    for p in ${PROGRAMS:-map_keys join_text word_freq csv_group json_rewrite}; do
      $W/vg/usr/bin/valgrind --tool=callgrind --smc-check=all-non-file --callgrind-out-file=$W/i.cg $W/tanda-$idea --seconds 3000 --native $ROOT/bench/speed/tanda/$p.tanda > $W/i.out 2> /dev/null
      echo "with $idea and all before: $p $(grep -h '^summary:\|^totals:' $W/i.cg | head -1) $(md5sum < $W/i.out | cut -c1-8)"
    done
  done; rm -f $W/i.cg
}
scale() {
  for kind in lines live prints texts ifs list records funcs; do for n in 1000 2000 4000 8000; do
    python3 review-x64/big.py $kind $n > $W/big.tanda
    echo "$kind $n: $(timeout 300 $LOOK $W/big.tanda 2>&1 | tail -1)"
    a=$($T $W/big.tanda 2>&1 | md5sum); b=$(timeout 300 $T --native $W/big.tanda 2>&1 | md5sum); [ "$a" = "$b" ] || echo "  DIFFERENT"
  done; done
}
for s in "$@"; do ( $s ) > $W/$s.txt 2>&1; echo "$s ended $? $(date +%T)" >> $W/log.txt; done
