"""Generated fixtures for the Beta 5 decoders. No game ROMs or external banks."""
import struct, zlib, tempfile, subprocess, wave, sys
from pathlib import Path
from array import array
from retro import nitro, songs
import gzip

def snes():
    # A short LoROM program sends a looping BRR waveform to the SPC700 via IPL.
    writes=[(92,0),(45,0),(61,0),(77,0),(2,0),(4,0),(5,0),(93,2),(0,127),(1,127),(3,16),(7,127),(12,127),(28,127),(108,32),(76,1)]
    spc=b''.join(bytes([143,k,242,143,v,243]) for k,v in writes)+bytes([47,254])
    spc=struct.pack('<HH',0x280,0x280)+spc
    spc=spc.ljust(128,b'\0')+bytes([195]+[119]*4+[153]*4)
    code=bytearray([0x78,0xd8])
    def put(port,value):
        code.extend([0xa9,value,0x8d,0x40+port,0x21])
    def wait(value):
        code.extend([0xad,0x40,0x21,0xc9,value,0xd0,0xf9])
    wait(0xaa)
    put(2,0);put(3,2);put(1,1);put(0,0xcc);wait(0xcc)
    for i,b in enumerate(spc):
        put(1,b);put(0,i);wait(i)
    put(2,4);put(3,2);put(1,0);put(0,len(spc)+1)
    code.extend([0x80,0xfe])
    rom=bytearray(32768)
    rom[:len(code)]=code
    rom[0x7fc0:0x7fd5]=b'WTUNE AUDIO TEST'.ljust(21,b' ')
    rom[0x7fd5:0x7fdc]=bytes([32,0,5,0,1,0,0])
    struct.pack_into('<HH',rom,0x7fdc,0x1234,0xedcb)
    struct.pack_into('<H',rom,0x7ffc,0x8000)
    return bytes(rom)

def snsf(rom,tag,addr=0):
    z=zlib.compress(struct.pack('<II',addr,len(rom))+rom)
    return b'PSF\x23'+struct.pack('<III',0,len(z),zlib.crc32(z))+z+b'[TAG]length=0:02\nfade=0.1\n'+tag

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

def fixtures(d):
    old=bytearray(dict(songs())['sega.xgm'])
    old[259]|=4
    old.extend(old[260:])
    yield 'multi.xgm',old
    yield 'sega2.xgm',mega()
    yield 'packed.xgm2',mega(True)
    yield 'multi.xgz2',gzip.compress(mega(True,True),mtime=0)
    yield 'dac.xgm2',mega(pcm=True)
    rom=snes()
    (d/'snes.snsflib').write_bytes(snsf(rom,b'title=base\n'))
    yield 'tone.snsf',snsf(rom,b'title=Test SNES\n')
    yield 'patch.minisnsf',snsf(rom[:2],b'_lib=snes.snsflib\ntitle=Mini SNES\n')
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
