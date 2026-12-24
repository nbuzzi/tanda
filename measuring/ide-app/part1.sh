docker ps --format '{{.ID}} {{.Image}} {{.Status}}' | grep tanda-ide-build
cargo fmt --check && cargo clippy -q --locked -p tanda-host -p tanda-ide --all-targets -- -D warnings && cargo test -q --locked -p tanda-host -p tanda-ide 2>&1 | grep "test result\|FAILED\|failed\|panicked\|appimage"
