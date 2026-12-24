S=~/AppData/Local/Temp/claude/s/337187745920/scratchpad/lists
export CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0
echo "turn $(date)" > $S/state2
[ -e $S/base.exe ] || { (cd $S/base && cargo build --release -p tanda-cli > $S/base.log 2>&1 && cp target/release/tanda.exe $S/base.exe); echo "base $? $SECONDS" >> $S/state2; }
cargo build --release --manifest-path bench/speed/rust/Cargo.toml --target-dir $S/rust > $S/rust.log 2>&1; echo "rust $? $SECONDS" >> $S/state2
cargo test --no-run -p tanda-rt -p tanda-std -p tanda-lower -p tanda-native > $S/compile.log 2>&1; echo "compiled $? $SECONDS" >> $S/state2
cargo test --no-fail-fast -p tanda-rt -p tanda-std -p tanda-lower -p tanda-native > $S/test2.log 2>&1; echo "tests $? $SECONDS" >> $S/state2
cargo clippy -p tanda-rt -p tanda-std -p tanda-lower -p tanda-native --all-targets -- -D warnings > $S/clippy.log 2>&1; echo "clippy $? $SECONDS" >> $S/state2
[ $SECONDS -lt 480 ] && cargo build --release -p tanda-cli > $S/release.log 2>&1 && cp target/release/tanda.exe $S/new2.exe; echo "release $? $SECONDS" >> $S/state2
