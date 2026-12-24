# Two binaries that are surely what their names say, or the job stops. Own target folders, own workspaces, nothing older is left.
export CARGO_PROFILE_DEV_OPT_LEVEL=1; own=$here/target/both/own; main=$here/target/both/main
rm -rf base target/both; mkdir -p base target/both review/found; rm -f target/debug/tanda target-main/debug/tanda; tar -xzf review/base.tgz -C base || exit 1
grep -q '^\[workspace\]' base/Cargo.toml || { echo "main has no workspace of its own"; exit 1; }
ls crates/check/src/lends.rs > /dev/null || exit 1; [ -e base/crates/check/src/lends.rs ] && { echo "base is not main"; exit 1; }
CARGO_TARGET_DIR=$here/target timeout 900 cargo build -q -p tanda-cli 2> target/log1 || { echo "BUILD OF own FAILED"; tail -20 target/log1; exit 1; }
cp target/debug/tanda $own || exit 1
(cd base && CARGO_TARGET_DIR=$here/target-main timeout 900 cargo build -q -p tanda-cli 2> ../target/log2) || { echo "BUILD OF main FAILED"; tail -20 target/log2; exit 1; }
cp target-main/debug/tanda $main || exit 1
echo "own  $(cat review/commit-own)"; echo "main $(cat review/commit-main)"; sha256sum $own $main | sed "s#$here/##"
printf 'fn up(n: &mut Int) { n += 1; } let mut a = 1; up(&mut a); a' > target/control.tanda
o=$($own target/control.tanda 2>&1); m=$($main target/control.tanda 2>&1); echo "CONTROL own: $o"; echo "CONTROL main: $m" | head -1
[ "$o" = 2 ] && case "$m" in C0*) true;; *) false;; esac || { echo "THE CONTROL IS WRONG, NOTHING BELOW WOULD COUNT"; exit 1; }
export CARGO_TARGET_DIR=$here/target
