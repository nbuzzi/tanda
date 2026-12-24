#!/bin/bash
# The second round: the two judges of the fixes, which had stopped on mistakes of their own, and the other texts
cd "$(dirname "$0")/.."; here=$PWD; began=$SECONDS
say() { echo; echo "######## $* ($((SECONDS - began)) s)"; }
say build; . review/build.sh
python3 review/more.py $own $main 2>&1
say what was refused only with a lent name; python3 review/keys.py $own list 2>&1 | cut -c1-900; python3 review/keys.py $own renamed 2>&1 | cut -c1-900
say the rule for parameters; python3 review/params.py $own $main 2>&1; say sums with never; timeout 170 python3 review/never.py $own $main 120 2>&1 | cut -c1-1500
say the same text for rustc; timeout 400 python3 review/rust.py $own 700 1 2>&1 | tail -170 | cut -c1-1200
say fixes on known programs; NOTRY=1 timeout 440 python3 review/fixes.py $own 380 70000000 2>&1 | tail -110 | cut -c1-1200
say "control, f76f1ff: its fixes changed what a program gives, so it" ; echo "has to say OTHER RESULT"; rm -rf ctl; mkdir ctl; tar -xzf review/ctl.tgz -C ctl; rm -f target-ctl/debug/tanda
(cd ctl && CARGO_TARGET_DIR=$here/target-ctl timeout 400 cargo build -q -p tanda-cli 2>&1 | grep "^error"); [ -x target-ctl/debug/tanda ] && sha256sum target-ctl/debug/tanda && NOTRY=1 timeout 200 python3 review/fixes.py target-ctl/debug/tanda 120 70000000 2>&1 | grep "OTHER\|SAME" | cut -c1-200
say compare as it is now, wider; (ulimit -v 8000000; PROGRAMS=20000 SEED=900000 timeout 300 cargo test -q -p tanda-vm --test compare random_programs -- --nocapture 2>&1 | tail -c 2500)
say texts; FROM=978 timeout 330 python3 review/old.py $own $main base 300 2>&1 | tail -60
rm -rf base ctl; say end
