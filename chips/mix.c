// SPDX-License-Identifier: GPL-3.0-only
// Un proceso por pista. El secuenciador Rust señala cada orden por su desplazamiento.
#include "chip.h"
#include "../tools/arcade/worker.h"
extern DEV_DEF wt_c219,wt_bsmt2000,wt_es5503,wt_es5506,wt_ics2115,wt_k005289,wt_k007232,
 wt_mikey,wt_msm5205,wt_msm5232,wt_saa1099_mame,wt_scsp,wt_vsu,wt_ymf271; 
extern void advanced_init(int,const uint8_t*,int);
extern void advanced_audio(int,unsigned,int32_t**);
extern void advanced_write(int,int,int,int);
extern void advanced_block(int,unsigned,unsigned,const uint8_t*,unsigned);

typedef struct {
 DEV_DEF *def;
 DEV_INFO info;
 void *p;
 uint32_t phase,bytes;
 int32_t sample[2];
 double gain;
} Voice;
static Voice voices[256];
// DSP a reloj/2496. Conservar la fracción entre esperas y bloques del secuenciador.
static uint32_t qclock;
static void qsound_frame(double *out){
 static uint64_t phase=44100u*2496u;
 static int32_t previous[2],current[2];
 const uint32_t period=44100u*2496u;
 while(phase>=period){
  phase-=period;
  memcpy(previous,current,sizeof previous);
  int32_t *stereo[]={&current[0],&current[1]};
  advanced_audio(0xb4,1,stereo);
 }
 for(int ch=0;ch<2;ch++)
  out[ch]+=previous[ch]+(current[ch]-previous[ch])*(double)phase/period;
 phase+=qclock;
}
static uint32_t le(const uint8_t *p){uint32_t x;memcpy(&x,p,4);return x;}
static void rate(void*ctx,uint32_t hz){
 if(!hz || hz>16000000)_exit(6);
 ((Voice*)ctx)->info.rate=hz;
}
static void setup(int id,DEV_DEF *def,uint32_t clock,uint32_t flags,double gain){
 if(!clock || clock>100000000)_exit(3);
 Voice *v=&voices[id];
 v->def=def;
 v->gain=gain;
 DEV_GEN_CFG cfg={clock,flags,0,44100};
 MSM5205_CFG oki={cfg,flags&3,(flags&4)?4:3};
 oki._genCfg.flags=flags>>7;
 MSM5232_CFG synth={cfg,{0}};
 for(int j=0;j<8;j++)synth.capacitors[j]=1e-6;
 const DEV_GEN_CFG *arg=id==0xf0?&oki._genCfg:id==0xf4?&synth._genCfg:&cfg;
 if(def->start(arg,&v->info)||!v->info.dataPtr)_exit(4);
 v->p=v->info.dataPtr->chipInf;
 if(!v->p)_exit(5);
 if(def->change) def->change(v->p,rate,v);
 def->reset(v->p);
 rate(v,v->info.rate);
}
static void *method(Voice*v,int mode,int width){
 if(v->p)for(DEVDEF_RWFUNC*f=v->def->io;f->fn;f++)
  if(f->mode==mode && f->width==width)return f->fn;
 return NULL;
}
static void write8(int id,unsigned reg,unsigned value){
 Voice*v=voices+id;
 void(*f)(void*,uint8_t,uint8_t)=method(v,RWF_REGISTER|RWF_WRITE,DEVRW_A8D8);
 if(f)f(v->p,reg,value);
}
static void wide(int id,int reg,int val){
 Voice*v=voices+id;
 void(*f)(void*,uint16_t,uint8_t)=method(v,RWF_REGISTER|RWF_WRITE,DEVRW_A16D8);
 if(f)f(v->p,reg,val);
}
static void word(int id,int reg,int val){
 Voice*v=voices+id;
 void(*f)(void*,uint8_t,uint16_t)=method(v,RWF_REGISTER|RWF_QUICKWRITE,DEVRW_A8D16);
 if(!f)f=method(v,RWF_REGISTER|RWF_WRITE,DEVRW_A8D16);
 if(f)f(v->p,reg,val);
}
static void memory(const uint8_t*b,uint32_t available){
 static const uint8_t map[256]={[0x84]=0x60,[0x87]=0x60,[0x8d]=0xa8,[0x85]=0x64,[0x8f]=0xb4,[0x90]=0xd0,[0x94]=0xe8,[0x95]=0xf8,[0x96]=0xfc,[0xc3]=0xec,[0xe0]=0xb8,[0xe1]=0xcc};
 int kind=b[2],id=map[kind];
 if(!id||!voices[id].p)return;
 Voice*v=voices+id;
 uint32_t n=le(b+3)&0x7fffffff;
 if(n>available-7)_exit(7);
 const uint8_t*p=b+7;
 int h=kind<0xc0?8:kind<0xe0?2:4;
 if(n<(uint32_t)h)_exit(7);
 n-=h;
 uint32_t off=h==8?le(p+4):h==4?le(p):p[0]+256*p[1];
 if(h==8){
  uint32_t total=le(p);
  if(!total || total>(64u<<20) || off>total || n>total-off)_exit(7);
  if(id==0x60 || id==0xb4){
   advanced_block(kind,total,off,p+h,n);
   return;
  }
  void(*alloc)(void*,uint32_t)=method(v,RWF_MEMORY|RWF_WRITE,DEVRW_MEMSIZE);
  if(alloc&&v->bytes!=total){
   // Algunos núcleos aplican una máscara incluso si la ROM termina antes.
   alloc(v->p,pow2_mask(total)+1); v->bytes=total;
  }
 }
 if(off>(64u<<20)||n>(64u<<20)-off)_exit(7);
 void(*copy)(void*,uint32_t,uint32_t,const uint8_t*)=method(v,RWF_MEMORY|RWF_WRITE,DEVRW_BLOCK);
 if(copy&&n){
  if(id==0xa8){
   uint8_t *swapped=malloc(n);
   if(!swapped)_exit(7);
   for(uint32_t i=0;i<n;i++)swapped[i]=p[h+((i^1)<n?(i^1):i)];
   copy(v->p,off,n,swapped);
   free(swapped);
  }else copy(v->p,off,n,p+h);
 }
}
static void command(const uint8_t*p,uint32_t available){
 int a=p[1],b=p[2],c=p[3];
 switch(p[0]){
 case 0x67:if(available>=7)memory(p,available);break;
 case 0x32:write8(0xf0,(a>>4)&7,a&15);break;
 case 0x40:write8(0xe4,a,b);break;
 case 0x41:
  if(a==31){
   Voice*v=&voices[0xe8];
   uint8_t(*rd)(void*,uint8_t)=method(v,RWF_REGISTER|RWF_READ,DEVRW_A8D8);
   if(rd)rd(v->p,b);
  }else write8(0xe8,a,b);
  break;
 case 0x42:word(0xec,(a>>4)&7,(a&15)*256+b);break;
 case 0x43:write8(0xf4,a,b);break;
 case 0x44:write8(0xfc,a,b);break;
 case 0xbd:write8(0xc8,1,a);write8(0xc8,0,b);break;
 case 0xbe:write8(0xd0,a,b);break;
 case 0xc4:if(voices[0xb4].p)advanced_write(0xb4,a,b,c);break;
 case 0xd0:advanced_write(0x60,a,b,c);break;
 case 0xc5:wide(0xb8,a*256+b,c);break;
 case 0xc7:wide(0xc4,a*256+b,c);break;
 case 0xc9:if(a==127)write8(0xf8,16+b,c);else word(0xf8,a,b*256+c);break;
 case 0xd1:write8(0x64,2*a,b);write8(0x64,2*a+1,c);break;
 case 0xd4:wide(0xa8,a*256+b,c);break;
 case 0xd5:write8(0xcc,b,c);break;
 case 0xd6:word(0xd0,a,b+256*c);break;
 }
}
static void render(unsigned frames){
 if(frames>2048)_exit(8);
 double mix[2048][2]={{0}};
 for(int id=0;id<256;id++){
  Voice*v=voices+id;
  if(!v->p)continue;
  for(unsigned i=0;i<frames;i++){
   if(id==0xb4){qsound_frame(mix[i]);continue;}
   v->phase+=v->info.rate;
   unsigned n=v->phase/44100;
   v->phase%=44100;
   if(n){
    int32_t left[364]={0},right[364]={0};
    int32_t*stereo[]={left,right};
    if(id==0x60)advanced_audio(id,n,stereo);
    else v->def->update(v->p,n,stereo);
    for(int c=0;c<2;c++){
     int64_t total=0;
     for(unsigned k=0;k<n;k++)total+=stereo[c][k];
     v->sample[c]=total/n;
    }
   }
   for(int c=0;c<2;c++)mix[i][c]+=v->sample[c]*v->gain;
  }
 }
 int16_t pcm[4096];
 for(unsigned i=0;i<frames*2;i++){
  double x=mix[i/2][i%2];
  pcm[i]=x>32767?32767:x< -32768?-32768:(int16_t)x;
 }
 output(pcm,frames*4);
}
int main(void){
 uint32_t n;uint8_t*d=input(&n);
 if(n<64||memcmp(d,"Vgm ",4))return 2;
 uint32_t version=le(d+8),start=le(d+52)?52+le(d+52):64;
 if(start>n||start<64)return 3;
 if(version>=0x170 && start>=192 && le(d+188) && le(d+188)<start-188)
  start=188+le(d+188);
 #define CLOCK(i) (le(d+(i))&0x3fffffff)
 #define USE(i,f,hz,flags,g) if(start>=i+4&&version>=(i>=0xe4?0x172:i>=0xb8?0x171:i>=0x80?0x161:0x151)&&CLOCK(i))setup(i,&wt_##f,hz,flags,g)
 if(start>=172&&d[150]==2){
  uint32_t clock=CLOCK(0xa8);
  USE(0xa8,c219,clock==44100?25056500:clock<1000000?clock*576:clock,0,1.33);
 }
 USE(0x64,ymf271,CLOCK(0x64),0,2);
 if(version>=0x151 && start>=0x64 && CLOCK(0x60)){
  Voice *v=&voices[0x60]; v->p=v; v->gain=0.533;
  rate(v,CLOCK(0x60)/768); advanced_init(0x60,NULL,0);
 }
 if(version>=0x161 && start>=0xb8 && CLOCK(0xb4)){
  Voice *v=&voices[0xb4]; v->p=v; v->gain=1;
  uint32_t clock=CLOCK(0xb4);
  qclock=clock<5000000?clock*15:clock;
  rate(v,qclock/2496);
  output("QDSP",4);
  uint8_t dsp[8192],present;
  if(fread(&present,1,1,stdin)!=1 || (present && fread(dsp,1,8192,stdin)!=8192))return 7;
  advanced_init(0xb4,present?dsp:NULL,clock<5000000);
 }
 USE(0xb8,scsp,CLOCK(0xb8)<1000000?CLOCK(0xb8)*512:CLOCK(0xb8),0,0.25);
 USE(0xc4,vsu,CLOCK(0xc4),0,2);
 USE(0xc8,saa1099_mame,CLOCK(0xc8),0,2);
 USE(0xcc,es5503,CLOCK(0xcc),start>212&&d[212]?d[212]&15:2,0.25);
 USE(0xd0,es5506,CLOCK(0xd0),(d[211]&128),0.125);
 USE(0xe4,mikey,CLOCK(0xe4),0,1);
 USE(0xe8,k007232,CLOCK(0xe8),0,2);
 USE(0xec,k005289,CLOCK(0xec),0,2);
 USE(0xf0,msm5205,CLOCK(0xf0),(d[215]&7)|(d[243]&128),1);
 USE(0xf4,msm5232,CLOCK(0xf4),0,2);
 USE(0xf8,bsmt2000,CLOCK(0xf8),0,2);
 USE(0xfc,ics2115,CLOCK(0xfc),0,0.5);
 output("WTCH",4);
 uint32_t op;
 while(fread(&op,4,1,stdin)==1){
  if(op&0x80000000)render(op&0x7fffffff);
  else if(op<n)command(d+op,n-op);
  else return 9;
 }
 return 0;
}
