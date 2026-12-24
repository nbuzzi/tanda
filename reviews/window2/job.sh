#!/bin/bash
# job.sh build|hostile|fuzz SECONDS|real|cost   on the laboratory, in the folder review/
cd "$(dirname "$0")"; export RUSTFLAGS="-C target-feature=+crt-static"; mkdir -p x/target/out x/target/apt; cp -n ../../tanda-pc-tanda-review2-window/review/x/target/apt/*.deb x/target/apt/ 2>/dev/null; O=$PWD/x/target/out; I=ubuntu:24.04
[ -z "$CPUS$INNER" ] && trap 'docker ps -q --filter name=tanda-review2- | xargs -r docker rm -f >/dev/null 2>&1' EXIT
R="docker run --rm --pids-limit 512 --cpus ${CPUS:-2} --cpu-shares 128 --memory ${MEM:-4g} -v $PWD/x/target/release:/bin-x:ro -v $PWD/x/target/speed:/speed:ro -v $PWD:/r:ro -v $O:/out -v $PWD/x/target/apt:/var/cache/apt/archives"
for what in "$@"; do echo "##### $what"; case $what in
 build) (cd x && cargo build --release 2>&1 && cargo build --profile speed --bin cost --bin play 2>&1) | grep -E '^(error|warning: unused)|^ +-->|Finished' -A6 | head -80; ls x/target/release/fuzz >/dev/null || exit 1;;
 hostile) $R --name tanda-review2-h --network none $I bash -c 'ulimit -v 3000000; for c in drip flood mapping events sip wide cookie refuse gone zero "busy 99000" "busy 110000" flood flood expose order refit "frozen 1280 720" "frozen 1920 1080" repaint; do echo "--- $c"; timeout 220 /bin-x/hostile $c 2>&1 | tail -n 5; done';;
 fuzz) $R --name tanda-review2-f --network none $I bash -c '/bin-x/fuzz 900 1 1 >/out/f1.txt 2>&1 & /bin-x/fuzz 900 2 2 >/out/f2.txt 2>&1 & wait; grep -c PANIC /out/f1.txt /out/f2.txt; grep -E "SLOW|MEMORY" /out/f?.txt | head; tail -n 34 /out/f1.txt; tail -n 30 /out/f2.txt';;
 draw) $R --name tanda-review2-d --network none $I bash -c '/bin-x/draw 150 1 2>&1 | grep -v "^thread\|^note" | tail -n 40 & /bin-x/draw 150 2 2>&1 | grep -v "^thread\|^note" | tail -n 30; wait; /bin-x/table font | cut -c1-1500; /bin-x/table keymap 60';;
 real) timeout 900 $R --name tanda-review2-r $I bash /r/real/run.sh 2>&1;;
 real2) $R --name tanda-review2-r2 $I timeout 1700 bash /r/real/run2.sh 2>&1;;
 flood) $R --name tanda-review2-h2 --network none $I bash -c "for i in 1 2 3; do timeout 60 /bin-x/hostile flood 2>&1 | tail -n 3; done";;
 both) CPUS=1 MEM=2g bash job.sh fuzz >x/target/fuzz.log 2>&1 & CPUS=1 MEM=2g bash job.sh real2; wait; cat x/target/fuzz.log;;
 new) $R --name tanda-review2-n --network none --add-host two:127.0.0.2 --add-host two:127.0.0.1 $I bash -c 'n=70; for c in sip "frozen 4000 3000" repaint sip-unix; do n=$((n+1)); [ "$c" = sip-unix ] && n=77; N=$n timeout 240 /bin-x/hostile $c >/tmp/"${c%% *}" 2>&1 & done; export N=76; /bin-x/pixels 100 1; /bin-x/pixels 100 2; for c in "frozen 1280 720" threads queue addresses flood drip expose "busy 110000" wide gone cookie; do echo "--- $c"; timeout 240 /bin-x/hostile $c 2>&1 | tail -n 9; done; for s in "2 1805" "2 5561" "1 14632" "2 115" "1 12619"; do echo "--- fuzz session $s"; timeout 90 /bin-x/fuzz 1 ${s% *} 5 ${s#* } | grep "STEP\|SLOW\|sessions" | head -5; done; wait; for c in sip sip-unix frozen repaint; do echo "--- $c"; tail -n 3 /tmp/$c; done';;
 mut2) bash mut2.sh;;
 real3) $R --name tanda-review2-r3 $I timeout 1500 bash /r/real/run3.sh 2>&1;;
 repair) INNER=1 bash job.sh real42; INNER=1 bash job.sh inside;;
 inside) $R --name tanda-review2-i --network none $I bash /r/inside.sh 2>&1;;
 real42) $R --name tanda-review2-r4 $I timeout 1500 bash -c 'bash /r/real/run4.sh; bash /r/real/run2.sh' 2>&1;;
 real4) $R --name tanda-review2-r4 $I timeout 1200 bash /r/real/run4.sh 2>&1;;
 again) $R --name tanda-review2-a --network none $I bash -c "for c in sip-unix threads queue; do echo \"--- \$c\"; timeout 240 /bin-x/hostile \$c 2>&1 | tail -n 9; done"; (cd ../crates/window; ls Cargo.toml); bash mut2.sh "as it is only";;
 fix) bash fix.sh; for i in 1 2; do for b in release fix/t/release; do echo "--- sip-unix with $b"; $R -v $PWD/x/target/$b:/b:ro --name tanda-review2-x --network none $I timeout 240 /b/hostile sip-unix 2>&1 | tail -n 3; done; done;;
 px) $R --name tanda-review2-p --network none $I bash -c "/bin-x/pixels 80 1; /bin-x/pixels 80 2";;
 mut) bash mut.sh;;
 mut-s) bash mut.sh ș; docker run --rm --name tanda-review2-a --network none --add-host two:127.0.0.2 --add-host two:127.0.0.1 -v $PWD/x/target/release:/bin-x:ro $I bash -c 'cat /etc/hosts | grep two; for c in addresses queue; do echo "--- $c"; timeout 60 /bin-x/hostile $c 2>&1 | tail -n 8; done';;
 cookie) $R --name tanda-review2-k --network none $I /bin-x/table cookie;;
 cost) $R --name tanda-review2-c $I bash /r/cost.sh 2>&1;;
esac; done; uptime
