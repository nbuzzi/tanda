# the first turn, whichever job gets it, is for the tests and the control
if [ ! -e review/win/first ]; then touch review/win/first; bash review/firstturn.sh 2>&1 | tee review/win/first.txt; touch review/win/first.end; else bash review/fuzzpart.sh $1 $2 2>&1 | tee review/win/fuzz-$1.txt; fi
