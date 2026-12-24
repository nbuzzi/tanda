cd review/win; for v in main vm hole; do for n in 0 1; do echo "== $v $n"; ./bin/vmrun-$v.exe show 1 $n < ../hole.txt 2>&1 | grep -A2 "## steps 300000\|panicked" | head -8; done; done
