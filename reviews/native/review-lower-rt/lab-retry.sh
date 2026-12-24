#!/usr/bin/env bash
# Runs a command on the laboratory. Waits while it is busy, and tries again when another copy of the same folder was in the way.
cd "$(dirname "$0")/.."
end=$((SECONDS + ${WAIT:-540}))
while :; do
  out=$(bash ../lab.sh tanda-native-review "echo reached; $1" 2>&1)
  case $out in *reached*) printf '%s\n' "$out" | grep -v "laboratory\|^reached"; exit 0 ;; esac
  [ $SECONDS -ge $end ] && { echo "still busy"; exit 75; }
  sleep $((8 + RANDOM % 9))
done
