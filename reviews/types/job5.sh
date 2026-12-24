#!/usr/bin/env bash
# The sort without the sign of NaN, the programs of the repository, deep values that a thread keeps for itself, and deep.py
cd "$(dirname "$0")/.."; R=$PWD/review; . review/make.sh; NEW=abacb33; OLD=bdd1c26; export PYTHONIOENCODING=utf8 CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 CARGO_PROFILE_RELEASE_LTO=false; ulimit -c 0
T=$R/target-cut/release
make "cuts, patched" $NEW review/cutnew $R/target-cut release/review-cutnew --release && { C=$T/review-cutnew
say sort; timeout 120 $C sort 300000 2>&1 | cut -c1-900 | head -40
say repo; timeout 330 $C repo crates docs SPEC.md GUIDE.md README.md 2>&1 | cut -c1-900 | head -60; }
make emb $NEW review/emb $R/target-cut release/review-emb --release && { say drops; timeout 240 $T/review-emb drops 2>&1 | cut -c1-700; }
make "tanda new" $NEW . $PWD/target release/tanda --release -p tanda-cli && make "tanda main" $OLD review/old $R/target-old release/tanda --release -p tanda-cli && for p in check share clock deep; do say $p; timeout 240 python3 review/deep.py $PWD/target/release/tanda $R/target-old/release/tanda $p 2>&1 | cut -c1-500; done
say "time of toml, what was missing"; timeout 200 python3 review/tomltime.py $PWD/target/release/tanda $R/target-old/release/tanda "tables" "one long text" "names with dots"
say end
