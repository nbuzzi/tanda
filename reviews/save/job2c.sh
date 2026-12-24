#!/usr/bin/env bash
# Somebody's edit in a run that goes on: main only, built from its own files
set -u; P=$PWD/target/pure; (cd review && python3 -m py_compile byhand.py && echo scripts are right)
bash review/build-old.sh bdd1c26 || { echo "error: main was not built"; exit 1; }
echo "#### bdd1c26"; TANDA_BIN=$P/tanda-bdd1c26 bash review/all.sh byhand
