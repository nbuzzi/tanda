#!/bin/sh
# Builds libengine.so into the folder of the app, or into the one that is given.
cd "$(dirname "$0")" && ${CC:-cc} -std=c11 -O2 -Wall -Wextra -shared -fPIC -o "${1:-../app}/libengine.so" engine.c -lpthread
