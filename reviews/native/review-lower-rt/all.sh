#!/usr/bin/env bash
# Everything one after another, with one core: all.sh STAGE...
D="$(cd "$(dirname "$0")/.."; pwd)"; R="$D/review-lower-rt"; O="$D/lr-out"; mkdir -p "$O"; cd "$R"
T="$D/target-lower-rt/release/tanda"; P="$D/target-lower-rt/probe/release/probe"
export CARGO_BUILD_JOBS=2
for stage in "$@"; do
  echo "$stage begins" >> "$O/stages"
  case $stage in
    build) (cd probe && CARGO_TARGET_DIR="$D/target-lower-rt/probe" cargo build --release) > "$O/build" 2>&1 ;;
    cases) for f in p/*.tanda; do echo "## $f"; "$T" $f; echo "exit $?"; echo "-- native"; timeout 60 "$T" --native $f; echo "exit $?"; done > "$O/programs" 2>&1
      timeout 600 "$P" cases hand.txt > "$O/hand" 2> "$O/hand.err" ;;
    random*) IFS=: read -r _ from to size <<<"$stage"
      for ((s = from; s < to; s += size)); do timeout 400 "$P" random $s $size > "$O/random-$s" 2>&1; c=$?; [ $c -ne 0 ] && { echo "exit $c" >> "$O/random-$s"; cp last-$s.tanda "$O/crash-$s.tanda"; }; done ;;
    rust) (cd "$D/bench/speed/rust" && CARGO_TARGET_DIR="$D/target-lower-rt/speed" cargo build --release) > "$O/rust" 2>&1 ;;
    count) bash count.sh fib int_loop mandelbrot nbody sort_ints map_keys join_text word_freq csv_group json_rewrite > "$O/count" 2>&1 ;;
    growth) for f in g/*.tanda; do b=$(basename $f .tanda); bash count.sh "@$b"; done > "$O/growth" 2>&1 ;;
    code) for n in fib int_loop mandelbrot nbody sort_ints map_keys join_text word_freq csv_group json_rewrite; do "$P" ir "$D/bench/speed/tanda/$n.tanda" > "$O/$n.ir"; "$P" code "$D/bench/speed/tanda/$n.tanda" "$O/$n.bin" > "$O/$n.funcs"; objdump -D -b binary -m i386:x86-64 -M intel "$O/$n.bin" > "$O/$n.asm"; done 2> "$O/code.err" ;;
  esac
  echo "$stage ends" >> "$O/stages"
done
