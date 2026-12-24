# all parts on the laboratory; each writes target/review-NAME.txt
cd "$(dirname "$0")/.."; uptime; nproc; rustc --version; python3 --version; ulimit -n
cargo build --release -p tanda-cli 2>&1 | tail -3 || exit 1
[ -x target/release/tanda ] || exit 1
rustc -O -o review/load review/load.rs 2>&1 | tail -5
for part in ${PARTS:-listen perm opened waits data extra peers grow speed}; do echo "== $part $(cut -d' ' -f1 /proc/loadavg)"; timeout 900 python3 review/$part.py > target/review-$part.txt 2>&1; echo "   code $?"; done
docker images --format '{{.Repository}}:{{.Tag}} {{.Size}}' | grep -i 'python\|debian\|ubuntu' | head
rm -rf /tmp/tanda-net-*; uptime
