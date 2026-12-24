bash review/winbuild.sh
cd review/win/proof; CARGO_TARGET_DIR=../target-t timeout 560 cargo test -q --no-run -p tanda-vm -p tanda-std -p tanda-cli 2>&1 | tail -15; echo "rc ${PIPESTATUS[0]}"; date +%T
