#!/usr/bin/env bash
# bash review/buildvm.sh main|vm|bad
set -u; cd "$(dirname "$0")"; mkdir -p work bin; v=$1
s=$(cat src/$v.tar vmdrivers/vmrun.rs bad.py | sha256sum | cut -c1-16)
if [ "$(cat work/$v.stamp 2>/dev/null)" != "$s" ]; then
  rm -rf work/$v/crates; mkdir -p work/$v; tar -xmf src/$v.tar -C work/$v; mkdir -p work/$v/crates/vm/examples; cp vmdrivers/vmrun.rs work/$v/crates/vm/examples/
  [ $v = bad ] && { python3 bad.py work/bad || exit 1; }; echo $s > work/$v.stamp
fi
cd work/$v; export CARGO_TARGET_DIR=$PWD/../target-$v
cargo build --release -q -p tanda-vm --example vmrun 2>&1 | tail -30; cp $CARGO_TARGET_DIR/release/examples/vmrun ../../bin/vmrun-$v || exit 1
[ $v = bad ] || { cargo build --release -q -p tanda-cli --bin tanda 2>&1 | tail -30; cp $CARGO_TARGET_DIR/release/tanda ../../bin/tanda-$v || exit 1; }
