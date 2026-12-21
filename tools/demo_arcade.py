"""Cuatro ejemplos originales, 16 segundos a 120 bpm, para la prueba de escucha."""
import sys,math,gzip,struct
from pathlib import Path
sys.path.insert(0,str(Path(__file__).parent/'tests'))
from arcade3 import qreg,rom,opl,wide,drum,regs

dest=Path(sys.argv[1])
dest.mkdir(exist_ok=True,parents=True)
for flags,name in enumerate(('01 QSound - Panorama','02 YMF278B - Cristal','03 YM2608 - Seis golpes','04 Trio - Recreativa'),1):
    q,f,r=[flags in (j,4) for j in (1,2,3)]
    d=bytearray(256)
    d[:4]=b'Vgm '
    def field(i,x):struct.pack_into('<I',d,i,x)
    field(8,0x171)
    field(52,204)
    field(24,16*44100)
    if q:
        field(0xb4,60000000)
        wave=bytes(round(83*math.sin(math.tau*i/128)+18*math.sin(math.tau*3*i/128))&255 for i in range(128))
        d+=rom(143,wave+bytes.fromhex('77 33 11 99 bb ff')*48)
        d+=qreg([(120,0x8000),(4,128),(5,128),(0xba,2200),(0x93,5400),(0xd9,0x854)])
        for i in range(3):
            a=0xca+4*i
            d+=qreg([(a,128),(a+1,416),(a+2,0x8000),(a+3,0x5400),(0x90+i,0x118+8*i)])
    if f:
        field(0x60,33868800)
        d+=opl(0x84,16)
    if r:field(0x48,7987200)
    for k in range(128):
        root=[45,41,48,43][k//16%4]
        if q:
            note=root+[0,0,12,7,0,12,7,12][k%8]
            pitch=round(440*2**((note-69)/12)*128*4096/24038)
            pan=round(12*math.sin(math.tau*k/32))
            d+=qreg([(1,0),(2,pitch),(3,0),(6,4300 if k%4==0 else 3000),(128,288+pan)])
            if k%8==6:d+=qreg([(0xd6+(k//8)%3,1)])
        if f:
            note=root+12+[0,7,12,15,19,15,12,7,0,12,7,15,24,19,15,7][k%16]
            freq=440*2**((note-69)/12)/(44100/128)
            octave=math.floor(math.log2(freq))
            fn=round(1024*(freq/(2**octave)-1))
            d+=wide(0xd0,[(0x220,(fn*2)&255),(0x238,((octave&15)<<4)|(fn>>7)),(0x250,11 if k%4==0 else 19),(0x268,128)])
        if r:
            mask=[1,2,4,8,16,32][k//4] if flags==3 and k<24 and k%4==0 else 0
            if flags==4 or k>=24:
                mask=[5,8,8,0,10,8,1,8,9,8,32,8,10,0,16,8][k%16]
            if mask:d+=drum(mask)
        d+=struct.pack('<BH',0x61,5512+k%2)
    d+=b'\x66'
    field(4,len(d)-4)
    (dest/(name+'.vgz')).write_bytes(gzip.compress(d,mtime=0))
