#!/usr/bin/env bash
# Ejecutar después de cargo build --release
set -euo pipefail
cd "$(dirname "$0")/../.."
d="$(mktemp -d)"
trap 'rm -rf "$d"' EXIT
mkdir -p "$d/lib" "$d/music/Album"
cp target/release/wtune "$d/"
cp -r skins "$d/"
cc -O2 -shared -fPIC tools/sdl3-stub/sdl3_stub.c -o "$d/lib/libSDL3.so.0"
python3 tools/tests/generar_musica.py "$d/samples" >/dev/null
cd "$d"
for i in {01..32}; do cp "samples/02 bajada.vgm" "music/Album/$i.vgm"; done
export WTUNE_STUB_WINDOW=1100x660 WTUNE_STUB_QUIT_AFTER=140
check() {
    printf 'language = es\nskin = %s\nnormalize = no\n' "$1" >wtune.cfg
    WTUNE_STUB_MOUSE="$2" ./wtune ${4-music/Album} >log 2>&1
    grep -Fq "Skin: $1" log
    grep -Fq "empieza $3 de 32:" log || { cat log; exit 1; }
    echo "$1 → $3"
}
for skin in "WTune Hi-Fi" "Classic HD" Classic.wsz Winamp-Modern.wal "WTune Pulse" Original; do
    if [[ "$skin" == *.wsz || "$skin" == *.wal ]]; then [[ -f "skins/$skin" ]] || continue; fi
    case "$skin" in
        "WTune Hi-Fi") y=186 ;;
        Original) y=340 ;;
        "WTune Pulse") y=158 ;;
        *) y=130 ;;
    esac
    check "$skin" "20:w:0:-4,45:d:800:$y" 5
done
check "WTune Hi-Fi" '20:d:1046:176,42:m:1046:478,60:u:1046:478,85:d:800:423' 32
check 'Classic HD' '20:d:1066:128,30:m:1050:565,45:u:1050:565,70:d:770:450' 31
check "WTune Hi-Fi" '20:d:100:165,35:d:100:165,50:d:100:165,70:d:745:41,93:d:100:210' 2 ''
check "WTune Hi-Fi" '20:d:100:165,35:d:100:165,50:d:100:165,70:r:150:150,93:d:100:210' 2 ''
check "WTune Hi-Fi" '20:d:100:165,35:d:100:165,55:d:652:158,72:m:652:602,83:u:652:602,100:d:100:555' 32 ''
