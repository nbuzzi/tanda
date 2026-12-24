#!/usr/bin/env bash
# What split.py did not reach the first time; `others` also on older commits
set -u; T=$PWD/target; (cd review && python3 -m py_compile split.py overlap.py unmarked.py group.py && echo scripts are right)
sha256sum $T/release/tanda; bash review/all.sh split:many,others
SHAPE='tried twice' bash review/all.sh split:shapes
bash review/all.sh overlap:300 unmarked
for c in 52078e9 3251f25 6161c73 941ade1; do echo "#### $c"; TANDA_BIN=$T/release/tanda-$c bash review/all.sh split:others; done
bash review/all.sh group:3
