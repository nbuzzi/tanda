M=$1; cd ~/tanda-lang/tanda-platform/editors/ide/app
export PROGRAM=$(cygpath -m $M/try1/tanda-ide-0.2.0-windows-x64/tanda-ide.exe) PICTURES=$(cygpath -m $M/pics); timeout 280 node --test --test-reporter=spec test/app.test.mjs > $M/t.log 2>&1; grep -n "✖\|✔\|ℹ\|never\|Error" $M/t.log | cut -c1-260 | head -${2:-60}
