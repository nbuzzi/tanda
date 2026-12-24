cd "$(dirname "$0")"; T=../target-lower-rt/release/tanda
for f in p/*.tanda; do echo "## $f"; $T $f; echo "exit $?"; echo "-- native"; $T --native $f; echo "exit $?"; done 2>&1
P=../target-lower-rt/probe/release/probe
$P cases hand.txt 2>/dev/null | grep -A3 "refused\|programs"
echo "=== random"; timeout 200 $P random 1 300 > r1.txt 2>&1; echo "exit $?"; tail -c 1500 r1.txt; grep -c "" r1.txt; grep -o 'refused.*code: "[A-Z0-9]*", msg: "[^"]*' r1.txt | cut -c1-110 | sort | uniq -c | sort -rn | head -30
