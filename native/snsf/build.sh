#!/usr/bin/env bash
set -eu
out=$(realpath "$1")
cd "$(dirname "$0")"
core=snsf9x/snes9x
g++ -O2 -std=c++14 -fwrapv -fno-strict-aliasing -DHAVE_STDINT_H -DHAVE_INTTYPES_H -DHAVE_STDBOOL_H -I"$core" -static-libstdc++ -static-libgcc main.cpp SPCFile.cpp snsf9x/SNESSystem.cpp "$core"/*.cpp "$core"/apu/*.cpp -lz -o "$out/wt-snsf"
