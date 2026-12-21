"""Small synthetic Atari ST and Commander X16 tunes."""
import struct,sys,subprocess,tempfile,wave,gzip
from pathlib import Path
from array import array

def sc68(amiga=False):
    def chunk(tag,data=b''):
        if isinstance(data,int):
            data=struct.pack('<I',data)
        if len(data)%2:data+=bytes(1)
        return b'SC'+tag.encode()+struct.pack('<I',len(data))+data
    tracks=b''
    for i,period in enumerate([240,120]):
        # BRA.S init, RTS, RTS, then write YM2149 tone A, enable it and return.
        code=bytes.fromhex('60084e714e754e714e75')
        for reg,value in [(0,period),(1,0),(7,62),(8,13)]:
            code+=bytes.fromhex('11fc00')+bytes([reg])+bytes.fromhex('880011fc00')+bytes([value])+bytes.fromhex('8802')
        if amiga:
            # Load at $10000. AUD0LC points to the 64-byte waveform after init.
            code=bytes.fromhex('60084e714e754e714e7523fc0001008000dff0a0')
            for addr,value in [(0xa4,32),(0xa6,period*2),(0xa8,36),(0x96,0x8201)]:
                code+=struct.pack('>HHI',0x33fc,value,0xdff000+addr)
            code=(code+bytes.fromhex('4e75')).ljust(128,b'\0')+bytes([48]*32+[208]*32)
            tracks+=chunk('MU')+chunk('MN',b'Paula '+bytes([49+i,0]))+chunk('FR',100)+chunk('TY',4)+chunk('AT',65536)+chunk('DA',code)
            continue
        tracks+=chunk('MU')+chunk('MN',b'WTune '+bytes([49+i,0]))+chunk('FR',100)+chunk('TY',1)+chunk('DA',code+bytes.fromhex('4e75'))
    return b'SC68 M2\0SC68'+struct.pack('<I',len(tracks)+16)+tracks+chunk('EF')

def zsm(data,pcm=b'',repeat=0):
    off=16+len(data) if pcm else 0
    return b'zm\1'+repeat.to_bytes(3,'little')+off.to_bytes(3,'little')+bytes([1,1,0,60,0,0,0])+data+pcm

def fixtures():
    yield 'Atari ST.sc68',sc68()
    yield 'Paula.sc68',sc68(True)
    yield 'Comprimido.sc68',gzip.compress(sc68(),mtime=0)
    yield 'VERA.zsm',zsm(bytes([0,157,1,4,2,255,3,31,188,128]),repeat=24)
    yield 'OPM.zsm',zsm(bytes.fromhex('4d20c7284a4001480150015801607f687f707f7800981ff80f0878bc80'))
    pcm=b'PCM'+bytes([0,0,0,0,0,0,64,0,0,128,0,0,0])+bytes([28]*32+[228]*32)
    yield 'PCM.zsm',zsm(bytes([64,6,0,13,1,64,2,0,188,128]),pcm)

def test(binary,d):
    for name,b in fixtures():
        path=d/name
        path.write_bytes(b)
        results=[]
        for index in range(1,3 if name.endswith('.sc68') else 2):
            out=d/(name+str(index)+'.wav')
            subprocess.run(binary+['--tune',str(index),'--seconds','1','--wav',str(out),str(path)],check=True,timeout=12,capture_output=True)
            with wave.open(str(out)) as w:
                audio=array('h',w.readframes(44100))
                assert len(audio)==88200 and max(audio)-min(audio)>100,name
                results.append(audio)
        if len(results)==2:assert results[0]!=results[1]
        print(name,len(results),'OK',flush=True)
    for i,b in enumerate([zsm(bytes([65,1])),zsm(bytes([129,128]),repeat=17),zsm(bytes([64,2,2,0,188,128])),zsm(bytes([64,63,0])),zsm(bytes([128]))]):
        p=d/f'bad{i}.zsm'
        p.write_bytes(b)
        r=subprocess.run(binary+['--seconds','1','--wav',str(d/f'bad{i}.wav'),str(p)],timeout=8,capture_output=True)
        assert r.returncode not in (0,101) and r.returncode>0,(i,r.returncode)
    print('Malformed ZSM rejected')

if __name__=='__main__':
    with tempfile.TemporaryDirectory() as tmp:
        test(sys.argv[1:] or ['dist/wtune'],Path(tmp))
