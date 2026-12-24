cargo fmt --all -- --check && echo fmt ok
cargo clippy --workspace --all-targets --locked -- -D warnings -A clippy::chunks_exact_to_as_chunks 2>&1 | grep -v "Checking\|Compiling" | tail -40; echo "clippy ${PIPESTATUS[0]}"
cargo clippy -p tanda-rt --release --locked -- -D warnings -A clippy::chunks_exact_to_as_chunks 2>&1 | grep -v "Checking\|Compiling" | tail -20; echo "clippy release ${PIPESTATUS[0]}"
timeout 900 cargo test --release -p tanda-rt --features checks --lib 2>&1 | grep -v Compiling | tail -20
