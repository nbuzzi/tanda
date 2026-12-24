#!/usr/bin/env bash
# TOML
cd "$(dirname "$0")/.."; R=$PWD/review; . review/make.sh; NEW=ed735ea; OLD=bdd1c26; ulimit -c 0
export CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
sed -n '/^fn levels/,/^fn problem/p' crates/std/src/toml.rs | sed '$d' > review/tomljudge/src/levels.rs; grep -c . review/tomljudge/src/levels.rs
make "judge of levels()" $NEW review/tomljudge $R/target-toml release/review-tomljudge --release && { J=$R/target-toml/release/review-tomljudge
  say judge; timeout 200 $J judge 1500000 1 | cut -c1-700 | head -60 & timeout 200 $J judge 1500000 2 > /tmp/j2.$$; wait; cut -c1-700 /tmp/j2.$$ | head -60; rm -f /tmp/j2.$$
  say guard; timeout 250 $J guard 60000 1 | cut -c1-300 | head -40
  say amplify; timeout 300 $J amplify 60000 1 | cut -c1-400 | head -40; }
rm -rf review/tomldeepold; cp -r review/tomldeep review/tomldeepold; sed -i 's#"../../crates/embed"#"../old/crates/embed"#; s/review-tomldeep/review-tomldeepold/' review/tomldeepold/Cargo.toml
make "embed new" $NEW review/tomldeep $R/target-toml release/review-tomldeep --release && { say "through tanda-embed, new"; timeout 300 $R/target-toml/release/review-tomldeep all | cut -c1-420; }
make "embed old, the control" $OLD review/tomldeepold $R/target-tomlold release/review-tomldeepold --release && { say "through tanda-embed, main (the first case has to crash, otherwise this job failed)"; timeout 300 $R/target-tomlold/release/review-tomldeepold all | cut -c1-420; }
say end
