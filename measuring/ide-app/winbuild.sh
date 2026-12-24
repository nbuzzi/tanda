M=$1
export CARGO_INCREMENTAL=0
python ~/tanda-lang/win.py tanda-platform 'export CARGO_TARGET_DIR=$PWD/editors/ide/app/target; cargo build --release --locked -p tanda-cli && cd editors/ide/app && cargo build --release --locked' > $M/win3.log 2>&1; echo "exit $?" >> $M/win3.log
python ~/tanda-lang/win.py tanda-platform 'pwsh -NoProfile -File editors/ide/app/windows.ps1' > $M/win4.log 2>&1; echo "exit $?" >> $M/win4.log
grep -v "Compiling\|Download" $M/win4.log | tail -40
