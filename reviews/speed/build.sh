#!/usr/bin/env bash
# bash review/build.sh VERSION... : unpacks and builds the command and, when it is there, the driver
set -u
cd "$(dirname "$0")"; mkdir -p work bin
for v in "$@"; do
  s=$(sha256sum src/$v.tar | cut -c1-16)
  if [ "$(cat work/$v.stamp 2>/dev/null)" != "$s" ]; then rm -rf work/$v/crates; mkdir -p work/$v; tar -xmf src/$v.tar -C work/$v; echo $s > work/$v.stamp; fi
  mkdir -p work/$v/crates/cli/examples
  D='s/#NONE#//'; grep -q 'pub diffs' work/$v/crates/host/src/lib.rs && D='s:/\*DIFFS\*/:diffs\: plan,:'
  for d in drivers/*.rs; do [ -f "$d" ] || continue; t=work/$v/crates/cli/examples/$(basename $d); sed "$D" $d > work/x.rs; cmp -s work/x.rs $t || cp work/x.rs $t; done
  what="--bin tanda"; for d in ${DRIVERS:-}; do what="$what --example $d"; done
  echo "== $v $(date +%T)"
  (cd work/$v && CARGO_TARGET_DIR=$PWD/../target-$v cargo build --release -q -p tanda-cli $what 2>&1 | grep -v '^warning: unused' | tail -${TAIL:-40})
  cp work/target-$v/release/tanda bin/tanda-$v 2>/dev/null
  for d in ${DRIVERS:-}; do cp work/target-$v/release/examples/$d bin/$d-$v 2>/dev/null; done
done
ls -la bin; date +%T
