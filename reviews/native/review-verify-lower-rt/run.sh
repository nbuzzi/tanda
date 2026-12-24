#!/usr/bin/env bash
# run.sh programs|growth|bench
D="$(cd "$(dirname "$0")/.."; pwd)"; R="$D/review-verify-lower-rt"; T="$D/target-verify-lower-rt/release/tanda"
W="$D/target-verify-lower-rt/work"; mkdir -p "$W/data"
export VALGRIND_LIB="$D/vg/x/usr/libexec/valgrind"
VG="$D/vg/x/usr/bin/valgrind.bin"; [ -x "$VG" ] || VG="$D/vg/x/usr/bin/valgrind"
[ -f "$W/data/users.json" ] || python3 "$D/review-lower-rt/inputs.py" "$W/data" >/dev/null
one() { local n=$1 l=$2; shift 2; (cd "$W/data"; "$VG" --tool=callgrind --callgrind-out-file="$W/$n.$l.cg" "$@" > "$W/$n.$l.out" 2> "$W/$n.$l.err"); echo "$n $l exit $? $(grep -o 'Collected : [0-9]*' "$W/$n.$l.err" | cut -d' ' -f3) :: $(head -c 60 "$W/$n.$l.out" | head -1)"; }
case $1 in
programs) cd "$R"; for f in p/*.tanda; do echo "## $f"; "$T" $f 2>&1; echo "exit $?"; echo "-- native"; timeout 60 "$T" --native $f 2>&1; echo "exit $?"; done ;;
growth) for f in "$D"/review-lower-rt/g/*.tanda "$R"/g/*.tanda; do [ -f "$f" ] || continue; b=$(basename $f .tanda); one $b interp "$T" "$f"; one $b native "$T" --native "$f"; done ;;
bench) shift; for b in "$@"; do f="$D/bench/speed/tanda/$b.tanda"; one $b interp "$T" "$f"; one $b native "$T" --native "$f"; r="$D/target-lower-rt/speed/release/$b"; [ -x "$r" ] && one $b rust "$r"; done ;;
esac
