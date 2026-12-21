"""Generate WTune's small synthetic SoundFont, without external samples."""
import math, random, struct, sys
from struct import pack as p

def chunk(tag, b):
    return tag.encode()+p('<I',len(b))+b+bytes(len(b)%2)

def section(tag, b):
    return chunk('LIST',tag.encode()+b)

def name(text):
    return text.encode().ljust(20,b'\0')

def gen(kind,value):
    return p('<HH',kind,value & 65535)

rng=random.Random(42)
samples=shdr=inst=ibag=igen=phdr=pbag=pgen=b''
for j,shape in enumerate(['Sine','Triangle','Pulse','Saw','Bell','Reed','Bass','Noise']):
    begin=len(samples)//2
    size=4096 if j==7 else 128
    for i in range(size):
        x=i/size
        s=math.sin
        t=x*math.tau
        y=[s(t),1-4*abs(x-.5),1 if x<.5 else -1,2*x-1,
           .65*s(t)+.35*s(3*t),.6*s(t)+.2*s(2*t)+.2*s(5*t),
           .75*s(t)+.25*s(2*t),rng.uniform(-1,1)][j]
        samples+=p('<h',int(y*14000))
    samples+=bytes(92)
    shdr+=name(shape)+p('<IIIIIBbHH',begin,begin+size,begin,begin+size,33488,60,0,0,1)
    inst+=name(shape)+p('<H',j)
    ibag+=p('<HH',len(igen)//4,0)
    igen+=gen(34,-10500)+gen(36,-2700)+gen(37,1000 if j==7 else 90)+gen(38,-3700)+gen(54,int(j!=7))+gen(53,j)
for k in range(129):
    idx=[1,4,0,5,6,3,1,5,5,0,2,1,4,5,7,7][k//8] if k<128 else 7
    phdr+=name('WTune %03d'%k)+p('<HHHIII',k%128,128 if k==128 else 0,k,0,0,0)
    pbag+=p('<HH',k,0)
    pgen+=gen(41,idx)
phdr+=name('EOP')+p('<HHHIII',0,0,129,0,0,0)
inst+=name('EOI')+p('<H',8)
info=section('INFO',chunk('ifil',p('<HH',2,1))+chunk('isng',b'EMU8000\0')+chunk('INAM',b'WTune Chip\0\0'))
pdta=section('pdta',b''.join(chunk(tag,b) for tag,b in [
    ('phdr',phdr),('pbag',pbag+p('<HH',129,0)),('pmod',bytes(10)),('pgen',pgen+bytes(4)),
    ('inst',inst),('ibag',ibag+p('<HH',len(igen)//4,0)),('imod',bytes(10)),('igen',igen+bytes(4)),
    ('shdr',shdr+name('EOS')+bytes(26))]))
bank=chunk('RIFF',b'sfbk'+info+section('sdta',chunk('smpl',samples))+pdta)
with open(sys.argv[1],'w') as f:
    f.write('static const unsigned char builtin[]={'+','.join(map(str,bank))+'};\n')
