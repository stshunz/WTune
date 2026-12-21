"""Verifica que los dos motores conservan su voz y se suman sin desfase."""
import gzip
import struct
import tempfile
from pathlib import Path
from beta10 import signals, render

binary = Path('dist/wtune').resolve()
with tempfile.TemporaryDirectory() as tmp:
    d = Path(tmp)
    songs = dict(signals(d))
    a, b = songs['SAA1099'], songs['SN76489']
    assert a[-4:] == b[-4:] == bytes.fromhex('61 44 ac 66')
    pair = bytearray(a[:-4]+b[256:])
    pair[12:16] = b[12:16]
    struct.pack_into('<I',pair,4,len(pair)-4)
    x,y,z,t = [render(binary,d,n,s) for n,s in [
        ('a.vgm',a),('b.vgm',b),('ab.vgm',pair),('ab.vgz',gzip.compress(pair))]]
    assert z == t and len(x)==len(y)==len(z)==88200 and any(x) and any(y)
    error = max(abs(i+j-k) for i,j,k in zip(x,y,z))
    assert error <= 3, error
    print('SAA1099 + SN76489, error máximo PCM',error)
