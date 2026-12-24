#!/bin/bash
# Memory and time, with the binaries of the first job; then the tests of the branch itself
cd "$(dirname "$0")/.."; ulimit -c 0; [ -x target/both/own ] && [ -x target/both/main ] || { echo "the first job has not built them"; exit 1; }; sha256sum target/both/own target/both/main
timeout 900 python3 review/cuts.py target/both/own target/both/main 2>&1; echo "######## loops"; timeout 500 python3 review/loops.py target/both/own target/both/main 2>&1
export CARGO_TARGET_DIR=$PWD/target CARGO_PROFILE_DEV_OPT_LEVEL=1 CARGO_PROFILE_DEV_DEBUG=0
for p in std vm host ffi embed; do echo "######## $p"; (ulimit -v 12000000; timeout 200 cargo test -q -p tanda-$p 2>&1 | grep "^test result\|FAILED\|panicked\|^error" | cut -c1-250); done; echo "######## end"
