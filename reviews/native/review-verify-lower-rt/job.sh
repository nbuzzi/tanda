#!/usr/bin/env bash
D="$(cd "$(dirname "$0")/.."; pwd)"; cd "$D"; V="$D/target-verify-lower-rt"; mkdir -p "$V"; O="$V/out"; mkdir -p "$O"
echo "== before"; ls -d target* vg* lr* 2>/dev/null; df -h . | tail -1; echo "old probe processes:"; pgrep -af release/probe; ls target-lower-rt/speed/release 2>/dev/null | grep -v '\.d$' | tr '\n' ' '
CARGO_TARGET_DIR="$V" cargo build --release -p tanda-cli 2>&1 | tail -3; ls -la "$V/release/tanda" || exit 1
R=review-verify-lower-rt
echo "== programs"; bash $R/run.sh programs 2>&1 | tee "$O/programs"
echo "== parmap with the older probe"; P=target-lower-rt/probe/release/probe
if [ -x $P ]; then printf '=== parmap\n%s\n=== one\n%s\n=== map\n%s\n' "$(cat $R/p/parmap.tanda)" "[1, 2, 3].par_map(|x| x)" "[1, 2, 3].map(|x| x)" > "$O/pm.txt"; timeout 100 $P cases "$O/pm.txt" 2>/dev/null
timeout 60 $P ir $R/p/list_small.tanda | tail -60; fi
echo "== growth"; bash $R/run.sh growth 2>&1 | tee "$O/growth"
echo "== bench"; for b in fib int_loop mandelbrot nbody sort_ints map_keys join_text word_freq csv_group json_rewrite; do bash $R/run.sh bench $b; done 2>&1 | tee "$O/bench"
export PERL5LIB="$D/vg/x/usr/share/perl5"
for f in map_read_2000 contains_2000 word_freq map_keys join_text csv_group sort_ints; do echo "== $f"; for i in yes no; do perl vg/x/usr/bin/callgrind_annotate --inclusive=$i --auto=no --threshold=95 "$V/work/$f.native.cg" 2>&1 | grep -E '^ *[0-9,]+ ' | cut -c1-190 | head -34; echo -; done; done > "$O/annotate"
echo "== done"
