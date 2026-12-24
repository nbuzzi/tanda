#!/usr/bin/env bash
# Measures what the decision records in docs/decisions compare, and writes results.txt. x86-64 Linux with nasm, a C compiler and Rust.
# These tools only serve to compare: nothing here is a part of Tanda.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
out=${1:-$here/results.txt}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
nasm -felf64 "$here/calls.asm" -o "$work/calls.o"
"${CC:-cc}" -O2 "$here/calls.c" "$work/calls.o" -o "$work/calls"
rustc --edition 2021 -O "$here/layout.rs" -o "$work/layout"
{
  echo "$(date -u +%F), $(grep -m1 'model name' /proc/cpuinfo | cut -d: -f2- | xargs), load before $(cut -d' ' -f1 /proc/loadavg)"
  echo
  echo "-- calls.asm: fib(32), for one call; 20 million turns of a loop, for one turn"
  "$work/calls"
  echo
  "$work/layout"
} | tee "$out"
