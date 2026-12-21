"""Señales propias. Verifica los tres chips sin motores ni ROM de terceros."""
import gzip, math, os, struct, sys, tempfile
from pathlib import Path
from chips import regs, wide, rom, render, vgm

def drum(mask,pan=192):
    return regs(0x56,[(0x11,63)]+[(24+i,pan|27) for i in range(6)]+[(16,mask)])

def opl(kind,bits=8):
    data=bytearray(256)
    data[:12]=bytes([({8:0,12:64,16:128}[bits]),1,0,0,0,255,192,0,240,0,15,0])
    wave=[int(20000*math.sin(math.tau*i/64))&65535 for i in range(64)]
    for a,b in zip(wave[::2],wave[1::2]):
        if bits==8:data+=bytes([a>>8,b>>8])
        if bits==12:data+=bytes([a>>8,((a>>4)&15)|(b&240),b>>8])
        if bits==16:data+=struct.pack('>HH',a,b)
    return rom(kind,data)+wide(0xd0,[(0x105,3),(0x208,0),(0x220,0),(0x238,0x10),(0x250,17),(0x268,128)])

def qs(i):
    data=bytes.fromhex('77 77 33 11 99 bb ff ff')*64
    r=0xca+4*i
    return rom(0x8f,data)+qreg([(r,0),(r+1,len(data)),(r+2,0x8000),(r+3,0x7000),(0x90+i,0x120),(0xd6+i,1)])

def qreg(pairs):
    return b''.join(struct.pack('>BHB',196,v,r) for r,v in pairs)

def combine(*songs):
    d=bytearray(songs[0][:256])
    for s in songs:
        for i in (0x48,0x60,0xb4):
            if any(s[i:i+4]):d[i:i+4]=s[i:i+4]
        d.extend(s[256:-4])
    d+=songs[0][-4:]
    struct.pack_into('<I',d,4,len(d)-4)
    return d

def test(d):
    os.environ['WTUNE_HOME']=str(d)
    os.environ.pop('WTUNE_DECODER',None)
    def pair(name,data):
        x=render(binary,d,name+'.vgm',data)
        y=render(binary,d,name+'.vgz',gzip.compress(data,mtime=0))
        peaks=[max(map(abs,x[ch::2])) for ch in range(2)]
        print(name,peaks,flush=True)
        assert x==y and len(x)==88200 and 100<max(peaks)<32767,name
        return x
    def opna(cmd):return vgm(0x48,7987200,cmd)
    def opl4(cmd):return vgm(0x60,33868800,cmd)
    def cap(cmd):return vgm(0xb4,60000000,cmd)
    sounds=set()
    for i in range(6):
        x=pair('YM2608-'+str(i),opna(drum(1<<i,128 if i%2==0 else 64)))
        assert not any(x[(1-i%2)::2]) and not any(x[-4000:])
        sounds.add(x.tobytes())
    assert len(sounds)==6
    off=pair('corte',opna(drum(4)+bytes.fromhex('61 44 01 56 10 84')).replace(bytes.fromhex('61 44 ac 66'),bytes.fromhex('61 00 ab 66')))
    assert not any(off[4000:])
    for bits in (8,12,16):
        a,b=[pair('OPL4-%d-%d'%(bits,k),opl4(opl(k,bits))) for k in (0x84,0x87)]
        assert a==b and any(a[-2000:])
    for i in range(3):
        q=pair('QSound-ADPCM-'+str(i),cap(qs(i)))
        assert not any(q[18000:])
    # FM y PCM a la vez. Comprobar que los niveles de mezcla actúan por separado.
    fm=wide(0xd0,[(0x20,1),(0x23,1),(0x40,16),(0x43,0),(0x60,240),
                  (0x63,240),(0x80,119),(0x83,119),(0xc0,48),(0xa0,152),(0xb0,49)])
    mix=opl(0x84)+fm
    both=pair('OPL4-FM-PCM',opl4(mix))
    pcm=pair('OPL4-PCM',opl4(mix+wide(0xd0,[(0x2f8,63)])))
    onlyfm=pair('OPL4-FM',opl4(mix+wide(0xd0,[(0x2f9,63)])))
    assert both!=pcm and both!=onlyfm and pcm!=onlyfm
    # El eco debe prolongar una nota aunque el nivel de la voz ya sea cero.
    wave=bytes([40]*32+ [216]*32)
    raw=rom(143,wave)+qreg([(120,32768),(1,0),(2,4096),(4,64),(5,64),(6,4000),(128,288)])
    echo=qreg([(0xba,6000),(0x93,10000),(0xd9,0x854)])
    end=bytes.fromhex('61 44 01')+qreg([(6,0)])
    def note(cmd,clock):
        return vgm(0xb4,clock,cmd+end)[:-4]+bytes.fromhex('61 00 ab 66')
    dry=pair('QSound-seco',note(raw,60000000))
    wet=pair('QSound-eco',note(raw+echo,60000000))
    assert max(map(abs,wet[2700:4500]))>100 and max(map(abs,dry[2700:4500]))<10 and not any(dry[4500:])
    assert dry==pair('QSound-4MHz',note(raw,4000000))
    # Segundo APU activo con el primero silenciado, como en Donkey Kong 3.
    nes=regs(0xb4,[(8,255),(10,126),(11,0)])
    second=regs(0xb4,[(0x88,255),(0x8a,126),(0x8b,0)])
    def dual(commands): return vgm(0x84,0x40000000|1789772,commands)
    left=pair('APU1',dual(nes+regs(0xb4,[(0x95,0)])))
    right=pair('APU2',dual(second+regs(0xb4,[(0x15,0)])))
    assert left==right
    together=pair('APU1-2',dual(nes+second))
    assert together==pair("APU-simple",vgm(0x84,1789772,nes))
    # El extremo del panorama QSound conserva la reflexión contralateral.
    edge=pair('QSound-lateral',cap(raw+qreg([(128,0x110)])))
    assert max(map(abs,edge[1::2]))>0.1*max(map(abs,edge[::2]))
    args=[opna(drum(1)),opl4(opl(0x84)),cap(qs(0))]
    channels=[pair('solo'+str(i),s) for i,s in enumerate(args)]
    full=pair('trio',combine(*args))
    error=max(abs(sum(v[:3])-v[3]) for v in zip(*channels,full))
    print('Error máximo de suma',error)
    assert error<=5

if __name__=='__main__':
    binary=Path(sys.argv[1] if len(sys.argv)>1 else 'dist/wtune').resolve()
    with tempfile.TemporaryDirectory() as tmp:test(Path(tmp))
