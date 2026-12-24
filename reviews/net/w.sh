# waits at most 165 s until one of these files has a line that begins with "exit", then shows their ends
for i in $(seq 1 33); do grep -lq '^exit' "$@" && break; sleep 5; done; for f in "$@"; do echo "--- $(basename $f)"; tail -n ${N:-5} "$f"; done
