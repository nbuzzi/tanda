cd "$(dirname "$0")/.."; export PYTHONUTF8=1
timeout 250 python review/speed.py > target/review-win-speed.txt 2>&1; echo "speed $?"
timeout 100 python review/extra.py > target/review-win-extra.txt 2>&1; echo "extra $?"
timeout 300 python review/grow.py > target/review-win-grow.txt 2>&1; echo "grow $?"
rm -rf review/__pycache__
