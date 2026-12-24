#!/bin/bash
for i in $(seq 1 45); do
  out=$(bash ~/tanda-lang/lab.sh tanda-native-review "$1" 2>&1); rc=$?
  if [ $rc -eq 75 ] || [ $rc -eq 255 ] || { [ $rc -ne 0 ] && echo "$out" | grep -qE "lab-list|^tar:"; }; then sleep 7; continue; fi
  echo "$out"; exit $rc
done
echo "$out" | tail -1; echo STILL BUSY; exit 75
