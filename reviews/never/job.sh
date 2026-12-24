#!/bin/bash
cd "$(dirname "$0")/.."; here=$PWD; began=$SECONDS; ulimit -c 0
say() { echo; echo "######## $* ($((SECONDS - began)) s)"; }
say build; . review/build.sh
sed 's#\.\./\.\./crates#../base/crates#' review/embed/Cargo.toml > base/embed.toml; rm -rf embed-main; mkdir embed-main; cp -r review/embed/src embed-main/; mv base/embed.toml embed-main/Cargo.toml
cp Cargo.lock review/embed/; cp Cargo.lock embed-main/; rm -f target-e1/debug/never-embed target-e2/debug/never-embed
(cd review/embed && CARGO_TARGET_DIR=$here/target-e1 cargo build -q 2>&1 | tail -20); (cd embed-main && CARGO_TARGET_DIR=$here/target-e2 cargo build -q 2>&1 | tail -20)
sha256sum target-e1/debug/never-embed target-e2/debug/never-embed || exit 1
say known programs, four ways; timeout 300 python3 review/forms.py $own $main target-e1/debug/never-embed target-e2/debug/never-embed 2>&1
say random programs against a model; timeout 300 python3 review/never.py $own $main 240 2>&1 | cut -c1-1500
say its own tests; for p in "tanda-vm --test source" "tanda-check --test mixed" "tanda-cli"; do (ulimit -v 8000000; timeout 500 cargo test -q -p $p 2>&1 | grep "test result\|FAILED\|panicked\|^error" | cut -c1-300); done
rm -rf base embed-main; say end
