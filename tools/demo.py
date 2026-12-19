"""Generate WTune's original three-voice SN76489 demo set."""
import sys,struct,shutil
from pathlib import Path
sys.path.insert(0,str(Path(__file__).parent/'tests'))
from generar_musica import vgm,RELOJ_SN
dest=Path(sys.argv[1])
dest.mkdir(exist_ok=True,parents=True)
shutil.copyfile(Path(__file__).with_name('cover.png'),dest/'cover.png')
for k,name in enumerate(['Afterglow','Bit Garden','Circuit Break','Daybreak','Echo Valley','Falling Stars','Glass Harbor','High Score']):
    o=bytearray([80,255,0x4F,0x35]) # bass in both, arpeggio left and melody right
    tick=4900+k*311
    for i in range(256):
        chord=[0,-5,3,-2,0,3,-5,-2][i//16%8]
        bass=45+chord+k%5
        arp=[0,7,12,15,19,15,12,7][(i*(1+2*(k%2))+k)%8]
        melody=[12,15,19,22,19,24,22,19,12,10,7,10,12,15,10,7][(i//(2+k%3)+k)%16]
        for c,n in enumerate([bass,bass+arp+12,bass+melody]):
            p=min(1023,round(RELOJ_SN/(32*440*2**((n-69)/12))))
            vol=min(15,[5+i%4,9,6+(i%3)][c]+max(0,(i-238)//2))
            o.extend([80,128+32*c+p%16,80,p>>4,80,144+32*c+vol])
        o.extend(b'\x61'+struct.pack('<H',tick))
    o.extend([80,159,80,191,80,223,102])
    (dest/(name+'.vgm')).write_bytes(vgm(0x150,o,256*tick,sn=RELOJ_SN,etiquetas=[name,'','Night Drive','','Game Gear','','WTune','','','','']))
