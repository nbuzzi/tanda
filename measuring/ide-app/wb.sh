# compiles the window alone and puts it into the folder of the trial
M=$1
python ~/tanda-lang/win.py tanda-platform 'cd editors/ide/app && export CARGO_INCREMENTAL=0; cargo update --offline -w -q; node page.mjs && npx tauri build --no-bundle -- --locked' > $M/win5.log 2>&1; echo "exit $?" >> $M/win5.log
grep -v "Compiling\|Download" $M/win5.log | tail -30
