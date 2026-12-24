# lab.sh NAME COMMAND-FILE: tries every 40 s until the laboratory is free, at most 2 hours. Output in NAME.log
D=$(dirname "$0")
for i in $(seq 180); do bash ~/tanda-lang/lab.sh tanda-native-memory "$(cat "$2")" > "$D/$1.log" 2>&1; c=$?; [ $c = 75 ] || break; sleep 40; done; echo "exit $c" >> "$D/$1.log"; tail -c 6000 "$D/$1.log"
