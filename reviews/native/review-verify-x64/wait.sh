# wait.sh SECONDS COMMAND: asks the laboratory again and again until it has room
end=$((SECONDS+$1)); while [ $SECONDS -lt $end ]; do bash "$HOME/tanda-lang/lab.sh" tanda-native-review "$2" > "$3" 2>&1; c=$?; [ $c = 75 ] || { echo "exit $c"; exit $c; }; sleep 40; done; echo busy; exit 75
