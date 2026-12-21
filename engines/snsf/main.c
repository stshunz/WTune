#include "../worker.h"
#include "snes/snes.h"
#include <string.h>
int main(void){
    uint32_t size,n; uint8_t *buf=input(&n);
    memcpy(&size,buf,4);
    if(size<32768 || size>8388608 || size>n-4) return 2;
    Snes *s=snes_init();
    if(!snes_loadRom(s,buf+4,size))return 3;
    uint32_t ram=n-4-size;
    if(ram>s->cart->ramSize)return 4;
    if(ram)memcpy(s->cart->ram,buf+4+size,ram);
    free(buf);
    uint32_t length=0;
    output(&length,4);
    Dsp *d=s->apu->dsp;
    int16_t prev[2]={0},block[2048];
    unsigned phase=0,used=0;
    for(;;){
        uint16_t pos=d->sampleOffset;
        snes_runFrame(s);
        while(pos!=d->sampleOffset){
            int16_t *src=&d->sampleBuffer[2*(pos++ & 1023)];
            for(;phase<441;phase+=320){
                for(int ch=0;ch<2;ch++)
                    block[used++]=(prev[ch]*(441-(int)phase)+src[ch]*(int)phase)/441;
                if(used==2048){output(block,sizeof block);used=0;}
            }
            phase-=441;
            memcpy(prev,src,sizeof prev);
        }
    }
}
