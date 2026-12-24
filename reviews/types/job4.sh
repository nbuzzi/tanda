#!/usr/bin/env bash
cd "$(dirname "$0")/.."; R=$PWD/review; . review/make.sh; NEW=abacb33; OLD=bdd1c26; mkdir -p $R/out; export CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1 PYTHONIOENCODING=utf8 CARGO_PROFILE_RELEASE_DEBUG=0
make "tanda new" $NEW . $PWD/target release/tanda --release -p tanda-cli || exit 1; X=$PWD/target/release/tanda
make "tanda main" $OLD review/old $R/target-old release/tanda --release -p tanda-cli || exit 1; O=$R/target-old/release/tanda
$X --version; $O --version
say games; timeout 420 bash review/games.sh $X $O 2>&1
say speed; timeout 400 bash review/speed.sh $X $O 2>&1
say proof; timeout 200 python3 review/proof.py $X
say end
