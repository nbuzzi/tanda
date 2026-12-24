#!/usr/bin/env bash
# From the root of the folder: both binaries, then the parts that decide
set -u; T=$PWD/target
if [ ! -x $T/release/tanda-3251f25 ]; then rm -rf review/old-src; mkdir -p review/old-src && tar -xzf review/old-3251f25.tar.gz -C review/old-src && (cd review/old-src && CARGO_TARGET_DIR=$T cargo build --release -p tanda-cli 2>&1 | tail -1) && cp $T/release/tanda $T/release/tanda-3251f25; rm -rf review/old-src; fi
touch crates/*/src/lib.rs crates/cli/src/main.rs; cargo build --release -p tanda-cli 2>&1 | tail -1; sha256sum $T/release/tanda $T/release/tanda-3251f25 crates/host/src/store.rs crates/host/src/tree.rs
(cd review && python3 -m py_compile *.py && echo scripts are right)
echo "#### the control: 3251f25"; TANDA_BIN=$T/release/tanda-3251f25 bash review/all.sh diskerr
echo "#### 8e52544"; export STRICT=1; bash review/all.sh diskerr revert:600 circles:240,1 nested:300
