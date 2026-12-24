# tries until the laboratory has room: go.sh 'COMMAND'. One short line for each try that finds it busy.
for i in $(seq 1 400); do o=$(mktemp); bash ~/tanda-lang/lab.sh tanda-review-net "$1" > $o 2>&1; e=$?
  if [ $e = 75 ] && [ $(wc -l < $o) -le 2 ]; then echo -n "$(sed -n 's/.*: \([0-9]*\) of.*/\1/p' $o) "; else echo; cat $o; echo "code $e"; fi
  rm -f $o; [ $e = 75 ] || break; sleep 25; done; echo; echo "exit $e"
