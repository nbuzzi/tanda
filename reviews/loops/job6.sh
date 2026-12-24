#!/usr/bin/env bash
# loops 2ec68dd: only the lexer changed. Against main bdd1c26 and against 8c0e6d8
cd "$(dirname "$0")/.."; R=$PWD/review; mkdir -p $R/out; . review/make.sh; NEW=2ec68dd; export CARGO_PROFILE_DEV_OPT_LEVEL=1 PYTHONIOENCODING=utf8
W=$(mktemp -d); trap 'rm -rf "$W"' EXIT; cp -r review/tool review/old review/prev $W/
sed -i "s#\"../../crates#\"$PWD/crates#" $W/tool/Cargo.toml
awk -v f=review/near.txt '/^        "time" => \{/{while((getline l < f)>0) print l} {print}' review/tool/src/main.rs > $W/tool/src/main.rs
sed -i "s#\"../../../crates#\"$PWD/crates#" $W/tool/src/main.rs
mkdir $W/toolp; cp -r $W/tool/. $W/toolp/; sed -i 's#"../old/#"../prev/#; s/review-tool/review-toolp/' $W/toolp/Cargo.toml
sed -i "s#../../old/#../../prev/#" $W/toolp/src/main.rs
(cd $W/toolp && sed -i 's/^version = "0.2.0"$/version = "0.1.99"/' ../prev/Cargo.toml)
make tanda $NEW . $PWD/target debug/tanda -p tanda-cli || exit 1; X=$PWD/target/debug/tanda
make "tanda main" bdd1c26 $W/old $R/target-o6 debug/tanda -p tanda-cli || exit 1; O=$R/target-o6/debug/tanda
say "the fix that takes a brace"; for p in "'a: for c in ['if'] { break 'a; }\n1" "'a: for c in b { print(c); } // the dogs'\n1 }\n" "'a: for c in ['x'] { g('if c else d') }\n}\n" "for c in ['a', 'b'] { print(c) 'x' }\n1"; do for E in $X $O; do [ $E = $X ] && echo "-- new" || echo "-- main"; printf "$p" > $W/p.tanda; (cd $W && $E check p.tanda; $E check --fix p.tanda; echo "text now:"; cat p.tanda) 2>&1 | cut -c1-300; done; done
part() { local T=$1 k; echo "##### $2"; for k in "near 1500000 1" "near 1500000 2" "texts 800000 21" "mutate 200000 21 ." "labels 200000 7"; do say "$k"; timeout 170 $T $k > $R/out/p.txt 2>&1; echo "ended $?"; grep RESULT $R/out/p.txt | cut -c1-500; grep -E -A2 "\[(NOW|OTHER)" $R/out/p.txt | cut -c1-420 | head -70; done; }
make "tool against main" $NEW $W/tool $R/target-t6 debug/review-tool && part $R/target-t6/debug/review-tool "against main bdd1c26"
make "tool against 8c0e6d8" $NEW $W/toolp $R/target-t6 debug/review-toolp && part $R/target-t6/debug/review-toolp "against 8c0e6d8"
T=$R/target-t6/debug/review-tool; [ -x $T ] || exit 1
say model; for s in 1 2; do (cd /tmp && python3 $R/model2.py make 12000 $s $R/out/ps$s $R/out/ws$s && timeout 200 $T run $R/out/ps$s > $R/out/ran$s; python3 $R/model2.py compare $R/out/ran$s $R/out/ws$s $R/out/ps$s) > $R/out/model$s.txt 2>&1 & done; wait; grep -h RESULT $R/out/model?.txt; grep -h "^---" $R/out/model?.txt | sort | uniq -c; grep -h -A9 "^--- [^r]" $R/out/model?.txt | cut -c1-1500 | head -30; rm -f $R/out/ps? $R/out/ws? $R/out/ran?
say repo; timeout 200 $T repo . > $R/out/repo.txt 2>&1; tail -1 $R/out/repo.txt; grep -E -A2 "\[(NOW|OTHER|other hir|other check)" $R/out/repo.txt | cut -c1-600 | head -40
say time; timeout 200 $T time
say end
