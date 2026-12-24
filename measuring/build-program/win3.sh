export CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0
timeout 800 cargo test -p tanda-cli --locked >target/w6.log 2>&1; echo "test $?"
