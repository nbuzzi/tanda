#!/bin/bash
cd "$(dirname "$0")/.."; here=$PWD; began=$SECONDS; ulimit -c 0
say() { echo; echo "######## $* ($((SECONDS - began)) s)"; }
say build; . review/build.sh
say ways to go deeper; timeout 300 python3 review/ways.py $own $main 2>&1
say random changes; timeout 300 python3 review/half.py $own $main 240 2>&1 | cut -c1-3500
say from Rust; cp Cargo.lock review/embed/; rm -f target-e/debug/limits-embed; (cd review/embed && CARGO_TARGET_DIR=$here/target-e cargo build -q 2>&1 | tail -20); (ulimit -v 4000000; timeout 200 target-e/debug/limits-embed 2>&1)
say TOML and YAML; timeout 500 python3 review/texts.py $own $main 120 2>&1 | cut -c1-900
say end
