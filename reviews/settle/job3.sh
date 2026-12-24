#!/bin/bash
cd "$(dirname "$0")/.."; here=$PWD; export CARGO_PROFILE_DEV_OPT_LEVEL=1
rm -rf base; mkdir base; tar -xzf review/base.tgz -C base
for t in crates/check/tests base/crates/check/tests; do cp review/both.rs $t/both.rs; mkdir -p $t/both_common; sed "s/^struct Outside;/pub struct Outside;/" $t/common/mod.rs > $t/both_common/mod.rs; done
python3 -c "import sys; t = open('review/small.txt').read().split('\n@'); open('target/small', 'w').write('\0'.join(t))"
PROGRAMS=$here/target/small OUTCOMES=$here/target/s1 CARGO_TARGET_DIR=$here/target timeout 300 cargo test -q -p tanda-check --test both outcomes 2>&1 | grep "test result\|error"
(cd base; PROGRAMS=$here/target/small OUTCOMES=$here/target/s2 CARGO_TARGET_DIR=$here/target-main timeout 300 cargo test -q -p tanda-check --test both outcomes 2>&1 | grep "test result\|error")
python3 -c "
T = open('target/small').read().split('\0')
for t, a, b in zip(T, open('target/s1'), open('target/s2')): print(t.strip(), '\n   new ', a.strip()[:230], '\n   main', b.strip()[:230])"
rm -rf base crates/check/tests/both.rs crates/check/tests/both_common
