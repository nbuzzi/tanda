#!/bin/bash
# The second round: the new commit, with the binary of bb94643 as the control
cd "$(dirname "$0")"; O=$PWD/out; unset RUSTFLAGS; X=x86_64-unknown-linux-gnu; export RUSTFLAGS="-C target-feature=+crt-static"
trap 'docker rm -f tanda-review-wl >/dev/null 2>&1' EXIT
[ -e b/tanda-old ] || cp b/tanda b/tanda-old
sha256sum b/tanda-old | grep -q ^5c29df05bcd4bd6d || { echo "the control is another program"; exit 1; }
echo "commit $1"; rm -f b/{tanda,embed,model} ../target/$X/release/tanda x/target/$X/release/{model,embed}
(cd .. && cargo build --target $X --release -p tanda-cli 2>&1) | grep -E '^error|Finished' -A5 | tail -n 20; cp ../target/$X/release/tanda b/ || exit 1
(cd x && cargo build --target $X --release 2>&1) | grep -E '^error|Finished' -A9 | tail -n 40; cp x/target/$X/release/{model,embed} b/ || exit 1
sha256sum b/*; ./b/model hash 20000
docker run --rm --pids-limit 512 --name tanda-review-wl --cpus 2 --cpu-shares 128 --memory 3g --shm-size 256m -v $PWD:/r:ro -v $PWD/b:/b:ro -v $O:/out -v $PWD/apt:/var/cache/apt/archives ubuntu:24.04 timeout 1500 bash /r/lang2.sh 2>&1; uptime
