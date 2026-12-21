#!/usr/bin/env bash
# ./appimage/build.sh dist ../runtime-x86_64
# Runtime estático de https://github.com/AppImage/type2-runtime/releases/download/continuous/runtime-x86_64
set -euo pipefail
src="$(cd "$(dirname "$0")" && pwd)"
pkg="$(realpath "${1:?Indica el directorio de distribución con SDL3}")"
runtime="$(realpath "${2:?Indica el runtime Type 2 x86_64}")"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
app="$tmp/WTune.AppDir"
mkdir -p "$app/usr/bin" "$app/usr/share/wtune"
cp -R "$pkg"/{lib,wtune,wt-chips,wt-retro,wt-pmd,wt-midi,wt-sc68,wt-furnace,wt-ps2,wt-snsf,wt-quattro} "$app/usr/bin/"
cp -R "$pkg"/{skins,demo,LICENSE,wtune.cfg,DejaVu.txt,LICENSES,NOTICE.md,docs} "$app/usr/share/wtune/"
python3 "$src/../tools/demo_arcade.py" "$app/usr/share/wtune/Pruebas-Arcade"
cp "$src"/{AppRun,wtune.desktop,wtune.svg} "$app/"
chmod 755 "$app/AppRun" "$app/usr/bin/wtune"
inkscape "$app/wtune.svg" -w 256 -h 256 --export-filename="$app/wtune.png"
ln -s wtune.png "$app/.DirIcon"
mksquashfs "$app" "$tmp/fs" -all-root -noappend -comp zstd -b 131072 -no-progress -processors 2
cat "$runtime" "$tmp/fs" > "$tmp/WTune.AppImage"
install -m 755 "$tmp/WTune.AppImage" WTune-202-Pruebas-x86_64.AppImage
