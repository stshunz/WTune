#!/usr/bin/env bash
set -euo pipefail
out=$(realpath "$1")
cd "$(dirname "$0")"
source ../sources.sh
work="$root/target/iop"
src="$work/src"
d="$src/tools/PsfPlayer/Source"
if ! (cd "$root/engines" && sha256sum --status -c "$work/revision" 2>/dev/null); then
  rm -rf "$work"
  source_tree Play- "$src"
  source_tree Play--CodeGen "$src/deps/CodeGen"
  source_tree Play--Framework "$src/deps/Framework"
  source_tree Play-Dependencies "$src/deps/Dependencies"
  source_tree libchdr "$src/deps/libchdr"
  source_tree xxHash "$src/deps/Dependencies/xxHash"
  source_tree zstd "$src/deps/Dependencies/zstd"
  sed -i 's/set(PSF_RAR_SUPPORT ON)/set(PSF_RAR_SUPPORT OFF)/' "$d/CMakeLists.txt"
  sed -i 's/loadedModule->version = iopMod->moduleVersion;/loadedModule->version = iopMod ? iopMod->moduleVersion : 0;/' "$src/Source/iop/IopBios.cpp"
  cat target.cmake >> "$d/CMakeLists.txt"
  (cd "$root/engines" && sha256sum sources.lock ps2/{target.cmake,build.sh}) > "$work/revision"
fi
cp main.cpp "$d/wt-main.cpp"
cp disk.h ../worker.h "$d/"
cmake -S "$d" -B "$work/build" -DENABLE_AMAZON_S3=OFF -DCMAKE_BUILD_TYPE=Release -DCMAKE_CXX_FLAGS_RELEASE="-O1 -DNDEBUG"
cmake --build "$work/build" --target wt-ps2 -j"${WTUNE_JOBS:-4}"
install -m755 "$work/build/wt-ps2" "$out/"
