// SPDX-License-Identifier: GPL-2.0-only
// Standalone QuattroPlay frontend for rendering a preassembled board image.
#include <unistd.h>
#include <stdlib.h>
#include <stdint.h>
#include <math.h>
#include <sys/resource.h>
#include <sys/prctl.h>
#include <sys/syscall.h>
#include <linux/filter.h>
#include <linux/seccomp.h>
#include <linux/audit.h>
#include <stddef.h>
#include "src/qp.h"

static void restrict_process(void) {
    struct rlimit max = {256*1024*1024,256*1024*1024};
    if(setrlimit(RLIMIT_AS,&max))exit(2);
#define PERMIT(n) BPF_JUMP(BPF_JMP|BPF_JEQ|BPF_K,__NR_##n,0,1),BPF_STMT(BPF_RET|BPF_K,SECCOMP_RET_ALLOW)
    struct sock_filter f[] = {
        BPF_STMT(BPF_LD|BPF_W|BPF_ABS,offsetof(struct seccomp_data,arch)),
#ifdef __x86_64__
        BPF_JUMP(BPF_JMP|BPF_JEQ|BPF_K,AUDIT_ARCH_X86_64,1,0),
#elif defined(__aarch64__)
        BPF_JUMP(BPF_JMP|BPF_JEQ|BPF_K,AUDIT_ARCH_AARCH64,1,0),
#else
#error unsupported architecture
#endif
        BPF_STMT(BPF_RET|BPF_K,SECCOMP_RET_KILL_PROCESS),
        BPF_STMT(BPF_LD|BPF_W|BPF_ABS,offsetof(struct seccomp_data,nr)),
        PERMIT(read),PERMIT(write),PERMIT(close),PERMIT(brk),PERMIT(mmap),
        PERMIT(munmap),PERMIT(futex),PERMIT(exit_group),PERMIT(exit),
        PERMIT(mremap),PERMIT(getrandom),PERMIT(clock_gettime),
        BPF_STMT(BPF_RET|BPF_K,SECCOMP_RET_ERRNO|1)
    };
    struct sock_fprog program={sizeof f/sizeof f[0],f};
    if(prctl(PR_SET_NO_NEW_PRIVS,1,0,0,0)||prctl(PR_SET_SECCOMP,SECCOMP_MODE_FILTER,&program))exit(2);
}
static size_t left=4;
static void fetch(void* dst,size_t len){
    if(len>left||fread(dst,1,len,stdin)!=len)_exit(3);
    left-=len;
}
static uint32_t number(void){uint32_t n;fetch(&n,4);return n;}
static unsigned char* bank(uint32_t size,uint32_t capacity){
    if(size>capacity)_exit(3);
    unsigned char* b=calloc(capacity,1);
    if(!b)_exit(3);
    fetch(b,size);return b;
}
static int16_t pcm(double level){
    return isfinite(level)?lrint(fmin(32767,fmax(-32768,level))):0;
}
static FILE *stream;
static void send_bytes(void* data,size_t n){
    if(fwrite(data,1,n,stream)!=n||fflush(stream))_exit(0);
}
int main(int argc,char** argv){
    stream=fdopen(dup(1),"wb");
    if(!stream||dup2(2,1)<0)return 1;
    restrict_process();
    static QP_Game board;
    static QP_Audio mixer;
    static struct QP_DriverInterface driver;
    Game=&board;Audio=&mixer;DriverInterface=&driver;
    left=number();
    if(left>32*1024*1024)return 2;
    uint32_t family=number();
    if(family!=DRIVER_SYSTEM2&&family!=DRIVER_QUATTRO)return 2;
    fetch(board.Type,64);board.Type[63]=0;
    board.MuteRear=!!number();
    board.ChipFreq=number();
    float factor;fetch(&factor,4);
    if(!isfinite(factor)||board.ChipFreq<0||board.ChipFreq>100000000)return 2;
    board.Gain=factor;
    uint32_t opts=number();
    if(opts>GAME_CONFIG_MAX)return 2;
    board.ConfigCount=opts;
    for(unsigned i=0;i<opts;i++){
        fetch(&board.Config[i],64);
        board.Config[i].name[15]=0;
        board.Config[i].data[47]=0;
    }
    board.DataSize=number();
    if(!board.DataSize)return 2;
    board.Data=bank(board.DataSize,8<<20);
    uint32_t size=number();
    board.WaveData=bank(size,16<<20);
    board.WaveMask=size?size-1:0;
    uint32_t tracks=number(),index=0,ids[256];
    if(!tracks||tracks>256||left!=tracks*264)return 2;
    if(DriverCreate(&driver,family)||DriverInit())return 4;
    DriverReset(1);
    double freq[2]={DriverGetChipRate(),DriverGetTickRate()},acc[2]={0};
    for(int k=0;k<2;k++)if(!(freq[k]>0&&freq[k]<4410000))return 4;
    send_bytes(&tracks,4);send_bytes(&index,4);
    for(unsigned i=0;i<tracks;i++){
        unsigned char record[260];
        ids[i]=number();fetch(record,sizeof record);send_bytes(record,sizeof record);
    }
    left=4;
    index=number();if(index>=tracks||ids[index]>4095)return 5;
    int slot=(ids[index]>>8)&8;
    DriverRequestSong(slot,ids[index]&2047);
    for(uint64_t frame=0;;frame+=512){
        int16_t samples[1024];
        for(unsigned j=0;j<512;j++){
            for(int k=1;k>=0;k--){
                acc[k]+=freq[k];
                while(acc[k]>=44100){
                    if(k)DriverUpdateTick();else DriverUpdateChip();
                    acc[k]-=44100;
                }
            }
            float mix[4]={0};
            DriverSampleChip(mix,board.MuteRear?2:4);
            for(unsigned c=0;c<2;c++)samples[2*j+c]=pcm((mix[c]+mix[c+2])*factor*1048544.);
        }
        send_bytes(samples,sizeof samples);
        if(frame>44100&&(!DriverGetSongStatus(slot)||DriverGetLoopCount(slot)>=2))return 0;
    }
}
