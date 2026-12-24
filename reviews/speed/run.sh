#!/usr/bin/env bash
# All of the work in stages. Each is done once; a job ends after some 36 minutes and the next one goes on.
PART2=1; cd "$(dirname "$0")"; mkdir -p work/done work/out bin; T0=$(date +%s); LEFT() { echo $(( 2160 - ($(date +%s) - T0) )); }
stage() { # name least-seconds command
  [ -e work/done/$1 ] && return 0
  [ $(LEFT) -lt $2 ] && { echo "MORE: no time for $1"; exit 0; }
  echo "== $1 $(date +%T) load $(cut -d' ' -f1 /proc/loadavg)"; local n=$1; shift 2
  timeout $(LEFT) bash -c "$*" > work/out/$n.txt 2>&1; local rc=$?
  tail -c 1500 work/out/$n.txt
  if [ $rc = 0 ]; then touch work/done/$n; elif [ $rc = 124 ]; then echo "MORE: $n was not ready"; exit 0; else echo "FAILED $n rc=$rc"; [ "${MUST:-}" ] && exit 1; fi
}
[ -e work/tools ] || { nproc; which valgrind perf strace cargo python3; valgrind --version; cargo --version; rustc --version; df -h . | tail -1; free -g | sed -n 2p; ls ~/.cargo/registry 2>/dev/null; } | tee work/tools
export MUST=1
for v in main vm bad; do stage build-$v 500 "bash buildvm.sh $v"; done
export MUST=
# the control: each fault has to be found, and without one all is the same
stage control 200 "python3 vmgen.py 3 0 1500 > work/p.txt; bin/vmrun-main work/c-main 1 < work/p.txt 2>/dev/null; for f in 0 1 2 3 4 5 6; do FAULT=\$f bin/vmrun-bad work/c-\$f 1 < work/p.txt >/dev/null 2>&1; echo fault \$f: \$(diff work/c-main work/c-\$f | grep -c '^<') programs show it; done"
vmstage() { stage vm-$1 500 "for q in 0 1 2 3; do python3 vmgen.py 5 \$(($1*20000+q*5000)) \$(($1*20000+q*5000+5000)) > work/p.txt; for v in main vm; do bin/vmrun-\$v work/r-$1-\$q-\$v 1 < work/p.txt 2>/dev/null & done; wait; cmp work/r-$1-\$q-main work/r-$1-\$q-vm && echo SAME; done; true"; }
vmstage 0; vmstage 1
stage vmtime 200 "bash vmtime.sh"
stage tests 700 "cd work/vm && CARGO_TARGET_DIR=\$PWD/../target-vm cargo test --release -p tanda-vm -p tanda-std 2>&1 | grep -E '^test result|FAILED|failed|panicked|^error' | head -40"
[ "${MEASURE:-}" ] && stage p2 100 "python3 speed/measure.py p2 work/m main vm"
vmstage 2; vmstage 3; vmstage 4
for k in 0 1 2 3; do stage compare-$k 500 "cd work/vm && ls -t ../target-vm/release/deps/compare-* | grep -v '\.d\$' | head -1 > ../cmp; (SEED=$((k*2000000+1000003)) PROGRAMS=150000 \$(cat ../cmp) --nocapture) & (SEED=$((k*2000000+91000003)) PROGRAMS=150000 \$(cat ../cmp) --nocapture); wait"; done
stage asan-build 700 "cd work/vm && RUSTC_BOOTSTRAP=1 RUSTFLAGS='-Zsanitizer=address -Cdebug-assertions=on -Coverflow-checks=on' CARGO_TARGET_DIR=\$PWD/../target-asan cargo build --release -q --target x86_64-unknown-linux-gnu -p tanda-vm --example vmrun 2>&1 | tail -20; test -x ../target-asan/x86_64-unknown-linux-gnu/release/examples/vmrun"
stage asan 400 "for q in 0 1 2 3 4; do python3 vmgen.py 9 \$((q*2000)) \$((q*2000+2000)) > work/pa.txt; ASAN_OPTIONS=detect_leaks=0 work/target-asan/x86_64-unknown-linux-gnu/release/examples/vmrun work/a-\$q 1 < work/pa.txt 2>work/asan-err || tail -30 work/asan-err; grep -c 'panicked\|ERROR' work/asan-err; bin/vmrun-vm work/b-\$q 1 < work/pa.txt 2>/dev/null; cmp work/a-\$q work/b-\$q && echo SAME; done; true"
[ -n "${PART2:-}" ] && { echo "ALL DONE"; exit 0; }
export MUST=1
for v in base A B; do stage build-$v 400 "DRIVERS=revfuzz bash build.sh $v && test -x bin/tanda-$v -a -x bin/revfuzz-$v"; done
export MUST=
for v in base A B; do stage smoke-$v 120 "bin/revfuzz-$v data fuzz 1 0 1000 | tail -1; bin/revfuzz-$v host 1 0 100 | tail -2"; done
pair() { # name versions command-with-V : the same command for each version, compared
  local n=$1 vs=$2; shift 2; stage $n 500 "for v in $vs; do V=\$v; ($*) > work/f-$n-\$v 2>/dev/null & while [ \$(jobs -r | wc -l) -ge 2 ]; do sleep 0.3; done; done; wait; md5sum work/f-$n-*; tail -qn1 work/f-$n-*; test \$(md5sum work/f-$n-* | cut -c1-32 | sort -u | wc -l) = 1 && echo SAME || echo DIFFERENT; true"
}
stage p1 100 "python3 speed/measure.py p1 work/m base A B"
for k in 0 1 2 3 4; do
  pair data-$k "base A B" "bin/revfuzz-\$V data fuzz 7 $((k*24000)) $((k*24000+24000))"
  pair host-$k "base A B" "bin/revfuzz-\$V host 7 $((k*4000)) $((k*4000+4000))"
done
echo "ALL DONE"
