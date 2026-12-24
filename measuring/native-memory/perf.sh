for t in start fib nbody sort_ints map_keys join_text; do for w in old new; do
 f=bench/speed/tanda/$t.tanda
 i=$(for k in 1 2 3; do perf stat -x, -e instructions:u target/tanda-$w --native $f 2>&1 >/dev/null | grep instructions | cut -d, -f1; done | sort -n | sed -n 2p)
 m=$(for k in 1 2 3; do python3 -c 'import resource,subprocess,sys; subprocess.run(sys.argv[1:],stdout=subprocess.DEVNULL); print(resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss)' target/tanda-$w --native $f; done | sort -n | sed -n 2p)
 o=$(target/tanda-$w --native $f | md5sum | cut -c1-8)
 echo "$t $w instructions=$i peak_kb=$m out=$o"
done; done
