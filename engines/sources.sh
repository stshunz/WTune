#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-only
set -euo pipefail
root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -P)
cache=${WTUNE_SOURCES:-"$root/target/sources"}
mkdir -p "$cache"
source_tree(){
  local id=$1 dest=$2 digest url archive="$cache/$1.tgz" tmp
  read -r digest url < <(awk -v k="$id" '$1==k {print $2,$3}' "$root/engines/sources.lock")
  [[ $digest =~ ^[0-9a-f]{64}$ && $url = https://codeload.github.com/* ]]
  if [[ ! -f $archive ]];then
    if [[ ${WTUNE_OFFLINE:-0} == 1 ]];then echo "Falta $archive" >&2;return 1;fi
    tmp=$(mktemp "$cache/part.XXXXXX")
    curl -fsSL --proto '=https' --proto-redir '=https' --retry 3 "$url" -o "$tmp"
    printf '%s  %s\n' "$digest" "$tmp" | sha256sum --check -
    mv "$tmp" "$archive"
  fi
  printf '%s  %s\n' "$digest" "$archive" | sha256sum --check -
  mkdir -p "$dest"
  tar --no-same-owner --no-same-permissions -xzf "$archive" -C "$dest" --strip-components=1
}
