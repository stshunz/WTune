#pragma once
#include <stdint.h>
#include <stdbool.h>
#include <stdlib.h>
#include <math.h>
#include <string.h>
typedef int8_t INT8;typedef int16_t INT16;typedef int32_t INT32;typedef int64_t INT64;
typedef uint8_t UINT8;typedef uint16_t UINT16;typedef uint32_t UINT32;typedef uint64_t UINT64;
typedef int32_t DEV_SMPL;
#define INLINE static inline
typedef struct {void *chipInf;} DEV_DATA;
typedef struct {uint32_t clock,flags,srMode,smplRate;} DEV_GEN_CFG;
typedef struct {DEV_GEN_CFG _genCfg;double capacitors[8];} MSM5232_CFG;
typedef struct {DEV_GEN_CFG _genCfg;uint8_t prescaler,adpcmBits;} MSM5205_CFG;
typedef struct {DEV_DATA *dataPtr;uint32_t rate;} DEV_INFO;
typedef void (*DEVCB_SRATE_CHG)(void*,uint32_t);
typedef void (*DEVCB_LOG)(void*,void*,uint8_t,const char*);
typedef int DEV_LOGGER;
typedef void DEVLINK_IDS;
typedef uint8_t (*DEVFUNC_START)(const DEV_GEN_CFG*,DEV_INFO*);
typedef struct {int mode,width,id;void *fn;} DEVDEF_RWFUNC;
typedef struct {
 const char*name,*author;int id;
 DEVFUNC_START start;
 void (*stop)(void*),(*reset)(void*),(*update)(void*,uint32_t,int32_t**);
 void *options,*mute,*pan;
 void (*change)(void*,DEVCB_SRATE_CHG,void*);
 void *log,*link;
 DEVDEF_RWFUNC *io;
} DEV_DEF;
#define INIT_DEVINF(p,d,f,t) do{(p)->dataPtr=(d);(p)->rate=(f);}while(0)
enum {FCC_MAME,FCC_MEDN,FCC_LAOO,FCC_EITO,FCC_CTR_};
enum {DEVRW_A8D8,DEVRW_A8D16,DEVRW_A16D8,DEVRW_A16D16,DEVRW_VALUE,DEVRW_MEMSIZE,DEVRW_ALL,DEVRW_BLOCK};
enum {RWF_REGISTER=1,RWF_MEMORY=2,RWF_CLOCK=4,RWF_CHN_MUTE=8,RWF_SRATE=16,RWF_READ=32,RWF_WRITE=64,RWF_QUICKWRITE=128};
#define SRATE_CUSTOM_HIGHEST(m,r,c) do{if((r)<(c)) (r)=(c);}while(0)
#define emu_logf(...) ((void)0)
#define dev_logger_set(...) ((void)0)
typedef struct{uint64_t t,step;} RATIO_CNTR;
#define RC_RESET(p) ((p)->t=0)
#define RC_SET_RATIO(p,c,f) ((p)->step=((uint64_t)(c)<<32)/(f))
#define RC_STEP(p) ((p)->t+=(p)->step)
#define RC_GET_VAL(p) ((p)->t>>32)
#define RC_MASK(p) ((p)->t&=0xffffffff)
typedef struct {
 uint16_t *SCSPRAM;uint32_t SCSPRAM_LENGTH,RBP,RBL;
 int16_t COEF[64];uint16_t MADRS[32],MPRO[512];
 int32_t TEMP[128],MEMS[32];uint32_t DEC;int32_t MIXS[16];
 int16_t EXTS[2],EFREG[16];int Stopped,LastStep;
} SCSPDSP;
void SCSPDSP_Init(SCSPDSP*);
void SCSPDSP_Step(SCSPDSP*);
void SCSPDSP_Start(SCSPDSP*);
void SCSPDSP_SetSample(SCSPDSP*,int32_t,int32_t,int32_t);
static inline uint32_t pow2_mask(uint32_t n){
 if(!n)return 0;
 uint32_t bits=n-1;
 for(int s=1;s<=16;s*=2) bits|=bits>>s;
 return bits;
}
