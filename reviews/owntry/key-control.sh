# The control for keys.py: the checker leaves a key that is a name in its place, without a variable of its own. Then the machine has to lose it.
rm -rf ctl; mkdir ctl; tar --exclude=./ctl --exclude=./base --exclude=./target --exclude='./target-*' --exclude=./review -cf - . | tar -xf - -C ctl
a='if !matches!(index.kind, ExprKind::Const(_)) {'; [ "$(grep -cF "$a" ctl/crates/check/src/lends.rs)" = 1 ] || { echo "the place to change is not there"; exit 1; }
sed -i 's/if !matches!(index.kind, ExprKind::Const(_)) {/if !matches!(index.kind, ExprKind::Const(_) | ExprKind::Local(_)) {/' ctl/crates/check/src/lends.rs; diff crates/check/src/lends.rs ctl/crates/check/src/lends.rs
rm -f target-ctl/debug/tanda; (cd ctl && CARGO_TARGET_DIR=$here/target-ctl timeout 600 cargo build -q -p tanda-cli 2>&1 | tail -5); [ -x target-ctl/debug/tanda ] && sha256sum target-ctl/debug/tanda && timeout 150 python3 review/keys.py target-ctl/debug/tanda short; rm -rf ctl
