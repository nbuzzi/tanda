LIST="map_keys"
mkdir -p target/cg; cat > target/counts.sh <<'X'
one() { f=bench/speed/tanda/$1.tanda
 timeout -k 5 500 valgrind --tool=callgrind --callgrind-out-file=target/cg/$1-$2.out target/tanda-$2 --native --seconds 3600 $f 2>target/cg/$1-$2.err >target/cg/$1-$2.txt; c=$?
 echo "$1 $2 exit=$c out=$(md5sum < target/cg/$1-$2.txt | cut -c1-8) $(grep refs: target/cg/$1-$2.err)"; }
for t in $LIST; do one $t old & one $t new & wait; done
X
docker run --rm --cpus 2 --memory 4g --network none -e LIST="$LIST" -v "$PWD:/w" -w /w --entrypoint sh tanda-faster-data-valgrind:latest target/counts.sh
echo "true outputs:"; for t in $LIST; do echo "$t $(target/tanda-old --native bench/speed/tanda/$t.tanda | md5sum | cut -c1-8)"; done
docker run --rm --cpus 2 --memory 4g --network none -v "$PWD:/w" -w /w --entrypoint sh tanda-faster-data-valgrind:latest -c 'for f in join_text-old join_text-new map_keys-old map_keys-new; do echo "== $f"; callgrind_annotate target/cg/$f.out | grep -A22 "file:function" | cut -c1-150; done'
