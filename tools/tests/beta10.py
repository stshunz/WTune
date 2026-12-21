"""Generate and render an isolated signal for every clock in WTune's VGM table."""
import gzip, struct, subprocess, sys, tempfile
from pathlib import Path
from chips import tracks, vgm, block, rom, regs, wide, render
sys.path.insert(0,str(Path(__file__).resolve().parents[2]))
from tools.auditar_vgm import OFFSETS, CHIPS

def signals(folder):
    yield from tracks()
    subprocess.run([sys.executable,Path(__file__).with_name('generar_arcades.py'),folder],check=True)
    for f in sorted(folder.glob('*.vgm')):
        yield f.stem,f.read_bytes()
    wave=(bytes([64])*16+bytes([192])*16)*128
    yield 'SN76489',vgm(12,3579545,bytes.fromhex('50 85 50 11 50 90'))
    yield 'YM2413',vgm(16,3579545,regs(81,[(48,64),(16,34),(32,25)]))
    yield 'YM2612',vgm(44,7670453,regs(82,[(176,7),(180,192),(64,127),(68,127),(72,127),(60,1),(76,0),(92,31),(140,15),(164,36),(160,59),(40,240)]))
    yield 'YM2151',vgm(48,3579545,regs(84,[(32,199),(40,74),(64,1),(72,1),(80,1),(88,1),(96,127),(104,127),(112,127),(120,0),(152,31),(248,15),(8,120)]))
    yield 'SegaPCM',vgm(56,4000000,rom(128,wave)+b''.join(struct.pack('<BHB',192,r,v) for r,v in [(2,127),(3,127),(4,0),(5,1),(6,2),(7,128),(132,0),(133,1),(134,0)]))
    for p,op in [(64,176),(108,177)]:
        yield ('RF5C68' if p==64 else 'RF5C164'),vgm(p,12500000,block(op+16,b'\0\1'+wave+b'\xff')+regs(op,[(7,192),(0,255),(1,17),(2,0),(3,8),(4,0),(5,1),(6,1),(7,192),(8,254)]))
    for name,p,op,clock in [('YM2203',68,85,4000000),('YM2608',72,86,8000000),('YM2610',76,88,8000000),('AY8910',116,160,1789772)]:
        yield name,vgm(p,clock,regs(op,[(0,100),(1,0),(7,62),(8,15)]))
    for n,name in enumerate(('YM3812','YM3526','Y8950','YMF262')):
        yield name,vgm(80+n*4,14318180 if n==3 else 3579545,regs(94 if n==3 else 90+n,[(32,33),(35,33),(64,63),(67,0),(96,240),(99,240),(128,15),(131,15),(192,1),(160,68),(176,50)]))
    yield 'YMZ280B',vgm(104,16934400,rom(134,wave)+regs(93,[(255,128),(0,255),(2,255),(3,8),(64,1),(65,1),(66,2),(35,127),(67,255),(99,255),(1,208)]))
    yield 'PWM',vgm(112,23011361,bytes.fromhex('b20005 b21414')+bytes.fromhex('b243e8 62 b2402c 62')*30)
    yield 'GameBoy',vgm(128,4194304,regs(179,[(22,128),(21,255),(20,119),(7,240),(8,46),(9,134)]))
    yield 'NES',vgm(132,1789772,regs(180,[(8,255),(10,126),(11,0)]))
    yield 'MSM6258',vgm(144,8000000,bytes.fromhex('b70002')+bytes.fromhex('b70177 7a b701ff 7a')*1500)
    samples=bytearray(1024)
    samples[8:14]=bytes.fromhex('0001000002ff')
    samples[256:768]=bytes.fromhex('77777777ffffffff')*64
    yield 'MSM6295',vgm(152,0x80000000|1056000,rom(139,samples)+regs(184,[(0,129),(0,16)]))
    yield 'SCC',vgm(156,1789773,wide(210,list(enumerate(wave[:32]))+[(256,255),(257,0),(512,15),(768,1)]))
    yield 'HuC6280',vgm(164,3579545,regs(185,[(1,255),(0,0),(4,0)]+[(6,x) for x in [31]*16+[0]*16]+[(2,0),(3,1),(5,255),(4,159)]))
    yield 'POKEY',vgm(176,1789772,regs(187,[(0,71),(1,175)]))
    yield 'QSound',vgm(180,60000000,rom(143,wave*32)+b''.join(struct.pack('>BHB',196,v,r) for r,v in [(120,32769),(1,256),(4,32),(5,288),(6,4096),(128,288),(2,4096),(3,32768)]))
    yield 'WonderSwan',vgm(192,3072000,wide(198,[(256+i,255 if i<8 else 0) for i in range(16)])+regs(188,[(15,4),(0,40),(1,7),(8,255),(16,1)]))
    yield 'C352',vgm(220,24576000,rom(146,wave)+b''.join(struct.pack('>BHH',225,r,v) for r,v in [(0,65535),(1,0),(2,32768),(4,0),(5,256),(6,1279),(7,256),(3,16386),(514,0)]))
    yield 'K007232',vgm(232,3579545,rom(148,(b' '*32+b'`'*32)*512)+regs(65,[(16,180),(17,180),(0,240),(1,1),(5,0)]))
    yield 'MSM5205',vgm(240,384000,bytes.fromhex('3200')+bytes.fromhex('32177a321f7a')*2000)

