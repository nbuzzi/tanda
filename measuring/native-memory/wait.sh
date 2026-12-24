L=$(dirname "$0")/$1.log; for i in $(seq 17); do grep -q "^exit" $L 2>/dev/null && { tail -60 $L; exit; }; sleep 10; done; head -c 200 $L
