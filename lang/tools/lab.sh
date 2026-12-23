#!/usr/bin/env bash
# Copies this workspace to a folder of its own on a Linux build machine and runs a command there.
# usage: AIL_LAB=user@host AIL_LAB_KEY=path tools/lab.sh NAME COMMAND...
set -euo pipefail
: "${AIL_LAB:?set AIL_LAB to user@host}" "${AIL_LAB_KEY:?set AIL_LAB_KEY to the ssh key}"
name=$1; shift
case $name in *[!a-z0-9-]*|'') echo "bad name" >&2; exit 2;; esac
root=$(cd "$(dirname "$0")/.." && pwd)
dir=".labctl-work/ailang-$name"
run=(ssh -o BatchMode=yes -o ConnectTimeout=15 -i "$AIL_LAB_KEY" "$AIL_LAB")
tar -C "$root" --exclude=./target --exclude=./bench/out -cf - . |
  "${run[@]}" "mkdir -p $dir/src && cd $dir/src && find . -mindepth 1 -maxdepth 1 ! -name target ! -name Cargo.lock -exec rm -rf {} + && tar -xmf -"
printf -v command '%q ' "$@"
[ $# -eq 1 ] && command=$1
"${run[@]}" "bash -lc $(printf %q "cd ~/$dir/src && export CARGO_BUILD_JOBS=3 CARGO_TERM_COLOR=never && $command")"
