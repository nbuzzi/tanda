#!/bin/bash
# judge.sh build | run: the branch and a copy without the wake-up for late defaults, each with its own target folder
cd "$(dirname "$0")/.."; export PYTHONUTF8=1 CARGO_BUILD_JOBS=2 CARGO_PROFILE_DEV_OPT_LEVEL=1 CARGO_PROFILE_DEV_DEBUG=0
exe() { ls -t "$1"/debug/deps/judge-*.exe | head -1; }
limited() { local e; e=$(cygpath -wa "$1"); shift; python review/limit.py "$e" "$@"; }
if [ "$1" = build ]; then
  rm -rf target/good target/ctl; mkdir -p target/good target/ctl
  for m in good ctl; do tar --exclude=./target --exclude=./review --exclude=./.git -cf - . | tar -xf - -C target/$m; cp review/judge.rs target/$m/crates/check/tests/; done
  awk '/in self.given.pop|self.given.pop\(\)/{g=1} g && /self.tell_all\(var\);/{sub(/self.tell_all\(var\);/,"let _ = var;"); g=0} {print}' crates/check/src/waiting.rs > target/ctl/crates/check/src/waiting.rs
  diff crates/check/src/waiting.rs target/ctl/crates/check/src/waiting.rs && { echo "the control is no other program"; exit 1; }
  for m in good ctl; do rm -f target/t-$m/debug/deps/judge-*.exe; (cd target/$m && CARGO_TARGET_DIR=../t-$m cargo test -q -p tanda-check --test judge --no-run 2>&1 | grep -A6 "^error"); [ -n "$(exe target/t-$m)" ] || { echo "BUILD OF $m FAILED"; exit 1; }; done
  echo "judge $(cat review/commit)"; sha256sum "$(exe target/t-good)" "$(exe target/t-ctl)" | cut -c1-64; exit 0
fi
python review/late2.py || exit 1
export PROGRAMS=target/judge OUT=target/small RUST_MIN_STACK=67108864
echo "######## control: without the wake-up for late defaults, so the assertion has to fire"; SHRINK=1 limited "$(exe target/t-ctl)" --nocapture
echo "######## 7f49f32: it may never fire"; SHRINK=0 limited "$(exe target/t-good)" --nocapture
echo "######## the small ones on 7f49f32"; PROGRAMS=target/small SHRINK=0 limited "$(exe target/t-good)" --nocapture
