cd review/win; mkdir -p bin; all="main vm nodiv small mask both"; start=$SECONDS
for v in $all; do [ -e bin/tanda-$v.exe ] && continue
  [ $((SECONDS-start)) -gt 420 ] && { echo MORE; exit; }
  case $v in main|vm) ;; *) [ -d $v ] || { cp -r vm $v && python ../int/variant.py $v $v || exit 1; };; esac
  t=vm; [ $v = main ] && t=main
  (cd $v && CARGO_TARGET_DIR=../target-$t timeout 400 cargo build --release -q -p tanda-cli 2>&1 | tail -30) ; [ $t/ = vm/ ] || :; [ target-$t/release/tanda.exe -nt bin/last-$t ] || { echo "FAILED $v"; exit 1; }
  cp target-$t/release/tanda.exe bin/tanda-$v.exe; touch bin/last-$t; echo "built $v $((SECONDS-start))s"
done
python ../int/cycles.py 15 $all
