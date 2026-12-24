# wait.sh SECONDS COMMAND: on the laboratory, when it has room
end=$((SECONDS+$1)); while [ $SECONDS -lt $end ]; do bash "$HOME/tanda-lang/lab.sh" tanda-native-review "$2" 2>&1; c=${PIPESTATUS[0]}; [ $c = 75 ] || { echo "exit $c"; exit $c; }; sleep 45; done; exit 75
