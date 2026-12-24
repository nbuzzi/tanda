#!/usr/bin/env bash
# mix.sh build | run : the mix of loops and sum-with-never, 9a1c9c9 against 2ec68dd
cd "$(dirname "$0")"; . ./make.sh; T=$PWD/target; O=$T/mixout; mkdir -p $O; export PYTHONIOENCODING=utf8 PYTHONUTF8=1
if [ "$1" = build ]; then
  for c in 9a1c9c9 2ec68dd; do d=$T/mix-$c; rm -rf $d; mkdir -p $d; git -C .. archive $c | tar -x -C $d; mkdir $d/mix; cp -r mix/. $d/mix/; cp $d/Cargo.lock $d/mix/; make "mix" $c $d/mix $T/build-$c debug/review-mix.exe || exit 1; done; exit
fi
N=$T/build-9a1c9c9/debug/review-mix.exe; V=$T/build-2ec68dd/debug/review-mix.exe; sha256sum $N $V | cut -c1-16
bash mixcases.sh > $O/cases
say "cases, 9a1c9c9"; $N one $(cygpath -m $O/cases); say "cases, control 2ec68dd: only the answers"; $V one $(cygpath -m $O/cases) | grep -v "^---\|^    " | cut -c1-200
say "long, 9a1c9c9"; $N long
say "long, control 2ec68dd"; $V long
for s in 1 2 3; do say "random $s"; python mixgen.py make 12000 $s $O/p$s $O/w$s && timeout 150 $N run $(cygpath -m $O/p$s) > $O/o$s; python mixgen.py compare $O/o$s $O/w$s $O/p$s | cut -c1-1800; done
say "random 1 on the control: how many programs before it ends"; timeout 60 $V run $(cygpath -m $O/p1) 2>&1 | tail -2 | cut -c1-200; say end
