// WTune experimental Ensoniq PCM engine. Register layout verified against
// Aaron Giles' BSD-3-Clause ES550x device in MAME. See docs/BETA.md.
#include <stdlib.h>
#include <string.h>
#include <math.h>
#include "../../stdtype.h"
#include "../EmuStructs.h"
#include "../SoundDevs.h"
#include "../snddef.h"
#include "../EmuHelper.h"
#include "es5506.h"

typedef struct {
    UINT32 ctrl, freq, vol[2], begin, end, pos, count, k[2];
    INT8 ramp[2];
    double lp[4];
} Voice;
typedef struct {
    DEV_DATA dev;
    Voice v[32];
    UINT8 *rom;
    UINT32 bytes, page, last, latch, mute, clock;
    int otto;
    double phase;
    INT32 mix[2];
} Synth;
static DEV_DEF def;

static void reset(void *ptr) {
    Synth *s=ptr;
    memset(s->v,0,sizeof(s->v));
    s->last=31;
    s->latch=s->page=0;
    s->phase=0;
    s->mix[0]=s->mix[1]=0;
    int i; for(i=0;i<32;i++) s->v[i].ctrl=3;
}
static UINT8 start(const DEV_GEN_CFG *cfg, DEV_INFO *out) {
    if(!cfg->clock || cfg->clock>64000000) return 0xff;
    Synth *s=calloc(1,sizeof(*s));
    if(!s) return 0xff;
    s->dev.chipInf=s;
    s->otto=!!(cfg->flags&128);
    s->clock=cfg->clock;
    reset(s);
    INIT_DEVINF(out,&s->dev,44100,&def);
    return 0;
}
static void stop(void *ptr) {free(((Synth*)ptr)->rom);free(ptr);}
static void mute(void *ptr,UINT32 mask){((Synth*)ptr)->mute=mask;}
static void rom(void *ptr,UINT32 off,UINT32 n,const UINT8 *src){
    Synth *s=ptr;
    const UINT32 cap=16u<<20;
    if(!n || off>=cap || n>cap-off) return;
    if(off+n>s->bytes){
        UINT8 *mem=realloc(s->rom,off+n);
        if(!mem) return;
        memset(mem+s->bytes,0,off+n-s->bytes);
        s->rom=mem;
        s->bytes=off+n;
    }
    memcpy(s->rom+off,src,n);
}
static void reg(Synth *s,UINT8 a,UINT32 d){
    Voice *v=&s->v[s->page&31];
    if(a==15){s->page=d&127;return;}
    if(a==(s->otto?11:13) && (!s->otto || s->page<32)){s->last=d&31;return;}
    if(s->page>=64) return;
    if(!a){v->ctrl=d&65535;return;}
    if(s->otto){
        if(s->page>=32){
            if(a==1) v->begin=d&0xfffff800u;
            if(a==2) v->end=d&0xffffff80u;
            if(a==3) v->pos=d;
        }else switch(a){
            case 1:v->freq=d&0x1ffff;break;
            case 2:case 4:v->vol[a/2-1]=d&65535;break;
            case 3:case 5:v->ramp[(a-3)/2]=(INT8)(d>>8);break;
            case 6:v->count=d&511;break;
            case 7:v->k[1]=d&65535;break;
            case 9:v->k[0]=d&65535;break;
        }
    }else if(s->page<32){
        if(a==1) v->freq=(d&65534)>>1;
        else if((a>=2 && a<=5)||a==10||a==11){
            UINT32 *p=a<4?&v->begin:a<6?&v->end:&v->pos;
            *p=(a&1)?((*p&0x1fff0000)|(d&(a==11?65535:65504))):((*p&65535)|((d&8191)<<16));
        }else if(a==8||a==9) v->vol[a-8]=d&0xff00;
        else if(a==6||a==7) v->k[7-a]=d&0xfff0;
    }
}
static void wr8(void *ptr,UINT8 a,UINT8 d){
    Synth *s=ptr;
    if(!s->otto){
        if(!(a&1))s->latch=(UINT32)d<<8;
        else reg(s,(a>>1)&15,s->latch|d);
        return;
    }
    unsigned shift=24-8*(a&3);
    s->latch=(s->latch&~(255u<<shift))|((UINT32)d<<shift);
    if((a&3)==3){reg(s,(a>>2)&15,s->latch);s->latch=0;}
}
static void wr16(void *ptr,UINT8 a,UINT16 d){
    Synth *s=ptr;
    if(!s->otto) reg(s,a&15,d);
    else {wr8(s,2*a,d>>8);wr8(s,2*a+1,d&255);}
}
static int sample(Synth *s,Voice *v,UINT32 word){
    UINT32 bank=s->otto?(v->ctrl>>14)&3:(v->ctrl>>2)&1;
    UINT32 stride=s->otto?1u<<21:1u<<20;
    UINT32 a=2*(bank*stride+(word&(stride-1)));
    if(a+1>=s->bytes) return 0;
    UINT8 hi=s->rom[a];
    if(s->otto && (v->ctrl&0x2000)){
        unsigned exp=hi>>5;
        int m=(INT16)(((unsigned)hi<<11)|1024);
        if(!exp) return m>>7;
        return (INT16)(((unsigned short)m>>1)|(m<0?0:32768))>>(7-exp);
    }
    return (INT16)((hi<<8)|s->rom[a+1]);
}
static void tick(Synth *s){
    s->mix[0]=s->mix[1]=0;
    int bits=s->otto?11:9;
    unsigned i; for(i=0;i<=s->last;i++){
        Voice *v=&s->v[i];
        if(v->ctrl&3 || v->end<=v->begin) continue;
        UINT32 idx=v->pos>>bits;
        double f=(v->pos&((1u<<bits)-1))/(double)(1u<<bits);
        double x=sample(s,v,idx)*(1.-f)+sample(s,v,idx+1)*f;
        // Approximate cascaded low-pass poles. High-pass modes are pending.
        int p; for(p=0;p<4;p++){
            double k=v->k[p/2]/65536.;
            if(k>0){v->lp[p]+=k*(x-v->lp[p]);x=v->lp[p];}
        }
        int ch; for(ch=0;ch<2;ch++){
            UINT32 vol=v->vol[ch];
            double gain=(4096+(vol&4095))/(double)(8192u<<(15-(vol>>12)));
            if(!(s->mute&(1u<<i)))s->mix[ch]+=(INT32)(x*gain);
            if(v->count){
                int next=(int)vol+v->ramp[ch];
                v->vol[ch]=next<0?0:next>65535?65535:next;
            }
        }
        if(v->count)v->count--;
        long long pos=(long long)v->pos+((v->ctrl&64)?-(int)v->freq:(int)v->freq);
        if((v->ctrl&64)?pos<v->begin:pos>v->end){
            if(!(v->ctrl&8)){v->ctrl|=1;continue;}
            long long span=v->end-v->begin;
            if(v->ctrl&16){
                long long t=((pos-v->begin)%(2*span)+2*span)%(2*span);
                if(t>=span){t=2*span-t;v->ctrl^=64;}
                pos=v->begin+t;
            }else pos=v->begin+((pos-v->begin)%span+span)%span;
        }
        v->pos=(UINT32)pos;
    }
}
static void render(void *ptr,UINT32 n,DEV_SMPL **out){
    Synth *s=ptr;
    double step=s->clock/(44100.*16*(1+s->last));
    UINT32 i; for(i=0;i<n;i++){
        s->phase+=step;
        while(s->phase>=1.){tick(s);s->phase-=1.;}
        out[0][i]=s->mix[0];out[1][i]=s->mix[1];
    }
}
static DEVDEF_RWFUNC funcs[]={
    {RWF_REGISTER|RWF_WRITE,DEVRW_A8D8,0,wr8},
    {RWF_REGISTER|RWF_WRITE,DEVRW_A8D16,0,wr16},
    {RWF_MEMORY|RWF_WRITE,DEVRW_BLOCK,0,rom},
    {RWF_CHN_MUTE|RWF_WRITE,DEVRW_ALL,0,mute},{0,0,0,NULL}
};
static DEV_DEF def={"ES550x","WTune",0x5754554e,start,stop,reset,render,NULL,mute,NULL,NULL,NULL,NULL,funcs};
static const char* name(const DEV_GEN_CFG *cfg){return cfg&&!(cfg->flags&128)?"ES5505":"ES5506";}
static UINT16 channels(const DEV_GEN_CFG *cfg){return 32;}
static const char** labels(const DEV_GEN_CFG *cfg){return NULL;}
static const DEVLINK_IDS* links(const DEV_GEN_CFG *cfg){return NULL;}
const DEV_DECL sndDev_ES5506={DEVID_ES5506,name,channels,labels,links,{&def,NULL}};
