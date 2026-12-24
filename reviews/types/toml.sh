#!/usr/bin/env bash
# toml.sh COMMIT: TOML of toml-depth against main bdd1c26. The commit lies in review/tomlnew, unpacked with git archive; the worktree itself is not used.
cd "$(dirname "$0")/.."; R=$PWD/review; . review/make.sh; NEW=$1; OLD=bdd1c26; ulimit -c 0; export CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 CARGO_PROFILE_RELEASE_LTO=false PYTHONIOENCODING=utf8
[ "$(cat review/tomlnew/COMMIT)" = "$NEW" ] || { echo "FAILED JOB: review/tomlnew is not $NEW"; exit 1; }
W=$(mktemp -d); trap 'rm -rf "$W"' EXIT; cp -r review/tomlnew $W/new; cp -r review/old $W/old; cp -r review/tomljudge $W/judge; cp -r review/tomldeep $W/deepnew; cp -r review/tomldeep $W/deepold
sed -n '/^fn levels/,/^fn problem/p' $W/new/crates/std/src/toml.rs | { echo "const MAX_NESTED: usize = 80;"; sed '$d'; } > $W/judge/src/levels.rs; grep -q "^fn levels" $W/judge/src/levels.rs || echo "FAILED JOB: no levels() found"
sed -i 's#"../../crates/embed"#"../new/crates/embed"#' $W/deepnew/Cargo.toml; sed -i 's#"../../crates/embed"#"../old/crates/embed"#; s/review-tomldeep/review-tomldeepold/' $W/deepold/Cargo.toml
make "embed main, the control" $OLD $W/deepold $R/target-tomlold release/review-tomldeepold --release && { say "through tanda-embed, main bdd1c26"; timeout 200 $R/target-tomlold/release/review-tomldeepold all > $W/o 2>&1; cut -c1-420 $W/o; grep -q "^CRASHED control" $W/o || echo "FAILED JOB: the control does not crash"; }
make "embed new" $NEW $W/deepnew $R/target-toml release/review-tomldeep --release && { say "through tanda-embed, new"; timeout 200 $R/target-toml/release/review-tomldeep all | cut -c1-420; }
make "judge of levels()" $NEW $W/judge $R/target-toml release/review-tomljudge --release && { J=$R/target-toml/release/review-tomljudge
  say judge; for s in 1 2; do timeout 150 $J judge 1000000 $s > $W/j$s & done; wait; for s in 1 2; do cut -c1-700 $W/j$s | head -40; done
  say edge; timeout 100 $J edge 40000 1 | cut -c1-300 | head -120
  say guard; timeout 200 $J guard 40000 1 | cut -c1-300 | head -40
  say amplify; timeout 200 $J amplify 40000 1 | cut -c1-400 | head -40; }
make "tanda new" $NEW $W/new $R/target-tomlnew release/tanda --release -p tanda-cli && make "tanda main" $OLD $W/old $R/target-tomlold release/tanda --release -p tanda-cli && { say "time, in turns"; timeout 250 python3 review/tomltime.py $R/target-tomlnew/release/tanda $R/target-tomlold/release/tanda; }
say end
