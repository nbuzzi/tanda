#!/usr/bin/env bash
# Inside of the container of the build: tries the AppImage, or with "deb" the program of that package, on a display that nobody sees.
set -euo pipefail
cd "$(dirname "$0")/.."
export PICTURES=${PICTURES:-$PWD/test/pictures} LANG=${LANG:-C.UTF-8} XDG_RUNTIME_DIR=$(mktemp -d) NO_AT_BRIDGE=1
if [ "${1:-}" = deb ]; then
  place=$(mktemp -d)
  dpkg -x out/*.deb "$place"
  export PROGRAM=$place/usr/bin/tanda-ide
else
  export PROGRAM=$(ls "$PWD"/out/*.AppImage)
fi
exec xvfb-run -a -s "-screen 0 1280x860x24" dbus-run-session -- bash -c 'openbox & sleep 1; node --test --test-reporter=${REPORTER:-spec} test/app.test.mjs'
