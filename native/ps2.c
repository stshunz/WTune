#include "worker.h"
#include "ao.h"
#include "eng_protos.h"
int main(void) {
    uint32_t n;
    uint8_t *data=input(&n);
    void *state=psf2_start("",data,n);
    if(!state) return 3;
    uint32_t frames=0;
    output(&frames,4);
    for(;;){
        int16_t pcm[735*2]={0};
        if(psf2_gen(state,pcm,735)!=AO_SUCCESS) return 4;
        output(pcm,sizeof pcm);
    }
}
