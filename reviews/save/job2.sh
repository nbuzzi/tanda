#!/usr/bin/env bash
# From the root of the folder: 52078e9 as a control for split.py, then what is there, then the parts given
set -u; T=$PWD/target; C=52078e9
if [ ! -x $T/release/tanda-$C ]; then rm -rf review/old-src; mkdir -p review/old-src && tar -xzf review/old-$C.tar.gz -C review/old-src && (cd review/old-src && CARGO_TARGET_DIR=$T cargo build --release -p tanda-cli 2>&1 | tail -1) && cp $T/release/tanda $T/release/tanda-$C; rm -rf review/old-src; fi
touch crates/*/src/lib.rs crates/cli/src/main.rs; cargo build --release -p tanda-cli 2>&1 | tail -1; sha256sum $T/release/tanda $T/release/tanda-$C crates/host/src/store.rs crates/host/src/tree.rs
(cd review && python3 -m py_compile *.py && echo scripts are right)
echo "#### 2748b3d"; export STRICT=1; bash review/all.sh split
echo "#### the control: $C"; TANDA_BIN=$T/release/tanda-$C bash review/all.sh split:double
echo "#### 2748b3d"; bash review/all.sh "$@"
