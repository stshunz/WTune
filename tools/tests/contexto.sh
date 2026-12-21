#!/usr/bin/env bash
# Interacción en SDL3 simulada. La selección y la reproducción deben ser independientes.
set -euo pipefail
cd "$(dirname "$0")/../.."
d="$(mktemp -d)"
trap 'rm -rf "$d"' EXIT
mkdir -p "$d/lib" "$d/music/Album"
cp target/release/wtune "$d/"
cp -r skins "$d/"
cc -O2 -shared -fPIC tools/sdl3-stub/sdl3_stub.c -o "$d/lib/libSDL3.so.0"
cd "$d"
python3 - <<'PY'
import wave,struct,math
for i in range(1,10):
    with wave.open('music/Album/Track%d.wav'%i,'wb') as w:
        w.setparams((1,2,44100,0,'NONE',''))
        w.writeframes(b''.join(struct.pack('<h',int(15000*math.sin(2*math.pi*i*110*n/44100))) for n in range(88200)))
PY
export WTUNE_STUB_WINDOW=1100x660 WTUNE_STUB_QUIT_AFTER=140
run(){
    printf 'language = es\nskin = %s\nnormalize = no\n' "$1" >wtune.cfg
    WTUNE_STUB_PAD="$2" WTUNE_STUB_MOUSE="$3" ./wtune "${@:4}" >log 2>&1
}
trap 'cat log >&2' ERR
for skin in "WTune Hi-Fi" "Classic HD" Classic.wsz Winamp-Modern.wal "WTune Pulse" Original; do
    case "$skin" in
      *.wsz|*.wal) [[ -f "skins/$skin" ]] || continue;;
    esac
    case "$skin" in
        "WTune Hi-Fi") y=232 ;;
        Original) y=368 ;;
        "WTune Pulse") y=214 ;;
        *) y=172 ;;
    esac
    run "$skin" "50:1" "20:r:800:$y" music/Album
    grep -q 'Opciones de pista: .*Track2.wav' log
    [[ $(grep -c 'empieza .* de 9:' log) == 1 ]]
    echo "$skin · selección con clic derecho y cancelación"
done
run "WTune Hi-Fi" '20:12,40:1,50:12,60:12,70:12,80:12,95:0' '' music/Album
test -s output/Track2.flac
run "WTune Hi-Fi" '' '20:r:800:282,50:d:140:206' music/Album
test -s output/Track3.mp3
run "WTune Hi-Fi" '20:7,40-70:7,90:6,110:1' '' music/Album
[[ $(grep -c 'Pantalla completa:' log) == 2 ]]
grep -q 'fullscreen = no' wtune.cfg
! grep -q 'Opciones de pista' log
run "WTune Hi-Fi" '20:0,40:0,60:1,70:12,80:12,90:12,100:0' ''
test -s output/Track1.ogg
echo 'B, clic derecho, L3 y formatos de salida correctos'
mkdir "Otra carpeta"
HOME="$PWD/Otra carpeta" run "WTune Hi-Fi" '20:1,35:0,55:2,65:12,75:12,85:12,95:0' '' music/Album
test -s "Otra carpeta/Track1.mp3"
grep -Fq "output_dir = $PWD/Otra carpeta" wtune.cfg
test -s music/Album/Track1.wav
echo 'Destino personalizado y original conservado'
# La eliminación solo se prueba con una copia temporal generada aquí.
cp music/Album/Track1.wav temporary.wav
WTUNE_STUB_QUIT_AFTER=340 run "WTune Hi-Fi" '20:1,35:12,44:0,55:12,65:12,75:12,85:0,295:12,320:0' '' temporary.wav
test -s output/temporary.flac
test ! -e temporary.wav
echo 'Confirmación individual tras exportar'
