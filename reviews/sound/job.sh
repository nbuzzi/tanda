#!/bin/bash
cd "$(dirname "$0")"; mkdir -p out apt b; O=$PWD/out; I=ubuntu:24.04; unset RUSTFLAGS; X=x86_64-unknown-linux-gnu
export RUSTFLAGS="-C target-feature=+crt-static"; trap 'docker rm -f tanda-review-sl tanda-review-sm >/dev/null 2>&1' EXIT
for A in ../../tanda-pc-tanda-review-window{,2}/review/x/target/apt; do [ -d $A ] && cp -n $A/*.deb apt/ 2>/dev/null; done; G='^(error|warning: unused)|^ +-->|Finished'
echo "commit $1"; rm -f b/* ../target/$X/release/tanda x/target/$X/release/{mix,file}
(cd .. && cargo build --target $X --release -p tanda-cli 2>&1) | grep -E "$G" -A5 | tail -n 20; cp ../target/$X/release/tanda b/ || exit 1
(cd x && cargo build --target $X --release 2>&1) | grep -E "$G" -A9 | tail -n 60; cp x/target/$X/release/{mix,file} b/ || exit 1
sha256sum b/*
docker run --rm --pids-limit 512 --name tanda-review-sm --cpus 1 --cpu-shares 128 --memory 1g --network none -v $PWD/b:/b:ro $I bash -c '/b/mix 150 1; /b/mix 150 2; /b/file 120 1 2>&1 | tail -n 22' >out/model.log 2>&1 & M=$!
docker run --rm --pids-limit 512 --name tanda-review-sl --cpus 1 --cpu-shares 128 --memory 3g -v $PWD:/r:ro -v $PWD/b:/b:ro -v $O:/out -v $PWD/apt:/var/cache/apt/archives $I timeout 1500 bash /r/lang.sh 2>&1
wait $M; echo "##### the mixer"; cat out/model.log; echo "##### tests of the crate"; (cd .. && timeout 500 cargo test --target $X -p tanda-sound 2>&1) | grep -E '^test result|FAILED|panicked' | head; uptime
