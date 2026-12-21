#!/usr/bin/env bash
set -euo pipefail
out="$1"
cd "$(dirname "$0")"
sources=(mix.c)
for f in src/*.c; do [[ $f == src/scsplfo.c || $f == src/qsound_mame.c ]] || sources+=("$f");done
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
flags=(-O2 -fno-strict-aliasing -fwrapv -fstack-protector-strong)
for f in "${sources[@]}"; do
 cc -std=gnu11 "${flags[@]}" -c "$f" -o "$tmp/${f##*/}.o"
done
c++ -std=c++17 -DNDEBUG "${flags[@]}" advanced.cpp ymfm/*.cpp "$tmp"/*.o -lm -o "$out"
