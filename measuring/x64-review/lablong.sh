#!/bin/bash
# lablong OUT CMD : in the foreground on the laboratory, waits for its turn
O=$1
for i in $(seq 1 3000); do
  bash ~/tanda-lang/lab.sh tanda-native-review "$2" > "$O.tmp" 2>&1; rc=$?
  if [ $rc -eq 75 ] || [ $rc -eq 255 ] || { [ $rc -ne 0 ] && grep -qE "lab-list|^tar:" "$O.tmp"; }; then sleep 15; continue; fi
  mv "$O.tmp" "$O"; echo "exit $rc" >> "$O"; exit $rc
done
echo GAVE UP > "$O"
