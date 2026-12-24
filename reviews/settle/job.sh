#!/bin/bash
cd "$(dirname "$0")/.."; here=$PWD; export CARGO_PROFILE_DEV_OPT_LEVEL=1; s0=$SECONDS
say() { echo; echo "######## $* ($((SECONDS - s0)) s)"; }
rm -rf base; mkdir base; tar -xzf review/base.tgz -C base; mkdir -p target
grep -c look_back crates/check/src/settle.rs base/crates/check/src/settle.rs
for t in crates/check/tests base/crates/check/tests; do cp review/both.rs $t/both.rs; mkdir -p $t/both_common; sed "s/^struct Outside;/pub struct Outside;/" $t/common/mod.rs > $t/both_common/mod.rs; done
python3 review/gen.py $here/target/p1 1 60000 base
say build and run, new
(ulimit -v 8000000; PROGRAMS=$here/target/p1 OUTCOMES=$here/target/new1 CARGO_TARGET_DIR=$here/target timeout 420 cargo test -q -p tanda-check --test both outcomes 2>&1 | grep -v "^$" | tail -4)
say build and run, main
(cd base; ulimit -v 8000000; PROGRAMS=$here/target/p1 OUTCOMES=$here/target/main1 CARGO_TARGET_DIR=$here/target-main timeout 420 cargo test -q -p tanda-check --test both outcomes 2>&1 | grep -v "^$" | tail -4)
say differences; python3 review/diff.py target/p1 target/new1 target/main1
rm -rf crates/check/tests/both.rs crates/check/tests/both_common
rm -rf base; say end
