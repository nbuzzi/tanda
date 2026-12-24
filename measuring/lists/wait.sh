# wait.sh SECONDS: until a turn of Windows ended or the laboratory gave one
S=~/AppData/Local/Temp/claude/s/337187745920/scratchpad/lists; end=$((SECONDS+$1))
while [ $SECONDS -lt $end ]; do grep -q "^release" $S/state2 2>/dev/null && break; grep -q "^exit" $S/lab.log && break; sleep 10; done
date; cat $S/state2 2>/dev/null; ls ~/tanda-lang/AFTER 2>/dev/null; tail -n 3 $S/lab.log
