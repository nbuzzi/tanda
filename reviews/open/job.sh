#!/bin/bash
cd "$(dirname "$0")/.."; here=$PWD; export CARGO_PROFILE_DEV_OPT_LEVEL=1; s0=$SECONDS
say() { echo; echo "######## $* ($((SECONDS - s0)) s)"; }
rm -rf work; mkdir -p work/base work/no-same work/no-given target
tar -xzf review/base.tgz -C work/base || exit 1
for m in no-same no-given; do tar --exclude=./work --exclude=./target --exclude='./target-*' --exclude=./review -cf - . | tar -xf - -C work/$m; done
sed -i 's/^            all.extend(&watch.same);$//' work/no-same/crates/check/src/waiting.rs
sed -i 's/^            self.tell_all(var);$/            let _ = var;/' work/no-given/crates/check/src/waiting.rs
for m in no-same no-given; do cmp -s crates/check/src/waiting.rs work/$m/crates/check/src/waiting.rs && { echo "the control $m is no other program"; exit 1; }; grep -q '^\[workspace\]' work/$m/Cargo.toml || exit 1; done
[ -e work/base/crates/check/src/waiting.rs ] && { echo "base is not fc38502"; exit 1; }
diff crates/check/src/waiting.rs work/no-same/crates/check/src/waiting.rs; diff crates/check/src/waiting.rs work/no-given/crates/check/src/waiting.rs
python3 review/gen.py target/p 77 70000 work/base; python3 review/wild.py target/p 78 70000
build() { # name, folder: the program of this folder and no older one
  local dir=$here/target-$1; (cd $2 && cp $here/review/both.rs crates/check/tests/both.rs && touch crates/check/src/*.rs && CARGO_TARGET_DIR=$dir timeout 600 cargo test -p tanda-check --test both --no-run 2> $dir.log) || { echo "BUILD OF $1 FAILED"; tail -20 $dir.log; exit 1; }
  rm -f $here/target/both-$1; exe=$(sed -n 's/.*Executable.*(\(.*\))/\1/p' $dir.log); case $exe in /*) ;; *) exe=$2/$exe;; esac; cp "$exe" $here/target/both-$1 || exit 1; }
say build; build open $here || exit 1; for m in base no-same no-given; do build $m $here/work/$m || exit 1; done
echo "open $(cat review/commit), base fc38502"; sha256sum target/both-open target/both-base target/both-no-same target/both-no-given
go() { rm -f target/o-$1.*; (ulimit -v 12000000; PROGRAMS=target/p OUTCOMES=target/o-$1 SECONDS_=$2 timeout $(($2 + 60)) target/both-$1 -q outcomes 2>&1 | grep "test result"); }
say outcomes; go base 240; go open 240; go no-same 60; go no-given 60
say controls; python3 review/diff.py target/p target/o-no-same target/o-base differ; python3 review/diff.py target/p target/o-no-given target/o-base differ
say open against base: nothing may differ; python3 review/diff.py target/p target/o-open target/o-base same
say growth; for kind in 0 1 2 3 4 5 6 7; do for w in base open; do for n in 500 1000 2000 4000 8000 16000; do
  printf '%-5s' $w; (ulimit -v 8000000; KIND=$kind N=$n timeout 45 target/both-$w growth --nocapture 2>&1 | grep -o "TIME.*") || { echo "no answer in 45 s: kind $kind, $n"; break; }
done; done; done
say tests; rm -f crates/check/tests/both.rs; CARGO_TARGET_DIR=$here/target-open timeout 300 cargo test -p tanda-check 2>&1 | grep "^test result\|FAILED\|failed\|panicked\|^error" | tail -20
rm -rf work; say end
