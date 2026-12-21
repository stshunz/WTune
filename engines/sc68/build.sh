#!/usr/bin/env bash
set -eu
out=$(realpath "$1")
cd "$(dirname "$0")"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
base=$PWD
cd "$tmp"
flags=(-O2 -std=gnu11 -fwrapv -fno-strict-aliasing -DHAVE_CONFIG_H -I"$base/file68" -I"$base/file68/sc68" -I"$base/unice68" -I"$base/libsc68" -I"$base/libsc68/sc68" -I"$base/libsc68/src" -I"$base/libsc68/emu68")
cc -I"$base/unice68" "${flags[@]}" -c "$base"/unice68/*.c
cc -I"$base/file68" "${flags[@]}" -DFILE68_Z -DHAVE_ZLIB_H -DHAVE_UNICE68_H -DHAVE_UNICE68_VERSION -c "$base"/file68/src/*.c
cc -I"$base/libsc68" "${flags[@]}" -c "$base"/libsc68/{src/*.c,emu68/{emu68,error68,getea68,inst68,ioplug68,mem68,line?_68,table68}.c,io68/{io68,mfp_io,mfpemul,mw_io,mwemul,paula_io,paulaemul,shifter_io,ym_envel,ym_blep,ym_dump,ym_io,ym_puls,ymemul}.c}
cc -I"$base/libsc68" "${flags[@]}" "$base/main.c" *.o -lz -lm -o "$out/wt-sc68"
