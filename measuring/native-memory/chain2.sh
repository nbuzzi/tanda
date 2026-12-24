D=$(dirname "$0"); until grep -q '^exit' $D/miri.log; do sleep 15; done
for n in c2 check; do rm -f $D/$n.log; bash $D/lab.sh $n $D/$n.sh; done
