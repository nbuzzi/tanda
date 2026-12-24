#!/usr/bin/env bash
# build-old.sh COMMIT...: builds each from its archive, all files touched, so that cargo takes nothing from another commit. Fails loudly.
set -euo pipefail; T=$PWD/target; S=review/old-src
for c in "$@"; do
  rm -rf $S; mkdir -p $S; tar -xzf review/old-$c.tar.gz -C $S; find $S -type f -exec touch {} +
  (cd $S && CARGO_TARGET_DIR=$T/old cargo build --release -p tanda-cli > $T/old-$c.log 2>&1) || { grep -A12 "^error" $T/old-$c.log | head -40; rm -rf $S; exit 1; }
  mkdir -p $T/pure; cp $T/old/release/tanda $T/pure/tanda-$c; echo "$c built: $(sha256sum < $T/pure/tanda-$c | cut -c1-12), the one used before: $(sha256sum < $T/release/tanda-$c 2>/dev/null | cut -c1-12)"
done; rm -rf $S
