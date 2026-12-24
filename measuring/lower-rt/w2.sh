# waits up to 9 minutes for the output of a task, then shows it and the stages
O=~/AppData/Local/Temp/claude/54b2c66842dd8248/8fceb6c0-9bf5-4169-9dda-dc2a9888fc43/tasks/$1.output
for i in $(seq 1 52); do [ -s $O ] && break; sleep 10; done; tail -c 9000 $O; bash ~/AppData/Local/Temp/claude/s/337187745920/scratchpad/lower-rt/get.sh | tail -2
