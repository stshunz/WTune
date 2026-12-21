"""Small synthetic programs. No BIOS or game recordings required."""
import gzip
import struct
import subprocess
import sys
import tempfile
import wave
from pathlib import Path
from array import array
from generar_musica import gbs


def store(address, value):
    return bytes([0xa9, value, 0x8d]) + struct.pack('<H', address)


def expansion(mask, registers):
    code = b''.join(store(a,v) for a,v in registers) + b'\x60'
    h = bytearray(128)
    h[:8] = b'NESM\x1a\x01\x01\x01'
    struct.pack_into('<HHH',h,8,0x8000,0x8000,0x8000+len(code)-1)
    struct.pack_into('<H',h,110,16639)
    h[123] = mask
    return h+code


def nitro():
    def block(tag,data,head=16,count=1):
        return struct.pack('<4sIIHH',tag,0x100feff,16+len(data),head,count)+data
    def chunk(tag,data):
        return struct.pack('<4sI',tag,len(data)+8)+data
    seq=block(b'SSEQ',chunk(b'DATA',struct.pack('<I',28)+bytes([69,127,96,255])))
    bank=block(b'SBNK',chunk(b'DATA',bytes(32)+struct.pack('<IIBBBB',1,2+64*256,3,0,0,0)+bytes([69,127,127,127,127,64])))
    info=chunk(b'INFO',struct.pack('<8I4I',40,0,48,0,0,0,0,0,1,56,1,68)+bytes(12)+struct.pack('<HH4H',1,0,65535,65535,65535,65535))
    start=64+len(info)+44+12
    fat=chunk(b'FAT ',struct.pack('<9I',2,start,len(seq),0,0,start+len(seq),len(bank),0,0))
    files=chunk(b'FILE',struct.pack('<I',2)+seq+bank)
    hdr=struct.pack('<8I',0,0,64,len(info),64+len(info),44,start-12,len(files))
    return block(b'SDAT',hdr+bytes(16)+info+fat+files,64,3)


def ncsf(data):
    import zlib
    body=zlib.compress(data) if data else b''
    return b'PSF\x25'+struct.pack('<IIII',4,len(body),zlib.crc32(body),0)+body+b'[TAG]title=Nitro\n'+(b'' if body else b'_lib=bank.ncsflib\n')


def rsn():
    import zlib
    spc=bytearray(0x10200)
    magic=b'SNES-SPC700 Sound File Data v0.30'+bytes([26,26,26,30])
    spc[:len(magic)]=magic
    spc[0x26]=2
    spc[0x2b]=239
    spc[0x400:0x404]=bytes([0,4,0,4])
    spc[0x500:0x509]=bytes([195]+[119]*4+[153]*4)
    code=b''.join(bytes([143,key,242,143,val,243]) for key,val in
                  [(93,3),(0,127),(3,16),(7,127),(12,127),(28,127),(108,32),(76,1)])+bytes([47,254])
    spc[0x300:0x300+len(code)]=code
    spc[0x1016c]=96
    def record(kind,flags,payload):
        b=struct.pack('<BHH',kind,flags,len(payload)+7)+payload
        return struct.pack('<H',zlib.crc32(b)&65535)+b
    data=b'Rar!\x1a\x07\0'+record(0x73,0,bytes(6))
    for name in (b'a.spc',b'b.spc'):
        fields=struct.pack('<IIBIIBBHI',len(spc),len(spc),3,zlib.crc32(spc),0,20,48,len(name),0o100644)
        data+=record(0x74,0x8000,fields+name)+spc
    return data+record(0x7b,0,b'')


