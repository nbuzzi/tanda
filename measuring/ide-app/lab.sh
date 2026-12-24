#!/usr/bin/env bash
# LOG WORKTREE COMMAND: waits while the laboratory is busy
log=$1; shift
for i in $(seq 1 600); do
  bash ~/tanda-lang/lab.sh "$@" > "$log" 2>&1; code=$?
  [ $code = 75 ] || break
  sleep 45
done
echo "exit $code" >> "$log"; tail -${TAIL:-15} "$log"
