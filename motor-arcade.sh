#!/usr/bin/env bash
# Construcción local opcional. Nunca incluir el resultado en el ZIP de fuentes.
set -euo pipefail
base="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
if [[ $# -eq 1 ]];then
    src="$(realpath "$1")"
elif [[ $# -eq 0 ]];then
    rev=d21ebe41f7ee5f085b312d036556ff0b735ac9f1
    curl -fLsS --retry 2 "https://codeload.github.com/ValleyBell/libvgm/zip/$rev" -o "$tmp/src.zip"
    unzip -q "$tmp/src.zip" -d "$tmp"
    src="$tmp/libvgm-$rev"
else
    echo 'Uso: bash motor-arcade.sh [directorio-de-libvgm]' >&2;exit 2
fi
echo 'Verificando libvgm para el motor local…'
python3 "$base/tools/arcade/preparar.py" "$src" "$tmp/src"
cd "$tmp/src"
echo 'Compilando motor de recreativas…'
find emu player utils -type f \( -name '*.c' -o -name '*.cpp' \) ! -name '*_Win.c' ! -name 'adlibemu_opl_inc.c' ! -name 'scsplfo.c' -print0 |
 xargs -0 -P "${WTUNE_JOBS:-4}" -n1 bash -c '
 set -e
 case "$1" in
  *.cpp) cc=(c++ -std=c++14);;
  *) cc=(cc -std=gnu11);;
 esac
 "${cc[@]}" -O2 -DHAVE_STDINT_H -DVGM_LITTLE_ENDIAN -fwrapv -fno-strict-aliasing -I. -c "$1" -o "$1.o"
 ' build
c++ -static-libstdc++ -static-libgcc -O2 -DHAVE_STDINT_H -DVGM_LITTLE_ENDIAN -std=c++14 -I. "$base/tools/arcade/arcade.cpp" $(find emu player utils -name '*.o') -lz -lm -pthread -o "$tmp/wt-arcade"
mkdir -p "$base/dist"
install -m755 "$tmp/wt-arcade" "$base/dist/.wt-arcade-$$"
mv -f "$base/dist/.wt-arcade-$$" "$base/dist/wt-arcade"
echo 'Motor local listo en dist/wt-arcade. No redistribuir este binario.'
