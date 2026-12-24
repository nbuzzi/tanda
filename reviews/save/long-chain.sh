#!/usr/bin/env bash
# long-chain.sh COMMIT: the long parts, a job for each line, one after the other; each goes back into the line before
C=$1; d=~/tanda-lang/tanda-review-save/review
while read -r job; do [ -n "$job" ] || continue; bash $d/in-line.sh; for t in 1 2 3 4 5 6 7 8; do bash $d/lab-wait.sh "$job" < /dev/null; c=$?; [ $c = 75 ] || break; done; echo "job long [$job] ended with $c"; done <<J
bash review/job_long.sh $C byhand unmarked split:shapes,double,undo_kill,undo_fails
bash review/job_long.sh $C model circles:150,1 cuts2 fulldisk
bash review/job_long.sh $C overlap:600 split:many,others diskerr
PARTS="again:1 journals:1 rightly:1 race:4 edits:1" bash review/job_keeps.sh $C
bash review/job_long.sh $C nested:900 dropped silent
bash review/job_long.sh $C revert:500 points stops ident
bash review/job_long.sh $C cases term more locks race cost
bash review/job_long.sh $C container long group:3
J
echo "the long chain ended"
