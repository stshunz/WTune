#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
bin="$PWD/dist/wtune"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
unset WTUNE_DECODER
export WTUNE_HOME="$tmp"
python3 tools/demo.py "$tmp/Con espacios"
song="$tmp/Con espacios/Bit Garden.vgm"
gzip -c "$song" > "$tmp/prueba.vgz"
"$bin" --seconds 2 --wav "$tmp/a.wav" "$song"
WTUNE_DECODER="$bin" "$bin" --seconds 2 --wav "$tmp/b.wav" "$tmp/prueba.vgz"
cmp "$tmp/a.wav" "$tmp/b.wav"
if WTUNE_DECODER=./invalido "$bin" --wav "$tmp/c.wav" "$song";then exit 1;fi
python3 - "$bin" "$song" <<'PY'
import os,subprocess,sys,struct
bin,song=sys.argv[1:]
p=subprocess.Popen([bin,'--wtune-pcm-v1',song],stdin=subprocess.PIPE,stdout=subprocess.PIPE)
r=p.stdout.read
def int32():return int.from_bytes(r(4),'little')
def meta():
    tags=[r(int32()) for _ in range(5)]
    assert tags[1]==b'Bit Garden'
    assert len(r(17))==17
def ask(op):
    p.stdin.write(op)
    p.stdin.flush()
def pcm():
    ask(b'P'+struct.pack('<I',44100))
    assert int32()==44100
    data=r(44100*4)
    assert len(data)==176400 and any(data)
    return data
assert r(4)==b'WTP1' and int32()==1 and int32()==0
meta()
a=pcm()
ask(b'R')
assert r(1)==b'K' and a==pcm()
ask(b'S'+bytes(4))
meta()
assert a==pcm()
p.stdin.close()
assert p.wait(timeout=5)==0
PY
