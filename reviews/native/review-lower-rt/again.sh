# Stops what an earlier all.sh of this folder still runs, and runs these stages here, inside of the lane.
D="$(cd "$(dirname "$0")/.."; pwd)"; cd "$D"
for p in $(pgrep -f 'release/probe random'); do case "$(readlink /proc/$p/exe)" in "$D"/*) kill $p ;; esac; done
mkdir -p lr-out; : > lr-out/stages
bash review-lower-rt/all.sh "$@"
tail -n 3 lr-out/build; tail -n 14 lr-out/random-*
