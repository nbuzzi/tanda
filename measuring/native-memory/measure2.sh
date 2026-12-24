cat > target/counts.sh <<'X'
for t in start fib nbody sort_ints map_keys join_text; do for w in old new; do
 f=bench/speed/tanda/$t.tanda
 i=$(valgrind --tool=callgrind --callgrind-out-file=/dev/null target/tanda-$w --native $f 2>&1 >/dev/null | grep -i "refs:\|error\|fatal" | tr -s ' ' | tail -1)
 echo "$t $w $i"
done; done
X
docker run --rm --entrypoint sh tanda-faster-data-valgrind:latest -c 'valgrind --version; cat /etc/os-release | head -2; ldd --version | head -1'; ldd --version | head -1
for t in start fib nbody sort_ints map_keys join_text; do for w in old new; do f=bench/speed/tanda/$t.tanda
 m=$(for k in 1 2 3 4 5; do python3 -c 'import resource,subprocess,sys; subprocess.run(sys.argv[1:],stdout=subprocess.DEVNULL); print(resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss)' target/tanda-$w --native $f; done | sort -n | sed -n 3p)
 echo "$t $w peak_kb=$m $(target/tanda-$w --native $f | md5sum | cut -c1-8)"; done; done
timeout 400 docker run --rm --cpus 2 --memory 4g --network none -v "$PWD:/w" -w /w --entrypoint sh tanda-faster-data-valgrind:latest target/counts.sh
