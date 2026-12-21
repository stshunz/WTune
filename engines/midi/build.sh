#!/usr/bin/env bash
set -eu
out=$(realpath "$1")
cd "$(dirname "$0")"
python3 bank.py "$out/wt_bank.h"
cc -O2 -I"$out" main.c -lm -o "$out/wt-midi"
