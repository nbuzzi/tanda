D=$(dirname "$0"); until grep -q '^exit' $D/miri2.log 2>/dev/null; do sleep 15; done
bash $D/lab.sh clippy $D/clippy.sh
