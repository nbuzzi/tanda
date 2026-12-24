set -e
docker build -q -t tanda-bench-languages bench/speed < /dev/null
cat > .lab/in.sh <<'I'
export PYTHONUNBUFFERED=1; mkdir -p /tmp/home
[ -x target/release/tanda ] || cargo build --release --locked -p tanda-cli 2>&1 | tail -3
part() { m=.lab-final-$1; shift; if [ -f $m.ok ]; then echo "== passed before: $*"; else echo "== $* $(date +%T)"; python3 bench/speed/run.py "$@" --check > $m.log 2>&1 && touch $m.ok || echo "EXIT $?"; fi; cat $m.log; }
part c target/release/tanda --languages python,c,tanda
echo "gofmt: $(gofmt -l bench/speed/go)"; (cd bench/speed/go && go vet ./... && echo vet ok)
(cd bench/speed/c && for f in *.c; do gcc -std=c11 -Wall -Wextra -O2 -c $f -o /dev/null; done && echo c-warnings-seen)
part go target/release/tanda --languages python,go
part lua target/release/tanda --languages python,lua,luajit
part java target/release/tanda --languages python,java
part csharp target/release/tanda --languages python,csharp
part none target/release/tanda --native --languages python --only start
part noderust target/release/tanda --languages python,node,rust
[ -x .lab/native/target/release/tanda ] || (cd .lab/native && CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 CARGO_PROFILE_RELEASE_OPT_LEVEL=1 cargo build --release --locked -p tanda-cli 2>&1 | tail -3)
part native .lab/native/target/release/tanda --native --languages python,tanda
echo ALL-PARTS-SEEN
I
timeout 2300 docker run --rm --init --name tanda-bench-check --cpu-shares 128 --cpus 2 --memory 4g -e HOME=/tmp/home -v "$PWD:/tanda" tanda-bench-languages nice -n 19 timeout 2200 bash .lab/in.sh
