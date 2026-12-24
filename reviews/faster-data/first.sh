exec > >(tee target/log.txt) 2>&1
mkdir -p target/bin
which perf valgrind strace; cat /proc/sys/kernel/perf_event_paranoid
for v in base head; do rm -rf target/$v-src; mkdir -p target/$v-src; tar xzf zz-review/$v.tgz -C target/$v-src; done
export CARGO_TARGET_DIR=$PWD/target/rel
b() { (cd $1 && cargo build --release -q -p tanda-cli) && cp target/rel/release/tanda target/bin/$2; }
b target/base-src old; b target/head-src new; b . fix
ls -la target/bin; date
echo "== new tests on the old code (have to fail)"
cp crates/std/src/tests.rs target/head-src/crates/std/src/tests.rs
sed 's/write_u8(0xff)/write_u8(2)/' crates/core/src/value.rs > target/head-src/crates/core/src/value.rs
export CARGO_TARGET_DIR=$PWD/target
(cd target/head-src && cargo test -q -p tanda-std -p tanda-core --no-fail-fast -- texts_that_come keys_that_differ 2>&1 | grep -E "^test |panicked|assert|left|right|result|error" | head -30)
echo "== and on the repaired code"
cargo test -q -p tanda-std -p tanda-core -p tanda-host --no-fail-fast 2>&1 | grep -vE "^\.*$|^$" | tail -40
date
timeout 300 python3 zz-review/count.py old,new,fix small
timeout 500 python3 zz-review/count.py old,new,fix csv_group,word_freq,json_rewrite,json_csv_join,rename_text,log_count,map_keys
date
bash zz-review/run.sh data 240 1 2
bash zz-review/run.sh files 240 1 2
date
