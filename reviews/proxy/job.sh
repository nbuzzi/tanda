cut -d' ' -f1-3 /proc/loadavg; cargo build -p tanda-cli 2>&1 | tail -1
timeout 300 python3 review/proxy.py 2>&1
timeout 300 cargo test -p tanda-host prox 2>&1 | grep -E '^test |test result: .* [1-9][0-9]* passed|error'
cargo clean 2>&1 | tail -1; rm -rf review/__pycache__
