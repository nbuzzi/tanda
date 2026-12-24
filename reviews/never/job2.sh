#!/bin/bash
# The random part again, with the binaries of the first job, and the tests that had no time
cd "$(dirname "$0")/.."; ulimit -c 0; sha256sum -c review/sums || exit 1; export CARGO_TARGET_DIR=$PWD/target CARGO_PROFILE_DEV_OPT_LEVEL=1
echo "######## random programs against a model"; timeout 300 python3 review/never.py target/both/own target/both/main 200 2>&1 | cut -c1-1500
for p in "tanda-check --test mixed" "tanda-vm --test source a_value_that_never_comes" "tanda-cli --test binary"; do echo "######## $p"; (ulimit -v 8000000; timeout 600 cargo test -q -p $p 2>&1 | grep "test result\|FAILED\|panicked\|^error" | cut -c1-300); done; echo "######## end"
