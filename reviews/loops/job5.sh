#!/usr/bin/env bash
# What a stale program had answered in job2.sh, again
cd "$(dirname "$0")/.."; R=$PWD/review; mkdir -p $R/out; export CARGO_PROFILE_DEV_OPT_LEVEL=1 PYTHONIOENCODING=utf8 CARGO_TARGET_DIR=$R/target-tool
S=$SECONDS; say() { echo "=== $1 ($((SECONDS - S)) s)"; }
# Below the worktree cargo takes the versions of the outer workspace for the copies.
W=$(mktemp -d); trap 'rm -rf "$W"' EXIT; cp -r review/tool review/mem review/old review/mid $W/
sed -i "s#\"../../crates#\"$PWD/crates#" $W/tool/Cargo.toml $W/mem/Cargo.toml
. $R/make.sh; NEW=8c0e6d8
make "tool, new against main bdd1c26" $NEW $W/tool $CARGO_TARGET_DIR debug/review-tool; TOOL=$?; T=$R/target-tool/debug/review-tool
make "mem, new, main bdd1c26 and d4583fc" $NEW $W/mem $CARGO_TARGET_DIR debug/review-mem; MEM=$?; M=$R/target-tool/debug/review-mem
make "tanda new" $NEW . $PWD/target debug/tanda -p tanda-cli || exit 1; X=$PWD/target/debug/tanda
cp -r review/tomldeep $W/; make "main bdd1c26 through tanda-embed" bdd1c26 $W/tomldeep $R/target-tomlold release/review-tomldeepold --release && { say "TOML in main, on the promised stack"; timeout 200 $R/target-tomlold/release/review-tomldeepold all | cut -c1-420; }
make "tanda main" bdd1c26 $W/old $R/target-old debug/tanda -p tanda-cli || exit 1; O=$R/target-old/debug/tanda
make "tanda before 6a41134, the control of the slow case" d4583fc $W/mid $R/target-mid debug/tanda -p tanda-cli && { say "slow case, control: has to take many seconds"; timeout 60 python3 review/two.py $R/target-mid/debug/tanda | head -3; }
say "slow case"; timeout 100 python3 review/two.py $X
[ $MEM = 0 ] && { say "memory of the checker"; timeout 420 python3 review/mem.py $M 2>&1 | cut -c1-200; }
say params; timeout 200 python3 review/params.py $X 2>&1 | cut -c1-420
say "the fix that takes a brace"; for p in "'a: for c in ['if'] { break 'a; }\n1" "for c in ['if'] { let s = 'x' 'y'; }\n1" "for c in [1] { let x = 1 if c else 2; }\n1" "for c in ['a', 'b'] { print(c) 'x' }\n1"; do for E in $X $O; do [ $E = $X ] && echo "-- new" || echo "-- main"; printf "$p" > $W/p.tanda; (cd $W && $E check p.tanda; $E check --fix p.tanda; echo "text now:"; cat p.tanda) 2>&1 | cut -c1-300; done; done
[ $TOOL = 0 ] || exit 1
say model; for s in 1 2; do (cd /tmp && python3 $R/model2.py make 12000 $s $R/out/ps$s $R/out/ws$s && timeout 200 $T run $R/out/ps$s > $R/out/ran$s; python3 $R/model2.py compare $R/out/ran$s $R/out/ws$s $R/out/ps$s) > $R/out/model$s.txt 2>&1 & done; wait; grep -h RESULT $R/out/model?.txt; grep -h "^---" $R/out/model?.txt | sort | uniq -c; grep -h -A9 "^--- [^r]" $R/out/model?.txt | cut -c1-1500 | head -30; rm -f $R/out/ps? $R/out/ws? $R/out/ran?
say repo; timeout 200 $T repo . > $R/out/repo.txt 2>&1; tail -1 $R/out/repo.txt; grep -E -A2 "\[(NOW|OTHER|other hir|other check)" $R/out/repo.txt | cut -c1-600 | head -40
say texts; for s in 11 12; do timeout 150 $T texts 1000000 $s > $R/out/texts$s.txt 2>&1 & done; wait; tail -qn1 $R/out/texts1?.txt; grep -hE -A2 "\[(NOW|OTHER)" $R/out/texts1?.txt | cut -c1-600 | head -60
say mutate; for s in 11 12; do timeout 150 $T mutate 250000 $s . > $R/out/mutate$s.txt 2>&1 & done; wait; tail -qn1 $R/out/mutate1?.txt; grep -hE -A2 "\[(NOW|OTHER)" $R/out/mutate1?.txt | cut -c1-600 | head -60
say labels; timeout 100 $T labels 200000 7 2>&1 | grep RESULT
say time; timeout 200 $T time
say end
