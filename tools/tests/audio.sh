#!/usr/bin/env bash
# Comprobación de los tres códecs con la misma VGM de referencia.
set -euo pipefail
cd "$(dirname "$0")/../.."
bin="$(realpath "${1:-target/release/wtune}")"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
python3 tools/demo.py "$tmp/demo"
cd "$tmp"
source_track=demo/Afterglow.vgm
"$bin" --wav ref.wav --seconds 3 "$source_track"
for ext in mp3 ogg flac; do
    "$bin" --"$ext" "out.$ext" --seconds 3 "$source_track"
    "$bin" --info "out.$ext" | grep Afterglow
    if "$bin" --"$ext" "out.$ext" --seconds 1 "$source_track" 2>/dev/null; then exit 1; fi
    "$bin" --wav "$ext.wav" "out.$ext"
done
python3 - <<'PY'
from array import array
import wave
def samples(name):
    with wave.open(name+'.wav') as f:
        assert (f.getframerate(),f.getnchannels(),f.getnframes())==(44100,2,132300)
        return array('h',f.readframes(132300))
ref=samples('ref')
assert ref==samples('flac')
for fmt in ['mp3','ogg']:
    data=samples(fmt)
    assert sum((a-b)**2 for a,b in zip(ref,data))<0.03*sum(a*a for a in ref)
print('Audio OK')
PY
