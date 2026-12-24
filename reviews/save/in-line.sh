#!/usr/bin/env bash
# puts this folder into LAB-FIRST behind the last tanda-nf-* line (or at the end) when it is not there: for the long jobs
f=~/tanda-lang/LAB-FIRST; if ! grep -q '^tanda-review-save\r\?$' "$f"; then
  n=$(grep -n '^tanda-nf-' "$f" | tail -1 | cut -d: -f1); if [ -n "$n" ]; then sed -i "${n}a tanda-review-save" "$f"; else echo tanda-review-save >> "$f"; fi; fi
echo "line: $(tr '\n' ' ' < "$f")"
