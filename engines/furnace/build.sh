#!/usr/bin/env bash
set -eu
out=$(realpath "$1")
cd "$(dirname "$0")"
source ../sources.sh
base="$root/target/furnace-open"
src=$base/src
build=$base/build
if ! (cd "$root/engines" && sha256sum --status -c "$base/revision" 2>/dev/null); then
    rm -rf "$base"
    source_tree furnace "$src"
    for dep in adpcm fmt YM2414-LLE;do source_tree "$dep" "$src/extern/$dep";done
    patch --batch -d "$src" -p1 < portable.patch
    (cd "$root/engines" && sha256sum sources.lock furnace/{build.sh,portable.patch}) > "$base/revision"
fi
cp ../worker.h main.cpp "$src/src/"
sed -i "/furnace.appdata.xml/d" "$src/CMakeLists.txt"
# El cargador debe encontrar también las dependencias de libsndfile.
link_flags="-Wl,--disable-new-dtags"
if [[ -n ${WTUNE_SDK:-} ]]; then
    link_flags+=" -Wl,-rpath-link,$WTUNE_SDK/lib/$(gcc -dumpmachine)"
fi
cmake -DCMAKE_BUILD_WITH_INSTALL_RPATH=ON -DCMAKE_INSTALL_RPATH='$ORIGIN/lib' \
  -DCMAKE_EXE_LINKER_FLAGS="$link_flags" -S "$src" -B "$build" -DCMAKE_BUILD_TYPE=Release -DCMAKE_CXX_FLAGS_RELEASE="-O1 -DNDEBUG" -DCMAKE_C_FLAGS_RELEASE="-O1 -DNDEBUG" -DBUILD_GUI=OFF -DWITH_LOCALE=OFF -DUSE_RTMIDI=OFF -DUSE_SDL2=OFF -DUSE_SNDFILE=ON -DSYSTEM_LIBSNDFILE=ON -DUSE_BACKWARD=OFF -DUSE_MOMO=OFF -DWITH_OGG=OFF -DWITH_MPEG=OFF -DWITH_JACK=OFF -DWITH_PORTAUDIO=OFF -DWITH_JSON=OFF -DSYSTEM_ZLIB=ON -DWITH_INSTRUMENTS=OFF -DWITH_WAVETABLES=OFF
cmake --build "$build" --parallel "${WTUNE_JOBS:-4}" --target furnace
install -m 755 "$build/furnace" "$out/wt-furnace"
