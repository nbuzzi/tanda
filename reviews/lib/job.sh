#!/usr/bin/env bash
# job.sh 1: closing and the loop in write_all; job.sh 2: the old programs and the tests
cd "$(dirname "$0")/.."; R=$PWD/review; . review/make.sh; NEW=bf83b62; export PYTHONUTF8=1 NEXT=1; ulimit -c 0; P=python3; X=$PWD/target/debug/tanda
for f in race closing hung; do $P -m py_compile review/$f.py || exit 1; done
make tanda $NEW . $PWD/target debug/tanda -p tanda-cli || exit 1
if [ "$1" = 1 ]; then
  say closing; timeout 900 $P review/closing.py $X 2>&1 | cut -c1-900
  make ending $NEW review/ending $R/target-ending debug/review-ending && { L=$(mktemp -d); rustc --edition=2021 --crate-name engine --crate-type=cdylib -O crates/ffi/tests/library/engine.rs -o $L/engine.so && say ending && timeout 100 $R/target-ending/debug/review-ending $L/engine.so 2>&1 | cut -c1-500; rm -rf "$L"; }
  say race; timeout 450 $P review/race.py $X 2>&1 | cut -c1-600
elif [ "$1" = 3 ]; then
  python3 -m py_compile review/app/app.py && { say app; timeout 500 $P review/app/app.py $X 2>&1 | cut -c1-900; }
  make ending $NEW review/ending $R/target-ending debug/review-ending && { L=$(mktemp -d); rustc --edition=2021 --crate-name engine --crate-type=cdylib -O crates/ffi/tests/library/engine.rs -o $L/engine.so && say ending && timeout 100 $R/target-ending/debug/review-ending $L/engine.so 2>&1 | cut -c1-500; rm -rf "$L"; }
  W=$(mktemp -d); cp -r review/old $W/; make "tanda main" bdd1c26 $W/old $R/target-old debug/tanda -p tanda-cli && { say "hung, main"; timeout 250 $P review/hung.py $R/target-old/debug/tanda plain 2>&1 | cut -c1-400; }; rm -rf "$W"
  say "hung, new"; timeout 300 $P review/hung.py $X closing 2>&1 | cut -c1-400
  say race; timeout 450 $P review/race.py $X 2>&1 | cut -c1-600
  say "closing again"; timeout 600 $P review/closing.py $X 2>&1 | grep -A2 -E "300 runs|60 stops|end of|Error" | cut -c1-600
else
  say kept; timeout 100 $P review/kept.py $X 2>&1 | cut -c1-500
  say lib; timeout 300 $P review/lib.py $X 2>&1 | cut -c1-600; say table; timeout 420 $P review/table.py $X 2>&1 | cut -c1-600
  make model $NEW review/closing $R/target-ending debug/review-closing && { say model; timeout 100 $R/target-ending/debug/review-closing 10000 3; }
  for t in "-p tanda-ffi" "-p tanda-host" "-p tanda-vm --test ending" "-p tanda-cli librar" "-p tanda-cli closing"; do say "$t"; timeout 500 cargo test $t 2>&1 | grep -E "^test result|FAILED|panicked|^error"; done
fi
say end
