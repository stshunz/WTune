"""Regression test for OPN clock dividers in a compressed VGM."""
from pathlib import Path
import array, gzip, struct, subprocess, tempfile, wave

def test_divider(d):
    samples=[]
    for reg in (0x2d,0x2f):
        v=bytearray(0x100)
        v[:4]=b'Vgm '
        for off,n in [(8,0x161),(0x18,44100),(0x34,0xcc),(0x44,1250000)]:
            struct.pack_into('<I',v,off,n)
        for r,val in [(reg,1),(0,100),(1,0),(7,62),(8,15)]:
            v.extend([0x55,r,val])
        v.extend([0x61,0x44,0xac,0x66])
        struct.pack_into('<I',v,4,len(v)-4)
        src=d/'divisor.vgz'
        src.write_bytes(gzip.compress(v))
        out=d/'tone.wav'
        out.unlink(missing_ok=True)
        subprocess.run(['dist/wtune','--seconds','1','--wav',out,src],check=True,timeout=10)
        with wave.open(str(out)) as w:
            a=array.array('h',w.readframes(44100))[::2]
        assert len(a)>=44000 and max(a)-min(a)>100
        mid=(max(a)+min(a))/2
        samples.append(sum(x<mid<=y for x,y in zip(a,a[1:])))
    print('YM2203', samples)
    assert samples[1]>samples[0]*2
if __name__=='__main__':
    with tempfile.TemporaryDirectory() as d:test_divider(Path(d))