def change(data,offset,value):
    raw=bytearray(data)
    struct.pack_into('<I',raw,offset,value)
    return bytes(raw)

def tone_power(pcm,hz):
    # Goertzel on a quarter second. A zero crossing count alone is
    # misleading when the chip applies echo or interpolation.
    from math import cos,pi
    k=2*cos(2*pi*hz/44100)
    x=y=0
    for v in pcm[2048:2048+22050:2]:
        x,y=v+k*x-y,x
    return x*x+y*y-k*x*y

def check(binary,d,pack=None):
    seen=set()
    bad=[]
    for name,data in list(signals(d)):
        pos,=[p for p in OFFSETS if any(data[p:p+4])]
        seen.add(pos)
        a=render(binary,d,name+'.vgm',data)
        b=render(binary,d,name+'.vgz',gzip.compress(data,mtime=0))
        span=max(max(a[c::2])-min(a[c::2]) for c in (0,1))
        hz=sum(x<0<=y for x,y in zip(a[::2],a[2::2]))
        print(name,len(a)//2,span,hz,'equal' if a==b else 'DIFFERENT',flush=True)
        if span<100 or a!=b:bad.append(name)
        if pos==160:
            assert a==render(binary,d,'legacy.vgm',change(data,pos,48000))
            assert abs(hz-750)<4
        if pos==136:assert abs(hz-1632)<5
        if pos==156:assert abs(hz-437)<4
        if pos in (192,220,160,156,136,140):
            # Compara una espera redefinida al valor habitual.
            aux=data[:256]+bytes.fromhex('64 62 df 02')+data[256:]
            aux=change(aux,4,len(aux)-4)
            x=render(binary,d,'aux.vgm',aux)
            assert max(x)-min(x)>100,name
            if pos in (156,160,136,192,220):
                for signal in (a,x):
                    power=tone_power(signal,hz)
                    assert power>max(tone_power(signal,hz*f) for f in (0.5,2)),name
        if pos==12:
            half=render(binary,d,'half.vgz',gzip.compress(change(data,124,224)))
            assert abs((max(half)-min(half))*2-span)<6
        if pos==48:
            # La versión 1.01 guarda los tres tipos de FM en el campo 0x10.
            old=bytearray(data[:64]+data[256:])
            for k,v in [(8,0x101),(16,3579545),(48,0),(52,0),(4,len(old)-4)]:
                struct.pack_into('<I',old,k,v)
            x=render(binary,d,'antiguo.vgm',old)
            assert max(x)-min(x)>100
        if pack:
            (pack/(name+'.vgz')).write_bytes(gzip.compress(data,mtime=0))
    assert seen==set(OFFSETS),[n for p,n in zip(OFFSETS,CHIPS) if p not in seen]
    assert not bad,bad
    print(len(seen),'clock fields OK')

if __name__=='__main__':
    with tempfile.TemporaryDirectory() as d:
        check(Path(sys.argv[1] if len(sys.argv)>1 else 'dist/wtune').resolve(),Path(d),Path(sys.argv[2]) if len(sys.argv)>2 else None)
