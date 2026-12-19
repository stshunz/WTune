#!/usr/bin/env bash
set -euo pipefail
out="$(realpath -m "$1")"
cd "$(dirname "$0")"
build="$(pwd)/../target/native"
mkdir -p "$build" "$out"
cmake -S libvgm -B "$build" -DCMAKE_POLICY_VERSION_MINIMUM=3.5 -DBUILD_LIBAUDIO=OFF -DBUILD_PLAYER=OFF -DBUILD_VGM2WAV=OFF -DUSE_SANITIZERS=OFF -DCMAKE_BUILD_TYPE=Release
cmake --build "$build" --parallel "${WTUNE_JOBS:-4}"
cc -O2 -fno-strict-aliasing -fwrapv -DHAS_PSXCPU=1 -Iao -ffunction-sections -fdata-sections -Wl,--gc-sections ps2.c ao/eng_psf/{eng_psf2,psx,psx_hw,peops/spu,peops2/{spu2,dma2,registers2}}.c -lm -lz -o "$out/wt-ps2"
c++ -static-libstdc++ -static-libgcc -O2 -std=c++14 -Ilibvgm arcade.cpp "$build"/bin/libvgm-{player,emu,utils}.a -lz -lm -pthread -o "$out/wt-arcade"
bash retro/build.sh "$out"
bash midi/build.sh "$out"
bash snsf/build.sh "$out"
bash sc68/build.sh "$out"
