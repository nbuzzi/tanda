# One turn of at most 10 minutes. After a mistake it waits a short time for a repair (a new file `go`), inside of the same turn.
S=~/AppData/Local/Temp/claude/s/337187745920/scratchpad/lists
export CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0
echo "turn $(date)" >> $S/state
until cargo test --no-run -p tanda-rt -p tanda-std > $S/compile.log 2>&1; do
  rm -f $S/go; echo "compile failed at $SECONDS" >> $S/state
  while [ ! -e $S/go ]; do [ $SECONDS -gt 500 ] && { echo "end" >> $S/state; exit 1; }; sleep 2; done
done
echo "compiled at $SECONDS" >> $S/state
until cargo test --no-fail-fast -p tanda-rt -p tanda-std > $S/test.log 2>&1; do
  rm -f $S/go; echo "tests failed at $SECONDS" >> $S/state
  while [ ! -e $S/go ]; do [ $SECONDS -gt 420 ] && { echo "end" >> $S/state; exit 1; }; sleep 2; done
done
echo "tests good at $SECONDS" >> $S/state
[ -e target/release/tanda.exe ] || cargo build --release -p tanda-cli > $S/release.log 2>&1; echo "release $? at $SECONDS" >> $S/state
