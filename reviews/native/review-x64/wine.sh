set -x
apt-get update -qq && apt-get install -y -qq --no-install-recommends wine64 wine gcc-mingw-w64-x86-64 >/dev/null 2>&1; echo apt $?
rustup target add x86_64-pc-windows-gnu 2>&1 | tail -1
export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUNNER=wine CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc WINEDEBUG=-all CARGO_BUILD_JOBS=2 CARGO_TARGET_DIR=/tmp/t TANDA_MODULES=20000
cd /w/src; which wine
timeout 2200 cargo test --locked --release --target x86_64-pc-windows-gnu --no-fail-fast -p tanda-x64 -p tanda-native 2>&1 | tail -150
cargo build --locked --release --target x86_64-pc-windows-gnu -p tanda-cli 2>&1 | tail -3
cp -r /w/data /tmp/data; cd /tmp/data
cat > /tmp/tanda.sh <<'X'
#!/bin/sh
exec wine /tmp/t/x86_64-pc-windows-gnu/release/tanda.exe "$@"
X
chmod +x /tmp/tanda.sh; which python3 || apt-get install -y -qq python3 >/dev/null 2>&1
timeout 1200 python3 /w/borders.py /tmp/tanda.sh | cut -c1-300 | grep -v "^same .* 0 " 
for p in nbody mandelbrot csv_group word_freq fib; do for k in "" --native; do timeout 300 /tmp/tanda.sh $k /w/src/bench/speed/tanda/$p.tanda | md5sum; done; done
