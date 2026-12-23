# Everything that has to pass before a commit, on Windows. tools/check.py says how; --list names the parts.
$check = Join-Path $PSScriptRoot 'check.py'
if (Get-Command py -ErrorAction SilentlyContinue) { & py -3 $check @args } else { & python $check @args }
exit $LASTEXITCODE
