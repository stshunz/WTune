"""Generated fixtures for the Multisistema decoders. No game ROMs or external banks."""
import struct, zlib, tempfile, subprocess, wave, sys
from pathlib import Path
from array import array
from retro import nitro, songs
import gzip

def mega(packed=False,multi=False,pcm=False):
    n=2 if multi else 1
    def block(b):
        if packed:
            b=b''.join(bytes([len(part)<<5])+part for part in (b[i:i+7] for i in range(0,len(b),7)))
        return b.ljust(256,bytes(1))
    h=bytearray(b'XGM2'+bytes([16,8*packed+2*multi])+struct.pack('<HHH',int(pcm),n,n))
    h.extend(bytes([255])*(504 if multi else 248))
    if multi:
        h.extend((bytes([0,0,1,0])+bytes([255])*252)*2)
    if pcm:
        h[12:16]=bytes([0,0,1,0])
        h.extend(bytes([64,64,192,192])*64)
    fm=block((bytes([0x10,1]) if pcm else b'')+bytes([15,44,255,255,255,255]))
    return h+fm*n+b''.join(block((b'' if pcm else bytes([32,f,128]))+bytes([14,45,15,255,255,255])) for f in [254,140][:n])

def dro():
    regs=[(0x20,1),(0x23,1),(0x40,0x10),(0x43,0),(0x60,0xf0),(0x63,0xf0),
          (0x80,0x77),(0x83,0x77),(0xa0,0x98),(0xb0,0x31)]
    header=struct.pack('<8sHHII6B',b'DBRAWOPL',2,0,len(regs)+4,1000,0,0,0,0x7e,0x7f,len(regs))
    return header+bytes(r for r,v in regs)+b''.join(bytes([i,v]) for i,(r,v) in enumerate(regs))+bytes([0x7e,249])*4

def ads(codec,channels):
    data=(bytes([3,0])+b'\x33'*14)*128*channels
    return struct.pack('<4s7I4sI',b'SShd',24,codec,44100,channels,16,0,0,b'SSbd',len(data))+data

from struct import pack
def sony():
    # SEQp program 0, two notes, a tempo change and a running status.
    seq=b'pQES'+pack('>IH',1,96)+bytes.fromhex('07a120040200c00000903c70603c0000ff51061a80009040706080400000ff2f')
    h=bytearray(2080+512+512)
    h[:4]=b'pBAV'
    struct.pack_into('<IIIHHHHBB',h,4,7,0,len(h)+32,0,1,1,1,127,64)
    h[32:37]=bytes([1,127,0,0,64])
    h[2080:2088]=bytes([0,0,127,64,60,0,0,127])
    h[2102]=1
    h[2594]=4
    vb=bytes([2,4])+bytes([0x55]*14)+bytes([2,3])+bytes([0xbb]*14)
    return seq,h,vb

def fixtures(d):
    yield 'tone.dro',dro()
    yield 'tone.ss2',ads(16,1)
    seq,vh,vb=sony()
    (d/'Sony.vab').write_bytes(vh+vb)
    yield 'Sony.seq',seq
    (d/'Split.vh').write_bytes(vh)
    (d/'Split.vb').write_bytes(vb)
    yield 'Split.seq',seq

    old=bytearray(dict(songs())['sega.xgm'])
    old[259]|=4
    old.extend(old[260:])
    yield 'multi.xgm',old
    yield 'sega2.xgm',mega()
    yield 'packed.xgm2',mega(True)
    yield 'multi.xgz2',gzip.compress(mega(True,True),mtime=0)
    yield 'dac.xgm2',mega(pcm=True)
    code=bytearray()
    for reg,val in [(120,0x8001),(1,256),(4,32),(5,288),(6,16383),(128,288),(2,8192),(3,32768)]:
        for i,v in enumerate([val>>8,val&255,reg]):
            code.extend([62,v,50,i,208])
    code.append(118)
    def block(tag,data):
        return tag+struct.pack('<II',0,len(data))+data
    def qsf(data,tags):
        return b'PSFA'+struct.pack('<III',len(data),0,0)+data+b'[TAG]'+tags
    data=block(b'Z80',code)+block(b'SMP',bytes(0x10100)+bytes([100]*16+[156]*16))
    base=qsf(data,b'title=QSound test\n')
    yield 'sound.qsf',base
    yield 'sound.qsflib',base
    yield 'sound.miniqsf',qsf(b'',b'_lib=sound.qsflib\ntitle=Mini\n')
    sdat=nitro()
    pos=sdat.index(b'SBNK')
    (d/'nitro.sbnk').write_bytes(sdat[pos:])
    yield 'nitro.sseq',sdat[sdat.index(b'SSEQ'):pos]
    track=bytes.fromhex('00c05100903c7f60803c000090407f6080400000ff2f00')
    midi=b'MThd'+struct.pack('>IHHH',6,0,1,96)+b'MTrk'+struct.pack('>I',len(track))+track
    yield 'chip.mid',midi
    yield 'karaoke.kar',midi
    yield 'riff.rmi',b'RIFF'+struct.pack('<I',12+len(midi))+b'RMIDdata'+struct.pack('<I',len(midi))+midi

def run(binary,d):
    failures=[]
    for name,b in fixtures(d):
        src=d/name
        src.write_bytes(b)
        path=d/(name+'.wav')
        r=subprocess.run(binary+(['--tune','2'] if name.startswith('multi.') else [])+['--seconds','1','--wav',str(path),str(src)],capture_output=True,timeout=18)
        peak=0
        if not r.returncode and path.exists():
            with wave.open(str(path)) as w:
                samples=array('h',w.readframes(44100))
                peak=max(samples,default=0)-min(samples,default=0)
        print(name,peak,flush=True)
        if peak<64:
            print(r.stderr[-250:])
            failures.append(name)
    assert not failures,failures

if __name__=='__main__':
    with tempfile.TemporaryDirectory() as tmp:
        run(sys.argv[1:] or ['dist/wtune'],Path(tmp))
