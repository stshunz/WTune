#!/bin/bash
set -euo pipefail
out=$(realpath "$1")
cd "$(dirname "$0")"
sdk=${WTUNE_SDK:-/usr}
lib="$sdk/lib/$(gcc -dumpmachine)"
b="$out/retro-obj"
cmake -S gme -B "$b" -DGME_BUILD_SHARED=OFF -DGME_BUILD_TESTING=OFF -DGME_BUILD_EXAMPLES=OFF -DCMAKE_BUILD_TYPE=Release -DGME_ZLIB=OFF -DCMAKE_POLICY_VERSION_MINIMUM=3.5
cmake --build "$b" -j4
gcc -O2 -c asap/asap.c -o "$b/asap.o"
for f in wsr/*.c wsr/nec/nec.c; do gcc -O2 -fcommon -fwrapv -c "$f" -o "$b/$(basename "$f").o"; done
for f in mdx/*.c; do gcc -O2 -Dfopen=wt_fopen -fcommon -fwrapv -c "$f" -o "$b/$(basename "$f").o"; done
for f in msx/*.c; do gcc -O2 -DEXCLUDE_DRIVER_ALL -fwrapv -c "$f" -o "$b/$(basename "$f").o"; done
a=atari/src
for f in nitro/*.cpp "$a"/*.cpp "$a"/external/*.cpp "$a"/external/Musashi/*.cpp; do
  obj="$b/$(basename "$f").o"
  if [[ ! -f "$obj" || "$f" -nt "$obj" ]]; then
    g++ -std=c++17 -DNDEBUG -O2 -fwrapv -I"$a" -c "$f" -o "$obj"
  fi
done
g++ -std=c++17 -O2 -I"$sdk/include" -I"$sdk/include/libbinio" -L"$lib" -Wl,-rpath-link,"$lib" -Wl,--disable-new-dtags,-rpath,'$ORIGIN/lib' retro.cpp "$b"/*.o "$b/gme/libgme.a" -lxmp -lsidplayfp -ladplug -lbinio -l:libopenmpt.so.0 -l:libarchive.so.13 -lz -o "$out/wt-retro"
mkdir -p "$out/lib"
LD_LIBRARY_PATH="$lib:${LD_LIBRARY_PATH:-}" ldd "$out/wt-retro" > "$b/libraries"
if grep 'not found' "$b/libraries"; then exit 1; fi
while read -r name arrow path rest; do
    [[ "$arrow" == '=>' && "$path" == /* ]] || continue
    case "$name" in libc.so.*|libm.so.*|libpthread.so.*|libdl.so.*|librt.so.*) continue;; esac
    if [[ ! "$path" -ef "$out/lib/$name" ]]; then cp -L "$path" "$out/lib/$name"; fi
done < "$b/libraries"
cargo build --manifest-path pmd/Cargo.toml --release --locked --offline --target-dir "$out/../pmd"
cp "$out/../pmd/release/wt-pmd" "$out/"
