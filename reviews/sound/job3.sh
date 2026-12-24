#!/bin/bash
# The second round: the repaired commit, with the binary of 4964d52 as the control
cd "$(dirname "$0")"; O=$PWD/out; I=ubuntu:24.04; unset RUSTFLAGS; X=x86_64-unknown-linux-gnu; export RUSTFLAGS="-C target-feature=+crt-static"
trap 'docker rm -f tanda-review-sl tanda-review-sm >/dev/null 2>&1' EXIT
G='^(error|warning: unused)|^ +-->|Finished'
[ -e b/tanda-old ] || cp b/tanda b/tanda-old
sha256sum b/tanda-old | grep -q ^3ad772b70baa361e || { echo "the control is another program"; exit 1; }
echo "commit $1"; rm -f b/{tanda,mix,file} ../target/$X/release/tanda x/target/$X/release/{mix,file}
(cd .. && cargo build --target $X --release -p tanda-cli 2>&1) | grep -E "$G" -A5 | tail -n 20; cp ../target/$X/release/tanda b/ || exit 1
(cd x && cargo build --target $X --release 2>&1) | grep -E "$G" -A9 | tail -n 40; cp x/target/$X/release/{mix,file} b/ || exit 1
sha256sum b/*
docker run --rm --pids-limit 512 --name tanda-review-sm --cpus 1 --cpu-shares 128 --memory 1g --network none -v $PWD/b:/b:ro $I bash -c '/b/mix 100 1; /b/mix 100 2; /b/file 60 7 2>&1 | tail -n 14' >out/model.log 2>&1 & M=$!
docker run --rm --pids-limit 512 --name tanda-review-sl --cpus 1 --cpu-shares 128 --memory 3g -v $PWD:/r:ro -v $PWD/b:/b:ro -v $O:/out -v $PWD/apt:/var/cache/apt/archives $I timeout 1300 bash /r/lang4.sh 2>&1
wait $M; echo "##### the mixer"; cat out/model.log
echo "##### tests of the crate"; (cd .. && timeout 500 cargo test --target $X -p tanda-sound 2>&1) | grep -E '^test result|FAILED|panicked' | head
