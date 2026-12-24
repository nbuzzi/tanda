#!/usr/bin/env bash
# lab-try.sh MINUTES COMMAND: asks for a turn every 60 s
end=$(( $(date +%s) + $1 * 60 )); shift
while :; do
  bash ~/tanda-lang/lab.sh tanda-nf-maps "$1"; c=$?
  [ $c != 75 ] && { echo "exit $c"; exit $c; }
  [ $(date +%s) -gt $end ] && { echo "no turn"; exit 75; }
  sleep 60
done
