#!/usr/bin/env bash
R=$PWD/review; export PYTHONIOENCODING=utf8 PYTHONUTF8=1
cargo build -p tanda-cli 2>&1 | tail -1; (cd review/old && CARGO_TARGET_DIR=$R/target-old cargo build -p tanda-cli 2>&1 | tail -1)
N=target/debug/tanda.exe; O=$R/target-old/debug/tanda.exe
sed -n "/^cat > review.two.py/,/^P$/p" review/extra.sh | sed '1d;$d' > review/two.py
for x in $N $O; do echo "=== $x" | sed 's/.*target/target/'; python review/battery.py $x review/both.txt; timeout 100 python review/two.py $x; done
python review/small.py "$(cygpath -m $PWD/$N)" "$(cygpath -m $O)" 2>&1
echo "$SECONDS s"
