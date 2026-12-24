cd "$(dirname "$0")/.."; export PYTHONUTF8=1
rustc -O -o review/load.exe review/load.rs 2>&1 | tail -5
timeout 100 python review/peers.py > target/review-win-peers.txt 2>&1; echo "peers $?"
timeout 250 python review/speed.py > target/review-win-speed2.txt 2>&1; echo "speed $?"
rm -rf review/__pycache__
