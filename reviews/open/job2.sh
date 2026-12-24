#!/bin/bash
# Late defaults, with the binaries of the first job, whose sums have to be the same
cd "$(dirname "$0")/.."; sha256sum -c review/sums || exit 1
python3 review/late.py
go() { rm -f target/l-$1.*; (ulimit -v 12000000; PROGRAMS=target/late OUTCOMES=target/l-$1 SECONDS_=100 timeout 160 target/both-$1 -q outcomes 2>&1 | grep "test result"); }
for w in base open no-given no-same; do go $w; done
echo "######## control: without the wake-up for late defaults"; python3 review/diff.py target/late target/l-no-given target/l-base differ
echo "######## control: without the wake-up for types that became one"; python3 review/diff.py target/late target/l-no-same target/l-base differ | head -4
echo "######## open against base: nothing may differ"; python3 review/diff.py target/late target/l-open target/l-base same
