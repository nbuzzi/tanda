#!/usr/bin/env bash
# time until --seconds 2 stops it, and the error
cd "$(dirname "$0")"
for f in vmtime/*.tanda; do for v in main vm; do
  s=$(date +%s%N); o=$(timeout 100 bin/tanda-$v --seconds 2 $f 2>&1 | head -1 | cut -c1-70); e=$(( ($(date +%s%N)-s)/1000000 )); echo "$(basename $f .tanda) $v ${e}ms $o"
done; done
