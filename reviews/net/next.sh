# everything on the laboratory, one job below 38 minutes
cd "$(dirname "$0")/.."; now() { echo "== $SECONDS s, load $(cut -d' ' -f1-3 /proc/loadavg): $*"; }
now build; cargo build --release -p tanda-cli 2>&1 | tail -2
now win_sockets; timeout 420 python3 review/win_sockets.py target/release/tanda
now attack2; timeout 480 python3 review/attack2.py nested close_twice many_leave pauses files_left room line long_line_again stopped_connect saving thirty_send
now silent; timeout 200 bash review/docker.sh silent.py 2>&1
now rules; timeout 200 bash review/docker.sh 'attack2.py rules' 2>&1 | tail -40
now models; timeout 40 python3 review/turns.py; D=$(mktemp -d); for i in 1 2; do timeout 60 target/release/tanda --root "$D" review/model16.tanda; done; rm -rf "$D"
now tests; timeout $((2080 - SECONDS)) cargo test -p tanda-core -p tanda-host -p tanda-vm -p tanda-check -p tanda-cli 2>&1 | grep -E "^test result|FAILED|failed|panicked|^error"
if [ $SECONDS -lt 1700 ]; then now speed; rustc -O -o review/load review/load.rs && timeout 200 python3 review/speed.py; fi
now clean; cargo clean 2>&1 | tail -1; rm -rf review/load review/__pycache__
docker ps -a --format '{{.Command}}' | grep -c '/r/'; pgrep -u "$(id -u)" -fc 'tanda-ne[t]-'
