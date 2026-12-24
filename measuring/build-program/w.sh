T=~/AppData/Local/Temp/claude/54b2c66842dd8248/8fceb6c0-9bf5-4169-9dda-dc2a9888fc43/tasks
for i in $(seq 38); do for n in "$@"; do grep -qs "^EXIT\|^rc \|never free" $T/$n.output && break 2; done; sleep 15; done
date; for n in "$@"; do echo "== $n"; grep -v "^The lab" $T/$n.output | tail -n 40; done
