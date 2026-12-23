#!/usr/bin/env bash
# Copies this workspace to a folder of its own on a Linux build machine and runs a command there.
# usage: TANDA_LAB=user@host TANDA_LAB_KEY=path tools/lab.sh NAME COMMAND...
set -euo pipefail
: "${TANDA_LAB:?set TANDA_LAB to user@host}" "${TANDA_LAB_KEY:?set TANDA_LAB_KEY to the ssh key}"
name=$1; shift
case $name in *[!a-z0-9-]*|'') echo "bad name" >&2; exit 2;; esac
root=$(cd "$(dirname "$0")/.." && pwd)
dir=".tanda-lab/$name"
run=(ssh -o BatchMode=yes -o ConnectTimeout=15 -i "$TANDA_LAB_KEY" "$TANDA_LAB")
tar -C "$root" --exclude=./target --exclude=./bench/agents/out -cf - . |
  "${run[@]}" "mkdir -p $dir/src && cd $dir/src && find . -mindepth 1 -maxdepth 1 ! -name target ! -name Cargo.lock -exec rm -rf {} + && tar -xmf -"
printf -v command '%q ' "$@"
[ $# -eq 1 ] && command=$1
"${run[@]}" "bash -lc $(printf %q "cd ~/$dir/src && export CARGO_BUILD_JOBS=3 CARGO_TERM_COLOR=never && $command")"
