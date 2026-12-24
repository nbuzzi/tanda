#!/usr/bin/env bash
cd "$(dirname "$0")/.."; R=$PWD/review; . review/make.sh; NEW=abacb33; export CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 PYTHONIOENCODING=utf8
T=$R/target-cut/release
(cd review && python3 patch.py) || { echo "FAILED JOB: the patch does not fit"; exit 1; }
make "cuts, patched" $NEW review/cutnew $R/target-cut release/review-cutnew --release && { C=$T/review-cutnew
say programs; timeout 200 $C programs review/cut.txt 2>&1 | grep -v REFUSED | cut -c1-900 | head -40
say cross; timeout 200 $C cross review/cut.txt 2>&1 | grep -v REFUSED | cut -c1-700 | head -60
say sort; timeout 120 $C sort 300000 2>&1 | cut -c1-900 | head -40
say repo; timeout 330 $C repo crates docs SPEC.md GUIDE.md README.md 2>&1 | cut -c1-900 | head -60; }
make emb $NEW review/emb $R/target-cut release/review-emb --release && { M=$T/review-emb
say emb; timeout 200 $M 2>&1 | cut -c1-700; say names; timeout 120 $M names 2>&1 | cut -c1-900 | head -40; say drops; timeout 240 $M drops 2>&1 | cut -c1-700; }
make eq $NEW review/eq $R/target-eq release/review-eq --release && { say eq; timeout 200 $R/target-eq/release/review-eq random 20000 3; timeout 100 $R/target-eq/release/review-eq stack; }
say end