def songs():
    melody=bytes([0xfd,0,0xfb,12,0xb0,127,0xf1,0])
    voice=bytes([0,7,15]+[1]*4+[22]*4+[31]*4+[0]*8+[15]*4)
    header=struct.pack('>10H',20+len(melody),20,*([20+len(melody)-2]*8))
    yield 'sharp.mdx',b'WTune\r\n\x1a\0'+header+melody+voice
    yield 'snes.rsn',rsn()
    ws=bytearray(65536)
    ws[-32:-28]=b'WSRF'
    ws[-16:-11]=bytes([0xea,0,0,0,0xf0])
    code=bytes([0x31,0xc0,0x8e,0xd8])+b''.join(bytes([0xc6,6,i,0,255]) for i in range(8))
    code+=b''.join(bytes([0xb0,val,0xe6,port]) for port,val in [(0x8f,0),(0x80,38),(0x81,7),(0x88,255),(0x90,1)])
    code+=bytes([0xeb,0xfe])
    ws[:len(code)]=code
    yield 'wave.wsr',ws
    pmd=bytearray(27)
    pmd[1]=26
    pmd[13]=27
    yield 'pc98.m', pmd+bytes([0x80,0x41,96,0x80])
    yield 'nitro.sdat' ,nitro()
    yield 'nitro.ncsf',ncsf(nitro())
    yield 'nitro.minincsf',ncsf(None)
    vrc = [(0x9010,r) if i==0 else (0x9030,v)
           for r,v in [(0x30,0x10),(0x10,0x90),(0x20,0x19)] for i in (0,1)]
    yield 'vrc7.nsf', expansion(2,vrc)
    fds = [(0x4023,0x83),(0x4089,128)]+[(0x4040+i,i) for i in range(64)]
    yield 'fds.nsf', expansion(4,fds+[(0x4089,0),(0x4080,0xa0),(0x4082,100),(0x4083,1)])
    n163 = [(0xf800,128)]+[(0x4800,i*17) for i in range(16)]
    n163 += [(0xf800,248)]+[(0x4800,v) for v in [0,0,50,0,224,0,0,15]]
    yield 'n163.nsf', expansion(16,n163)
    h = bytearray(124)
    struct.pack_into('>4sHHHHHHH',h,0,b'RSID',2,124,0,0x1000,0,1,1)
    notes = [(0xd418,15),(0xd400,0x45),(0xd401,0x1d),(0xd405,0x09),(0xd406,0xf0),(0xd404,0x21)]
    yield 'c64.sid', h+b'\x00\x10'+b''.join(store(a,v) for a,v in notes)+b'\x60'
    yield 'pokey.sap',b'SAP\r\nTYPE R\r\n\r\n'+bytes([71,175]+[0]*7)*50
    h = bytearray(160)
    h[:5] = b'SGC\x1a\x01'
    struct.pack_into('<HHHH',h,8,0x8000,0x8000,0x800c,0x73ff)
    h[37]=1
    h[40]=2
    yield 'coleco.sgc',h+bytes([0x3e,0x8e,0xd3,0xff,0x3e,15,0xd3,255,0x3e,144,0xd3,255,201])
    gb = gbs()
    h = bytearray(32)
    h[:8]=b'GBRF\x03\x00\x01\x01'
    h[8:12]=gb[8:12]
    yield 'gameboy.gbr',h+bytes(1024)+gb[112:]
    h=bytearray(260)
    h[:4]=b'XGM '
    h[258]=1
    data=bytes([0x12,0x8e,15,144])+bytes(60)+b'\x7f'
    song=h+struct.pack('<I',len(data))+data
    yield 'sega.xgm',song
    yield 'sega.xgz',gzip.compress(song)


def run(binary, folder):
    (folder/'coleco.rom').write_bytes(bytes(8192))
    (folder/'bank.ncsflib').write_bytes(ncsf(nitro()))
    failures=[]
    for name, song in songs():
        src=folder/name
        src.write_bytes(song)
        dst=folder/(name+'.wav')
        r=subprocess.run(binary+['--seconds','1','--wav',str(dst),str(src)],capture_output=True,timeout=20)
        peak=0
        if r.returncode==0 and dst.exists():
            with wave.open(str(dst)) as wav:
                samples=array('h',wav.readframes(44100))
                peak=max(samples,default=0)-min(samples,default=0)
        print(name,peak)
        if peak<64:
            print((r.stderr+r.stdout)[-250:])
            failures.append(name)
    assert not failures,failures


if __name__=='__main__':
    with tempfile.TemporaryDirectory() as tmp:
        run(sys.argv[1:] or ['dist/wtune'],Path(tmp))
