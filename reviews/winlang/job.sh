#!/bin/bash
cd "$(dirname "$0")"; mkdir -p out apt b; rm -f out/built; O=$PWD/out; I=ubuntu:24.04; unset RUSTFLAGS
echo "commit $1"
export RUSTFLAGS="-C target-feature=+crt-static"
trap 'docker rm -f tanda-review-wl tanda-review-wm >/dev/null 2>&1' EXIT
for A in ../../tanda-pc-tanda-review-window{,2}/review/x/target/apt; do [ -d $A ] && cp -n $A/*.deb apt/ 2>/dev/null; done
rm -f b/* ../target/x86_64-unknown-linux-gnu/release/tanda x/target/x86_64-unknown-linux-gnu/*/{model,embed}
docker run --rm --pids-limit 512 --name tanda-review-wl --cpus 1 --cpu-shares 128 --memory 3g --shm-size 256m -v $PWD:/r:ro -v $PWD/b:/b:ro -v $O:/out -v $PWD/apt:/var/cache/apt/archives $I timeout 2000 bash /r/lang.sh >out/lang.log 2>&1 & L=$!
G='^(error|warning)|^ +-->|Finished'
(cd .. && cargo build --target x86_64-unknown-linux-gnu --release -p tanda-cli 2>&1) | grep -E "$G" -A5 | tail -n 20; cp ../target/x86_64-unknown-linux-gnu/release/tanda b/ || exit 1
(cd x && cargo build --target x86_64-unknown-linux-gnu --release 2>&1) | grep -E "$G" -A9 | tail -n 60; cp x/target/x86_64-unknown-linux-gnu/release/{model,embed} b/ || exit 1; touch out/built
(cd x && cargo build --target x86_64-unknown-linux-gnu --bin model 2>&1) | grep -E "$G" -A5 | tail -n 5; cp x/target/x86_64-unknown-linux-gnu/debug/model b/model-debug
docker run --rm --pids-limit 512 --name tanda-review-wm --cpus 1 --cpu-shares 128 --memory 1500m --network none -v $PWD/b:/b:ro $I bash -c '/b/model hash 20000; /b/model-debug hash 20000; /b/model cost; timeout 400 /b/model 240 1 2>&1 | grep -v "^note\|^thread" | tail -n 60'
sha256sum b/*; wait $L; cat out/lang.log; uptime
