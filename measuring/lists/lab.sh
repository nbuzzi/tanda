end=$((SECONDS+7200)); S=~/AppData/Local/Temp/claude/s/337187745920/scratchpad/lists
while [ $SECONDS -lt $end ]; do bash ~/tanda-lang/lab.sh tanda-nf-lists "$(cat $S/labcmd)" > $S/lab.log 2>&1; c=$?; [ $c != 75 ] && { echo "exit $c" >> $S/lab.log; exit; }; sleep 60; done; echo "no turn" >> $S/lab.log
