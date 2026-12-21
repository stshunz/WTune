#pragma once
#include <unistd.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <linux/filter.h>
#include <linux/seccomp.h>
#include <linux/audit.h>
#include <sys/prctl.h>
#include <sys/resource.h>
#include <sys/syscall.h>
#include <stddef.h>
// One process per song. No file names or filesystem access after startup.
static int audio_fd;
#define ALLOW(call) BPF_JUMP(BPF_JMP|BPF_JEQ|BPF_K, SYS_##call,0,1), BPF_STMT(BPF_RET|BPF_K, SECCOMP_RET_ALLOW)
static void isolate(void) {
    audio_fd=dup(1);
    if(audio_fd<0 || dup2(2,1)<0) _exit(1);
    struct rlimit mem={512UL<<20,512UL<<20}, core={0,0};
    if(setrlimit(RLIMIT_AS,&mem) || setrlimit(RLIMIT_CORE,&core)) _exit(1);
    struct sock_filter rules[]={
      BPF_STMT(BPF_LD|BPF_W|BPF_ABS,offsetof(struct seccomp_data,arch)),
#if defined(__x86_64__)
      BPF_JUMP(BPF_JMP|BPF_JEQ|BPF_K,AUDIT_ARCH_X86_64,1,0),
#elif defined(__aarch64__)
      BPF_JUMP(BPF_JMP|BPF_JEQ|BPF_K,AUDIT_ARCH_AARCH64,1,0),
#else
#error "Unsupported worker platform"
#endif
      BPF_STMT(BPF_RET|BPF_K,SECCOMP_RET_KILL_PROCESS),
      BPF_STMT(BPF_LD|BPF_W|BPF_ABS,offsetof(struct seccomp_data,nr)),
      ALLOW(read),ALLOW(write),ALLOW(close),ALLOW(exit),ALLOW(exit_group),
      ALLOW(brk),ALLOW(mmap),ALLOW(munmap),ALLOW(mremap),ALLOW(mprotect),
      ALLOW(madvise),ALLOW(futex),ALLOW(clock_gettime),ALLOW(getrandom),
      BPF_STMT(BPF_RET|BPF_K, SECCOMP_RET_ERRNO|1)
    };
    struct sock_fprog prog={(unsigned short)(sizeof(rules)/sizeof(*rules)),rules};
    if(prctl(PR_SET_NO_NEW_PRIVS,1,0,0,0) || prctl(PR_SET_SECCOMP,SECCOMP_MODE_FILTER,&prog)) _exit(1);
}
static uint8_t* input(uint32_t *n){
    isolate();
    if(fread(n,4,1,stdin)!=1 || *n>67108864 || *n<4) _exit(2);
    uint8_t *p=(uint8_t*)calloc(1,*n+64);
    if(!p || fread(p,1,*n,stdin)!=*n) _exit(2);
    return p;
}
static void output(const void *p,size_t n){
    while(n){
        ssize_t sent=write(audio_fd,p,n);
        if(sent<=0) _exit(0);
        n-=sent;
        p=(const uint8_t*)p+sent;
    }
}
