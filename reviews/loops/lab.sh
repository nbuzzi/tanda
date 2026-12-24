#!/usr/bin/env bash
# lab.sh WORKTREE COMMAND LOG: tries until there is a turn
for i in $(seq 1 200); do
  bash ~/tanda-lang/lab.sh "$1" "$2" > "$3" 2>&1; c=$?
  [ $c = 75 ] || { echo "exit $c" >> "$3"; exit $c; }
  sleep 75
done
echo "no turn" >> "$3"; exit 75
