#!/bin/bash
# The same crate with 0.25 s in place of 10 s, in a copy, so that 1,000 tries after each other fit into the job
cd "$(dirname "$0")"; F=x/target/fix; rm -rf $F/crates $F/review; mkdir -p $F/review/x; cp -r ../Cargo.toml ../Cargo.lock ../crates $F/; cp -r x/src x/Cargo.* $F/review/x/
sed -i 's/^const PATIENCE: Duration = Duration::from_secs(10);/const PATIENCE: Duration = Duration::from_millis(250);/' $F/crates/window/src/x11.rs; grep -n '^const PATIENCE' $F/crates/window/src/x11.rs
cd $F/review/x && CARGO_TARGET_DIR=$PWD/../../t cargo build --release --bin hostile 2>&1 | grep -E '^error|Finished' -A6 | head -20
