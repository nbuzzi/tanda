#!/usr/bin/env bash
# job_long.sh COMMIT PART...: the binary built cleanly from that commit, then the parts of all.sh
set -u; P=$PWD/target/pure; c=$1; shift; [ -x $P/tanda-$c ] || bash review/build-old.sh $c || exit 1
(cd review && python3 -m py_compile *.py) || { echo "error: a script is wrong"; exit 1; }
sha256sum $P/tanda-$c | cut -c1-20,65-; export TANDA_BIN=$P/tanda-$c STRICT=1; echo "#### $c: $*"; bash review/all.sh "$@"
