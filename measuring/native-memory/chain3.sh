D=$(dirname "$0"); until grep -q '^exit' $D/check.log 2>/dev/null; do sleep 15; done
bash $D/lab.sh miri2 $D/miri2.sh
