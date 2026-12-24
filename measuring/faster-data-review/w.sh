T=~/AppData/Local/Temp/claude/54b2c66842dd8248/8fceb6c0-9bf5-4169-9dda-dc2a9888fc43/tasks
O=$T/$1.output; n=$(stat -c %s "$O")
for i in $(seq 1 45); do [ $(stat -c %s "$O") != $n ] && break; sleep 10; done; cut -c1-1500 "$O" | tail -c 9000; echo; date; grep -n faster-data ~/tanda-lang/LAB-FIRST
