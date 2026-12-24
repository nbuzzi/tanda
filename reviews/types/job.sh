#!/usr/bin/env bash
# PART=cut (cuts, == and sort), PART=cli (real command, clock, deep values), PART=speed
cd "$(dirname "$0")/.."; R=$PWD/review; mkdir -p $R/out; export PYTHONIOENCODING=utf8 CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
say() { echo "=== $1 ($SECONDS s)"; }
if [[ $PART == *cut* ]]; then
  say "build cut"; (cd review/cut && CARGO_TARGET_DIR=$R/target-cut cargo build --release 2>&1 | grep -E "^error|Finished" -A8 | head -60); C=$R/target-cut/release/review-cut
  say "programs on 0e1375f, which has the old fault"; timeout 200 $C programs review/cut.txt 2>&1 | grep -v REFUSED | cut -c1-400 > $R/out/oldcut.txt; head -24 $R/out/oldcut.txt; tail -1 $R/out/oldcut.txt
  say "build cutnew"; (cd review/cutnew && CARGO_TARGET_DIR=$R/target-cut cargo build --release 2>&1 | grep -E "^error|Finished" -A8 | head -60); C=$R/target-cut/release/review-cutnew
  say programs; timeout 300 $C programs review/cut.txt 2>&1 | cut -c1-900
  say cross; timeout 400 $C cross review/cut.txt 2>&1 | cut -c1-700 | head -150
  say sort; timeout 200 $C sort 300000
  say repo; timeout 500 $C repo crates docs examples SPEC.md GUIDE.md README.md 2>&1 | cut -c1-700
  say emb; (cd review/emb && CARGO_TARGET_DIR=$R/target-cut cargo build --release 2>&1 | grep -E "^error|Finished" -A8 | head -60); timeout 200 $R/target-cut/release/review-emb 2>&1 | cut -c1-900
  say eq; (cd review/eq && CARGO_TARGET_DIR=$R/target-eq cargo build --release 2>&1 | grep -E "^error|Finished" -A8 | head -60); Q=$R/target-eq/release/review-eq
  timeout 300 $Q random 20000 1 & timeout 300 $Q random 20000 2; wait; timeout 200 $Q grow; timeout 200 $Q stack; echo "exit $?"
fi
if [[ $PART == *cli* || $PART == *speed* ]]; then
  say new; cargo build --release -p tanda-cli 2>&1 | tail -1; X=$PWD/target/release/tanda
  say old; (cd review/old && CARGO_TARGET_DIR=$R/target-old cargo build --release -p tanda-cli 2>&1 | tail -1); O=$R/target-old/release/tanda
fi
if [[ $PART == *cli* ]]; then
  say proof; timeout 500 python3 review/proof.py $X
  for p in check share clock deep; do say $p; timeout 600 python3 review/deep.py $X $O $p > $R/out/$p.txt 2>&1; cat $R/out/$p.txt; done
fi
[[ $PART == *speed* ]] && { say speed; timeout 900 bash review/speed.sh $X $O 2>&1; }
say end
