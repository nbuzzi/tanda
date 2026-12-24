(cd review/win/proof; for p in tanda-vm tanda-std tanda-cli; do echo "== $p $(date +%T)"; CARGO_TARGET_DIR=../target-t timeout 400 cargo test -p $p 2>&1 | grep -E "^test result|FAILED|failed|panicked|error" | head -40; done; date +%T)
[ $SECONDS -lt 500 ] && timeout 350 bash review/winctl.sh; date +%T
