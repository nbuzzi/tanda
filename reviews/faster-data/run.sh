# run.sh MODE SECONDS SEED... : two at a time, old against new
m=$1; t=$2; shift 2
for s in "$@"; do echo $s; done | xargs -P 2 -I{} python3 zz-review/fuzz.py $PWD/target/bin/old $PWD/target/bin/${NEW:-fix} $m {} $t
