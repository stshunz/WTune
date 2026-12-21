"""Synthetic fixtures for the four families, without WTUNE_DECODER or WTUNE_FALLBACK."""
import os,sys,struct,zlib,subprocess,tempfile,wave,hashlib
from pathlib import Path
from array import array
import ps2tone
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

def fake():
 d=bytearray(0xc000)
 d[0x102:0x104]=bytes([0x42,0])
 d[0x300:0x31c]=bytes([0xc7,0x4a,0,0]+[1]*4+[127]*3+[0]+[31]*4+[0]*8+[15]*4)
 song=bytes([1,255,2,240,3,240,9,128,0,10,128,255,11,128,192,8,128,0x4a])+bytes([0]*160)+bytes([7])
 d[512:512+len(song)]=song
 return d

def fixtures(d):
    for f in sorted(Path(__file__).with_name('modules').iterdir()):
        if f.is_file():yield f.name,f.read_bytes()
    ftm=(d/'test.ftm').read_bytes()
    yield 'basic.dnm',b'Dn-FamiTracker Module'+ftm[18:]
    (d/'test.rom').write_bytes(fake())
    yield 'namco.ini',b'[data]\ndriver=System2x\ntype=System86\nfilename=test.rom\ngain=0.5\n[config]\nfm_songtab=0x4100\nfm_instab=0x4300\n[playlist]\n01=WTune FM\n'
    yield 'Bridge.lst',b'$name=namco\n$version=2\n$main\n#0x01 WTune FM\n$end\n'
    yield 'Hoot.xml',b'<game><name>Test</name><driver type="system86">namco</driver><romlist archive="namco"></romlist><titlelist><title code="0x01">WTune FM</title></titlelist></game>'


def make(d):
    for name,data in fixtures(d):
        (d/name).write_bytes(data)
    (d/'board.qpi').write_bytes((d/'namco.ini').read_bytes())
    # EFT 0.460 PARAMS 7 uses a 32-bit expansion field, unlike standard FTM.
    eft=bytearray((d/'test.ftm').read_bytes())
    assert eft[22:28]==b'PARAMS' and struct.unpack_from('<II',eft,38)==(6,29)
    struct.pack_into('<I',eft,18,0x460)
    struct.pack_into('<II',eft,38,7,32)
    eft[46:47]=bytes(4)
    (d/'basic.eft').write_bytes(eft)
    main=ps2tone.psf(ps2tone.filesystem())
    (d/'tone.psf2').write_bytes(main)
    (d/'lib.psf2lib').write_bytes(main)
    (d/'mini.minipsf2').write_bytes(ps2tone.psf(b'','_lib=lib.psf2lib\n'))
    rom=snes()
    (d/'tone.snsf').write_bytes(snsf(rom,b'title=SNES test\n'))
    (d/'base.snsflib').write_bytes(snsf(rom,b'title=library\n'))
    (d/'mini.minisnsf').write_bytes(snsf(rom[:2],b'_lib=base.snsflib\n'))

def main(cmd,d):
    for key in ('WTUNE_DECODER','WTUNE_FALLBACK'):os.environ.pop(key,None)
    formats={s.split()[0] for s in subprocess.check_output(cmd+['--formats'],text=True).splitlines() if s.startswith('.')} - {'.m3u','.m3u8'}
    target=set('psf2 minipsf2 snsf minisnsf ini qpi lst xml fur ftm dnm eft'.split())
    assert len(formats)==204 and {'.aac','.m4a'} <= formats and all('.'+k in formats for k in target)
    make(d)
    pcm={}
    for song in sorted(d.iterdir()):
        k=song.suffix[1:]
        if k not in target:continue
        output=d/'out.wav'
        output.unlink(missing_ok=True)
        subprocess.run(cmd+['--seconds','1','--wav',str(output),str(song)],check=True,timeout=25)
        with wave.open(str(output)) as reader:
            assert reader.getframerate()==44100 and reader.getnchannels()==2
            data=array('h',reader.readframes(44100))
            assert len(data)==88200 and max(data)-min(data)>64,k
            pcm[k]=hashlib.sha256(data.tobytes()).digest()
            print(k,len(data)//2,max(data)-min(data),flush=True)
    assert set(pcm)==target
    for a,b in [('minipsf2','psf2'),('minisnsf','snsf'),('ini','xml'),('ini','qpi'),('ini','lst')]:
        assert pcm[a]==pcm[b],(a,b)
    for name,dep in [('mini.minipsf2','lib.psf2lib'),('mini.minisnsf','base.snsflib')]:
        (d/dep).unlink()
        r=subprocess.run(cmd+['--seconds','1','--wav',str(d/'missing.wav'),str(d/name)],capture_output=True,timeout=12)
        assert r.returncode and dep.encode() in r.stdout+r.stderr
    print('12/12 OK')
if __name__=='__main__':
    with tempfile.TemporaryDirectory() as tmp:main(sys.argv[1:] or ['dist/wtune'],Path(tmp))
