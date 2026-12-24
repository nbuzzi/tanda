# Two binaries that are surely what their names say, or the job stops
export CARGO_PROFILE_DEV_OPT_LEVEL=1 CARGO_PROFILE_DEV_DEBUG=0; own=$here/target/both/own; main=$here/target/both/main
rm -rf base target/both; mkdir -p base target/both; rm -f target/debug/tanda target-main/debug/tanda; tar -xzf review/base.tgz -C base || exit 1
grep -q '^\[workspace\]' base/Cargo.toml || exit 1; grep -rq '"R009".*data nested' base/crates/vm/src/values.rs && ! grep -rq '"R009".*data nested' crates/vm/src/values.rs || { echo "the sources are not what their names say"; exit 1; }
CARGO_TARGET_DIR=$here/target timeout 900 cargo build -q -p tanda-cli 2> target/log1 || { echo "BUILD OF own FAILED"; tail -20 target/log1; exit 1; }; cp target/debug/tanda $own || exit 1
(cd base && CARGO_TARGET_DIR=$here/target-main timeout 900 cargo build -q -p tanda-cli 2> ../target/log2) || { echo "BUILD OF main FAILED"; tail -20 target/log2; exit 1; }; cp target-main/debug/tanda $main || exit 1
echo "own  $(cat review/commit-own)"; echo "main $(cat review/commit-main)"; sha256sum target/both/own target/both/main
printf 'let mut d: Json = 1; for i in 0..256 { d = [d]; } let r = try { let e: Json = [d]; }; r.is_ok()' > target/control.tanda
o=$($own target/control.tanda 2>&1); m=$($main target/control.tanda 2>&1); echo "CONTROL own: $o"; echo "CONTROL main: $m" | head -1
[ "$o" = false ] && case "$m" in *R009*) true;; *) false;; esac || { echo "THE CONTROL IS WRONG, NOTHING BELOW WOULD COUNT"; exit 1; }
