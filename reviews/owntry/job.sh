#!/bin/bash
# The second round: the model with try, which had stopped on a mistake of its own, and all keys
cd "$(dirname "$0")/.."; here=$PWD; began=$SECONDS
say() { echo; echo "######## $* ($((SECONDS - began)) s)"; }
say build; . review/build.sh
python3 review/stops.py $own $main 2>&1
say model; CAUGHT=1 TRIES=9 timeout 560 python3 review/model.py new $own 480 1000 2>&1 | tail -60
say keys of lent places; timeout 860 python3 review/keys.py $own all 2>&1
rm -rf base; say end
