#!/usr/bin/env bash
set -eu
out=$(realpath "$1")
cd "$(dirname "$0")"
cc -std=gnu11 -O2 -fwrapv main.c snes/*.c -lm -o "$out/wt-snsf"
