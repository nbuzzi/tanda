#!/usr/bin/env bash
# Everything that has to pass before a commit. tools/check.py says how; --list names the parts.
exec python3 "$(dirname "$0")/check.py" "$@"
