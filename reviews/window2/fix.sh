#!/bin/bash
# My proposal for the Unix socket, tried in a copy: never more than 64 KB in one write
cd "$(dirname "$0")"; F=x/target/fix; rm -rf $F/crates $F/review; mkdir -p $F/review/x; cp -r ../Cargo.toml ../Cargo.lock ../crates $F/; cp -r x/src x/Cargo.* $F/review/x/
W=$F/crates/window/src/x11/wire.rs; grep -c 'match stream.write(bytes) {' $W; sed -i 's/match stream.write(bytes) {/match stream.write(\&bytes[..bytes.len().min(1 << 16)]) {/' $W; grep -n 'min(1 << 16)' $W
cd $F/review/x && CARGO_TARGET_DIR=$PWD/../../t cargo build --release --bin hostile 2>&1 | grep -E '^error|Finished' -A6 | head -20
