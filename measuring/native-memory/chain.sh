D=$(dirname "$0"); for i in $(seq 30); do grep -q '^exit' $D/left.log && break; sleep 20; done
bash $D/lab.sh c1 $D/c1.sh; bash $D/lab.sh c2 $D/c2.sh; bash $D/lab.sh miri $D/miri.sh
