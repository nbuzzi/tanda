# Builds the IDE for Windows into out\: an installer for the current user, and a portable zip.
# Needs Rust (msvc), Node 22.14 or newer, and the network: the first time it gets NSIS and the bootstrapper of WebView2, into target\.
$ErrorActionPreference = 'Stop'
& node (Join-Path $PSScriptRoot 'build.mjs')
exit $LASTEXITCODE
