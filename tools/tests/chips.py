"""One original, synthetic test signal per chip. No commercial dumps."""
import gzip
import struct
import subprocess
import sys
import tempfile
import wave
from array import array
from pathlib import Path
from math import sin,pi

def vgm(offset,clock,cmd,channel=0):
    d=bytearray(256)
    d[:4]=b'Vgm '
    d+=cmd+b'\x61\x44\xac\x66'
    for i,val in [(8,0x172),(4,len(d)-4),(52,204),(24,44100),(offset,clock)]:
        struct.pack_into('<I',d,i,val)
    if channel:d[0xd4+(offset==0xd0)]=channel
    return bytes(d)

def block(kind,body):
    return bytes([103,102,kind])+struct.pack('<I',len(body))+body

def rom(kind,data):
    return block(kind,struct.pack('<II',len(data),0)+data)

def regs(op,lst):
    return b''.join(bytes([op,a,b]) for a,b in lst)

def wide(op,lst):
    return b''.join(struct.pack('>BHB',op,a,b) for a,b in lst)

def es(otto,step=1):
    samples=b''.join(struct.pack('>h',int(12000*sin(2*pi*i/64))) for i in range(1024))
    data=rom(0x90,samples)
    if otto:
        params=[(15,32),(1,0),(2,1024<<11),(3,0),(15,0),(11,31),(1,2048*step),
                (2,0xffff),(4,0xefff),(7,65535),(9,65535),(0,0x308)]
        for a,val in params:
            data+=regs(0xbe,[(a*4+i,b) for i,b in enumerate(val.to_bytes(4,'big'))])
    else:
        params=[(15,0),(13,31),(1,1024*step),(2,0),(3,0),(4,8),(5,0),(6,65535),
                (7,65535),(8,0xff00),(9,0xef00),(10,0),(11,0),(0,0xc08)]
        data+=b''.join(struct.pack('<BBH',0xd6,a,b) for a,b in params)
    return vgm(0xd0,16000000|(int(otto)<<31),data,2)

def tracks():
    yield 'ES5505',es(False)
    yield 'ES5506',es(True)
    yield 'SAA1099',vgm(0xc8,8000000,regs(0xbd,[(0,0x88),(8,170),(16,4),(20,1),(28,1)]))
    yield 'MSM5232',vgm(0xf4,2119040,regs(0x43,[(8,0),(10,0),(12,0x1f),(0,0xa0)]))
    yield 'Mikey',vgm(0xe4,16000000,regs(0x40,[(32,40),(33,1),(35,1),(36,110),(38,110),(37,0x1b)]))
    yield 'VSU',vgm(0xc4,5000000,wide(0xc7,[(i,10 if i<16 else 52) for i in range(32)]+[(257,0xcc),(258,0x90),(259,6),(260,0xf0),(256,0x80)]))
    prom=bytes([2]*16+[14]*16)*16
    yield 'K005289',vgm(0xec,1789772,block(0xc3,bytes(2)+prom)+regs(0x42,[(0,10),(0x2f,128),(0x40,0)]))
    raw=bytes([55]*32+[195]*32)*1024
    yield 'ES5503',vgm(0xcc,7159090,block(0xe1,bytes(4)+raw)+wide(0xd5,[(0xe1,0x3e),(0,0),(32,1),(64,100),(0xa0,0)]),2)
    yield 'BSMT2000',vgm(0xf8,24000000,rom(0x95,raw)+b''.join(struct.pack('>BBH',0xc9,a,b) for a,b in [(0,0),(0x42,0x4000),(0x4d,0x4000),(0x21,0xfffe),(0x16,2048)]))
    data=rom(0x96,raw)
    for a,b in [(0x4f,0),(0,0x0c00),(1,0x400),(4,0x100),(9,0xe000),(12,0x8000),(13,0x100),(16,0)]:
        data+=regs(0x44,[(1,a),(2,b&255),(3,b>>8)])
    yield 'ICS2115',vgm(0xfc,33868800,data)
    opl=[(0x20,1),(0x23,1),(0x40,0x10),(0x43,0),(0x60,0xf0),(0x63,0xf0),(0x80,0x77),(0x83,0x77),(0xa0,0x98),(0xb0,0x31)]
    yield 'YMF278B',vgm(0x60,33868800,wide(0xd0,opl))
    data=block(0xe0,bytes(4)+raw)
    params=[(0x400,0xf),(2,0),(4,0),(6,0xfffe),(8,0x1f),(10,0x1f),(12,0),(16,0),(22,0xe000),(0,0x1830)]
    for a,b in params:data+=wide(0xc5,[(a,b>>8),(a+1,b&255)])
    yield 'SCSP',vgm(0xb8,22579200,data)
    data=wide(0xd1,[(0x600,0),(0xb0,0),(0xa0,0x08),(0x90,0xa0),(0x30,1),(0x40,10),(0x50,31),(0x60,0),(0x70,0),(0x80,0),(0xc0,15),(0xd0,0),(0,1)])
    yield 'YMF271',vgm(0x64,16934400,data)

def render(binary,d,name,song):
    src=d/name
    src.write_bytes(song)
    dest=d/(name+'.wav')
    subprocess.run([binary,'--wav',dest,src],cwd=d,check=True,timeout=12)
    with wave.open(str(dest)) as f:
        assert f.getframerate()==44100 and f.getnchannels()==2
        return array('h',f.readframes(f.getnframes()))

if __name__=='__main__':
    binary=Path(sys.argv[1] if len(sys.argv)>1 else 'target/release/wtune').resolve()
    with tempfile.TemporaryDirectory() as tmp:
        d=Path(tmp)
        for name,song in tracks():
            pcm=render(binary,d,name+'.vgm',song)
            print(name,len(pcm)//2,min(pcm),max(pcm),len(set(pcm[10000::2])),flush=True)
            assert len(pcm)==88200 and len(set(pcm[10000::2]))>10 and min(pcm)<-100 and max(pcm)>100,name
            assert pcm==render(binary,d,name+'.vgz',gzip.compress(song,mtime=0)),name
            if name in ('ES5505','ES5506'):
                def cycles(a):
                    return sum(x<0<=y for x,y in zip(a[::2],a[2::2]))
                # 16 MHz / (16 * 32 voices * 64 samples per cycle)
                assert abs(cycles(pcm)-488.28125)<2
                assert 1.8 < max(pcm[::2])/max(pcm[1::2]) < 2.2
                fast=render(binary,d,name+'fast.vgm',es(name=='ES5506',2))
                assert abs(cycles(fast)-976.5625)<2
