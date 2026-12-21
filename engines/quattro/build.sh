#!/usr/bin/env bash
set -eu
out=$(realpath "$1")
cd "$(dirname "$0")"
source ../sources.sh
work="$root/target/quattro"
source_tree QuattroPlay "$work"
sed -i 's/#include "audio.h"/typedef struct { struct {int MuteRear;} state; } QP_Audio;/' "$work/src/qp.h"
cp main.c "$work/frontend.c"
cd "$work"
cc -include stdio.h -O2 -fcommon -fwrapv -fno-strict-aliasing -ffunction-sections -fdata-sections -Wl,--gc-sections -std=gnu11 frontend.c src/{driver.c,drv/*.c,s2x/*.c,emu/*.c,lib/{loopdetect,q_detect,vgm,fileio}.c} -lm -o "$out/wt-quattro"
