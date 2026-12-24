D="$PWD"; R="$HOME/.labctl-work/tanda-pc-tanda-native-review"
export VALGRIND_LIB="$R/vg/x/usr/libexec/valgrind"; VG="$R/vg/x/usr/bin/valgrind.bin"; [ -x "$VG" ] || VG="$R/vg/x/usr/bin/valgrind"
mkdir -p target/count; cargo build --release -p tanda-cli 2>&1 | tail -2; cd target/count
for n in $PROGRAMS; do
  "$VG" --tool=callgrind --dump-instr=yes --callgrind-out-file=$n.cg "$D/target/release/tanda" --native "$D/bench/speed/tanda/$n.tanda" > $n.out 2> $n.err
  echo "$n native $(grep -o 'Collected : [0-9]*' $n.err | cut -d' ' -f3) $(head -c 60 $n.out | head -1)"
done
