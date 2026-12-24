#!/usr/bin/env bash
# behind.py again after my mistake in the test was repaired: the line goes behind tanda-review-speed, or behind the first line when that is gone
f=~/tanda-lang/LAB-FIRST; if ! grep -q '^tanda-review-save\r\?$' "$f"; then n=$(grep -n '^tanda-review-speed' "$f" | cut -d: -f1); sed -i "${n:-1}a tanda-review-save" "$f"; fi; head -3 "$f" | tr '\n' ' '
for t in 1 2 3 4 5; do bash ~/tanda-lang/tanda-review-save/review/lab-wait.sh "$1"; c=$?; [ $c = 75 ] || break; done; echo "job behind2 ended with $c"
