cd "$(dirname "$0")/.."; now() { echo "== $SECONDS s, load $(cut -d' ' -f1-3 /proc/loadavg): $*"; }
now build; cargo build --release -p tanda-cli 2>&1 | tail -2; mkdir -p target/both; cp target/release/tanda target/both/new
now types; timeout 200 python3 review/types_check.py target/both/new
now check; timeout 420 python3 review/trial/check_input.py target/both/new
now tests; timeout $((1380 - SECONDS)) cargo test -p tanda-check -p tanda-host -p tanda-lsp -p tanda-cli 2>&1 | grep -E "^test result|FAILED|panicked|^error"
if [ $SECONDS -lt 1500 ]; then now control 999c265; patch -s -p1 < review/control.patch && timeout 400 cargo build --release -p tanda-cli 2>&1 | tail -1; cp target/release/tanda target/both/old; patch -s -R -p1 < review/control.patch
timeout 100 python3 review/types_check.py target/both/old patterns; timeout 150 python3 review/trial/check_input.py target/both/old who broken; fi
now clean; cargo clean 2>&1 | tail -1; rm -rf review/trial/__pycache__; pgrep -u "$(id -u)" -fc 'tanda-inpu[t]-'
