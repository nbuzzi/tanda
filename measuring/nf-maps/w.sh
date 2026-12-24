T=~/AppData/Local/Temp/claude/54b2c66842dd8248/8fceb6c0-9bf5-4169-9dda-dc2a9888fc43/tasks
for i in $(seq 38); do sleep 15; for f in "$@"; do grep -q "^exit [0-9]\|^\[exited with" $T/$f.output && break 2; done; done
for f in "$@"; do echo "== $f"; grep -v "aborator" $T/$f.output | tail -c ${N:-9000}; grep "aborator" $T/$f.output | tail -1; done; ls ~/tanda-lang/line | head -9 | cut -c9-; date
