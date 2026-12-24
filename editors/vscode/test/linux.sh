#!/bin/sh
# The tests of editor.mjs on a Linux without a screen, inside of a container that has xvfb. Needs what `npm ci` and `npm run package` make.
#   TANDA=/path/of/tanda test/linux.sh [MODE...]
# git is there for the test of permissions. The sandbox of the editor needs rights that a container does not have.
set -e
cd "$(dirname "$0")/.."
export DONT_PROMPT_WSL_INSTALL=1 ELECTRON_DISABLE_SANDBOX=1
exec xvfb-run -a -s "-screen 0 1280x900x24" node test/editor.mjs "$@"
