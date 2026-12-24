#!/usr/bin/env bash
# Counts instructions of the interpreter, native code and Rust with callgrind: count.sh PROGRAM...
D="$(cd "$(dirname "$0")/.."; pwd)"
export VALGRIND_LIB="$D/vg/x/usr/libexec/valgrind"
VG="$D/vg/x/usr/bin/valgrind.bin"; [ -x "$VG" ] || VG="$D/vg/x/usr/bin/valgrind"
W="$D/lr-work"; mkdir -p "$W/data"
[ -f "$W/data/users.json" ] || python3 "$D/review-lower-rt/inputs.py" "$W/data"
T="${TANDA:-$D/target-lower-rt/release/tanda}"
cd "$W/data"
one() { # name, label, command...
  local n=$1 l=$2; shift 2
  nice -n 10 "$VG" --tool=callgrind --dump-instr=yes --callgrind-out-file="$W/$n.$l.cg" "$@" > "$W/$n.$l.out" 2> "$W/$n.$l.err"
  echo "$n $l $(grep -o 'Collected : [0-9]*' "$W/$n.$l.err" | cut -d' ' -f3) $(head -c 60 "$W/$n.$l.out" | head -1)"
}
for n in "$@"; do
  p="$D/bench/speed/tanda/$n.tanda"; labels="${LABELS:-interp native rust}"
  # @NAME is a program of g/, that has no Rust version
  case $n in @*) n=${n#@}; p="$D/review-lower-rt/g/$n.tanda"; labels="${LABELS:-interp native}" ;; esac
  for l in $labels; do
    rm -f out.json
    case $l in
      interp) one $n $l "$T" "$p" ;;
      native) one $n $l "$T" --native "$p" ;;
      rust) one $n $l "$D/target-lower-rt/speed/release/$n" ;;
    esac
  done
done
