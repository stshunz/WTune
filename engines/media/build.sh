#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-only
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd -P)
cache=${WTUNE_SOURCES:-"$root/target/sources"}
src="$root/target/media-7.1.3"
out=$(realpath -m "$1")
mkdir -p "$out" "$cache" "$src"
archive="$cache/ffmpeg-7.1.3.tar.xz"
digest=f0bf043299db9e3caacb435a712fc541fbb07df613c4b893e8b77e67baf3adbe
if [[ ! -f $archive ]];then
    [[ ${WTUNE_OFFLINE:-0} != 1 ]] || { echo "Falta $archive" >&2;exit 1; }
    temp=$(mktemp "$cache/ff.XXXXXX")
    trap 'rm -f "$temp"' EXIT
    curl -fsSL --proto '=https' --proto-redir '=https' --retry 3 https://ffmpeg.org/releases/ffmpeg-7.1.3.tar.xz -o "$temp"
    echo "$digest  $temp" | sha256sum -c -
    mv "$temp" "$archive"
fi
echo "$digest  $archive" | sha256sum -c -
tar --no-same-owner --no-same-permissions -xJf "$archive" -C "$src" --strip-components=1
cd "$src"
bash "$root/engines/media/configure.sh"
make -j"${WTUNE_JOBS:-4}"
cc -std=c17 -O2 -Wall -Wextra -I. "$root/engines/media/main.c" libavformat/libavformat.a libavcodec/libavcodec.a libswresample/libswresample.a libavutil/libavutil.a -lm -pthread -s -o "$out/wt-media"
