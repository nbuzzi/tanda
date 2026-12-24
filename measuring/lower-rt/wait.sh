G="~/AppData/Local/Temp/claude/s/337187745920/scratchpad/lower-rt"; F=$1; cd $G
for i in $(seq 1 18); do tail -n 2 $F | grep -q "started\|still busy" && break; sleep 30; done
bash ~/tanda-lang/lab.sh --get tanda-native-review lr-out . 2>&1 | tail -1; cat $G/lr-out/stages 2>/dev/null; bash ~/tanda-lang/lab.sh tanda-native-review 'uptime' 2>&1 | grep load | head -1
