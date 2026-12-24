#!/usr/bin/env bash
# tries again while there is no turn on the laboratory. While the file HOLD is there, only commands with a word from it go on.
h="$(dirname "$0")/HOLD"
if [ -f "$h" ] && ! grep -qF -f "$h" <<< "$1"; then echo "held back: $1"; exit 76; fi
for i in $(seq 90); do bash ~/tanda-lang/lab.sh tanda-review-save "$1"; c=$?; [ $c = 75 ] || exit $c; sleep 45; done; exit 75
