#!/usr/bin/env bash
# Inside of the container of the build: tries the AppImage, or the program that is named, on a display that nobody sees.
set -euo pipefail
cd "$(dirname "$0")/.."
export PROGRAM=${1:-$(ls "$PWD"/out/*.AppImage)} PICTURES=${PICTURES:-$PWD/test/pictures} LANG=${LANG:-C.UTF-8} XDG_RUNTIME_DIR=$(mktemp -d) NO_AT_BRIDGE=1
exec xvfb-run -a -s "-screen 0 1280x860x24" dbus-run-session -- bash -c 'openbox & sleep 1; node --test --test-reporter=spec test/app.test.mjs'
