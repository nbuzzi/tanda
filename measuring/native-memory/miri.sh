# Miri in folders of its own inside of target: the installed toolchains stay as they are
X=$PWD/target/miri-own; mkdir -p $X
export RUSTUP_HOME=$X/rustup XDG_CACHE_HOME=$X/cache CARGO_TARGET_DIR=$X/target
timeout 400 rustup toolchain install nightly --profile minimal -c miri -c rust-src --no-self-update 2>&1 | tail -4
MIRIFLAGS="-Zmiri-strict-provenance" timeout 900 cargo +nightly miri test -p tanda-rt --lib tests::memory 2>&1 | tail -40
unset RUSTUP_HOME; rustup toolchain list
