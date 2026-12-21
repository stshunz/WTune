#!/bin/bash
set -euo pipefail
out=$(realpath "$1")
cd "$(dirname "$0")"
source ../sources.sh
work="$root/target/retro-src"
mkdir -p "$work"
source_tree asap-epi "$work/asap"
source_tree mdxmini-master "$work/mdx-up"
source_tree audiodecoder.wsr-Piers "$work/wsr-up"
source_tree pmd "$work/pmd-up"
cp -rT "$work/mdx-up/src" "$work/mdx"
cp -rT "$work/wsr-up/lib/in_wsr" "$work/wsr"
cp mdx_bridge.c "$work/mdx/"
cp -rT pmd "$work/pmd"
cp -rT "$work/pmd-up/pmd-core" "$work/pmd/pmd-core"
cp pmd/core.toml "$work/pmd/pmd-core/Cargo.toml"
cp ../worker.h "$root/target/worker.h"
sdk=${WTUNE_SDK:-/usr}
lib="$sdk/lib/$(gcc -dumpmachine)"
[[ -d "$lib" ]] || lib="$sdk/lib"
b="$out/../target/retro-obj"
cmake -S gme -B "$b" -DGME_BUILD_SHARED=OFF -DGME_BUILD_TESTING=OFF -DGME_BUILD_EXAMPLES=OFF -DCMAKE_BUILD_TYPE=Release -DGME_ZLIB=OFF -DUSE_GME_GYM=OFF -DUSE_GME_VGM=OFF -DCMAKE_POLICY_VERSION_MINIMUM=3.5
cmake --build "$b" -j4
rm -f "$b"/*.o
gcc -O2 -c "$work/asap/asap.c" -o "$b/asap.o"
for f in "$work"/wsr/*.c "$work"/wsr/nec/nec.c; do gcc -O2 -fcommon -fwrapv -c "$f" -o "$b/$(basename "$f").o"; done
for f in "$work"/mdx/*.c; do gcc -O2 -Dfopen=wt_fopen -fcommon -fwrapv -c "$f" -o "$b/$(basename "$f").o"; done
for f in msx/*.c; do gcc -O2 -DEXCLUDE_DRIVER_ALL -fwrapv -c "$f" -o "$b/$(basename "$f").o"; done
a=atari/src
for f in nitro/*.cpp "$a"/*.cpp "$a"/external/*.cpp "$a"/external/Musashi/*.cpp; do
  obj="$b/$(basename "$f").o"
  if [[ ! -f "$obj" || "$f" -nt "$obj" ]]; then
    g++ -std=c++17 -DNDEBUG -O2 -fwrapv -I"$a" -c "$f" -o "$obj"
  fi
done
g++ -std=c++17 -O2 -I"$work" -I"$sdk/include" -I"$sdk/include/libbinio" -L"$lib" -Wl,-rpath-link,"$lib" -Wl,--disable-new-dtags,-rpath,'$ORIGIN/lib' retro.cpp "$b"/*.o "$b/gme/libgme.a" -lxmp -lsidplayfp -ladplug -lbinio -lopenmpt -larchive -lz -o "$out/wt-retro"
cargo build --manifest-path "$work/pmd/Cargo.toml" --release --locked --offline --target-dir "$out/../target/pmd"
cp "$out/../target/pmd/release/wt-pmd" "$out/"
