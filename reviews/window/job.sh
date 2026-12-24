#!/bin/bash
# job.sh build|hostile|fuzz SECONDS|real|cost   on the laboratory, in the folder review/
cd "$(dirname "$0")"; export RUSTFLAGS="-C target-feature=+crt-static"; mkdir -p x/target/out x/target/apt; O=$PWD/x/target/out; I=ubuntu:24.04
[ -z "$CPUS" ] && trap 'docker ps -q --filter name=tanda-review- | xargs -r docker rm -f >/dev/null 2>&1' EXIT
R="docker run --rm --cpus ${CPUS:-2} --cpu-shares 128 --memory ${MEM:-4g} -v $PWD/x/target/release:/bin-x:ro -v $PWD/x/target/speed:/speed:ro -v $PWD:/r:ro -v $O:/out -v $PWD/x/target/apt:/var/cache/apt/archives"
for what in "$@"; do echo "##### $what"; case $what in
 build) (cd x && cargo build --release 2>&1 && cargo build --profile speed --bin cost --bin play 2>&1) | grep -E '^(error|warning: unused)|^ +-->|Finished' -A6 | head -80; ls x/target/release/fuzz >/dev/null || exit 1;;
 hostile) $R --name tanda-review-h --network none $I bash -c 'ulimit -v 3000000; for c in drip flood mapping events sip wide cookie refuse gone zero "busy 99000" "busy 110000" flood flood expose order refit "frozen 1280 720" "frozen 1920 1080" repaint; do echo "--- $c"; timeout 220 /bin-x/hostile $c 2>&1 | tail -n 5; done';;
 fuzz) $R --name tanda-review-f --network none $I bash -c '/bin-x/fuzz 900 1 1 >/out/f1.txt 2>&1 & /bin-x/fuzz 900 2 2 >/out/f2.txt 2>&1 & wait; grep -c PANIC /out/f1.txt /out/f2.txt; grep -E "SLOW|MEMORY" /out/f?.txt | head; tail -n 34 /out/f1.txt; tail -n 30 /out/f2.txt';;
 draw) $R --name tanda-review-d --network none $I bash -c '/bin-x/draw 150 1 2>&1 | grep -v "^thread\|^note" | tail -n 40 & /bin-x/draw 150 2 2>&1 | grep -v "^thread\|^note" | tail -n 30; wait; /bin-x/table font | cut -c1-1500; /bin-x/table keymap 60';;
 real) timeout 900 $R --name tanda-review-r $I bash /r/real/run.sh 2>&1;;
 real2) $R --name tanda-review-r2 $I timeout 1700 bash /r/real/run2.sh 2>&1;;
 flood) $R --name tanda-review-h2 --network none $I bash -c "for i in 1 2 3; do timeout 60 /bin-x/hostile flood 2>&1 | tail -n 3; done";;
 both) CPUS=1 MEM=2g bash job.sh fuzz >x/target/fuzz.log 2>&1 & CPUS=1 MEM=2g bash job.sh real2; wait; cat x/target/fuzz.log;;
 mut) bash mut.sh;;
 mut-s) bash mut.sh ș; docker run --rm --name tanda-review-a --network none --add-host two:127.0.0.2 --add-host two:127.0.0.1 -v $PWD/x/target/release:/bin-x:ro $I bash -c 'cat /etc/hosts | grep two; for c in addresses queue; do echo "--- $c"; timeout 60 /bin-x/hostile $c 2>&1 | tail -n 8; done';;
 cookie) $R --name tanda-review-k --network none $I /bin-x/table cookie;;
 cost) $R --name tanda-review-c $I bash /r/cost.sh 2>&1;;
esac; done; uptime
