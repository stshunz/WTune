#include <cstring>
#include "../worker.h"
#include "snsf9x/SNESSystem.h"
struct Audio: SNESSoundOut {
    short last[2]{},block[2048];
    int phase=0,used=0;
    void write(const void* bytes,unsigned long n) override {
        auto src=(const short*)bytes;
        for(unsigned long i=0;i<n/4;i++,src+=2) {
            // Fixed rational 32 kHz to 44.1 kHz conversion across CPU frames.
            for(;phase<441;phase+=320){
                for(int ch=0;ch<2;ch++)block[used++]=(last[ch]*(441-phase)+src[ch]*phase)/441;
                if(used==2048){output(block,sizeof block);used=0;}
            }
            phase-=441;
            last[0]=src[0];last[1]=src[1];
        }
    }
};
int main(){
    uint32_t n;auto bytes=input(&n);
    uint32_t size;memcpy(&size,bytes,4);
    if(size<32768 || size>0x800000 || size>n-4 || n-4-size>131072)return 2;
    SNESSystem sys;Audio sound;
    if(!sys.Load(bytes+4,size,bytes+4+size,n-4-size))return 2;
    sys.SoundInit(&sound);sys.Init();sys.Reset();
    uint32_t frames=0;output(&frames,4);
    for(;;)sys.CPULoop();
}
